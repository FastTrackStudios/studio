//! The clip launcher, worked out: which clip of the song's grid each track
//! plays, from which beat, and what comes next ([`Launcher`]); and the song
//! as it's heard with them ([`Launcher::heard`]), which is a song like any
//! other, so every player, effect and meter plays it as it plays the
//! arrangement, each launch on its sample.
//!
//! **Beats as they're played.** The playhead can go round a loop or be
//! moved, and clips play on through it. So what's launched is counted in
//! beats played, the song's own beats plus an offset: a loop going round adds
//! its length to the offset, a move back adds whole bars.
//!
//! **What's laid.** The song is only laid out some way ahead of the playhead
//! ([`AHEAD`]), and while it loops, the start of the next round is laid
//! behind the playhead before the end is reached. [`Launcher::advance`] says
//! when to lay it again; it's asked a few times a beat.

use std::collections::BTreeMap;

use clip_grid::{Clip, ClipGrid, ClipLaunchAction, ClipLaunchError, ClipsNow, Coming, FollowTo, Plays, Quantize, SceneId, TrackNow};
use item::ItemId;
use project::ProjectState;
use tempo_map::{BarPosition, TempoMap};
use time::{Beats, Seconds};
use track::TrackId;

mod laid;

/// Two places closer than this are one, in beats.
const SAME: f64 = 1e-6;
/// How far ahead of the playhead, and behind it, clips are laid, in beats.
pub const AHEAD: f64 = 256.0;
/// Laid again when less than this is left.
const LEFT: f64 = 32.0;
/// How far through a loop its next round is laid.
const NEXT_ROUND: f64 = 0.75;

/// Where the song is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Here {
    /// The playhead, in quarter notes from the song's start.
    pub at: f64,
    pub playing: bool,
    /// The stretch it goes round, in quarter notes, while it does.
    pub round: Option<(f64, f64)>,
    /// How long before a beat a launch can still be heard on it, in quarter
    /// notes: closer, it waits for the next.
    pub lead: f64,
}

/// What a track plays from some beat on. `from` counts beats played.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Voice {
    Arrangement,
    Nothing,
    Clip { scene: SceneId, from: f64 },
}

impl Voice {
    const fn plays(self) -> Plays {
        match self {
            Voice::Arrangement => Plays::Arrangement,
            Voice::Nothing => Plays::Nothing,
            Voice::Clip { scene, .. } => Plays::Clip { scene },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Next {
    at: f64,
    to: Voice,
    by_itself: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    now: Voice,
    next: Option<Next>,
}

/// The stretch of the song clips are laid in: from `from` to `to` as the
/// playhead goes now, and in a loop from its start to `from` as the next
/// round will play it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Window {
    round: Option<(f64, f64)>,
    from: f64,
    to: f64,
    offset: f64,
}

/// Which clip each track plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Launcher {
    tracks: BTreeMap<TrackId, Line>,
    /// Beats played less the song's own.
    offset: f64,
    last: Option<f64>,
    window: Option<Window>,
}

/// The bar `at` is in: its number, where it starts and where it ends.
fn bar_of(tempo: &TempoMap, at: f64) -> (i32, f64, f64) {
    let bar = tempo.bar_at_beats(Beats(at + SAME)).bar;
    (bar, start_of(tempo, bar), start_of(tempo, bar + 1))
}

fn start_of(tempo: &TempoMap, bar: i32) -> f64 {
    let bar = BarPosition {
        bar,
        beat: 1,
        fraction: 0.0,
    };
    tempo.beats_at_bar(bar).0
}

/// How many bars, or which part of one in quarter notes.
enum Step {
    Bars(i32),
    Beats(f64),
}

const fn step(quantize: Quantize) -> Option<Step> {
    match quantize {
        Quantize::Off => None,
        Quantize::Quarter => Some(Step::Beats(1.0)),
        Quantize::Half => Some(Step::Beats(2.0)),
        Quantize::Bar => Some(Step::Bars(1)),
        Quantize::TwoBars => Some(Step::Bars(2)),
        Quantize::FourBars => Some(Step::Bars(4)),
        Quantize::EightBars => Some(Step::Bars(8)),
    }
}

/// The first beat at or after `at` a launch may land on.
#[must_use]
pub fn beat_after(tempo: &TempoMap, quantize: Quantize, at: f64) -> f64 {
    let Some(step) = step(quantize) else { return at };
    let (bar, start, end) = bar_of(tempo, at);
    match step {
        Step::Beats(beats) => (start + ((at - start - SAME) / beats).ceil().max(0.0) * beats).min(end),
        Step::Bars(bars) => {
            let into = (bar - 1).rem_euclid(bars);
            if into == 0 && start >= at - SAME {
                start
            } else {
                start_of(tempo, bar - into + bars)
            }
        }
    }
}

/// The last such beat at or before `at`.
fn beat_before(tempo: &TempoMap, quantize: Quantize, at: f64) -> f64 {
    let Some(step) = step(quantize) else { return at };
    let (bar, start, _) = bar_of(tempo, at);
    match step {
        Step::Beats(beats) => start + ((at - start + SAME) / beats).floor() * beats,
        Step::Bars(bars) => start_of(tempo, bar - (bar - 1).rem_euclid(bars)),
    }
}

/// Where `clip` is in the song and how long it goes before it goes round,
/// both in quarter notes; none when its item is gone, or ends before it
/// starts.
fn extent(project: &ProjectState, clip: &Clip) -> Option<(f64, f64)> {
    let item = project.items.get(clip.item)?;
    let beat = |seconds: f64| project.tempo.beats_at(Seconds(seconds)).0;
    let start = beat(item.position) + clip.start;
    let own = beat(item.end()) - start;
    let length = clip.length.unwrap_or_else(|| {
        // A few samples off a whole beat is a whole beat: they'd add up.
        let whole = own.round();
        if whole >= 1.0 && (own - whole).abs() < 0.01 { whole } else { own }
    });
    (own > SAME && length > SAME).then_some((start, length))
}

/// A number made of `parts`, the same each time.
fn mixed(parts: &[u64]) -> u64 {
    // splitmix64's step over each.
    parts.iter().fold(0x9E37_79B9_7F4A_7C15, |sum: u64, part| {
        let mut z = (sum ^ part).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    })
}

/// The scene `to` is from `scene` on `track`; none is no clip there.
fn neighbour(grid: &ClipGrid, track: TrackId, scene: SceneId, to: FollowTo, seed: u64) -> Option<SceneId> {
    let run = grid.neighbours(track, scene);
    let at = run.iter().position(|one| *one == scene)?;
    let count = run.len();
    let to = match to {
        FollowTo::Again => at,
        FollowTo::Next => (at + 1) % count,
        FollowTo::Previous => (at + count - 1) % count,
        FollowTo::First => 0,
        FollowTo::Last => count - 1,
        FollowTo::Other if count == 1 => at,
        FollowTo::Other => (at + 1 + (seed % (count as u64 - 1)) as usize) % count,
        FollowTo::Stop | FollowTo::Arrangement => return None,
    };
    run.get(to).copied()
}

impl Launcher {
    /// Nothing is launched: the song is heard as it is.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Where the song is in beats played.
    fn played(&self, here: &Here) -> f64 {
        here.at + self.offset
    }

    /// The beat a launch lands on, in beats played.
    fn lands(&self, tempo: &TempoMap, quantize: Quantize, here: &Here) -> f64 {
        if !here.playing {
            return self.played(here);
        }
        let from = here.at + here.lead;
        let next = beat_after(tempo, quantize, from);
        let next = match here.round.filter(|(_, end)| here.at < *end) {
            // Past the loop's end: at the first such beat of the next round.
            Some((start, end)) if next > end - SAME => {
                let into = beat_after(tempo, quantize, start + (from - end).max(0.0)) - start;
                end + if start + into < end - SAME { into } else { 0.0 }
            }
            _ => next,
        };
        next + self.offset
    }

    /// What a launch of `scene` that lands at `at` plays: from its start
    /// there, or, begun by starting the song within a bar, where it would be.
    fn voice(&self, scene: SceneId, at: f64, project: &ProjectState, here: &Here) -> Voice {
        let from = if here.playing {
            at
        } else {
            beat_before(&project.tempo, project.clip_grid.quantize(), here.at) + self.offset
        };
        Voice::Clip { scene, from }
    }

    fn line(&mut self, track: TrackId) -> &mut Line {
        self.tracks.entry(track).or_insert(Line {
            now: Voice::Arrangement,
            next: None,
        })
    }

    fn put(&mut self, track: TrackId, at: f64, to: Voice) {
        self.line(track).next = Some(Next { at, to, by_itself: false });
    }

    /// Whether `scene`'s slot on `track` can be recorded into.
    ///
    /// # Errors
    /// There's no such scene, or the slot is filled.
    pub fn slot_is_free(project: &ProjectState, track: TrackId, scene: SceneId) -> Result<(), ClipLaunchError> {
        if project.clip_grid.scene(scene).is_none() {
            return Err(ClipLaunchError::NoScene { id: scene });
        }
        match project.clip_grid.clip(track, scene) {
            Some(_) => Err(ClipLaunchError::SlotFilled { track, scene }),
            None => Ok(()),
        }
    }

    /// `action`, on the grid's next beat. For a recording into a slot, only
    /// whether it can be: the take is the recorder's.
    ///
    /// # Errors
    /// There's no clip there to launch.
    pub fn launch(&mut self, action: &ClipLaunchAction, project: &ProjectState, here: &Here) -> Result<(), ClipLaunchError> {
        self.advance(project, here);
        let grid = &project.clip_grid;
        let at = self.lands(&project.tempo, grid.quantize(), here);
        match *action {
            ClipLaunchAction::LaunchClip { track, scene } => {
                grid.clip(track, scene).ok_or(ClipLaunchError::NoClip { track, scene })?;
                let voice = self.voice(scene, at, project, here);
                self.put(track, at, voice);
            }
            ClipLaunchAction::LaunchScene { scene } => {
                grid.scene(scene).ok_or(ClipLaunchError::NoScene { id: scene })?;
                let without = self.launched().filter(|track| grid.clip(*track, scene).is_none());
                for track in without.collect::<Vec<_>>() {
                    self.stop(track, at);
                }
                let voice = self.voice(scene, at, project, here);
                for clip in grid.clips().filter(|clip| clip.scene == scene) {
                    self.put(clip.track, at, voice);
                }
            }
            ClipLaunchAction::StopTrack { track } => self.put(track, at, Voice::Nothing),
            ClipLaunchAction::StopClips => {
                for track in self.launched().collect::<Vec<_>>() {
                    self.stop(track, at);
                }
            }
            ClipLaunchAction::BackToArrangement { track } => {
                let tracks: Vec<TrackId> = self
                    .tracks
                    .keys()
                    .copied()
                    .filter(|one| track.is_none_or(|track| track == *one))
                    .collect();
                for track in tracks {
                    self.put(track, at, Voice::Arrangement);
                }
            }
            ClipLaunchAction::RecordClip { track, scene } => Self::slot_is_free(project, track, scene)?,
        }
        self.advance(project, here);
        Ok(())
    }

    fn launched(&self) -> impl Iterator<Item = TrackId> {
        self.tracks.keys().copied()
    }

    /// Its clip stops, or isn't launched; the arrangement plays on.
    fn stop(&mut self, track: TrackId, at: f64) {
        if self.line(track).now == Voice::Arrangement {
            self.line(track).next = None;
        } else {
            self.put(track, at, Voice::Nothing);
        }
    }

    /// The song has come to `here`, or was edited: what was due plays, and
    /// what goes on by itself is next. Whether it's to be laid again.
    pub fn advance(&mut self, project: &ProjectState, here: &Here) -> bool {
        let was = (self.tracks.clone(), self.window);
        self.count(&project.tempo, here);
        let played = self.played(here);
        let mut tracks = std::mem::take(&mut self.tracks);
        for (track, line) in &mut tracks {
            // Several can be due: the song was left alone a while.
            for _ in 0..64 {
                if let Some(due) = line.next.filter(|next| next.at <= played + SAME) {
                    (line.now, line.next) = (due.to, None);
                }
                if line.next.is_none_or(|next| next.by_itself) {
                    line.next = self.goes_on(project, *track, line.now);
                }
                if line.next.is_none_or(|next| next.at > played + SAME) {
                    break;
                }
            }
        }
        tracks.retain(|track, line| {
            let is_out = line.now != Voice::Arrangement || line.next.is_some();
            is_out && project.tracks.get(*track).is_some()
        });
        self.tracks = tracks;
        self.window = if self.tracks.is_empty() { None } else { Some(self.window(here)) };
        (&self.tracks, self.window) != (&was.0, was.1)
    }

    /// Beats played go on through a loop's end, and through a move back.
    fn count(&mut self, tempo: &TempoMap, here: &Here) {
        let Some(last) = self.last.replace(here.at) else { return };
        if here.at >= last - SAME {
            return;
        }
        match here.round {
            Some((start, end)) if here.playing && last <= end + SAME && here.at >= start - SAME => self.offset += end - start,
            _ => {
                let (_, start, end) = bar_of(tempo, here.at);
                let bar = (end - start).max(1.0);
                self.offset += ((last - here.at) / bar - SAME).ceil().max(0.0) * bar;
            }
        }
    }

    /// What `now` goes on to by itself, and when.
    fn goes_on(&self, project: &ProjectState, track: TrackId, now: Voice) -> Option<Next> {
        let Voice::Clip { scene, from } = now else { return None };
        let clip = project.clip_grid.clip(track, scene)?;
        let follow = clip.follow?;
        let (_, length) = extent(project, clip)?;
        let after = match follow.after_bars {
            None => length,
            Some(bars) => {
                let (_, start, end) = bar_of(&project.tempo, (from - self.offset).max(0.0));
                f64::from(bars) * (end - start)
            }
        };
        let at = from + after;
        let seed = mixed(&[track.0, scene.0, (from * 960.0).round() as u64]);
        let to = match follow.to {
            FollowTo::Stop => Voice::Nothing,
            FollowTo::Arrangement => Voice::Arrangement,
            to => Voice::Clip {
                scene: neighbour(&project.clip_grid, track, scene, to, seed)?,
                from: at,
            },
        };
        Some(Next { at, to, by_itself: true })
    }

    /// Where clips are to be laid now: as they are while that will do.
    fn window(&self, here: &Here) -> Window {
        let round = here.round.filter(|(start, end)| end - start > SAME && here.at < *end);
        // Late in a round, the next takes the half of it that has gone by.
        let half = round
            .filter(|(start, end)| here.at >= start + (end - start) * NEXT_ROUND)
            .map(|(start, end)| start + (end - start) / 2.0);
        let start = round.map_or(f64::INFINITY, |(start, _)| start);
        if let Some(was) = self.window
            && (was.round, was.offset) == (round, self.offset)
            && here.at + LEFT <= was.to
            && half.map_or(was.from <= here.at.min(start), |half| was.from == half)
        {
            return was;
        }
        let from = half.unwrap_or_else(|| {
            if round.is_some() {
                here.at.min(start)
            } else {
                (here.at - AHEAD).max(0.0)
            }
        });
        Window {
            round,
            from,
            // On past the loop's end: it can be let go at any time.
            to: here.at + AHEAD,
            offset: self.offset,
        }
    }

    /// What every launched track plays now.
    #[must_use]
    pub fn now(&self, project: &ProjectState, here: &Here) -> ClipsNow {
        let played = self.played(here);
        let through = |track: TrackId, voice: Voice| {
            let Voice::Clip { scene, from } = voice else { return 0.0 };
            let clip = project.clip_grid.clip(track, scene);
            let length = clip.and_then(|clip| extent(project, clip)).map(|(_, length)| length);
            length.map_or(0.0, |length| ((played - from) / length).rem_euclid(1.0))
        };
        let tracks = self.tracks.iter().map(|(track, line)| TrackNow {
            track: *track,
            now: line.now.plays(),
            through: through(*track, line.now),
            next: line.next.map(|next| Coming {
                to: next.to.plays(),
                beats: (next.at - played).max(0.0),
                by_itself: next.by_itself,
            }),
        });
        ClipsNow {
            tracks: tracks.collect(),
            recording: None,
        }
    }
}

/// The clip a take makes in `scene`: `item`, in whole bars of the song from
/// the first that starts in it. The whole item when it's shorter than a bar.
#[must_use]
pub fn clip_of_take(project: &ProjectState, scene: SceneId, item: ItemId) -> Option<Clip> {
    let item = project.items.get(item)?;
    let beat = |seconds: f64| project.tempo.beats_at(Seconds(seconds)).0;
    let (start, end) = (beat(item.position), beat(item.end()));
    let first = beat_after(&project.tempo, Quantize::Bar, (start - 0.02).max(0.0));
    // Stopped a little before the bar is on it: the rest is silence.
    let last = beat_before(&project.tempo, Quantize::Bar, end + 0.25);
    let whole = Clip::new(item.track, scene, item.id);
    if last - first < 1.0 {
        return Some(whole);
    }
    Some(Clip {
        start: (first - start).max(0.0),
        length: Some(last - first),
        ..whole
    })
}

#[cfg(test)]
mod tests;
