//! The automation writer ([`automation_writing::Writer`]): every hand's
//! touch goes through the modes' state machine ([`automation_writing::next`]);
//! what it says to do is either for the engine (hold a value, trim, glide
//! back, set the control: [`Written::Engine`]) or for the document: a
//! finished pass becomes **one** `automation.write_points` (one undo step),
//! its values thinned in the parameter's space (`edits::thinned`), with a point
//! at each edge so the curve outside the pass is as it was
//! ([`Written::Action`]).
//!
//! It holds a copy of the automation it writes into ([`AutomationWriter::follow`]):
//! the envelopes (armed or not, their values before the pass) and the mode
//! in force for each. Values are timestamped by whoever hears them (the
//! engine, where they were heard, latency compensated).

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use automation::{Automation, AutomationAction, Envelope, Mode, edits};
use automation_writing::{Context, Effect, Event, OnStop, Phase, Refused, Touch, Transport, UnderWay, Writer, Writing, next};
use curve::{Point, Shape};
use parameters::Address;

/// How long a hand sends nothing before its value counts as held, seconds.
const STILL: f64 = 0.2;
/// How long the step from a held value to the next one takes, seconds.
const STEP: f64 = 0.005;
/// How far a thinned pass may stray where the parameter isn't a gain, along
/// its range: a five hundredth, under what a knob shows.
const THINNED: f64 = 0.002;

/// What the writer has for others to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// For the engine: hold, trim, release or set the parameter's control.
    Engine { address: Address, effect: Effect },
    /// For the document: one finished pass (or a punch) on the control at
    /// `address`, one undo step. Its envelope's number is the one it has
    /// here: another envelope may have it in the document by now.
    Action { address: Address, action: AutomationAction },
}

/// One parameter's touch and pass.
#[derive(Debug, Clone, Default)]
struct Open {
    phase: Phase,
    /// Which pass is being recorded.
    number: u64,
    /// The pass being recorded: (time, value) in order.
    pass: Option<Vec<(f64, f64)>>,
    /// Where it was, before the pass: what the edges are pinned to.
    before: Option<Envelope>,
    last: Option<f64>,
    /// When the pass's touch was released, if it glides back (touch).
    returning: Option<f64>,
}

#[derive(Debug, Default)]
struct Inner {
    settings: Writing,
    automation: Automation,
    modes: BTreeMap<Address, Mode>,
    override_mode: Option<Mode>,
    playing: bool,
    touches: BTreeMap<Touch, Address>,
    /// The touches of sources with no touch sense: each one's touch and the
    /// time of its last value, on the clock that always runs.
    untouched: BTreeMap<Address, (Touch, f64)>,
    open: BTreeMap<Address, Open>,
    next_touch: u64,
    passes: u64,
    out: Vec<Written>,
}

/// The writer.
#[derive(Debug, Default)]
pub struct AutomationWriter {
    inner: Mutex<Inner>,
}

impl AutomationWriter {
    pub fn new(settings: Writing) -> AutomationWriter {
        AutomationWriter {
            inner: Mutex::new(Inner {
                settings,
                ..Inner::default()
            }),
        }
    }

    /// The automation it writes into, and the mode in force for each
    /// envelope's parameter (its track's).
    pub fn follow(&self, automation: Automation, modes: impl IntoIterator<Item = (Address, Mode)>) {
        let mut inner = self.lock();
        inner.automation = automation;
        inner.modes = modes.into_iter().collect();
    }

    /// One person's override of every mode (REAPER's global override), or none.
    pub fn set_override(&self, mode: Option<Mode>) {
        let mut inner = self.lock();
        if inner.override_mode != mode {
            inner.override_mode = mode;
            let addresses: Vec<Address> = inner.open.keys().cloned().collect();
            for address in addresses {
                inner.step(&address, Event::ModeChanged, f64::NAN);
            }
        }
    }

    /// Released latch previews which still hold a value, for the punch menu.
    pub fn previews(&self) -> Vec<Address> {
        self.lock()
            .open
            .iter()
            .filter(|(_, open)| matches!(open.phase, Phase::Previewing { .. }))
            .map(|(address, _)| address.clone())
            .collect()
    }

    /// What's ridden now, in `seen` as it was last asked: only what's new of
    /// each pass is added, so it can be asked every frame of a long one.
    /// Answers whether anything of it changed.
    pub fn under_way(&self, seen: &mut Vec<UnderWay>) -> bool {
        if !self.is_news(seen) {
            return false;
        }
        let inner = self.lock();
        seen.retain(|one| inner.open.contains_key(&one.address));
        for (address, open) in &inner.open {
            let held = inner.held(address, open);
            let pass = open.pass.as_ref().map(|_| open.number);
            let values = open.pass.as_deref().unwrap_or_default();
            match seen.iter_mut().find(|one| one.address == *address) {
                Some(one) if one.pass == pass && one.values.len() <= values.len() => {
                    one.held = held;
                    let known = one.values.len();
                    one.values.extend_from_slice(&values[known..]);
                }
                one => {
                    let now = UnderWay {
                        address: address.clone(),
                        pass,
                        held,
                        values: values.to_vec(),
                    };
                    match one {
                        Some(one) => *one = now,
                        None => seen.push(now),
                    }
                }
            }
        }
        true
    }

    /// Whether what's ridden now isn't what `seen` has of it.
    pub fn is_news(&self, seen: &[UnderWay]) -> bool {
        let inner = self.lock();
        seen.len() != inner.open.len()
            || inner.open.iter().any(|(address, open)| {
                let pass = open.pass.as_ref().map(|values| (open.number, values.len()));
                seen.iter()
                    .find(|one| one.address == *address)
                    .is_none_or(|one| one.pass.map(|number| (number, one.values.len())) != pass || one.held != inner.held(address, open))
            })
    }

    /// Whether anything is touched or being written.
    pub fn is_open(&self) -> bool {
        !self.lock().open.is_empty()
    }

    /// Whether a hand holds `address`, or what it wrote goes on.
    pub fn is_open_on(&self, address: &Address) -> bool {
        self.lock().open.contains_key(address)
    }

    /// Each open pass's mode in force now (a person changed its track's while
    /// it was written, at `at`): one whose mode is another ends there.
    pub fn modes_now(&self, mode_of: impl Fn(&Address) -> Mode, at: f64) {
        let mut inner = self.lock();
        let addresses: Vec<Address> = inner.open.keys().cloned().collect();
        for address in addresses {
            let mode = mode_of(&address);
            if inner.modes.insert(address.clone(), mode).unwrap_or_default() != mode && inner.override_mode.is_none() {
                inner.step(&address, Event::ModeChanged, at);
            }
        }
    }

    /// Whether a hand on `address` writes it now: its envelope armed, in a
    /// writing mode, while it plays.
    pub fn records(&self, address: &Address) -> bool {
        self.lock().context(address).writes()
    }

    /// The playhead landed at `at`, after a wrap or a locate was told: a
    /// value held across the jump is written from there, as it's heard, not
    /// from the hand's next move.
    pub fn landed(&self, at: f64) {
        for open in self.lock().open.values_mut() {
            if let (Some(pass), Some(last)) = (open.pass.as_mut(), open.last)
                && pass.is_empty()
            {
                pass.push((at, last));
            }
        }
    }

    /// The song is left, the playhead at `at`: every hand is let go of and
    /// every pass ends there, as at a stop. What was written is in
    /// [`take`](Self::take); a touch begun before is nobody's from here.
    pub fn close(&self, at: f64) {
        let mut inner = self.lock();
        let addresses: Vec<Address> = inner.open.keys().cloned().collect();
        for address in addresses {
            inner.step(&address, Event::Stop, at);
            // A preview, or a hand that isn't writing, is still held.
            if inner.open.remove(&address).is_some() {
                inner.out.push(Written::Engine {
                    address,
                    effect: Effect::Release,
                });
            }
        }
        inner.touches.clear();
        inner.untouched.clear();
    }

    /// The pass being written at `address` is dropped, not written: the
    /// control goes back to its envelope. A hand still on it is heard till it
    /// lets go, and writes nothing more. Whether there was one.
    pub fn abandon(&self, address: &Address) -> bool {
        let mut inner = self.lock();
        let Some(open) = inner.open.get_mut(address).filter(|open| open.pass.is_some()) else {
            return false;
        };
        (open.pass, open.before) = (None, None);
        inner.step(address, Event::Stop, f64::NAN);
        true
    }

    /// The override in force, if there is one.
    pub fn overriding(&self) -> Option<Mode> {
        self.lock().override_mode
    }

    /// Everything the writer has for others, taken.
    pub fn take(&self) -> Vec<Written> {
        std::mem::take(&mut self.lock().out)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    /// The value a hand holds `address` at, instead of its envelope's.
    fn held(&self, address: &Address, open: &Open) -> Option<f64> {
        match open.phase {
            Phase::Touched { last, .. } => last.filter(|_| self.context(address).mode != Mode::TrimRead),
            Phase::Latched { last } => Some(last),
            Phase::Previewing { value } => Some(value),
            // Nothing's held till it's moved.
            Phase::Writing => open.last,
            Phase::Idle => None,
        }
    }

    fn context(&self, address: &Address) -> Context {
        let mode = self
            .override_mode
            .unwrap_or_else(|| self.modes.get(address).copied().unwrap_or_default());
        let armed = self.automation.on(address).is_some_and(|envelope| envelope.armed);
        Context {
            mode,
            armed,
            playing: self.playing,
        }
    }

    /// `event` on `address`'s touch at `at`: the rule, and what it says done.
    fn step(&mut self, address: &Address, event: Event, at: f64) {
        let context = self.context(address);
        let mut open = self.open.remove(address).unwrap_or_default();
        let (phase, effects) = next(open.phase, event, context);
        open.phase = phase;
        if let Event::Value(value) = event {
            open.last = Some(value);
        }
        for effect in effects {
            match effect {
                Effect::StartPass => {
                    open.pass = Some(Vec::new());
                    self.passes += 1;
                    open.number = self.passes;
                    open.before = self.automation.on(address).cloned();
                    open.returning = None;
                }
                Effect::Record(value) => {
                    let pass = open.pass.get_or_insert_with(Vec::new);
                    // Still, then moved: heard as a step, not a slope from there.
                    if let Some(&(before, held)) = pass.last()
                        && at - before > STILL
                        && held != value
                    {
                        pass.push((at - STEP, held));
                    }
                    pass.push((at, value));
                }
                Effect::RecordHeld => {
                    if let (Some(pass), Some(last)) = (open.pass.as_mut(), open.last)
                        && at.is_finite()
                    {
                        pass.push((at, last));
                    }
                }
                Effect::RecordReturn => {
                    // Held till now, though the hand sent nothing since its last move.
                    if let (Some(pass), Some(last)) = (open.pass.as_mut(), open.last)
                        && pass.last().is_some_and(|(before, _)| *before < at)
                    {
                        pass.push((at, last));
                    }
                    open.returning = Some(at);
                }
                Effect::EndPass { on_stop } => {
                    if let (Some(pass), Some(before)) = (open.pass.take(), open.before.take()) {
                        let extend = if on_stop { self.settings.write_on_stop } else { OnStop::Nothing };
                        if let Some(points) = written(&before, &pass, open.returning.take(), extend, &self.settings) {
                            // Its lane as it's numbered now, not as the pass began.
                            let id = self.automation.on(address).map_or(before.id, |envelope| envelope.id);
                            let write = AutomationAction::WritePoints { id, points };
                            // The next pass (round a loop) goes over this one.
                            if let Ok(with) = self.automation.apply(&write) {
                                self.automation = with;
                            }
                            self.out.push(Written::Action {
                                address: address.clone(),
                                action: write,
                            });
                        }
                    }
                }
                Effect::Punch(value) => {
                    if let Some(envelope) = self.automation.on(address) {
                        let write = AutomationAction::WritePoints {
                            id: envelope.id,
                            points: punched(envelope, at, value),
                        };
                        self.out.push(Written::Action {
                            address: address.clone(),
                            action: write,
                        });
                    }
                }
                Effect::Hold(_) | Effect::Trim(_) | Effect::Release | Effect::SetControl(_) => {
                    self.out.push(Written::Engine {
                        address: address.clone(),
                        effect,
                    });
                }
            }
        }
        if open.phase != Phase::Idle || open.pass.is_some() {
            self.open.insert(address.clone(), open);
        }
    }
}

/// A pass's points, ready to write over `before`: the edge pinned to the
/// envelope's value where the pass begins (a jump into the hand's), the
/// hand's values thinned in the parameter's space, then back to the
/// envelope: gliding over `return` from a touch's release, or at once.
/// `extend` carries the last value on (latch at stop). `None` for a pass
/// with nothing recorded.
fn written(before: &Envelope, pass: &[(f64, f64)], returning: Option<f64>, extend: OnStop, settings: &Writing) -> Option<Vec<Point>> {
    let (&(start, _), &(mut end, last)) = (pass.first()?, pass.last()?);
    let mut points: Vec<Point> = Vec::new();
    if let Some(value) = before.value_at(start) {
        points.extend(lead_in(before, start));
        points.push(Point::new(start, value));
    }
    let played: Vec<Point> = pass.iter().map(|&(at, value)| Point::new(at, value)).collect();
    // The setting is a gain's, in dB.
    let (low, high) = automation::range(&before.target);
    let tolerance = match (high - low) * THINNED {
        along if along.is_finite() && !edits::is_gain(&before.target) => along,
        _ => settings.thin_tolerance,
    };
    let keep = edits::thinned(before, &played, tolerance);
    points.extend(played.into_iter().zip(keep).filter_map(|(point, kept)| kept.then_some(point)));
    match extend {
        OnStop::Nothing => {}
        OnStop::ToEnd => {
            if let Some(far) = before.points.last().filter(|point| point.at > end) {
                end = far.at;
                points.push(Point::new(end, last));
            }
        }
        OnStop::ToNextPoint => {
            if let Some(next) = before.points.iter().find(|point| point.at > end) {
                end = next.at;
                points.push(Point::new(end, last));
            }
        }
    }
    match returning {
        Some(released) => {
            points.extend(from_here(before, released + settings.return_seconds));
        }
        None => points.extend(from_here(before, end)),
    }
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    // The edge and the hand's first value can be the same point.
    points.dedup();
    Some(points)
}

/// How many straight lines a bent segment cut by a pass is drawn on in.
const BENT: u32 = 32;

/// Whether the segment from `point` can't be cut in two of its own shape.
fn bends(point: &Point) -> bool {
    !matches!(point.shape, Shape::Linear | Shape::Square)
}

/// `envelope` between `from` and `to`, neither with it, in straight lines.
fn lines(envelope: &Envelope, from: f64, to: f64) -> impl Iterator<Item = Point> + '_ {
    (1..BENT).filter_map(move |n| {
        let at = from + (to - from) * f64::from(n) / f64::from(BENT);
        Some(Point::new(at, envelope.value_at(at)?))
    })
}

/// What a bent segment of `before` that a pass cuts at `start` was up to
/// there, from the point it starts at: its shape would be squeezed into
/// what's left of it. Nothing for a straight or a square one.
fn lead_in(before: &Envelope, start: f64) -> Vec<Point> {
    let after = before.points.partition_point(|point| point.at <= start);
    let Some(from) = after.checked_sub(1).map(|n| before.points[n]) else {
        return Vec::new();
    };
    if after == before.points.len() || from.at >= start || !bends(&from) {
        return Vec::new();
    }
    let there = before.points[..after].iter().filter(|point| point.at >= from.at).copied();
    let mut led: Vec<Point> = there.collect();
    if let Some(last) = led.last_mut() {
        (last.shape, last.tension) = (Shape::Linear, 0.0);
    }
    led.extend(lines(before, from.at, start));
    led
}

/// `before` taken up again at `at`, as it was from there on: its value, in
/// the shape its segment there has, a bent one drawn on to its end.
fn from_here(before: &Envelope, at: f64) -> Vec<Point> {
    let Some(value) = before.value_at(at) else { return Vec::new() };
    let after = before.points.partition_point(|point| point.at <= at);
    let segment = after.checked_sub(1).map(|n| before.points[n]);
    let (Some(from), Some(next)) = (segment, before.points.get(after)) else {
        return vec![Point::new(at, value)];
    };
    if from.at >= at || !bends(&from) {
        return vec![Point { at, value, ..from }];
    }
    std::iter::once(Point::new(at, value)).chain(lines(before, at, next.at)).collect()
}

/// What a punch writes: from `at`, `value`, held to the envelope's next
/// point (or for good, with none after), jumping in from what was there.
fn punched(envelope: &Envelope, at: f64, value: f64) -> Vec<Point> {
    let mut points = Vec::new();
    if let Some(was) = envelope.value_at(at) {
        points.push(Point::new(at, was));
    }
    points.push(Point::new(at, value));
    if let Some(next) = envelope.points.iter().find(|point| point.at > at) {
        points.push(Point::new(next.at, value));
        points.push(*next);
    }
    points
}

impl Writer for AutomationWriter {
    fn begin(&self, address: Address, at: f64) -> Result<Touch, Refused> {
        let mut inner = self.lock();
        if inner.touches.values().any(|held| *held == address) {
            return Err(Refused::Held);
        }
        inner.next_touch += 1;
        let touch = Touch(inner.next_touch);
        inner.touches.insert(touch, address.clone());
        inner.step(&address, Event::Begin, at);
        Ok(touch)
    }

    fn value(&self, touch: Touch, value: f64, at: f64) -> Result<(), Refused> {
        let mut inner = self.lock();
        let address = inner.touches.get(&touch).cloned().ok_or(Refused::NoSuchTouch { touch })?;
        inner.step(&address, Event::Value(value), at);
        Ok(())
    }

    fn end(&self, touch: Touch, at: f64) -> Result<(), Refused> {
        let mut inner = self.lock();
        let address = inner.touches.remove(&touch).ok_or(Refused::NoSuchTouch { touch })?;
        inner.step(&address, Event::End, at);
        Ok(())
    }

    fn punch(&self, address: Address, at: f64) -> Result<(), Refused> {
        let mut inner = self.lock();
        inner.step(&address, Event::Punch, at);
        Ok(())
    }

    fn transport(&self, event: Transport, at: f64) {
        let mut inner = self.lock();
        // A source with no touch sense says when it's let go of only by going
        // quiet: what breaks the timeline ends it, or its value would be held
        // over where the playhead lands.
        if event != Transport::Play {
            for (address, (touch, _)) in std::mem::take(&mut inner.untouched) {
                inner.touches.remove(&touch);
                inner.step(&address, Event::End, at);
            }
        }
        inner.playing = match event {
            Transport::Play => true,
            Transport::Stop => false,
            Transport::Locate | Transport::Wrap => inner.playing,
        };
        let event = match event {
            Transport::Play => Event::Play,
            Transport::Stop => Event::Stop,
            Transport::Locate => Event::Locate,
            Transport::Wrap => Event::Wrap,
        };
        // Every touch in the room, and every envelope write mode writes on play.
        let mut addresses: Vec<Address> = inner.open.keys().cloned().collect();
        if event == Event::Play {
            let writing: Vec<Address> = inner
                .automation
                .envelopes()
                .iter()
                .filter(|envelope| envelope.armed)
                .map(|envelope| envelope.target.clone())
                .filter(|address| inner.context(address).mode == Mode::Write && !addresses.contains(address))
                .collect();
            addresses.extend(writing);
        }
        for address in addresses {
            inner.step(&address, event, at);
        }
    }

    fn untouched(&self, address: Address, value: f64, at: f64, heard: f64) -> Result<(), Refused> {
        let mut inner = self.lock();
        let open = inner.untouched.get(&address).map(|(touch, _)| *touch);
        let touch = match open {
            Some(touch) => touch,
            None => {
                if inner.touches.values().any(|held| *held == address) {
                    return Err(Refused::Held);
                }
                inner.next_touch += 1;
                let touch = Touch(inner.next_touch);
                inner.touches.insert(touch, address.clone());
                inner.step(&address, Event::Begin, at);
                touch
            }
        };
        inner.untouched.insert(address.clone(), (touch, heard));
        inner.step(&address, Event::Value(value), at);
        Ok(())
    }

    fn expire(&self, at: f64, now: f64) {
        let mut inner = self.lock();
        let timeout = inner.settings.untouched_seconds;
        let quiet: Vec<(Address, Touch)> = inner
            .untouched
            .iter()
            .filter(|(_, (_, heard))| now - heard >= timeout)
            .map(|(address, (touch, _))| (address.clone(), *touch))
            .collect();
        for (address, touch) in quiet {
            inner.untouched.remove(&address);
            inner.touches.remove(&touch);
            inner.step(&address, Event::End, at);
        }
    }

    fn writing(&self) -> Vec<Address> {
        self.lock().touches.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests;
