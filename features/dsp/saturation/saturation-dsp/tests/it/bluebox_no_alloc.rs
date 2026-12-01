//! Bluebox allocates its curve tables when it is built and never again:
//! `set`, `process` and `reset` run on the audio thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use saturation::SatFreq;
use saturation_dsp::bluebox::{Bluebox, BlueboxParams, Cal};

struct Counting;

// Each thread counts its own: other tests in the binary allocate on their
// own threads, and aren't counted here.
thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

// The one allocator of this test binary: it counts here, and through
// dsp-core's (which it forwards to) for `dsp_core::golden::assert_no_alloc`
// (`golden.rs`), each on the thread that asks only.
static INNER: dsp_core::golden::CountingAlloc<System> = dsp_core::golden::CountingAlloc::new(System);

// SAFETY: forwards to dsp-core's counting allocator unchanged; only counts calls.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        // SAFETY: the caller's contract is passed straight through.
        unsafe { INNER.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { INNER.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: as above.
        unsafe { INNER.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn set_process_and_reset_never_allocate() {
    let mut fx = Bluebox::new(48_000.0);
    fx.set(BlueboxParams::default());
    let hot = BlueboxParams {
        pentode: 100.0,
        triode: 80.0,
        saturation_in: true,
        saturation: 70.0,
        saturation_freq: SatFreq::Low,
        alt_tube: true,
        air_in: true,
        air: 60.0,
        cal: Cal::Dark,
        density: 40.0,
        mix: 70.0,
        ..BlueboxParams::default()
    };
    let before = allocations();
    let mut acc = 0.0;
    for i in 0..48_000_u32 {
        if i == 12_000 {
            fx.set(hot);
        }
        if i == 36_000 {
            fx.reset();
        }
        let x = (f64::from(i) * 0.05).sin() * 2.0;
        let (l, r) = fx.process(x, -x);
        acc += l + r;
    }
    let after = allocations();
    assert!(acc.is_finite());
    assert_eq!(after, before, "the audio path allocated {} times", after - before);
}
