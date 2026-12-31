//! What the page says over plain songs, what each press asks for, and the
//! page drawn and pressed with no screen, phone, tablet and computer.

use std::cell::RefCell;
use std::rc::Rc;

use comping::{CompingAction, Lane, LaneId};
use headless_window::Headless;
use item::{Item, ItemAction, ItemId, KindValue};
use mixer::MixerAction;
use project::ProjectAction;
use project::lanes::{LaneAction, Owner};
use recording::{PassId, Recorder, RecorderAction, RecorderContext, RecorderStep, recovered};
use track::{Track, TrackAction, TrackId};

use super::*;
use crate::model::{Late, Machine, shown};

const VOX: TrackId = TrackId(1);
const GUITAR: TrackId = TrackId(2);

fn after(project: ProjectState, actions: impl IntoIterator<Item = ProjectAction>) -> ProjectState {
    actions
        .into_iter()
        .fold(project, |project, action| project.apply(&action).expect("applies"))
}

fn on_lanes(track: TrackId, action: CompingAction) -> ProjectAction {
    ProjectAction::Lanes(LaneAction {
        owner: Owner::Track(track),
        action,
    })
}

/// Its lane on each track is the pass's number.
fn recorded(id: u64, track: TrackId, pass: u64) -> Item {
    let mut item = Item::new(ItemId(id), track, "audio", 4.0, 65.0);
    PassId(ItemId(pass)).stamp(&mut item);
    item
}

/// A voice and a guitar with two lanes each, and two passes of both: the
/// second (items 20 and 21) after the first (10 and 11), which plays.
fn song() -> ProjectState {
    let tracks = [(VOX, "Voice"), (GUITAR, "Guitar")].map(|(id, name)| {
        TrackAction::AddTrack {
            track: Track::new(id, name),
        }
        .into()
    });
    let lanes = [VOX, GUITAR].into_iter().flat_map(|track| {
        [1, 2].map(|lane| {
            on_lanes(
                track,
                CompingAction::AddLane {
                    lane: Lane::new(LaneId(lane), format!("Take {lane}")),
                    at: None,
                },
            )
        })
    });
    let takes = [(10, VOX, 10, 1), (11, GUITAR, 10, 1), (20, VOX, 20, 2), (21, GUITAR, 20, 2)];
    let takes = takes.into_iter().flat_map(|(id, track, pass, lane)| {
        let item = recorded(id, track, pass);
        let lane = Some(LaneId(lane));
        [
            ItemAction::AddItem { item }.into(),
            ItemAction::SetItemLane { id: ItemId(id), lane }.into(),
        ]
    });
    let first = [VOX, GUITAR].map(|track| on_lanes(track, CompingAction::PlayLane { lane: LaneId(1) }));
    after(ProjectState::default(), tracks.into_iter().chain(lanes).chain(takes).chain(first))
}

fn machine() -> Machine {
    Machine {
        late: vec![
            Late {
                track: VOX,
                ms: 6.2,
                why: None,
            },
            Late {
                track: GUITAR,
                ms: 31.0,
                why: Some("Its amp holds the sound back".into()),
            },
        ],
        budget_ms: 10,
        seconds_left: Some(20_000),
        low_seconds: 60,
        depth: "24-bit",
    }
}

fn page(project: &ProjectState) -> Shown {
    shown(project, &Recorder::Idle, &machine())
}

/// What `ask` changes made in `project`.
fn made(project: ProjectState, ask: Ask) -> ProjectState {
    match ask {
        Ask::Edit(actions) | Ask::Hear { lanes: actions, .. } => after(project, actions),
        other => panic!("{other:?} changes no song"),
    }
}

#[test]
fn every_pass_is_one_card_the_latest_first() {
    let page = page(&song());
    let said: Vec<_> = page
        .passes
        .iter()
        .map(|pass| (pass.number, pass.parts.len(), pass.chosen, pass.verdict))
        .collect();
    assert_eq!(said, [(2, 2, false, None), (1, 2, true, None)]);
    assert_eq!((page.passes[0].start, page.passes[0].seconds), (4.0, 65.0));
    assert_eq!(clock(65.0), "1:05");
}

#[test]
fn a_verdict_is_said_of_every_track_and_taken_back_by_the_same_press() {
    let mut song = song();
    for verdict in Verdict::ALL {
        song = made(song.clone(), press::say(&page(&song).passes[0], verdict));
        assert_eq!(page(&song).passes[0].verdict, Some(verdict));
        assert_eq!(page(&song).passes[1].verdict, None, "the other pass is its own");
    }
    song = made(song.clone(), press::say(&page(&song).passes[0], Verdict::Discarded));
    assert_eq!(page(&song).passes[0].verdict, None);
}

#[test]
fn a_verdict_on_one_track_alone_isnt_the_passs() {
    let rate = ItemAction::RateTake {
        id: ItemId(20),
        lane: LaneId(2),
        rating: Some(Verdict::Kept.rating()),
    };
    assert_eq!(page(&after(song(), [rate.into()])).passes[0].verdict, None);
}

#[test]
fn a_pass_is_heard_over_the_choice_and_the_choice_comes_back() {
    let song = song();
    let ask = press::hear(&page(&song).passes[0]);
    assert!(matches!(ask, Ask::Hear { from: 4.0, .. }));
    let heard = made(song, ask);
    let now = page(&heard);
    assert!(now.passes[0].auditioned && now.passes[1].chosen, "it's only compared");
    let back = made(heard, press::hear(&now.passes[0]));
    assert!(!page(&back).passes[0].auditioned);
}

#[test]
fn a_pass_is_chosen_on_all_its_tracks_or_on_one() {
    let song = song();
    let chosen = made(song.clone(), press::choose(&page(&song).passes[0]));
    assert!(page(&chosen).passes[0].chosen && !page(&chosen).passes[1].chosen);
    let mixed = page(&made(song, press::choose_part(GUITAR, LaneId(2))));
    let parts: Vec<_> = mixed.passes[0].parts.iter().map(|part| (part.track, part.chosen)).collect();
    assert_eq!(parts, [(VOX, false), (GUITAR, true)]);
    assert!(!mixed.passes[0].chosen && !mixed.passes[1].chosen);
}

/// The first pass put back after a crash, with a gap in its voice.
fn after_a_crash() -> ProjectState {
    let song = song();
    let marked = [10, 11].map(|id| {
        let mut data = recovered(&song.items.get(ItemId(id)).expect("it's there").data, true);
        if id == 10 {
            data.insert("recording_gaps".into(), KindValue::Text("[[48000,960]]".into()));
        }
        ItemAction::SetItemData { id: ItemId(id), data }.into()
    });
    after(song, marked)
}

#[test]
fn what_was_found_after_a_crash_is_first_till_its_kept_or_taken_away() {
    let song = after_a_crash();
    let first = page(&song).passes[0].clone();
    assert_eq!((first.number, first.recovered, first.gaps), (1, true, 1));

    let kept = page(&made(song.clone(), press::settle(&song, &first, true)));
    assert!(kept.passes.iter().all(|pass| !pass.recovered));
    assert_eq!(kept.passes[1].gaps, 1, "what was lost is still said");

    let gone = made(song.clone(), press::settle(&song, &first, false));
    assert_eq!(page(&gone).passes.len(), 1);
    assert_eq!(gone.items.get(ItemId(10)), None);
}

#[test]
fn an_input_over_the_budget_says_why() {
    let page = page(&song());
    let said: Vec<_> = page.tracks.iter().map(|track| (track.name.as_str(), track.over)).collect();
    assert_eq!(said, [("Voice", false), ("Guitar", true)]);
}

#[test]
fn the_disk_is_enough_low_or_full() {
    let room = |seconds_left| shown(&song(), &Recorder::Idle, &Machine { seconds_left, ..machine() }).room;
    assert_eq!(
        [None, Some(20_000), Some(59), Some(10), Some(9)].map(room),
        [Room::Enough, Room::Enough, Room::Low, Room::Low, Room::Full]
    );
}

#[test]
fn how_it_records_changes_by_a_press() {
    let song = song();
    let settings = |project: &ProjectState| page(project).settings;
    let on = made(song.clone(), press::pre_roll(&settings(&song)));
    assert!(settings(&on).pre_roll.on);
    let counted = made(song.clone(), press::count_in(&settings(&song)));
    assert_ne!(settings(&counted).pre_roll.count_in, settings(&song).pre_roll.count_in);
    let mut clicks = song.clone();
    for expected in [ClickWhen::CountIn, ClickWhen::PreRoll, ClickWhen::Recording, ClickWhen::Always] {
        clicks = made(clicks.clone(), press::next_click(&settings(&clicks)));
        assert_eq!(settings(&clicks).click, expected);
    }
    let lanes = made(song.clone(), press::other_lanes(&settings(&song)));
    assert_eq!(settings(&lanes).lanes, LanePolicy::AlwaysNew);
}

/// The song's tracks recording from its start.
fn under_way(project: &ProjectState) -> Recorder {
    let context = RecorderContext {
        settings: &project.recording,
        armed: vec![VOX],
        at: 0.0,
        measure_seconds: 2.0,
    };
    match Recorder::Idle.apply(&RecorderAction::StartRecording, context) {
        Ok(RecorderStep::Started(start)) => Recorder::Recording {
            recording: start.recording,
        },
        other => panic!("it starts: {other:?}"),
    }
}

#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<Ask>>>);

impl PartialEq for Asked {
    fn eq(&self, other: &Asked) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[component]
fn Host(song: ProjectState, page: Shown, width: f64, asked: Asked) -> Element {
    let project = use_signal(|| song);
    let shown = use_signal(|| page);
    rsx! {
        div { style: "position:absolute; inset:0; background:#141518;",
            TakesPage { project, shown, width, on_ask: move |ask| asked.0.borrow_mut().push(ask) }
        }
    }
}

fn drawn(song: ProjectState, page: Shown, size: (u32, u32)) -> (Headless, Asked) {
    let asked = Asked::default();
    let props = HostProps {
        song,
        page,
        width: f64::from(size.0),
        asked: asked.clone(),
    };
    let mut window = Headless::new(VirtualDom::new_with_props(Host, props), size, 0.0);
    for now in 1..5 {
        window.settle(f64::from(now));
    }
    (window, asked)
}

fn press(window: &mut Headless, name: &str) {
    let at = window
        .middle(&format!("[data-takes={name}]"))
        .unwrap_or_else(|| panic!("{name} is there"));
    window.down(at, 1_000.0);
    window.up(at, 1_040.0);
    window.settle(1_041.0);
}

const SIZES: [(&str, (u32, u32)); 3] = [("one", (390, 900)), ("two", (820, 1_024)), ("two", (1_440, 900))];

#[test]
fn every_size_keeps_a_take_with_a_finger() {
    for (columns, size) in SIZES {
        let song = song();
        let page = page(&song);
        let (mut window, asked) = drawn(song, page.clone(), size);
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let to = std::path::Path::new(&folder).join(format!("a59-1040-takes-{}.png", size.0));
            headless_window::write_png(&to, &window.pixels()).expect("written");
        }
        assert!(
            window.find(&format!("[data-takes-page={columns}]")).is_some(),
            "{size:?} is {columns}"
        );
        let names = [
            "record",
            "pre-roll",
            "count-in",
            "click",
            "lanes",
            "arm-all",
            "arm-1",
            "hear-20",
            "choose-20",
            "keep-20",
            "maybe-20",
            "discard-20",
        ];
        for name in names {
            let (x, _, width, height) = window
                .find(&format!("[data-takes={name}]"))
                .unwrap_or_else(|| panic!("{size:?}: {name}"));
            assert!(height >= 48.0 && width >= 48.0, "{size:?}: {name} is {width} by {height}");
            assert!(x >= 0.0 && x + width <= size.0 as f32, "{size:?}: {name} is all there across");
        }
        press(&mut window, "keep-20");
        press(&mut window, "arm-all");
        let said = [press::say(&page.passes[0], Verdict::Kept), press::arm_all(true)];
        assert_eq!(*asked.0.borrow(), said, "{size:?}");
    }
}

#[test]
fn a_false_start_is_one_press_while_it_records() {
    let song = after(song(), [MixerAction::SetRecordArm { id: VOX, armed: true }.into()]);
    let (window, _) = drawn(song.clone(), page(&song), SIZES[0].1);
    assert!(window.find("[data-takes=restart]").is_none(), "nothing to throw away");
    let running = shown(&song, &under_way(&song), &machine());
    let (mut window, asked) = drawn(song, running, SIZES[0].1);
    press(&mut window, "restart");
    press(&mut window, "record");
    assert_eq!(*asked.0.borrow(), [Ask::Restart, Ask::Record]);
}

#[test]
fn nothing_starts_on_a_full_disk() {
    let song = after(song(), [MixerAction::SetRecordArm { id: VOX, armed: true }.into()]);
    let full = Machine {
        seconds_left: Some(4),
        ..machine()
    };
    let (mut window, asked) = drawn(song.clone(), shown(&song, &Recorder::Idle, &full), SIZES[1].1);
    press(&mut window, "record");
    assert_eq!(*asked.0.borrow(), []);
}

#[test]
fn a_take_found_after_a_crash_is_kept_or_taken_away_on_its_card() {
    let song = after_a_crash();
    let page = page(&song);
    let (mut window, asked) = drawn(song.clone(), page.clone(), SIZES[0].1);
    assert!(window.find("[data-takes-recovered]").is_some());
    press(&mut window, "put-back-10");
    press(&mut window, "take-away-10");
    let both = [true, false].map(|keep| press::settle(&song, &page.passes[0], keep));
    assert_eq!(*asked.0.borrow(), both);
}

#[test]
fn a_card_opened_chooses_one_track_of_it() {
    let song = song();
    let (mut window, asked) = drawn(song.clone(), page(&song), SIZES[2].1);
    press(&mut window, "open-20");
    press(&mut window, "part-21");
    assert_eq!(*asked.0.borrow(), [press::choose_part(GUITAR, LaneId(2))]);
}
