//! The same passage of a song, played from different places: with samples
//! that alternate, it is the same alternates each time.

use super::support::SR;

use crate::{Sampler, SamplerController, SamplerProcessor};
use audio::Audio;
use midi::{Midi, MidiEvent, Turn};
use processor::{Format, Rig};
use sampler_bank::SamplerBank;
use time::{Block, SampleRate};

const FRAMES: u32 = 256;
const VELOCITY: u8 = 100;
/// A hit each this many blocks, on the block's first frame.
const HIT: u64 = 20;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 16,
};

/// One drum on middle C with three alternates, taken in turn: each a steady
/// level of its own, so what's heard says which it is.
fn drum() -> (tempfile::TempDir, SamplerBank) {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut zones = String::new();
    for n in 0..3_u16 {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SR,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(dir.path().join(format!("hit{n}.wav")), spec).expect("create wav");
        for _ in 0..FRAMES * 4 {
            writer.write_sample(0.1 * f32::from(n + 1)).expect("write");
        }
        writer.finalize().expect("finalize wav");
        zones += &format!(
            "    {{ file hit{n}.wav, key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation Hit, rr_index {n}, rr_mode cycle }}\n"
        );
    }
    let spec = dir.path().join("library.styx");
    let text = format!("name Drum\narticulations (\n    {{ id Hit, label Hit, kind @OneShot, rr 3 }}\n)\nzones (\n{zones})\n");
    std::fs::write(&spec, text).expect("write spec");
    let mut bank = SamplerBank::new(SR);
    bank.load_instrument("drum", &spec, Some(dir.path()), "", "")
        .expect("load instrument");
    bank.preload_instrument("drum").expect("preload");
    (dir, bank)
}

/// Hit number `n`'s turn, as a song's player works it out from the hits
/// before it: every sixth begins again.
fn turn(n: u64) -> Turn {
    (1..=n).fold(Turn::first(0), |last, at| match at % 6 {
        0 => last.again(VELOCITY, at as u16),
        _ => last.next(VELOCITY).expect("a short run"),
    })
}

/// A song with a hit every [`HIT`] blocks, and the sampler playing it.
struct Song {
    _dir: tempfile::TempDir,
    _controller: SamplerController,
    processor: SamplerProcessor,
    rig: Rig,
    /// Its hits bring their turns; played live, they don't.
    turns: bool,
}

impl Song {
    fn new() -> Song {
        let (dir, bank) = drum();
        let (controller, processor) = Sampler::new(FRAMES);
        controller.play(bank).expect("room for a bank");
        let rig = Rig::new(&processor, &FORMAT);
        Song {
            _dir: dir,
            _controller: controller,
            processor,
            rig,
            turns: true,
        }
    }

    /// The level of each hit from number `from` up to `to`, playback started
    /// there: the blocks say where in the song they are.
    fn hits(&mut self, from: u64, to: u64) -> Vec<f32> {
        let mut block = Block::new(from * HIT * u64::from(FRAMES), FRAMES, SampleRate::constant(SR));
        let mut heard = Vec::new();
        for n in from * HIT..to * HIT {
            self.rig.clear_inputs(FRAMES);
            let input = self.rig.input::<Midi>(0).expect("a midi input");
            let event = match n % HIT {
                0 => Some(MidiEvent {
                    turn: self.turns.then(|| turn(n / HIT)),
                    ..MidiEvent::note_on(0, 0, 60, VELOCITY)
                }),
                8 => Some(MidiEvent::note_off(0, 0, 60)),
                _ => None,
            };
            if let Some(event) = event {
                input.push(event);
            }
            self.rig.run(&mut self.processor, &block);
            if n % HIT == 2 {
                heard.push(self.rig.output::<Audio>(0).expect("an audio output").channel(0)[0]);
            }
            block = block.next();
        }
        heard
    }
}

/// Three alternates, each heard: the set-up says what it should.
#[test]
fn a_drums_alternates_are_told_apart() {
    let heard = Song::new().hits(0, 4);
    assert!(heard.iter().all(|level| *level > 0.0), "{heard:?}");
    assert!(heard[0] != heard[1] && heard[1] != heard[2] && heard[0] != heard[2], "{heard:?}");
}

/// As an export of the passage alone does it: a sampler just loaded.
#[test]
fn a_passage_from_a_fresh_sampler_is_the_passage_in_the_whole_song() {
    let whole = Song::new().hits(0, 9);
    assert_eq!(Song::new().hits(4, 9), whole[4..], "hits 4 to 8, in {whole:?}");
}

/// The song stopped after its fifth hit, and started again at its second.
#[test]
fn a_passage_played_again_from_the_middle_is_the_same() {
    let mut song = Song::new();
    let whole = song.hits(0, 5);
    assert_eq!(song.hits(1, 5), whole[1..], "hits 1 to 4, in {whole:?}");
}

/// Four hits round and round, on three alternates.
#[test]
fn each_time_round_a_loop_is_the_same() {
    let mut song = Song::new();
    let first = song.hits(0, 4);
    assert_eq!(song.hits(0, 4), first, "the second time round");
}

/// Played live, each hit is the next alternate, also where the song's own
/// hits play between them.
#[test]
fn live_playing_keeps_its_own_count() {
    let mut song = Song::new();
    song.turns = false;
    let live = song.hits(0, 3);
    song.turns = true;
    song.hits(2, 7);
    song.turns = false;
    let on = song.hits(3, 6);
    assert_eq!(on, live, "three alternates on");
    assert!(live[0] != live[1] && live[1] != live[2] && live[0] != live[2], "{live:?}");
}
