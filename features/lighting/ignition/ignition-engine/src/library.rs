//! Ignition's factory library played here, as apps/studio's `lights_busk`
//! plays it (`library_look_on_desk`, `library_preset`, `play_plan`): a
//! library look seeded onto the desk through the rig's roles, a colour
//! preset written into the `Live` scheme, and a song's plan played
//! against a clock. What renders a rebuilt show offline
//! (docs/ignition/recital-actions.md, "Proof").
//!
//! Not here, as in the crate's doc: the hit shaping by role and strength
//! (a plan's `target`/`strength` play on the whole desk), freeze (Stop's
//! settle and Stop Groove), the talking light.

use launcher_model::busk::Hold;
use launcher_model::live_fx::{FxItem, Tagged};
use launcher_model::plan_player::{Clock, PlanAct, PlanPlayer, as_presses, kind_of};
use playback::{CellColumn, ColumnId, DeskAction, EntryId, LookId};

use super::Ignition;

/// The scheme a library preset is written into (apps/studio's `LIVE_SCHEME`).
const LIVE_SCHEME: &str = "Live";

impl Ignition {
    /// The song's tempo, constant (a plan's clock and the effects' beats).
    pub fn set_tempo(&mut self, bpm: f64) {
        self.tempo = tempo_map::TempoMap::constant(bpm, tempo_map::TimeSignature::COMMON);
        self.rebuild();
    }

    /// The rig's groups for each profile role it binds.
    #[must_use]
    pub fn role_bindings(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        fn groups(selection: &patch::Selection) -> Vec<String> {
            match selection {
                patch::Selection::Group(name) => vec![name.clone()],
                patch::Selection::Union(all) => all.iter().flat_map(groups).collect(),
                _ => Vec::new(),
            }
        }
        self.patch
            .bindings()
            .roles
            .iter()
            .map(|(role, selection)| (role.clone(), groups(selection)))
            .filter(|(_, g)| !g.is_empty())
            .collect()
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
        let roles = launcher_model::library_looks::role_groups(library, &self.role_bindings());
        let mut seeded = launcher_model::library_looks::seed(library, id, &self.phone_desk(), &roles, None)?;
        if !seeded.missing.is_empty() {
            for (column, effect) in seeded.missing.clone() {
                let _ = self.add_effect_entry(column, &effect);
            }
            seeded = launcher_model::library_looks::seed(library, id, &self.phone_desk(), &roles, None)?;
        }
        let id = self.desk.looks.iter().map(|l| l.id.0).max().map_or(1, |most| most + 1);
        let cells = seeded
            .cells
            .iter()
            .map(|cell| playback::LookCell {
                energy: cell.step,
                focus: focus_of(cell.focus),
                columns: cell
                    .columns
                    .iter()
                    .map(|c| CellColumn {
                        column: ColumnId(c.column),
                        live: vec![EntryId(c.entry)],
                        params: playback::Params {
                            level: c.level.unwrap_or(1.0),
                            ..playback::Params::default()
                        },
                    })
                    .collect(),
            })
            .collect();
        let made = playback::Look {
            id: LookId(id),
            name: seeded.name.clone(),
            cells,
            fx: Vec::new(),
            steps: seeded
                .steps
                .iter()
                .map(|s| playback::EnergyStep {
                    id: s.id,
                    name: s.name.clone(),
                    at: s.at,
                })
                .collect(),
        };
        self.desk = self
            .desk
            .apply(&DeskAction::AddLook {
                look: made,
                index: usize::MAX,
            })
            .ok()?;
        self.rebuild();
        Some(seeded.name)
    }

    /// A library colour preset written into the `Live` scheme (back,
    /// accent, front, hit into its first four slots, or the slots of those
    /// names) and played.
    pub fn library_preset(&mut self, preset: &ignition_library::Preset) {
        use launcher_model::library_looks::scheme_slot;
        use palette::PaletteAction;
        let Some(base) = self
            .palettes
            .scheme
            .as_deref()
            .and_then(|name| self.palettes.scheme_named(name))
            .or_else(|| self.palettes.schemes.first())
            .cloned()
        else {
            return;
        };
        let mut steps = Vec::new();
        if self.palettes.scheme_named(LIVE_SCHEME).is_none() {
            steps.push(PaletteAction::AddScheme {
                scheme: palette::Scheme {
                    name: LIVE_SCHEME.to_owned(),
                    slots: base.slots.clone(),
                    meta: base.meta.clone(),
                },
            });
        }
        let named = ["back", "accent", "front", "hit"]
            .iter()
            .any(|slot| base.slots.contains_key(scheme_slot(slot)));
        let order: Vec<&String> = base.slots.keys().collect();
        for (n, slot) in ["back", "accent", "front", "hit"].iter().enumerate() {
            let Some(colour) = preset.slots.get(*slot) else { continue };
            let target = if named {
                base.slots.contains_key(scheme_slot(slot)).then(|| scheme_slot(slot).to_owned())
            } else {
                order.get(n).map(|s| (*s).clone())
            };
            if let Some(target) = target {
                steps.push(PaletteAction::SetSchemeSlot {
                    scheme: LIVE_SCHEME.to_owned(),
                    slot: target,
                    colour: Some(colour.clone()),
                });
            }
        }
        steps.push(PaletteAction::SetScheme {
            scheme: Some(LIVE_SCHEME.to_owned()),
        });
        for step in steps {
            if let Ok(next) = self.palettes.apply(&step) {
                self.palettes = next;
            }
        }
        self.rebuild();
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

fn focus_of(focus: launcher_model::busk::Focus) -> playback::Focus {
    use launcher_model::busk::Focus;
    match focus {
        Focus::Dark => playback::Focus::Dark,
        Focus::Silhouette => playback::Focus::Silhouette,
        Focus::Ambient => playback::Focus::Ambient,
        Focus::Lead => playback::Focus::Lead,
        Focus::All => playback::Focus::All,
    }
}
