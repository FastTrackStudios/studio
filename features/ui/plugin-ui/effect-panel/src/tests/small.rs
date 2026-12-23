//! Small packages of the tests' own, for an effect of the tests' own
//! (`tone`): two Pros and a face, with what a full face has: a panel that
//! fades in and out, a menu, a held button, meters, a lamp on time.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use effect_face::Schema;
use face_library::{Library, Origin, Package};
use frame::surface::proto::*;
use parameters::{Parameter, Unit};
use uuid::Uuid;

/// The Pro that comes with the effect, and another person's.
pub const BENCH: &str = "test.tone.bench";
pub const NIGHT: &str = "test.tone.night";
/// A face: the drive alone.
pub const PEDAL: &str = "test.tone.pedal";

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}
const MENU: Uuid = id(30);
const MODES: [&str; 3] = ["Tube", "Tape", "Fold"];

/// The effect: a gain even about 0 dB, a drive that isn't, a mode, a hold.
pub fn tone() -> Schema {
    Schema {
        effect: "tone".into(),
        version: 1,
        parameters: vec![
            Parameter::new("gain", "Gain", Unit::Decibels, -12.0, 12.0, 0.0),
            Parameter::new("drive", "Drive", Unit::Number { decimals: 1 }, 0.0, 10.0, 2.0),
            Parameter::choice("mode", "Mode", &MODES),
            Parameter::toggle("hold", "Hold", false),
            Parameter::toggle("bright", "Bright", false),
        ],
        algorithm: None,
        feeds: ["input", "gain_reduction", "input_history", "spectrum", "tail_curve"]
            .map(String::from)
            .to_vec(),
    }
}

/// What a small package is drawn with.
pub struct Look {
    pub ground: &'static str,
    /// Where the knobs' row starts.
    pub left: f64,
    /// Adds a lamp that flickers by itself.
    pub lamp: bool,
}

pub const BENCH_LOOK: Look = Look {
    ground: "#20242c",
    left: 20.0,
    lamp: false,
};
pub const NIGHT_LOOK: Look = Look {
    ground: "#3a1430",
    left: 120.0,
    lamp: false,
};

fn el(tag: &str, id: Uuid, attrs: &str, control: Option<&Control>, body: &str) -> String {
    let control = control.map_or_else(String::new, |c| {
        format!(" control={{{}}}", serde_json::to_string(c).expect("a control"))
    });
    format!("<{tag} id=\"{id}\" {attrs}{control}>{body}</{tag}>")
}

fn knob(at: u128, address: &str, x: f64) -> String {
    let control = Control::new(ControlKind::knob())
        .bound(Binding::param(address))
        .slot(SlotRole::ValueArc, id(at + 1))
        .slot(SlotRole::Needle, id(at + 2));
    let arc = el(
        "Ellipse",
        id(at + 1),
        "name=\"arc\" w=40 h=40 stroke=\"#ffb000\" stroke-weight=3",
        None,
        "",
    );
    let needle = el(
        "Frame",
        id(at + 2),
        "name=\"needle\" w=40 h=40",
        None,
        &format!("<Rectangle name=\"mark\" id=\"{}\" x=19 w=2 h=14 fill=\"#ffffff\" />", id(at + 3)),
    );
    el(
        "Frame",
        id(at),
        &format!("name=\"{address}\" x={x} y=20 w=40 h=40"),
        Some(&control),
        &format!("{arc}{needle}"),
    )
}

/// The document: 400 × 240. A knob for the gain and one for the drive, the
/// mode (a press or a right-click opens its menu), a button held down, a
/// switch, a band letters act on once it is picked, a pad a double-click acts
/// on, a level meter, and a panel that comes over the drive knob.
fn document(look: &Look) -> String {
    let left = look.left;
    let menu = Control::new(ControlKind::Menu {
        items: (0..3_u8)
            .map(|i| {
                MenuItem::action(
                    id(31 + u128::from(i)),
                    vec![Command::Set {
                        addr: ParamAddr::new("tone/mode"),
                        value: f64::from(i),
                    }],
                )
            })
            .collect(),
        context: None,
    });
    let rows: String = (0..3_u8)
        .map(|i| {
            el(
                "Frame",
                id(31 + u128::from(i)),
                &format!("name=\"row {i}\" y={} w=100 h=20 fill=\"#50545c\"", u32::from(i) * 20),
                None,
                "",
            )
        })
        .collect();
    let mode = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
        .bound(Binding::param("tone/mode"))
        .interacting(Interact {
            menu: Some(MENU),
            ..Interact::default()
        });
    let hold = Control::new(ControlKind::Button {
        mode: ButtonMode::Momentary,
    })
    .bound(Binding::param("tone/hold"));
    let bright = Control::new(ControlKind::Button { mode: ButtonMode::Toggle }).bound(Binding::param("tone/bright"));
    // Picked by a click; a letter then acts on it, as on an EQ's band.
    let drives = |value| {
        vec![Command::Set {
            addr: ParamAddr::new("tone/drive"),
            value,
        }]
    };
    let rule = |key: &str, commands, release| KeyRule {
        key: key.into(),
        commands,
        release,
    };
    let band = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        selectable: true,
        keys: vec![rule("m", drives(4.0), vec![]), rule("1", drives(5.0), drives(6.0))],
        ..Interact::default()
    });
    let pad = Control::new(ControlKind::Button { mode: ButtonMode::Trigger }).interacting(Interact {
        double_click: vec![Command::Set {
            addr: ParamAddr::new("tone/drive"),
            value: 9.0,
        }],
        ..Interact::default()
    });
    let meter = Control::new(ControlKind::Meter {
        orientation: Orientation::Vertical,
    })
    .bound(Binding::stream("tone/in"))
    .slot(SlotRole::Fill, id(61));
    let over = Control::new(ControlKind::Popover {
        anchor: Some(id(20)),
        placement: Placement::Below,
        gap: 4.0,
        show: Show::Hovered,
        context: None,
    })
    .present(Presence {
        enter_delay_ms: 200.0,
        fade_in_ms: 100.0,
        leave_delay_ms: 300.0,
        fade_out_ms: 100.0,
        ..Presence::default()
    });
    let lamp = if look.lamp {
        format!(
            "<Ellipse name=\"lamp\" id=\"{}\" x=380 y=10 w=10 h=10 fill=\"#ff3030\" motion={{{{\"target\":\"opacity\",\"dynamics\":{{\"noise\":{{\"rate\":2}}}}}}}} />",
            id(70)
        )
    } else {
        String::new()
    };
    let face = [
        knob(10, "tone/gain", left),
        knob(20, "tone/drive", left + 60.0),
        el(
            "Frame",
            id(40),
            &format!("name=\"mode\" x={} y=20 w=60 h=20 fill=\"#404448\"", left + 120.0),
            Some(&mode),
            "",
        ),
        el(
            "Frame",
            id(41),
            &format!("name=\"hold\" x={} y=20 w=40 h=20 fill=\"#404448\"", left + 190.0),
            Some(&hold),
            "",
        ),
        el(
            "Frame",
            id(42),
            "name=\"bright\" x=240 y=140 w=40 h=20 fill=\"#404448\"",
            Some(&bright),
            "",
        ),
        el(
            "Frame",
            id(43),
            "name=\"band\" x=240 y=180 w=40 h=20 fill=\"#404448\"",
            Some(&band),
            "",
        ),
        el(
            "Frame",
            id(50),
            "name=\"pad\" x=20 y=140 w=200 h=80 fill=\"#101010\"",
            Some(&pad),
            "",
        ),
        el(
            "Frame",
            id(60),
            "name=\"meter\" x=300 y=120 w=12 h=100 fill=\"#101010\"",
            Some(&meter),
            &format!("<Rectangle name=\"fill\" id=\"{}\" w=12 h=100 fill=\"#30d060\" />", id(61)),
        ),
        lamp,
        el("Frame", id(80), "name=\"over\" w=100 h=30 fill=\"#c0c0ff\"", Some(&over), ""),
        el("Frame", MENU, "name=\"menu\" w=100 h=60 fill=\"#303030\"", Some(&menu), &rows),
    ]
    .concat();
    page(&el(
        "Frame",
        id(9),
        &format!("name=\"face\" w=400 h=240 fill=\"{}\"", look.ground),
        None,
        &face,
    ))
}

fn page(body: &str) -> String {
    format!(
        "<Document id=\"{}\" name=\"t\"><Page id=\"{}\" name=\"p\">{body}</Page></Document>",
        id(1),
        id(2)
    )
}

const CONTROLS: &str = r#"
    "tone/gain" { label Gain, range (-12 12), default 0, unit dB, writes ({param gain}) }
    "tone/drive" { label Drive, range (0 10), default 2, writes ({param drive}) }
    "tone/mode" { label Mode, range (0 2), default 0, labels (Tube Tape Fold), writes ({param mode}) }
    "tone/hold" { label Hold, range (0 1), default 0, labels (Off On), writes ({param hold}) }
    "tone/bright" { label Bright, range (0 1), default 0, labels (Off On), writes ({param bright}) }
"#;

fn manifest(id: &str, name: &str, kind: &str, controls: &str, meters: &str) -> String {
    format!(
        "format 1\nid {id}\nname \"{name}\"\nversion 1.0.0\nauthor Test\nlicense CC0-1.0\nkind {kind}\neffect tone\nschema 1\ndocument face.frame\nsize (400 240)\ncontrols {{{controls}}}\nmeters {{{meters}}}\n"
    )
}

/// A folder of the test's own, empty.
pub fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("effect-panel-{name}-{}", std::process::id()));
    // It isn't there on a first run.
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a scratch folder");
    folder
}

pub fn write(folder: &Path, manifest: &str, document: &str) {
    std::fs::create_dir_all(folder).expect("a package folder");
    std::fs::write(folder.join("face.styx"), manifest).expect("a manifest");
    std::fs::write(folder.join("face.frame"), document).expect("a document");
}

/// The factory's Bench and Pedal, and a person's own Night, in folders named
/// for the test.
pub fn library(name: &str) -> (Library, PathBuf) {
    let root = scratch(name);
    let (factory, own) = (root.join("factory"), root.join("own"));
    let meters = "\"tone/in\" input";
    write(
        &factory.join("bench"),
        &manifest(BENCH, "Bench", "pro", CONTROLS, meters),
        &document(&BENCH_LOOK),
    );
    write(
        &own.join("night"),
        &manifest(NIGHT, "Night", "pro", CONTROLS, meters),
        &document(&NIGHT_LOOK),
    );
    let drive = r#""tone/drive" { label Drive, range (0 10), default 2, writes ({param drive}) }"#;
    let pedal = page(&el(
        "Frame",
        id(9),
        "name=\"face\" w=400 h=240 fill=\"#206040\"",
        None,
        &knob(20, "tone/drive", 180.0),
    ));
    write(&factory.join("pedal"), &manifest(PEDAL, "Pedal", "face", drive, ""), &pedal);
    let library = Library::open(vec![(factory, Origin::Factory), (own, Origin::Local)], vec![tone()]);
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    (library, root)
}

/// One package made of `look`, played by itself.
pub fn package(name: &str, look: &Look) -> Arc<Package> {
    let root = scratch(name);
    write(
        &root.join("one"),
        &manifest(BENCH, "Bench", "pro", CONTROLS, "\"tone/in\" input"),
        &document(look),
    );
    let library = Library::open(vec![(root, Origin::Factory)], vec![tone()]);
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    Arc::clone(library.find(BENCH).expect("the package"))
}

const HZ: Axis = Axis::Log {
    f_min: 20.0,
    f_max: 20_000.0,
};

/// A package showing feed `feed` in one plot, by its name alone.
pub fn plotting(name: &str, feed: &str) -> Arc<Package> {
    let plot = ControlKind::Plot {
        x: HZ,
        y: PlotRange::linear(0.0, 10.0),
        style: PlotStyle::Line,
    };
    let plot = Control::new(plot).bound(Binding::stream("tone/plot"));
    one_plot(name, plot, &format!("\"tone/plot\" {feed}"))
}

/// A package showing the spectrum's tail die away, 60 dB a second.
pub fn dying_away(name: &str) -> Arc<Package> {
    let tail = ControlKind::Curve {
        provider: "spectrum.decay".into(),
        inputs: vec![
            CurveInput::feed("spectrum", "tone/spectrum"),
            CurveInput::constant("decay", 1.0),
            CurveInput::constant("floor", -90.0),
        ],
        series: Some("held".into()),
        style: PlotStyle::Line,
        x: HZ,
        y: PlotRange::linear(-90.0, 0.0),
    };
    one_plot(name, Control::new(tail), "\"tone/spectrum\" spectrum")
}

fn one_plot(name: &str, plot: Control, meters: &str) -> Arc<Package> {
    let root = scratch(name);
    let plot = plot.slot(SlotRole::Trace, id(61));
    let body = el(
        "Frame",
        id(60),
        "name=\"plot\" x=20 y=20 w=360 h=200",
        Some(&plot),
        &format!(
            "<Vector name=\"trace\" id=\"{}\" w=360 h=200 stroke=\"#ffffff\" stroke-weight=2 />",
            id(61)
        ),
    );
    let document = page(&el("Frame", id(9), "name=\"face\" w=400 h=240 fill=\"#101010\"", None, &body));
    write(&root.join("one"), &manifest(PEDAL, "Plot", "face", "", meters), &document);
    let library = Library::open(vec![(root, Origin::Factory)], vec![tone()]);
    assert!(library.refused().is_empty(), "{:#?}", library.refused());
    Arc::clone(library.find(PEDAL).expect("the package"))
}
