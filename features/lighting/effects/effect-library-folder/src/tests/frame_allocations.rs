//! What a per-frame effect allocates on the lighting tick, counted by the
//! allocator: a Luau `frame` function and a phaser over sixteen fixtures,
//! frame after frame once warm.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::show::{LastGood, per_frame};
use light_effect_library::{Library, Limits, Loaded};
use show_cook::per_frame::{
    Levels, Music, MusicScratch, PerFrameAt, PerFrameClip, PerFrameEffects as _, PerFrameFixture, PerFrameTricks, Piece, SongSection,
};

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

const HEARS: &str = "return {\n\tabout = \"the kick, the chorus and the bass\",\n\tparams = { size = { default = 1, min = 0, max = 1 } },\n\tframe = function(ctx, fixture, params)\n\t\tlocal kick = ctx.hits.kick\n\t\tlocal chorus = ctx.section and ctx.section.name == \"Chorus\"\n\t\treturn { Dimmer = (kick and kick.level or 0) * (chorus and 1 or 0.5) + 0.1 * ctx.audio.tracks.Bass }\n\tend,\n}\n";

/// A song: a kick every beat, a snare every other, two sections, two
/// tracks' levels.
fn song() -> Music {
    let every = |step: usize| (0..64).step_by(step).map(|b| (b as f64, 1.0)).collect();
    let curve = (0..128).map(|h| (h % 8) as f32 / 8.0).collect::<Vec<f32>>();
    Music {
        pieces: vec![
            Piece {
                name: "kick".into(),
                hits: every(1),
            },
            Piece {
                name: "snare".into(),
                hits: every(2),
            },
        ],
        sections: vec![
            SongSection {
                name: "Verse".into(),
                from: 0.0,
                to: 8.0,
            },
            SongSection {
                name: "Chorus".into(),
                from: 8.0,
                to: 64.0,
            },
        ],
        levels: Levels {
            level: curve.clone(),
            low: curve.clone(),
            mid: curve.clone(),
            high: curve.clone(),
            tracks: vec![("Bass".into(), curve.clone()), ("Kick".into(), curve)],
        },
    }
}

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

/// Allocations a frame of `effect` makes, warm, averaged over 200 frames,
/// the song's music read for each frame as the lighting tick reads it.
fn per_frame_allocations(effect: &str) -> f64 {
    let mut library = Library::new(Limits {
        frame: std::time::Duration::from_secs(1),
        ..Limits::default()
    });
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    assert_eq!(library.load("flash", FLASH), Loaded::Ok);
    assert_eq!(library.load("hears", HEARS), Loaded::Ok);
    let clip = clip(effect);
    let mut player = per_frame(&library, &LastGood::default()).player(&[Arc::new(clip.clone())]);
    let music = song();
    let mut scratch = MusicScratch::for_music(&music);
    let mut out = Vec::with_capacity(256);
    let mut frame = |k: u32, out: &mut Vec<_>| {
        let beats = k as f32 / 20.0;
        let at = PerFrameAt {
            secs: k as f32 / 40.0,
            beats,
            bar_phase: 0.0,
            tempo: 120.0,
            music: music.at(f64::from(beats), &mut scratch),
        };
        player.frame(&clip, at, out);
    };
    for k in 0..20 {
        frame(k, &mut out);
    }
    assert_eq!(out.len(), 16, "every fixture lit");
    let before = COUNTED.with(Cell::get);
    // Through the verse into the chorus.
    for k in 20..220 {
        frame(k, &mut out);
    }
    (COUNTED.with(Cell::get) - before) as f64 / 200.0
}

/// A phaser allocates nothing a frame; a Luau `frame` function about what
/// its script makes (the table it returns, one a fixture). Before the
/// inputs were kept between frames: 68 and 88.3.
#[test]
fn a_warm_frame_allocates_little() {
    let (luau, phaser, hears) = (
        per_frame_allocations("wave"),
        per_frame_allocations("flash"),
        per_frame_allocations("hears"),
    );
    eprintln!("allocations a frame, 16 fixtures: Luau frame {luau:.1}, phaser {phaser:.1}, reading ctx.hits, section and audio {hears:.1}");
    assert!(phaser < 0.5, "a phaser frame allocates nothing ({phaser:.1})");
    assert!(luau <= 24.0, "a Luau frame allocates about one a fixture ({luau:.1})");
    assert!(hears <= 24.0, "the song's hits, section and levels add none ({hears:.1})");
}
