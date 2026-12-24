//! Ignition's lights, worked out in the page that shows them (a browser's,
//! with no Studio engine): the venue's stage with the effect library laid
//! over it, a desk made from the rig, what's pressed on it, and the busk,
//! evaluated to DMX frames by the same evaluator the engine plays the desk
//! by (`show_cook::live_items`, the desk as one more item: `desk_items`).
//!
//! The engine's lighting part (apps/studio/engine-assembly `parts/lighting.rs`,
//! `lighting_item_player::LightingSource`) does this beside a song's
//! timeline and the DMX wire; here there is no song: the desk is the show,
//! and time is the page's clock.
//!
//! The busk's drives are done as apps/studio's `lights_busk::drive` does
//! them, for what reaches the desk: holds, saved looks, release, hits,
//! fills and builds (a library effect a column hasn't added to it),
//! the factory library's looks, presets and plans (`library`),
//! speed, the Macros page's presses, the masters. Not yet: colour presets
//! (palette schemes), lead points, the talking light, freeze, song cues
//! and the energy-relative shaping of Ignition's library looks.

pub mod library;
pub mod phone;
mod song;
pub mod venue;

use std::sync::Arc;

use launcher_model::busk::{Busk, BuskPress, Drive};
use launcher_model::desk::{DeskParam, DeskPress, FxRun};
use playback::{ColumnId, Desk, DeskAction, EntryId, Live, Owner, Param, PlaybackAction};
use show_cook::Stage;
use show_cook::live::Frame;
use show_cook::live_items::{ItemLights, PlayingItems};
use show_cook::tick::Evaluate as _;
use tempo_map::TempoMap;
use time::SampleRate;

pub use venue::{Rig, VenueError};

/// DMX frames a second.
pub const HZ: u32 = 40;

/// The desk's item and track: numbers no project's item or track takes
/// (as `lighting_item_player::DESK`).
const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

/// Ignition's lights, live.
pub struct Ignition {
    stage: Arc<Stage>,
    patch: patch::Patch,
    fixtures: fixture::FixtureLibrary,
    scenes: Vec<String>,
    desk: Desk,
    palettes: palette::Palettes,
    live: Live,
    tempo: TempoMap,
    lights: ItemLights,
    busk: Busk,
    rate: SampleRate,
    /// The page's clock when the first frame was asked, milliseconds.
    started: Option<f64>,
    /// The page's clock at the last frame, milliseconds.
    last: f64,
    /// Who presses: the person at this page.
    by: Owner,
    /// The effect library's effects with their tags (kind, weight, tags):
    /// what the busk's palettes and a library look's continuous layer pick
    /// from (apps/studio's `list_effect_files` read).
    effects: Vec<(String, Vec<String>)>,
    /// The venue's palettes as read, under any the desk added: what a
    /// song's show has laid over its own.
    venue_palettes: palette::Palettes,
    /// A song's show, played in place of the desk when there is one.
    song: Option<song::Song>,
    /// Presses are being batched (a drive's many column presses): the
    /// lights are built again once at the end, not after each.
    batching: bool,
    /// A press changed what's live while batching.
    dirty: bool,
}

impl Ignition {
    /// `rig` with `library` laid over its stage and a desk made from it.
    #[must_use]
    pub fn new(rig: Rig, library: &light_effect_library::Library) -> Ignition {
        let Rig {
            mut stage,
            patch,
            fixtures,
            mut palettes,
            scenes,
        } = rig;
        let venue_palettes = palettes.clone();
        effect_library_show::lay(&mut stage, library, &effect_library_show::LastGood::default());
        let desk = make_desk(&mut stage, &patch, &fixtures, &mut palettes, &scenes, None);
        let rate = SampleRate::constant(48_000);
        let stage = Arc::new(stage);
        let tempo = TempoMap::default();
        let live = Live::default();
        let lights = build(&stage, &desk, &live, &palettes, &tempo, rate);
        let effects = library
            .effects()
            .filter(|e| !e.preset && e.alias.is_none())
            .map(|e| (e.name.clone(), e.selectable_tags()))
            .collect();
        let mut ignition = Ignition {
            stage,
            patch,
            fixtures,
            scenes,
            desk,
            palettes,
            live,
            tempo,
            lights,
            busk: Busk::default(),
            rate,
            started: None,
            last: 0.0,
            by: Owner::Hand {
                by: "this page".to_owned(),
            },
            effects,
            venue_palettes,
            song: None,
            batching: false,
            dirty: false,
        };
        ignition.walk_in();
        ignition
    }

    /// As apps/studio's launcher, opening Ignition: never a hold at
    /// launch, the show is seen (a hold over it only while pressed).
    fn walk_in(&mut self) {
        self.busk.hold = None;
    }

    /// The desk.
    #[must_use]
    pub const fn desk(&self) -> &Desk {
        &self.desk
    }

    /// What's pressed on the desk now.
    #[must_use]
    pub const fn live(&self) -> &Live {
        &self.live
    }

    /// The busk's controls as they stand.
    #[must_use]
    pub const fn busk(&self) -> &Busk {
        &self.busk
    }

    /// The desk as Ignition's pages read it.
    #[must_use]
    pub fn phone_desk(&self) -> launcher_model::desk::PhoneDesk {
        let mut desk = phone::desk_of(&self.desk, &self.palettes, &self.live);
        desk.library.clone_from(&self.effects);
        desk
    }

    /// The frame at `now` (milliseconds on the page's clock), after what
    /// the busk runs on time has moved.
    pub fn frame(&mut self, now: f64) -> &Frame {
        let started = *self.started.get_or_insert(now);
        let drives = self.busk.tick(now);
        self.drive(drives);
        let wall_dt = ((now - self.last).max(0.0) / 1000.0) as f32;
        self.last = now;
        let seconds = ((now - started) / 1000.0).max(0.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a frame number from a non-negative time"
        )]
        let k = (seconds * f64::from(HZ)) as u64;
        self.lights.evaluate_with(k, wall_dt)
    }

    /// A press on the desk, by the contract's rule; the lights have it
    /// from the next frame.
    ///
    /// # Errors
    /// The press doesn't apply (`playback::PlaybackError`).
    pub fn press(&mut self, press: &PlaybackAction) -> Result<(), playback::PlaybackError> {
        let now = self.seconds();
        let live = desk_items::expire(&self.live, &[], &self.tempo, now);
        let next = live.apply(&self.desk, press, &self.by, now)?;
        if next != self.live {
            self.live = next;
            self.rebuild();
        }
        Ok(())
    }

    /// A press on the busk's controls, done.
    pub fn busk_press(&mut self, press: BuskPress) {
        let drives = self.busk.press(press);
        self.drive(drives);
    }

    /// Seconds on the desk's clock (since the first frame).
    fn seconds(&self) -> f64 {
        self.started.map_or(0.0, |started| ((self.last - started) / 1000.0).max(0.0))
    }

    /// The lights built again from what's pressed now, the fades running
    /// carried over.
    fn rebuild(&mut self) {
        if self.batching {
            self.dirty = true;
            return;
        }
        self.build_now();
    }

    /// The lights built now, whatever is batching.
    fn build_now(&mut self) {
        let mut next = build(&self.stage, &self.desk, &self.live, &self.palettes, &self.tempo, self.rate);
        next.carry_from(&mut self.lights);
        self.lights = next;
    }

    /// What a busk elsewhere asked of the desk (a page's Console, holding
    /// the busk itself), done as this engine's own busk's would be.
    pub fn drive_from_page(&mut self, drives: Vec<Drive>) {
        self.drive(drives);
    }

    /// What the busk asks, done (apps/studio `lights_busk::drive_with`,
    /// for what reaches the desk).
    fn drive(&mut self, drives: Vec<Drive>) {
        self.batched(|ignition| ignition.drive_each(drives));
    }

    /// `work` with every rebuild it asks for done once, at its end.
    fn batched(&mut self, work: impl FnOnce(&mut Ignition)) {
        let outer = !self.batching;
        self.batching = true;
        work(self);
        if outer {
            self.batching = false;
            if std::mem::take(&mut self.dirty) {
                self.build_now();
            }
        }
    }

    fn drive_each(&mut self, drives: Vec<Drive>) {
        for one in drives {
            let desk = self.phone_desk();
            match one {
                Drive::Hold { hold, fade } => match self.desk.look_named(hold.name()).map(|look| look.id) {
                    Some(look) => self.quietly(&PlaybackAction::RecallLook {
                        look,
                        energy: self.busk.energy,
                        focus: self.busk.focus,
                        fade: (fade > 0.0).then_some(fade),
                        keep: Vec::new(),
                    }),
                    None => desk.hold_presses(hold, fade).into_iter().for_each(|one| self.desk_press(one)),
                },
                Drive::Look { look, energy, focus, fade } => {
                    if let Some(look) = self.look_on_desk(&look) {
                        self.quietly(&PlaybackAction::RecallLook {
                            look,
                            energy,
                            focus,
                            fade: (fade > 0.0).then_some(fade),
                            keep: Vec::new(),
                        });
                    }
                }
                Drive::Release => self.desk_press(DeskPress::ReleaseAll),
                // A hold let go: what it took, then the show seen again.
                Drive::HoldOff { hold } => {
                    let mut columns: Vec<u32> = self.live.columns.iter().filter(|(_, c)| c.locked).map(|(id, _)| id.0).collect();
                    columns.extend(desk.hold_columns(hold));
                    columns.sort_unstable();
                    columns.dedup();
                    columns
                        .into_iter()
                        .for_each(|column| self.desk_press(DeskPress::Release { column }));
                    self.quietly(&PlaybackAction::HoldOverShow { on: false });
                }
                Drive::Hit { item, down } | Drive::Fill { item, down } => self.run_fx(desk.item_presses(&item, down)),
                Drive::Build { item, strength } => {
                    if strength <= 0.0 {
                        self.run_fx(desk.item_presses(&item, true));
                    }
                    desk.strength_presses(&item, strength)
                        .into_iter()
                        .for_each(|one| self.desk_press(one));
                }
                Drive::BuildEnd { item } => self.run_fx(desk.item_presses(&item, false)),
                Drive::Speed(by) => desk.speed_presses(by).into_iter().for_each(|one| self.desk_press(one)),
                Drive::Desk(presses) => presses.into_iter().for_each(|one| self.desk_press(one)),
                Drive::Masters(m) => self.quietly(&PlaybackAction::SetMasters {
                    intensity: Some(m.intensity),
                    fx_size: Some(m.fx_size),
                    fx_speed: Some(m.fx_speed),
                }),
                // Not yet here (see the crate's doc).
                Drive::Talking(_)
                | Drive::Freeze(_)
                | Drive::Colour { .. }
                | Drive::Leads(_)
                | Drive::View(_)
                | Drive::Audition(_)
                | Drive::SongCues(_) => {}
            }
        }
    }

    /// The desk's look named `name`: seeded from the factory library first
    /// when the desk has none of that name and the library has (a library
    /// look pressed by name: the web's Console, a phone's), as the app seeds
    /// one before it's recalled. None: neither has it.
    fn look_on_desk(&mut self, name: &str) -> Option<playback::LookId> {
        if let Some(look) = self.desk.look_named(name) {
            return Some(look.id);
        }
        let id = ignition_library::Library::shared()
            .looks
            .iter()
            .find(|(_, look)| look.name == name)
            .map(|(id, _)| id.clone())?;
        self.library_look(&id)?;
        self.desk.look_named(name).map(|look| look.id)
    }

    /// A press the busk made: one that doesn't apply is skipped, as the
    /// app's glue skips it.
    fn quietly(&mut self, press: &PlaybackAction) {
        let _ = self.press(press);
    }

    /// An effect item's runs on the desk: presses as they are; a library
    /// effect a column hasn't, added to it and selected.
    fn run_fx(&mut self, runs: Vec<FxRun>) {
        for run in runs {
            match run {
                FxRun::Press(one) => self.desk_press(one),
                FxRun::Add { column, effect } => {
                    if let Some(entry) = self.add_effect_entry(column, &effect) {
                        self.quietly(&PlaybackAction::SelectEntry {
                            column: ColumnId(column),
                            entry: EntryId(entry),
                        });
                    }
                }
                FxRun::AddFlashed { column, effect } => self.quietly(&PlaybackAction::FlashEffect {
                    column: ColumnId(column),
                    effect,
                    down: true,
                }),
                FxRun::FlashEffectOff { column, effect } => self.quietly(&PlaybackAction::FlashEffect {
                    column: ColumnId(column),
                    effect,
                    down: false,
                }),
            }
        }
    }

    /// A library effect added to `column` as an entry (an FX palette for
    /// it when there's none): the entry's number.
    fn add_effect_entry(&mut self, column: u32, effect: &str) -> Option<u32> {
        let found = self
            .palettes
            .palettes
            .iter()
            .find(|p| matches!(&p.body, palette::Body::Fx(fx) if fx.effect == effect))
            .map(|p| p.name.clone());
        let name = found.unwrap_or_else(|| {
            let fx = palette::Fx {
                effect: effect.to_owned(),
                ..palette::Fx::default()
            };
            self.palettes
                .palettes
                .push(palette::Palette::new(effect.to_owned(), palette::Body::Fx(fx)));
            effect.to_owned()
        });
        let into = self.desk.column(ColumnId(column))?;
        let id = into.entries.iter().map(|e| e.id.0).max().map_or(1, |most| most + 1);
        let entry = playback::Entry {
            id: EntryId(id),
            name: if into.entries.iter().any(|e| e.name == effect) {
                format!("{effect} {id}")
            } else {
                effect.to_owned()
            },
            content: playback::Content::Palette {
                palette: palette::PaletteRef {
                    kind: palette::PaletteKind::Fx,
                    name,
                },
            },
            mode: playback::Mode::Latch,
            releases_all: false,
            tags: Vec::new(),
        };
        self.desk = self
            .desk
            .apply(&DeskAction::AddDeskEntry {
                column: ColumnId(column),
                entry,
                index: usize::MAX,
            })
            .ok()?;
        self.rebuild();
        Some(id)
    }

    /// A press on the phone's desk (apps/studio `launcher::desk_press`).
    fn desk_press(&mut self, press: DeskPress) {
        let action = match press {
            DeskPress::Select { column, entry } => PlaybackAction::SelectEntry {
                column: ColumnId(column),
                entry: EntryId(entry),
            },
            DeskPress::Flash { column, entry, down } => PlaybackAction::FlashEntry {
                column: ColumnId(column),
                entry: EntryId(entry),
                down,
            },
            DeskPress::Release { column } => PlaybackAction::ReleaseColumn { column: ColumnId(column) },
            DeskPress::Lock { column, on } => PlaybackAction::LockColumn {
                column: ColumnId(column),
                on,
            },
            DeskPress::Param { column, param, value } => {
                let param = match param {
                    DeskParam::Level => Param::Level,
                    DeskParam::Rate => Param::Rate,
                    DeskParam::Size => Param::Size,
                    DeskParam::Phase => Param::Phase,
                    DeskParam::Fade => Param::Fade,
                };
                PlaybackAction::SetColumnParam {
                    column: ColumnId(column),
                    param,
                    value,
                }
            }
            DeskPress::ReleaseAll => PlaybackAction::ReleaseAll,
            DeskPress::MakeDesk | DeskPress::RefreshDesk => {
                let mut stage = Stage::clone(&self.stage);
                let refresh = matches!(press, DeskPress::RefreshDesk).then_some(&self.desk);
                self.desk = make_desk(&mut stage, &self.patch, &self.fixtures, &mut self.palettes, &self.scenes, refresh);
                self.stage = Arc::new(stage);
                self.rebuild();
                return;
            }
        };
        self.quietly(&action);
    }
}

/// A starting desk from the rig, the stage's effects and scenes (the
/// engine's `desk_from_rig`): its palettes added to `palettes`, its hits'
/// scenes to the stage. `refresh`: given to that desk (what it lacks added).
fn make_desk(
    stage: &mut Stage,
    patch: &patch::Patch,
    fixtures: &fixture::FixtureLibrary,
    palettes: &mut palette::Palettes,
    scenes: &[String],
    refresh: Option<&Desk>,
) -> Desk {
    let library = &stage.profile.effects;
    let effects: Vec<(String, bool)> = library.iter().map(|(name, recipe)| (name.clone(), recipe.timing.once)).collect();
    // Each group's FX column only what its fixtures can show.
    let needs = |name: &str| {
        let (moves, beam, strobe) = library.get(name).map(show_cook::items::effect_needs).unwrap_or_default();
        desk_items::Needs { moves, beam, strobe }
    };
    let made = desk_items::starting_desk_needing(patch, fixtures, palettes, &effects, &needs, scenes);
    for made_palette in made.palettes {
        if !palettes
            .palettes
            .iter()
            .any(|p| p.kind() == made_palette.kind() && p.name == made_palette.name)
        {
            palettes.palettes.push(made_palette);
        }
    }
    for (name, scene) in made.scenes {
        stage.scenes.insert(name, scene);
    }
    match refresh {
        Some(desk) => desk_items::refreshed(desk, &made.desk),
        None => made.desk,
    }
}

/// The desk's lights: the desk as an item, evaluated live.
fn build(stage: &Arc<Stage>, desk: &Desk, live: &Live, palettes: &palette::Palettes, tempo: &TempoMap, rate: SampleRate) -> ItemLights {
    let items = desk_items::played(&[], desk, live, palettes, tempo, DESK);
    let lists = show_cook::items::lists(&[]);
    ItemLights::rebuild(
        &PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &items,
            tempo,
            rate,
            hz: HZ,
            hand: None,
        },
        0,
    )
    .with_safety(&light_safety::SafetyRules::default())
}

#[cfg(test)]
mod tests;
