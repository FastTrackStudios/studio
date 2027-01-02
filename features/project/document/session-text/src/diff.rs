//! The actions between two projects: what an import runs.
//!
//! Each part is compared thing by thing, by id. A thing that's the same
//! makes no action; a changed field makes the contract's own edit for it
//! (`set_volume`, `rename_track`, `move_item`…); a thing the target no
//! longer has is removed, a new one added. Every action is tried on the
//! project as it will be by then, by the contract's rule: when a thing's
//! edits don't come out exactly as the target has it (a trim and a rate
//! change rounding differently, a parameter the target no longer sets),
//! it's removed and added whole instead.

extern crate alloc;
use std::collections as alloc_map;

use automation::AutomationItemAction;
use automation::{AutomationAction, Envelope};
use comping::{Choice, Comp, Comping, CompingAction, Edge, LaneId};
use comping::{CompHoldAction, CompHolds};
use effect_chains::old::{FxAction, Slot};
use fixture::{FixtureAction, FixtureType};
use group::{Group, GroupAction, GroupId};
use item::{FadeEnd, Item, ItemAction, Take};
use marker::{MarkId, PointOfInterestAction, TrackMarkAction};
use marker::{Marker, MarkerAction, Region};
use mix_snapshot::{Snapshot, SnapshotAction};
use mix_variants::MixVariantAction;
use mixer::{MixerAction, StripId, TrackPorts};
use note_map::{MapOwner, NoteMapAction};
use patch::{PatchAction, Patched};
use project::CompHoldsAction;
use project::{
    ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
    strip_actions,
};
use render_ahead::LiveTrackAction;
use routing::{Destination, RoutingAction, Send};
use show::{Cue, CueId, CueList, CueListId, Part, Position, ShowAction};
use song_chart::SongChartAction;
use song_key::SongKeyAction;
use tempo_map::{TempoAction, TempoMap};
use timebase::{Ruler, TimebaseAction};
use track::{Track, TrackAction, TrackId};
use vocal_leveling::LevelerAction;

/// The actions taking `from` to `to`. Run in order, as one step, they
/// leave exactly `to`.
pub fn changes(from: &ProjectState, to: &ProjectState) -> Vec<ProjectAction> {
    let mut plan = Plan {
        state: from.clone(),
        actions: Vec::new(),
    };
    // Another venue (or none): unpaired before anything else, so what the
    // target holds of a venue can go in; paired with its own last.
    if from.show.venue != to.show.venue && !from.show.venue.is_empty() {
        plan.push(ShowAction::SetShowVenue { venue: String::new() });
    }
    // The kept mixes before the mix: one being compared that goes ends the
    // compare, which puts the mix as it was before.
    plan.snapshots(to);
    for track in from
        .tracks
        .all()
        .iter()
        .filter(|t| t.edit_locked && to.tracks.get(t.id).is_some_and(|next| !next.edit_locked))
    {
        plan.push(TrackAction::SetTrackEditLock {
            id: track.id,
            locked: false,
        });
    }
    plan.ears_open(to);
    plan.removals(to);
    plan.tracks(to);
    plan.mixer(to);
    plan.recall_safes(to);
    // The tempo map and timebases before the items: a tempo edit moves
    // items on beats, which the item edits then put where the text has them.
    plan.tempo(&to.tempo);
    plan.timebases(to);
    // Lanes before what sits on them; lanes go only once nothing does.
    plan.compings_grow(to, |owner| matches!(owner, Owner::Track(_)));
    plan.items(to);
    plan.compings_grow(to, |owner| matches!(owner, Owner::Item(_)));
    plan.takes(to);
    plan.compings_shrink(to);
    for action in from.recording.actions_to(&to.recording) {
        plan.push(action);
    }
    plan.marks(to);
    plan.sends(to);
    plan.ears(to);
    plan.effects(to);
    plan.envelopes(to);
    plan.automation_modes(to);
    plan.groups(to);
    plan.editing(to);
    plan.lighting(to);
    for track in to.tracks.all().iter().filter(|t| t.edit_locked) {
        if plan.state.tracks.get(track.id).is_some_and(|t| !t.edit_locked) {
            plan.push(TrackAction::SetTrackEditLock {
                id: track.id,
                locked: true,
            });
        }
    }
    plan.extras(to);
    // The venue it's paired with, last: a paired session refuses what puts
    // a venue's part back, so a target holding both (an older Studio's
    // text) is built whole, then paired, as building does; one paired
    // already that a text would give a copy is refused below.
    if plan.state.show.venue != to.show.venue {
        plan.push(ShowAction::SetShowVenue {
            venue: to.show.venue.clone(),
        });
    }
    // Which kept mix is heard against the mix as it was isn't written.
    let mut to_reach = to.clone();
    to_reach.snapshots.comparing.clone_from(&plan.state.snapshots.comparing);
    if plan.state == to_reach {
        plan.actions
    } else if let Some(refused) = venue_put_back(&plan.state, to) {
        // A paired session's text edited to hold its venue again: the steps
        // that would put it back, refused where they're run (typed
        // `paired`, features/lighting/WIRING.md), never applied quietly.
        let mut actions = plan.actions;
        actions.extend(refused);
        actions
    } else {
        // Every case above comes out exact; should one not, the whole
        // project replaced is still one step and still right.
        debug_assert!(
            false,
            "an import's changes didn't reach the text's project:\n{}\n---\n{}",
            crate::to_text(&plan.state),
            crate::to_text(to)
        );
        let mut actions = from.clearing_actions();
        actions.extend(to.building_actions());
        actions
    }
}

/// The steps that would give paired `state` the venue's parts `to` holds
/// (fixture types, patch, focus-point palettes, safety fixtures), where a
/// paired session refuses them; `None` when there are none.
fn venue_put_back(state: &ProjectState, to: &ProjectState) -> Option<Vec<ProjectAction>> {
    let mut wanted = state.rig_actions(&to.fixtures, &to.patch);
    wanted.extend(
        state
            .show
            .palettes
            .actions_to(&to.show.palettes)
            .into_iter()
            .map(ProjectAction::Palette),
    );
    wanted.extend(state.safety.actions_to(&to.safety).into_iter().map(ProjectAction::Safety));
    let refused: Vec<ProjectAction> = wanted.into_iter().filter(|action| state.paired_refusal(action).is_some()).collect();
    (!refused.is_empty()).then_some(refused)
}

/// The project as the actions so far leave it, and the actions.
#[derive(Clone)]
struct Plan {
    state: ProjectState,
    actions: Vec<ProjectAction>,
}

impl Plan {
    /// Run `actions` if they're all allowed and leave `done` true; nothing
    /// otherwise. Whether they ran.
    fn attempt(&mut self, actions: Vec<ProjectAction>, done: impl Fn(&ProjectState) -> bool) -> bool {
        match self.state.apply_all(&actions) {
            Ok(next) if done(&next) => {
                self.state = next;
                self.actions.extend(actions);
                true
            }
            Ok(_) | Err(_) => false,
        }
    }

    /// Run one action if it's allowed. A refusal here means what it would
    /// do is done already (a track's removal took its sends with it).
    fn push(&mut self, action: impl Into<ProjectAction>) {
        let action = action.into();
        // In place: a copy for each of an import's 25,000 item edits copied
        // every item each time. A refusal leaves the state as it was.
        if self.state.apply_mut(&action).is_ok() {
            self.actions.push(action);
        }
    }

    /// Everything the target no longer has, what hangs on things first.
    fn removals(&mut self, to: &ProjectState) {
        let gone_envelopes: Vec<_> = self
            .state
            .automation
            .envelopes()
            .iter()
            .filter(|e| to.automation.get(e.id).is_none())
            .map(|e| e.id)
            .collect();
        for id in gone_envelopes {
            self.push(AutomationAction::RemoveEnvelope { id });
        }
        // A block the target doesn't have, or has in a chain written
        // whole (which takes it back with the chain), out of its slots.
        let whole = whole_chains(&self.state, to);
        let gone_effects: Vec<_> = flat(&self.state)
            .chains()
            .iter()
            .filter(|c| !whole.contains(&c.chain))
            .flat_map(|c| c.slots.iter().map(|s| s.id))
            .filter(|id| to.effects.block(id.0).is_none_or(|(owner, ..)| whole.contains(&owner)))
            .collect();
        for id in gone_effects {
            self.fx(FxAction::RemoveEffect { id });
        }
        // A send the target routes elsewhere is rerouted now, before
        // parent sends and folders change (its old route may be what would
        // make a loop of them); one whose new route can't be made yet is
        // taken out, and added again with the other sends.
        let sends: Vec<routing::Send> = self.state.routing.sends().to_vec();
        for send in sends {
            match to.routing.send(send.id) {
                None => self.push(RoutingAction::RemoveSend { id: send.id }),
                Some(will) if will.from != send.from || !same_place(&will.to, &send.to) => {
                    let reroute = RoutingAction::SetSendRoute {
                        id: send.id,
                        from: will.from,
                        to: will.to,
                    };
                    if !self.attempt(vec![reroute.into()], |_| true) {
                        self.push(RoutingAction::RemoveSend { id: send.id });
                    }
                }
                Some(_) => {}
            }
        }
        let gone_markers: Vec<_> = self
            .state
            .marks
            .markers()
            .iter()
            .filter(|m| to.marks.marker(m.id).is_none())
            .map(|m| m.id)
            .collect();
        for id in gone_markers {
            self.push(MarkerAction::RemoveMarker { id });
        }
        let gone_regions: Vec<_> = self
            .state
            .marks
            .regions()
            .iter()
            .filter(|r| to.marks.region(r.id).is_none())
            .map(|r| r.id)
            .collect();
        for id in gone_regions {
            self.push(MarkerAction::RemoveRegion { id });
        }
        let gone_items: Vec<_> = self
            .state
            .items
            .all()
            .iter()
            .filter(|i| to.items.get(i.id).is_none())
            .map(|i| i.id)
            .collect();
        for id in gone_items {
            self.push(ItemAction::RemoveItem { id });
        }
    }

    /// Tracks out of folders that are going, the gone ones removed (inner
    /// ones first), the new ones added, then each renamed, put in its
    /// place and into its folder.
    fn tracks(&mut self, to: &ProjectState) {
        let orphans: Vec<(TrackId, u32)> = self
            .state
            .tracks
            .all()
            .iter()
            .enumerate()
            .filter(|(_, t)| to.tracks.get(t.id).is_some() && t.parent.is_some_and(|p| to.tracks.get(p).is_none()))
            .map(|(n, t)| (t.id, n as u32))
            .collect();
        for (id, at) in orphans {
            self.push(TrackAction::MoveTrack { id, to: at, parent: None });
        }
        loop {
            let tracks = self.state.tracks.all();
            let leaf = tracks
                .iter()
                .find(|t| to.tracks.get(t.id).is_none() && !tracks.iter().any(|other| other.parent == Some(t.id)));
            match leaf {
                Some(track) => {
                    let id = track.id;
                    self.push(TrackAction::RemoveTrack { id });
                }
                None => break,
            }
        }
        for track in to.tracks.all() {
            if self.state.tracks.get(track.id).is_some() {
                continue;
            }
            self.push(TrackAction::AddTrack {
                track: Track {
                    edit_locked: false,
                    parent: None,
                    ..track.clone()
                },
            });
        }
        for track in to.tracks.all() {
            if self.state.tracks.get(track.id).is_some_and(|now| now.name != track.name) {
                self.push(TrackAction::RenameTrack {
                    id: track.id,
                    name: track.name.clone(),
                });
            }
            if self.state.tracks.get(track.id).is_some_and(|now| now.kind != track.kind) {
                self.push(TrackAction::SetTrackType {
                    id: track.id,
                    kind: track.kind,
                });
            }
            if self.state.tracks.get(track.id).is_some_and(|now| now.height != track.height) {
                self.push(TrackAction::SetHeight {
                    id: track.id,
                    height: track.height,
                });
            }
        }
        if self.state.tracks == to.tracks {
            return;
        }
        // Parent sends going off go off first: a folder move may only be
        // loop-free (with the sends) because one is.
        for track in to.tracks.all() {
            if self.state.tracks.get(track.id).is_some() && !to.routing.parent_send(track.id) && self.state.routing.parent_send(track.id) {
                self.push(RoutingAction::SetParentSend {
                    track: track.id,
                    on: false,
                });
            }
        }
        // Out of every folder that changes first, so no move closes a loop.
        let unfolded: Vec<(TrackId, u32)> = self
            .state
            .tracks
            .all()
            .iter()
            .enumerate()
            .filter(|(_, t)| t.parent.is_some() && to.tracks.get(t.id).is_some_and(|target| target.parent != t.parent))
            .map(|(n, t)| (t.id, n as u32))
            .collect();
        for (id, at) in unfolded {
            self.push(TrackAction::MoveTrack { id, to: at, parent: None });
        }
        for (n, track) in to.tracks.all().iter().enumerate() {
            let now = self.state.tracks.index_of(track.id);
            let parent = self.state.tracks.get(track.id).and_then(|t| t.parent);
            if now != Some(n) || parent != track.parent {
                self.push(TrackAction::MoveTrack {
                    id: track.id,
                    to: n as u32,
                    parent: track.parent,
                });
            }
        }
    }

    /// Parent sends, then every strip and the master's, field by field.
    fn mixer(&mut self, to: &ProjectState) {
        // The ones going off first, whatever the tracks' order: one may only
        // be loop-free on, with the sends, because another is off (#1609).
        for on in [false, true] {
            for track in to.tracks.all() {
                if to.routing.parent_send(track.id) == on && self.state.routing.parent_send(track.id) != on {
                    self.push(RoutingAction::SetParentSend { track: track.id, on });
                }
            }
        }
        // The mixer's settings before the strips (with exclusive solo still
        // on, a solo would unsolo the others), but exclusive solo turned on
        // after them (it'd unsolo all but the last).
        // Exclusive solo is off while solos change (each solo would unsolo
        // the others), and on again after if the target has it.
        let solos_change = to
            .tracks
            .all()
            .iter()
            .any(|track| self.state.mixer.strip(track.id).soloed != to.mixer.strip(track.id).soloed);
        if solos_change && self.state.mixer.exclusive_solo {
            self.push(MixerAction::SetExclusiveSolo { on: false });
        }
        let settings = self.state.mixer.settings_actions(&to.mixer.settings());
        let (later, now): (Vec<MixerAction>, Vec<MixerAction>) = settings
            .into_iter()
            .partition(|action| matches!(action, MixerAction::SetExclusiveSolo { on: true }));
        for action in now {
            self.push(action);
        }
        for track in to.tracks.all() {
            let now = (&self.state.mixer.strip(track.id), self.state.mixer.ports(track.id));
            let actions = strip_actions(track.id.into(), now, (&to.mixer.strip(track.id), to.mixer.ports(track.id)));
            for action in actions {
                self.push(action);
            }
        }
        let none = TrackPorts::default();
        for action in strip_actions(StripId::MASTER, (&self.state.mixer.master, &none), (&to.mixer.master, &none)) {
            self.push(action);
        }
        for action in later {
            self.push(action);
        }
        for track in to.tracks.all() {
            let (now, will) = (self.state.mixer.look(track.id), to.mixer.look(track.id));
            if now.color != will.color {
                self.push(MixerAction::SetColor {
                    id: track.id,
                    color: will.color,
                });
            }
            if now.icon != will.icon {
                self.push(MixerAction::SetIcon {
                    id: track.id,
                    icon: will.icon.clone(),
                });
            }
            if now.notes != will.notes {
                self.push(MixerAction::SetNotes {
                    id: track.id,
                    notes: will.notes.clone(),
                });
            }
            if now.hidden_in_arrangement != will.hidden_in_arrangement {
                self.push(MixerAction::SetShownInArrangement {
                    id: track.id,
                    shown: !will.hidden_in_arrangement,
                });
            }
            if now.hidden_in_mixer != will.hidden_in_mixer {
                self.push(MixerAction::SetShownInMixer {
                    id: track.id,
                    shown: !will.hidden_in_mixer,
                });
            }
        }
    }

    /// Each group slot: gone ones deleted, new ones put whole, a changed
    /// one by its own actions (name, on, what it links, each member's
    /// role), put whole where those don't make it exactly; then ganging.
    fn groups(&mut self, to: &ProjectState) {
        let gone: Vec<GroupId> = self
            .state
            .groups
            .all()
            .map(|(id, _)| id)
            .filter(|id| to.groups.get(*id).is_none())
            .collect();
        for id in gone {
            self.push(GroupAction::DeleteGroup { id });
        }
        for (id, group) in to.groups.all() {
            let Some(now) = self.state.groups.get(id).cloned() else {
                self.push(GroupAction::PutGroup { id, group: group.clone() });
                continue;
            };
            if now == *group {
                continue;
            }
            let done = |state: &ProjectState| state.groups.get(id) == Some(group);
            if !self.attempt(group_edits(id, &now, group), done) {
                self.push(GroupAction::PutGroup { id, group: group.clone() });
            }
        }
        if self.state.groups.ganging != to.groups.ganging {
            self.push(GroupAction::SetGanging { on: to.groups.ganging });
        }
    }

    /// Each mix snapshot: gone ones deleted, a renamed one renamed (when
    /// its new name is free by then: names are unique), the rest that
    /// differ (no action sets a snapshot's contents but taking it from the
    /// mix) deleted and kept again as written; then put in order.
    fn snapshots(&mut self, to: &ProjectState) {
        let will = &to.snapshots;
        let now = self.state.snapshots.clone();
        let is_head = |snapshots: &mix_snapshot::MixSnapshots, id| snapshots.head == Some(id);
        let mut renames = Vec::new();
        let mut again = Vec::new();
        for (id, snapshot) in will.all() {
            match now.get(id) {
                None => again.push(id),
                Some(have) if have == snapshot && is_head(&now, id) == is_head(will, id) => {}
                Some(have)
                    if Snapshot {
                        name: snapshot.name.clone(),
                        ..have.clone()
                    } == *snapshot
                        && is_head(&now, id) == is_head(will, id) =>
                {
                    renames.push(id)
                }
                Some(_) => again.push(id),
            }
        }
        // A rename onto a name another snapshot still has is made by keeping it again.
        let names_after_deletes = |kept: &[mix_snapshot::SnapshotId]| -> Vec<String> {
            now.all()
                .filter(|(id, _)| will.get(*id).is_some() && !kept.contains(id))
                .map(|(_, s)| s.name.clone())
                .collect()
        };
        let mut deleted: Vec<mix_snapshot::SnapshotId> = now.all().map(|(id, _)| id).filter(|id| will.get(*id).is_none()).collect();
        deleted.extend(again.iter().filter(|id| now.get(**id).is_some()));
        let taken = names_after_deletes(&deleted);
        let (fine, clash): (Vec<_>, Vec<_>) = renames
            .into_iter()
            .partition(|id| !taken.contains(&will.get(*id).expect("a target snapshot").name));
        for id in &clash {
            deleted.push(*id);
            again.push(*id);
        }
        for id in deleted {
            self.push(SnapshotAction::DeleteSnapshot { id });
        }
        for id in fine {
            let name = will.get(id).expect("a target snapshot").name.clone();
            self.push(SnapshotAction::RenameSnapshot { id, name });
        }
        for (id, snapshot) in will.all().filter(|(id, _)| again.contains(id)) {
            self.push(SnapshotAction::KeepSnapshot {
                id,
                snapshot: snapshot.clone(),
                head: is_head(will, id),
            });
        }
        for (n, (id, _)) in will.all().enumerate() {
            if self.state.snapshots.all().position(|(other, _)| other == id) != Some(n) {
                self.push(SnapshotAction::MoveSnapshot { id, to: n as u32 });
            }
        }
        if self.state.snapshots.head != will.head && will.head.is_none() {
            // Nothing clears the head but a snapshot kept again without it.
            if let Some(id) = self.state.snapshots.head {
                let kept = self.state.snapshots.get(id).cloned().expect("the head is a snapshot");
                let at = self.state.snapshots.all().position(|(other, _)| other == id).unwrap_or(0) as u32;
                self.push(SnapshotAction::DeleteSnapshot { id });
                self.push(SnapshotAction::KeepSnapshot {
                    id,
                    snapshot: kept,
                    head: false,
                });
                self.push(SnapshotAction::MoveSnapshot { id, to: at });
            }
        }
    }

    /// What no snapshot changes, once the strips it is about are there.
    fn recall_safes(&mut self, to: &ProjectState) {
        let will = &to.snapshots;
        let now = self.state.snapshots.clone();
        let gone = now
            .safes()
            .iter()
            .filter(|safe| will.safes().iter().all(|other| other.strip != safe.strip));
        for safe in gone {
            self.push(SnapshotAction::SetRecallSafe {
                strips: [safe.strip].into(),
                only: Default::default(),
            });
        }
        for safe in will.safes().iter().filter(|safe| !now.safes().contains(safe)) {
            self.push(SnapshotAction::SetRecallSafe {
                strips: [safe.strip].into(),
                only: safe.only.clone(),
            });
        }
    }

    fn items(&mut self, to: &ProjectState) {
        for item in to.items.all() {
            let Some(now) = self.state.items.get(item.id).cloned() else {
                self.push(ItemAction::AddItem { item: item.clone() });
                continue;
            };
            if now == *item {
                continue;
            }
            if without_takes(&now) == without_takes(item) {
                continue; // only its takes differ: `takes` does them
            }
            let edits = item_edits(&now, item);
            let done = |state: &ProjectState| state.items.get(item.id).map(without_takes) == Some(without_takes(item));
            if !self.attempt(edits, done) {
                self.attempt(
                    vec![
                        ItemAction::RemoveItem { id: item.id }.into(),
                        ItemAction::AddItem { item: item.clone() }.into(),
                    ],
                    |_| true,
                );
            }
        }
    }

    fn lanes(&mut self, owner: Owner, action: CompingAction) {
        self.push(LaneAction { owner, action });
    }

    fn lanes_attempt(&mut self, owner: Owner, actions: Vec<CompingAction>, done: impl Fn(&Comping) -> bool) -> bool {
        let actions = actions.into_iter().map(|action| LaneAction { owner, action }.into()).collect();
        self.attempt(actions, |state| done(&state.comping(owner)))
    }

    /// Every owner the target has comping for, or has now.
    fn owners(&self, to: &ProjectState, which: impl Fn(Owner) -> bool) -> Vec<Owner> {
        let mut owners: Vec<Owner> = to
            .compings
            .all()
            .iter()
            .chain(self.state.compings.all())
            .map(|owned| owned.owner)
            .filter(|owner| which(*owner) && to.has_owner(*owner) && self.state.has_owner(*owner))
            .collect();
        owners.sort();
        owners.dedup();
        owners
    }

    /// New lanes and renamed ones, comps made, edited or deleted, the
    /// record lane and what plays: everything but removing lanes, which
    /// waits until nothing sits on them.
    fn compings_grow(&mut self, to: &ProjectState, which: impl Fn(Owner) -> bool) {
        for owner in self.owners(to, which) {
            let want = to.comping(owner);
            let now = self.state.comping(owner);
            if now == want {
                continue;
            }
            for lane in want.lanes() {
                match now.lane(lane.id) {
                    None => self.lanes(
                        owner,
                        CompingAction::AddLane {
                            lane: lane.clone(),
                            at: None,
                        },
                    ),
                    Some(have) if have.name != lane.name => self.lanes(
                        owner,
                        CompingAction::RenameLane {
                            id: lane.id,
                            name: lane.name.clone(),
                        },
                    ),
                    Some(_) => {}
                }
            }
            for comp in now.comps().iter().filter(|comp| want.comp(comp.id).is_none()) {
                self.lanes(owner, CompingAction::DeleteComp { id: comp.id });
            }
            for comp in want.comps() {
                let comping = self.state.comping(owner);
                let made = |comping: &Comping| comping.comp(comp.id) == Some(comp);
                match comping.comp(comp.id).cloned() {
                    Some(have) if have == *comp => {}
                    Some(have) => {
                        if !self.lanes_attempt(owner, comp_edits(&comping, &have, comp), made) {
                            let mut again = vec![CompingAction::DeleteComp { id: comp.id }];
                            again.extend(building(comp));
                            self.lanes_attempt(owner, again, |_| true);
                        }
                    }
                    None => {
                        self.lanes_attempt(owner, building(comp), |_| true);
                    }
                }
            }
            if self.state.comping(owner).record_lane() != want.record_lane() {
                self.lanes(owner, CompingAction::SetRecordLane { lane: want.record_lane() });
            }
            self.choice(owner, &want);
        }
    }

    /// What `owner` plays: the target's choice, and its audition over it.
    fn choice(&mut self, owner: Owner, want: &Comping) {
        let now = self.state.comping(owner);
        if now.choice() == want.choice() && now.auditioned() == want.auditioned() {
            return;
        }
        // Choosing ends an audition: the target's comes after.
        if now.choice() != want.choice() || want.auditioned().is_none() {
            self.lanes(owner, choose(want.choice()));
        }
        if let Some(lane) = want.auditioned() {
            self.lanes(owner, CompingAction::AuditionLane { lane: Some(lane) });
        }
    }

    /// Lanes the target doesn't have removed, the rest put in its order;
    /// comps put in the target's order if edits left them in another.
    fn compings_shrink(&mut self, to: &ProjectState) {
        for owner in self.owners(to, |_| true) {
            let want = to.comping(owner);
            let gone: Vec<LaneId> = self
                .state
                .comping(owner)
                .lanes()
                .iter()
                .filter(|lane| want.lane(lane.id).is_none())
                .map(|lane| lane.id)
                .collect();
            for id in gone {
                self.lanes(owner, CompingAction::RemoveLane { id });
            }
            for (n, lane) in want.lanes().iter().enumerate() {
                if self.state.comping(owner).lane_index(lane.id) != Some(n) {
                    self.lanes(owner, CompingAction::MoveLane { id: lane.id, to: n as u32 });
                }
            }
            for (n, comp) in want.comps().iter().enumerate() {
                let at = self.state.comping(owner).comps().iter().position(|other| other.id == comp.id);
                if at.is_some_and(|at| at != n) {
                    self.lanes(owner, CompingAction::MoveComp { id: comp.id, to: n as u32 });
                }
            }
            let now = self.state.comping(owner);
            if now.comps() != want.comps() {
                // What edits didn't make exactly: made again, in order.
                let mut again: Vec<CompingAction> = now.comps().iter().map(|comp| CompingAction::DeleteComp { id: comp.id }).collect();
                again.extend(want.comps().iter().flat_map(building));
                if want.record_lane().is_some() {
                    again.push(CompingAction::SetRecordLane { lane: want.record_lane() });
                }
                self.lanes_attempt(owner, again, |_| true);
            }
            self.choice(owner, &want);
        }
    }

    /// Each item's takes: a gone one cleared, a new or changed one set
    /// (only its rating changed: rated).
    fn takes(&mut self, to: &ProjectState) {
        for item in to.items.all() {
            let Some(now) = self.state.items.get(item.id).cloned() else {
                continue;
            };
            if now.takes == item.takes {
                continue;
            }
            let id = item.id;
            let mut edits: Vec<ProjectAction> = Vec::new();
            for take in now.takes.iter().filter(|take| item.take(take.lane).is_none()) {
                edits.push(ItemAction::ClearTake { id, lane: take.lane }.into());
            }
            for take in &item.takes {
                match now.take(take.lane) {
                    Some(have) if have == take => {}
                    Some(have)
                        if Take {
                            rating: take.rating,
                            ..have.clone()
                        } == *take =>
                    {
                        edits.push(
                            ItemAction::RateTake {
                                id,
                                lane: take.lane,
                                rating: take.rating,
                            }
                            .into(),
                        )
                    }
                    Some(_) | None => edits.push(ItemAction::SetTake { id, take: take.clone() }.into()),
                }
            }
            // A locked item's takes are its content too: unlocked for them.
            if now.locked
                && edits
                    .iter()
                    .any(|edit| matches!(edit, ProjectAction::Item(edit) if edit.moves_or_reshapes().is_some()))
            {
                edits.insert(0, ItemAction::SetItemLock { id, locked: false }.into());
                edits.push(ItemAction::SetItemLock { id, locked: true }.into());
            }
            let done = |state: &ProjectState| state.items.get(id).map(|i| &i.takes) == Some(&item.takes);
            self.attempt(edits, done);
        }
    }

    /// The project's timebase and each track's.
    fn timebases(&mut self, to: &ProjectState) {
        if self.state.timebases.project != to.timebases.project {
            self.push(TimebaseAction::SetProjectTimebase {
                timebase: to.timebases.project,
            });
        }
        for track in to.tracks.all() {
            let will = to.timebases.track(track.id);
            if self.state.timebases.track(track.id) != will {
                self.push(TimebaseAction::SetTrackTimebase {
                    track: track.id,
                    timebase: will,
                });
            }
        }
    }

    /// Each edit group: gone ones removed, new ones added whole, a changed
    /// one by its own actions (name, tracks, link, preset, settings, note
    /// map, plan; each event and zone), added again whole where those don't
    /// make it exactly; then put in the target's order.
    fn editing(&mut self, to: &ProjectState) {
        use editing::{DetectPatch, EditingAction as E, Patch};
        let gone: Vec<_> = self
            .state
            .editing
            .groups()
            .iter()
            .map(|g| g.id)
            .filter(|id| to.editing.group(*id).is_none())
            .collect();
        for id in gone {
            self.push(E::RemoveEditGroup { id });
        }
        // Tracks leaving a group let go first: a track is in one group only,
        // and the group it goes to may come before.
        for group in to.editing.groups() {
            let Some(now) = self.state.editing.group(group.id).cloned() else {
                continue;
            };
            if now.tracks.iter().any(|t| !group.has(t.track)) {
                let kept = now.tracks.iter().filter(|t| group.has(t.track)).cloned().collect();
                self.push(E::SetGroupTracks {
                    id: group.id,
                    tracks: kept,
                });
            }
        }
        for group in to.editing.groups() {
            let id = group.id;
            let Some(now) = self.state.editing.group(id).cloned() else {
                self.push(E::AddEditGroup { group: group.clone() });
                continue;
            };
            if now == *group {
                continue;
            }
            let mut edits: Vec<E> = Vec::new();
            if now.name != group.name {
                edits.push(E::RenameEditGroup {
                    id,
                    name: group.name.clone(),
                });
            }
            if now.tracks != group.tracks {
                let lanes_only = now.tracks.len() == group.tracks.len()
                    && now.tracks.iter().zip(&group.tracks).all(|(a, b)| {
                        editing::GroupTrack {
                            lanes: b.lanes,
                            kind: b.kind,
                            ..a.clone()
                        } == *b
                    });
                if lanes_only {
                    for (a, b) in now.tracks.iter().zip(&group.tracks).filter(|(a, b)| a.lanes != b.lanes) {
                        edits.push(E::SetTrackLanes {
                            id,
                            track: a.track,
                            lanes: b.lanes,
                        });
                    }
                    for (a, b) in now.tracks.iter().zip(&group.tracks).filter(|(a, b)| a.kind != b.kind) {
                        edits.push(E::SetTrackKind {
                            id,
                            track: a.track,
                            kind: b.kind,
                        });
                    }
                } else {
                    edits.push(E::SetGroupTracks {
                        id,
                        tracks: group.tracks.clone(),
                    });
                }
            }
            if now.linked != group.linked {
                edits.push(E::LinkGroup { id, slot: group.linked });
            }
            if now.preset != group.preset {
                edits.push(E::SetPreset {
                    id,
                    preset: group.preset.clone(),
                });
            }
            if now.settings != group.settings {
                // Every field, as a patch (a field the target clears isn't one a
                // patch can clear: then the group is added again whole).
                let patch: Patch =
                    serde_json::from_value(serde_json::to_value(&group.settings).expect("settings serialize")).unwrap_or_default();
                edits.push(E::SetSettings { id, patch, reset: false });
            }
            if now.detect != group.detect {
                let patch: DetectPatch =
                    serde_json::from_value(serde_json::to_value(group.detect).expect("settings serialize")).unwrap_or_default();
                edits.push(E::SetDetectSettings {
                    id,
                    patch,
                    classes: Vec::new(),
                    reset: false,
                });
            }
            let classes = group
                .class_detect
                .keys()
                .chain(now.class_detect.keys().filter(|class| !group.class_detect.contains_key(*class)));
            for class in classes.filter(|class| now.class_detect.get(*class) != group.class_detect.get(*class)) {
                let patch = group.class_detect.get(class).copied().unwrap_or_default();
                edits.push(E::SetDetectSettings {
                    id,
                    patch,
                    classes: alloc::vec![class.clone()],
                    reset: true,
                });
            }
            if now.note_map != group.note_map {
                let mut set: alloc_map::BTreeMap<editing::ClassLabel, u8> = group
                    .note_map
                    .iter()
                    .filter(|(class, note)| now.note_map.get(*class) != Some(*note))
                    .map(|(class, note)| (class.clone(), *note))
                    .collect();
                set.extend(
                    now.note_map
                        .keys()
                        .filter(|class| !group.note_map.contains_key(*class))
                        .map(|class| (class.clone(), 0)),
                );
                edits.push(E::SetNoteMap { id, set, clear: false });
            }
            if now.plan != group.plan {
                edits.push(E::SetPlan {
                    id,
                    steps: group.plan.clone(),
                });
            }
            let (had, kept) = (&now.accepted, &group.accepted);
            let gone: Vec<editing::Accepted> = had.iter().filter(|place| !kept.contains(place)).copied().collect();
            if !gone.is_empty() {
                edits.push(E::AcceptPlaces {
                    id,
                    places: gone,
                    again: true,
                });
            }
            let new: Vec<editing::Accepted> = kept.iter().filter(|place| !had.contains(place)).copied().collect();
            if !new.is_empty() {
                edits.push(E::AcceptPlaces {
                    id,
                    places: new,
                    again: false,
                });
            }
            // Events: the gone ones in one removal, each changed one by its
            // move, mark and placing, new ones added.
            let gone: Vec<editing::EventId> = now
                .events
                .iter()
                .filter(|e| group.event(&e.id).is_none())
                .map(|e| e.id.clone())
                .collect();
            let mut again: Vec<editing::EventId> = Vec::new();
            let mut placed = alloc_map::BTreeMap::new();
            for event in &group.events {
                let Some(was) = now.event(&event.id) else { continue };
                if was == event {
                    continue;
                }
                if was.at != event.at {
                    edits.push(E::MoveEvent {
                        id,
                        event: event.id.clone(),
                        to: editing::Shift::To { seconds: event.at },
                    });
                }
                let mut mark = editing::EventMark::default();
                let moved = was.at != event.at;
                let origin = if moved { editing::Origin::Manual } else { was.origin };
                if origin != event.origin {
                    mark.approve = Some(event.origin == editing::Origin::Approved);
                }
                for (flag, into) in [(editing::Flag::Ghost, &mut mark.ghost), (editing::Flag::Bleed, &mut mark.bleed)] {
                    if was.flags.contains(&flag) != event.flags.contains(&flag) {
                        *into = Some(event.flags.contains(&flag));
                    }
                }
                if was.velocity != event.velocity {
                    (mark.velocity, mark.measured) = (event.velocity, event.velocity.is_none());
                }
                if was.note != event.note {
                    mark.note = Some(event.note.clone());
                }
                if was.ride != event.ride {
                    match &event.ride {
                        Some(ride) => mark.ride = Some(ride.clone()),
                        None => mark.no_ride = true,
                    }
                }
                if mark != editing::EventMark::default() {
                    edits.push(E::MarkEvents {
                        id,
                        ids: alloc::vec![event.id.clone()],
                        mark,
                    });
                }
                if was.placed != event.placed {
                    placed.insert(event.id.clone(), event.placed);
                }
                // What no action sets (its class, take, peak, confidence…):
                // the event removed and added again.
                let reachable = editing::Event {
                    at: event.at,
                    origin: event.origin,
                    flags: event.flags.clone(),
                    note: event.note.clone(),
                    ride: event.ride.clone(),
                    placed: event.placed,
                    velocity: event.velocity,
                    ..was.clone()
                };
                if reachable != *event {
                    again.push(event.id.clone());
                }
            }
            if !placed.is_empty() {
                edits.push(E::SetPlaced { id, placed });
            }
            let mut removed = gone;
            removed.extend(again.iter().cloned());
            if !removed.is_empty() {
                // Removed first, so a re-added event isn't marked before it's back.
                edits.insert(0, E::RemoveEditEvents { id, ids: removed });
            }
            for event in group.events.iter().filter(|e| now.event(&e.id).is_none() || again.contains(&e.id)) {
                edits.push(E::AddEvent { id, event: event.clone() });
            }
            for zone in now.zones.iter().filter(|z| group.zone(z.id).is_none()) {
                edits.push(E::RemoveZone { id, zone: zone.id });
            }
            for zone in &group.zones {
                match now.zone(zone.id) {
                    None => edits.push(E::AddZone { id, zone: zone.clone() }),
                    Some(was) if was == zone => {}
                    Some(was) => {
                        // Always said: a change makes a zone a hand's.
                        let mut change = editing::ZoneChange {
                            origin: Some(zone.origin),
                            ..editing::ZoneChange::default()
                        };
                        if was.kind != zone.kind {
                            change.kind = Some(zone.kind);
                        }
                        if was.start != zone.start {
                            change.start = Some(zone.start);
                        }
                        if was.end != zone.end {
                            change.end = Some(zone.end);
                        }
                        if was.note != zone.note {
                            change.note = Some(zone.note.clone());
                        }
                        if was.grid != zone.grid {
                            change.grid = Some(zone.grid);
                        }
                        edits.push(E::EditZone { id, zone: zone.id, change });
                    }
                }
            }
            let edits: Vec<ProjectAction> = edits.into_iter().map(ProjectAction::from).collect();
            if !self.attempt(edits, |state| state.editing.group(id) == Some(group)) {
                self.attempt(
                    alloc::vec![E::RemoveEditGroup { id }.into(), E::AddEditGroup { group: group.clone() }.into()],
                    |_| true,
                );
            }
        }
        // In the target's order: from the first out of place, added again.
        let order: Vec<_> = to.editing.groups().iter().map(|g| g.id).collect();
        let now: Vec<_> = self.state.editing.groups().iter().map(|g| g.id).collect();
        if let Some(first) = order.iter().zip(&now).position(|(a, b)| a != b) {
            for group in &to.editing.groups()[first..] {
                self.push(E::RemoveEditGroup { id: group.id });
                self.push(E::AddEditGroup { group: group.clone() });
            }
        }
    }

    fn tempo(&mut self, to: &TempoMap) {
        if self.state.tempo == *to {
            return;
        }
        let now = self.state.tempo.clone();
        let mut edits: Vec<ProjectAction> = Vec::new();
        if now.bpm != to.bpm {
            edits.push(TempoAction::SetSongTempo { bpm: to.bpm }.into());
        }
        if now.signature != to.signature {
            edits.push(TempoAction::SetSongSignature { signature: to.signature }.into());
        }
        let (was, will) = (now.points(), to.points());
        if was.len() == will.len() && was.iter().zip(will).all(|(a, b)| a.at == b.at) {
            for (index, (a, b)) in was.iter().zip(will).enumerate() {
                let index = index as u32;
                if a.bpm != b.bpm {
                    edits.push(TempoAction::SetPointTempo { index, bpm: b.bpm }.into());
                }
                if a.signature != b.signature {
                    edits.push(
                        TempoAction::SetPointSignature {
                            index,
                            signature: b.signature,
                        }
                        .into(),
                    );
                }
                if a.shape != b.shape || a.tension != b.tension {
                    edits.push(
                        TempoAction::SetPointShape {
                            index,
                            shape: b.shape,
                            tension: b.tension,
                        }
                        .into(),
                    );
                }
            }
        }
        if !self.attempt(edits, |state| state.tempo == *to) {
            self.push(TempoAction::ReplaceTempoMap {
                bpm: to.bpm,
                signature: to.signature,
                points: to.points().to_vec(),
            });
        }
    }

    fn marks(&mut self, to: &ProjectState) {
        for marker in to.marks.markers() {
            match self.state.marks.marker(marker.id).cloned() {
                None => self.push(MarkerAction::AddMarker { marker: marker.clone() }),
                Some(now) if now == *marker => {}
                Some(now) => {
                    if !self.attempt(marker_edits(&now, marker), |state| state.marks.marker(marker.id) == Some(marker)) {
                        self.attempt(
                            vec![
                                MarkerAction::RemoveMarker { id: marker.id }.into(),
                                MarkerAction::AddMarker { marker: marker.clone() }.into(),
                            ],
                            |_| true,
                        );
                    }
                }
            }
        }
        for region in to.marks.regions() {
            match self.state.marks.region(region.id).cloned() {
                None => self.push(MarkerAction::AddRegion { region: region.clone() }),
                Some(now) if now == *region => {}
                Some(now) => {
                    if !self.attempt(region_edits(&now, region), |state| state.marks.region(region.id) == Some(region)) {
                        self.attempt(
                            vec![
                                MarkerAction::RemoveRegion { id: region.id }.into(),
                                MarkerAction::AddRegion { region: region.clone() }.into(),
                            ],
                            |_| true,
                        );
                    }
                }
            }
        }
        let (now, will) = (self.state.marks.lanes().to_vec(), to.marks.lanes());
        for lane in (0..now.len().max(will.len())).rev() {
            let name = will.get(lane).cloned().unwrap_or_default();
            if now.get(lane).cloned().unwrap_or_default() != name {
                self.push(MarkerAction::NameRulerLane { lane: lane as u32, name });
            }
        }
    }

    /// The players' own tracks let go while the ways out change, where any
    /// do: a step on the way may pass by the house.
    fn ears_open(&mut self, to: &ProjectState) {
        let folders = |state: &ProjectState| -> Vec<_> { state.tracks.all().iter().map(|track| (track.id, track.parent)).collect() };
        if self.state.routing == to.routing && folders(&self.state) == folders(to) {
            return;
        }
        for track in self.state.routing.ears().tracks.clone() {
            self.push(RoutingAction::SetEarsOnly { track, on: false });
        }
    }

    /// Who hears which output, then the players' own tracks.
    fn ears(&mut self, to: &ProjectState) {
        use routing::Audience;
        let (now, wanted) = (self.state.routing.ears().clone(), to.routing.ears());
        if now.outputs != wanted.outputs {
            let runs = now.outputs.iter().map(|outputs| (*outputs, Audience::House));
            for (outputs, audience) in runs.chain(wanted.outputs.iter().map(|outputs| (*outputs, Audience::Ears))) {
                self.push(RoutingAction::SetOutputAudience { outputs, audience });
            }
        }
        for track in wanted.tracks.iter().filter(|track| !now.tracks.contains(track)) {
            self.push(RoutingAction::SetEarsOnly { track: *track, on: true });
        }
    }

    fn sends(&mut self, to: &ProjectState) {
        for send in to.routing.sends() {
            let Some(now) = self.state.routing.send(send.id).cloned() else {
                self.push(RoutingAction::AddSend { send: send.clone() });
                continue;
            };
            if now == *send {
                continue;
            }
            let edits = send_edits(&now, send);
            let done = |state: &ProjectState| state.routing.send(send.id) == Some(send);
            if !self.attempt(edits, done) {
                self.attempt(
                    vec![
                        RoutingAction::RemoveSend { id: send.id }.into(),
                        RoutingAction::AddSend { send: send.clone() }.into(),
                    ],
                    |_| true,
                );
            }
        }
    }

    /// An `fx-chain` edit, run as the chain change it is on the project
    /// as it is by then.
    fn fx(&mut self, action: FxAction) {
        if let Some(actions) = as_chain_changes(&self.state, vec![action]) {
            for action in actions {
                self.push(action);
            }
        }
    }

    /// Slot by slot where a chain is slots on both sides (one plain layer
    /// the slots hold whole): one text edit, one action. Any other chain
    /// changed is replaced whole: emptied first (so its blocks can go
    /// elsewhere), set last.
    fn effects(&mut self, to: &ProjectState) {
        let whole = whole_chains(&self.state, to);
        let replaced: Vec<_> = whole
            .iter()
            .copied()
            .filter(|owner| self.state.effects.chain(*owner) != to.effects.chain(*owner))
            .collect();
        // Emptied first when it goes, or holds a block the target has on
        // another owner.
        let elsewhere = |owner: effect_chains::Owner, chain: &signal::Chain| {
            chain.lanes.iter().flat_map(|layer| layer.blocks.iter()).any(|block| {
                block
                    .id
                    .parse()
                    .ok()
                    .and_then(|id| to.effects.block(id))
                    .is_some_and(|(other, ..)| other != owner)
            })
        };
        for owner in &replaced {
            let emptied = self
                .state
                .effects
                .chain(*owner)
                .is_some_and(|chain| to.effects.chain(*owner).is_none() || elsewhere(*owner, chain));
            if emptied {
                self.push(effect_chains::EffectsAction {
                    owner: *owner,
                    action: signal::ChainAction::ReplaceChain {
                        chain: effect_chains::new_chain(*owner),
                    },
                });
            }
        }
        let to_flat = flat(to);
        for chains in to_flat.chains().iter().filter(|chains| !whole.contains(&chains.chain)) {
            for (at, slot) in chains.slots.iter().enumerate() {
                let place = |state: &ProjectState| flat(state).slots(chains.chain).iter().position(|s| s.id == slot.id);
                let Some((chain, now)) = flat(&self.state).slot(slot.id).map(|(c, s)| (c, s.clone())) else {
                    self.fx(FxAction::AddEffect {
                        chain: chains.chain,
                        slot: slot.clone(),
                        at: Some(at as u32),
                    });
                    continue;
                };
                if chain == chains.chain && now == *slot && place(&self.state) == Some(at) {
                    continue;
                }
                let mut edits: Vec<FxAction> = Vec::new();
                if chain != chains.chain || place(&self.state) != Some(at) {
                    edits.push(FxAction::MoveEffect {
                        id: slot.id,
                        to: at as u32,
                        chain: (chain != chains.chain).then_some(chains.chain),
                    });
                }
                edits.extend(slot_edits(&now, slot));
                let done = |state: &ProjectState| flat(state).slot(slot.id) == Some((chains.chain, slot)) && place(state) == Some(at);
                let edited = as_chain_changes(&self.state, edits).is_some_and(|edits| self.attempt(edits, done));
                if !edited {
                    let again = vec![
                        FxAction::RemoveEffect { id: slot.id },
                        FxAction::AddEffect {
                            chain: chains.chain,
                            slot: slot.clone(),
                            at: Some(at as u32),
                        },
                    ];
                    if let Some(again) = as_chain_changes(&self.state, again) {
                        self.attempt(again, |_| true);
                    }
                }
            }
        }
        // Twice, and all of them: a block that leaves its chain on the way
        // leaves the macros of its folder too.
        for owner in whole.iter().chain(&whole).copied() {
            let is_so = self.state.effects.chain(owner) == to.effects.chain(owner);
            if let Some(chain) = to.effects.chain(owner).filter(|_| !is_so) {
                self.push(effect_chains::EffectsAction {
                    owner,
                    action: signal::ChainAction::ReplaceChain { chain: chain.clone() },
                });
            }
        }
    }

    fn automation_modes(&mut self, to: &ProjectState) {
        if self.state.automation.leave_points != to.automation.leave_points {
            self.push(AutomationAction::SetAutomationFollowsItems {
                on: !to.automation.leave_points,
            });
        }
        let owners: Vec<_> = self
            .state
            .automation
            .modes()
            .iter()
            .chain(to.automation.modes().iter())
            .map(|owned| owned.owner)
            .collect();
        for owner in owners {
            let mode = to.automation.mode_of(owner);
            if self.state.automation.mode_of(owner) != mode {
                self.push(AutomationAction::SetTrackMode { owner, mode });
            }
        }
    }

    fn envelopes(&mut self, to: &ProjectState) {
        // Retargets first, in waves: each onto a parameter free by then.
        loop {
            let mut moved = false;
            for envelope in to.automation.envelopes() {
                let free = self.state.automation.on(&envelope.target).is_none();
                let changes = self
                    .state
                    .automation
                    .get(envelope.id)
                    .is_some_and(|now| now.target != envelope.target);
                if changes && free {
                    let retarget = AutomationAction::RemapEnvelope {
                        id: envelope.id,
                        to: envelope.target.clone(),
                    };
                    moved |= self.attempt(vec![retarget.into()], |_| true);
                }
            }
            if !moved {
                break;
            }
        }
        // What's left moves round a cycle (two swapping parameters): out of
        // the way, added again below.
        let cycling: Vec<_> = to
            .automation
            .envelopes()
            .iter()
            .filter(|envelope| {
                self.state
                    .automation
                    .get(envelope.id)
                    .is_some_and(|now| now.target != envelope.target)
            })
            .map(|envelope| envelope.id)
            .collect();
        for id in cycling {
            self.push(AutomationAction::RemoveEnvelope { id });
        }
        for envelope in to.automation.envelopes() {
            let Some(now) = self.state.automation.get(envelope.id).cloned() else {
                self.push(AutomationAction::AddEnvelope {
                    envelope: envelope.clone(),
                });
                continue;
            };
            if now == *envelope {
                continue;
            }
            let done = |state: &ProjectState| state.automation.get(envelope.id) == Some(envelope);
            if !self.attempt(envelope_edits(&now, envelope, &to.tempo), done) {
                self.attempt(
                    vec![
                        AutomationAction::RemoveEnvelope { id: envelope.id }.into(),
                        AutomationAction::AddEnvelope {
                            envelope: envelope.clone(),
                        }
                        .into(),
                    ],
                    |_| true,
                );
            }
        }
    }
}

/// A group's edits: its name, whether it gangs, what it links, and each
/// member added, removed or given its role (in every family, then where
/// it differs, then its modifiers).
fn group_edits(id: GroupId, now: &Group, to: &Group) -> Vec<ProjectAction> {
    let mut edits: Vec<GroupAction> = Vec::new();
    if now.name != to.name {
        edits.push(GroupAction::RenameGroup { id, name: to.name.clone() });
    }
    if now.enabled != to.enabled {
        edits.push(GroupAction::SetGroupEnabled { id, enabled: to.enabled });
    }
    if now.linked != to.linked {
        edits.push(GroupAction::SetLinked {
            id,
            linked: to.linked.clone(),
        });
    }
    for track in now.members.keys().filter(|track| !to.members.contains_key(*track)) {
        edits.push(GroupAction::RemoveMember { id, track: *track });
    }
    for (track, member) in &to.members {
        let have = now.members.get(track);
        if have == Some(member) {
            continue;
        }
        match have {
            None => edits.push(GroupAction::AddMember {
                id,
                track: *track,
                role: member.role,
            }),
            Some(have) if have.role != member.role => edits.push(GroupAction::SetMemberRole {
                id,
                track: *track,
                family: None,
                role: Some(member.role),
            }),
            Some(_) => {}
        }
        for (family, role) in &member.except {
            edits.push(GroupAction::SetMemberRole {
                id,
                track: *track,
                family: Some(*family),
                role: *role,
            });
        }
        let had = have.map(|have| have.modifiers.clone()).unwrap_or_default();
        for modifier in member.modifiers.symmetric_difference(&had) {
            edits.push(GroupAction::SetModifier {
                id,
                track: *track,
                modifier: *modifier,
                on: member.modifiers.contains(modifier),
            });
        }
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

/// A comp made from nothing: created, then each area.
fn building(comp: &Comp) -> Vec<CompingAction> {
    let mut actions = vec![CompingAction::CreateComp {
        id: comp.id,
        name: comp.name.clone(),
    }];
    actions.extend(comp.laying());
    actions
}

/// An item as `items` compares it: its takes are `takes`' to edit.
fn without_takes(item: &Item) -> Item {
    Item {
        takes: Vec::new(),
        ..item.clone()
    }
}

/// The comping action that makes `choice` what plays.
pub(crate) fn choose(choice: Option<Choice>) -> CompingAction {
    match choice {
        Some(Choice::Lane(lane)) => CompingAction::PlayLane { lane },
        Some(Choice::Comp(id)) => CompingAction::SetActiveComp { id: Some(id) },
        None => CompingAction::SetActiveComp { id: None },
    }
}

/// The actions taking a comp from `now` to `to`, each worked out on the
/// comping as the ones before leave it (an edge shared with a neighbour
/// moves the neighbour's too).
fn comp_edits(comping: &Comping, now: &Comp, to: &Comp) -> Vec<CompingAction> {
    let id = to.id;
    let mut sim = comping.clone();
    let mut edits = Vec::new();
    let mut step = |action: CompingAction, sim: &mut Comping| {
        if let Ok(next) = sim.apply(&action) {
            *sim = next;
            edits.push(action);
        }
    };
    if now.name != to.name {
        step(CompingAction::RenameComp { id, name: to.name.clone() }, &mut sim);
    }
    if now.areas.len() == to.areas.len() {
        for (n, want) in to.areas.iter().enumerate() {
            let index = n as u32;
            let Some(have) = sim.comp(id).and_then(|comp| comp.areas.get(n)).copied() else {
                break;
            };
            let start = (have.start != want.start).then_some(CompingAction::MoveCompAreaEdge {
                comp: id,
                index,
                edge: Edge::Start,
                to: want.start,
            });
            let end = (have.end != want.end).then_some(CompingAction::MoveCompAreaEdge {
                comp: id,
                index,
                edge: Edge::End,
                to: want.end,
            });
            // Whichever keeps the area from turning inside out first.
            let order = if want.start >= have.end { [end, start] } else { [start, end] };
            for action in order.into_iter().flatten() {
                step(action, &mut sim);
            }
            if have.lane != want.lane {
                step(
                    CompingAction::SetCompAreaLane {
                        comp: id,
                        index,
                        lane: want.lane,
                    },
                    &mut sim,
                );
            }
            let have = sim.comp(id).and_then(|comp| comp.areas.get(n)).copied().unwrap_or(have);
            if have.fade_in != want.fade_in || have.fade_out != want.fade_out {
                step(
                    CompingAction::SetCompAreaFades {
                        comp: id,
                        index,
                        fade_in: want.fade_in,
                        fade_out: want.fade_out,
                    },
                    &mut sim,
                );
            }
        }
    } else {
        step(CompingAction::ClearComp { id }, &mut sim);
        for action in to.laying() {
            step(action, &mut sim);
        }
    }
    edits
}

/// An item's edits: its rate (which scales its length and fades), its
/// content's start and its length (a trim), where it is, its fades, mute
/// and data.
fn item_edits(now: &Item, to: &Item) -> Vec<ProjectAction> {
    let id = to.id;
    let mut edits: Vec<ItemAction> = Vec::new();
    if now.kind != to.kind {
        return Vec::new(); // never the same item: removed and added
    }
    // A locked item moves for nobody: unlocked for the edits, locked again after.
    if now.locked {
        edits.push(ItemAction::SetItemLock { id, locked: false });
    }
    // The item as each of these leaves it: a cut moves more than its edges.
    let mut cut = now.clone();
    if now.rate != to.rate {
        edits.push(ItemAction::SetRate { id, rate: to.rate });
        cut.length *= now.rate / to.rate;
        cut.snap_offset *= now.rate / to.rate;
        cut.rate = to.rate;
    }
    // Shorter than its fades were: they go first and come back after, or the
    // cut would be refused.
    let unfaded = cut.length != to.length && (now.fade_in.seconds + now.fade_out.seconds) * (now.rate / to.rate) > to.length * (1.0 - 1e-9);
    if unfaded {
        edits.push(ItemAction::SetFades {
            id,
            fade_in: 0.0,
            fade_out: 0.0,
        });
    }
    let placed = now.track == to.track && now.position == to.position && cut.length == to.length;
    let in_beats = now.ruler == Ruler::Project && !now.backwards();
    if in_beats {
        // Counted in beats: a move or a cut sets where it starts in its
        // content by the tempo there, so that is said last.
        if (now.track, now.position) != (to.track, to.position) {
            edits.push(ItemAction::MoveItem {
                id,
                track: to.track,
                position: to.position,
            });
            cut.position = to.position;
        }
        if cut.length != to.length {
            let (start, end) = (to.position, to.position + to.length);
            edits.push(ItemAction::TrimItem { id, start, end });
            cut.cut_to(start, end);
        }
        if now.offset != to.offset || (!placed && to.offset != 0.0) {
            edits.push(ItemAction::SetItemOffset { id, offset: to.offset });
        }
    } else if placed && now.offset != to.offset {
        // Only where its content starts: slipped under it.
        edits.push(ItemAction::SetItemOffset { id, offset: to.offset });
    } else if now.offset != to.offset || cut.length != to.length {
        // The edge its content starts at moves by as much as the content does.
        let by = (to.offset - now.offset) / to.rate;
        let start = if cut.backwards() {
            cut.end() - by - to.length
        } else {
            now.position + by
        };
        // Pulled out before the song's start: moved out of the way first.
        let start = if start < 0.0 {
            cut.position -= start;
            edits.push(ItemAction::MoveItem {
                id,
                track: now.track,
                position: cut.position,
            });
            0.0
        } else {
            start
        };
        let end = start + to.length;
        edits.push(ItemAction::TrimItem { id, start, end });
        cut.cut_to(start, end);
    }
    if (now.track != to.track && !in_beats) || cut.position != to.position {
        edits.push(ItemAction::MoveItem {
            id,
            track: to.track,
            position: to.position,
        });
    }
    if now.fade_in.seconds != to.fade_in.seconds || now.fade_out.seconds != to.fade_out.seconds || now.rate != to.rate || unfaded {
        edits.push(ItemAction::SetFades {
            id,
            fade_in: to.fade_in.seconds,
            fade_out: to.fade_out.seconds,
        });
    }
    for (end, was, will) in [(FadeEnd::In, now.fade_in, to.fade_in), (FadeEnd::Out, now.fade_out, to.fade_out)] {
        if (was.shape, was.curve) != (will.shape, will.curve) {
            edits.push(ItemAction::SetFadeShape {
                id,
                end,
                shape: will.shape,
                curve: will.curve,
            });
        }
    }
    if now.muted != to.muted {
        edits.push(ItemAction::SetItemMute { id, muted: to.muted });
    }
    if now.data != to.data {
        edits.push(ItemAction::SetItemData { id, data: to.data.clone() });
    }
    if now.lane != to.lane {
        edits.push(ItemAction::SetItemLane { id, lane: to.lane });
    }
    if now.timebase != to.timebase {
        edits.push(ItemAction::SetItemTimebase { id, timebase: to.timebase });
    }
    if now.ruler != to.ruler {
        edits.push(ItemAction::SetItemRuler { id, ruler: to.ruler });
    }
    if cut.snap_offset != to.snap_offset {
        edits.push(ItemAction::SetSnapOffset {
            id,
            seconds: to.snap_offset,
        });
    }
    if now.group != to.group {
        edits.push(ItemAction::SetItemGroup { id, group: to.group });
    }
    if now.loop_source != to.loop_source {
        edits.push(ItemAction::SetLoopSource {
            id,
            looped: to.loop_source,
        });
    }
    if now.reversed != to.reversed {
        edits.push(ItemAction::SetReverse { id, reversed: to.reversed });
    }
    if now.pitch != to.pitch {
        edits.push(ItemAction::SetPitch { id, semitones: to.pitch });
    }
    if now.preserve_pitch != to.preserve_pitch {
        edits.push(ItemAction::SetPreservePitch {
            id,
            preserve: to.preserve_pitch,
        });
    }
    if now.stretch_markers != to.stretch_markers {
        if now.stretch_markers.len() == to.stretch_markers.len() {
            for (index, (was, will)) in now.stretch_markers.iter().zip(&to.stretch_markers).enumerate() {
                if was != will {
                    edits.push(ItemAction::SetStretchMarker {
                        id,
                        index: index as u32,
                        marker: *will,
                    });
                }
            }
        } else {
            edits.extend(
                (0..now.stretch_markers.len())
                    .rev()
                    .map(|index| ItemAction::RemoveStretchMarker { id, index: index as u32 }),
            );
            edits.extend(
                to.stretch_markers
                    .iter()
                    .map(|marker| ItemAction::AddStretchMarker { id, marker: *marker }),
            );
        }
    }
    if now.color != to.color {
        edits.push(ItemAction::SetItemColor { id, color: to.color });
    }
    if now.name != to.name {
        edits.push(ItemAction::RenameItem { id, name: to.name.clone() });
    }
    if now.notes != to.notes {
        edits.push(ItemAction::SetItemNotes {
            id,
            notes: to.notes.clone(),
        });
    }
    if to.locked {
        edits.push(ItemAction::SetItemLock { id, locked: true });
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

fn marker_edits(now: &Marker, to: &Marker) -> Vec<ProjectAction> {
    let id = to.id;
    let mut edits: Vec<MarkerAction> = Vec::new();
    if now.number != to.number {
        edits.push(MarkerAction::SetMarkerNumber { id, number: to.number });
    }
    if now.at != to.at {
        edits.push(MarkerAction::MoveMarker { id, at: to.at });
    }
    if now.name != to.name {
        edits.push(MarkerAction::RenameMarker { id, name: to.name.clone() });
    }
    if now.color != to.color {
        edits.push(MarkerAction::SetMarkerColor { id, color: to.color });
    }
    if now.lane != to.lane {
        edits.push(MarkerAction::SetMarkerLane { id, lane: to.lane });
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

fn region_edits(now: &Region, to: &Region) -> Vec<ProjectAction> {
    let id = to.id;
    let mut edits: Vec<MarkerAction> = Vec::new();
    if now.number != to.number {
        edits.push(MarkerAction::SetRegionNumber { id, number: to.number });
    }
    if now.start != to.start || now.end != to.end {
        edits.push(MarkerAction::SetRegionBounds {
            id,
            start: to.start,
            end: to.end,
        });
    }
    if now.name != to.name {
        edits.push(MarkerAction::RenameRegion { id, name: to.name.clone() });
    }
    if now.color != to.color {
        edits.push(MarkerAction::SetRegionColor { id, color: to.color });
    }
    if now.lane != to.lane {
        edits.push(MarkerAction::SetRegionLane { id, lane: to.lane });
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

/// Where a send goes, without its channels: a send to a different place is a different send.
fn same_place(a: &Destination, b: &Destination) -> bool {
    match (a, b) {
        (Destination::Track { track: a, .. }, Destination::Track { track: b, .. }) => a == b,
        (Destination::Hardware { .. }, Destination::Hardware { .. }) => true,
        (Destination::Track { .. }, Destination::Hardware { .. }) | (Destination::Hardware { .. }, Destination::Track { .. }) => false,
    }
}

fn destination_channels(to: &Destination) -> routing::Channels {
    match to {
        Destination::Track { channels, .. } => *channels,
        Destination::Hardware { outputs } => *outputs,
    }
}

fn send_edits(now: &Send, to: &Send) -> Vec<ProjectAction> {
    let id = to.id;
    let mut edits: Vec<RoutingAction> = Vec::new();
    if now.from != to.from || !same_place(&now.to, &to.to) {
        edits.push(RoutingAction::SetSendRoute {
            id,
            from: to.from,
            to: to.to,
        });
    }
    if now.gain != to.gain {
        edits.push(RoutingAction::SetSendLevel { id, gain: to.gain });
    }
    if now.pan != to.pan {
        edits.push(RoutingAction::SetSendPan { id, pan: to.pan });
    }
    if now.muted != to.muted {
        edits.push(RoutingAction::SetSendMute { id, muted: to.muted });
    }
    if now.mono != to.mono {
        edits.push(RoutingAction::SetSendMono { id, mono: to.mono });
    }
    if now.inverted != to.inverted {
        edits.push(RoutingAction::SetSendPolarity { id, inverted: to.inverted });
    }
    if now.tap != to.tap {
        edits.push(RoutingAction::SetSendTap { id, tap: to.tap });
    }
    if let Some(output) = routing::said_output(now.output, to.output) {
        edits.push(RoutingAction::SetSendOutput { id, output });
    }
    if now.audio != to.audio || now.to != to.to {
        edits.push(RoutingAction::SetSendChannels {
            id,
            audio: to.audio,
            to: Some(destination_channels(&to.to)),
        });
    }
    if now.midi != to.midi {
        edits.push(RoutingAction::SetSendMidi { id, midi: to.midi });
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

/// A slot's edits, after any move: a different effect or state first
/// (each clears the parameters), then name, bypass, offline, wet, and
/// every parameter the target sets differently.
fn slot_edits(now: &Slot, to: &Slot) -> Vec<FxAction> {
    let id = to.id;
    let mut edits: Vec<FxAction> = Vec::new();
    let mut params = now.params.clone();
    if now.effect != to.effect {
        edits.push(FxAction::ReplaceEffect {
            id,
            effect: to.effect.clone(),
            name: to.name.clone(),
            state: to.state.clone(),
        });
        params.clear();
    } else if now.state != to.state {
        edits.push(FxAction::SetEffectState {
            id,
            state: to.state.clone(),
        });
        params.clear();
    }
    if now.name != to.name && now.effect == to.effect {
        edits.push(FxAction::RenameEffect { id, name: to.name.clone() });
    }
    if now.enabled != to.enabled {
        edits.push(FxAction::SetEffectEnabled { id, enabled: to.enabled });
    }
    if now.offline != to.offline {
        edits.push(FxAction::SetEffectOffline { id, offline: to.offline });
    }
    if now.wet != to.wet {
        edits.push(FxAction::SetEffectWet { id, wet: to.wet });
    }
    for param in &to.params {
        if !params.contains(param) {
            edits.push(FxAction::SetParameter {
                id,
                index: param.index,
                value: param.value,
            });
        }
    }
    for param in params
        .iter()
        .filter(|param| !to.params.iter().any(|kept| kept.index == param.index))
    {
        edits.push(FxAction::RemoveParameter { id, index: param.index });
    }
    edits
}

/// The owners whose chain isn't slots on one side or the other (more than
/// one plain layer, or what a slot doesn't hold): diffed whole.
fn whole_chains(from: &ProjectState, to: &ProjectState) -> alloc_map::BTreeSet<effect_chains::Owner> {
    let not_slots = |state: &ProjectState| {
        state
            .effects
            .chains()
            .iter()
            .filter(|owned| effect_chains::slots::exact_slots(owned.owner, &owned.chain).is_none())
            .map(|owned| owned.owner)
            .collect::<Vec<_>>()
    };
    not_slots(from).into_iter().chain(not_slots(to)).collect()
}

/// The flat chains of `state`, seen as slots.
fn flat(state: &ProjectState) -> effect_chains::slots::FlatView {
    effect_chains::slots::flat_view(&state.effects)
}

/// Slot edits as the chain changes they are, each mapped on the
/// project the ones before it leave; none when one doesn't map or isn't
/// allowed.
fn as_chain_changes(state: &ProjectState, actions: Vec<FxAction>) -> Option<Vec<ProjectAction>> {
    let mut state = state.clone();
    let mut out = Vec::with_capacity(actions.len());
    for action in &actions {
        let change: ProjectAction = match effect_chains::slots::effects_change(&state.effects, action).ok()? {
            effect_chains::slots::Mapped::Edit(edit) => edit.into(),
            effect_chains::slots::Mapped::Move(moved) => moved.into(),
        };
        state = state.apply(&change).ok()?;
        out.push(change);
    }
    Some(out)
}

fn envelope_edits(now: &Envelope, to: &Envelope, tempo: &tempo_map::TempoMap) -> Vec<ProjectAction> {
    let id = to.id;
    let mut edits: Vec<AutomationAction> = Vec::new();
    if now.target != to.target {
        edits.push(AutomationAction::RemapEnvelope { id, to: to.target.clone() });
    }
    if now.time != to.time {
        // The points are written below as they are, in the new count.
        edits.push(AutomationAction::SetEnvelopeTime {
            id,
            time: to.time,
            tempo: tempo.clone(),
        });
    }
    if now.bypassed != to.bypassed {
        edits.push(AutomationAction::SetEnvelopeBypassed { id, bypassed: to.bypassed });
    }
    if now.default_shape != to.default_shape {
        edits.push(AutomationAction::SetDefaultShape {
            id,
            shape: to.default_shape,
        });
    }
    if now.scaling != to.scaling {
        edits.push(AutomationAction::SetEnvelopeScaling { id, scaling: to.scaling });
    }
    if now.visible != to.visible {
        edits.push(AutomationAction::ShowEnvelope { id, visible: to.visible });
    }
    if now.placement != to.placement {
        edits.push(AutomationAction::SetEnvelopePlacement {
            id,
            placement: to.placement,
        });
    }
    if now.armed != to.armed {
        edits.push(AutomationAction::SetEnvelopeArmed { id, armed: to.armed });
    }
    if now.height != to.height {
        edits.push(AutomationAction::SetLaneHeight { id, height: to.height });
    }
    if now.colour != to.colour {
        edits.push(AutomationAction::SetEnvelopeColour { id, colour: to.colour });
    }
    if now.order != to.order {
        edits.push(AutomationAction::SetEnvelopeOrder { id, order: to.order });
    }
    if now.points != to.points || now.point_ids != to.point_ids || now.time != to.time {
        // By id: gone ones deleted, changed ones moved, new ones placed
        // under their own ids (so the ids in the text are the ones kept).
        for (point, _) in now.identified().filter(|(point, _)| to.index_of(*point).is_none()) {
            edits.push(AutomationAction::DeletePoint { id, point });
        }
        for (point, value) in to.identified() {
            match now.index_of(point) {
                Some(index) if now.points[index] != *value => edits.push(AutomationAction::MovePoint { id, point, to: *value }),
                Some(_) => {}
                None => edits.push(AutomationAction::PlacePoint {
                    id,
                    point_id: point,
                    point: *value,
                }),
            }
        }
    }
    edits.into_iter().map(ProjectAction::from).collect()
}

// ── lighting: the fixture types, the patch, the show ────────────────────

impl Plan {
    /// Types first (added, or replaced while what uses them still fits),
    /// then the patch, then the types' removals and what waited for them
    /// (a type whose name or alias a removed one held), then the patch
    /// again for the fixtures of those (each pass edits only what still
    /// differs), then the show.
    ///
    /// Types and fixtures can wait on each other: a type renamed that keeps
    /// an alias can't come in until the old one goes, which can't go while
    /// a fixture is patched to it (#1152); two types trade aliases. Then
    /// the rig (types and patch) goes in whole, and nothing else does.
    fn lighting(&mut self, to: &ProjectState) {
        let before = self.clone();
        self.fixture_types(to, false);
        self.patch(to);
        self.fixture_types(to, true);
        self.patch(to);
        // (A paired session has no rig of its own: what differs is refused.)
        let there = self.state.fixtures == to.fixtures && self.state.patch == to.patch;
        if !there && self.state.show.venue.is_empty() {
            *self = before;
            for action in self.state.rig_actions(&to.fixtures, &to.patch) {
                self.push(action);
            }
        }
        self.show(to);
    }

    fn fixture_types(&mut self, to: &ProjectState, remove: bool) {
        let key = |t: &FixtureType| fixture::normalize(&t.name);
        if remove {
            let gone: Vec<String> = self
                .state
                .fixtures
                .types()
                .filter(|t| !to.fixtures.types().any(|will| key(will) == key(t)))
                .map(|t| t.name.clone())
                .collect();
            for name in gone {
                self.push(FixtureAction::RemoveType { name });
            }
        }
        for will in to.fixtures.types() {
            let now = self.state.fixtures.types().find(|t| key(t) == key(will)).cloned();
            match now {
                None => self.push(FixtureAction::AddType {
                    fixture_type: will.clone(),
                }),
                Some(now) if now != *will => self.push(FixtureAction::ReplaceType {
                    name: now.name,
                    fixture_type: will.clone(),
                }),
                Some(_) => {}
            }
        }
    }

    fn patch(&mut self, to: &ProjectState) {
        let will = &to.patch;
        let gone: Vec<u32> = self
            .state
            .patch
            .fixtures()
            .map(|p| p.fixture.chan)
            .filter(|chan| will.get(*chan).is_none())
            .collect();
        for chan in gone {
            self.push(PatchAction::RemoveFixture { chan });
        }
        for patched in will.fixtures() {
            let chan = patched.fixture.chan;
            let now = match self.state.patch.get(chan) {
                Some(now) => now.clone(),
                None => {
                    self.push(PatchAction::AddFixture {
                        fixture: patched.fixture.clone(),
                        address: None,
                        force: true,
                    });
                    Patched::new(patched.fixture.clone())
                }
            };
            for action in fixture_edits(&now, patched) {
                self.push(action);
            }
        }
        self.fixture_groups(will);
        let points: Vec<String> = self.state.patch.focus_points().iter().map(|p| p.name.clone()).collect();
        let wanted: Vec<&str> = will.focus_points().iter().map(|p| p.name.as_str()).collect();
        // From the first point out of its place, the rest go and come back in order.
        let kept = points.iter().zip(&wanted).take_while(|(now, will)| now == *will).count();
        for name in points.iter().skip(kept).cloned() {
            self.push(PatchAction::RemoveFocusPoint { name });
        }
        for (at, point) in will.focus_points().iter().enumerate() {
            if at >= kept || self.state.patch.focus_points().get(at) != Some(point) {
                self.push(PatchAction::SetFocusPoint { point: point.clone() });
            }
        }
        if self.state.patch.venue != will.venue {
            self.push(PatchAction::SetVenue { venue: will.venue.clone() });
        }
        // The role bindings, whole: a changed one is one action.
        if self.state.patch.bindings() != will.bindings() {
            self.push(PatchAction::SetBindings {
                bindings: will.bindings().clone(),
            });
        }
    }

    /// Groups by name: one renamed (gone under one name, new under another,
    /// with the same fixtures) is renamed; then added, removed, changed,
    /// and put in order.
    fn fixture_groups(&mut self, will: &patch::Patch) {
        let has = |patch: &patch::Patch, name: &str| patch.groups().iter().any(|g| g.name == name);
        let mut gone: Vec<patch::Group> = self.state.patch.groups().iter().filter(|g| !has(will, &g.name)).cloned().collect();
        let new: Vec<&patch::Group> = will.groups().iter().filter(|g| !has(&self.state.patch, &g.name)).collect();
        for group in new {
            if let Some(at) = gone.iter().position(|old| old.chans == group.chans) {
                let old = gone.remove(at);
                self.push(PatchAction::RenameFixtureGroup {
                    name: old.name,
                    to: group.name.clone(),
                });
            }
        }
        for group in gone {
            self.push(PatchAction::RemoveFixtureGroup { name: group.name });
        }
        for (at, group) in will.groups().iter().enumerate() {
            match self.state.patch.groups().iter().find(|g| g.name == group.name) {
                None => self.push(PatchAction::AddFixtureGroup { group: group.clone() }),
                Some(now) if now.chans != group.chans => self.push(PatchAction::SetFixtureGroup {
                    name: group.name.clone(),
                    chans: group.chans.clone(),
                }),
                Some(_) => {}
            }
            if self.state.patch.groups().iter().position(|g| g.name == group.name) != Some(at) {
                self.push(PatchAction::MoveFixtureGroup {
                    name: group.name.clone(),
                    to: at,
                });
            }
        }
    }

    fn show(&mut self, to: &ProjectState) {
        let will = &to.show;
        let now = self.state.show.clone();
        if now.name != will.name {
            self.push(ShowAction::RenameShow { name: will.name.clone() });
        }
        if now.profile != will.profile {
            self.push(ShowAction::SetProfile {
                profile: will.profile.clone(),
            });
        }
        // The venue a show is paired with: unpaired first and set last
        // ([`changes`]).
        // The library, whole: a changed one is one action.
        if now.library != will.library {
            self.push(ShowAction::SetLibrary {
                library: will.library.clone(),
            });
        }
        for list in now.lists.iter().filter(|l| will.list(l.id).is_none()) {
            self.push(ShowAction::RemoveList { list: list.id });
        }
        // A cue a list no longer has (gone, or moved to another list) goes
        // first, so it can come back elsewhere.
        for list in &now.lists {
            for cue in &list.cues {
                if will.list(list.id).is_some_and(|l| l.cue(cue.id).is_none()) {
                    self.push(ShowAction::DeleteCue {
                        list: list.id,
                        cue: cue.id,
                    });
                }
            }
        }
        // From the first list out of its place, the rest go and come back.
        let order: Vec<CueListId> = self.state.show.lists.iter().map(|l| l.id).collect();
        let kept = order.iter().zip(&will.lists).take_while(|(now, will)| **now == will.id).count();
        for list in order.iter().skip(kept) {
            self.push(ShowAction::RemoveList { list: *list });
        }
        for (at, list) in will.lists.iter().enumerate() {
            if at >= kept {
                for action in project::list_building_actions(list) {
                    self.push(action);
                }
            } else {
                self.cue_list(list);
            }
        }
    }

    /// One list's own fields and its cues, each edit the show's own; a list
    /// whose edits don't come out exactly gets its cues put in whole.
    fn cue_list(&mut self, will: &CueList) {
        let Some(now) = self.state.show.list(will.id).cloned() else {
            return;
        };
        let id = will.id;
        if now.name != will.name {
            self.push(ShowAction::RenameList {
                list: id,
                name: will.name.clone(),
            });
        }
        if (now.wrap, now.restart) != (will.wrap, will.restart) {
            self.push(ShowAction::SetListPlayback {
                list: id,
                wrap: will.wrap,
                restart: will.restart,
            });
        }
        if now.triggers != will.triggers {
            self.push(ShowAction::SetTriggers {
                list: id,
                triggers: will.triggers.clone(),
            });
        }
        if now.cues == will.cues {
            return;
        }
        let before = self.clone();
        for (at, cue) in will.cues.iter().enumerate() {
            let now = self.state.show.list(id).and_then(|l| l.cue(cue.id)).map(|(_, c)| c.clone());
            match now.map(|now| cue_edits(id, &now, cue)) {
                Some(Some(edits)) => {
                    for edit in edits {
                        self.push(edit);
                    }
                }
                Some(None) => {
                    self.push(ShowAction::DeleteCue { list: id, cue: cue.id });
                    self.push(ShowAction::AddCue {
                        list: id,
                        index: at,
                        cue: cue.clone(),
                    });
                }
                None => self.push(ShowAction::AddCue {
                    list: id,
                    index: at,
                    cue: cue.clone(),
                }),
            }
        }
        for (at, cue) in will.cues.iter().enumerate() {
            if self.state.show.list(id).and_then(|l| l.cue(cue.id)).map(|(i, _)| i) != Some(at) {
                self.push(ShowAction::MoveCue {
                    list: id,
                    cue: cue.id,
                    index: at,
                });
            }
        }
        if self.state.show.list(id).map(|l| &l.cues) != Some(&will.cues) {
            *self = before;
            self.push(ShowAction::ReplaceCues {
                list: id,
                cues: will.cues.clone(),
            });
        }
    }
}

/// A patched fixture's edits, each the patch's own: its type and mode, its
/// name, addresses (forced: a conflict is kept, and reported), hang,
/// label, gel, tags and lamp.
fn fixture_edits(now: &Patched, will: &Patched) -> Vec<ProjectAction> {
    let chan = will.fixture.chan;
    let mut actions: Vec<ProjectAction> = Vec::new();
    if (&now.fixture.fixture_type, &now.fixture.mode) != (&will.fixture.fixture_type, &will.fixture.mode) {
        actions.push(
            PatchAction::SetType {
                chan,
                fixture_type: will.fixture.fixture_type.clone(),
                mode: will.fixture.mode.clone(),
                force: true,
            }
            .into(),
        );
    }
    if now.fixture.name != will.fixture.name {
        actions.push(
            PatchAction::SetName {
                chan,
                name: will.fixture.name.clone(),
            }
            .into(),
        );
    }
    if now.addresses != will.addresses {
        let addresses = will.addresses.clone();
        actions.push(
            PatchAction::SetAddresses {
                chan,
                addresses,
                force: true,
            }
            .into(),
        );
    }
    if now.placement != will.placement {
        let placement = will.placement.clone();
        actions.push(PatchAction::SetPlacement { chan, placement }.into());
    }
    if now.label != will.label {
        actions.push(
            PatchAction::SetLabel {
                chan,
                label: will.label.clone(),
            }
            .into(),
        );
    }
    if now.gel != will.gel {
        actions.push(
            PatchAction::SetGel {
                chan,
                gel: will.gel.clone(),
            }
            .into(),
        );
    }
    if now.tags != will.tags {
        actions.push(
            PatchAction::SetTags {
                chan,
                tags: will.tags.clone(),
            }
            .into(),
        );
    }
    if now.cell != will.cell {
        actions.push(PatchAction::SetCell { chan, cell: will.cell }.into());
    }
    actions
}

/// A cue's edits, each the show's own, or `None` when one of its fields
/// has no action of its own (a fan, a break, per-attribute timing, morph,
/// a cached bar that isn't its position's): then it's put in whole.
fn cue_edits(list: CueListId, now: &Cue, will: &Cue) -> Option<Vec<ShowAction>> {
    let cue = will.id;
    let resolved = match &will.at {
        Some(Position::Absolute(bars)) => Some(*bars),
        _ => None,
    };
    let untouched = now.timing_overrides == will.timing_overrides
        && now.break_ == will.break_
        && now.fan == will.fan
        && now.morph == will.morph
        && (now.resolved == will.resolved || resolved == will.resolved);
    if !untouched {
        return None;
    }
    let mut edits = Vec::new();
    if now.name != will.name {
        edits.push(ShowAction::SetCueName {
            list,
            cue,
            name: will.name.clone(),
        });
    }
    if now.number != will.number {
        edits.push(ShowAction::SetCueNumber {
            list,
            cue,
            number: will.number,
        });
    }
    if now.note != will.note {
        edits.push(ShowAction::SetCueNote {
            list,
            cue,
            note: will.note.clone(),
        });
    }
    if now.appearance != will.appearance {
        edits.push(ShowAction::SetCueAppearance {
            list,
            cue,
            appearance: will.appearance.clone(),
        });
    }
    if (now.fade_secs, now.timing) != (will.fade_secs, will.timing) {
        edits.push(ShowAction::SetTiming {
            list,
            cue,
            fade_secs: will.fade_secs,
            timing: will.timing,
        });
    }
    if now.trig != will.trig {
        edits.push(ShowAction::SetTrigger {
            list,
            cue,
            trig: will.trig.clone(),
        });
    }
    if now.at != will.at || now.resolved != will.resolved {
        edits.push(ShowAction::SetPosition {
            list,
            cue,
            at: will.at.clone(),
        });
    }
    if now.mib != will.mib {
        edits.push(ShowAction::SetMoveInBlack { list, cue, mib: will.mib });
    }
    if (now.block, now.assert, now.cue_only) != (will.block, will.assert, will.cue_only) {
        edits.push(ShowAction::SetTracking {
            list,
            cue,
            block: will.block,
            assert: will.assert,
            cue_only: will.cue_only,
        });
    }
    if now.release != will.release {
        edits.push(ShowAction::SetRelease {
            list,
            cue,
            release: will.release.clone(),
        });
    }
    if now.commands != will.commands {
        edits.push(ShowAction::SetCommands {
            list,
            cue,
            commands: will.commands.clone(),
        });
    }
    if now.values != will.values {
        edits.push(ShowAction::SetValues {
            list,
            cue,
            values: will.values.clone(),
        });
    }
    edits.extend(part_edits(list, cue, &now.parts, &will.parts)?);
    Some(edits)
}

/// Parts edited in place, added at the end or one taken out; anything
/// else is the cue put in whole.
fn part_edits(list: CueListId, cue: CueId, now: &[Part], will: &[Part]) -> Option<Vec<ShowAction>> {
    if now.len() == will.len() {
        return Some(
            now.iter()
                .zip(will)
                .enumerate()
                .filter(|(_, (now, will))| now != will)
                .map(|(index, (_, part))| ShowAction::ReplacePart {
                    list,
                    cue,
                    index,
                    part: part.clone(),
                })
                .collect(),
        );
    }
    if will.len() > now.len() && will.starts_with(now) {
        return Some(
            will[now.len()..]
                .iter()
                .map(|part| ShowAction::AddPart {
                    list,
                    cue,
                    part: part.clone(),
                })
                .collect(),
        );
    }
    let index = now.iter().zip(will).take_while(|(a, b)| a == b).count();
    let mut without = now.to_vec();
    if will.len() + 1 == now.len() {
        without.remove(index);
    }
    (without == will).then(|| vec![ShowAction::RemovePart { list, cue, index }])
}

// ── track marks, points, variants, holds, key, chart, levelers, automation items, live tracks ──

impl Plan {
    fn extras(&mut self, to: &ProjectState) {
        self.track_marks(to);
        self.points(to);
        for action in self.state.comments.actions_to(&to.comments) {
            self.push(action);
        }
        for action in self.state.script_state.actions_to(&to.script_state) {
            self.push(action);
        }
        for action in self.state.clip_grid.actions_to(&to.clip_grid) {
            self.push(action);
        }
        self.comp_holds(to);
        self.key(to);
        let (from, want) = (self.state.chart.clone(), &to.chart);
        if from != *want {
            // Clearing takes both the text and the typed chart: what stays
            // is set again after it.
            let cleared = (from.text.is_some() && want.text.is_none()) || (from.document.is_some() && want.document.is_none());
            if cleared {
                self.push(SongChartAction::ClearChart);
            }
            if let Some(text) = &want.text
                && (cleared || from.text != want.text)
            {
                self.push(SongChartAction::SetChart { text: text.clone() });
            }
            if let Some(document) = &want.document
                && (cleared || from.document != want.document)
            {
                self.push(SongChartAction::SetDocument {
                    document: document.clone(),
                });
            }
        }
        for action in self.state.safety.actions_to(&to.safety) {
            self.push(action);
        }
        for action in self.state.declared.actions_to(&to.declared) {
            self.push(action);
        }
        if let Some(action) = self.state.song_tracks.action_to(&to.song_tracks) {
            self.push(action);
        }
        for action in self.state.seek_preroll.actions_to(&to.seek_preroll) {
            self.push(action);
        }
        let chase = self.state.midi_chase;
        for action in chase.actions_to(&to.midi_chase) {
            self.push(action);
        }
        // The show's palettes, by their own steps.
        for action in self.state.show.palettes.actions_to(&to.show.palettes) {
            self.push(action);
        }
        // The show's desk, by its own steps.
        for action in self.state.show.desk.actions_to(&to.show.desk) {
            self.push(action);
        }
        self.levelers(to);
        self.automation_items(to);
        let tracks: Vec<TrackId> = self.state.tracks.all().iter().map(|t| t.id).collect();
        for track in tracks {
            let live = to.live_tracks.is_live(track);
            if self.state.live_tracks.is_live(track) != live {
                self.push(LiveTrackAction::SetTrackRenderLive { track, live });
            }
        }
        self.mix_variants(to);
        self.note_maps(to);
    }

    /// Note names: a map for each owner that has another, or has it no more.
    fn note_maps(&mut self, to: &ProjectState) {
        let gone: Vec<MapOwner> = self
            .state
            .note_maps
            .all()
            .map(|(owner, _)| owner)
            .filter(|owner| to.note_maps.get(*owner).is_none())
            .collect();
        for owner in gone {
            self.push(NoteMapAction::ClearNoteNames { owner });
        }
        for (owner, map) in to.note_maps.all() {
            if self.state.note_maps.get(owner) != Some(map) {
                self.push(NoteMapAction::SetNoteNames { owner, map: map.clone() });
            }
        }
    }

    /// Per track: regions edited field by field, added or removed; a
    /// marker changed is taken out and put back (no action renames one).
    fn track_marks(&mut self, to: &ProjectState) {
        let empty = marker::OneTrack::default();
        let now = self.state.track_marks.clone();
        let tracks: Vec<TrackId> = now
            .tracks()
            .map(|(t, _)| t)
            .chain(to.track_marks.tracks().map(|(t, _)| t))
            .collect();
        // Every mark gone or changed goes first, so an id can move between tracks.
        for (track, marks) in now.tracks() {
            let will = to.track_marks.of(track).unwrap_or(&empty);
            let gone: Vec<MarkId> = marks
                .regions
                .iter()
                .filter(|r| !will.regions.iter().any(|w| w.id == r.id))
                .map(|r| r.id)
                .chain(marks.markers.iter().filter(|m| !will.markers.contains(m)).map(|m| m.id))
                .collect();
            if !gone.is_empty() {
                self.push(TrackMarkAction::RemoveTrackMarks { track, ids: gone });
            }
        }
        for track in tracks {
            let will = to.track_marks.of(track).unwrap_or(&empty).clone();
            for region in &will.regions {
                let had = self
                    .state
                    .track_marks
                    .of(track)
                    .and_then(|m| m.regions.iter().find(|r| r.id == region.id))
                    .cloned();
                let Some(had) = had else {
                    self.push(TrackMarkAction::AddTrackRegion {
                        track,
                        region: region.clone(),
                    });
                    continue;
                };
                let id = region.id;
                if (had.start, had.end) != (region.start, region.end) {
                    self.push(TrackMarkAction::SetTrackRegionBounds {
                        track,
                        id,
                        start: region.start,
                        end: region.end,
                    });
                }
                if had.kind != region.kind {
                    self.push(TrackMarkAction::SetTrackRegionKind {
                        track,
                        id,
                        kind: region.kind,
                    });
                }
                if had.note != region.note {
                    self.push(TrackMarkAction::SetTrackRegionNote {
                        track,
                        id,
                        note: region.note.clone(),
                    });
                }
                if had.origin != region.origin {
                    self.push(TrackMarkAction::SetTrackRegionOrigin {
                        track,
                        id,
                        origin: region.origin,
                    });
                }
            }
            for marker in &will.markers {
                if !self.state.track_marks.of(track).is_some_and(|m| m.markers.contains(marker)) {
                    self.push(TrackMarkAction::AddTrackMarker {
                        track,
                        marker: marker.clone(),
                    });
                }
            }
        }
    }

    fn points(&mut self, to: &ProjectState) {
        let gone: Vec<MarkId> = self
            .state
            .points_of_interest
            .points()
            .iter()
            .filter(|p| to.points_of_interest.point(p.id).is_none())
            .map(|p| p.id)
            .collect();
        if !gone.is_empty() {
            self.push(PointOfInterestAction::RemovePointsOfInterest { ids: gone });
        }
        for point in to.points_of_interest.points() {
            let Some(had) = self.state.points_of_interest.point(point.id).cloned() else {
                self.push(PointOfInterestAction::AddPointOfInterest { point: point.clone() });
                continue;
            };
            let id = point.id;
            if had.at != point.at {
                self.push(PointOfInterestAction::MovePointOfInterest { id, at: point.at });
            }
            if had.note != point.note {
                self.push(PointOfInterestAction::SetPointOfInterestNote {
                    id,
                    note: point.note.clone(),
                });
            }
            if had.done != point.done {
                self.push(PointOfInterestAction::SetPointOfInterestDone { id, done: point.done });
            }
        }
    }

    fn comp_holds(&mut self, to: &ProjectState) {
        let empty = CompHolds::default();
        let groups: Vec<TrackId> = self.state.comp_holds.keys().chain(to.comp_holds.keys()).copied().collect();
        for group in groups {
            let now = self.state.comp_holds.get(&group).cloned().unwrap_or_default();
            let will = to.comp_holds.get(&group).unwrap_or(&empty);
            let hold = |action| CompHoldsAction { group, action };
            for kept in now.kept().iter().filter(|k| !will.kept().contains(k)) {
                self.push(hold(CompHoldAction::ReleaseCompStretch {
                    start: kept.start,
                    end: kept.end,
                }));
            }
            if now.main() != will.main() {
                self.push(hold(CompHoldAction::SetMainTake {
                    take: will.main().cloned(),
                }));
            }
            for kept in will.kept().iter().filter(|k| !now.kept().contains(k)) {
                let action = CompHoldAction::KeepCompStretch {
                    start: kept.start,
                    end: kept.end,
                    take: kept.take.clone(),
                };
                self.push(hold(action));
            }
        }
    }

    /// Key changes by time: gone ones removed, new or changed ones set (a
    /// change at a time replaces the one there). Never `change_song_key`,
    /// which would pitch the items too.
    fn key(&mut self, to: &ProjectState) {
        let gone: Vec<f64> = self
            .state
            .key
            .changes()
            .iter()
            .filter(|c| !to.key.changes().iter().any(|w| w.at == c.at))
            .map(|c| c.at)
            .collect();
        for at in gone {
            self.push(SongKeyAction::RemoveKeyChange { at });
        }
        for change in to.key.changes() {
            if !self.state.key.changes().contains(change) {
                self.push(SongKeyAction::SetKeyChange { change: *change });
            }
        }
    }

    fn levelers(&mut self, to: &ProjectState) {
        let gone: Vec<TrackId> = self
            .state
            .levelers
            .tracks()
            .map(|(t, _)| t)
            .filter(|t| to.levelers.leveler(*t).is_none())
            .collect();
        for track in gone {
            self.push(LevelerAction::RemoveLeveler { track });
        }
        for (track, will) in to.levelers.tracks() {
            let now = self.state.levelers.leveler(track).cloned().unwrap_or_default();
            if now == *will {
                continue;
            }
            for leveled in will.items.values().filter(|l| now.items.get(&l.item) != Some(*l)) {
                self.push(LevelerAction::SetLeveledItem {
                    track,
                    leveled: leveled.clone(),
                });
            }
            for item in now.items.keys().filter(|item| !will.items.contains_key(item)) {
                self.push(LevelerAction::RemoveLeveledItem { track, item: *item });
            }
            for stage in vocal_leveling::Stage::ALL {
                let (had, dial) = (*now.dials.get(stage), *will.dials.get(stage));
                if had != dial {
                    let (on, amount_percent) = (Some(dial.on), Some(dial.amount_percent));
                    self.push(LevelerAction::SetLevelerStage {
                        track,
                        stage: Some(stage),
                        on,
                        amount_percent,
                    });
                }
            }
            if now.expanded != will.expanded {
                self.push(LevelerAction::SetLevelerExpanded {
                    track,
                    expanded: will.expanded,
                });
            }
        }
    }

    /// Items gone first, then pools gone, pools added or changed, items
    /// added or changed (moved, bounded, looped; one moved to another
    /// envelope or pool is taken out and put back).
    fn automation_items(&mut self, to: &ProjectState) {
        let (now, will) = (self.state.automation_items.clone(), &to.automation_items);
        for item in now.items() {
            // A transition has no setter. Replace the item for that too.
            let moved = will
                .item(item.id)
                .is_some_and(|w| (w.envelope, w.pool, w.transition) != (item.envelope, item.pool, item.transition));
            if will.item(item.id).is_none() || moved {
                self.push(AutomationItemAction::RemoveAutomationItem { id: item.id });
            }
        }
        for pool in now.pools().iter().filter(|p| will.pool(p.id).is_none()) {
            self.push(AutomationItemAction::RemovePool { pool: pool.id });
        }
        for pool in will.pools() {
            match self.state.automation_items.pool(pool.id).cloned() {
                None => self.push(AutomationItemAction::AddPool { pool: pool.clone() }),
                Some(had) => {
                    if had.points != pool.points {
                        self.push(AutomationItemAction::SetPoolPoints {
                            pool: pool.id,
                            points: pool.points.clone(),
                        });
                    }
                    if had.length != pool.length {
                        self.push(AutomationItemAction::SetPoolLength {
                            pool: pool.id,
                            length: pool.length,
                        });
                    }
                }
            }
        }
        for item in will.items() {
            let id = item.id;
            match self.state.automation_items.item(id).copied() {
                None => self.push(AutomationItemAction::AddAutomationItem { item: *item }),
                Some(had) => {
                    if (had.length, had.offset) != (item.length, item.offset) {
                        self.push(AutomationItemAction::SetAutomationItemBounds {
                            id,
                            at: item.at,
                            length: item.length,
                            offset: item.offset,
                        });
                    } else if had.at != item.at {
                        self.push(AutomationItemAction::MoveAutomationItem { id, at: item.at });
                    }
                    if had.rate != item.rate {
                        self.push(AutomationItemAction::SetAutomationItemRate { id, rate: item.rate });
                    }
                    if (had.baseline, had.amplitude) != (item.baseline, item.amplitude) {
                        self.push(AutomationItemAction::SetAutomationItemLevel {
                            id,
                            baseline: item.baseline,
                            amplitude: item.amplitude,
                        });
                    }
                    if had.combine != item.combine {
                        self.push(AutomationItemAction::SetAutomationItemCombine { id, combine: item.combine });
                    }
                    if had.muted != item.muted {
                        self.push(AutomationItemAction::SetAutomationItemMuted { id, muted: item.muted });
                    }
                    if had.loops != item.loops {
                        self.push(AutomationItemAction::SetAutomationItemLoops { id, loops: item.loops });
                    }
                }
            }
        }
    }

    /// A group gone ends (dropped); one new is restored whole; one changed
    /// is ended and restored (the contract has no edit that sets a group's
    /// fields as written). Then which group is active.
    fn mix_variants(&mut self, to: &ProjectState) {
        let (now, will) = (self.state.mix_variants.clone(), &to.mix_variants);
        for (id, group) in now.all() {
            if will.get(id) != Some(group) {
                self.push(MixVariantAction::EndMixVariants {
                    group: Some(id),
                    drop: true,
                });
            }
        }
        for (id, group) in will.all() {
            if self.state.mix_variants.get(id).is_none() {
                let restore = MixVariantAction::RestoreMixVariantGroup {
                    id,
                    group: group.clone(),
                    active: false,
                };
                self.push(restore);
            }
        }
        // No action moves a group: from the first out of its place, the
        // rest end and are restored in order.
        let order: Vec<_> = self.state.mix_variants.all().map(|(id, _)| id).collect();
        let wanted: Vec<_> = will.all().map(|(id, _)| id).collect();
        let kept = order.iter().zip(&wanted).take_while(|(now, will)| now == will).count();
        if order != wanted {
            for id in order.iter().skip(kept) {
                self.push(MixVariantAction::EndMixVariants {
                    group: Some(*id),
                    drop: true,
                });
            }
            for (id, group) in will.all().skip(kept) {
                self.push(MixVariantAction::RestoreMixVariantGroup {
                    id,
                    group: group.clone(),
                    active: false,
                });
            }
        }
        match (self.state.mix_variants.active, will.active) {
            (now, Some(group)) if now != Some(group) => self.push(MixVariantAction::SetActiveMixVariantGroup { group }),
            // No action clears which group is active, but the active one
            // ended (dropped) clears it: it ends and comes back inactive.
            (Some(id), None) => {
                if let Some(group) = will.get(id).cloned() {
                    self.push(MixVariantAction::EndMixVariants {
                        group: Some(id),
                        drop: true,
                    });
                    self.push(MixVariantAction::RestoreMixVariantGroup { id, group, active: false });
                }
            }
            _ => {}
        }
    }
}
