//! Zero heap allocation or free on the real-time lighting evaluation, stamping,
//! and DMX outlet paths, running the full recital show (`Out of the Black` on
//! `room138-cbu`).

#[path = "lighting_support/mod.rs"]
mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use dmx::{Dmx, DmxEvent};
use dmx_outlet::DmxOutlet;
use light_safety::SafetyRules;
use processor::{Events, Format, Rig};
use show_cook::Stage;
use show_cook::items::lists;
use show_cook::live_items::{ItemLights, PlayingItems};
use show_cook::tick;
use support::import_out_of_the_black;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

thread_local! {
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    static TRACING: Cell<bool> = const { Cell::new(false) };
    static FOUND: Cell<Option<&'static str>> = const { Cell::new(None) };
}

struct Watching;

fn called() {
    let _ = WATCHED.try_with(|watched| {
        if watched.get() && !TRACING.with(Cell::get) {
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
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        called();
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        called();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Watching = Watching;

fn watch<R>(label: &str, f: impl FnOnce() -> R) -> R {
    FOUND.with(|found| found.set(None));
    WATCHED.with(|w| w.set(true));
    let out = f();
    WATCHED.with(|w| w.set(false));
    if let Some(trace) = FOUND.with(Cell::get) {
        panic!("unexpected heap allocation/free during {label}:\n{trace}");
    }
    out
}

#[test]
fn recital_show_evaluation_stamping_and_outlet_never_allocate() {
    let imported = import_out_of_the_black();
    let project = &imported.project;
    let rig = show_import::pairing::rig(project);
    let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
    let cue_lists = lists(&rig.show.lists);
    let all_items: Vec<item::Item> = project.items.all().to_vec();
    let rate = SampleRate::constant(48_000);
    let hz = 40u32;

    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &cue_lists,
        items: &all_items,
        tempo: &project.tempo,
        rate,
        hz,
        hand: None,
    })
    .with_safety(&SafetyRules::default());

    // 1. Direct ItemLights::evaluate across 1,000 frames (25 seconds of active show)
    //    including jumps and continuous playback.
    lights.evaluate(800);
    watch("ItemLights::evaluate (1000 frames)", || {
        for k in 801..1801 {
            let _ = lights.evaluate(k);
        }
        // Jump backwards & forwards to test replay_hits without allocating.
        let _ = lights.evaluate(400);
        let _ = lights.evaluate(1200);
    });

    // 2. Tick::step + Stamp::block + DmxOutletProcessor::process with zero allocations.
    let (mut control, mut tick, mut stamp) = tick::link::<ItemLights>(rate.hz(), hz);
    assert!(control.publish(lights).is_ok(), "publish lights");

    let (_outlet_ctrl, mut outlet_proc) = DmxOutlet::pair();
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 2048,
    };
    let mut outlet = Rig::new(&outlet_proc, &format);
    let mut dmx_events = Events::<DmxEvent>::with_capacity(2048);
    let mut timeline = Events::<TimelineEvent>::with_capacity(16);

    let timeline_event = |pos: i64| TimelineEvent {
        offset: 0,
        position: Samples(pos),
        playing: true,
        bpm: 120.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    };

    // Prime one block so Tick takes the published version.
    let mut clock = 0u64;
    let mut pos = 30 * 48_000i64;
    let mut step_once = |clock: u64, pos: i64| {
        timeline.clear();
        timeline.push(timeline_event(pos));
        dmx_events.clear();
        let block = Block::new(clock, 256, rate);
        stamp.block(&block, &timeline, &mut dmx_events, Some(&mut tick));
        outlet.clear_inputs(256);
        if let Some(in_dmx) = outlet.input::<Dmx>(0) {
            for ev in dmx_events.iter() {
                in_dmx.push(*ev);
            }
        }
        if let Some(in_tl) = outlet.input::<Timeline>(1) {
            for ev in timeline.iter() {
                in_tl.push(*ev);
            }
        }
        outlet.run(&mut outlet_proc, &block);
    };

    step_once(clock, pos);
    clock += 256;
    pos += 256;

    watch("Tick + Stamp + DmxOutlet (400 blocks)", || {
        for _ in 0..400 {
            step_once(clock, pos);
            clock += 256;
            pos += 256;
        }
    });
}
