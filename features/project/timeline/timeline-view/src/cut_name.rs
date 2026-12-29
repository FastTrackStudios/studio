//! A track's name in a row with no room for all of it: tracks beside each
//! other that begin alike keep the part that tells them apart ("Drum…left",
//! "Drum…right"), where cutting the end off would leave both "Drum sa…".

use mixer_view_model::Strip as Track;

/// About how wide a letter of a row's name is, px.
const LETTER: f64 = 6.4;
/// The most of a name's start kept before the part that differs, letters.
const START: usize = 4;

/// How much of each of `tracks`' names, in bytes, another in the same folder
/// begins with too: the one most like it, but for those named the same.
pub(crate) fn shared(tracks: &[Track]) -> Vec<usize> {
    let named = |i: usize| (tracks[i].parent_guid.as_deref(), tracks[i].name.as_str());
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    order.sort_unstable_by_key(|&i| named(i));
    let names: Vec<&[usize]> = order.chunk_by(|&a, &b| named(a) == named(b)).collect();
    let mut shared = vec![0; tracks.len()];
    // In order, the name most like another is beside it.
    for pair in names.windows(2) {
        let ((folder, name), (beside, other)) = (named(pair[0][0]), named(pair[1][0]));
        if folder != beside {
            continue;
        }
        let same = name.chars().zip(other.chars()).take_while(|(a, b)| a == b);
        let same: usize = same.map(|(letter, _)| letter.len_utf8()).sum();
        for &i in pair.iter().copied().flatten() {
            shared[i] = same.max(shared[i]);
        }
    }
    shared
}

/// `name` as a row with `room` px for it shows it, when cutting its end off
/// would leave it like the one that `shared` bytes of it are shared with.
pub(crate) fn cut(name: &str, shared: usize, room: f64) -> Option<String> {
    let room = (room / LETTER) as usize;
    let (alike, differs) = name.split_at(shared);
    if name.chars().count() <= room || alike.chars().count() + 1 < room || differs.is_empty() {
        return None;
    }
    let start = room.saturating_sub(4).min(START);
    // From the start of the word it differs in ("12", not "2"), with room.
    let word = &name[alike.trim_end_matches(char::is_alphanumeric).len()..];
    let whole_word = differs.starts_with(char::is_alphanumeric) && start + 1 + word.chars().count() <= room;
    let end = if whole_word { word } else { differs };
    Some(format!("{}…{}", name.chars().take(start).collect::<String>(), end.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room for eight letters, about what a low row in a folder has.
    const LOW: f64 = 8.5 * LETTER;

    /// How `names`, all in one folder, are cut there.
    fn cut_all(names: &[&str]) -> Vec<Option<String>> {
        let tracks: Vec<Track> = (0..).zip(names).map(|(i, name)| Track::new(track::TrackId(i), 0, *name)).collect();
        shared(&tracks)
            .into_iter()
            .zip(names)
            .map(|(shared, name)| cut(name, shared, LOW))
            .collect()
    }

    fn some(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[test]
    fn names_that_begin_alike_keep_the_part_that_differs() {
        assert_eq!(
            cut_all(&["Chœur backing Left", "Chœur backing Right"]),
            [some("Chœu…Left"), some("Chœu…Right")]
        );
        assert_eq!(cut_all(&["Guitar 12", "Guitar 13"]), [some("Guit…12"), some("Guit…13")]);
    }

    #[test]
    fn a_third_name_that_begins_a_little_alike_changes_nothing() {
        assert_eq!(
            cut_all(&["Drum samples left", "Drum room", "Drum samples right"]),
            [some("Drum…left"), None, some("Drum…right")]
        );
    }

    #[test]
    fn names_that_fit_differ_early_or_are_the_same_are_left_alone() {
        assert_eq!(cut_all(&["Kick In", "Kick Out"]), [None, None]);
        assert_eq!(cut_all(&["Overheads", "Overdubbed"]), [None, None]);
        assert_eq!(cut_all(&["Drum samples", "Drum samples"]), [None, None]);
        assert_eq!(cut_all(&["Drum samples", "Drum samples 2"]), [None, some("Drum…2")]);
    }

    #[test]
    fn tracks_in_other_folders_are_not_beside_it() {
        let mut tracks = [
            Track::new(track::TrackId(1), 0, "Drum samples left"),
            Track::new(track::TrackId(2), 1, "Drum samples right"),
        ];
        tracks[1].parent_guid = Some("folder".into());
        assert_eq!(shared(&tracks), [0, 0]);
    }
}
