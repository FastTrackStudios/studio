//! Live pitch correction as a processor: the contract's controls in, and what
//! it hears out for a page (the pitch sung and the pitch it's brought to, now
//! and over the last few seconds, and the notes it may go to).
//!
//! Ports: `in`, `midi` (the notes to go to, when asked for), `timeline`
//! (where the song is, for its chords), `out`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use architect::rt::{self, Collector, GiveBack};
use audio::Audio;
use midi::{Midi, MidiEvent};
use parameters::{Automated, Normalized, Parameter};
use pitch_correction::{COUNT, ChordSpan, Notes, SWITCHES, Target, VOICES};
use pitch_correction_dsp::{Aim, Corrector, LOWEST, Settings};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Timeline, TimelineEvent};

/// Points of the pitch's trace, as many as a page draws, and the seconds they
/// cover together.
pub const POINTS: usize = 240;
pub const SECONDS: f64 = 5.0;

/// Everything a block needs, worked out from the controls.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wanted {
    settings: Settings,
    target: Target,
    /// The key's notes with their switches.
    notes: Notes,
    mix: f32,
    gain: f32,
}

fn worked_out(plain: [f64; COUNT]) -> Wanted {
    let [
        key,
        scale,
        target,
        speed_ms,
        humanise,
        vibrato,
        amount,
        formant,
        voice,
        latency,
        reference,
        mix,
        output_db,
        ref switches @ ..,
    ] = plain;
    const { assert!(SWITCHES + 12 == COUNT) };
    let notes = Notes::of_key(key as usize, scale as usize).switched(switches.map(|place| place as usize));
    Wanted {
        settings: Settings {
            aim: Aim {
                notes: notes.each(),
                speed: speed_ms / 1000.0,
                humanise,
                vibrato,
                amount,
                reference,
            },
            formant,
            lowest: VOICES.get(voice as usize).map_or(LOWEST, |(_, lowest)| *lowest),
            low_latency: latency >= 0.5,
        },
        target: Target::at(target as usize),
        notes,
        mix: mix as f32,
        gain: 10f64.powf(output_db / 20.0) as f32,
    }
}

/// What the processor hears, written by the audio thread and read by a page,
/// neither waiting: how far the pitch sung and the pitch played were from the
/// note over the last [`SECONDS`], in cents, and the note now. Where nobody
/// sings both rest on the note.
pub struct Heard {
    sung: [AtomicU32; POINTS],
    played: [AtomicU32; POINTS],
    /// The note meant now; none is 0.
    note: AtomicU32,
    newest: AtomicUsize,
    /// The notes it may go to now ([`Notes`]).
    notes: AtomicU32,
}

impl Heard {
    fn new() -> Heard {
        let rest = || std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits()));
        Heard {
            sung: rest(),
            played: rest(),
            note: AtomicU32::new(0.0f32.to_bits()),
            newest: AtomicUsize::new(0),
            notes: AtomicU32::new(0),
        }
    }

    fn publish(&self, note: f64, sung: f64, played: f64, notes: Notes) {
        self.notes.store(u32::from(notes.0), Ordering::Relaxed);
        let place = self.newest.load(Ordering::Relaxed) + 1;
        for (to, value) in [
            (&self.sung[place % POINTS], sung),
            (&self.played[place % POINTS], played),
            (&self.note, note),
        ] {
            to.store((value as f32).to_bits(), Ordering::Relaxed);
        }
        self.newest.store(place, Ordering::Release);
    }

    /// These by the names a page's meters bind (`effect-schemas`), oldest
    /// first; `pitch_note` is the note and how far off it's sung, and
    /// `pitch_key_0` (C) to `pitch_key_11` the notes: 0 is off, 0.4 on, and
    /// 1 the one it's brought to; `note_sung` and `note_aimed` the same as note
    /// numbers (-1 while nobody sings), `pitch_pull` the cents it's moved by.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let newest = self.newest.load(Ordering::Acquire);
        let read = |points: &[AtomicU32; POINTS]| (1..=POINTS).map(|n| load(&points[(newest + n) % POINTS])).collect::<Vec<_>>();
        let (sung, played) = (read(&self.sung), read(&self.played));
        let note = vec![load(&self.note), load(&self.sung[newest % POINTS])];
        let (on, meant) = (Notes(self.notes.load(Ordering::Relaxed) as u16), note[0]);
        let keys = (0..12u8).map(|key| {
            let lit = match on.has(key) {
                _ if meant > 0.0 && meant as u8 % 12 == key => 1.0,
                true => 0.4,
                false => 0.0,
            };
            (format!("pitch_key_{key}"), vec![lit])
        });
        let sings = meant > 0.0;
        let (sung_now, pull) = (meant + note[1] / 100.0, load(&self.played[newest % POINTS]) - note[1]);
        let now = |value: f64, rest: f64| vec![if sings { value } else { rest }];
        [
            ("pitch_sung", sung),
            ("pitch_played", played),
            ("pitch_note", note),
            ("note_sung", now(sung_now, -1.0)),
            ("note_aimed", now(meant, -1.0)),
            ("pitch_pull", now(pull, 0.0)),
        ]
        .map(|(name, values)| (name.to_owned(), values))
        .into_iter()
        .chain(keys)
        .collect()
    }
}

fn load(value: &AtomicU32) -> f64 {
    f64::from(f32::from_bits(value.load(Ordering::Relaxed)))
}

#[architect::processor(name = "pitch-correction")]
pub struct PitchCorrection {
    #[value]
    #[init(defaults())]
    settings: [f64; COUNT],
    /// The song's chords, in order, from the next block on.
    #[command(capacity = 4)]
    chords: Vec<ChordSpan>,
    /// Lists replaced, back to the control side to be freed.
    returns: GiveBack<Vec<ChordSpan>>,
    #[control]
    collector: Collector<Vec<ChordSpan>>,
    #[control]
    held: ([f64; COUNT], Vec<Parameter>),
    #[control]
    control_rate: f64,
    #[control]
    control_heard: Arc<Heard>,
    heard: Arc<Heard>,
    /// Samples a point of the trace covers, and those until the next.
    point: usize,
    until_point: usize,
    rate: f64,
    wanted: Wanted,
    /// The delay the graph has made room for, when it has said.
    granted: Option<u32>,
    /// The input as late as the voice, for the mix.
    dry: Delay,
    dsp: Box<Corrector>,
    song: Vec<ChordSpan>,
    /// Where the song was last said to be, the sample of ours it was said on
    /// and those since.
    place: Option<TimelineEvent>,
    since: u64,
    /// How often each note is held on MIDI.
    keys: [u8; 128],
    /// The notes it goes to now.
    aimed: Notes,
    /// The settings with what its envelopes hold.
    plain: [f64; COUNT],
    automated: Automated,
    /// The mix and the gain, on their way to where they're set.
    glides: [dsp_core::Glide; 2],
}

fn defaults() -> [f64; COUNT] {
    let all = pitch_correction::parameters();
    std::array::from_fn(|slot| all[slot].default)
}

impl PitchCorrection {
    #[expect(clippy::new_ret_no_self, reason = "architect returns a controller and processor")]
    pub fn new(rate: SampleRate) -> (PitchCorrectionController, PitchCorrectionProcessor) {
        let hz = f64::from(rate.hz());
        let first = worked_out(defaults());
        let heard = Arc::new(Heard::new());
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let point = (hz * SECONDS / POINTS as f64) as usize;
        Self::pair(
            returns,
            collector,
            (defaults(), pitch_correction::parameters()),
            hz,
            heard.clone(),
            heard,
            point,
            point,
            hz,
            first,
            None,
            Delay::new(most_latency(hz) as usize + 1),
            Box::new(Corrector::new(hz, first.settings)),
            Vec::new(),
            None,
            0,
            [0; 128],
            first.notes,
            defaults(),
            Automated::new(pitch_correction::parameters()),
            [dsp_core::Glide::new(f64::from(hz)); 2],
        )
    }
}

fn most_latency(rate: f64) -> u32 {
    Settings {
        lowest: LOWEST,
        low_latency: false,
        ..worked_out(defaults()).settings
    }
    .latency(rate)
}

impl PitchCorrectionController {
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut held = self.held.lock();
        let mut plain: [f64; COUNT] = std::array::from_fn(|slot| held.1[slot].default);
        for (slot, value) in values {
            if let Some(parameter) = held.1.get(slot as usize) {
                plain[slot as usize] = parameter.plain(value);
            }
        }
        if plain != held.0 {
            held.0 = plain;
            self.set_settings(plain);
        }
    }

    /// The song's chords, in order of their starts. Not taken (`false`) while
    /// the last few lists are still on their way: give it again.
    pub fn set_chords(&self, chords: Vec<ChordSpan>) -> bool {
        let mut collector = self.collector.lock();
        collector.collect();
        collector.reserve().is_ok() && self.send_chords(chords).is_ok()
    }

    /// Free the lists that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }

    pub fn latency(&self) -> u32 {
        worked_out(self.held.lock().0).settings.latency(*self.control_rate.lock())
    }

    pub fn most_latency(&self) -> u32 {
        most_latency(*self.control_rate.lock())
    }

    pub fn heard(&self) -> Arc<Heard> {
        self.control_heard.lock().clone()
    }
}

impl PitchCorrectionProcessor {
    /// Take on what's wanted, but for a delay the graph hasn't made room for.
    fn follow(&mut self) {
        let mut next = self.wanted.settings;
        if self.granted.is_some_and(|frames| frames != next.latency(self.rate)) {
            let playing = self.dsp.settings();
            (next.lowest, next.low_latency) = (playing.lowest, playing.low_latency);
        }
        next.aim.notes = self.aimed.each();
        self.dsp.set(next);
    }

    /// Hear a message on MIDI.
    fn key(&mut self, event: &MidiEvent) {
        let [status, note, _] = event.bytes;
        let held = &mut self.keys[usize::from(note & 0x7f)];
        match status & 0xf0 {
            0x90 if event.started_note().is_some() => *held = held.saturating_add(1),
            0x80 | 0x90 => *held = held.saturating_sub(1),
            // All sound off, all notes off.
            0xb0 if matches!(note, 120 | 123..=127) => self.keys = [0; 128],
            _ => {}
        }
    }

    /// The notes to go to now.
    fn goes_to(&self) -> Notes {
        let key = self.wanted.notes;
        match self.wanted.target {
            Target::Key => key,
            Target::Midi => {
                let held = self
                    .keys
                    .iter()
                    .enumerate()
                    .filter(|(_, held)| **held > 0)
                    .fold(0, |set, (note, _)| set | 1 << (note % 12));
                if held == 0 { key } else { Notes(held) }
            }
            Target::Chords => self.chord().map_or(key, |span| key.over(span.chord)),
        }
    }

    /// The chord the song is on.
    fn chord(&self) -> Option<&ChordSpan> {
        let place = self.place?;
        let on = if place.playing { self.since as f64 * place.rate } else { 0.0 };
        let now = (place.exact() + on) / self.rate;
        let next = self.song.partition_point(|span| span.start <= now);
        self.song[..next].last().filter(|span| now < span.end)
    }

    fn aim(&mut self) {
        let notes = self.goes_to();
        if notes != self.aimed {
            self.aimed = notes;
            self.follow();
        }
    }

    fn show(&mut self) {
        self.until_point -= 1;
        if self.until_point == 0 {
            self.until_point = self.point;
            let (note, off, by) = self.dsp.bent().map_or((0.0, 0.0, 0.0), |bent| {
                (f64::from(bent.note), bent.sung - f64::from(bent.note), bent.by)
            });
            self.heard.publish(note, off * 100.0, (off + by) * 100.0, self.aimed);
        }
    }
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];
/// Lists of chords on their way at once.
const IN_FLIGHT: usize = 4;
/// Samples between two looks at the notes to go to while the song moves.
const LOOK: usize = 64;

impl Processor for PitchCorrectionProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.dsp.reset();
        self.dry.samples.fill([0.; 2]);
        self.dry.at = 0;
    }

    fn name(&self) -> &'static str {
        "pitch-correction"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.dsp.latency()
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.settings.updated() | self.automated.moved() {
            self.plain = *self.settings.read();
            // One that moves the latency waits for the graph: not from an envelope.
            let latency = |plain: &[f64; COUNT]| worked_out(*plain).settings.latency(self.rate);
            let set = latency(&self.plain);
            self.automated.over(&mut self.plain, |next| latency(next) == set);
            self.wanted = worked_out(self.plain);
            self.aimed = self.goes_to();
            self.follow();
        }
        while let Some(chords) = self.chords.pop() {
            self.returns.give(std::mem::replace(&mut self.song, chords));
        }
        let mut keys = inputs.get::<Midi>(1).map_or(&[][..], |events| events.as_slice()).iter().peekable();
        let mut places = inputs
            .get::<Timeline>(2)
            .map_or(&[][..], |events| events.as_slice())
            .iter()
            .peekable();
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let (Wanted { mix, gain, .. }, late) = (self.wanted, self.dsp.latency() as usize);
        let frames = (block.frames as usize).min(input.frames()).min(out.frames());
        for n in 0..frames {
            let [mix_now, gain_now] = &mut self.glides;
            let (mix, gain) = (mix_now.next(f64::from(mix)) as f32, gain_now.next(f64::from(gain)) as f32);
            let mut moved = n % LOOK == 0 && self.wanted.target == Target::Chords;
            while let Some(event) = keys.next_if(|event| event.offset as usize <= n) {
                self.key(event);
                moved = true;
            }
            while let Some(event) = places.next_if(|event| event.offset as usize <= n) {
                (self.place, self.since) = (Some(*event), 0);
                moved = true;
            }
            if moved {
                self.aim();
            }
            self.since += 1;
            let sample = match input.channels() {
                0 => [0.0; 2],
                1 => [input.channel(0)[n]; 2],
                _ => [input.channel(0)[n], input.channel(1)[n]],
            };
            let (tuned, dry) = (self.dsp.process(sample), self.dry.through(sample, late));
            for channel in 0..out.channels().min(2) {
                out.channel_mut(channel)[n] = gain * (dry[channel] + (tuned[channel] - dry[channel]) * mix);
            }
            self.show();
        }
    }
}

/// The last samples in, to be read any number back that there's room for.
struct Delay {
    samples: Vec<[f32; 2]>,
    at: usize,
}

impl Delay {
    fn new(length: usize) -> Delay {
        Delay {
            samples: vec![[0.0; 2]; length],
            at: 0,
        }
    }

    fn through(&mut self, sample: [f32; 2], late: usize) -> [f32; 2] {
        let length = self.samples.len();
        self.samples[self.at] = sample;
        let out = self.samples[(self.at + length - late.min(length - 1)) % length];
        self.at = (self.at + 1) % length;
        out
    }
}

#[cfg(test)]
mod tests;
