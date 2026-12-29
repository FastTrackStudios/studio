//! Undo and redo of what Build changes: the profile (each edit a whole new
//! profile, so the one before is its undo) and the preset files (a preset
//! saved, renamed or deleted), one list in the order they were done. A step
//! undone gives back its inverse, which redo does ([`FileStep::revert`]).

use signal_performance::presets::{BlockPreset, ModulePreset};
use signal_performance::{PresetError, Profile, RigFiles};
use web_time::{Duration, Instant};

/// How many steps can be undone.
pub const DEPTH: usize = 200;

/// Turns of one knob no further apart than this are one step.
pub const TURN: Duration = Duration::from_secs(1);

/// One thing done, as what puts it back.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The profile as it was.
    Profile(Profile),
    /// A preset file, as it was.
    File(FileStep),
    /// What song `title` overrides in `scope`, as it was.
    Song {
        title: String,
        scope: signal_cues::Scope,
        blocks: signal_cues::Blocks,
    },
}

/// Where a preset lives: a block kind's presets, or a module's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shelf {
    Block(String),
    Module(String),
}

/// A preset's contents, of either shelf.
#[derive(Clone, Debug, PartialEq)]
pub enum Preset {
    Block(BlockPreset),
    Module(ModulePreset),
}

/// A preset file's change, as the change that puts it back.
#[derive(Clone, Debug, PartialEq)]
pub enum FileStep {
    /// `name` was `was` (none: there was no `name`).
    Was { shelf: Shelf, name: String, was: Option<Preset> },
    /// `to` was called `from`.
    Named { shelf: Shelf, from: String, to: String },
}

impl FileStep {
    /// Put the file back as this says, on `files`: the step that undoes that.
    ///
    /// # Errors
    ///
    /// The files refused (a name taken since, a file gone).
    pub fn revert(self, files: &dyn RigFiles) -> Result<FileStep, PresetError> {
        match self {
            FileStep::Was { shelf, name, was } => {
                let now = read(files, &shelf, &name);
                match &was {
                    Some(preset) => write(files, &shelf, &name, preset)?,
                    None => remove(files, &shelf, &name)?,
                }
                Ok(FileStep::Was { shelf, name, was: now })
            }
            FileStep::Named { shelf, from, to } => {
                match &shelf {
                    Shelf::Block(kind) => files.rename_preset(kind, &to, &from)?,
                    Shelf::Module(module) => files.rename_module_preset(module, &to, &from)?,
                }
                Ok(FileStep::Named { shelf, from: to, to: from })
            }
        }
    }
}

/// Preset `name` on `shelf` as it is now (none: there's none).
#[must_use]
pub fn read(files: &dyn RigFiles, shelf: &Shelf, name: &str) -> Option<Preset> {
    match shelf {
        Shelf::Block(kind) => files.load_preset(kind, name).ok().map(Preset::Block),
        Shelf::Module(module) => files.load_module_preset(module, name).ok().map(Preset::Module),
    }
}

fn write(files: &dyn RigFiles, shelf: &Shelf, name: &str, preset: &Preset) -> Result<(), PresetError> {
    match (shelf, preset) {
        (Shelf::Block(kind), Preset::Block(p)) => files.save_preset(kind, name, p),
        (Shelf::Module(module), Preset::Module(p)) => files.save_module_preset(module, name, p),
        _ => Err(PresetError::Files {
            why: format!("{name} isn't that shelf's"),
        }),
    }
}

fn remove(files: &dyn RigFiles, shelf: &Shelf, name: &str) -> Result<(), PresetError> {
    match shelf {
        Shelf::Block(kind) => files.delete_preset(kind, name),
        Shelf::Module(module) => files.delete_module_preset(module, name),
    }
}

/// The steps to go back and forward to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    back: Vec<Step>,
    forward: Vec<Step>,
    /// The knob the last step turned, and when it last moved.
    turning: Option<(String, Instant)>,
    /// A finger is on it: it is one step however long it rests.
    held: bool,
}

impl History {
    /// Something was done, `step` putting it back: it can be undone, and
    /// what was undone can no longer be redone.
    pub fn did(&mut self, step: Step) {
        self.turning = None;
        self.back.push(step);
        if self.back.len() > DEPTH {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// A finger takes a knob, or lets go of it.
    pub fn hold(&mut self, held: bool) {
        self.turning = None;
        self.held = held;
    }

    /// Knob `knob` turned at `now`, from what `was` puts back: a step of its
    /// own, or more of the last one while the same knob is on the move.
    /// Whether it was a new step.
    pub fn turned(&mut self, knob: &str, now: Instant, was: impl FnOnce() -> Step) -> bool {
        let goes_on = self
            .turning
            .as_ref()
            .is_some_and(|(last, at)| last == knob && (self.held || now.duration_since(*at) < TURN));
        if !goes_on {
            self.did(was());
        }
        self.turning = Some((knob.to_owned(), now));
        !goes_on
    }

    /// The last step done, to undo; its inverse goes to [`History::undone`].
    pub fn take_undo(&mut self) -> Option<Step> {
        self.take_undo_here(|_| true)
    }

    /// The last step done that is `here`'s to undo; another song's stay
    /// till the player is back there.
    pub fn take_undo_here(&mut self, here: impl Fn(&Step) -> bool) -> Option<Step> {
        self.turning = None;
        let at = self.back.iter().rposition(here)?;
        Some(self.back.remove(at))
    }

    /// A step undone: `inverse` redoes it.
    pub fn undone(&mut self, inverse: Step) {
        self.forward.push(inverse);
    }

    /// The last step undone, to redo; its inverse goes to [`History::redone`].
    pub fn take_redo(&mut self) -> Option<Step> {
        self.take_redo_here(|_| true)
    }

    /// The last step undone that is `here`'s to redo.
    pub fn take_redo_here(&mut self, here: impl Fn(&Step) -> bool) -> Option<Step> {
        self.turning = None;
        let at = self.forward.iter().rposition(here)?;
        Some(self.forward.remove(at))
    }

    /// A step redone: `inverse` undoes it again.
    pub fn redone(&mut self, inverse: Step) {
        self.back.push(inverse);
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
    use signal_performance_fake::FakeFiles;

    use super::*;

    fn renamed(p: &Profile, name: &str) -> Profile {
        let mut next = p.clone();
        next.edit(ProfileEdit::RenameProfile { name: name.into() }).expect("renamed");
        next
    }

    #[test]
    fn a_step_is_undone_and_redone_and_a_new_step_drops_the_redo() {
        let a = worship_guitar("/c");
        let mut h = History::default();
        assert!(!h.can_undo() && h.take_undo().is_none(), "nothing to undo yet");
        h.did(Step::Profile(a.clone()));
        assert_eq!(h.take_undo(), Some(Step::Profile(a.clone())));
        h.undone(Step::Profile(renamed(&a, "B")));
        assert!(h.can_redo());
        assert_eq!(h.take_redo(), Some(Step::Profile(renamed(&a, "B"))));
        h.redone(Step::Profile(a.clone()));
        h.undone(Step::Profile(a.clone()));
        h.did(Step::Profile(a));
        assert!(!h.can_redo(), "a new step drops what was undone");
    }

    #[test]
    fn a_knob_on_the_move_is_one_step_and_another_knob_or_a_rest_a_new_one() {
        let a = worship_guitar("/c");
        let mut h = History::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(h.turned("mix", at(0), || Step::Profile(a.clone())));
        assert!(!h.turned("mix", at(900), || Step::Profile(renamed(&a, "midway"))), "still turning");
        assert!(
            !h.turned("mix", at(1800), || Step::Profile(renamed(&a, "midway"))),
            "a second from its last move, not its first"
        );
        assert!(h.turned("time", at(1900), || Step::Profile(renamed(&a, "B"))), "another knob");
        assert!(h.turned("time", at(5000), || Step::Profile(renamed(&a, "C"))), "picked up again");
        assert_eq!(h.take_undo(), Some(Step::Profile(renamed(&a, "C"))));
        assert_eq!(h.take_undo(), Some(Step::Profile(renamed(&a, "B"))));
        h.undone(Step::Profile(renamed(&a, "C")));
        assert!(h.turned("mix", at(5100), || Step::Profile(a.clone())), "after an undo, a new step");
        assert!(!h.can_redo());
    }

    #[test]
    fn only_the_last_depth_steps_are_kept() {
        let a = worship_guitar("/c");
        let mut h = History::default();
        for n in 0..DEPTH + 5 {
            h.did(Step::Profile(renamed(&a, &n.to_string())));
        }
        let mut steps = Vec::new();
        while let Some(step) = h.take_undo() {
            steps.push(step);
        }
        assert_eq!(steps.len(), DEPTH);
        assert_eq!(steps.last(), Some(&Step::Profile(renamed(&a, "5"))), "the oldest ones dropped");
    }

    fn module() -> ModulePreset {
        ModulePreset {
            blocks: worship_guitar("/c").blocks().into_iter().filter(|b| b.id == "delay").collect(),
        }
    }

    #[test]
    fn a_saved_preset_undone_is_gone_and_redone_is_back() {
        let files = FakeFiles::default();
        let shelf = Shelf::Module("Time".into());
        files.save_module_preset("Time", "Dotted", &module()).expect("saved");
        let undo = FileStep::Was {
            shelf: shelf.clone(),
            name: "Dotted".into(),
            was: None,
        };
        let redo = undo.revert(&files).expect("undone");
        assert!(files.module_presets("Time").is_empty(), "the new one gone");
        redo.revert(&files).expect("redone");
        assert_eq!(files.load_module_preset("Time", "Dotted"), Ok(module()), "back as it was saved");
    }

    #[test]
    fn a_deleted_preset_undone_is_back_and_a_rename_undone_has_its_old_name() {
        let files = FakeFiles::default();
        let shelf = Shelf::Block("delay".into());
        let preset = BlockPreset::default();
        files.save_preset("delay", "Dotted", &preset).expect("saved");
        let was = read(&files, &shelf, "Dotted");
        files.delete_preset("delay", "Dotted").expect("deleted");
        FileStep::Was {
            shelf: shelf.clone(),
            name: "Dotted".into(),
            was,
        }
        .revert(&files)
        .expect("undone");
        assert_eq!(files.presets("delay"), ["Dotted"], "back");
        files.rename_preset("delay", "Dotted", "Eighths").expect("renamed");
        let again = FileStep::Named {
            shelf: shelf.clone(),
            from: "Dotted".into(),
            to: "Eighths".into(),
        }
        .revert(&files)
        .expect("undone");
        assert_eq!(files.presets("delay"), ["Dotted"]);
        again.revert(&files).expect("redone");
        assert_eq!(files.presets("delay"), ["Eighths"]);
    }
}
