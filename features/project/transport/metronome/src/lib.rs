//! The metronome: a click on every beat of the song, starting on the beat's
//! own frame, the first beat of each bar accented.
//!
//! A controller/processor pair, as `midi-item-player` is. The
//! **controller** follows the project's [`TempoMap`], the one the ruler, the
//! grid and MIDI playback count bars with: it works out a [`Grid`] (every
//! beat as a timeline frame) on the control side and publishes it, so an
//! edit to the map is heard from the next block. The **processor** follows
//! the transport's [`Timeline`] port, so it knows where every frame of the
//! block sits, through seeks and loops, and clicks only while playing with
//! the metronome on. A beat that isn't on a whole sample clicks on the
//! first frame at or after it. A click that's sounding when the transport
//! stops dies away as usual.
//!
//! **Which tempo.** Once a project is followed its tempo map wins: the
//! transport's own `bpm` (`transport.set_tempo`) doesn't move the click.
//! Until then (the metronome alone, or an engine with no project yet) it
//! clicks at the transport's `bpm`, in 4/4, from frame 0.

mod grid;

use audio::Audio;
use processor::{Inputs, Outputs, Port, Processor};
use tempo_map::TempoMap;
use time::{Block, SampleRate, Seconds};
use transport::{DECLICK_FRAMES, Follow, Timeline};

pub use grid::{Click, Grid, Place, Steady};

/// How loud a click starts, from 0 to 1.
pub const LEVEL: f32 = 0.5;
/// A beat's pitch, in hertz.
pub const PITCH: f64 = 1_000.0;
/// A bar's first beat's pitch, in hertz: higher, as REAPER's is.
pub const ACCENT_PITCH: f64 = 1_500.0;
/// How long it lasts, in seconds.
pub const SECONDS: f64 = 0.02;

/// Sample `n` of a click at `pitch`, `length` frames long, at `rate`: a
/// tone that dies away in a straight line, at full level on its first frame.
pub fn click_sample(n: usize, length: usize, pitch: f64, rate: SampleRate) -> f32 {
    let fade = 1.0 - n as f64 / length as f64;
    let tone = (std::f64::consts::TAU * pitch * n as f64 / f64::from(rate.hz())).cos();
    (f64::from(LEVEL) * fade * tone) as f32
}

/// A whole click at `pitch`, worked out once.
fn click(pitch: f64, rate: SampleRate) -> Box<[f32]> {
    let length = (SECONDS * f64::from(rate.hz())) as usize;
    (0..length).map(|n| click_sample(n, length, pitch, rate)).collect()
}

/// A click sounding: which one, and how far into it.
#[derive(Debug, Clone, Copy)]
struct Sounding {
    accent: bool,
    at: usize,
}

/// The metronome.
#[architect::processor(name = "metronome")]
pub struct Metronome {
    /// Where the clicks fall: the followed project's tempo map, worked out
    /// on the control side. `None` until a project is followed.
    #[value]
    grid: Option<Grid>,
    /// Silent whatever the transport says: while the transport follows
    /// another player, which plays the sound.
    #[value]
    silent: bool,
    /// Only the beats from the first of these frames up to (not on) the
    /// second click: a count-in's. `None`: every beat does.
    #[value]
    only: Option<(i64, i64)>,
    /// Clicked with the metronome off too, from the first of these frames
    /// up to (not on) the second: the count-in to a recording.
    #[value]
    count_in: Option<(i64, i64)>,
    /// The map the grid was worked out from, and the rate it's for.
    #[control]
    followed: (Option<TempoMap>, SampleRate),
    /// The rate the processor runs at.
    rate: SampleRate,
    /// A beat's click and a downbeat's, worked out once.
    beat: Box<[f32]>,
    accent: Box<[f32]>,
    #[init(None)]
    sounding: Option<Sounding>,
    #[init(Follow::default())]
    follow: Follow,
    /// The timeline frame the next run starts on if the playhead moves on
    /// without a jump; `None` while stopped.
    #[init(None)]
    runs_on: Option<i64>,
}

/// A metronome for an engine running at `rate`, following no project yet.
/// Allocates the clicks.
pub fn metronome(rate: SampleRate) -> (MetronomeController, MetronomeProcessor) {
    Metronome::pair(
        None,
        false,
        None,
        None,
        (None, rate),
        rate,
        click(PITCH, rate),
        click(ACCENT_PITCH, rate),
    )
}

impl MetronomeController {
    /// Click on `map`'s beats from the next block on. Works the grid out
    /// here, on the control side, and only when the map changed. Never waits
    /// on the real-time side.
    pub fn follow(&self, map: &TempoMap) {
        let mut followed = self.followed.lock();
        if followed.0.as_ref() == Some(map) {
            return;
        }
        let grid = Grid::of(map, followed.1);
        self.set_grid(Some(grid));
        followed.0 = Some(map.clone());
    }

    /// Silent from the next block on, whatever the transport says (`true`
    /// while following another player, which plays the sound), or not.
    pub fn silence(&self, silent: bool) {
        self.set_silent(silent);
    }

    /// Click only on the beats from `span`'s start up to (not on) its end,
    /// from the next block on: a count-in's, which stops for the downbeat
    /// after it. `None`: on every beat.
    pub fn only_between(&self, span: Option<(Seconds, Seconds)>) {
        self.set_only(span.map(|span| self.frames(span)));
    }

    /// Click from `span`'s start up to (not on) its end with the metronome
    /// off too, from the next block on: the count-in to a recording, which
    /// stops where it starts. `None`: only while it's on.
    pub fn count_in(&self, span: Option<(Seconds, Seconds)>) {
        self.set_count_in(span.map(|span| self.frames(span)));
    }

    fn frames(&self, (from, to): (Seconds, Seconds)) -> (i64, i64) {
        let hz = f64::from(self.followed.lock().1.hz());
        (grid::frame_of(from.0 * hz), grid::frame_of(to.0 * hz))
    }
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Audio>("out")];

impl Processor for MetronomeProcessor {
    fn name(&self) -> &'static str {
        "metronome"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let (rate, beat, accent, sounding) = (self.rate, &self.beat, &self.accent, &mut self.sounding);
        let runs_on = &mut self.runs_on;
        let published = self.grid.read();
        let silent = *self.silent.read();
        let (only, count_in) = (*self.only.read(), *self.count_in.read());
        self.follow.block(timeline, block.frames, |run| {
            // No project followed: the transport's tempo (a grid with no
            // list allocates nothing).
            let unfollowed;
            let grid = match published {
                Some(grid) => grid,
                None => {
                    unfollowed = Grid::steady(run.bpm, rate);
                    &unfollowed
                }
            };
            let span = if run.metronome {
                Some(only.unwrap_or((i64::MIN, i64::MAX)))
            } else {
                count_in
            };
            let (from, to) = span.unwrap_or((0, 0));
            let clicks = |place: &Place| grid.click(*place).frame < to;
            // Jumped to while playing, it's a fade past where it was sent
            // ([`DECLICK_FRAMES`]): the beat it was sent to clicks here.
            let start = run.reach(0);
            let jumped = runs_on.is_some_and(|expected| expected != start);
            *runs_on = run.playing.then(|| run.reach(run.frames));
            let start = if jumped {
                start - (DECLICK_FRAMES as f64 * run.rate) as i64 - 1
            } else {
                start
            };
            let mut next = if run.playing && span.is_some() && !silent {
                grid.first_at_or_after(start.max(from)).filter(clicks)
            } else {
                None
            };
            for frame in run.offset..run.offset + run.frames {
                // The samples this frame passes end here: one at rate 1,
                // at a varispeed now and then none or two.
                let passed = run.reach(frame - run.offset + 1);
                if let Some(place) = next {
                    let click = grid.click(place);
                    if click.frame < passed {
                        *sounding = Some(Sounding {
                            accent: click.accent,
                            at: 0,
                        });
                        next = Some(grid.after(place)).filter(clicks);
                    }
                }
                let Some(Sounding { accent: accented, at: n }) = *sounding else {
                    continue;
                };
                let samples = if accented { accent } else { beat };
                let sample = samples.get(n).copied().unwrap_or(0.0);
                for channel in out.channels_mut() {
                    if let Some(out) = channel.get_mut(frame as usize) {
                        *out += sample;
                    }
                }
                *sounding = (n + 1 < samples.len()).then_some(Sounding {
                    accent: accented,
                    at: n + 1,
                });
            }
        });
    }
}

#[cfg(test)]
mod tests;
