//! What the page says, worked out from plain values: the performance, the
//! song it's in, where it plays, and how ready the set is.

use project::ProjectState;
use set_playback::{Prepared, SetPrepared};
use setlist::{EntryId, MoveTo, Performance};
use tempo_map::TempoMap;
use time::Seconds;
use track::TrackId;

/// This near a bar line is on it, seconds.
const ON_THE_LINE: f64 = 1e-3;
/// How finely the section's progress is told: a page drawn a hundred times a
/// section, not every frame of it.
const STEPS: f64 = 100.0;

/// A song of the set.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub entry: EntryId,
    pub title: String,
    /// It's on this computer: it can be played.
    pub here: bool,
}

/// How well the computer is, as the host knows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Health {
    /// The sound card is gone.
    pub lost: bool,
    /// Gaps in the sound so far.
    pub dropouts: u64,
    /// Of what a block may take, percent.
    pub load: Option<u32>,
    /// How long the disk has room to record, minutes.
    pub minutes_left: Option<u64>,
}

/// What it's all worked out from.
#[derive(Debug, Clone, Copy)]
pub struct Given<'a> {
    pub performance: &'a Performance,
    pub songs: &'a [Song],
    pub project: &'a ProjectState,
    /// Where the song plays, seconds.
    pub at: f64,
    pub playing: bool,
    pub metronome: bool,
    pub prepared: &'a SetPrepared,
    pub health: &'a Health,
    pub calls: &'a call::Calls,
}

/// Where a section is from where the song plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Past,
    Now,
    Ahead,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    /// Its region: what the set's actions call it by.
    pub region: u64,
    pub name: String,
    pub bars: i32,
    pub at: Where,
    /// It's where the queued move goes.
    pub queued: bool,
}

/// The section the song is in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Now {
    /// Empty between two.
    pub name: String,
    /// The bar of it that plays, from 1, and how many it has.
    pub bar: i32,
    pub bars: i32,
    /// 0 to 1.
    pub progress: f64,
}

/// The move that's coming.
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub what: String,
    /// Bars to go, the one playing counted.
    pub bars: i32,
    /// Asked too near the place it was asked for: a bar later than that.
    pub late: bool,
}

/// How ready a song is, as the page says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ready {
    Ready,
    /// So many of its recordings aren't here.
    Missing(u32),
    Loading,
    /// It's loaded when it's gone to: that takes a moment.
    NotHeld,
    Failed(String),
    /// Not on this computer.
    NotHere,
}

impl Ready {
    pub fn words(&self) -> String {
        match self {
            Ready::Ready => "Ready".into(),
            Ready::Missing(1) => "1 recording missing".into(),
            Ready::Missing(n) => format!("{n} recordings missing"),
            Ready::Loading => "Loading".into(),
            Ready::NotHeld => "Loads when it's reached".into(),
            Ready::Failed(why) => format!("Won't load: {why}"),
            Ready::NotHere => "Not on this computer".into(),
        }
    }

    pub fn is_well(&self) -> bool {
        matches!(self, Ready::Ready | Ready::Loading | Ready::NotHeld)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub entry: EntryId,
    pub title: String,
    pub current: bool,
    pub ready: Ready,
}

/// A stem as it's heard tonight.
#[derive(Debug, Clone, PartialEq)]
pub struct Stem {
    pub name: String,
    pub muted: bool,
    /// The song itself has it muted: tonight can't bring it back.
    pub silent: bool,
    pub db: f64,
}

/// The click, the count or the guide.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub name: &'static str,
    /// Its track of the song; none: the metronome.
    pub stem: Option<String>,
    pub on: bool,
    /// The song itself has it muted.
    pub silent: bool,
}

/// All the page says.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub title: String,
    pub key: Option<String>,
    /// As it's played, nudged.
    pub tempo: String,
    pub meter: String,
    /// `1:12`, and the song's length.
    pub clock: (String, String),
    pub playing: bool,
    pub now: Now,
    pub vamping: bool,
    pub queued: Option<Queued>,
    pub sections: Vec<Section>,
    pub songs: Vec<Listed>,
    /// The song after, and whether the set goes into it by itself.
    pub next: Option<Listed>,
    pub rolls_on: bool,
    pub cues: Vec<Cue>,
    pub stems: Vec<Stem>,
    pub pad: setlist::Pad,
    /// Percent.
    pub nudge: f64,
    pub health: Health,
    /// Something's called on every screen.
    pub called: bool,
    /// Calls are spoken into the guide too.
    pub spoken: bool,
}

/// The bars `from` to `to` touch.
fn bars_between(tempo: &TempoMap, from: f64, to: f64) -> i32 {
    let bar = |at: f64| tempo.bar_at(Seconds(at)).bar;
    (bar(to - ON_THE_LINE) - bar(from + ON_THE_LINE) + 1).max(0)
}

/// `1:12`.
fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

fn key_name(project: &ProjectState, at: f64) -> Option<String> {
    let key = project.key.key_at(at + ON_THE_LINE).or_else(|| project.key.key())?;
    let root = key.root_name().replace('b', "♭").replace('#', "♯");
    Some(if key.minor { format!("{root}m") } else { root })
}

/// How ready `song` is.
pub fn ready(song: &Song, prepared: &SetPrepared) -> Ready {
    if !song.here {
        return Ready::NotHere;
    }
    let held = prepared.songs.iter().find(|held| held.song.0 == song.entry.0);
    match held.map(|held| &held.prepared) {
        Some(Prepared::Ready { missing: 0 }) => Ready::Ready,
        Some(Prepared::Ready { missing }) => Ready::Missing(*missing),
        Some(Prepared::Loading) => Ready::Loading,
        Some(Prepared::Failed { why }) => Ready::Failed(why.clone()),
        Some(Prepared::Waiting | Prepared::OverBudget | Prepared::Released) | None => Ready::NotHeld,
    }
}

fn queued(given: &Given, sections: &[Section]) -> Option<Queued> {
    let coming = given.performance.queued.as_ref()?;
    let what = match &coming.to {
        MoveTo::Section { section, name, .. } => {
            let again = sections.iter().any(|row| row.region == *section && row.at == Where::Now);
            if again { format!("{name} again") } else { name.clone() }
        }
        MoveTo::End { .. } => "End of the song".into(),
        MoveTo::Stop { .. } => "Stop".into(),
    };
    Some(Queued {
        what,
        bars: bars_between(&given.project.tempo, given.at, coming.lands_at),
        late: coming.late,
    })
}

/// The track of the song named `name`, and whether the song has it silent.
fn track_named(project: &ProjectState, name: &str) -> Option<(TrackId, String)> {
    let mut tracks = project.tracks.all().iter();
    tracks
        .find(|track| track.name.trim().eq_ignore_ascii_case(name))
        .map(|track| (track.id, track.name.clone()))
}

fn silent(project: &ProjectState, track: TrackId) -> bool {
    project.mixer.strip(track).muted || project.mixer.in_a_muted_folder(&project.tracks, track)
}

const CUES: [&str; 3] = ["Click", "Count", "Guide"];

fn cues(given: &Given) -> Vec<Cue> {
    let muted = |name: &str| given.performance.stems.iter().any(|mix| mix.is(name) && mix.muted);
    CUES.into_iter()
        .filter_map(|name| match track_named(given.project, name) {
            Some((track, stem)) => {
                let silent = silent(given.project, track);
                Some(Cue {
                    name,
                    on: !silent && !muted(&stem),
                    stem: Some(stem),
                    silent,
                })
            }
            // A song without a click of its own has the metronome's.
            None if name == "Click" => Some(Cue {
                name,
                stem: None,
                on: given.metronome,
                silent: false,
            }),
            None => None,
        })
        .collect()
}

/// The song's own top tracks and folders, but for the cues.
fn stems(given: &Given) -> Vec<Stem> {
    let project = given.project;
    let top = project.tracks.all().iter().filter(|track| track.parent.is_none());
    top.filter(|track| !track.name.trim().is_empty())
        .filter(|track| !CUES.iter().any(|cue| track.name.trim().eq_ignore_ascii_case(cue)))
        .map(|track| {
            let mix = given.performance.stems.iter().find(|mix| mix.is(&track.name));
            Stem {
                name: track.name.clone(),
                muted: mix.is_some_and(|mix| mix.muted),
                silent: silent(project, track.id),
                db: mix.map_or(0.0, setlist::StemMix::trim_db),
            }
        })
        .collect()
}

/// What the page says of `given`.
pub fn shown(given: &Given) -> Shown {
    let (project, performance, at) = (given.project, given.performance, given.at);
    let tempo = &project.tempo;
    let mut regions = song_base::sections(&project.marks);
    regions.sort_by(|a, b| a.start.total_cmp(&b.start));
    let target = match performance.queued.as_ref().map(|coming| &coming.to) {
        Some(MoveTo::Section { section, .. }) => Some(*section),
        _ => None,
    };
    let sections: Vec<Section> = regions
        .iter()
        .map(|region| Section {
            region: region.id.0,
            name: region.name.clone(),
            bars: bars_between(tempo, region.start, region.end),
            at: if at + ON_THE_LINE >= region.end {
                Where::Past
            } else if at + ON_THE_LINE >= region.start {
                Where::Now
            } else {
                Where::Ahead
            },
            queued: target == Some(region.id.0),
        })
        .collect();
    let on = regions.iter().rfind(|on| at + ON_THE_LINE >= on.start && at + ON_THE_LINE < on.end);
    let now = on.map_or_else(Now::default, |on| Now {
        name: on.name.clone(),
        bar: bars_between(tempo, on.start, at + 2.0 * ON_THE_LINE),
        bars: bars_between(tempo, on.start, on.end),
        progress: (((at - on.start) / (on.end - on.start)).clamp(0.0, 1.0) * STEPS).floor() / STEPS,
    });
    let songs: Vec<Listed> = given
        .songs
        .iter()
        .map(|song| Listed {
            entry: song.entry,
            title: song.title.clone(),
            current: song.entry == performance.current,
            ready: ready(song, given.prepared),
        })
        .collect();
    let bpm = tempo.tempo_at(Seconds(at + ON_THE_LINE)) * (1.0 + performance.nudge_percent / 100.0);
    let meter = tempo.signature_at(Seconds(at + ON_THE_LINE));
    let end = regions.iter().map(|region| region.end).fold(project.end(), f64::max);
    Shown {
        title: songs
            .iter()
            .find(|song| song.current)
            .map(|song| song.title.clone())
            .unwrap_or_default(),
        key: key_name(project, at),
        tempo: if (bpm - bpm.round()).abs() < 0.05 {
            format!("{bpm:.0}")
        } else {
            format!("{bpm:.1}")
        },
        meter: format!("{}/{}", meter.numerator, meter.denominator),
        clock: (minutes(at), minutes(end)),
        playing: given.playing,
        now,
        vamping: performance.vamping.is_some(),
        queued: queued(given, &sections),
        next: performance
            .next()
            .and_then(|next| songs.iter().find(|song| song.entry == next).cloned()),
        rolls_on: performance.live,
        cues: cues(given),
        stems: stems(given),
        pad: performance.pad,
        nudge: performance.nudge_percent,
        health: given.health.clone(),
        called: given.calls.standing.is_some(),
        spoken: given.calls.spoken,
        sections,
        songs,
    }
}
