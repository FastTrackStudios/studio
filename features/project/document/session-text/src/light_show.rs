//! A song's light show as a file of its own: `<song>/Ignition/<name>.ignition`.
//!
//! A song can have several light shows and plays one. The one it plays is
//! named on the song's text's `light-show` line; that show's lighting is
//! kept in its file, not in the song's text:
//!
//! - its lighting tracks (a track whose items are all lighting items, or
//!   anything in the `Ignition` track folder, that nothing else in the
//!   song hangs on), their items, chains and envelopes;
//! - the show document (desk, palettes, library, cue lists, the venue it's
//!   paired with), the light safety rules and the declared findings.
//!
//! A show file is session text itself (the same reader, the same format)
//! holding only those. The song's text and its show's text joined
//! ([`join`]) are the song as one text, which is what opening, comparing
//! with the history and importing work on; saving takes the song apart
//! again ([`split`]). The rig is the venue's, never the show's.
//!
//! A song with no `light-show` line keeps its lighting in its own text,
//! as before shows had files.

use std::collections::BTreeSet;

use project::{Parts, ProjectState};
use track::TrackId;

use crate::{TextError, read, to_text};

/// The folder in a song's folder that holds its light shows.
pub const FOLDER: &str = "Ignition";
/// The track folder for what carries information rather than sound (#668,
/// `golden_template::prepare::utility`): the show's tracks in it are the
/// show's though the folder and what else is in it are the song's.
pub const UTILITY: &str = "Utility";
/// A light show file's extension.
pub const EXTENSION: &str = "ignition";
/// The song text's line naming the show it plays.
const LINE: &str = "light-show";
/// A lighting item's kind (`lighting-item`'s).
const LIGHTING: &str = "lighting";

/// The show `text` names on its `light-show` line, and the text without
/// that line (what the session reader reads).
#[must_use]
pub fn chosen(text: &str) -> (Option<String>, String) {
    let mut name = None;
    let mut rest = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match line.strip_prefix(LINE).filter(|after| after.starts_with([' ', '\t'])) {
            Some(after) if name.is_none() => name = Some(unquoted(after.trim())),
            _ => rest.push_str(line),
        }
    }
    (name, rest)
}

/// `text` with a `light-show` line naming `name`, after its `version` line,
/// in place of the one it has.
#[must_use]
pub fn choosing(text: &str, name: &str) -> String {
    let (_, text) = chosen(text);
    let line = format!("{LINE} {}\n", crate::write::quoted(name));
    let mut out = String::with_capacity(text.len() + line.len());
    let mut put = false;
    for each in text.split_inclusive('\n') {
        out.push_str(each);
        if !put && each.starts_with("version ") {
            out.push_str(&line);
            put = true;
        }
    }
    if !put {
        out.insert_str(0, &line);
    }
    out
}

/// Whether `name` can name a show: a file in the song's own folder, nowhere
/// else (a song may come from someone else).
#[must_use]
pub fn is_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && !name.starts_with('.')
}

/// The text of a song in `file` names a show that can't be one ([`is_name`]).
#[must_use]
pub fn no_name(file: &std::path::Path) -> Unread {
    Unread::File {
        path: file.to_path_buf(),
        why: std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "its light show's name is no name of a file in the song's folder",
        ),
    }
}

/// A show's file in the song folder `song`.
#[must_use]
pub fn file(song: &std::path::Path, name: &str) -> std::path::PathBuf {
    song.join(FOLDER).join(format!("{name}.{EXTENSION}"))
}

/// The names of the shows in the song folder `song`, sorted.
#[must_use]
pub fn shows(song: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(song.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == EXTENSION))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names
}

/// Why a song's text couldn't be read whole.
#[derive(Debug, thiserror::Error)]
pub enum Unread {
    #[error("{}: {why}", path.display())]
    File { path: std::path::PathBuf, why: std::io::Error },
    #[error("{}, {error}", path.display())]
    Text { path: std::path::PathBuf, error: TextError },
}

/// A song's text as read from `file` (`raw`) made whole: the show its
/// `light-show` line names joined in from its file beside it, and that
/// name. A show named but not there yet is none: the song's lighting is
/// empty until it's saved under that name.
///
/// # Errors
///
/// The show's file doesn't read, or isn't session text.
#[expect(clippy::result_large_err, reason = "the error says where and why the file does not read")]
pub fn whole(file: &std::path::Path, raw: &str) -> Result<(Option<String>, String), Unread> {
    let (show, text) = chosen(raw);
    let Some(name) = show else { return Ok((None, text)) };
    if !is_name(&name) {
        return Err(no_name(file));
    }
    let path = self::file(file.parent().unwrap_or(std::path::Path::new(".")), &name);
    let text = match std::fs::read_to_string(&path) {
        Ok(show) => join(&text, &show).map_err(|error| Unread::Text { path, error })?,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => text,
        Err(why) => return Err(Unread::File { path, why }),
    };
    Ok((Some(name), text))
}

/// A song's text file read whole ([`whole`]): what anything reading a
/// song's `.session` without opening it reads.
///
/// # Errors
///
/// The file or its show's file doesn't read, or the show isn't session text.
#[expect(clippy::result_large_err, reason = "the error says where and why the file does not read")]
pub fn read_whole(file: &std::path::Path) -> Result<String, Unread> {
    let raw = std::fs::read_to_string(file).map_err(|why| Unread::File {
        path: file.to_path_buf(),
        why,
    })?;
    Ok(whole(file, &raw)?.1)
}

/// The project taken apart: the song without its show, and the show.
#[must_use]
pub fn split(project: &ProjectState) -> (ProjectState, ProjectState) {
    let parts = Parts::from(project.clone());
    let lit = show_tracks(&parts);
    let mut song = parts.clone();
    song.tracks.retain(|entry| !lit.contains(&entry.track.id));
    song.items.retain(|item| !lit.contains(&item.track));
    song.parent_send_off.retain(|track| !lit.contains(track));
    let lit_items: BTreeSet<item::ItemId> = parts
        .items
        .iter()
        .filter(|item| lit.contains(&item.track))
        .map(|item| item.id)
        .collect();
    // A track's own: its chains (its items' too) and its envelopes go with it.
    let owned = |chain: &effect_chains::OwnedChain| match chain.owner {
        effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track) => lit.contains(&track),
        effect_chains::Owner::Item(item) => lit_items.contains(&item),
        effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering => false,
    };
    let moves = |envelope: &automation::Envelope| automation::track_of(&envelope.target).is_some_and(|track| lit.contains(&track));
    song.effects.retain(|chain| !owned(chain));
    song.envelopes.retain(|envelope| !moves(envelope));
    song.show = show::ShowDocument::default();
    song.safety = light_safety::SafetyRules::default();
    song.declared = show::Declarations::default();
    // The song's Utility folder, when the show's tracks are in it: the bare
    // folder, so they keep their place. Joined, the song's own is the one.
    let around = parts
        .tracks
        .iter()
        .filter(|entry| is_utility(&entry.track) && !lit.contains(&entry.track.id))
        .filter(|entry| {
            parts
                .tracks
                .iter()
                .any(|inside| inside.track.parent == Some(entry.track.id) && lit.contains(&inside.track.id))
        })
        .map(|entry| track::Track::new(entry.track.id, entry.track.name.clone()).into());
    let show = Parts {
        tracks: around
            .chain(parts.tracks.iter().filter(|entry| lit.contains(&entry.track.id)).cloned())
            .collect(),
        items: parts.items.iter().filter(|item| lit.contains(&item.track)).cloned().collect(),
        parent_send_off: parts.parent_send_off.iter().filter(|track| lit.contains(track)).copied().collect(),
        effects: parts.effects.iter().filter(|chain| owned(chain)).cloned().collect(),
        envelopes: parts.envelopes.iter().filter(|envelope| moves(envelope)).cloned().collect(),
        tempo: parts.tempo.clone(),
        show: parts.show,
        safety: parts.safety,
        declared: parts.declared,
        ..Parts::default()
    };
    (ProjectState::from(song), ProjectState::from(show))
}

/// The song's text (without its `light-show` line) and its show's text as
/// one session text: the song's, with the show's lighting tracks and items
/// after its own and the show's document, safety and findings in place of
/// the song's. Nothing is checked here: the joined text is read by the
/// session's rules like any other.
///
/// # Errors
///
/// Either text that isn't session text, said with where.
pub fn join(song: &str, show: &str) -> Result<String, TextError> {
    let empty = ProjectState::default();
    let mut parts = read::read(song, &empty)?.parts;
    let lit = read::read(show, &empty)?.parts;
    let tracks: BTreeSet<TrackId> = parts.tracks.iter().map(|entry| entry.track.id).collect();
    let items: BTreeSet<item::ItemId> = parts.items.iter().map(|item| item.id).collect();
    // The show's tracks after the song's, or at the end of the song's folder
    // they're in (its Utility folder).
    for entry in lit.tracks.into_iter().filter(|entry| !tracks.contains(&entry.track.id)) {
        let mut inside: BTreeSet<TrackId> = entry.track.parent.into_iter().collect();
        let mut at = None;
        for (n, before) in parts.tracks.iter().enumerate() {
            if inside.contains(&before.track.id) || before.track.parent.is_some_and(|parent| inside.contains(&parent)) {
                inside.insert(before.track.id);
                at = Some(n + 1);
            }
        }
        parts.tracks.insert(at.unwrap_or(parts.tracks.len()), entry);
    }
    parts.items.extend(lit.items.into_iter().filter(|item| !items.contains(&item.id)));
    parts
        .parent_send_off
        .extend(lit.parent_send_off.into_iter().filter(|track| !tracks.contains(track)));
    let chains: BTreeSet<effect_chains::Owner> = parts.effects.iter().map(|chain| chain.owner).collect();
    parts
        .effects
        .extend(lit.effects.into_iter().filter(|chain| !chains.contains(&chain.owner)));
    let envelopes: BTreeSet<automation::EnvelopeId> = parts.envelopes.iter().map(|envelope| envelope.id).collect();
    parts
        .envelopes
        .extend(lit.envelopes.into_iter().filter(|envelope| !envelopes.contains(&envelope.id)));
    parts.show = lit.show;
    parts.safety = lit.safety;
    parts.declared = lit.declared;
    Ok(to_text(&ProjectState::from(parts)))
}

/// Whether `track` is the Utility folder ([`UTILITY`]).
fn is_utility(track: &track::Track) -> bool {
    track.parent.is_none() && track.name.trim().eq_ignore_ascii_case(UTILITY)
}

/// The tracks a show file takes: each holds lighting items and nothing
/// else, or is inside a track folder named `Ignition` (the show's own
/// folder: its lighting and what triggers it, a drum hit's MIDI), or is
/// a folder of only such tracks; its parent (if any) is one too, or the
/// Utility folder; and
/// nothing else in the song (a send, an effect, an envelope, a lane, a
/// group, an edit group, another track inside it) hangs on it. A track
/// something else needs stays in the song's text.
fn show_tracks(parts: &Parts) -> BTreeSet<TrackId> {
    let parent_of = |id: TrackId| {
        parts
            .tracks
            .iter()
            .find(|entry| entry.track.id == id)
            .and_then(|entry| entry.track.parent)
    };
    let name_of = |id: TrackId| {
        parts
            .tracks
            .iter()
            .find(|entry| entry.track.id == id)
            .map(|entry| entry.track.name.as_str())
    };
    let in_folder = |id: TrackId| {
        let mut at = Some(id);
        for _ in 0..parts.tracks.len() {
            let Some(track) = at else { return false };
            if name_of(track) == Some(FOLDER) {
                return true;
            }
            at = parent_of(track);
        }
        false
    };
    let mut held: BTreeSet<TrackId> = parts
        .tracks
        .iter()
        .map(|entry| entry.track.id)
        .filter(|id| in_folder(*id))
        .collect();
    let mut other: BTreeSet<TrackId> = BTreeSet::new();
    for item in &parts.items {
        if item.kind == LIGHTING || held.contains(&item.track) {
            held.insert(item.track)
        } else {
            other.insert(item.track)
        };
    }
    let item_track = |id: item::ItemId| parts.items.iter().find(|item| item.id == id).map(|item| item.track);
    let mut needed: BTreeSet<TrackId> = BTreeSet::new();
    for send in &parts.sends {
        needed.insert(send.from);
        if let routing::Destination::Track { track, .. } = send.to {
            needed.insert(track);
        }
    }
    for owned in &parts.compings {
        match owned.owner {
            project::lanes::Owner::Track(track) => _ = needed.insert(track),
            project::lanes::Owner::Item(item) => needed.extend(item_track(item)),
        }
    }
    for (_, group) in parts.groups.all() {
        needed.extend(group.members.keys().copied());
    }
    for group in parts.editing.groups() {
        needed.extend(group.tracks.iter().map(|t| t.track));
    }
    let mut lit: BTreeSet<TrackId> = held
        .iter()
        .copied()
        .filter(|track| !other.contains(track) && !needed.contains(track))
        .collect();
    // A folder with nothing on it whose tracks are all the show's is the show's.
    loop {
        let folders: Vec<TrackId> = parts
            .tracks
            .iter()
            .map(|entry| entry.track.id)
            .filter(|id| !lit.contains(id) && !held.contains(id) && !other.contains(id) && !needed.contains(id))
            .filter(|id| {
                let mut children = parts.tracks.iter().filter(|entry| entry.track.parent == Some(*id)).peekable();
                children.peek().is_some() && children.all(|entry| lit.contains(&entry.track.id))
            })
            .collect();
        if folders.is_empty() {
            break;
        }
        lit.extend(folders);
    }
    let utility: BTreeSet<TrackId> = parts
        .tracks
        .iter()
        .filter(|entry| is_utility(&entry.track))
        .map(|entry| entry.track.id)
        .collect();
    // A parent not taken keeps its children (the Utility folder doesn't); a child not taken keeps its parent.
    loop {
        let mut keep: Vec<TrackId> = lit
            .iter()
            .copied()
            .filter(|id| parent_of(*id).is_some_and(|parent| !lit.contains(&parent) && !utility.contains(&parent)))
            .collect();
        keep.extend(
            parts
                .tracks
                .iter()
                .filter(|entry| !lit.contains(&entry.track.id))
                .filter_map(|entry| entry.track.parent)
                .filter(|parent| lit.contains(parent)),
        );
        if keep.is_empty() {
            return lit;
        }
        for id in keep {
            lit.remove(&id);
        }
    }
}

/// A name as written: quoted (`"Recital 2026"`) or bare.
fn unquoted(written: &str) -> String {
    match written.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) {
        Some(inner) => inner.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => written.to_owned(),
    }
}
