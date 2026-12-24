//! Media a project names by a path that's gone, because its folder was
//! moved or copied to another disk or computer: found again beside the
//! project, by the longest end of the path that's there.
//!
//! An album's songs use each other's takes: `/old/album/Song B/Media/x.wav`
//! in `/new/album/Song A` is `../Song B/Media/x.wav`. The longest end comes
//! first, so a file of the same name in the song's own `Media` isn't taken
//! for it.

use std::{
    collections::BTreeMap,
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
    let mut found = BTreeMap::new();
    let items = file.tracks.iter_mut().flat_map(|track| &mut track.items).chain(&mut file.items);
    for source in items.flat_map(|item| &mut item.takes).filter_map(|take| take.source.as_mut()) {
        if let Some(now) = moved(&source.file_path, folder, here) {
            let named = std::mem::replace(&mut source.file_path, now.clone());
            found.insert(named, now);
        }
    }
    found
}

/// Where `named` is now; none when it's relative, still there, or nowhere.
/// A file in the project's folder is given relative to it.
fn moved(named: &str, folder: &Path, here: &dyn Fn(&Path) -> bool) -> Option<String> {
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
        bases.iter().map(|base| base.join(&end)).collect::<Vec<_>>()
    });
    let own = parts.last().map(|name| folder.join("Media").join(name));
    let at = beside.chain(own).find(|path| here(path))?;
    Some(at.strip_prefix(folder).unwrap_or(&at).to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(named: &str, there: &[&str]) -> Option<String> {
        moved(named, Path::new("/new/album/Song A"), &|path| {
            there.iter().any(|file| Path::new(file) == path)
        })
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
