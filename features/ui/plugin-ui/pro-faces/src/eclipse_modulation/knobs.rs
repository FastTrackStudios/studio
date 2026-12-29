//! The controls in the dark: rate, depth and mix, and what the circuit has of
//! its own. A circuit's four knobs are one parameter each whatever the circuit
//! does with them, so each is drawn as what it is on the circuit picked: a
//! knob in its own unit, a number of voices, a list. One that does nothing
//! there is left out.

use modulation::EngineType;
use modulation::profiles::{ANALOG_STYLES, Circuit, Knob as Own, WAH_SHAPES};
use modulation_dsp::profiles::{Controls, Settings, rate_hz_from};
use modulation_dsp::wah::filter::WahFilter;

use super::*;
use crate::eclipse::{Form, Knob};
use crate::eclipse_menu::{Face, Icon, Row};

const OWN: [&str; 4] = [id::KNOB_A, id::KNOB_B, id::KNOB_C, id::KNOB_D];
const DRIVES: [&str; ANALOG_STYLES.len()] = ["Clean", "Fat", "Squash", "Dirt", "Crunch", "Shred", "Pump"];
const SHAPES: [&str; WAH_SHAPES.len()] = ["Classic", "Mutron", "Lowpass", "Phaser"];

/// What each drive makes of a sine, and each filter of the frequencies.
const DRIVE_SIGNS: [Icon; DRIVES.len()] = [
    Icon::Line(|u| 5.4 * sine(u)),
    Icon::Line(|u| 6.0 * (1.5 * sine(u)).tanh()),
    Icon::Line(|u| 5.8 * (2.5 * sine(u)).tanh()),
    Icon::Line(|u| 5.6 * (4.0 * sine(u)).tanh()),
    Icon::Line(|u| 5.4 * 0.5f64.mul_add((4.0 * (4.0 * sine(u)).sin()).tanh(), 0.55 * sine(u))),
    Icon::Line(|u| 5.6 * (sine(u) * if sine(u) > 0.0 { 6.0 } else { 2.0 }).tanh()),
    Icon::Line(|u| 5.6 * (8.0 * sine(u)).tanh()),
];
const SHAPE_SIGNS: [Icon; SHAPES.len()] = [
    Icon::Line(|u| 9.0 * (-(u / 0.2).powi(2)).exp() - 4.5 - 2.0 * u.max(0.0)),
    Icon::Line(|u| 10.0 * (-(u / 0.3).powi(2)).exp() - 5.0),
    Icon::Line(|u| 4.0 * (-(u / 0.16).powi(2)).exp() + 1.0 - 9.0 * u.max(0.0)),
    Icon::Line(|u| 3.0 - 8.5 * (-(u / 0.16).powi(2)).exp()),
];

fn sine(u: f64) -> f64 {
    (u * std::f64::consts::PI).sin()
}

/// How a knob is named on a circuit.
fn called(profile: &Profile, role: Character) -> &'static str {
    match role {
        Character::None => "",
        Character::Voices => "Voices",
        // The one role that is something else on every circuit.
        Character::Colour => match profile.id {
            "juno" | "vibrato_juno" => "Brightness",
            "scf" => "Pre-delay",
            "julia" => "Lag",
            "bbd" | "flanger_bbd" => "Clock",
            "tape" => "Age",
            "orbit" => "Orbit",
            _ => "Tone",
        },
        Character::Feedback => "Feedback",
        Character::Width => "Width",
        Character::Groove => "Groove",
        Character::Feel => "Feel",
        Character::Accent => "Accent",
        Character::Analog => "Drive",
        Character::Crossover => "Crossover",
        Character::Position => "Position",
        Character::Resonance => "Resonance",
        Character::Sensitivity => "Sensitivity",
        // A phaser's are notches, and are counted as those.
        Character::Stages if profile.voicing.circuit == Circuit::Phaser => "Notches",
        Character::Stages => "Stages",
        Character::Centre => "Centre",
        Character::Pattern => "Pattern",
        Character::Shape => "Shape",
    }
}

/// Whether turning it changes what is heard.
fn does_something(profile: &Profile, role: Character) -> bool {
    let vibrato = profile.voicing.wet_only;
    match role {
        Character::None => false,
        // A vibrato is one voice, the same to both sides.
        Character::Voices | Character::Width => !vibrato,
        // The clean line has no colour to give.
        Character::Colour => !matches!(
            profile.voicing.circuit,
            Circuit::Delay {
                engine: EngineType::Cubic,
                ..
            }
        ),
        Character::Feedback
        | Character::Groove
        | Character::Feel
        | Character::Accent
        | Character::Analog
        | Character::Crossover
        | Character::Position
        | Character::Resonance
        | Character::Sensitivity
        | Character::Stages
        | Character::Centre
        | Character::Pattern
        | Character::Shape => true,
    }
}

const fn in_steps(role: Character) -> bool {
    matches!(role, Character::Voices | Character::Stages | Character::Analog | Character::Shape)
}

/// What the engine makes of knob `slot` at `knob`, as it is shown.
fn shown(profile: &Profile, slot: usize, knob: f64) -> f64 {
    let mut controls = Controls::default();
    controls.knobs[slot] = knob as f32;
    let s = Settings::of(profile, &controls);
    let place = |found: Option<usize>| found.expect("one of them") as f64;
    match profile.voicing.knobs[slot].role {
        Character::None => 0.0,
        Character::Voices => s.voices as f64,
        Character::Stages => s.stages as f64,
        Character::Colour => 100.0 * s.colour,
        Character::Feedback => 100.0 * s.feedback,
        Character::Width => 100.0 * s.width,
        Character::Sensitivity => 100.0 * s.sensitivity,
        Character::Pattern => 100.0 * s.pattern,
        Character::Accent => 100.0 * s.accent,
        // How much of a pair the first of the two takes.
        Character::Groove => 50.0 + s.groove * 100.0 / 6.0,
        Character::Feel => 50.0 * s.feel,
        Character::Crossover => s.crossover_hz.unwrap_or_default(),
        Character::Centre => s.centre_hz,
        Character::Position => WahFilter::frequency(s.position),
        Character::Resonance => s.resonance,
        Character::Analog => place(ANALOG_STYLES.iter().position(|a| *a == s.analog)),
        Character::Shape => place(WAH_SHAPES.iter().position(|a| *a == s.shape)),
    }
}

/// How it reads, and its unit.
fn reads(role: Character) -> (ValueFormat, &'static str) {
    match role {
        Character::Feel => (number(0, true), "ms"),
        Character::Accent => (number(0, true), "%"),
        Character::Crossover | Character::Position | Character::Centre => (hertz(), "Hz"),
        Character::Resonance => (number(1, false), "Q"),
        Character::None | Character::Voices | Character::Stages | Character::Analog | Character::Shape => (number(0, false), ""),
        Character::Colour | Character::Feedback | Character::Width | Character::Groove | Character::Sensitivity | Character::Pattern => {
            (number(0, false), "%")
        }
    }
}

fn hertz() -> ValueFormat {
    ValueFormat {
        decimals: None,
        short: true,
        ..number(0, false)
    }
}

/// A view of a knob as this circuit has it.
fn view(sheet: &mut Sheet, profile: &Profile, slot: usize) -> String {
    let Own { role, at_noon } = profile.voicing.knobs[slot];
    let name = format!("{}_{}_{:.0}", OWN[slot], format!("{role:?}").to_lowercase(), at_noon * 1000.0);
    const STEPS: u32 = 32;
    let mut points: Vec<(f64, f64)> = Vec::new();
    for i in 0..=STEPS {
        let knob = f64::from(i) / f64::from(STEPS);
        // Whole steps lie evenly between their ends, and are rounded where
        // they are shown.
        let value = if in_steps(role) {
            let (low, noon) = (1.0, f64::from(at_noon));
            if knob < 0.5 {
                low + (noon - low) * 2.0 * knob
            } else {
                noon + (4.0 - noon) * (2.0 * knob - 1.0)
            }
        } else {
            shown(profile, slot, knob)
        };
        // A knob may stand still for a while at either end.
        match points.last() {
            Some((before, _)) if value <= before + 1.0e-4 => {
                if points.len() == 1 {
                    points[0].1 = knob;
                }
            }
            _ => points.push((value, knob)),
        }
    }
    let range = (points[0].0, points[points.len() - 1].0);
    let says: Vec<String> = points.iter().map(|(v, k)| format!("({v:.4} {k:.5})")).collect();
    once(sheet, &name, OWN[slot], &format!("@curve{{points ({})}}", says.join(" ")), range)
}

/// A view several circuits share is written once.
fn once(sheet: &mut Sheet, name: &str, param: &str, law: &str, range: (f64, f64)) -> String {
    let address = sheet.address(name);
    if sheet.views.iter().any(|v| v.address == address) {
        return address;
    }
    sheet.view(name, param, law, range)
}

/// A knob at which the engine has `value`: the middle if it is that there.
fn knob_for(profile: &Profile, slot: usize, value: usize) -> f64 {
    let has = |knob: f64| (shown(profile, slot, knob) - value as f64).abs() < 0.1;
    if has(0.5) {
        return 0.5;
    }
    let all: Vec<f64> = (0..=1000).map(|i| f64::from(i) / 1000.0).filter(|k| has(*k)).collect();
    all[all.len() / 3]
}

/// A knob in the row, its value said in the engine's own words.
struct Dial<'a> {
    address: &'a str,
    name: &'a str,
    unit: &'a str,
    at: (f64, f64),
    radius: f64,
    format: ValueFormat,
    /// What it says, if not its own value.
    says: Option<&'a str>,
}

impl Dial<'_> {
    fn draw(&self, b: &mut Builder<'_>, parent: NodeId, works: bool) -> NodeId {
        let knob = Knob {
            form: Form::Cap,
            address: self.address,
            name: self.name,
            unit: self.unit,
            at: self.at,
            radius: self.radius,
            format: self.format.clone(),
        };
        let root = if works {
            LOOK.knob(b, parent, &knob).0
        } else {
            LOOK.idle(b, parent, &knob)
        };
        if let Some(address) = self.says {
            let control = b.controls.get_mut(&root).expect("a knob");
            let value = control.slots.iter().find(|s| s.role == SlotRole::Value).map(|s| s.node);
            control.slots.retain(|s| !matches!(s.role, SlotRole::Value | SlotRole::Unit));
            says(b, NodeId(value.expect("it says its value")), address, self.format.clone());
        }
        root
    }
}

fn show_if(b: &mut Builder<'_>, control: NodeId, when: Condition) {
    b.controls.get_mut(&control).expect("a control").show_if = Some(when);
}

pub(super) fn knobs(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let x = |at: f64| at * g.right;
    // The rate: as often as it says, or as long as a note.
    let rate = sheet.address(id::RATE);
    // Close enough together for two decimals.
    let points = (0..=100)
        .map(|i| f64::from(i) / 100.0)
        .map(|knob| (f64::from(rate_hz_from(knob as f32)), knob));
    let points: Vec<String> = points.map(|(hz, knob)| format!("({hz:.5} {knob})")).collect();
    let ends = (f64::from(rate_hz_from(0.0)), f64::from(rate_hz_from(1.0)));
    let hz = sheet.view("rate_hz", id::RATE, &format!("@curve{{points ({})}}", points.join(" ")), ends);
    let note = sheet.address(id::RATE_NOTE);
    let place = (x(0.088), g.row);
    let dial = Dial {
        address: &rate,
        name: "Rate",
        unit: "Hz",
        at: place,
        radius: g.big,
        format: number(2, false),
        says: Some(&hz),
    };
    let still = shown_while(b, g, root, "no rate", picked(&STILL));
    dial.draw(b, still, false);
    let moving = shown_while(b, g, root, "rate", picked(&STILL).negated());
    let free = dial.draw(b, moving, true);
    show_if(b, free, Condition::on(SYNC).negated());
    let held = Dial {
        address: &note,
        unit: "note",
        format: ValueFormat::labels(&effect_face::NOTES),
        says: None,
        ..dial
    }
    .draw(b, moving, true);
    show_if(b, held, Condition::on(SYNC));
    let word = (x(0.088) + g.big * 0.8 + 5.0, g.row - g.big - 7.0 * g.k, 34.0, 20.0);
    LOOK.word(b, moving, "Sync", SYNC, word);

    let depth = sheet.address(id::DEPTH);
    let mix = sheet.address(id::MIX);
    let dial = Dial {
        address: &depth,
        name: "Depth",
        unit: "%",
        at: (x(0.226), g.row),
        radius: g.big,
        format: number(0, false),
        says: None,
    };
    dial.draw(b, root, true);
    let dial = Dial {
        address: &mix,
        name: "Mix",
        at: (x(0.905), g.row + 9.0 * g.k),
        radius: 30.0 * g.k,
        ..dial
    };
    let wet: Vec<&str> = circuits().filter(|p| p.voicing.wet_only).map(|p| p.id).collect();
    let none = shown_while(b, g, root, "no mix", picked(&wet));
    dial.draw(b, none, false);
    let there = shown_while(b, g, root, "mix", picked(&wet).negated());
    dial.draw(b, there, true);

    own(b, g, sheet, root);
    steps(b, g, sheet, root);
    lists(b, g, sheet, root, above);
}

/// What is alike on several circuits, drawn once, each with its circuits.
type Alike<T> = Vec<(T, Vec<&'static str>)>;

fn gather<T: PartialEq>(all: &mut Alike<T>, what: T, profile: &'static str) {
    match all.iter_mut().find(|(other, _)| *other == what) {
        Some((_, profiles)) => profiles.push(profile),
        None => all.push((what, vec![profile])),
    }
}

/// The knobs that turn, as each circuit has them.
fn own(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId) {
    #[derive(PartialEq)]
    struct Turned {
        slot: usize,
        at: f64,
        name: &'static str,
        role: Character,
        view: String,
        /// It goes either way from its middle, or does nothing below it.
        from_the_middle: bool,
    }
    let mut all: Alike<Turned> = Vec::new();
    for profile in circuits() {
        let turns: Vec<(usize, Character)> = (profile.voicing.knobs.iter().enumerate())
            .map(|(slot, knob)| (slot, knob.role))
            .filter(|(_, role)| does_something(profile, *role) && !in_steps(*role))
            .collect();
        let columns: &[f64] = match turns.len() {
            3 => &[0.548, 0.662, 0.776],
            2 => &[0.585, 0.735],
            _ => &[0.662],
        };
        for ((slot, role), at) in turns.into_iter().zip(columns) {
            let turned = Turned {
                slot,
                at: *at,
                name: called(profile, role),
                role,
                view: view(sheet, profile, slot),
                from_the_middle: matches!(role, Character::Groove | Character::Feel | Character::Accent)
                    || shown(profile, slot, 0.0) == shown(profile, slot, 0.5),
            };
            gather(&mut all, turned, profile.id);
        }
    }
    for (turned, profiles) in all {
        let (format, unit) = reads(turned.role);
        let address = sheet.address(OWN[turned.slot]);
        let dial = Dial {
            address: &address,
            name: turned.name,
            unit,
            at: (turned.at * g.right, g.row + 9.0 * g.k),
            radius: 30.0 * g.k,
            format,
            says: Some(&turned.view),
        };
        let holder = shown_while(b, g, root, turned.name, picked(&profiles));
        let made = dial.draw(b, holder, true);
        if turned.from_the_middle {
            b.controls.get_mut(&made).expect("a knob").arc_from = Some(50.0);
        }
        if turned.role == Character::Feel {
            // There is only a beat to be ahead of when a note times it.
            show_if(b, made, Condition::on(SYNC));
            let idle = dial.draw(b, holder, false);
            show_if(b, idle, Condition::on(SYNC).negated());
        }
    }
}

/// Where the circuit's button is, and what stands under it.
pub(super) fn middle(g: Room) -> (f64, f64, f64, f64) {
    let w = g.on.pick(164.0, 190.0);
    (0.388 * g.right - w / 2.0, g.row - 32.0 * g.k, w, 36.0 * g.k)
}

/// The top of row `row` under the button, of `rows`.
fn under(g: Room, row: usize, rows: usize) -> f64 {
    let first = if rows > 1 { 12.0 } else { 18.0 };
    g.row + (first + 27.0 * row as f64) * g.k
}

/// The knobs in steps of a circuit: `(knob, role)`, one under the other.
fn stepped(profile: &Profile) -> Vec<(usize, Character)> {
    let all = profile.voicing.knobs.iter().enumerate().map(|(slot, knob)| (slot, knob.role));
    all.filter(|(_, role)| in_steps(*role) && does_something(profile, *role)).collect()
}

/// A row of steps as it stands on some circuits.
#[derive(PartialEq)]
struct Steps {
    slot: usize,
    /// Which of how many rows under the button.
    row: (usize, usize),
    name: &'static str,
    view: String,
    /// The knob at each step, in thousandths.
    values: [u32; 4],
}

/// How many voices, or stages: one to four.
fn steps(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId) {
    let mut all: Alike<Steps> = Vec::new();
    for profile in circuits() {
        let rows = stepped(profile);
        for (row, (slot, role)) in rows.iter().enumerate() {
            if matches!(role, Character::Voices | Character::Stages) {
                let values = [1, 2, 3, 4].map(|n| (knob_for(profile, *slot, n) * 1000.0).round() as u32);
                let what = Steps {
                    slot: *slot,
                    row: (row, rows.len()),
                    name: called(profile, *role),
                    view: view(sheet, profile, *slot),
                    values,
                };
                gather(&mut all, what, profile.id);
            }
        }
    }
    let (left, _, w, _) = middle(g);
    for (steps, profiles) in all {
        let Steps {
            slot,
            row: (row, rows),
            name,
            view,
            values,
        } = steps;
        let holder = shown_while(b, g, root, name, picked(&profiles));
        let (y, cell, tall) = (under(g, row, rows), 22.0 * g.k, 24.0 * g.k);
        let size = 12.0 * g.on.pick(1.0, 1.1);
        let t = quiet(size, eclipse::DIM, TextAlign::Left);
        eclipse::text(b, holder, "name", name, (left + 12.0 * g.k, y + tall / 2.0), 70.0, t);
        for (i, value) in values.iter().enumerate() {
            let at = (left + w - (4.0 - i as f64) * cell - 6.0 * g.k, y, cell, tall);
            for lit in [false, true] {
                let commands = vec![set_to(sheet.address(OWN[slot]), f64::from(*value) / 10.0)];
                let tab = LOOK.tab(b, holder, &format!("{}", i + 1), at, (size, lit), commands);
                let here = Condition::any_of(view.clone(), &[(i + 1) as f64]);
                show_if(b, tab, if lit { here } else { here.negated() });
            }
        }
    }
}

/// A tremolo's drive and a wah's shape: a list each.
fn lists(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId, above: Above) {
    let mut all: Alike<(usize, usize, usize, Character, usize)> = Vec::new();
    for profile in circuits() {
        let rows = stepped(profile);
        for (row, (slot, role)) in rows.iter().enumerate() {
            if matches!(role, Character::Analog | Character::Shape) {
                let noon = shown(profile, *slot, 0.5) as usize;
                gather(&mut all, (*slot, row, rows.len(), *role, noon), profile.id);
            }
        }
    }
    let (left, _, w, _) = middle(g);
    for ((slot, row, rows, role, noon), profiles) in all {
        let (names, signs): (&[&str], &[Icon]) = if role == Character::Analog {
            (&DRIVES, &DRIVE_SIGNS)
        } else {
            (&SHAPES, &SHAPE_SIGNS)
        };
        let profile = circuit(place(profiles[0]) as usize);
        let name = called(profile, role);
        let id = OWN[slot];
        let at: Vec<f64> = (0..names.len()).map(|n| knob_for(profile, slot, n)).collect();
        // In the middle a knob is what the circuit rests at; anywhere else
        // the choices lie evenly along it.
        let each = 1.0 / names.len() as f64;
        let law = format!("@linear{{slope {each:.8}, at {:.8}}}", each / 2.0);
        let turned = once(
            sheet,
            &format!("{id}_{}ths", names.len()),
            id,
            &law,
            (-0.5, names.len() as f64 - 0.5),
        );
        let table: Vec<String> = at.iter().map(|k| format!("{k:.4}")).collect();
        let resting = once(
            sheet,
            &format!("{id}_{}_{noon}", name.to_lowercase()),
            id,
            &format!("@table{{values ({})}}", table.join(" ")),
            (0.0, names.len() as f64 - 1.0),
        );
        let exact = once(sheet, &format!("{id}_thousandths"), id, "@linear{slope 0.001, at 0}", (0.0, 1000.0));
        let rows_of = names.iter().zip(signs).zip(&at).enumerate().map(|(i, ((name, sign), knob))| Row {
            commands: vec![set_to(sheet.address(id), knob * 100.0)],
            ..Row::option(name, &resting, i as f64).with(*sign)
        });
        let list = LOOK.menu(b, above, name, 150.0, rows_of.collect(), None);
        let holder = shown_while(b, g, root, name, picked(&profiles));
        let middle = Condition::any_of(exact, &[500.0]);
        for (address, when) in [(&resting, middle.clone()), (&turned, middle.negated())] {
            let place = (left, under(g, row, rows), w, 28.0 * g.k);
            let holder = shown_while(b, g, holder, name, when);
            LOOK.choice(b, holder, name, address, place, Face::Soft, signs, (list, names));
        }
    }
}
