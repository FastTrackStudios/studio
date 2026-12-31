//! The MIDI effects on the engine: [`note_effects_dsp`]'s cores as a
//! [`processor::Processor`], notes in on `midi`, the transport on
//! `timeline`, notes out on `midi`.
//!
//! A controller/processor pair for any of them ([`NoteEffects::new`]). Its
//! parameters are the `note-effects` contract's, by their number; the
//! controller publishes them as one value and the processor takes the
//! newest at a block's start. Each follows its automation from the start of
//! the block it changes in.
//!
//! **No latency**: a note goes out on the frame it came in on, or later
//! where that is what the effect does (an echo).
//!
//! **Turned off** ([`note_effects::BYPASS`], told by its slot), it ends what
//! it has sounding and passes notes through as they are.

use architect::rt;
use midi::Midi;
use note_effects::{BYPASS, MOST_PARAMETERS, NoteEffect};
use note_effects_dsp::{Core, Span, Values};
use parameters::{Automated, Normalized, Parameter};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// The most runs of the timeline one block is played in; more (a loop of a
/// few frames) go on as the last did.
const SPANS: usize = 256;

const PORTS: &[Port] = &[
    Port::input::<Midi>("midi"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Midi>("midi"),
];

/// Every parameter's plain value, in the contract's order.
type Plain = [f64; MOST_PARAMETERS];

fn defaults(parameters: &[Parameter]) -> Plain {
    let mut plain = [0.0; MOST_PARAMETERS];
    for (value, parameter) in plain.iter_mut().zip(parameters) {
        *value = parameter.default;
    }
    plain
}

/// One of the MIDI effects.
#[architect::processor(name = "note-effect")]
pub struct NoteEffects {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    plain: Plain,
    #[control]
    parameters: Vec<Parameter>,
    core: Core,
    effect: NoteEffect,
    /// What its envelopes hold.
    automated: Automated,
    /// Told to be off or on, from the next block.
    bypass: bool,
    #[init(Follow::default())]
    follow: Follow,
    #[init(Vec::with_capacity(SPANS))]
    spans: Vec<Span>,
}

impl NoteEffects {
    /// `effect` at `rate`, its parameters at their defaults.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(effect: NoteEffect, rate: SampleRate) -> (NoteEffectsController, NoteEffectsProcessor) {
        let parameters = effect.parameters();
        let core = Core::new(effect, Values::of(effect), f64::from(rate.hz()));
        let automated = Automated::new(parameters.clone());
        NoteEffects::pair(defaults(&parameters), parameters, core, effect, automated, false)
    }
}

impl NoteEffectsController {
    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let plain = {
            let parameters = self.parameters.lock();
            let mut plain = defaults(&parameters);
            for (index, value) in values {
                if let Some(parameter) = parameters.get(index as usize) {
                    plain[index as usize] = parameter.plain(value);
                }
            }
            plain
        };
        self.set_plain(plain);
    }
}

/// `run` as the cores take it, at `hz` frames a second.
fn span(run: &Run, hz: f64) -> Span {
    // The tempo is the timeline's: a varispeed plays more of it a frame.
    let rate = if run.playing { run.rate } else { 1.0 };
    Span {
        offset: run.offset,
        frames: run.frames,
        quarter: run.quarters(hz),
        per_frame: run.bpm / (60.0 * hz) * rate,
        playing: run.playing,
    }
}

impl Processor for NoteEffectsProcessor {
    fn name(&self) -> &'static str {
        self.effect.name()
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        if index == BYPASS {
            self.bypass = value >= 0.5;
        } else {
            self.automated.hold(index, value);
        }
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.plain.updated() | self.automated.moved() {
            let mut plain = *self.plain.read();
            self.automated.over(&mut plain, |_| true);
            let mut values = Values::of_nothing();
            for (index, value) in plain.into_iter().enumerate() {
                values.set(index, value);
            }
            self.core.set(values);
        }
        self.spans.clear();
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            let (spans, hz) = (&mut self.spans, f64::from(block.rate.hz()));
            self.follow.block(timeline, block.frames, |run| {
                if spans.len() < spans.capacity() {
                    spans.push(span(&run, hz));
                }
            });
        }
        let (Some(input), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Midi>(0)) else {
            return;
        };
        self.core.bypass(self.bypass, out);
        self.core.process(input, &self.spans, block.frames, out);
    }
}

#[cfg(test)]
mod tests;
