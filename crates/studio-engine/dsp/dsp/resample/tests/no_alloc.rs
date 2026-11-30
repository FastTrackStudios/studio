//! The resampler never allocates after `Resampler::new`: every mode, at
//! changing rates, through prepare, convert, flush and reset. A counting
//! global allocator watches this thread (its own binary, so nothing else
//! shares the allocator).
#![allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on known-small values"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use dsp::resample::{Mode, Resampler};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    // `try_with`: the thread-locals may already be gone at thread exit.
    let _ = WATCHING.try_with(|watching| {
        if watching.get() {
            let _ = COUNT.try_with(|count| count.set(count.get() + 1));
        }
    });
}

// SAFETY: forwards every call to `System` unchanged; only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: the caller's contract, passed on.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Allocations made on this thread while `f` runs.
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|count| count.set(0));
    WATCHING.with(|watching| watching.set(true));
    f();
    WATCHING.with(|watching| watching.set(false));
    COUNT.with(Cell::get)
}

#[test]
fn nothing_allocates_after_new() {
    let input: Vec<f32> = (0..200_000)
        .map(|n| ((n % 97) as f32 / 97.0) - 0.5)
        .collect();
    let mut out = vec![0.0_f32; 2 * 2048];
    for mode in Mode::ALL {
        let mut rs = Resampler::new(mode, 2, 1024, 4.0);
        let counted = allocations(|| {
            let mut read = 0;
            for (step, (rate_in, rate_out)) in [
                (44_100.0, 48_000.0),
                (96_000.0, 48_000.0),
                (48_000.0, 48_000.0),
                (48_000.0 * 3.9, 48_000.0),
                (22_050.0, 48_000.0),
                (48_000.0 * 0.537, 48_000.0),
            ]
            .into_iter()
            .enumerate()
            {
                rs.set_rates(rate_in, rate_out);
                for block in [1024, 1, 333, 1024, 64] {
                    let slot = rs.prepare(block);
                    let have = slot.len().min(input.len() - read);
                    slot[..have].copy_from_slice(&input[read..read + have]);
                    read = (read + have) % 100_000;
                    rs.resample_out(&mut out, have / 2, block);
                }
                // A flush, then a reset as on a seek.
                let _ = rs.prepare(512);
                rs.resample_out(&mut out, 0, 1024);
                rs.reset(if step % 2 == 0 { 0.0 } else { 0.25 });
                let _ = rs.current_latency();
            }
            rs.set_feed_mode(true);
            for block in [700, 1, 1024] {
                let slot = rs.prepare(block);
                let have = slot.len();
                slot.copy_from_slice(&input[..have]);
                rs.resample_out(&mut out, have / 2, 2048);
            }
        });
        assert_eq!(counted, 0, "{mode:?} allocated {counted} times after new");
    }
}
