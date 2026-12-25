//! Ignition's lights, worked out in the page that shows them (a browser's,
//! with no Studio engine): the venue's stage with the effect library laid
//! over it, a desk made from the rig, what's pressed on it, and the busk,
//! evaluated to DMX frames by the same evaluator the engine plays the desk
//! by (`show_cook::live_items`, the desk as one more item: `desk_items`).
//!
//! The engine's lighting part (apps/studio/engine-assembly `parts/lighting.rs`,
//! `lighting_item_player::LightingSource`) does this over the DMX wire. Here
//! time is the page's clock, or, with a song's show loaded ([`song`]), the
//! song's: the show plays under the desk as on the app, and while the song
//! is stopped the show is held where it was and the desk plays on.
//!
//! The busk's drives are done as apps/studio's `lights_busk::drive` does
//! them (what an ask changes of the desk is `ignition-desk`'s, for both),
//! and the pages' other asks as its `ask` ([`Ignition::ask`]). Not here:
//! the stage view's (`View`, `Audition`), another venue, AUTO's planner
//! (it's the busk's holder's).

mod asks;
pub mod library;
mod song;
pub mod venue;
mod wire;

use std::sync::Arc;

use launcher_model::busk::{Busk, BuskPress, Drive};
use launcher_model::desk::{DeskParam, DeskPress, FxRun, PhoneDesk};
use launcher_model::live_fx::FxItem;
use playback::{ColumnId, Desk, EntryId, Live, Owner, Param, PlaybackAction};
use show_cook::Stage;
use show_cook::live::Frame;
use show_cook::live_items::{ItemLights, PlayingItems, ShowAs, prepare_overlay};
use show_cook::tick::Evaluate as _;
use tempo_map::TempoMap;
use time::SampleRate;

pub use song::At;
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
    /// What plays under the desk: a song's show, or nothing.
    under: song::Under,
    /// The stage, desk and palettes the rig opened with, kept while a
    /// song's own stand in their place.
    home: Option<(Arc<Stage>, Desk, palette::Palettes)>,
    /// What the lights need made again after a press.
    due: Due,
    /// Presses are being batched (a drive's many column presses): that is
    /// done once at the end, not after each.
    batching: bool,
    /// The busk is held by the page ([`Ignition::asks_from_page`]), which
    /// runs its clock.
    paged: bool,
    /// The hits and fills down since when, and the releases waiting for
    /// theirs to play out ([`launcher_model::busk::HIT_PLAYS_FOR_MS`]), milliseconds.
    down: Vec<(FxItem, f64)>,
    later: Vec<(f64, FxItem, Drive)>,
    history: desk_items::look_history::LookHistory,
    /// What the frame goes out through: the grand master, a freeze.
    wire: wire::Wire,
    /// Counted up by each change of the desk, its palettes or what's live.
    changes: u64,
}

/// What of the lights is made again: the desk's part over the show, or all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
enum Due {
    #[default]
    Nothing,
    Desk,
    All,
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
        let lights = ItemLights::silent(stage.clone(), rate, HZ);
        let wire = wire::Wire::of(&patch, &fixtures);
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
            under: song::Under::default(),
            home: None,
            due: Due::default(),
            batching: false,
            paged: false,
            down: Vec::new(),
            later: Vec::new(),
            history: desk_items::look_history::LookHistory::default(),
            wire,
            changes: 0,
        };
        // Colour slots for the desk, as the app gives a show with none.
        ignition.repaint(&ignition_desk::edits::default_scheme(&ignition.palettes));
        ignition.build();
        // As the app opens: never a hold at launch, the show is seen.
        ignition.busk.hold = None;
        ignition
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
    pub fn phone_desk(&self) -> PhoneDesk {
        let mut desk = ignition_desk::desk_of(&self.desk, &self.palettes, &self.live);
        ignition_desk::fill(&mut desk, &self.desk, &self.palettes, self.effects.clone());
        (desk.can_undo, desk.can_redo) = self.history.can(&self.desk);
        desk
    }

    /// Goes up with each change of what [`Self::phone_desk`] says.
    #[must_use]
    pub const fn changes(&self) -> u64 {
        self.changes
    }

    /// The desk's frame at `now` (milliseconds on the page's clock), after
    /// what the busk runs on time has moved.
    pub fn frame(&mut self, now: f64) -> &Frame {
        self.frame_or_song(now, At::default())
    }

    /// The frame at `now` (milliseconds on the page's clock), with `song`
    /// where the song is when its show is loaded.
    pub fn frame_or_song(&mut self, now: f64, song: At) -> &Frame {
        let started = *self.started.get_or_insert(now);
        let wall_dt = ((now - self.last).max(0.0) / 1000.0) as f32;
        self.last = now;
        let clock = (now - started).max(0.0) / 1000.0;
        if let Some(shift) = self.under.follow(clock, song) {
            // The show is held, or goes on from where the song is: what the
            // hands hold is moved with the clock it's timed on.
            song::shift(&mut self.live, shift);
            self.due = self.due.max(if self.under.cut { Due::All } else { Due::Desk });
            self.rebuild();
        }
        let (due, later) = std::mem::take(&mut self.later).into_iter().partition(|(at, ..)| *at <= now);
        self.later = later;
        let mut drives: Vec<Drive> = Vec::from_iter(due).into_iter().map(|(_, _, drive)| drive).collect();
        if !self.paged {
            drives.extend(self.busk.tick(now));
        }
        if !drives.is_empty() {
            self.drive(drives);
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a frame number from a non-negative time"
        )]
        let k = (self.under.at * f64::from(HZ)) as u64;
        self.wire.out(self.lights.evaluate_with(k, wall_dt), self.live.masters.intensity)
    }

    /// A press on the desk, by the contract's rule; the lights have it
    /// from the next frame.
    ///
    /// # Errors
    /// The press doesn't apply (`playback::PlaybackError`).
    pub fn press(&mut self, press: &PlaybackAction) -> Result<(), playback::PlaybackError> {
        if let PlaybackAction::Freeze { level } = press {
            self.wire.freeze(*level);
            return Ok(());
        }
        let now = self.under.at;
        let live = desk_items::expire_from(&self.live, self.under.starts(), &self.tempo, now);
        let next = live.apply(&self.desk, press, &self.by, now)?;
        if next != self.live {
            self.live = next;
            self.due = self.due.max(Due::Desk);
            self.rebuild();
        }
        Ok(())
    }

    /// A press on the busk's controls, done.
    pub fn busk_press(&mut self, press: BuskPress) {
        // A master moved elsewhere (an agent, another window) isn't put back
        // by moving another.
        let now = self.live.masters;
        self.busk.masters = launcher_model::busk::Masters {
            intensity: now.intensity,
            fx_size: now.fx_size,
            fx_speed: now.fx_speed,
        };
        let drives = self.busk.press(press);
        self.drive(drives);
    }

    /// What's due made, unless presses are being batched.
    fn rebuild(&mut self) {
        if self.batching {
            return;
        }
        if std::mem::take(&mut self.due) == Due::All {
            self.build();
        } else {
            self.lay_desk();
        }
    }

    /// The desk's part of the lights made again and laid over the show; all
    /// of it when a hold takes presses of the show's out, or gives them back.
    fn lay_desk(&mut self) {
        self.changes += 1;
        let holds = desk_items::holds(&self.live, self.under.starts(), &self.tempo);
        let cuts = holds.keys().any(|column| self.under.starts().contains_key(column));
        if cuts || self.under.cut {
            self.build();
            return;
        }
        let item = desk_items::item(&self.desk, &self.live, &self.palettes, &holds, &self.tempo, DESK);
        let mut overlay = prepare_overlay(&self.stage, &self.under.lists, item, &self.tempo, self.lights.start())
            .showing(self.shown(), playback::RESYNC_SECONDS);
        self.lights.take_hand(&mut overlay);
    }

    /// The lights built from what's pressed now, the fades running carried
    /// over.
    fn build(&mut self) {
        self.changes += 1;
        self.due = Due::Nothing;
        let holds = desk_items::holds(&self.live, self.under.starts(), &self.tempo);
        self.under.cut = holds.keys().any(|column| self.under.starts().contains_key(column));
        let items: Vec<item::Item> = self
            .under
            .items
            .iter()
            .map(|item| desk_items::resolve_item(item, &self.desk, &self.palettes, &holds, &self.tempo))
            .collect();
        let item = desk_items::item(&self.desk, &self.live, &self.palettes, &holds, &self.tempo, DESK);
        let playing = PlayingItems {
            stage: self.stage.clone(),
            lists: &self.under.lists,
            items: &items,
            tempo: &self.tempo,
            rate: self.rate,
            hz: HZ,
            hand: None,
        };
        let lights = ItemLights::rebuild(&playing, 0);
        let overlay = prepare_overlay(&self.stage, &self.under.lists, item, &self.tempo, lights.start())
            .showing(self.shown(), playback::RESYNC_SECONDS);
        let mut next = lights.with_overlay(overlay).with_safety(&self.under.safety);
        next.carry_from(&mut self.lights);
        self.lights = next;
    }

    /// How the show under the desk is seen now.
    const fn shown(&self) -> ShowAs {
        if self.live.over_show {
            ShowAs::Hidden
        } else if self.live.manual || self.under.held() {
            ShowAs::Held
        } else {
            ShowAs::Seen
        }
    }

    /// `steps` of the palettes', those that apply: laid on the stage.
    fn repaint(&mut self, steps: &[palette::PaletteAction]) {
        if steps.is_empty() {
            return;
        }
        for step in steps {
            match self.palettes.apply(step) {
                Ok(next) => self.palettes = next,
                Err(why) => tracing::debug!(?step, %why, "a palette edit that doesn't apply"),
            }
        }
        self.lay_palettes();
        // The show's own clips are coloured by them too.
        self.due = Due::All;
        self.rebuild();
    }

    fn lay_palettes(&mut self) {
        let mut stage = Stage::clone(&self.stage);
        light_show::contract::lay_palettes(&self.palettes, &mut stage.profile, &mut stage.palettes, &mut stage.beams);
        self.stage = Arc::new(stage);
    }

    /// What the pages of a page holding the busk itself asked, its busk as
    /// it stands there (it runs its clock).
    pub fn asks_from_page(&mut self, busk: Option<Busk>, asks: Vec<launcher_model::live_fx::LightAsk>) {
        if let Some(busk) = busk {
            self.busk = busk;
            self.paged = true;
        }
        self.batched(|ignition| asks.into_iter().for_each(|one| ignition.ask(one)));
    }

    /// What the busk asks, done (apps/studio `lights_busk::drive_with`).
    fn drive(&mut self, drives: Vec<Drive>) {
        self.batched(|ignition| ignition.drive_each(drives));
    }

    /// `work` with every rebuild it asks for done once, at its end.
    fn batched<T>(&mut self, work: impl FnOnce(&mut Ignition) -> T) -> T {
        let outer = !std::mem::replace(&mut self.batching, true);
        let done = work(self);
        if outer {
            self.batching = false;
            if self.due > Due::Nothing {
                self.rebuild();
            }
        }
        done
    }

    fn drive_each(&mut self, drives: Vec<Drive>) {
        let relay = self.busk.talking && drives.iter().any(|d| d.replaces_stage() || *d == Drive::Talking(true));
        let held = drives.iter().any(|d| matches!(d, Drive::Hold { .. }));
        let cues = match self.busk.cues {
            launcher_model::busk::SongCues::All => playback::SongCues::All,
            launcher_model::busk::SongCues::Hits => playback::SongCues::Hits,
            launcher_model::busk::SongCues::Off => playback::SongCues::Off,
        };
        let switched = drives.iter().any(|d| matches!(d, Drive::SongCues(_)));
        for one in drives {
            self.drive_one(one);
        }
        if relay {
            self.talking(true);
        }
        if switched || cues != playback::SongCues::All {
            self.lock(cues);
        }
        if held {
            // Every column a hold has live, so no cue of the song's takes one back.
            self.lock(playback::SongCues::Off);
            self.quietly(&PlaybackAction::HoldOverShow { on: true });
        }
    }

    fn lock(&mut self, cues: playback::SongCues) {
        for lock in self.live.locks_for(&self.desk, cues) {
            // What a hold took is its own until it's let go.
            if self.busk.hold.is_some() && matches!(lock, PlaybackAction::LockColumn { on: false, .. }) {
                continue;
            }
            self.quietly(&lock);
        }
    }

    fn talking(&mut self, on: bool) {
        let presses = ignition_desk::talking(&self.patch, &self.palettes, &self.phone_desk(), &self.busk.leads, on);
        self.desk_presses(presses);
    }

    fn recall(&mut self, look: playback::LookId, (energy, focus, fade): (f32, f32, f32)) {
        self.quietly(&PlaybackAction::RecallLook {
            look,
            energy,
            focus,
            fade: (fade > 0.0).then_some(fade),
            keep: Vec::new(),
        });
        // Its effects run at their own speed: at half or double time, as the
        // pad says (`Drive::Speed` only comes as it's pressed).
        if self.busk.time != launcher_model::busk::TimeScale::Normal {
            // A protected column kept its own through the recall.
            let kept: Vec<u32> = self.desk.columns.iter().filter(|c| c.protected).map(|c| c.id.0).collect();
            let mut presses = self.phone_desk().speed_presses(self.busk.time.factor());
            presses.retain(|one| !matches!(one, DeskPress::Param { column, .. } if kept.contains(column)));
            self.desk_presses(presses);
        }
    }

    fn drive_one(&mut self, drive: Drive) {
        match drive {
            Drive::Hold { hold, fade } => match self.desk.look_named(hold.name()).map(|look| look.id) {
                Some(look) => self.recall(look, (self.busk.energy, self.busk.focus, fade)),
                None => self.desk_presses(self.phone_desk().hold_presses(hold, fade)),
            },
            Drive::Look { look, energy, focus, fade } => {
                if let Some(id) = self.look_on_desk(&look) {
                    self.recall(id, (energy, focus, fade));
                    let leads = self.busk.leads.clone();
                    let front = ignition_desk::aimed(&self.patch, &self.palettes, &self.phone_desk(), &look, focus, &leads);
                    self.desk_presses(front);
                }
            }
            Drive::Release => self.desk_press(DeskPress::ReleaseAll),
            // A hold let go: what it took, then the show seen again.
            Drive::HoldOff { hold } => {
                let mut columns: Vec<u32> = self.live.columns.iter().filter(|(_, c)| c.locked).map(|(id, _)| id.0).collect();
                columns.extend(self.phone_desk().hold_columns(hold));
                columns.sort_unstable();
                columns.dedup();
                self.desk_presses(columns.into_iter().map(|column| DeskPress::Release { column }));
                self.quietly(&PlaybackAction::HoldOverShow { on: false });
            }
            Drive::Hit { ref item, down } | Drive::Fill { ref item, down } => {
                if self.plays_out(item, down, &drive) {
                    self.hit(item, down);
                }
            }
            Drive::Build { item, strength } => {
                let desk = self.phone_desk();
                if strength <= 0.0 {
                    self.run_fx(desk.item_presses(&item, true));
                }
                self.desk_presses(desk.strength_presses(&item, strength));
            }
            Drive::BuildEnd { item } => {
                let desk = self.phone_desk();
                self.run_fx(desk.item_presses(&item, false));
                // As strong as it was let go at, its columns would play every
                // hit after it that faint. An effect falls away at that.
                if matches!(item, FxItem::Entry(_)) {
                    self.desk_presses(desk.strength_presses(&item, 1.0));
                }
            }
            Drive::Speed(by) => self.desk_presses(self.phone_desk().speed_presses(by)),
            Drive::Desk(presses) => self.desk_presses(presses),
            Drive::Masters(m) => self.quietly(&PlaybackAction::SetMasters {
                intensity: Some(m.intensity),
                fx_size: Some(m.fx_size),
                fx_speed: Some(m.fx_speed),
            }),
            Drive::Freeze(level) => self.quietly(&PlaybackAction::Freeze { level }),
            Drive::Colour { preset, colour } => {
                if let Some(preset) = self.phone_desk().presets.get(preset) {
                    self.repaint(&ignition_desk::edits::colour_preset(&self.palettes, preset, colour));
                }
            }
            Drive::Leads(leads) => {
                let desk = self.phone_desk();
                let lit = ignition_desk::lead_groups(&self.patch, &self.palettes, &desk, &leads);
                self.desk_presses(desk.focus_layer(self.busk.focus, &lit));
                self.desk_presses(desk.lead_aim(&leads));
            }
            Drive::Talking(false) => self.talking(false),
            // Laid on once, over whatever the others took (`drive_each`).
            Drive::Talking(true) | Drive::SongCues(_) => {}
            // The stage view's own.
            Drive::View(_) | Drive::Audition(_) => {}
        }
    }

    /// Whether a hit's or fill's press or release is done now: a tap's
    /// release waits until the hit has played out.
    fn plays_out(&mut self, item: &FxItem, down: bool, drive: &Drive) -> bool {
        if down {
            self.later.retain(|(_, waiting, _)| waiting != item);
            self.down.retain(|(was, _)| was != item);
            self.down.push((item.clone(), self.last));
            return true;
        }
        let Some(at) = self
            .down
            .iter()
            .find(|(was, _)| was == item)
            .map(|(_, at)| at + launcher_model::busk::HIT_PLAYS_FOR_MS)
        else {
            return true;
        };
        if self.last < at {
            self.later.push((at, item.clone(), drive.clone()));
            return false;
        }
        self.down.retain(|(was, _)| was != item);
        true
    }

    /// A hit or fill, on the roles a library look's energy and focus reach
    /// and as strong as its curve says; on the whole desk for another look.
    fn hit(&mut self, item: &FxItem, down: bool) {
        let desk = self.phone_desk();
        let Some((groups, strength)) = ignition_desk::shaped(&self.patch, &self.busk) else {
            self.run_fx(desk.item_presses(item, down));
            return;
        };
        self.run_fx(desk.item_presses_on(item, down, &groups));
        let level = if down { strength } else { 1.0 };
        self.desk_presses(self.phone_desk().strength_presses_on(item, level, &groups));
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
        let (edits, id) = ignition_desk::edits::effect(&self.desk, &self.palettes, column, effect)?;
        self.edit(edits);
        Some(id)
    }

    fn desk_presses(&mut self, presses: impl IntoIterator<Item = DeskPress>) {
        self.batched(|ignition| presses.into_iter().for_each(|one| ignition.desk_press(one)));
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
                self.due = Due::All;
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

#[cfg(test)]
mod tests;
