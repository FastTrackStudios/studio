//! Two changes to one song, told from the version both began at.

use project::{ProjectAction, ProjectState};

/// What `mine` (the page's song, changed since `base`) becomes with what's
/// in `theirs` (the file as someone else changed it from the same `base`):
/// their song, and the actions that take the page's copy to include their
/// change. None when the two overlap, and no merge is certain: the changes
/// are merged only when they leave the same song done in either order, so
/// neither is lost (two edits of the same field are not: the later would
/// win in one order and the earlier in the other). A chart is one thing
/// here, so when that is all the two differ in, its text is joined word by
/// word and laid again.
#[must_use]
pub fn merge(base: &ProjectState, mine: &ProjectState, theirs: &str) -> Option<(ProjectState, Vec<ProjectAction>)> {
    let theirs_song = session_text::from_text(theirs).ok()?;
    let their_changes = session_text::import(theirs, base).ok()?;
    let my_changes = session_text::import(&session_text::to_text(mine), base).ok()?;
    let mine_then_theirs = base.apply_all(&my_changes).ok()?.apply_all(&their_changes).ok()?;
    let theirs_then_mine = base.apply_all(&their_changes).ok()?.apply_all(&my_changes).ok()?;
    if session_text::to_text(&mine_then_theirs) == session_text::to_text(&theirs_then_mine) {
        return Some((theirs_song, their_changes));
    }
    let both = session_chart::together::joined(base, mine, &theirs_song, &mine_then_theirs, &theirs_then_mine)?;
    let to_both = session_text::import(&session_text::to_text(&both), mine).ok()?;
    Some((theirs_song, to_both))
}
