//! Where the movement stands while it plays, for a window: the lights that
//! run along its lines, where each voice is now, and what a wah that follows
//! the playing has just done. The audio thread writes a handful of numbers a
//! block, and only while somebody reads.

use super::{Chains, ModulationController, Values};
use dsp_core::audio::watched::Watched;
use modulation::WahSource;
use modulation::profiles::{Chain, Circuit};
use modulation_dsp::chorus::engine::Moment;
use modulation_dsp::picture::{LINES, Picture};
use modulation_dsp::wah::filter::WahFilter;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use transport::Run;

/// How long one look keeps the audio thread noting.
const LOOK_SECONDS: f64 = 0.7;
/// How much of what a wah did is kept, and how finely.
const HEARD: usize = 240;
const HEARD_HZ: f64 = 60.0;
/// The slow movement is told in this many steps a cycle: the lines are drawn
/// anew at each.
const SLOW_STEPS: f64 = 128.0;
/// The tempo drawn with until a song has one.
const NO_SONG_BPM: f64 = 120.0;

/// Shared between the audio thread and a reader.
#[derive(Default)]
pub(crate) struct Live {
    watched: Watched,
    /// Whether what's here has been kept up since somebody began to look.
    current: AtomicBool,
    /// Frames noted.
    frames: AtomicU64,
    phase: AtomicU64,
    slow: AtomicU64,
    /// Where the wah's filter is, 0 to 1.
    position: AtomicU64,
    /// The song: its beat, its tempo (0: none) and whether it plays.
    beat: AtomicU64,
    bpm: AtomicU64,
    playing: AtomicBool,
}

fn store(to: &AtomicU64, value: f64) {
    to.store(value.to_bits(), Ordering::Relaxed);
}

fn load(from: &AtomicU64) -> f64 {
    f64::from_bits(from.load(Ordering::Relaxed))
}

impl Live {
    pub fn is_watched(&self) -> bool {
        self.watched.is_watched()
    }

    /// Nobody looks.
    pub fn rest(&self) {
        self.current.store(false, Ordering::Relaxed);
    }

    /// `frames` have been played by `chains`; the song, if there is one, is
    /// `song` quarter notes in.
    pub fn note(&self, chains: &Chains, song: Option<(f64, &Run)>, frames: u32) {
        let moment = match chains.current {
            Chain::Delay => chains.chorus.moment(),
            Chain::Tremolo => Moment {
                phase: chains.trem.modulator.trigger.phase(),
                slow: 0.0,
            },
            Chain::Wah => Moment {
                phase: chains.wah.modulator.trigger.phase(),
                slow: 0.0,
            },
            Chain::Phaser => chains.phaser.moment(),
        };
        store(&self.phase, moment.phase);
        store(&self.slow, moment.slow);
        store(&self.position, chains.wah.position());
        let (beat, bpm, playing) = song.map_or((0.0, 0.0, false), |(beat, run)| (beat, run.bpm, run.playing));
        store(&self.beat, beat);
        store(&self.bpm, bpm);
        self.playing.store(playing, Ordering::Relaxed);
        self.frames.fetch_add(u64::from(frames), Ordering::Relaxed);
        self.current.store(true, Ordering::Release);
        self.watched.played(frames);
    }
}

/// One look at the modulation ([`Reader::read`]). Heights are the picture's:
/// 0 at its foot, 1 at its top.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Readings {
    /// Where the light is across the window and how bright, twice
    /// (`Window::lights`).
    pub light: [f64; 4],
    /// How high each of the picture's lines is now. On a wah: its filter, and
    /// where its pattern alone would have it.
    pub now: [f64; LINES],
    /// Where each line stands between the sides ([`Picture::stands`]), and how
    /// loud it is (0: there's no such line).
    pub place: [f64; LINES],
    pub loud: [f64; LINES],
    /// The LFO's phase, the slow movement's, and the wah's place, 0 to 1.
    pub moment: [f64; 3],
    /// How high the filter of a wah that waits for playing was, the newest
    /// last, 60 a second. Empty on the others.
    pub heard: Vec<f64>,
}

impl Readings {
    /// These by the names a face's meters bind (`effect-schemas`).
    #[must_use]
    pub fn feeds(self) -> Vec<(String, Vec<f64>)> {
        [
            ("motion_light", self.light.to_vec()),
            ("motion_now", self.now.to_vec()),
            ("motion_place", self.place.to_vec()),
            ("motion_loud", self.loud.to_vec()),
            ("motion_moment", self.moment.to_vec()),
            ("motion_slow", vec![self.moment[1]]),
            ("motion_heard", self.heard),
        ]
        .map(|(name, values)| (name.to_string(), values))
        .into()
    }
}

/// What a reader remembers from look to look.
struct Followed {
    /// The picture, and the values and the tempo it's of.
    picture: Picture,
    of: (Values, f64),
    /// Cycles gone by since the reader began, counted from the phases seen.
    cycles: f64,
    frames: u64,
    position: f64,
    heard: VecDeque<f64>,
}

fn picture(values: &Values, bpm: f64) -> Picture {
    Picture::of(values.profile(), &values.controls(), bpm)
}

/// Reads the modulation for a window, off the audio thread. Each look keeps
/// the audio thread noting for the next half second or so.
pub struct Reader {
    controller: Arc<ModulationController>,
    live: Arc<Live>,
    rate: f64,
    followed: Mutex<Followed>,
}

impl Reader {
    #[must_use]
    pub fn new(controller: &Arc<ModulationController>) -> Self {
        let values = controller.values();
        Self {
            controller: Arc::clone(controller),
            live: Arc::clone(&controller.control_live.lock()),
            rate: *controller.rate.lock(),
            followed: Mutex::new(Followed {
                picture: picture(&values, NO_SONG_BPM),
                of: (values, NO_SONG_BPM),
                cycles: 0.0,
                frames: 0,
                position: 0.0,
                heard: VecDeque::with_capacity(HEARD + 1),
            }),
        }
    }

    /// The modulation now. The first look after a while finds nothing: it
    /// only starts the noting.
    #[must_use]
    pub fn read(&self) -> Readings {
        let live = &self.live;
        live.watched.look((LOOK_SECONDS * self.rate) as u32);
        let mut followed = self.followed.lock().unwrap_or_else(PoisonError::into_inner);
        if !live.current.load(Ordering::Acquire) {
            followed.heard.clear();
            return Readings::default();
        }
        let bpm = Some(load(&live.bpm)).filter(|bpm| *bpm > 0.0).unwrap_or(NO_SONG_BPM);
        let values = self.controller.values();
        if followed.of != (values, bpm) {
            followed.of = (values, bpm);
            followed.picture = picture(&values, bpm);
        }
        followed.look(live, self.rate)
    }
}

impl Followed {
    fn look(&mut self, live: &Live, rate: f64) -> Readings {
        let phase = load(&live.phase);
        self.cycles += (phase - self.cycles).rem_euclid(1.0);
        let picture = &self.picture;
        let circuit = picture.settings.circuit;
        // Stopped, a synced chorus goes on and a synced tremolo stands still.
        let on_the_beat = live.playing.load(Ordering::Relaxed) || !matches!(circuit, Circuit::Delay { .. } | Circuit::Phaser);
        let cycles = picture.cycles_at(load(&live.beat)).filter(|_| on_the_beat).unwrap_or(self.cycles);
        let slow = (load(&live.slow) * SLOW_STEPS).round() / SLOW_STEPS;
        let scale = picture.scale;
        let height = move |value: f64| scale.height(value);
        let filter = move |position: f64| height(WahFilter::frequency(position));

        let mut readings = Readings {
            moment: [phase, slow, load(&live.position)],
            ..Readings::default()
        };
        if picture.moves() {
            let [(x, bright), (x2, bright2)] = picture.window.lights(cycles);
            readings.light = [x, bright, x2, bright2];
        }
        for (line, side) in picture.lines().iter().enumerate() {
            if side.is_some() {
                let now = height(picture.value(line, cycles, slow).unwrap_or_default());
                readings.now[line] = now;
                // A phaser's notches may leave the picture.
                let seen = circuit != Circuit::Phaser || (0.0..=1.0).contains(&now);
                readings.loud[line] = f64::from(u8::from(seen));
            }
        }
        readings.place = picture.stands();
        for (voice, line, _) in picture.placed() {
            readings.loud[line] = voice.gain();
        }
        if let Circuit::Wah { source, .. } = circuit {
            let position = load(&live.position);
            readings.now[1] = readings.now[0];
            readings.now[0] = filter(position);
            let frames = live.frames.load(Ordering::Relaxed);
            if source == WahSource::Envelope {
                self.hear(position, frames, rate);
                readings.heard = self.heard.iter().map(|at| filter(*at)).collect();
            } else {
                self.heard.clear();
                self.frames = frames;
            }
            self.position = position;
        } else {
            self.heard.clear();
        }
        readings
    }

    /// The wah has got to `position` by `frames`: evenly from where it was.
    fn hear(&mut self, position: f64, frames: u64, rate: f64) {
        let step = (rate / HEARD_HZ).max(1.0) as u64;
        if self.heard.is_empty() {
            (self.position, self.frames) = (position, frames);
            self.heard.push_back(position);
            return;
        }
        let steps = (frames.wrapping_sub(self.frames) / step).min(HEARD as u64);
        for n in 1..=steps {
            let part = n as f64 / steps as f64;
            self.heard.push_back((position - self.position).mul_add(part, self.position));
            if self.heard.len() > HEARD {
                self.heard.pop_front();
            }
        }
        self.frames += steps * step;
    }
}
