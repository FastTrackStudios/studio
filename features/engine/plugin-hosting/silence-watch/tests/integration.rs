//! The crate's one test program. The audio thread's rule: watching a
//! plug-in allocates nothing and takes no lock, a block that sounds and one
//! that doesn't alike.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use audio::Audio;
use processor::{Format, Inputs, Kind, Outputs, Port, PortBuffer, Processor};
use silence_watch::{SilenceWatch, Watched};
use time::{Block, SampleRate};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: forwards to the system allocator, counting while watched.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if WATCHING.try_with(Cell::get).unwrap_or(false) {
            ALLOCATIONS.set(ALLOCATIONS.get() + 1);
        }
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// A plug-in that writes `level` on every frame of its sound out (0: silence).
struct Constant(f32);

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for Constant {
    fn name(&self) -> &'static str {
        "constant"
    }
    fn ports(&self) -> &[Port] {
        PORTS
    }
    fn process(&mut self, block: &Block, _inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let out = outputs.get_mut::<Audio>(0).expect("out");
        for c in 0..out.channels() {
            out.channel_mut(c)[..block.frames as usize].fill(self.0);
        }
    }
}

#[test]
fn watching_allocates_nothing() {
    let format = Format {
        max_frames: 512,
        channels: 2,
        events: 16,
    };
    let rate = SampleRate::try_from(48_000).expect("a rate");
    for level in [0.0, 0.5] {
        let mut watched = Watched::new(Box::new(Constant(level)), SilenceWatch::new());
        let mut input = vec![PortBuffer::new(Kind::of::<Audio>(), &format)];
        let mut output = vec![PortBuffer::new(Kind::of::<Audio>(), &format)];
        input[0].get_mut::<Audio>().expect("audio").channel_mut(0).fill(0.25);
        WATCHING.set(true);
        for n in 0..100 {
            watched.process(
                &Block::new(n * 512, 512, rate),
                &Inputs::new(&input),
                &mut Outputs::new(&mut output),
            );
        }
        WATCHING.set(false);
        assert_eq!(ALLOCATIONS.get(), 0, "allocated while watching a plug-in at {level}");
    }
}
