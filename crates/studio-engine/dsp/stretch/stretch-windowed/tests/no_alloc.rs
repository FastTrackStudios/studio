//! A windowed voice allocates in `create` and nowhere after: seek and
//! render at any ratio and pitch, watched by a counting allocator (its own
//! binary, so nothing else shares it).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use stretch_abi::{Engine, SliceSource};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

fn note() {
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = COUNT.try_with(|c| c.set(c.get() + 1));
        }
    });
}

// SAFETY: forwards every call to `System` unchanged; only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

#[test]
fn render_never_allocates() {
    let input: Vec<f32> = (0..96_000)
        .map(|n| ((n % 113) as f32 / 113.0) - 0.5)
        .collect();
    // SAFETY: the crate's vtable implements the ABI.
    let engine = unsafe { Engine::from_static(stretch_windowed::vtable()) }.expect("engine");
    let mut voice = engine.create_voice(48_000.0).expect("voice");
    let mut source = SliceSource {
        left: &input,
        right: &input,
    };
    let (mut l, mut r) = (vec![0.0_f32; 4096], vec![0.0_f32; 4096]);
    COUNT.with(|c| c.set(0));
    WATCHING.with(|w| w.set(true));
    for (ratio, semitones) in [
        (1.0, 0.0),
        (0.5, 0.0),
        (2.0, 7.0),
        (0.125, -12.0),
        (8.0, 12.0),
        (0.8, 0.0),
    ] {
        voice.seek(1_000.0, ratio, semitones, &mut source);
        for frames in [256, 1, 4096, 333, 1024] {
            voice.render(
                &mut l[..frames],
                &mut r[..frames],
                ratio,
                semitones,
                &mut source,
            );
        }
    }
    WATCHING.with(|w| w.set(false));
    assert_eq!(COUNT.with(Cell::get), 0, "render allocated");
}
