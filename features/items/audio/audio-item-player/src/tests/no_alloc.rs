//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread changes what it plays as fast as it can.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
};

use crate::{AudioItemPlayer, clip};
use audio_item::AudioItem;
use item::{Fade, ItemId};
use media::Decoded;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
#[test]
fn processing_allocates_nothing_while_the_document_changes() {
    let rate = SampleRate::constant(48_000);
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![vec![0.5; 48_000], vec![0.25; 48_000]]));
    let (controller, mut processor) = AudioItemPlayer::pair();
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&processor, &format);
    let done = Arc::new(AtomicBool::new(false));
    // An edit with something in it is published before any block runs: on a
    // busy computer the editor may not get to run while the blocks play.
    let published = Arc::new(AtomicU64::new(0));
    let editor = {
        let (done, published, media) = (done.clone(), published.clone(), media.clone());
        thread::spawn(move || {
            let mut n = 0_u64;
            while !done.load(Ordering::Relaxed) {
                let items = (0..n % 50).map(|i| {
                    let mut item = AudioItem::new("a.wav").item(ItemId(i), TrackId(1), i as f64 * 0.01, 0.5);
                    item.fade_in = Fade::linear(0.01);
                    item
                });
                controller.play(
                    items
                        .filter_map(|item| clip(&item, rate, |_| Some(media.clone())))
                        .collect::<Vec<_>>(),
                );
                n += 1;
                published.store(n, Ordering::Release);
            }
            n
        })
    };
    while published.load(Ordering::Acquire) < 2 {
        thread::yield_now();
    }
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, rate);
        let mut peak = 0.0_f32;
        for n in 0..20_000_i64 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256) % 48_000),
                    playing: true,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            peak = rig
                .output::<audio::Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    assert!(edits > 0 && peak > 0.0, "it played while {edits} edits were published");
}

#[test]
fn warped_reversed_looped_and_shifted_items_allocate_nothing_while_the_document_changes() {
    // Every way of reading at once (varispeed, the vocoder for a kept-pitch
    // rate and a pitch shift, reversed, looped, stretch markers), every
    // item's envelopes (volume, pan, mute, a pitch curve), the
    // editor publishing new clips (new voices, built and freed on its
    // side) as fast as it can, the playhead jumping every 500 blocks.
    let rate = SampleRate::constant(48_000);
    let wave: Vec<f32> = (0..96_000).map(|n| ((n as f32) * 0.03).sin() * 0.5).collect();
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![wave.clone(), wave]));
    let (controller, mut processor) = AudioItemPlayer::pair();
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&processor, &format);
    let done = Arc::new(AtomicBool::new(false));
    // The first clips are published before any block runs: building six
    // vocoders takes the editor longer than 8,000 blocks take to play.
    let published = Arc::new(AtomicBool::new(false));
    let editor = {
        let (done, published, media) = (done.clone(), published.clone(), media.clone());
        thread::spawn(move || {
            let mut n = 0_u64;
            while !done.load(Ordering::Relaxed) {
                let items = (0..6u64).map(|i| {
                    let mut item = AudioItem::new("a.wav").item(ItemId(i), TrackId(1), i as f64 * 0.05, 0.5);
                    item.fade_in = Fade::linear(0.01);
                    match i {
                        0 => (item.rate, item.preserve_pitch) = (1.5 + (n % 3) as f64 * 0.1, true),
                        1 => (item.rate, item.preserve_pitch) = (0.5, false),
                        2 => item.pitch = 3.0 + (n % 2) as f64,
                        3 => (item.reversed, item.rate, item.preserve_pitch) = (true, 1.25, true),
                        4 => (item.loop_source, item.rate, item.preserve_pitch) = (true, 2.0, false),
                        _ => item.stretch_markers = vec![item::StretchMarker::new(0.0, 0.0), item::StretchMarker::new(0.25, 0.4)],
                    }
                    item
                });
                // Every item's envelopes too: volume, pan and mute on each,
                // a pitch curve on the shifted one.
                let curves = |i: u64| item::ItemCurves {
                    origin: i as f64 * 0.05,
                    volume: vec![curve::Point::new(0.0, 1.0), curve::Point::new(0.5, 0.25)],
                    // Along the fader, as REAPER's are: a gain worked out each frame.
                    volume_scaling: curve::Scaling::Fader,
                    pan: vec![curve::Point::new(0.0, -0.5), curve::Point::new(0.5, 0.5)],
                    mute: vec![curve::Point::new(0.0, 0.0)],
                    pitch: if i == 2 {
                        vec![curve::Point::new(0.0, 0.0), curve::Point::new(0.5, 7.0)]
                    } else {
                        Vec::new()
                    },
                    takes: Vec::new(),
                };
                controller.play(
                    items
                        .filter_map(|item| crate::clip_with(&item, rate, |_| Some(media.clone()), None, Some(&curves(item.id.0))))
                        .collect::<Vec<_>>(),
                );
                published.store(true, Ordering::Release);
                n += 1;
            }
            n
        })
    };
    while !published.load(Ordering::Acquire) {
        thread::yield_now();
    }
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, rate);
        let mut peak = 0.0_f32;
        for n in 0..8_000_i64 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                let jump = if n % 500 == 499 { 7_000 } else { 0 };
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256 + jump) % 48_000),
                    playing: true,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            peak = rig
                .output::<audio::Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    assert!(edits > 0 && peak > 0.0, "it played while {edits} edits were published");
}

#[test]
fn pitch_kept_at_a_correction_rate_allocates_nothing() {
    // Following: the rate pulled either way, a jump every 300 blocks, the
    // editor publishing as fast as it can.
    let rate = SampleRate::constant(48_000);
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![vec![0.5; 48_000], vec![0.25; 48_000]]));
    let (controller, processor) = AudioItemPlayer::pair();
    let keep = crate::KeepPitch::default();
    keep.set(true);
    let mut processor = processor.keeping_pitch(&keep, rate);
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&processor, &format);
    let done = Arc::new(AtomicBool::new(false));
    let editor = {
        let (done, media) = (done.clone(), media.clone());
        thread::spawn(move || {
            let mut n = 0_u64;
            while !done.load(Ordering::Relaxed) {
                let items = (0..1 + n % 20).map(|i| AudioItem::new("a.wav").item(ItemId(i), TrackId(1), i as f64 * 0.01, 0.9));
                controller.play(
                    items
                        .filter_map(|item| clip(&item, rate, |_| Some(media.clone())))
                        .collect::<Vec<_>>(),
                );
                n += 1;
            }
            n
        })
    };
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, rate);
        let (mut peak, mut place) = (0.0_f32, 0.0_f64);
        for n in 0..10_000_i64 {
            let speed = if (n / 1_000) % 2 == 0 { 1.01 } else { 0.99 };
            if n % 300 == 0 {
                place = 100.0;
            }
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                let whole = place.floor();
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples(whole as i64),
                    playing: true,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: speed,
                    fraction: place - whole,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            place += 256.0 * speed;
            peak = rig
                .output::<audio::Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    assert!(edits > 0 && peak > 0.0, "it played while {edits} edits were published");
}

#[test]
fn pitch_preserved_at_any_rate_allocates_nothing() {
    // A track's vocoder starting, sleeping, leaving and starting again: the
    // rate changed, a jump every 300 blocks, the editor publishing.
    let rate = SampleRate::constant(48_000);
    let media = Arc::new(Decoded::new(48_000, 48_000, vec![vec![0.5; 48_000], vec![0.25; 48_000]]));
    let (controller, processor) = AudioItemPlayer::pair();
    let keep = crate::KeepPitch::default();
    keep.stretch(true);
    let mut processor = processor.keeping_pitch(&keep, rate);
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&processor, &format);
    let done = Arc::new(AtomicBool::new(false));
    let editor = {
        let (done, media) = (done.clone(), media.clone());
        thread::spawn(move || {
            let mut n = 0_u64;
            while !done.load(Ordering::Relaxed) {
                let items = (0..1 + n % 20).map(|i| AudioItem::new("a.wav").item(ItemId(i), TrackId(1), i as f64 * 0.01, 0.9));
                controller.play(
                    items
                        .filter_map(|item| clip(&item, rate, |_| Some(media.clone())))
                        .collect::<Vec<_>>(),
                );
                n += 1;
            }
            n
        })
    };
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, rate);
        let (mut peak, mut place) = (0.0_f32, 0.0_f64);
        for n in 0..3_000_i64 {
            let speed = [0.8, 1.0, 0.5, 2.0, 1.01][(n / 100 % 5) as usize];
            if n % 300 == 0 {
                place = 100.0;
            }
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                let whole = place.floor();
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples(whole as i64),
                    playing: true,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: speed,
                    fraction: place - whole,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            rig.run(&mut processor, &block);
            place += 256.0 * speed;
            peak = rig
                .output::<audio::Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let edits = editor.join().expect("the editor finished");
    assert!(edits > 0 && peak > 0.0, "it played while {edits} edits were published");
}
