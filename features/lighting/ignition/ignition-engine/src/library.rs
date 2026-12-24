//! Ignition's factory library played here, as apps/studio's `lights_busk`
//! plays it (`library_look_on_desk`, `library_preset`, `play_plan`): a
//! library look seeded onto the desk through the rig's roles, a colour
//! preset written into the `Live` scheme, and a song's plan played
//! against a clock. What renders a rebuilt show offline
//! (docs/ignition/recital-actions.md, "Proof").
//!
//! Not here: a plan's `target`/`strength` (its hits play as a press's).

use ignition_desk::edits::{self, Edits};
use launcher_model::busk::Hold;
use launcher_model::live_fx::{FxItem, Tagged};
use launcher_model::plan_player::{Clock, PlanAct, PlanPlayer, as_presses, kind_of};

use super::{Due, Ignition};

impl Ignition {
    /// The song's tempo, constant (a plan's clock and the effects' beats).
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = tempo_map::TempoMap::constant(bpm, tempo_map::TimeSignature::COMMON);
        self.due = Due::All;
        self.rebuild();
    }

    /// Library look `id` on the desk (seeded from its roles' levels, the
    /// effects its continuous layer needs added first) unless the desk has
    /// one of its name: its name, or none when the library has no such look.
    pub fn library_look(&mut self, id: &str) -> Option<String> {
        let library = ignition_library::Library::shared();
        let look = library.looks.get(id)?;
        if self.desk.look_named(&look.name).is_some() {
            return Some(look.name.clone());
        }
        let roles = ignition_desk::library_roles(&self.patch);
        let mut seeded = launcher_model::library_looks::seed(library, id, &self.phone_desk(), &roles, None)?;
        if !seeded.missing.is_empty() {
            for (column, effect) in std::mem::take(&mut seeded.missing) {
                let _ = self.add_effect_entry(column, &effect);
            }
            seeded = launcher_model::library_looks::seed(library, id, &self.phone_desk(), &roles, None)?;
        }
        self.edit(Edits {
            desk: vec![edits::library_look(&self.desk, &seeded)],
            ..Edits::default()
        });
        Some(seeded.name)
    }

    /// A library colour preset written into the `Live` scheme and played.
    pub fn library_preset(&mut self, preset: &ignition_library::Preset) {
        self.repaint(&edits::library_preset(&self.palettes, preset));
    }

    /// One tick of a song's plan at `clock`, `at` the page's clock (ms):
    /// what it presses, pressed (apps/studio's `play_plan`).
    pub fn play_plan(&mut self, player: &mut PlanPlayer, clock: &Clock, at: f64) {
        let acts = player.tick(clock, self.busk.energy);
        if acts.is_empty() {
            return;
        }
        self.batched(|ignition| ignition.plan_acts(acts, clock, at));
    }

    fn plan_acts(&mut self, acts: Vec<PlanAct>, clock: &Clock, at: f64) {
        let library = ignition_library::Library::shared();
        for act in acts {
            let mut palette = Vec::new();
            match &act {
                PlanAct::Look { look, .. } if library.looks.contains_key(look) => {
                    let _ = self.library_look(look);
                    if let Some(preset) = library.looks.get(look).and_then(|l| library.presets.get(&l.default_preset)) {
                        self.library_preset(&preset.clone());
                    }
                }
                PlanAct::Preset { preset, variant } => {
                    if let Some(mut chosen) = library.presets.get(preset).cloned() {
                        if let Some(slots) = variant.as_ref().and_then(|v| chosen.variants.get(v)).cloned() {
                            chosen.slots.extend(slots);
                        }
                        self.library_preset(&chosen);
                    }
                }
                PlanAct::Action { action, fx, .. } => {
                    let desk = self.phone_desk();
                    palette = match fx.as_ref().and_then(|f| f.name.clone()) {
                        Some(name) => vec![Tagged {
                            item: FxItem::Effect(name),
                            tags: Vec::new(),
                        }],
                        None => desk.choices_at(kind_of(action), self.busk.look.as_deref(), self.busk.energy),
                    };
                }
                _ => {}
            }
            for press in as_presses(&act, &self.busk, &palette, at, clock.beats_per_bar) {
                self.busk_press(press);
            }
        }
    }

    /// Whether a hold is up (the walk-in on open).
    #[must_use]
    pub fn hold(&self) -> Option<Hold> {
        self.busk.hold
    }
}
