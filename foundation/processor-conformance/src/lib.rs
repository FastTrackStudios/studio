//! What every [`processor::Processor`] promises, checked the same way for
//! each: its port names are unique in each direction, it runs blocks of
//! silence of every length up to the longest, and running doesn't change
//! its declared latency (a graph compensated for the one it read). Each
//! processor runs them with `processor_conformance::suite!(<a way to make
//! one>)` in a test. The allocation half of the promise is each processor's
//! own `no_alloc` test, and its latency is measured by its own impulse test.

use audio::Audio;
use parameters::{Normalized, Parameter, ParameterId};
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

/// An envelope on a parameter sounds as that value set by hand does; a hand
/// on another parameter leaves it, one on its own waits for it to let go;
/// and let go, it sounds as if set back by hand. `new` makes one with its
/// controller, `set` sets a parameter by its number (every other goes to
/// its default), and `at` names those tried, each at a position its default
/// isn't.
pub fn its_envelopes_are_heard<C, P: Processor>(
    new: impl Fn() -> (C, P),
    set: impl Fn(&C, u32, Normalized),
    parameters: &[Parameter],
    at: &[(&str, f64)],
) {
    check_rides(new, set, parameters, at, &[]);
}

/// A change of circuit, latency or loaded model can require a new graph.
/// The controller can install one. The audio callback must keep the one
/// it has until the replacement is ready. Check these parameters for
/// finite output and stable latency, and compare the remaining rides
/// sample by sample with the controller.
pub fn check_rides<C, P: Processor>(
    new: impl Fn() -> (C, P),
    set: impl Fn(&C, u32, Normalized),
    parameters: &[Parameter],
    at: &[(&str, f64)],
    rebuilds: &[&str],
) {
    for &id in rebuilds {
        assert!(parameters.iter().any(|p| p.id == ParameterId::name(id)), "unknown switch {id}");
    }
    const BLOCKS: usize = 24;
    // `before` acts on the pair before each block.
    let play = |riding: bool, before: &dyn Fn(usize, &C, &mut P)| {
        let (controller, mut processor) = new();
        let mut rig = Rig::new(&processor, &FORMAT);
        let mut block = Block::new(0, FORMAT.max_frames, SampleRate::constant(48_000));
        let declared = processor.latency();
        let mut heard = Vec::new();
        for n in 0..BLOCKS {
            rig.clear_inputs(block.frames);
            let sound = rig.input::<Audio>(0).expect("a sound in");
            for channel in 0..2 {
                for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
                    let frame = (n * FORMAT.max_frames as usize + k) as f32;
                    // A tone with a hit every sixteenth of a second.
                    let hit = (-(frame % 3000.0) / 300.0).exp();
                    *sample = (frame * 0.031 + channel as f32).sin() * (0.05 + 0.7 * hit);
                }
            }
            before(n, &controller, &mut processor);
            rig.run(&mut processor, &block);
            if riding {
                assert_eq!(processor.latency(), declared, "a ride changed the processor delay");
            }
            let out = rig.output::<Audio>(0).expect("a sound out");
            for channel in 0..out.channels() {
                heard.extend_from_slice(out.channel(channel));
            }
            block = block.next();
        }
        heard
    };
    let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).fold(0.0_f32, |most, (a, b)| most.max((a - b).abs()));
    let plain = play(false, &|_, _, _| ());
    // Exercise the entire published list, including controls that need
    // another mode or a different input to have an audible effect.
    for (index, parameter) in parameters.iter().enumerate().filter(|(_, p)| p.automatable) {
        let name = &parameter.name;
        let index = index as u32;
        let default = parameter.normalize(parameter.default);
        let position = if default.get() < 0.5 { 0.95 } else { 0.05 };
        // At every block boundary, move from the resting position to the
        // requested value and back. Render the same ride through the live
        // controller and the processor's clocked automation input. A held
        // constant alone wouldn't catch a dropped or late intermediate value.
        let ride = |n: usize| {
            let phase = n as f64 / (BLOCKS - 1) as f64;
            default.get() + (position - default.get()) * (1. - (2. * phase - 1.).abs())
        };
        let structural = rebuilds.iter().any(|id| parameter.id == ParameterId::name(*id));
        let automated = play(true, &|n, _, processor| {
            processor.automate(n as u64 * u64::from(FORMAT.max_frames), index, ride(n));
        });
        assert!(automated.iter().all(|x| x.is_finite()), "{name}: non-finite ride");
        if structural {
            continue;
        }
        let hand = play(false, &|n, controller, _| set(controller, index, Normalized::new(ride(n))));
        assert!(hand.iter().all(|x| x.is_finite()), "{name}: non-finite control");
        let error = apart(&automated, &hand);
        assert!(error < 1e-4, "{name}: largest difference between a ride and playback {error}");
    }
    for (name, position) in at {
        let index = parameters
            .iter()
            .position(|parameter| parameter.id == ParameterId::name(*name))
            .unwrap_or_else(|| panic!("no parameter {name}")) as u32;
        let value = Normalized::new(*position);
        let hold = |n: usize, processor: &mut P| {
            if n == 0 {
                processor.automate(0, index, *position);
            }
        };
        let held = play(false, &|n, _, processor| hold(n, processor));
        let by_hand = play(false, &|n, controller, _| {
            if n == 0 {
                set(controller, index, value);
            }
        });
        assert!(apart(&held, &plain) > 1e-3, "{name}: its envelope isn't heard");
        assert!(apart(&held, &by_hand) < 1e-4, "{name}: not as it sounds set by hand");
        // By hand at the middle while it's held, to where it is by default.
        let default = parameters[index as usize].normalize(parameters[index as usize].default);
        let pushed = play(false, &|n, controller, processor| {
            hold(n, processor);
            if n == BLOCKS / 2 {
                set(controller, index, default);
            }
        });
        assert!(apart(&pushed, &held) < 1e-4, "{name}: a hand moved what its envelope holds");
        let let_go = play(false, &|n, _, processor| {
            hold(n, processor);
            if n == BLOCKS / 2 {
                processor.release_automation();
            }
        });
        let set_back = play(false, &|n, controller, _| {
            if n == 0 {
                set(controller, index, value);
            } else if n == BLOCKS / 2 {
                set(controller, index, default);
            }
        });
        assert!(apart(&let_go, &held) > 1e-3, "{name}: held after it was let go");
        assert!(apart(&let_go, &set_back) < 1e-4, "{name}: let go, not as it's set by hand");
    }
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
