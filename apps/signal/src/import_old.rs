//! `signal import-old <old-rig-dir> <signal-home> [--library <songs> <setlists>]`:
//! old Signal's rig (`~/.config/signal/rig`) written into a Signal home,
//! through `old-signal-import`. Reads the old folder only; in the home,
//! every file it would change is copied first to
//! `import-backups/<unix seconds>/`, and a file already as the import
//! would write it is left alone, so a second run changes nothing.
//!
//! What goes where (Signal's home, as `signal-performance-store` lays it out):
//! - `profiles/<name>.json`: each old profile, its songs' own patches in a
//!   stack per song;
//! - `presets/modules/<module>/<preset> · <snapshot>.json`: every module
//!   preset's snapshots (Time, Delay, Reverb, Drive, Amp…), every Core's
//!   (`Core`) and every tone (`Tone`), the blocks each sets;
//! - `presets/blocks/<kind>/<name>.json`: the block presets, the amps' and
//!   pedals' levels as `nam` presets;
//! - `captures/<amp or pedal>/<file>`: every capture and cab IR named;
//! - `cues.json`: each song's parts and their patches, merged in, never
//!   over an entry made by hand;
//! - `library/{Songs,Setlists}` (or `--library`): the songs and setlists,
//!   a library of Signal's own: never the show's;
//! - `imported/old-signal/`: the report, the controller, the cues written.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use old_signal_import::{Imported, OldRig, Report};
use setlist::{SetlistAction, SetlistStore};
use signal_cues::CueSheet;

/// Where the import keeps what it wrote and what it couldn't.
const KEPT: &str = "imported/old-signal";

/// `signal import-old`'s arguments.
struct Args {
    old: PathBuf,
    home: PathBuf,
    songs: PathBuf,
    setlists: PathBuf,
}

fn args(args: &[String]) -> Result<Args, String> {
    let usage = || "signal import-old <old-rig-dir> <signal-home> [--library <songs> <setlists>]".to_owned();
    let [old, home, rest @ ..] = args else { return Err(usage()) };
    let home = PathBuf::from(home);
    let (songs, setlists) = match rest {
        [] => (home.join("library/Songs"), home.join("library/Setlists")),
        [flag, songs, setlists] if flag == "--library" => (PathBuf::from(songs), PathBuf::from(setlists)),
        _ => return Err(usage()),
    };
    Ok(Args {
        old: PathBuf::from(old),
        home,
        songs,
        setlists,
    })
}

/// Runs the import; the summary on stdout, the full report in the home.
pub fn run(raw: &[String]) -> std::process::ExitCode {
    let args = match args(raw) {
        Ok(args) => args,
        Err(why) => {
            eprintln!("{why}");
            return std::process::ExitCode::from(2);
        }
    };
    match import(&args) {
        Ok(summary) => {
            println!("{summary}");
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("signal import-old: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The old rig folder's text files.
fn read_old(dir: &Path) -> Result<OldRig, String> {
    let mut files = BTreeMap::new();
    let mut read = |rel: String, path: PathBuf| -> Result<(), String> {
        let text = std::fs::read_to_string(&path).map_err(|why| format!("{}: {why}", path.display()))?;
        files.insert(rel, text);
        Ok(())
    };
    for entry in std::fs::read_dir(dir).map_err(|why| format!("{}: {why}", dir.display()))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".styx") && entry.path().is_file() {
            read(name, entry.path())?;
        }
    }
    let profiles = dir.join("profiles");
    for entry in std::fs::read_dir(&profiles).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".styx") || name == ".default" {
            read(format!("profiles/{name}"), entry.path())?;
        }
    }
    if files.is_empty() {
        return Err(format!("{}: no old Signal files here", dir.display()));
    }
    Ok(OldRig { files })
}

/// Writes into a Signal home, keeping a copy of each file it changes.
struct Writer {
    home: PathBuf,
    backups: PathBuf,
    written: usize,
    unchanged: usize,
    backed_up: usize,
}

impl Writer {
    fn new(home: &Path) -> Writer {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        Writer {
            home: home.to_owned(),
            backups: home.join("import-backups").join(seconds.to_string()),
            written: 0,
            unchanged: 0,
            backed_up: 0,
        }
    }

    /// A copy of `path` (anywhere) in the backups, kept under its path from
    /// the home (or its full path, outside it).
    fn back_up(&mut self, path: &Path) -> Result<(), String> {
        let rel = path
            .strip_prefix(&self.home)
            .map_or_else(|_| path.strip_prefix("/").unwrap_or(path).to_owned(), Path::to_owned);
        let to = self.backups.join(rel);
        if to.exists() {
            return Ok(());
        }
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        }
        std::fs::copy(path, &to).map_err(|why| format!("backing up {}: {why}", path.display()))?;
        self.backed_up += 1;
        Ok(())
    }

    /// `bytes` at `rel` under the home: unchanged when it's already that,
    /// else the old file backed up and the new written atomically.
    fn write(&mut self, rel: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.home.join(rel);
        match std::fs::read(&path) {
            Ok(now) if now == bytes => {
                self.unchanged += 1;
                return Ok(());
            }
            Ok(_) => self.back_up(&path)?,
            Err(_) => {}
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        }
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        std::fs::write(&tmp, bytes).map_err(|why| format!("{}: {why}", path.display()))?;
        std::fs::rename(&tmp, &path).map_err(|why| format!("{}: {why}", path.display()))?;
        self.written += 1;
        Ok(())
    }

    fn json(&mut self, rel: &str, value: &impl serde::Serialize) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|why| why.to_string())?;
        self.write(rel, &bytes)
    }
}

/// Where an old capture path is on this machine.
fn old_file(old_dir: &Path, path: &str) -> Option<PathBuf> {
    let file = path.rsplit('/').next().unwrap_or(path);
    let absolute = path.starts_with('/');
    let candidates = [
        (!absolute).then(|| old_dir.join(path)),
        path.split_once("/.config/signal/rig/").map(|(_, rest)| old_dir.join(rest)),
        absolute.then(|| PathBuf::from(path)),
        Some(old_dir.join("models").join(file)),
    ];
    candidates.into_iter().flatten().find(|p| p.is_file())
}

fn import(args: &Args) -> Result<String, String> {
    let old = read_old(&args.old)?;
    let captures = args.home.join("captures");
    let Imported {
        profiles,
        presets,
        module_presets,
        captures: wanted,
        songs,
        setlists,
        cues,
        controller,
        mut report,
    } = old_signal_import::import(&old, &captures.display().to_string()).map_err(|why| why.to_string())?;
    let mut w = Writer::new(&args.home);
    for profile in &profiles {
        if let Err(why) = profile.validate() {
            // The rest of the old rigs are worth having.
            report.add(
                format!("profile {}", profile.name),
                why.to_string(),
                "not a rig that opens: left out",
            );
            continue;
        }
        let name = old_signal_import::convert::folder_name(&profile.name);
        let named = signal_performance::Profile {
            name: name.clone(),
            ..profile.clone()
        };
        w.json(&format!("profiles/{name}.json"), &named)?;
    }
    for p in &presets {
        w.json(&format!("presets/blocks/{}/{}.json", p.kind, p.name), &p.preset)?;
    }
    for p in &module_presets {
        w.json(&format!("presets/modules/{}/{}.json", p.module, p.name), &p.preset)?;
    }
    let (mut copied, mut missing) = (0, 0);
    for c in &wanted {
        let to = captures.join(&c.folder).join(&c.file);
        let Some(from) = old_file(&args.old, &c.old) else {
            if !to.is_file() {
                missing += 1;
                report.add(
                    format!("capture {}/{}", c.folder, c.file),
                    format!("{:?}", c.old),
                    "not found on this machine: not copied (the patches that play it pass the guitar through until it is there)",
                );
            }
            continue;
        };
        let same_size = matches!((std::fs::metadata(&from), std::fs::metadata(&to)), (Ok(a), Ok(b)) if a.len() == b.len());
        if same_size {
            continue;
        }
        if to.exists() {
            w.back_up(&to)?;
        }
        std::fs::create_dir_all(to.parent().unwrap_or(&captures)).map_err(|why| why.to_string())?;
        std::fs::copy(&from, &to).map_err(|why| format!("{} → {}: {why}", from.display(), to.display()))?;
        copied += 1;
    }
    let (sets_written, sets_kept) = library(&args.songs, &args.setlists, &songs, &setlists, &mut w)?;
    // The cue sheet: merged, never over a song's cues made by hand.
    let sheet_path = args.home.join(signal_assembly::CUE_SHEET);
    let existing = match std::fs::read_to_string(&sheet_path) {
        Ok(text) => {
            CueSheet::parse(&text).map_err(|why| format!("{}: {why}; fix it or move it aside, then run again", sheet_path.display()))?
        }
        Err(_) => CueSheet::default(),
    };
    let previous = std::fs::read_to_string(args.home.join(KEPT).join("cues.json"))
        .ok()
        .and_then(|t| CueSheet::parse(&t).ok());
    let (merged, kept) = old_signal_import::merge_cues(&existing, previous.as_ref(), &cues);
    for title in &kept {
        report.add(
            format!("cues.json · {title}"),
            "the imported cues",
            "the cue sheet already has this song's cues, set by hand: kept as they are",
        );
    }
    w.json(signal_assembly::CUE_SHEET, &merged)?;
    w.json(&format!("{KEPT}/cues.json"), &cues)?;
    w.json(&format!("{KEPT}/controller.json"), &controller)?;
    w.json(&format!("{KEPT}/report.json"), &report)?;
    w.write(&format!("{KEPT}/report.md"), report.text().as_bytes())?;
    Ok(summary(
        &profiles,
        args,
        presets.len() + module_presets.len(),
        wanted.len(),
        copied,
        missing,
        songs.len(),
        sets_written,
        sets_kept,
        cues.songs.len(),
        &report,
        &w,
    ))
}

#[allow(clippy::too_many_arguments)]
fn summary(
    profiles: &[signal_performance::Profile],
    args: &Args,
    presets: usize,
    captures: usize,
    copied: usize,
    missing: usize,
    songs: usize,
    sets: usize,
    sets_same: usize,
    cued: usize,
    report: &Report,
    w: &Writer,
) -> String {
    let mut out = String::new();
    for p in profiles {
        let patches: usize = p.stacks.iter().map(|s| s.patches.len()).sum();
        out.push_str(&format!("profile {:?}: {} stacks, {patches} patches\n", p.name, p.stacks.len()));
    }
    out.push_str(&format!(
        "{presets} block and module presets; {captures} captures named ({copied} copied, {missing} not found)\n"
    ));
    out.push_str(&format!(
        "{songs} songs and {} setlists in {} ({sets_same} already as imported)\n",
        sets + sets_same,
        args.setlists.display()
    ));
    out.push_str(&format!("{cued} songs cued in cues.json\n"));
    out.push_str(&format!(
        "{} files written, {} unchanged, {} backed up to {}\n",
        w.written,
        w.unchanged,
        w.backed_up,
        w.backups.display()
    ));
    out.push_str(&format!(
        "{} things with no equivalent: {}\n",
        report.unmapped.len(),
        args.home.join(KEPT).join("report.md").display()
    ));
    out.push_str("The same presets ship as Signal's factory library (docs/signal/factory.md); what is imported here wins over them.\n");
    out
}

/// The songs and setlists into the library folders, through the folder
/// store (the files Studio and Signal read). A setlist already as the
/// import would make it is left; one that differs is backed up, removed
/// and made again.
fn library(
    songs_dir: &Path,
    sets_dir: &Path,
    songs: &[song::Song],
    sets: &[setlist::Setlist],
    w: &mut Writer,
) -> Result<(usize, usize), String> {
    std::fs::create_dir_all(songs_dir).map_err(|why| format!("{}: {why}", songs_dir.display()))?;
    std::fs::create_dir_all(sets_dir).map_err(|why| format!("{}: {why}", sets_dir.display()))?;
    let store = signal_assembly::setlist_store(songs_dir, sets_dir);
    let library = store.library();
    for s in songs {
        let same = library.get(&s.id).is_some_and(|now| &now.song == s);
        if same {
            continue;
        }
        let folder = song::RelativePath::new(&old_signal_import::convert::folder_name(&s.title)).ok();
        store
            .change_library(song::LibraryAction::PutSong { song: s.clone(), folder })
            .map_err(|why| format!("song {}: {why}", s.title))?;
    }
    let (mut written, mut same) = (0, 0);
    let now = store.setlists();
    for set in sets {
        if let Some(old) = now.get(&set.id) {
            let pieces = |s: &setlist::Setlist| s.entries.iter().map(|e| e.piece.clone()).collect::<Vec<_>>();
            if old.name == set.name && old.details == set.details && pieces(old) == pieces(set) {
                same += 1;
                continue;
            }
            for file in setlist_files(sets_dir) {
                w.back_up(&file)?;
            }
            store
                .execute(SetlistAction::DeleteSetlist { setlist: set.id.clone() })
                .map_err(|why| format!("setlist {}: {why}", set.name))?;
        }
        store
            .execute(SetlistAction::CreateSetlist {
                id: set.id.clone(),
                name: set.name.clone(),
                details: set.details.clone(),
            })
            .map_err(|why| format!("setlist {}: {why}", set.name))?;
        for e in &set.entries {
            store
                .execute(SetlistAction::AddEntry {
                    setlist: set.id.clone(),
                    piece: e.piece.clone(),
                    at: None,
                })
                .map_err(|why| format!("setlist {}: {why}", set.name))?;
        }
        written += 1;
    }
    Ok((written, same))
}

fn setlist_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "setlist") {
                out.push(path);
            }
        }
    }
    out
}

/// The token a factory file names the captures folder by; installing it
/// puts the home's captures folder in its place (`crate::factory`).
pub const CAPTURES_TOKEN: &str = "{captures}";

/// `signal factory-build <old-rig-dir> <factory-dir>`: the old rig's
/// presets (block and module, Cores and tones) and its Worship profile as
/// Signal's factory library, their captures named under
/// [`CAPTURES_TOKEN`] (no machine's paths, no songs, sets or report). A
/// file already as it would be is left alone.
pub fn factory_build(raw: &[String]) -> std::process::ExitCode {
    let [old, out] = raw else {
        eprintln!("signal factory-build <old-rig-dir> <factory-dir>");
        return std::process::ExitCode::from(2);
    };
    match build_factory(Path::new(old), Path::new(out)) {
        Ok(summary) => {
            println!("{summary}");
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("signal factory-build: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The profiles the factory ships.
const FACTORY_PROFILES: [&str; 1] = ["Worship"];

fn build_factory(old: &Path, out: &Path) -> Result<String, String> {
    let old = read_old(old)?;
    let imported = old_signal_import::import(&old, CAPTURES_TOKEN).map_err(|why| why.to_string())?;
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let mut w = Writer {
        home: out.to_owned(),
        backups: std::env::temp_dir().join("signal-factory-backups").join(seconds.to_string()),
        written: 0,
        unchanged: 0,
        backed_up: 0,
    };
    for profile in imported.profiles.iter().filter(|p| FACTORY_PROFILES.contains(&p.name.as_str())) {
        profile.validate().map_err(|why| format!("profile {}: {why}", profile.name))?;
        w.json(&format!("profiles/{}.json", profile.name), profile)?;
    }
    for p in &imported.presets {
        w.json(&format!("presets/blocks/{}/{}.json", p.kind, p.name), &p.preset)?;
    }
    for p in &imported.module_presets {
        w.json(&format!("presets/modules/{}/{}.json", p.module, p.name), &p.preset)?;
    }
    Ok(format!(
        "factory: {} block presets, {} module presets, profiles {FACTORY_PROFILES:?}; {} files written, {} unchanged",
        imported.presets.len(),
        imported.module_presets.len(),
        w.written,
        w.unchanged
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library's fixture: a trimmed real old rig folder.
    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../features/signal/performance/old-signal-import/tests/fixtures/rig")
    }

    #[test]
    fn an_import_writes_the_home_once_and_a_second_changes_nothing() {
        let home = tempfile::tempdir().expect("a home");
        let args = Args {
            old: fixture(),
            home: home.path().to_owned(),
            songs: home.path().join("library/Songs"),
            setlists: home.path().join("library/Setlists"),
        };
        // A song cued by hand before the import.
        std::fs::write(
            home.path().join("cues.json"),
            r#"{"pedal":"AIRSTEP","songs":{"Hey!":[{"section":"Intro","patch":"clean"}]}}"#,
        )
        .expect("cues");
        let first = import(&args).expect("the import");
        assert!(first.contains("profile \"Worship\": 7 stacks"), "{first}");
        let profile = signal_performance::Profile::validate(
            &serde_json::from_slice(&std::fs::read(home.path().join("profiles/Worship.json")).expect("the profile")).expect("a profile"),
        );
        assert!(profile.is_ok());
        assert!(home.path().join("presets/blocks/comp/Live Glue.json").is_file());
        let time: signal_performance::presets::ModulePreset =
            serde_json::from_slice(&std::fs::read(home.path().join("presets/modules/Time/Ambience · Hall.json")).expect("a Time preset"))
                .expect("a module preset");
        assert!(time.blocks.iter().any(|b| b.id == "verb" && !b.bypass));
        assert!(home.path().join("library/Setlists/Recital.setlist").is_file());
        let cues = CueSheet::parse(&std::fs::read_to_string(home.path().join("cues.json")).expect("cues")).expect("a sheet");
        assert_eq!(cues.cues("Hey!")[0].patch, "clean", "a song cued by hand is kept");
        assert!(!cues.cues("WASHED").is_empty());
        let second = import(&args).expect("again");
        assert!(second.contains("\n0 files written, "), "{second}");
        assert!(second.contains("(2 already as imported)"), "{second}");
    }
}
