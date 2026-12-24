//! A chart in a file, brought in as Keyflow text: what Keyflow's Import takes
//! (docs/apps.md, "Keyflow"). Pure code over the bytes of one file; nothing
//! is read from a disk and nothing is kept, so the same function runs in a
//! browser, on a phone and on a desktop.
//!
//! | File | Read by | Brought over |
//! |---|---|---|
//! | `.kf` | the chart parser (`keyflow_lang::text::chart`) | the text, unchanged |
//! | ChordPro (`.cho .crd .chopro .chordpro .pro`) | `keyflow_lang::chordpro` | sections, chords (a bar each), words on the lyric lane |
//! | MusicXML (`.musicxml .xml .mxl`) | `musicxml` here, over `roxmltree` | the part with the chord symbols: sections, chords with their rhythm and pushes, melodies, words, repeats and jumps, dynamics, marks, text, key, meter and tempo changes |
//!
//! Nothing is dropped silently: [`Imported::losses`] lists, in plain words, what
//! the file had that the chart has no place for. A file that doesn't read is
//! [`Refused`], with why. Files from the outside are untrusted: each format has
//! a size limit ([`Format::limit`]), and no input is allowed to panic (the
//! tests run broken files through every reader).

mod chordpro;
mod keyflow;
mod musicxml;
mod title;

pub use title::stem_of;

/// What a file's format is, by its name's extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `.kf`: Keyflow's own text.
    Keyflow,
    /// ChordPro.
    ChordPro,
    /// MusicXML, plain or zipped.
    MusicXml,
}

/// The extensions Import takes, for a file picker's `accept`.
pub const ACCEPT: &str = ".kf,.cho,.crd,.chopro,.chordpro,.pro,.musicxml,.xml,.mxl";

impl Format {
    /// The format of a file called `name`; none when it isn't one Keyflow reads.
    #[must_use]
    pub fn of(name: &str) -> Option<Format> {
        let (_, extension) = name.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "kf" => Some(Format::Keyflow),
            "cho" | "crd" | "chopro" | "chordpro" | "pro" => Some(Format::ChordPro),
            "musicxml" | "xml" | "mxl" => Some(Format::MusicXml),
            _ => None,
        }
    }

    /// What it's called.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Format::Keyflow => "Keyflow",
            Format::ChordPro => "ChordPro",
            Format::MusicXml => "MusicXML",
        }
    }

    /// The most bytes a file of this format may be: a chart is a few kilobytes,
    /// a score some hundreds; the limit keeps one wrong file from filling a
    /// browser tab's memory.
    #[must_use]
    pub fn limit(self) -> usize {
        match self {
            Format::Keyflow | Format::ChordPro => 1024 * 1024,
            Format::MusicXml => 4 * 1024 * 1024,
        }
    }
}

/// A file read as a chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub format: Format,
    /// What the song is called: the chart's own title, else the file's name.
    pub title: String,
    /// The chart as Keyflow text.
    pub text: String,
    /// What the file had that isn't in `text`, each a sentence for the person.
    /// Empty: all of it came over.
    pub losses: Vec<String>,
    /// How the file was read where it isn't how it was written (a ChordPro
    /// chord is a bar of its own, as the format has no rhythm).
    pub notes: Vec<String>,
}

/// Why a file was not brought in. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("it isn't a file Keyflow reads (.kf, ChordPro or MusicXML)")]
    NotAChart,
    #[error("it is {size} bytes, over the {limit} a {} file may be here", .format.label())]
    TooBig { format: Format, size: usize, limit: usize },
    #[error("it is empty")]
    Empty,
    #[error("it isn't text")]
    NotText,
    #[error("it doesn't read as {}: {why}", .format.label())]
    DoesNotRead { format: Format, why: String },
}

/// The file called `name` with `bytes`, read as a chart.
///
/// # Errors
///
/// [`Refused`]: not a chart file, over its size limit, empty, or damaged.
pub fn import(name: &str, bytes: &[u8]) -> Result<Imported, Refused> {
    let format = Format::of(name).ok_or(Refused::NotAChart)?;
    if bytes.len() > format.limit() {
        return Err(Refused::TooBig {
            format,
            size: bytes.len(),
            limit: format.limit(),
        });
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(Refused::Empty);
    }
    let stem = stem_of(name);
    match format {
        Format::Keyflow => keyflow::import(&stem, &text_of(bytes)?),
        Format::ChordPro => chordpro::import(&stem, &text_of(bytes)?),
        Format::MusicXml => musicxml::import(&stem, bytes),
    }
}

/// `bytes` as text: UTF-8 without a byte-order mark, lines ended by `\n`.
fn text_of(bytes: &[u8]) -> Result<String, Refused> {
    let text = std::str::from_utf8(bytes).map_err(|_| Refused::NotText)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\0') {
        return Err(Refused::NotText);
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests;
