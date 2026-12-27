//! Snapshot ownership depends on the project (a send belongs to its source,
//! a block to its current track). Shared pools outside the recall stay intact.
use crate::{ProjectError, ProjectState};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};
use automation::{Automation, AutomationItemAction as Edit, AutomationItems, ModeOwner, PoolId};
use mix_snapshot::{Category, Rides, Snapshot, SnapshotAction as Action};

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

    fn restore_rides(&mut self, snapshot: &Snapshot) -> Result<(), ProjectError> {
        let Some(saved) = &snapshot.rides else { return Ok(()) };
        let keep = self
            .automation
            .envelopes()
            .iter()
            .filter(|e| !self.covered_ride(snapshot, &e.target))
            .cloned();
        let mut rides = Automation::from_parts(keep, self.automation.modes().clone());
        let mut items = self.automation_items.retain_envelopes(|id| rides.get(id).is_some());
        let mut taken = BTreeSet::new();
        for e in &saved.envelopes {
            if self.has_target(&e.target) && self.covered_ride(snapshot, &e.target) {
                rides.add(e.clone())?;
                taken.insert(e.id);
            }
        }
        let mut pools = BTreeMap::new();
        for mut item in saved.items.items().iter().filter(|i| taken.contains(&i.envelope)).copied() {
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

    pub(super) fn snapshot_rides(&mut self, previous: &Self, action: &Action) -> Result<(), ProjectError> {
        match action {
            Action::TakeSnapshot { id, .. } | Action::UpdateSnapshot { id } => {
                if let Some(s) = self.snapshots.get(*id)
                    && s.only.contains(&Category::Automation)
                {
                    let rides = self.capture_rides(s);
                    self.snapshots.keep_rides(*id, rides);
                }
            }
            Action::RecallSnapshot { id, only, scope } => {
                if let Some(s) = self.snapshots.get(*id)
                    && s.only.contains(&Category::Automation)
                    && only.as_ref().is_none_or(|k| k.is_empty() || k.contains(&Category::Automation))
                {
                    self.restore_rides(&s.restricted(&self.tracks, scope.as_ref()))?;
                }
            }
            Action::CompareSnapshot { id } => {
                if let Some((heard, before)) = &previous.snapshots.comparing
                    && let Some(s) = previous.snapshots.get(*heard)
                    && s.rides.as_ref() == Some(&previous.capture_rides(s))
                {
                    self.restore_rides(before)?;
                }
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
                    self.restore_rides(&s)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
