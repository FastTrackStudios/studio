//! The owner's setlist note: a Markdown file whose frontmatter names it
//! (`title:`) and whose body has one `## <set>` heading a set, each
//! followed by a fenced `studio-setlist` block, one song a line:
//!
//! ```text
//! 1 | Sleigh Ride | Libraries/Christmas/Sleigh Ride/Sleigh Ride.md | B · 86 bpm · 4/4 | <media> | Tori Kelly | 186.0
//! 4 | Feliz Navidad | Libraries/Christmas/Feliz Navidad/Feliz Navidad.md
//! ```
//!
//! The number, the title and the song's note (its folder is the note's,
//! relative to the vault; `…/Know Me.md#Extended` names the song's
//! `Extended` arrangement) are always there; the facts after them only for
//! songs that have them. A note may also keep its sets inside one block,
//! each after a `## <set>` line there.

/// A setlist as the note writes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Note {
    pub title: String,
    pub sets: Vec<Set>,
}

/// One `## ` heading's set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Set {
    pub name: String,
    pub songs: Vec<Line>,
}

/// One song's line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub number: u32,
    pub title: String,
    /// The song's folder, relative to the vault (its note's folder).
    pub folder: String,
    /// The arrangement its note names after `#`, if any.
    pub arrangement: Option<String>,
    /// The key as written (`B`, `F#m`), when given.
    pub key: Option<String>,
    pub tempo: Option<f64>,
    /// `4/4`, when given.
    pub meter: Option<String>,
    pub artist: Option<String>,
    /// Seconds, when given.
    pub length: Option<f64>,
}

impl Note {
    /// Every song, in the order played.
    pub fn songs(&self) -> impl Iterator<Item = &Line> {
        self.sets.iter().flat_map(|set| &set.songs)
    }
}

/// Why a note isn't a setlist.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotASetlist {
    #[error("line {line}: `{text}` isn't `<number> | <title> | <note>`")]
    Line { line: usize, text: String },
    #[error("no `studio-setlist` block: nothing to import")]
    Empty,
}

/// The setlist in `text`, a setlist note.
///
/// # Errors
///
/// [`NotASetlist`]: a song line without its number, title and note, or no
/// song at all.
pub fn read(text: &str) -> Result<Note, NotASetlist> {
    let mut note = Note::default();
    let mut frontmatter = false;
    let mut in_block = false;
    let mut set_name = String::new();
    for (n, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if n == 0 && trimmed == "---" {
            frontmatter = true;
            continue;
        }
        if frontmatter {
            if trimmed == "---" {
                frontmatter = false;
            } else if let Some(title) = line.strip_prefix("title:") {
                note.title = unquote(title.trim());
            }
            continue;
        }
        if in_block {
            if trimmed.starts_with("```") {
                in_block = false;
            } else if let Some(heading) = trimmed.strip_prefix("## ") {
                set_name = heading.trim().into();
            } else if !trimmed.is_empty() {
                let song = song_line(trimmed).ok_or_else(|| NotASetlist::Line {
                    line: n + 1,
                    text: trimmed.into(),
                })?;
                match note.sets.last_mut() {
                    Some(set) if set.name == set_name => set.songs.push(song),
                    _ => note.sets.push(Set {
                        name: set_name.clone(),
                        songs: vec![song],
                    }),
                }
            }
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            set_name = heading.trim().into();
        } else if trimmed
            .strip_prefix("```")
            .is_some_and(|info| info.trim_start().starts_with("studio-setlist"))
        {
            in_block = true;
        }
    }
    if note.sets.is_empty() {
        return Err(NotASetlist::Empty);
    }
    Ok(note)
}

/// `'Merry & Bright'` or `"…"` without its quotes (YAML's `''` is one `'`).
fn unquote(text: &str) -> String {
    match text.as_bytes() {
        [b'\'', .., b'\''] => text[1..text.len() - 1].replace("''", "'"),
        [b'"', .., b'"'] => text[1..text.len() - 1].into(),
        _ => text.into(),
    }
}

fn song_line(text: &str) -> Option<Line> {
    let fields: Vec<&str> = text.split('|').map(str::trim).collect();
    let number = fields.first()?.parse().ok()?;
    let title = (*fields.get(1)?).to_owned();
    let (note, arrangement) = match fields.get(2)?.split_once('#') {
        Some((note, arrangement)) => (note, Some(arrangement.trim().to_owned()).filter(|a| !a.is_empty())),
        None => (*fields.get(2)?, None),
    };
    if title.is_empty() || note.is_empty() {
        return None;
    }
    let folder = note.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
    let facts: Vec<&str> = fields
        .get(3)
        .map(|facts| facts.split('·').map(str::trim).collect())
        .unwrap_or_default();
    let nonempty = |field: Option<&&str>| field.map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_owned);
    Some(Line {
        number,
        title,
        folder,
        arrangement,
        key: facts.first().filter(|s| !s.is_empty()).map(|s| (*s).to_owned()),
        tempo: facts.get(1).and_then(|s| s.trim_end_matches("bpm").trim().parse().ok()),
        meter: facts.get(2).filter(|s| s.contains('/')).map(|s| (*s).to_owned()),
        artist: nonempty(fields.get(5)),
        length: fields.get(6).and_then(|s| s.parse().ok()),
    })
}
