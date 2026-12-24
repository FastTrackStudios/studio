//! A song of bars written as Keyflow text: what an iReal Pro song and a MIDI file
//! both become. Bars are written as the MusicXML reader writes them (one with a
//! sign or words of its own on its line, the others four to a line), and the text is
//! read back before it is handed on.

use chord_chart::chart::RoadSign;
use keyflow_lang::text::chart::parse_chart;
use keyflow_lang::text::rests::bar_rest;

use crate::chordpro::{Head, clean_label, first_words, heading};
use crate::keyflow::MOST_BARS;
use crate::title::song_name;
use crate::{Format, Imported, Refused};

/// How many bars stand on one line of the text.
const BARS_A_LINE: usize = 4;

/// What sounds from a place in a bar on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sound {
    Chord(String),
    /// "N.C.": the band plays no chord.
    NoChord,
    /// Nothing is said yet.
    Silent,
}

/// A sound and where it starts, in the bar's parts ([`Bar::parts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Struck {
    pub at: u32,
    pub sound: Sound,
    pub fermata: bool,
}

impl Struck {
    pub(crate) fn new(at: u32, sound: Sound) -> Struck {
        Struck { at, sound, fermata: false }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Bar {
    pub meter: (u8, u8),
    /// A section starts here.
    pub opens: Option<Head>,
    /// The key from here on, as a chart's header writes it, where it changes.
    pub key: Option<String>,
    /// The tempo from here on, where it changes.
    pub tempo: Option<u32>,
    /// Words over the bar; a road sign's (`D.C. al Fine`) are its sign.
    pub cues: Vec<String>,
    /// `|:` before it, `:|` after it (how many times it's played), and the
    /// ending that starts on it: its numbers, and its bars.
    pub forward: bool,
    pub backward: Option<u32>,
    pub ending: Option<(Vec<u8>, usize)>,
    /// How many parts a beat has: 1, unless chords change inside one.
    pub parts: u32,
    pub struck: Vec<Struck>,
    /// The file says "the bar before again".
    pub again: bool,
    /// A melody lane, `m{ … }`.
    pub melody: Option<String>,
}

impl Bar {
    pub(crate) fn new(meter: (u8, u8)) -> Bar {
        Bar {
            meter,
            opens: None,
            key: None,
            tempo: None,
            cues: Vec::new(),
            forward: false,
            backward: None,
            ending: None,
            parts: 1,
            struck: Vec::new(),
            again: false,
            melody: None,
        }
    }

    /// The bar as text, and whether it takes a line to itself.
    fn text(&self, before: Option<&Bar>) -> (String, bool) {
        let mut open = String::new();
        if self.forward {
            open.push_str("|: ");
        }
        if let Some((numbers, length)) = &self.ending {
            let numbers: Vec<String> = numbers.iter().map(u8::to_string).collect();
            let length = if *length > 1 { format!(":{length}") } else { String::new() };
            open.push_str(&format!("[{}{length}] ", numbers.join(",")));
        }
        for cue in &self.cues {
            open.push_str(&cue_token(cue));
        }
        let close = match self.backward {
            None => String::new(),
            Some(0..=2) => " :|".to_owned(),
            Some(times) => format!(" :|x{times}"),
        };
        let marked = !open.is_empty() || !close.is_empty();
        let same = |bar: &Bar| (bar.meter, bar.parts, &bar.struck) == (self.meter, self.parts, &self.struck);
        let chords = if self.again && self.melody.is_none() && before.is_some_and(same) {
            "%".to_owned()
        } else {
            self.chords(marked)
        };
        let alone = marked || self.melody.is_some() || chords.contains('"');
        match &self.melody {
            None => (format!("{open}{chords}{close}"), alone),
            Some(melody) => (format!("<< {open}{chords}{close} ; {melody} >>"), true),
        }
    }

    /// The bar's chords, each for its length.
    pub(crate) fn chords(&self, marked: bool) -> String {
        let whole = u32::from(self.meter.0) * self.parts;
        if self.struck.is_empty() {
            let rest = bar_rest(self.meter);
            return if self.melody.is_some() { rest.replace('r', "s") } else { rest };
        }
        if let [
            Struck {
                at: 0,
                sound: Sound::Chord(name),
                fermata: false,
            },
        ] = self.struck.as_slice()
            && !marked
        {
            return name.clone();
        }
        let mut out: Vec<String> = Vec::new();
        for (nth, struck) in self.struck.iter().enumerate() {
            let end = self.struck.get(nth + 1).map_or(whole, |next| next.at);
            let length = end.saturating_sub(struck.at);
            let values = || {
                let part = u32::from(self.meter.1) * self.parts;
                bar_rest((u8::try_from(length).unwrap_or(u8::MAX), u8::try_from(part).unwrap_or(u8::MAX)))
            };
            let mut text = match &struck.sound {
                Sound::Chord(name) if struck.at.is_multiple_of(self.parts) && length.is_multiple_of(self.parts) => {
                    format!("{name} {}", "/".repeat((length / self.parts) as usize))
                }
                Sound::Chord(name) => {
                    let values = values().replace("r1.", "r1 r2");
                    let tied: Vec<String> = values.split(' ').map(|value| value.replacen('r', &format!("{name}_"), 1)).collect();
                    tied.join(" ~ ")
                }
                Sound::NoChord => format!("^\"N.C.\" {}", values()),
                Sound::Silent => values().replace('r', "s"),
            };
            if struck.fermata {
                text.push_str(" \\fermata");
            }
            out.push(text);
        }
        out.join(" ")
    }
}

/// `cue` before the chord it's over: a road sign above the staff, other words under it.
fn cue_token(cue: &str) -> String {
    let plain: String = cue
        .chars()
        .map(|c| match c {
            '"' => '\'',
            ';' => ',',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match RoadSign::read(&plain) {
        _ if plain.is_empty() => String::new(),
        Some(_) => format!("^\"{plain}\" "),
        None => format!("\"{plain}\" "),
    }
}

/// Where chords fall when a bar is drawn as `cells` cells of one width, each chord
/// at its cell in `onsets` (rising): how many parts a beat is cut in, and each chord's
/// place in those parts. A bar of as many cells as beats has a chord on its cell's
/// beat; any other is stretched to its beats, a chord between two going to the later.
/// Chords past the most a bar holds are left out: as many places as chords kept.
pub(crate) fn placed(onsets: &[usize], cells: usize, (over, under): (u8, u8)) -> (u32, Vec<u32>) {
    let mut parts = 1u32;
    while u32::from(over) * parts < onsets.len() as u32 && u32::from(under) * parts < 32 {
        parts *= 2;
    }
    let units = u32::from(over) * parts;
    let kept = onsets.len().min(units as usize);
    let cells = cells.max(onsets.last().map_or(1, |last| last + 1)) as u32;
    let mut places: Vec<u32> = Vec::with_capacity(kept);
    for (nth, onset) in onsets.iter().take(kept).enumerate() {
        let wanted = (*onset as u32 * units).div_ceil(cells);
        // Room for the ones after it, and after the one before.
        let latest = units - (kept - nth) as u32;
        let earliest = places.last().map_or(0, |last| last + 1);
        places.push(wanted.min(latest).max(earliest));
    }
    (parts, places)
}

/// A song read out of a file, its bars in the order they're written.
pub(crate) struct Song {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub key: Option<String>,
    pub tempo: Option<u32>,
    pub bars: Vec<Bar>,
}

impl Song {
    /// The song as a chart brought in.
    pub(crate) fn finish(self, format: Format, stem: &str, mut losses: Vec<String>, notes: Vec<String>) -> Result<Imported, Refused> {
        let unreadable = |why: String| Refused::DoesNotRead { format, why };
        if self.bars.len() > MOST_BARS {
            return Err(unreadable(format!(
                "it has {} bars, over the {MOST_BARS} a chart may have here",
                self.bars.len()
            )));
        }
        let title = song_name(self.title.as_deref(), stem);
        let read = |apart: bool| {
            let text = self.text(&title, apart);
            let chart = parse_chart(&text).map_err(|why| unreadable(format!("its bars don't make a chart: {}", first_words(&why))));
            chart.map(|chart| (text, chart))
        };
        // A title with a dash or a bracket in it is written on a line of its own as well.
        let (mut text, mut chart) = read(title.contains(['-', '–', '(', ')', '[', ']']))?;
        if chart.metadata.title.as_deref() != Some(title.as_str()) {
            (text, chart) = read(true)?;
        }
        let count: usize = chart.sections.iter().map(|section| section.measures().len()).sum();
        if count != self.bars.len() {
            losses.push(format!("{} bars of the file became {count} in the chart", self.bars.len()));
        }
        Ok(Imported {
            format,
            title,
            text,
            losses,
            notes,
        })
    }

    /// The chart's text; `apart`: the title said again on a line of its own.
    fn text(&self, title: &str, apart: bool) -> String {
        let mut out = if apart {
            let bare: String = title.chars().map(|c| if "-–()[]".contains(c) { ' ' } else { c }).collect();
            let bare = bare.split_whitespace().collect::<Vec<_>>().join(" ");
            if bare.is_empty() { "Imported chart".to_owned() } else { bare }
        } else {
            title.to_owned()
        };
        if let Some(artist) = self.artist.as_deref().and_then(clean_label) {
            out.push_str(&format!(" - {artist}"));
        }
        out.push('\n');
        let mut meter = self.bars.first().map_or((4, 4), |bar| bar.meter);
        let mut line: Vec<String> = Vec::new();
        line.extend(self.key.clone());
        line.extend(self.tempo.map(|tempo| format!("{tempo}bpm")));
        line.push(format!("{}/{}", meter.0, meter.1));
        out.push_str(&line.join(" "));
        out.push('\n');
        if apart {
            out.push_str(&format!("\\title \"{}\"\n", title.replace('"', "'").replace(';', ",")));
        }
        let mut at = 0;
        while at < self.bars.len() {
            let end = (at + 1..self.bars.len())
                .find(|next| self.bars[*next].opens.is_some())
                .unwrap_or(self.bars.len());
            let unnamed = Head::known("VS");
            let head = self.bars[at].opens.as_ref().unwrap_or(&unnamed);
            out.push_str(&format!("\n{}\n", heading(head, end - at)));
            let mut line: Vec<String> = Vec::new();
            for place in at..end {
                let bar = &self.bars[place];
                let mut before: Vec<String> = Vec::new();
                if bar.meter != meter {
                    meter = bar.meter;
                    before.push(format!("T{}/{}", meter.0, meter.1));
                }
                before.extend(bar.key.clone());
                before.extend(bar.tempo.map(|tempo| format!("->{tempo}bpm")));
                let (text, alone) = bar.text(place.checked_sub(1).filter(|_| place > at).map(|before| &self.bars[before]));
                if !line.is_empty() && (!before.is_empty() || alone || line.len() == BARS_A_LINE) {
                    out.push_str(&format!("{}\n", std::mem::take(&mut line).join("  ")));
                }
                for own in before {
                    out.push_str(&format!("{own}\n"));
                }
                if alone {
                    out.push_str(&format!("{text}\n"));
                } else {
                    line.push(text);
                }
            }
            if !line.is_empty() {
                out.push_str(&format!("{}\n", line.join("  ")));
            }
            at = end;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_a_beat_and_other_widths_are_stretched_to_the_bar() {
        for (onsets, cells, meter, parts, places) in [
            (vec![0, 2], 4, (4, 4), 1, vec![0, 2]),
            (vec![0, 3], 4, (4, 4), 1, vec![0, 3]),
            // Two cells to a whole bar, four to three beats, four to six eighths.
            (vec![0, 1], 2, (4, 4), 1, vec![0, 2]),
            (vec![0, 2], 4, (3, 4), 1, vec![0, 2]),
            (vec![0, 2], 4, (6, 8), 1, vec![0, 3]),
            (vec![0, 1, 2, 3], 4, (3, 4), 2, vec![0, 2, 3, 5]),
            (vec![0, 1, 2, 3], 4, (2, 2), 2, vec![0, 1, 2, 3]),
        ] {
            assert_eq!(placed(&onsets, cells, meter), (parts, places), "{onsets:?} of {cells} in {meter:?}");
        }
        // More than a bar can hold: the first ones, each at a place of its own.
        let (parts, places) = placed(&(0..200).collect::<Vec<_>>(), 200, (4, 4));
        assert_eq!((parts, places.len()), (8, 32));
        assert!(places.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn a_bar_is_written_in_beats_or_in_note_values() {
        let mut bar = Bar::new((4, 4));
        assert_eq!(bar.chords(false), "r1");
        bar.struck = vec![Struck::new(0, Sound::Chord("C".into()))];
        assert_eq!(bar.chords(false), "C");
        assert_eq!(bar.chords(true), "C ////");
        bar.struck.push(Struck::new(3, Sound::NoChord));
        assert_eq!(bar.chords(false), "C /// ^\"N.C.\" r4");
        bar.parts = 2;
        assert_eq!(bar.chords(false), "C_4. ^\"N.C.\" r2 r8");
        bar.struck[1].sound = Sound::Chord("G".into());
        assert_eq!(bar.chords(false), "C_4. G_2 ~ G_8");
    }
}
