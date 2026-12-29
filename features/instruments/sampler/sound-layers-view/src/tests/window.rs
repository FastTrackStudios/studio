//! The whole screen, clicked and dragged. `KIT_PICTURES=<folder>` writes a
//! picture of each state it goes through.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use dioxus::prelude::*;
use face::{FaceProps, PanelSession};
use face_form::FormFactor;
use headless_window::{At, Headless, write_png};
use sound_layers::{Articulation, Instrument, LayerId, PartId, Sound};

use super::{KICK, LAYERS, kit, sounds};
use crate::{
    FACES, Host, KitHost, Later, SIZE,
    edit::{self, CHOSEN},
};

/// What the screen asked of the app, and the song's side of it.
#[derive(Clone, Default)]
struct App {
    start: Option<String>,
    /// The states it was given to keep, oldest first.
    kept: Rc<RefCell<Vec<String>>>,
    struck: Rc<RefCell<Vec<(u8, u8)>>>,
    heard: Rc<RefCell<Vec<String>>>,
    /// How often the window got its keys back.
    given_back: Rc<Cell<usize>>,
    state: Rc<RefCell<Option<Signal<Option<String>>>>>,
}

impl Host for App {
    fn sounds(&self) -> Later<Vec<Sound>> {
        Box::pin(async { sounds() })
    }

    fn articulations(&self, pack: String) -> Later<Result<Vec<Articulation>, String>> {
        let one = |name: &str, key: u8| Articulation {
            name: name.into(),
            low_key: key,
            high_key: key,
        };
        Box::pin(async move {
            if pack.contains("Left") {
                return Err("This sound can't be read.".into());
            }
            Ok(vec![one("Center", 60), one("Edge", 61)])
        })
    }

    fn strike(&self, block: &str, key: u8, velocity: u8) {
        assert_eq!(block, "12");
        self.struck.borrow_mut().push((key, velocity));
    }

    fn hear(&self, block: &str, state: String) {
        assert_eq!(block, "12");
        self.heard.borrow_mut().push(state);
    }

    fn give_keys_back(&self) {
        self.given_back.set(self.given_back.get() + 1);
    }
}

fn root() -> Element {
    let app: App = use_context();
    use_context_provider(|| KitHost(Rc::new(app.clone())));
    let mut state = use_signal(|| app.start.clone());
    *app.state.borrow_mut() = Some(state);
    let session = PanelSession {
        slot: "12".into(),
        state: state(),
        apply: EventHandler::new(move |(_, next): face::PanelChange| {
            let next = next.expect("the kit's whole state");
            app.kept.borrow_mut().push(next.clone());
            state.set(Some(next));
        }),
    };
    let face = FaceProps {
        session: Some(session),
        parameters: Vec::new(),
        values: Vec::new(),
        form: FormFactor::Panel,
        name: String::new(),
        processor: FACES.processor.into(),
        bypassed: false,
        on_change: EventHandler::new(|_| {}),
        on_bypass: None,
    };
    let render = FACES.face(FormFactor::Panel).expect("a panel");
    rsx! {
        div { style: "width:{SIZE.0}px; height:{SIZE.1}px;", {render(face)} }
    }
}

struct Screen {
    window: Headless,
    app: App,
    now: f64,
}

impl Screen {
    fn of(start: Option<&Instrument>) -> Screen {
        let app = App {
            start: start.map(edit::write),
            ..App::default()
        };
        let vdom = VirtualDom::new(root).with_root_context(app.clone());
        let mut window = Headless::new(vdom, (SIZE.0 as u32, SIZE.1 as u32), 0.0);
        window.settle(0.0);
        Screen { window, app, now: 0.0 }
    }

    /// A second later: no two clicks make a double one.
    fn later(&mut self) -> f64 {
        self.now += 1000.0;
        self.now
    }

    fn at(&self, selector: &str) -> At {
        self.window
            .middle(selector)
            .unwrap_or_else(|| panic!("no {selector} in\n{}", self.window.tree().snapshot()))
    }

    fn click(&mut self, selector: &str) {
        let (at, now) = (self.at(selector), self.later());
        self.window.down(at, now);
        self.window.up(at, now + 50.0);
        self.window.settle(now + 60.0);
    }

    /// From the middle of `selector` by `(x, y)`, in five moves.
    fn drag(&mut self, selector: &str, (x, y): At) {
        let (at, now) = (self.at(selector), self.later());
        self.window.down(at, now);
        for step in 1..=5_u8 {
            let part = f32::from(step) / 5.0;
            self.window
                .move_to((at.0 + x * part, at.1 + y * part), true, now + 20.0 * f64::from(step));
        }
        self.window.up((at.0 + x, at.1 + y), now + 200.0);
        self.window.settle(now + 210.0);
    }

    fn there(&self, selector: &str) -> bool {
        self.window.find(selector).is_some()
    }

    fn kept(&self) -> usize {
        self.app.kept.borrow().len()
    }

    /// The kit as the song has it.
    fn kit(&mut self) -> Instrument {
        let state = self.app.state.borrow().expect("the screen is up");
        let text = self.window.in_runtime(|| state.peek().clone());
        edit::read(text.as_deref()).expect("a kit")
    }

    /// The song has this kit now: Undo, or somebody else.
    fn becomes(&mut self, kit: &Instrument) {
        let mut state = self.app.state.borrow().expect("the screen is up");
        let text = edit::write(kit);
        self.window.in_runtime(|| state.set(Some(text)));
        let now = self.later();
        self.window.settle(now);
    }

    fn picture(&mut self, name: &str) {
        assert_eq!(self.window.missing_glyphs(), [], "{name}");
        if let Some(folder) = std::env::var_os("KIT_PICTURES").map(PathBuf::from) {
            let picture = self.window.pixels();
            write_png(&folder.join(format!("{name}.png")), &picture).expect("a picture written");
        }
    }
}

#[test]
fn an_empty_block_becomes_a_whole_kit_in_one_step() {
    let mut screen = Screen::of(None);
    screen.picture("empty");
    screen.click("[data-kit-button=whole-kit]");
    assert_eq!(screen.kept(), 1);
    assert_eq!(screen.kit().parts.len(), 14);
    assert!(screen.there("[data-drum=Kick]") && screen.there("[data-drum=Snare]"));
    screen.picture("no-sounds");
}

#[test]
fn a_press_on_a_drum_strikes_it_and_chooses_it() {
    let mut screen = Screen::of(Some(&kit()));
    let (left, top, width, height) = screen.window.find("[data-drum=Kick]").expect("a kick");
    let now = screen.later();
    let low = (left + width / 2.0, top + height * 0.8);
    screen.window.down(low, now);
    screen.window.settle(now);
    let [(key, velocity)] = screen.app.struck.borrow()[..] else {
        panic!("struck once")
    };
    assert_eq!(key, 36);
    assert!((100..=115).contains(&velocity), "{velocity}");
    assert!(screen.there("[data-drum=Kick][data-chosen=true]") && screen.there("[data-kit-panel=Kick]"));
    screen.picture("struck");
    screen.window.up(low, now + 80.0);
    screen.window.settle(now + 90.0);
    screen.picture("kick");
    // Higher up it's softer. Nothing of this is an edit.
    let now = screen.later();
    screen.window.down((low.0, top + height * 0.2), now);
    let softer = screen.app.struck.borrow()[1].1;
    assert!((40..60).contains(&softer), "{softer}");
    assert_eq!(screen.kept(), 0);
}

#[test]
fn a_sound_from_the_list_goes_on_a_new_layer_and_the_next_one_replaces_it() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.app.struck.borrow_mut().clear();
    screen.click("[data-kit-button=add-sound]");
    // The kick's own kind only.
    assert!(screen.there("[data-kit-sounds=3]"));
    screen.picture("sounds");
    let pack = |name: &str| format!("Kits/Oak/Kick/{name}.signalpack");
    screen.click(&format!("[data-sound=\"{}\"]", pack("Kick_22")));
    let kit = screen.kit();
    let layers = &kit.part(KICK).expect("the kick").layers;
    assert_eq!((layers.len(), layers[2].source.pack.as_str()), (3, pack("Kick_22").as_str()));
    // The pack has nothing under the kick's key: its first sound is played.
    assert_eq!(
        (layers[2].source.key, layers[2].source.articulation.as_deref()),
        (Some(60), Some("Center"))
    );
    assert_eq!(*screen.app.struck.borrow(), [(36, CHOSEN)]);
    // The next click is for the layer just made.
    screen.click(&format!("[data-sound=\"{}\"]", pack("Kick_Sub")));
    let kit = screen.kit();
    let layers = &kit.part(KICK).expect("the kick").layers;
    assert_eq!((layers.len(), layers[2].source.pack.as_str()), (3, pack("Kick_Sub").as_str()));
    assert_eq!(screen.kept(), 2);
    screen.picture("sound-chosen");
    // One that can't be read says so, and changes nothing.
    screen.click("[data-sound=\"Kits/Oak/Kick_Left/Kick_Left.signalpack\"]");
    assert!(screen.there("[data-kit-trouble]"));
    assert_eq!(screen.kept(), 2);
    // Undo takes back the last one tried.
    screen.becomes(&super::kit());
    assert_eq!(screen.window.tree().snapshot().matches("data-layer=").count(), 2);
}

#[test]
fn next_puts_the_following_sound_on_the_layer_with_the_list_closed() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.click(&format!("[data-layer=\"{}\"] [data-layer-name]", LAYERS[0].0));
    screen.click("[data-kit-button=sound-after]");
    // From "Kick 22" on: after it in the list is one that can't be read; so
    // from "Kick Sub", the other layer, it goes to "Kick 22".
    assert!(screen.there("[data-kit-trouble]"));
    screen.click(&format!("[data-layer=\"{}\"] [data-layer-name]", LAYERS[1].0));
    screen.click("[data-kit-button=sound-after]");
    let kit = screen.kit();
    assert!(kit.layer(LAYERS[1]).expect("there").1.source.pack.ends_with("Kick_22.signalpack"));
    assert!(!screen.there("[data-kit-sounds]"));
}

#[test]
fn a_slider_is_heard_while_it_moves_and_kept_once() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    let slider = format!("[data-slider=layer-{}]", LAYERS[0].0);
    screen.drag(&slider, (-30.0, 0.0));
    assert_eq!(screen.kept(), 1);
    assert!(screen.app.heard.borrow().len() >= 4);
    let level = screen.kit().layer(LAYERS[0]).expect("there").1.settings.level_db;
    assert!(level < -5.0, "{level}");
    // What was heard last is what is kept.
    assert_eq!(screen.app.heard.borrow().last(), screen.app.kept.borrow().last());
    // A click that doesn't move it is no edit.
    screen.click(&slider);
    assert_eq!(screen.kept(), 1);
    // Twice is back to 0 dB, one step.
    let (at, now) = (screen.at(&slider), screen.later());
    for _ in 0..2 {
        screen.window.down(at, now);
        screen.window.up(at, now);
    }
    screen.window.settle(now);
    assert_eq!(screen.kit().layer(LAYERS[0]).expect("there").1.settings.level_db, 0.0);
    assert_eq!(screen.kept(), 2);
}

#[test]
fn a_dial_is_heard_while_it_turns_and_kept_once() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.drag("[data-knob=tune]", (0.0, -40.0));
    let tune = screen.kit().layer(LAYERS[1]).expect("there").1.settings.tune_semitones;
    assert!(tune > 0.5, "{tune}");
    assert_eq!(screen.kept(), 1);
    assert!(!screen.app.heard.borrow().is_empty());
    screen.picture("tuned");
}

#[test]
fn the_strengths_of_a_layer_are_dragged_by_their_ends() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.click("[data-kit-tab=Strength]");
    // The middle is no nearer to one end: the lower one is taken.
    screen.drag(&format!("[data-strengths=\"{}\"]", LAYERS[0].0), (60.0, 0.0));
    let span = screen.kit().layer(LAYERS[0]).expect("there").1.settings.strengths;
    assert!((15..=25).contains(&span.low) && span.high == note_range::TOP, "{span:?}");
    assert_eq!(screen.kept(), 1);
    screen.picture("strength");
}

#[test]
fn mute_solo_and_off_are_a_click_each() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.click("[data-kit-panel=Kick] [data-letter=M]");
    assert!(screen.kit().part(KICK).expect("the kick").muted);
    screen.click("[data-kit-panel=Kick] [data-letter=M]");
    screen.click(&format!("[data-layer=\"{}\"] [data-letter=S]", LAYERS[0].0));
    screen.click(&format!("[data-layer=\"{}\"] [data-layer-on]", LAYERS[1].0));
    let kit = screen.kit();
    assert!(!kit.part(KICK).expect("the kick").muted);
    assert!(kit.layer(LAYERS[0]).expect("there").1.settings.soloed && !kit.layer(LAYERS[1]).expect("there").1.settings.on);
    assert_eq!(screen.kept(), 4);
}

#[test]
fn a_drum_moves_to_another_note_and_layers_and_drums_come_off() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    screen.click("[data-kit-button=note-lower]");
    assert_eq!(screen.kit().part(KICK).and_then(edit::key_of), Some(35));
    screen.click("[data-kit-button=remove-layer]");
    assert_eq!(screen.kit().layer(LAYERS[1]), None);
    screen.click("[data-kit-button=remove-drum]");
    assert_eq!(screen.kit().part(KICK), None);
    assert!(!screen.there("[data-drum=Kick]"));
    // And back on, as the one that is chosen.
    screen.click("[data-kit-button=add-drum]");
    screen.picture("adding");
    screen.click("[data-kit-adding] [data-kit-button=new-drum]");
    assert!(screen.there("[data-drum=Kick]") && screen.there("[data-kit-panel=Kick]"));
}

/// So that Undo's key works right after it, not only after another click.
#[test]
fn the_window_has_its_keys_back_when_the_button_that_was_clicked_goes() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    assert_eq!(screen.app.given_back.get(), 0);
    screen.click("[data-kit-button=sounds]");
    assert_eq!(screen.app.given_back.get(), 1);
    screen.click("[data-kit-button=close-sounds]");
    assert_eq!(screen.app.given_back.get(), 2);
    screen.click("[data-kit-button=remove-drum]");
    assert_eq!(screen.app.given_back.get(), 3);
}

#[test]
fn the_pads_play_and_level_the_same_drums() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-kit-button=view-pads]");
    assert!(!screen.there("[data-kit-stage]"));
    screen.click("[data-pad=Snare]");
    assert_eq!(screen.app.struck.borrow().len(), 1);
    assert_eq!(screen.app.struck.borrow()[0].0, 38);
    // A slider on a pad doesn't play it.
    let snare = screen
        .kit()
        .parts
        .iter()
        .find(|part| part.name == "Snare")
        .map(|part| part.id)
        .expect("a snare");
    screen.drag(&format!("[data-pad=Snare] [data-slider=part-{}]", snare.0), (-15.0, 0.0));
    assert_eq!(screen.app.struck.borrow().len(), 1);
    assert!(screen.kit().part(snare).expect("there").level_db < -3.0);
    assert_eq!(screen.kept(), 1);
    screen.picture("pads");
}

#[test]
fn what_is_no_kit_says_so_and_isnt_written_over_by_itself() {
    let app = App {
        start: Some("{\"not\":\"a kit\"}".into()),
        ..App::default()
    };
    let mut window = Headless::new(VirtualDom::new(root).with_root_context(app.clone()), (900, 660), 0.0);
    window.settle(0.0);
    assert!(window.find("[data-kit-unread]").is_some());
    assert!(app.kept.borrow().is_empty());
}

#[test]
fn an_edit_from_elsewhere_is_shown() {
    let mut screen = Screen::of(Some(&kit()));
    screen.click("[data-drum=Kick]");
    let louder = kit().apply(&crate::edit::Dial::Level.turn_layer(LayerId(14), 6.0)).expect("louder");
    screen.becomes(&louder);
    assert!(screen.window.tree().snapshot().contains("6.0"));
    // The drum that was chosen is gone: another one is shown, nothing breaks.
    let without = kit().apply(&sound_layers::Action::RemovePart { part: PartId(6) }).expect("without");
    screen.becomes(&without);
    assert!(screen.there("[data-kit-panel]"));
}
