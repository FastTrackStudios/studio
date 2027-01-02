//! Expand a track gesture into ordinary document actions, committed together.
use automation::{AutomationAction as A, AutomationItemAction as AI, ModeOwner};
use comping::{Choice, CompingAction as C};
use effect_chains::{EffectsAction, Owner as Fx};
use item::{ItemAction, ItemId};
use key_bindings::Command;
use mixer::{MixerAction as M, StripId};
use parameters::Holder;
use project::{
    ProjectAction as Action, ProjectState,
    lanes::{LaneAction, Owner},
};
use routing::{Destination, RoutingAction as R};
use std::collections::BTreeMap;
use track::{Track, TrackAction as T, TrackId};

pub fn plan(song: &ProjectState, selected: &[TrackId], command: Command) -> Vec<Action> {
    at_drop(song, selected, command, None)
}

pub(crate) fn at_drop(song: &ProjectState, selected: &[TrackId], command: Command, drop: Option<crate::gesture::TrackDrop>) -> Vec<Action> {
    build(song, selected, command, drop, true)
}

/// Copy the track setup and routing, leaving the media in place.
pub fn without_items(song: &ProjectState, selected: &[TrackId]) -> Vec<Action> {
    build(song, selected, Command::DuplicateTracks, None, false)
}

fn build(
    song: &ProjectState,
    selected: &[TrackId],
    command: Command,
    drop: Option<crate::gesture::TrackDrop>,
    with_items: bool,
) -> Vec<Action> {
    let Some(&first) = selected.first() else { return vec![] };
    let roots = crate::gesture::tracks_dragged(song, first, selected);
    let Some(&first) = roots.first() else { return vec![] };
    let all = song.tracks.all();
    let inside = |t: &&Track| roots.iter().any(|root| song.tracks.is_within(t.id, *root));
    let mut next = song.next_track().0 - 1;
    let mut out = Vec::new();
    match command {
        Command::WrapTracks => {
            let parent = song.tracks.get(first).unwrap().parent;
            if roots.iter().any(|id| song.tracks.get(*id).is_none_or(|t| t.parent != parent)) {
                return vec![];
            }
            let folder = TrackId(next + 1);
            let mut track = Track::new(folder, "Folder");
            track.parent = parent;
            out.push(T::AddTrack { track }.into());
            let at = song.tracks.index_of(first).unwrap() as u32;
            out.push(
                T::MoveTrack {
                    id: folder,
                    to: at,
                    parent,
                }
                .into(),
            );
            for (offset, t) in all.iter().filter(inside).enumerate() {
                let parent = if roots.contains(&t.id) { Some(folder) } else { t.parent };
                out.push(
                    T::MoveTrack {
                        id: t.id,
                        to: at + 1 + offset as u32,
                        parent,
                    }
                    .into(),
                );
            }
        }
        Command::DissolveFolders => {
            for &root in &roots {
                let parent = song.tracks.get(root).unwrap().parent;
                let children = all.iter().enumerate().filter(|(_, t)| t.parent == Some(root));
                if children.clone().next().is_none() {
                    continue;
                }
                for (to, t) in children {
                    out.push(
                        T::MoveTrack {
                            id: t.id,
                            to: to as u32,
                            parent,
                        }
                        .into(),
                    );
                }
            }
            // A folder that holds its own media becomes an ordinary track.
            for id in roots.into_iter().rev() {
                if all.iter().any(|c| c.parent == Some(id)) && song.items.on(id).next().is_none() {
                    out.extend(mixer_view_model::output::buses_gone(song, &[id]));
                    out.extend(effect_keying::sources_gone(song, &[id]));
                    out.push(T::RemoveTrack { id }.into());
                }
            }
        }
        Command::DuplicateTracks => {
            let mut map = Copies::default();
            for t in all.iter().filter(inside) {
                next += 1;
                map.tracks.insert(t.id, TrackId(next));
            }
            let mut names: std::collections::BTreeSet<_> = all.iter().map(|t| t.name.clone()).collect();
            let insert = drop.map(|drop| match drop.after {
                None => 0,
                Some(after) if drop.parent == Some(after) => song.tracks.index_of(after).map_or(0, |i| i + 1),
                Some(after) => all.iter().rposition(|t| song.tracks.is_within(t.id, after)).map_or(0, |i| i + 1),
            });
            let mut added = 0;
            for root in roots {
                let at = insert.unwrap_or_else(|| all.iter().rposition(|t| song.tracks.is_within(t.id, root)).unwrap() + 1) + added;
                for (offset, t) in all.iter().filter(|t| song.tracks.is_within(t.id, root)).enumerate() {
                    let id = map.tracks[&t.id];
                    let parent = if t.id == root {
                        drop.map_or(t.parent, |d| d.parent)
                    } else {
                        t.parent.map(|p| map.tracks[&p])
                    };
                    let name = track::free_name(&t.name, |name| names.contains(name));
                    names.insert(name.clone());
                    out.push(
                        T::AddTrack {
                            track: Track {
                                id,
                                parent,
                                name,
                                edit_locked: false,
                                ..t.clone()
                            },
                        }
                        .into(),
                    );
                    out.push(
                        T::MoveTrack {
                            id,
                            parent,
                            to: (at + offset) as u32,
                        }
                        .into(),
                    );
                    strip(song, t.id, id, &mut out);
                    lanes(song, Owner::Track(t.id), Owner::Track(id), &mut out);
                    added += 1;
                }
            }
            map.contents(song, &mut out, with_items);
            // The copy has to accept its volume envelope before it is locked.
            for (old, copy) in map.tracks {
                if song.tracks.get(old).is_some_and(|track| track.edit_locked) {
                    out.push(T::SetTrackEditLock { id: copy, locked: true }.into());
                }
                if song.mixer.strip(old).volume_locked {
                    out.push(
                        M::SetVolumeLocked {
                            id: copy.into(),
                            locked: true,
                            level: song.mixer.strip(old).locked_level,
                        }
                        .into(),
                    );
                }
            }
        }
        _ => {}
    }
    out
}

// Lane and comp numbers are local to their owner. Keeping them also
// preserves each item's lane and the lane references inside its takes.
fn lanes(song: &ProjectState, old: Owner, owner: Owner, out: &mut Vec<Action>) {
    let Some(source) = song.compings.get(old) else { return };
    let mut add = |action| out.push(LaneAction { owner, action }.into());
    for lane in source.lanes() {
        add(C::AddLane {
            lane: lane.clone(),
            at: None,
        })
    }
    for comp in source.comps() {
        add(C::CreateComp {
            id: comp.id,
            name: comp.name.clone(),
        });
        for a in comp.laying() {
            add(a)
        }
    }
    add(C::SetRecordLane {
        lane: source.record_lane(),
    });
    add(match source.choice() {
        Some(Choice::Lane(lane)) => C::PlayLane { lane },
        Some(Choice::Comp(id)) => C::SetActiveComp { id: Some(id) },
        None => C::SetActiveComp { id: None },
    });
}

fn strip(song: &ProjectState, old: TrackId, id: TrackId, out: &mut Vec<Action>) {
    let s = song.mixer.strip(old);
    let look = song.mixer.look(old);
    let ports = song.mixer.ports(old);
    let to = StripId::Track(id);
    let mut set = |yes: bool, action: M| {
        if yes {
            out.push(action.into())
        }
    };
    set(s.gain != 1., M::SetVolume { id: to, gain: s.gain });
    set(s.pan != 0., M::SetPan { id: to, pan: s.pan });
    set(s.muted, M::SetMute { id: to, muted: true });
    set(s.inverted, M::SetPolarity { id: to, inverted: true });
    set(s.solo_safe, M::SetSoloSafe { id, safe: true });
    set(s.width != 1., M::SetWidth { id: to, width: s.width });
    set(s.trim != 0., M::SetTrim { id, db: s.trim });
    set(s.pan_mode.is_some(), M::SetPanMode { id: to, mode: s.pan_mode });
    set(s.pan_law.is_some(), M::SetPanLaw { id: to, law: s.pan_law });
    set(
        s.dual != Default::default(),
        M::SetDualPan {
            id: to,
            left: s.dual.left,
            right: s.dual.right,
        },
    );
    set(
        s.parent_offset != 0,
        M::SetParentOffset {
            id,
            offset: s.parent_offset,
        },
    );
    set(
        s.input.is_some(),
        M::SetInput {
            id,
            input: s.input,
            port: ports.input.clone(),
        },
    );
    set(
        s.midi_output.is_some(),
        M::SetMidiOutput {
            id,
            output: s.midi_output,
            port: ports.output.clone(),
        },
    );
    set(s.record != mixer::Record::Input, M::SetRecord { id, record: s.record });
    set(
        s.monitoring != mixer::Monitoring::Off,
        M::SetMonitoring {
            id,
            monitoring: s.monitoring,
        },
    );
    set(look.color.is_some(), M::SetColor { id, color: look.color });
    set(look.icon.is_some(), M::SetIcon { id, icon: look.icon });
    set(look.notes.is_some(), M::SetNotes { id, notes: look.notes });
    set(look.hidden_in_arrangement, M::SetShownInArrangement { id, shown: false });
    set(look.hidden_in_mixer, M::SetShownInMixer { id, shown: false });
    if !song.routing.parent_send(old) {
        out.push(R::SetParentSend { track: id, on: false }.into())
    }
    if let Some(base) = song.timebases.track(old) {
        out.push(
            timebase::TimebaseAction::SetTrackTimebase {
                track: id,
                timebase: Some(base),
            }
            .into(),
        )
    }
    let mode = song.automation.mode_of(ModeOwner::Track(old));
    if mode != song.automation.mode_of(ModeOwner::Track(id)) {
        out.push(
            A::SetTrackMode {
                owner: ModeOwner::Track(id),
                mode,
            }
            .into(),
        )
    }
}

#[derive(Default)]
struct Copies {
    tracks: BTreeMap<TrackId, TrackId>,
    items: BTreeMap<ItemId, ItemId>,
    sends: BTreeMap<u64, u64>,
    slots: BTreeMap<u64, u64>,
}

impl Copies {
    fn contents(&mut self, song: &ProjectState, out: &mut Vec<Action>, with_items: bool) {
        let mut item_id = song.items.all().iter().map(|i| i.id.0).max().unwrap_or(0);
        let mut group = song.items.all().iter().filter_map(|i| i.group).max().unwrap_or(0);
        let mut groups = BTreeMap::new();
        for original in song.items.all().iter().filter(|_| with_items) {
            let Some(&track) = self.tracks.get(&original.track) else { continue };
            item_id += 1;
            let id = ItemId(item_id);
            self.items.insert(original.id, id);
            let group = original.group.map(|g| {
                *groups.entry(g).or_insert_with(|| {
                    group += 1;
                    group
                })
            });
            out.push(
                ItemAction::AddItem {
                    item: item::Item {
                        id,
                        track,
                        group,
                        ..original.clone()
                    },
                }
                .into(),
            );
            lanes(song, Owner::Item(original.id), Owner::Item(id), out);
        }
        let mut number = song.next_send().0 - 1;
        for original in song.routing.sends() {
            let Some(&from) = self.tracks.get(&original.from) else { continue };
            number += 1;
            self.sends.insert(original.id.0, number);
            let mut send = original.clone();
            send.id = routing::SendId(number);
            send.from = from;
            if let Destination::Track { track, .. } = &mut send.to
                && let Some(&copy) = self.tracks.get(track)
            {
                *track = copy
            }
            out.push(R::AddSend { send }.into());
        }
        let mut next = song.next_block();
        let mut made = Vec::new();
        for owned in song.effects.chains() {
            let Some(owner) = self.owner(owned.owner) else { continue };
            let mut chain = owned.chain.clone();
            chain.name = effect_chains::owner_name(owner);
            let mut names = BTreeMap::new();
            for block in chain.lanes.iter_mut().flat_map(|l| &mut l.blocks) {
                if let Ok(old) = block.id.parse::<u64>() {
                    self.slots.insert(old, next);
                }
                names.insert(block.id.clone(), next.to_string());
                block.id = next.to_string();
                next += 1;
            }
            for port in chain.lanes.iter_mut().flat_map(|l| &mut l.sends).filter_map(|s| s.port.as_mut()) {
                if let Some(id) = names.get(&port.block) {
                    port.block.clone_from(id)
                }
            }
            made.push((owner, chain));
        }
        // A folder's macro moves effects and faders of the tracks in it: the
        // copy's moves the copies.
        for (owner, mut chain) in made {
            chain.follow_copies(
                |block| self.slots.get(&block.parse().ok()?).map(u64::to_string),
                |on| self.owner(on.into()).map(Into::into),
            );
            out.push(
                EffectsAction {
                    owner,
                    action: signal::ChainAction::ReplaceChain { chain },
                }
                .into(),
            );
        }
        // A copied strip joins only after setting its levels, so membership
        // cannot turn the originals while the copy is being built.
        for (id, group) in song.groups.all() {
            use group::GroupAction as G;
            for (source, member) in &group.members {
                let Some(&track) = self.tracks.get(source) else { continue };
                out.push(
                    G::AddMember {
                        id,
                        track,
                        role: member.role,
                    }
                    .into(),
                );
                for (&family, &role) in &member.except {
                    out.push(
                        G::SetMemberRole {
                            id,
                            track,
                            family: Some(family),
                            role,
                        }
                        .into(),
                    );
                }
                for &modifier in &member.modifiers {
                    out.push(
                        G::SetModifier {
                            id,
                            track,
                            modifier,
                            on: true,
                        }
                        .into(),
                    );
                }
            }
        }
        let mut next_mark = crate::commands::fresh_ids(
            song.track_marks
                .tracks()
                .flat_map(|(_, m)| m.markers.iter().map(|m| m.id.0).chain(m.regions.iter().map(|r| r.id.0))),
        );
        for (source, marks) in song.track_marks.tracks() {
            use marker::TrackMarkAction as Mark;
            let Some(&track) = self.tracks.get(&source) else { continue };
            if !marks.markers.is_empty() {
                out.push(
                    Mark::SetTrackMarkers {
                        track,
                        markers: marks
                            .markers
                            .iter()
                            .map(|m| marker::TrackMarker {
                                id: marker::MarkId(next_mark()),
                                ..m.clone()
                            })
                            .collect(),
                        replace: None,
                    }
                    .into(),
                );
            }
            for region in &marks.regions {
                out.push(
                    Mark::AddTrackRegion {
                        track,
                        region: marker::TrackRegion {
                            id: marker::MarkId(next_mark()),
                            ..region.clone()
                        },
                    }
                    .into(),
                );
            }
        }
        self.automation(song, out);
    }

    /// The copy of what `owner`'s chain is on, if it was copied.
    fn owner(&self, owner: Fx) -> Option<Fx> {
        match owner {
            Fx::Track(t) => self.tracks.get(&t).copied().map(Fx::Track),
            Fx::Input(t) => self.tracks.get(&t).copied().map(Fx::Input),
            Fx::Item(i) => self.items.get(&i).copied().map(Fx::Item),
            Fx::Master | Fx::Monitoring | Fx::Mastering => None,
        }
    }

    fn holder(&self, h: Holder) -> Option<Holder> {
        Some(match h {
            Holder::Track(t) => Holder::Track(self.tracks.get(&TrackId(t))?.0),
            Holder::Item(i) => Holder::Item(self.items.get(&ItemId(i))?.0),
            Holder::Send(s) => Holder::Send(*self.sends.get(&s)?),
            Holder::Slot(s) => Holder::Slot(*self.slots.get(&s)?),
            Holder::Take { item, lane } => Holder::Take {
                item: self.items.get(&ItemId(item))?.0,
                lane,
            },
            Holder::Master | Holder::Project | Holder::Lighting | Holder::Video => return None,
        })
    }

    fn automation(&self, song: &ProjectState, out: &mut Vec<Action>) {
        let items = &song.automation_items;
        let mut env = song.automation.envelopes().iter().map(|e| e.id.0).max().unwrap_or(0);
        let mut number = items.items().iter().map(|i| i.id.0).max().unwrap_or(0);
        let mut pool_id = items.pools().iter().map(|i| i.id.0).max().unwrap_or(0);
        let mut pools = BTreeMap::new();
        for source in song.automation.envelopes() {
            let Some(holder) = self.holder(source.target.holder) else {
                continue;
            };
            env += 1;
            let mut envelope = source.clone();
            envelope.target.holder = holder;
            envelope.id = automation::EnvelopeId(env);
            out.push(A::AddEnvelope { envelope }.into());
            for original in items.on(source.id) {
                let mut item = original.clone();
                number += 1;
                item.id = automation::AutomationItemId(number);
                item.envelope = automation::EnvelopeId(env);
                item.pool = *pools.entry(original.pool).or_insert_with(|| {
                    let mut pool = items.pool(original.pool).unwrap().clone();
                    pool_id += 1;
                    pool.id = automation::PoolId(pool_id);
                    out.push(AI::AddPool { pool }.into());
                    automation::PoolId(pool_id)
                });
                out.push(AI::AddAutomationItem { item }.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automation::{Envelope, EnvelopeId};
    use comping::{CompId, Lane, LaneId};
    use item::Item;
    use routing::{Send, SendId};

    #[test]
    fn duplicate_folder_keeps_the_comp_effect_state_routes_and_independent_automation() {
        let [bus, voice, aux, copy, child] = [1, 2, 3, 4, 5].map(TrackId);
        let lane = LaneId(1);
        let comp = CompId(1);
        let take = |action| LaneAction {
            owner: Owner::Track(voice),
            action,
        };
        let song = ProjectState::from_parts(
            [
                Track::new(bus, "Bus"),
                Track {
                    parent: Some(bus),
                    ..Track::new(voice, "Voice")
                },
                Track::new(aux, "Room"),
            ],
            [],
        );
        let (slot, mixer_view_model::Edit::Project(mut insert)) =
            mixer_view_model::inserts::add(&song, Fx::Track(voice), "fts:eq").unwrap()
        else {
            panic!()
        };
        let Action::Effects(EffectsAction {
            action: signal::ChainAction::AddBlock { block, .. },
            ..
        }) = &mut insert
        else {
            panic!()
        };
        block.state = Some("AAEC".into());
        let mut envelope = Envelope::new(EnvelopeId(1), parameters::Address::new(Holder::Slot(slot.0), 0));
        envelope.points = vec![curve::Point::new(1., 0.5)];
        let song = song
            .apply_all(&[
                take(C::AddLane {
                    lane: Lane::new(lane, "One"),
                    at: None,
                })
                .into(),
                take(C::CreateComp {
                    id: comp,
                    name: "Lead".into(),
                })
                .into(),
                take(C::CompWholeLane {
                    comp,
                    lane,
                    start: 1.,
                    end: 3.,
                })
                .into(),
                take(C::SetActiveComp { id: Some(comp) }).into(),
                ItemAction::AddItem {
                    item: Item {
                        lane: Some(lane),
                        group: Some(7),
                        ..Item::new(ItemId(1), voice, "v.wav", 1., 2.)
                    },
                }
                .into(),
                M::SetVolume {
                    id: StripId::Track(voice),
                    gain: 0.7,
                }
                .into(),
                M::SetVolumeLocked {
                    id: StripId::Track(voice),
                    locked: true,
                    level: None,
                }
                .into(),
                R::SetParentSend { track: voice, on: false }.into(),
                R::AddSend {
                    send: Send::to_track(SendId(1), voice, bus),
                }
                .into(),
                R::AddSend {
                    send: Send::to_track(SendId(2), voice, aux),
                }
                .into(),
                insert,
                A::AddEnvelope { envelope }.into(),
            ])
            .unwrap();
        use group::{Family, GroupAction as G, GroupId, Modifier, Role};
        let id = GroupId(1);
        let song = song
            .apply_all(&[
                G::CreateGroup {
                    id,
                    name: "Doubles".into(),
                    linked: None,
                }
                .into(),
                G::AddMember {
                    id,
                    track: voice,
                    role: Role::Both,
                }
                .into(),
                G::SetModifier {
                    id,
                    track: voice,
                    modifier: Modifier::PanReverse,
                    on: true,
                }
                .into(),
                G::SetMemberRole {
                    id,
                    track: voice,
                    family: Some(Family::Mute),
                    role: None,
                }
                .into(),
                marker::TrackMarkAction::AddTrackMarker {
                    track: voice,
                    marker: marker::TrackMarker {
                        id: marker::MarkId(7),
                        at: 1.,
                        name: "In".into(),
                    },
                }
                .into(),
            ])
            .unwrap();
        let actions = plan(&song, &[voice, bus], Command::DuplicateTracks);
        let after = song.apply_all(&actions).unwrap();
        assert!(after.mixer.strip(child).volume_locked);
        let members = &after.groups.get(id).unwrap().members;
        assert_eq!(members.get(&child), members.get(&voice));
        let flag = &after.track_marks.of(child).unwrap().markers[0];
        assert_ne!(flag.id, marker::MarkId(7));
        assert_eq!((flag.at, flag.name.as_str()), (1., "In"));
        assert_eq!(after.tracks.get(copy).unwrap().name, "Bus 2");
        assert_eq!(
            after.tracks.all().iter().map(|t| t.id).collect::<Vec<_>>(),
            [bus, voice, copy, child, aux]
        );
        assert_eq!(after.tracks.get(child).unwrap().parent, Some(copy));
        assert_eq!(after.mixer.strip(child).gain, 0.7);
        assert_eq!(after.compings.get(Owner::Track(child)), song.compings.get(Owner::Track(voice)));
        let item = after.items.on(child).next().unwrap();
        assert_eq!((item.id, item.group, item.lane), (ItemId(2), Some(8), Some(lane)));
        assert!(!after.routing.parent_send(child));
        assert_eq!(
            after.routing.sends_from(child).filter_map(Send::to_track_id).collect::<Vec<_>>(),
            [copy, aux]
        );
        let (owner, _, block) = after.effects.block(slot.0 + 1).unwrap();
        assert_eq!(owner, Fx::Track(child));
        assert_eq!(block.state.as_deref(), Some("AAEC"));
        let rides = after.automation.envelopes();
        assert_eq!(rides[1].target.holder, Holder::Slot(slot.0 + 1));
        assert_eq!(rides[1].points, rides[0].points);
        let saved = serde_json::to_vec(&after).unwrap();
        assert_eq!(serde_json::from_slice::<ProjectState>(&saved).unwrap(), after);
    }

    #[test]
    fn wrapping_and_dissolving_keep_children_and_their_subfolders() {
        let [a, b, c, d, folder] = [1, 2, 3, 4, 5].map(TrackId);
        let song = ProjectState::from_parts(
            [
                Track::new(a, "A"),
                Track {
                    parent: Some(a),
                    ..Track::new(b, "B")
                },
                Track::new(c, "C"),
                Track::new(d, "D"),
            ],
            [],
        );
        assert!(plan(&song, &[b, c], Command::WrapTracks).is_empty());
        let wrapped = song.apply_all(&plan(&song, &[d, a, b], Command::WrapTracks)).unwrap();
        let rows = |s: &ProjectState| s.tracks.all().iter().map(|t| (t.id, t.parent)).collect::<Vec<_>>();
        assert_eq!(
            rows(&wrapped),
            [(folder, None), (a, Some(folder)), (b, Some(a)), (d, Some(folder)), (c, None)]
        );
        let unwrapped = wrapped.apply_all(&plan(&wrapped, &[folder], Command::DissolveFolders)).unwrap();
        assert_eq!(rows(&unwrapped), [(a, None), (b, Some(a)), (d, None), (c, None)]);
    }
}

/// All descendants, in track order, without selecting their parent.
pub fn children(project: &ProjectState, folder: TrackId) -> Vec<TrackId> {
    project
        .tracks
        .all()
        .iter()
        .filter(|t| t.id != folder && project.tracks.is_within(t.id, folder))
        .map(|t| t.id)
        .collect()
}

#[cfg(test)]
mod row_choices {
    use super::*;
    use item::{Item, ItemId};

    #[test]
    fn selected_folders_can_keep_or_delete_children_and_parent_media() {
        let ids = [1, 2, 3, 4, 5].map(TrackId);
        let [a, b, c, d, e] = ids;
        let song = ProjectState::from_parts(
            ids.into_iter().map(|id| Track {
                parent: match id.0 {
                    2 => Some(a),
                    3 => Some(b),
                    5 => Some(d),
                    _ => None,
                },
                ..Track::new(id, "Audio")
            }),
            ids.into_iter().map(|track| Item::new(ItemId(track.0), track, "audio", 0., 1.)),
        );
        assert_eq!(children(&song, a), [b, c]);
        let selected = [a, d];
        let kept = song.apply_all(&crate::gesture::keep_children(&song, &selected).unwrap()).unwrap();
        assert_eq!(kept.tracks.len(), 3);
        assert_eq!(kept.tracks.get(b).unwrap().parent, None);
        assert_eq!(kept.tracks.get(c).unwrap().parent, Some(b));
        assert_eq!(kept.tracks.get(e).unwrap().parent, None);
        assert_eq!(kept.items.all().len(), 3);
        assert!(kept.items.get(ItemId(1)).is_none());
        let taken = song.apply_all(&crate::gesture::remove_tracks(&song, &selected)).unwrap();
        assert!(taken.tracks.is_empty() && taken.items.all().is_empty());
        let copied = song.apply_all(&without_items(&song, &selected)).unwrap();
        assert_eq!(copied.tracks.len(), 10);
        assert_eq!(copied.items.all().len(), 5);
        let group = mixer_view_model::groups::new_group(&song, &selected).unwrap();
        let grouped = song.apply(&Action::Group(group)).unwrap();
        assert_eq!(
            mixer_view_model::groups::slots(&grouped, a).0,
            mixer_view_model::groups::slots(&grouped, d).0
        );
        assert!(!mixer_view_model::groups::slots(&grouped, a).0.is_empty());
    }
}
