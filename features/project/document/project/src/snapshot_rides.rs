//! Snapshot ownership depends on the project (a send belongs to its source,
//! a block to its current track). Shared pools outside the recall stay intact.
use crate::{ProjectError, ProjectState};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};
use automation::{Automation, AutomationItemAction as Edit, AutomationItemId, AutomationItems, EnvelopeId, ModeOwner, PoolId};
use mix_snapshot::{Category, Recall, Rides, Snapshot, SnapshotAction as Action, SnapshotId};
use parameters::{Address, Holder};

/// Whether `target` is of a send or an effect made since the snapshot, which
/// `recall` leaves as it is: its envelope with it.
fn is_newer(recall: &Recall, target: &Address) -> bool {
    match target.holder {
        Holder::Send(id) => recall.newer.sends.contains(&routing::SendId(id)),
        Holder::Slot(id) => recall.newer.effects.contains(&effect_chains::BlockId(id)),
        _ => false,
    }
}

/// `id`, or the first number past none that `taken` hasn't, where it has it.
fn free(id: u64, taken: impl Fn(u64) -> bool) -> u64 {
    if taken(id) {
        (1..).find(|id| !taken(*id)).expect("finite numbers")
    } else {
        id
    }
}

impl ProjectState {
    fn covered_ride(&self, snapshot: &Snapshot, target: &parameters::Address) -> bool {
        if matches!(target.holder, parameters::Holder::Item(_) | parameters::Holder::Take { .. }) {
            return false;
        }
        match self.mode_owner(target) {
            Some(ModeOwner::Track(id)) => snapshot.strips.contains_key(&id),
            Some(ModeOwner::Master) => snapshot.scope.is_none(),
            None => false,
        }
    }
    /// The mix snapshots placed in the song, each at the time `now` says it
    /// is (none: that part of the song is gone), as an edit of the song's
    /// time moves its marks. The later of two that land on one place goes.
    #[must_use]
    pub fn placed_snapshots_at(&self, now: impl Fn(f64) -> Option<f64>) -> Vec<Action> {
        let was = self.snapshots.placed();
        let mut there: Vec<(mix_snapshot::Placed, SnapshotId)> = Vec::new();
        for (placed, id) in &was {
            let Some(at) = now(placed.at).map(|at| at.max(0.0)) else { continue };
            if there.iter().all(|(other, _)| (other.at - at).abs() > 1e-3) {
                there.push((mix_snapshot::Placed { at, ..*placed }, *id));
            }
        }
        if there == was {
            return Vec::new();
        }
        let gone = was.iter().map(|(placed, _)| Action::RemovePlacedSnapshot { at: placed.at });
        let put = there.iter().map(|(placed, id)| Action::PlaceSnapshot {
            id: *id,
            at: placed.at,
            glide: placed.glide,
        });
        gone.chain(put).collect()
    }

    /// What the control at `address` plays because of the snapshots placed
    /// in the song, in seconds. None where it has an envelope that plays (that
    /// is followed), or its fader is locked, or no placed snapshot keeps it.
    #[must_use]
    pub fn placed_ride(&self, address: &Address) -> Option<Vec<curve::Point>> {
        use mix_snapshot::Control;
        use mixer::StripId;
        if self.snapshots.placed().is_empty() || self.automation.on(address).is_some_and(|ride| self.plays(ride)) {
            return None;
        }
        let strip = |id: StripId| match id {
            StripId::Track(track) => self.mixer.strip(track),
            StripId::Master(_) => self.mixer.master.clone(),
        };
        let (control, own) = match automation::Target::from_address(address)? {
            automation::Target::Volume(track) => (Control::Volume(track.into()), strip(track.into()).gain),
            automation::Target::Pan(track) => (Control::Pan(track.into()), strip(track.into()).pan),
            automation::Target::Width(track) => (Control::Width(track.into()), strip(track.into()).width),
            automation::Target::MasterVolume => (Control::Volume(StripId::MASTER), self.mixer.master.gain),
            automation::Target::MasterPan => (Control::Pan(StripId::MASTER), self.mixer.master.pan),
            automation::Target::SendVolume(send) => (Control::SendVolume(send), self.routing.send(send)?.gain),
            automation::Target::SendPan(send) => (Control::SendPan(send), self.routing.send(send)?.pan),
            _ => return None,
        };
        if let Control::Volume(id) = control
            && strip(id).volume_locked
        {
            return None;
        }
        self.snapshots.placed_curve(control, own)
    }

    /// The snapshot last taken or gone back to, and whether the mix still is
    /// as it says: nothing of it to put back, and nothing made since.
    pub fn at_snapshot(&self) -> Option<(SnapshotId, bool)> {
        let id = self.snapshots.head?;
        Some((id, self.matches_snapshot(id)))
    }

    /// Versions of each decision, with the one heard now in its own scope.
    pub fn choices(&self) -> Vec<mix_snapshot::Choice> {
        self.snapshots.choices(|id| self.matches_snapshot(id))
    }

    fn matches_snapshot(&self, id: SnapshotId) -> bool {
        let Some(snapshot) = self.snapshots.get(id) else { return false };
        let back = mix_snapshot::go_back(snapshot, None, None, self.mix());
        if !back.changes.is_empty() || !back.missing.is_empty() || !back.newer.is_empty() {
            return false;
        }
        let Some(saved) = &snapshot.rides else { return true };
        let now = self.capture_rides(snapshot);
        if saved.envelopes.len() != now.envelopes.len() {
            return false;
        }
        // Send, envelope, item and pool numbers can change during recall.
        // Compare what plays, independent of the lane's appearance and arm.
        saved.envelopes.iter().all(|lane| {
            let mut target = lane.target.clone();
            if let Holder::Send(id) = &mut target.holder
                && let Some(send) = back.renumbered.get(&routing::SendId(*id))
            {
                *id = send.0;
            }
            let Some(actual) = now.envelopes.iter().find(|e| e.target == target) else {
                return false;
            };
            let a = saved.items.items().iter().filter(|i| i.envelope == lane.id);
            let b = now.items.items().iter().filter(|i| i.envelope == actual.id);
            lane.points == actual.points
                && lane.time == actual.time
                && lane.scaling == actual.scaling
                && lane.bypassed == actual.bypassed
                && a.clone().count() == b.clone().count()
                && a.zip(b).all(|(a, b)| {
                    let pools = saved.items.pool(a.pool).zip(now.items.pool(b.pool));
                    let same = pools.is_some_and(|(x, y)| x.length == y.length && x.points == y.points);
                    same && *a
                        == automation::AutomationItem {
                            id: a.id,
                            envelope: a.envelope,
                            pool: a.pool,
                            ..*b
                        }
                })
        })
    }

    fn capture_rides(&self, snapshot: &Snapshot) -> Rides {
        let envelopes: Vec<_> = self
            .automation
            .envelopes()
            .iter()
            .filter(|e| self.covered_ride(snapshot, &e.target))
            .cloned()
            .collect();
        let ids: BTreeSet<_> = envelopes.iter().map(|e| e.id).collect();
        let items: Vec<_> = self
            .automation_items
            .items()
            .iter()
            .copied()
            .filter(|i| ids.contains(&i.envelope))
            .collect();
        let used: BTreeSet<_> = items.iter().map(|i| i.pool).collect();
        let pools = self.automation_items.pools().iter().filter(|p| used.contains(&p.id)).cloned();
        Rides {
            envelopes,
            items: AutomationItems::from_parts(pools, items),
        }
    }

    /// The kept rides put back, but for what `recall` left as newer.
    fn restore_rides(&mut self, snapshot: &Snapshot, recall: &Recall) -> Result<(), ProjectError> {
        let Some(saved) = &snapshot.rides else { return Ok(()) };
        // With no inventory of sends or effects, only replace rides we
        // actually captured. A control added later must keep its own ride.
        let unknown = |target: &Address| {
            let absent = match target.holder {
                Holder::Send(_) => !snapshot.only.contains(&Category::Sends),
                Holder::Slot(_) => snapshot.only.is_disjoint(&Category::fx()),
                _ => false,
            };
            absent && !saved.envelopes.iter().any(|e| e.target == *target)
        };
        let keep = self
            .automation
            .envelopes()
            .iter()
            .filter(|e| !self.covered_ride(snapshot, &e.target) || is_newer(recall, &e.target) || unknown(&e.target))
            .cloned();
        let mut rides = Automation::from_parts(keep, self.automation.modes().clone());
        let mut items = self.automation_items.retain_envelopes(|id| rides.get(id).is_some());
        // Each envelope put back, by its number then: one that stayed may
        // have it now, as another send may have a kept one's.
        let mut taken = BTreeMap::new();
        for e in &saved.envelopes {
            let mut e = e.clone();
            if let Holder::Send(id) = &mut e.target.holder
                && let Some(now) = recall.renumbered.get(&routing::SendId(*id))
            {
                *id = now.0;
            } else if is_newer(recall, &e.target) {
                continue;
            }
            if self.has_target(&e.target) && self.covered_ride(snapshot, &e.target) {
                let was = e.id;
                let kept = |id| rides.get(EnvelopeId(id)).is_none() && saved.envelopes.iter().any(|e| e.id.0 == id && id != was.0);
                e.id = EnvelopeId(free(was.0, |id| rides.get(EnvelopeId(id)).is_some() || kept(id)));
                taken.insert(was, e.id);
                rides.add(e)?;
            }
        }
        let mut pools = BTreeMap::new();
        for mut item in saved.items.items().iter().copied() {
            let Some(&envelope) = taken.get(&item.envelope) else { continue };
            item.envelope = envelope;
            let kept = |id| saved.items.items().iter().any(|i| i.id.0 == id && i.id != item.id);
            item.id = AutomationItemId(free(item.id.0, |id| items.item(AutomationItemId(id)).is_some() || kept(id)));
            let mut pool = saved
                .items
                .pool(item.pool)
                .ok_or(automation::AutomationItemError::NoSuchPool { id: item.pool })?
                .clone();
            if let Some(&id) = pools.get(&pool.id) {
                item.pool = id
            } else if items.pool(pool.id) != Some(&pool) {
                if items.pool(pool.id).is_some() {
                    if items.items().iter().any(|i| i.pool == pool.id) {
                        // An unselected track still plays the edited pool.
                        let fresh = (1..)
                            .map(PoolId)
                            .find(|&id| items.pool(id).is_none() && saved.items.pool(id).is_none())
                            .expect("finite pools");
                        pools.insert(pool.id, fresh);
                        pool.id = fresh;
                        item.pool = fresh;
                    } else {
                        items = items.apply(&rides, &Edit::RemovePool { pool: pool.id })?;
                    }
                }
                items = items.apply(&rides, &Edit::AddPool { pool })?;
            }
            items = items.apply(&rides, &Edit::AddAutomationItem { item })?;
        }
        self.automation = rides;
        self.automation_items = items;
        Ok(())
    }

    /// The rides back that were there before the compare `previous` had on,
    /// unless they were changed while it was.
    fn rides_before_the_compare(&mut self, previous: &Self) -> Result<(), ProjectError> {
        if let Some((heard, before)) = &previous.snapshots.comparing
            && let Some(s) = previous.snapshots.get(*heard)
            && s.rides.as_ref() == Some(&previous.capture_rides(s))
        {
            self.restore_rides(before, &Recall::default())?;
        }
        Ok(())
    }

    pub(super) fn snapshot_rides(&mut self, previous: &Self, action: &Action, recall: &Recall) -> Result<(), ProjectError> {
        match action {
            Action::TakeSnapshot { id, .. } | Action::UpdateSnapshot { id } => {
                if let Some(s) = self.snapshots.get(*id)
                    && s.only.contains(&Category::Automation)
                {
                    let rides = self.capture_rides(s);
                    self.snapshots.keep_rides(*id, rides);
                }
            }
            Action::DeleteSnapshot { .. } if previous.snapshots.comparing.is_some() && self.snapshots.comparing.is_none() => {
                self.rides_before_the_compare(previous)?;
            }
            Action::RecallSnapshot { id, only, scope } => {
                self.rides_before_the_compare(previous)?;
                if let Some(s) = self.snapshots.get(*id)
                    && s.only.contains(&Category::Automation)
                    && only.as_ref().is_none_or(|k| k.is_empty() || k.contains(&Category::Automation))
                {
                    self.restore_rides(&s.restricted(&self.tracks, scope.as_ref()), recall)?;
                }
            }
            Action::CompareSnapshot { id } => {
                self.rides_before_the_compare(previous)?;
                if let Some(s) = self.snapshots.get(*id).cloned()
                    && s.rides.is_some()
                    && self.snapshots.comparing.is_some()
                {
                    let before = if previous.snapshots.comparing.is_none() {
                        previous.capture_rides(&s)
                    } else {
                        self.capture_rides(&s)
                    };
                    if let Some((_, snap)) = &mut self.snapshots.comparing {
                        snap.rides = Some(before)
                    }
                    self.restore_rides(&s, &Recall::default())?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
