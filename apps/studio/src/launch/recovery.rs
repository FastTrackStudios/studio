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
                match keep(&song, &prefs, &text, stamp) {
                    Ok(()) => saved = Some(version),
                    Err(why) => tracing::warn!(%why,"could not keep recovery copy"),
                }
            }
        })
        .map(drop)
}

fn keep(song: &Path, prefs: &device_settings::RecoveryDefaults, text: &str, stamp: u128) -> io::Result<()> {
    let root = if prefs.folder.is_empty() {
        song.join("Backups")
    } else {
        PathBuf::from(&prefs.folder)
    };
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
    for old in ours.iter().rev().skip(prefs.copies as usize) {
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
        let prefs = device_settings::RecoveryDefaults {
            copies: 2,
            ..Default::default()
        };
        keep(&root, &prefs, "one", 1).unwrap();
        let dir = fs::read_dir(root.join("Backups")).unwrap().next().unwrap().unwrap().path();
        fs::write(dir.join("manual.session"), "keep").unwrap();
        keep(&root, &prefs, "two", 2).unwrap();
        keep(&root, &prefs, "three", 3).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        assert!(!dir.join(format!("Session recovery {:032}", 1)).exists());
        assert_eq!(fs::read_to_string(dir.join("manual.session")).unwrap(), "keep");
        fs::remove_dir_all(root).unwrap();
    }
}
