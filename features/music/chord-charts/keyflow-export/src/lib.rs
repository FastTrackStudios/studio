//! A chart written out for other programs: a MusicXML 4.0 score, which
//! notation programs open, and a standard MIDI file, which anything that
//! plays music opens. Pure code: a chart in, the file's bytes out.
//!
//! The chart is first laid on an exact clock ([`score`]): every bar with its
//! meter and key, every chord from when it's heard to when the next one is,
//! each melody and each sung syllable. Both files are written from that:
//!
//! | File | What it holds |
//! |---|---|
//! | MusicXML ([`musicxml`]) | the page: one staff, chord bars as rhythm slashes, melody bars as notes, chord symbols, words, repeats and jumps as signs |
//! | MIDI ([`midi_file`]) | the performance: repeats and jumps played out, chords voiced for the piano, melodies on a track of their own |
//!
//! Nothing is dropped silently: [`Exported::losses`] lists, in plain words,
//! what the chart has that the file can't hold, and [`Exported::notes`] what
//! is written another way than the chart writes it.

mod beams;
mod harmony;
pub mod midi_file;
pub mod musicxml;
mod rhythm;
pub mod score;
mod xml;

use chord_chart::Chart;

/// A kind of file a chart is written out as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// MusicXML 4.0, uncompressed.
    MusicXml,
    /// A standard MIDI file of several tracks (format 1).
    Midi,
}

impl Format {
    /// Its file name's extension, without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Format::MusicXml => "musicxml",
            Format::Midi => "mid",
        }
    }

    /// Its media type, for a browser's download.
    #[must_use]
    pub const fn media_type(self) -> &'static str {
        match self {
            Format::MusicXml => "application/vnd.recordare.musicxml+xml",
            Format::Midi => "audio/midi",
        }
    }
}

/// A chart written out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub format: Format,
    /// The file.
    pub bytes: Vec<u8>,
    /// What the chart has that isn't in the file, each a sentence for the
    /// person. Empty: all of it is there.
    pub losses: Vec<String>,
    /// What is in the file another way than the chart writes it.
    pub notes: Vec<String>,
}

/// How a kind of thing the file has otherwise, or not at all, is told.
fn said(what: &str, count: usize, how: &str) -> String {
    format!("{what} ({count} in the chart): {how}")
}

/// `chart` as a file of `format`.
#[must_use]
pub fn export(chart: &Chart, format: Format) -> Exported {
    match format {
        Format::MusicXml => musicxml::export(chart, None),
        Format::Midi => midi_file::export(chart),
    }
}

/// How a transposing instrument's part is written: above what it sounds, in
/// letters and semitones (negative: under it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transposed {
    pub steps: i32,
    pub semitones: i32,
}

/// The part `text` of a transposing instrument as MusicXML: as it's read,
/// and sounding as `written` says.
///
/// # Errors
///
/// The text doesn't read as a chart: the parser's own words.
pub fn part_as_musicxml(text: &str, written: Transposed) -> Result<Exported, String> {
    let (chart, _) = keyflow_lang::text::chart::parse_document(text).map_err(|why| why.to_string())?;
    Ok(musicxml::export(&chart, Some(written)))
}

/// The chart `text` (Keyflow's own) as a file of `format`.
///
/// # Errors
///
/// The text doesn't read as a chart: the parser's own words.
pub fn export_text(text: &str, format: Format) -> Result<Exported, String> {
    let (chart, _) = keyflow_lang::text::chart::parse_document(text).map_err(|why| why.to_string())?;
    Ok(export(&chart, format))
}

#[cfg(test)]
mod tests;
