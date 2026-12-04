//! `studio import-setlist <setlist note> <folder> [--id <id>] [--charts]`:
//! a setlist kept in a vault (a setlist note, each song's folder with its
//! `.rpp`, `.kf` and `.lrc`) made Studio's own in `<folder>`, which is all
//! that's written:
//!
//! ```text
//! <folder>/Songs/<title>/<title>.session   the song's session (its .rpp imported; media played where it is)
//! <folder>/Songs/<title>/<title>.song      the song (the library's file)
//! <folder>/Setlists/<id>.setlist           the setlist: a section a set, an entry a song
//! ```
//!
//! The vault is only read. Run again, it writes the same files again (a
//! song's session text is written over; a folder with a history opens it
//! with the text's differences on top). `--charts` lays each song's `.kf`
//! (with its `.lrc`) into its session as the chart lane and the Music Stand
//! read it. Then: `STUDIO_SONGS=<folder>/Songs STUDIO_SETLISTS=<folder>/Setlists studio --setlist <id>`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use setlist::{SetlistAction, SetlistId, SetlistStore as _};
use setlist_import::{chart, plan, session, vault};
use studio_engine::Engine;

/// What the command was asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub note: PathBuf,
    pub to: PathBuf,
    pub id: Option<String>,
    pub charts: bool,
}

impl Options {
    /// `<setlist note> <folder> [--id <id>] [--charts]`.
    ///
    /// # Errors
    ///
    /// What's missing or not understood, with the usage.
    pub fn parse(args: &[String]) -> Result<Options, String> {
        const USAGE: &str = "studio import-setlist <setlist note .md> <folder> [--id <setlist id>] [--charts]";
        let (mut paths, mut id, mut charts) = (Vec::new(), None, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--id" => id = Some(args.next().cloned().ok_or(USAGE)?),
                "--charts" => charts = true,
                flag if flag.starts_with("--") => return Err(format!("{flag}? {USAGE}")),
                path => paths.push(PathBuf::from(path)),
            }
        }
        let [note, to] = <[PathBuf; 2]>::try_from(paths).map_err(|_| USAGE.to_owned())?;
        Ok(Options { note, to, id, charts })
    }
}

/// The vault a setlist note is in: the folder above its own (`<vault>/Setlists/<note>.md`).
fn vault_of(note: &Path) -> PathBuf {
    note.parent().and_then(Path::parent).map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The song's REAPER project: `<title>.rpp` in its folder, any case, else the only `.rpp` there.
fn rpp_in(folder: &Path, title: &str) -> Option<PathBuf> {
    let rpps: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rpp")))
        .collect();
    rpps.iter()
        .find(|path| path.file_stem().is_some_and(|stem| stem.to_string_lossy() == title))
        .cloned()
        .or_else(|| (rpps.len() == 1).then(|| rpps[0].clone()))
}

/// A file beside the song with `extension`, named for the song or alone there.
fn beside(folder: &Path, title: &str, extension: &str) -> Option<PathBuf> {
    let named = folder.join(format!("{title}.{extension}"));
    named.exists().then_some(named)
}

/// Import as `options` says, through `engine`'s setlist store (it writes
/// the songs' and the setlist's files). Gives the report, a line a thing.
///
/// # Errors
///
/// The note doesn't read, a file can't be written, or the store refuses.
pub fn run(engine: &Engine, config: &studio_config::Config, options: &Options) -> Result<String, String> {
    let text = std::fs::read_to_string(&options.note).map_err(|why| format!("{}: {why}", options.note.display()))?;
    let note = vault::read(&text).map_err(|why| format!("{}: {why}", options.note.display()))?;
    let vault = vault_of(&options.note);
    let id = SetlistId(options.id.clone().unwrap_or_else(|| song::SongId::from_title(&note.title).map_or_else(|| "setlist".into(), |id| id.0)));
    let songs_root = options.to.join("Songs");
    let setlists_root = options.to.join("Setlists");
    for folder in [&songs_root, &setlists_root] {
        std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    engine.open_library(&studio_config::Config {
        songs: songs_root.clone(),
        setlists: setlists_root.clone(),
        ..config.clone()
    });
    let store = engine.setlist_store().ok_or("the setlist store didn't open")?;
    let (planned, library, setlist) = plan::plan(&note, &id, &|line| rpp_in(&vault.join(&line.folder), &line.title).is_some());
    let mut report = String::new();
    let _ = writeln!(report, "{} ({}): {} songs in {} sets, from {}", note.title, id.0, planned.len(), note.sets.len(), vault.display());
    for (line, planned) in note.songs().zip(&planned) {
        let from = vault.join(&line.folder);
        let folder = songs_root.join(&planned.folder);
        let Some(rpp) = rpp_in(&from, &line.title) else {
            let _ = writeln!(report, "\n{}: no session (no .rpp in {}): in the setlist, shown as not here", line.title, from.display());
            continue;
        };
        let rpp_text = std::fs::read_to_string(&rpp).map_err(|why| format!("{}: {why}", rpp.display()))?;
        let imported = session::from_rpp(&rpp_text, &from).map_err(|why| format!("{}: {why}", rpp.display()))?;
        let _ = writeln!(report, "\n{} ({})", line.title, rpp.display());
        let (f, s) = (imported.file, imported.session);
        let _ = writeln!(
            report,
            "  in the file / in the session: tracks {}/{}, items {}/{}, tempo points {}/{}, markers {}/{}, regions {}/{}, effects {}/{}",
            f.tracks, s.tracks, f.items, s.items, f.tempo_points, s.tempo_points, f.markers, s.markers, f.regions, s.regions, f.effects, s.effects
        );
        for note in &imported.not_carried {
            let _ = writeln!(report, "  not carried: {note:?}");
        }
        let mut project = imported.project;
        if options.charts {
            match beside(&from, &line.title, "kf") {
                None => {
                    let _ = writeln!(report, "  chart: none beside it");
                }
                Some(kf) => {
                    let kf_text = std::fs::read_to_string(&kf).map_err(|why| format!("{}: {why}", kf.display()))?;
                    let lrc = beside(&from, &line.title, "lrc").and_then(|lrc| std::fs::read_to_string(lrc).ok());
                    match chart::lay(&project, &kf_text, lrc.as_deref(), &line.title) {
                        Ok(charted) => {
                            let _ = writeln!(report, "  chart: {} laid{}", kf.display(), if lrc.is_some() { ", with its lyrics" } else { "" });
                            let _ = writeln!(
                                report,
                                "    bar 1 at {:.3} s (the session's SONGSTART: {}); tempo {} (the session's {})",
                                charted.song_start.0,
                                charted.song_start.1.map_or_else(|| "none".into(), |at| format!("{at:.3} s")),
                                charted.tempo.0,
                                charted.tempo.1
                            );
                            for lined in &charted.sections {
                                let _ = writeln!(
                                    report,
                                    "    {:<10} {:>8.3} s   {}",
                                    lined.chart,
                                    lined.chart_start,
                                    lined.session.as_ref().map_or_else(
                                        || "(no session region there)".into(),
                                        |(name, at)| format!("session: {name} at {at:.3} s, off by {:+.3} s", lined.chart_start - at)
                                    )
                                );
                            }
                            if let Some(worst) = charted.worst() {
                                let _ = writeln!(report, "    sections line up within {worst:.3} s");
                            }
                            project = charted.project;
                        }
                        Err(why) => {
                            let _ = writeln!(report, "  chart: {} NOT laid: {why}", kf.display());
                        }
                    }
                }
            }
        }
        std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let file = folder.join(format!("{}.session", planned.folder));
        std::fs::write(&file, session_text::to_text(&project)).map_err(|why| format!("{}: {why}", file.display()))?;
        let _ = writeln!(report, "  written: {}", file.display());
    }
    for action in library {
        store.change_library(action).map_err(|why| format!("the library: {why}"))?;
    }
    // The setlist made again from the note: what was there before goes.
    if store.setlists().get(&id).is_some() {
        store.execute(SetlistAction::DeleteSetlist { setlist: id.clone() }).map_err(|why| format!("the setlist: {why}"))?;
    }
    for action in setlist {
        store.execute(action).map_err(|why| format!("the setlist: {why}"))?;
    }
    let _ = writeln!(report, "\nsetlist {} written in {}", id.0, setlists_root.display());
    for problem in store.problems() {
        let _ = writeln!(report, "  problem: {}:{}:{}: {}", problem.path, problem.line, problem.column, problem.why);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn the_command_takes_a_note_a_folder_an_id_and_charts() {
        let options = Options::parse(&args("vault/Setlists/set.md out --id set --charts")).unwrap();
        assert_eq!(options, Options { note: "vault/Setlists/set.md".into(), to: "out".into(), id: Some("set".into()), charts: true });
        assert_eq!(vault_of(&options.note), PathBuf::from("vault"));
    }

    #[test]
    fn the_command_refuses_what_it_doesnt_know_and_a_missing_folder() {
        assert!(Options::parse(&args("set.md")).is_err());
        assert!(Options::parse(&args("set.md out --loud")).unwrap_err().starts_with("--loud?"));
    }
}
