//! Several people's copies of one project: what a merge keeps, whose step
//! undo takes back, and a hundred copies converging over a lossy network.

use crate::ProjectDocument;
use item::{Item, ItemAction, ItemId, KindValue};
use marker::{MarkId, Marker, MarkerAction};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, ProjectState};
use routing::{RoutingAction, Send, SendId};
use track::{Track, TrackAction, TrackId};

fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), KindValue::Text("kick.wav".into()));
    kick.data.insert("gain".into(), KindValue::Number(1.0));
    ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], [kick])
}

/// Bring two copies up to date with each other.
fn sync(a: &ProjectDocument, b: &ProjectDocument) {
    let (for_b, for_a) = (a.missing_from(&b.version()), b.missing_from(&a.version()));
    a.import_all(&[for_a]);
    b.import_all(&[for_b]);
}

fn two_copies() -> (ProjectDocument, ProjectDocument) {
    let (cody, carter) = (ProjectDocument::new(1), ProjectDocument::new(2));
    cody.execute_all(&song().building_actions()).unwrap();
    sync(&cody, &carter);
    assert_eq!(carter.state(), song());
    (cody, carter)
}

#[test]
fn edits_to_different_fields_of_one_item_both_survive() {
    let (cody, carter) = two_copies();
    cody.execute_all(&[ItemAction::MoveItem {
        id: ItemId(10),
        track: TrackId(1),
        position: 5.0,
    }
    .into()])
        .unwrap();
    let mut data = carter.state().items.get(ItemId(10)).unwrap().data.clone();
    data.insert("gain".into(), KindValue::Number(0.5));
    carter
        .execute_all(&[ItemAction::SetItemData { id: ItemId(10), data }.into()])
        .unwrap();
    sync(&cody, &carter);
    let merged = cody.state();
    assert_eq!(merged, carter.state());
    let item = merged.items.get(ItemId(10)).unwrap();
    assert_eq!(
        (item.position, &item.data["gain"]),
        (5.0, &KindValue::Number(0.5)),
        "a move and a gain change"
    );
    assert_eq!(item.data["source"], KindValue::Text("kick.wav".into()));
}

#[test]
fn two_people_reordering_at_once_never_duplicate_a_track() {
    let (cody, carter) = two_copies();
    cody.execute_all(&[TrackAction::MoveTrack {
        id: TrackId(2),
        to: 0,
        parent: None,
    }
    .into()])
        .unwrap();
    carter
        .execute_all(&[TrackAction::AddTrack {
            track: Track::new(TrackId(3), "Keys"),
        }
        .into()])
        .unwrap();
    sync(&cody, &carter);
    let ids: Vec<u64> = cody.state().tracks.all().iter().map(|track| track.id.0).collect();
    assert_eq!(ids, [2, 1, 3]);
    assert_eq!(cody.state(), carter.state());
}

#[test]
fn undo_takes_back_your_own_step_and_leaves_theirs() {
    let (cody, carter) = two_copies();
    cody.execute_all(&[MixerAction::SetMute {
        id: TrackId(1).into(),
        muted: true,
    }
    .into()])
        .unwrap();
    carter
        .execute_all(&[MixerAction::SetVolume {
            id: TrackId(2).into(),
            gain: 0.5,
        }
        .into()])
        .unwrap();
    sync(&cody, &carter);
    let change = cody.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    carter.import_all(&[change]);
    for copy in [&cody, &carter] {
        let mixer = copy.state().mixer;
        assert!(!mixer.strip(TrackId(1)).muted, "Cody's mute is taken back");
        assert_eq!(mixer.strip(TrackId(2)).gain, 0.5, "Carter's volume stays");
    }
}

#[test]
fn every_change_reaches_whoever_follows_the_document() {
    let (cody, carter) = two_copies();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    carter.on_change(move |project| log.lock().unwrap().push(project.mixer.strip(TrackId(1)).muted));
    let change = cody
        .execute_all(&[MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }
        .into()])
        .unwrap();
    carter.import_all(&[change]);
    carter.execute_all(&[ProjectAction::History(HistoryAction::Redo)]).unwrap_err();
    carter
        .execute_all(&[MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: false,
        }
        .into()])
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        [true, false],
        "an import and an action; a refusal isn't a change"
    );
}

/// A small deterministic random number generator, so the test repeats.
struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The testing page's shared-state test: 100 copies, 600 edits at random,
/// a fifth of the messages lost; then a round of repair (each copy asks a
/// neighbour for what it's missing) until nothing changes. Every copy ends
/// identical, and holds every edit that wasn't refused.
#[test]
fn a_hundred_copies_converge_over_a_lossy_network() {
    const COPIES: usize = 100;
    let mut random = Random(0x5EED);
    let copies: Vec<ProjectDocument> = (0..COPIES).map(|n| ProjectDocument::new(n as u64 + 1)).collect();
    let start = copies[0].execute_all(&song().building_actions()).unwrap();
    copies[1..].iter().for_each(|copy| copy.import_all(std::slice::from_ref(&start)));
    let (mut sent, mut lost, mut next_item) = (0, 0, 100_u64);
    for _ in 0..600 {
        let who = random.below(COPIES);
        let state = copies[who].state();
        let items = state.items.all();
        let track = TrackId(1 + random.below(2) as u64);
        let action: ProjectAction = match (random.below(10), items.is_empty()) {
            (0..=2, _) | (_, true) => {
                next_item += 1;
                ItemAction::AddItem {
                    item: Item::new(ItemId(next_item), track, "audio", random.below(60) as f64, 1.0),
                }
                .into()
            }
            (3..=6, _) => ItemAction::MoveItem {
                id: items[random.below(items.len())].id,
                track,
                position: random.below(60) as f64,
            }
            .into(),
            (7, _) => MixerAction::SetVolume {
                id: track.into(),
                gain: random.below(4) as f64 / 4.0,
            }
            .into(),
            (8, _) => MarkerAction::AddMarker {
                marker: Marker::new(MarkId(next_item), random.below(60) as f64, "m"),
            }
            .into(),
            _ => ItemAction::RemoveItem {
                id: items[random.below(items.len())].id,
            }
            .into(),
        };
        let Ok(change) = copies[who].execute_all(&[action]) else { continue };
        // Gossip to five copies at random; one message in five never arrives.
        for _ in 0..5 {
            sent += 1;
            if random.below(5) == 0 {
                lost += 1;
                continue;
            }
            copies[random.below(COPIES)].import_all(std::slice::from_ref(&change));
        }
    }
    // Repair: each copy asks the next round the ring for what it lacks,
    // until a whole round brings nothing new.
    let mut rounds = 0;
    loop {
        rounds += 1;
        let versions: Vec<Vec<u8>> = copies.iter().map(ProjectDocument::version).collect();
        for n in 0..COPIES {
            let next = (n + 1) % COPIES;
            copies[n].import_all(&[copies[next].missing_from(&versions[n])]);
        }
        if copies.iter().map(ProjectDocument::version).eq(versions) {
            break;
        }
        assert!(rounds < 2 * COPIES, "repair finishes");
    }
    let first = copies[0].state();
    assert!(copies.iter().all(|copy| copy.state() == first), "every copy is identical");
    assert!(lost > sent / 10, "messages really were lost: {lost} of {sent}");
    assert!(first.items.all().len() > 10, "and the edits are there");
}

#[test]
fn edits_to_different_fields_of_one_send_both_survive() {
    let (cody, carter) = two_copies();
    cody.execute_all(&[RoutingAction::AddSend {
        send: Send::to_track(SendId(1), TrackId(1), TrackId(2)),
    }
    .into()])
        .unwrap();
    sync(&cody, &carter);
    cody.execute_all(&[RoutingAction::SetSendLevel { id: SendId(1), gain: 0.5 }.into()])
        .unwrap();
    carter
        .execute_all(&[RoutingAction::SetSendPan { id: SendId(1), pan: -1.0 }.into()])
        .unwrap();
    sync(&cody, &carter);
    assert_eq!(cody.state(), carter.state());
    let send = cody.state().routing.send(SendId(1)).unwrap().clone();
    assert_eq!((send.gain, send.pan), (0.5, -1.0));
}

#[test]
fn a_document_from_step_two_reads_its_tracks_levels_into_the_mixer() {
    let doc = loro::LoroDoc::new();
    let record = doc.get_map("tracks").insert_container("4", loro::LoroMap::new()).unwrap();
    record.insert("name", "Bass").unwrap();
    record.insert("gain", 0.5).unwrap();
    record.insert("muted", true).unwrap();
    doc.get_movable_list("track-order").insert(0, "4").unwrap();
    doc.commit();
    let copy = ProjectDocument::new(9);
    copy.import_all(&[doc.export(loro::ExportMode::all_updates()).unwrap()]);
    let strip = copy.state().mixer.strip(TrackId(4));
    assert_eq!((strip.gain, strip.muted, strip.pan), (0.5, true, 0.0));
}

#[test]
fn a_lane_renamed_by_one_and_a_comp_swiped_by_another_both_survive() {
    use comping::{Area, CompId, CompingAction as C, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    let on = |action| {
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(1)),
            action,
        })
    };
    let (cody, carter) = two_copies();
    cody.execute_all(&[
        on(C::AddLane {
            lane: Lane::new(LaneId(1), "Take 1"),
            at: None,
        }),
        on(C::CreateComp {
            id: CompId(1),
            name: "C1".into(),
        }),
    ])
    .unwrap();
    sync(&cody, &carter);
    cody.execute_all(&[on(C::RenameLane {
        id: LaneId(1),
        name: "Keeper".into(),
    })])
    .unwrap();
    carter
        .execute_all(&[on(C::AddCompArea {
            comp: CompId(1),
            area: Area::new(0.0, 2.0, LaneId(1)),
        })])
        .unwrap();
    sync(&cody, &carter);
    assert_eq!(cody.state(), carter.state());
    let comping = cody.state().comping(Owner::Track(TrackId(1)));
    assert_eq!(comping.lane(LaneId(1)).unwrap().name, "Keeper");
    assert_eq!(comping.comp(CompId(1)).unwrap().areas.len(), 1);
}

#[test]
fn a_tempo_edit_and_a_move_of_a_beats_item_merge_onto_its_beats() {
    let (cody, carter) = two_copies();
    let beats = ProjectAction::from(timebase::TimebaseAction::SetProjectTimebase {
        timebase: timebase::Timebase::Beats,
    });
    cody.execute_all(&[beats]).unwrap();
    sync(&cody, &carter);
    // Cody moves the kick to 2 s (beat 4 at 120); Carter halves the tempo.
    cody.execute_all(&[ItemAction::MoveItem {
        id: ItemId(10),
        track: TrackId(1),
        position: 2.0,
    }
    .into()])
        .unwrap();
    carter
        .execute_all(&[tempo_map::TempoAction::SetSongTempo { bpm: 60.0 }.into()])
        .unwrap();
    sync(&cody, &carter);
    let merged = cody.state();
    assert_eq!(merged, carter.state());
    let kick = merged.items.get(ItemId(10)).unwrap();
    assert_eq!(kick.beats.map(|beats| beats.position), Some(4.0), "the move's beat");
    assert_eq!(kick.position, 4.0, "beat 4 at the new tempo");
}

#[test]
fn every_item_field_is_stored_and_read_back() {
    let copy = ProjectDocument::new(1);
    copy.execute_all(&song().building_actions()).unwrap();
    let id = ItemId(10);
    copy.execute_all(&[
        ItemAction::SetFadeShape {
            id,
            end: item::FadeEnd::In,
            shape: item::FadeShape::FastEndSteep,
            curve: 0.25,
        }
        .into(),
        ItemAction::SetItemTimebase {
            id,
            timebase: Some(timebase::Timebase::BeatsStretch),
        }
        .into(),
        ItemAction::SetItemRuler {
            id,
            ruler: timebase::Ruler::from_igntempo(true, 90.0, 6, 8),
        }
        .into(),
        ItemAction::SetSnapOffset { id, seconds: 0.5 }.into(),
        ItemAction::SetItemGroup { id, group: Some(3) }.into(),
        ItemAction::SetLoopSource { id, looped: true }.into(),
        ItemAction::SetReverse { id, reversed: true }.into(),
        ItemAction::SetPitch { id, semitones: -3.0 }.into(),
        ItemAction::SetPreservePitch { id, preserve: false }.into(),
        ItemAction::AddStretchMarker {
            id,
            marker: item::StretchMarker {
                slope: 0.5,
                ..item::StretchMarker::new(0.5, 0.75)
            },
        }
        .into(),
        ItemAction::SetItemColor { id, color: Some(0x22c55e) }.into(),
        ItemAction::SetItemNotes { id, notes: "keep".into() }.into(),
        ItemAction::SetItemLock { id, locked: true }.into(),
    ])
    .unwrap();
    let expected = copy.state();
    let other = ProjectDocument::new(2);
    other.import_all(&[copy.missing_from(&other.version())]);
    assert_eq!(other.state(), expected);
    let kick = expected.items.get(id).unwrap();
    assert!(kick.locked && kick.reversed && kick.loop_source && !kick.preserve_pitch && kick.beats.is_some());
    assert_eq!(
        (kick.fade_in.shape, kick.stretch_markers.len(), kick.color, kick.group),
        (item::FadeShape::FastEndSteep, 1, Some(0x22c55e), Some(3))
    );
    let tracks = ProjectAction::from(timebase::TimebaseAction::SetTrackTimebase {
        track: TrackId(2),
        timebase: Some(timebase::Timebase::Time),
    });
    copy.execute_all(&[tracks]).unwrap();
    other.import_all(&[copy.missing_from(&other.version())]);
    assert_eq!(other.state().timebases.track(TrackId(2)), Some(timebase::Timebase::Time));
}

#[test]
fn two_people_marking_two_events_of_one_edit_group_both_keep_their_mark() {
    use editing::{ClassLabel, EditGroup, EditGroupId, EditingAction as E, Event, EventId, EventMark, GroupTrack, Preset};
    let (cody, carter) = two_copies();
    let g = EditGroupId(1);
    let mut group = EditGroup::new(g, "Kit", Preset::plain());
    group.tracks = vec![GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")])];
    group.events = vec![
        Event::new(EventId::new("a"), ClassLabel::new("Kick"), 1.0),
        Event::new(EventId::new("b"), ClassLabel::new("Kick"), 2.0),
    ];
    cody.execute_all(&[E::AddEditGroup { group }.into()]).unwrap();
    sync(&cody, &carter);
    let ghost = |id: &str| E::MarkEvents {
        id: g,
        ids: vec![EventId::new(id)],
        mark: EventMark {
            ghost: Some(true),
            ..EventMark::default()
        },
    };
    cody.execute_all(&[ghost("a").into()]).unwrap();
    carter.execute_all(&[ghost("b").into()]).unwrap();
    sync(&cody, &carter);
    assert_eq!(cody.state(), carter.state());
    let marked = cody.state();
    let group = marked.editing.group(g).unwrap();
    assert!(
        group.events.iter().all(|event| event.flags.contains(&editing::Flag::Ghost)),
        "both marks kept"
    );
}

#[test]
fn two_people_editing_two_cues_and_two_fixtures_both_keep_their_change() {
    use fixture::{Attribute, ChannelMap, Fixture, FixtureAction as F, FixtureType};
    use patch::PatchAction as P;
    use show::{Cue, CueId, CueListId, CueTiming, ShowAction as S};
    let (one, other) = two_copies();
    let list = CueListId(1);
    let fixture = |chan| Fixture {
        chan,
        fixture_type: "Par".into(),
        mode: "7ch".into(),
        name: String::new(),
    };
    let mut setup: Vec<ProjectAction> = vec![
        F::AddType {
            fixture_type: FixtureType::new("Par", "7ch", ChannelMap::new(7, vec![(0, Attribute::Dimmer)])),
        }
        .into(),
        S::AddList { list, name: "Song".into() }.into(),
    ];
    for n in 1..=2 {
        setup.push(
            P::AddFixture {
                fixture: fixture(n),
                address: None,
                force: false,
            }
            .into(),
        );
        setup.push(
            S::AddCue {
                list,
                index: 9,
                cue: Cue::new(CueId(n.into()), "cue"),
            }
            .into(),
        );
    }
    one.execute_all(&setup).unwrap();
    sync(&one, &other);
    one.execute_all(&[
        S::SetCueName {
            list,
            cue: CueId(1),
            name: "Open".into(),
        }
        .into(),
        P::SetLabel {
            chan: 1,
            label: "SL".into(),
        }
        .into(),
    ])
    .unwrap();
    other
        .execute_all(&[
            S::SetTiming {
                list,
                cue: CueId(2),
                fade_secs: 3.0,
                timing: CueTiming::default(),
            }
            .into(),
            P::SetGel {
                chan: 2,
                gel: "R02".into(),
            }
            .into(),
        ])
        .unwrap();
    sync(&one, &other);
    assert_eq!(one.state(), other.state());
    let both = one.state();
    let cues = &both.show.list(list).unwrap().cues;
    assert_eq!((cues[0].name.as_str(), cues[1].fade_secs), ("Open", 3.0), "both cue edits kept");
    assert_eq!(
        (both.patch.get(1).unwrap().label.as_str(), both.patch.get(2).unwrap().gel.as_str()),
        ("SL", "R02")
    );
}

#[test]
fn large_step_views_reverse_only_at_their_exact_version() {
    reversible_view(true);
}

#[test]
fn large_step_views_reverse_in_place() {
    reversible_view(false);
}

fn reversible_view(apart: bool) {
    use project::Project;
    use std::sync::Arc;

    let window = ProjectDocument::new(1);
    let peer = ProjectDocument::new(2);
    let original = ProjectState::from_parts(
        [Track::new(TrackId(1), "Kit")],
        (1..=1000).map(|id| Item::new(ItemId(id), TrackId(1), "audio", id as f64, 1.0)),
    );
    window.execute_all(&original.building_actions()).unwrap();
    if apart {
        window.read_apart(1);
    }
    let moves = || {
        (1..=1000)
            .map(|id| {
                ItemAction::MoveItem {
                    id: ItemId(id),
                    track: TrackId(1),
                    position: id as f64 + 0.25,
                }
                .into()
            })
            .collect()
    };
    Project::execute_all(&window, moves()).unwrap();
    let pair = window.step_view().unwrap();
    assert_eq!(*pair.before, original);
    assert_eq!(*pair.after, window.state());
    assert!(!pair.undone && !pair.writing);
    {
        // The writer between two jobs or a read on the other thread
        // must not appear to be a replacement of the project.
        let _reading = window.copy();
        assert!(Arc::ptr_eq(&window.step_view().unwrap().before, &pair.before));
    }
    for direction in [HistoryAction::Undo, HistoryAction::Redo] {
        Project::execute(&window, ProjectAction::History(direction)).unwrap();
        let reversed = window.step_view().unwrap();
        assert_eq!(reversed.undone, direction == HistoryAction::Undo);
        assert!(Arc::ptr_eq(&reversed.before, &pair.before));
        assert!(Arc::ptr_eq(&reversed.after, &pair.after));
        let expected = if reversed.undone { &pair.before } else { &pair.after };
        let start = std::time::Instant::now();
        let latest = loop {
            let latest = window.latest();
            if latest.current {
                break latest.project;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::yield_now();
        };
        assert_eq!(latest, **expected);
        assert!(latest.items.shares(&expected.items));
        assert_eq!(window.state(), **expected);
    }
    sync(&window, &peer);
    let mut data = peer.state().items.get(ItemId(1)).unwrap().data.clone();
    data.insert("gain".into(), KindValue::Number(0.75));
    peer.execute_all(&[ItemAction::SetItemData { id: ItemId(1), data }.into()]).unwrap();
    sync(&peer, &window);
    assert!(window.step_view().is_none());
    Project::execute(&window, ProjectAction::History(HistoryAction::Undo)).unwrap();
    let read = window.state();
    let first = read.items.get(ItemId(1)).unwrap();
    assert_eq!(first.position, 1.0);
    assert_eq!(first.data["gain"], KindValue::Number(0.75));
    assert!(window.step_view().is_none());
    window.begin_group();
    Project::execute_all(&window, moves()).unwrap();
    window.end_group();
    assert!(window.step_view().is_none());
}

/// The arrangement keeps its layout while the item list is the same one: an
/// edit of something else, and its undo, must not swap it for an equal one.
#[test]
fn a_colour_and_its_undo_keep_the_item_list_after_an_item_moved() {
    use project::Project;
    for apart in [false, true] {
        let window = ProjectDocument::new(1);
        window.execute_all(&song().building_actions()).unwrap();
        if apart {
            window.read_apart(1);
        }
        let shown = || {
            let start = std::time::Instant::now();
            loop {
                let latest = window.latest();
                if latest.current {
                    break latest.project;
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        let moved = ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(1),
            position: 2.0,
        };
        let colour = MixerAction::SetColor {
            id: TrackId(1),
            color: Some(77),
        };
        for undone in [false, true] {
            Project::execute(&window, moved.clone().into()).unwrap();
            let mut items = shown().items;
            if undone {
                Project::execute(&window, ProjectAction::History(HistoryAction::Undo)).unwrap();
                items = shown().items;
            }
            for action in [colour.clone().into(), ProjectAction::History(HistoryAction::Undo)] {
                Project::execute(&window, action.clone()).unwrap();
                assert!(shown().items.shares(&items), "apart {apart}, move undone {undone}: {action:?}");
            }
        }
    }
}

/// An item somebody else changed between a move and a colour is shown, and
/// neither the colour nor its undo brings back the list from before it.
#[test]
fn an_item_edit_from_elsewhere_is_kept_by_the_colour_after_it() {
    use project::Project;
    for apart in [false, true] {
        let window = ProjectDocument::new(1);
        let peer = ProjectDocument::new(2);
        window.execute_all(&song().building_actions()).unwrap();
        if apart {
            window.read_apart(1);
        }
        let shown = || {
            let start = std::time::Instant::now();
            loop {
                let latest = window.latest();
                if latest.current {
                    break latest.project;
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        sync(&window, &peer);
        let moved = ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(1),
            position: 2.0,
        };
        Project::execute(&window, moved.into()).unwrap();
        // Not waited for: theirs may reach the reader with the move.
        let mut data = peer.state().items.get(ItemId(10)).unwrap().data.clone();
        data.insert("gain".into(), KindValue::Number(0.75));
        peer.execute_all(&[ItemAction::SetItemData { id: ItemId(10), data }.into()])
            .unwrap();
        sync(&peer, &window);
        let colour = MixerAction::SetColor {
            id: TrackId(1),
            color: Some(77),
        };
        for action in [colour.into(), ProjectAction::History(HistoryAction::Undo)] {
            Project::execute(&window, action).unwrap();
            let project = shown();
            let item = project.items.get(ItemId(10)).unwrap();
            assert_eq!(
                (item.position, &item.data["gain"]),
                (2.0, &KindValue::Number(0.75)),
                "apart {apart}"
            );
            sync(&window, &peer);
            assert_eq!(peer.state(), project);
        }
    }
}

#[test]
fn one_item_and_a_track_rename_each_keep_their_own_reversible_view() {
    use project::Project;
    for apart in [false, true] {
        let window = ProjectDocument::new(1);
        let peer = ProjectDocument::new(2);
        window.execute_all(&song().building_actions()).unwrap();
        assert!(window.step_view().is_none(), "a raw import is not a window step");
        if apart {
            window.read_apart(1);
        }
        for action in [
            ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(1),
                position: 2.0,
            }
            .into(),
            TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Room".into(),
            }
            .into(),
        ] {
            let before = window.state();
            let after = before.apply(&action).unwrap();
            Project::execute(&window, action).unwrap();
            let pair = window.step_view().unwrap();
            assert_eq!(*pair.before, before);
            assert_eq!(*pair.after, after);
            for (direction, expected) in [(HistoryAction::Undo, &before), (HistoryAction::Redo, &after)] {
                Project::execute(&window, ProjectAction::History(direction)).unwrap();
                let view = window.step_view().unwrap();
                assert!(std::sync::Arc::ptr_eq(&view.after, &pair.after));
                assert_eq!(view.undone, direction == HistoryAction::Undo);
                assert_eq!(&window.state(), expected);
                sync(&window, &peer);
                assert_eq!(&peer.state(), expected);
            }
        }
    }
}

#[test]
fn preparing_a_batch_changes_nothing_and_checks_both_version_and_actions() {
    use project::Project as _;
    let moves = |position| {
        vec![
            ItemAction::MoveItem {
                id: ItemId(10),
                track: TrackId(1),
                position,
            }
            .into(),
        ]
    };
    let (window, peer) = two_copies();
    let base = window.version();
    assert_eq!(window.prepare_batch(moves(5.)), Some(song().apply_all(&moves(5.)).unwrap()));
    assert_eq!(window.version(), base);
    assert_eq!(window.state(), song());
    assert!(window.step_view().is_none());
    assert!(window.prepared.lock().unwrap().is_some());
    project::Project::execute_all(&window, moves(5.)).unwrap();
    assert!(window.prepared.lock().unwrap().is_none());
    assert_eq!(window.state(), song().apply_all(&moves(5.)).unwrap());
    window.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(window.state(), song());
    let _ = window.prepare_batch(moves(5.));
    project::Project::execute_all(&window, moves(6.)).unwrap();
    assert_eq!(window.state(), song().apply_all(&moves(6.)).unwrap());
    sync(&window, &peer);
    let _ = window.prepare_batch(moves(7.));
    peer.execute_all(&[MixerAction::SetVolume {
        id: TrackId(2).into(),
        gain: 0.5,
    }
    .into()])
        .unwrap();
    sync(&window, &peer);
    let with_peer = window.state();
    project::Project::execute_all(&window, moves(7.)).unwrap();
    assert_eq!(window.state(), with_peer.apply_all(&moves(7.)).unwrap());
    window.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(window.state(), with_peer);
}
