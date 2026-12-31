//! The guide instrument's `process` never allocates or frees, counted on the
//! thread that runs it: the click, the count and the cues starting on frames
//! of the block, cutting themselves and one another, on the early channel
//! too, and notes it has no sound for.

architect::rt::count_allocations!();

use crate::{GuideInstrument, Kit};
use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_conventions::{Cue, click, count};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 512;

#[test]
fn a_block_allocates_nothing_while_clicks_counts_and_cues_start_cut_and_end() {
    let mut kit = Kit::synthesized(RATE);
    // Two spoken cues, recorded: the synthesized kit has none.
    kit.cues[0] = Some((0..9_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect());
    kit.cues[1] = Some((0..9_000).map(|i| (i as f32 * 0.02).cos() * 0.5).collect());
    let mut instrument = GuideInstrument::new(kit);
    let hand = instrument.hand();
    let mut rig = Rig::new(
        &instrument,
        &Format {
            max_frames: BLOCK,
            channels: 2,
            events: 64,
        },
    );
    let notes = [
        click::ACCENT,
        click::BEAT,
        click::EIGHTH,
        click::SIXTEENTH,
        click::TRIPLET,
        count::note(1).unwrap(),
        count::note(4).unwrap(),
        Cue::Verse.note(),
        Cue::Chorus.note(),
        // No sound for it: ignored.
        40,
    ];
    let early = 0x90 | midi_conventions::EARLY_CHANNEL;
    let loudest = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, BLOCK, SampleRate::constant(RATE));
        let mut loudest = 0.0_f32;
        for n in 0..6_000_u32 {
            rig.clear_inputs(BLOCK);
            let midi = rig.input::<Midi>(0).expect("a MIDI input");
            // Three notes a block, from the table, on frames of it, a velocity of 0 now and then.
            for k in 0..3_u32 {
                let note = notes[((n + k * 3) as usize) % notes.len()];
                let velocity = if (n + k) % 11 == 0 { 0 } else { 40 + ((n * 13 + k) % 87) as u8 };
                let status = if (n + k) % 5 == 0 { early } else { 0x90 };
                midi.push(MidiEvent {
                    offset: 40 + 150 * k,
                    bytes: [status, note, velocity],
                    turn: None,
                });
            }
            if n % 50 == 0 {
                hand.strike(Cue::Verse.note());
            }
            rig.run(&mut instrument, &block);
            if let Some(out) = rig.output::<Audio>(0) {
                loudest = out.channel(0).iter().fold(loudest, |loudest, sample| loudest.max(sample.abs()));
            }
            block = block.next();
        }
        loudest
    });
    assert!(loudest > 0.0, "it played");
}
