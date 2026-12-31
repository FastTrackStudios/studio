//! What a log says of its show, song by song.

use alloc::string::String;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Cause, Kind, Line};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShowReport {
    pub set: String,
    /// Milliseconds since 1970, UTC.
    pub started: i64,
    pub seconds: f64,
    pub songs: Vec<SongReport>,
    /// Every gap in the sound: when (as `started`), how many at once, why.
    pub gaps: Vec<GapReport>,
    /// The fullest bar, percent of the time a block has.
    pub fullest: f64,
    /// Times somebody was told no.
    pub refused: u32,
    /// Lines the disk was too slow for.
    pub lost_lines: u64,
    /// It ended as it should, not by the computer going.
    pub ended: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SongReport {
    pub title: String,
    pub started: i64,
    pub seconds: f64,
    /// Each section played, in the order first heard, and how many times.
    pub sections: Vec<(String, u32)>,
    pub gaps: u64,
    pub fullest: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GapReport {
    pub at: i64,
    pub song: String,
    pub count: u64,
    pub cause: Cause,
}

fn seconds(from: i64, to: i64) -> f64 {
    to.saturating_sub(from).max(0) as f64 / 1_000.0
}

pub fn report(lines: &[Line]) -> ShowReport {
    let mut show = ShowReport::default();
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return show;
    };
    show.started = first.wall;
    show.seconds = seconds(first.wall, last.wall);
    for line in lines {
        match &line.kind {
            Kind::Set { name } => show.set.clone_from(name),
            Kind::Song { title, .. } => {
                if let Some(before) = show.songs.last_mut() {
                    before.seconds = seconds(before.started, line.wall);
                }
                show.songs.push(SongReport {
                    title: title.clone(),
                    started: line.wall,
                    ..SongReport::default()
                });
            }
            Kind::Section { name, .. } => {
                if let Some(song) = show.songs.last_mut() {
                    match song.sections.iter_mut().find(|(known, _)| known == name) {
                        Some((_, times)) => *times += 1,
                        None => song.sections.push((name.clone(), 1)),
                    }
                }
            }
            Kind::Gap { count, cause } => {
                let song = show.songs.last_mut();
                show.gaps.push(GapReport {
                    at: line.wall,
                    song: song.as_ref().map(|song| song.title.clone()).unwrap_or_default(),
                    count: *count,
                    cause: *cause,
                });
                if let Some(song) = song {
                    song.gaps += count;
                }
            }
            Kind::Bar(bar) => {
                show.fullest = show.fullest.max(bar.load);
                if let Some(song) = show.songs.last_mut() {
                    song.fullest = song.fullest.max(bar.load);
                }
            }
            Kind::Action { refused, .. } => show.refused += u32::from(refused.is_some()),
            Kind::Lost { lines } => show.lost_lines += lines,
            Kind::End => show.ended = true,
            Kind::Place { .. }
            | Kind::Tempo(_)
            | Kind::Device { .. }
            | Kind::Marker { .. }
            | Kind::Call { .. }
            | Kind::ShowMode { .. }
            | Kind::Other { .. } => {}
        }
    }
    if let Some(song) = show.songs.last_mut() {
        song.seconds = seconds(song.started, last.wall);
    }
    show
}
