//! The Render window: its geometry, its setup's request, and what it
//! shows of a render, drawn as markup.

use dioxus::prelude::*;
use render::{
    BouncePhase, BounceReport, BounceSongs, BouncedFile, BouncedSong, FileMark, FileReport, FileStats, Holds, LeftOut, Loudness, Meter,
    Normalize, Phase, Range, RenderMix, RenderReport, RenderRequest, Sample, Series, Source,
};
use track::TrackId;

use crate::geometry::{labels_that_fit, loudness_line, loudness_y, meter_at, readout, silent_end, slices_across, waveform};
use crate::setup::{Heard, Level, Over, Setup, Songs};
use crate::{Ask, Page, Refused, RenderWindow};

/// A 4 s stereo file in slices of a second: the third slice clips on the left.
fn file(stats: bool) -> FileReport {
    FileReport {
        losses: vec![],
        path: "Renders/Mix.wav".into(),
        length_s: 4.0,
        series: Series {
            slice_s: 1.0,
            peaks: vec![
                vec![[0.5, -0.5], [0.25, -0.25]],
                vec![[1.0, -1.0], [0.5, -0.5]],
                vec![[1.5, -0.9], [0.5, -0.5]],
                vec![[0.1, -0.1], [0.1, -0.1]],
            ],
            clipped: vec![2],
            momentary: vec![-20.0, -10.0, -8.0, -30.0],
            short_term: vec![-22.0, -15.0, -12.0, -18.0],
        },
        stats: stats.then_some(FileStats {
            peak_dbfs: 3.52,
            true_peak_dbtp: 3.6,
            clips: 20,
            max_momentary_lufs: -8.0,
            max_short_term_lufs: -12.0,
            integrated_lufs: -14.0,
            range_lu: 6.0,
            range_low_lufs: -18.0,
        }),
        marks: vec![
            FileMark {
                name: "Verse".into(),
                at_s: 1.0,
                end_s: Some(3.0),
            },
            FileMark {
                name: "Hit".into(),
                at_s: 2.0,
                end_s: None,
            },
        ],
    }
}

fn report(phase: Phase, files: Vec<FileReport>) -> RenderReport {
    RenderReport {
        id: 3,
        request: RenderMix {
            request: RenderRequest::default(),
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        },
        format: "WAV: 24bit PCM, 44100Hz, 2ch, 2116kbps".into(),
        folder: "/songs/Mix".into(),
        files,
        progress: if phase == Phase::Finished { 1.0 } else { 0.5 },
        phase,
        elapsed_s: 35.0,
        rendered_s: 276.5,
        meter: Meter {
            level_db: vec![-6.0, -7.0],
            hold_db: vec![0.8, -1.0],
            clipped: true,
        },
        saved: None,
    }
}

#[test]
fn the_waveform_draws_each_slice_and_what_clips_apart() {
    let (plain, clipped) = waveform(&file(false), 0, 400.0, 100.0);
    assert_eq!(plain.matches('M').count(), 3, "three slices that don't clip");
    assert_eq!(
        clipped, "M200.00 0.00h100.00V95.00h-100.00Z",
        "the third, a quarter of the way in, to the lane's top (past full scale) and down to -0.9"
    );
    assert!(plain.starts_with("M0.00 25.00h100.00V75.00"), "the first, ±0.5: {plain}");
    let mut partway = file(false);
    partway.series.peaks.truncate(1);
    assert_eq!(slices_across(&partway), 4, "while it renders, drawn across the whole file");
    assert_eq!(waveform(&partway, 1, 400.0, 100.0).0.matches('M').count(), 1);
}

#[test]
fn loudness_and_the_meter_sit_on_their_scales() {
    assert_eq!(
        (
            loudness_y(0.0, 180.0),
            loudness_y(-60.0, 180.0),
            loudness_y(-30.0, 180.0),
            loudness_y(-90.0, 180.0)
        ),
        (0.0, 180.0, 90.0, 180.0)
    );
    assert_eq!(
        loudness_line(&file(false), &[-30.0, 0.0], 400.0, 180.0),
        "M100.00 90.00L200.00 0.00",
        "each reading at its slice's end"
    );
    assert_eq!((meter_at(-60.0), meter_at(3.0), meter_at(-100.0)), (0.0, 1.0, 0.0));
    assert!((meter_at(0.0) - 60.0 / 63.0).abs() < 1e-9);
}

/// A song with something far to its right renders minutes of silence after
/// it, and the window said nothing.
#[test]
fn a_whole_song_that_ends_in_silence_says_from_where() {
    let quiet = vec![[0.00002, -0.00002]; 2];
    let ending = |silent: usize| {
        let mut file = file(true);
        file.series.peaks.extend(vec![quiet.clone(); silent]);
        file.length_s += silent as f64;
        file
    };
    assert_eq!(silent_end(&ending(4)), None, "a few seconds are nothing to say");
    assert_eq!(silent_end(&ending(312)), Some(312.0));
    let mut partway = ending(312);
    partway.series.peaks.truncate(100);
    assert_eq!(silent_end(&partway), None, "not all there yet");
    let mut empty = ending(312);
    empty.series.peaks.fill(quiet.clone());
    assert_eq!(silent_end(&empty), None, "silent all through isn't a late end");

    let done = report(Phase::Finished, vec![ending(312)]);
    let html = drawn(Page::Status, Some(done.clone()), 0);
    assert!(html.contains("Nothing sounds after 0:04: 5:12 of silence at the end."), "{html}");
    let mut passage = done.clone();
    passage.request.request.range = Range::TimeSelection;
    assert!(
        !drawn(Page::Status, Some(passage), 0).contains("Nothing sounds after"),
        "the ends asked for"
    );
    let running = RenderReport {
        phase: Phase::Running { file: 0 },
        ..done
    };
    assert!(
        !drawn(Page::Status, Some(running), 0).contains("Nothing sounds after"),
        "not before it's done"
    );
}

#[test]
fn the_readout_says_what_is_under_the_pointer() {
    let said = readout(&file(true), 250.0, 400.0).unwrap();
    assert_eq!(said, "0:02.500  peak +3.5 / -6.0 dB  LUFS-M -8.0  LUFS-S -12.0", "{said}");
    assert_eq!(readout(&file(true), 500.0, 400.0), None, "off the chart");
}

#[test]
fn the_setup_makes_the_request_it_shows() {
    let tracks = [TrackId(1), TrackId(4)];
    let plain = Setup::default().request(&tracks);
    assert_eq!(
        (
            plain.source,
            plain.range,
            plain.format.sample,
            plain.format.sample_rate,
            plain.normalize
        ),
        (Source::Master, Range::WholeSong, Sample::Int24, 48_000, Normalize::Off)
    );
    assert_eq!(plain.naming.pattern, "$project");
    let stems = Setup {
        heard: Heard::Stems,
        over: Over::EachRegion,
        level: Level::Streaming,
        ..Setup::default()
    }
    .request(&tracks);
    assert_eq!(
        stems.source,
        Source::Stems {
            tracks: tracks.into_iter().collect()
        }
    );
    assert_eq!(
        stems.naming.pattern, "$project $region $tracknumber $track",
        "each file named apart"
    );
    assert_eq!(
        stems.normalize,
        Normalize::Loudness {
            lufs: -14.0,
            ceiling: Some(-1.0)
        }
    );
}

#[test]
fn tracks_alone_are_asked_for_with_each_file_named_by_its_track() {
    let tracks = [TrackId(1), TrackId(4)];
    let setup = Setup {
        heard: Heard::Alone,
        ..Setup::default()
    };
    assert!(setup.bounce().is_none(), "a render, not a bounce");
    let request = setup.request(&tracks);
    assert_eq!(request.source, Source::Alone { tracks: tracks.into() });
    assert_eq!(request.naming.pattern, "$project $tracknumber $track");
}

#[test]
fn with_mastering_or_mix_only_is_asked_where_the_song_has_a_section() {
    // No section: nothing is asked, and one kept from before counts for nothing.
    let without = Setup {
        mastering: true,
        ..Setup::default()
    };
    assert!(!without.asks_mastering());
    assert!(!without.request(&[]).mastering);
    let with = Setup {
        has_mastering: true,
        ..without
    };
    assert!(with.asks_mastering());
    assert!(with.request(&[]).mastering);
    assert!(
        !Setup {
            mastering: false,
            ..with.clone()
        }
        .request(&[])
        .mastering
    );
    // Stems aren't the mix; the mix beside its buses is.
    let stems = Setup {
        heard: Heard::Stems,
        ..with.clone()
    };
    assert!(!stems.asks_mastering());
    assert!(!stems.request(&[TrackId(1)]).mastering);
    let buses = Setup {
        heard: Heard::MixAndBuses,
        ..with
    };
    assert!(buses.bounce().unwrap().mastering);
}

#[test]
fn a_set_or_the_mix_with_its_buses_is_a_bounce() {
    assert_eq!(Setup::default().bounce(), None);
    let buses = Setup {
        heard: Heard::MixAndBuses,
        tail: false,
        ..Setup::default()
    };
    let asked = buses.bounce().unwrap();
    assert_eq!(
        (asked.songs, asked.mix, asked.stems, asked.tail_ms),
        (BounceSongs::Open, true, true, 0)
    );
    assert_eq!(asked.folder, None, "its own: Renders");
    let elsewhere = Setup {
        folder: " /mixes ".into(),
        ..buses
    };
    assert_eq!(elsewhere.bounce().unwrap().folder.as_deref(), Some("/mixes"));
    let album = Setup {
        songs: Songs::Set,
        ..Setup::default()
    };
    let asked = album.bounce().unwrap();
    assert_eq!((asked.songs, asked.mix, asked.stems), (BounceSongs::PlayingSet, true, false));
    assert_eq!(
        (asked.sample, asked.sample_rate),
        (Sample::Int24, None),
        "24-bit at the project's rate"
    );
}

#[test]
fn a_bounces_files_are_listed_with_their_loudness_and_true_peak() {
    #[allow(non_snake_case)]
    fn Host(report: BounceReport) -> Element {
        rsx! { RenderWindow { page: Page::Bounce, report: None, bounce: report, selected: 0, tracks: Vec::new(), close_when_done: false, back_when_done: false, on: move |_: Ask| {} } }
    }
    let file = BouncedFile {
        losses: vec![],
        path: "/album/01 One.wav".into(),
        holds: Holds::Mix,
        frames: 96_000,
        sample_rate: 48_000,
        loudness: Loudness {
            integrated_lufs: -14.2,
            short_term_max_lufs: -10.0,
            range_lu: 5.0,
            true_peak_dbtp: -0.96,
            peak_dbfs: -1.0,
        },
        clips: 0,
        silent_end_s: None,
    };
    let late = BouncedFile {
        path: "/album/03 Three.wav".into(),
        frames: 48_000 * 429,
        silent_end_s: Some(280.0),
        ..file.clone()
    };
    let report = BounceReport {
        phase: BouncePhase::Failed {
            why: "not made: Two".into(),
        },
        songs: vec![
            BouncedSong {
                title: "One".into(),
                phase: BouncePhase::Finished,
                files: vec![file],
                silent: vec!["Brass".into()],
                missing: vec![],
                shared: vec!["Lead is #7, not #8".into()],
                ..BouncedSong::default()
            },
            BouncedSong {
                title: "Two".into(),
                phase: BouncePhase::Failed { why: "no media".into() },
                ..BouncedSong::default()
            },
            BouncedSong {
                title: "Three".into(),
                phase: BouncePhase::Finished,
                files: vec![late],
                ..BouncedSong::default()
            },
        ],
        ..BounceReport::default()
    };
    let mut dom = VirtualDom::new_with_props(Host, report);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    for said in [
        "01 One.wav",
        "Lead is #7, not #8",
        "0:02.000",
        "-14.2",
        "-1.0",
        "Silent: Brass",
        "no media",
        "Failed: not made: Two",
        "Nothing sounds after 2:29: 4:40 of silence at the end.",
    ] {
        assert!(html.contains(said), "{said}: {html}");
    }
    assert_eq!(html.matches("Nothing sounds after").count(), 1, "only of the one that does");
}

/// Whether the element that has `mark` says `what` is so.
fn is_on(html: &str, mark: &str, what: &str) -> bool {
    html.split('<')
        .any(|tag| tag.contains(mark) && tag.contains(&format!("{what}=\"true\"")))
}

fn drawn(page: Page, report: Option<RenderReport>, selected: usize) -> String {
    #[derive(Props, Clone, PartialEq)]
    struct Shown {
        page: Page,
        report: Option<RenderReport>,
        selected: usize,
    }
    #[allow(non_snake_case)]
    fn Host(shown: Shown) -> Element {
        rsx! { RenderWindow { page: shown.page, report: shown.report, selected: shown.selected, tracks: Vec::new(), close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
    }
    let mut dom = VirtualDom::new_with_props(Host, Shown { page, report, selected });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

/// A folder a render can't go in, a selection that isn't there: the reason
/// stands right before the button that was pressed, not only elsewhere.
#[test]
fn a_refused_render_says_why_beside_its_button() {
    #[allow(non_snake_case)]
    #[component]
    fn Host(refused: Option<Refused>) -> Element {
        rsx! { RenderWindow { page: Page::Setup, report: None, selected: 0, tracks: Vec::new(), browses: true, refused, close_when_done: false, back_when_done: false, on: move |_: Ask| {} } }
    }
    let page = |refused: Option<Refused>| {
        let mut dom = VirtualDom::new_with_props(Host, HostProps { refused });
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    };
    let said = |why: &str, elsewhere: bool| {
        let html = page(Some(Refused {
            why: why.into(),
            elsewhere,
        }));
        let (_, after) = html.split_once("data-render-refused").expect("the reason");
        let (said, _) = after.split_once("data-render-button=\"render\"").expect("the button after it");
        said.to_owned()
    };
    let no_regions = said(&render::RenderError::NoRegions.to_string(), false);
    assert!(no_regions.contains("The song has no regions"), "{no_regions}");
    assert!(!no_regions.contains("data-choice"), "in the buttons' row: {no_regions}");
    assert!(!no_regions.contains("Choose folder…"), "another folder doesn't help: {no_regions}");
    let away = said("The drive “T7” isn’t connected: /Volumes/T7/Exports", true);
    assert!(away.contains("“T7” isn’t connected") && away.contains("Choose folder…"), "{away}");
    assert!(!page(None).contains("data-render-refused"), "nothing refused, nothing said");
}

#[test]
fn a_finished_render_shows_its_numbers_its_meter_and_what_to_do_next() {
    let html = drawn(
        Page::Status,
        Some(report(
            Phase::Finished,
            vec![
                file(true),
                FileReport {
                    losses: vec![],
                    path: "Renders/Mix 2.wav".into(),
                    ..file(true)
                },
            ],
        )),
        1,
    );
    assert!(html.contains("Finished in 0:35 (7.9x realtime)"), "the status line");
    assert!(html.contains("WAV: 24bit PCM, 44100Hz, 2ch, 2116kbps"), "the format line");
    assert!(
        html.contains("data-render-hold=\"+0.8\"") && html.contains("data-clipped=\"true\""),
        "the peak held, and that it clipped"
    );
    for cell in ["Mix.wav", "0:04.000", "+3.5", "20", "-8.0", "-12.0", "-14.0", "6.0"] {
        assert!(html.contains(&format!(">{cell}<")), "the table's {cell}");
    }
    assert!(html.contains("data-render-row=\"1\" data-lit=\"true\""), "the picked file lit");
    assert!(
        html.contains("data-render-waveform=\"Renders/Mix 2.wav\""),
        "and its waveform shown"
    );
    for button in ["launch", "open-folder", "media-explorer", "export", "back", "close", "charts"] {
        assert!(html.contains(&format!("data-render-button=\"{button}\"")), "{button}");
    }
    assert!(is_on(&html, "data-render-check=\"back-when-done\"", "data-on"));
    assert!(
        html.contains("data-render-stepper=\"1\"") && html.contains("File 2 of 2:"),
        "the stepper, on the picked file"
    );
}

#[test]
fn a_running_render_shows_its_progress_and_can_be_cancelled() {
    let html = drawn(
        Page::Status,
        Some(report(Phase::Running { file: 0 }, vec![file(false), file(false)])),
        1,
    );
    assert!(html.contains("Rendering 1 of 2, 50%"));
    assert!(html.contains("data-render-progress=\"50\""));
    assert!(
        html.contains("data-render-button=\"cancel\"") && !html.contains("data-render-button=\"launch\""),
        "only Cancel while it runs"
    );
    assert!(html.contains("data-render-row=\"0\" data-lit=\"true\""), "the file under way shown");
}

#[test]
fn a_past_render_is_named_by_its_first_file_and_its_loudness() {
    let past = report(Phase::Finished, vec![file(true), file(true)]);
    assert_eq!(
        crate::past_line(&past),
        "Mix.wav and 1 more · -14.0 LUFS-I, peak +3.5 · WAV: 24bit PCM, 44100Hz, 2ch, 2116kbps"
    );
    let elsewhere = FileReport {
        path: "/home/me/Desktop/Mix.wav".into(),
        ..file(true)
    };
    let said = crate::past_line(&report(Phase::Finished, vec![elsewhere]));
    assert!(said.starts_with("Mix.wav · ") && said.ends_with(" · in /home/me/Desktop"), "{said}");
}

#[test]
fn the_setup_page_offers_each_choice() {
    let html = drawn(Page::Setup, None, 0);
    for choice in [
        "Source-Master mix",
        "Source-Stems (each track)",
        "Source-Tracks alone (before their folder)",
        "Bounds-Each region",
        "Depth-24-bit PCM",
        "Rate-48 kHz",
        "Channels-Mono",
        "Level-−14 LUFS, −1 dBTP",
    ] {
        assert!(html.contains(&format!("data-choice=\"{choice}\"")), "{choice}");
    }
    assert!(html.contains("data-render-button=\"render\""));
}

#[test]
fn a_label_is_drawn_only_where_it_fits() {
    let labels = vec![
        (0.0, Some(300.0), "Verse".to_owned()),
        (20.0, Some(400.0), "Chorus".to_owned()),
        (300.0, Some(310.0), "Bridge".to_owned()),
        (500.0, None, "Hit".to_owned()),
    ];
    let shown: Vec<String> = labels_that_fit(labels).into_iter().map(|(_, _, name)| name).collect();
    assert_eq!(
        shown,
        ["Verse", "Hit"],
        "Chorus would be over Verse's label; Bridge is wider than its region"
    );
}

#[test]
fn stepping_goes_round_the_files() {
    use crate::step;
    assert_eq!(
        (step(0, 18, 1), step(17, 18, 1), step(0, 18, -1), step(4, 18, -1), step(0, 0, 1)),
        (1, 0, 17, 3, 0)
    );
}

#[test]
fn escape_closes_the_window_and_no_other_key_asks_anything() {
    assert_eq!(crate::key_ask(&Key::Named(NamedKey::Escape)), Some(Ask::Close));
    for other in [
        Key::Character("d".into()),
        Key::Character(" ".into()),
        Key::Named(NamedKey::Enter),
        Key::Named(NamedKey::Backspace),
    ] {
        assert_eq!(crate::key_ask(&other), None, "{other:?}");
    }
}

#[test]
fn the_setup_lists_past_renders_only_when_one_was_kept() {
    fn setup_with(past: Vec<RenderReport>) -> String {
        #[allow(non_snake_case)]
        fn Host(past: Vec<RenderReport>) -> Element {
            rsx! { RenderWindow { page: Page::Setup, report: None, past, selected: 0, tracks: Vec::new(), close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
        }
        let mut dom = VirtualDom::new_with_props(Host, past);
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
    let unsaved = report(Phase::Finished, vec![file(true)]);
    assert!(
        !setup_with(vec![unsaved.clone()]).contains("Past renders"),
        "a render not kept beside its files: no heading over nothing"
    );
    let kept = RenderReport {
        saved: Some("Renders/Mix.render.json".into()),
        ..unsaved
    };
    let html = setup_with(vec![kept]);
    assert!(
        html.contains("Past renders") && html.contains("data-render-past=\"0\""),
        "the one kept, listed"
    );
}

/// Something soloed is all a master render has: said on the setup.
#[test]
fn a_solo_is_said_before_the_master_is_rendered() {
    fn setup_with(soloed: Vec<String>) -> String {
        #[allow(non_snake_case)]
        fn Host(soloed: Vec<String>) -> Element {
            rsx! { RenderWindow { page: Page::Setup, report: None, selected: 0, tracks: Vec::new(), soloed, close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
        }
        let mut dom = VirtualDom::new_with_props(Host, soloed);
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    assert!(!setup_with(Vec::new()).contains("data-render-soloed"));
    assert!(setup_with(names(&["Kick", "Snare"])).contains("Solo: Kick, Snare<"));
    assert!(setup_with(names(&["Kick", "Snare", "Bass", "Vox"])).contains("Solo: Kick, Snare and 2 more"));
}

/// What an export would go without is said before Render is pressed.
#[test]
fn effects_that_arent_running_are_said_before_the_render() {
    #[allow(non_snake_case)]
    fn Host((heard, without): (Heard, LeftOut)) -> Element {
        let defaults = Setup { heard, ..Setup::default() };
        rsx! { RenderWindow { page: Page::Setup, report: None, selected: 0, tracks: vec![TrackId(1)], defaults, without, close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
    }
    let one = |said: &str| vec![said.to_owned()];
    let without = LeftOut {
        mix: one("the mix\u{2019}s"),
        whole_mix: one("without a solo"),
        stems: one("the stems\u{2019}"),
        alone: Vec::new(),
    };
    let setup_with = |heard, without: LeftOut| {
        let mut dom = VirtualDom::new_with_props(Host, (heard, without));
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    };
    assert!(!setup_with(Heard::Master, LeftOut::default()).contains("data-render-without"));
    // What's said is of what the source chosen has in it.
    for (heard, said) in [
        (Heard::Master, &without.mix),
        (Heard::MixAndBuses, &without.whole_mix),
        (Heard::Stems, &without.stems),
    ] {
        let shown = setup_with(heard, without.clone());
        assert!(shown.contains("data-render-without=\"1\"") && shown.contains(&said[0]), "{said:?}");
    }
    assert!(!setup_with(Heard::Alone, without).contains("data-render-without"));
}

/// Back from a render goes on with the form as it was left: it was made anew
/// from Settings, and a second render in 32-bit float came out in 24-bit.
#[test]
fn back_from_a_render_the_form_is_as_it_was_left() {
    thread_local! {
        static SHOWN: std::cell::RefCell<(Page, Setup)> = std::cell::RefCell::new((Page::Setup, Setup::default()));
    }
    #[allow(non_snake_case)]
    fn Host() -> Element {
        let (page, defaults) = SHOWN.with_borrow(Clone::clone);
        let report = report(Phase::Finished, vec![file(true)]);
        rsx! { RenderWindow { defaults, page, report, selected: 0, tracks: Vec::new(), close_when_done: false, back_when_done: false, on: move |_: Ask| {} } }
    }
    let lit = |dom: &VirtualDom, name: &str| is_on(&dioxus_ssr::render(dom), &format!("data-choice=\"{name}\""), "aria-pressed");
    // The form as somebody left it, then what Settings says from there on.
    SHOWN.set((
        Page::Setup,
        Setup {
            sample: Sample::Float32,
            over: Over::TimeSelection,
            ..Setup::default()
        },
    ));
    let mut dom = VirtualDom::new(Host);
    dom.rebuild_in_place();
    assert!(lit(&dom, "Depth-32-bit float") && lit(&dom, "Bounds-Time selection"));
    for page in [Page::Status, Page::Setup] {
        SHOWN.set((page, Setup::default()));
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
        assert_eq!(dioxus_ssr::render(&dom).contains("data-choice"), page == Page::Setup);
    }
    assert!(lit(&dom, "Depth-32-bit float") && lit(&dom, "Bounds-Time selection"));
}

/// The mix with its buses is always the whole song: said where the bounds
/// were, never dropped without a word.
#[test]
fn a_bounce_says_it_is_the_whole_song_where_the_bounds_are_chosen() {
    fn setup_of(heard: Heard) -> String {
        #[allow(non_snake_case)]
        fn Host(defaults: Setup) -> Element {
            rsx! { RenderWindow { defaults, page: Page::Setup, report: None, selected: 0, tracks: Vec::new(), close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
        }
        let over = Over::TimeSelection;
        let mut dom = VirtualDom::new_with_props(
            Host,
            Setup {
                heard,
                over,
                ..Setup::default()
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }
    let master = setup_of(Heard::Master);
    assert!(master.contains("data-choice=\"Bounds-Time selection\"") && !master.contains("Entire song, always"));
    let bounce = setup_of(Heard::MixAndBuses);
    assert!(!bounce.contains("data-choice=\"Bounds-Time selection\"") && bounce.contains("Entire song, always"));
}

#[test]
fn exact_bounds_are_opt_in_and_require_both_times_in_order() {
    let mut setup = Setup {
        over: Over::Seconds,
        start: "1.25".into(),
        ..Setup::default()
    };
    for end in ["", "1.25", "0", "NaN", "inf"] {
        setup.end = end.into();
        assert!(setup.span().is_none());
    }
    setup.end = "149.428".into();
    assert_eq!(setup.request(&[]).range, Range::Span { from: 1.25, to: 149.428 });
    setup.over = Over::WholeSong;
    assert_eq!(setup.request(&[]).range, Range::WholeSong);
}

#[test]
fn the_mixer_bounces_selected_ids_even_with_duplicate_names_and_forgets_them_for_a_set() {
    let mut setup = Setup {
        heard: Heard::MixAndBuses,
        buses: vec![(TrackId(3), "Room".into()), (TrackId(8), "Room".into())],
        sample: Sample::Float32,
        ..Default::default()
    };
    let selected = setup.bounce().unwrap();
    assert!(selected.mix && selected.stems);
    assert_eq!(selected.buses, ["#3", "#8"]);
    assert_eq!(selected.sample, Sample::Float32);
    setup.songs = Songs::Set;
    assert!(setup.bounce().unwrap().buses.is_empty());
}

#[test]
fn a_mix_per_version_needs_two_and_a_preset_keeps_the_song_s_own() {
    let version = |name: &str, id| render::Version {
        name: name.into(),
        tracks: [TrackId(id)].into(),
    };
    let one = Setup {
        heard: Heard::Versions,
        versions: vec![version("English", 1)],
        ..Setup::default()
    };
    assert!(!one.ready(), "one version is the master mix");
    let two = Setup {
        versions: vec![version("English", 1), version("German", 2)],
        ..one.clone()
    };
    assert!(two.ready() && two.bounce().is_none());
    let request = two.request(&[]);
    assert_eq!(
        request.source,
        Source::Versions {
            versions: two.versions.clone()
        }
    );
    assert_eq!(request.naming.pattern, "$project $track");

    let kept = Setup { rate: 96_000, ..one };
    let form = Setup {
        versions: two.versions.clone(),
        ..Setup::default()
    }
    .with(&kept);
    assert_eq!((form.heard, form.rate, form.versions), (Heard::Versions, 96_000, two.versions));
}

#[test]
fn presets_are_listed_and_saved_by_name() {
    #[allow(non_snake_case)]
    fn Host(presets: Vec<(String, Setup)>) -> Element {
        rsx! { RenderWindow { page: Page::Setup, report: None, selected: 0, tracks: Vec::new(), presets, close_when_done: false, back_when_done: true, on: move |_: Ask| {} } }
    }
    let drawn = |presets| {
        let mut dom = VirtualDom::new_with_props(Host, presets);
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    };
    let none = drawn(Vec::new());
    assert!(!none.contains("data-choice=\"Preset-") && none.contains("save-preset"));
    let one = drawn(vec![("Mastering".into(), Setup::default())]);
    assert!(one.contains("data-choice=\"Preset-Mastering\""));
}
