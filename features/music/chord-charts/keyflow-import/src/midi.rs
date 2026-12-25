//! A standard MIDI file: tempos, meters and keys, markers as sections, and chords
//! recognised from the notes.
//!
//! - **Chords** come from the tracks named for them (`chords`, else `keys`, `piano`…),
//!   else from all the pitched tracks together; never from the drum channel or a
//!   track named for drums. [`harmony`] says how they're recognised; each starts on a beat.
//! - **Sections** are the file's markers and cue points, each at the bar line nearest it.
//! - **A melody** comes in when a track named for one (`melody`, `lead`, `vocal`…)
//!   plays one note at a time on a sixteenth-note grid.
//!
//! `keyflow_lang::midi::import` makes a chart of a recorded MIDI map with its own marker
//! language; it keeps no key signatures and trusts its file, so it isn't used here.

mod harmony;
mod melody;

use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use spelling::Spelling;

use crate::bars::{Bar, Song, Sound, Struck};
use crate::chordpro::{Head, plural};
use crate::keyflow::MOST_BARS;
use crate::title::song_name;
use crate::{Format, Imported, Refused};

/// The drum channel, counted from 0.
const DRUMS: u8 = 9;

/// A note, in ticks from the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Note {
    pitch: u8,
    from: u64,
    to: u64,
}

#[derive(Debug, Default)]
struct Track {
    name: String,
    notes: Vec<Note>,
}

/// What a file says, sorted.
#[derive(Debug, Default)]
struct Read {
    /// Ticks to a quarter.
    quarter: u64,
    title: Option<String>,
    tracks: Vec<Track>,
    drum_notes: usize,
    /// Notes nothing lets go.
    unended: usize,
    /// Microseconds a quarter.
    tempos: Vec<(u64, u32)>,
    meters: Vec<(u64, (u8, u8))>,
    /// Sharps (flats below 0), and minor.
    keys: Vec<(u64, (i8, bool))>,
    markers: Vec<(u64, String)>,
    lyrics: usize,
    texts: usize,
    /// Pitch bends, controllers, programs: how it's played.
    playing: usize,
}

pub(crate) fn import(stem: &str, bytes: &[u8]) -> Result<Imported, Refused> {
    let unreadable = |why: String| Refused::DoesNotRead { format: Format::Midi, why };
    whole(bytes).map_err(|why| unreadable(why.to_owned()))?;
    let smf = Smf::parse(bytes).map_err(|why| unreadable(format!("it is damaged ({why})")))?;
    let read = Read::of(&smf).map_err(|why| unreadable(why.to_owned()))?;
    let end = read
        .tracks
        .iter()
        .flat_map(|track| &track.notes)
        // A note let go a little late doesn't make a bar; one struck in it does.
        .map(|note| note.to.saturating_sub(read.quarter / 4).max(note.from + 1))
        .max()
        .ok_or_else(|| unreadable("it has no notes to read chords from".to_owned()))?;
    let grid = Grid::of(&read, end).map_err(unreadable)?;
    let mut losses = Vec::new();
    let mut notes = Vec::new();
    let mut bars: Vec<Bar> = grid.bars.iter().map(|span| Bar::new(span.meter)).collect();

    keys(&read, &grid, &mut bars);
    tempos(&read, &grid, &mut bars, &mut losses);
    sections(&read, &grid, &mut bars, &mut losses);
    if read.markers.is_empty() {
        notes.push("The file marks no sections: all of it is one verse".to_owned());
    }

    let (tune, sources) = parts(&read);
    let sources = chord_tracks(sources);
    if let Some(tune) = tune {
        match melody::lanes(&tune.notes, &grid, read.quarter, &bars) {
            Ok(lanes) => {
                for (bar, lane) in bars.iter_mut().zip(lanes) {
                    bar.melody = lane;
                }
                notes.push(format!("The track “{}” is the melody", tune.shown()));
            }
            Err(why) => losses.push(format!("The melody on the track “{}”: {why}", tune.shown())),
        }
    }
    if sources.is_empty() {
        losses.push("Chords: the file has only a melody and drums".to_owned());
    } else {
        let pooled: Vec<Note> = sources.iter().flat_map(|track| track.notes.iter().copied()).collect();
        let unclear = harmony::chords(&pooled, &grid, read.quarter, &mut bars);
        let from = match sources.as_slice() {
            [one] => format!("the track “{}”", one.shown()),
            more => format!("{} together", plural(more.len(), "track")),
        };
        notes.push(format!(
            "The chords are recognised from the notes of {from}, changes on the beat: check them by ear"
        ));
        if unclear > 0 {
            losses.push(format!(
                "{} whose notes make no chord Keyflow knows: the chord before is held",
                plural(unclear, "bar")
            ));
        }
    }
    let played: usize = read.tracks.iter().filter(|track| !track.notes.is_empty()).count();
    losses.push(format!(
        "The notes themselves ({}{}): a chart has their chords, not the parts",
        plural(played, "track"),
        if read.drum_notes > 0 { " and the drums" } else { "" }
    ));
    if read.unended > 0 {
        losses.push(format!("{} the file never lets go", plural(read.unended, "note")));
    }
    if read.lyrics > 0 {
        losses.push(format!("The words ({} in the file)", plural(read.lyrics, "syllable")));
    }
    if read.texts > 0 {
        losses.push(plural(read.texts, "text note"));
    }
    if read.playing > 0 {
        losses.push("Sounds, volumes and pedals".to_owned());
    }

    // A name every program gives a file isn't the song's.
    let title = read.title.filter(|title| {
        let plain = title.trim().to_lowercase();
        let plain = plain.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
        !matches!(
            plain,
            "" | "track"
                | "tempo"
                | "tempo track"
                | "tempo map"
                | "conductor"
                | "conductor track"
                | "untitled"
                | "midi"
                | "sequence"
                | "seq"
                | "song"
                | "unnamed"
        )
    });
    Song {
        title: Some(song_name(title.as_deref(), stem)),
        artist: None,
        key: bars.first_mut().and_then(|bar| bar.key.take()),
        tempo: bars.first_mut().and_then(|bar| bar.tempo.take()),
        bars,
    }
    .finish(Format::Midi, stem, losses, notes)
}

/// Whether every chunk the file says it has is there, whole: the reader of its
/// events is kinder than that, and would take half a song for all of it.
fn whole(bytes: &[u8]) -> Result<(), &'static str> {
    const CUT: &str = "it is cut short: a track's end isn't there";
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    if !bytes.starts_with(b"MThd") {
        return Err("it isn't a MIDI file");
    }
    let header = number(4).filter(|length| *length >= 6).ok_or(CUT)?;
    let tracks = bytes
        .get(10..12)
        .map(|two| usize::from(two[0]) << 8 | usize::from(two[1]))
        .ok_or(CUT)?;
    let mut at = 8usize.checked_add(header).ok_or(CUT)?;
    let mut found = 0;
    while found < tracks {
        let length = number(at.checked_add(4).ok_or(CUT)?).ok_or(CUT)?;
        found += usize::from(&bytes[at..at + 4] == b"MTrk");
        at = at
            .checked_add(8)
            .and_then(|at| at.checked_add(length))
            .filter(|end| *end <= bytes.len())
            .ok_or(CUT)?;
    }
    Ok(())
}

impl Track {
    fn shown(&self) -> &str {
        if self.name.is_empty() { "unnamed" } else { &self.name }
    }

    /// Whether it's named for one of `words`.
    fn is_for(&self, words: &[&str]) -> bool {
        let name = self.name.to_lowercase();
        words.iter().any(|word| name.contains(word))
    }

    /// Whether its name, which may be the song's, is one of `words`: `Drums` and
    /// `Drumkit`, but not `Little Drummer Boy`.
    fn is_called(&self, words: &[&str]) -> bool {
        let name = self.name.to_lowercase();
        let all: Vec<&str> = name.split(|c: char| !c.is_alphabetic()).filter(|word| !word.is_empty()).collect();
        words.iter().any(|word| match all.as_slice() {
            [one] => one.starts_with(word),
            all => all.iter().any(|one| one == word || one.strip_suffix('s') == Some(*word)),
        })
    }

    /// Whether its notes are struck together, more than a tune's now and then are.
    fn has_chords(&self) -> bool {
        self.notes.windows(2).filter(|two| two[0].from == two[1].from).count() * 20 > self.notes.len()
    }
}

impl Read {
    fn of(smf: &Smf) -> Result<Read, &'static str> {
        let Timing::Metrical(quarter) = smf.header.timing else {
            return Err("it counts in seconds of film, not in beats");
        };
        if smf.header.format == midly::Format::Sequential {
            return Err("it is a collection of patterns, not one song");
        }
        let mut read = Read {
            quarter: u64::from(quarter.as_int()),
            ..Read::default()
        };
        if read.quarter == 0 {
            return Err("its beats have no length");
        }
        let words = |text: &[u8]| {
            // Older programs wrote the western code page.
            let text = std::str::from_utf8(text).map_or_else(|_| text.iter().copied().map(char::from).collect(), str::to_owned);
            let text = text
                .split(|c: char| c.is_whitespace() || c.is_control())
                .filter(|word| !word.is_empty());
            text.collect::<Vec<_>>().join(" ")
        };
        // Each track's last notes, when nothing lets them go; and when the file's last note is struck.
        let mut hanging: Vec<(usize, bool, Note)> = Vec::new();
        let mut last = 0;
        for (nth, events) in smf.tracks.iter().enumerate() {
            let mut now = 0u64;
            let mut track = Track::default();
            let mut drums: Vec<Note> = Vec::new();
            // Each channel's key: when it went down.
            let mut down: Vec<[Option<u64>; 128]> = vec![[None; 128]; 16];
            let mut struck = 0;
            for event in events {
                now += u64::from(event.delta.as_int());
                match event.kind {
                    TrackEventKind::Meta(meta) => match meta {
                        MetaMessage::TrackName(name) if track.name.is_empty() => track.name = words(name),
                        MetaMessage::Tempo(tempo) if tempo.as_int() > 0 => read.tempos.push((now, tempo.as_int())),
                        MetaMessage::TimeSignature(over, under, ..) if (1..=32).contains(&over) && under <= 4 => {
                            read.meters.push((now, (over, 1 << under)));
                        }
                        MetaMessage::KeySignature(sharps, minor) if (-7..=7).contains(&sharps) => read.keys.push((now, (sharps, minor))),
                        MetaMessage::Marker(text) | MetaMessage::CuePoint(text) => read.markers.push((now, words(text))),
                        MetaMessage::Lyric(_) => read.lyrics += 1,
                        MetaMessage::Text(_) => read.texts += 1,
                        _ => {}
                    },
                    TrackEventKind::Midi { channel, message } => {
                        let channel = channel.as_int();
                        let (key, on) = match message {
                            MidiMessage::NoteOn { key, vel } => (key.as_int(), vel.as_int() > 0),
                            MidiMessage::NoteOff { key, .. } => (key.as_int(), false),
                            _ => {
                                read.playing += 1;
                                continue;
                            }
                        };
                        let since = &mut down[usize::from(channel)][usize::from(key)];
                        // Struck again before it was let go: the first ends here.
                        if let Some(from) = since.take().filter(|from| *from < now) {
                            let note = Note { pitch: key, from, to: now };
                            let into = if channel == DRUMS { &mut drums } else { &mut track.notes };
                            into.push(note);
                        }
                        *since = on.then_some(now);
                        if on {
                            struck = now;
                        }
                    }
                    _ => {}
                }
            }
            for (channel, keys) in down.iter().enumerate() {
                for (key, from) in keys.iter().enumerate() {
                    let Some(from) = *from else { continue };
                    // Nothing lets it go. One others were struck after was
                    // forgotten: how long it was meant to be isn't known.
                    if from + read.quarter / 4 < struck || from == now {
                        read.unended += 1;
                        continue;
                    }
                    // A bar at most: a file may end long after its music.
                    let to = now.min(from + read.quarter * 4);
                    let note = Note {
                        pitch: key as u8,
                        from,
                        to,
                    };
                    hanging.push((nth, channel == usize::from(DRUMS), note));
                }
            }
            last = last.max(struck);
            if nth == 0 {
                read.title = Some(track.name.clone()).filter(|name| !name.is_empty());
            }
            read.drum_notes += drums.len();
            read.tracks.push(track);
        }
        for (track, is_drum, note) in hanging {
            if note.to < last {
                read.unended += 1;
            } else if is_drum {
                read.drum_notes += 1;
            } else {
                read.tracks[track].notes.push(note);
            }
        }
        for track in &mut read.tracks {
            track.notes.sort_by_key(|note| (note.from, note.pitch));
        }
        // The only track's name is often the song's.
        let sole = read.tracks.iter().filter(|track| !track.notes.is_empty()).count() == 1;
        let drums = ["drum", "perc", "click", "metronome", "percussion", "drumkit", "drumset"];
        for track in &mut read.tracks {
            let is_drums = if sole { track.is_called(&drums) } else { track.is_for(&drums) };
            if is_drums {
                read.drum_notes += track.notes.len();
                track.notes.clear();
            }
        }
        read.tempos.sort_by_key(|(at, _)| *at);
        read.meters.sort_by_key(|(at, _)| *at);
        read.keys.sort_by_key(|(at, _)| *at);
        read.markers.sort_by_key(|(at, _)| *at);
        read.markers.retain(|(_, name)| !name.is_empty());
        // The only track's name is a part's when it is one: `Piano` isn't a song.
        let part = [
            "piano", "chord", "keys", "melody", "lead", "vocal", "bass", "guitar", "drum", "strings",
        ];
        if read
            .tracks
            .first()
            .is_some_and(|track| !track.notes.is_empty() && track.is_called(&part))
        {
            read.title = None;
        }
        Ok(read)
    }
}

/// A bar's place in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: u64,
    to: u64,
    meter: (u8, u8),
}

impl Span {
    /// How many of its written beats go into one that's felt: three in 6/8.
    fn felt(self) -> u32 {
        let (over, under) = self.meter;
        if under >= 8 && over >= 6 && over % 3 == 0 { 3 } else { 1 }
    }
}

/// The file's bars.
#[derive(Debug)]
struct Grid {
    bars: Vec<Span>,
}

impl Grid {
    /// The bars from the start to `end`, each in its meter; a meter that changes
    /// inside a bar holds from the next.
    fn of(read: &Read, end: u64) -> Result<Grid, String> {
        let mut bars = Vec::new();
        let mut from = 0;
        let mut meters = read.meters.iter().peekable();
        let mut meter = (4, 4);
        while from < end {
            while let Some((_, next)) = meters.next_if(|(at, _)| *at <= from) {
                meter = *next;
            }
            let length = read.quarter * 4 * u64::from(meter.0) / u64::from(meter.1);
            if length == 0 {
                return Err("its bars have no length".to_owned());
            }
            bars.push(Span {
                from,
                to: from + length,
                meter,
            });
            from += length;
            if bars.len() > MOST_BARS {
                return Err(format!("it is over the {MOST_BARS} bars a chart may have here"));
            }
        }
        Ok(Grid { bars })
    }

    /// The bar whose line is nearest `at`; none after the last bar's middle.
    fn nearest(&self, at: u64) -> Option<usize> {
        let bar = self.bars.partition_point(|bar| bar.to <= at);
        let span = self.bars.get(bar)?;
        let bar = bar + usize::from(at - span.from > (span.to - span.from) / 2);
        (bar < self.bars.len()).then_some(bar)
    }
}

/// Each key at the bar nearest it, where it is another than before.
fn keys(read: &Read, grid: &Grid, bars: &mut [Bar]) {
    let mut before = None;
    for (at, key) in &read.keys {
        let Some(bar) = grid.nearest(*at) else { continue };
        if before != Some(*key) {
            bars[bar].key = Some(key_token(*key));
        }
        before = Some(*key);
    }
}

fn key_token((sharps, minor): (i8, bool)) -> String {
    let tonic = Spelling::from_fifths(i32::from(sharps) + if minor { 3 } else { 0 });
    format!("#{tonic}{}", if minor { "m" } else { "" })
}

/// The tempo each bar starts at, where it is another than before.
fn tempos(read: &Read, grid: &Grid, bars: &mut [Bar], losses: &mut Vec<String>) {
    let mut before = None;
    let mut inside = 0;
    for (bar, span) in bars.iter_mut().zip(&grid.bars) {
        let known = read.tempos.partition_point(|(at, _)| *at <= span.from);
        inside += read.tempos[known..].partition_point(|(at, _)| *at < span.to);
        let Some((_, micros)) = known.checked_sub(1).map(|last| read.tempos[last]) else {
            continue;
        };
        // In quarters, whatever the meter: how a chart writes a tempo.
        let bpm = (60_000_000.0 / f64::from(micros)).clamp(20.0, 400.0);
        if before != Some(bpm) {
            bar.tempo = Some(bpm);
        }
        before = Some(bpm);
    }
    if inside > 0 {
        losses.push(format!(
            "{} inside bars: a bar has the tempo it starts at",
            plural(inside, "tempo change")
        ));
    }
}

/// Each marker opens a section at the bar line nearest it; a second at one line is a cue.
fn sections(read: &Read, grid: &Grid, bars: &mut [Bar], losses: &mut Vec<String>) {
    let mut after: Vec<String> = Vec::new();
    for (at, name) in &read.markers {
        match grid.nearest(*at) {
            None => after.push(format!("“{name}”")),
            Some(bar) if bars[bar].opens.is_some() => bars[bar].cues.push(name.clone()),
            Some(bar) => match Head::called(name) {
                Some(head) => bars[bar].opens = Some(head),
                None => bars[bar].cues.push(name.clone()),
            },
        }
    }
    // What stands before the first marker is what leads to it.
    if bars.first().is_some_and(|bar| bar.opens.is_none()) && bars.iter().any(|bar| bar.opens.is_some()) {
        bars[0].opens = Some(Head::known("IN"));
    }
    if !after.is_empty() {
        after.truncate(8);
        losses.push(format!("Markers after the last note: {}", after.join(", ")));
    }
}

/// The track with the tune, if one is named for it, and the other pitched ones.
fn parts(read: &Read) -> (Option<&Track>, Vec<&Track>) {
    let pitched: Vec<&Track> = read.tracks.iter().filter(|track| !track.notes.is_empty()).collect();
    let sole = pitched.len() == 1;
    let tune = pitched
        .iter()
        // `Lead Sheet`, all of it on one track, has the chords in it.
        .filter(|track| !(sole && track.has_chords()))
        .find(|track| track.is_for(&["melody", "vocal", "vox", "voice", "lead"]) && !track.is_for(&["chord", "back"]))
        .copied();
    let others = pitched
        .into_iter()
        .filter(|track| tune.is_none_or(|tune| !std::ptr::eq(tune, *track)))
        .collect();
    (tune, others)
}

/// The tracks chords are read from: those named for chords, else for keys, else all.
fn chord_tracks(tracks: Vec<&Track>) -> Vec<&Track> {
    [&["chord"][..], &["keys", "keyboard", "piano", "rhodes", "organ"][..]]
        .into_iter()
        .map(|words| tracks.iter().copied().filter(|track| track.is_for(words)).collect::<Vec<_>>())
        .find(|named| !named.is_empty())
        .unwrap_or(tracks)
}

/// The chord `name` from the written beat `at` on.
fn struck(at: u32, name: &str) -> Struck {
    Struck::new(at, Sound::Chord(name.to_owned()))
}
