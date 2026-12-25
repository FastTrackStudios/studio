//! Ignition's live pages, wired to the engine: what the busk asks
//! ([`Drive`]) made `playback.*`, `desk.*` and `palette.*` actions, the
//! pages' other asks ([`LightAsk`]), the clock that moves what runs on time
//! (a build's length, the groove's ring, the ending, the next beat, AUTO),
//! and the phone desk's live parts (the looks, the tags, the library, the
//! colour presets, the venue's points). The busk itself is
//! `launcher_model::busk`; this is the glue (features/lighting/WIRING.md,
//! "Busking").

use dioxus::prelude::*;
use ignition_desk::edits::Edits;
use launcher_model::busk::{Busk, Drive};
use launcher_model::desk::{DeskPress, FxRun, PhoneDesk};
use launcher_model::live_fx::{FxItem, LightAsk};
use launcher_model::live_play::AutoAsk;
use launcher_model::navigation::Tab;
use playback::{ColumnId, DeskAction, EntryId, LookId, PlaybackAction};

use crate::screen::Screen;

/// Opens an Ignition tab (the look chip's Looks, the colour chip's
/// Colour Presets): the launcher's.
#[derive(Clone, Copy)]
pub struct OpenTab(pub Callback<Tab>);

/// The effect library's effects, by name, with the words a live palette
/// selects them by (their Ignition tags, else their family): an
/// `effect_library.list_effect_files` read (none where nothing serves it).
fn library(screen: &Screen) -> Vec<(String, Vec<String>)> {
    let read = screen.read_action(actions::Action::EffectLibrary(effect_library::EffectLibraryAction::ListEffectFiles));
    let Some(value) = read else { return Vec::new() };
    value
        .as_array()
        .map(|all| {
            all.iter()
                .filter(|each| each.get("plays").and_then(serde_json::Value::as_bool) != Some(false))
                // A song's old name for a library effect never plays live.
                .filter(|each| each.get("alias").is_none_or(serde_json::Value::is_null))
                .filter_map(|each| {
                    // The file's own Ignition tags (kind, weight, tags), else its family's words.
                    let own: Vec<String> = each
                        .get("tags")
                        .and_then(|t| t.as_array())
                        .map(|t| t.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect())
                        .unwrap_or_default();
                    let family = || each.get("family").and_then(|f| f.as_str()).unwrap_or_default().to_lowercase();
                    let tags = if own.is_empty() {
                        family().split_whitespace().map(str::to_owned).collect()
                    } else {
                        own
                    };
                    Some((each.get("name")?.as_str()?.to_owned(), tags))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The phone desk's live parts, from the show's desk, its palettes, the
/// paired venue and the effect library.
pub fn fill(screen: &Screen, desk: &mut PhoneDesk) {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    let show = &project.show.desk;
    ignition_desk::fill(desk, show, &rig.show.palettes, library(screen));
    (desk.can_undo, desk.can_redo) = screen.look_history.borrow().can(show);
    desk.show = project.items.all().iter().any(|item| item.kind == lighting_item::KIND);
    // The person's generic live actions over the factory's (a file that
    // doesn't read is left out: the factory's plays).
    desk.user_actions = dirs::data_dir()
        .map(|data| ignition_library::actions::read_user_folder(&ignition_library::actions::user_folder(&data)).0)
        .unwrap_or_default();
}

/// The library's roles, each with the paired venue's groups that play it.
fn library_roles(screen: &Screen) -> std::collections::BTreeMap<String, Vec<String>> {
    ignition_desk::library_roles(&show_import::pairing::rig(&screen.project.read()).patch)
}

/// What a busk's change asks of the desk, done with the busk as it is after.
fn play(screen: &Screen, mut busk: Signal<Busk>, change: impl FnOnce(&mut Busk) -> Vec<Drive>) {
    let mut next = busk.peek().clone();
    let drives = change(&mut next);
    if next != *busk.peek() {
        busk.set(next.clone());
    }
    drive(screen, &next, drives);
}

/// A library look on the desk and playing (`LightAsk::FromLibrary`): seeded
/// from the library through the venue's roles where the desk has no look
/// of its name (the effects its continuous layer needs added to the desk
/// first), its default colour preset written in, then landed as a person's
/// press would (GO MODE holds it like any look).
fn from_library(screen: &Screen, busk: Signal<Busk>, id: &str) {
    let library = ignition_library::Library::shared();
    let Some(look) = library.looks.get(id) else { return };
    if look.kind != "overlay"
        && let Some(preset) = library_look_on_desk(screen, id)
            .and_then(|seeded| seeded.preset)
            .and_then(|p| library.presets.get(&p))
    {
        library_preset(screen, preset);
    }
    play(screen, busk, |busk| busk.take_library_look(id, launcher_view::now_ms()));
}

/// The look Ignition opens on when nothing else is up: the factory
/// library's Walk-in (owner, 2026-12-15: the room before the show). A hold,
/// so hits wait for a look; Default is the library's playable stage.
pub const DEFAULT_LOOK: &str = "walk-in";

/// What a show brings that a session with none of it lacks, as the steps
/// that give it (owner, 2026-12-15: Ignition opens lit and its presses
/// play): the default venue paired (Room 138,
/// [`crate::stage_pane::REALTIME_VENUE`]), a colour scheme in use, and the
/// desk made from the rig. Only what's missing: a session that has each
/// keeps its own.
#[must_use]
pub fn default_steps(project: &project::ProjectState) -> Vec<actions::Action> {
    let mut steps = Vec::new();
    // No fixtures to play: none paired (a session can name a venue whose
    // rig it never took in; `venue_of` reads the name).
    if show_import::pairing::rig(project).patch.fixtures().next().is_none() {
        steps.push(actions::Action::PatchImport(patch::PatchImport::ImportVenue {
            venue: crate::stage_pane::REALTIME_VENUE.to_owned(),
            profile: None,
        }));
    }
    steps.extend(
        ignition_desk::edits::default_scheme(&project.show.palettes)
            .into_iter()
            .map(actions::Action::Palette),
    );
    if project.show.desk.columns.is_empty() {
        steps.push(actions::Action::DeskConvert(playback::DeskConvert::DeskFromRig));
    }
    // Something to play the lights: the rig's output comes from a lighting
    // item's player (the engine's graph has the lighting outlet only for a
    // track that holds one), so a session with none lights nothing, the
    // desk's presses included. One empty item, on a track of its own.
    if !project.items.all().iter().any(|item| item.kind == lighting_item::KIND) {
        let track = track::TrackId(project.tracks.all().iter().map(|t| t.id.0).max().map_or(1, |most| most + 1));
        let item = item::ItemId(project.items.all().iter().map(|i| i.id.0).max().map_or(1, |most| most + 1));
        steps.push(actions::Action::Track(track::TrackAction::AddTrack {
            track: track::Track::new(track, "Lights"),
        }));
        steps.push(actions::Action::Item(item::ItemAction::AddItem {
            item: item::Item::new(item, track, lighting_item::KIND, 0.0, LIGHTS_SPAN),
        }));
    }
    steps
}

/// How long the lights' item runs from the start: a day, past any Realtime.
const LIGHTS_SPAN: f64 = 24.0 * 60.0 * 60.0;

/// Another default venue (`launcher_model::live_fx::VENUES`): the desk and
/// its looks taken away, the venue paired and a desk made from its rig, then
/// the look that was playing seeded and played again on it.
fn switch_venue(screen: &Screen, busk: Signal<Busk>, venue: &str) {
    let project = screen.project.peek().clone();
    let library = ignition_library::Library::shared();
    let playing = busk.peek().look.clone();
    let look = playing
        .as_deref()
        .and_then(|name| library.looks.iter().find(|(_, look)| look.name == name).map(|(id, _)| id.clone()))
        .unwrap_or_else(|| DEFAULT_LOOK.to_owned());
    let mut steps: Vec<actions::Action> = project
        .show
        .desk
        .looks
        .iter()
        .map(|one| actions::Action::Desk(DeskAction::RemoveLook { look: one.id }))
        .collect();
    steps.extend(
        project
            .show
            .desk
            .columns
            .iter()
            .map(|column| actions::Action::Desk(DeskAction::RemoveColumn { id: column.id })),
    );
    steps.push(actions::Action::PatchImport(patch::PatchImport::ImportVenue {
        venue: venue.to_owned(),
        profile: None,
    }));
    steps.push(actions::Action::DeskConvert(playback::DeskConvert::DeskFromRig));
    // The front layer was worked out for the old desk's columns.
    LAYER.with_borrow_mut(|kept| *kept = None);
    let screen = screen.clone();
    spawn(async move {
        for step in steps {
            if let Err(why) = run_here_or_engine(&screen, step.clone()) {
                tracing::warn!(step = %step.name(), %why, "venue switch: refused");
            }
        }
        for _ in 0..50 {
            if !screen.project.peek().show.desk.columns.is_empty() {
                break;
            }
            futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
        }
        let mut busk = busk;
        // A hold stays up (a black out isn't ended by a change of venue): laid
        // on the new desk first, then the look under it put there for when it
        // lets go.
        let held = busk.peek().hold;
        if let Some(hold) = held {
            let now = busk.peek().clone();
            drive(&screen, &now, vec![Drive::Hold { hold, fade: 0.0 }]);
            library_look_on_desk(&screen, &look);
            if playing.is_some() {
                busk.write().look = library.looks.get(&look).map(|look| look.name.clone());
            }
            return;
        }
        // The look the busk had is the same by name: let go of it first, so
        // playing it again lands (on the new desk's columns).
        busk.write().look = None;
        from_library(&screen, busk, &look);
    });
}

/// Realtime made ready to play: [`default_steps`] run, then, once the desk
/// has its columns, the default look up (when nothing is up yet).
pub fn realtime_defaults(screen: &Screen, busk: Signal<Busk>) {
    let screen = screen.clone();
    spawn(async move {
        // In order, each retried until the engine takes it: its lighting
        // part answers a moment after the window opens ("this engine
        // doesn't run patch_import.import_venue" before then).
        // Taken out first: a step writes the project this would hold borrowed.
        let steps = default_steps(&screen.project.peek());
        for step in steps {
            for _ in 0..100 {
                match run_here_or_engine(&screen, step.clone()) {
                    Ok(_) => break,
                    Err(why) => {
                        tracing::debug!(step = %step.name(), %why, "realtime defaults: not yet");
                        futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
                    }
                }
            }
        }
        // The desk lands in the window's project a few frames later.
        for _ in 0..50 {
            if !screen.project.peek().show.desk.columns.is_empty() {
                break;
            }
            futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
        }
        // The look the busk names (it remembers the last), else the default,
        // played on this desk: let go of first, so playing it lands.
        if !screen.project.peek().show.desk.columns.is_empty() {
            let library = ignition_library::Library::shared();
            let named = busk.peek().look.clone();
            let look = named
                .as_deref()
                .and_then(|name| library.looks.iter().find(|(_, look)| look.name == name).map(|(id, _)| id.clone()))
                .unwrap_or_else(|| DEFAULT_LOOK.to_owned());
            let mut busk = busk;
            busk.write().look = None;
            from_library(&screen, busk, &look);
        }
        // Realtime's clock running: effects, hits and fills move on the
        // transport's time, which stands still while it's stopped.
        // Asked quietly: the window hears of a transport already running a
        // moment after the engine refuses to start it twice.
        if !screen.transport.peek().playing
            && let Err(why) = screen.run_request(transport::TransportAction::Play.into())
        {
            tracing::debug!(%why, "realtime defaults: not played");
        }
    });
}

/// `action` run as this window's person: the window's, else, when the window
/// doesn't serve it (pairing a venue, making the desk: the engine's lighting
/// part), the engine's, as the control socket does (`control::Host::run`).
fn run_here_or_engine(screen: &Screen, action: actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
    match screen.run_request(action.clone()) {
        Err(actions::Refusal::Action(actions::ActionError::NotServed { name })) => {
            let Some(hub) = screen.platform.hub.as_ref() else {
                return Err(actions::Refusal::Action(actions::ActionError::NotServed { name }));
            };
            let engine = hub.borrow().engine().clone();
            let by = screen.studio().borrow().who().author;
            engine.run(actions::Request { by, action })
        }
        ran => ran,
    }
}

/// Library look `id` on the desk: seeded through the venue's roles and
/// added when the desk has no look of its name (the effects its
/// continuous layer needs added first). What it seeds, either way.
fn library_look_on_desk(screen: &Screen, id: &str) -> Option<launcher_model::library_looks::Seeded> {
    use launcher_model::library_looks::seed;
    let library = ignition_library::Library::shared();
    let look = library.looks.get(id)?;
    let roles = library_roles(screen);
    let desk = || {
        let mut desk = crate::launcher::phone_desk(screen);
        fill(screen, &mut desk);
        desk
    };
    let mut now = desk();
    let mut seeded = seed(library, id, &now, &roles, None);
    if now.look_named(&look.name).is_none() {
        if let Some(missing) = seeded.as_ref().map(|s| s.missing.clone()).filter(|m| !m.is_empty()) {
            for (column, effect) in missing {
                add_effect_entry(screen, column, &effect);
            }
            now = desk();
            seeded = seed(library, id, &now, &roles, None);
        }
        if let Some(seeded) = &seeded {
            let add = ignition_desk::edits::library_look(&screen.project.peek().show.desk, seeded);
            screen.run_action(actions::Action::Desk(add));
        }
    }
    seeded
}

/// A library colour preset written into the `Live` scheme, played.
fn library_preset(screen: &Screen, preset: &ignition_library::Preset) {
    let steps = ignition_desk::edits::library_preset(&screen.project.peek().show.palettes, preset);
    if !steps.is_empty() {
        screen.run_actions(steps.into_iter().map(actions::Action::Palette).collect());
    }
}

/// Edits of the show that go together: one undo step.
fn edit(screen: &Screen, edits: ignition_desk::edits::Edits) {
    let steps: Vec<actions::Action> = edits
        .palettes
        .into_iter()
        .map(actions::Action::Palette)
        .chain(edits.desk.into_iter().map(actions::Action::Desk))
        .collect();
    if !steps.is_empty() {
        screen.run_actions(steps);
    }
}

/// An edit of the looks or the presets, kept to be taken back.
fn edit_looks(screen: &Screen, action: DeskAction) {
    screen.look_history.borrow_mut().asked(&screen.project.peek().show.desk, &action);
    screen.run_action(actions::Action::Desk(action));
}

/// The desk's groups lighting one of `leads`.
fn lead_groups(screen: &Screen, desk: &PhoneDesk, leads: &[String]) -> Vec<usize> {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    ignition_desk::lead_groups(&rig.patch, &rig.show.palettes, desk, leads)
}

/// A desk press, as the engine's action (the launcher's own mapping).
fn press(screen: &Screen, one: DeskPress) {
    crate::launcher::desk_press(screen, one);
}

/// An effect item's runs on the desk: presses as they are; a library
/// effect a column hasn't, added to it (an FX palette for it when the show
/// has none, and the entry: one undo step) and selected.
fn run_fx(screen: &Screen, runs: Vec<FxRun>) {
    for run in runs {
        match run {
            FxRun::Press(one) => press(screen, one),
            FxRun::Add { column, effect } => {
                if let Some(id) = add_effect_entry(screen, column, &effect) {
                    let _ = screen.run_playback(PlaybackAction::SelectEntry {
                        column: ColumnId(column),
                        entry: EntryId(id),
                    });
                }
            }
            // A one-shot the column has no entry for: flashed by name, the
            // desk (and the song) unchanged, the show not built again.
            FxRun::AddFlashed { column, effect } => {
                let _ = screen.run_playback(PlaybackAction::FlashEffect {
                    column: ColumnId(column),
                    effect,
                    down: true,
                });
            }
            FxRun::FlashEffectOff { column, effect } => {
                let _ = screen.run_playback(PlaybackAction::FlashEffect {
                    column: ColumnId(column),
                    effect,
                    down: false,
                });
            }
        }
    }
}

/// A library effect added to `column` as an entry (an FX palette for it
/// when the show has none, and the entry: one undo step), not selected:
/// the entry's number.
fn add_effect_entry(screen: &Screen, column: u32, effect: &str) -> Option<u32> {
    let made = {
        let show = &screen.project.peek().show;
        ignition_desk::edits::effect(&show.desk, &show.palettes, column, effect)
    };
    let (edits, id) = made?;
    edit(screen, edits);
    Some(id)
}

/// The saved look of `name`, by number.
fn look_id(screen: &Screen, name: &str) -> Option<LookId> {
    screen.project.peek().show.desk.look_named(name).map(|look| look.id)
}

/// What the busk asks, done: each [`Drive`] as the engine's actions.
pub fn drive(screen: &Screen, busk: &Busk, drives: Vec<Drive>) {
    NOW.set(Some(busk.clone()));
    drive_with(screen, busk, drives, None);
}

/// The column a desk press plays on, when it plays on one.
fn pressed_column(press: &DeskPress) -> Option<u32> {
    match press {
        DeskPress::Select { column, .. }
        | DeskPress::Flash { column, .. }
        | DeskPress::Release { column }
        | DeskPress::Lock { column, .. }
        | DeskPress::Param { column, .. } => Some(*column),
        _ => None,
    }
}

thread_local! {
    /// How many times the stage was taken: a look tried again until the engine
    /// has it is given up when something else took it meanwhile.
    static TAKEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The busk as it last drove: what a look tried again is laid by.
    static NOW: std::cell::RefCell<Option<Busk>> = const { std::cell::RefCell::new(None) };
}

/// The front layer of `look` by `focus`, unless the look has its own there:
/// worked out from `desk`, kept ([`LAYER`]) and laid.
fn front_layer(screen: &Screen, desk: &PhoneDesk, look: &str, focus: f32, leads: &[String]) {
    let presses = {
        let project = screen.project.read();
        let rig = show_import::pairing::rig(&project);
        ignition_desk::aimed(&rig.patch, &rig.show.palettes, desk, look, focus, leads)
    };
    let key = (look.to_owned(), focus.to_bits(), leads.to_vec(), columns_key(screen));
    LAYER.with_borrow_mut(|kept| *kept = Some((key, presses.clone())));
    presses.into_iter().for_each(|one| press(screen, one));
}

/// The desk's columns, by number and name: another song's may have them
/// otherwise.
fn columns_key(screen: &Screen) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for column in &screen.project.peek().show.desk.columns {
        (column.id, &column.name).hash(&mut hasher);
    }
    hasher.finish()
}

/// The desk as it is now, with its live parts.
fn desk_now(screen: &Screen) -> PhoneDesk {
    let mut desk = crate::launcher::phone_desk(screen);
    fill(screen, &mut desk);
    desk
}

/// A look just recalled runs its effects at its own speed: at half or double
/// time, as the pad says (`Drive::Speed` only comes as it's pressed).
fn in_time(screen: &Screen, time: launcher_model::busk::TimeScale) {
    if time != launcher_model::busk::TimeScale::Normal {
        // A protected column kept its own through the recall.
        let kept: Vec<u32> = {
            let project = screen.project.peek();
            project.show.desk.columns.iter().filter(|c| c.protected).map(|c| c.id.0).collect()
        };
        desk_now(screen)
            .running_speed_presses(time.factor())
            .into_iter()
            .filter(|one| pressed_column(one).is_none_or(|column| !kept.contains(&column)))
            .for_each(|one| press(screen, one));
    }
}

thread_local! {
    /// The front layer last laid, and the look, focus, leads and desk it was
    /// worked out for: an energy move alone lays it again as it was.
    static LAYER: std::cell::RefCell<Option<((String, u32, Vec<String>, u64), Vec<DeskPress>)>> = const { std::cell::RefCell::new(None) };
}

/// How long a hit or fill plays at least: a tap's release waits this long
/// after its press; held longer, it lets go when it's let go (owner,
/// 2026-12-15: a tap fired a flash too short to see).
const HIT_PLAYS_FOR: std::time::Duration = std::time::Duration::from_millis(600);

thread_local! {
    /// When each hit or fill went down, and which press that was: a tap's
    /// release waits for the hit to play out, and a newer press calls an
    /// older wait off.
    static DOWN: std::cell::RefCell<std::collections::HashMap<String, (std::time::Instant, u64)>> = std::cell::RefCell::default();
}

/// `drives` with each hit's or fill's early release taken out, and those
/// releases with how long each waits (and its item's key and press), as of
/// `now`: a press is noted, a release after [`HIT_PLAYS_FOR`] stays.
fn played_out(drives: Vec<Drive>, now: std::time::Instant) -> (Vec<Drive>, Vec<(Drive, std::time::Duration, String, u64)>) {
    let mut later = Vec::new();
    let kept = drives
        .into_iter()
        .filter(|drive| {
            let (Drive::Hit { item, down } | Drive::Fill { item, down }) = drive else {
                return true;
            };
            let key = format!("{item:?}");
            DOWN.with_borrow_mut(|downs| {
                if *down {
                    let press = downs.get(&key).map_or(0, |(_, n)| n + 1);
                    downs.insert(key, (now, press));
                    return true;
                }
                match downs.get(&key) {
                    Some(&(at, press)) if now.duration_since(at) < HIT_PLAYS_FOR => {
                        later.push((drive.clone(), HIT_PLAYS_FOR - now.duration_since(at), key, press));
                        false
                    }
                    _ => true,
                }
            })
        })
        .collect();
    (kept, later)
}

/// [`drive`], a hit or fill placed and sized by `shape` (an intent cue's
/// roles and strength) rather than by the look.
fn drive_with(screen: &Screen, busk: &Busk, drives: Vec<Drive>, shape: Option<&(Vec<String>, f32)>) {
    if drives.is_empty() {
        return;
    }
    // A hit or fill plays while it's held, and a tap's plays out: its
    // release waits until [`HIT_PLAYS_FOR`] after the press.
    let (drives, later) = played_out(drives, std::time::Instant::now());
    for (release, wait, key, press) in later {
        let (screen, busk, shape) = (screen.clone(), busk.clone(), shape.cloned());
        // The window's, not the page's it was tapped on: that one closed, its
        // hit would stay on.
        dioxus::core::spawn_forever(async move {
            futures_timer::Delay::new(wait).await;
            // Pressed again since: that press's own release lets it go.
            if DOWN.with_borrow(|downs| downs.get(&key).map(|(_, n)| *n)) == Some(press) {
                drive_with(&screen, &busk, vec![release], shape.as_ref());
            }
        });
    }
    if drives.is_empty() {
        return;
    }
    let needs_desk = drives.iter().any(|d| {
        !matches!(
            d,
            Drive::Freeze(_) | Drive::Release | Drive::Masters(_) | Drive::View(_) | Drive::Audition(_) | Drive::SongCues(_)
            // A look reads the desk only when its front layer isn't kept
            // (`LAYER`): an energy fader's moves build none.
            | Drive::Look { .. }
        )
    });
    // Built once, before the batch's presses, when any drive reads it; a
    // batch of the others (freeze, release, masters) skips the cost. An arm
    // that reaches for it anyway builds it then, so this list is only a
    // saving, never a way to panic on stage.
    let fresh = || desk_now(screen);
    let built = needs_desk.then(fresh);
    let late = std::cell::OnceCell::new();
    let desk = || built.as_ref().unwrap_or_else(|| late.get_or_init(fresh));
    if drives
        .iter()
        .any(|d| matches!(d, Drive::Hold { .. } | Drive::HoldOff { .. } | Drive::Look { .. } | Drive::Release))
    {
        TAKEN.set(TAKEN.get() + 1);
    }
    // Song cues switched in this batch: their locks are laid even under All.
    let switched = drives.iter().any(|d| matches!(d, Drive::SongCues(_)));
    // Talking on: laid over the stage again after anything that set it.
    let relay = busk.talking && drives.iter().any(|d| d.replaces_stage() || *d == Drive::Talking(true));
    // A hold in this batch: what it took is locked over the show, after all.
    let held = drives.iter().any(|d| matches!(d, Drive::Hold { .. }));
    // The batch's presses build the show once, at the end, not once each.
    let _built_once = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().hold_lighting_builds());
    for one in drives {
        match one {
            Drive::Hold { hold, fade } => match look_id(screen, hold.name()) {
                Some(look) => {
                    let _ = screen.run_playback(PlaybackAction::RecallLook {
                        look,
                        energy: busk.energy,
                        focus: busk.focus,
                        fade: (fade > 0.0).then_some(fade),
                        keep: Vec::new(),
                    });
                    in_time(screen, busk.time);
                }
                None => desk().hold_presses(hold, fade).into_iter().for_each(|one| press(screen, one)),
            },
            Drive::Look { look, energy, focus, fade } => {
                let Some(id) = look_id(screen, &look) else { continue };
                // The front layer by focus, unless the look has its own at
                // this focus: worked out from the desk once for a look,
                // focus and leads. An energy move alone keeps it live
                // through the recall (no frame without it, and no desk read
                // for it); anything else lays it again after.
                let key = (look.clone(), focus.to_bits(), busk.leads.clone(), columns_key(screen));
                let kept = LAYER.with_borrow(|kept| kept.as_ref().filter(|(was, _)| *was == key).map(|(_, presses)| presses.clone()));
                let keep: Vec<ColumnId> = kept.iter().flatten().filter_map(pressed_column).map(ColumnId).collect();
                let recall = PlaybackAction::RecallLook {
                    look: id,
                    energy,
                    focus,
                    fade: (fade > 0.0).then_some(fade),
                    keep,
                };
                if screen.run_playback(recall.clone()).is_err() {
                    // A look just added to the desk reaches the engine's
                    // playback a moment after (refused "there's no look"
                    // meanwhile): tried again until it's there.
                    let (screen, busk, taken) = (screen.clone(), busk.clone(), TAKEN.get());
                    dioxus::core::spawn_forever(async move {
                        for _ in 0..20 {
                            futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
                            // Another look, a hold or a release since: theirs.
                            if TAKEN.get() != taken {
                                break;
                            }
                            if screen.run_playback(recall.clone()).is_ok() {
                                // What a look's recall lays with it, as the
                                // pads say now.
                                let busk = NOW.with_borrow(Clone::clone).unwrap_or(busk);
                                in_time(&screen, busk.time);
                                front_layer(&screen, &desk_now(&screen), &look, focus, &busk.leads);
                                if busk.cues != launcher_model::busk::SongCues::All {
                                    song_cues(&screen, busk.cues, busk.hold.is_some());
                                }
                                if busk.talking {
                                    talking(&screen, &busk, &desk_now(&screen), true);
                                }
                                break;
                            }
                        }
                    });
                    continue;
                }
                in_time(screen, busk.time);
                if kept.is_none() {
                    front_layer(screen, desk(), &look, focus, &busk.leads);
                }
            }
            Drive::Release => press(screen, DeskPress::ReleaseAll),
            // A hold let go: only what it took, and the show seen again (no
            // release-all: the show's lanes, a freeze and the masters stay).
            Drive::HoldOff { hold } => hold_off(screen, desk(), hold),
            Drive::Talking(true) => {}
            Drive::Talking(false) => talking(screen, busk, desk(), false),
            Drive::Hit { item, down } | Drive::Fill { item, down } => {
                let desk = desk();
                match shape
                    .cloned()
                    .or_else(|| ignition_desk::shaped(&show_import::pairing::rig(&screen.project.read()).patch, busk))
                {
                    // A library look's hit: on the roles the energy and focus
                    // reach, as strong as its curve says at the energy.
                    Some((groups, strength)) => {
                        let runs = desk.item_presses_on(&item, down, &groups);
                        tracing::debug!(?item, down, ?groups, strength, runs = runs.len(), "busk: hit or fill");
                        let added = runs.iter().any(|r| matches!(r, FxRun::Add { .. }));
                        run_fx(screen, runs);
                        let level = if down { strength } else { 1.0 };
                        if added {
                            let mut now = crate::launcher::phone_desk(screen);
                            fill(screen, &mut now);
                            now.strength_presses_on(&item, level, &groups)
                                .into_iter()
                                .for_each(|one| press(screen, one));
                        } else {
                            desk.strength_presses_on(&item, level, &groups)
                                .into_iter()
                                .for_each(|one| press(screen, one));
                        }
                    }
                    None => {
                        let runs = desk.item_presses(&item, down);
                        tracing::debug!(?item, down, runs = runs.len(), "busk: hit or fill, unshaped");
                        run_fx(screen, runs);
                    }
                }
            }
            Drive::Build { item, strength } => {
                let desk = desk();
                if strength <= 0.0 {
                    run_fx(screen, desk.item_presses(&item, true));
                }
                desk.strength_presses(&item, strength)
                    .into_iter()
                    .for_each(|one| press(screen, one));
            }
            Drive::BuildEnd { item } => {
                let desk = desk();
                run_fx(screen, desk.item_presses(&item, false));
                // As strong as it was let go at, its columns would play every
                // hit after it that faint.
                desk.strength_presses(&item, 1.0).into_iter().for_each(|one| press(screen, one));
            }
            Drive::Freeze(level) => {
                let _ = screen.run_playback(PlaybackAction::Freeze { level });
            }
            Drive::Colour { preset, colour } => colour_preset(screen, desk(), preset, colour),
            Drive::Speed(by) => desk().speed_presses(by).into_iter().for_each(|one| press(screen, one)),
            Drive::Desk(presses) => presses.into_iter().for_each(|one| press(screen, one)),
            Drive::Leads(leads) => {
                let desk = desk();
                let lit = lead_groups(screen, desk, &leads);
                desk.focus_layer(busk.focus, &lit).into_iter().for_each(|one| press(screen, one));
                desk.lead_aim(&leads).into_iter().for_each(|one| press(screen, one));
            }
            Drive::Masters(m) => {
                let _ = screen.run_playback(PlaybackAction::SetMasters {
                    intensity: Some(m.intensity),
                    fx_size: Some(m.fx_size),
                    fx_speed: Some(m.fx_speed),
                });
            }
            // The stage view's: the launcher reads the busk's view (Blind
            // takes the stage off the route). An audition has no preview
            // evaluation to draw it yet (WIRING.md).
            Drive::View(_) | Drive::Audition(_) => {}
            // Laid on below, once, over whatever the others took.
            Drive::SongCues(_) => {}
        }
    }
    if relay {
        talking(screen, busk, desk(), true);
    }
    if switched || busk.cues != launcher_model::busk::SongCues::All {
        song_cues(screen, busk.cues, busk.hold.is_some());
    }
    if held {
        lock_held(screen);
    }
}

/// A hold (Walk-in, Blue Out, Black Out) over the programmed show: every
/// column the hands have live locked, so no cue of the song's takes one
/// back and nothing lets it go but its release (`ReleaseAll`).
fn lock_held(screen: &Screen) {
    let locks = screen
        .desk_live()
        .locks_for(&screen.project.peek().show.desk, playback::SongCues::Off);
    for lock in locks {
        let _ = screen.run_playback(lock);
    }
    let _ = screen.run_playback(PlaybackAction::HoldOverShow { on: true });
}

/// A hold let go: the columns it took (every locked one: a hold's look
/// replaced the hands' and locked all it lit) released to the timeline,
/// then the show seen again, crossfading back in at the playhead.
fn hold_off(screen: &Screen, desk: &PhoneDesk, hold: launcher_model::busk::Hold) {
    let live = screen.desk_live();
    let mut columns: Vec<u32> = live.columns.iter().filter(|(_, c)| c.locked).map(|(id, _)| id.0).collect();
    columns.extend(desk.hold_columns(hold));
    columns.sort_unstable();
    columns.dedup();
    for column in columns {
        press(screen, DeskPress::Release { column });
    }
    let _ = screen.run_playback(PlaybackAction::HoldOverShow { on: false });
}

/// What the busk holds on the desk locked against the song's next press,
/// or let be, as Song cues say (`playback::Live::locks_for`): after every
/// drive under Hits or Off, so a look recalled then is the busk's until
/// handed back; on switching to All, let be, so the song takes each column
/// back at its next cue (a lock pressed by hand under All is left alone).
/// While a hold is up (`holding`) nothing is let be: what it took is its own
/// until it's let go.
fn song_cues(screen: &Screen, cues: launcher_model::busk::SongCues, holding: bool) {
    use launcher_model::busk::SongCues;
    let cues = match cues {
        SongCues::All => playback::SongCues::All,
        SongCues::Hits => playback::SongCues::Hits,
        SongCues::Off => playback::SongCues::Off,
    };
    let locks = screen.desk_live().locks_for(&screen.project.peek().show.desk, cues);
    for lock in locks {
        if holding && matches!(lock, PlaybackAction::LockColumn { on: false, .. }) {
            continue;
        }
        let _ = screen.run_playback(lock);
    }
}

/// The talking light, on (laid over the stage) or off.
fn talking(screen: &Screen, busk: &Busk, desk: &PhoneDesk, on: bool) {
    let presses = {
        let project = screen.project.read();
        let rig = show_import::pairing::rig(&project);
        ignition_desk::talking(&rig.patch, &rig.show.palettes, desk, &busk.leads, on)
    };
    presses.into_iter().for_each(|one| press(screen, one));
}

/// Colour `colour` of preset `preset` first, written into the `Live` scheme.
fn colour_preset(screen: &Screen, desk: &PhoneDesk, preset: usize, colour: usize) {
    let Some(preset) = desk.presets.get(preset) else { return };
    let steps = ignition_desk::edits::colour_preset(&screen.project.peek().show.palettes, preset, colour);
    if !steps.is_empty() {
        screen.run_actions(steps.into_iter().map(actions::Action::Palette).collect());
    }
}

/// A page's ask, done.
pub fn ask(screen: &Screen, mut busk: Signal<Busk>, open: Option<Callback<Tab>>, asked: LightAsk) {
    match asked {
        LightAsk::Drives(drives) => {
            let (auto, bpm) = (busk.peek().auto, busk.peek().bpm);
            if auto {
                busk.write().planner.manual(launcher_view::now_ms(), bpm);
            }
            let now = busk.peek().clone();
            drive(screen, &now, drives);
        }
        LightAsk::Look(press) => {
            let action = ignition_desk::edits::look(&screen.project.peek().show.desk, &screen.desk_live(), press);
            edit_looks(screen, action);
        }
        LightAsk::Fx(runs) => run_fx(screen, runs),
        LightAsk::Tags { item, tags } => {
            let desk = ignition_desk::edits::tags(&screen.project.peek().show.desk, item, tags);
            edit(screen, Edits { desk, ..Edits::default() });
        }
        LightAsk::KindTags { kind, tags } => screen.run_action(actions::Action::Desk(DeskAction::SetLiveFx {
            kind: ignition_desk::kind_of(kind),
            tags,
        })),
        LightAsk::Presets(all) => edit_looks(screen, ignition_desk::edits::presets(all)),
        LightAsk::Gel { name, css, columns } => {
            // Named by the show or its venue: neither needs it made again.
            let made = {
                let project = screen.project.peek();
                let rig = show_import::pairing::rig(&project);
                ignition_desk::edits::gel(&project.show.desk, &rig.show.palettes, &name, &css, &columns)
            };
            edit(screen, made);
        }
        LightAsk::Undo => {
            let desk = screen.look_history.borrow_mut().undo(&screen.project.peek().show.desk);
            edit(screen, Edits { desk, ..Edits::default() });
        }
        LightAsk::Redo => {
            let desk = screen.look_history.borrow_mut().redo(&screen.project.peek().show.desk);
            edit(screen, Edits { desk, ..Edits::default() });
        }
        LightAsk::AutoGo | LightAsk::Reroll => {
            let mut desk = crate::launcher::phone_desk(screen);
            fill(screen, &mut desk);
            let how = if matches!(asked, LightAsk::Reroll) {
                AutoAsk::Reroll
            } else {
                AutoAsk::Go
            };
            play(screen, busk, |busk| busk.auto_play(&desk, how, launcher_view::now_ms(), None));
        }
        LightAsk::Manual(on) => {
            let _ = screen.run_playback(PlaybackAction::SetManual { on });
        }
        LightAsk::FromLibrary(id) => from_library(screen, busk, &id),
        LightAsk::Venue(id) => switch_venue(screen, busk, &id),
        LightAsk::Open(tab) => {
            if let Some(open) = open {
                open.call(tab);
            }
        }
    }
}

/// The song's section at the playhead, by its place among them; none
/// when the song has none or isn't playing.
fn section_at(screen: &Screen) -> Option<i64> {
    if !screen.transport.peek().playing {
        return None;
    }
    let at = f64::from(*screen.playhead.peek());
    let project = screen.project.peek();
    let sections = song_base::sections(&project.marks);
    sections.iter().rposition(|region| region.start <= at).map(|n| n as i64)
}

/// What's live on the show's desk, as the engine last said: read again
/// by the busk's clock and after each press, set only when it changed.
#[derive(Clone, Copy)]
pub struct DeskLive(pub Signal<playback::Live>);

/// The desk as Ignition's pages show it, made once per change of the
/// show or of what's live on it: none while no Ignition tab is open.
#[derive(Clone, Copy)]
pub struct ShownDesk(pub Memo<Option<PhoneDesk>>);

/// Ignition's state for every tab, from `screen`: the busk (returned), what's
/// live on the desk, the desk made from both while `shown` (an Ignition tab
/// is open), and the clock that moves them. Each given to the tabs as a
/// context.
pub fn use_ignition(screen: Screen, shown: Memo<bool>) -> Signal<Busk> {
    let busk = use_signal(Busk::default);
    use_context_provider(|| launcher_view::BuskShared(busk));
    let live = use_signal(playback::Live::default);
    use_context_provider(|| DeskLive(live));
    let desk = use_desk(screen.clone(), shown, live);
    use_context_provider(|| ShownDesk(desk));
    use_clock(screen.clone(), busk, desk, live, shown);
    // The lights' link, served from here while this window holds it; the
    // Console's chip and the window bar's say how it stands.
    let chip = screen.lights_chip;
    use_context_provider(|| launcher_view::LinkChip(chip, None));
    crate::lights_link::use_host(screen, busk, live, chip);
    busk
}

/// Whether an Ignition tab is open in this window, told to its root by
/// the launcher: the root's busk ([`use_window_ignition`]) reads what's
/// live and makes the pages' desk only then.
#[derive(Clone, Copy)]
pub struct IgnitionShown(pub Signal<bool>, pub Signal<Busk>);

/// Ignition for a window, at its root ([`crate::screen::App`]): one busk
/// whatever the window shows (Home, the Venue screenset, a session) and
/// across song changes: the one the Console presses, the one a phone
/// drives over the lights' link, its clock (AUTO plays on with no
/// Ignition tab open). The launcher's tabs say when they're shown
/// ([`use_shown`]).
pub fn use_window_ignition(screen: Screen) -> Signal<Busk> {
    let shown = use_signal(|| false);
    #[expect(
        clippy::redundant_closure,
        reason = "a Signal is read by calling it, but is not a closure the memo takes"
    )]
    let showing = use_memo(move || shown());
    let busk = use_ignition(screen, showing);
    use_context_provider(|| IgnitionShown(shown, busk));
    busk
}

/// The window's busk for the launcher, its tabs `shown` or not told to the
/// root (and not, once the launcher goes); Ignition of the launcher's own
/// where nothing above it has one (a page mounted alone).
pub fn use_shown(screen: Screen, shown: Memo<bool>) -> Signal<Busk> {
    match try_use_context::<IgnitionShown>() {
        Some(IgnitionShown(mut told, busk)) => {
            use_effect(move || {
                let now = shown();
                if *told.peek() != now {
                    told.set(now);
                }
            });
            use_drop(move || {
                if *told.peek() {
                    told.set(false);
                }
            });
            busk
        }
        None => use_ignition(screen, shown),
    }
}

/// The phone desk while `shown`: its live parts ([`fill`]: the paired
/// venue's rig, the effect library) made again only when the session
/// changes, its columns when the session or what's `live` does. A render
/// reads it; nothing is read from files while drawing.
fn use_desk(screen: Screen, shown: Memo<bool>, live: Signal<playback::Live>) -> Memo<Option<PhoneDesk>> {
    let filling = screen.clone();
    let filled = use_memo(move || {
        shown().then(|| {
            let mut desk = PhoneDesk::default();
            fill(&filling, &mut desk);
            desk
        })
    });
    use_memo(move || {
        let filled = filled()?;
        let columns = crate::launcher::desk_of(&screen.project.read(), &live.read());
        Some(PhoneDesk {
            groups: columns.groups,
            ..filled
        })
    })
}

/// What's live on the desk read again, set when it isn't what `live` has.
pub fn refresh_live(screen: &Screen, mut live: Signal<playback::Live>) {
    let now = screen.desk_live();
    if *live.peek() != now {
        live.set(now);
    }
}

/// How often the clock reads what's live on the desk while an Ignition
/// tab is open, in its ticks (40 ms each): five times a second.
const LIVE_EVERY: u32 = 5;

/// The busk's clock, a few dozen times a second while anything runs on
/// time: its due drives done, AUTO's acts with them; while `shown`, what's
/// live on the desk read again. Each writes its signal only when what it
/// holds changed, so a quiet tick re-renders nothing.
fn use_clock(screen: Screen, busk: Signal<Busk>, desk: Memo<Option<PhoneDesk>>, live: Signal<playback::Live>, shown: Memo<bool>) {
    use_future(move || {
        let screen = screen.clone();
        let mut busk = busk;
        async move {
            let mut ticks: u32 = 0;
            let mut was_playing = screen.transport.peek().playing;
            let mut hold_laid = false;
            let mut masters = None;
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
                // Its window's content mounted again (a hot-patch): this
                // screen is gone, and the new one runs its own clock.
                if screen.transport.try_peek().is_err() {
                    return;
                }
                ticks = ticks.wrapping_add(1);
                // The transport started: the engine let go of any freeze
                // (`let_freeze_go_on_play`); STOP and STOP GROOVE let go
                // of here too, so the Console (and a phone's) shows them
                // released and the groove's ring doesn't freeze it again.
                let playing = screen.transport.peek().playing;
                if playing && !was_playing && (busk.peek().freezing() || busk.peek().ending_due()) {
                    let drives = busk.write().transport_started();
                    let now = busk.peek().clone();
                    drive(&screen, &now, drives);
                }
                was_playing = playing;
                if ticks.is_multiple_of(LIVE_EVERY) && *shown.peek() {
                    refresh_live(&screen, live);
                }
                // A master moved elsewhere (an agent, another window) is the
                // busk's too: moving another doesn't put it back.
                if ticks.is_multiple_of(LIVE_EVERY) {
                    let now = screen.desk_live().masters;
                    let now = launcher_model::busk::Masters {
                        intensity: now.intensity,
                        fx_size: now.fx_size,
                        fx_speed: now.fx_speed,
                    };
                    if masters != Some(now) {
                        masters = Some(now);
                        if busk.peek().masters != now {
                            busk.write().masters = now;
                        }
                    }
                }
                // A hold laid outlasts anything that drops what's live
                // (another song opened, its desk with it): laid again while
                // held. (The walk-in a busk starts on isn't laid until
                // pressed: the show plays.)
                if ticks.is_multiple_of(LIVE_EVERY) {
                    let hold = busk.peek().hold;
                    match hold {
                        None => hold_laid = false,
                        Some(hold) => {
                            let live = screen.desk_live();
                            let locked = live.over_show && live.columns.values().any(|column| column.locked);
                            if locked {
                                hold_laid = true;
                            } else if hold_laid {
                                tracing::info!(hold = hold.name(), "a hold lost its columns (another song, a reset): laid again");
                                let now = busk.peek().clone();
                                drive(&screen, &now, vec![Drive::Hold { hold, fade: 0.0 }]);
                            }
                        }
                    }
                }
                let planned = busk.peek().auto && busk.peek().plan_mode;
                if busk.peek().plan.at_work() && !(planned && playing) {
                    // The song stopped, or the plan is off: nothing it holds
                    // (a black out, a fill) stays on without it.
                    let mut plan = busk.peek().plan.clone();
                    let acts = plan.let_go();
                    busk.write().plan = plan;
                    plan_acts(&screen, busk, acts, &launcher_model::plan_player::Clock::default());
                }
                if !busk.peek().ticking() {
                    continue;
                }
                let at = launcher_view::now_ms();
                // Ticked on a copy, written back only when it changed: a
                // tick with nothing due re-renders nobody.
                let mut ticked = busk.peek().clone();
                let drives = ticked.tick(at);
                if ticked != *busk.peek() {
                    busk.set(ticked.clone());
                }
                if !drives.is_empty() {
                    drive(&screen, &ticked, drives);
                }
                // AUTO's Plan mode: the song's plan, on the transport.
                if planned {
                    if ticks.is_multiple_of(2) {
                        play_plan(&screen, busk);
                    }
                    continue;
                }
                // AUTO thinks five times a second: it reads the whole desk.
                // AUTO reads the desk as the pages have it (made once per
                // change of the show or of what's live).
                // Not while the next song comes in: the playhead isn't its yet.
                if busk.peek().auto && ticks.is_multiple_of(5) && !screen.transport.peek().song_coming {
                    // Off Ignition's tabs AUTO still plays: the desk made here.
                    let desk = desk.peek().clone().unwrap_or_else(|| {
                        let mut desk = crate::launcher::phone_desk(&screen);
                        fill(&screen, &mut desk);
                        desk
                    });
                    if desk.groups.is_empty() {
                        continue;
                    }
                    let section = section_at(&screen);
                    play(&screen, busk, |busk| busk.auto_play(&desk, AutoAsk::Think, at, section));
                }
            }
        }
    });
}

/// Where the song is, for the plan: its beat and bar at the playhead, the
/// meter, its sections (regions) in beats and bars. None when the
/// transport isn't playing, or plays the song before this one's last moment.
fn plan_clock(screen: &Screen) -> Option<launcher_model::plan_player::Clock> {
    use launcher_model::plan_player::{Clock, Meter, Section};
    if !screen.transport.peek().playing || screen.transport.peek().song_coming {
        return None;
    }
    let seconds = f64::from(*screen.playhead.peek());
    let project = screen.project.peek();
    let tempo = &project.tempo;
    let at = |s: f64| {
        let place = tempo.bar_at(time::Seconds(s));
        let bpb = f64::from(tempo.signature_at(time::Seconds(s)).numerator.max(1));
        (
            tempo.beats_at(time::Seconds(s)).0,
            f64::from(place.bar) + (f64::from(place.beat - 1) + place.fraction) / bpb,
        )
    };
    let (beat, bar) = at(seconds);
    let sections = song_base::sections(&project.marks)
        .iter()
        .map(|region| {
            let ((start, start_bar), (end, end_bar)) = (at(region.start), at(region.end));
            Section {
                name: region.name.clone(),
                start,
                end,
                start_bar,
                end_bar,
            }
        })
        .collect();
    let changes = tempo.points().iter().filter_map(|point| Some((point.at, point.signature?)));
    let meters = std::iter::once((0.0, tempo.signature)).chain(changes).map(|(start, signature)| {
        // A meter begins a bar.
        let (start, bar) = at(start);
        Meter {
            start,
            bar: bar.round(),
            long: signature.bar_length(),
            beat: signature.beat_length(),
        }
    });
    Some(Clock {
        beat,
        bar,
        beats_per_bar: tempo.signature_at(time::Seconds(seconds)).bar_length(),
        sections,
        meters: meters.collect(),
        bpm: tempo.tempo_at(time::Seconds(seconds)),
    })
}

/// AUTO's Plan mode, one tick: the song's plan (made again when the
/// session's changes) at the transport, its acts pressed as a person would.
fn play_plan(screen: &Screen, mut busk: Signal<Busk>) {
    let Some(clock) = plan_clock(screen) else { return };
    let (plan, cues) = {
        let project = screen.project.peek();
        (project.show.desk.plan.clone(), project.show.desk.cues.clone())
    };
    if busk.peek().plan.source != (plan.clone(), cues.clone()) {
        let edited = busk.peek().plan.edited(&plan, &cues, clock.beat);
        if let Some(edited) = edited {
            busk.write().plan = edited;
        } else {
            // The song before's: what its plan holds goes with it.
            let acts = busk.write().plan.let_go();
            busk.write().plan = launcher_model::plan_player::PlanPlayer::new(&plan, &cues);
            plan_acts(screen, busk, acts, &clock);
        }
    }
    if !busk.peek().plan.plays() {
        return;
    }
    let mut plan = busk.peek().plan.clone();
    let acts = plan.play(&clock, &busk.peek());
    if plan != busk.peek().plan {
        busk.write().plan = plan;
    }
    if !acts.is_empty() {
        plan_acts(screen, busk, acts, &clock);
    }
}

/// The plan's acts as the busk's own presses (so a person's override
/// them): a library look seeded onto the desk first, a preset written into
/// the scheme, an action's FX from what the plan pins or the look's band,
/// placed and sized by its target and strength when it has them.
fn plan_acts(
    screen: &Screen,
    mut busk: Signal<Busk>,
    acts: Vec<launcher_model::plan_player::PlanAct>,
    clock: &launcher_model::plan_player::Clock,
) {
    use launcher_model::library_looks::{hit_groups, hit_roles, strength_at};
    use launcher_model::plan_player::{PlanAct, as_presses, kind_of};
    let at = launcher_view::now_ms();
    let library = ignition_library::Library::shared();
    for act in acts {
        let mut palette = Vec::new();
        let mut shape = None;
        match &act {
            PlanAct::Look { look, .. } if library.looks.contains_key(look) => drop(library_look_on_desk(screen, look)),
            PlanAct::Preset { preset, variant } => {
                if let Some(mut chosen) = library.presets.get(preset).cloned() {
                    if let Some(slots) = variant.as_ref().and_then(|v| chosen.variants.get(v)).cloned() {
                        chosen.slots.extend(slots);
                    }
                    library_preset(screen, &chosen);
                }
            }
            PlanAct::Action {
                action,
                fx,
                strength,
                target,
                ..
            } => {
                let mut desk = crate::launcher::phone_desk(screen);
                fill(screen, &mut desk);
                let now = busk.peek().clone();
                // The FX the plan pins: by name, or those carrying its tags.
                let pinned = fx.as_ref().and_then(|fx| match &fx.name {
                    Some(name) => Some(vec![launcher_model::live_fx::Tagged {
                        item: FxItem::Effect(name.clone()),
                        tags: Vec::new(),
                    }]),
                    None => {
                        let tagged: Vec<_> = desk
                            .candidates()
                            .into_iter()
                            .filter(|c| c.tags.iter().any(|t| fx.tags.contains(t)))
                            .collect();
                        (!tagged.is_empty()).then_some(tagged)
                    }
                });
                palette = pinned.unwrap_or_else(|| desk.choices_at(kind_of(action), now.look.as_deref(), now.energy));
                if target.is_some() || strength.is_some() {
                    let roles = library_roles(screen);
                    let reach: Vec<&str> = match target {
                        Some(t) if t.roles.iter().any(|r| r == "all") => library
                            .roles
                            .iter()
                            .map(|r| r.id.as_str())
                            .filter(|r| !t.except.iter().any(|e| e == r) && *r != "house")
                            .collect(),
                        Some(t) => t
                            .roles
                            .iter()
                            .map(String::as_str)
                            .filter(|r| !t.except.iter().any(|e| e == r))
                            .collect(),
                        None => hit_roles(now.energy, launcher_model::busk::Focus::nearest(now.focus)),
                    };
                    let level = strength.unwrap_or_else(|| {
                        library
                            .look_named(now.look.as_deref().unwrap_or_default())
                            .map_or(1.0, |(_, l)| strength_at(l, now.energy))
                    });
                    shape = Some((hit_groups(&roles, &reach), level));
                }
            }
            _ => {}
        }
        let presses = as_presses(&act, &busk.peek(), &palette, at, clock);
        let mut drives = Vec::new();
        for press in presses {
            drives.extend(busk.write().press(press));
        }
        let state = busk.peek().clone();
        NOW.set(Some(state.clone()));
        drive_with(screen, &state, drives, shape.as_ref());
    }
}
