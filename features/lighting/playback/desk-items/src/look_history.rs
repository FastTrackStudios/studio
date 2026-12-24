//! Undo for the show's looks and colour presets: this window's own edits of
//! them, taken back one by one. Apart from the project's undo, which would
//! take back whatever this person did last (a clip moved, a colour played).
//! An edit made elsewhere, or another song opened, ends the history: it
//! never overwrites what it didn't make.

use playback::{ColourPreset, Desk, DeskAction, Look};

/// How many edits are kept.
const KEPT: usize = 50;

/// What the edits change of a desk.
#[derive(Debug, Clone, PartialEq, Default)]
struct Saved {
    looks: Vec<Look>,
    presets: Vec<ColourPreset>,
}

impl Saved {
    fn of(desk: &Desk) -> Saved {
        Saved {
            looks: desk.looks.clone(),
            presets: desk.presets.clone(),
        }
    }

    fn is(&self, desk: &Desk) -> bool {
        self.looks == desk.looks && self.presets == desk.presets
    }

    /// What makes `desk`'s looks and presets these: a look that differs is
    /// removed and put back in its place.
    fn steps_from(&self, desk: &Desk) -> Vec<DeskAction> {
        let stays = |look: &Look| self.looks.contains(look);
        let mut steps: Vec<DeskAction> = desk
            .looks
            .iter()
            .filter(|look| !stays(look))
            .map(|look| DeskAction::RemoveLook { look: look.id })
            .collect();
        steps.extend(
            self.looks
                .iter()
                .enumerate()
                .filter(|(_, look)| !desk.looks.contains(look))
                .map(|(index, look)| DeskAction::AddLook { look: look.clone(), index }),
        );
        if self.presets != desk.presets {
            steps.push(DeskAction::SetColourPresets {
                presets: self.presets.clone(),
            });
        }
        steps
    }
}

/// The edits, oldest first, and how many of them are in the desk now.
#[derive(Debug, Default)]
pub struct LookHistory {
    edits: Vec<(Saved, Saved)>,
    done: usize,
}

impl LookHistory {
    /// `action` is about to be asked of `desk`; one the desk refuses, or
    /// that changes no look or preset, isn't kept.
    pub fn asked(&mut self, desk: &Desk, action: &DeskAction) {
        let Ok(next) = desk.apply(action) else { return };
        let edit = (Saved::of(desk), Saved::of(&next));
        if edit.0 == edit.1 {
            return;
        }
        self.edits.truncate(self.done);
        if self.edits.last().is_some_and(|(_, after)| !after.is(desk)) {
            self.edits.clear();
        }
        self.edits.push(edit);
        if self.edits.len() > KEPT {
            self.edits.remove(0);
        }
        self.done = self.edits.len();
    }

    /// Whether an edit can be taken back, and one done again, on `desk`.
    #[must_use]
    pub fn can(&self, desk: &Desk) -> (bool, bool) {
        let back = self
            .done
            .checked_sub(1)
            .and_then(|n| self.edits.get(n))
            .is_some_and(|(_, after)| after.is(desk));
        let again = self.edits.get(self.done).is_some_and(|(before, _)| before.is(desk));
        (back, again)
    }

    /// The last edit taken back: what to ask of `desk` (nothing when there
    /// is none, or `desk` was edited since).
    pub fn undo(&mut self, desk: &Desk) -> Vec<DeskAction> {
        if !self.can(desk).0 {
            return Vec::new();
        }
        self.done -= 1;
        self.edits[self.done].0.steps_from(desk)
    }

    /// The last edit taken back, done again.
    pub fn redo(&mut self, desk: &Desk) -> Vec<DeskAction> {
        if !self.can(desk).1 {
            return Vec::new();
        }
        self.done += 1;
        self.edits[self.done - 1].1.steps_from(desk)
    }
}

#[cfg(test)]
mod tests {
    use playback::LookId;

    use super::*;

    fn new_look(id: u32, name: &str) -> DeskAction {
        DeskAction::AddLook {
            look: Look::new(LookId(id), name),
            index: usize::MAX,
        }
    }

    fn with(desk: &Desk, steps: &[DeskAction]) -> Desk {
        steps
            .iter()
            .fold(desk.clone(), |desk, step| desk.apply(step).expect("the step is allowed"))
    }

    fn edit(history: &mut LookHistory, desk: &Desk, action: &DeskAction) -> Desk {
        history.asked(desk, action);
        with(desk, std::slice::from_ref(action))
    }

    #[test]
    fn a_deleted_look_comes_back_in_its_place_and_goes_again() {
        let desk = with(&Desk::default(), &[new_look(1, "Warm"), new_look(2, "Cold"), new_look(3, "Big")]);
        let mut history = LookHistory::default();
        let gone = edit(&mut history, &desk, &DeskAction::RemoveLook { look: LookId(2) });
        let steps = history.undo(&gone);
        assert_eq!(with(&gone, &steps), desk, "back where it was");
        assert_eq!(history.can(&desk), (false, true));
        let steps = history.redo(&desk);
        assert_eq!(with(&desk, &steps), gone);
    }

    #[test]
    fn edits_go_back_one_by_one_presets_too() {
        let desk = with(&Desk::default(), &[new_look(1, "Warm"), new_look(2, "Cold")]);
        let mut history = LookHistory::default();
        let named = edit(
            &mut history,
            &desk,
            &DeskAction::RenameLook {
                look: LookId(1),
                name: "Amber".to_owned(),
            },
        );
        let preset = DeskAction::SetColourPresets {
            presets: vec![ColourPreset {
                name: "Fire".to_owned(),
                colours: Vec::new(),
            }],
        };
        let coloured = edit(&mut history, &named, &preset);
        let steps = history.undo(&coloured);
        assert_eq!(with(&coloured, &steps), named);
        let steps = history.undo(&named);
        assert_eq!(with(&named, &steps), desk);
        assert!(history.undo(&desk).is_empty(), "nothing before");
    }

    #[test]
    fn an_edit_made_elsewhere_is_never_undone() {
        let desk = Desk::default();
        let mut history = LookHistory::default();
        let mine = edit(&mut history, &desk, &new_look(1, "Mine"));
        let theirs = with(&mine, &[new_look(2, "Theirs")]);
        assert_eq!(history.can(&theirs), (false, false));
        assert!(history.undo(&theirs).is_empty());
        let after = edit(&mut history, &theirs, &new_look(3, "Mine too"));
        let steps = history.undo(&after);
        assert_eq!(with(&after, &steps), theirs, "only what was made here");
        assert_eq!(history.can(&theirs), (false, true));
    }

    #[test]
    fn a_refused_edit_isnt_kept() {
        let mut history = LookHistory::default();
        history.asked(&Desk::default(), &DeskAction::RemoveLook { look: LookId(9) });
        assert_eq!(history.can(&Desk::default()), (false, false));
    }
}
