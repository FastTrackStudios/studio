//! The chain with an engine under it and a block's panel open, in windows
//! from a laptop's to a desk's: nothing drawn over anything else, the
//! panel's own header always whole, and nothing moving because a level did.

use dioxus::prelude::*;
use effect_chains::{EffectChains, EffectsAction, Owner};
use face_form::FormFactor;
use headless_window::Headless;
use signal::{Block, BlockKind, Chain, ChainAction};
use signal_view_model::SignalEdit;

use crate::{ChainEditor, Live, LiveTaps, builtin};

const EFFECTS: [&str; 5] = ["comp", "eq", "saturation", "delay", "reverb"];
const OWNER: Owner = Owner::Master;

thread_local! {
    // layout:allow(static) the test's hand on what the page's taps heard
    static HEARD: std::cell::Cell<Option<Signal<Live>>> = const { std::cell::Cell::new(None) };
}

/// The levels between the blocks, `db` each.
fn live(db: f32) -> Live {
    Live {
        levels: vec![db; EFFECTS.len() + 1],
        spectrum: (0..31).map(|n| if n % 2 == 0 { db } else { -120.0 }).collect(),
        status: "Guitar: input 1 · heard 12.3 ms late (device 10.7 + mix 1.6)".into(),
        note: Some("Arm the track to hear its input through the chain".into()),
        ..Live::default()
    }
}

#[component]
fn Page() -> Element {
    effect_panel::window::use_faces_provider(|| {
        let folder = std::path::PathBuf::from(face_library::factory::SOURCE);
        face_library::Library::open(vec![(folder, face_library::Origin::Factory)], effect_schemas::all())
    });
    let heard = use_signal(|| live(-14.0));
    HEARD.set(Some(heard));
    use_context_provider(|| LiveTaps(heard.into()));
    let blocks = EFFECTS.iter().enumerate().map(|(n, name)| Block {
        name: (*name).into(),
        ..Block::new((n + 1).to_string(), BlockKind::Signal((*name).into()))
    });
    let chains = use_hook(|| {
        let chain = ChainAction::ReplaceChain {
            chain: Chain::serial("Guitar", blocks.collect()),
        };
        EffectChains::default()
            .apply(
                &EffectsAction {
                    owner: OWNER,
                    action: chain,
                },
                |_| true,
            )
            .expect("a chain of built-ins")
    });
    let execute = use_callback(|_: SignalEdit| Ok(()));
    rsx! {
        div { style: "position:absolute; inset:0; overflow:auto; padding:8px; background:#141417;",
            ChainEditor {
                chains,
                whose: OWNER,
                registry: builtin::registry(),
                catalog: builtin::catalog(vec![builtin::example_hosted()]),
                form: FormFactor::Pedal,
                execute,
            }
        }
    }
}

struct Opened(Headless);

/// The page in a window `width` wide, the panel of `effect` open.
fn opened(width: u32, effect: &str) -> Opened {
    let mut window = Headless::new(VirtualDom::new(Page), (width, 1_700), 0.0);
    let id = EFFECTS.iter().position(|name| *name == effect).expect("in the chain") + 1;
    let name = window.middle(&format!("[data-block-name=\"{id}\"]")).expect("the block's name");
    window.down(name, 1_000.0);
    window.up(name, 1_000.0);
    window.settle(1_000.0);
    window.pixels();
    Opened(window)
}

/// What the page has beside each other, each found by its box.
fn boxes(page: &Opened) -> Vec<(String, (f32, f32, f32, f32))> {
    page.0
        .tree()
        .elements
        .iter()
        .filter_map(|e| {
            let has = |name: &str| e.attr(name).is_some();
            let name = [
                "data-chain-header",
                "data-live",
                "data-presets",
                "data-replace",
                "data-browser",
                "data-block",
                "data-tap-meter",
                "data-lane-end",
                "data-effect-panel",
            ]
            .into_iter()
            .find(|name| has(name))?;
            Some((format!("{name}={}", e.attr(name).unwrap_or_default()), e.rect))
        })
        .collect()
}

fn over((ax, ay, aw, ah): (f32, f32, f32, f32), (bx, by, bw, bh): (f32, f32, f32, f32)) -> bool {
    ax + aw > bx + 0.5 && bx + bw > ax + 0.5 && ay + ah > by + 0.5 && by + bh > ay + 0.5
}

/// `(left, top, width, height)` all inside a window `width` wide.
fn inside((x, _, w, _): (f32, f32, f32, f32), width: u32) -> bool {
    x >= 0.0 && x + w <= width as f32
}

fn no_overlaps(width: u32, effect: &str) {
    let page = opened(width, effect);
    let boxes = boxes(&page);
    assert!(boxes.len() >= 5 + EFFECTS.len() * 2, "{boxes:?}");
    for (n, (name, a)) in boxes.iter().enumerate() {
        assert!(inside(*a, width), "{name} runs out of a window {width} wide: {a:?}");
        for (other, b) in &boxes[n + 1..] {
            assert!(!over(*a, *b), "in a window {width} wide, {name} {a:?} is over {other} {b:?}");
        }
    }
    // Every view of it, and the way to the whole window, in the header.
    let views: Vec<_> = page
        .0
        .tree()
        .elements
        .iter()
        .filter(|e| e.attr("data-view").is_some())
        .map(|e| e.rect)
        .collect();
    assert!(views.len() > 1, "{effect} has views");
    let expand = page.0.find("[data-panel-expand]").expect("the expand button");
    let panel = page.0.find("[data-effect-panel]").expect("the panel");
    for at in views.iter().chain([&expand]) {
        assert!(
            at.0 >= panel.0 && at.0 + at.2 <= panel.0 + panel.2,
            "{effect} at {width}: {at:?} is cut off by {panel:?}"
        );
    }
}

#[test]
fn nothing_is_drawn_over_anything_else_in_a_narrow_window() {
    no_overlaps(1_000, "reverb");
}

#[test]
fn nothing_is_drawn_over_anything_else_in_a_laptops_window() {
    no_overlaps(1_400, "comp");
}

#[test]
fn nothing_is_drawn_over_anything_else_in_a_desks_window() {
    no_overlaps(1_920, "delay");
}

#[test]
fn a_level_going_silent_moves_nothing() {
    let mut page = opened(1_400, "eq");
    let before = boxes(&page);
    for (n, db) in [-3.0, -100.0, -120.0].into_iter().enumerate() {
        let mut heard = HEARD.get().expect("the page is up");
        page.0.in_runtime(|| heard.set(live(db)));
        page.0.settle(2_000.0 + n as f64 * 16.0);
        assert_eq!(boxes(&page), before, "at {db} dB");
    }
    // And one with no reading at all.
    let mut heard = HEARD.get().expect("the page is up");
    page.0.in_runtime(|| {
        heard.set(Live {
            levels: Vec::new(),
            ..live(-14.0)
        })
    });
    page.0.settle(3_000.0);
    assert_eq!(boxes(&page), before, "with no reading");
}

#[test]
fn a_silent_band_of_the_spectrum_has_no_bar() {
    assert_eq!(crate::spectrum_bars(&[-120.0, -90.0], 240.0, 40.0), "");
    assert_eq!(
        crate::spectrum_bars(&[-45.0, -120.0, 0.0], 30.0, 40.0),
        "M1 40v-20h8v20zM21 40v-40h8v40z"
    );
}
