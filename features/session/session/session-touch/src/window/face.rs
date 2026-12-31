//! An effect in its own look on a phone: its picture played with a finger,
//! its knobs turned, its lists opened.

use std::path::{Path, PathBuf};

use effect_panel::window::use_faces_provider;
use face_library::{Library, Origin};
use headless_window::find_matching;

use super::*;

/// The smallest phone there is.
const NARROW: (u32, u32) = (360, 780);

/// Where the faces that come with the apps are.
fn factory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ui/plugin-ui/face-library/factory")
}

/// Our effects that have a face for a phone: what adds one, and its name.
fn on_a_phone() -> impl Iterator<Item = (&'static str, &'static str)> {
    use mixer_view_model::inserts::{NOTE_EFFECTS, OFFERED};
    OFFERED.into_iter().chain(NOTE_EFFECTS).filter(|(processor, _)| {
        let effect = processor.strip_prefix("fts:").unwrap_or(processor);
        factory().join(effect).join("pro/phone.frame").exists()
    })
}

#[component]
fn Dressed(size: (u32, u32), effects: &'static [&'static str]) -> Element {
    use_faces_provider(|| {
        let folders = effects.iter().filter_map(|processor| processor.strip_prefix("fts:"));
        let folders = folders.map(|effect| (factory().join(effect), Origin::Factory));
        let library = Library::open(folders.collect(), effect_schemas::all());
        assert!(library.refused().is_empty(), "{:#?}", library.refused());
        library
    });
    rsx! { Held { page: Page::Tracks, size, effects } }
}

/// The first effect of the band's bass, all of a phone.
struct Opened {
    window: Headless,
    at: f64,
}

impl Opened {
    /// The compressor.
    fn new(size: (u32, u32)) -> Opened {
        Opened::of(EFFECTS, "Compressor", size)
    }

    fn of(effects: &'static [&'static str], name: &str, size: (u32, u32)) -> Opened {
        let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects });
        let mut window = Headless::new(dom, size, 0.0);
        window.settle(0.0);
        window.settle(50.0);
        window.by_finger(true);
        let mut opened = Opened { window, at: 0.0 };
        opened.tap("[data-touch-strip=Bass] [data-touch=effects]");
        opened.tap("[data-touch-side=Effects]");
        if size.0 > size.1 {
            opened.window.wheel((640.0, 250.0), 6.0, 200.0);
        }
        opened.tap(&is("touch-effect", name));
        NOW.with_borrow_mut(|now| now.1.clear());
        opened
    }

    fn later(&mut self) -> f64 {
        self.at += 500.0;
        self.at
    }

    fn tap(&mut self, selector: &str) {
        let at = self.later();
        tap(&mut self.window, selector, at);
    }

    /// Down in the middle of `selector` and `by` further, and still held.
    fn hold(&mut self, selector: &str, by: (f32, f32)) -> (f32, f32) {
        let at = self.later();
        let (x, y) = self.window.middle(selector).unwrap_or_else(|| panic!("{selector} is there"));
        self.window.down((x, y), at);
        for n in 1..=8_u8 {
            let part = f32::from(n) / 8.0;
            self.window.move_to((x + by.0 * part, y + by.1 * part), true, at + f64::from(n));
        }
        self.window.settle(at + 20.0);
        self.window.settle(at + 40.0);
        (x + by.0, y + by.1)
    }

    fn let_go(&mut self, at: (f32, f32)) {
        let t = self.later();
        self.window.up(at, t);
        self.window.settle(t + 20.0);
        self.window.settle(t + 40.0);
    }

    /// Where `selector` is on the page, in sight or not.
    fn laid_out(&self, selector: &str) -> Option<(f32, f32, f32, f32)> {
        let tree = self.window.tree();
        find_matching(&tree, selector, None).map(|at| tree.elements[at].rect)
    }

    /// To the page called `name`, the tabs slid along to it as a thumb does;
    /// whether there is one.
    fn turn_to(&mut self, name: &str) -> bool {
        let tab = is("phone-page", name);
        for _ in 0..12 {
            let Some((x, y, w, h)) = self.laid_out(&tab) else { return false };
            // The scroller's own rect includes its scroll offset. The picture
            // and the tab viewport span the same width in portrait.
            let (deck, _, wide, _) = self.window.find("[data-phone-picture]").expect("the full width");
            if x >= deck && x + w <= deck + wide {
                self.tap(&tab);
                return true;
            }
            let by = if x < deck { 1.0 } else { -1.0 };
            let at = self.later();
            let from = (deck + wide / 2.0, y + h / 2.0);
            self.window.down(from, at);
            for n in 1..=8_u8 {
                let to = (from.0 + by * 15.0 * f32::from(n), from.1);
                self.window.move_to(to, true, at + 16.0 * f64::from(n));
                self.window.settle(at + 16.0 * f64::from(n));
            }
            self.window.up((from.0 + by * 120.0, from.1), at + 400.0);
            for n in 0..20 {
                self.window.settle(at + 400.0 + 4.0 * f64::from(n));
            }
        }
        panic!("the tab {name} can't be slid to: {:?}", self.laid_out(&tab));
    }

    fn is_there(&self, selector: &str) -> bool {
        self.window.find(selector).is_some()
    }
}

/// What has `value` as its `data-<attribute>`: a selector's own space is a
/// step into what it found.
fn is(attribute: &str, value: &str) -> String {
    format!("[data-{attribute}={}]", value.replace(' ', "\u{a0}"))
}

/// The compressor's own value of `key`, now.
fn value(key: &str) -> Option<f64> {
    NOW.with_borrow(|now| {
        let bass = now.0.tracks.all().iter().find(|track| track.name == "Bass")?.id;
        let chain = now.0.effects.chain(effect_chains::Owner::Track(bass))?;
        chain.lanes[0].blocks[0].params.get(key).copied()
    })
}

/// What every effect on a phone is held to. `SESSION_TOUCH_SHOTS=<folder>`
/// keeps a picture of each page, and `FACE=<effect>` does only that one.
#[test]
fn every_page_of_every_face_is_there_for_a_thumb() {
    let only = std::env::var("FACE").ok();
    for (processor, name) in on_a_phone() {
        let effect = processor.trim_start_matches("fts:");
        if only.as_ref().is_some_and(|only| only != effect) {
            continue;
        }
        let face = face_library::read_package(&factory().join(effect).join("pro"), Origin::Factory, &effect_schemas::all());
        let phone = face
            .into_iter()
            .find_map(Result::ok)
            .expect("its package")
            .face
            .manifest()
            .phone
            .clone()
            .expect("a phone's");
        for size in [PHONE, NARROW] {
            let mut opened = Opened::of(Box::leak(Box::new([processor])), name, size);
            let mut drawn = 0;
            for page in &phone.pages {
                if !opened.turn_to(&page.name) {
                    assert!(!page.when.is_empty(), "{effect}: there is no page {}", page.name);
                    continue;
                }
                let file = page.name.to_lowercase().replace(' ', "-");
                keep(&mut opened.window, &format!("face-{effect}-{file}-{}.png", size.0));
                for cell in &page.cells {
                    let at = effect_face::phone::of_two(&cell.at, [1, 1]);
                    let there = ["knob", "key"]
                        .iter()
                        .find_map(|kind| opened.laid_out(&is(&format!("phone-{kind}"), &at)));
                    let Some((x, _, w, h)) = there else {
                        let hides = !cell.when.is_empty() || !page.when.is_empty();
                        assert!(hides, "{effect}, {}: there is no {at}", page.name);
                        continue;
                    };
                    let inside = x >= 0.0 && x + w <= size.0 as f32 + 0.5;
                    assert!(inside && w >= 44.0 && h >= 44.0, "{effect}, {}: {at} {x} {w} {h}", page.name);
                    drawn += 1;
                }
            }
            // The smallest MIDI effects have one control, or three.
            let has = phone.pages.iter().map(|page| page.cells.len()).sum::<usize>();
            assert!(drawn >= has.clamp(1, 4), "{effect}: {drawn} controls of {has}");
        }
    }
}

#[test]
fn a_compressor_fills_the_phone_with_its_picture_and_eight_knobs() {
    for size in [PHONE, NARROW, (390, 844)] {
        let mut comp = Opened::new(size);
        let wide = f64::from(size.0);
        let (x, y, w, h) = comp.window.find("[data-phone-picture]").expect("its picture");
        assert!(f64::from(x) < 1.0 && (f64::from(w) - wide).abs() < 1.0, "{x} {w}");
        let share = f64::from(h) / f64::from(w);
        assert!((0.439..=0.63).contains(&share), "{share}");
        keep(&mut comp.window, &format!("face-comp-{}.png", size.0));
        assert!(comp.is_there("[data-touch=play]"), "the transport stays");
        let foot = comp.window.find("[data-progress-song]").expect("the section bar stays").1;
        let picture_end = y + h;
        for id in ["threshold", "ratio", "attack", "release", "knee", "makeup", "mix"] {
            let (x, top, w, h) = comp
                .window
                .find(&is("phone-knob", &format!("comp/{id}")))
                .unwrap_or_else(|| panic!("{id}"));
            assert!(x >= 0.0 && f64::from(x + w) <= wide + 0.5 && w >= 80.0, "{id}: {x} {w}");
            assert!(
                top >= picture_end && top + h <= foot + 0.5,
                "{id}: without scrolling, {top} {h} over {foot}"
            );
        }
        assert!(comp.is_there("[data-phone-key=comp/style]"));
    }
}

#[test]
fn a_knob_turns_under_a_thumb_says_so_and_goes_back() {
    let mut comp = Opened::new(PHONE);
    let knob = "[data-phone-knob=comp/threshold]";
    let end = comp.hold(knob, (0.0, -60.0));
    assert!(comp.is_there("[data-phone-says]"), "its value, where the thumb isn't");
    keep(&mut comp.window, "face-comp-turning-402.png");
    comp.let_go(end);
    let up = value("threshold").expect("it was turned");
    assert!(up > -18.0, "up is louder: {up}");
    assert!(!comp.is_there("[data-phone-says]"));
    let asked = asked_of_effects();
    assert!(
        !asked.is_empty() && asked.iter().all(|asked| asked.contains("threshold")),
        "{asked:?}"
    );
    // Twice: back.
    let at = comp.window.middle(knob).expect("there");
    for _ in 0..2 {
        comp.window.down(at, comp.at + 1.0);
        comp.window.up(at, comp.at + 2.0);
    }
    comp.window.settle(comp.at + 20.0);
    let default = comp::parameters()
        .into_iter()
        .find(|parameter| signal::parameter_key(&parameter.id) == "threshold")
        .expect("a threshold")
        .default;
    assert_eq!(value("threshold"), Some(default));
}

#[test]
fn the_threshold_is_dragged_in_the_picture() {
    let mut comp = Opened::new(PHONE);
    comp.tap("[data-phone-knob=comp/ratio]");
    let before = value("threshold");
    // Its line, wherever on it.
    let (x, y, w, h) = comp.window.find("[data-phone-picture]").expect("its picture");
    let held = f64::from(comp::parameters()[0].default as f32).abs();
    let line = y + 16.0 + (h - 16.0) * (held as f32 / 60.0);
    let at = comp.later();
    comp.window.down((x + w * 0.4, line + 14.0), at);
    for n in 1..=8_u8 {
        comp.window
            .move_to((x + w * 0.4, line + 14.0 + 5.0 * f32::from(n)), true, at + f64::from(n));
    }
    comp.window.settle(at + 20.0);
    comp.window.settle(at + 40.0);
    keep(&mut comp.window, "face-comp-threshold-402.png");
    assert!(comp.is_there("[data-phone-says]"), "what is held, and where it is");
    comp.let_go((x + w * 0.4, line + 54.0));
    assert_ne!(value("threshold"), before);
    assert!(
        value("threshold").is_some_and(|now| now < -(held + 5.0)),
        "{:?}",
        value("threshold")
    );
}

#[test]
fn a_choice_is_a_sheet_from_below_and_bands_have_their_own_page() {
    let mut comp = Opened::new(PHONE);
    comp.tap("[data-phone-key=comp/style]");
    let (_, y, w, h) = comp.window.find("[data-phone-sheet]").expect("the styles");
    assert!(y > 200.0 && w > 400.0 && h > 200.0, "{y} {w} {h}");
    keep(&mut comp.window, "face-comp-styles-402.png");
    // Only the part above the sheet is exposed.
    let (left, top, width, _) = comp.window.find("[data-phone-away]").expect("the scrim");
    let point = (left + width / 2.0, (top + y) / 2.0);
    let at = comp.later();
    comp.window.down(point, at);
    comp.window.up(point, at + 10.0);
    comp.window.settle(at + 60.0);
    assert!(!comp.is_there("[data-phone-sheet]"));
    for page in ["Shape", "Time", "Side chain", "Key EQ", "Levels", "Engine"] {
        assert!(comp.turn_to(page), "{page}");
        keep(
            &mut comp.window,
            &format!("face-comp-{}-402.png", page.to_lowercase().replace(' ', "-")),
        );
    }
    assert!(comp.turn_to("Shape"));
    comp.tap("[data-phone-key=comp/bands]");
    comp.tap("[data-phone-choice=4]");
    assert_eq!(value("bands"), Some(3.0));
    assert!(comp.is_there("[data-phone-band=4]") && !comp.is_there("[data-phone-band=5]"));
    comp.tap("[data-phone-band=2]");
    keep(&mut comp.window, "face-comp-bands-402.png");
    let end = comp.hold("[data-phone-knob=comp/mb_threshold_2]", (30.0, 0.0));
    comp.let_go(end);
    assert!(value("mb_threshold_2").is_some());
    // A press on another band in the picture is that band.
    let (x, y, w, h) = comp.window.find("[data-phone-picture]").expect("its picture");
    let at = comp.later();
    comp.window.down((x + w * 0.825, y + h * 0.37), at);
    comp.window.up((x + w * 0.825, y + h * 0.37), at + 5.0);
    comp.window.settle(at + 20.0);
    comp.window.settle(at + 40.0);
    assert!(comp.is_there("[data-phone-knob=comp/mb_threshold_4]"));
}

#[test]
fn held_still_a_knobs_value_is_typed_at_the_top() {
    let mut comp = Opened::new(PHONE);
    let at = comp.window.middle("[data-phone-knob=comp/ratio]").expect("a ratio");
    comp.window.down(at, 1_000.0);
    // As long as a thumb rests on it: this page's clock is the computer's.
    let began = std::time::Instant::now();
    while !comp.is_there("[data-phone-typing]") && began.elapsed().as_secs() < 20 {
        comp.window.settle(1_000.0 + began.elapsed().as_secs_f64() * 1000.0);
    }
    let (_, y, _, h) = comp.window.find("[data-phone-typing]").expect("its value is typed");
    assert!(y + h < 260.0, "over the keyboard: {y} {h}");
    keep(&mut comp.window, "face-comp-typing-402.png");
}

#[test]
fn a_phone_on_its_side_has_the_picture_beside_the_knobs() {
    let mut comp = Opened::new(SIDEWAYS);
    keep(&mut comp.window, "face-comp-sideways.png");
    let (left, _, wide, _) = comp.window.find("[data-phone-picture]").expect("its picture");
    let (x, ..) = comp.window.find("[data-phone-knob=comp/threshold]").expect("its threshold");
    assert!(left + wide <= x + 1.0, "{left} {wide} {x}");
}

/// The FX slot and its enlarged view share the same gestures as the full face.
#[component]
fn Slot(height: u32) -> Element {
    use_faces_provider(|| Library::open(vec![(factory().join("comp"), Origin::Factory)], effect_schemas::all()));
    let mut pressed = use_signal(|| 0);
    let mut edits = use_signal(|| 0);
    let mut took = use_signal(String::new);
    let mut holds = use_signal(String::new);
    rsx! {
        div { style: "position:absolute; inset:0; width:402px; height:{height}px;", "data-presses": "{pressed}", "data-edits": "{edits}", "data-took": "{took}", "data-holds": "{holds}",
            effect_panel::phone::PhonePicture {
                effect: "comp".to_owned(), held: effect_face::Held::default(),
                live: move |()| playing_feeds(),
                on_press: move |()| pressed += 1,
                on_change: move |changes: Vec<effect_panel::Change>| edits += changes.len(),
                on_take: move |keys: Vec<String>| took.set(keys.join(",")),
                on_hold: move |on: bool| holds.write().push(if on { '1' } else { '0' }),
            }
        }
    }
}

#[test]
fn the_fx_picture_taps_to_zoom_and_drags_in_one_step() {
    for (name, height) in [("slot", 226), ("zoom", 253)] {
        let dom = VirtualDom::new_with_props(Slot, SlotProps { height });
        let mut window = Headless::new(dom, (402, height), 0.0);
        window.settle(0.0);
        window.settle(50.0);
        window.by_finger(true);
        let mut slot = Opened { window, at: 0.0 };
        let picture = "[data-phone-picture]";
        let (_, _, w, h) = slot.window.find(picture).expect("the FX picture");
        assert_eq!((w, h), (402.0, height as f32));
        keep(&mut slot.window, &format!("face-comp-{name}-402.png"));
        slot.tap(picture);
        assert!(slot.is_there("[data-presses=1]") && slot.is_there("[data-edits=0]"));
        let end = slot.hold(picture, (0.0, 45.0));
        assert!(slot.is_there("[data-phone-says]") && slot.is_there("[data-took=threshold]"));
        slot.let_go(end);
        assert!(!slot.is_there("[data-edits=0]") && slot.is_there("[data-presses=1]"));
        assert!(slot.is_there("[data-holds=1010]"), "one hold and release per gesture");
    }
}

pub(super) const CHAIN: &[&str] = &[
    "fts:comp",
    "fts:eq",
    "fts:gate",
    "fts:saturation",
    "fts:reverb",
    "fts:delay",
    "fts:limiter",
    "fts:transient",
    "fts:gate",
    "fts:delay",
    "fts:reverb",
    "fts:limiter",
    "fts:gate",
    "fts:limiter",
    "fts:comp",
    "fts:eq",
];

#[test]
fn stack_shows_live_effects_at_phone_widths() {
    for size in [(360, 780), (390, 844), (402, 874)] {
        let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects: CHAIN });
        let mut w = Headless::new(dom, size, 0.);
        w.settle(0.);
        w.settle(50.);
        w.by_finger(true);
        tap(&mut w, "[data-touch-strip=Bass] [data-touch=effects]", 100.);
        w.settle(200.);
        keep(&mut w, &format!("fx-{}.png", size.0));
        assert!(w.tree().elements.iter().any(|e| e.attr("data-rack-reading") == Some("1/8")));
        assert!(w.tree().elements.iter().any(|e| e.attr("data-rack-live") == Some("false")));
        assert!(w.find("[data-phone-picture-of]").is_some());
        measure_scroll(&mut w, size, "FX");
    }
}

fn measure_scroll(w: &mut Headless, size: (u32, u32), page: &str) {
    let point = (size.0 as f32 * 0.75, size.1 as f32 * 0.6);
    let mut costs: Vec<_> = (0..60)
        .map(|n| {
            w.wheel_frame(point, if n % 20 < 10 { 0.5 } else { -0.5 }, 250. + f64::from(n) * 16.67)
                .cpu()
        })
        .collect();
    costs.sort();
    eprintln!("{page} {} CPU median {:?}, p95 {:?}", size.0, costs[30], costs[56]);
}

#[test]
fn bank_shares_the_short_strips_and_switches_back() {
    for size in [(360, 780), (390, 844), (402, 874), (792, 844)] {
        let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects: CHAIN });
        let mut w = Headless::new(dom, size, 0.);
        w.settle(0.);
        w.settle(50.);
        w.by_finger(true);
        tap(&mut w, "[data-touch-tab=Mix]", 100.);
        w.settle(140.);
        keep(&mut w, &format!("faders-{}.png", size.0));
        tap(&mut w, "[data-bank-mode=Effects]", 160.);
        w.settle(200.);
        keep(&mut w, &format!("mix-{}.png", size.0));
        assert!(w.find("[data-rack-live=true]").is_some());
        assert!(w.tree().elements.iter().any(|e| e.attr("data-rack-live") == Some("false")));
        if size.0 == 402 {
            tap(&mut w, "[data-rack-power=Tone]", 210.);
            assert!(w.find("[data-bank-changed]").is_some());
            tap(&mut w, "[data-rack-power=Tone]", 225.);
            tap(&mut w, "[data-rack-fold=Tone]", 235.);
            assert!(w.find("[data-rack-fold=Tone]").unwrap().3 >= 40.);
            tap(&mut w, "[data-rack-fold=Tone]", 245.);
        }
        measure_scroll(&mut w, size, "Mix");
        tap(&mut w, "[data-bank-mode=Faders]", 1400.);
        assert!(w.find("[data-rack-bank]").is_none());
    }
}

#[test]
fn row_faces_keep_a_single_readout_in_the_strip() {
    let size = (402, 874);
    let effects = &["fts:gate", "fts:eq", "fts:saturation", "fts:reverb", "fts:comp", "fts:limiter"];
    let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects });
    let mut w = Headless::new(dom, size, 0.);
    w.settle(0.);
    w.settle(50.);
    w.by_finger(true);
    tap(&mut w, "[data-touch-strip=Bass] [data-touch=effects]", 100.);
    w.settle(200.);
    keep(&mut w, "rows-402.png");
    assert!(w.find("[data-decay-row]").is_some());
    let tree = w.tree();
    let titles = tree.elements.iter().filter(|e| e.attr("data-touch-effect").is_some()).count();
    assert_eq!(titles, 6);
    assert_eq!(
        tree.elements.iter().filter(|e| e.attr("data-rack-reading").is_some()).count(),
        titles
    );
}

#[test]
fn inspector_follows_the_selected_strip_and_pins_another() {
    for size in [(360, 780), (390, 844), (402, 874)] {
        let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects: CHAIN });
        let mut w = Headless::new(dom, size, 0.);
        w.settle(0.);
        w.settle(50.);
        w.by_finger(true);
        tap(&mut w, "[data-touch-strip=Bass] [data-touch=effects]", 100.);
        tap(&mut w, "[data-touch-tab=Inspector]", 140.);
        w.settle(160.);
        assert!(w.find("[data-inspector=Bass]").is_some());
        keep(&mut w, &format!("single-{}.png", size.0));
        tap(&mut w, "[data-inspector-mode]", 180.);
        w.settle(200.);
        keep(&mut w, &format!("pair-{}.png", size.0));
        assert_eq!(w.tree().elements.iter().filter(|e| e.attr("data-inspector").is_some()).count(), 2);

        tap(&mut w, "[data-inspector-pin]", 220.);
        tap(&mut w, "[data-touch-to=Kick]", 235.);
        w.settle(245.);
        keep(&mut w, &format!("pinned-{}.png", size.0));
        measure_scroll(&mut w, size, "Inspector");
        assert!(w.find("[data-inspector=Kick]").is_some());
        tap(&mut w, "[data-inspector-mode]", 1600.);
        assert!(w.find("[data-inspector=Kick]").is_none());
    }
}

/// Move the scroll container as the compositor can, before its scroll
/// notification reaches the page. Inspect what is already there to paint.
#[test]
fn advancing_edges_have_strips_and_effects_before_scroll_delivery() {
    for size in [NARROW, PHONE] {
        for page in ["Mix", "FX", "Inspector", "Columns"] {
            let dom = VirtualDom::new_with_props(Dressed, DressedProps { size, effects: CHAIN });
            let mut w = Headless::new(dom, size, 0.);
            w.settle(0.);
            w.settle(50.);
            if matches!(page, "Mix" | "Columns") {
                tap(&mut w, "[data-touch-tab=Mix]", 100.);
                if page == "Columns" {
                    tap(&mut w, "[data-bank-mode=Effects]", 160.);
                }
            } else {
                tap(&mut w, "[data-touch-strip=Bass] [data-touch=effects]", 100.);
                if page == "Inspector" {
                    tap(&mut w, "[data-touch-tab=Inspector]", 140.);
                }
            }
            w.settle(200.);
            let _ = w.pixels();
            let (selector, dx, dy) = match page {
                "Mix" => ("[data-bank-camera]", -112., 0.),
                "Columns" => ("[data-rack-bank]", -112., 0.),
                _ => (".rack-scroll", 0., -112.),
            };
            let doc = w.document();
            let id = doc.borrow().query_selector(selector).unwrap().unwrap();
            assert!(
                doc.borrow_mut().scroll_node_by_has_changed(id, dx, dy, |_| {}),
                "{page} at {size:?}"
            );
            let tree = w.tree();
            if page == "Mix" {
                let canvas = tree.elements.iter().find(|e| e.attr("data-bank-camera").is_some()).unwrap();
                let end = w.find("[data-touch-master]").unwrap().0;
                assert!(canvas.rect.0 <= 0. && canvas.rect.0 + canvas.rect.2 >= end, "{size:?}");
            } else if page == "Columns" {
                assert!(
                    tree.elements.iter().any(|e| e.attr("data-touch-effect").is_some()
                        && e.rect.0 >= size.0 as f32 - 176.
                        && e.rect.0 < size.0 as f32 - 88.),
                    "{size:?}"
                );
            } else {
                let mut exposed = 0;
                for (i, row) in tree.elements.iter().enumerate() {
                    if row.attr("data-rack-live").is_some() && row.shown.3 > 1. {
                        exposed += 1;
                        assert!(
                            tree.elements[i + 1..]
                                .iter()
                                .take_while(|el| el.depth > row.depth)
                                .any(|el| el.attr("data-touch-effect").is_some()),
                            "{page} at {size:?}, {:?}",
                            row.rect
                        );
                    }
                }
                assert!(exposed > 0);
            }
        }
    }
}
