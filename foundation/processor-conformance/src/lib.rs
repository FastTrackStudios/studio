//! What every [`processor::Processor`] promises, checked the same way for
//! each: its port names are unique in each direction, it runs blocks of
//! silence of every length up to the longest, and running doesn't change
//! its declared latency (a graph compensated for the one it read). Each
//! processor runs them with `processor_conformance::suite!(<a way to make
//! one>)` in a test. The allocation half of the promise is each processor's
//! own `no_alloc` test, and its latency is measured by its own impulse test.

use processor::{Format, Processor, Rig};
use time::{Block, SampleRate};

/// What the promises size buffers for.
pub const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 64,
};

/// Two ports facing the same way never share a name: a connection names one.
pub fn port_names_are_unique_each_way<P: Processor>(new: impl Fn() -> P) {
    let processor = new();
    let ports = processor.ports();
    for (n, port) in ports.iter().enumerate() {
        let twin = ports[..n]
            .iter()
            .any(|earlier| earlier.name == port.name && earlier.direction == port.direction);
        assert!(
            !twin,
            "{}: two {:?} ports are called `{}`",
            processor.name(),
            port.direction,
            port.name
        );
    }
}

/// It runs blocks of silence one frame long, half the longest and the
/// longest, one after another, without panicking.
pub fn it_runs_blocks_of_every_length<P: Processor>(new: impl Fn() -> P) {
    let mut processor = new();
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, 1, SampleRate::constant(48_000));
    for frames in [1, FORMAT.max_frames / 2, FORMAT.max_frames, 1] {
        block = Block::new(block.end(), frames, block.rate);
        rig.run(&mut processor, &block);
    }
}

/// Running doesn't change the latency it declared when it was added.
pub fn its_latency_holds_while_it_runs<P: Processor>(new: impl Fn() -> P) {
    let mut processor = new();
    let declared = processor.latency();
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FORMAT.max_frames, SampleRate::constant(48_000));
    for _ in 0..4 {
        rig.run(&mut processor, &block);
        block = block.next();
    }
    assert_eq!(
        processor.latency(),
        declared,
        "{}: its declared latency changed while it ran",
        processor.name()
    );
}

/// Running doesn't change whether it must stay on the device's block
/// (`never_ahead`): the graph decides where it runs from what it declared.
pub fn its_never_ahead_holds_while_it_runs<P: Processor>(new: impl Fn() -> P) {
    let mut processor = new();
    let declared = processor.never_ahead();
    let mut rig = Rig::new(&processor, &FORMAT);
    let mut block = Block::new(0, FORMAT.max_frames, SampleRate::constant(48_000));
    for _ in 0..4 {
        rig.run(&mut processor, &block);
        block = block.next();
    }
    assert_eq!(
        processor.never_ahead(),
        declared,
        "{}: whether it may be rendered ahead changed while it ran",
        processor.name()
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Processor`. One call per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The processor contract's promises (`processor-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn port_names_are_unique_each_way() {
                $crate::port_names_are_unique_each_way($new);
            }

            #[test]
            fn it_runs_blocks_of_every_length() {
                $crate::it_runs_blocks_of_every_length($new);
            }

            #[test]
            fn its_latency_holds_while_it_runs() {
                $crate::its_latency_holds_while_it_runs($new);
            }

            #[test]
            fn its_never_ahead_holds_while_it_runs() {
                $crate::its_never_ahead_holds_while_it_runs($new);
            }
        }
    };
}
