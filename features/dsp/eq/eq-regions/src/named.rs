//! What a track is, by what it's called.

/// The one of `kinds` (each with the names its tracks go by) that a track is
/// of. `tracks` is its own name, then its folders' from the inside out: `In`
/// is a kick's in `Kick/Sum/In`.
///
/// Words are compared, in capitals or not, each as it is or as a plural. The
/// longest name they have in common wins: a `sub bass` is a bass, a `bass
/// drum` a kick. A name of two letters counts only when none says it in full:
/// `BD 1` is a breakdown among the vocals, and a bass drum among the drums.
#[must_use]
pub fn nearest<'n, 't, K>(
    kinds: impl IntoIterator<Item = (K, &'n [String])> + Clone,
    tracks: impl IntoIterator<Item = &'t str>,
) -> Option<K> {
    let tracks: Vec<Vec<String>> = tracks.into_iter().map(words).collect();
    [false, true]
        .into_iter()
        .find_map(|short| tracks.iter().find_map(|track| called(kinds.clone(), track, short)))
}

/// The one a track of these words is of, by the name it has the most of in
/// common. `short` asks the names of two letters, and otherwise the others.
fn called<'n, K>(kinds: impl IntoIterator<Item = (K, &'n [String])>, track: &[String], short: bool) -> Option<K> {
    let mut best: Option<((usize, usize), K)> = None;
    for (kind, names) in kinds {
        let sizes = names.iter().map(|name| words(name)).filter(|name| has(track, name)).map(|name| {
            let letters = name.iter().map(|word| word.chars().count()).sum::<usize>();
            (name.len(), letters)
        });
        let size = sizes.filter(|(_, letters)| (*letters <= 2) == short).max();
        if let Some(size) = size
            && best.as_ref().is_none_or(|(most, _)| size > *most)
        {
            best = Some((size, kind));
        }
    }
    best.map(|(_, kind)| kind)
}

/// A name's words in small letters: `KickIn_2` is `kick`, `in` and `2`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut before: Option<char> = None;
    for c in name.chars() {
        if c.is_alphanumeric() {
            let goes_on = before.is_some_and(|b| b.is_numeric() == c.is_numeric() && !(b.is_lowercase() && c.is_uppercase()));
            if !goes_on {
                words.push(String::new());
            }
            words.last_mut().expect("one was just begun").extend(c.to_lowercase());
        }
        before = c.is_alphanumeric().then_some(c);
    }
    words
}

/// Whether `track` has the words of `name`, one after the other, each as it
/// is or as a plural.
fn has(track: &[String], name: &[String]) -> bool {
    let same = |(is, wanted): (&String, &String)| is == wanted || is.strip_suffix('s') == Some(wanted);
    !name.is_empty() && track.windows(name.len()).any(|part| part.iter().zip(name).all(same))
}
