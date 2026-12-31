//! The harness's promise: a script run against the real session, three
//! people joined over the network, ends with every copy the engine's, and
//! run again ends the same (state and pictures). The golden session's
//! 25,000 items make it a minute's run: ignored, run by hand,
//! `cargo test -p studio --features showcase --profile release-fast --lib harness:: -- --ignored`.

use std::path::Path;

fn run(out: &Path) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folder = crate::bench::stage(&root.join("features/ui/bench/golden-session/fixture"), &out.join("session"))
        .expect("a fresh copy of the fixture");
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("harness/together.harness")).expect("the script");
    let mut harness = crate::harness::Harness::open(&folder, crate::harness::Options::default()).expect("the session opens");
    crate::harness::script(&mut harness, &script, out).expect("every step done, every expectation met");
    assert!(
        harness.differences().is_empty(),
        "every copy the engine's: {:?}",
        harness.differences()
    );
    harness.state()
}

#[test]
#[ignore = "a minute's run on the golden session: by hand"]
fn a_script_run_twice_ends_the_same() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test");
    let (first, second) = (base.join("first"), base.join("second"));
    for out in [&first, &second] {
        std::fs::create_dir_all(out).expect("a folder for the run");
    }
    assert_eq!(run(&first), run(&second), "the same state");
    for shot in ["cody.png", "sam.png"] {
        assert_eq!(
            std::fs::read(first.join(shot)).expect("pictured"),
            std::fs::read(second.join(shot)).expect("pictured"),
            "{shot} the same"
        );
    }
}

/// The window as the desktop mounts it (`hosted::Hosted`, the screen
/// inside app-shell's `AppShell`): a setlist opened shows its songs in the
/// shell's own title bar, and nothing that asks for the shell's context
/// above it (a hook outside `AppShell` panics the window when a setlist
/// opens: it did on the owner's desk). Two songs made up here.
#[cfg(feature = "window")]
#[test]
fn a_setlist_opened_shows_in_the_shells_title_bar() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/title-bar");
    let _ = std::fs::remove_dir_all(&base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    for title in ["One", "Two"] {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, 0.0, 30.0);
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(track, "Reference"),
                }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        "version 1\nid set\nname \"Set\"\nentries (\n    {id 1, song one, title \"One\"}\n    {id 2, song two, title \"Two\"}\n)\n",
    )
    .expect("the setlist");
    let options = crate::harness::Options {
        size: (1600, 900),
        shell: true,
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    harness.join("Cody").expect("a window in the shell");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.frames(10);
    harness.shot("Cody", &base.join("shell.png")).expect("pictured");
    let window = &harness.people[0].window;
    let tab = window.find("[data-setlist-song]").expect("a song's tab is drawn");
    let bar = window.find("[data-setlist-bar]").expect("the setlist's part of the bar");
    // Under the strip of the window's own tabs: the control bar (Logic's).
    let (from, to) = (
        app_frame::look::STRIP_H as f32,
        (app_frame::look::STRIP_H + app_frame::look::CONTROL_BAR_H) as f32,
    );
    assert!(
        tab.1 >= from - 0.5 && tab.1 + tab.3 <= to + 0.5,
        "the tabs in the shell's control bar ({from} to {to} px): {tab:?}"
    );
    assert!(bar.1 >= from - 0.5 && bar.1 + bar.3 <= to + 0.5, "the bar too: {bar:?}");
    assert_eq!(
        harness.people[0].screen.setlist_bar_height(),
        0.0,
        "no row of its own under the title bar"
    );
}

/// The stage desk's chart window (Chart and Lyrics, `studio::stage`) on
/// its portrait monitor: the chart across the whole width over 0.67 of the
/// height, the lyrics under it, both of the song's chart. A song laid by a
/// chart with a lyric lane.
#[test]
fn the_stage_desks_chart_window_is_the_chart_over_the_lyrics() {
    const SONG: &str = "Morning Lantern\n120bpm 4/4 #G\n\nCount 1\n\nIN 4\nG | D/F# | Em7 | Cmaj7\n\nVS 4\nG | Em7 | C | G\n[lyrics lrc]\n@1 Light the lan- @2 tern @3 in the morn- @4 ing\n\nCH 4\nC | G | D | G\n";
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/stage-chart");
    let _ = std::fs::remove_dir_all(&base);
    let folder = base.join("Morning Lantern");
    std::fs::create_dir_all(&folder).expect("the song's folder");
    let mut next = 1000;
    let laid = chart_apply::apply(SONG, "Morning Lantern", &project::ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the song lays out");
    let project = project::ProjectState::default()
        .apply_all(&laid.actions)
        .expect("the project takes it");
    std::fs::write(folder.join("Morning Lantern.session"), session_text::to_text(&project)).expect("its session");
    let (width, height) = (1440, 2560);
    let options = crate::harness::Options {
        size: (width, height),
        screenset: crate::studio::CHART_AND_LYRICS.into(),
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&folder, options).expect("the session opens");
    harness.join("Cody").expect("a window");
    until_the_chart_is_drawn(&mut harness);
    harness.shot("Cody", &base.join("chart-and-lyrics.png")).expect("pictured");
    let window = &harness.people[0].window;
    let chart = window.find("[data-engraved-page]").expect("the chart is drawn");
    let lyrics = window.find("[data-lyrics-panel]").expect("the lyrics are drawn");
    let (width, height) = (width as f32, height as f32);
    // The dock's height: the window less the lines along its foot (keys, frame times).
    let dock = lyrics.1 + lyrics.3;
    assert!(
        dock <= height && dock > height - 60.0,
        "the lyrics reach the dock's foot: {lyrics:?}"
    );
    assert!((chart.2 - width).abs() < 2.0, "the chart fills the width: {chart:?}");
    assert!(
        chart.1 < 1.0 && (chart.3 - 0.67 * dock).abs() < 4.0,
        "the chart takes 0.67 of the height from the top: {chart:?}"
    );
    assert!(
        (lyrics.1 - chart.3).abs() <= 8.0,
        "the lyrics under it (past the split's divider): {lyrics:?}, the chart {chart:?}"
    );
    assert!((lyrics.2 - width).abs() < 2.0, "the lyrics fill the width: {lyrics:?}");
    // A one-page chart: the page fitted to the pane's height (above 100%),
    // centred, with a margin either side; no sidebar while reading.
    let bars = |window: &headless_window::Headless| -> (f32, f32) {
        let found: Vec<_> = (1..=12)
            .filter_map(|bar| window.find(&format!("[data-kind=bar][data-bar={bar}]")))
            .collect();
        assert_eq!(found.len(), 12, "the song's own chart, engraved");
        let left = found.iter().map(|bar| bar.0).fold(f32::MAX, f32::min);
        (left, found.iter().map(|bar| bar.0 + bar.2).fold(0.0, f32::max) - left)
    };
    let (left, across) = bars(window);
    assert!(
        across > 0.55 * width && across < 0.9 * width,
        "the page fitted by height, wider than at 100%, a margin either side: its bars {across} px across of {width}"
    );
    assert!(window.find("[data-input-sidebar]").is_none(), "no sidebar while reading");
    // Reading, N is the window's (the magnet); with a bar picked the keys are
    // the chart's. Note input: the sidebar opens in the margin; the page
    // keeps its size.
    let bar = window.middle("[data-kind=bar][data-bar=6]").expect("a bar to pick");
    harness.point_at("Cody", bar).expect("over the bar");
    harness.press("Cody").expect("pressed");
    harness.release("Cody").expect("let go");
    harness.frames(10);
    harness.key("Cody", "n", blitz_traits::events::Modifiers::empty()).expect("a key");
    harness.frames(10);
    harness.shot("Cody", &base.join("chart-editing.png")).expect("pictured");
    let window = &harness.people[0].window;
    let sidebar = window.find("[data-input-sidebar]").expect("the input sidebar, editing");
    let (left_editing, across_editing) = bars(window);
    assert!(
        (across_editing - across).abs() < 2.0,
        "the page the same size: {across_editing} px, was {across}"
    );
    assert!(
        sidebar.0 < 1.0 && left_editing >= sidebar.2 && left_editing < left + sidebar.2,
        "the sidebar in the margin, the page beside it: {sidebar:?}, the bars from {left_editing}"
    );
    assert!(
        window.find("[data-input-mode=note-name][data-lit=true]").is_some(),
        "its modes, note name's lit"
    );
    let words = crate::screen::lyrics_of(&chart_editing::page(
        &harness.people[0].studio.borrow().state(),
        chart_editing::UNTITLED,
    ));
    assert!(!words.is_empty(), "the lyrics are the chart's own");
}

/// Whether this machine has a GPU vello can render on (it needs indirect
/// execution): a test that renders frames is skipped without one (CI's
/// hosted runners have none).
fn a_gpu_here() -> bool {
    use anyrender_vello::wgpu;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime to wait on the adapter");
    runtime
        .block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .is_ok_and(|adapter| {
            adapter
                .get_downlevel_capabilities()
                .flags
                .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION)
        })
}

/// Edit and scroll in `name`'s window: the item on Reference dragged on,
/// the wheel turned over the arrangement, and a scroll by action.
fn edit_and_scroll(harness: &mut crate::harness::Harness, name: &str, base: &Path) {
    harness
        .drag(name, (10.0, "Reference"), (14.0, "Reference"), 6)
        .expect("the item dragged");
    harness.point(name, 20.0, "Reference").expect("over the arrangement");
    harness
        .wheel(name, 3.0, blitz_traits::events::Modifiers::empty())
        .expect("the wheel turned");
    crate::harness::script(
        harness,
        &format!(r#"{name}: do {{"action": "timeline.scroll_to", "at": 6.0}}"#),
        base,
    )
    .expect("scrolled");
    harness.frames(10);
}

/// Every frame of `name` since `from` rendered on its GPU, and its
/// rasterised widgets (the arrangement's lanes and moving layer, drawn in
/// textures of their own) rendered in more than one.
fn painted_on_its_gpu(harness: &crate::harness::Harness, name: &str, from: usize) {
    let frames: Vec<&crate::harness::Frame> = harness
        .frames
        .iter()
        .skip(from)
        .filter(|(_, who, _)| who == name)
        .map(|(_, _, frame)| frame)
        .collect();
    assert!(!frames.is_empty(), "{name}: frames drawn");
    assert!(
        frames.iter().all(|frame| frame.gpu > 0.0),
        "{name}: every frame rendered on its GPU"
    );
    let rendered = frames.iter().filter(|frame| frame.raster > 0.0).count();
    assert!(
        rendered > 1,
        "{name}: its rasterised widgets rendered, frame after frame (in {rendered} of {} frames)",
        frames.len()
    );
}

/// Three windows in one process, each with an arrangement, each rendering
/// on a GPU device of its own (a desktop window makes its own wgpu
/// instance), edited and scrolled in turn: every window's rasterised
/// widgets render on its own window's device. They used to share one vello
/// renderer, made on the device of the window that drew first, and the
/// second window's first frame panicked in wgpu ("Cannot get non-existent
/// resource BufferId(0,1)", then a SIGSEGV): `studio --stage-desk` on the
/// owner's desk. A wgpu error panics, so the test fails on one.
#[test]
fn three_windows_each_with_an_arrangement_paint_on_their_own_gpus() {
    if !a_gpu_here() {
        eprintln!("no GPU vello can render on here: skipped");
        return;
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/three-windows");
    let (songs, _) = two_songs(&base);
    let options = crate::harness::Options {
        size: (1280, 720),
        gpu: true,
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    let windows = [
        ("Middle", "Session"),
        ("Left", crate::studio::SCORE),
        ("Right", crate::studio::COLLABORATE),
    ];
    for (name, screenset) in windows {
        harness.join_on(name, screenset).expect("a window on its own GPU");
    }
    // Played, so every window's moving layer renders again each frame.
    crate::harness::script(&mut harness, "Middle: play", &base).expect("playing");
    harness.frames(20);
    for (name, _) in windows {
        let from = harness.frames.len();
        edit_and_scroll(&mut harness, name, &base);
        harness.frames(10);
        for (each, _) in windows {
            painted_on_its_gpu(&harness, each, from);
        }
    }
}

/// One window, two arrangement panes side by side, edited and scrolled:
/// both paint, every frame, on the window's GPU (twice the arrangement's
/// paints of one pane), with no wgpu error.
#[test]
fn one_window_with_two_arrangement_panes_paints_both() {
    if !a_gpu_here() {
        eprintln!("no GPU vello can render on here: skipped");
        return;
    }
    // The windows' spans counted (the arrangement's paints): for the whole
    // test binary (a subscriber set for one thread races the callsites'
    // cached interest with the tests on other threads); it counts only on
    // the threads that watch (the harness's).
    {
        use tracing_subscriber::layer::SubscriberExt as _;
        let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry().with(crate::counts::Counting));
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/two-panes");
    let (songs, _) = two_songs(&base);
    let options = crate::harness::Options {
        size: (1600, 900),
        gpu: true,
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    harness.join_on("Cody", "Session").expect("a window");
    crate::harness::script(&mut harness, "Cody: play", &base).expect("playing");
    harness.frames(20);
    // The arrangement's paints (lanes and moving layer, each pane's) over 20 frames.
    let paints = |harness: &mut crate::harness::Harness| {
        let total = |harness: &mut crate::harness::Harness| harness.counted().get("arrangement.paint").copied().unwrap_or(0);
        let before = total(harness);
        harness.frames(20);
        total(harness) - before
    };
    let one = paints(&mut harness);
    assert!(one > 0, "one pane paints");
    harness.split_arrangement("Cody").expect("a second arrangement pane");
    harness.frames(20);
    assert_eq!(harness.arrangements("Cody"), Ok(2), "two arrangement panes");
    let from = harness.frames.len();
    edit_and_scroll(&mut harness, "Cody", &base);
    painted_on_its_gpu(&harness, "Cody", from);
    let two = paints(&mut harness);
    assert!(
        two * 10 >= one * 18,
        "both panes paint: {two} paints in 20 frames, one pane alone {one}"
    );
}

/// The stage desk's chart while the song plays: its pages are drawn once,
/// not again each frame the playhead moves (the freeze: every render drew
/// every page's picture again, 1 to 2 s frames), and a frame stays short.
#[test]
fn the_stage_desks_chart_draws_its_pages_once_while_the_song_plays() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/stage-chart-playing");
    let folder = charted_song(&base);
    let options = crate::harness::Options {
        size: (1440, 2560),
        screenset: crate::studio::CHART_AND_LYRICS.into(),
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&folder, options).expect("the session opens");
    harness.join("Cody").expect("a window");
    until_the_chart_is_drawn(&mut harness);
    let placed = notation_view::pages_placed();
    let painted = notation_view::pictures::painted();
    assert!(placed > 0, "the pages are placed");
    let from = f64::from((harness.people[0].screen.playhead)());
    harness.transport(transport::TransportAction::Play).expect("it plays");
    let mut frames: Vec<f64> = (0..120)
        .map(|_| {
            let started = std::time::Instant::now();
            harness.frames(1);
            started.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let to = f64::from((harness.people[0].screen.playhead)());
    frames.sort_by(f64::total_cmp);
    let (median, worst) = (frames[frames.len() / 2], frames[frames.len() - 1]);
    let again = notation_view::pages_placed() - placed;
    // Every drawer's, any test's: what this one painted is none of it.
    let painted = notation_view::pictures::painted() - painted;
    eprintln!(
        "stage chart playing: a frame {median:.2} ms median, {worst:.2} ms at worst (tick, network, layout and scene, headless); pages placed again: {again}, painted anywhere meanwhile: {painted}"
    );
    assert!(to > from + 0.5, "the song played: {from} s to {to} s");
    assert_eq!(again, 0, "no page placed again while it plays");
}

/// The stage desk's chart follows the setlist's song: a charted song's
/// pages, then, after a switch, the next song's own chart, never the last
/// one's pages. The next song has no chords written (only its regions and a
/// stop): its structure chart, its bars and nothing more, under its title,
/// which the status line names too.
#[test]
fn the_stage_desks_chart_follows_the_song_and_charts_one_without_chords() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/stage-chart-songs");
    let _ = std::fs::remove_dir_all(&base);
    let (songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    // Lantern: 12 bars, charted. Bare: 4 + 4 bars, regions and a stop only.
    const LANTERN: &str = "Lantern\n120bpm 4/4 #G\n\nIN 4\nG | D/F# | Em7 | Cmaj7\n\nVS 4\nG | Em7 | C | G\n\nCH 4\nC | G | D | G\n";
    let mut next = 1000;
    let laid = chart_apply::apply(LANTERN, "Lantern", &project::ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("Lantern lays out");
    let lantern = project::ProjectState::default().apply_all(&laid.actions).expect("Lantern");
    let bare = project::ProjectState::default()
        .apply_all(&[
            project::ProjectAction::Marker(marker::MarkerAction::AddRegion {
                region: marker::Region::new(marker::MarkId(1), 0.0, 8.0, "Intro"),
            }),
            project::ProjectAction::Marker(marker::MarkerAction::AddRegion {
                region: marker::Region::new(marker::MarkId(2), 8.0, 16.0, "Verse 1"),
            }),
            project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
                marker: marker::Marker::new(marker::MarkId(3), 9.0, "stop"),
            }),
        ])
        .expect("Bare");
    for (title, project) in [("Lantern", &lantern), ("Bare", &bare)] {
        let folder = songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(project)).expect("its session");
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(setlists.join("set.setlist"), "version 1\nid set\nname \"Set\"\nentries (\n    {id 1, song lantern, title \"Lantern\"}\n    {id 2, song bare, title \"Bare\"}\n)\n").expect("the setlist");
    let options = crate::harness::Options {
        size: (1440, 2560),
        screenset: crate::studio::CHART_AND_LYRICS.into(),
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("Lantern"), options).expect("the session opens");
    harness.join("Cody").expect("a window");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    let status = |harness: &crate::harness::Harness| {
        harness.people[0]
            .window
            .tree()
            .elements
            .iter()
            .find_map(|e| e.attr("data-notation-status").map(str::to_owned))
            .unwrap_or_default()
    };
    let bar =
        |harness: &crate::harness::Harness, n: u32| harness.people[0].window.find(&format!("[data-kind=bar][data-bar={n}]")).is_some();
    let until = |harness: &mut crate::harness::Harness, what: &str, done: &dyn Fn(&crate::harness::Harness) -> bool| {
        for _ in 0..20_000 {
            harness.frames(1);
            if done(harness) {
                return;
            }
        }
        panic!("{what}: never came (status {:?})", status(harness));
    };
    until(&mut harness, "Lantern's chart", &|h| {
        status(h).starts_with("Lantern") && bar(h, 12) && h.people[0].window.find("[data-page]").is_some()
    });
    crate::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    until(&mut harness, "Bare's chart", &|h| {
        status(h).starts_with("Bare") && bar(h, 8) && h.people[0].window.find("[data-page]").is_some()
    });
    assert!(!bar(&harness, 9) && !bar(&harness, 12), "Bare's eight bars, none of Lantern's left");
    assert!(
        harness.people[0].window.find("[data-engraved-page-none]").is_none(),
        "a chart, not \"no chart\""
    );
    harness.shot("Cody", &base.join("bare.png")).expect("pictured");
}

/// Frames until the chart's pages are placed (they're engraved and painted
/// on a thread of their own) and its bars are found, and two more.
fn until_the_chart_is_drawn(harness: &mut crate::harness::Harness) {
    for _ in 0..20_000 {
        harness.frames(1);
        let window = &harness.people[0].window;
        if window.find("[data-page]").is_some() && window.find("[data-kind=bar]").is_some() {
            harness.frames(2);
            return;
        }
    }
    panic!("the chart's pages never came");
}

/// A song laid by a chart with a lyric lane, under `base`: its folder.
fn charted_song(base: &Path) -> std::path::PathBuf {
    const SONG: &str = "Morning Lantern\n120bpm 4/4 #G\n\nCount 1\n\nIN 4\nG | D/F# | Em7 | Cmaj7\n\nVS 4\nG | Em7 | C | G\n[lyrics lrc]\n@1 Light the lan- @2 tern @3 in the morn- @4 ing\n\nCH 4\nC | G | D | G\n";
    let _ = std::fs::remove_dir_all(base);
    let folder = base.join("Morning Lantern");
    std::fs::create_dir_all(&folder).expect("the song's folder");
    let mut next = 1000;
    let laid = chart_apply::apply(SONG, "Morning Lantern", &project::ProjectState::default(), &mut || {
        next += 1;
        next
    })
    .expect("the song lays out");
    let project = project::ProjectState::default()
        .apply_all(&laid.actions)
        .expect("the project takes it");
    std::fs::write(folder.join("Morning Lantern.session"), session_text::to_text(&project)).expect("its session");
    folder
}

/// Two made-up songs (`One` with an item, `Two` with an item) and a setlist
/// of them, under `base`: (the songs' folder, the setlists' folder).
pub(super) fn two_songs(base: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    songs(base, &[("One", 2.0, 30.0), ("Two", 5.0, 30.0)])
}

/// Made-up songs, each an item on a Reference track (its title, where the
/// item starts and how long it is), and a setlist of them in order (entry
/// `n` the `n`th), under `base`: (the songs' folder, the setlists' folder).
fn songs(base: &Path, songs: &[(&str, f64, f64)]) -> (std::path::PathBuf, std::path::PathBuf) {
    let _ = std::fs::remove_dir_all(base);
    let (folder_of_songs, setlists) = (base.join("Songs"), base.join("Setlists"));
    let mut entries = String::new();
    for (n, (title, at, length)) in songs.iter().enumerate() {
        let folder = folder_of_songs.join(title);
        std::fs::create_dir_all(&folder).expect("a song's folder");
        let track = track::TrackId(1);
        let item = audio_item::AudioItem::new("not-here.wav").item(item::ItemId(1), track, *at, *length);
        let project = project::ProjectState::default()
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(track, "Reference"),
                }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item }),
            ])
            .expect("a song");
        std::fs::write(folder.join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
        entries.push_str(&format!("    {{id {}, song {}, title \"{title}\"}}\n", n + 1, title.to_lowercase()));
    }
    std::fs::create_dir_all(&setlists).expect("the setlists' folder");
    std::fs::write(
        setlists.join("set.setlist"),
        format!("version 1\nid set\nname \"Set\"\nentries (\n{entries})\n"),
    )
    .expect("the setlist");
    (folder_of_songs, setlists)
}

/// The arrangement as the desktop draws it (its items built apart, the
/// window's copy read apart: `Mode::Live`), `shell` inside app-shell's
/// window or not: a setlist opened, its first song's item is drawn, and
/// after a switch, the next song's: what's built and published follows the
/// song. (What's painted is the canvas's: the desk's empty arrangement was
/// its kept frame, `arrangement_canvas::widget`'s test.)
fn the_arrangement_draws_the_songs(shell: bool, before: bool, name: &str) {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test").join(name);
    let (songs, setlists) = two_songs(&base);
    let options = crate::harness::Options {
        mode: crate::harness::Mode::Live,
        shell,
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    // The app opens the setlist before it makes its windows (`main`); a
    // setlist can also be opened with a window there.
    if before {
        harness
            .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
            .expect("the setlist opens");
        harness.join("Cody").expect("a window");
    } else {
        harness.join("Cody").expect("a window");
        harness
            .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
            .expect("the setlist opens");
    }
    let drawn = |harness: &mut crate::harness::Harness| {
        for _ in 0..600 {
            harness.frames(1);
            let geometry = harness.people[0].screen.geometry.borrow().clone();
            if geometry.is_some_and(|geometry| geometry.of_kind("item").count() > 0) {
                return true;
            }
        }
        false
    };
    assert!(drawn(&mut harness), "the first song's item is drawn in the arrangement");
    crate::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    assert!(drawn(&mut harness), "the next song's item is drawn");
}

#[cfg(feature = "window")]
#[test]
fn the_arrangement_draws_the_setlists_song_in_the_shell() {
    the_arrangement_draws_the_songs(true, false, "arrangement-shell");
}

/// As the app starts on a setlist: the setlist opened, then the window.
#[cfg(feature = "window")]
#[test]
fn the_arrangement_draws_the_first_song_of_a_setlist_opened_before_the_window() {
    the_arrangement_draws_the_songs(true, true, "arrangement-shell-first");
}

#[test]
fn the_arrangement_draws_the_setlists_song() {
    the_arrangement_draws_the_songs(false, false, "arrangement-plain");
}

/// The arrangement's view in the window: (pixels a second, the time at its
/// left edge), and how wide its lanes are drawn.
fn view_and_width(harness: &crate::harness::Harness) -> (f64, f64, Option<f64>) {
    let person = &harness.people[0];
    let view = person.studio.borrow().timeline().view.clone();
    let geometry = person.screen.geometry.borrow().clone();
    let width = geometry
        .as_deref()
        .and_then(|geometry| crate::keys::zoom::Lanes::of(geometry, view.rows))
        .map(|lanes| lanes.width);
    (view.zoom, view.scroll, width)
}

/// Frames until `holds` (at most `most`): whether it came to hold.
fn until(harness: &mut crate::harness::Harness, most: u32, holds: impl Fn(&crate::harness::Harness) -> bool) -> bool {
    for _ in 0..most {
        harness.frames(1);
        if holds(harness) {
            return true;
        }
    }
    false
}

/// Whether the view shows from 0 to `end` seconds across its lanes, within a pixel.
fn fits(harness: &crate::harness::Harness, end: f64) -> bool {
    let (zoom, scroll, width) = view_and_width(harness);
    width.is_some_and(|width| scroll.abs() < 1e-9 && (zoom * end - width).abs() <= 1.0)
}

/// The owner's ask: a song shown the first time in a run fits the whole
/// song across the arrangement (the song open at the start too); a view
/// zoomed and scrolled by hand is as it was left when its tab comes back;
/// a song never shown still fits after others were zoomed.
#[test]
fn each_song_fits_when_first_shown_and_keeps_a_hands_view() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/song-views");
    let (songs_folder, setlists) = songs(&base, &[("One", 2.0, 30.0), ("Two", 5.0, 60.0), ("Three", 0.0, 90.0)]);
    let mut harness =
        crate::harness::Harness::open(&songs_folder.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness
        .setlist(&songs_folder.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.join("Cody").expect("a window");
    assert!(
        until(&mut harness, 900, |h| fits(h, 32.0)),
        "the song open at the start fits its 32 s: {:?}",
        view_and_width(&harness)
    );
    let run = |harness: &mut crate::harness::Harness, action: &str| {
        crate::harness::script(harness, &format!("Cody: do {action}"), &base).expect(action)
    };
    // By hand: zoomed in, scrolled on.
    run(&mut harness, r#"{"action": "timeline.set_zoom", "zoom": 240}"#);
    run(&mut harness, r#"{"action": "timeline.scroll_to", "at": 3.5}"#);
    harness.frames(10);
    let hand = view_and_width(&harness);
    assert_eq!((hand.0, hand.1), (240.0, 3.5), "the hand's view");
    // A song never shown fits, the hand's zoom on another notwithstanding.
    run(&mut harness, r#"{"action": "perform.go_to_song", "entry": 3}"#);
    harness.settle_on_the_engines().expect("the windows follow");
    assert!(
        until(&mut harness, 900, |h| fits(h, 90.0)),
        "Three fits its 90 s: {:?}",
        view_and_width(&harness)
    );
    // Back: as it was left.
    run(&mut harness, r#"{"action": "perform.go_to_song", "entry": 1}"#);
    harness.settle_on_the_engines().expect("the windows follow");
    assert!(
        until(&mut harness, 900, |h| {
            let (zoom, scroll, _) = view_and_width(h);
            (zoom, scroll) == (240.0, 3.5)
        }),
        "One as it was left: {:?}",
        view_and_width(&harness)
    );
    harness.frames(60);
    let (zoom, scroll, _) = view_and_width(&harness);
    assert_eq!((zoom, scroll), (240.0, 3.5), "and it stays");
    // And Two, never shown, fits its 65 s.
    run(&mut harness, r#"{"action": "perform.go_to_song", "entry": 2}"#);
    harness.settle_on_the_engines().expect("the windows follow");
    assert!(
        until(&mut harness, 900, |h| fits(h, 65.0)),
        "Two fits its 65 s: {:?}",
        view_and_width(&harness)
    );
}

/// The owner's crash: playing a song, a press on another song's tab. The
/// tab's press read the set while the switch it asked for wrote it
/// (`AlreadyBorrowed` in `Screen::follow_sets`).
#[test]
fn a_tab_pressed_while_a_song_plays_switches_without_a_panic() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/tab-press");
    let (songs, setlists) = two_songs(&base);
    let mut harness = crate::harness::Harness::open(&songs.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.join("Cody").expect("a window");
    harness.frames(30);
    crate::harness::script(&mut harness, r#"Cody: do {"action": "transport.play"}"#, &base).expect("plays");
    harness.frames(30);
    let at = {
        let window = &harness.people[0].window;
        let (left, top, width, height) = window.find(r#"[data-setlist-song="2"]"#).expect("the second song's tab is drawn");
        (left + width / 2.0, top + height / 2.0)
    };
    harness.point_at("Cody", at).expect("over the tab");
    harness.press("Cody").expect("pressed");
    harness.release("Cody").expect("let go");
    harness.settle_on_the_engines().expect("the windows follow");
    let current = dioxus::prelude::ReadableExt::peek(&harness.people[0].screen.set).current;
    assert_eq!(current, Some(setlist::EntryId(2)), "Two is the song now");
}

/// The performer's page over a set open: the song after is on it, and a
/// press while nothing plays goes there.
#[test]
fn the_performers_page_goes_to_the_song_after() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/performer");
    let (songs, setlists) = two_songs(&base);
    let mut harness = crate::harness::Harness::open(&songs.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.join("Cody").expect("a window");
    harness.frames(30);
    crate::harness::script(&mut harness, r#"Cody: do {"action": "command.toggle_performer"}"#, &base).expect("shown");
    harness.frames(30);
    let at = {
        let window = &harness.people[0].window;
        assert!(window.find("[data-perform=play]").is_some(), "the set is played from it");
        window.middle("[data-perform=next-song]").expect("the song after is on it")
    };
    harness.point_at("Cody", at).expect("over it");
    harness.press("Cody").expect("pressed");
    harness.release("Cody").expect("let go");
    harness.settle_on_the_engines().expect("the windows follow");
    let current = dioxus::prelude::ReadableExt::peek(&harness.people[0].screen.set).current;
    assert_eq!(current, Some(setlist::EntryId(2)), "Two is the song now");
}

/// A setlist's song switched to from the window opens apart from its
/// frames: the window keeps drawing while the engine opens it, the load
/// named after the song, and the window follows once it's in.
#[test]
fn a_song_switched_to_in_the_window_opens_apart_from_its_frames() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/song-apart");
    let (songs, setlists) = two_songs(&base);
    let mut harness = crate::harness::Harness::open(&songs.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness.join("Cody").expect("a window");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.people[0].screen.perform(setlist::PerformAction::GoToSong {
        entry: setlist::EntryId(2),
    });
    let mut frames = 0;
    while !harness.engine.loading.progress().is_some_and(|load| load.finished()) {
        harness.frames(1);
        frames += 1;
        assert!(frames < 5_000, "the switch never finished");
    }
    let load = harness.engine.loading.progress().expect("a load");
    assert_eq!((load.name.as_str(), load.opening), ("Two", loading::Opening::SetlistSong));
    assert!(
        load.stage(loading::Stage::Windows).state.over(),
        "the windows were caught up before it finished"
    );
    harness.settle_on_the_engines().expect("the window follows");
    let start = harness.people[0]
        .studio
        .borrow()
        .project()
        .items
        .all()
        .first()
        .map(|item| item.position);
    assert_eq!(start, Some(5.0), "the window holds the second song");
}

/// Loop pressed in the next song goes round that song's first bars, not
/// the stretch looped (or selected) in the song before.
#[test]
fn loop_pressed_in_the_next_song_is_that_songs_own() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/loop-next-song");
    let (songs, setlists) = two_songs(&base);
    let mut harness = crate::harness::Harness::open(&songs.join("One"), crate::harness::Options::default()).expect("the session opens");
    harness.join("Cody").expect("a window");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    let looped = |harness: &mut crate::harness::Harness, on: bool| {
        for _ in 0..600 {
            harness.frames(1);
            use transport::Transport as _;
            let state = harness.people[0].studio.borrow().transport().state();
            if state.looping == on {
                return state
                    .loop_range
                    .map(|range| (state.rate.seconds(range.start).0, state.rate.seconds(range.end).0));
            }
        }
        panic!("looping never became {on}");
    };
    harness.people[0].screen.run_action(
        timeline::TimelineAction::SetTimeSelection {
            range: Some(timeline::Range { start: 3.0, end: 4.0 }),
        }
        .into(),
    );
    harness.people[0].screen.run_command(key_bindings::Command::ToggleRepeat);
    assert_eq!(looped(&mut harness, true), Some((3.0, 4.0)), "the selection, in the first song");
    crate::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    looped(&mut harness, false);
    harness.people[0].screen.run_command(key_bindings::Command::ToggleRepeat);
    let (start, end) = looped(&mut harness, true).expect("a range");
    assert_eq!(start, 0.0);
    assert!(end > 4.0, "four bars from the start, not {end}");
}

/// The next song of a set has an effect of the same number: the window left
/// open is on that one, as big as it opened, and so is the next in it.
#[test]
fn an_effects_window_over_the_next_song_has_each_effects_size() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/harness-test/effect-next-song");
    let (songs, setlists) = songs(&base, &[("One", 2., 30.), ("Two", 5., 30.), ("Three", 0., 30.)]);
    for title in ["One", "Two"] {
        let on = track::TrackId(1);
        let adds = |id: &str, kind: &str| {
            let action = signal::ChainAction::AddBlock {
                layer: signal::MAIN.into(),
                block: signal::Block::signal(id, kind),
                at: None,
            };
            let owner = effect_chains::Owner::Track(on);
            project::ProjectAction::from(effect_chains::EffectsAction { owner, action })
        };
        let track = track::Track::new(on, title);
        let track = project::ProjectAction::Track(track::TrackAction::AddTrack { track });
        let project = project::ProjectState::default()
            .apply_all(&[track, adds("10", "eq"), adds("11", "bass-channel")])
            .expect("a song");
        std::fs::write(songs.join(title).join(format!("{title}.session")), session_text::to_text(&project)).expect("its session");
    }
    let options = crate::harness::Options {
        size: (1280, 726),
        screenset: "Mix".to_owned(),
        ..crate::harness::Options::default()
    };
    let mut harness = crate::harness::Harness::open(&songs.join("One"), options).expect("the session opens");
    harness.join("Cody").expect("a window");
    harness
        .setlist(&songs.display().to_string(), &setlists.display().to_string(), "set")
        .expect("the setlist opens");
    harness.settle_on_the_engines().expect("the first song");
    let does = |harness: &mut crate::harness::Harness, what: &dyn Fn(&crate::screen::Screen)| {
        let person = &mut harness.people[0];
        let screen = person.screen.clone();
        person.window.in_runtime(|| what(&screen));
        harness.frames(6);
        let window = harness.people[0].window.find("[data-effect-window]");
        window.map(|(_, _, w, h)| (w, h)).expect("its window")
    };
    let shows = |block: u64| {
        move |screen: &crate::screen::Screen| {
            let dock = screen.shown_dock().expect("a dock");
            let panel = dock.space().of_kind("effect").next().expect("its window").id;
            dock.set_state(panel, block.to_string());
        }
    };
    let eq = does(&mut harness, &|screen| {
        screen.open_effect(effect_chains::BlockId(10), crate::screen::OpenedFrom::Elsewhere);
    });
    let bass = does(&mut harness, &shows(11));
    assert_ne!(eq, bass);
    assert_eq!(does(&mut harness, &shows(10)), eq);
    crate::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the next song");
    harness.settle_on_the_engines().expect("the windows follow");
    assert_eq!(does(&mut harness, &shows(10)), eq, "as big over the next song");
    assert_eq!(does(&mut harness, &shows(11)), bass, "and whole");
    crate::harness::script(&mut harness, r#"Cody: do {"action": "perform.next_song"}"#, &base).expect("the third song");
    harness.settle_on_the_engines().expect("the window follows");
    let person = &mut harness.people[0];
    person.window.in_runtime(|| {
        let dock = person.screen.shown_dock().expect("a dock");
        assert!(dock.space().of_kind("effect").next().is_none(), "no insert on the third song");
    });
}
