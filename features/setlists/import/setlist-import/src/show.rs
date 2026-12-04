//! A show kept as one session, every song of it a stretch (old Studio's
//! songs of one project, each between its markers): where each song of a
//! setlist is in it. A song starts at the marker named for it and ends at
//! the next `SONG END` after that (else where the next song's marker is,
//! else the session's end).
//!
//! Names are matched as a person reads them: case and punctuation aside,
//! numbers as words (`7 Nation Army` is `Seven Nation Army`), a title's
//! `(Live)` or `(Extended)` aside, and a marker that is the end of the
//! title (`Cinematic Intro` for `DTLA Cinematic Intro`).

use project::ProjectState;
use setlist::Part;

/// The markers that end a song.
const SONG_END: &[&str] = &["song end", "songend"];

/// Where `title` is in `project`, if a marker names it.
pub fn part_of(project: &ProjectState, title: &str) -> Option<Part> {
    let mut markers: Vec<(&str, f64)> = project.marks.markers().iter().map(|m| (m.name.as_str(), m.at)).collect();
    markers.sort_by(|a, b| a.1.total_cmp(&b.1));
    let wanted = words(title);
    let bare = words(without_parenthesis(title));
    let (at, &(_, start)) = markers.iter().enumerate().find(|(_, (name, _))| {
        let name = words(name);
        !name.is_empty() && (name == wanted || name == bare || bare.ends_with(&format!(" {name}")))
    })?;
    let end = markers[at + 1..]
        .iter()
        .find(|(name, _)| SONG_END.contains(&name.trim().to_lowercase().as_str()) || is_a_song(name))
        .map(|(_, at)| *at)
        .or_else(|| project.items.all().iter().map(|item| item.position + item.length).reduce(f64::max))?;
    let part = Part { start, end };
    part.is_valid().then_some(part)
}

/// Not a song's own marker: the show's tempo and cue marks (`>`), the
/// song's markers (`=START`, `COUNT-IN`).
fn is_a_song(name: &str) -> bool {
    let name = name.trim();
    name.len() > 2 && name.chars().any(char::is_alphabetic) && !name.starts_with('=') && name.to_uppercase() != name
}

fn without_parenthesis(title: &str) -> &str {
    title.split_once('(').map_or(title, |(before, _)| before)
}

/// A name as words: lower case, letters and digits, numbers spelled.
fn words(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    cleaned
        .split_whitespace()
        .map(|word| match word {
            "1" => "one",
            "2" => "two",
            "3" => "three",
            "4" => "four",
            "5" => "five",
            "6" => "six",
            "7" => "seven",
            "8" => "eight",
            "9" => "nine",
            "10" => "ten",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}
