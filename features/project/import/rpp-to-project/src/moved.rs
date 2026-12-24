//! Media a project names by a path that's gone, because its folder was
//! moved or copied to another disk or computer: found again beside the
//! project, by the longest end of the path that's there.
//!
//! An album's songs use each other's takes: `/old/album/Song B/Media/x.wav`
//! in `/new/album/Song A` is `../Song B/Media/x.wav`. The longest end comes
//! first, so a file of the same name in the song's own `Media` isn't taken
//! for it.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use rpp::ReaperProject;

/// How far above the project's folder media is looked for: the album's
/// folder, and the one that holds the albums.
const ABOVE: usize = 3;

/// Give every source of `file` whose absolute path isn't `here` the path
/// it has now, if it's found from `folder` (the project's). The files that
/// were: the path each had, and its path now.
pub fn find_moved_media(file: &mut ReaperProject, folder: &Path, here: &dyn Fn(&Path) -> bool) -> BTreeMap<String, String> {
    let items = file.tracks.iter_mut().flat_map(|track| &mut track.items).chain(&mut file.items);
    let mut sources: Vec<&mut String> = items
        .flat_map(|item| &mut item.takes)
        .filter_map(|take| take.source.as_mut())
        .map(|source| &mut source.file_path)
        .collect();
    let named: BTreeSet<String> = sources.iter().map(|source| (**source).clone()).collect();
    let now: BTreeMap<&String, Moved> = named
        .iter()
        .filter_map(|named| Some((named, moved(named, folder, here)?)))
        .collect();
    // By a name every song has (`Media/Kick.wav`), one file isn't two
    // sources': it's left for whichever says it's theirs.
    let anothers = |from: &String, to: &str| {
        named
            .iter()
            .any(|other| other != from && now.get(other).map_or(folder.join(other) == folder.join(to), |moved| moved.to == to))
    };
    let found: BTreeMap<String, String> = now
        .iter()
        .filter(|(from, moved)| moved.surely || !anothers(from, &moved.to))
        .map(|(from, moved)| ((*from).clone(), moved.to.clone()))
        .collect();
    for source in &mut sources {
        if let Some(to) = found.get(source.as_str()) {
            (*source).clone_from(to);
        }
    }
    found
}

/// Where a file is now, and whether the folder it was named in says so (a
/// song's, not the `Media` each has).
struct Moved {
    to: String,
    surely: bool,
}

/// Where `named` is now; none when it's relative, still there, or nowhere.
/// A file in the project's folder is given relative to it.
fn moved(named: &str, folder: &Path, here: &dyn Fn(&Path) -> bool) -> Option<Moved> {
    let windows = named.as_bytes().get(1) == Some(&b':');
    if !(named.starts_with('/') || windows || named.starts_with("\\\\")) || here(Path::new(named)) {
        return None;
    }
    let parts: Vec<&str> = named.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let bases: Vec<&Path> = folder.ancestors().take(ABOVE).filter(|base| !base.as_os_str().is_empty()).collect();
    let ends = (1..parts.len()).map(|from| parts[from..].iter().collect::<PathBuf>());
    // By its name alone it's looked for only in the project's own folder.
    let beside = ends.flat_map(|end| {
        let bases = if end.components().count() == 1 {
            &bases[..bases.len().min(1)]
        } else {
            &bases[..]
        };
        let folders = end.parent().into_iter().flat_map(Path::components);
        let surely = folders
            .map(|folder| folder.as_os_str().to_string_lossy())
            .any(|folder| !media_finding::is_every_songs(&folder));
        bases.iter().map(|base| (base.join(&end), surely)).collect::<Vec<_>>()
    });
    let own = parts.last().map(|name| (folder.join("Media").join(name), false));
    let (at, surely) = beside.chain(own).find(|(path, _)| here(path))?;
    let to = at.strip_prefix(folder).unwrap_or(&at).to_string_lossy().into_owned();
    Some(Moved { to, surely })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(named: &str, there: &[&str]) -> Option<String> {
        moved(named, Path::new("/new/album/Song A"), &|path| {
            there.iter().any(|file| Path::new(file) == path)
        })
        .map(|moved| moved.to)
    }

    /// Both named only by a `Media` this song has too.
    #[test]
    fn another_song_s_take_that_is_not_here_is_not_this_song_s_of_the_same_name() {
        let project = |sources: &[&str]| {
            let items: String = sources
                .iter()
                .map(|file| {
                    format!("    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE WAVE\n        FILE \"{file}\"\n      >\n    >\n")
                })
                .collect();
            rpp::parse_project_text(&format!("<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Kick\n{items}  >\n>\n")).expect("it parses")
        };
        let folder = Path::new("/new/album/Song A");
        let here = |path: &Path| path == Path::new("/new/album/Song A/Media/x.wav");
        let theirs = "/old/album/Song B/Media/x.wav";
        for own in ["/old/album/Song A/Media/x.wav", "Media/x.wav"] {
            let found = find_moved_media(&mut project(&[own, theirs]), folder, &here);
            assert!(!found.contains_key(theirs), "{own}: {found:?}");
            assert_eq!(found.contains_key(own), own.starts_with('/'));
        }
        // Nobody else's: the song's own folder was renamed.
        assert_eq!(find_moved_media(&mut project(&[theirs]), folder, &here).len(), 1);
    }

    #[test]
    fn another_song_s_take_is_found_beside_this_one_before_the_same_name_here() {
        let there = ["/new/album/Song A/Media/x.wav", "/new/album/Song B/Media/x.wav"];
        assert_eq!(
            found("/old/album/Song B/Media/x.wav", &there).as_deref(),
            Some("/new/album/Song B/Media/x.wav")
        );
        assert_eq!(
            found("C:\\old\\Song B\\Media\\x.wav", &there).as_deref(),
            Some("/new/album/Song B/Media/x.wav")
        );
    }

    #[test]
    fn a_file_of_the_song_s_own_is_named_from_its_folder() {
        assert_eq!(
            found("/old/Song A/Media/x.wav", &["/new/album/Song A/Media/x.wav"]).as_deref(),
            Some("Media/x.wav")
        );
        assert_eq!(
            found("/old/recordings/x.wav", &["/new/album/Song A/Media/x.wav"]).as_deref(),
            Some("Media/x.wav")
        );
    }

    #[test]
    fn what_is_there_or_relative_or_nowhere_is_left_as_it_is() {
        assert_eq!(found("/old/x.wav", &["/old/x.wav", "/new/album/Song A/Media/x.wav"]), None);
        assert_eq!(found("Media/x.wav", &["/new/album/Song A/Media/x.wav"]), None);
        assert_eq!(found("/old/x.wav", &["/new/x.wav"]), None, "a bare name far away isn't it");
    }
}
