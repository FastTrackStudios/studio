//! Ignition's live pages wired to the phone's own engine (`here`): the
//! desktop's `apps/studio/src/lights_busk.rs` ported as it is, a window's
//! `Screen` being the phone's [`crate::here::Screen`]. What the busk asks
//! ([`Drive`]) made `playback.*`, `desk.*` and `palette.*` actions, the
//! pages' other asks ([`LightAsk`]), the clock that moves what runs on time
//! (a build's length, the groove's ring, the ending, the next beat, AUTO),
//! and the phone desk's live parts (the looks, the tags, the library, the
//! colour presets, the venue's points). Kept in step with the desktop's by
//! hand until the two share one crate.

use dioxus::prelude::*;
use launcher_model::auto::{Act, Heard};
use launcher_model::busk::{Busk, BuskPress, Change, Drive, Focus};
use launcher_model::desk::{ColourPreset, DeskPress, FxRun, PhoneDesk, presets_from};
use launcher_model::live_fx::{FxItem, FxKind, LightAsk};
use launcher_model::looks::{LookPress, PhoneLook, Step};
use launcher_model::navigation::Tab;
use playback::{ColumnId, DeskAction, EntryId, LookId, PlaybackAction};

use crate::here::Screen;

/// The scheme the colour presets write, so the song's own is kept.
const LIVE_SCHEME: &str = "Live";

/// A fixed fixture's beam, half its angle, degrees, for which fixtures
/// light a lead point (the fixture library doesn't say a beam's spread).
const BEAM_HALF_ANGLE: f32 = 25.0;

fn focus_of(focus: Focus) -> playback::Focus {
    match focus {
        Focus::Dark => playback::Focus::Dark,
        Focus::Silhouette => playback::Focus::Silhouette,
        Focus::Ambient => playback::Focus::Ambient,
        Focus::Lead => playback::Focus::Lead,
        Focus::All => playback::Focus::All,
    }
}

fn focus_from(focus: playback::Focus) -> Focus {
    match focus {
        playback::Focus::Dark => Focus::Dark,
        playback::Focus::Silhouette => Focus::Silhouette,
        playback::Focus::Ambient => Focus::Ambient,
        playback::Focus::Lead => Focus::Lead,
        playback::Focus::All => Focus::All,
    }
}

fn kind_of(kind: FxKind) -> playback::FxKind {
    match kind {
        FxKind::Hit => playback::FxKind::Hit,
        FxKind::Build => playback::FxKind::Build,
        FxKind::Fill => playback::FxKind::Fill,
        FxKind::Stop => playback::FxKind::Stop,
        FxKind::Final => playback::FxKind::Final,
        FxKind::Swell => playback::FxKind::Swell,
    }
}

/// The effect library's effects, by name, with the words a live palette
/// selects them by (their Ignition tags, else their family): an
/// `effect_library.list_effect_files` read (none where nothing serves it).
fn library(screen: &Screen) -> Vec<(String, String)> {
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
                    let own: Vec<&str> = each.get("tags").and_then(|t| t.as_array()).map(|t| t.iter().filter_map(|w| w.as_str()).collect()).unwrap_or_default();
                    let family = || each.get("family").and_then(|f| f.as_str()).unwrap_or_default().to_lowercase();
                    let words = if own.is_empty() { family() } else { own.join(" ") };
                    Some((each.get("name")?.as_str()?.to_owned(), words))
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
    desk.levels = show.energy_levels();
    desk.looks = show
        .looks
        .iter()
        .map(|look| PhoneLook {
            id: look.id.0,
            name: look.name.clone(),
            steps: show.look_steps(look).into_iter().map(|step| Step { id: step.id, name: step.name, at: step.at }).collect(),
            recorded: look.cells.iter().map(|cell| (cell.energy, focus_from(cell.focus))).collect(),
            fx: look.fx.iter().filter_map(|o| Some((kind_back(o.kind)?, o.include.clone(), o.exclude.clone()))).collect(),
        })
        .collect();
    desk.live_fx = FxKind::ALL.iter().map(|kind| (*kind, show.fx_palette(kind_of(*kind)))).collect();
    desk.library = library(screen)
        .into_iter()
        .map(|(name, family)| {
            let own = show.tags_of_effect(&name);
            let tags = if own.is_empty() { family.split_whitespace().map(str::to_owned).collect() } else { own.to_vec() };
            (name, tags)
        })
        .collect();
    let palettes = &rig.show.palettes;
    let css = |c: palette::Colour| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(c.red), byte(c.green), byte(c.blue))
    };
    desk.colours = palettes
        .palettes
        .iter()
        .filter_map(|p| match &p.body {
            palette::Body::Colour(colour) => Some((p.name.clone(), css(colour.clone()))),
            _ => None,
        })
        .collect();
    let swatch = |name: &str| desk.colours.iter().find(|(n, _)| n == name).map_or_else(|| "#26262c".to_owned(), |(_, c)| c.clone());
    desk.own_presets = !show.presets.is_empty();
    desk.presets = if show.presets.is_empty() {
        presets_from(&desk.colours)
    } else {
        show.presets.iter().map(|p| ColourPreset { name: p.name.clone(), colours: p.colours.iter().map(|c| (c.clone(), swatch(c))).collect() }).collect()
    };
    desk.points = focus_points(palettes).into_iter().map(|(name, _)| name).collect();
    desk.library_looks = launcher_model::library_looks::listed(ignition_library::Library::shared());
    // The person's generic live actions over the factory's (a file that
    // doesn't read is left out: the factory's plays).
    desk.user_actions = dirs::data_dir().map(|data| ignition_library::actions::read_user_folder(&ignition_library::actions::user_folder(&data)).0).unwrap_or_default();
    desk.plan.clone_from(&show.plan);
    desk.cues.clone_from(&show.cues);
}

/// The paired venue's groups for each profile role it binds.
pub fn role_bindings(screen: &Screen) -> std::collections::BTreeMap<String, Vec<String>> {
    fn groups(selection: &patch::Selection) -> Vec<String> {
        match selection {
            patch::Selection::Group(name) => vec![name.clone()],
            patch::Selection::Union(all) => all.iter().flat_map(groups).collect(),
            _ => Vec::new(),
        }
    }
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    rig.patch.bindings().roles.iter().map(|(role, selection)| (role.clone(), groups(selection))).filter(|(_, g)| !g.is_empty()).collect()
}

/// A library look on the desk and playing (`LightAsk::FromLibrary`): seeded
/// from the library through the venue's roles where the desk has no look
/// of its name (the effects its continuous layer needs added to the desk
/// first), its default colour preset written in, then landed as a person's
/// press would (GO MODE holds it like any look).
fn from_library(screen: &Screen, mut busk: Signal<Busk>, id: &str) {
    let library = ignition_library::Library::shared();
    let Some(look) = library.looks.get(id) else { return };
    if look.kind == "overlay" {
        // House / Talking: the Talking toggle, laid over what plays.
        let drives = busk.write().press(BuskPress::Talking);
        let state = busk.peek().clone();
        drive(screen, &state, drives);
        return;
    }
    let seeded = library_look_on_desk(screen, id);
    if let Some(preset) = seeded.as_ref().and_then(|s| s.preset.as_deref()).and_then(|p| library.presets.get(p)) {
        library_preset(screen, preset);
    }
    let focus = seeded.as_ref().map_or(busk.peek().focus, |s| s.focus);
    let at = launcher_view::now_ms();
    if busk.peek().auto {
        let bpm = busk.peek().bpm;
        busk.write().planner.manual(at, bpm);
    }
    let mut drives = busk.write().press(BuskPress::Change { change: Change::Look(Some(look.name.clone())), at });
    drives.extend(busk.write().press(BuskPress::Change { change: Change::Focus(focus), at }));
    let state = busk.peek().clone();
    drive(screen, &state, drives);
}

/// Library look `id` on the desk: seeded through the venue's roles and
/// added when the desk has no look of its name (the effects its
/// continuous layer needs added first). What it seeds, either way.
fn library_look_on_desk(screen: &Screen, id: &str) -> Option<launcher_model::library_looks::Seeded> {
    use launcher_model::library_looks::seed;
    let library = ignition_library::Library::shared();
    let look = library.looks.get(id)?;
    let roles = launcher_model::library_looks::role_groups(library, &role_bindings(screen));
    let desk = || {
        let mut desk = phone_desk(screen);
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
            add_look(screen, seeded);
        }
    }
    seeded
}

/// A seeded library look stored on the desk (one undo step).
fn add_look(screen: &Screen, seeded: &launcher_model::library_looks::Seeded) {
    let project = screen.project.peek().clone();
    let id = project.show.desk.looks.iter().map(|l| l.id.0).max().map_or(1, |most| most + 1);
    let cells = seeded
        .cells
        .iter()
        .map(|cell| playback::LookCell {
            energy: cell.step,
            focus: focus_of(cell.focus),
            columns: cell
                .columns
                .iter()
                .map(|c| playback::CellColumn { column: ColumnId(c.column), live: vec![EntryId(c.entry)], params: playback::Params { level: c.level.unwrap_or(1.0), ..playback::Params::default() } })
                .collect(),
        })
        .collect();
    let look = playback::Look {
        id: LookId(id),
        name: seeded.name.clone(),
        cells,
        fx: seeded.fx.iter().map(|(kind, include, exclude)| playback::FxOverride { kind: kind_of(*kind), include: include.clone(), exclude: exclude.clone() }).collect(),
        steps: seeded.steps.iter().map(|s| playback::EnergyStep { id: s.id, name: s.name.clone(), at: s.at }).collect(),
    };
    screen.run_action(actions::Action::Desk(DeskAction::AddLook { look, index: usize::MAX }));
}

/// A library colour preset written into the `Live` scheme: its back,
/// accent, front and hit into the scheme's Primary, Secondary, Tertiary
/// and Accent slots (where it has them; else its slots in order), played.
fn library_preset(screen: &Screen, preset: &ignition_library::Preset) {
    use launcher_model::library_looks::scheme_slot;
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let Some(base) = palettes.scheme.as_deref().and_then(|name| palettes.scheme_named(name)).or_else(|| palettes.schemes.first()) else { return };
    let mut steps = Vec::new();
    if palettes.scheme_named(LIVE_SCHEME).is_none() {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme { scheme: palette::Scheme { name: LIVE_SCHEME.to_owned(), slots: base.slots.clone(), meta: base.meta.clone() } }));
    }
    let named = ["back", "accent", "front", "hit"].iter().any(|slot| base.slots.contains_key(scheme_slot(slot)));
    let order: Vec<&String> = base.slots.keys().collect();
    for (n, slot) in ["back", "accent", "front", "hit"].iter().enumerate() {
        let Some(colour) = preset.slots.get(*slot) else { continue };
        let target = if named { base.slots.contains_key(scheme_slot(slot)).then(|| scheme_slot(slot).to_owned()) } else { order.get(n).map(|s| (*s).clone()) };
        if let Some(target) = target {
            steps.push(actions::Action::Palette(palette::PaletteAction::SetSchemeSlot { scheme: LIVE_SCHEME.to_owned(), slot: target, colour: Some(colour.clone()) }));
        }
    }
    if palettes.scheme.as_deref() != Some(LIVE_SCHEME) {
        steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme { scheme: Some(LIVE_SCHEME.to_owned()) }));
    }
    screen.run_actions(steps);
}

fn kind_back(kind: playback::FxKind) -> Option<FxKind> {
    FxKind::ALL.into_iter().find(|each| kind_of(*each) == kind)
}

/// The rig's focus points (position palettes that are a point in the
/// room): name and where.
fn focus_points(palettes: &palette::Palettes) -> Vec<(String, patch::Vec3)> {
    palettes
        .palettes
        .iter()
        .filter_map(|p| match &p.body {
            palette::Body::Position(palette::Position::FocusPoint { x, y, z }) => Some((p.name.clone(), patch::Vec3 { x: *x, y: *y, z: *z })),
            _ => None,
        })
        .collect()
}

/// The desk's groups whose placed fixtures, at rest, mostly light one of
/// `leads` (the front lights covering the lead).
fn lead_groups(screen: &Screen, desk: &PhoneDesk, leads: &[String]) -> Vec<usize> {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    let points: Vec<patch::Vec3> = focus_points(&rig.show.palettes).into_iter().filter(|(name, _)| leads.contains(name)).map(|(_, at)| at).collect();
    if points.is_empty() {
        return Vec::new();
    }
    let groups = rig.patch.groups();
    (0..desk.groups.len())
        .filter(|n| {
            let Some(group) = groups.iter().find(|g| g.name == desk.groups[*n].name) else { return false };
            let placed: Vec<(u32, patch::Vec3, patch::Quat, f32)> = group
                .chans
                .iter()
                .filter_map(|chan| rig.patch.get(*chan).and_then(|p| p.placement.as_ref().map(|at| (*chan, at.position, at.orientation, BEAM_HALF_ANGLE))))
                .collect();
            let lit = points.iter().map(|point| light_patch::focus::covering(&placed, *point).len()).max().unwrap_or(0);
            !placed.is_empty() && lit * 2 >= placed.len()
        })
        .collect()
}

/// A desk press, as the engine's action (the launcher's own mapping).
fn press(screen: &Screen, one: DeskPress) {
    desk_press(screen, one);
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
                    let _ = screen.run_playback(PlaybackAction::SelectEntry { column: ColumnId(column), entry: EntryId(id) });
                }
            }
        }
    }
}

/// A library effect added to `column` as an entry (an FX palette for it
/// when the show has none, and the entry: one undo step), not selected:
/// the entry's number.
fn add_effect_entry(screen: &Screen, column: u32, effect: &str) -> Option<u32> {
    let effect = effect.to_owned();
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let found = palettes.palettes.iter().find(|p| matches!(&p.body, palette::Body::Fx(fx) if fx.effect == effect)).map(|p| p.name.clone());
    let mut steps = Vec::new();
    let name = found.unwrap_or_else(|| {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddPalette {
            palette: palette::Palette::new(effect.clone(), palette::Body::Fx(palette::Fx { effect: effect.clone(), ..palette::Fx::default() })),
        }));
        effect.clone()
    });
    let into = project.show.desk.column(ColumnId(column))?;
    let id = into.entries.iter().map(|e| e.id.0).max().map_or(1, |most| most + 1);
    let entry = playback::Entry {
        id: EntryId(id),
        name: if into.entries.iter().any(|e| e.name == effect) { format!("{effect} {id}") } else { effect.clone() },
        content: playback::Content::Palette { palette: palette::PaletteRef { kind: palette::PaletteKind::Fx, name } },
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    steps.push(actions::Action::Desk(DeskAction::AddDeskEntry { column: ColumnId(column), entry, index: usize::MAX }));
    screen.run_actions(steps);
    Some(id)
}

/// Where and how hard a hit or a fill plays while one of Ignition's
/// library looks is on (docs/ignition/concepts.md, "Energy-relative
/// hits"): the groups of the roles it reaches at the energy and focus, and
/// the look's hit strength at the energy. None: another look (it plays on
/// every column, at full, as before).
fn shaped(screen: &Screen, busk: &Busk) -> Option<(Vec<String>, f32)> {
    use launcher_model::library_looks::{hit_groups, hit_roles, role_groups, strength_at};
    let library = ignition_library::Library::shared();
    let (_, look) = library.look_named(busk.look.as_deref()?)?;
    let roles = role_groups(library, &role_bindings(screen));
    let groups = hit_groups(&roles, &hit_roles(busk.energy, Focus::nearest(busk.focus)));
    (!groups.is_empty()).then(|| (groups, strength_at(look, busk.energy)))
}

/// The saved look of `name`, by number.
fn look_id(screen: &Screen, name: &str) -> Option<LookId> {
    screen.project.peek().show.desk.look_named(name).map(|look| look.id)
}

/// What the busk asks, done: each [`Drive`] as the engine's actions.
pub fn drive(screen: &Screen, busk: &Busk, drives: Vec<Drive>) {
    drive_with(screen, busk, drives, None);
}

/// [`drive`], a hit or fill placed and sized by `shape` (an intent cue's
/// roles and strength) rather than by the look.
fn drive_with(screen: &Screen, busk: &Busk, drives: Vec<Drive>, shape: Option<&(Vec<String>, f32)>) {
    if drives.is_empty() {
        return;
    }
    let mut desk = phone_desk(screen);
    fill(screen, &mut desk);
    // Song cues switched in this batch: their locks are laid even under All.
    let switched = drives.iter().any(|d| matches!(d, Drive::SongCues(_)));
    // Talking on: laid over the stage again after anything that set it.
    let relay = busk.talking && drives.iter().any(|d| d.replaces_stage() || *d == Drive::Talking(true));
    for one in drives {
        match one {
            Drive::Hold { hold, fade } => match look_id(screen, hold.name()) {
                Some(look) => {
                    let _ = screen.run_playback(PlaybackAction::RecallLook { look, energy: busk.energy, focus: busk.focus, fade: (fade > 0.0).then_some(fade) });
                }
                None => desk.hold_presses(hold, fade).into_iter().for_each(|one| press(screen, one)),
            },
            Drive::Look { look, energy, focus, fade } => {
                let Some(id) = look_id(screen, &look) else { continue };
                let _ = screen.run_playback(PlaybackAction::RecallLook { look: id, energy, focus, fade: (fade > 0.0).then_some(fade) });
                // The front layer by focus, unless the look has its own at
                // this focus.
                let own = desk.look_named(&look).is_some_and(|l| l.recorded.iter().any(|(_, f)| *f == Focus::nearest(focus)));
                if !own {
                    let leads = lead_groups(screen, &desk, &busk.leads);
                    desk.focus_layer(focus, &leads).into_iter().for_each(|one| press(screen, one));
                    desk.lead_aim(&busk.leads).into_iter().for_each(|one| press(screen, one));
                }
            }
            Drive::Release => press(screen, DeskPress::ReleaseAll),
            Drive::Talking(true) => {}
            Drive::Talking(false) => talking(screen, busk, &desk, false),
            Drive::Hit { item, down } | Drive::Fill { item, down } => match shape.cloned().or_else(|| shaped(screen, busk)) {
                // A library look's hit: on the roles the energy and focus
                // reach, as strong as its curve says at the energy.
                Some((groups, strength)) => {
                    run_fx(screen, desk.item_presses_on(&item, down, &groups));
                    let mut now = phone_desk(screen);
                    fill(screen, &mut now);
                    let level = if down { strength } else { 1.0 };
                    now.strength_presses_on(&item, level, &groups).into_iter().for_each(|one| press(screen, one));
                }
                None => run_fx(screen, desk.item_presses(&item, down)),
            },
            Drive::Build { item, strength } => {
                if strength <= 0.0 {
                    run_fx(screen, desk.item_presses(&item, true));
                }
                desk.strength_presses(&item, strength).into_iter().for_each(|one| press(screen, one));
            }
            Drive::BuildEnd { item } => run_fx(screen, desk.item_presses(&item, false)),
            Drive::Freeze(level) => {
                let _ = screen.run_playback(PlaybackAction::Freeze { level });
            }
            Drive::Colour { preset, colour } => colour_preset(screen, &desk, preset, colour),
            Drive::Speed(by) => desk.speed_presses(by).into_iter().for_each(|one| press(screen, one)),
            Drive::Desk(presses) => presses.into_iter().for_each(|one| press(screen, one)),
            Drive::Leads(leads) => {
                let lit = lead_groups(screen, &desk, &leads);
                desk.focus_layer(busk.focus, &lit).into_iter().for_each(|one| press(screen, one));
                desk.lead_aim(&leads).into_iter().for_each(|one| press(screen, one));
            }
            Drive::Masters(m) => {
                let _ = screen.run_playback(PlaybackAction::SetMasters { intensity: Some(m.intensity), fx_size: Some(m.fx_size), fx_speed: Some(m.fx_speed) });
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
        talking(screen, busk, &desk, true);
    }
    if switched || busk.cues != launcher_model::busk::SongCues::All {
        song_cues(screen, busk.cues);
    }
}

/// What the busk holds on the desk locked against the song's next press,
/// or let be, as Song cues say (`playback::Live::locks_for`): after every
/// drive under Hits or Off, so a look recalled then is the busk's until
/// handed back; on switching to All, let be, so the song takes each column
/// back at its next cue (a lock pressed by hand under All is left alone).
fn song_cues(screen: &Screen, cues: launcher_model::busk::SongCues) {
    use launcher_model::busk::SongCues;
    let cues = match cues {
        SongCues::All => playback::SongCues::All,
        SongCues::Hits => playback::SongCues::Hits,
        SongCues::Off => playback::SongCues::Off,
    };
    let locks = screen.desk_live().locks_for(&screen.project.peek().show.desk, cues);
    for lock in locks {
        let _ = screen.run_playback(lock);
    }
}

/// The talking light (docs/ignition/concepts.md, "Talking"): the library's
/// overlay through the venue's roles, its key on the key groups lighting
/// the talking point (the venue's point named for talking, else the
/// centre, else the lead); on, laid over the stage at its own level; off,
/// the columns it took given back.
fn talking(screen: &Screen, busk: &Busk, desk: &PhoneDesk, on: bool) {
    use launcher_model::talking::{layer, overlay, point, presses, released};
    let library = ignition_library::Library::shared();
    let Some(look) = overlay(library) else { return };
    let roles = launcher_model::library_looks::role_groups(library, &role_bindings(screen));
    let on_point: Vec<String> = point(&desk.points, &busk.leads)
        .map(|at| lead_groups(screen, desk, &[at]).into_iter().filter_map(|n| desk.groups.get(n).map(|g| g.name.clone())).collect())
        .unwrap_or_default();
    let lit = layer(desk, look, &roles, &on_point);
    let out = if on { presses(desk, &lit, library.presets.get(&look.default_preset)) } else { released(desk, &lit) };
    out.into_iter().for_each(|one| press(screen, one));
}

/// Colour `colour` of preset `preset` in the scheme's first slot, the next
/// in the second, and on: written into the `Live` scheme (the song's own
/// slots' names, its own colours kept), which plays.
fn colour_preset(screen: &Screen, desk: &PhoneDesk, preset: usize, colour: usize) {
    let Some(preset) = desk.presets.get(preset).filter(|p| !p.colours.is_empty()) else { return };
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let Some(base) = palettes.scheme.as_deref().and_then(|name| palettes.scheme_named(name)) else { return };
    let mut steps = Vec::new();
    if palettes.scheme_named(LIVE_SCHEME).is_none() {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme { scheme: palette::Scheme { name: LIVE_SCHEME.to_owned(), slots: base.slots.clone(), meta: base.meta.clone() } }));
    }
    for (k, slot) in base.slots.keys().enumerate() {
        let (name, _) = &preset.colours[(colour + k) % preset.colours.len()];
        steps.push(actions::Action::Palette(palette::PaletteAction::SetSchemeSlot { scheme: LIVE_SCHEME.to_owned(), slot: slot.clone(), colour: Some(name.clone()) }));
    }
    if palettes.scheme.as_deref() != Some(LIVE_SCHEME) {
        steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme { scheme: Some(LIVE_SCHEME.to_owned()) }));
    }
    screen.run_actions(steps);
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
        LightAsk::Look(press) => look_press(screen, press),
        LightAsk::Fx(runs) => run_fx(screen, runs),
        LightAsk::Tags { item, tags } => tag(screen, item, tags),
        LightAsk::KindTags { kind, tags } => screen.run_action(actions::Action::Desk(DeskAction::SetLiveFx { kind: kind_of(kind), tags })),
        LightAsk::Presets(all) => screen.run_action(actions::Action::Desk(DeskAction::SetColourPresets {
            presets: all.into_iter().map(|(name, colours)| playback::ColourPreset { name, colours }).collect(),
        })),
        LightAsk::AutoGo | LightAsk::Reroll => {
            let mut desk = phone_desk(screen);
            fill(screen, &mut desk);
            let acts = {
                let mut now = busk.write();
                let looks: Vec<String> = desk.looks.iter().map(|l| l.name.clone()).collect();
                let (playing, energy, roll) = (now.look.clone(), now.energy, launcher_view::now_ms().fract());
                if matches!(asked, LightAsk::Reroll) {
                    now.planner.reroll(&looks, playing.as_deref(), energy, roll)
                } else {
                    let (hits, builds, fills) = (desk.choices_at(FxKind::Hit, playing.as_deref(), now.energy), desk.choices_at(FxKind::Build, playing.as_deref(), now.energy), desk.choices_at(FxKind::Fill, playing.as_deref(), now.energy));
                    let heard = Heard { now: launcher_view::now_ms(), beat: now.beat, bpm: now.bpm, section: None, look: playing.as_deref(), energy, looks: &looks, hits: &hits, builds: &builds, fills: &fills };
                    now.planner.fire(&heard, roll)
                }
            };
            act(screen, busk, acts);
        }
        LightAsk::FromLibrary(id) => from_library(screen, busk, &id),
        LightAsk::Open(tab) => {
            if let Some(open) = open {
                open.call(tab);
            }
        }
    }
}

/// AUTO's acts, done as the busk's presses.
fn act(screen: &Screen, mut busk: Signal<Busk>, acts: Vec<Act>) {
    let at = launcher_view::now_ms();
    let mut drives = Vec::new();
    for one in acts {
        let press = match one {
            Act::Queue { .. } => None,
            Act::Fire { look, energy } => Some(BuskPress::Land(vec![Change::Look(Some(look)), Change::Energy(energy)])),
            Act::Hit(item) => {
                drives.extend(busk.write().press(BuskPress::Hit { item: Some(item), at }));
                Some(BuskPress::Hit { item: None, at: at + 250.0 })
            }
            Act::Build { item, bars } => {
                busk.write().press(BuskPress::BuildLength(Some(bars)));
                Some(BuskPress::Build { item, at })
            }
            Act::Fill { item, down: true } => Some(BuskPress::Fill(Some(item))),
            Act::Fill { down: false, .. } => Some(BuskPress::Fill(None)),
        };
        if let Some(press) = press {
            drives.extend(busk.write().press(press));
        }
    }
    let now = busk.peek().clone();
    drive(screen, &now, drives);
}

/// What the Looks page asked, as desk actions (each one undo step).
fn look_press(screen: &Screen, asked: LookPress) {
    let project = screen.project.peek().clone();
    let desk = &project.show.desk;
    let action = match asked {
        LookPress::New(name) => {
            let id = desk.looks.iter().map(|l| l.id.0).max().map_or(1, |most| most + 1);
            DeskAction::AddLook { look: playback::Look::new(LookId(id), name), index: usize::MAX }
        }
        LookPress::Record { look, step, focus } => DeskAction::RecordLookCell { look: LookId(look), cell: playback::LookCell { energy: step, focus: focus_of(focus), columns: screen.desk_live().record(desk) } },
        LookPress::Clear { look, step, focus } => DeskAction::ClearLookCell { look: LookId(look), energy: step, focus: focus_of(focus) },
        LookPress::Rename { look, name } => DeskAction::RenameLook { look: LookId(look), name },
        LookPress::Delete { look } => DeskAction::RemoveLook { look: LookId(look) },
        LookPress::Steps { look, steps } => DeskAction::SetLookSteps { look: LookId(look), steps: steps.into_iter().map(|s| playback::EnergyStep { id: s.id, name: s.name, at: s.at }).collect() },
        LookPress::Fx { look, kind, include, exclude } => DeskAction::SetLookFx { look: LookId(look), kind: kind_of(kind), include, exclude },
    };
    screen.run_action(actions::Action::Desk(action));
}

/// An item's tags: a library effect's kept with the show; a desk entry's
/// on every column's entry of its name (one step).
fn tag(screen: &Screen, item: FxItem, tags: Vec<String>) {
    match item {
        FxItem::Effect(effect) => screen.run_action(actions::Action::Desk(DeskAction::SetEffectTags { effect, tags })),
        FxItem::Entry(name) => {
            let desk = screen.project.peek().show.desk.clone();
            let steps: Vec<actions::Action> = desk
                .columns
                .iter()
                .filter_map(|column| column.entries.iter().find(|e| e.name == name).map(|e| (column.id, e)))
                .map(|(column, entry)| actions::Action::Desk(DeskAction::SetDeskEntry { column, entry: playback::Entry { tags: tags.clone(), ..entry.clone() } }))
                .collect();
            screen.run_actions(steps);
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
    let sections = progress_view_model::sections(&project.marks);
    sections.iter().rposition(|region| region.start <= at).map(|n| n as i64)
}

/// Whether the busk has anything that runs on time.
fn ticking(busk: &Busk) -> bool {
    busk.auto || busk.build.as_ref().is_some_and(|b| b.running()) || busk.groove.is_some() || !busk.due.is_empty() || busk.pending_at.is_some()
}

/// The window's way to another Ignition tab: what a page's tile asks
/// (`LightAsk::Open`: the Look tile, Looks; the colour tile, Colour Presets)
/// done as the tab bar's press would. Given by the window.
#[derive(Clone, Copy)]
pub struct OpenTab(pub Callback<Tab>);

/// The look Realtime opens on, by id: the library's first look as the Looks
/// page lists it (not a hold, not an overlay) whose own focus opens on All,
/// so the whole rig answers the first press; else its first look. Picked
/// from the library's data, so a library that changes changes it.
pub fn opening_look(library: &ignition_library::Library) -> Option<String> {
    let looks: Vec<_> = launcher_model::library_looks::listed(library).into_iter().filter(|look| !look.hold && !look.overlay).collect();
    let opens_on_all = |id: &str| library.looks.get(id).and_then(|look| look.focus.get("default")).is_some_and(|focus| focus == "all");
    looks.iter().find(|look| opens_on_all(&look.id)).or(looks.first()).map(|look| look.id.clone())
}

/// The Ignition profile's colours, as colour palettes: what a session with
/// no colours of its own (Realtime on a venue alone) colours with, the
/// names the library's presets use.
fn profile_colours() -> Vec<palette::Palette> {
    let profile: serde_json::Value = serde_json::from_str(lighting_data::IGNITION_PROFILE).unwrap_or_default();
    let colours = profile.get("colors").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    colours
        .into_iter()
        .filter_map(|mut colour| {
            let name = colour.as_object_mut()?.remove("name")?.as_str()?.to_owned();
            let colour: palette::Colour = serde_json::from_value(colour).ok()?;
            Some(palette::Palette::new(name, palette::Body::Colour(colour)))
        })
        .collect()
}

/// A session's colours when it has none: the profile's colour palettes, and
/// a `Live` scheme played whose slots are look `look`'s default preset's.
fn colours_for(look: Option<&str>) -> Vec<actions::Action> {
    use launcher_model::library_looks::scheme_slot;
    let library = ignition_library::Library::shared();
    let preset = look.and_then(|id| library.looks.get(id)).and_then(|look| library.presets.get(&look.default_preset));
    let mut steps: Vec<actions::Action> = profile_colours().into_iter().map(|palette| actions::Action::Palette(palette::PaletteAction::AddPalette { palette })).collect();
    let slots = ["back", "accent", "front", "hit"]
        .iter()
        .filter_map(|slot| Some((scheme_slot(slot).to_owned(), preset?.slots.get(*slot)?.clone())))
        .collect();
    steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme { scheme: palette::Scheme { name: LIVE_SCHEME.to_owned(), slots, meta: palette::Meta::default() } }));
    steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme { scheme: Some(LIVE_SCHEME.to_owned()) }));
    steps
}

/// How long Realtime's lighting item runs: a long night.
const REALTIME_SECONDS: f64 = 12.0 * 60.0 * 60.0;

/// Realtime, ready to busk at once on the phone's engine (started): a
/// lighting track for the desk to play through when the session has none,
/// the stage's venue paired when the session has none, the profile's colours
/// and a scheme of the look's preset when it has none, a desk made from its
/// rig when the session has none, and (nothing playing yet) the library's
/// opening look landed at the busk's energy and the look's focus, its
/// colour preset with it. Each step only when it's missing, so opening
/// Realtime again changes nothing a person did.
pub fn realtime_ready(screen: &Screen, busk: Signal<Busk>, venue: &str) {
    if !screen.started() {
        return;
    }
    let (paired, has_desk, lit, coloured) = {
        let project = screen.project.peek();
        let palettes = &project.show.palettes;
        (
            !project.show.venue.is_empty(),
            !project.show.desk.columns.is_empty(),
            project.items.all().iter().any(|item| item.kind == lighting_item::KIND),
            !palettes.schemes.is_empty() || palettes.palettes.iter().any(|p| matches!(p.body, palette::Body::Colour(_))),
        )
    };
    let look = opening_look(ignition_library::Library::shared());
    if !lit {
        // The engine plays the desk through a lighting track's item: an
        // empty one, so the desk's columns reach the stage.
        let (track, id) = {
            let project = screen.project.peek();
            let track = project.tracks.all().iter().map(|t| t.id.0).max().map_or(1, |most| most + 1);
            let id = project.items.all().iter().map(|i| i.id.0).max().map_or(1, |most| most + 1);
            (track::TrackId(track), item::ItemId(id))
        };
        screen.run_actions(vec![
            actions::Action::Track(track::TrackAction::AddTrack { track: track::Track::new(track, "Lights") }),
            actions::Action::Item(item::ItemAction::AddItem { item: lighting_item::LightingItem::default().item(id, track, 0.0, REALTIME_SECONDS) }),
        ]);
    }
    if !paired {
        screen.run_action(actions::Action::Show(show::ShowAction::SetShowVenue { venue: venue.to_owned() }));
    }
    // Colours before the desk, so it's made with their columns.
    if !coloured {
        screen.run_actions(colours_for(look.as_deref()));
    }
    if !has_desk {
        screen.run_action(actions::Action::DeskConvert(playback::DeskConvert::DeskFromRig));
    }
    if busk.peek().look.is_some() {
        return;
    }
    if let Some(id) = look {
        from_library(screen, busk, &id);
    }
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
/// context. The phone's Console chip is the link's (`link::use_link_chip`).
pub fn use_ignition(screen: Screen, shown: Memo<bool>) -> Signal<Busk> {
    let busk = use_signal(Busk::default);
    use_context_provider(|| launcher_view::BuskShared(busk));
    let live = use_signal(playback::Live::default);
    use_context_provider(|| DeskLive(live));
    let desk = use_desk(screen.clone(), shown, live);
    use_context_provider(|| ShownDesk(desk));
    use_clock(screen, busk, desk, live, shown);
    busk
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
        let columns = desk_of(&screen.project.read(), &live.read());
        Some(PhoneDesk { groups: columns.groups, ..filled })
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
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
                ticks = ticks.wrapping_add(1);
                // The transport started: the engine let go of any freeze
                // (`let_freeze_go_on_play`); STOP and STOP GROOVE let go
                // of here too, so the Console (and a phone's) shows them
                // released and the groove's ring doesn't freeze it again.
                let playing = screen.transport.peek().playing;
                if playing && !was_playing && busk.peek().freezing() {
                    let drives = busk.write().transport_started();
                    let now = busk.peek().clone();
                    drive(&screen, &now, drives);
                }
                was_playing = playing;
                if ticks % LIVE_EVERY == 0 && *shown.peek() {
                    refresh_live(&screen, live);
                }
                if !ticking(&busk.peek()) {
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
                if busk.peek().auto && busk.peek().plan_mode {
                    if ticks % 2 == 0 {
                        play_plan(&screen, busk);
                    }
                    continue;
                }
                // AUTO thinks five times a second: it reads the whole desk.
                // AUTO reads the desk as the pages have it (made once per
                // change of the show or of what's live).
                if busk.peek().auto && busk.peek().hold.is_none() && ticks % 5 == 0 {
                    // Off Ignition's tabs AUTO still plays: the desk made here.
                    let desk = desk.peek().clone().unwrap_or_else(|| {
                        let mut desk = phone_desk(&screen);
                        fill(&screen, &mut desk);
                        desk
                    });
                    if desk.groups.is_empty() {
                        continue;
                    }
                    let acts = {
                        let now = busk.peek();
                        let mut planner = now.planner.clone();
                        let looks: Vec<String> = desk.looks.iter().map(|l| l.name.clone()).collect();
                        let playing = now.look.clone();
                        let (hits, builds, fills) = (desk.choices_at(FxKind::Hit, playing.as_deref(), now.energy), desk.choices_at(FxKind::Build, playing.as_deref(), now.energy), desk.choices_at(FxKind::Fill, playing.as_deref(), now.energy));
                        let section = section_at(&screen);
                        let heard = Heard { now: at, beat: now.beat, bpm: now.bpm, section, look: playing.as_deref(), energy: now.energy, looks: &looks, hits: &hits, builds: &builds, fills: &fills };
                        let roll = (at / 997.0).fract();
                        let acts = planner.tick(&heard, roll);
                        let changed = planner != now.planner;
                        drop(now);
                        if changed {
                            busk.write().planner = planner;
                        }
                        acts
                    };
                    let queue_only = acts.iter().all(|a| matches!(a, Act::Queue { .. }));
                    if !acts.is_empty() && !queue_only {
                        act(&screen, busk, acts);
                    }
                }
            }
        }
    });
}


/// Where the song is, for the plan: its beat and bar at the playhead, the
/// meter, its sections (regions) in beats and bars. None when the
/// transport isn't playing.
fn plan_clock(screen: &Screen) -> Option<launcher_model::plan_player::Clock> {
    use launcher_model::plan_player::{Clock, Section};
    if !screen.transport.peek().playing {
        return None;
    }
    let seconds = f64::from(*screen.playhead.peek());
    let project = screen.project.peek();
    let tempo = &project.tempo;
    let at = |s: f64| {
        let place = tempo.bar_at(time::Seconds(s));
        let bpb = f64::from(tempo.signature_at(time::Seconds(s)).numerator.max(1));
        (tempo.beats_at(time::Seconds(s)).0, f64::from(place.bar) + (f64::from(place.beat - 1) + place.fraction) / bpb)
    };
    let (beat, bar) = at(seconds);
    let sections = progress_view_model::sections(&project.marks)
        .iter()
        .map(|region| {
            let ((start, start_bar), (end, end_bar)) = (at(region.start), at(region.end));
            Section { name: region.name.clone(), start, end, start_bar, end_bar }
        })
        .collect();
    let beats_per_bar = f64::from(tempo.signature_at(time::Seconds(seconds)).numerator.max(1));
    Some(Clock { beat, bar, beats_per_bar, sections })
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
        busk.write().plan = launcher_model::plan_player::PlanPlayer::new(&plan, &cues);
    }
    if !busk.peek().plan.plays() {
        return;
    }
    let energy = busk.peek().energy;
    let mut plan = busk.peek().plan.clone();
    let acts = plan.tick(&clock, energy);
    if plan != busk.peek().plan {
        busk.write().plan = plan;
    }
    if !acts.is_empty() {
        plan_acts(screen, busk, acts, clock.beats_per_bar);
    }
}

/// The plan's acts as the busk's own presses (so a person's override
/// them): a library look seeded onto the desk first, a preset written into
/// the scheme, an action's FX from what the plan pins or the look's band,
/// placed and sized by its target and strength when it has them.
fn plan_acts(screen: &Screen, mut busk: Signal<Busk>, acts: Vec<launcher_model::plan_player::PlanAct>, beats_per_bar: f64) {
    use launcher_model::library_looks::{hit_groups, hit_roles, role_groups, strength_at};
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
            PlanAct::Action { action, fx, strength, target, .. } => {
                let mut desk = phone_desk(screen);
                fill(screen, &mut desk);
                let now = busk.peek().clone();
                // The FX the plan pins: by name, or those carrying its tags.
                let pinned = fx.as_ref().and_then(|fx| match &fx.name {
                    Some(name) => Some(vec![launcher_model::live_fx::Tagged { item: FxItem::Effect(name.clone()), tags: Vec::new() }]),
                    None => {
                        let tagged: Vec<_> = desk.candidates().into_iter().filter(|c| c.tags.iter().any(|t| fx.tags.contains(t))).collect();
                        (!tagged.is_empty()).then_some(tagged)
                    }
                });
                palette = pinned.unwrap_or_else(|| desk.choices_at(kind_of(action), now.look.as_deref(), now.energy));
                if target.is_some() || strength.is_some() {
                    let roles = role_groups(library, &role_bindings(screen));
                    let reach: Vec<&str> = match target {
                        Some(t) if t.roles.iter().any(|r| r == "all") => library.roles.iter().map(|r| r.id.as_str()).filter(|r| !t.except.iter().any(|e| e == r) && *r != "house").collect(),
                        Some(t) => t.roles.iter().map(String::as_str).filter(|r| !t.except.iter().any(|e| e == r)).collect(),
                        None => hit_roles(now.energy, launcher_model::busk::Focus::nearest(now.focus)),
                    };
                    let level = strength.unwrap_or_else(|| library.look_named(now.look.as_deref().unwrap_or_default()).map_or(1.0, |(_, l)| strength_at(l, now.energy)));
                    shape = Some((hit_groups(&roles, &reach), level));
                }
            }
            _ => {}
        }
        let presses = as_presses(&act, &busk.peek(), &palette, at, beats_per_bar);
        let mut drives = Vec::new();
        for press in presses {
            drives.extend(busk.write().press(press));
        }
        let state = busk.peek().clone();
        drive_with(screen, &state, drives, shape.as_ref());
    }
}


/// The open song's desk as the phone shows it: each column with the group
/// it plays on, who has it and its parameters, each colour's swatch.
pub fn phone_desk(screen: &Screen) -> launcher_model::desk::PhoneDesk {
    desk_of(&screen.project.read(), &screen.desk_live())
}

/// [`phone_desk`] of `project` with `live` what the engine has live on it.
pub fn desk_of(project: &project::ProjectState, live: &playback::Live) -> launcher_model::desk::PhoneDesk {
    use launcher_model::desk::{DeskColumn, DeskEntry, Family, PhoneDesk, Whose};
    let (desk, palettes) = (&project.show.desk, &project.show.palettes);
    let css = |colour: palette::Colour| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(colour.red), byte(colour.green), byte(colour.blue))
    };
    // A colour by its name, or by the first word of a hit's ("Blue Full").
    let swatch_of = |name: &str| -> Vec<String> {
        if let Some(palette) = palettes.get(palette::PaletteKind::Colour, name) {
            return match palette.swatch(palettes) {
                palette::Swatch::Colours(colours) => colours.into_iter().map(css).collect(),
                _ => Vec::new(),
            };
        }
        palettes.colour(name).or_else(|| name.split_whitespace().next().and_then(|word| palettes.colour(word))).map(css).into_iter().collect()
    };
    let columns = desk
        .columns
        .iter()
        .map(|column| {
            let state = live.columns.get(&column.id);
            let family = Family::of(&serde_json::to_value(column.family).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default());
            let entries = column
                .entries
                .iter()
                .map(|entry| {
                    let (off, swatch) = match &entry.content {
                        playback::Content::Off => (true, Vec::new()),
                        playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Colour => (false, swatch_of(&palette.name)),
                        _ if family == Family::Hit => (false, swatch_of(&entry.name)),
                        _ => (false, Vec::new()),
                    };
                    DeskEntry {
                        id: entry.id.0,
                        name: entry.name.clone(),
                        swatch,
                        flash: entry.mode == playback::Mode::Flash,
                        live: state.is_some_and(|s| s.live.contains(&entry.id)),
                        held: state.is_some_and(|s| s.held.contains(&entry.id)),
                        off,
                        effect: match &entry.content {
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Fx => match palettes.get(palette::PaletteKind::Fx, &palette.name).map(|found| &found.body) {
                                Some(palette::Body::Fx(fx)) => Some(fx.effect.clone()),
                                _ => None,
                            },
                            _ => None,
                        },
                        tags: entry.tags.clone(),
                        level: match &entry.content {
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Intensity => {
                                match palettes.get(palette::PaletteKind::Intensity, &palette.name).map(|found| found.swatch(palettes)) {
                                    Some(palette::Swatch::Level(level)) => Some(level),
                                    _ => None,
                                }
                            }
                            _ => None,
                        },
                    }
                })
                .collect();
            let params = state.map(|s| s.params).unwrap_or_default();
            let whose = match state.map(|s| &s.owner) {
                None | Some(playback::Owner::Timeline) => Whose::Show,
                Some(playback::Owner::Auto) => Whose::Auto,
                Some(playback::Owner::Hand { by }) => Whose::Hand(by.clone()),
            };
            let made = DeskColumn {
                id: column.id.0,
                name: column.name.clone(),
                family,
                whose,
                locked: state.is_some_and(|s| s.locked),
                active: state.is_some_and(|s| !s.live.is_empty() || !s.held.is_empty()),
                level: params.level,
                rate: params.rate,
                size: params.size,
                phase: params.phase,
                entries,
            };
            // The group by the column's own name ("Tower 1 colour"), which
            // reads better than its target ("Towers + 24 fixtures").
            let group = column.target.as_ref().map(|target| column.name.rsplit_once(' ').map_or_else(|| target_name(target), |(group, _)| group.to_owned()));
            (group, made)
        })
        .collect();
    PhoneDesk::of(columns)
}

/// Who a column plays on, in a word or two.
fn target_name(target: &palette::Target) -> String {
    use palette::Target;
    match target {
        Target::Group(name) | Target::Role(name) | Target::Tag(name) => name.clone(),
        Target::Fixtures(chans) => format!("{} fixtures", chans.len()),
        Target::Union(all) => all.iter().map(target_name).collect::<Vec<_>>().join(" + "),
        Target::Half { of, axis, cmp, .. } => {
            let side = match (axis, cmp) {
                (patch::Axis::X, patch::Cmp::Lt) => "left",
                (patch::Axis::X, _) => "right",
                (_, patch::Cmp::Lt) => "back",
                (_, _) => "front",
            };
            format!("{} {side}", target_name(of))
        }
    }
}

/// A press on the phone's desk, as the engine's action.
pub fn desk_press(screen: &Screen, press: launcher_model::desk::DeskPress) {
    use launcher_model::desk::{DeskParam, DeskPress};
    use playback::{ColumnId, DeskConvert, EntryId, Param, PlaybackAction};
    let action = match press {
        DeskPress::Select { column, entry } => PlaybackAction::SelectEntry { column: ColumnId(column), entry: EntryId(entry) },
        DeskPress::Flash { column, entry, down } => PlaybackAction::FlashEntry { column: ColumnId(column), entry: EntryId(entry), down },
        DeskPress::Release { column } => PlaybackAction::ReleaseColumn { column: ColumnId(column) },
        DeskPress::Lock { column, on } => PlaybackAction::LockColumn { column: ColumnId(column), on },
        DeskPress::Param { column, param, value } => {
            let param = match param {
                DeskParam::Level => Param::Level,
                DeskParam::Rate => Param::Rate,
                DeskParam::Size => Param::Size,
                DeskParam::Phase => Param::Phase,
                DeskParam::Fade => Param::Fade,
            };
            PlaybackAction::SetColumnParam { column: ColumnId(column), param, value }
        }
        DeskPress::ReleaseAll => PlaybackAction::ReleaseAll,
        DeskPress::MakeDesk => return screen.run_action(actions::Action::DeskConvert(DeskConvert::DeskFromRig)),
        DeskPress::RefreshDesk => return screen.run_action(actions::Action::DeskConvert(DeskConvert::RefreshDesk)),
    };
    let _ = screen.run_playback(action);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use launcher_model::navigation::{Opened, Place, Where};

    use super::*;

    /// What the window hands the test once mounted: the phone's Ignition,
    /// its busk and where the window is.
    #[derive(Clone)]
    struct Out(Rc<RefCell<Option<(Screen, Signal<Busk>, Signal<Where>, crate::engine::PhoneEngine)>>>);

    impl PartialEq for Out {
        fn eq(&self, other: &Out) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    /// Ignition's page in Realtime as the phone wires it: the console's
    /// asks done by [`ask`], a tab opened by the window's [`OpenTab`] (the
    /// tab bar's `show_tab`).
    #[component]
    fn Window(phone: crate::engine::PhoneEngine, out: Out) -> Element {
        let screen = crate::here::use_here(phone.clone());
        let busk = use_signal(Busk::default);
        use_context_provider(|| launcher_view::BuskShared(busk));
        let mut at = use_signal(|| Where::at(Place::Home).push(Opened::Realtime));
        let open = use_callback(move |tab: Tab| {
            let next = at.peek().show_tab(tab);
            at.set(next);
        });
        use_context_provider(|| OpenTab(open));
        use_hook(|| *out.0.borrow_mut() = Some((screen.clone(), busk, at, phone.clone())));
        let OpenTab(open) = use_context();
        let asking = screen.clone();
        let on_light = move |asked: LightAsk| ask(&asking, busk, Some(open), asked);
        let tab = at.read().tab().unwrap_or(Tab::Ignition);
        rsx! {
            launcher_view::LightsView { feed: rsx! {}, tab, status: String::new(), desk: Some(PhoneDesk::default()), on_light: EventHandler::new(on_light) }
        }
    }

    fn window(root: &std::path::Path) -> (headless_window::Headless, Out) {
        let folders = crate::library::Folders::in_root(root);
        std::fs::create_dir_all(&folders.songs).expect("songs");
        std::fs::create_dir_all(&folders.setlists).expect("setlists");
        let phone = crate::engine::PhoneEngine::new(folders, studio_engine::Output::Null);
        let out = Out(Rc::new(RefCell::new(None)));
        let vdom = VirtualDom::new_with_props(Window, WindowProps { phone, out: out.clone() });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(10.0);
        (window, out)
    }

    /// Ignition's Console as the phone's window has it (app.rs): inside
    /// the Launcher's phone page, laid out to the screen's bottom edge, the
    /// foot low in the home indicator's band (`foot_vars`); `now` a song
    /// the engine has (the now-playing bar's state).
    #[component]
    fn PhonePage(phone: crate::engine::PhoneEngine, now: bool) -> Element {
        let out = use_hook(|| Out(Rc::new(RefCell::new(None))));
        let home = use_signal(launcher_model::Launcher::default);
        let at = use_signal(|| Where::at(Place::Home).push(Opened::Realtime).show_tab(Tab::Ignition));
        let order = use_signal(|| None);
        let session = use_signal(|| None);
        let song = use_signal(|| None);
        let width = use_signal(|| 402.0);
        let page = rsx! { Window { phone, out } };
        let (now, on_now) = if now {
            (Some(launcher_view::NowPlaying { title: "Song".into(), playing: true, ..launcher_view::NowPlaying::default() }), Some(EventHandler::new(|_| {})))
        } else {
            (None, None)
        };
        rsx! {
            div { style: "position:absolute; inset:0; background:#000; display:flex; flex-direction:column; {crate::app::foot_vars(34.0)}",
                div { style: "position:relative; flex:1 1 0px; min-height:0; display:flex;",
                    launcher_view::LauncherPage { home, at, order, session, song, width, page, on_does: |_| {}, now, on_now }
                }
            }
        }
    }

    /// On a phone the whole Console sits above the foot's pill, the holds
    /// (Walk-in, Blue out, Blackout) its last row: the action tiles shrink
    /// to fit, never under a thumb's 56px, and never run on over the holds
    /// (their words made each 110px high, under the holds and the pill).
    /// The pill sits `FOOT_LOW` over the screen's edge. Heights: the iPhone's
    /// page to its bottom edge (874 less the top inset, 62), the safe area's
    /// (less 34 more), and a shorter phone's.
    #[test]
    fn the_holds_sit_above_the_pill_on_a_phone() {
        for (height, now) in [(812, false), (812, true), (778, false), (700, false), (700, true)] {
            let root = tempfile::tempdir().expect("a folder");
            let folders = crate::library::Folders::in_root(root.path());
            std::fs::create_dir_all(&folders.songs).expect("songs");
            std::fs::create_dir_all(&folders.setlists).expect("setlists");
            let phone = crate::engine::PhoneEngine::new(folders, studio_engine::Output::Null);
            let vdom = VirtualDom::new_with_props(PhonePage, PhonePageProps { phone, now });
            let mut window = headless_window::Headless::new(vdom, (402, height), 0.0);
            window.settle(10.0);
            window.settle(500.0);
            let at = format!("at {height} high (now playing: {now})");
            let (_, pill, _, pill_tall) = window.find("[data-home-pill]").unwrap_or_else(|| panic!("the pill {at}"));
            #[expect(clippy::cast_precision_loss, reason = "a phone's height")]
            let edge = height as f32;
            #[expect(clippy::cast_possible_truncation, reason = "a few pixels")]
            let low = crate::app::FOOT_LOW as f32;
            assert!((edge - (pill + pill_tall) - low).abs() < 0.5, "{at} the pill ends at {}, not {low} over the edge", pill + pill_tall);
            let (_, hold, _, hold_tall) = window.find("[data-console-hold]").unwrap_or_else(|| panic!("the holds {at}"));
            assert!(hold + hold_tall <= pill, "{at} the holds end at {} under the pill's top {pill}", hold + hold_tall);
            for act in ["HIT", "STOP", "ENDING"] {
                let (_, top, _, tall) = window.find(&format!("[data-console-act={act}]")).unwrap_or_else(|| panic!("{act} {at}"));
                assert!(top + tall <= hold + 0.5, "{at} {act} ends at {} over the holds from {hold}", top + tall);
                assert!(tall >= 55.5, "{at} {act} is {tall} high: under a thumb's 56");
            }
        }
    }

    #[test]
    fn the_look_and_colour_tiles_open_their_pages() {
        let root = tempfile::tempdir().expect("a folder");
        let (mut window, out) = window(root.path());
        let (_, _, at, _) = out.0.borrow().clone().expect("mounted");
        for (tile, page, t) in [("look", Tab::Looks, 20.0), ("colour", Tab::LightColours, 100.0)] {
            // Back on Ignition's main page, then a tap on the tile.
            window.in_runtime(|| {
                let mut at = at;
                let main = at.peek().show_tab(Tab::Ignition);
                at.set(main);
            });
            window.settle(t);
            let press = window.middle(&format!("[data-console-press={tile}]")).unwrap_or_else(|| panic!("the {tile} tile"));
            window.down(press, t + 10.0);
            window.up(press, t + 20.0);
            window.settle(t + 40.0);
            assert_eq!(window.in_runtime(|| at.peek().tab()), Some(page), "a tap on the {tile} tile opens its page");
        }
    }

    #[test]
    fn a_setlists_ignition_has_the_tiles_pages_too() {
        let at = Where::at(Place::Setlists).push(Opened::Setlist(setlist::SetlistId("set".into()))).show_tab(Tab::Ignition);
        assert_eq!(at.show_tab(Tab::Looks).tab(), Some(Tab::Looks));
        assert_eq!(at.show_tab(Tab::LightColours).tab(), Some(Tab::LightColours));
    }

    #[test]
    fn realtime_opens_ready_to_busk_on_the_stage() {
        let root = tempfile::tempdir().expect("a folder");
        let (mut window, out) = window(root.path());
        let (screen, busk, _, phone) = out.0.borrow().clone().expect("mounted");
        let venue = lighting_data::root().join("data/venues").join(crate::lights::VENUE);
        let live = stage_3d::DmxUniverses::new();
        let look = opening_look(ignition_library::Library::shared()).expect("the library has a look");
        let name = ignition_library::Library::shared().looks[&look].name.clone();
        window.in_runtime(|| {
            screen.attach(&live);
            assert!(screen.start(), "the engine runs: {:?}", screen.said.peek());
            realtime_ready(&screen, busk, &venue.to_string_lossy());
            assert!(screen.started(), "the engine is running");
            assert_eq!(busk.peek().look.as_deref(), Some(name.as_str()), "the library's opening look plays");
            assert_eq!(busk.peek().hold, None, "no walk-in hold over it: GO, energy and the actions act at once");
            let project = screen.project.peek().clone();
            assert!(!project.show.desk.columns.is_empty(), "a desk made from the venue's rig");
            let mut desk = phone_desk(&screen);
            fill(&screen, &mut desk);
            assert!(!desk.presets.is_empty(), "colours to busk with: the colour tile names a preset");
            assert_eq!(project.show.palettes.scheme.as_deref(), Some(LIVE_SCHEME), "the look's preset plays in the Live scheme");
            assert!(project.show.desk.look_named(&name).is_some(), "the look seeded onto the desk");
            let lit = screen.desk_live().columns.values().filter(|c| !c.live.is_empty() || !c.held.is_empty()).count();
            assert!(lit > 0, "the look is live on the desk");
            // Ready again (another open): nothing a person did is undone.
            let columns = project.show.desk.columns.len();
            realtime_ready(&screen, busk, &venue.to_string_lossy());
            assert_eq!(screen.project.peek().show.desk.columns.len(), columns, "the desk isn't made twice");
        });
        // The engine lights the stage: its clock plays (`Output::Null`
        // keeps time as a sound card would) and its lights are offered, as
        // the forwarding thread does on the phone.
        let engine = phone.started().expect("running");
        let lit = (0..150).any(|n| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            engine.send_lights(10.0 + f64::from(n));
            live.snapshot().values().any(|levels| levels.iter().any(|v| *v > 0))
        });
        assert!(lit, "the stage gets light from the phone's engine");
        // The energy fader, all the way up: the stage changes at once.
        let before = live.snapshot();
        window.in_runtime(|| {
            let mut busk = busk;
            let drives = busk.write().press(BuskPress::Change { change: Change::Energy(1.0), at: launcher_view::now_ms() });
            let now = busk.peek().clone();
            drive(&screen, &now, drives);
        });
        let moved = (150..300).any(|n| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            engine.send_lights(10.0 + f64::from(n));
            live.snapshot() != before
        });
        assert!(moved, "the energy fader changes the stage");
    }
}
