//! The check before a show: [`Facts`] gathered from the engine, and what
//! they come to, the worst first.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Of a block's time, how much a song may take before it's said, percent.
pub const HEADROOM_WARNS: u32 = 70;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// The show can't start.
    Blocks,
    /// It can, and may go wrong here.
    Warns,
    /// Worth knowing.
    Notes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub severity: Severity,
    pub what: String,
    /// The song, the track or the device; empty for the computer.
    #[serde(rename = "where")]
    pub place: String,
    /// What to do about it.
    pub fix: String,
}

impl Finding {
    /// In a line.
    pub fn said(&self) -> String {
        if self.place.is_empty() {
            self.what.clone()
        } else {
            format!("{}: {}", self.place, self.what)
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    /// The set looked at.
    pub set: String,
    /// The worst first.
    pub findings: Vec<Finding>,
    /// When, milliseconds since 1970, UTC.
    pub measured_at: i64,
    /// Of a block's time, what the heaviest song leaves free, percent;
    /// none when no song was played through.
    pub headroom: Option<u32>,
}

impl Report {
    pub fn blocking(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|finding| finding.severity == Severity::Blocks)
    }
}

/// Whether a song's recordings are in memory for its turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Held {
    Ready,
    #[default]
    NotYet,
    OverBudget,
    Released,
    Failed(String),
}

/// What playing a song through, unheard, came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tried {
    /// Of a block's time, how much the slowest blocks took, percent.
    pub load: u32,
    /// Its plug-ins that don't run, in words.
    pub without: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub title: String,
    /// Why it can't be opened here.
    pub not_here: Option<String>,
    pub held: Held,
    /// Its recordings that aren't here, or don't read.
    pub unread: Vec<String>,
    /// The rates of its recordings that aren't the engine's, Hz.
    pub rates: Vec<u32>,
    pub seconds: f64,
    /// None: it couldn't be, and why.
    pub tried: Option<Result<Tried, String>>,
}

/// A track that plays late to whoever plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct Late {
    pub track: String,
    pub ms: f64,
    /// What keeps it from being heard the short way.
    pub why: Option<String>,
}

/// What was looked at. The default is a computer with nothing wrong and no
/// set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub set: Option<String>,
    pub songs: Vec<Song>,
    /// Files of the songs and sets that don't read, and why.
    pub broken: Vec<(String, String)>,
    /// The output's name, when it's gone.
    pub output_lost: Option<String>,
    /// Tracks whose MIDI input or output isn't here.
    pub ports_missing: Vec<String>,
    /// How the sound is scheduled, when that isn't as real time.
    pub priority: Option<String>,
    /// The engine's rate, Hz.
    pub rate: u32,
    /// How long a recording can go on, seconds, when any track is armed.
    pub recording_seconds: Option<u64>,
    /// What somebody playing live may wait to hear themselves, ms.
    pub monitor_ms: f64,
    pub late: Vec<Late>,
    /// Tracks for the players alone that no output of theirs plays.
    pub unheard: Vec<String>,
    /// Work that goes on: it will wait.
    pub working: Vec<String>,
}

fn finding(severity: Severity, place: &str, what: impl Into<String>, fix: &str) -> Finding {
    Finding {
        severity,
        what: what.into(),
        place: place.to_string(),
        fix: fix.to_string(),
    }
}

/// Up to three of `names`, and how many more.
fn some(names: &[String]) -> String {
    let more = names.len().saturating_sub(3);
    let named = names[..names.len() - more].join(", ");
    if more == 0 { named } else { format!("{named} and {more} more") }
}

fn of_song(song: &Song, rate: u32) -> Vec<Finding> {
    use Severity::{Blocks, Notes, Warns};
    let mut found = Vec::new();
    let mut say = |severity, what: String, fix| found.push(finding(severity, &song.title, what, fix));
    if let Some(why) = &song.not_here {
        say(Blocks, why.clone(), "Put the song on this computer, or take it out of the set");
        return found;
    }
    if !song.unread.is_empty() {
        let what = format!("{} of its recordings don't play: {}", song.unread.len(), some(&song.unread));
        say(Blocks, what, "Find the missing media, or remove the items that use it");
    }
    match &song.held {
        Held::Ready => {}
        Held::NotYet => say(Warns, "it isn't loaded yet".into(), "Wait for the set to load, then check again"),
        Held::OverBudget => say(
            Blocks,
            "the set takes more memory than it may, so this song isn't loaded".into(),
            "Let the set use more memory, or release songs you won't play",
        ),
        Held::Released => say(Warns, "it was let go, and loads when you go to it".into(), "Prepare the song"),
        Held::Failed(why) => say(Blocks, format!("it couldn't be loaded: {why}"), "Open the song to see what's wrong"),
    }
    match &song.tried {
        None => {}
        Some(Err(why)) => say(
            Blocks,
            format!("it couldn't be played through: {why}"),
            "Open the song to see what's wrong",
        ),
        Some(Ok(tried)) => {
            if !tried.without.is_empty() {
                let what = format!("plug-ins that don't run: {}", some(&tried.without));
                say(Blocks, what, "Install or replace the plug-in, or print the track");
            }
            if tried.load > HEADROOM_WARNS {
                let what = format!("its busiest bars take {} % of the time there is", tried.load);
                say(Warns, what, "Use a larger buffer, or print its heaviest tracks");
            }
        }
    }
    if !song.rates.is_empty() {
        let rates: Vec<String> = song.rates.iter().map(|rate| format!("{rate} Hz")).collect();
        let what = format!("recordings at {} are converted to {rate} Hz", rates.join(" and "));
        say(Notes, what, "Nothing to do: it's done as they load");
    }
    found
}

/// What `facts` come to, the worst first and the songs in their order.
pub fn findings(facts: &Facts) -> Vec<Finding> {
    use Severity::{Blocks, Notes, Warns};
    let mut found = Vec::new();
    match &facts.set {
        None => found.push(finding(Blocks, "", "no set is open", "Open the set you're going to play")),
        Some(set) if facts.songs.is_empty() => found.push(finding(Blocks, set, "it has no songs", "Add its songs")),
        Some(_) => {}
    }
    if let Some(output) = &facts.output_lost {
        let fix = "Plug the sound card in, or choose another output";
        found.push(finding(Blocks, output, "the sound card is gone", fix));
    }
    if let Some(how) = &facts.priority {
        let what = format!("the system doesn't give the sound its real-time priority ({how})");
        found.push(finding(
            Blocks,
            "",
            what,
            "Allow this user real-time priority, then start the app again",
        ));
    }
    found.extend(facts.songs.iter().flat_map(|song| of_song(song, facts.rate)));
    for (path, why) in &facts.broken {
        found.push(finding(
            Warns,
            path,
            format!("the file doesn't read: {why}"),
            "Mend the file, or restore an older one",
        ));
    }
    for track in &facts.ports_missing {
        let fix = "Plug the device in, or choose another for the track";
        found.push(finding(Warns, track, "its MIDI device isn't here", fix));
    }
    let set_seconds: f64 = facts.songs.iter().map(|song| song.seconds).sum();
    if let Some(left) = facts.recording_seconds.filter(|left| (*left as f64) < set_seconds) {
        let what = format!(
            "the disk has room to record {} minutes, and the set is {} long",
            left / 60,
            rounded_up(set_seconds / 60.0)
        );
        found.push(finding(Warns, "", what, "Free some room, or record on another disk"));
    }
    for late in facts.late.iter().filter(|late| late.ms > facts.monitor_ms) {
        let why = late.why.as_ref().map(|why| format!(" ({why})")).unwrap_or_default();
        let what = format!("whoever plays it hears it {:.1} ms late{why}", late.ms);
        found.push(finding(
            Warns,
            &late.track,
            what,
            "Take the slow plug-in out of its way, or use a smaller buffer",
        ));
    }
    for track in &facts.unheard {
        let fix = "Send it to the players' outputs";
        found.push(finding(
            Warns,
            track,
            "it's for the players alone, and none of their outputs plays it",
            fix,
        ));
    }
    for work in &facts.working {
        found.push(finding(
            Notes,
            "",
            format!("{work}: it waits while the show is on"),
            "Nothing to do",
        ));
    }
    found.sort_by_key(|finding| finding.severity);
    found
}

/// `minutes` rounded up (`f64::ceil` is std's).
fn rounded_up(minutes: f64) -> u64 {
    let whole = minutes as u64;
    whole + u64::from(minutes > whole as f64)
}

/// The report of `facts`, looked at `now`.
pub fn report(facts: &Facts, now: i64) -> Report {
    let loads = facts.songs.iter().filter_map(|song| Some(song.tried.as_ref()?.as_ref().ok()?.load));
    Report {
        set: facts.set.clone().unwrap_or_default(),
        findings: findings(facts),
        measured_at: now,
        headroom: loads.max().map(|load| 100u32.saturating_sub(load)),
    }
}
