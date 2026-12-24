//! Bluebox allocates its curve tables when it is built and never again:
//! `set`, `process` and `reset` run on the audio thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use crate::bluebox::{Bluebox, BlueboxParams, Cal};
use saturation::SatFreq;

struct Counting;

thread_local! {
    // Per thread: the crate's other tests share this program and allocate meanwhile.
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn allocation_count() -> usize {
    ALLOCATIONS.get()
}

// The program's one global allocator: it also counts for `golden`, through
// `dsp_core::golden::CountingAlloc`.
static INNER: dsp_core::golden::CountingAlloc<System> = dsp_core::golden::CountingAlloc::new(System);

// SAFETY: forwards to the system allocator unchanged; only counts calls.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1)); // a thread being torn down is not the audio path
        // SAFETY: the caller's contract is passed straight through.
        unsafe { INNER.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1)); // as above
        // SAFETY: as above.
        unsafe { INNER.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1)); // as above
        // SAFETY: as above.
        unsafe { INNER.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { INNER.dealloc(ptr, layout) }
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
    let before = ALLOCATIONS.get();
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
    let after = ALLOCATIONS.get();
    assert!(acc.is_finite());
    assert_eq!(after, before, "the audio path allocated {} times", after - before);
}
