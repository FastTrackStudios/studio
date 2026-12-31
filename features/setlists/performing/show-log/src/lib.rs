//! What happened in a show, for afterwards: every action, every song and
//! section with its passes, where the playhead was put, every gap in the
//! sound with its cause, and how the computer was each bar.
//!
//! - [`Line`] and [`Kind`]: one event, at the engine's frame and the wall's
//!   time.
//! - [`write_line`] and [`read_lines`]: a line of text an event, its fields
//!   apart by tabs, [`HEADER`] first. A file cut short (a power cut) reads
//!   up to its last whole line, and a line of a later version is kept as it
//!   is ([`Kind::Other`]).
//! - [`watch::Watch`]: the lines a look at the engine comes to.
//! - [`report::report`]: what a log says, song by song.
//! - [`ShowLogAction`] and [`ShowLogError`]: starting and stopping it.
//!
//! Nothing here, or in what writes it, runs on the audio thread: what that
//! thread counts (gaps, late blocks) is read from its counters.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub mod report;
#[cfg(test)]
mod tests;
pub mod watch;

/// The first line: what the file is, and its version.
pub const HEADER: &str = "show-log\t1";

/// One event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    /// The engine's clock, frames.
    pub frame: u64,
    /// Milliseconds since 1970, UTC.
    pub wall: i64,
    #[serde(flatten)]
    pub kind: Kind,
}

/// What a gap in the sound came of, as far as anybody can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The sound card went.
    DeviceLost,
    /// A block took longer than it had.
    LateBlock,
    /// The computer woke the sound late.
    LateWake,
    /// The sound waited for one of its helpers.
    WorkerWaited,
    /// A sample or a file wasn't read in time.
    DiskLate,
    Unknown,
}

impl Cause {
    pub const ALL: [Cause; 6] = [
        Cause::DeviceLost,
        Cause::LateBlock,
        Cause::LateWake,
        Cause::WorkerWaited,
        Cause::DiskLate,
        Cause::Unknown,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Cause::DeviceLost => "device-lost",
            Cause::LateBlock => "late-block",
            Cause::LateWake => "late-wake",
            Cause::WorkerWaited => "worker-waited",
            Cause::DiskLate => "disk-late",
            Cause::Unknown => "unknown",
        }
    }
}

/// How the computer was over a bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bar {
    /// Of the time there was, how much a block took on average, percent.
    pub load: f64,
    /// Blocks that took longer than they had.
    pub over: u64,
    /// Blocks woken for late, by the device's count or ours.
    pub late: u64,
    /// Blocks that waited for a helper.
    pub waited: u64,
    /// Reads of a sample that came too late.
    pub reads: u64,
}

/// The tempo and the meter the song has here, and where in it the bar
/// heard began: said where they change, and wherever the playhead was put.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tempo {
    /// Where the bar began, seconds of the song.
    pub bar: f64,
    /// Quarter notes a minute, as the song has it.
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    /// A set begun: its name.
    Set {
        name: String,
    },
    /// Something somebody did; why not, when it was refused.
    Action {
        name: String,
        by: String,
        refused: Option<String>,
    },
    /// The song heard from here: its entry in the set, and its title.
    Song {
        entry: u64,
        title: String,
    },
    /// A section begun, the `pass`th time in this song.
    Section {
        name: String,
        pass: u32,
    },
    /// The playhead is at `seconds` of the song here, going `speed` seconds
    /// a second (0: it stands). It goes on from there till the next.
    Place {
        seconds: f64,
        speed: f64,
    },
    Tempo(Tempo),
    /// The sound card went, or came back.
    Device {
        lost: bool,
    },
    /// The sound had `count` gaps since the last look.
    Gap {
        count: u64,
        cause: Cause,
    },
    Bar(Bar),
    /// A marker dropped live.
    Marker {
        id: u64,
        name: String,
    },
    /// Something called on every screen; by nobody: what the set queued.
    Call {
        text: String,
        by: String,
    },
    /// Show mode begun or left.
    ShowMode {
        on: bool,
    },
    /// So many lines weren't written: the disk was too slow for them.
    Lost {
        lines: u64,
    },
    /// The log ended as it should.
    End,
    /// A later version's: its word and its fields, as written.
    Other {
        line: String,
    },
}

/// `text` in a field: a tab or a line's end in it spelled out.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            letter => out.push(letter),
        }
    }
    out
}

fn plain(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut letters = field.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => match letters.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            },
            letter => out.push(letter),
        }
    }
    out
}

/// `line` as it's written, without its line's end.
pub fn write_line(line: &Line) -> String {
    let yes = |on: bool| u8::from(on);
    let kind = match &line.kind {
        Kind::Set { name } => format!("set\t{}", escaped(name)),
        Kind::Action { name, by, refused } => format!(
            "action\t{}\t{}{}",
            escaped(name),
            escaped(by),
            refused.as_ref().map_or_else(String::new, |why| format!("\t{}", escaped(why)))
        ),
        Kind::Song { entry, title } => format!("song\t{entry}\t{}", escaped(title)),
        Kind::Section { name, pass } => format!("section\t{pass}\t{}", escaped(name)),
        Kind::Place { seconds, speed } => format!("place\t{seconds}\t{speed}"),
        Kind::Tempo(tempo) => format!("tempo\t{}\t{}\t{}\t{}", tempo.bar, tempo.bpm, tempo.beats, tempo.unit),
        Kind::Device { lost } => format!("device\t{}", if *lost { "lost" } else { "back" }),
        Kind::Gap { count, cause } => format!("gap\t{count}\t{}", cause.word()),
        Kind::Bar(bar) => format!("bar\t{}\t{}\t{}\t{}\t{}", bar.load, bar.over, bar.late, bar.waited, bar.reads),
        Kind::Marker { id, name } => format!("marker\t{id}\t{}", escaped(name)),
        Kind::Call { text, by } => format!("call\t{}\t{}", escaped(text), escaped(by)),
        Kind::ShowMode { on } => format!("show-mode\t{}", yes(*on)),
        Kind::Lost { lines } => format!("lost\t{lines}"),
        Kind::End => "end".to_string(),
        Kind::Other { line } => line.clone(),
    };
    format!("{}\t{}\t{kind}", line.frame, line.wall)
}

/// None: it isn't one whole line of a log.
fn read_line(text: &str) -> Option<Line> {
    let mut parts = text.splitn(3, '\t');
    let (frame, wall, rest) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
    let kind = read_kind(rest).unwrap_or_else(|| Kind::Other { line: rest.to_string() });
    Some(Line { frame, wall, kind })
}

/// None: a word, or fields, this version doesn't know.
fn read_kind(text: &str) -> Option<Kind> {
    let fields: Vec<&str> = text.split('\t').collect();
    Some(match fields.as_slice() {
        ["set", name] => Kind::Set { name: plain(name) },
        ["action", name, by] => Kind::Action {
            name: plain(name),
            by: plain(by),
            refused: None,
        },
        ["action", name, by, why] => Kind::Action {
            name: plain(name),
            by: plain(by),
            refused: Some(plain(why)),
        },
        ["song", entry, title] => Kind::Song {
            entry: entry.parse().ok()?,
            title: plain(title),
        },
        ["section", pass, name] => Kind::Section {
            name: plain(name),
            pass: pass.parse().ok()?,
        },
        ["place", seconds, speed] => Kind::Place {
            seconds: seconds.parse().ok()?,
            speed: speed.parse().ok()?,
        },
        ["tempo", bar, bpm, beats, unit] => Kind::Tempo(Tempo {
            bar: bar.parse().ok()?,
            bpm: bpm.parse().ok()?,
            beats: beats.parse().ok()?,
            unit: unit.parse().ok()?,
        }),
        ["device", "lost"] => Kind::Device { lost: true },
        ["device", "back"] => Kind::Device { lost: false },
        ["gap", count, cause] => Kind::Gap {
            count: count.parse().ok()?,
            cause: *Cause::ALL.iter().find(|known| known.word() == *cause)?,
        },
        ["bar", load, over, late, waited, reads] => Kind::Bar(Bar {
            load: load.parse().ok()?,
            over: over.parse().ok()?,
            late: late.parse().ok()?,
            waited: waited.parse().ok()?,
            reads: reads.parse().ok()?,
        }),
        ["marker", id, name] => Kind::Marker {
            id: id.parse().ok()?,
            name: plain(name),
        },
        ["call", text, by] => Kind::Call {
            text: plain(text),
            by: plain(by),
        },
        ["show-mode", on @ ("0" | "1")] => Kind::ShowMode { on: *on == "1" },
        ["lost", lines] => Kind::Lost {
            lines: lines.parse().ok()?,
        },
        ["end"] => Kind::End,
        _ => return None,
    })
}

/// A log read back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadBack {
    pub lines: Vec<Line>,
    /// Where the last line is cut short, or isn't one: bytes from the
    /// start. What's before it is whole.
    pub truncated_at: Option<usize>,
}

/// What `text`, a log's file, says; none when it isn't a log's.
pub fn read_lines(text: &str) -> Option<ReadBack> {
    let mut read = ReadBack::default();
    let mut at = 0;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let whole = line.strip_suffix('\n');
        if index == 0 {
            if whole? != HEADER {
                return None;
            }
        } else {
            match whole.and_then(read_line) {
                Some(line) => read.lines.push(line),
                None => {
                    read.truncated_at = Some(at);
                    break;
                }
            }
        }
        at += line.len();
    }
    (at > 0).then_some(read)
}

/// Starting and stopping the log. As JSON `{"action": "start_log"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ShowLogAction {
    /// Write what happens from now on in a new file of `folder` (none: the
    /// show logs' own, beside the setlists). A set that plays starts one by
    /// itself.
    StartLog {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// End the log: its file is whole and on the disk.
    StopLog,
}

/// Why the log didn't start, stop or read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ShowLogError {
    #[error("the show is logged already, in {file}")]
    AlreadyLogging { file: String },
    #[error("no show is being logged")]
    NotLogging,
    #[error("no folder is set for show logs: say one, or open a setlist")]
    NoFolder,
    #[error("the show log at {path} can't be written or read: {why}")]
    File { path: String, why: String },
}

/// The log now, or the last there was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShowLog {
    pub on: bool,
    /// Its file.
    pub file: String,
    /// Its lines from the one asked for.
    pub lines: Vec<Line>,
    /// The line to ask from next time.
    pub next: u32,
}

/// The JSON Schema of [`ShowLogAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ShowLogAction)
}
