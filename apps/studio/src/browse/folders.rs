//! The folders a person keeps in the browser (Locations), and what's in all
//! of them as sounds: loops and one-shots, and MIDI. They're gone through on
//! a thread, once each time they change.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use dioxus::prelude::*;

/// How many files are listed of all the folders together, and how deep.
const MOST: usize = 20_000;
const DEEPEST: usize = 8;

/// The sounds' formats (MIDI is [`midi_file::is_midi`]'s to say).
const SOUNDS: [&str; 11] = ["wav", "wave", "bwf", "aif", "aiff", "flac", "mp3", "ogg", "m4a", "rf64", "w64"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    Loop,
    OneShot,
    Midi,
}

/// One file of them.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Found {
    pub path: PathBuf,
    pub what: What,
}

/// What `path` is, by its name and its folder's: a loop where either says
/// loop or it names a tempo; one sound where either says so, or neither says
/// anything.
fn what(path: &Path) -> Option<What> {
    if midi_file::is_midi(path) {
        return Some(What::Midi);
    }
    let end = path.extension()?.to_str()?.to_ascii_lowercase();
    if !SOUNDS.contains(&end.as_str()) {
        return None;
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let folder = path
        .parent()?
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let info = loop_info::LoopInfo::of_name(&name, 0.0);
    let says = |words: &[&str]| words.iter().any(|word| name.contains(word));
    let folder_says = |words: &[&str]| words.iter().any(|word| folder.contains(word));
    const ONE: [&str; 4] = ["one shot", "one-shot", "oneshot", "one_shot"];
    let is_loop = if info.one_shot || says(&ONE) {
        false
    } else {
        says(&["loop"]) || info.bpm.is_some() || (folder_says(&["loop"]) && !folder_says(&ONE))
    };
    Some(if is_loop { What::Loop } else { What::OneShot })
}

/// Every sound and MIDI file under `roots`, by name. A link isn't gone
/// through: it may come back to where it's in.
fn found(roots: &[PathBuf]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut open: Vec<(PathBuf, usize)> = roots.iter().rev().map(|root| (root.clone(), 0)).collect();
    while let Some((dir, deep)) = open.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() && deep < DEEPEST {
                open.push((path, deep + 1));
            } else if kind.is_file()
                && let Some(what) = what(&path)
            {
                out.push(Found { path, what });
                if out.len() >= MOST {
                    open.clear();
                    break;
                }
            }
        }
    }
    out.sort_by_cached_key(|found| found.path.file_name().map(|name| name.to_string_lossy().to_lowercase()));
    // The same folder kept twice, or one in another.
    let mut seen = std::collections::HashSet::new();
    out.retain(|found| seen.insert(found.path.clone()));
    out
}

/// The folders' sounds, as far as they're read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sounds {
    roots: Vec<PathBuf>,
    found: Rc<Vec<Found>>,
    /// They're being gone through.
    pub(crate) reading: bool,
}

/// What's in `roots`: as read last, and read again when they're others.
pub(super) fn sounds(mut kept: Signal<Sounds>, roots: Vec<PathBuf>) -> Rc<Vec<Found>> {
    if kept.peek().roots == roots {
        return Rc::clone(&kept.peek().found);
    }
    // Asked while something's drawn: written down after.
    spawn(async move {
        if kept.peek().roots == roots {
            return;
        }
        kept.set(Sounds {
            roots: roots.clone(),
            found: Rc::default(),
            reading: true,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let read = roots.clone();
        let started = std::thread::Builder::new()
            .name("browser-folders".into())
            .spawn(move || drop(tx.send(found(&read))));
        if started.is_err() {
            return;
        }
        loop {
            // Other folders since: theirs is the list to wait for.
            if kept.peek().roots != roots {
                return;
            }
            match rx.try_recv() {
                Ok(found) => {
                    kept.set(Sounds {
                        roots,
                        found: Rc::new(found),
                        reading: false,
                    });
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(40)).await,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
    });
    Rc::default()
}

/// The folders kept, a line each in `file`, in the order they were added.
pub(super) fn kept(file: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().filter(|line| !line.trim().is_empty()).map(PathBuf::from).collect()
}

/// `change` made to the folders kept in `file`.
///
/// # Errors
///
/// It couldn't be written.
pub(super) fn keep(file: &Path, change: impl FnOnce(&mut Vec<PathBuf>)) -> Result<(), String> {
    let mut folders = kept(file);
    change(&mut folders);
    let text: String = folders.iter().map(|folder| format!("{}\n", folder.display())).collect();
    file.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(file, text))
        .map_err(|why| format!("The browser's folders weren't kept: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folders_sounds_are_told_apart_by_what_they_say() {
        let root = tempfile::tempdir().unwrap();
        let at = |name: &str| root.path().join(name);
        for name in [
            "Drum Loops/Break 96bpm.wav",
            "Drum Loops/Ride.wav",
            "Kicks/Kick 01.wav",
            "Kicks/Kick One Shot 120bpm.wav",
            "Keys/Chords.mid",
            "Keys/Notes.txt",
            ".hidden/Snare.wav",
        ] {
            std::fs::create_dir_all(at(name).parent().unwrap()).unwrap();
            std::fs::write(at(name), "").unwrap();
        }
        // Kept twice over: listed once.
        let all = found(&[root.path().to_owned(), root.path().join("Kicks")]);
        let named: Vec<_> = all
            .iter()
            .map(|found| (found.path.file_name().unwrap().to_str().unwrap(), found.what))
            .collect();
        assert_eq!(
            named,
            [
                ("Break 96bpm.wav", What::Loop),
                ("Chords.mid", What::Midi),
                ("Kick 01.wav", What::OneShot),
                ("Kick One Shot 120bpm.wav", What::OneShot),
                ("Ride.wav", What::Loop),
            ]
        );
    }

    #[test]
    fn the_folders_are_kept_in_order_and_let_go() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("studio/locations");
        assert!(kept(&file).is_empty());
        for folder in ["/a", "/b"] {
            keep(&file, |all| all.push(folder.into())).unwrap();
        }
        assert_eq!(kept(&file), [PathBuf::from("/a"), "/b".into()]);
        keep(&file, |all| all.retain(|folder| folder != Path::new("/a"))).unwrap();
        assert_eq!(kept(&file), [PathBuf::from("/b")]);
    }
}
