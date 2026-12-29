//! Where a strip's sound goes: what its output button says ([`output`]),
//! and the list it opens ([`menu`]): its folder or the master, a bus, a new
//! bus, the sound card, or nowhere. A track put on a bus leaves its folder
//! (or the master) and sends to the bus at unity, after its fader; each
//! choice is one step (`routing.*`, `track.add_track`), the same an agent
//! sends.

use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, Send, SendId, Tap};
use track::{Track, TrackAction, TrackId};

use crate::Edit;
use crate::list::{MOST, Row, folded};
use crate::sends;

/// The sound card's pairs a list offers.
const PAIRS: [Channels; 4] = [
    Channels { start: 0, count: 2 },
    Channels { start: 2, count: 2 },
    Channels { start: 4, count: 2 },
    Channels { start: 6, count: 2 },
];

/// Where a track's sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Its folder, or the master.
    Parent,
    /// Another track, by the send that is its way out.
    Bus { send: SendId, track: TrackId },
    /// The sound card, past the master.
    Card { send: SendId, outputs: Channels },
    /// Nowhere it's heard.
    Nowhere,
}

/// Whether `send` is a track's way out: said to be, or (where nobody said)
/// as it could be.
fn is_way_out(send: &Send) -> bool {
    send.output.unwrap_or_else(|| could_be(send))
}

/// Whether `send` could be a track's way out: its sound, after the fader,
/// onto the other end's first pair (or the sound card), not muted.
fn could_be(send: &Send) -> bool {
    let whole = match send.to {
        Destination::Track { channels, .. } => channels.start == 0,
        Destination::Hardware { .. } => true,
    };
    send.audio.is_some() && !send.muted && send.tap == Tap::PostFader && whole
}

/// Where `track`'s sound goes: its folder or the master, else its way out
/// ([`is_way_out`]). Of several, the one made as it; else the first that
/// passes the sound on as loud as it is, as an effect's send seldom does.
#[must_use]
pub fn output(project: &ProjectState, track: TrackId) -> Output {
    if project.routing.parent_send(track) {
        return Output::Parent;
    }
    let ways = project.routing.sends_from(track).filter(|send| is_way_out(send));
    let way = ways.min_by_key(|send| (send.output != Some(true), !as_loud(send)));
    way.map_or(Output::Nowhere, |send| match send.to {
        Destination::Track { track, .. } => Output::Bus { send: send.id, track },
        Destination::Hardware { outputs } => Output::Card { send: send.id, outputs },
    })
}

/// Whether `send` passes the sound on as loud as it is.
fn as_loud(send: &Send) -> bool {
    (send.gain - 1.0).abs() < 1e-9
}

/// What the output button says: the folder's, the bus's or the outputs' name.
#[must_use]
pub fn label(project: &ProjectState, track: TrackId) -> String {
    let name = |id: TrackId| project.tracks.get(id).map(|track| track.name.clone()).unwrap_or_default();
    match output(project, track) {
        Output::Parent => project
            .tracks
            .get(track)
            .and_then(|track| track.parent)
            .map_or_else(|| "Master".to_owned(), name),
        Output::Bus { track, .. } => name(track),
        Output::Card { outputs, .. } => format!("Out {}", sends::channels(outputs)),
        Output::Nowhere => "None".to_owned(),
    }
}

/// Where a pick puts a track.
#[derive(Clone, Copy, PartialEq)]
enum To {
    Parent,
    Bus(TrackId),
    Card(Channels),
    Nowhere,
}

/// Every one of `tracks` put on `to`, as one step: each way out it had taken
/// off, its folder's switch set, and a send at unity made where there isn't
/// one (a quieter one there is an effect's, and stays beside it).
fn put(project: &ProjectState, tracks: &[TrackId], to: To) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = Vec::new();
    let mut fresh = sends::fresh(project);
    for from in tracks.iter().copied().filter(|from| To::Bus(*from) != to) {
        let now = match output(project, from) {
            Output::Bus { send, .. } | Output::Card { send, .. } => Some(send),
            Output::Parent | Output::Nowhere => None,
        };
        let its_way = |send: &Send| send.output == Some(true) || now == Some(send.id);
        let goes_there = |send: &&Send| {
            let lands = match (to, send.to) {
                (To::Bus(bus), Destination::Track { track, .. }) => track == bus,
                (To::Card(pair), Destination::Hardware { outputs }) => outputs == pair,
                _ => false,
            };
            lands && (its_way(send) || could_be(send) && as_loud(send))
        };
        let sends = || project.routing.sends_from(from);
        let there = sends().filter(goes_there).min_by_key(|send| !its_way(send));
        // One that isn't said to be the way out is, from now on.
        if let Some(send) = there.filter(|send| send.output != Some(true)) {
            actions.push(RoutingAction::SetSendOutput { id: send.id, output: true }.into());
        }
        if let Some(muted) = there.filter(|send| send.muted) {
            actions.push(
                RoutingAction::SetSendMute {
                    id: muted.id,
                    muted: false,
                }
                .into(),
            );
        }
        let there = there.map(|send| send.id);
        // One left from when it went to its folder too, or that somebody
        // else chose at the same moment, goes with it.
        let old = sends().filter(|send| its_way(send) && Some(send.id) != there);
        actions.extend(old.map(|send| ProjectAction::from(RoutingAction::RemoveSend { id: send.id })));
        let on = to == To::Parent;
        if project.routing.parent_send(from) != on {
            actions.push(RoutingAction::SetParentSend { track: from, on }.into());
        }
        let destination = match to {
            To::Bus(track) => Destination::Track {
                track,
                channels: Channels { start: 0, count: 2 },
            },
            To::Card(outputs) => Destination::Hardware { outputs },
            To::Parent | To::Nowhere => continue,
        };
        if there.is_none() {
            actions.push(
                RoutingAction::AddSend {
                    send: Send {
                        output: Some(true),
                        ..Send::new(fresh, from, destination)
                    },
                }
                .into(),
            );
            fresh = SendId(fresh.0 + 1);
        }
    }
    actions
}

/// `tracks` put on a new bus at the end of the song, as one step.
#[must_use]
pub fn new_bus(project: &ProjectState, tracks: &[TrackId]) -> Edit {
    let bus = Track::new(crate::fresh_track(project), crate::fresh_name(project, "Bus"));
    let id = bus.id;
    let add = ProjectAction::Track(TrackAction::AddTrack { track: bus });
    Edit::Together([vec![add], put(project, tracks, To::Bus(id))].concat())
}

/// Send alongside each dry output. Start with the return down, so adding
/// it before inserting an effect never doubles the level of the dry mix.
fn parallel(project: &ProjectState, tracks: &[TrackId], effect: Option<&str>) -> Edit {
    let id = crate::fresh_track(project);
    let track = Track::new(id, crate::fresh_name(project, effect.map_or("Return", crate::inserts::effect_name)));
    let mut actions = vec![
        ProjectAction::Track(TrackAction::AddTrack { track }),
        mixer::MixerAction::SetVolume {
            id: id.into(),
            gain: if effect.is_some() { 0.125 } else { 0.0 },
        }
        .into(),
    ];
    if let Some(processor) = effect {
        let Some((_, Edit::Project(ProjectAction::Effects(mut insert)))) =
            crate::inserts::add(project, effect_chains::Owner::Track(id), processor)
        else {
            unreachable!("built-in return")
        };
        if let signal::ChainAction::AddBlock { block, .. } = &mut insert.action {
            block.params.insert("mix".into(), 1.0);
        }
        actions.push(ProjectAction::Effects(insert));
    }
    actions.extend(tracks.iter().zip(sends::free_ids(project)).map(|(&from, send)| {
        ProjectAction::Routing(RoutingAction::AddSend {
            send: Send::to_track(send, from, id).beside(),
        })
    }));
    Edit::Together(actions)
}

/// The buses among the tracks `going` taken away: every other track whose
/// way out was one of them is on its folder or the master again, or it would
/// be left silent.
#[must_use]
pub fn buses_gone(project: &ProjectState, going: &[TrackId]) -> Vec<ProjectAction> {
    let through = |track: TrackId| matches!(output(project, track), Output::Bus { track, .. } if going.contains(&track));
    let left = project.tracks.all().iter().map(|track| track.id);
    left.filter(|track| !going.contains(track) && through(*track))
        .map(|track| RoutingAction::SetParentSend { track, on: true }.into())
        .collect()
}

/// The tracks a strip's choice is for: every one picked when it's one of
/// them, else itself.
#[must_use]
pub fn chosen(track: TrackId, picked: &[TrackId]) -> Vec<TrackId> {
    if picked.contains(&track) { picked.to_vec() } else { vec![track] }
}

/// The list strip `track`'s output button opens, for it and the tracks
/// `picked` with it: its folder or the master, the song's buses (tracks
/// something is sent to), any other track, a new bus, the sound card's
/// pairs, nowhere. A track that would feed back is dim, after the others.
#[must_use]
pub fn menu(project: &ProjectState, track: TrackId, picked: &[TrackId]) -> Vec<Row> {
    let Ways { mut rows, elsewhere } = ways(project, track, picked, MOST - 4);
    rows.extend(elsewhere);
    rows
}

/// The same as the top of a strip's whole routing: what's seldom picked is
/// a list of its own, so the sends still fit under it in a low mixer.
#[must_use]
pub fn routing(project: &ProjectState, track: TrackId, picked: &[TrackId]) -> Vec<Row> {
    let Ways { mut rows, elsewhere } = ways(project, track, picked, MOST / 2);
    rows.push(Row::Sub("Somewhere else".into(), elsewhere));
    rows
}

/// Where a track could go.
struct Ways {
    /// Its folder or the master, the buses, a new bus.
    rows: Vec<Row>,
    /// A new return beside it, any track, the sound card, nowhere.
    elsewhere: Vec<Row>,
}

/// The [`Ways`] of `track` and those `picked` with it, no more than `most`
/// rows of buses.
fn ways(project: &ProjectState, track: TrackId, picked: &[TrackId], most: usize) -> Ways {
    let tracks = chosen(track, picked);
    let now = output(project, track);
    let choice = |label: String, checked: bool, to: To| Row::Pick {
        label,
        checked,
        edit: Edit::Together(put(project, &tracks, to)),
    };
    let parent = project
        .tracks
        .get(track)
        .and_then(|track| track.parent)
        .and_then(|id| project.tracks.get(id));
    let mut rows = vec![
        Row::Heading("Goes to".into()),
        choice(
            parent.map_or_else(|| "Master".into(), |parent| parent.name.clone()),
            now == Output::Parent,
            To::Parent,
        ),
    ];
    let is_bus = |id: TrackId| project.routing.receives(id).any(is_way_out);
    let on = |id: TrackId| matches!(now, Output::Bus { track, .. } if track == id);
    let buses = sends::targets(project, track)
        .into_iter()
        .filter(|target| is_bus(target.track) && !tracks.contains(&target.track));
    let (buses, refused): (Vec<_>, Vec<_>) = buses.partition(|target| target.refused.is_none() || on(target.track));
    let buses: Vec<Row> = buses
        .into_iter()
        .map(|target| choice(target.name.clone(), on(target.track), To::Bus(target.track)))
        .collect();
    if buses.len() + refused.len() > 0 {
        rows.push(Row::Heading("Buses".into()));
    }
    let refused = refused.into_iter();
    if buses.len() + refused.len() <= most {
        rows.extend(buses);
        rows.extend(refused.map(|target| Row::Dim(format!("{}  would feed back", target.name))));
    } else {
        rows.extend(folded(buses, most));
        let refused: Vec<Row> = refused.map(|target| Row::Dim(target.name)).collect();
        if !refused.is_empty() {
            rows.push(Row::Sub(format!("Would feed back: {}", refused.len()), folded(refused, MOST)));
        }
    }
    rows.push(Row::Separator);
    rows.push(Row::Pick {
        label: "New bus".into(),
        checked: false,
        edit: new_bus(project, &tracks),
    });
    let mut returns = vec![Row::Pick {
        label: "New parallel return".into(),
        checked: false,
        edit: parallel(project, &tracks, None),
    }];
    returns.extend(["fts:comp", "fts:delay", "fts:reverb"].map(|processor| Row::Pick {
        label: crate::inserts::effect_name(processor).into(),
        checked: false,
        edit: parallel(project, &tracks, Some(processor)),
    }));
    let mut elsewhere = vec![Row::Sub("Effect return".into(), returns)];
    let any = sends::target_rows(project, track, |to| Edit::Together(put(project, &tracks, To::Bus(to))));
    elsewhere.push(Row::Sub(
        "Another track".into(),
        if any.is_empty() {
            vec![Row::Dim("No other track".into())]
        } else {
            any
        },
    ));
    let card = PAIRS.map(|pair| {
        let here = matches!(now, Output::Card { outputs, .. } if outputs == pair);
        choice(format!("Outputs {}", sends::channels(pair)), here, To::Card(pair))
    });
    elsewhere.push(Row::Sub("Sound card".into(), card.to_vec()));
    elsewhere.push(choice("Nowhere".into(), now == Output::Nowhere, To::Nowhere));
    Ways { rows, elsewhere }
}

/// What typing finds for strip `track` and the tracks `picked` with it to go
/// to: its folder or the master, then every other track
/// ([`sends::findable`]), ticked where it goes now.
#[must_use]
pub fn finds(project: &ProjectState, track: TrackId, picked: &[TrackId]) -> Vec<Row> {
    let tracks = chosen(track, picked);
    let now = output(project, track);
    let choice = |label: String, checked: bool, to: To| Row::Pick {
        label,
        checked,
        edit: Edit::Together(put(project, &tracks, to)),
    };
    let parent = project.tracks.get(track).and_then(|track| track.parent);
    let parent_name = parent.and_then(|id| project.tracks.get(id)).map(|parent| parent.name.clone());
    let mut rows = vec![
        Row::Heading("Goes to".into()),
        choice(parent_name.unwrap_or_else(|| "Master".into()), now == Output::Parent, To::Parent),
    ];
    let others = sends::findable(project, track)
        .into_iter()
        .filter(|target| Some(target.track) != parent);
    rows.extend(others.map(|target| {
        let on = matches!(now, Output::Bus { track, .. } if track == target.track);
        match target.refused {
            Some(why) if !on => sends::refused(&target, why),
            _ => choice(target.name, on, To::Bus(target.track)),
        }
    }));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> TrackId {
        TrackId(n)
    }

    fn song() -> ProjectState {
        let snare = Track {
            parent: Some(id(1)),
            ..Track::new(id(2), "Snare")
        };
        ProjectState::from_parts(
            [
                Track::new(id(1), "Drums"),
                snare,
                Track::new(id(3), "Kick"),
                Track::new(id(4), "Crush"),
            ],
            [],
        )
    }

    fn done(project: &ProjectState, edit: &Edit) -> ProjectState {
        let Edit::Together(actions) = edit else {
            panic!("one step: {edit:?}")
        };
        project.apply_all(actions).expect("every choice offered is allowed")
    }

    fn picked(rows: &[Row], named: &str) -> Edit {
        fn all(rows: &[Row]) -> Vec<&Row> {
            rows.iter()
                .flat_map(|row| if let Row::Sub(_, inside) = row { all(inside) } else { vec![row] })
                .collect()
        }
        let row = all(rows).into_iter().find_map(|row| match row {
            Row::Pick { label, edit, .. } if label == named => Some(edit.clone()),
            _ => None,
        });
        row.unwrap_or_else(|| panic!("no {named} in {rows:?}"))
    }

    #[test]
    fn returns_are_wet_and_complete_in_one_step() {
        let before = song();
        for name in ["Delay", "Reverb", "Compressor"] {
            let after = done(&before, &picked(&menu(&before, id(3), &[id(2), id(3)]), name));
            let to = crate::fresh_track(&before);
            assert_eq!(after.routing.receives(to).count(), 2);
            assert!(after.mixer.strip(to).gain > 0.0);
            let chain = after.effects.chain(effect_chains::Owner::Track(to)).unwrap();
            let block = &chain.lanes[0].blocks[0];
            assert_eq!(block.wet, 1.0);
            assert_eq!(block.params["mix"], 1.0);
        }
    }

    #[test]
    fn a_track_goes_on_a_bus_to_another_and_back() {
        let song = song();
        assert_eq!((label(&song, id(2)), label(&song, id(3))), ("Drums".into(), "Master".into()));
        let crushed = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        assert_eq!(label(&crushed, id(3)), "Crush");
        assert!(!crushed.routing.parent_send(id(3)), "only through the bus, not beside it");
        let nowhere = done(&crushed, &picked(&menu(&crushed, id(3), &[]), "Nowhere"));
        assert_eq!((output(&nowhere, id(3)), nowhere.routing.sends().len()), (Output::Nowhere, 0));
        let card = done(&crushed, &picked(&menu(&crushed, id(3), &[]), "Outputs 3/4"));
        assert_eq!(
            (label(&card, id(3)), card.routing.sends().len()),
            ("Out 3/4".into(), 1),
            "moved, not added to"
        );
        let back = done(&card, &picked(&menu(&card, id(3), &[]), "Master"));
        assert_eq!((output(&back, id(3)), back.routing.sends().len()), (Output::Parent, 0));
    }

    #[test]
    fn a_parallel_return_keeps_every_output_and_starts_silent() {
        let song = song();
        let dry = done(&song, &new_bus(&song, &[id(3)]));
        let wet = done(&dry, &picked(&menu(&dry, id(2), &[id(2), id(3)]), "New parallel return"));
        let bus = wet.tracks.all().last().unwrap();
        assert_eq!(bus.name, "Return");
        assert_eq!(wet.mixer.strip(bus.id).gain, 0.0);
        assert_eq!(wet.routing.receives(bus.id).count(), 2);
        for from in [id(2), id(3)] {
            assert_eq!(output(&wet, from), output(&dry, from));
            let send = crate::faders::send(&wet, bus.id, from).unwrap();
            assert_eq!(send.output, Some(false));
            assert_eq!(send.tap, Tap::PostFader);
            assert_eq!(send.gain, 1.0);
        }
        let again = done(&wet, &picked(&menu(&wet, id(4), &[id(2), id(3)]), "New parallel return"));
        let next = again.tracks.all().last().unwrap();
        assert_eq!(next.name, "Return 2");
        assert_eq!(again.routing.receives(next.id).count(), 1);
    }

    #[test]
    fn the_tracks_picked_go_on_a_new_bus_together() {
        let song = song();
        let bussed = done(&song, &picked(&menu(&song, id(2), &[id(2), id(3)]), "New bus"));
        let bus = bussed.tracks.all().last().expect("the bus");
        assert_eq!(bus.name, "Bus");
        assert_eq!([2, 3, 4].map(|n| label(&bussed, id(n))), ["Bus", "Bus", "Master"]);
        let again = done(&bussed, &picked(&menu(&bussed, id(4), &[]), "New bus"));
        assert_eq!(again.tracks.all().last().expect("another").name, "Bus 2");
    }

    /// On a bus with a reverb's send beside it, older or newer than the way
    /// out: the output is the bus, and only that send goes when it changes.
    #[test]
    fn a_reverbs_send_is_never_taken_for_the_output() {
        let send = |song: &ProjectState, to| {
            let Edit::Project(add) = sends::add(song, id(3), to) else {
                panic!("one")
            };
            song.apply(&add).expect("sends")
        };
        let on_bus = |song: &ProjectState| done(song, &picked(&menu(song, id(3), &[]), "Drums"));
        for song in [on_bus(&send(&song(), id(4))), send(&on_bus(&song()), id(4))] {
            assert_eq!(label(&song, id(3)), "Drums");
            let back = done(&song, &picked(&menu(&song, id(3), &[]), "Master"));
            let left: Vec<_> = back.routing.sends_from(id(3)).map(Send::to_track_id).collect();
            assert_eq!((output(&back, id(3)), left), (Output::Parent, vec![Some(id(4))]));
        }
        // An import doesn't say which: the one turned down is the reverb's.
        let mut old = song();
        for (n, to, gain) in [(1, 4, 0.3), (2, 1, 1.0)] {
            let send = Send {
                gain,
                ..Send::to_track(SendId(n), id(3), id(to))
            };
            old = old.apply(&RoutingAction::AddSend { send }.into()).expect("sends");
        }
        old = old
            .apply(&RoutingAction::SetParentSend { track: id(3), on: false }.into())
            .expect("off");
        assert_eq!(label(&old, id(3)), "Drums");
    }

    #[test]
    fn a_track_whose_bus_goes_is_on_the_master_again() {
        let song = song();
        let bussed = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        let going = [id(4)];
        let mut actions = buses_gone(&bussed, &going);
        assert_eq!(actions.len(), 1, "the snare is in its folder still");
        actions.push(TrackAction::RemoveTrack { id: id(4) }.into());
        let after = bussed.apply_all(&actions).expect("goes");
        assert_eq!((label(&after, id(3)), after.routing.sends().len()), ("Master".into(), 0));
        assert_eq!(buses_gone(&bussed, &[id(4), id(3)]), []);
    }

    /// A track with sends to two effects put on the second as its output is
    /// on that one, whichever was made first.
    #[test]
    fn a_send_there_already_becomes_the_output() {
        let mut song = song();
        for to in [1, 4] {
            let Edit::Project(add) = sends::add(&song, id(3), id(to)) else {
                panic!("one")
            };
            song = song.apply(&add).expect("sends");
        }
        let on = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        assert_eq!((label(&on, id(3)), on.routing.sends().len()), ("Crush".into(), 2));
        let back = done(&on, &picked(&menu(&on, id(3), &[]), "Master"));
        let left: Vec<_> = back.routing.sends().iter().map(Send::to_track_id).collect();
        assert_eq!(left, [Some(id(1))]);
    }

    /// An effect's send stays, at its level, wherever the track goes, though
    /// its folder was switched off to hear the effect alone.
    #[test]
    fn an_effects_send_is_no_output_with_the_folder_off() {
        let song = song();
        let Edit::Project(add) = sends::add(&song, id(3), id(4)) else {
            panic!("one")
        };
        let mut alone = song.apply(&add).expect("sends");
        let send = alone.routing.sends()[0].id;
        for action in [
            RoutingAction::SetSendLevel { id: send, gain: 0.25 },
            RoutingAction::SetParentSend { track: id(3), on: false },
        ] {
            alone = alone.apply(&action.into()).expect("sets");
        }
        assert_eq!(output(&alone, id(3)), Output::Nowhere);
        let back = done(&alone, &picked(&menu(&alone, id(3), &[]), "Master"));
        assert_eq!(back.routing.sends(), alone.routing.sends());
        let on = done(&back, &picked(&menu(&back, id(3), &[]), "Crush"));
        let levels: Vec<_> = on.routing.sends().iter().map(|send| (send.output, send.gain)).collect();
        assert_eq!(levels, [(Some(false), 0.25), (Some(true), 1.0)], "on the bus at unity");
    }

    /// A track on a bus whose folder was switched on again plays twice: the
    /// next pick leaves it one way out.
    #[test]
    fn a_pick_leaves_one_way_out() {
        let song = song();
        let bussed = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        let twice = bussed
            .apply(&RoutingAction::SetParentSend { track: id(3), on: true }.into())
            .expect("on");
        let master = done(&twice, &picked(&menu(&twice, id(3), &[]), "Master"));
        assert_eq!(master.routing.sends(), []);
        let new = done(&twice, &new_bus(&twice, &[id(3)]));
        assert_eq!((label(&new, id(3)), new.routing.sends().len()), ("Bus".into(), 1));
    }

    #[test]
    fn a_muted_output_picked_again_is_heard_again() {
        let song = song();
        let bussed = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        let send = bussed.routing.sends()[0].id;
        let muted = bussed
            .apply(&RoutingAction::SetSendMute { id: send, muted: true }.into())
            .expect("mutes");
        assert_eq!(label(&muted, id(3)), "Crush");
        let again = done(&muted, &picked(&menu(&muted, id(3), &[]), "Crush"));
        assert_eq!(again.routing.sends(), bussed.routing.sends());
    }

    /// A send that's an effect's (not the way out) stays when the output moves.
    #[test]
    fn an_effects_send_isnt_the_output() {
        let mut song = song();
        let Edit::Project(add) = sends::add(&song, id(3), id(4)) else {
            panic!("one")
        };
        song = song.apply(&add).expect("sends");
        assert_eq!(output(&song, id(3)), Output::Parent);
        let pre = RoutingAction::SetSendTap {
            id: song.routing.sends()[0].id,
            tap: Tap::PreFader,
        };
        song = song.apply(&pre.into()).expect("taps");
        let bussed = done(&song, &new_bus(&song, &[id(3)]));
        assert_eq!((label(&bussed, id(3)), bussed.routing.sends().len()), ("Bus".into(), 2));
    }

    /// Typed for, what other tracks go to comes before what nothing does, and
    /// where the track goes now is ticked; one with a name another has says
    /// its folder.
    #[test]
    fn what_typing_finds_has_the_buses_first_and_where_it_goes_ticked() {
        let named = |rows: &[Row]| rows.iter().map(|row| row.label().to_owned()).collect::<Vec<_>>();
        let song = done(&song(), &picked(&menu(&song(), id(3), &[]), "Crush"));
        let rows = finds(&song, id(2), &[]);
        assert_eq!(named(&rows), ["Goes to", "Drums", "Crush", "Kick"], "its folder, the bus, the rest");
        assert!(matches!(&rows[1], Row::Pick { checked: true, .. }), "{rows:?}");
        let there = done(&song, &picked(&rows, "Crush"));
        assert_eq!(label(&there, id(2)), "Crush");
        assert!(matches!(&finds(&there, id(2), &[])[2], Row::Pick { checked: true, .. }));
        // The bus itself: what goes to it can't be where it goes.
        assert_eq!(
            named(&finds(&there, id(4), &[]))[2..],
            ["Drums", "Snare  would feed back", "Kick  would feed back"]
        );
        let twins = there
            .apply(
                &TrackAction::RenameTrack {
                    id: id(3),
                    name: "Snare".into(),
                }
                .into(),
            )
            .expect("renamed");
        assert_eq!(
            named(&finds(&twins, id(1), &[])),
            ["Goes to", "Master", "Crush", "Snare  in Drums", "Snare"]
        );
    }

    /// A kick and a snare each with a verb of its own that has a room in it:
    /// "Room in Verb" twice is no answer, so the folder over it is said too.
    #[test]
    fn rooms_in_verbs_of_one_name_say_whose_verb() {
        let within = |n, name: &str, over| Track {
            parent: Some(id(over)),
            ..Track::new(id(n), name)
        };
        let song = ProjectState::from_parts(
            [
                Track::new(id(1), "Kick"),
                within(2, "Verb", 1),
                within(3, "Room", 2),
                Track::new(id(4), "Snare"),
                within(5, "Verb", 4),
                within(6, "Room", 5),
                within(7, "Plate", 5),
                Track::new(id(8), "Vocal"),
            ],
            [],
        );
        let rows = finds(&song, id(8), &[]);
        let said: Vec<&str> = rows
            .iter()
            .map(Row::label)
            .filter(|label| label.contains("Verb") || *label == "Plate")
            .collect();
        assert_eq!(
            said,
            [
                "Verb  in Kick",
                "Verb  in Snare",
                "Room  in Verb, Kick",
                "Room  in Verb, Snare",
                "Plate"
            ]
        );
    }

    /// Sent to by typing: every track picked, once each, whatever goes there
    /// already as it is.
    #[test]
    fn a_track_found_is_sent_to_once() {
        let song = song();
        let sent = done(&song, &picked(&sends::finds(&song, id(3), &[id(2), id(3)]), "Crush"));
        let from: Vec<_> = sent
            .routing
            .receives(id(4))
            .map(|send| (send.from, send.gain, send.output))
            .collect();
        assert_eq!(from, [(id(2), 1.0, Some(false)), (id(3), 1.0, Some(false))]);
        assert_eq!(
            (label(&sent, id(2)), label(&sent, id(3))),
            ("Drums".into(), "Master".into()),
            "beside where it goes"
        );
        let rows = sends::finds(&sent, id(3), &[]);
        assert!(
            matches!(&rows[1], Row::Pick { label, checked: true, .. } if label == "Crush"),
            "{rows:?}"
        );
        assert_eq!(done(&sent, &picked(&rows, "Crush")), sent, "there already: as it was");
        // Its own folder hears it already.
        assert_eq!(done(&song, &picked(&sends::finds(&song, id(2), &[]), "Drums")), song);
        let send = sent.routing.receives(id(4)).next().expect("one").id;
        let muted = sent
            .apply(&RoutingAction::SetSendMute { id: send, muted: true }.into())
            .expect("mutes");
        assert_eq!(
            done(&muted, &picked(&sends::finds(&muted, id(2), &[]), "Crush")),
            sent,
            "heard again"
        );
    }

    #[test]
    fn a_bus_that_would_feed_back_is_dim() {
        let song = song();
        let song = done(&song, &picked(&menu(&song, id(3), &[]), "Crush"));
        let rows = menu(&song, id(4), &[]);
        fn dims(rows: &[Row]) -> bool {
            rows.iter().any(|row| match row {
                Row::Dim(label) => label.starts_with("Kick"),
                Row::Sub(_, inside) => dims(inside),
                _ => false,
            })
        }
        assert!(dims(&rows), "{rows:?}");
    }

    /// More buses than the list shows: lists of them, each named by its first
    /// and last bus alone, and those that would feed back in one at the end.
    #[test]
    fn many_buses_are_named_by_name_and_the_refused_ones_come_last() {
        let tracks = (1..=12).map(|n| track::Track::new(id(n), format!("Bus {n}")));
        let mut song = ProjectState::from_parts(tracks, []);
        // Each goes to the next, so what's before one can't be where it goes.
        for n in 1..12 {
            song = done(&song, &Edit::Together(put(&song, &[id(n)], To::Bus(id(n + 1)))));
        }
        let rows = routing(&song, id(4), &[]);
        let at = rows.iter().position(|row| row.label() == "Buses").expect("some");
        let labels: Vec<&str> = rows[at + 1..]
            .iter()
            .take_while(|row| !row.label().is_empty())
            .map(Row::label)
            .collect();
        assert_eq!(labels, ["Bus 5 … Bus 9", "Bus 10 … Bus 12", "Would feed back: 2"]);
        let few = routing(&song, id(9), &[]);
        assert!(few.iter().any(|row| row.label() == "Would feed back: 7"), "{few:?}");
    }
}

/// Whether a complete mono or stereo destination exists on this device.
pub fn available(start: u32, count: u32, width: u16) -> bool {
    matches!(count, 1 | 2) && start.saturating_add(count) <= u32::from(width)
}

/// A hardware assignment in the overview. A track may keep its main
/// output and send a second copy, or move its output to this destination.
pub fn hardware(project: &ProjectState, strip: mixer::StripId, start: u32, count: u32, main: bool) -> Vec<ProjectAction> {
    let outputs = Channels { start, count };
    if let mixer::StripId::Track(id) = strip {
        if main {
            return put(project, &[id], To::Card(outputs));
        }
        let send = Send::new(sends::fresh(project), id, Destination::Hardware { outputs }).beside();
        return vec![RoutingAction::AddSend { send }.into()];
    }
    let mut next = project.mixer.master_outputs.clone();
    if let Some(index) = next.iter().position(|o| o.outputs == outputs) {
        next.remove(index);
    } else {
        next.push(mixer::MasterOutput {
            outputs,
            ..Default::default()
        });
    }
    vec![mixer::MixerAction::SetMasterOutputs { outputs: next }.into()]
}

/// A hardware send beyond the open device. Kept on the strip.
pub fn unavailable(project: &ProjectState, id: SendId, width: u16) -> bool {
    project
        .routing
        .send(id)
        .is_some_and(|s| matches!(s.to,Destination::Hardware{outputs} if !available(outputs.start,outputs.count,width)))
}

pub const OUTPUTS: u32 = routing::MAX_CHANNELS;
