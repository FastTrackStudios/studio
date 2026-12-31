//! Note names as plain text: a line a note, its number and its name
//! (`36 Low drum`), `#` or `//` before a remark. A line with two numbers
//! says the channel first, counted from 1 (`10 36 Low drum`).

use alloc::{format, string::String, vec::Vec};

use crate::{NoteMap, Row};

/// The map in `text`, called `name`, highest note first as such files are
/// shown; lines that name no note are left out.
#[must_use]
pub fn read(name: &str, text: &str) -> NoteMap {
    let lines = text.lines().map(str::trim);
    listed(
        name,
        lines
            .filter(|line| !line.starts_with('#') && !line.starts_with("//"))
            .filter_map(row_of),
    )
}

/// The map `name` of `rows` as another editor lists them: the highest note
/// first, one name a note (the last said), those that can't be a row out.
#[must_use]
pub fn listed(name: &str, rows: impl IntoIterator<Item = Row>) -> NoteMap {
    let mut kept: Vec<Row> = Vec::new();
    for row in rows.into_iter().filter(|row| row.checked().is_ok()) {
        kept.retain(|had| had.key() != row.key());
        kept.push(row);
    }
    kept.sort_by_key(|row| core::cmp::Reverse(row.pitch));
    NoteMap {
        name: name.into(),
        rows: kept,
        programs: Vec::new(),
    }
}

fn row_of(line: &str) -> Option<Row> {
    let (first, rest) = line.split_once(char::is_whitespace)?;
    let (first, rest) = (first.parse::<u8>().ok()?, rest.trim());
    let channel = rest
        .split_once(char::is_whitespace)
        .and_then(|(pitch, name)| Some((pitch.parse::<u8>().ok()?, name.trim())))
        .filter(|(pitch, _)| (1..=16).contains(&first) && *pitch < 128);
    Some(match channel {
        Some((pitch, name)) => Row {
            channel: Some(first - 1),
            ..Row::named(pitch, unquoted(name))
        },
        None => Row::named(first, unquoted(rest)),
    })
}

fn unquoted(name: &str) -> &str {
    name.strip_prefix('"').and_then(|name| name.strip_suffix('"')).unwrap_or(name)
}

/// `map` as such a file: what it can't say (a colour, a group, a row told
/// apart by a controller but the first) isn't in it.
#[must_use]
pub fn write(map: &NoteMap) -> String {
    let mut out = format!("# {}\n", map.name);
    let mut said = Vec::new();
    for row in &map.rows {
        let key = (row.channel, row.pitch);
        if said.contains(&key) {
            continue;
        }
        said.push(key);
        // A name that starts with a number would be read as the note's.
        let starts = row.name.split_whitespace().next().is_some_and(|word| word.parse::<u8>().is_ok());
        let name = if starts { format!("\"{}\"", row.name) } else { row.name.clone() };
        match row.channel {
            Some(channel) => out.push_str(&format!("{} {} {name}\n", channel + 1, row.pitch)),
            None => out.push_str(&format!("{} {name}\n", row.pitch)),
        }
    }
    out
}
