//! The bundled show's reference audio, made small enough to ship in the
//! app (`scripts/bundle/ios.sh` with LIBRARY): each song's reference
//! tracks found by the engine's own rule (`reference_playback::reference_tracks`,
//! what reference mode plays), each source they play listed, and the
//! bundled copy's `.session` pointed at its proxy, `Proxies/<n>.m4a` in the
//! song's folder, which the script encodes (AAC, which the engine decodes).
//! Only the copy in the .app is written, never the show it came from.
//!
//!   library-proxies <library>
//!
//! prints one line per source, `<song folder>\t<source>\t<proxy>` (the
//! proxy relative to the song's folder), and rewrites each session.
//!
//! Later, Drive's synced proxies (docs/web.md) replace these files: the
//! sessions name them the same way.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use item::KindValue;
use project::ProjectState;

fn main() -> ExitCode {
    let Some(library) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: library-proxies <library>");
        return ExitCode::from(2);
    };
    let songs = library.join("Songs");
    let Ok(folders) = std::fs::read_dir(&songs) else {
        eprintln!("{} has no Songs folder", library.display());
        return ExitCode::FAILURE;
    };
    let mut folders: Vec<PathBuf> = folders
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    let mut failed = false;
    for folder in folders {
        match point(&folder) {
            Ok(proxies) => {
                for (source, proxy) in proxies {
                    println!("{}\t{source}\t{proxy}", folder.display());
                }
            }
            Err(why) => {
                eprintln!("{}: {why}", folder.display());
                failed = true;
            }
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

/// The song in `folder`: its reference sources and their proxies, the
/// session rewritten to play the proxies. None when it has no session.
fn point(folder: &Path) -> Result<BTreeMap<String, String>, String> {
    let Some(name) = folder.file_name().and_then(|name| name.to_str()) else {
        return Ok(BTreeMap::new());
    };
    let file = folder.join(format!("{name}.session"));
    if !file.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(&file).map_err(|why| why.to_string())?;
    // Read without its `light-show` line (a show in a file of its own);
    // the line stays in the text rewritten.
    let project = session_text::from_text(&session_text::light_show::chosen(&text).1).map_err(|why| why.to_string())?;
    let proxies = proxies_of(&project);
    let pointed = repoint(&text, &proxies);
    if pointed != text {
        std::fs::write(&file, pointed).map_err(|why| why.to_string())?;
    }
    Ok(proxies)
}

/// Each source an audio item on a reference track plays (its takes' too),
/// and the proxy it becomes: `Proxies/<n>.m4a`, numbered in source order.
fn proxies_of(project: &ProjectState) -> BTreeMap<String, String> {
    let reference = reference_playback::reference_tracks(project);
    let mut sources: Vec<String> = Vec::new();
    for item in project
        .items
        .all()
        .iter()
        .filter(|item| reference.contains(&item.track) && item.kind == "audio")
    {
        let datas = std::iter::once(&item.data).chain(item.takes.iter().map(|take| &take.data));
        for data in datas {
            if let Some(KindValue::Text(source)) = data.get("source")
                && !source.starts_with("Proxies/")
                && !sources.contains(source)
            {
                sources.push(source.clone());
            }
        }
    }
    sources
        .into_iter()
        .enumerate()
        .map(|(n, source)| (source, format!("Proxies/{}.m4a", n + 1)))
        .collect()
}

/// `text` with each `source "<source>"` of `proxies` naming its proxy.
fn repoint(text: &str, proxies: &BTreeMap<String, String>) -> String {
    let mut out = text.to_owned();
    for (source, proxy) in proxies {
        let was = format!("source {}", session_text::quoted(source));
        let now = format!("source {}", session_text::quoted(proxy));
        out = out.replace(&was, &now);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `Reference` folder holding the song's reference track (old
    /// Studio's tag), and a drum track: each one audio item.
    fn session() -> String {
        use project::ProjectAction;
        use track::{Track, TrackAction, TrackId};
        let mut project = ProjectState::default();
        let mut add = |action: ProjectAction| project.apply_mut(&action).unwrap();
        add(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(10), "Reference"),
        }));
        add(ProjectAction::Track(TrackAction::AddTrack {
            track: Track {
                parent: Some(TrackId(10)),
                ..Track::new(TrackId(2), "SONG REFERENCE Reference +G:REFERENCE")
            },
        }));
        add(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(3), "Drums"),
        }));
        for (id, track, at, source) in [
            (1, 2, 0.0, "/Volumes/x/Mix.wav"),
            (2, 2, 10.0, "/Volumes/x/Mix.wav"),
            (3, 3, 0.0, "/Volumes/x/Kick.wav"),
        ] {
            let mut item = item::Item::new(item::ItemId(id), TrackId(track), "audio", at, 5.0);
            item.data.insert("source".into(), KindValue::Text(source.into()));
            add(ProjectAction::Item(item::ItemAction::AddItem { item }));
        }
        session_text::to_text(&project)
    }

    #[test]
    fn only_the_references_sources_become_proxies_and_the_session_plays_them() {
        let text = session();
        let project = session_text::from_text(&text).expect("the session reads");
        let proxies = proxies_of(&project);
        assert_eq!(
            proxies.into_iter().collect::<Vec<_>>(),
            vec![("/Volumes/x/Mix.wav".to_owned(), "Proxies/1.m4a".to_owned())]
        );
        let pointed = repoint(&text, &proxies_of(&project));
        assert_eq!(pointed.matches("source \"Proxies/1.m4a\"").count(), 2);
        assert!(
            pointed.contains("/Volumes/x/Kick.wav"),
            "the drums aren't the reference: left as they were"
        );
        let again = session_text::from_text(&pointed).expect("the rewritten session reads");
        assert!(proxies_of(&again).is_empty(), "pointed already: nothing more to do");
    }

    /// A song that plays its light show from its own file names it on a
    /// `light-show` line: its reference still found and pointed, the line kept.
    #[test]
    fn a_song_naming_its_light_show_is_pointed_and_keeps_naming_it() {
        let song = std::env::temp_dir()
            .join(format!("library-proxies-{}", std::process::id()))
            .join("Fire");
        std::fs::create_dir_all(&song).expect("made");
        let file = song.join("Fire.session");
        std::fs::write(&file, session_text::light_show::choosing(&session(), "Recital 2026")).expect("written");
        let proxies = point(&song).expect("the session reads");
        assert_eq!(proxies.len(), 1, "the reference's source");
        let pointed = std::fs::read_to_string(&file).expect("read");
        assert!(pointed.contains("source \"Proxies/1.m4a\""));
        assert_eq!(
            session_text::light_show::chosen(&pointed).0.as_deref(),
            Some("Recital 2026"),
            "still names its show"
        );
        let _ = std::fs::remove_dir_all(song.parent().expect("its folder"));
    }
}
