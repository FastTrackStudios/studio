//! Live pitch correction in Eclipse: the voice as it is sung, in grey,
//! round the note it is brought to, and as it is played, in light; the note
//! itself, large; and the twelve notes as caps, lit where the voice may go.

use frame::document::proto::{NodeId, TextAlign};
use frame::feed::proto::ValueFormat;
use frame::surface::kit::draw;
use frame::surface::proto::{Axis, Binding, ButtonMode, Control, ControlKind, PlotRange, PlotStyle, SlotRole};
use frame::surface::widgets::Builder;

use pitch_correction::{SWITCH_IDS, VOICES};

use crate::eclipse::{self, RIM, Screen, at, number, set, soft_dot};
use crate::eclipse_deck::{Deck, Room, finish, ground, hair, measured, slotted, whole};
use crate::eclipse_levels::Levels;
use crate::eclipse_menu::{Above, Face};
use crate::eclipse_pitch::LOOK;
use crate::eclipse_sound::Sound;
use crate::kit::Sheet;
use crate::{Drawn, Pro};

mod phone;

const NS: &str = "tune";
const POWER: &str = "tune/on";
/// Cents either side of the note the picture shows.
const REACH: f64 = 100.0;
/// The points of the pitch's history.
const POINTS: usize = 240;
/// What the meter of what comes out is high, dB.
const LOUD: f64 = 60.0;

/// Pitch correction's own look.
///
/// # Panics
/// If it draws a parameter twice or one the contract lacks (a literal).
#[must_use]
pub fn pitch_correction() -> Pro {
    let on = |screen: Screen| {
        let mut sheet = Sheet::new(NS, pitch_correction::parameters());
        let mut scene = plugin_faces::face::canvas("Tuning", |b, root| build(b, Room::new(screen), root, &mut sheet));
        eclipse::carry_font(&mut scene);
        (plugin_faces::face::stable_ids(scene, "fts.pitch-correction.pro"), sheet)
    };
    let (scene, sheet) = on(Screen::DESK);
    let feeds = [
        ("sung", "pitch_sung"),
        ("played", "pitch_played"),
        ("aimed-note", "note_aimed"),
        ("pull", "pitch_pull"),
        ("out", "output"),
    ];
    let notes = (0..SWITCH_IDS.len()).map(|note| (format!("{NS}/key-{note}"), format!("pitch_key_{note}")));
    Pro {
        effect: "pitch-correction",
        name: "Pitch Correction",
        description: "Every part of live pitch correction: the pitch sung and the pitch played over the last seconds, the note it is brought to, the notes it may go to, and how fast and how much of the way it is brought there.",
        schema: effect_schemas::PITCH_CORRECTION_VERSION,
        scene,
        size: (Screen::DESK.w, Screen::DESK.h),
        sizes: vec![
            Drawn::tablet(on(Screen::TABLET).0),
            crate::eclipse_strip::tuning([&format!("{NS}/sung"), &format!("{NS}/played")], LOOK),
        ],
        phone: Some((phone::drawn(), phone::controls())),
        controls: sheet.controls,
        views: sheet.views,
        meters: feeds
            .map(|(address, feed)| (format!("{NS}/{address}"), feed.to_string()))
            .into_iter()
            .chain(notes)
            .collect(),
        files: Vec::new(),
        power: Some(POWER.into()),
    }
}

fn build(b: &mut Builder<'_>, mut g: Room, root: NodeId, sheet: &mut Sheet) {
    g.pane = g.on.pick(168.0, 196.0);
    let zero = g.head + 26.0;
    let levels = Levels {
        look: LOOK,
        ns: NS,
        room: g,
        zero,
        tall: g.bottom - zero,
        span: LOUD,
        zoom: None,
    };
    let keys = Keys::new(g);
    let voice = Voice {
        levels: &levels,
        scale: g.on.side(84.0),
        top: g.head + 16.0,
        size: (g.right + 2.0 - g.pane, keys.top() - g.on.pick(14.0, 18.0) - g.head - 16.0),
    };
    ground(b, LOOK, g, root);
    voice.still(b, root);
    let pane = levels.pane(b, root, &[]);

    // What moves.
    voice.moving(b, root);
    let sound = Sound {
        levels: &levels,
        from: 0.0,
        low: 20.0,
        high: 20_000.0,
    };
    sound.output(b, root, "out");
    let above = Above {
        root: b.add(root, draw::frame("floating", 0.0, 0.0, g.w, g.on.h)),
        on: g.on,
    };
    let mut deck = Deck {
        look: LOOK,
        room: g,
        sheet,
        above,
    };
    deck.dark(b, root);
    keys.lights(b, root);
    note(b, pane, g, voice.top + voice.size.1 / 2.0 - g.head);

    // And what stands still over it.
    keys.caps(b, &mut deck, root);
    controls(b, &mut deck, root);
    LOOK.header(b, root, g.on, "Tuning", POWER);
    let heading = LOOK.window(b, root, g.on, "Tuning");
    LOOK.rest(b, heading, g.on);
    footer(b, &mut deck, root);
    finish(b, g, root, above);
}

/// The note it is brought to, and by how much, in the middle of the pane
/// `y` under the header.
fn note(b: &mut Builder<'_>, pane: NodeId, g: Room, y: f64) {
    // The longest, a sharp under nought, still inside the pane.
    let size = g.on.pick(54.0, 64.0).min(g.pane * 0.46);
    let middle = g.pane / 2.0;
    let glow = draw::radial(&[(0.0, &at(LOOK.light, 0.16)), (1.0, &at(LOOK.light, 0.0))]);
    b.add(pane, draw::circle("light", middle, y, g.pane * 0.52, glow));
    let holder = b.add(pane, draw::frame("Goes to", 0.0, y - size, g.pane, size * 2.0));
    let kind = set(size, 600.0, LOOK.pale, TextAlign::Center);
    let value = eclipse::text(b, holder, "value", "–", (middle, size - 8.0), g.pane, kind);
    let says = Control::new(ControlKind::Readout)
        .bound(Binding::stream(format!("{NS}/aimed-note")))
        .formatted(ValueFormat::note().mark(-1.0, "–"));
    b.controls.insert(holder, says.slot(SlotRole::Value, value.0));

    let holder = b.add(pane, draw::frame("Moved", 0.0, y + size * 0.62, g.pane, 20.0));
    let kind = set(g.on.pick(13.0, 15.0), 500.0, eclipse::NAME, TextAlign::Center);
    let value = eclipse::text(b, holder, "value", "", (middle, 10.0), g.pane, kind);
    let cents = ValueFormat {
        unit: Some(" cents".into()),
        ..number(0, true)
    };
    let says = Control::new(ControlKind::Readout)
        .bound(Binding::stream(format!("{NS}/pull")))
        .formatted(cents);
    b.controls.insert(holder, says.slot(SlotRole::Value, value.0));
}

/// The pitch over the last seconds, the note itself across the middle.
struct Voice<'a> {
    levels: &'a Levels,
    /// Where the words of its scale end.
    scale: f64,
    top: f64,
    size: (f64, f64),
}

impl Voice<'_> {
    fn y(&self, cents: f64) -> f64 {
        self.top + self.size.1 * (0.5 - cents / (2.0 * REACH))
    }

    fn still(&self, b: &mut Builder<'_>, root: NodeId) {
        let g = self.levels.room;
        for cents in [100.0, 50.0, 0.0, -50.0, -100.0] {
            let y = self.y(cents);
            let line = draw::rect(
                "line",
                g.pane,
                y - 0.5,
                g.right - g.pane,
                1.0,
                hair(if cents == 0.0 { 0.0 } else { 0.05 }),
            );
            b.add(root, line);
            let says = match cents {
                0.0 => "0".to_string(),
                over if over > 0.0 => format!("+{over:.0}"),
                under => format!("−{:.0}", -under),
            };
            let colour = if cents == 0.0 { eclipse::TEXT } else { eclipse::SCALE };
            let kind = eclipse::Type {
                track: eclipse::FIGURES,
                ..set(11.5, 450.0, colour, TextAlign::Right)
            };
            eclipse::text(b, root, "cents", &says, (self.scale, y), 40.0, kind);
        }
        // The note, a band of light where a voice counts as in tune.
        let half = self.size.1 * 10.0 / (2.0 * REACH);
        let clear = at(LOOK.light, 0.0);
        let band = draw::linear(180.0, &[(0.0, &clear), (0.5, &at(LOOK.light, 0.2)), (1.0, &clear)]);
        let wide = g.right - g.pane;
        b.add(root, draw::rect("in tune", g.pane, self.y(0.0) - half, wide, half * 2.0, band));
        b.add(
            root,
            draw::rect("note", g.pane, self.y(0.0) - 0.5, wide, 1.0, draw::solid(&at(LOOK.pale, 0.4))),
        );
    }

    fn moving(&self, b: &mut Builder<'_>, root: NodeId) {
        let mut window = draw::frame("voice", self.levels.room.pane, self.top, self.size.0, self.size.1);
        window.clips_content = true;
        let window = b.add(root, window);
        for stream in ["sung", "played"] {
            let holder = b.add(window, draw::frame(stream, 0.0, 0.0, self.size.0, self.size.1));
            let traces = if stream == "sung" {
                vec![eclipse::trace(
                    b,
                    holder,
                    self.size,
                    None,
                    Some((draw::solid(&at("#d8d8d8", 0.62)), 1.5)),
                )]
            } else {
                self.levels.lit(b, holder, self.size, (4.8, 3.0, 1.0), 1.5)
            };
            b.controls
                .insert(holder, slotted(pitch_plot(&format!("{NS}/{stream}")), SlotRole::Trace, traces));
        }
    }
}

/// The plot of a pitch in cents from its note.
pub(crate) fn pitch_plot(stream: &str) -> Control {
    Control::new(ControlKind::Plot {
        style: PlotStyle::Line,
        x: Axis::Time { len: POINTS as _ },
        y: PlotRange::linear(-REACH, REACH),
    })
    .bound(Binding::stream(stream))
}

/// The twelve notes as caps, the raised ones between the others and higher.
struct Keys {
    radius: f64,
    /// From one of the seven to the next, and the first one's middle.
    step: f64,
    from: f64,
    /// The middles of the seven, and of the raised five.
    low: f64,
    high: f64,
}

/// Where each note is along the seven, C first.
const ALONG: [f64; 12] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 3.5, 4.0, 4.5, 5.0, 5.5, 6.0];

impl Keys {
    fn new(g: Room) -> Self {
        let (radius, step) = (g.on.pick(17.0, 22.0), g.on.pick(62.0, 78.0));
        let low = g.deck - g.on.pick(16.0, 18.0);
        Self {
            radius,
            step,
            from: g.pane + (g.right - g.pane) / 2.0 - 3.0 * step,
            low,
            high: low - g.on.pick(33.0, 42.0),
        }
    }

    fn top(&self) -> f64 {
        self.high - self.radius
    }

    fn at(&self, note: usize) -> (f64, f64) {
        let raised = ALONG[note].fract() != 0.0;
        (self.from + ALONG[note] * self.step, if raised { self.high } else { self.low })
    }

    /// The light behind each: faint where the voice may go, full where it
    /// is brought to now.
    fn lights(&self, b: &mut Builder<'_>, root: NodeId) {
        for note in 0..ALONG.len() {
            let ((x, y), r) = (self.at(note), self.radius);
            let side = r * 2.0 + 28.0;
            let holder = b.add(root, draw::frame("light", x - side / 2.0, y - side / 2.0, side, side));
            let c = side / 2.0;
            let halo = b.add(holder, soft_dot("halo", (c, c), r + 1.0, 4.6, LOOK.light, 0.95));
            let ring = b.add(holder, draw::circle("ring", c, c, r + 1.6, draw::solid(LOOK.light)));
            let shown = Control::new(ControlKind::Readout).bound(Binding::stream(format!("{NS}/key-{note}")));
            b.controls.insert(holder, slotted(shown, SlotRole::Glow, [halo, ring]));
        }
    }

    /// The caps themselves: a press puts a note on or off whatever the key
    /// says, and another gives it back to the key.
    fn caps(&self, b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
        for (note, id) in SWITCH_IDS.iter().enumerate() {
            let ((x, y), r) = (self.at(note), self.radius);
            let press = b.add(root, draw::frame(id, x - r, y - r, r * 2.0, r * 2.0));
            b.add(
                press,
                draw::circle("cap", r, r, r - 0.6, draw::radial_at(0.4, 0.225, 0.85, &LOOK.ground.cap)),
            );
            let rim = draw::linear(180.0, &[(0.0, &at(RIM, 0.34)), (0.4, &at(RIM, 0.07)), (1.0, &at(RIM, 0.03))]);
            let edge = draw::circle("rim", r, r, r - 1.2, draw::solid(LOOK.ground.hole));
            b.add(press, eclipse::outline(edge, rim, 1.0));
            let name = set(r * 0.74, 600.0, eclipse::BRIGHT, TextAlign::Center);
            eclipse::text(b, press, "name", pitch_correction::KEYS[note], (r, r - 2.5), r * 2.0, name);
            let quiet = set(r * 0.5, 500.0, LOOK.pale, TextAlign::Center);
            let value = eclipse::text(b, press, "value", "", (r, r * 1.56), r * 2.0, quiet);
            let control = Control::new(ControlKind::Button { mode: ButtonMode::Cycle })
                .bound(Binding::param(deck.own(id)))
                .formatted(ValueFormat::labels(&["", "on", "off"]));
            b.controls.insert(press, control.slot(SlotRole::Value, value.0));
        }
    }
}

fn controls(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let k = g.k;
    let [first, second, middle, fourth, fifth, side] = g.columns;
    let big = |x: f64| ((x, g.row), g.big);
    deck.knob(b, root, ("speed", "Speed", "ms"), big(first), whole());
    deck.knob(b, root, ("amount", "Amount", "%"), big(second), whole());
    deck.knob(b, root, ("humanise", "Humanise", "%"), big(fourth), whole());
    deck.knob(b, root, ("vibrato", "Vibrato kept", "%"), big(fifth), whole());
    let place = ((side + 8.0, g.row - 14.0 * k), 26.0 * k);
    deck.knob(b, root, ("output", "Output", "dB"), place, number(1, true));

    let key = (middle - 40.0 * k, g.row - 26.0 * k, 80.0 * k, 36.0 * k);
    deck.choice(b, root, ("key", "Key"), key, Face::Main, &pitch_correction::KEYS, &[], false);
    let scales = names("scale");
    let scales: Vec<&str> = scales.iter().map(String::as_str).collect();
    let scale = (middle - 74.0 * k, g.row + 20.0 * k, 148.0 * k, 28.0 * k);
    deck.choice(b, root, ("scale", "Scale"), scale, Face::Soft, &scales, &[], false);
    deck.beside(b, root, ("formant", "Formant"), 0, measured(1, true));
    deck.beside(b, root, ("mix", "Mix"), 4, measured(0, false));
}

/// The options of choice `id`, as the contract names them.
fn names(id: &str) -> Vec<String> {
    let found = pitch_correction::parameters()
        .into_iter()
        .find(|p| p.id == parameters::ParameterId::name(id));
    match found.expect("a parameter").unit {
        parameters::Unit::Choice(names) => names,
        _ => Vec::new(),
    }
}

fn footer(b: &mut Builder<'_>, deck: &mut Deck<'_>, root: NodeId) {
    let g = deck.room;
    let t = g.on.pick(1.0, 1.13);
    let bar = LOOK.footer(b, root, g.on);
    let voices = VOICES.map(|(name, _)| name);
    deck.foot_choice(b, bar, ("voice", "Voice"), (14.0, 150.0 * t), &voices);
    deck.foot_choice(b, bar, ("target", "Notes from"), (176.0 * t, 150.0 * t), &["Key", "MIDI", "Chords"]);
    deck.foot_choice(b, bar, ("latency", "Mode"), (340.0 * t, 130.0 * t), &["Playback", "Live"]);
    let hertz = ValueFormat {
        unit: Some(" Hz".into()),
        ..number(0, false)
    };
    deck.foot_value(b, bar, ("reference", "Tuned to"), (g.w - 164.0 * t, 150.0 * t), hertz);
}
