//! The guide instrument: old Studio's synthesized kit, each note's sound
//! from its own frame, one voice a sound, the count giving way to the cue,
//! the voices 8 dB under the click; a kit read from the FTS-GUIDE layout
//! (generated stand-in sounds: the recordings are the owner's and aren't
//! shipped).

use crate::{GuideInstrument, Kit, VOICE_GAIN};
use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_conventions::{Cue, click, count};
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 512;

processor_conformance::suite!(|| GuideInstrument::new(Kit::synthesized(RATE)));

/// The instrument run for `blocks` blocks, handed `notes` (frame, note,
/// velocity) on their frames; its left channel and its right.
fn play(kit: Kit, notes: &[(u64, u8, u8)], blocks: u32) -> (Vec<f32>, Vec<f32>) {
    let mut instrument = GuideInstrument::new(kit);
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 64,
    };
    let mut rig = Rig::new(&instrument, &format);
    let mut block = Block::new(0, BLOCK, SampleRate::constant(RATE));
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for _ in 0..blocks {
        rig.clear_inputs(BLOCK);
        let midi = rig.input::<Midi>(0).unwrap();
        for (frame, note, velocity) in notes {
            if let Some(offset) = block.offset_of(*frame) {
                assert!(midi.push(MidiEvent {
                    offset,
                    bytes: [0x90, *note, *velocity],
                    turn: None,
                }));
            }
        }
        rig.run(&mut instrument, &block);
        let out = rig.output::<Audio>(0).unwrap();
        left.extend_from_slice(out.channel(0));
        right.extend_from_slice(out.channel(1));
        block = block.next();
    }
    (left, right)
}

#[test]
fn old_studio_s_synthesized_kit() {
    let kit = Kit::synthesized(RATE);
    let lengths: Vec<usize> = kit.click.iter().map(|s| s.as_ref().unwrap().len()).collect();
    assert_eq!(lengths, [1_440, 864, 576, 864, 1_680], "30, 18, 12, 18 and 35 ms at 48 kHz");
    assert!(kit.counts.iter().all(|s| s.as_ref().unwrap().len() == 2_640), "55 ms each");
    assert!(kit.cues.iter().all(Option::is_none), "no spoken cue without recordings");
    let peak = |s: &[f32]| s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let beat = kit.click[0].as_ref().unwrap();
    assert_eq!(beat[0], 0.0, "a sine from zero");
    assert!(peak(beat) < 0.5 && peak(beat) > 0.4, "under its gain of 0.5: {}", peak(beat));
}

#[test]
fn a_note_sounds_from_its_frame_on_both_channels() {
    let (left, right) = play(Kit::synthesized(RATE), &[(700, click::ACCENT, 112)], 6);
    assert!(left[..700].iter().all(|s| *s == 0.0), "silent before");
    let accent = Kit::synthesized(RATE).click[4].clone().unwrap();
    assert_eq!(
        &left[700..700 + accent.len()],
        &accent[..],
        "the accent, sample for sample, at unity"
    );
    assert!(left[700 + accent.len()..].iter().all(|s| *s == 0.0), "and done");
    assert_eq!(left, right);
}

#[test]
fn a_sound_started_again_cuts_itself_and_others_play_on() {
    let beat = Kit::synthesized(RATE).click[0].clone().unwrap();
    let (left, _) = play(Kit::synthesized(RATE), &[(0, click::BEAT, 96), (100, click::BEAT, 96)], 2);
    assert_eq!(left[100], beat[0], "the beat from its top again at 100");
    assert_eq!(left[150], beat[50]);
}

#[test]
fn the_count_is_8_db_under_and_gives_way_to_a_cue() {
    let one = Kit::synthesized(RATE).counts[0].clone().unwrap();
    let (left, _) = play(Kit::synthesized(RATE), &[(0, count::note(1).unwrap(), 96)], 6);
    assert_eq!(left[10], one[10] * VOICE_GAIN);
    let (under, _) = play(
        Kit::synthesized(RATE),
        &[(0, count::note(1).unwrap(), count::UNDER_CUE_VELOCITY)],
        6,
    );
    assert!(under.iter().all(|s| *s == 0.0), "the cue on its moment says the word");
}

#[test]
fn a_cue_cuts_the_cue_before_and_unknown_notes_are_silent() {
    let mut kit = Kit::synthesized(RATE);
    let verse: Box<[f32]> = (0..2_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    let chorus: Box<[f32]> = (0..2_000).map(|i| (i as f32 * 0.02).cos() * 0.5).collect();
    kit.cues[0] = Some(verse.clone());
    kit.cues[1] = Some(chorus.clone());
    let (left, _) = play(kit, &[(0, Cue::Verse.note(), 96), (500, Cue::Chorus.note(), 96), (900, 40, 100)], 6);
    assert_eq!(left[499], verse[499] * VOICE_GAIN);
    assert_eq!(left[600], chorus[100] * VOICE_GAIN, "the verse cut: one voice speaks");
}

fn write(path: &std::path::Path, samples: &[f32], rate: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for s in samples {
        writer.write_sample(*s).unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn a_kit_in_the_fts_guide_layout_reads_and_what_it_lacks_is_synthesized() {
    let dir = tempfile::tempdir().unwrap();
    let low: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
    let high: Vec<f32> = (0..200).map(|i| -(i as f32) / 200.0).collect();
    write(&dir.path().join("Click/Cowbell/New Click -  Cowbell-quarter.wav"), &low, RATE);
    write(&dir.path().join("Click/Cowbell/New Click -  Cowbell-eighth.wav"), &high, RATE);
    write(&dir.path().join("Counts/English Female - 3.wav"), &low, RATE);
    write(&dir.path().join("Guide/English Female - Pre Chorus.wav"), &high, 24_000);
    let kit = Kit::from_folder(dir.path(), RATE);
    assert_eq!(kit.click[0].as_deref(), Some(&high[..]), "the eighth on the beat");
    assert_eq!(kit.click[1].as_deref(), Some(&low[..]), "the quarter off it");
    assert_eq!(kit.click[4].as_deref(), Some(&high[..]), "the bar's first as any beat");
    assert_eq!(kit.click[2], Kit::synthesized(RATE).click[2], "no sixteenth: synthesized");
    assert_eq!(kit.counts[2].as_deref(), Some(&low[..]));
    assert_eq!(kit.counts[0], Kit::synthesized(RATE).counts[0]);
    let pre = kit.cues[usize::from(Cue::PreChorus.note() - 84)]
        .as_ref()
        .expect("Pre Chorus, as the library spells it");
    assert_eq!(pre.len(), 400, "24 kHz taken to 48");
    assert!(kit.cues[0].is_none(), "no verse recording: silent, as old Studio was");
}

#[test]
fn a_note_on_the_early_channel_sounds_as_if_begun_a_frame_before() {
    let beat = Kit::synthesized(RATE).click[0].clone().unwrap();
    let mut instrument = GuideInstrument::new(Kit::synthesized(RATE));
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 64,
    };
    let mut rig = Rig::new(&instrument, &format);
    rig.clear_inputs(BLOCK);
    let early = 0x90 | midi_conventions::EARLY_CHANNEL;
    assert!(rig.input::<Midi>(0).unwrap().push(MidiEvent {
        offset: 100,
        bytes: [early, click::BEAT, 96],
        turn: None,
    }));
    rig.run(&mut instrument, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let left = rig.output::<Audio>(0).unwrap().channel(0).to_vec();
    assert_eq!(beat[0], 0.0);
    assert!(left[..100].iter().all(|s| *s == 0.0));
    assert_eq!(
        &left[100..BLOCK as usize],
        &beat[1..BLOCK as usize - 99],
        "from its second sample on frame 100: begun on 99"
    );
}

/// A spoken cue comes from the kit read when its instrument was made: said
/// as often as it's asked, and as its file is now the next time one is made.
#[test]
fn a_spoken_cue_is_said_again_from_the_kit_and_a_changed_file_by_the_next_kit() {
    let dir = tempfile::tempdir().unwrap();
    let verse = dir.path().join("Guide/English Female - Verse.wav");
    write(&verse, &[0.5; 100], RATE);
    let note = Cue::Verse.note();
    let said = |kit: Kit| play(kit, &[(0, note, 127), (600, note, 127)], 3).0;
    let kit = Kit::from_folder(dir.path(), RATE);
    write(&verse, &[0.25; 200], RATE);
    let before = said(kit);
    let after = said(Kit::from_folder(dir.path(), RATE));
    for at in [0, 600] {
        assert_eq!((before[at + 99], before[at + 100]), (0.5 * VOICE_GAIN, 0.0));
        assert_eq!((after[at + 199], after[at + 200]), (0.25 * VOICE_GAIN, 0.0));
    }
}
