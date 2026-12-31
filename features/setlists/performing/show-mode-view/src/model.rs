//! What the page says, from what the engine answers.

use show_log::{Cause, report::ShowReport};
use show_mode::{Mode, ShowModeNow, check::Severity};
use show_recording::ShowRecordingNow;

/// What the engine said; nothing, where none is here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Given {
    /// A set is open.
    pub set: bool,
    pub mode: ShowModeNow,
    pub recording: ShowRecordingNow,
    /// How the show going on, or the last there was, went.
    pub report: Option<ShowReport>,
    /// Why what was pressed last wasn't done.
    pub refused: Option<String>,
    /// Milliseconds since 1970, UTC.
    pub now: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub severity: Severity,
    pub what: String,
    pub place: String,
    pub fix: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recording {
    /// How long the one going on is.
    pub length: Option<String>,
    pub waits: bool,
    /// What it takes, and how long the disk lasts.
    pub takes: String,
    pub with_show: bool,
    pub trouble: Option<String>,
    /// The last one's folder.
    pub last: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub title: String,
    pub length: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Last {
    pub title: String,
    pub summary: String,
    pub gaps: Vec<String>,
    pub songs: Vec<Song>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub set: bool,
    /// How long the show has been on.
    pub since: Option<String>,
    pub checking: bool,
    /// What the check came to, in a line.
    pub checked: Option<String>,
    pub found: Vec<Found>,
    pub recording: Recording,
    pub last: Option<Last>,
    pub refused: Option<String>,
}

/// `1:05`, or `1:02:05`.
fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// `count` of `one`, or of `many`.
fn counted(count: u64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn since(began: i64, now: i64) -> u64 {
    u64::try_from(now.saturating_sub(began)).unwrap_or(0) / 1_000
}

fn why(cause: Cause) -> &'static str {
    match cause {
        Cause::DeviceLost => "the sound card went",
        Cause::DiskLate => "the disk was slow",
        Cause::WorkerWaited => "the computer was too busy",
        Cause::LateBlock => "a song was too heavy",
        Cause::LateWake => "another program was in the way",
        Cause::Unknown => "nobody knows why",
    }
}

fn recording(now: ShowRecordingNow) -> Recording {
    let lasts = match now.minutes_left {
        None => String::new(),
        Some(minutes @ 0..120) => format!(" · room for {minutes} minutes"),
        Some(minutes) => format!(" · room for {} hours", minutes / 60),
    };
    let takes = match &now.rolling {
        Some(rolling) => counted(rolling.channels, "channel", "channels"),
        None => match &now.settings.inputs {
            None => "every input, and the house".to_owned(),
            Some(inputs) => counted(inputs.len() as u64, "input", "inputs"),
        },
    };
    let lost = now.rolling.as_ref().filter(|rolling| rolling.dropped > 0);
    Recording {
        length: now.rolling.as_ref().map(|rolling| clock(rolling.seconds)),
        waits: now.rolling.as_ref().is_some_and(|rolling| rolling.waits),
        takes: takes + &lasts,
        with_show: now.settings.with_show,
        trouble: now
            .trouble
            .or_else(|| lost.map(|_| "The disk is too slow for all of it: some of it is silence".to_owned())),
        last: now.last,
    }
}

fn last(report: &ShowReport, on: bool) -> Last {
    let songs = report.songs.iter().filter(|song| song.seconds >= 1.0);
    let gaps = report.gaps.iter().map(|gap| {
        let at = clock(since(report.started, gap.at));
        let place = if gap.song.is_empty() {
            String::new()
        } else {
            format!(" in {}", gap.song)
        };
        format!("{at}{place}: {}", why(gap.cause))
    });
    let mut parts = vec![
        clock(report.seconds.max(0.0) as u64),
        counted(songs.clone().count() as u64, "song", "songs"),
    ];
    parts.push(match report.gaps.len() {
        0 => "no dropouts".to_owned(),
        gaps => counted(gaps as u64, "dropout", "dropouts"),
    });
    if !report.ended && !on {
        parts.push("it was cut off".to_owned());
    }
    Last {
        title: if on { "So far".to_owned() } else { "The last show".to_owned() },
        summary: parts.join(" · "),
        gaps: gaps.collect(),
        songs: songs
            .map(|song| Song {
                title: song.title.clone(),
                length: clock(song.seconds as u64),
            })
            .collect(),
    }
}

/// What the page shows of `given`.
pub fn shown(given: Given) -> Shown {
    let since = match given.mode.mode {
        Mode::Show { since: began } => Some(clock(since(began, given.now))),
        Mode::Rehearsal => None,
    };
    let checked = given.mode.report.as_ref().map(|report| {
        let stops = report.blocking().count() as u64;
        let mut said = match (stops, report.findings.len()) {
            (0, 0) => "Nothing found: it's ready".to_owned(),
            (0, _) => "Nothing found that would stop it".to_owned(),
            _ => format!("{} the show", counted(stops, "thing stops", "things stop")),
        };
        if let Some(headroom) = report.headroom {
            said += &format!(" · its heaviest song leaves {headroom}% of the computer free");
        }
        said
    });
    let found = given.mode.report.iter().flat_map(|report| &report.findings);
    Shown {
        set: given.set,
        checking: given.mode.checking,
        checked,
        found: found
            .map(|finding| Found {
                severity: finding.severity,
                what: finding.what.clone(),
                place: finding.place.clone(),
                fix: finding.fix.clone(),
            })
            .collect(),
        recording: recording(given.recording),
        last: given
            .report
            .as_ref()
            .filter(|report| report.seconds >= 1.0)
            .map(|report| last(report, since.is_some())),
        since,
        refused: given.refused,
    }
}
