//! The pilot, end to end through the factory packages: dial the LA-2A on
//! its face, switch to Pro, tweak there, switch back.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use effect_face::Held;
use face_library::{Library, Origin};

use super::view::{self, Change};
use super::*;

mod ahead;
mod arcs;
mod feeds;
mod fingers;
mod hand;
mod modulation;
mod names;
mod rest;
mod reverb_axis;
mod small;
mod views;

const LA2A: &str = "fts.comp.la2a-gray";

pub(crate) fn library() -> Library {
    let factory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../face-library/factory");
    let library = Library::open(vec![(factory, Origin::Factory)], effect_schemas::all());
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    library
}

/// A block: its values and the view it shows.
struct Block {
    held: Held,
    face: Option<String>,
}

impl Block {
    fn apply(&mut self, changes: &[Change]) {
        for change in changes {
            change.apply(&mut self.held, &mut self.face);
        }
    }
}

fn panel(library: &Library, block: &Block) -> PanelSurface {
    let package = view::shown(library, "comp", block.face.as_deref()).expect("a package");
    let mut panel = PanelSurface::new(Arc::clone(package));
    panel.show(&block.held);
    panel
}

fn shot(panel: &mut PanelSurface, name: &str) {
    let Some(folder) = std::env::var_os("PANEL_SHOTS") else { return };
    let png = panel.png(2.0, 0.0).expect("a png");
    std::fs::write(Path::new(&folder).join(name), png).expect("a shot");
}

#[test]
fn a_new_compressor_shows_its_pro() {
    let library = library();
    let block = Block {
        held: Held::new(),
        face: None,
    };
    let mut pro = panel(&library, &block);
    assert_eq!(pro.package().face.id(), "fts.comp.pro");
    shot(&mut pro, "comp-pro.png");
}

#[test]
fn the_views_are_the_pro_and_the_faces() {
    let library = library();
    let choices = view::choices(&library, &Looks::default(), "comp", &Held::new());
    assert_eq!(choices[0].id, None);
    assert!(
        choices
            .iter()
            .any(|c| c.id.as_deref() == Some(LA2A) && c.algorithm.as_deref() == Some("la2a"))
    );
}

#[test]
fn face_to_pro_and_back() {
    let library = library();
    let mut block = Block {
        held: Held::new(),
        face: None,
    };

    // Open the LA-2A face: the LA-2A algorithm is selected with it.
    let switch = view::switch(&library, "comp", Some(LA2A), &block.held);
    assert_eq!(
        switch,
        vec![
            Change::Face(Some(LA2A.into())),
            Change::Parameter {
                id: "profile".into(),
                value: 2.0
            }
        ]
    );
    block.apply(&switch);

    // Dial it: Peak Reduction up by a hand on the knob.
    let mut face = panel(&library, &block);
    assert_eq!(face.package().face.id(), LA2A);
    let knob = face.centre_of("opto/peak_reduction").expect("the Peak Reduction knob");
    let dialled = face.drag(knob, (knob.0, knob.1 - 60.0), 0.0);
    block.apply(&dialled);
    let peak = block.held["la2a_peak_reduction"];
    assert!(peak > 0.3, "Peak Reduction went up: {dialled:?}");
    // And Gain typed in.
    block.apply(&face.typed("opto/gain", "55").unwrap());
    assert!((block.held["la2a_gain"] - 0.55).abs() < 1e-9);
    face.show(&block.held);
    shot(&mut face, "comp-la2a-dialled.png");

    // Pro: the same engine, the LA-2A still selected, what was dialled shown.
    block.apply(&view::switch(&library, "comp", None, &block.held));
    assert_eq!(block.face, None);
    assert_eq!(block.held["profile"], 2.0);
    let mut pro = panel(&library, &block);
    assert_eq!(pro.readout("comp/la2a_gain").map(|(_, text)| text).as_deref(), Some("55 %"));
    shot(&mut pro, "comp-pro-la2a.png");

    // Tweak in Pro what the face can't show: the lookahead.
    block.apply(&pro.typed("comp/lookahead", "5").unwrap());
    assert!((block.held["lookahead"] - 5.0).abs() < 1e-9);

    // Back to the face: kept, and marked.
    block.apply(&view::switch(&library, "comp", Some(LA2A), &block.held));
    let mut face = panel(&library, &block);
    let marked = view::pro_settings(&face.package().face, &block.held);
    assert_eq!(marked, vec!["Lookahead".to_string()]);
    assert_eq!(block.held["lookahead"], 5.0);
    assert!((block.held["la2a_peak_reduction"] - peak).abs() < 1e-9);
    shot(&mut face, "comp-la2a-back.png");

    // Cleared from the mark: the lookahead back to its default, the face's own kept.
    block.apply(&view::clear_pro_settings(&face.package().face, &block.held));
    assert_eq!(block.held["lookahead"], 0.0);
    assert!(view::pro_settings(&face.package().face, &block.held).is_empty());
    assert!((block.held["la2a_gain"] - 0.55).abs() < 1e-9);
}

#[test]
fn the_pitch_correctors_page_shows_the_note_sung_and_the_keys() {
    let library = library();
    let mut block = Block {
        held: Held::new(),
        face: None,
    };
    let mut pro = PanelSurface::new(Arc::clone(view::shown(&library, "pitch-correction", None).expect("its page")));
    pro.show(&block.held);
    let wave = |size: f64| (0..240).map(|n| (f64::from(n) / 13.0).sin() * 8.0 + size).collect::<Vec<_>>();
    for (feed, values) in [
        ("pitch_sung", wave(28.0)),
        ("pitch_played", wave(0.0)),
        ("note_sung", vec![57.28]),
        ("note_aimed", vec![57.0]),
        ("pitch_pull", vec![-28.0]),
    ] {
        pro.feed(feed, &values, 0.0);
    }
    for key in 0..12 {
        let lit = [0.4, 0.0, 0.4, 0.0, 0.4, 0.4, 0.0, 0.4, 0.0, 1.0, 0.0, 0.4][key];
        pro.feed(&format!("pitch_key_{key}"), &[lit], 0.0);
    }
    block.apply(&pro.typed("tune/speed", "10").unwrap());
    pro.show(&block.held);
    shot(&mut pro, "pitch-correction.png");
}

#[test]
fn a_face_the_library_hasnt_got_shows_the_pro() {
    let library = library();
    assert_eq!(
        view::shown(&library, "comp", Some("someone.comp.gone")).unwrap().face.id(),
        "fts.comp.pro"
    );
}

#[test]
fn double_click_resets_a_knob_to_the_faces_default() {
    let library = library();
    let block = Block {
        held: [("la2a_peak_reduction".to_string(), 0.9)].into_iter().collect(),
        face: Some(LA2A.into()),
    };
    let mut face = panel(&library, &block);
    let knob = face.centre_of("opto/peak_reduction").unwrap();
    assert_eq!(face.control_at(knob.0, knob.1).as_deref(), Some("opto/peak_reduction"));
    let reset = face.reset("opto/peak_reduction").unwrap();
    assert_eq!(reset.len(), 1);
    let Change::Parameter { value, .. } = &reset[0] else {
        panic!("{reset:?}")
    };
    assert!((value - 0.232).abs() < 1e-9);
}

#[test]
fn the_power_switch_bypasses_the_block() {
    let library = library();
    let block = Block {
        held: Held::new(),
        face: Some(LA2A.into()),
    };
    let mut face = panel(&library, &block);
    let at = face.centre_of("opto/power").expect("the power switch");
    let changes = face.click(at, 0.0);
    assert!(changes.contains(&Change::Bypass(true)), "{changes:?}");
}

#[test]
fn the_meters_take_the_engines_feeds() {
    let library = library();
    let block = Block {
        held: Held::new(),
        face: None,
    };
    let mut pro = panel(&library, &block);
    pro.feed("gain_reduction", &[-6.0], 0.0);
    pro.feed("input", &[-12.0, -14.0], 0.0);
    let history: Vec<f64> = (0..300).map(|i| -((f64::from(i) / 30.0).sin().abs() * 9.0)).collect();
    pro.feed("gain_reduction_history", &history, 0.0);
    let input: Vec<f64> = (0..300).map(|i| -30.0 + (f64::from(i) / 17.0).sin() * 12.0).collect();
    pro.feed("input_history", &input, 0.0);
    shot(&mut pro, "comp-pro-metering.png");
}

/// Where a hand finds control `address`, the middle of where it can be
/// pressed; none while it is out of sight.
fn reach(panel: &PanelSurface, address: &str) -> Option<(f64, f64)> {
    const STEP: f64 = 12.0;
    let (w, h) = panel.size();
    let count = |length: f64| (length / STEP) as u32;
    let mut points = Vec::new();
    for row in 0..count(h) {
        points.extend((0..count(w)).map(|column| (f64::from(column) * STEP, f64::from(row) * STEP)));
    }
    points.retain(|at| panel.control_at(at.0, at.1).as_deref() == Some(address));
    let middle = |of: fn(&(f64, f64)) -> f64| points.iter().map(of).sum::<f64>() / points.len() as f64;
    (!points.is_empty()).then(|| (middle(|at| at.0), middle(|at| at.1)))
}

#[test]
fn a_band_that_is_pressed_shows_its_controls() {
    let library = library();
    let with = |bands: f64| Block {
        held: [("bands".to_string(), bands)].into_iter().collect(),
        face: None,
    };
    let one = panel(&library, &with(0.0));
    assert!(reach(&one, "comp/ratio").is_some(), "one band has the compressor's own");
    assert_eq!(reach(&one, "comp/mb_ratio_1"), None);

    let block = with(3.0);
    let mut pro = panel(&library, &block);
    assert_eq!(reach(&pro, "comp/ratio"), None);
    let ratio = reach(&pro, "comp/mb_ratio_1").expect("the first is picked");
    // The third goes from 500 Hz to 1.8 kHz. Which one is picked is the
    // face's own: nothing changes in the engine.
    assert!(pro.click((664.0, 330.0), 0.0).is_empty());
    pro.show(&block.held);
    assert_eq!(pro.control_at(ratio.0, ratio.1).as_deref(), Some("comp/mb_ratio_3"));
    assert_eq!(reach(&pro, "comp/mb_ratio_1"), None);
    shot(&mut pro, "comp-pro-band-3.png");
}

#[test]
fn a_bands_handle_moves_its_threshold_and_a_crossover_its_edges() {
    let library = library();
    let block = Block {
        held: [("bands".to_string(), 3.0)].into_iter().collect(),
        face: None,
    };
    // Band 3's handle, at -20 dB in its middle, and where it meets band 2.
    for (at, name) in [((664.0, 167.0), "mb_threshold_3"), ((610.0, 353.0), "split_2")] {
        let mut pro = panel(&library, &block);
        let changes = pro.drag(at, (at.0 + 30.0, at.1 + 30.0), 0.0);
        let moves = |c: &Change| matches!(c, Change::Parameter { id, .. } if id == name);
        assert!(!changes.is_empty() && changes.iter().all(moves), "{name}: {changes:?}");
    }
}

/// A new block of `effect` shows its Pro, and a hand on `knob` writes `param`.
fn a_new_block_shows_its_pro_and_a_knob_writes(effect: &str, knob: &str, param: &str, shot_name: &str) {
    let library = library();
    let package = view::shown(&library, effect, None).expect("a Pro");
    assert_eq!(package.face.id(), format!("fts.{effect}.pro"));
    let mut pro = PanelSurface::new(Arc::clone(package));
    pro.show(&Held::new());
    let at = pro.centre_of(knob).unwrap_or_else(|| panic!("{knob} on the {effect} Pro"));
    let changes = pro.drag(at, (at.0, at.1 - 40.0), 0.0);
    assert!(
        changes.iter().any(|c| matches!(c, Change::Parameter { id, .. } if id == param)),
        "{changes:?}"
    );
    pro.feed("gain_reduction", &[-9.0], 0.0);
    pro.feed("input", &[-14.0, -15.0], 0.0);
    pro.feed("output", &[-18.0, -19.0], 0.0);
    let history: Vec<f64> = (0..300).map(|i| -((f64::from(i) / 25.0).sin().abs() * 14.0)).collect();
    pro.feed("gain_reduction_history", &history, 0.0);
    let input: Vec<f64> = (0..300).map(|i| -40.0 + (f64::from(i) / 9.0).sin().abs() * 30.0).collect();
    pro.feed("input_history", &input, 0.0);
    let spectrum: Vec<f64> = (0..128)
        .map(|i| -30.0 - f64::from(i) * 0.35 + (f64::from(i) / 5.0).sin() * 6.0)
        .collect();
    pro.feed("spectrum", &spectrum, 0.0);
    shot(&mut pro, shot_name);
}

#[test]
fn the_gate_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("gate", "gate/attack", "attack", "gate-pro.png");
}

#[test]
fn the_de_esser_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("de-esser", "deesser/range", "range", "de-esser-pro.png");
}

#[test]
fn a_narrow_place_names_the_view_and_the_algorithm() {
    let library = library();
    let held: Held = [("profile".to_string(), 2.0), ("lookahead".to_string(), 4.0)].into_iter().collect();
    let on_face = view::label(&library, &Looks::default(), "comp", Some(LA2A), &held).unwrap();
    assert_eq!(
        on_face,
        view::Label {
            view: "LA-2A".into(),
            algorithm: Some("LA-2A".into()),
            pro_settings: 1
        }
    );
    let on_pro = view::label(&library, &Looks::default(), "comp", None, &held).unwrap();
    assert_eq!(on_pro.view, "Pro");
    assert_eq!(on_pro.algorithm.as_deref(), Some("LA-2A"));
    assert_eq!(on_pro.pro_settings, 0);
}

fn eq_pro(library: &Library, held: &Held) -> PanelSurface {
    let package = view::shown(library, "eq", None).expect("the EQ's Pro");
    let mut panel = PanelSurface::new(Arc::clone(package));
    panel.show(held);
    panel
}

/// Where a bell at `hz` and `db` sits on the EQ's graph: 14 Hz to 23.5 kHz
/// across 922, 0 dB at 264 and ±6 dB (the default range) 182 above it.
fn on_graph(hz: f64, db: f64) -> (f64, f64) {
    let across = (hz / 14.0).ln() / (23_500.0_f64 / 14.0).ln();
    (across * 922.0, 264.0 - db / 6.0 * 182.0)
}

/// An EQ with a bell at 400 Hz, flat.
fn one_bell() -> Held {
    let set = [("on_1", 1.0), ("type_1", 0.0), ("freq_1", 400.0), ("gain_1", 0.0)];
    set.map(|(id, value)| (id.to_string(), value)).into()
}

fn parameter(changes: &[Change], id: &str) -> Option<f64> {
    changes.iter().rev().find_map(|c| match c {
        Change::Parameter { id: at, value } if at == id => Some(*value),
        _ => None,
    })
}

/// A spectrum as the analyser sends it: dB per bin, low to high.
fn pink(bins: usize) -> Vec<f64> {
    (0..bins)
        .map(|i| {
            let u = i as f64 / bins as f64;
            -28.0 - u * 30.0 + (u * 40.0).sin() * 4.0
        })
        .collect()
}

#[test]
fn a_new_eq_shows_its_pro() {
    let library = library();
    let mut pro = eq_pro(&library, &Held::new());
    assert_eq!(pro.package().face.id(), "fts.eq.pro");
    pro.feed("spectrum", &pink(128), 0.0);
    shot(&mut pro, "eq-pro.png");
}

#[test]
fn a_hand_on_a_band_handle_moves_its_band() {
    let library = library();
    let mut held = one_bell();
    let at = on_graph(400.0, 0.0);
    let mut pro = eq_pro(&library, &held);
    let to = (at.0 + 120.0, at.1 - 60.0);
    let moved = pro.drag(at, to, 0.0);
    let freq = parameter(&moved, "freq_1").expect("band 1's frequency written");
    let gain = parameter(&moved, "gain_1").expect("band 1's gain written");
    assert!(freq > 600.0, "{moved:?}");
    // 60 px of the 182 from 0 to +6 dB.
    assert!((gain - 60.0 / 182.0 * 6.0).abs() < 0.2, "{moved:?}");
    for change in &moved {
        change.apply(&mut held, &mut None);
    }
    pro.show(&held);
    pro.feed("spectrum", &pink(128), 0.0);
    shot(&mut pro, "eq-pro-band-moved.png");
}

#[test]
fn the_picked_bands_knobs_write_its_parameters() {
    let library = library();
    let mut held = one_bell();
    for (id, value) in [("on_2", 1.0), ("type_2", 0.0), ("freq_2", 4_000.0), ("gain_2", 3.0)] {
        held.insert(id.to_string(), value);
    }
    let mut pro = eq_pro(&library, &held);
    assert_eq!(reach(&pro, "eq/b1_q"), None, "no band is picked");
    pro.click(on_graph(400.0, 0.0), 0.0);
    pro.show(&held);
    let knob = reach(&pro, "eq/b1_q").expect("band 1's Q");
    let turned = pro.drag(knob, (knob.0, knob.1 - 40.0), 0.0);
    assert!(parameter(&turned, "q_1").is_some_and(|q| q > 1.0), "{turned:?}");
    // The panel says a bell's own Q; the contract holds √2 times it.
    let q = pro.typed("eq/b1_q", "2").unwrap();
    assert!((parameter(&q, "q_1").unwrap() - 2.0 * std::f64::consts::SQRT_2).abs() < 1e-9);
    pro.click(on_graph(4_000.0, 3.0), 100.0);
    pro.show(&held);
    assert!(reach(&pro, "eq/b2_q").is_some(), "the other band's now");
    assert_eq!(reach(&pro, "eq/b1_q"), None);
}

#[test]
fn the_eq_pro_shows_the_selected_hardware_models_controls() {
    let library = library();
    let held: Held = [
        ("model".to_string(), 2.0),
        ("on_3".to_string(), 1.0),
        ("type_3".to_string(), 0.0),
        ("freq_3".to_string(), 1_800.0),
        ("gain_3".to_string(), -5.0),
        ("q_3".to_string(), 2.0),
        ("on_4".to_string(), 1.0),
        ("type_4".to_string(), 3.0),
        ("freq_4".to_string(), 60.0),
        ("slope_4".to_string(), 4.0),
    ]
    .into_iter()
    .collect();
    let mut pro = eq_pro(&library, &held);
    // The engine's drawer has the picked model's own controls, and no other's.
    assert!(pro.click((1011.0, 24.0), 0.0).is_empty());
    pro.show(&held);
    assert!(reach(&pro, "eq/neve_low_gain").is_some(), "the Neve's low gain");
    assert_eq!(reach(&pro, "eq/pultec_low_boost"), None);
    pro.feed("spectrum", &pink(128), 0.0);
    shot(&mut pro, "eq-pro-neve.png");
}

/// Switching to a hardware face selects its algorithm, and its controls
/// write the engine.
fn the_hardware_face_selects_and_writes(effect: &str, id: &str, param: &str, value: f64, shot_name: &str) {
    let library = library();
    let mut block = Block {
        held: Held::new(),
        face: None,
    };
    block.apply(&view::switch(&library, effect, Some(id), &block.held));
    let package = view::shown(&library, effect, Some(id)).unwrap_or_else(|| panic!("{id}"));
    assert_eq!(package.face.id(), id);
    let (selector, chosen) = package.face.selects().expect("an algorithm");
    // A face whose algorithm is the effect's default (the pitch shifter's
    // Spectral) leaves the block at it, writing nothing.
    let schema = effect_schemas::all().into_iter().find(|s| s.effect == effect).expect("a schema");
    let default = schema.parameter(selector).expect("the selector").default;
    assert_eq!(
        block.held.get(selector).copied().unwrap_or(default),
        chosen,
        "{id} selects its algorithm"
    );
    let mut face = PanelSurface::new(Arc::clone(package));
    face.show(&block.held);
    assert!(
        face.package()
            .face
            .controls()
            .iter()
            .any(|c| c.writes.iter().any(|(p, _)| p == param)),
        "{id} writes {param}"
    );
    let _ = value;
    shot(&mut face, shot_name);
}

#[test]
fn the_1176_selects_its_profile() {
    the_hardware_face_selects_and_writes("comp", "fts.comp.1176", "ratio", 4.0, "comp-1176.png");
}

#[test]
fn the_pultec_selects_its_model() {
    the_hardware_face_selects_and_writes("eq", "fts.eq.pultec", "pultec_low_boost", 0.0, "eq-pultec.png");
}

#[test]
fn the_limiter_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("limiter", "limiter/ceiling", "ceiling", "limiter-pro.png");
}

#[test]
fn the_transient_designer_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("transient", "transient/attack", "attack", "transient-pro.png");
}

fn saturation_pro(library: &Library, held: &Held) -> PanelSurface {
    let package = view::shown(library, "saturation", None).expect("the saturator's Pro");
    let mut panel = PanelSurface::new(Arc::clone(package));
    panel.show(held);
    panel
}

/// Where things of the saturator's Pro are, on its face of 1040 by 660.
mod sat {
    pub const DRIVE: (f64, f64) = (465.0, 475.0);
    pub const BANDS: (f64, f64) = (100.0, 642.0);
    pub const MODULATION: (f64, f64) = (253.0, 642.0);
    pub const ROUTES: (f64, f64) = (165.0, 102.0);
    pub const PADS: (f64, f64) = (225.0, 102.0);
    /// The second ten routes, and the first of the ten shown.
    pub const SECOND_TEN: (f64, f64) = (714.0, 102.0);
    pub const TARGET: (f64, f64) = (400.0, 166.0);
    pub const AMOUNT: (f64, f64) = (660.0, 166.0);

    pub fn source(n: usize) -> (f64, f64) {
        (118.0 + 114.0 * (n as f64 - 1.0), 155.0)
    }

    pub fn step(n: usize) -> (f64, f64) {
        (64.0 + 57.0 * (n as f64 - 0.5), 267.0)
    }
}

/// Presses something that is the face's own, and shows the block's values
/// again, as a host does.
fn press(pro: &mut PanelSurface, held: &Held, at: (f64, f64)) {
    let changes = pro.click(at, 0.0);
    assert!(changes.is_empty(), "the face's own: {changes:?}");
    pro.show(held);
}

/// Writes what a hand changed, as a host does.
fn write(pro: &mut PanelSurface, held: &mut Held, changes: &[Change]) {
    for change in changes {
        change.apply(held, &mut None);
    }
    pro.show(held);
}

/// What the saturator's engine tells while it plays.
fn play(pro: &mut PanelSurface) {
    let bent: Vec<f64> = (0..65).map(|i| ((f64::from(i) / 32.0 - 1.0) * 2.4).tanh() * 0.8).collect();
    let harmonics = [0.5, 0.8, 0.2, 0.4, 0.1, 0.2, 0.05];
    for band in ["", "_band_1", "_band_2", "_band_3"] {
        pro.feed(&format!("transfer{band}"), &bent, 0.0);
        pro.feed(&format!("reach{band}"), &[0.7, -0.75, 0.75], 0.0);
        pro.feed(&format!("harmonics{band}"), &harmonics, 0.0);
    }
    pro.feed("input", &[-10.0, -11.0], 0.0);
    pro.feed("spectrum", &pink(128), 0.0);
    pro.feed("spectrum_input", &pink(128), 0.0);
}

#[test]
fn the_saturator_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("saturation", "sat/drive", "drive", "saturation-pro-main.png");
}

#[test]
fn the_saturators_two_ways_stand_in_one_place() {
    let library = library();
    let mut held = Held::new();
    let mut pro = saturation_pro(&library, &held);
    assert_eq!(pro.control_at(sat::DRIVE.0, sat::DRIVE.1).as_deref(), Some("sat/drive"));

    let changes = pro.click(sat::BANDS, 0.0);
    assert_eq!(parameter(&changes, "mb_enabled"), Some(1.0), "{changes:?}");
    write(&mut pro, &mut held, &changes);
    assert_eq!(pro.control_at(sat::DRIVE.0, sat::DRIVE.1).as_deref(), Some("sat/mb_drive_1"));
    let changes = pro.drag(sat::DRIVE, (sat::DRIVE.0, sat::DRIVE.1 - 40.0), 0.0);
    assert!(parameter(&changes, "mb_drive_1").is_some(), "{changes:?}");
    assert!(parameter(&changes, "drive").is_none(), "{changes:?}");
}

#[test]
fn a_press_on_a_band_picks_it() {
    let library = library();
    // Three bands: the third is there, the fourth isn't.
    let mut held: Held = [
        ("mb_enabled", 1.0),
        ("mb_band_count", 2.0),
        ("mb_xover_1", 160.0),
        ("mb_xover_2", 1400.0),
        ("mb_style_3", 7.0),
        ("mb_drive_3", 0.7),
        ("mb_tone_3", -0.4),
        ("mb_bass_3", 4.5),
    ]
    .map(|(id, value)| (id.to_string(), value))
    .into();
    let mut pro = saturation_pro(&library, &held);
    play(&mut pro);
    // The first split, by its frequency's tag; a double click puts it back.
    let split = (487.0, 375.0);
    let moved = pro.drag(split, (split.0 + 40.0, split.1), 0.0);
    assert!(parameter(&moved, "mb_xover_1").is_some_and(|hz| hz > 200.0), "{moved:?}");
    pro.show(&held);
    let (x, y) = split;
    let button = frame::embed::Button::Left;
    let reset = pro.pointer(frame::embed::Pointer::DoubleClick { x, y, button }, 0.0);
    assert!(
        parameter(&reset, "mb_xover_1").is_some_and(|hz| (hz - 120.0).abs() < 1e-6),
        "{reset:?}"
    );
    pro.show(&held);
    // Nothing of a band that is not there takes the hand.
    for x in (300..920).step_by(8) {
        let taken = pro.click((f64::from(x), 300.0), 0.0);
        assert!(parameter(&taken, "mb_xover_3").is_none(), "{taken:?}");
        pro.show(&held);
    }

    press(&mut pro, &held, (800.0, 90.0));
    assert_eq!(pro.control_at(sat::DRIVE.0, sat::DRIVE.1).as_deref(), Some("sat/mb_drive_3"));
    let turned = pro.drag(sat::DRIVE, (sat::DRIVE.0, sat::DRIVE.1 - 30.0), 0.0);
    assert!(parameter(&turned, "mb_drive_3").is_some(), "{turned:?}");
    assert!(parameter(&turned, "mb_drive_1").is_none(), "{turned:?}");
    write(&mut pro, &mut held, &turned);
    shot(&mut pro, "saturation-pro-multiband.png");
}

#[test]
fn the_picked_source_shows_its_steps() {
    let library = library();
    let mut held: Held = [("mb_enabled", 1.0), ("mod_kind_4", 0.0), ("mod_mode_4", 6.0), ("mod_sync_4", 1.0)]
        .map(|(id, value)| (id.to_string(), value))
        .into();
    for step in 1..=16 {
        held.insert(format!("mod_step_{step}_4"), ((step as f64) / 2.5).sin());
        held.insert(format!("mod_shape_{step}_4"), (step % 4) as f64);
    }
    let mut pro = saturation_pro(&library, &held);
    press(&mut pro, &held, sat::MODULATION);
    press(&mut pro, &held, sat::source(4));
    let step = sat::step(5);
    assert_eq!(pro.control_at(step.0, step.1).as_deref(), Some("sat/mod_step_5_4"));
    let drawn = pro.drag(step, (step.0, step.1 - 30.0), 0.0);
    assert!(parameter(&drawn, "mod_step_5_4").is_some(), "{drawn:?}");
    shot(&mut pro, "saturation-pro-modulation.png");
}

#[test]
fn the_routes_are_shown_ten_at_a_time() {
    let library = library();
    let mut held: Held = [
        ("mb_enabled", 1.0),
        ("mod_target_11", 10.0),
        ("mod_depth_11", 0.45),
        ("mod_target_12", 125.0),
        ("mod_depth_12", -0.3),
        ("mod_invert_12", 1.0),
    ]
    .map(|(id, value)| (id.to_string(), value))
    .into();
    let mut pro = saturation_pro(&library, &held);
    for at in [sat::MODULATION, sat::ROUTES, sat::SECOND_TEN] {
        press(&mut pro, &held, at);
    }
    let (target, amount) = (sat::TARGET, sat::AMOUNT);
    assert_eq!(pro.control_at(target.0, target.1).as_deref(), Some("sat/mod_target_11"));
    assert_eq!(
        pro.readout("sat/mod_target_11").map(|(_, text)| text).as_deref(),
        Some("Band 1 Dynamics")
    );
    let moved = pro.drag(amount, (amount.0 + 40.0, amount.1), 0.0);
    assert!(parameter(&moved, "mod_depth_11").is_some_and(|depth| depth > 0.45), "{moved:?}");
    shot(&mut pro, "saturation-pro-matrix.png");

    // The menu is about the route it was opened on: its first row is nothing.
    press(&mut pro, &held, target);
    let taken = pro.click((target.0, target.1 + 40.0), 0.0);
    assert_eq!(parameter(&taken, "mod_target_11"), Some(0.0), "{taken:?}");
    write(&mut pro, &mut held, &taken);
}

#[test]
fn a_hand_on_a_pad_moves_both_its_axes() {
    let library = library();
    let mut held: Held = [("mb_enabled".to_string(), 1.0)].into();
    let mut pro = saturation_pro(&library, &held);
    press(&mut pro, &held, sat::MODULATION);
    press(&mut pro, &held, sat::PADS);
    // The first pad's middle, where its handle starts.
    let centre = (210.5, 235.0);
    let moved = pro.drag(centre, (centre.0 + 58.0, centre.1 - 27.0), 0.0);
    let x = parameter(&moved, "pad_X_1").expect("X written");
    let y = parameter(&moved, "pad_Y_1").expect("Y written");
    assert!(x > 0.6 && y > 0.55, "{moved:?}");
    write(&mut pro, &mut held, &moved);
    shot(&mut pro, "saturation-pro-pads.png");
}

#[test]
fn the_delay_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("delay", "delay/feedback", "feedback", "delay-pro.png");
}

#[test]
fn the_delays_time_l_is_its_pictures_time() {
    a_new_block_shows_its_pro_and_a_knob_writes("delay", "delay/div_l", "div_l", "delay-pro-time.png");
}

#[test]
fn the_tape_echo_selects_its_machine() {
    the_hardware_face_selects_and_writes("delay", "fts.delay.tape", "time_l", 0.0, "delay-tape.png");
}

#[test]
fn the_reverb_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("reverb", "reverb/size", "size", "reverb-pro.png");
}

#[test]
fn the_modulation_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("modulation", "modulation/depth", "depth", "modulation-pro.png");
}

#[test]
fn the_plate_selects_its_algorithm() {
    the_hardware_face_selects_and_writes("reverb", "fts.reverb.plate", "decay_time", 0.0, "reverb-plate.png");
}

#[test]
fn the_flanger_selects_its_circuit() {
    the_hardware_face_selects_and_writes("modulation", "fts.modulation.flanger", "rate", 0.0, "modulation-flanger.png");
}

/// `effect`'s Pro holding `held`, shot as `name`.
fn pro_holding(effect: &str, held: &[(&str, f64)], name: &str) -> PanelSurface {
    let library = library();
    let package = view::shown(&library, effect, None).expect("a Pro");
    let mut pro = PanelSurface::new(Arc::clone(package));
    let held: Held = held.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
    pro.show(&held);
    shot(&mut pro, name);
    pro
}

#[test]
fn the_modulation_pro_names_each_circuits_knobs() {
    // The opto tremolo: its picture is the level's, its knobs groove, feel, accent, analog.
    let pro = pro_holding("modulation", &[("profile", 16.0)], "modulation-pro-tremolo.png");
    let at = pro.centre_of("modulation/knoba").expect("knob A");
    assert_eq!(pro.control_at(at.0, at.1).as_deref(), Some("modulation/knoba"));
    pro_holding("modulation", &[("profile", 11.0)], "modulation-pro-flanger.png");
}

#[test]
fn the_reverbs_decay_mode_shows_its_control() {
    let pro = pro_holding("reverb", &[("decay_mode", 1.0), ("decay_time", 4.0)], "reverb-pro-time.png");
    let at = pro.centre_of("reverb/decay_time").expect("the decay time");
    assert_eq!(pro.control_at(at.0, at.1).as_deref(), Some("reverb/decay_time"));
    let pro = pro_holding("reverb", &[("decay_mode", 0.0)], "reverb-pro-share.png");
    assert_eq!(
        pro.control_at(at.0, at.1).as_deref(),
        Some("reverb/decay"),
        "the % knob in its place"
    );
}

#[test]
fn a_delay_face_writes_its_time_and_a_phaser_plays_the_flanger() {
    the_hardware_face_selects_and_writes("delay", "fts.delay.analog", "time_l", 0.0, "delay-analog.png");
    the_hardware_face_selects_and_writes("modulation", "fts.modulation.phaser", "knoba", 0.0, "modulation-phaser.png");
    the_hardware_face_selects_and_writes("modulation", "fts.modulation.tremolo", "depth", 0.0, "modulation-tremolo.png");
    the_hardware_face_selects_and_writes("reverb", "fts.reverb.spring", "decay_time", 0.0, "reverb-spring.png");
}

#[test]
fn the_pro_shows_what_the_selected_algorithm_reads() {
    let library = library();
    let seen = |held: Held| {
        let mut pro = panel(&library, &Block { held, face: None });
        shot(&mut pro, "comp-pro-model.png");
        ["comp/threshold", "comp/la2a_peak_reduction", "comp/mix"].map(|address| reach(&pro, address).is_some())
    };
    assert_eq!(seen(Held::new()), [true, false, true], "the compressor's own");
    let la2a = [("profile".to_string(), 2.0)].into_iter().collect();
    assert_eq!(seen(la2a), [false, true, true], "the LA-2A's two, and the mix");
}

#[test]
fn the_pitch_shifter_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("pitch", "pitch/semitones", "semitones", "pitch-pro.png");
    a_new_block_shows_its_pro_and_a_knob_writes("pitch", "pitch/cents", "cents", "pitch-pro-fine.png");
    pro_holding("pitch", &[("algo", 4.0), ("semitones", -12.0)], "pitch-pro-octave.png");
}

/// The ruler is the coarse shift: a hand dragged along it to the right
/// raises the semitones.
#[test]
fn the_pitch_rulers_drag_is_the_shift() {
    let library = library();
    let package = view::shown(&library, "pitch", None).expect("a Pro");
    let mut pro = PanelSurface::new(Arc::clone(package));
    pro.show(&Held::new());
    // The ruler's middle (no shift), over the picture.
    let at = (461.0, 110.0);
    let changes = pro.drag(at, (at.0 + 200.0, at.1), 0.0);
    let raised = parameter(&changes, "semitones").expect("the shift");
    assert!(raised > 0.0, "{changes:?}");
}

#[test]
fn the_unison_shows_its_pro() {
    a_new_block_shows_its_pro_and_a_knob_writes("unison", "unison/detune", "detune", "unison-pro.png");
    pro_holding("unison", &[("voices", 5.0), ("algo", 1.0)], "unison-pro-five.png");
    pro_holding("unison", &[("voices", 8.0)], "unison-pro-eight.png");
}

#[test]
fn the_amp_the_capture_and_the_cabinet_show_their_pros() {
    a_new_block_shows_its_pro_and_a_knob_writes("amp-sim", "amp/input_db", "input_db", "amp-sim-pro.png");
    a_new_block_shows_its_pro_and_a_knob_writes("nam", "nam/output_db", "output_db", "nam-pro.png");
    a_new_block_shows_its_pro_and_a_knob_writes("cab", "cab/level", "level", "cab-pro.png");
}

#[test]
fn the_pitch_faces_select_their_engine() {
    the_hardware_face_selects_and_writes("pitch", "fts.pitch.transpose", "semitones", 0.0, "pitch-transpose.png");
    the_hardware_face_selects_and_writes("pitch", "fts.pitch.dive-bomb", "semitones", 0.0, "pitch-dive-bomb.png");
    the_hardware_face_selects_and_writes("pitch", "fts.pitch.voices", "mix", 0.0, "pitch-voices.png");
    the_hardware_face_selects_and_writes("pitch", "fts.pitch.harmonizer", "semitones", 0.0, "pitch-harmonizer.png");
    the_hardware_face_selects_and_writes("unison", "fts.unison.doubler", "wet", 0.0, "unison-doubler.png");
}

/// An amp's face has no algorithm to select (the capture is a file): it
/// changes nothing on the block, and its Gain writes the capture's input.
#[test]
fn an_amp_face_selects_nothing_and_its_gain_is_the_input() {
    let library = library();
    for (effect, id, shot_name) in [
        ("amp-sim", "fts.amp-sim.deluxe-reverb", "amp-sim-deluxe.png"),
        ("nam", "fts.nam.trio", "nam-trio.png"),
        ("cab", "fts.cab.2x12", "cab-2x12.png"),
    ] {
        let mut block = Block {
            held: Held::new(),
            face: None,
        };
        block.apply(&view::switch(&library, effect, Some(id), &block.held));
        assert_eq!(block.face.as_deref(), Some(id));
        assert!(block.held.is_empty(), "{id} changes no parameter: {:?}", block.held);
        let package = view::shown(&library, effect, Some(id)).unwrap_or_else(|| panic!("{id}"));
        assert!(package.face.selects().is_none(), "{id} selects nothing");
        let mut face = PanelSurface::new(Arc::clone(package));
        face.show(&block.held);
        shot(&mut face, shot_name);
    }
    let package = view::shown(&library, "amp-sim", Some("fts.amp-sim.deluxe-reverb")).expect("the Deluxe");
    let gain = package.face.control("deluxe/drive").expect("its Gain");
    assert_eq!(gain.writes[0].0, "input_db");
    assert!((gain.writes[0].1.to_engine(0.5) - 0.0).abs() < 1e-9, "noon is unity");
    assert!((gain.writes[0].1.to_engine(1.0) - 24.0).abs() < 1e-9);
}

/// The middle of picker `key`.
fn picker_of(panel: &PanelSurface, key: &str) -> (f64, f64) {
    panel
        .centre_of(&format!("{key}/name"))
        .unwrap_or_else(|| panic!("the {key} picker"))
}

#[test]
fn the_amps_pickers_choose_its_capture_and_cabinet() {
    let library = library();
    let package = view::shown(&library, "amp-sim", None).expect("the amp's Pro");
    let mut pro = PanelSurface::new(Arc::clone(package));
    let files = effect_face::Files {
        asset: None,
        state: Some(r#"{"amp":"rig-library/guitar/models/Deluxe Reverb.nam","cab":"irs/2x12.wav"}"#.into()),
    };
    pro.show(&Held::new());
    pro.show_files(&files);
    // Pressing Choose asks for the picker; it changes nothing on the block.
    let picker = picker_of(&pro, "amp/choose_amp");
    let changes = pro.click(picker, 0.0);
    assert_eq!(changes, vec![Change::Pick("amp/choose_amp".into())]);
    // A file chosen: the amp's state with its capture, the cabinet kept.
    let Some(Change::State(Some(state))) = view::choose_file(
        &pro.package().face,
        "amp/choose_amp",
        Some("rig-library/guitar/models/AC30.nam"),
        &files,
    ) else {
        panic!("a state")
    };
    assert!(state.contains("AC30.nam") && state.contains("irs/2x12.wav"), "{state}");
    shot(&mut pro, "amp-sim-pro-files.png");
}

#[test]
fn the_capture_players_picker_writes_its_asset() {
    let library = library();
    let package = view::shown(&library, "nam", None).expect("the capture player's Pro");
    let pro = PanelSurface::new(Arc::clone(package));
    let chosen = view::choose_file(
        &pro.package().face,
        "nam/choose",
        Some("rig-library/guitar/models/AC30.nam"),
        &effect_face::Files::default(),
    );
    assert_eq!(chosen, Some(Change::Asset(Some("rig-library/guitar/models/AC30.nam".into()))));
}

#[test]
fn a_microphone_without_its_model_says_so() {
    let library = library();
    let pro = view::shown(&library, "mic-modeling", None).expect("the microphone's Pro");
    for place in [None, Some(effect_face::Place::Tablet)] {
        let mut panel = PanelSurface::new(pro.at(place));
        panel.show(&Held::new());
        // (What is hidden isn't in the picture at all.)
        let mut says = |bar: Option<&HostBar>| {
            panel.show_host(bar);
            panel.scene(0.0).nodes.values().any(|n| n.name == "Mic model" && n.visible)
        };
        let running = HostBar::default();
        let missing = HostBar {
            missing: true,
            ..running.clone()
        };
        assert!(!says(None), "where no window says");
        assert!(!says(Some(&running)));
        assert!(says(Some(&missing)));
        assert!(!says(Some(&running)), "its model has come");
        panel.show_host(Some(&missing));
        shot(
            &mut panel,
            if place.is_some() {
                "mic-missing-tablet.png"
            } else {
                "mic-missing.png"
            },
        );
    }
}

#[test]
fn a_picker_offers_the_accepted_files_by_name() {
    let root = std::env::temp_dir().join(format!("effect-panel-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("rig-library/guitar/models")).unwrap();
    std::fs::write(root.join("rig-library/guitar/models/Deluxe Reverb.nam"), b"x").unwrap();
    std::fs::write(root.join("rig-library/guitar/models/AC30.NAM"), b"x").unwrap();
    std::fs::write(root.join("rig-library/guitar/models/notes.txt"), b"x").unwrap();
    let offered = crate::files::under(std::slice::from_ref(&root), &["nam".to_string()], |p| {
        p.strip_prefix(&root).unwrap().to_string_lossy().into_owned()
    });
    let names: Vec<&str> = offered.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, vec!["AC30", "Deluxe Reverb"]);
    assert_eq!(offered[1].path, "rig-library/guitar/models/Deluxe Reverb.nam");
}

#[test]
fn a_list_of_files_is_narrowed_by_name_before_folder() {
    use crate::files::{Offered, matching, place, stepped};
    let file = |path: &str| Offered {
        name: crate::view::file_name(path),
        path: path.into(),
    };
    let offered = [
        file("rig-library/guitar/british/Clean.nam"),
        file("rig-library/guitar/models/British 30.nam"),
        file("rig-library/bass/models/Round.nam"),
    ];
    let found = |typed: &str| matching(&offered, typed).into_iter().map(|file| file.name).collect::<Vec<_>>();
    assert_eq!(found(""), ["Clean", "British 30", "Round"]);
    assert_eq!(found(" BRIT"), ["British 30", "Clean"]);
    assert!(found("nothing").is_empty());
    assert_eq!(place(&offered[1].path), "guitar / models");
    assert_eq!(place("alone.wav"), "");
    assert_eq!(
        [stepped(0, -1, 3), stepped(1, 1, 3), stepped(2, 1, 3), stepped(0, 10, 0)],
        [0, 2, 2, 0]
    );
}

#[test]
fn the_pictures_follow_the_knobs() {
    let library = library();
    let pro = view::shown(&library, "delay", None).unwrap();
    let tape = delay::profiles::PROFILES.iter().position(|p| p.id == "tape").unwrap() as f64;
    let held: Held = [
        ("feedback".to_string(), 0.9),
        ("mix".to_string(), 0.25),
        ("profile".to_string(), tape),
    ]
    .into_iter()
    .collect();
    let mut panel = PanelSurface::new(Arc::clone(pro));
    panel.show(&held);
    shot(&mut panel, "delay-pro-feedback-high.png");
    let low: Held = [
        ("feedback".to_string(), 0.15),
        ("mix".to_string(), 0.25),
        ("profile".to_string(), tape),
    ]
    .into_iter()
    .collect();
    panel.show(&low);
    shot(&mut panel, "delay-pro-feedback-low.png");
    // The tape face: its echo picture's time is the engine's.
    let tape_face = library.find("fts.delay.tape").expect("the tape face");
    let values: BTreeMap<String, f64> = tape_face
        .face
        .values(&[("time_l".to_string(), 640.0)].into_iter().collect())
        .into_iter()
        .collect();
    assert_eq!(values.get("dly/time").copied(), Some(640.0));
    assert!(
        !tape_face.face.manifest().description.contains("Time;"),
        "the picture's time isn't listed as unconnected"
    );
}

mod delay_lane;

/// Enter types into the control last touched, or else the first that
/// writes the engine; the power switch takes no typed value.
#[test]
fn enter_types_into_the_control_last_touched() {
    let library = library();
    let pro = library.pro("comp").expect("the compressor's Pro");
    let face = &pro.face;
    let first = face
        .controls()
        .iter()
        .find(|c| c.role == effect_face::Role::Engine)
        .expect("a knob")
        .address
        .clone();
    assert_eq!(view::typed_into(face, None), Some(first.clone()));
    let other = face
        .controls()
        .iter()
        .filter(|c| c.role == effect_face::Role::Engine)
        .nth(1)
        .expect("a second knob")
        .address
        .clone();
    assert_eq!(view::typed_into(face, Some(&other)), Some(other));
    assert_eq!(
        view::typed_into(face, Some(effect_face::BYPASS)),
        Some(first.clone()),
        "the power switch isn't typed"
    );
    assert_eq!(view::typed_into(face, Some("no/such")), Some(first));
}

/// The plug-in keymap's keys on a panel: Enter opens the entry on the
/// control last touched, the arrows step it, Backspace resets it.
#[test]
fn the_plugin_keymaps_keys_act_on_the_control_last_touched() {
    use plugin_input::controls::{ControlKey, Fineness};
    let library = library();
    let pro = library.pro("comp").expect("the compressor's Pro");
    let knobs: Vec<&effect_face::Control> = pro
        .face
        .controls()
        .iter()
        .filter(|c| c.role == effect_face::Role::Engine && c.labels.is_empty())
        .collect();
    let knob = knobs.first().expect("a knob");
    let held = Held::new();

    // The factory keymap's Enter, in the focused control's context.
    let mut input = plugin_input::PluginInput::factory(plugin_input::Offered::new("effects"));
    let plugin_input::KeyDown::Run(call) = input.key_down(&plugin_input::controls::context(), "Enter", key_bindings::Modifiers::default())
    else {
        panic!("Enter is bound for a focused control");
    };
    assert_eq!(ControlKey::named(&call.name), Some(ControlKey::TypeValue));

    assert_eq!(
        view::keyed(pro, &held, Some(&knob.address), ControlKey::TypeValue),
        Some(view::Keyed::Type(knob.address.clone()))
    );
    let Some(view::Keyed::Changes(up)) = view::keyed(pro, &held, Some(&knob.address), ControlKey::StepUp(Fineness::Plain)) else {
        panic!("a step up changes the knob");
    };
    let Some(view::Keyed::Changes(down)) = view::keyed(pro, &held, Some(&knob.address), ControlKey::StepDown(Fineness::Plain)) else {
        panic!("a step down changes the knob");
    };
    let value = |changes: &[Change]| match changes {
        [Change::Parameter { value, .. }, ..] => *value,
        other => panic!("a parameter write, not {other:?}"),
    };
    let (low, high) = knob.bounds();
    let start = knob.default.clamp(low, high);
    assert!(
        value(&up) >= start && value(&down) <= start,
        "{} up, {} down, from {start}",
        value(&up),
        value(&down)
    );
    assert!(value(&up) > value(&down));
    let Some(view::Keyed::Changes(max)) = view::keyed(pro, &held, Some(&knob.address), ControlKey::ToMax) else {
        panic!("to the top")
    };
    assert!(
        (value(&max) - high).abs() < 1e-6 || (value(&max) - knob.range.1).abs() < 1e-6,
        "{} is the top of {:?}",
        value(&max),
        knob.range
    );
}

/// A capture-player block on an amp face: the amp simulator's package,
/// offered to the player under its own id; its Gain writes the player's
/// input.
#[test]
fn a_capture_player_shows_the_amp_simulators_face() {
    let library = library();
    let package = view::shown(&library, "nam", Some("fts.nam.ac30")).expect("the AC30, for the player");
    assert_eq!(package.face.id(), "fts.nam.ac30");
    let mut panel = PanelSurface::new(Arc::clone(package));
    panel.show(&Held::new());
    let changes = view::changes(package.face.edit("ac30/drive", 0.75).expect("the gain turns"));
    assert!(
        changes
            .iter()
            .any(|c| matches!(c, Change::Parameter { id, .. } if id == "input_db")),
        "{changes:?}"
    );
    shot(&mut panel, "nam-ac30.png");
}

#[test]
fn the_delays_picture_and_a_typed_note_follow_the_hosts_tempo() {
    let library = library();
    let pro = view::shown(&library, "delay", None).unwrap();
    let mut panel = PanelSurface::new(Arc::clone(pro));
    let at = |held: &Held, address: &str| pro.face.values(held).into_iter().find(|(a, _)| a == address).map(|(_, v)| v);
    // Synced on a dotted eighth: its length at the song's tempo.
    let song = |bpm: f64| -> Held {
        [
            ("time_sync", 1.0),
            ("div_l", 10.0),
            ("feedback", 0.6),
            ("mix", 0.4),
            (effect_face::TEMPO, bpm),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
    };
    assert_eq!(at(&song(90.0), "delay/ms_left"), Some(500.0));
    assert_eq!(at(&song(90.0), "delay/beats_left"), Some(0.75));
    assert_eq!(at(&song(150.0), "delay/ms_left"), Some(300.0));
    // A synced note is the same share of a beat at any tempo, so its
    // picture is too; a free time sits against the song's beat grid.
    let free = |bpm: f64| -> Held {
        [("time_l", 375.0), ("feedback", 0.6), ("mix", 0.4), (effect_face::TEMPO, bpm)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    };
    panel.show(&free(90.0));
    shot(&mut panel, "delay-pro-free-at-90.png");
    panel.show(&free(150.0));
    shot(&mut panel, "delay-pro-free-at-150.png");
    panel.show(&song(150.0));
    // A quarter note typed on the free time, at the song's 150: 400 ms.
    let typed = panel.typed("delay/time_l", "1/4").unwrap();
    assert_eq!(
        typed,
        vec![Change::Parameter {
            id: "time_l".into(),
            value: 400.0
        }]
    );
    // No tempo from the host: 120.
    panel.show(&Held::new());
    assert_eq!(
        panel.typed("delay/time_l", "1/4").unwrap(),
        vec![Change::Parameter {
            id: "time_l".into(),
            value: 500.0
        }]
    );
}

#[test]
fn a_cpu_drawn_picture_shows_the_machines_family() {
    let library = library();
    // Two machines of one family draw alike; one of another family doesn't.
    let draw = |effect: &str, profile: &str, profiles: &[&str]| {
        let pro = view::shown(&library, effect, None).unwrap();
        let mut panel = PanelSurface::new(Arc::clone(pro));
        let at = profiles.iter().position(|p| *p == profile).unwrap() as f64;
        panel.show(
            &[("profile".to_string(), at), ("feedback".to_string(), 0.6), ("mix".to_string(), 0.4)]
                .into_iter()
                .collect(),
        );
        shot(&mut panel, &format!("{effect}-family-{profile}.png"));
        panel.png(1.0, 0.0).unwrap()
    };
    let delays: Vec<&str> = delay::profiles::PROFILES.iter().map(|p| p.id).collect();
    let (digital, tape) = (draw("delay", "digital", &delays), draw("delay", "tape", &delays));
    assert_ne!(digital, tape, "tape draws its own mark on the CPU");
    let spaces: Vec<&str> = reverb::profiles::PROFILES.iter().map(|p| p.id).collect();
    let plates: Vec<&str> = reverb::profiles::CATEGORIES
        .iter()
        .find(|c| c.id == "plate")
        .unwrap()
        .profiles
        .to_vec();
    let springs: Vec<&str> = reverb::profiles::CATEGORIES
        .iter()
        .find(|c| c.id == "spring")
        .unwrap()
        .profiles
        .to_vec();
    assert_ne!(draw("reverb", plates[0], &spaces), draw("reverb", springs[0], &spaces));
}

/// Every factory package draws, and draws the same twice; `PANEL_SHOTS`
/// keeps the pictures, to hold a new Frame revision against the last.
#[test]
fn every_factory_package_draws() {
    let library = library();
    for package in library.packages() {
        let mut panel = PanelSurface::new(Arc::clone(package));
        panel.show(&Held::new());
        assert!(!panel.png(1.0, 0.0).expect("a picture").is_empty(), "{}", package.face.id());
        shot(&mut panel, &format!("package-{}.png", package.face.id()));
    }
}

#[test]
fn bass_enhancer_pro_edits_and_restores_the_return() {
    use plugin_input::controls::{ControlKey, Fineness};
    let library = library();
    let package = library.pro("bass-enhancer").expect("the bass panel");
    let mut pro = PanelSurface::new(Arc::clone(package));
    let mut held = Held::new();
    pro.show(&held);
    let address = "bass/boost";
    let xy = pro.centre_of(address).unwrap();
    assert!(matches!(&pro.drag(xy,(xy.0,xy.1-24.),0.)[..],[Change::Parameter{id,..},..] if id=="boost"));
    assert!(matches!(
        view::keyed(package, &held, Some(address), ControlKey::StepUp(Fineness::Plain)),
        Some(view::Keyed::Changes(_))
    ));
    let typed = pro.typed(address, "67 %").unwrap();
    assert!(matches!(&typed[..],[Change::Parameter{id,value}] if id=="boost"&&(*value-0.67).abs()<1e-6));
    held.extend([
        ("boost".into(), 0.67),
        ("focus".into(), 60.293396),
        ("harmonics".into(), 0.9),
        ("range".into(), 1.),
        ("slope".into(), 0.),
    ]);
    let mut pro = PanelSurface::new(Arc::clone(package));
    pro.show(&held);
    assert!(matches!(&pro.reset(address).unwrap()[..],[Change::Parameter{id,value}] if id=="boost"&&*value==0.5));
    pro.show(&held);
    for (name, hz) in [("spectrum_input", 60.), ("spectrum_wet", 120.)] {
        let levels: Vec<_> = (0..128)
            .map(|i| {
                let f = 20. * 1000f64.powf(f64::from(i) / 127.);
                -16. - 32. * (f / hz).log2().abs() - 6. * (f * 0.08).cos()
            })
            .collect();
        pro.feed(name, &levels, 0.);
    }
    shot(&mut pro, "bass-enhancer.png");
}
