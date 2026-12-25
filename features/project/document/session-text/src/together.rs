//! A song's text changed in two places since they last agreed, put together.

use project::{ProjectAction, ProjectState};

use crate::{from_text, import, light_show, to_text};

/// `here`'s changes since `base` made on `there`, and whether nothing of
/// either is lost by it (where both changed one thing, `here`'s stands). None:
/// they can't be put together.
#[must_use]
pub fn states(base: &ProjectState, here: &ProjectState, there: &ProjectState) -> Option<(ProjectState, bool)> {
    if there == base || there == here {
        return Some((here.clone(), true));
    }
    if here == base {
        return Some((there.clone(), true));
    }
    let changes = |song: &ProjectState| import(&to_text(song), base).ok();
    let (ours, theirs) = (changes(here)?, changes(there)?);
    // What both did (a write that got through unheard, a track both have) is done once.
    let without = |mine: &[ProjectAction], others: &[ProjectAction]| -> Vec<ProjectAction> {
        mine.iter().filter(|action| !others.contains(action)).cloned().collect()
    };
    let on_there = there.apply_all(&without(&ours, &theirs)).ok()?;
    // The other way round comes to the same: neither undid the other.
    let certain = here.apply_all(&without(&theirs, &ours)).is_ok_and(|on_here| on_here == on_there);
    Some((on_there, certain))
}

/// [`states`] of a song's file: the text to write over `there`, and whether
/// nothing of either is lost by it. What can't be put together (one doesn't
/// read, no `base`) is `here`'s text. The light show `there` names stays
/// named, its lighting in its own file; `here` and `base` may be with it. What
/// `here` changed in that lighting isn't in the text, and is then not certain.
#[must_use]
pub fn texts(base: Option<&str>, here: &str, there: &str) -> (String, bool) {
    let (named, there) = light_show::chosen(there);
    let song = |text: &str| {
        let song = from_text(&light_show::chosen(text).1).ok()?;
        Some(if named.is_some() { light_show::split(&song).0 } else { song })
    };
    let Some(mine) = song(here) else {
        return (here.to_owned(), false);
    };
    let show = match light_show::chosen(here).0 {
        // Another show chosen here since.
        Some(mine) if base.is_some_and(|base| light_show::chosen(base).0.as_ref() != Some(&mine)) => Some(mine),
        mine => named.clone().or(mine),
    };
    let both = || states(&song(base?)?, &mine, &from_text(&there).ok()?);
    let (song, certain) = both().unwrap_or_else(|| (mine.clone(), false));
    let certain = certain && (named.is_none() || base.is_some_and(|base| same_lighting(base, here)));
    let text = to_text(&song);
    match show {
        Some(name) => (light_show::choosing(&text, &name), certain),
        None => (text, certain),
    }
}

/// Whether the lighting in two of a song's texts is the same (the tempo it
/// is timed by is the song's).
fn same_lighting(before: &str, after: &str) -> bool {
    let lighting = |text: &str| Some(light_show::split(&from_text(&light_show::chosen(text).1).ok()?).1);
    let (Some(before), Some(after)) = (lighting(before), lighting(after)) else {
        return false;
    };
    before == after
        || import(&to_text(&after), &before).is_ok_and(|changes| changes.iter().all(|change| matches!(change, ProjectAction::Tempo(_))))
}
