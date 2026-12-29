//! An effect's whole panel (`effect_panel::window`) in a window with no
//! screen: its header, its picker, the face drawn as a widget, real pointer
//! and key events. The effect (`tone`) and its three packages are the tests'
//! own.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::Modifiers;
use dioxus::prelude::*;
use effect_face::{Files, Held, Schema};
use effect_panel::HostBar;
use effect_panel::files::Offered;
use effect_panel::view::{Change, Looks};
use effect_panel::window::{
    EffectPanel, EffectView, Faces, FileSources, HostHeader, LessMotion, OpensWith, WindowFocus, use_faces_provider, use_less_motion,
    use_window_focus,
};
use face_library::{Library, Origin};
use headless_window::Headless;
use parameters::{Parameter, Unit};

/// The Pro that comes with the effect, and another person's.
const BENCH: &str = "test.tone.bench";
const NIGHT: &str = "test.tone.night";
/// A face: the drive alone.
const PEDAL: &str = "test.tone.pedal";

const DRIVE: &str = r#""tone/drive" { label Drive, range (0 10), default 2, writes ({param drive}) }"#;
const HOLD: &str = r#""tone/hold" { label Hold, range (0 1), default 0, labels (Off On), writes ({param hold}) }"#;

const BRIGHT: &str = r#""tone/bright" { label Bright, range (0 1), default 0, labels (Off On), writes ({param bright}) }"#;

/// A control on `address`, `x` along a 400 × 240 face.
fn control(node: u8, address: &str, kind: &str, x: u32) -> String {
    format!(
        r##"<Frame id="00000000-0000-0000-0000-0000000000{node}" name="{address}" x={x} y=20 w=40 h=40 fill="#404448" control={{{{"kind":{kind},"binding":{{"source":{{"Param":{{"addr":"{address}"}}}},"curve":"Linear","min":0.0,"max":1.0}},"slots":[]}}}}></Frame>"##
    )
}

/// A button that opens a menu of two rows under it, and the menu.
const MENU: &str = r##"<Frame id="00000000-0000-0000-0000-000000000050" name="more" x=80 y=140 w=40 h=40 fill="#404448" control={{"kind":{"Button":{"mode":"Trigger"}},"slots":[],"interact":{"opens":"00000000-0000-0000-0000-000000000051"}}}></Frame><Frame id="00000000-0000-0000-0000-000000000051" name="menu" w=100 h=40 fill="#303030" control={{"kind":{"Menu":{"items":[{"row":"00000000-0000-0000-0000-000000000052"},{"row":"00000000-0000-0000-0000-000000000053"}],"context":null}},"slots":[]}}><Frame id="00000000-0000-0000-0000-000000000052" name="row 0" w=100 h=20 fill="#50545c"></Frame><Frame id="00000000-0000-0000-0000-000000000053" name="row 1" y=20 w=100 h=20 fill="#50545c"></Frame></Frame>"##;

/// A button that asks for the block's file.
const CHOOSE: &str = r##"<Frame id="00000000-0000-0000-0000-000000000070" name="Choose" x=300 y=140 w=60 h=40 fill="#404448" control={{"kind":{"Button":{"mode":"Trigger"}},"binding":{"source":{"Action":{"id":"tone/choose"}},"curve":"Linear","min":0.0,"max":1.0},"slots":[]}}></Frame>"##;
const FILES_OF_IT: &str = "files { \"tone/choose\" { label Capture, accepts (nam), asset true } }\n";

/// A plate that is there only when less motion is wanted, and where.
const STILL: &str = r##"<Frame id="00000000-0000-0000-0000-000000000071" name="still" x=300 y=180 w=60 h=40 fill="#f0f0f0" control={{"kind":"Readout","slots":[],"show_if":{"addr":"host/less_motion","any_of":[],"at_least":0.5,"not":false}}}></Frame>"##;
const STILL_AT: (f32, f32) = (330.0, 200.0);

fn write(folder: &Path, (id, name, kind): (&str, &str, &str), controls: &str, ground: &str, body: &str) {
    std::fs::create_dir_all(folder).expect("a package folder");
    let manifest = format!(
        "format 1\nid {id}\nname {name}\nversion 1.0.0\nauthor Test\nlicense CC0-1.0\nkind {kind}\neffect tone\nschema 1\ndocument face.frame\nsize (400 240)\ncontrols {{{controls}}}\nmeters {{}}\n"
    );
    let files = if body.contains("tone/choose") { FILES_OF_IT } else { "" };
    std::fs::write(folder.join("face.styx"), manifest + files).expect("a manifest");
    let document = format!(
        r#"<Document id="00000000-0000-0000-0000-000000000001" name="t"><Page id="00000000-0000-0000-0000-000000000002" name="p"><Frame id="00000000-0000-0000-0000-000000000009" name="face" w=400 h=240 fill="{ground}">{body}</Frame></Page></Document>"#
    );
    std::fs::write(folder.join("face.frame"), document).expect("a document");
}

/// The factory's Bench and Pedal, and a person's own Night.
fn library(name: &str) -> Library {
    let root = std::env::temp_dir().join(format!("effect-panel-{name}-{}", std::process::id()));
    // It isn't there on a first run.
    let _ = std::fs::remove_dir_all(&root);
    let (factory, own) = (root.join("factory"), root.join("own"));
    let knob = |x| control(20, "tone/drive", r#"{"Knob":{"sweep_degrees":270.0}}"#, x);
    let hold = |x| control(41, "tone/hold", r#"{"Button":{"mode":"Momentary"}}"#, x);
    let bright = |x| control(42, "tone/bright", r#"{"Button":{"mode":"Toggle"}}"#, x);
    let all = format!("{DRIVE}\n{HOLD}\n{BRIGHT}");
    write(
        &factory.join("bench"),
        (BENCH, "Bench", "pro"),
        &all,
        "#20242c",
        &(knob(80) + &hold(210) + &bright(340) + MENU + STILL),
    );
    write(
        &own.join("night"),
        (NIGHT, "Night", "pro"),
        &all,
        "#3a1430",
        &(knob(180) + &hold(310) + &bright(20)),
    );
    // With a header of its own: it says the track the effect is on.
    let track = control(60, "host/track", r#""Readout""#, 20);
    write(
        &factory.join("pedal"),
        (PEDAL, "Pedal", "face"),
        DRIVE,
        "#206040",
        &(knob(180) + &track + CHOOSE),
    );
    let tone = Schema {
        effect: "tone".into(),
        version: 1,
        parameters: vec![
            Parameter::new("drive", "Drive", Unit::Number { decimals: 1 }, 0.0, 10.0, 2.0),
            Parameter::toggle("hold", "Hold", false),
            Parameter::toggle("bright", "Bright", false),
        ],
        algorithm: None,
        feeds: Vec::new(),
    };
    let library = Library::open(vec![(factory, Origin::Factory), (own, Origin::Local)], vec![tone]);
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    library
}

/// The block a panel is on, and every change it asked for, in order.
#[derive(Clone, Default)]
struct Host {
    block: Rc<RefCell<(Held, Option<String>)>>,
    asked: Rc<RefCell<Vec<Change>>>,
    /// Drawn alone, as a mixer strip does: the view without its header.
    strip: bool,
    /// In a window whose own bars the face's header stands for.
    header: bool,
    /// What the system says about less motion.
    less: Rc<Cell<bool>>,
    /// The keys that came as far as the window, going down.
    passed: Rc<RefCell<Vec<String>>>,
    page: Rc<RefCell<Option<Page>>>,
    /// How often the page was made, and how often the feeds were read.
    made: Rc<Cell<u32>>,
    fed: Rc<Cell<u32>>,
}

/// What the page around the panel is made from, to change while it is up.
#[derive(Clone, Copy)]
struct Page {
    shown: Signal<(Held, Option<String>)>,
    open: Signal<bool>,
    focus: Signal<WindowFocus>,
    less: Signal<LessMotion>,
    /// The look each effect opens with.
    looks: Signal<Looks>,
    faces: Signal<Faces>,
    /// Moves when there are new readings.
    beat: Signal<u64>,
}

#[component]
fn Root() -> Element {
    let host = use_context::<Host>();
    let library = use_context::<Rc<RefCell<Option<Library>>>>();
    let faces = use_faces_provider(|| library.borrow_mut().take().expect("the test's library"));
    let faces = use_signal(|| faces);
    let mut shown = use_signal(|| host.block.borrow().clone());
    let open = use_signal(|| true);
    let beat = use_signal(|| 0u64);
    let focus = use_window_focus();
    let system = Rc::clone(&host.less);
    use_less_motion(move || system.get());
    let less = use_context::<Signal<LessMotion>>();
    let looks = use_signal(Looks::default);
    use_context_provider(|| OpensWith(looks));
    let bar = use_signal(HostBar::default);
    let (drawn, more) = (use_signal(|| true), use_signal(|| false));
    let ask = use_callback(|_| {});
    let mut files = use_signal(Files::default);
    use_context_provider(|| {
        let offered = |name: &str| Offered {
            name: name.into(),
            path: format!("{name}.nam"),
        };
        FileSources(Arc::new(move |_| ["first", "second"].map(offered).into()))
    });
    if host.header {
        use_context_provider(|| HostHeader {
            bar: bar.into(),
            ask,
            drawn,
            more,
        });
    }
    let (held, face) = shown.read().clone();
    let (strip, passed) = (host.strip, Rc::clone(&host.passed));
    *host.page.borrow_mut() = Some(Page {
        shown,
        open,
        focus,
        less,
        looks,
        faces,
        beat,
    });
    host.made.set(host.made.get() + 1);
    let fed = Rc::clone(&host.fed);
    let live = use_callback(move |()| {
        fed.set(fed.get() + 1);
        vec![("level".to_string(), vec![-(*beat.read() as f64)])]
    });
    let on_change = move |changes: Vec<Change>| {
        let mut block = host.block.borrow_mut();
        for change in &changes {
            let (held, face) = &mut *block;
            change.apply(held, face);
            if let Change::Asset(asset) = change {
                files.set(Files {
                    asset: asset.clone(),
                    state: None,
                });
            }
        }
        host.asked.borrow_mut().extend(changes);
        shown.set(block.clone());
    };
    rsx! {
        div { style: "width:800px; height:520px;",
            onkeydown: move |e: KeyboardEvent| passed.borrow_mut().push(e.key().to_string()),
            if open() && strip {
                EffectView { effect: "tone", held, face, on_change }
            } else if open() {
                EffectPanel { effect: "tone", held, face, live, files: files(), on_change }
            }
        }
    }
}

struct Opened {
    window: Headless,
    host: Host,
    now: f64,
}

/// A panel on a `tone` block showing `face`, over the small library.
fn opened(name: &str, held: Held, face: Option<&str>) -> Opened {
    opened_as(name, held, face, false)
}

fn opened_as(name: &str, held: Held, face: Option<&str>, strip: bool) -> Opened {
    opened_in(name, held, face, Host { strip, ..Host::default() })
}

fn opened_in(name: &str, held: Held, face: Option<&str>, host: Host) -> Opened {
    host.block.borrow_mut().0 = held;
    host.block.borrow_mut().1 = face.map(str::to_string);
    let vdom = VirtualDom::new(Root)
        .with_root_context(host.clone())
        .with_root_context(Rc::new(RefCell::new(Some(library(name)))));
    let mut window = Headless::new(vdom, (800, 520), 0.0);
    // Painted once: the face learns where it is.
    window.pixels();
    Opened { window, host, now: 0.0 }
}

impl Opened {
    fn press(&mut self, selector: &str) {
        let at = self.window.middle(selector).unwrap_or_else(|| panic!("no {selector}"));
        self.now += 1000.0;
        self.window.down(at, self.now);
        self.window.up(at, self.now);
        self.window.settle(self.now);
        self.window.pixels();
    }

    /// Where `(x, y)` of the drawing is: 400 × 240, in the middle of a box as
    /// wide as the window.
    fn on_face(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (left, top, width, height) = self.window.find("[data-package]").expect("the face");
        let fit = (width / 400.0).min(height / 240.0);
        (
            left + (width - 400.0 * fit) / 2.0 + x * fit,
            top + (height - 240.0 * fit) / 2.0 + y * fit,
        )
    }

    /// A click on the face, and what was asked for until then forgotten.
    fn click(&mut self, at: (f32, f32)) {
        self.hold(at);
        self.window.up(self.on_face(at), self.now);
        self.host.asked.borrow_mut().clear();
    }

    /// The button pressed on the face, and not let go.
    fn hold(&mut self, at: (f32, f32)) {
        self.now += 1000.0;
        self.window.down(self.on_face(at), self.now);
    }

    /// `change` made to the page around the panel.
    fn page(&mut self, change: impl FnOnce(Page)) {
        let page = self.host.page.borrow().expect("the page is up");
        self.window.in_runtime(|| change(page));
        self.window.settle(self.now);
    }

    fn asked(&self) -> Vec<Change> {
        self.host.asked.borrow().clone()
    }

    fn passed(&self) -> Vec<String> {
        self.host.passed.borrow().clone()
    }

    fn view(&self) -> String {
        for id in [BENCH, NIGHT, PEDAL] {
            if self.window.find(&format!("[data-face=\"{id}\"]")).is_some() {
                return id.into();
            }
        }
        panic!("no view shown")
    }

    fn face(&self) -> Option<String> {
        self.host.block.borrow().1.clone()
    }
}

/// Where the Bench has its hold button, its switch and the button that opens
/// its menu.
const HOLD_AT: (f32, f32) = (230.0, 30.0);
const BRIGHT_AT: (f32, f32) = (360.0, 40.0);
const MORE_AT: (f32, f32) = (100.0, 160.0);
/// Where the Pedal has the button that asks for its file.
const CHOOSE_AT: (f32, f32) = (330.0, 160.0);

fn holds(value: f64) -> Change {
    Change::Parameter { id: "hold".into(), value }
}

#[test]
fn the_picker_switches_between_two_pros_and_a_face_and_keeps_the_values() {
    let mut opened = opened("picker", Held::from([("drive".into(), 7.0)]), None);
    assert_eq!(opened.view(), BENCH);
    let bench = opened.window.pixels();

    opened.press(&format!("[data-view=\"{}\"]", NIGHT));
    assert_eq!(opened.view(), NIGHT);
    assert_eq!(opened.face().as_deref(), Some(NIGHT));
    assert!(opened.window.pixels() != bench, "another picture");

    opened.press(&format!("[data-view=\"{}\"]", PEDAL));
    assert_eq!(opened.view(), PEDAL);
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.view(), BENCH);
    assert_eq!(opened.face(), None);

    // The views alone changed.
    let asked = opened.host.asked.borrow().clone();
    assert_eq!(
        asked,
        [
            Change::Face(Some(NIGHT.into())),
            Change::Face(Some(PEDAL.into())),
            Change::Face(None)
        ]
    );
    assert_eq!(opened.host.block.borrow().0["drive"], 7.0);
}

/// The settings' look for `tone`, set while a panel is open.
fn opens_with(id: &str) -> impl FnOnce(Page) + use<> {
    let looks = Looks([("tone".to_string(), id.to_string())].into());
    move |mut page| page.looks.set(looks)
}

#[test]
fn an_open_panel_follows_the_look_chosen_in_the_settings() {
    for strip in [false, true] {
        let mut follows = opened_as("look", Held::from([("drive".into(), 7.0)]), None, strip);
        assert_eq!(follows.view(), BENCH);
        follows.page(opens_with(NIGHT));
        assert_eq!(follows.view(), NIGHT);
        // Nothing of the song's changed.
        assert_eq!(follows.face(), None);
        assert!(follows.asked().is_empty());
        follows.page(opens_with("someone.tone.gone"));
        assert_eq!(follows.view(), BENCH);
    }
    let mut chose = opened("look-kept", Held::new(), Some(PEDAL));
    chose.page(opens_with(NIGHT));
    assert_eq!(chose.view(), PEDAL, "a block's own view stays");
    // The factory's Pro is one more to choose by hand.
    chose.press(&format!("[data-view=\"{BENCH}\"]"));
    assert_eq!(chose.view(), BENCH);
    assert_eq!(chose.face().as_deref(), Some(BENCH));
}

#[test]
fn new_readings_are_read_by_the_panel_and_make_nothing_else_again() {
    let mut opened = opened("beats", Held::new(), None);
    let (made, fed) = (opened.host.made.get(), opened.host.fed.get());
    assert!(fed >= 1, "read as it opens");
    for n in 1..=3 {
        opened.page(|mut page| page.beat += 1);
        assert_eq!((opened.host.made.get(), opened.host.fed.get()), (made, fed + n));
    }
}

#[test]
fn a_view_that_isnt_installed_is_said_and_kept() {
    let mut opened = opened("missing", Held::new(), Some("someone.tone.gone"));
    assert_eq!(opened.view(), BENCH);
    assert!(opened.window.find("[data-missing-view=\"someone.tone.gone\"]").is_some());
    assert_eq!(opened.face().as_deref(), Some("someone.tone.gone"));
    assert!(opened.host.asked.borrow().is_empty());
    // Picking one is the choice given up.
    opened.press("[data-view=\"pro\"]");
    assert_eq!(opened.face(), None);
    assert!(opened.window.find("[data-missing-view]").is_none());
}

#[test]
fn keys_go_to_the_plugins_keymap_and_what_it_leaves_to_the_face() {
    let mut opened = opened("keys", Held::new(), None);
    let hold = opened.on_face(HOLD_AT);
    opened.window.down(hold, 1000.0);
    opened.window.up(hold, 1000.0);
    opened.window.settle(1000.0);
    opened.host.asked.borrow_mut().clear();

    // Space isn't in the keymap: the button's, held until it comes up.
    opened.window.key_down(" ", 1100.0);
    opened.window.settle(1100.0);
    assert_eq!(opened.asked(), [holds(1.0)]);
    opened.window.key_up(" ", 1200.0);
    opened.window.settle(1200.0);
    assert_eq!(opened.asked(), [holds(1.0), holds(0.0)]);

    // An arrow is: a step on the control last touched.
    let drive = opened.on_face((100.0, 40.0));
    opened.window.down(drive, 2000.0);
    opened.window.up(drive, 2000.0);
    opened.window.settle(2000.0);
    opened.host.asked.borrow_mut().clear();
    opened.window.key("ArrowUp", 2100.0);
    opened.window.settle(2100.0);
    let asked = opened.host.asked.borrow().clone();
    let [Change::Parameter { id, value }] = asked.as_slice() else {
        panic!("{asked:?}")
    };
    assert_eq!(id, "drive");
    assert!((value - 2.2).abs() < 1e-6, "{value}");
}

#[test]
fn alt_double_click_types_a_value_at_a_hands_speed() {
    let mut opened = opened("typed", Held::from([("drive".into(), 7.0)]), None);
    let drive = opened.on_face((100.0, 40.0));
    opened.window.hold(Modifiers::ALT);
    // The window is drawn between a press and its release, as under a hand.
    for t in [1000.0, 1150.0] {
        opened.window.down(drive, t);
        opened.window.settle(t + 40.0);
        opened.window.up(drive, t + 80.0);
        opened.window.settle(t + 90.0);
    }
    opened.window.hold(Modifiers::empty());
    opened.window.settle(1300.0);
    assert!(opened.window.find("[data-value-entry]").is_some(), "the field stays open");
    for key in ["4", ".", "5"] {
        opened.window.key(key, 1400.0);
    }
    opened.window.key("Enter", 1500.0);
    opened.window.settle(1500.0);
    assert_eq!(opened.host.block.borrow().0["drive"], 4.5);
    assert!(opened.window.find("[data-value-entry]").is_none());
}

/// The same with the field over the control, where the button comes up on it.
#[test]
fn a_field_opened_over_its_control_keeps_the_keyboard_as_the_button_comes_up() {
    let host = Host {
        header: true,
        ..Host::default()
    };
    let mut opened = opened_in("typed-over", Held::from([("drive".into(), 7.0)]), Some(PEDAL), host);
    let drive = opened.on_face((200.0, 40.0));
    opened.window.hold(Modifiers::ALT);
    for t in [1000.0, 1000.0] {
        opened.window.down(drive, t);
        opened.window.settle(t);
        opened.window.up(drive, t);
        opened.window.settle(t);
    }
    opened.window.hold(Modifiers::empty());
    assert!(opened.window.find("[data-value-entry]").is_some(), "the field stays open");
    for key in ["4", ".", "5", "Enter"] {
        opened.window.key(key, 1400.0);
        opened.window.settle(1400.0);
    }
    assert_eq!(opened.host.block.borrow().0["drive"], 4.5);
}

#[test]
fn a_value_typed_from_the_keyboard_is_typed_over_its_control_and_escape_leaves_it() {
    let host = Host {
        header: true,
        ..Host::default()
    };
    let mut opened = opened_in("enter", Held::from([("drive".into(), 7.0)]), Some(PEDAL), host);
    let (drive, empty) = ((200.0, 40.0), (60.0, 200.0));
    opened.click(drive);
    // Pressed since, but nothing to type into.
    opened.click(empty);
    opened.window.key("Enter", opened.now);
    opened.window.settle(opened.now);
    let (x, y) = opened.window.middle("[data-value-entry]").expect("the field");
    let at = opened.on_face(drive);
    assert!(
        (x - at.0).abs() < 30.0 && (y - at.1).abs() < 30.0,
        "at ({x}, {y}), its control at {at:?}"
    );
    // Escape: the value stays, and the next key is the panel's.
    opened.window.key("4", opened.now);
    opened.window.key("Escape", opened.now);
    opened.window.settle(opened.now);
    assert!(opened.window.find("[data-value-entry]").is_none(), "closed");
    assert_eq!(opened.asked(), []);
    assert!(!opened.passed().contains(&"Escape".to_string()), "nobody else's Escape");
    opened.window.key("ArrowUp", opened.now + 100.0);
    opened.window.settle(opened.now + 100.0);
    assert!(opened.host.block.borrow().0["drive"] > 7.0, "{:?}", opened.asked());
}

/// The list of files is typed in as it opens; Escape puts it away and
/// nothing else, and the next key is the panel's.
#[test]
fn a_list_of_files_takes_the_typing_and_escape_closes_it_alone() {
    let mut opened = opened("files", Held::from([("drive".into(), 7.0)]), Some(PEDAL));
    opened.click((200.0, 40.0));
    opened.click(CHOOSE_AT);
    opened.window.settle(opened.now);
    let names = |opened: &Opened| ["first", "second"].map(|name| opened.window.find(&format!("[data-file=\"{name}.nam\"]")).is_some());
    assert_eq!(names(&opened), [true, true], "the list is open");
    for key in ["o", "n"] {
        opened.window.key(key, opened.now);
        opened.window.settle(opened.now);
    }
    assert_eq!(names(&opened), [false, true], "narrowed by what was typed");
    let (left, top, width, height) = opened.window.find("[data-file-picker]").expect("the list");
    let below = (left + width / 2.0, top + height - 12.0);
    opened.window.down(below, opened.now);
    opened.window.up(below, opened.now);
    opened.window.settle(opened.now);
    opened.window.key("Backspace", opened.now);
    opened.window.key("Backspace", opened.now);
    opened.window.settle(opened.now);
    assert_eq!(names(&opened), [true, true], "still typed into after a click in it");
    opened.window.key("Escape", opened.now);
    opened.window.settle(opened.now);
    assert!(opened.window.find("[data-file-picker]").is_none(), "closed");
    assert_eq!(opened.asked(), [], "nothing chosen");
    assert!(!opened.passed().contains(&"Escape".to_string()), "nobody else's Escape");
    opened.window.key("ArrowUp", opened.now + 100.0);
    opened.window.settle(opened.now + 100.0);
    assert!(opened.host.block.borrow().0["drive"] > 7.0, "{:?}", opened.asked());
}

/// The arrow keys go through the list and Enter takes the file they are at;
/// a block that has one can be left with none.
#[test]
fn a_file_is_chosen_from_the_keyboard_and_taken_out_again() {
    let mut opened = opened("files-keys", Held::new(), Some(PEDAL));
    opened.click(CHOOSE_AT);
    opened.window.settle(opened.now);
    assert!(opened.window.find("[data-file-none]").is_none(), "it has none");
    for key in ["ArrowDown", "Enter"] {
        opened.window.key(key, opened.now);
        opened.window.settle(opened.now);
    }
    assert_eq!(opened.asked(), [Change::Asset(Some("second.nam".into()))]);
    assert!(opened.window.find("[data-file-picker]").is_none(), "closed");
    opened.click(CHOOSE_AT);
    opened.window.settle(opened.now);
    opened.press("[data-file-none]");
    assert_eq!(opened.asked(), [Change::Asset(None)]);
}

#[test]
fn space_after_a_click_on_a_switch_reaches_the_window() {
    for strip in [false, true] {
        let mut opened = opened_as(&format!("space-{strip}"), Held::new(), None, strip);
        opened.click(BRIGHT_AT);
        assert_eq!(opened.host.block.borrow().0["bright"], 1.0);
        opened.window.key_down(" ", opened.now);
        opened.window.key_repeat(" ", opened.now);
        opened.window.key_up(" ", opened.now);
        assert_eq!(opened.asked(), [], "strip: {strip}");
        assert_eq!(opened.passed(), [" ", " "], "strip: {strip}");
        // On the button that is held down it is the button's.
        opened.click(HOLD_AT);
        opened.window.key_down(" ", opened.now);
        opened.window.key_repeat(" ", opened.now);
        opened.window.key_up(" ", opened.now);
        assert_eq!(opened.asked(), [holds(1.0), holds(0.0)], "strip: {strip}");
        assert_eq!(opened.passed(), [" ", " "], "strip: {strip}");
    }
}

#[test]
fn a_key_held_as_the_window_loses_the_keyboard_is_let_go() {
    for strip in [false, true] {
        let mut opened = opened_as(&format!("focus-{strip}"), Held::new(), None, strip);
        opened.click(HOLD_AT);
        opened.window.key_down(" ", opened.now);
        assert_eq!(opened.asked(), [holds(1.0)]);
        opened.page(|mut page| page.focus.set(WindowFocus(false)));
        assert_eq!(opened.asked(), [holds(1.0), holds(0.0)], "strip: {strip}");
        opened.page(|mut page| page.focus.set(WindowFocus(true)));
        assert_eq!(opened.asked().len(), 2);
    }
}

#[test]
fn an_open_panel_follows_what_the_system_says_about_motion() {
    for strip in [false, true] {
        let said = |name: &str, less: bool| {
            let host = Host {
                strip,
                less: Rc::new(Cell::new(less)),
                ..Host::default()
            };
            opened_in(&format!("motion-{name}-{strip}"), Held::new(), None, host)
        };
        let plate = |opened: &mut Opened| {
            let (x, y) = opened.on_face(STILL_AT);
            let drawn = opened.window.pixels();
            let at = (y as usize * drawn.width as usize + x as usize) * 4;
            drawn.rgba[at..at + 3] == [0xf0; 3]
        };
        assert!(plate(&mut said("from-the-start", true)), "strip: {strip}");
        let mut opened = said("while-open", false);
        for less in [false, true, false] {
            // As the window finds it when it next looks.
            opened.host.less.set(less);
            opened.page(|mut page| page.less.set(LessMotion(less)));
            assert_eq!(plate(&mut opened), less, "strip: {strip}");
        }
        assert!(opened.asked().is_empty(), "nothing of the song's changed");
    }
}

#[test]
fn a_key_that_moves_in_an_open_menu_asks_for_a_frame() {
    let mut opened = opened("menu-key", Held::new(), None);
    opened.click(MORE_AT);
    opened.window.pixels();
    opened.window.take_ran();
    opened.window.key_down("ArrowDown", opened.now);
    assert!(opened.window.take_ran(), "the window is told to draw");
}

/// How a panel goes away, and the change to the page that does it.
type Way = (&'static str, fn(Page));

#[test]
fn another_view_a_reload_or_a_closed_panel_lets_go_what_is_pressed() {
    let ways: [Way; 3] = [
        ("view", |mut page| page.shown.write().1 = Some(NIGHT.into())),
        ("reload", |page| {
            let mut faces = page.faces.peek().clone();
            faces.library.write().expect("the library").read();
            *faces.generation.write() += 1;
        }),
        ("closed", |mut page| page.open.set(false)),
    ];
    for strip in [false, true] {
        for (name, change) in ways {
            for by_key in [false, true] {
                let mut opened = opened_as(&format!("gone-{name}-{strip}-{by_key}"), Held::new(), None, strip);
                if by_key {
                    opened.click(HOLD_AT);
                    opened.window.key_down(" ", opened.now);
                } else {
                    opened.hold(HOLD_AT);
                }
                assert_eq!(opened.asked(), [holds(1.0)]);
                opened.page(change);
                assert_eq!(
                    opened.asked(),
                    [holds(1.0), holds(0.0)],
                    "{name}, strip: {strip}, by a key: {by_key}"
                );
            }
        }
    }
}
