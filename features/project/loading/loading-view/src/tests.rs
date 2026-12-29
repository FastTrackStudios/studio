use loading::{Opening, Report};

use super::*;

fn loaded() -> Progress {
    let reports = [
        Report::StageDone { stage: Stage::Reading },
        Report::StageDone { stage: Stage::Building },
        Report::Stage {
            stage: Stage::Media,
            total: 48,
        },
        Report::Item {
            stage: Stage::Media,
            name: "Kick In.wav".into(),
            bytes: 210_000_000,
        },
        Report::Problem {
            stage: Stage::Media,
            problem: Problem {
                item: "Gone.wav".into(),
                kind: ProblemKind::Missing,
                why: "there's no file at Media/Gone.wav".into(),
            },
        },
        Report::Stage {
            stage: Stage::Lighting,
            total: 0,
        },
    ];
    reports
        .iter()
        .fold(Progress::began("Unbreakable", Opening::Session, 0.0), |progress, report| {
            progress.apply(report, 1.0).unwrap()
        })
}

fn drawn(progress: Option<Progress>) -> String {
    fn root(progress: Option<Progress>) -> Element {
        let progress = use_signal(|| progress.clone());
        rsx! { LoadingView { progress } }
    }
    let mut dom = VirtualDom::new_with_props(root, progress);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn sizes_and_counts_read_as_a_person_says_them() {
    assert_eq!(
        (size(0), size(999), size(1_500), size(210_000_000), size(1_400_000_000)),
        ("0 B".into(), "999 B".into(), "1.5 KB".into(), "210 MB".into(), "1.4 GB".into())
    );
    let progress = loaded();
    assert_eq!(counts(progress.stage(Stage::Media)), "1 of 48 audio files · 210 MB");
    assert_eq!(counts(progress.stage(Stage::Effects)), "", "not reached: nothing counted yet");
    assert_eq!(counts(progress.stage(Stage::Lighting)), "none", "skipped");
}

#[test]
fn the_card_says_the_song_the_stage_the_file_how_far_and_its_problems() {
    let card = Card::of(&loaded(), PROBLEMS_SHOWN);
    assert_eq!(
        (card.name.as_str(), card.stage, card.item.as_str()),
        ("Unbreakable", "Loading audio", "Kick In.wav")
    );
    assert_eq!(card.counts, "1 of 48 audio files · 210 MB");
    assert_eq!(card.problems.as_deref(), Some("1 problem: it loads without it"));
    assert_eq!(card.rows.len(), Stage::ALL.len());
    let states: Vec<&str> = card.rows.iter().map(|row| row.state).collect();
    assert_eq!(
        states,
        ["done", "done", "working", "waiting", "waiting", "skipped", "waiting", "waiting"]
    );
    assert_eq!(card.percent, Some((loaded().fraction() * 100.0).round() as u32));
}

#[test]
fn the_card_has_no_problem_line_until_there_is_one_and_says_ready_once_finished() {
    let progress = Progress::began("Song", Opening::Session, 0.0);
    assert_eq!(Card::of(&progress, 4).problems, None);
    let finished = progress.apply(&Report::Finished, 1.0).unwrap();
    assert_eq!((Card::of(&finished, 4).stage, Card::of(&finished, 4).percent), ("Ready", Some(100)));
}

#[test]
fn the_newest_problems_are_the_ones_shown() {
    let mut progress = loaded();
    for n in 0..6 {
        let problem = Problem {
            item: format!("{n}.wav"),
            kind: ProblemKind::Missing,
            why: String::new(),
        };
        progress = progress
            .apply(
                &Report::Problem {
                    stage: Stage::Media,
                    problem,
                },
                2.0,
            )
            .unwrap();
    }
    let shown: Vec<String> = Card::of(&progress, 4).newest.into_iter().map(|problem| problem.item).collect();
    assert_eq!(shown, ["2.wav", "3.wav", "4.wav", "5.wav"]);
    assert_eq!(
        Card::of(&progress, 4).problems.as_deref(),
        Some("7 problems: it loads without them")
    );
}

#[test]
fn the_view_draws_the_card_its_stages_and_problems_with_the_style() {
    let html = drawn(Some(loaded()));
    for said in [
        "Unbreakable",
        "Loading audio",
        "Kick In.wav",
        "1 of 48 audio files",
        "1 problem",
        "Gone.wav",
        "missing",
        "class=\"row skipped\"",
    ] {
        assert!(html.contains(said), "{said} in {html}");
    }
    assert!(html.contains(".loading .bar"), "its stylesheet comes with it");
    assert!(html.contains("width:"), "the bar's fill");
}

/// Ignition's, over its own window: the song and how far, no more.
#[test]
fn the_brief_card_is_the_name_and_the_bar() {
    fn root() -> Element {
        let progress = use_signal(|| Some(loaded()));
        rsx! { LoadingOver { progress, app: "Ignition", brief: true } }
    }
    let mut dom = VirtualDom::new(root);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("class=\"title\"") && html.contains("class=\"fill\""), "{html}");
    for gone in ["class=\"stages\"", "class=\"item\"", "class=\"problems\"", "class=\"brand\""] {
        assert!(!html.contains(gone), "{gone}: {html}");
    }
}

#[test]
fn the_view_draws_nothing_without_a_load() {
    assert_eq!(drawn(None), "");
}

#[test]
fn every_colour_in_the_style_is_a_theme_variable_with_a_fallback() {
    for (n, line) in STYLE.lines().enumerate() {
        if line.contains('#') && !line.trim_start().starts_with("/*") {
            assert!(line.contains("var(--"), "line {}: a colour not from the theme: {line}", n + 1);
        }
    }
}

#[test]
fn a_song_another_computer_opens_says_who_does_and_no_number() {
    let working = Report::Working {
        stage: Stage::Reading,
        name: "Studio".into(),
    };
    let progress = Progress::began("Unbreakable", Opening::Elsewhere, 0.0)
        .apply(&working, 1.0)
        .unwrap();
    let card = Card::of(&progress, PROBLEMS_SHOWN);
    assert_eq!((card.stage, card.item.as_str()), ("Opened by your other computer", "Studio"));
    assert!(card.percent.is_none() && card.rows.is_empty());
    let drawn = drawn(Some(progress));
    let (_, drawn) = drawn.split_once("</style>").expect("the card, after its style");
    assert!(
        drawn.contains("Studio") && !drawn.contains('%') && !drawn.contains("stages"),
        "{drawn}"
    );
}

#[test]
fn a_song_another_session_is_closing_says_that_and_no_number() {
    let progress = Progress::began("River", Opening::Waiting, 0.0);
    let card = Card::of(&progress, PROBLEMS_SHOWN);
    assert_eq!(
        (card.name.as_str(), card.stage),
        ("River", "Waiting for the other Session to close")
    );
    assert!(card.percent.is_none() && card.rows.is_empty(), "how long isn't known");
}
