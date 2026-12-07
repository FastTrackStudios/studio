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
        let [set, setlist] = paths.as_slice() else { return Err(USAGE.into()) };
        Ok(Options { set: PathBuf::from(set), setlist: setlist.clone(), note_track, out })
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
    let derived = arrangement_table::derive(&set, &setlist, options.note_track.as_deref()).map_err(|why| format!("the table can't be followed: {why}"))?;
    let out = options.out.clone().unwrap_or_else(|| table_file(config, &options.setlist));
    let json = serde_json::to_string_pretty(&derived.arrangement).expect("our own values serialize");
    std::fs::write(&out, json).map_err(|why| format!("{}: {why}", out.display()))?;
    let mut report = String::new();
    let table = &derived.arrangement;
    for song in &table.songs {
        let note = song.note.map_or_else(|| "-".to_owned(), |note| note.to_string());
        let _ = writeln!(
            report,
            "{:>3} {:<34} beats {:>8.2}..{:<8.2} ({:>8.3} s) session {:>9.3} s  note {note}",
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
        if past > 0 && !table.has_notes() { ": following MIDI clock, they need the song notes" } else { "" }
    );
    let _ = writeln!(report, "songs of the set no entry plays: {:?}", derived.songs_unmatched);
    let _ = writeln!(report, "entries no song of the set is: {:?}", derived.entries_unmatched.iter().map(|(id, title)| format!("{} {title}", id.0)).collect::<Vec<_>>());
    let _ = writeln!(report, "written: {}", out.display());
    Ok(report)
}

/// Give the engine setlist `id`'s table when there is one. Whether there was.
pub fn load(engine: &Engine, config: &Config, id: &str) -> Result<bool, String> {
    let file = table_file(config, id);
    let Ok(text) = std::fs::read_to_string(&file) else { return Ok(false) };
    let arrangement: transport_link::Arrangement = serde_json::from_str(&text).map_err(|why| format!("{}: {why}", file.display()))?;
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::TransportLink(transport_link::LinkAction::SetArrangement { arrangement: Some(arrangement) }),
        })
        .map_err(|why| format!("{}: {why}", file.display()))?;
    // A follow offset set from now on is saved in it.
    engine.keep_follow_table(file);
    Ok(true)
}
