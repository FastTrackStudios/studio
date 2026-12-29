//! The movement over the window: its scale, its lines, the light that runs
//! along them, and what the hand takes.

use frame::surface::proto::{Chord, DragMode, DragRule, HandleAxis, Interact, WheelRule};
use modulation_dsp::picture::{Picture, Scale};
use modulation_dsp::profiles::{Clock, Controls};

use super::*;

/// How long the light's tail is, points.
const TAIL: f64 = 140.0;
/// Where the newest of what a wah just did is, from the right side.
const EDGE: f64 = 46.0;
/// A note further each time a hand has gone this far across the plot.
const NOTE_EVERY: f64 = 0.025;
fn picture(profile: &Profile, change: impl FnOnce(&mut Controls)) -> Picture {
    let mut controls = Controls {
        rate: modulation_dsp::profiles::rate_knob_from(profile.voicing.rate_hz),
        depth: profile.voicing.depth,
        mix: profile.voicing.mix,
        ..Controls::default()
    };
    change(&mut controls);
    Picture::of(profile, &controls, 120.0)
}

/// A scale, the circuits it is for, and when they have it: always, or with
/// their first knob from here up (or below).
type Scaled = (Scale, Vec<&'static str>, Option<(f32, bool)>);

/// Each scale there is. Two choruses' knob moves their delay so far that they
/// take a larger one.
fn scales() -> Vec<Scaled> {
    let mut all: Vec<Scaled> = Vec::new();
    for profile in circuits() {
        let turned = |knob: f32| picture(profile, |c| c.knobs[0] = knob).scale;
        let steps: Vec<f32> = (0..=100).map(|i| i as f32 / 100.0).collect();
        let changes = steps.windows(2).find(|w| turned(w[0]) != turned(w[1])).map(|w| w[1]);
        let mut say = |scale: Scale, when: Option<(f32, bool)>| match all.iter_mut().find(|(s, _, w)| *s == scale && *w == when) {
            Some((_, profiles, _)) => profiles.push(profile.id),
            None => all.push((scale, vec![profile.id], when)),
        };
        match changes {
            Some(at) => {
                say(turned(0.0), Some((at, false)));
                say(turned(1.0), Some((at, true)));
            }
            None => say(turned(0.5), None),
        }
    }
    all
}

/// The lines of a scale: value and name; the strong one, where nothing
/// happens; and its unit.
fn lines(scale: Scale) -> (Vec<(f64, String)>, f64, &'static str) {
    match scale {
        Scale::Milliseconds(top) => {
            let step = match top {
                t if t <= 5.0 => 1.0,
                t if t <= 8.0 => 2.0,
                t if t <= 16.0 => 4.0,
                t if t <= 24.0 => 5.0,
                _ => 10.0,
            };
            let count = (top / step).floor() as u32;
            let values = (0..=count).map(|i| f64::from(i) * step);
            (values.map(|ms| (ms, format!("{ms:.0}"))).collect(), f64::NAN, "ms")
        }
        Scale::Cents(_) => {
            let named = |cents: f64| match cents {
                c if c > 0.0 => format!("+{c:.0}"),
                c if c < 0.0 => format!("−{:.0}", -c),
                _ => "0".into(),
            };
            let values = [-100.0, -50.0, 0.0, 50.0, 100.0];
            (values.map(|cents| (cents, named(cents))).into(), 0.0, "cents")
        }
        Scale::Gain => {
            let of = |db: f64| (10.0_f64.powf(db / 20.0), format!("−{:.0}", -db));
            let mut values = vec![(1.0, "0".into())];
            values.extend([-3.0, -6.0, -12.0, -24.0].map(of));
            values.push((0.0, "−∞".into()));
            (values, 1.0, "dB")
        }
        Scale::Hertz(low, high) => {
            let values = [100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10_000.0];
            let named = |hz: f64| {
                if hz < 1000.0 {
                    format!("{hz:.0}")
                } else {
                    format!("{:.0}k", hz / 1000.0)
                }
            };
            let there = values.into_iter().filter(|hz| *hz >= low * 1.2 && *hz < high * 0.9);
            (there.map(|hz| (hz, named(hz))).collect(), f64::NAN, "Hz")
        }
    }
}

/// What moves up: a line for each of the scale's values, with its name at the
/// right.
pub(super) fn scale(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, root: NodeId) {
    // Fine enough for a condition to tell where a knob stands.
    let knob = sheet.view("knoba_thousandths", id::KNOB_A, "@linear{slope 0.001, at 0}", (0.0, 1000.0));
    for (scale, profiles, when) in scales() {
        let mut holder = shown_while(b, g, root, "scale", picked(&profiles));
        if let Some((from, there)) = when {
            let over = Condition {
                at_least: f64::from(from) * 1000.0 - 5.0,
                ..Condition::on(knob.clone())
            };
            holder = shown_while(b, g, holder, "scale", if there { over } else { over.negated() });
        }
        let (values, strong, unit) = lines(scale);
        for (value, name) in values {
            let y = g.foot - scale.height(value) * g.tall();
            let alpha = if value == strong { 0.24 } else { 0.055 };
            b.add(holder, draw::rect("line", 0.0, y - 0.5, g.right, 1.0, hair(alpha)));
            if y > g.head + 18.0 {
                let t = eclipse::Type {
                    track: eclipse::FIGURES,
                    ..quiet(11.5, eclipse::SCALE, TextAlign::Right)
                };
                eclipse::text(b, holder, "value", &name, (g.names(), y), 40.0, t);
            }
        }
        let t = quiet(11.5, eclipse::DIM, TextAlign::Right);
        eclipse::text(b, holder, "unit", unit, (g.names(), g.foot + 17.0), 40.0, t);
    }
}

/// How long a tail is and where the newest is, of a window `w` wide.
pub(super) fn live(w: f64) -> (f64, f64) {
    (TAIL / w, 1.0 - EDGE / w)
}

/// The picture in the window from `x`, `w` wide.
pub(super) fn plot(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, reads: &Reads, parent: NodeId, (x, w): (f64, f64)) {
    let mut window = draw::frame("motion", x, g.head, w, g.deck + 22.0 - g.head);
    window.clips_content = true;
    let window = b.add(parent, window);
    time(b, g, sheet, window, w);
    let size = (w, g.tall());
    let plot = b.add(window, draw::frame("plot", 0.0, g.top - g.head, size.0, size.1));
    let inputs = reads.motion(g.pane);
    movement(
        b,
        plot,
        &Plot {
            provider: "modulation.motion",
            inputs: &inputs,
            size,
        },
    );
    let live = reads.now(live(w), g.pane);
    heard(b, g, plot, &live, size);
    lights(b, plot, &live, size);
    rest(b, g, sheet, plot, &inputs, size);
    crest(b, g, sheet, plot, size);
}

/// Time across: seconds, as many of them apart as leaves room for their
/// names, or the song's beats when a note value times it.
fn time(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, window: NodeId, w: f64) {
    const STEPS: [f64; 6] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0];
    /// No more names than this.
    const MOST: f64 = 7.0;
    let tall = g.foot - g.head + 8.0;
    let line = |b: &mut Builder<'_>, parent: NodeId, x: f64, alpha: f64| b.add(parent, draw::rect("line", x, 0.0, 1.0, tall, hair(alpha)));
    let name = |b: &mut Builder<'_>, parent: NodeId, text: &str, x: f64, colour: &str| {
        let t = quiet(11.5, colour, TextAlign::Center);
        eclipse::text(b, parent, "time", text, (x, g.foot - g.head + 17.0), 50.0, t)
    };

    let moving = shown_while(b, g, window, "time", picked(&STILL).negated());
    let free = shown_while(b, g, moving, "seconds", Condition::on(SYNC).negated());
    let windows = windows_a_second(sheet);
    let at_least = |least: f64| Condition {
        at_least: least,
        ..Condition::on(windows.clone())
    };
    for (i, step) in STEPS.iter().enumerate() {
        let mut holder = shown_while(
            b,
            g,
            free,
            "steps",
            if i == 0 {
                at_least(0.0)
            } else {
                at_least(1.0 / (MOST * STEPS[i - 1])).negated()
            },
        );
        if i + 1 < STEPS.len() {
            // The next larger is taken while this one leaves too little room.
            holder = shown_while(b, g, holder, "steps", at_least(1.0 / (MOST * step)));
        }
        for n in 1..=MOST as u32 {
            let seconds = step * f64::from(n);
            let mut mark = draw::frame("mark", 0.0, 0.0, 0.0, tall);
            moves(&mut mark, Target::X, format!("param({windows}) * {seconds}"), (0.0, w));
            let mark = b.add(holder, mark);
            only_while(b, mark, at_least(0.97 / seconds).negated());
            line(b, mark, 0.0, 0.06);
            let text = format!("{seconds:.1}");
            let text = text.strip_suffix(".0").unwrap_or(&text);
            name(b, mark, &format!("{text} s"), 0.0, eclipse::DIM);
        }
    }

    let synced = shown_while(b, g, moving, "bars", Condition::on(SYNC));
    let notes = sheet.address(id::RATE_NOTE);
    let bars_of = |note: u32| synced_picture(&PROFILES[0], note).window.bars.expect("a note times it");
    for bars in [1, 2, 3, 4] {
        let with: Vec<f64> = (0..modulation::NOTE_VALUES)
            .filter(|n| bars_of(*n) == bars)
            .map(f64::from)
            .collect();
        let holder = shown_while(b, g, synced, "bars", Condition::any_of(notes.clone(), &with));
        for beat in 0..bars * 4 {
            let (bar, beat_in) = (beat / 4 + 1, beat % 4);
            let x = f64::from(beat) / f64::from(bars * 4) * w;
            line(b, holder, x, if beat_in == 0 { 0.14 } else { 0.06 });
            let (text, colour) = if beat_in == 0 {
                (format!("{bar}"), eclipse::NAME)
            } else {
                (format!("{bar}.{}", beat_in + 1), eclipse::DIM)
            };
            name(b, holder, &text, if beat == 0 { 12.0 } else { x }, colour);
        }
    }
}

fn synced_picture(profile: &Profile, note: u32) -> Picture {
    picture(profile, |c| c.clock = Clock::to_note(f64::from(note)))
}

/// A view of how much of the free window a second is, by the rate.
fn windows_a_second(sheet: &mut Sheet) -> String {
    let address = sheet.address("windows_a_second");
    if sheet.views.iter().any(|view| view.address == address) {
        return address;
    }
    let of = |knob: f64| {
        let picture = picture(&PROFILES[0], |c| c.rate = knob as f32);
        picture.rate_hz / picture.window.cycles
    };
    let points: Vec<String> = (0..=60)
        .map(|i| f64::from(i) / 60.0)
        .map(|knob| format!("({:.5} {knob:.5})", of(knob)))
        .collect();
    let law = format!("@curve{{points ({})}}", points.join(" "));
    sheet.view("windows_a_second", id::RATE, &law, (of(0.0), of(1.0)))
}

/// Every line, what hangs between them or under them, and their light.
fn movement(b: &mut Builder<'_>, plot: NodeId, of: &Plot<'_>) {
    for n in 1..=LINES / 2 {
        let veil = of.body(b, plot, &format!("veil_{n}"), draw::solid(&at(LOOK.light, 0.085)));
        // As much of it as there is of the effect.
        if let Some(n) = b.scene.node_mut(veil) {
            moves(n, Target::Opacity, format!("norm({NS}/{})", id::MIX), (0.3, 1.0));
        }
    }
    for (series, colour) in [("under_1", LOOK.light), ("under_2", LOOK.pale)] {
        of.body(b, plot, series, eclipse::vertical(&at(colour, 0.25), &at(colour, 0.02)));
    }
    of.body(b, plot, "band", draw::solid(&at(LOOK.light, 0.17)));
    for line in 0..LINES {
        let (n, colour) = (line + 1, colour(line));
        of.line(b, plot, &format!("high_{n}"), None, (draw::solid(&at(colour, 0.2)), 1.0));
        of.line(b, plot, &format!("teeth_{n}"), None, (draw::solid(&at(colour, 0.42)), 1.2));
    }
    for line in 0..LINES {
        let colour = colour(line);
        let core = (draw::solid(&at(colour, 0.7)), 1.7);
        of.line(b, plot, &format!("line_{}", line + 1), Some(((4.5, 3.6, 0.5), colour)), core);
    }
}

/// What a wah that follows the playing just did, running away to the left.
fn heard(b: &mut Builder<'_>, g: Room, plot: NodeId, inputs: &[CurveInput], size: (f64, f64)) {
    let holder = shown_while(b, g, plot, "heard", picked(&STILL));
    let of = Plot {
        provider: "modulation.now",
        inputs,
        size,
    };
    let edge = 1.0 - EDGE / size.0;
    of.body(b, holder, "heard_under", draw::solid(&at(LOOK.light, 0.1)));
    of.body(b, holder, "heard_band", draw::solid(&at(LOOK.light, 0.16)));
    let runs = |colour: &str, from: f64| draw::linear(90.0, &[(0.0, &at(colour, from)), (0.65 * edge, &at(colour, 0.8)), (edge, colour)]);
    let line = of.holder(b, holder, "heard");
    let mut traces = eclipse::lit_traces(b, line, size, (5.0, 3.6, 0.55), 2.0, |alpha| {
        draw::linear(90.0, &[(0.0, &at(LOOK.light, alpha * 0.15)), (edge, &at(LOOK.light, alpha))])
    });
    traces.push(eclipse::trace(b, line, size, None, Some((runs(LOOK.pale, 0.25), 2.0))));
    b.controls
        .insert(line, traced(curve(of.provider, inputs.to_vec(), "heard"), traces));
    bead(b, holder, LOOK.light, 3.6, |n| {
        n.transform.tx = edge * size.0;
        moves(n, Target::Y, fed("now", 0), (size.1, 0.0));
        moves(n, Target::Opacity, format!("step(0, {})", fed("now", 0)), (0.0, 1.0));
    });
}

/// The light that runs along: a tail that fades, and a bright point where the
/// sound is now. A free window is between whole cycles, so there are two that
/// take turns.
fn lights(b: &mut Builder<'_>, plot: NodeId, inputs: &[CurveInput], size: (f64, f64)) {
    let tail = (TAIL, size.1);
    let of = Plot {
        provider: "modulation.now",
        inputs,
        size: tail,
    };
    let fades = |alpha: f64| {
        let white = |a: f64| at(eclipse::WHITE, a * alpha);
        draw::linear(90.0, &[(0.0, &white(0.0)), (0.6, &white(0.35)), (1.0, &white(0.95))])
    };
    for light in 0..2 {
        for line in 0..LINES {
            let shines = format!("{} * {}", fed("light", light * 2 + 1), fed("loud", line));
            let mut holder = draw::frame("tail", -TAIL, 0.0, tail.0, tail.1);
            holder.opacity = 0.0;
            moves(&mut holder, Target::X, fed("light", light * 2), (0.0, size.0));
            // It only decorates: the light it is behind says where the sound is.
            let trails = format!("{shines} * (1 - or(param({}), 0))", effect_face::host::LESS_MOTION);
            moves(&mut holder, Target::Opacity, trails, (0.0, 1.0));
            let holder = b.add(plot, holder);
            of.line(b, holder, &format!("tail_{}_{}", light + 1, line + 1), None, (fades(1.0), 2.4));
            bead(b, plot, colour(line), 3.5, |n| {
                moves(n, Target::X, fed("light", light * 2), (0.0, size.0));
                moves(n, Target::Y, fed("now", line), (size.1, 0.0));
                moves(n, Target::Opacity, shines, (0.0, 1.0));
            });
        }
    }
}

/// The ring the hand takes, its middle where `x` and `y` put it in `parent`:
/// `y` is how high it is on the plot, which the panel sees to
/// (`effect_panel::modulation::Ring`).
fn grip(
    b: &mut Builder<'_>,
    g: Room,
    (parent, size): (NodeId, (f64, f64)),
    name: &str,
    x: Option<(String, Axis)>,
    y: &str,
    wheel: (String, f64),
) {
    let side = g.on.pick(36.0, 56.0);
    let ring = b.add(parent, draw::frame(name, (size.0 - side) / 2.0, (size.1 - side) / 2.0, side, side));
    let drawn = LOOK.handle(b, ring, g.on, side, "", LOOK.light);
    if let Some(n) = b.scene.node_mut(drawn.picked) {
        n.visible = false;
    }
    let mode = if x.is_some() { DragMode::Free } else { DragMode::YOnly };
    let (x, x_axis) = x.map_or((None, Axis::Linear { min: 0.0, max: 1.0 }), |(address, axis)| (Some(address), axis));
    let control = Control::new(ControlKind::Handle {
        x: x.map(Binding::param),
        y: Some(Binding::param(y)),
        wheel: None,
        x_map: HandleAxis::new(x_axis),
        y_map: HandleAxis::new(Axis::Linear { min: 0.0, max: 1.0 }),
    })
    .interacting(Interact {
        drag: vec![DragRule {
            chord: Chord::NONE,
            mode,
            when: None,
        }],
        wheel: vec![WheelRule {
            chord: Chord::NONE,
            target: ParamAddr::new(wheel.0),
            step: wheel.1,
            when: None,
        }],
        ..Interact::default()
    });
    b.controls.insert(ring, control);
}

/// The crest: up (on a tremolo, down) for deeper, right for slower.
fn crest(b: &mut Builder<'_>, g: Room, sheet: &mut Sheet, plot: NodeId, size: (f64, f64)) {
    let rate = sheet.address(id::RATE);
    let kinds: [(&str, Condition); 2] = [
        ("Depth and rate", one_of(&["chorus", "flanger", "phaser", "vibrato", "tremolo"])),
        ("Pattern and rate", picked(&["wah_pattern"])),
    ];
    for (name, when) in kinds {
        let here = shown_while(b, g, plot, "crest", when.clone());
        let free = shown_while(b, g, here, "free", Condition::on(SYNC).negated());
        // A handle travels over all of what it's in: that has to be the plot.
        let over = b.add(free, draw::frame("over the plot", 0.0, 0.0, size.0, size.1));
        // Where the picture's window has its crest, by the rate.
        let at = |knob: f64| picture(&PROFILES[0], |c| c.rate = knob as f32).window.crest;
        let (slowest, fastest) = (at(0.0), at(1.0));
        let across = Axis::Linear {
            min: slowest / (slowest - fastest),
            max: (slowest - 1.0) / (slowest - fastest),
        };
        grip(
            b,
            g,
            (over, size),
            name,
            Some((rate.clone(), across)),
            CREST_AT,
            (rate.clone(), 0.01),
        );

        // Timed by a note, the crest is somewhere else for each: the box is
        // as wide as all the notes are apart, and stands so that the one
        // picked is on the crest.
        let synced = shown_while(b, g, here, "synced", Condition::on(SYNC));
        let notes = f64::from(modulation::NOTE_VALUES - 1);
        let wide = (NOTE_EVERY * notes * size.0, size.1);
        for (crests, profiles) in synced_crests(&when) {
            let stands = |note: usize| crests[note] - (0.5 - note as f64 / notes) * NOTE_EVERY * notes;
            let values: Vec<String> = (0..crests.len()).map(|n| format!("{:.5}", stands(n))).collect();
            let name_of = format!("crest_{}", profiles[0]);
            let address = sheet.address(&name_of);
            if !sheet.views.iter().any(|v| v.address == address) {
                let law = format!("@lookup{{values ({})}}", values.join(" "));
                sheet.view(&name_of, id::RATE_NOTE, &law, (0.0, 1.0));
            }
            let own = shown_while(b, g, synced, "crest", picked(&profiles));
            // Moved by a motion, not by a curve's marker: only then is the ring
            // taken where it's seen.
            let mut carrier = draw::frame("carrier", -wide.0 / 2.0, 0.0, wide.0, wide.1);
            moves(&mut carrier, Target::X, format!("param({address})"), (0.0, size.0));
            let carrier = b.add(own, carrier);
            let note = sheet.address(id::RATE_NOTE);
            let slower = Axis::Linear { min: notes, max: 0.0 };
            grip(
                b,
                g,
                (carrier, wide),
                name,
                Some((note.clone(), slower)),
                CREST_AT,
                (note, 1.0 / notes),
            );
        }
    }
}

/// Where the crest is for every note, and the circuits of `when` that have
/// it there.
fn synced_crests(when: &Condition) -> Vec<(Vec<f64>, Vec<&'static str>)> {
    let mut all: Vec<(Vec<f64>, Vec<&'static str>)> = Vec::new();
    for (_, profile) in circuits().enumerate().filter(|(at, _)| when.test(*at as f64)) {
        let crests: Vec<f64> = (0..modulation::NOTE_VALUES)
            .map(|note| synced_picture(profile, note).window.crest)
            .collect();
        let same = |other: &[f64]| other.iter().zip(&crests).all(|(a, b)| (a - b).abs() < 0.004);
        match all.iter_mut().find(|(other, _)| same(other)) {
            Some((_, profiles)) => profiles.push(profile.id),
            None => all.push((crests, vec![profile.id])),
        }
    }
    all
}

/// Where a wah stands with nothing played: a dashed line, and its handle at
/// the left.
fn rest(b: &mut Builder<'_>, g: Room, sheet: &Sheet, plot: NodeId, inputs: &[CurveInput], size: (f64, f64)) {
    let holder = shown_while(b, g, plot, "place", one_of(&["wah"]));
    let of = Plot {
        provider: "modulation.motion",
        inputs,
        size,
    };
    let line = of.line(b, holder, "rest", None, (draw::solid(&at(LOOK.pale, 0.55)), 1.2));
    let dashed: Vec<NodeId> = b.scene.node(line).map(|n| n.children.clone()).unwrap_or_default();
    for id in dashed {
        if let Some(n) = b.scene.node_mut(id) {
            n.stroke.dash_pattern = vec![5.0, 5.0];
        }
    }
    let left = (68.0, size.1);
    let beside = b.add(holder, draw::frame("at the left", 0.0, 0.0, left.0, left.1));
    grip(b, g, (beside, left), "Rests at", None, REST_AT, (sheet.address(id::KNOB_A), 0.01));
}
