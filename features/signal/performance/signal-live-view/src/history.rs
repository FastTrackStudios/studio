//! Undo and redo of profile edits: the whole profile before each edit and
//! after each undo, newest last. An edit is a new profile
//! (`Profile::edit`), so a step back is the one kept.

use signal_performance::Profile;

/// How many edits can be undone.
pub const DEPTH: usize = 200;

/// The profiles to go back and forward to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    back: Vec<Profile>,
    forward: Vec<Profile>,
}

impl History {
    /// An edit was made from `before`: it can be undone, and what was
    /// undone can no longer be redone.
    pub fn did(&mut self, before: Profile) {
        self.back.push(before);
        if self.back.len() > DEPTH {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// One step back from `now`: the profile to put back.
    pub fn undo(&mut self, now: Profile) -> Option<Profile> {
        let back = self.back.pop()?;
        self.forward.push(now);
        Some(back)
    }

    /// One step forward from `now` again.
    pub fn redo(&mut self, now: Profile) -> Option<Profile> {
        let forward = self.forward.pop()?;
        self.back.push(now);
        Some(forward)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.back.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use signal_performance::{ProfileEdit, worship_guitar};

    use super::*;

    fn renamed(p: &Profile, name: &str) -> Profile {
        let mut next = p.clone();
        next.edit(ProfileEdit::RenameProfile { name: name.into() }).expect("renamed");
        next
    }

    #[test]
    fn an_edit_is_undone_and_redone_and_a_new_edit_drops_the_redo() {
        let a = worship_guitar("/c");
        let b = renamed(&a, "B");
        let mut h = History::default();
        assert!(!h.can_undo() && h.undo(a.clone()).is_none(), "nothing to undo yet");
        h.did(a.clone());
        assert_eq!(h.undo(b.clone()), Some(a.clone()));
        assert!(h.can_redo());
        assert_eq!(h.redo(a.clone()), Some(b.clone()));
        assert_eq!(h.undo(b.clone()), Some(a.clone()));
        h.did(a.clone());
        assert!(!h.can_redo(), "a new edit drops what was undone");
    }

    #[test]
    fn only_the_last_depth_edits_are_kept() {
        let a = worship_guitar("/c");
        let mut h = History::default();
        for n in 0..DEPTH + 5 {
            h.did(renamed(&a, &n.to_string()));
        }
        let mut now = a;
        let mut steps = 0;
        while let Some(back) = h.undo(now.clone()) {
            now = back;
            steps += 1;
        }
        assert_eq!(steps, DEPTH);
        assert_eq!(now.name, "5", "the oldest ones dropped");
    }
}
