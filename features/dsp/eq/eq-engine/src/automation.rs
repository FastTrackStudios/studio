//! Events use the same absolute sample clock as time::Block. Direct edits
//! carry per-parameter revisions so moving a different knob preserves a lane.
use super::*;
use std::sync::atomic::AtomicUsize;

#[derive(Clone, Copy)]
pub struct Edit {
    pub(crate) frame: u64,
    index: usize,
    plain: f64,
    generation: u64,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub(crate) values: Values,
    revisions: [u32; eq::PARAMETER_COUNT],
}

impl Settings {
    pub(crate) fn new(values: Values) -> Self {
        Self {
            values,
            revisions: [0; eq::PARAMETER_COUNT],
        }
    }

    pub(crate) fn update(&mut self, index: usize, plain: f64) {
        self.values.0[index] = plain;
        self.revisions[index] = self.revisions[index].wrapping_add(1);
    }
}

#[derive(Default)]
pub struct Schedule {
    last: Option<u64>,
    generation: u64,
}

/// Atomic state is shared with the control side. Zero means unassigned.
pub struct Automation {
    pub(crate) generation: AtomicU64,
    end_frame: AtomicU64,
    delay: AtomicUsize,
    learn: AtomicUsize,
    map: Box<[AtomicUsize]>,
    applied: Box<[AtomicU64]>,
}

impl Automation {
    pub(crate) fn new() -> Self {
        Self {
            generation: AtomicU64::new(0),
            end_frame: AtomicU64::new(0),
            delay: AtomicUsize::new(0),
            learn: AtomicUsize::new(0),
            map: (0..2048).map(|_| AtomicUsize::new(0)).collect(),
            applied: (0..eq::PARAMETER_COUNT).map(|_| AtomicU64::new(f64::NAN.to_bits())).collect(),
        }
    }

    pub(crate) fn clear(&self, index: usize) {
        self.applied[index].store(f64::NAN.to_bits(), Ordering::Release);
    }

    pub(crate) fn read(&self, mut values: Values) -> Values {
        for (v, slot) in values.0.iter_mut().zip(&self.applied) {
            let plain = f64::from_bits(slot.load(Ordering::Acquire));
            if plain.is_finite() {
                *v = plain;
            }
        }
        values
    }

    pub(crate) fn arm(&self, index: Option<usize>) -> bool {
        if index.is_some_and(|i| !automatable(i)) {
            return false;
        }
        self.learn.store(index.map_or(0, |i| i + 1), Ordering::Release);
        true
    }

    fn cc(&self, [status, cc, value]: [u8; 3], parameters: &[Parameter]) -> Option<(usize, f64)> {
        if status & 0xf0 != 0xb0 || cc > 127 || value > 127 {
            return None;
        }
        let slot = &self.map[usize::from(status & 15) * 128 + usize::from(cc)];
        let learn = self.learn.swap(0, Ordering::AcqRel);
        if learn != 0 {
            slot.store(learn, Ordering::Release);
        }
        let index = slot.load(Ordering::Acquire).checked_sub(1)?;
        Some((index, parameters[index].plain(Normalized::new(f64::from(value) / 127.))))
    }
}

// Latency-changing edits need a graph grant. A range or enable can still be
// automated when the affected band is not in spectral mode.
fn automatable(i: usize) -> bool {
    if i >= eq::PARAMETER_COUNT || matches!(i, MODEL | CHARACTER | PHASE_MODE | LINEAR_PHASE_RES) {
        return false;
    }
    !(STAGE_PARAMETERS..AUTO_RANGE).contains(&i) || (i - STAGE_PARAMETERS) % BAND_PARAMETERS != 12
}

impl EqController {
    /// Queue a normalized parameter value at an absolute engine frame.
    /// Send in nondecreasing order. Late events land at the next block start.
    pub fn schedule(&self, frame: u64, index: usize, value: Normalized) -> Result<(), EqError> {
        if !automatable(index) {
            return Err(EqError::NotAutomatable);
        }
        let mut queue = self.schedule_state.lock();
        if queue.last.is_some_and(|last| frame < last) {
            return Err(EqError::OutOfOrder);
        }
        let held = self.held.lock();
        if (STAGE_PARAMETERS..AUTO_RANGE).contains(&index) {
            let field = (index - STAGE_PARAMETERS) % BAND_PARAMETERS;
            if matches!(field, 0 | 7) && on(held.0.values.0[index - field + 12]) {
                return Err(EqError::NotAutomatable);
            }
        }
        if let Some(band) = index.checked_sub(BYPASS_START).filter(|band| *band < BANDS)
            && on(held.0.values.0[STAGE_PARAMETERS + band * BAND_PARAMETERS + 12])
        {
            return Err(EqError::NotAutomatable);
        }
        let plain = held.1[index].plain(value);
        self.send_edits(Edit {
            frame,
            index,
            plain,
            generation: queue.generation,
        })
        .map_err(|_| EqError::Busy)?;
        queue.last = Some(frame);
        Ok(())
    }

    /// Discard queued events on transport seek. Already heard values stay put.
    pub fn cancel_automation(&self) {
        let mut queue = self.schedule_state.lock();
        queue.last = None;
        queue.generation = queue.generation.wrapping_add(1);
        self.control_events.lock().generation.store(queue.generation, Ordering::Release);
    }

    /// Bind the next CC on the MIDI port to this parameter, or cancel learning.
    pub fn learn_midi(&self, index: Option<usize>) -> bool {
        self.control_events.lock().arm(index)
    }

    pub fn forget_midi(&self, index: usize) {
        self.control_events.lock().forget(index);
    }
}

impl Automation {
    pub(crate) fn forget(&self, index: usize) {
        if index >= eq::PARAMETER_COUNT {
            return;
        }
        for slot in &self.map {
            let _ = slot.compare_exchange(index + 1, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }
}

impl EqProcessor {
    pub(crate) fn receive_settings(&mut self) {
        if !self.values.updated() {
            return;
        }
        let next = self.values.read();
        for (i, rev) in next.revisions.iter().enumerate() {
            // An envelope's keeps it until it lets go ([`Self::release_lanes`]).
            if *rev != self.previous.revisions[i] && !self.laned[i] {
                self.taken.0[i] = next.values.0[i];
                self.events.clear(i);
            }
        }
        self.previous = *next;
    }

    pub(crate) fn queue_lane(&mut self, frame: u64, index: usize, value: f64) {
        if !automatable(index) || !value.is_finite() || self.lane_edits.len() == self.lane_edits.capacity() {
            return;
        }
        let plain = self.parameters[index].plain(Normalized::new(value));
        self.laned[index] = true;
        self.lane_edits.push(Edit {
            frame,
            index,
            plain,
            generation: self.lane_edits.len() as u64,
        });
    }

    /// What the lanes held is as set by hand again.
    pub(crate) fn release_lanes(&mut self) {
        let mut moved = false;
        for (index, laned) in self.laned.iter_mut().enumerate() {
            if core::mem::take(laned) {
                self.events.clear(index);
                self.taken.0[index] = self.previous.values.0[index];
                moved = true;
            }
        }
        if moved {
            self.lane_edits.clear();
            self.follow();
        }
    }

    fn apply_event(&mut self, index: usize, plain: f64) {
        let before = self.taken.0[index];
        self.taken.0[index] = plain;
        if latency_of(&self.taken, self.spectral, self.rate) != latency_of(&self.playing, self.spectral, self.rate) {
            self.taken.0[index] = before;
            return;
        }
        self.events.applied[index].store(plain.to_bits(), Ordering::Release);
        if index == 1 && self.surround.is_none() {
            self.playing.0[index] = plain;
            self.stage.output_gain = eq_dsp::stage::output_gain(plain);
        } else {
            self.follow();
        }
    }

    pub(crate) fn render(&mut self, block: &Block, frames: usize, keyed: bool, midi: &[midi::MidiEvent]) {
        // The ordinal breaks ties in submission order. Unstable sort uses
        // no scratch allocation and the vector is reserved at construction.
        self.lane_edits.sort_unstable_by_key(|e| (e.frame, e.generation));
        let mut lane = 0;
        let mut cursor = 0;
        let mut messages = midi.iter().peekable();
        // Bound queue consumption even when a producer is continuously writing.
        let mut budget = 1024;
        while cursor < frames {
            if self.pending.is_none() && budget > 0 {
                self.pending = self.edits.pop();
                budget -= 1;
            }
            if self
                .pending
                .is_some_and(|e| e.generation != self.events.generation.load(Ordering::Acquire))
            {
                self.pending = None;
                continue;
            }
            let next = self
                .pending
                .map_or(frames, |e| e.frame.saturating_sub(block.start).min(frames as u64) as usize);
            let cc = messages.peek().map_or(frames, |m| m.offset as usize);
            let position = self
                .lane_edits
                .get(lane)
                .map_or(frames, |e| e.frame.saturating_sub(block.start).min(frames as u64) as usize);
            let end = next.min(cc).min(position).max(cursor);
            if end > cursor {
                let key = self.key.as_ref().filter(|_| keyed).map(|[l, r]| (&l[cursor..end], &r[cursor..end]));
                if let Some(bus) = &mut self.surround {
                    bus.render(self.playing, self.declared, cursor..end, key);
                } else {
                    self.stage
                        .process_keyed(&mut self.left[cursor..end], &mut self.right[cursor..end], key);
                }
                cursor = end;
            }
            if cursor == frames {
                break;
            }
            if position <= next.min(cc) {
                let event = self.lane_edits[lane];
                self.apply_event(event.index, event.plain);
                lane += 1;
            } else if next <= cc {
                if let Some(edit) = self.pending.take() {
                    self.apply_event(edit.index, edit.plain);
                }
            } else if let Some(message) = messages.next()
                && let Some((index, plain)) = self.events.cc(message.bytes, &self.parameters)
            {
                self.apply_event(index, plain);
            }
        }
        self.lane_edits.clear();
        self.events.delay.store(self.declared as usize, Ordering::Release);
        self.events
            .end_frame
            .store(block.start.saturating_add(frames as u64), Ordering::Release);
    }
}

impl EqController {
    pub(crate) fn attach_controls(&self, id: InstanceId) {
        let held = self.held.clone();
        let read = held.clone();
        let writer = self.values.clone();
        let events = self.control_events.lock().clone();
        let (learn, forget, applied, learning) = (events.clone(), events.clone(), events.clone(), events.clone());
        let timing = events.clone();
        let rate = self.control_latency_info.lock().1;
        let names = self.routing.clone();
        let masks = names.clone();
        let select = names.clone();
        sharing::attach_controls(
            id,
            sharing::InstanceControls {
                timing: Box::new(move || {
                    (
                        timing.end_frame.load(Ordering::Acquire),
                        timing.delay.load(Ordering::Acquire) as u32,
                        rate,
                    )
                }),
                speakers: Box::new(move || names.lock().as_ref().map_or(&[][..], |r| r.names)),
                mask: Box::new(move |band| masks.lock().as_ref()?.mask(band)),
                select: Box::new(move |band, mask| select.lock().as_ref().is_some_and(|r| r.select(band, mask))),
                values: Box::new(move || applied.read(read.lock().0.values)),
                set: Box::new(move |index, plain| {
                    if !plain.is_finite() {
                        return false;
                    }
                    let mut control = held.lock();
                    let Some(p) = control.1.get(index) else { return false };
                    let value = p.clamp(plain);
                    control.0.update(index, value);
                    events.clear(index);
                    writer.write(control.0);
                    true
                }),
                learn: Box::new(move |index| learn.arm(index)),
                forget: Box::new(move |index| forget.forget(index)),
                learning: Box::new(move || learning.learn.load(Ordering::Acquire).checked_sub(1)),
            },
        );
    }
}
