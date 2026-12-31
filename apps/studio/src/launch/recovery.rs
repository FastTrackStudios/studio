//! Timed recovery copies are independent of explicit saves and history.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use studio_engine::Engine;
use sync::SharedDocument as _;

pub(super) fn watch(engine: &Arc<Engine>) -> io::Result<()> {
    let weak = Arc::downgrade(engine);
    std::thread::Builder::new()
        .name("session recovery".into())
        .spawn(move || {
            let mut previous = None;
            let mut last = Instant::now();
            let mut saved = None;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                let Some(engine) = weak.upgrade() else { break };
                let prefs = engine.device_settings().recovery;
                let key = (engine.session_document(), prefs.clone());
                if previous.as_ref() != Some(&key) {
                    engine.limit_undo(prefs.undo as usize);
                    previous = Some(key);
                    last = Instant::now();
                    saved = None;
                }
                if prefs.minutes == 0 || last.elapsed() < Duration::from_secs(u64::from(prefs.minutes) * 60) {
                    continue;
                }
                // A song of a show plays: once it has stopped.
                if engine.writes_wait() {
                    continue;
                }
                let Some(song) = engine.session_folder() else { continue };
                let id = engine.session_document();
                let version = engine.shared().version();
                if saved.as_ref() == Some(&version) {
                    continue;
                }
                let state = engine.recovery_state();
                if engine.session_document() != id || engine.session_folder().as_ref() != Some(&song) {
                    continue;
                }
                last = Instant::now();
                let text = session_text::to_text(&state);
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
                let kept = root(&song, &prefs, &local).and_then(|root| keep(&root, &song, prefs.copies as usize, &text, stamp));
                match kept {
                    Ok(()) => saved = Some(version),
                    Err(why) => tracing::warn!(%why,"could not keep recovery copy"),
                }
            }
        })
        .map(drop)
}

/// This computer's own folder for what can't be kept with the song.
pub(super) fn local() -> io::Result<PathBuf> {
    dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .map(|state| state.join("Session/Recovery"))
        .ok_or_else(|| io::Error::other("no local state folder"))
}

/// Where `song`'s copies are kept: the chosen folder, or the song's own. In
/// the `local` one while that's not there: made again where its drive was, it
/// would be out of sight once the drive is back.
fn root(song: &Path, prefs: &device_settings::RecoveryDefaults, local: &dyn Fn() -> io::Result<PathBuf>) -> io::Result<PathBuf> {
    let (root, is_there) = if prefs.folder.is_empty() {
        (song.join("Backups"), launcher_home::drive::is_here(song))
    } else {
        let chosen = PathBuf::from(&prefs.folder);
        let is_there = launcher_home::drive::make_for_files(&chosen).is_ok();
        (chosen, is_there)
    };
    if is_there { Ok(root) } else { local() }
}

/// Keep `text` in `root`, among the last `copies` of `song`.
fn keep(root: &Path, song: &Path, copies: usize, text: &str, stamp: u128) -> io::Result<()> {
    let name = song.file_name().unwrap_or_default().to_string_lossy();
    let mut hash = 0xcbf29ce484222325u64;
    for b in song.as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3);
    }
    let dir = root.join(format!("{name} {hash:016x}"));
    fs::create_dir_all(&dir)?;
    let title = format!("Session recovery {stamp:032}");
    let copy = dir.join(&title);
    fs::create_dir(&copy)?;
    let target = copy.join(format!("{title}.session"));
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(target).map_err(|e| e.error)?;
    let mut ours: Vec<_> = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_dir())
                && e.file_name()
                    .to_str()
                    .and_then(|s| s.strip_prefix("Session recovery "))
                    .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|e| e.path())
        .collect();
    ours.sort();
    for old in ours.iter().rev().skip(copies) {
        let Some(title) = old.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let file = old.join(format!("{title}.session"));
        // Opening a recovery as a song creates its own history. Keep such copies.
        if file.is_file() && fs::read_dir(old)?.count() == 1 {
            fs::remove_file(file)?;
            fs::remove_dir(old)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_rotates_only_its_own_copies() {
        let root = std::env::temp_dir().join(format!(
            "session-recovery-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        let backups = root.join("Backups");
        let keep = |text, stamp| keep(&backups, &root, 2, text, stamp).unwrap();
        keep("one", 1);
        let dir = fs::read_dir(&backups).unwrap().next().unwrap().unwrap().path();
        fs::write(dir.join("manual.session"), "keep").unwrap();
        keep("two", 2);
        keep("three", 3);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        assert!(!dir.join(format!("Session recovery {:032}", 1)).exists());
        assert_eq!(fs::read_to_string(dir.join("manual.session")).unwrap(), "keep");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn copies_are_kept_on_this_computer_while_the_songs_folder_is_gone() {
        let here = tempfile::tempdir().unwrap();
        let (song, state) = (here.path().join("River"), here.path().join("State"));
        let local = || Ok(state.clone());
        let mut prefs = device_settings::RecoveryDefaults::default();
        assert_eq!(root(&song, &prefs, &local).unwrap(), state, "its folder isn't there");
        assert!(!song.exists(), "and isn't made again");
        fs::create_dir(&song).unwrap();
        assert_eq!(root(&song, &prefs, &local).unwrap(), song.join("Backups"));

        prefs.folder = here.path().join("Copies").display().to_string();
        assert_eq!(root(&song, &prefs, &local).unwrap(), here.path().join("Copies"));
        let gone = "/mnt/A drive that never was/Copies";
        prefs.folder = gone.to_owned();
        assert_eq!(root(&song, &prefs, &local).unwrap(), state);
        assert!(!Path::new(gone).exists());
    }
}
