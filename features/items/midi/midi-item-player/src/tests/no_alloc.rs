//! `process` never allocates or frees, counted on the thread that runs it,
//! while what it plays changes under it: notes start and end, the playhead
//! loops round every second, and the schedule under sounding notes keeps
//! changing. The edits and the blocks take turns on the test's own thread,
//! in an order chosen by a seed (`SEED=<n>` re-runs one, `ITERATIONS=<n>`
//! tries more), so every run is the same run: no editor thread racing the
//! blocks. Also the cost per message, measured.

use std::time::Instant;

use crate::{MidiItemPlayer, schedule};
use item::{Item, ItemId, Song};
use midi::Midi;
use midi_item::{MidiItem, Note, NoteId};
use processor::{Format, Rig};
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);

/// `notes` sixteenth notes from `first`, each a sixteenth long, in an item a second long.
fn sixteenths(id: u64, first: u8, notes: u64) -> Item {
    let mut content = MidiItem::new();
    for n in 0..notes {
        content
            .notes
            .insert(NoteId(n), Note::new(n as i64 * 240, 240, first.wrapping_add(n as u8) & 0x7f, 100));
    }
    content.item(ItemId(id), TrackId(1), 0.0, 1.0)
}

fn song_schedule(items: &[Item]) -> crate::Schedule {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let timebases = Timebases::default();
    let items: Vec<&Item> = items.iter().collect();
    schedule(&items, &Song::new(&tempo, &timebases), RATE)
}

deterministic::test! {
    iterations = 16;
    fn processing_allocates_nothing_while_the_document_changes(seed) {
        let (controller, mut processor) = MidiItemPlayer::pair();
        let format = Format { max_frames: 256, channels: 0, events: 64 };
        let mut rig = Rig::new(&processor, &format);
        let mut rng = seed.rng();
        let mut asked = crate::by_hand::Asked::default();
        let (mut block, mut heard, mut edits) = (Block::new(0, 256, RATE), 0_usize, 0_u64);
        for n in 0..4_000_i64 {
            // Before this block the editor publishes nothing, one schedule or
            // several (a value the processor never took is replaced): the
            // seed says which. Building them allocates, outside the count.
            for _ in 0..[0, 0, 1, 3][rng.index(4)] {
                let items: Vec<Item> = (0..1 + edits % 4).map(|i| sixteenths(i, (edits % 100) as u8 + i as u8 * 7, 8)).collect();
                controller.play(song_schedule(&items));
                edits += 1;
            }
            if rng.index(8) == 0 {
                let notes: Vec<[u8; 3]> = (0..rng.index(5)).map(|note| [60 + note as u8, 100, 0]).collect();
                asked.hear(&notes, 2_000, rng.index(2) == 0);
                controller.set_asked(asked);
            }
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256) % 48_000),
                    playing: n % 1_000 < 900,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            architect::rt::assert_no_alloc(|| rig.run(&mut processor, &block));
            heard += rig.output::<Midi>(0).map_or(0, |out| out.len());
            block = block.next();
        }
        assert!(edits > 0 && heard > 0, "it played {heard} messages while {edits} edits were published");
    }
}

/// What one message costs on the real-time thread: a block of 256 frames
/// holding 32 notes (64 messages, the most one port holds), run many times.
/// Prints the number; the bound only catches a gross regression. A speed is
/// the machine's, so it's run on purpose, not by `cargo test`.
#[test]
#[ignore = "a speed, not a behaviour: run in release on an idle machine, `cargo test --release -p midi-item-player --test no_alloc a_message -- --ignored --nocapture`"]
fn a_message_costs_well_under_a_microsecond() {
    let (controller, mut processor) = MidiItemPlayer::pair();
    let format = Format {
        max_frames: 256,
        channels: 0,
        events: 64,
    };
    let mut rig = Rig::new(&processor, &format);
    // 32 notes a tick long (25 frames at 120 bpm and 48 kHz), four to a
    // tick, so every note-on and note-off falls inside the first 256 frames.
    let mut content = MidiItem::new();
    for n in 0..32_i64 {
        content.notes.insert(NoteId(n as u64), Note::new(n / 4, 1, 40 + n as u8, 100));
    }
    controller.play(song_schedule(&[content.item(ItemId(1), TrackId(1), 0.0, 1.0)]));
    let block = Block::new(0, 256, RATE);
    let mut messages = 0_usize;
    let runs = 20_000;
    let started = Instant::now();
    for n in 0..runs {
        rig.clear_inputs(256);
        if let Some(input) = rig.input::<Timeline>(0) {
            // Each block is the same 256 frames: a seek back to 0 every time.
            input.push(TimelineEvent {
                offset: 0,
                position: Samples(0),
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
        if n == 0 {
            messages = rig.output::<Midi>(0).map_or(0, |out| out.len());
        }
    }
    let per_block = started.elapsed().as_nanos() as f64 / f64::from(runs);
    let per_message = per_block / messages.max(1) as f64;
    println!("{messages} messages a block: {per_block:.0} ns a block, {per_message:.1} ns a message");
    assert!(messages >= 32, "the block holds the notes ({messages})");
    assert!(per_message < 1_000.0, "{per_message:.1} ns a message");
}
