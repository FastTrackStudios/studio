//! What makes the guide heard: the instrument on the guide's Click, Count
//! and Guide tracks (`fts:guide`). It takes a track's MIDI and, for every
//! note-on in `midi-conventions`' layout, starts that note's sound from its
//! [`Kit`] on the note's own frame. It's old Studio's `GuideEngine` in MIDI
//! mode (`engine-domain/src/guide/engine/engine.rs:492`, as
//! `engine-runtime/src/guide_instrument.rs` ran it at `6985ad98f`), sound for
//! sound:
//!
//! - one voice per sound: a note starts its sound from the top, cutting the
//!   one still sounding (the five click sounds, the eight counts and the
//!   spoken cue each have their own);
//! - the click at unity, the count and the cues 8 dB under it
//!   ([`VOICE_GAIN`]);
//! - a mono sound on both channels;
//! - a note on [`midi_conventions::EARLY_CHANNEL`] starts its sound a frame
//!   in, as if begun a frame before (exactly that, for a sound whose first
//!   sample is 0, as every synthesized one is). This reproduces old
//!   Studio's reference renders, whose renderer played some notes a frame
//!   early (a fault); never used in a project, whose guide has no note on
//!   that channel;
//! - a count note at [`count::UNDER_CUE_VELOCITY`] is silent: the cue on the
//!   same moment says the word instead (old Studio sounded it again only
//!   while the Guide track was muted; here it's always the cue's).
//!
//! Why not the sampler: the owner's rule is one sampler, and this is a
//! sampler's job; but the guide's sound in old Studio was this exact
//! one-shot engine, with no envelope, voice stealing or pan law, and the
//! as-opened references were rendered through it. Played this way the guide
//! can match them sample for sample; `sampler-engine` with a preset could
//! only come near. When the references stop mattering, a [`Kit`] is a
//! sampler preset's worth of data (a sample per note) and can move there.
//!
//! **The kit** ([`Kit`]): a sample per sound. [`Kit::synthesized`] is old
//! Studio's synthesized set (`samples/bank.rs:328` `synthesize_defaults`),
//! what it played with no sample library, and what the references were
//! rendered with: decaying sine ticks for the click and the count, no
//! spoken cues. [`Kit::from_folder`] reads the FTS-GUIDE library's layout
//! (`Click/Cowbell/…`, `Counts/English Female - <n>.wav`,
//! `Guide/English Female - <Cue>.wav`): old Studio's recordings, which are
//! the owner's (`~/.config/fts/guide-samples`) and aren't shipped; a sound
//! the folder lacks is synthesized, as old Studio did.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use audio::Audio;
use midi::{Midi, MidiEvent};
use midi_conventions::{Cue, click, count};
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;

/// The count's and the cues' level against the click's: 8 dB under
/// (`guide_instrument.rs:173`).
pub const VOICE_GAIN: f32 = 0.398;

/// One sound, mono, at the engine's rate.
pub type Sound = Box<[f32]>;

/// The click's five sounds, in old Studio's mixing order.
const CLICKS: usize = 5;
const CUES: usize = 19;

/// A sample per sound.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kit {
    /// Beat, eighth, sixteenth, triplet, accent.
    pub click: [Option<Sound>; CLICKS],
    /// "One" to "eight".
    pub counts: [Option<Sound>; 8],
    /// A spoken cue per [`Cue`], in its note's order.
    pub cues: [Option<Sound>; CUES],
}

/// A short decaying sine (`bank.rs:369` `synth_tick`), its arithmetic as it
/// was so it gives the same samples.
fn tick(freq: f32, ms: f32, gain: f32, rate: u32) -> Sound {
    let sr = f64::from(rate.max(1));
    let frames = ((f64::from(ms) / 1000.0) * sr).round().max(1.0) as usize;
    let tau = (ms / 1000.0) / 6.0;
    (0..frames)
        .map(|i| {
            let t = (i as f64 / sr) as f32;
            gain * (std::f32::consts::TAU * freq * t).sin() * (-t / tau).exp()
        })
        .collect()
}

impl Kit {
    /// Old Studio's synthesized set at `rate`: the click's beat a 1 kHz tick
    /// of 30 ms, its accent 1.5 kHz of 35 ms, eighths and sixteenths
    /// shorter and quieter, triplets 1.2 kHz; the count "one" 1,760 Hz and
    /// the rest 1,320 Hz, 55 ms; no spoken cues.
    pub fn synthesized(rate: u32) -> Kit {
        let mut kit = Kit::default();
        kit.fill(rate);
        kit
    }

    /// Every empty sound synthesized (`synthesize_defaults`: what's loaded
    /// is kept).
    fn fill(&mut self, rate: u32) {
        let made = [
            (1_000.0, 30.0, 0.5),
            (1_000.0, 18.0, 0.35),
            (1_000.0, 12.0, 0.25),
            (1_200.0, 18.0, 0.35),
            (1_500.0, 35.0, 0.65),
        ];
        for (slot, (freq, ms, gain)) in self.click.iter_mut().zip(made) {
            slot.get_or_insert_with(|| tick(freq, ms, gain, rate));
        }
        for (n, slot) in self.counts.iter_mut().enumerate() {
            let (freq, gain) = if n == 0 { (1_760.0, 0.6) } else { (1_320.0, 0.5) };
            slot.get_or_insert_with(|| tick(freq, 55.0, gain, rate));
        }
    }

    /// The FTS-GUIDE library at `folder` (its Cowbell click and English
    /// Female voice, as old Studio's guide instrument loaded them,
    /// `guide_instrument.rs:41`), at `rate`; whatever it lacks synthesized.
    /// The click re-voiced as old Studio re-voiced it: the kit's eighth on
    /// the beat, its quarter off it, the bar's first as any beat
    /// (`bank.rs:249` `beats_high_offbeats_low`).
    pub fn from_folder(folder: &Path, rate: u32) -> Kit {
        let load = |path: &Path| read_wav(path, rate);
        let clicks = folder.join("Click/Cowbell");
        let named = |slot: &str| clicks.join(format!("New Click -  Cowbell-{slot}.wav"));
        let quarter = load(&named("quarter"));
        let eighth = load(&named("eighth"));
        let sixteenth = load(&named("sixteenth"));
        let beat = eighth.clone().or_else(|| quarter.clone());
        let mut kit = Kit {
            click: [beat.clone(), quarter.clone(), sixteenth, quarter, beat],
            ..Kit::default()
        };
        for (n, slot) in kit.counts.iter_mut().enumerate() {
            *slot = load(&folder.join(format!("Counts/English Female - {}.wav", n + 1)));
        }
        for (k, slot) in kit.cues.iter_mut().enumerate() {
            let cue = Cue::from_note(84 + k as u8).expect("19 cues");
            // The library spells Pre-Chorus "Pre Chorus" (`bank.rs:150`).
            let name = cue.name().replace('-', " ");
            *slot = load(&folder.join(format!("Guide/English Female - {name}.wav")));
        }
        kit.fill(rate);
        kit
    }
}

/// A WAV file as mono at `rate` (channels averaged; another rate taken
/// linearly to this one). `None` when it isn't there or doesn't read.
pub fn read_wav(path: &Path, rate: u32) -> Option<Sound> {
    let mut reader = hound::WavReader::open(path).ok()?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().ok()?,
        hound::SampleFormat::Int => {
            let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 / scale))
                .collect::<Result<_, _>>()
                .ok()?
        }
    };
    let mono: Vec<f32> = samples
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    if spec.sample_rate == rate || mono.is_empty() {
        return Some(mono.into());
    }
    let ratio = f64::from(spec.sample_rate) / f64::from(rate);
    let frames = (mono.len() as f64 / ratio).floor() as usize;
    Some(
        (0..frames)
            .map(|i| {
                let at = i as f64 * ratio;
                let (k, frac) = (at.floor() as usize, (at.fract()) as f32);
                let next = mono.get(k + 1).copied().unwrap_or(0.0);
                mono[k] * (1.0 - frac) + next * frac
            })
            .collect(),
    )
}

/// Which sound a note starts, and whether it's a voice (the count's and
/// the cues' level) or the click's.
fn slot_of(note: u8) -> Option<usize> {
    let clicks = [click::BEAT, click::EIGHTH, click::SIXTEENTH, click::TRIPLET, click::ACCENT];
    if let Some(k) = clicks.iter().position(|n| *n == note) {
        return Some(k);
    }
    if let Some(n) = count::number(note) {
        return Some(CLICKS + usize::from(n) - 1);
    }
    Cue::from_note(note).map(|cue| CLICKS + 8 + usize::from(cue.note() - 84))
}

/// Strikes a sound of the instrument from any thread: the last one struck
/// starts with its next block.
#[derive(Debug, Clone, Default)]
pub struct Hand(Arc<AtomicU8>);

impl Hand {
    /// `note`'s sound, if the instrument has one.
    pub fn strike(&self, note: u8) {
        self.0.store(note, Ordering::Release);
    }
}

/// The instrument's processor.
pub struct GuideInstrument {
    /// Every sound, in slot order: the click's five, the eight counts, the
    /// nineteen cues.
    sounds: Box<[Option<Sound>]>,
    /// Where each slot's sound is, if it's sounding.
    playing: Box<[Option<usize>]>,
    /// The cue sounding, if one is: one voice for every cue.
    cue: Option<usize>,
    hand: Hand,
}

impl GuideInstrument {
    /// An instrument playing `kit`. Allocates; nothing after does.
    pub fn new(kit: Kit) -> GuideInstrument {
        let sounds: Box<[Option<Sound>]> = kit.click.into_iter().chain(kit.counts).chain(kit.cues).collect();
        GuideInstrument {
            playing: vec![None; sounds.len()].into(),
            sounds,
            cue: None,
            hand: Hand::default(),
        }
    }

    /// What strikes its sounds by hand.
    pub fn hand(&self) -> Hand {
        self.hand.clone()
    }

    fn start(&mut self, event: &MidiEvent) {
        let [status, note, velocity] = event.bytes;
        if status & 0xf0 != 0x90 || velocity == 0 {
            return;
        }
        if count::number(note).is_some() && velocity == count::UNDER_CUE_VELOCITY {
            return; // the cue says it
        }
        let Some(slot) = slot_of(note) else { return };
        if slot >= CLICKS + 8 {
            // One voice for the cues: a new one cuts the last.
            if let Some(last) = self.cue.replace(slot) {
                self.playing[last] = None;
            }
        }
        // A note old Studio played a frame before its own: its sound a
        // frame in, as if it had begun then.
        let early = status & 0x0f == midi_conventions::EARLY_CHANNEL;
        self.playing[slot] = Some(usize::from(early));
    }

    /// One frame of the slots `range`, each at `gain`, summed in slot order.
    fn frame(&mut self, range: std::ops::Range<usize>, gain: f32) -> f32 {
        let mut sum = 0.0f32;
        for slot in range {
            let (Some(at), Some(sound)) = (self.playing[slot], &self.sounds[slot]) else {
                self.playing[slot] = None;
                continue;
            };
            match sound.get(at) {
                Some(sample) => {
                    sum += sample * gain;
                    self.playing[slot] = (at + 1 < sound.len()).then_some(at + 1);
                }
                None => self.playing[slot] = None,
            }
        }
        sum
    }
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Processor for GuideInstrument {
    fn name(&self) -> &'static str {
        "guide instrument"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        let events = inputs.get::<Midi>(0);
        // No sound is note 0's, so it says there's nothing struck.
        let struck = self.hand.0.swap(0, Ordering::AcqRel);
        if struck != 0 {
            self.start(&MidiEvent::note_on(0, 0, struck, 127));
        }
        let mut next = 0;
        for frame in 0..block.frames {
            if let Some(events) = events {
                let list = events.as_slice();
                while let Some(event) = list.get(next).filter(|event| event.offset <= frame) {
                    self.start(event);
                    next += 1;
                }
            }
            let click = self.frame(0..CLICKS, 1.0);
            let count = self.frame(CLICKS..CLICKS + 8, VOICE_GAIN);
            let cue = self.frame(CLICKS + 8..CLICKS + 8 + CUES, VOICE_GAIN);
            let sample = click + count + cue;
            for channel in out.channels_mut() {
                if let Some(at) = channel.get_mut(frame as usize) {
                    *at = sample;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
