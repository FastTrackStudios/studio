//! A chart in a file, brought in as Keyflow text: what Keyflow's Import takes
//! (docs/apps.md, "Keyflow"). Pure code over the bytes of one file; nothing
//! is read from a disk and nothing is kept, so the same function runs in a
//! browser, on a phone and on a desktop.
//!
//! | File | Read by | Brought over |
//! |---|---|---|
//! | `.kf` | the chart parser (`keyflow_lang::text::chart`) | the text, unchanged |
//! | ChordPro (`.cho .crd .chopro .chordpro .pro`) | `keyflow_lang::chordpro` | sections, chords (a bar each), words on the lyric lane |
//! | iReal Pro (`.html .irealb`, an `irealb://` link) | `ireal` here | sections, chords at their beats, repeats, endings and jumps, meter changes, staff text, key, tempo |
//! | a chord sheet (`.txt`) | `chordsheet` here | sections, chords (a bar each, or the sheet's own bars), words on the lyric lane |
//! | MIDI (`.mid .midi`) | `midi` here, over `midly` | chords recognised from the notes, markers as sections, a melody, key, meter and tempo changes |
//! | MusicXML (`.musicxml .xml .mxl`) | `musicxml` here, over `roxmltree` | the part with the chord symbols: sections, chords with their rhythm and pushes, melodies, words, repeats and jumps, dynamics, marks, text, key, meter and tempo changes |
//!
//! [`import_text`] takes pasted text, and tells which of these it is.
//!
//! Nothing is dropped silently: [`Imported::losses`] lists, in plain words, what
//! the file had that the chart has no place for. A file that doesn't read is
//! [`Refused`], with why. Files from the outside are untrusted: each format has
//! a size limit ([`Format::limit`]), and no input is allowed to panic (the
//! tests run broken files through every reader).

mod bars;
mod chordpro;
mod chordsheet;
mod ireal;
mod keyflow;
mod midi;
mod musicxml;
mod symbols;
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
    /// An iReal Pro link, alone or in the page iReal Pro exports.
    IReal,
    /// Chords on a line over the words, as chord sites print them.
    ChordSheet,
    /// A standard MIDI file.
    Midi,
}

/// The extensions Import takes, for a file picker's `accept`.
pub const ACCEPT: &str = ".kf,.cho,.crd,.chopro,.chordpro,.pro,.musicxml,.xml,.mxl,.html,.htm,.irealb,.irealbook,.txt,.mid,.midi";

impl Format {
    /// The format of a file called `name`; none when it isn't one Keyflow reads.
    #[must_use]
    pub fn of(name: &str) -> Option<Format> {
        let (_, extension) = name.rsplit_once('.')?;
        match extension.to_ascii_lowercase().as_str() {
            "kf" => Some(Format::Keyflow),
            "cho" | "crd" | "chopro" | "chordpro" | "pro" => Some(Format::ChordPro),
            "musicxml" | "xml" | "mxl" => Some(Format::MusicXml),
            "html" | "htm" | "irealb" | "irealbook" => Some(Format::IReal),
            "txt" => Some(Format::ChordSheet),
            "mid" | "midi" => Some(Format::Midi),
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
            Format::IReal => "iReal Pro",
            Format::ChordSheet => "a chord sheet",
            Format::Midi => "MIDI",
        }
    }

    /// It with its article, in a sentence about one file.
    fn of_it(self) -> &'static str {
        match self {
            Format::Keyflow => "a Keyflow file",
            Format::ChordPro => "a ChordPro file",
            Format::MusicXml => "a MusicXML file",
            Format::IReal => "an iReal Pro file",
            Format::ChordSheet => "a chord sheet",
            Format::Midi => "a MIDI file",
        }
    }

    /// The most bytes a file of this format may be: a chart is a few kilobytes,
    /// a score some hundreds; the limit keeps one wrong file from filling a
    /// browser tab's memory.
    #[must_use]
    pub fn limit(self) -> usize {
        match self {
            Format::Keyflow | Format::ChordPro | Format::ChordSheet | Format::Midi => 1024 * 1024,
            // An iReal Pro playlist may be of a thousand songs.
            Format::MusicXml | Format::IReal => 4 * 1024 * 1024,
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
    #[error("it isn't a file Keyflow reads (.kf, ChordPro, MusicXML, iReal Pro, a chord sheet or MIDI)")]
    NotAChart,
    #[error("it is {size} bytes, over the {limit} {} may be here", .format.of_it())]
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
    fits(format, bytes.len())?;
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(Refused::Empty);
    }
    let stem = stem_of(name);
    match format {
        Format::Keyflow => keyflow::import(&stem, &text_of(bytes)?),
        Format::ChordPro => chordpro::import(&stem, &words_of(bytes)?),
        Format::MusicXml => musicxml::import(&stem, bytes),
        Format::IReal => ireal::import(&stem, &words_of(bytes)?),
        // Any of the formats may have been saved as plain text.
        Format::ChordSheet => told(&stem, &words_of(bytes)?),
        Format::Midi => midi::import(&stem, bytes),
    }
}

/// Text pasted, read as whichever format it is: an iReal Pro link, ChordPro,
/// MusicXML, Keyflow's own, else a chord sheet.
///
/// # Errors
///
/// [`Refused`]: too long, empty, or none of these.
pub fn import_text(text: &str) -> Result<Imported, Refused> {
    fits(Format::IReal, text.len())?;
    if text.trim().is_empty() {
        return Err(Refused::Empty);
    }
    told("", &text_of(text.as_bytes())?)
}

/// `text`, read as what it looks like.
fn told(stem: &str, text: &str) -> Result<Imported, Refused> {
    let format = format_of(text);
    fits(format, text.len())?;
    match format {
        Format::IReal => ireal::import(stem, text),
        Format::MusicXml => musicxml::import(stem, text.as_bytes()),
        Format::ChordPro => chordpro::import(stem, text),
        // A tempo and a meter may head a chord sheet too.
        Format::Keyflow => keyflow::import(stem, text).or_else(|why| chordsheet::import(stem, text).map_err(|_| why)),
        Format::ChordSheet | Format::Midi => chordsheet::import(stem, text),
    }
}

/// What `text` looks like.
fn format_of(text: &str) -> Format {
    if ireal::is_link(text) {
        return Format::IReal;
    }
    if text.trim_start().starts_with('<') && text.contains("<score-") {
        return Format::MusicXml;
    }
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    // `{title: …}`, or `[G]words`: a chord in brackets with words against it. A
    // heading in brackets stands alone.
    let directive = |line: &str| line.starts_with('{') && line.ends_with('}') && line.len() > 2;
    let inside = |line: &str| {
        line.match_indices('[').any(|(at, _)| {
            line[at + 1..].split_once(']').is_some_and(|(chord, after)| {
                symbols::is_chord(chord) && (after.starts_with(char::is_alphabetic) || line[..at].ends_with(char::is_alphabetic))
            })
        })
    };
    // `[Am] Hello [G] world`: one alone may be a letter to rehearse from (`[A] G D`).
    let several = |line: &str| {
        let named = line.split('[').skip(1).filter_map(|after| after.split_once(']'));
        named.filter(|(chord, _)| symbols::is_chord(chord)).count() > 1
    };
    if lines.clone().any(|line| directive(line) || inside(line)) || (lines.clone().any(several) && !chordsheet::is_sung(text)) {
        return Format::ChordPro;
    }
    // Keyflow's header is its second line, or its first: a key, a tempo, a meter. A
    // chord sheet may have one too, but only a sheet has words straight under chords.
    let header = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.len() <= 4
            && words.iter().any(|word| {
                let tempo = word.strip_suffix("bpm").is_some_and(|bpm| bpm.parse::<f32>().is_ok());
                tempo || (words.len() > 1 && chordpro::meter_of(word).is_some() && word.contains('/'))
            })
            && words.iter().all(|word| {
                word.ends_with("bpm")
                    || chordpro::meter_of(word).is_some()
                    || word.starts_with(['#', 'b'])
                    || matches!(*word, "treble" | "bass")
            })
    };
    if lines.by_ref().take(3).any(header) && !chordsheet::is_sung(text) {
        return Format::Keyflow;
    }
    Format::ChordSheet
}

fn fits(format: Format, size: usize) -> Result<(), Refused> {
    let limit = format.limit();
    if size > limit {
        Err(Refused::TooBig { format, size, limit })
    } else {
        Ok(())
    }
}

/// [`text_of`], or, for files that other programs wrote long ago, the characters of
/// Windows' western code page.
fn words_of(bytes: &[u8]) -> Result<String, Refused> {
    if let Ok(text) = text_of(bytes) {
        return Ok(text);
    }
    let odd = |byte: &u8| *byte < 0x20 && !matches!(byte, b'\n' | b'\r' | b'\t' | 0x0C);
    if std::str::from_utf8(bytes).is_ok() || bytes.iter().any(odd) {
        return Err(Refused::NotText);
    }
    let text: String = bytes
        .iter()
        .map(|byte| match byte {
            0x91 | 0x92 => '\'',
            0x93 | 0x94 => '"',
            0x85 => '…',
            0x96 | 0x97 => '–',
            0x80..=0x9F => ' ',
            byte => char::from(*byte),
        })
        .collect();
    text_of(text.as_bytes())
}

/// `bytes` as text: UTF-8 without a byte-order mark, lines ended by `\n`.
fn text_of(bytes: &[u8]) -> Result<String, Refused> {
    // A byte-order mark says the text is UTF-16, as some editors on Windows save it.
    let wide = match bytes {
        [0xFF, 0xFE, rest @ ..] if rest.len().is_multiple_of(2) => Some((rest, u16::from_le_bytes as fn([u8; 2]) -> u16)),
        [0xFE, 0xFF, rest @ ..] if rest.len().is_multiple_of(2) => Some((rest, u16::from_be_bytes as fn([u8; 2]) -> u16)),
        _ => None,
    };
    let wide = wide.map(|(rest, unit)| {
        let units = rest.chunks_exact(2).map(|pair| unit([pair[0], pair[1]]));
        char::decode_utf16(units).collect::<Result<String, _>>()
    });
    let decoded = wide.transpose().map_err(|_| Refused::NotText)?;
    let text = match &decoded {
        Some(text) => text,
        None => std::str::from_utf8(bytes).map_err(|_| Refused::NotText)?,
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\0') {
        return Err(Refused::NotText);
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests;
