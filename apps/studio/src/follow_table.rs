//! The table following an outside player reads (#1158), kept beside the
//! setlist: `<setlists>/<id>.arrangement.json`, written from the player's
//! own set by `studio follow-table`, and given to the engine
//! (`transport_link.set_arrangement`) when the window opens that setlist.
//!
//! `studio follow-table <set.als> <setlist id> [--note-track <MIDI track>]
//! [--out <file>]`: the set's songs matched to the setlist's entries, its
//! tempo map, and each song's note from the note track when it has one.
//! Prints what was matched and what wasn't. The set is only read.

use std::{fmt::Write as _, path::PathBuf};

use studio_config::Config;
use studio_engine::Engine;

/// How `follow-table` was asked to run.
pub struct Options {
    pub set: PathBuf,
    pub setlist: String,
    pub note_track: Option<String>,
    pub out: Option<PathBuf>,
}

const USAGE: &str = "studio follow-table <set.als> <setlist id> [--note-track <MIDI track>] [--out <file>]";

impl Options {
    pub fn parse(args: &[String]) -> Result<Options, String> {
        let mut words = args.iter();
        let (mut paths, mut note_track, mut out) = (Vec::new(), None, None);
        while let Some(word) = words.next() {
            match word.as_str() {
                "--note-track" => note_track = Some(words.next().ok_or(USAGE)?.clone()),
                "--out" => out = Some(PathBuf::from(words.next().ok_or(USAGE)?)),
                other => paths.push(other.to_owned()),
            }
        }
        let [set, setlist] = paths.as_slice() else {
            return Err(USAGE.into());
        };
        Ok(Options {
            set: PathBuf::from(set),
            setlist: setlist.clone(),
            note_track,
            out,
        })
    }
}

/// Where setlist `id`'s table is kept.
pub fn table_file(config: &Config, id: &str) -> PathBuf {
    config.setlists.join(format!("{id}.arrangement.json"))
}

/// Read the set, match it to the setlist (the engine's store, opened on
/// the configuration's folders), write the table; what happened, in words.
pub fn run(engine: &Engine, config: &Config, options: &Options) -> Result<String, String> {
    use setlist::SetlistStore as _;
    let store = engine.setlist_store().ok_or("the setlists didn't open")?;
    let setlist = store
        .setlists()
        .get(&setlist::SetlistId(options.setlist.clone()))
        .cloned()
        .ok_or_else(|| format!("no setlist {} in {}", options.setlist, config.setlists.display()))?;
    let set = ableton::read_live_set(&options.set).map_err(|why| format!("{}: {why}", options.set.display()))?;
    let session = |entry: setlist::EntryId| {
        let piece = setlist.entries.iter().find(|e| e.id == entry).map(|e| &e.piece)?;
        let setlist::Piece::Song { song, title, .. } = piece else {
            return None;
        };
        session_view(&config.songs, &song.0, title)
    };
    let derived = arrangement_table::derive_with(&set, &setlist, options.note_track.as_deref(), &session)
        .map_err(|why| format!("the table can't be followed: {why}"))?;
    let out = options.out.clone().unwrap_or_else(|| table_file(config, &options.setlist));
    let json = serde_json::to_string_pretty(&derived.arrangement).expect("our own values serialize");
    std::fs::write(&out, json).map_err(|why| format!("{}: {why}", out.display()))?;
    let mut report = String::new();
    let table = &derived.arrangement;
    for (song, (entry, from)) in table.songs.iter().zip(&derived.starts) {
        let marker = session(*entry)
            .and_then(|view| view.song_start)
            .map_or_else(|| "none".to_owned(), |at| format!("{at:.3} s"));
        let how = match from {
            arrangement_table::StartFrom::Part => "the part of the show".to_owned(),
            arrangement_table::StartFrom::Audio { files, disagree } if disagree.is_empty() => format!("the audio, {files} files agreeing"),
            arrangement_table::StartFrom::Audio { files, disagree } => format!(
                "the audio, {files} files; off by more than 1 ms: {}",
                disagree
                    .iter()
                    .map(|(file, off)| format!("{file} {:+.3} s", off))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            arrangement_table::StartFrom::SongStart => "the session's SONGSTART".to_owned(),
            arrangement_table::StartFrom::Unknown => "nothing (no session audio or SONGSTART): 0".to_owned(),
        };
        let note = song.note.map_or_else(|| "-".to_owned(), |note| note.to_string());
        let _ = writeln!(
            report,
            "{:>3} {:<34} beats {:>8.2}..{:<8.2} ({:>8.3} s) session start {:>9.3} s, from {how} (SONGSTART {marker})  note {note}",
            song.entry,
            song.title,
            song.start_beats,
            song.end_beats,
            table.seconds_at(song.start_beats),
            song.session_start
        );
    }
    let longest = table.songs.iter().map(|s| s.end_beats - s.start_beats).fold(0.0, f64::max);
    let past = table.songs.iter().filter(|s| s.end_beats > transport_link::POINTER_BEATS).count();
    let _ = writeln!(
        report,
        "\n{} songs, {} tempo breakpoints; longest song {longest:.0} beats (a pointer reaches {}); {past} songs end past the pointer's reach{}",
        table.songs.len(),
        table.tempo.len(),
        transport_link::POINTER_BEATS,
        if past > 0 && !table.has_notes() {
            ": following MIDI clock, they need the song notes"
        } else {
            ""
        }
    );
    let _ = writeln!(report, "songs of the set no entry plays: {:?}", derived.songs_unmatched);
    let _ = writeln!(
        report,
        "entries no song of the set is: {:?}",
        derived
            .entries_unmatched
            .iter()
            .map(|(id, title)| format!("{} {title}", id.0))
            .collect::<Vec<_>>()
    );
    let _ = writeln!(report, "written: {}", out.display());
    Ok(report)
}

/// Song `id`'s own session (`<songs>/<title>/<title>.session`, else the
/// folder of the `.song` naming `id`), read for its audio and SONGSTART.
fn session_view(songs: &std::path::Path, id: &str, title: &str) -> Option<arrangement_table::SessionView> {
    let named = songs.join(title).join(format!("{title}.session"));
    let file = if named.is_file() {
        named
    } else {
        std::fs::read_dir(songs)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find_map(|folder| {
                let name = folder.file_name()?.to_string_lossy().into_owned();
                let text = std::fs::read_to_string(folder.join(format!("{name}.song"))).ok()?;
                text.lines()
                    .any(|line| line.trim() == format!("id {id}"))
                    .then(|| folder.join(format!("{name}.session")))
            })?
    };
    let project = session_text::from_text(&session_text::light_show::read_whole(&file).ok()?).ok()?;
    let items = project
        .items
        .all()
        .iter()
        .filter(|item| !item.muted)
        .filter_map(|item| {
            let Some(item::KindValue::Text(source)) = item.data.get("source") else {
                return None;
            };
            let file = source.rsplit(['/', '\\']).next().unwrap_or(source).to_owned();
            Some(arrangement_table::SessionAudio {
                file,
                position: item.position,
                offset: item.offset,
                rate: item.rate,
            })
        })
        .collect();
    let song_start = project.marks.markers().iter().find(|m| m.name == "SONGSTART").map(|m| m.at);
    Some(arrangement_table::SessionView { items, song_start })
}

/// Give the engine setlist `id`'s table when there is one. Whether there was.
pub fn load(engine: &Engine, config: &Config, id: &str) -> Result<bool, String> {
    let file = table_file(config, id);
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Ok(false);
    };
    let arrangement: transport_link::Arrangement = serde_json::from_str(&text).map_err(|why| format!("{}: {why}", file.display()))?;
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::TransportLink(transport_link::LinkAction::SetArrangement {
                arrangement: Some(arrangement),
            }),
        })
        .map_err(|why| format!("{}: {why}", file.display()))?;
    // A follow offset set from now on is saved in it.
    engine.keep_follow_table(file);
    Ok(true)
}
