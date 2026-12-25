//! The pages' asks of the desk (apps/studio `lights_busk::ask`).

use ignition_desk::edits::{self, Edits};
use launcher_model::live_fx::LightAsk;
use playback::DeskAction;

use crate::{Due, Ignition};

impl Ignition {
    /// A page's ask, done. The busk's own part of one (a library look
    /// taken up, AUTO's planner) is its holder's.
    pub fn ask(&mut self, asked: LightAsk) {
        self.batched(|ignition| ignition.asked(asked));
    }

    fn asked(&mut self, asked: LightAsk) {
        match asked {
            LightAsk::Drives(drives) => self.drive(drives),
            LightAsk::Look(press) => {
                let action = edits::look(&self.desk, &self.live, press);
                self.edit_looks(action);
            }
            LightAsk::Presets(all) => self.edit_looks(edits::presets(all)),
            LightAsk::Fx(runs) => self.run_fx(runs),
            LightAsk::Tags { item, tags } => {
                let desk = edits::tags(&self.desk, item, tags);
                self.edit(Edits { desk, ..Edits::default() });
            }
            LightAsk::KindTags { kind, tags } => self.edit(Edits {
                desk: vec![DeskAction::SetLiveFx {
                    kind: ignition_desk::kind_of(kind),
                    tags,
                }],
                ..Edits::default()
            }),
            LightAsk::Gel { name, css, columns } => {
                let made = edits::gel(&self.desk, &self.palettes, &name, &css, &columns);
                self.edit(made);
            }
            LightAsk::Undo => {
                let desk = self.history.undo(&self.desk);
                self.edit(Edits { desk, ..Edits::default() });
            }
            LightAsk::Redo => {
                let desk = self.history.redo(&self.desk);
                self.edit(Edits { desk, ..Edits::default() });
            }
            LightAsk::FromLibrary(id) => {
                let library = ignition_library::Library::shared();
                if self.library_look(&id).is_some()
                    && let Some(preset) = library.looks.get(&id).and_then(|look| library.presets.get(&look.default_preset))
                {
                    self.library_preset(preset);
                }
            }
            LightAsk::Venue(_) | LightAsk::AutoGo | LightAsk::Reroll | LightAsk::Manual(_) | LightAsk::Open(_) => {}
        }
    }

    /// An edit of the looks or the presets, kept to be taken back.
    fn edit_looks(&mut self, action: DeskAction) {
        self.history.asked(&self.desk, &action);
        self.edit(Edits {
            desk: vec![action],
            ..Edits::default()
        });
    }

    /// `edits` made, those that apply: the lights again from them.
    pub(crate) fn edit(&mut self, edits: Edits) {
        self.batched(|ignition| {
            for step in &edits.palettes {
                match ignition.palettes.apply(step) {
                    Ok(next) => ignition.palettes = next,
                    Err(why) => tracing::debug!(?step, %why, "a palette edit that doesn't apply"),
                }
            }
            if !edits.palettes.is_empty() {
                ignition.lay_palettes();
            }
            for step in &edits.desk {
                match ignition.desk.apply(step) {
                    Ok(next) => ignition.desk = next,
                    Err(why) => tracing::debug!(?step, %why, "a desk edit that doesn't apply"),
                }
            }
            ignition.due = ignition.due.max(Due::Desk);
        });
    }
}
