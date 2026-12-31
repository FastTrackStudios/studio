//! The note maps the apps come with, each a file in `library/`, and the
//! same files read and written for a person's own ([`read`], [`write`]).
//! Which maps there are and what is in them is data: a new one is a file
//! and its line in `FILES`.

use std::collections::BTreeMap;

use facet::Facet;
use note_map::{NoteMap, NoteMapError, ProgramName, Row, Shape, While, convert::Parts};

/// The parts percussion maps are written in.
const PARTS: &str = include_str!("../library/_parts.styx");

const FILES: &[&str] = &[
    include_str!("../library/percussion.styx"),
    include_str!("../library/general-midi-percussion.styx"),
    include_str!("../library/pedal-openness-percussion.styx"),
    include_str!("../library/key-switches.styx"),
    include_str!("../library/click.styx"),
    include_str!("../library/guide.styx"),
];

/// Why a file isn't a note map.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BadFile {
    #[error("this isn't a note map: {why}")]
    Unreadable { why: String },
    #[error("{colour:?} isn't a colour: six hex digits, as 4FB3BF")]
    BadColour { colour: String },
    #[error(transparent)]
    BadMap(#[from] NoteMapError),
}

#[derive(Facet)]
struct PartsFile {
    parts: Vec<PartLine>,
}

#[derive(Facet)]
struct PartLine {
    name: String,
    #[facet(default)]
    nearest: Option<String>,
}

#[derive(Facet)]
struct MapFile {
    name: String,
    rows: Vec<RowLine>,
    #[facet(default)]
    programs: Vec<ProgramLine>,
}

/// A program's name. All its numbers are as [`ProgramName`] has them, but
/// for the channel, counted from 1 as a row's is.
#[derive(Facet)]
struct ProgramLine {
    program: u8,
    name: String,
    #[facet(default)]
    bank: Option<u16>,
    #[facet(default)]
    channel: Option<u8>,
    #[facet(default)]
    colour: Option<String>,
}

#[derive(Facet)]
struct RowLine {
    pitch: u8,
    #[facet(default)]
    channel: Option<u8>,
    #[facet(default, rename = "while")]
    held: Option<WhileLine>,
    name: String,
    #[facet(default)]
    short: Option<String>,
    #[facet(default)]
    group: Option<String>,
    #[facet(default)]
    colour: Option<String>,
    #[facet(default)]
    shape: Option<String>,
    #[facet(default)]
    length: Option<i64>,
    #[facet(default)]
    velocity: Option<u8>,
    #[facet(default)]
    plays: Option<u8>,
    #[facet(default)]
    part: Option<String>,
}

#[derive(Facet)]
struct WhileLine {
    controller: u8,
    low: u8,
    high: u8,
    #[facet(default)]
    unsent: bool,
}

fn parsed<T: Facet<'static>>(text: &str) -> Result<T, BadFile> {
    facet_styx::from_str(text).map_err(|why| BadFile::Unreadable { why: why.to_string() })
}

/// The map in a file's `text`.
pub fn read(text: &str) -> Result<NoteMap, BadFile> {
    let file: MapFile = parsed(text)?;
    let map = NoteMap {
        name: file.name,
        rows: file.rows.into_iter().map(row).collect::<Result<_, _>>()?,
        programs: file.programs.into_iter().map(program).collect::<Result<_, _>>()?,
    };
    map.checked()?;
    Ok(map)
}

fn program(line: ProgramLine) -> Result<ProgramName, BadFile> {
    Ok(ProgramName {
        name: line.name,
        program: line.program,
        bank: line.bank,
        channel: line.channel.map(|channel| channel.wrapping_sub(1)),
        colour: line.colour.map(colour).transpose()?,
    })
}

fn row(line: RowLine) -> Result<Row, BadFile> {
    let shape = match line.shape.as_deref() {
        None | Some("bar") => Shape::Bar,
        Some("hit") => Shape::Hit,
        Some(other) => {
            return Err(BadFile::Unreadable {
                why: format!("a shape is bar or hit, not {other:?}"),
            });
        }
    };
    Ok(Row {
        pitch: line.pitch,
        // Counted from 1 where people read it.
        channel: line.channel.map(|channel| channel.wrapping_sub(1)),
        held: line.held.map(|held| While {
            controller: held.controller,
            low: held.low,
            high: held.high,
            unsent: held.unsent,
        }),
        name: line.name,
        short: line.short.unwrap_or_default(),
        colour: line.colour.map(colour).transpose()?,
        group: line.group.unwrap_or_default(),
        shape,
        length: line.length,
        velocity: line.velocity,
        plays: line.plays,
        part: line.part.unwrap_or_default(),
    })
}

fn colour(hex: String) -> Result<[u8; 3], BadFile> {
    let number = (hex.len() == 6).then(|| u32::from_str_radix(&hex, 16).ok()).flatten();
    let [_, r, g, b] = number.ok_or(BadFile::BadColour { colour: hex })?.to_be_bytes();
    Ok([r, g, b])
}

/// `map` as such a file.
#[must_use]
pub fn write(map: &NoteMap) -> String {
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut out = format!("name {}\nrows (\n", quoted(&map.name));
    for row in &map.rows {
        let mut fields = vec![format!("pitch {}", row.pitch)];
        fields.extend(row.channel.map(|channel| format!("channel {}", channel + 1)));
        fields.push(format!("name {}", quoted(&row.name)));
        let texts = [("short", &row.short), ("group", &row.group), ("part", &row.part)];
        fields.extend(
            texts
                .iter()
                .filter(|(_, text)| !text.is_empty())
                .map(|(name, text)| format!("{name} {}", quoted(text))),
        );
        fields.extend(row.colour.map(|[r, g, b]| format!("colour \"{r:02X}{g:02X}{b:02X}\"")));
        fields.extend((row.shape == Shape::Hit).then(|| "shape hit".to_owned()));
        fields.extend(row.length.map(|length| format!("length {length}")));
        fields.extend(row.velocity.map(|velocity| format!("velocity {velocity}")));
        fields.extend(row.plays.map(|pitch| format!("plays {pitch}")));
        fields.extend(row.held.map(|held| {
            let unsent = if held.unsent { ", unsent true" } else { "" };
            format!(
                "while {{controller {}, low {}, high {}{unsent}}}",
                held.controller, held.low, held.high
            )
        }));
        out.push_str(&format!("    {{{}}}\n", fields.join(", ")));
    }
    out.push_str(")\n");
    if map.programs.is_empty() {
        return out;
    }
    out.push_str("programs (\n");
    for each in &map.programs {
        let mut fields = vec![format!("program {}", each.program), format!("name {}", quoted(&each.name))];
        fields.extend(each.bank.map(|bank| format!("bank {bank}")));
        fields.extend(each.channel.map(|channel| format!("channel {}", channel + 1)));
        fields.extend(each.colour.map(|[r, g, b]| format!("colour \"{r:02X}{g:02X}{b:02X}\"")));
        out.push_str(&format!("    {{{}}}\n", fields.join(", ")));
    }
    out.push_str(")\n");
    out
}

/// The maps that come with the apps, in the order they're offered.
#[must_use]
pub fn all() -> Vec<NoteMap> {
    FILES
        .iter()
        .map(|text| read(text).expect("a map we ship reads: `tests::every_map_we_ship_reads`"))
        .collect()
}

/// The parts percussion maps are written in, and the nearest to each.
#[must_use]
pub fn parts() -> Parts {
    let file: PartsFile = parsed(PARTS).expect("our own parts read: `tests::the_parts_are_forty_five`");
    let nearest: BTreeMap<String, Option<String>> = file.parts.into_iter().map(|part| (part.name, part.nearest)).collect();
    Parts { nearest }
}

#[cfg(test)]
mod tests;
