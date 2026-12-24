//! The arrangement and its track panel, drawn in the window's look: switching the
//! look (the workspace's `set_theme`) redraws it in the new one, each part
//! that draws with the look rendering once, and switching back draws it
//! as it was.

use theme::Look;
use view_shell::View;
use view_test::{Mounted, light_look};

#[test]
fn switching_the_look_redraws_it_in_the_new_one_each_part_once() {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (960, 540));
    let (_, _, before) = view.pixels();
    let reads = view.set_look(light_look());
    let (_, _, after) = view.pixels();
    let changed = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a != b).count();
    let pixels = before.len() / 4;
    assert!(changed * 5 > pixels, "a fifth of the pixels or more change: {changed} of {pixels}");
    assert!(!reads.is_empty(), "the view draws with the look");
    assert!(
        reads.values().all(|n| *n == 1),
        "each part that reads the look renders once: {reads:?}"
    );
    view.set_look(Look::fts());
    assert_eq!(view.pixels().2, before, "back in the default, drawn as it was");
}

/// A pack has complete control: the test pack (`tests/packs/absurd`) draws
/// every item as a magenta disc that says ABSURD and puts mute on the left
/// of the track panel. The view is the same code; switching to the pack
/// is all it takes, structure and pixels.
#[test]
fn a_pack_redraws_items_and_moves_mute_with_no_code_change() {
    let mut view = Mounted::sized(View::Arrangement, view_fixtures::song(), (960, 540));
    let mute_x = |view: &Mounted| view.anchor("tcp:1@mute").expect("a row's mute").0;
    let item = |view: &Mounted| view.find_anchor("item", "name", "Kick Intro").expect("the kick's first item");
    let fts_mute = mute_x(&view);
    assert!(!view.tree().contains("ABSURD"), "FTS draws no such thing");
    assert!(fts_mute > 280.0, "FTS's mute is on the right of the row: {fts_mute}");

    let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs/absurd");
    let absurd = Look::open(&pack, None, Some(&Look::fts())).expect("the test pack reads");
    view.set_look(std::sync::Arc::new(absurd));

    // Structure: mute moved left. (The items are painted by the lanes'
    // canvas, not DOM: that they're the pack's is the pixels' below.)
    let moved = mute_x(&view);
    assert!(moved < 40.0, "mute is on the left of the row now: {moved}");
    // And it's still mute: the box a script points at is where the pack drew it.
    let (row_x, ..) = view.anchor("tcp:1").expect("the first row");
    assert!(moved - row_x < 10.0, "@mute at the row's left edge");

    // Pixels: the middle of the item's disc, off its text, is magenta.
    let (x, y, w, h) = item(&view);
    let (width, _, pixels) = view.pixels();
    let at = |px: f32, py: f32| {
        let i = ((py as u32 * width + px as u32) * 4) as usize;
        (pixels[i], pixels[i + 1], pixels[i + 2])
    };
    headless_window::assert_pixels("absurd-pack", (width, 540, pixels.clone()), 0.01);
    // Off the middle, where the edit cursor's line crosses it.
    let (r, g, b) = at(x + w * 0.37, y + h * 0.2);
    assert!(r > 230 && g < 40 && b > 230, "the item is a magenta disc: {r},{g},{b}");
    // Its corner, outside the disc, is the lane's ground, not magenta.
    let (r, _, b) = at(x + 2.0, y + 2.0);
    assert!(!(r > 230 && b > 230), "the disc is round: its corner isn't painted");

    // Back to FTS: drawn as before.
    view.set_look(Look::fts());
    assert_eq!(mute_x(&view), fts_mute);
    assert!(!view.tree().contains("ABSURD"));
}

/// What a frame of the arrangement costs, headless through Blitz (the
/// event, Dioxus's render, style and layout; then a CPU paint, separately):
/// scrolling a notch a frame, then playing, on the golden session (12
/// tracks) and on 100 tracks of ten items each. A measurement, not a
/// check: `cargo test -p timeline-view --lib tests::themes::frame_times -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, printed: PERF.md has the numbers"]
fn frame_times() {
    use std::time::{Duration, Instant};
    fn line(name: &str, mut times: Vec<Duration>) -> String {
        times.sort();
        let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
        let at = |q: f64| ms(times[((times.len() - 1) as f64 * q).round() as usize]);
        format!(
            "{name:<9} median {:6.2} ms, p95 {:6.2} ms, max {:6.2} ms ({} frames)",
            at(0.5),
            at(0.95),
            at(1.0),
            times.len()
        )
    }
    for (name, fixture) in [
        ("golden", view_fixtures::golden::golden()),
        ("100 tracks", view_fixtures::stress(100, 10)),
    ] {
        let tracks = fixture.project.tracks.len();
        let mut view = Mounted::sized(View::Arrangement, fixture, (1600, 900));
        let over = (900.0, 500.0);
        // Warm: the first frames lay out what's new.
        for _ in 0..5 {
            view.tick(16.7);
        }
        let scroll: Vec<Duration> = (0..60)
            .map(|n| {
                let start = Instant::now();
                view.wheel(over, if n < 30 { 1.0 } else { -1.0 });
                view.tick(16.7);
                start.elapsed()
            })
            .collect();
        view.run(timeline_view_model::Edit::Transport(transport::TransportAction::Play))
            .expect("it plays");
        let play: Vec<Duration> = (0..60)
            .map(|_| {
                let start = Instant::now();
                view.tick(16.7);
                start.elapsed()
            })
            .collect();
        let paint: Vec<Duration> = (0..10)
            .map(|_| {
                let start = Instant::now();
                let _ = view.pixels();
                start.elapsed()
            })
            .collect();
        println!("{name} ({tracks} tracks), 1600×900:");
        println!("  {}", line("scroll", scroll));
        println!("  {}", line("play", play));
        println!("  {}", line("paint cpu", paint));
    }
}

/// A track's take lanes with its comp's areas, and envelope lanes with their
/// curves and points, drawn by the canvas as the DOM drew them. The picture
/// was taken at c457977ec, where the DOM drew them, less what that DOM drew
/// over the track panel (the take lanes and the comp areas scrolled left
/// under the panel showed through it): the canvas keeps the lanes in their
/// box.
#[test]
fn take_lanes_and_envelope_lanes_draw_as_before() {
    let mut view = view_test::Mounted::new(view_shell::View::Arrangement, view_fixtures::song());
    let shown =
        timeline_view_model::envelope::show_envelopes(&view.project(), view_fixtures::song::BASS).expect("the bass's envelopes shown");
    view.run(shown).expect("shown");
    // Automation shown in the window (hidden by default).
    view.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::ShowAllAutomation {
        on: true,
    }))
    .expect("automation shown");
    // A curve on the volume lane: down, up, half way.
    let volume = view
        .project()
        .automation
        .envelopes()
        .iter()
        .find(|envelope| {
            envelope.visible
                && matches!(envelope.target, ref target if *target == automation::Target::Volume(view_fixtures::song::BASS).into())
        })
        .map(|envelope| envelope.id)
        .expect("the volume lane");
    for (seconds, lane) in [(24.5, 0.2), (27.0, 0.8), (30.0, 0.5)] {
        let added = timeline_view_model::envelope::add_point(&view.project(), volume, seconds, lane).expect("a point");
        view.run(added).expect("added");
    }
    // Down to the bass, its envelope lanes and the vocal's take lanes.
    let top = view.timeline().view.top + 280.0;
    view.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::ScrollTracks { top }))
        .expect("scrolled");
    // Across to the vocal's comp (its areas from 30 s).
    view.run(timeline_view_model::Edit::Timeline(timeline::TimelineAction::ScrollTo { at: 24.0 }))
        .expect("scrolled across");
    let (width, height, pixels) = view.pixels();
    headless_window::assert_pixels("take-and-envelope-lanes", (width, height, pixels), 0.01);
}
