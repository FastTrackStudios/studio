//! The one allocator of this test program (a program has one). It counts each
//! thread's calls, for `architect::rt::assert_no_alloc`, and keeps the first
//! call site of an allocation or free on a thread that is being watched, for
//! `no_allocation` and `lighting_no_allocation`. Both count per thread, so the
//! tests that use them don't see each other.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    pub(super) static WATCHED: Cell<bool> = const { Cell::new(false) };
    static TRACING: Cell<bool> = const { Cell::new(false) };
    pub(super) static FOUND: Cell<Option<&'static str>> = const { Cell::new(None) };
}

struct Watching;

fn called() {
    architect::rt::__count_allocator_call();
    let _ = WATCHED.try_with(|watched| {
        if watched.get() && !TRACING.with(Cell::get) {
            // Capturing allocates: not watched while it does.
            watched.set(false);
            TRACING.with(|tracing| tracing.set(true));
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            FOUND.with(|found| found.set(Some(Box::leak(trace.into_boxed_str()))));
            TRACING.with(|tracing| tracing.set(false));
        }
    });
}

// SAFETY: forwards every allocation and deallocation directly to `System`.
unsafe impl GlobalAlloc for Watching {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        called();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        called();
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        called();
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static WATCHING: Watching = Watching;
