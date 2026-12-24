//! Ignition's live pages, wired to the engine: what the busk asks
//! ([`Drive`]) made `playback.*`, `desk.*` and `palette.*` actions, the
//! pages' other asks ([`LightAsk`]), the clock that moves what runs on time
//! (a build's length, the groove's ring, the ending, the next beat, AUTO),
//! and the phone desk's live parts (the looks, the tags, the library, the
//! colour presets, the venue's points). The busk itself is
//! `launcher_model::busk`; this is the glue (features/lighting/WIRING.md,
//! "Busking").

use dioxus::prelude::*;
use launcher_model::auto::{Act, Heard};
use launcher_model::busk::{Busk, BuskPress, Change, Drive, Focus};
use launcher_model::desk::{ColourPreset, DeskPress, FxRun, PhoneDesk, StagePoint, presets_from};
use launcher_model::live_fx::{FxItem, FxKind, LightAsk};
use launcher_model::looks::{LookPress, PhoneLook, Step};
use launcher_model::navigation::Tab;
use playback::{ColumnId, DeskAction, EntryId, LookId, PlaybackAction};

use crate::screen::Screen;

/// The scheme the colour presets write, so the song's own is kept.
const LIVE_SCHEME: &str = "Live";

/// A fixed fixture's beam, half its angle, degrees, for which fixtures
/// light a lead point (the fixture library doesn't say a beam's spread).
const BEAM_HALF_ANGLE: f32 = 25.0;

/// Opens an Ignition tab (the look chip's Looks, the colour chip's
/// Colour Presets): the launcher's.
#[derive(Clone, Copy)]
pub struct OpenTab(pub Callback<Tab>);

/// Whether the walk-in has been put up since Ignition opened.
#[derive(Clone, Copy)]
pub struct WalkedIn(pub Signal<bool>);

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
                    let own: Vec<&str> = each
                        .get("tags")
                        .and_then(|t| t.as_array())
                        .map(|t| t.iter().filter_map(|w| w.as_str()).collect())
                        .unwrap_or_default();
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
            steps: show
                .look_steps(look)
                .into_iter()
                .map(|step| Step {
                    id: step.id,
                    name: step.name,
                    at: step.at,
                })
                .collect(),
            recorded: look.cells.iter().map(|cell| (cell.energy, focus_from(cell.focus))).collect(),
            fx: look
                .fx
                .iter()
                .filter_map(|o| Some((kind_back(o.kind)?, o.include.clone(), o.exclude.clone())))
                .collect(),
        })
        .collect();
    desk.live_fx = FxKind::ALL.iter().map(|kind| (*kind, show.fx_palette(kind_of(*kind)))).collect();
    desk.library = library(screen)
        .into_iter()
        .map(|(name, family)| {
            let own = show.tags_of_effect(&name);
            let tags = if own.is_empty() {
                family.split_whitespace().map(str::to_owned).collect()
            } else {
                own.to_vec()
            };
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
    let swatch = |name: &str| {
        desk.colours
            .iter()
            .find(|(n, _)| n == name)
            .map_or_else(|| "#26262c".to_owned(), |(_, c)| c.clone())
    };
    desk.own_presets = !show.presets.is_empty();
    desk.presets = if show.presets.is_empty() {
        presets_from(&desk.colours)
    } else {
        show.presets
            .iter()
            .map(|p| ColourPreset {
                name: p.name.clone(),
                colours: p.colours.iter().map(|c| (c.clone(), swatch(c))).collect(),
            })
            .collect()
    };
    let points = focus_points(palettes);
    desk.stage = stage_points(show, &points);
    desk.points = points.into_iter().map(|(name, _)| name).collect();
    (desk.can_undo, desk.can_redo) = screen.look_history.borrow().can(show);
    desk.library_looks = launcher_model::library_looks::listed(ignition_library::Library::shared());
    // The person's generic live actions over the factory's (a file that
    // doesn't read is left out: the factory's plays).
    desk.user_actions = dirs::data_dir()
        .map(|data| ignition_library::actions::read_user_folder(&ignition_library::actions::user_folder(&data)).0)
        .unwrap_or_default();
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
    rig.patch
        .bindings()
        .roles
        .iter()
        .map(|(role, selection)| (role.clone(), groups(selection)))
        .filter(|(_, g)| !g.is_empty())
        .collect()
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
    if let Some(preset) = seeded
        .as_ref()
        .and_then(|s| s.preset.as_deref())
        .and_then(|p| library.presets.get(p))
    {
        library_preset(screen, preset);
    }
    let focus = seeded.as_ref().map_or(busk.peek().focus, |s| s.focus);
    let at = launcher_view::now_ms();
    if busk.peek().auto {
        let bpm = busk.peek().bpm;
        busk.write().planner.manual(at, bpm);
    }
    let mut drives = busk.write().press(BuskPress::Change {
        change: Change::Look(Some(look.name.clone())),
        at,
    });
    drives.extend(busk.write().press(BuskPress::Change {
        change: Change::Focus(focus),
        at,
    }));
    let state = busk.peek().clone();
    drive(screen, &state, drives);
}

/// The look Ignition opens on when nothing else is up: the factory
/// library's Walk-in (owner, 2026-12-15: the room before the show). A hold,
/// so hits wait for a look; Default is the library's playable stage.
pub const DEFAULT_LOOK: &str = "walk-in";

/// The colour scheme a session with none gets, so its desk has colour slots.
pub const DEFAULT_SCHEME: &str = "Default";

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
    let palettes = &project.show.palettes;
    if palettes.scheme.is_none() {
        if palettes.scheme_named(DEFAULT_SCHEME).is_none() {
            let slots = [("Primary", "Deep Blue"), ("Accent", "Amber")]
                .into_iter()
                .map(|(slot, colour)| (slot.to_owned(), colour.to_owned()))
                .collect();
            steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme {
                scheme: palette::Scheme {
                    name: DEFAULT_SCHEME.to_owned(),
                    slots,
                    meta: palette::Meta::default(),
                },
            }));
        }
        steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme {
            scheme: Some(DEFAULT_SCHEME.to_owned()),
        }));
    }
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
        // The look the busk had is the same by name: let go of it first, so
        // playing it again lands (on the new desk's columns).
        let mut busk = busk;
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
    let roles = launcher_model::library_looks::role_groups(library, &role_bindings(screen));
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
                .map(|c| playback::CellColumn {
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
    let look = playback::Look {
        id: LookId(id),
        name: seeded.name.clone(),
        cells,
        fx: seeded
            .fx
            .iter()
            .map(|(kind, include, exclude)| playback::FxOverride {
                kind: kind_of(*kind),
                include: include.clone(),
                exclude: exclude.clone(),
            })
            .collect(),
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
    screen.run_action(actions::Action::Desk(DeskAction::AddLook { look, index: usize::MAX }));
}

/// A library colour preset written into the `Live` scheme: its back,
/// accent, front and hit into the scheme's Primary, Secondary, Tertiary
/// and Accent slots (where it has them; else its slots in order), played.
fn library_preset(screen: &Screen, preset: &ignition_library::Preset) {
    use launcher_model::library_looks::scheme_slot;
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let Some(base) = palettes
        .scheme
        .as_deref()
        .and_then(|name| palettes.scheme_named(name))
        .or_else(|| palettes.schemes.first())
    else {
        return;
    };
    let mut steps = Vec::new();
    if palettes.scheme_named(LIVE_SCHEME).is_none() {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme {
            scheme: palette::Scheme {
                name: LIVE_SCHEME.to_owned(),
                slots: base.slots.clone(),
                meta: base.meta.clone(),
            },
        }));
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
            steps.push(actions::Action::Palette(palette::PaletteAction::SetSchemeSlot {
                scheme: LIVE_SCHEME.to_owned(),
                slot: target,
                colour: Some(colour.clone()),
            }));
        }
    }
    if palettes.scheme.as_deref() != Some(LIVE_SCHEME) {
        steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme {
            scheme: Some(LIVE_SCHEME.to_owned()),
        }));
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
            palette::Body::Position(palette::Position::FocusPoint { x, y, z }) => {
                Some((p.name.clone(), patch::Vec3 { x: *x, y: *y, z: *z }))
            }
            _ => None,
        })
        .collect()
}

/// The position entries that aim at one of `points`, each name once.
fn stage_points(desk: &playback::Desk, points: &[(String, patch::Vec3)]) -> Vec<StagePoint> {
    let mut out: Vec<StagePoint> = Vec::new();
    for entry in desk.columns.iter().flat_map(|column| &column.entries) {
        let playback::Content::Palette { palette } = &entry.content else {
            continue;
        };
        if palette.kind != palette::PaletteKind::Position || out.iter().any(|each| each.name == entry.name) {
            continue;
        }
        if let Some((_, at)) = points.iter().find(|(name, _)| *name == palette.name) {
            out.push(StagePoint {
                name: entry.name.clone(),
                across: at.x as f32,
                down: at.y as f32,
            });
        }
    }
    out
}

/// A colour of `name` made ready on `columns`: the palette where neither
/// the show nor its venue has one, and each column's entry (one undo step).
fn add_colour_entries(screen: &Screen, name: &str, css: &str, columns: &[u32]) {
    let project = screen.project.peek().clone();
    let mut steps = Vec::new();
    if show_import::pairing::rig(&project)
        .show
        .palettes
        .get(palette::PaletteKind::Colour, name)
        .is_none()
    {
        let Some(colour) = colour_of(css) else { return };
        steps.push(actions::Action::Palette(palette::PaletteAction::AddPalette {
            palette: palette::Palette::new(name, palette::Body::Colour(colour)),
        }));
    }
    for column in columns.iter().filter_map(|id| project.show.desk.column(ColumnId(*id))) {
        if column.entries.iter().any(|entry| entry.name == name) {
            continue;
        }
        let id = column.entries.iter().map(|entry| entry.id.0).max().map_or(1, |most| most + 1);
        let entry = playback::Entry {
            id: EntryId(id),
            name: name.to_owned(),
            content: playback::Content::Palette {
                palette: palette::PaletteRef {
                    kind: palette::PaletteKind::Colour,
                    name: name.to_owned(),
                },
            },
            mode: playback::Mode::Latch,
            releases_all: false,
            tags: Vec::new(),
        };
        steps.push(actions::Action::Desk(DeskAction::AddDeskEntry {
            column: column.id,
            entry,
            index: usize::MAX,
        }));
    }
    if !steps.is_empty() {
        screen.run_actions(steps);
    }
}

/// `#rrggbb` as a colour.
fn colour_of(css: &str) -> Option<palette::Colour> {
    let hex = css.strip_prefix('#').filter(|hex| hex.len() == 6)?;
    let part = |at: usize| Some(f32::from(u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()?) / 255.0);
    Some(palette::Colour::rgb(part(0)?, part(2)?, part(4)?))
}

/// An edit of the looks or the presets, kept to be taken back.
fn edit_looks(screen: &Screen, action: DeskAction) {
    screen.look_history.borrow_mut().asked(&screen.project.peek().show.desk, &action);
    screen.run_action(actions::Action::Desk(action));
}

/// Edits of the looks taken back or done again: one step together.
fn put_looks(screen: &Screen, steps: Vec<DeskAction>) {
    if !steps.is_empty() {
        screen.run_actions(steps.into_iter().map(actions::Action::Desk).collect());
    }
}

/// The desk's groups whose placed fixtures, at rest, mostly light one of
/// `leads` (the front lights covering the lead).
fn lead_groups(screen: &Screen, desk: &PhoneDesk, leads: &[String]) -> Vec<usize> {
    let project = screen.project.read();
    let rig = show_import::pairing::rig(&project);
    let points: Vec<patch::Vec3> = focus_points(&rig.show.palettes)
        .into_iter()
        .filter(|(name, _)| leads.contains(name))
        .map(|(_, at)| at)
        .collect();
    if points.is_empty() {
        return Vec::new();
    }
    let groups = rig.patch.groups();
    (0..desk.groups.len())
        .filter(|n| {
            let Some(group) = groups.iter().find(|g| g.name == desk.groups[*n].name) else {
                return false;
            };
            let placed: Vec<(u32, patch::Vec3, patch::Quat, f32)> = group
                .chans
                .iter()
                .filter_map(|chan| {
                    rig.patch
                        .get(*chan)
                        .and_then(|p| p.placement.as_ref().map(|at| (*chan, at.position, at.orientation, BEAM_HALF_ANGLE)))
                })
                .collect();
            let lit = points
                .iter()
                .map(|point| light_patch::focus::covering(&placed, *point).len())
                .max()
                .unwrap_or(0);
            !placed.is_empty() && lit * 2 >= placed.len()
        })
        .collect()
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
    let effect = effect.to_owned();
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let found = palettes
        .palettes
        .iter()
        .find(|p| matches!(&p.body, palette::Body::Fx(fx) if fx.effect == effect))
        .map(|p| p.name.clone());
    let mut steps = Vec::new();
    let name = found.unwrap_or_else(|| {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddPalette {
            palette: palette::Palette::new(
                effect.clone(),
                palette::Body::Fx(palette::Fx {
                    effect: effect.clone(),
                    ..palette::Fx::default()
                }),
            ),
        }));
        effect.clone()
    });
    let into = project.show.desk.column(ColumnId(column))?;
    let id = into.entries.iter().map(|e| e.id.0).max().map_or(1, |most| most + 1);
    let entry = playback::Entry {
        id: EntryId(id),
        name: if into.entries.iter().any(|e| e.name == effect) {
            format!("{effect} {id}")
        } else {
            effect.clone()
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
    steps.push(actions::Action::Desk(DeskAction::AddDeskEntry {
        column: ColumnId(column),
        entry,
        index: usize::MAX,
    }));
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
    /// The front layer last laid, and the look, focus and leads it was
    /// worked out for: an energy move alone lays it again as it was.
    static LAYER: std::cell::RefCell<Option<((String, u32, Vec<String>), Vec<DeskPress>)>> = const { std::cell::RefCell::new(None) };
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
        spawn(async move {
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
    let fresh = || {
        let mut desk = crate::launcher::phone_desk(screen);
        fill(screen, &mut desk);
        desk
    };
    let built = needs_desk.then(fresh);
    let late = std::cell::OnceCell::new();
    let desk = || built.as_ref().unwrap_or_else(|| late.get_or_init(fresh));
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
                let key = (look.clone(), focus.to_bits(), busk.leads.clone());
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
                    let screen = screen.clone();
                    spawn(async move {
                        for _ in 0..20 {
                            futures_timer::Delay::new(std::time::Duration::from_millis(100)).await;
                            if screen.run_playback(recall.clone()).is_ok() {
                                break;
                            }
                        }
                    });
                }
                if kept.is_none() {
                    let desk = desk();
                    let own = desk
                        .look_named(&look)
                        .is_some_and(|l| l.recorded.iter().any(|(_, f)| *f == Focus::nearest(focus)));
                    let presses: Vec<DeskPress> = if own {
                        Vec::new()
                    } else {
                        let leads = lead_groups(screen, desk, &busk.leads);
                        desk.focus_layer(focus, &leads)
                            .into_iter()
                            .chain(desk.lead_aim(&busk.leads))
                            .collect()
                    };
                    LAYER.with_borrow_mut(|kept| *kept = Some((key, presses.clone())));
                    presses.into_iter().for_each(|one| press(screen, one));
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
                match shape.cloned().or_else(|| shaped(screen, busk)) {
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
            Drive::BuildEnd { item } => run_fx(screen, desk().item_presses(&item, false)),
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
        song_cues(screen, busk.cues);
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
        .map(|at| {
            lead_groups(screen, desk, &[at])
                .into_iter()
                .filter_map(|n| desk.groups.get(n).map(|g| g.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let lit = layer(desk, look, &roles, &on_point);
    let out = if on {
        presses(desk, &lit, library.presets.get(&look.default_preset))
    } else {
        released(desk, &lit)
    };
    out.into_iter().for_each(|one| press(screen, one));
}

/// Colour `colour` of preset `preset` in the scheme's first slot, the next
/// in the second, and on: written into the `Live` scheme (the song's own
/// slots' names, its own colours kept), which plays.
fn colour_preset(screen: &Screen, desk: &PhoneDesk, preset: usize, colour: usize) {
    let Some(preset) = desk.presets.get(preset).filter(|p| !p.colours.is_empty()) else {
        return;
    };
    let project = screen.project.peek().clone();
    let palettes = &project.show.palettes;
    let Some(base) = palettes.scheme.as_deref().and_then(|name| palettes.scheme_named(name)) else {
        return;
    };
    let mut steps = Vec::new();
    if palettes.scheme_named(LIVE_SCHEME).is_none() {
        steps.push(actions::Action::Palette(palette::PaletteAction::AddScheme {
            scheme: palette::Scheme {
                name: LIVE_SCHEME.to_owned(),
                slots: base.slots.clone(),
                meta: base.meta.clone(),
            },
        }));
    }
    for (k, slot) in base.slots.keys().enumerate() {
        let (name, _) = &preset.colours[(colour + k) % preset.colours.len()];
        steps.push(actions::Action::Palette(palette::PaletteAction::SetSchemeSlot {
            scheme: LIVE_SCHEME.to_owned(),
            slot: slot.clone(),
            colour: Some(name.clone()),
        }));
    }
    if palettes.scheme.as_deref() != Some(LIVE_SCHEME) {
        steps.push(actions::Action::Palette(palette::PaletteAction::SetScheme {
            scheme: Some(LIVE_SCHEME.to_owned()),
        }));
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
        LightAsk::Presets(all) => edit_looks(
            screen,
            DeskAction::SetColourPresets {
                presets: all
                    .into_iter()
                    .map(|(name, colours)| playback::ColourPreset { name, colours })
                    .collect(),
            },
        ),
        LightAsk::Gel { name, css, columns } => add_colour_entries(screen, &name, &css, &columns),
        LightAsk::Undo => {
            let steps = screen.look_history.borrow_mut().undo(&screen.project.peek().show.desk);
            put_looks(screen, steps);
        }
        LightAsk::Redo => {
            let steps = screen.look_history.borrow_mut().redo(&screen.project.peek().show.desk);
            put_looks(screen, steps);
        }
        LightAsk::AutoGo | LightAsk::Reroll => {
            let mut desk = crate::launcher::phone_desk(screen);
            fill(screen, &mut desk);
            let acts = {
                let mut now = busk.write();
                let looks: Vec<String> = desk.looks.iter().map(|l| l.name.clone()).collect();
                let (playing, energy, roll) = (now.look.clone(), now.energy, launcher_view::now_ms().fract());
                if matches!(asked, LightAsk::Reroll) {
                    now.planner.reroll(&looks, playing.as_deref(), energy, roll)
                } else {
                    let (hits, builds, fills) = (
                        desk.choices_at(FxKind::Hit, playing.as_deref(), now.energy),
                        desk.choices_at(FxKind::Build, playing.as_deref(), now.energy),
                        desk.choices_at(FxKind::Fill, playing.as_deref(), now.energy),
                    );
                    let heard = Heard {
                        now: launcher_view::now_ms(),
                        beat: now.beat,
                        bpm: now.bpm,
                        section: None,
                        look: playing.as_deref(),
                        energy,
                        looks: &looks,
                        hits: &hits,
                        builds: &builds,
                        fills: &fills,
                    };
                    now.planner.fire(&heard, roll)
                }
            };
            act(screen, busk, acts);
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
                Some(BuskPress::Hit {
                    item: None,
                    at: at + 250.0,
                })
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
            DeskAction::AddLook {
                look: playback::Look::new(LookId(id), name),
                index: usize::MAX,
            }
        }
        LookPress::Record { look, step, focus } => DeskAction::RecordLookCell {
            look: LookId(look),
            cell: playback::LookCell {
                energy: step,
                focus: focus_of(focus),
                columns: screen.desk_live().record(desk),
            },
        },
        LookPress::Clear { look, step, focus } => DeskAction::ClearLookCell {
            look: LookId(look),
            energy: step,
            focus: focus_of(focus),
        },
        LookPress::Rename { look, name } => DeskAction::RenameLook { look: LookId(look), name },
        LookPress::Delete { look } => DeskAction::RemoveLook { look: LookId(look) },
        LookPress::Steps { look, steps } => DeskAction::SetLookSteps {
            look: LookId(look),
            steps: steps
                .into_iter()
                .map(|s| playback::EnergyStep {
                    id: s.id,
                    name: s.name,
                    at: s.at,
                })
                .collect(),
        },
        LookPress::Fx {
            look,
            kind,
            include,
            exclude,
        } => DeskAction::SetLookFx {
            look: LookId(look),
            kind: kind_of(kind),
            include,
            exclude,
        },
    };
    edit_looks(screen, action);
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
                .map(|(column, entry)| {
                    actions::Action::Desk(DeskAction::SetDeskEntry {
                        column,
                        entry: playback::Entry {
                            tags: tags.clone(),
                            ..entry.clone()
                        },
                    })
                })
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
    let sections = song_base::sections(&project.marks);
    sections.iter().rposition(|region| region.start <= at).map(|n| n as i64)
}

/// Whether the busk has anything that runs on time.
fn ticking(busk: &Busk) -> bool {
    busk.auto
        || busk.build.as_ref().is_some_and(|b| b.running())
        || busk.groove.is_some()
        || !busk.due.is_empty()
        || busk.pending_at.is_some()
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
                if playing && !was_playing && busk.peek().freezing() {
                    let drives = busk.write().transport_started();
                    let now = busk.peek().clone();
                    drive(&screen, &now, drives);
                }
                was_playing = playing;
                if ticks.is_multiple_of(LIVE_EVERY) && *shown.peek() {
                    refresh_live(&screen, live);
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
                    if ticks.is_multiple_of(2) {
                        play_plan(&screen, busk);
                    }
                    continue;
                }
                // AUTO thinks five times a second: it reads the whole desk.
                // AUTO reads the desk as the pages have it (made once per
                // change of the show or of what's live).
                if busk.peek().auto && busk.peek().hold.is_none() && ticks.is_multiple_of(5) {
                    // Off Ignition's tabs AUTO still plays: the desk made here.
                    let desk = desk.peek().clone().unwrap_or_else(|| {
                        let mut desk = crate::launcher::phone_desk(&screen);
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
                        let (hits, builds, fills) = (
                            desk.choices_at(FxKind::Hit, playing.as_deref(), now.energy),
                            desk.choices_at(FxKind::Build, playing.as_deref(), now.energy),
                            desk.choices_at(FxKind::Fill, playing.as_deref(), now.energy),
                        );
                        let section = section_at(&screen);
                        let heard = Heard {
                            now: at,
                            beat: now.beat,
                            bpm: now.bpm,
                            section,
                            look: playing.as_deref(),
                            energy: now.energy,
                            looks: &looks,
                            hits: &hits,
                            builds: &builds,
                            fills: &fills,
                        };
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
    let beats_per_bar = f64::from(tempo.signature_at(time::Seconds(seconds)).numerator.max(1));
    Some(Clock {
        beat,
        bar,
        beats_per_bar,
        sections,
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
                    let roles = role_groups(library, &role_bindings(screen));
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
        let presses = as_presses(&act, &busk.peek(), &palette, at, beats_per_bar);
        let mut drives = Vec::new();
        for press in presses {
            drives.extend(busk.write().press(press));
        }
        let state = busk.peek().clone();
        drive_with(screen, &state, drives, shape.as_ref());
    }
}
