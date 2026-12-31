//! The real-time contract. A processor is handed a [`Block`] of time and the
//! buffers of its ports, once per block, and says how many frames it delays
//! what passes through it.
//!
//! What flows through a port is a [`Media`] kind, and each kind is its own
//! contract crate (`audio`, `midi`, `dmx`, `video`). This crate names none of
//! them. A new kind is a new crate that implements [`Media`]; nothing here
//! and nothing in the graph changes.
//!
//! ```
//! # use processor::*;
//! # use time::Block;
//! # struct Counter;
//! # impl Media for Counter {
//! #     const NAME: &'static str = "count";
//! #     const FAN_IN: bool = true;
//! #     type Buffer = u32;
//! #     type Delay = ();
//! #     fn buffer(_: &Format) -> u32 { 0 }
//! #     fn clear(buffer: &mut u32, _: u32) { *buffer = 0 }
//! #     fn merge(into: &mut u32, from: &u32, _: u32) { *into += from }
//! #     fn delay_line(_: u32, _: &Format) {}
//! #     fn delay(_: &mut (), _: &mut u32, _: u32) {}
//! # }
//! /// Doubles whatever it's given.
//! struct Doubler;
//!
//! impl Processor for Doubler {
//!     fn name(&self) -> &'static str { "doubler" }
//!     fn ports(&self) -> &[Port] {
//!         const PORTS: &[Port] = &[Port::input::<Counter>("in"), Port::output::<Counter>("out")];
//!         PORTS
//!     }
//!     fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
//!         let (Some(input), Some(output)) = (inputs.get::<Counter>(0), outputs.get_mut::<Counter>(0)) else { return };
//!         *output = input * 2;
//!     }
//! }
//! ```
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod events;
mod rig;
pub mod sleep;

use alloc::boxed::Box;
use core::{
    any::{Any, TypeId},
    fmt,
};

pub use events::{Event, EventDelay, Events};
pub use rig::Rig;
use time::Block;

// ── media: what flows through a port ────────────────────────────────────

/// A kind of media: what one port holds for one block, and the three things
/// a graph does with it without knowing what it is (clear it, merge two of
/// them, delay it).
pub trait Media: Sized + 'static {
    /// The kind's name, for errors and reports: "audio", "dmx".
    const NAME: &'static str;
    /// Whether several outputs may feed one input. If so, they're combined
    /// with [`merge`](Media::merge); if not, connecting a second is refused.
    const FAN_IN: bool;
    /// What one port holds for one block, allocated before the real-time
    /// thread starts and big enough for the longest block.
    type Buffer: Send + 'static;
    /// What delays this media by a fixed number of frames.
    type Delay: Send + 'static;

    /// An empty buffer, sized by `format`. Called on the control side.
    fn buffer(format: &Format) -> Self::Buffer;
    /// Empty the first `frames` of `buffer`. Real-time safe.
    fn clear(buffer: &mut Self::Buffer, frames: u32);
    /// Add `from` into `into` over the first `frames`: audio sums, events
    /// merge in time order. Real-time safe.
    fn merge(into: &mut Self::Buffer, from: &Self::Buffer, frames: u32);
    /// A delay of `frames`, sized by `format`. Called on the control side.
    fn delay_line(frames: u32, format: &Format) -> Self::Delay;
    /// Delay `buffer` in place, carrying what falls past the end of this
    /// block into the next. Real-time safe.
    fn delay(line: &mut Self::Delay, buffer: &mut Self::Buffer, frames: u32);

    /// Whether a block of it can be handed over in parts, with
    /// [`part`](Self::part) and [`join`](Self::join).
    const PARTS: bool = false;
    /// Write the `frames` of `from` that start at frame `at` into the empty
    /// `into`, as a block that begins there. Real-time safe.
    fn part(into: &mut Self::Buffer, from: &Self::Buffer, at: u32, frames: u32) {
        let _ = (into, from, at, frames);
    }
    /// Write `from`, a block of `frames`, into `into` from its frame `at` on:
    /// [`part`](Self::part) the other way. Real-time safe.
    fn join(into: &mut Self::Buffer, from: &Self::Buffer, at: u32, frames: u32) {
        let _ = (into, from, at, frames);
    }
}

/// What every buffer in a graph is sized for, decided before the real-time
/// thread starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// The longest block the graph will be handed.
    pub max_frames: u32,
    /// Audio channels per port.
    pub channels: u16,
    /// The most events one port holds in one block; more are dropped and
    /// counted.
    pub events: u32,
}

/// A media kind with its type hidden: what a graph needs to hold, clear,
/// merge and delay a port's buffers without naming the kind. Made with
/// [`Kind::of`], compared by the kind's type.
#[derive(Clone, Copy)]
pub struct Kind {
    name: &'static str,
    fan_in: bool,
    id: fn() -> TypeId,
    buffer: fn(&Format) -> Box<dyn Any + Send>,
    clear: fn(&mut dyn Any, u32),
    merge: fn(&mut dyn Any, &dyn Any, u32),
    delay_line: fn(u32, &Format) -> Box<dyn Any + Send>,
    delay: fn(&mut dyn Any, &mut dyn Any, u32),
    parts: bool,
    part: fn(&mut dyn Any, &dyn Any, u32, u32),
    join: fn(&mut dyn Any, &dyn Any, u32, u32),
}

impl Kind {
    pub const fn of<M: Media>() -> Kind {
        Kind {
            name: M::NAME,
            fan_in: M::FAN_IN,
            id: TypeId::of::<M>,
            buffer: erased::buffer::<M>,
            clear: erased::clear::<M>,
            merge: erased::merge::<M>,
            delay_line: erased::delay_line::<M>,
            delay: erased::delay::<M>,
            parts: M::PARTS,
            part: erased::part::<M>,
            join: erased::join::<M>,
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Whether several outputs may feed one input of this kind.
    pub fn fan_in(&self) -> bool {
        self.fan_in
    }

    /// Whether a block of this kind can be handed over in parts.
    pub fn has_parts(&self) -> bool {
        self.parts
    }

    pub fn is<M: Media>(&self) -> bool {
        (self.id)() == TypeId::of::<M>()
    }
}

impl PartialEq for Kind {
    fn eq(&self, other: &Kind) -> bool {
        (self.id)() == (other.id)()
    }
}

impl Eq for Kind {}

impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

/// The type-erased forms of a [`Media`]'s functions. Each is handed buffers
/// made by the same kind, so each downcast succeeds; if one ever didn't, the
/// call does nothing rather than panic on a real-time thread.
mod erased {
    use super::*;

    pub fn buffer<M: Media>(format: &Format) -> Box<dyn Any + Send> {
        Box::new(M::buffer(format))
    }

    pub fn clear<M: Media>(buffer: &mut dyn Any, frames: u32) {
        if let Some(buffer) = buffer.downcast_mut::<M::Buffer>() {
            M::clear(buffer, frames);
        }
    }

    pub fn merge<M: Media>(into: &mut dyn Any, from: &dyn Any, frames: u32) {
        if let (Some(into), Some(from)) = (into.downcast_mut::<M::Buffer>(), from.downcast_ref::<M::Buffer>()) {
            M::merge(into, from, frames);
        }
    }

    pub fn part<M: Media>(into: &mut dyn Any, from: &dyn Any, at: u32, frames: u32) {
        if let (Some(into), Some(from)) = (into.downcast_mut::<M::Buffer>(), from.downcast_ref::<M::Buffer>()) {
            M::part(into, from, at, frames);
        }
    }

    pub fn join<M: Media>(into: &mut dyn Any, from: &dyn Any, at: u32, frames: u32) {
        if let (Some(into), Some(from)) = (into.downcast_mut::<M::Buffer>(), from.downcast_ref::<M::Buffer>()) {
            M::join(into, from, at, frames);
        }
    }

    pub fn delay_line<M: Media>(frames: u32, format: &Format) -> Box<dyn Any + Send> {
        Box::new(M::delay_line(frames, format))
    }

    pub fn delay<M: Media>(line: &mut dyn Any, buffer: &mut dyn Any, frames: u32) {
        if let (Some(line), Some(buffer)) = (line.downcast_mut::<M::Delay>(), buffer.downcast_mut::<M::Buffer>()) {
            M::delay(line, buffer, frames);
        }
    }
}

/// One port's buffer, of any kind. Made on the control side; used on the
/// real-time side without allocating.
pub struct PortBuffer {
    kind: Kind,
    data: Box<dyn Any + Send>,
}

impl PortBuffer {
    pub fn new(kind: Kind, format: &Format) -> PortBuffer {
        PortBuffer {
            kind,
            data: (kind.buffer)(format),
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The buffer as its own type, if it's of kind `M`.
    pub fn get<M: Media>(&self) -> Option<&M::Buffer> {
        self.data.downcast_ref()
    }

    pub fn get_mut<M: Media>(&mut self) -> Option<&mut M::Buffer> {
        self.data.downcast_mut()
    }

    /// Empty the first `frames`. Real-time safe.
    pub fn clear(&mut self, frames: u32) {
        (self.kind.clear)(&mut *self.data, frames);
    }

    /// Add `from` into this buffer, by the kind's rule. Does nothing if the
    /// two are of different kinds (a graph never asks). Real-time safe.
    pub fn merge_from(&mut self, from: &PortBuffer, frames: u32) {
        if self.kind == from.kind {
            (self.kind.merge)(&mut *self.data, &*from.data, frames);
        }
    }

    /// Become the part of `from` that starts at frame `at` and lasts
    /// `frames`, by the kind's rule. Real-time safe.
    pub fn take_part(&mut self, from: &PortBuffer, at: u32, frames: u32) {
        if self.kind == from.kind {
            self.clear(frames);
            (self.kind.part)(&mut *self.data, &*from.data, at, frames);
        }
    }

    /// Put `from`, a block of `frames`, in from frame `at` on. Real-time safe.
    pub fn put_part(&mut self, from: &PortBuffer, at: u32, frames: u32) {
        if self.kind == from.kind {
            (self.kind.join)(&mut *self.data, &*from.data, at, frames);
        }
    }
}

/// A fixed delay for buffers of one kind: what delay compensation puts on a
/// connection.
pub struct DelayLine {
    kind: Kind,
    frames: u32,
    data: Box<dyn Any + Send>,
}

impl DelayLine {
    pub fn new(kind: Kind, frames: u32, format: &Format) -> DelayLine {
        DelayLine {
            kind,
            frames,
            data: (kind.delay_line)(frames, format),
        }
    }

    /// How many frames it delays by.
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Delay `buffer` in place. Real-time safe.
    pub fn apply(&mut self, buffer: &mut PortBuffer, frames: u32) {
        if self.kind == buffer.kind {
            (self.kind.delay)(&mut *self.data, &mut *buffer.data, frames);
        }
    }
}

// ── ports ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}

/// A port a processor declares: its name, which way it faces, and what
/// flows through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Port {
    pub name: &'static str,
    pub direction: Direction,
    pub kind: Kind,
}

impl Port {
    pub const fn input<M: Media>(name: &'static str) -> Port {
        Port {
            name,
            direction: Direction::Input,
            kind: Kind::of::<M>(),
        }
    }

    pub const fn output<M: Media>(name: &'static str) -> Port {
        Port {
            name,
            direction: Direction::Output,
            kind: Kind::of::<M>(),
        }
    }

    /// The rule for a connection between two ports: from an output, to an
    /// input, of the same kind.
    pub fn can_feed(&self, to: &Port) -> Result<(), ConnectError> {
        if self.direction != Direction::Output {
            return Err(ConnectError::NotAnOutput(self.name));
        }
        if to.direction != Direction::Input {
            return Err(ConnectError::NotAnInput(to.name));
        }
        if self.kind != to.kind {
            return Err(ConnectError::KindMismatch {
                from: self.kind.name,
                to: to.kind.name,
            });
        }
        Ok(())
    }
}

/// Why two ports can't be connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    #[error("{from} can't feed {to}: the ports carry different media")]
    KindMismatch { from: &'static str, to: &'static str },
    #[error("`{0}` is not an output")]
    NotAnOutput(&'static str),
    #[error("`{0}` is not an input")]
    NotAnInput(&'static str),
}

/// A processor's input buffers for one block, numbered in the order its
/// input ports are declared.
pub struct Inputs<'a>(&'a [PortBuffer]);

impl<'a> Inputs<'a> {
    pub fn new(buffers: &'a [PortBuffer]) -> Inputs<'a> {
        Inputs(buffers)
    }

    /// Input `index`, as kind `M`. `None` only if the processor asks for a
    /// port or a kind it didn't declare, which its own tests catch.
    pub fn get<M: Media>(&self, index: usize) -> Option<&'a M::Buffer> {
        self.0.get(index)?.get::<M>()
    }

    /// Input `index`, whatever its kind: what a processor that runs another
    /// passes on as it came.
    pub fn buffer(&self, index: usize) -> Option<&'a PortBuffer> {
        self.0.get(index)
    }
}

/// A processor's output buffers for one block, numbered in the order its
/// output ports are declared. Each is empty when `process` is called.
pub struct Outputs<'a>(&'a mut [PortBuffer]);

impl<'a> Outputs<'a> {
    pub fn new(buffers: &'a mut [PortBuffer]) -> Outputs<'a> {
        Outputs(buffers)
    }

    pub fn get_mut<M: Media>(&mut self, index: usize) -> Option<&mut M::Buffer> {
        self.0.get_mut(index)?.get_mut::<M>()
    }

    /// Output `index`, whatever its kind.
    pub fn buffer_mut(&mut self, index: usize) -> Option<&mut PortBuffer> {
        self.0.get_mut(index)
    }
}

// ── the processor ───────────────────────────────────────────────────────

/// A synchronous group of independent processors in one block. The same
/// family must always name the same runner. A refusal leaves all lanes
/// untouched so each can run normally.
#[derive(Clone, Copy)]
pub struct Batch {
    pub family: core::any::TypeId,
    pub run: fn(&Block, &mut [BatchLane<'_>]) -> bool,
}

impl Batch {
    /// Use a distinct marker type for each compatible family.
    pub fn new<T: 'static>(run: fn(&Block, &mut [BatchLane<'_>]) -> bool) -> Self {
        Self {
            family: core::any::TypeId::of::<T>(),
            run,
        }
    }
}

/// One member of a batch, borrowed for this block only.
pub struct BatchLane<'a> {
    pub state: &'a mut dyn core::any::Any,
    pub inputs: Inputs<'a>,
    pub outputs: Outputs<'a>,
}

/// How a processor takes the values it's [told](Processor::automate) of one
/// parameter: what decides how a ramp is told to it, and what keeps a value
/// on its frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Automation {
    /// It plays each value on the value's own frame: a ramp is told on every
    /// frame it moves.
    EveryFrame,
    /// It plays each value on its own frame, and glides or jumps between
    /// them its own way: a ramp is told every so many frames, and on each of
    /// its corners.
    Steps(u32),
    /// It only looks at the start of a block. Whoever runs it hands it the
    /// block in parts, one from each value's frame on, and tells it a ramp
    /// every [`PART_STEP`] frames.
    BlockStart,
}

/// How many frames apart a ramp's values are told a processor that takes
/// them at the start of a block ([`Automation::BlockStart`]).
pub const PART_STEP: u32 = 128;

/// The step a hosted plug-in's envelopes are told in ([`Automation::Steps`]):
/// REAPER's, one value every 512 frames on the frame grid, the envelope's
/// at the step's first frame, and one more on each envelope point's frame
/// (the first at or after it), valued there. Measured on the null test's
/// Pro-Q 4 band gain envelope (linear, slow start/end, bezier and square
/// segments): −95 dBFS from REAPER's render with the steps alone, −79
/// with an event every 32 frames valued at its middle, −36 with an event
/// every frame. On its Output Level ramped between points off the grid:
/// −87.5 with the steps alone, −125.4 with the points too (steps of 256,
/// 1,024 or on each step's last frame, or a point's frame rounded down or
/// to nearest, all worse).
pub const HOSTED_STEP: u32 = 512;

/// Anything that runs on the engine's real-time thread, once per block.
///
/// `process` never allocates, frees, locks, waits, logs or panics. A graph
/// calls it once per block through `dyn Processor`.
pub trait Processor: Send {
    /// A stable family for grouping when a schedule is built. Its runner
    /// has the same real-time restrictions as `process`.
    fn batch(&self) -> Option<Batch> {
        None
    }

    /// Lend state without advancing it. If any member declines, the whole
    /// group runs through `process` instead.
    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        None
    }

    /// Once per successful grouped block, e.g. to advance aligned dry history.
    fn batch_finished(&mut self, _block: &Block, _inputs: &Inputs<'_>) {}

    /// A short name for meters and reports: "gain", "cue player".
    fn name(&self) -> &'static str;

    /// A new playback passage, without the preceding detector history.
    /// Leave the controls in place. Real-time safe. Monitored tracks and
    /// offline graphs never receive this call. On a rolling seek the
    /// key at the landing can initialize gain without a new attack.
    fn restart_dynamics(&mut self, _rolling: bool) {}

    /// Its ports. Read once, when it's added to a graph.
    fn ports(&self) -> &[Port];

    /// How many frames it delays its output by. A look-ahead limiter says
    /// its look-ahead; a graph delays everything parallel to it by as much.
    /// Read when it's added to a graph.
    ///
    /// A processor whose latency can change while it plays (a lookahead, an
    /// algorithm with its own delay) says the new latency through its
    /// controller, and the graph compensates it with [`compensate`](Self::compensate).
    fn latency(&self) -> u32 {
        0
    }

    /// Whether it must run on the device's block, never rendered ahead of
    /// the playhead (Buffer Guard): a processor that reacts to the world as
    /// it happens (an external device, a plug-in that misbehaves when run
    /// early). The graph keeps it live, and everything it feeds. Declared
    /// once, like its ports: it doesn't change while it runs.
    fn never_ahead(&self) -> bool {
        false
    }

    /// The graph compensates `frames` of this processor's latency from this
    /// block on: called on the real-time thread at the start of the block a
    /// new compensation takes effect, before `process`, and once when the
    /// processor goes into a graph. A processor whose latency can change
    /// switches to the latency it was granted here and not before, so it and
    /// every path compensated around it move on the same frame. One that has
    /// never been called (run by hand, outside a graph) switches as soon as
    /// it's told to. Real-time safe.
    fn compensate(&mut self, frames: u32) {
        let _ = frames;
    }

    /// Set parameter `index` (its number, as an effect slot numbers its
    /// parameters) to `value` (normalized, 0 to 1) from clock position `at`
    /// on: automation, played on its frame. Called on the real-time thread
    /// before `process`, for the block about to run, in time order; `at`
    /// falls in that block (a value whose time has passed applies on the
    /// block's first frame). A processor that can apply a value mid-block
    /// does it on that frame; one that can't applies it from the block's
    /// start, and says so ([`automation`](Self::automation)); one that has no such parameter ignores it, as does the
    /// default. Real-time safe.
    fn automate(&mut self, at: u64, index: u32, value: f64) {
        let _ = (at, index, value);
    }

    /// How it takes parameter `index`'s values. Doesn't change while it runs.
    fn automation(&self, index: u32) -> Automation {
        let _ = index;
        Automation::EveryFrame
    }

    /// Let go of every parameter [`automate`](Self::automate) moved: they
    /// play as set by hand until it's told of them again. Called on the
    /// real-time thread before the block's `automate`s, when the envelopes
    /// playing are replaced (one drawn on, switched off, taken away): those
    /// still there are told again in the same block. The default does
    /// nothing: a hosted plug-in keeps the last value it was told, as in
    /// any host. Real-time safe.
    fn release_automation(&mut self) {}

    /// One block. Inputs are filled and outputs are empty.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>);

    /// May an insert omit this block while fully bypassed? The host still
    /// delays the dry signal and primes the wet path before fading back in.
    /// Called on every candidate block, with `entering` true until the
    /// first skip after processing. Recheck readers and pending control
    /// work every time. Return false for tails, events or other work which
    /// must continue. The same real-time restrictions as `process` apply.
    fn skip_bypassed(&mut self, _entering: bool) -> bool {
        false
    }

    /// What it needs after the block it just ran ([`sleep`]): `Continue`
    /// (the default) has it called every block; one that says it has
    /// nothing to do may be left asleep until input, an event or a change
    /// wakes it, its output silence meanwhile. Read on the real-time thread
    /// after `process`.
    fn status(&self) -> sleep::Status {
        sleep::Status::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two kinds, defined here so the rule is tested with plain values.
    struct Numbers;
    impl Media for Numbers {
        const NAME: &'static str = "numbers";
        const FAN_IN: bool = true;
        type Buffer = i64;
        type Delay = ();
        fn buffer(_: &Format) -> i64 {
            0
        }
        fn clear(buffer: &mut i64, _: u32) {
            *buffer = 0;
        }
        fn merge(into: &mut i64, from: &i64, _: u32) {
            *into += from;
        }
        fn delay_line(_: u32, _: &Format) {}
        fn delay(_: &mut (), buffer: &mut i64, _: u32) {
            *buffer = -*buffer; // a recognisable stand-in
        }
    }
    struct Words;
    impl Media for Words {
        const NAME: &'static str = "words";
        const FAN_IN: bool = false;
        type Buffer = &'static str;
        type Delay = ();
        fn buffer(_: &Format) -> &'static str {
            ""
        }
        fn clear(buffer: &mut &'static str, _: u32) {
            *buffer = "";
        }
        fn merge(into: &mut &'static str, from: &&'static str, _: u32) {
            *into = from;
        }
        fn delay_line(_: u32, _: &Format) {}
        fn delay(_: &mut (), _: &mut &'static str, _: u32) {}
    }

    const FORMAT: Format = Format {
        max_frames: 64,
        channels: 1,
        events: 4,
    };

    #[test]
    fn an_output_feeds_an_input_of_the_same_kind() {
        assert_eq!(Port::output::<Numbers>("out").can_feed(&Port::input::<Numbers>("in")), Ok(()));
    }

    #[test]
    fn a_connection_between_kinds_is_refused() {
        assert_eq!(
            Port::output::<Numbers>("out").can_feed(&Port::input::<Words>("in")),
            Err(ConnectError::KindMismatch {
                from: "numbers",
                to: "words"
            })
        );
    }

    #[test]
    fn a_connection_must_go_from_an_output_to_an_input() {
        let (input, output) = (Port::input::<Numbers>("in"), Port::output::<Numbers>("out"));
        assert_eq!(input.can_feed(&input), Err(ConnectError::NotAnOutput("in")));
        assert_eq!(output.can_feed(&output), Err(ConnectError::NotAnInput("out")));
    }

    #[test]
    fn a_kind_is_known_by_its_type_and_keeps_its_rules() {
        let kind = Kind::of::<Numbers>();
        assert!(kind.is::<Numbers>() && !kind.is::<Words>());
        assert_eq!(kind, Kind::of::<Numbers>());
        assert_ne!(kind, Kind::of::<Words>());
        assert!(kind.fan_in() && !Kind::of::<Words>().fan_in());
    }

    #[test]
    fn an_erased_buffer_clears_merges_and_delays_by_its_kind() {
        let kind = Kind::of::<Numbers>();
        let (mut into, mut from) = (PortBuffer::new(kind, &FORMAT), PortBuffer::new(kind, &FORMAT));
        *from.get_mut::<Numbers>().unwrap() = 3;
        into.merge_from(&from, 64);
        into.merge_from(&from, 64);
        assert_eq!(into.get::<Numbers>(), Some(&6));
        DelayLine::new(kind, 10, &FORMAT).apply(&mut into, 64);
        assert_eq!(into.get::<Numbers>(), Some(&-6));
        into.clear(64);
        assert_eq!(into.get::<Numbers>(), Some(&0));
        assert_eq!(
            into.get::<Words>(),
            None,
            "asked for the wrong kind, it says so instead of panicking"
        );
    }

    #[test]
    fn buffers_of_different_kinds_never_mix() {
        let mut numbers = PortBuffer::new(Kind::of::<Numbers>(), &FORMAT);
        *numbers.get_mut::<Numbers>().unwrap() = 1;
        numbers.merge_from(&PortBuffer::new(Kind::of::<Words>(), &FORMAT), 64);
        assert_eq!(numbers.get::<Numbers>(), Some(&1));
    }

    #[test]
    fn batch_families_are_distinct_even_with_the_same_runner() {
        let refuse = |_: &Block, _: &mut [BatchLane<'_>]| false;
        let numbers = Batch::new::<Numbers>(refuse);
        assert_eq!(numbers.family, Batch::new::<Numbers>(refuse).family);
        assert_ne!(numbers.family, Batch::new::<Words>(refuse).family);
    }
}
