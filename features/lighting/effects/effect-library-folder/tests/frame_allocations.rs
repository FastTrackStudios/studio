//! What a per-frame effect allocates on the lighting tick, counted by the
//! allocator: a Luau `frame` function and a phaser over sixteen fixtures,
//! frame after frame once warm.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;

use effect_library_folder::show::{LastGood, per_frame};
use light_effect_library::{Library, Limits, Loaded};
use show_cook::per_frame::{PerFrameAt, PerFrameClip, PerFrameEffects as _, PerFrameFixture, PerFrameTricks};

struct Counting;

thread_local! {
    static COUNTED: Cell<u64> = const { Cell::new(0) };
}

// SAFETY: every call goes straight to `System`; the count is a thread-local add.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNTED.try_with(|c| c.set(c.get() + 1));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = COUNTED.try_with(|c| c.set(c.get() + 1));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const WAVE: &str = "return {\n\tabout = \"a dimmer wave\",\n\tparams = { size = { default = 1, min = 0, max = 1 } },\n\tframe = function(ctx, fixture, params)\n\t\treturn { Dimmer = params.size * (0.5 + 0.5 * math.sin(ctx.beats + math.rad(fixture.phase))) }\n\tend,\n}\n";
const FLASH: &str = "return {\n\tabout = \"on two beats, off two\",\n\tphaser = { speed = { beats = 4 }, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } },\n}\n";

fn clip(effect: &str) -> PerFrameClip {
    PerFrameClip {
        effect: effect.into(),
        matricks: None,
        tricks: Some(PerFrameTricks {
            phase: Some((0.0, 360.0)),
            ..PerFrameTricks::default()
        }),
        params: BTreeMap::from([("size".to_string(), 0.8)]),
        fixtures: (1..=16)
            .map(|chan| PerFrameFixture {
                chan,
                place: [chan as f32, 0.0, 3.0],
                groups: vec!["Pars".into(), "Front".into()],
                can: vec![fixture::Attribute::Dimmer],
            })
            .collect(),
    }
}

/// Allocations a frame of `effect` makes, warm, averaged over 200 frames.
fn per_frame_allocations(effect: &str) -> f64 {
    let mut library = Library::new(Limits {
        frame: std::time::Duration::from_secs(1),
        ..Limits::default()
    });
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    assert_eq!(library.load("flash", FLASH), Loaded::Ok);
    let mut player = per_frame(&library, &LastGood::default()).player();
    let clip = clip(effect);
    let mut out = Vec::with_capacity(256);
    let at = |k: u32| PerFrameAt {
        secs: k as f32 / 40.0,
        beats: k as f32 / 20.0,
        bar_phase: 0.0,
        tempo: 120.0,
    };
    for k in 0..20 {
        player.frame(&clip, at(k), &mut out);
    }
    assert_eq!(out.len(), 16, "every fixture lit");
    let before = COUNTED.with(Cell::get);
    for k in 20..220 {
        player.frame(&clip, at(k), &mut out);
    }
    (COUNTED.with(Cell::get) - before) as f64 / 200.0
}

/// A phaser allocates nothing a frame; a Luau `frame` function about what
/// its script makes (the table it returns, one a fixture). Before the
/// inputs were kept between frames: 68 and 88.3.
#[test]
fn a_warm_frame_allocates_little() {
    let (luau, phaser) = (per_frame_allocations("wave"), per_frame_allocations("flash"));
    eprintln!("allocations a frame, 16 fixtures: Luau frame {luau:.1}, phaser {phaser:.1}");
    assert!(phaser < 0.5, "a phaser frame allocates nothing ({phaser:.1})");
    assert!(luau <= 24.0, "a Luau frame allocates about one a fixture ({luau:.1})");
}
