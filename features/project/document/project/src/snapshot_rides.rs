//! Snapshot ownership depends on the project (a send belongs to its source,
//! a block to its current track). Shared pools outside the recall stay intact.
use crate::{ProjectError, ProjectState};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};
use automation::{Automation, AutomationItemAction as Edit, AutomationItemId, AutomationItems, EnvelopeId, ModeOwner, PoolId};
use automation::{Envelope, EnvelopeTime, Mode, Target};
use mix_snapshot::{Category, Control, Recall, Rides, Snapshot, SnapshotAction as Action, SnapshotId};
use mixer::StripId;
use parameters::{Address, Holder};
use track::TrackId;

/// Whether `target` is of a send or an effect made since the snapshot, which
/// `recall` leaves as it is: its envelope with it.
fn is_newer(recall: &Recall, target: &Address) -> bool {
    match target.holder {
        Holder::Send(id) => recall.newer.sends.contains(&routing::SendId(id)),
        Holder::Slot(id) => recall.newer.effects.contains(&effect_chains::BlockId(id)),
        _ => false,
    }
}

/// The control at `address`, if a snapshot moves it by itself.
fn control_at(address: &Address) -> Option<Control> {
    Some(match Target::from_address(address)? {
        Target::Volume(track) => Control::Volume(track.into()),
        Target::Pan(track) => Control::Pan(track.into()),
        Target::Width(track) => Control::Width(track.into()),
        Target::MasterVolume => Control::Volume(StripId::MASTER),
        Target::MasterPan => Control::Pan(StripId::MASTER),
        Target::SendVolume(send) => Control::SendVolume(send),
        Target::SendPan(send) => Control::SendPan(send),
        _ => return None,
    })
}

/// Whether `control`'s envelope is played times its own value (and not
/// added to it).
fn is_product(control: Control) -> bool {
    !matches!(control, Control::Pan(_) | Control::SendPan(_))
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
    /// Whether no snapshot changes the envelope on `target`.
    fn is_ride_safe(&self, target: &Address) -> bool {
        let strip = match self.mode_owner(target) {
            Some(ModeOwner::Track(track)) => track.into(),
            Some(ModeOwner::Master) => StripId::MASTER,
            None => return false,
        };
        self.snapshots.is_safe(strip, Category::Automation)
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
        if self.automation.on(address).is_some_and(|ride| self.plays(ride)) {
            return None;
        }
        self.placed_on(address)
    }

    /// Whether `address` follows its own envelope where a placed snapshot
    /// would move it otherwise.
    #[must_use]
    pub fn rides_over_a_placed(&self, address: &Address) -> bool {
        self.automation.on(address).is_some_and(|ride| self.plays(ride)) && self.placed_on(address).is_some()
    }

    /// The value a control has with nothing moving it.
    fn own_level(&self, control: Control) -> Option<f64> {
        let strip = |id: StripId| match id {
            StripId::Track(track) => self.mixer.strip(track),
            StripId::Master(_) => self.mixer.master.clone(),
        };
        Some(match control {
            Control::Volume(id) => strip(id).gain,
            Control::Pan(id) => strip(id).pan,
            Control::Width(id) => strip(id).width,
            Control::SendVolume(send) => self.routing.send(send)?.gain,
            Control::SendPan(send) => self.routing.send(send)?.pan,
        })
    }

    /// Whether no snapshot changes `control`: its fader is locked, or it's safe.
    fn is_kept(&self, control: Control) -> bool {
        let strip = match control {
            Control::Volume(StripId::Track(track)) if self.mixer.strip(track).volume_locked => return true,
            Control::Volume(StripId::Master(_)) if self.mixer.master.volume_locked => return true,
            Control::Volume(id) | Control::Pan(id) | Control::Width(id) => id,
            Control::SendVolume(send) | Control::SendPan(send) => match self.routing.send(send) {
                Some(send) => send.from.into(),
                None => return false,
            },
        };
        self.snapshots.is_safe(strip, control.category())
    }

    fn placed_on(&self, address: &Address) -> Option<Vec<curve::Point>> {
        if self.snapshots.placed().is_empty() {
            return None;
        }
        let control = control_at(address).filter(|control| !self.is_kept(*control))?;
        self.snapshots.placed_curve(control, self.own_level(control)?)
    }

    /// The controls a recall of snapshot `id` sets whose envelope is heard
    /// instead: a pan or a width that isn't in trim-read. (An envelope plays
    /// a level times its fader, so a recalled level is always heard.)
    #[must_use]
    pub fn heard_over(&self, id: SnapshotId, scope: Option<&BTreeSet<TrackId>>, only: Option<&BTreeSet<Category>>) -> Vec<Address> {
        let controls = self.followed(id, scope, only).into_iter();
        controls
            .filter(|(control, _, _)| matches!(control, Control::Pan(_) | Control::Width(_) | Control::SendPan(_)))
            .filter(|(_, ride, _)| self.mode_for(&ride.target) != Mode::TrimRead)
            .map(|(_, ride, _)| ride.target.clone())
            .collect()
    }

    /// The controls with an envelope that plays, which snapshot `id` has a
    /// value for and may change: the envelope and that value.
    fn followed(
        &self,
        id: SnapshotId,
        scope: Option<&BTreeSet<TrackId>>,
        only: Option<&BTreeSet<Category>>,
    ) -> Vec<(Control, &Envelope, f64)> {
        let Some(snapshot) = self.snapshots.get(id) else {
            return Vec::new();
        };
        let snapshot = snapshot.restricted(&self.tracks, scope);
        let asked = |category| only.is_none_or(|only| only.is_empty() || only.contains(&category));
        let rides = self.automation.envelopes().iter().filter(|ride| self.plays(ride));
        rides
            .filter_map(|ride| {
                let control = control_at(&ride.target).filter(|control| asked(control.category()) && !self.is_kept(*control))?;
                Some((control, ride, snapshot.keeps(control)?))
            })
            .collect()
    }

    /// Snapshot `id`'s values written into the envelopes that play, from
    /// `from` to `to` seconds: each so that what is heard there is the
    /// snapshot's. One with automation items on it is left: they are played.
    pub(super) fn write_snapshot(
        &mut self,
        id: SnapshotId,
        (from, to): (f64, f64),
        scope: Option<&BTreeSet<TrackId>>,
        only: Option<&BTreeSet<Category>>,
    ) -> Result<(), ProjectError> {
        let followed = self.followed(id, scope, only).into_iter();
        let writes: Vec<_> = followed
            .filter(|(_, ride, _)| self.automation_items.on(ride.id).next().is_none())
            .filter_map(|(control, ride, value)| {
                let own = self.own_level(control)?;
                let trims = matches!(control, Control::Volume(_) | Control::SendVolume(_)) || self.mode_for(&ride.target) == Mode::TrimRead;
                let value = match (trims, is_product(control)) {
                    (false, _) => value,
                    // Nothing brings up a fader that's all the way down.
                    (true, true) if own == 0.0 => return None,
                    (true, true) => value / own,
                    (true, false) => value - own,
                };
                let (least, most) = automation::range(&ride.target);
                let value = value.clamp(least, most);
                let time = |at: f64| match ride.time {
                    EnvelopeTime::Seconds => at,
                    EnvelopeTime::Beats => self.tempo.beats_at(time::Seconds(at)).0,
                };
                let (from, to) = (time(from), time(to));
                let edge = |at: f64| ride.value_at(at).map(|was| curve::Point::new(at, was));
                let points = [
                    edge(from),
                    Some(curve::Point::new(from, value)),
                    Some(curve::Point::new(to, value)),
                    edge(to),
                ];
                Some(automation::AutomationAction::WritePoints {
                    id: ride.id,
                    points: points.into_iter().flatten().collect(),
                })
            })
            .collect();
        for write in writes {
            *self = self.apply(&write.into())?;
        }
        Ok(())
    }

    /// The song with what its placed snapshots do written as envelopes, and
    /// no snapshot placed any more: for a format that has none. None when
    /// nothing is placed.
    #[must_use]
    pub fn placed_as_rides(&self) -> Option<ProjectState> {
        if self.snapshots.placed().is_empty() {
            return None;
        }
        let tracks = self.tracks.all().iter().map(|track| track.id);
        let strips = tracks.flat_map(|track| [Target::Volume(track), Target::Pan(track), Target::Width(track)]);
        let sends = self.routing.sends().iter().map(|send| send.id);
        let sends = sends.flat_map(|send| [Target::SendVolume(send), Target::SendPan(send)]);
        let targets = strips.chain([Target::MasterVolume, Target::MasterPan]).chain(sends);
        let mut out = self.clone();
        for address in targets.map(|target| target.address()) {
            let Some((points, control)) = self.placed_ride(&address).zip(control_at(&address)) else {
                continue;
            };
            // It is the value itself, so the control under it is let rest.
            let rest = if is_product(control) { 1.0 } else { 0.0 };
            let set: crate::ProjectAction = match control {
                Control::Volume(id) => mixer::MixerAction::SetVolume { id, gain: rest }.into(),
                Control::Pan(id) => mixer::MixerAction::SetPan { id, pan: rest }.into(),
                Control::Width(id) => mixer::MixerAction::SetWidth { id, width: rest }.into(),
                Control::SendVolume(id) => routing::RoutingAction::SetSendLevel { id, gain: rest }.into(),
                Control::SendPan(id) => routing::RoutingAction::SetSendPan { id, pan: rest }.into(),
            };
            let there = out.automation.on(&address).map(|ride| ride.id);
            let last = out.automation.envelopes().iter().map(|ride| ride.id.0).max();
            let id = there.unwrap_or(EnvelopeId(last.unwrap_or(0) + 1));
            let gone = there.map(|id| automation::AutomationAction::RemoveEnvelope { id }.into());
            let add = automation::AutomationAction::AddEnvelope {
                envelope: Envelope {
                    points,
                    time: EnvelopeTime::Seconds,
                    ..Envelope::new(id, address)
                },
            };
            let steps: Vec<_> = gone.into_iter().chain([set, add.into()]).collect();
            // One it can't have stays as it is, as with no snapshot placed.
            if let Ok(next) = out.apply_all(&steps) {
                out = next;
            }
        }
        for action in self.placed_snapshots_at(|_| None) {
            out = out.apply(&action.into()).expect("it was placed");
        }
        Some(out)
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
        let snapshot = &self.snapshots.but_safe(snapshot, self.mix());
        let back = mix_snapshot::go_back(snapshot, None, None, self.mix());
        if !back.changes.is_empty() || !back.missing.is_empty() || !back.newer.is_empty() {
            return false;
        }
        let Some(saved) = &snapshot.rides else { return true };
        let now = self.capture_rides(snapshot);
        let saved_rides = || saved.envelopes.iter().filter(|ride| !self.is_ride_safe(&ride.target));
        let now_rides = now.envelopes.iter().filter(|ride| !self.is_ride_safe(&ride.target));
        if saved_rides().count() != now_rides.count() {
            return false;
        }
        // Send, envelope, item and pool numbers can change during recall.
        // Compare what plays, independent of the lane's appearance and arm.
        saved_rides().all(|lane| {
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
            .filter(|e| {
                let left = !self.covered_ride(snapshot, &e.target) || self.is_ride_safe(&e.target);
                left || is_newer(recall, &e.target) || unknown(&e.target)
            })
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
            if self.has_target(&e.target) && self.covered_ride(snapshot, &e.target) && !self.is_ride_safe(&e.target) {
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
