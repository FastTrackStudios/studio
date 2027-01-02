//! The desktop's arrangement on the phone's Arrange page, scrolled by a
//! finger away from the playhead and back to it.

use dioxus::prelude::ReadableExt as _;

use super::*;

/// The first `kind` drawn in the arrangement: its middle in the window.
pub(super) fn drawn(run: &Run, kind: &str) -> Option<(f32, f32)> {
    let person = &run.harness.people[0];
    let geometry = person.screen.geometry.borrow().clone()?;
    let (left, top, _, _) = person.window.find("[data-lanes=origin]")?;
    let rect = geometry.of_kind(kind).next()?.rect;
    Some((
        left + (rect.x + rect.w / 2.0 - geometry.visible.x) as f32,
        top + (rect.y + rect.h / 2.0 - geometry.visible.y) as f32,
    ))
}

fn view(run: &Run) -> timeline::View {
    run.harness.people[0].screen.timeline.peek().view.clone()
}

/// [`effects::is_seen_at_work`]'s song, in the narrow style.
pub(super) fn is_used_by_finger(run: &mut Run, setlist: &str) {
    run.go(&format!("setlist={setlist},set=session,tab=editor,song=0"));
    run.until("the arrangement", Duration::from_secs(20), |run| {
        run.has("[data-lanes=origin]") && drawn(run, "item").is_some()
    });
    run.run_for(Duration::from_millis(400));
    let across = drawn_across(run);
    assert!((f64::from(SCREEN.0) - across).abs() < 1.0, "the lanes from edge to edge: {across}");
    assert!(view(run).follow, "it goes along with the playhead");

    // The lanes go with the finger, and the playhead is left to itself.
    let before = view(run);
    let lanes = (300.0, 400.0);
    run.harness.swipe("Phone", lanes, (-120.0, 0.0), 12).expect("a swipe");
    run.until("the view told", Duration::from_secs(5), |run| {
        let current = view(run);
        !current.follow && current.scroll > before.scroll
    });
    let after = view(run);
    assert!(after.scroll > before.scroll, "scrolled: {} from {}", after.scroll, before.scroll);

    slide_panel(run);

    // Back at it, it's followed again.
    run.harness.swipe("Phone", (90.0, 400.0), (300.0, 0.0), 12).expect("a swipe back");
    run.until("followed again", Duration::from_secs(5), |run| view(run).follow);
    many_clips_slid_are_said(run);
}

/// Twelve clips on one track moved a little at once: said over the foot,
/// with an Undo a finger can press, and gone with it.
fn many_clips_slid_are_said(run: &mut Run) {
    use item::{Item, ItemAction, ItemId};
    use track::{Track, TrackAction, TrackId};

    let on = TrackId(9_500);
    let clips = || (0..12).map(|n| Item::new(ItemId(95_000 + n), on, "audio", n as f64, 1.0));
    let act = |run: &mut Run, actions: Vec<actions::Action>| {
        let phone = &mut run.harness.people[0];
        let screen = phone.screen.clone();
        phone.window.in_runtime(|| screen.run_actions(actions));
    };
    let track = Track::new(on, "Percussion");
    let made = std::iter::once(TrackAction::AddTrack { track }.into());
    act(run, made.chain(clips().map(|item| ItemAction::AddItem { item }.into())).collect());
    run.run_for(Duration::from_millis(200));
    assert!(!run.has("[data-testid=just-moved]"), "clips added are no slip");
    let slid = clips().map(|item| {
        ItemAction::MoveItem {
            id: item.id,
            track: on,
            position: item.position + 0.262,
        }
        .into()
    });
    act(run, slid.collect());
    run.until("what moved", Duration::from_secs(3), |run| run.has("[data-testid=just-moved]"));
    run.shot("just-moved");
    let (x, _, w, h) = run.window().find("[data-testid=undo-move]").expect("its Undo");
    assert!(h >= 44. && x + w <= SCREEN.0 as f32, "a finger's: {w} by {h} at {x}");
    run.tap("[data-testid=undo-move]");
    run.until("it gone", Duration::from_secs(3), |run| !run.has("[data-testid=just-moved]"));
    let at = |run: &Run| {
        let project = run.harness.people[0].screen.project.peek();
        project.items.get(ItemId(95_003)).map(|item| item.position)
    };
    assert_eq!(at(run), Some(3.0));
    // The list of kits is under "\u{2022}\u{2022}\u{2022}", and empty with none edited.
    let taken = [TrackAction::RemoveTrack { id: on }.into()];
    act(run, taken.into());
    run.run_for(Duration::from_millis(200));
}

/// Both sides of the splitter are laid out against the same scrolling rows.
fn aligned(run: &Run) {
    let geometry = run.harness.people[0].screen.geometry.borrow();
    let geometry = geometry.as_ref().expect("arrangement");
    let mut count = 0;
    for lane in geometry.of_kind("lane") {
        let row = geometry
            .of_kind("tcp-row")
            .find(|row| row.num("track") == lane.num("track"))
            .expect("track beside lane");
        assert_eq!((row.rect.y, row.rect.h), (lane.rect.y, lane.rect.h));
        count += 1;
    }
    assert!(count > 0);
}

fn caption_y(run: &Run) -> f32 {
    let (_, top, _, _) = run.window().find("[data-lanes=origin]").unwrap();
    {
        let geometry = run.harness.people[0].screen.geometry.borrow();
        let geometry = geometry.as_ref().unwrap();
        let lane = geometry.of_kind("lane").find(|lane| lane.rect.y >= geometry.visible.y).unwrap();
        top + (lane.rect.y - geometry.visible.y) as f32 + 10.
    }
}

fn slide_panel(run: &mut Run) {
    let y = caption_y(run);
    let before = view(run).scroll;
    run.harness.people[0].window.finger_down(1, (24., y), 100.);
    for i in 1..=12 {
        run.harness.people[0]
            .window
            .finger_moved(1, (24. + i as f32 * 24., y), 100. + i as f64 * 10.);
        run.frame();
        if i == 6 {
            run.run_for(Duration::from_millis(100));
            assert!((220.0..310.0).contains(&drawn_across(run)), "mid swipe {}", drawn_across(run));
            aligned(run);
        }
    }
    run.harness.people[0].window.finger_up(1, 240.);
    run.until("panel beside the lanes", Duration::from_secs(3), |run| {
        (221.0..223.0).contains(&drawn_across(run))
    });
    aligned(run);
    assert_eq!(view(run).scroll, before);
    run.harness.swipe("Phone", (172., 400.), (-150., 0.), 12).expect("close the panel");
    run.until("closed panel", Duration::from_secs(3), |run| drawn_across(run) > 401.);
    assert_eq!(view(run).scroll, before);
}

/// How wide the lanes are.
fn drawn_across(run: &Run) -> f64 {
    let geometry = run.harness.people[0].screen.geometry.borrow().clone();
    geometry.map_or(0.0, |geometry| geometry.visible.w)
}

/// The scroll belongs to the song's timeline even while FX has the page.
pub(super) fn tracks_back_from_fx(run: &mut Run) {
    use track::{Track, TrackAction, TrackId};

    if run.playing() {
        run.tap("[data-touch=play]");
        run.run_for(Duration::from_millis(300));
    }
    let phone = &mut run.harness.people[0];
    let screen = phone.screen.clone();
    phone.window.in_runtime(|| {
        screen.run_actions(
            (9_002..9_022)
                .map(|id| {
                    TrackAction::AddTrack {
                        track: Track::new(TrackId(id), format!("Channel {id}")),
                    }
                    .into()
                })
                .collect(),
        );
    });
    run.tap("[data-touch=mode]");
    run.until("the modes", Duration::from_secs(5), |run| run.has("[data-touch-mode=Mix]"));
    run.tap("[data-touch-mode=Mix]");
    run.until("the Mix tabs", Duration::from_secs(5), |run| run.has("[data-touch-tab=TCP]"));
    run.tap("[data-touch-tab=TCP]");
    run.until("the Tracks page", Duration::from_secs(5), |run| {
        run.has("[data-session-touch=Tracks]")
    });
    run.until("the track panel", Duration::from_secs(5), |run| {
        run.harness.people[0]
            .screen
            .geometry
            .borrow()
            .as_ref()
            .is_some_and(|geometry| geometry.of_kind("tcp-row@fx").any(|anchor| anchor.rect.x < 0.0))
    });
    run.harness
        .swipe("Phone", (180.0, 580.0), (0.0, -220.0), 12)
        .expect("the tracks scrolled");
    // A tap during a fling stops it. Wait until the rows have come to rest.
    for _ in 0..35 {
        let before = view(run).top;
        run.run_for(Duration::from_millis(100));
        if view(run).top == before {
            break;
        }
    }
    let top = view(run).top;
    assert!(top > 0.0);
    let fx = |run: &Run| {
        let geometry = run.harness.people[0].screen.geometry.borrow();
        let geometry = geometry.as_ref()?;
        // On TCP the lanes have zero width. Rows extend left from the right edge.
        let (left, above, width, _) = run.window().find("[data-pointer-capture=lanes]")?;
        geometry.of_kind("tcp-row@fx").find_map(|anchor| {
            let rect = anchor.rect;
            let x = left + width + (rect.x + rect.w / 2.0) as f32;
            let y = above + (rect.y + rect.h / 2.0 - geometry.visible.y) as f32;
            (180.0..400.0).contains(&y).then_some((x, y))
        })
    };
    let pressed = fx(run).expect("an FX button on screen");
    run.harness.swipe("Phone", pressed, (0.0, 0.0), 0).expect("open its effects");
    run.until("its FX page", Duration::from_secs(5), |run| run.has("[data-session-touch=Fx]"));
    run.tap("[data-touch=leave]");
    run.until("back at the same track", Duration::from_secs(5), |run| {
        run.has("[data-session-touch=Tracks]") && fx(run) == Some(pressed)
    });
    assert_eq!(view(run).top, top);

    // Return to the joined view with the rows already scrolled. Pinching on
    // either side of the splitter must resize both halves of every track.
    run.tap("[data-touch-tab=Arrange]");
    run.until("scrolled arrangement", Duration::from_secs(5), |run| drawn_across(run) > 401.);
    let y = caption_y(run);
    run.harness
        .swipe("Phone", (24., y), (270., 0.), 12)
        .expect("open beside the scrolled tracks");
    run.until("joined rows", Duration::from_secs(5), |run| {
        (221.0..223.0).contains(&drawn_across(run))
    });
    assert!(view(run).top > 0.);
    aligned(run);
    let before = view(run).rows;
    let window = &mut run.harness.people[0].window;
    window.finger_down(1, (300., 310.), 500.);
    window.finger_down(2, (350., 480.), 510.);
    window.finger_moved(1, (300., 250.), 530.);
    window.finger_moved(2, (350., 545.), 550.);
    window.finger_up(2, 560.);
    window.finger_up(1, 570.);
    run.until("taller rows", Duration::from_secs(5), |run| view(run).rows > before);
    aligned(run);
}

#[test]
#[ignore = "sets the phone window's process environment, run alone"]
fn the_sliding_panel_edits_the_songs_tempo() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=editor,song=0"));
    run.until("the arrangement", Duration::from_secs(20), |run| drawn_across(run) > 401.);
    run.shot("phone-arrange");
    run.harness.swipe("Phone", (24., 320.), (270., 0.), 12).expect("open the panel");
    run.until("the track panel", Duration::from_secs(5), |run| {
        (221.0..223.0).contains(&drawn_across(run))
    });
    run.tap("[data-toolbar-widget=GlobalTracks]");
    run.until("the tempo band", Duration::from_secs(3), |run| drawn(run, "band@tempo").is_some());
    run.shot("phone-tempo");
    let tempo = run.window().middle("[data-title-drag=tempo]").expect("tempo in the panel");
    let bpm = |run: &Run| run.harness.people[0].screen.project.peek().tempo.bpm;
    let old = bpm(&run);
    run.harness.swipe("Phone", tempo, (0., -24.), 8).expect("raise the tempo");
    run.until("a faster song", Duration::from_secs(3), |run| bpm(run) > old);
    // The play rate's beside it: slower, its pitch kept.
    let shown = |run: &Run| run.harness.people[0].screen.transport.peek().clone();
    let rate = run.window().middle("[data-title-drag=rate]").expect("the play rate in the panel");
    run.harness.swipe("Phone", rate, (0., 30.), 8).expect("play slower");
    run.until("a slower song", Duration::from_secs(3), |run| shown(run).play_rate < 0.95);
    run.tap("[data-title-preserve-pitch]");
    run.until("its pitch kept", Duration::from_secs(3), |run| shown(run).preserve_pitch);
    run.shot("a56-92-phone");
    run.tap("[data-toolbar-widget=GlobalTracks]");
    run.until("fold the tempo band", Duration::from_secs(3), |run| {
        drawn(run, "band@tempo").is_none()
    });
}

#[test]
#[ignore = "sets the phone window's process environment, run alone"]
fn the_section_band_stays_above_the_first_track_when_scrolled() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=editor,song=0"));
    run.until("the arrangement", Duration::from_secs(20), |run| drawn_across(run) > 401.);
    run.until("the song's sections", Duration::from_secs(10), |run| {
        !run.harness.people[0].screen.project.peek().marks.regions().is_empty() && view(run).follow
    });
    run.run_for(Duration::from_millis(400));
    run.shot("phone-whole");
    let phone = &mut run.harness.people[0];
    let screen = phone.screen.clone();
    phone
        .window
        .in_runtime(|| screen.run_action(timeline::TimelineAction::SetZoom { zoom: 24. }.into()));
    run.until("the song start", Duration::from_secs(5), |run| view(run).zoom > 20.);
    run.shot("phone-start");
    let first_row = caption_y(&run);
    let before = view(&run).scroll;
    run.harness.swipe("Phone", (300., 400.), (-180., 0.), 12).expect("scroll the lanes");
    run.until("the scrolled arrangement", Duration::from_secs(5), |run| view(run).scroll > before);
    run.shot("phone-scrolled");
    assert_eq!(caption_y(&run), first_row);
}

#[test]
#[ignore = "sets the phone window's process environment, run alone"]
fn group_follow_switch() {
    let root = tempfile::tempdir().expect("a folder");
    let (folders, setlist) = library(root.path(), None);
    let mut run = Run::open(root.path(), &folders, &setlist);
    run.go(&format!("setlist={setlist},set=session,tab=editor,song=0"));
    run.until("the arrangement", Duration::from_secs(20), |run| drawn_across(run) > 401.);
    run.shot("858-phone");
    assert!(!view(&run).independent);
    run.tap("[data-touch=more]");
    run.until("the group switch", Duration::from_secs(5), |run| {
        run.has("[data-touch=group-follow]")
    });
    run.shot("858-menu");
    for independent in [true, false] {
        run.tap("[data-touch=group-follow]");
        run.until("group follow changed", Duration::from_secs(3), |run| {
            view(run).independent == independent
        });
    }
}
