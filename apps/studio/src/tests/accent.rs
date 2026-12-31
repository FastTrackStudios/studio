//! The app's own colour under the sheets a computer's window has: what's
//! filled with it or written in it can be read, whatever the look's is.
//! `ACCENT_SHOTS=<folder>` keeps the pictures.

use dioxus::prelude::*;
use elsewhere_view::{Account, Known};
use headless_window::Headless;
use loading::{Opening, Progress, Report, Stage};
use theme::{Color, Look};

fn halfway() -> Progress {
    let reports = [
        Report::StageDone { stage: Stage::Reading },
        Report::StageDone { stage: Stage::Building },
        Report::Stage {
            stage: Stage::Media,
            total: 4,
        },
        Report::Item {
            stage: Stage::Media,
            name: "Kick.wav".into(),
            bytes: 2_000_000,
        },
    ];
    reports
        .iter()
        .fold(Progress::began("Steady Ground", Opening::Session, 0.0), |progress, report| {
            progress.apply(report, 1.0).expect("it goes on")
        })
}

#[component]
fn Window(accent: Option<Color>) -> Element {
    let look = use_signal(move || {
        let mut look = (*Look::fts()).clone();
        look.chrome.accent = accent.unwrap_or(look.chrome.accent);
        std::sync::Arc::new(look)
    });
    use_context_provider(|| theme::current::CurrentLook(look));
    let progress = use_signal(|| Some(halfway()));
    let known = use_signal(|| Known {
        account: Some(Account {
            unconfirmed: true,
            says: "Your mail address isn't confirmed yet".into(),
            ..Account::default()
        }),
        ..Known::default()
    });
    rsx! {
        style { {mixer_view::TAILWIND_CSS} }
        theme::current::Accent {}
        window_parts::Parts {}
        div { style: "position:absolute; inset:0; display:flex; gap:24px; padding:24px; background:#141518; font-family:system-ui, sans-serif;",
            div { style: "width:420px;", elsewhere_view::Computers { known, on: |_| {} } }
            div { style: "width:520px; height:420px;", loading_view::LoadingView { progress } }
            div { style: "width:300px; height:120px;", loading_view::LoadingView { progress, brief: true } }
        }
    }
}

#[test]
fn what_is_filled_with_the_accent_can_be_read_in_a_computers_window() {
    for (name, accent) in [
        ("look", None),
        ("dark", Some(Color::rgb(0x1e, 0x40, 0xaf))),
        ("light", Some(Color::rgb(0xf4, 0xe0, 0x90))),
    ] {
        let dom = VirtualDom::new_with_props(Window, WindowProps { accent });
        let mut window = Headless::new(dom, (1360, 480), 0.0);
        window.settle(50.0);
        let pair = window.middle("[data-pair]").expect("the way to add one");
        window.down(pair, 60.0);
        window.up(pair, 80.0);
        window.settle(100.0);
        if let Some(folder) = std::env::var_os("ACCENT_SHOTS") {
            let to = std::path::Path::new(&folder).join(format!("a59-accent-{name}.png"));
            headless_window::write_png(&to, &window.pixels()).expect("kept");
        }
        for main in ["[data-confirm]", "[data-pair-go]"] {
            let contrast = window.contrast(main);
            assert!(contrast >= 4.5, "{name}, {main}: {contrast:.1}");
        }
    }
}

/// The mixer's sheet is on the page beside every other.
#[test]
fn the_mixers_sheet_says_nothing_of_the_accent() {
    assert!(!mixer_view::TAILWIND_CSS.contains("--accent:"));
}
