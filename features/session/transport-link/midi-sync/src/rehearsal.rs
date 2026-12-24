//! What an outside player sends while it plays its arrangement, generated
//! from the follow table: for a rehearsal without the player (sent through
//! a virtual MIDI port), and for tests. Each message with its time, in µs
//! from the start.
//!
//! - [`clock`]: as Ableton Live sends with its MIDI Clock Type "Song" and a
//!   song-note track with Chase MIDI Notes on: started from a place, the
//!   held song's note (chased), a Song Position Pointer (sixteenths, 14
//!   bits: wrapped past [`POINTER_BEATS`], which is what Live does there is
//!   not known) and a Continue (a Start from the top); a tick every 24th
//!   of a beat through the tempo map; each song's note on at its start and
//!   off at its end; a Stop and the note off at the end.
//! - [`timecode`]: MIDI Time Code quarter frames of the arrangement's
//!   seconds from a place (as a timecode sender plays it), `offset`
//!   seconds added (the timecode at the arrangement's start), a full frame
//!   where it stops.

use transport_link::{Arrangement, FrameRate, POINTER_BEATS};

use crate::{PPQN, timecode_at};

/// A message and when it goes, µs from the start.
pub type Timed = (u64, Vec<u8>);

/// The note-on and note-off of the song note `note` (channel 1).
fn note_on(note: u8) -> Vec<u8> {
    vec![0x90, note, 100]
}

fn note_off(note: u8) -> Vec<u8> {
    vec![0x80, note, 0]
}

/// The clock, pointer and song notes from beat `from` (taken down to a
/// sixteenth, as a pointer says it) to beat `until`.
pub fn clock(arrangement: &Arrangement, from: f64, until: f64) -> Vec<Timed> {
    let from = (from.max(0.0) * 4.0).floor() / 4.0;
    let us = |beats: f64| ((arrangement.seconds_at(beats) - arrangement.seconds_at(from)) * 1e6).round() as u64;
    let mut out: Vec<Timed> = Vec::new();
    // Play starts: the song under the place chased, then where, then go.
    if let Some(song) = arrangement
        .songs
        .iter()
        .find(|song| from >= song.start_beats && from < song.end_beats)
        && let Some(note) = song.note
    {
        out.push((0, note_on(note)));
    }
    if from == 0.0 {
        out.push((0, vec![0xfa]));
    } else {
        let sixteenths = ((from * 4.0) as u64 % (POINTER_BEATS as u64 * 4)) as u16;
        out.push((0, vec![0xf2, (sixteenths & 0x7f) as u8, (sixteenths >> 7) as u8]));
        out.push((0, vec![0xfb]));
    }
    // Ticks, and the songs' notes on and off where they fall among them.
    let mut edges: Vec<(f64, Vec<u8>)> = Vec::new();
    for song in &arrangement.songs {
        let Some(note) = song.note else { continue };
        if song.start_beats > from && song.start_beats < until {
            edges.push((song.start_beats, note_on(note)));
        }
        if song.end_beats > from && song.end_beats < until {
            edges.push((song.end_beats, note_off(note)));
        }
    }
    let ticks = ((until - from) * f64::from(PPQN)).floor() as u64;
    for k in 0..=ticks {
        let beats = from + k as f64 / f64::from(PPQN);
        // A note at or before this tick goes first (an end before a start).
        edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1[0].cmp(&b.1[0])));
        while let Some(edge) = edges.first().filter(|edge| edge.0 <= beats + 1e-9) {
            out.push((us(edge.0), edge.1.clone()));
            edges.remove(0);
        }
        out.push((us(beats), vec![0xf8]));
    }
    let end = us(until);
    out.push((end, vec![0xfc]));
    if let Some(note) = arrangement
        .songs
        .iter()
        .find(|song| until > song.start_beats && until <= song.end_beats)
        .and_then(|song| song.note)
    {
        out.push((end, note_off(note)));
    }
    out
}

/// MIDI Time Code at `rate` from the arrangement's second `from` to
/// `until`, the timecode `offset` seconds on from the arrangement's (an
/// hour for 01:00:00:00 at its start); a full frame where it stops.
pub fn timecode(from: f64, until: f64, rate: FrameRate, offset: f64) -> Vec<Timed> {
    let fps = rate.fps();
    let quarter_us = 1e6 / (fps * 4.0);
    // Pieces go out in sets of eight from an even frame.
    let first = (((from + offset) * fps).ceil() as u64 + 1) & !1;
    let last = ((until + offset) * fps).floor() as u64;
    let mut out: Vec<Timed> = Vec::new();
    let mut count = first;
    while count + 2 <= last {
        let tc = timecode_at((count as f64 + 0.5) / fps, rate);
        let bytes = [tc.frames, tc.seconds, tc.minutes, tc.hours | (rate.code() << 5)];
        for piece in 0..8u8 {
            let byte = bytes[usize::from(piece / 2)];
            let nibble = if piece % 2 == 0 { byte & 0x0f } else { byte >> 4 };
            let at = ((count - first) * 4 + u64::from(piece)) as f64 * quarter_us;
            out.push((at.round() as u64, vec![0xf1, (piece << 4) | nibble]));
        }
        count += 2;
    }
    let stopped = timecode_at((count as f64 + 0.5) / fps, rate);
    let at = ((count - first) * 4) as f64 * quarter_us;
    out.push((
        at.round() as u64,
        vec![
            0xf0,
            0x7f,
            0x7f,
            0x01,
            0x01,
            stopped.hours | (rate.code() << 5),
            stopped.minutes,
            stopped.seconds,
            stopped.frames,
            0xf7,
        ],
    ));
    out
}
