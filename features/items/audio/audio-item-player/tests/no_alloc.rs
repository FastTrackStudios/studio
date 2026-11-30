//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread changes what it plays as fast as it can.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio_item::AudioItem;
use audio_item_player::{AudioItemPlayer, clip};
use item::{Fade, ItemId};
use media::Decoded;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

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
    let editor = {
        let (done, media) = (done.clone(), media.clone());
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
            }
            n
        })
    };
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
                    metronome: false,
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
