//! Shared recital-show fixture and busk driver for lighting correctness tests
//! and realtime performance benchmarks.

#![allow(dead_code)]

use std::io::Read as _;

use actions::{Action, Request};
use launcher_model::busk::{Busk, BuskPress, Drive, Hold};
use launcher_model::desk::{DeskColumn, DeskEntry, DeskParam, DeskPress, Family, FxRun, PhoneDesk, Whose};
use launcher_model::live_fx::{FxItem, FxKind, Tagged};
use playback::{ColumnId, DeskAction, DeskConvert, EntryId, Live, Param, PlaybackAction, PlaybackRead};
use project::Project as _;
use session::Author;
use show_import::{AudioPlan, Imported, Sources, import};
use studio_engine::Engine;

/// Every busk operation required to work cleanly on top of a running show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuskOp {
    Hit,
    Fill,
    Build,
    Stop,
    StopGroove,
    BlueOut,
    BlackOut,
    WalkIn,
}

impl BuskOp {
    pub const ALL: [BuskOp; 8] = [
        BuskOp::Hit,
        BuskOp::Fill,
        BuskOp::Build,
        BuskOp::Stop,
        BuskOp::StopGroove,
        BuskOp::BlueOut,
        BuskOp::BlackOut,
        BuskOp::WalkIn,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            BuskOp::Hit => "Hit",
            BuskOp::Fill => "Fill",
            BuskOp::Build => "Build",
            BuskOp::Stop => "Stop",
            BuskOp::StopGroove => "Stop groove",
            BuskOp::BlueOut => "Blue Out",
            BuskOp::BlackOut => "Black Out",
            BuskOp::WalkIn => "Walk-in",
        }
    }
}

/// Import the full recital show (`Out of the Black` on `room138-cbu` with
/// `ignition.ig-profile` and `jt-recital.json` library): 65 cues, 54 effects,
/// 1,197 drum hits, 21 sections.
#[must_use]
pub fn import_out_of_the_black() -> Imported {
    let data = lighting_data::root().join("data");
    let mut song = String::new();
    flate2::read::ZlibDecoder::new(
        std::fs::read(data.join("songs/jt-recital/out-of-the-black.json.zz"))
            .expect("recital song")
            .as_slice(),
    )
    .read_to_string(&mut song)
    .expect("decompress recital song");
    let plan: AudioPlan = serde_json::from_str(
        &std::fs::read_to_string(data.join("songs/jt-recital/out-of-the-black.audio.json")).expect("audio plan"),
    )
    .expect("parse audio plan");
    let set = std::fs::read_to_string(data.join("library/jt-recital.json")).expect("set library");
    let mut fixtures = light_fixture::Library::load_dir(data.join("fixtures"));
    fixtures.load_aliases(data.join("gdtf/aliases.json"));
    import(&Sources {
        song: &song,
        plan: &plan,
        set_library: Some(&set),
        venue: &data.join("venues/room138-cbu"),
        profile: &data.join("profiles/ignition.ig-profile"),
        fixtures: &fixtures,
    })
    .expect("import Out of the Black")
}

/// Load `imported` into `engine`, open the shipped effect library, and set up
/// a desk (`DeskFromRig`, or `ConvertShow` + `RefreshDesk` when `convert_show`
/// is true so timeline clips themselves are `ClipContent::Press`).
pub fn load_show(engine: &Engine, imported: &Imported, effects_dir: &std::path::Path, convert_show: bool) {
    engine.open_effect_library(effects_dir);
    engine
        .project
        .execute_all(imported.project.building_actions())
        .expect("load recital project");
    if convert_show {
        run_action(engine, Action::DeskConvert(DeskConvert::ConvertShow));
        run_action(engine, Action::DeskConvert(DeskConvert::RefreshDesk));
    } else {
        run_action(engine, Action::DeskConvert(DeskConvert::DeskFromRig));
    }
}

/// Run an engine action as the local operator and unwrap.
pub fn run_action(engine: &Engine, action: Action) -> Option<serde_json::Value> {
    engine
        .run(Request {
            by: Author::LOCAL,
            action,
        })
        .unwrap_or_else(|why| panic!("action failed: {why}"))
}

/// Read the engine's current live desk state.
#[must_use]
pub fn desk_live(engine: &Engine) -> Live {
    let val = run_action(engine, Action::PlaybackRead(PlaybackRead::DeskState)).expect("desk state json");
    serde_json::from_value(val).expect("parse Live")
}

/// Build the `PhoneDesk` view from the engine's project and live desk state,
/// matching `apps/studio/src/launcher.rs::desk_of`.
#[must_use]
pub fn phone_desk(engine: &Engine) -> PhoneDesk {
    let project = engine.project.state();
    let live = desk_live(engine);
    let (desk, palettes) = (&project.show.desk, &project.show.palettes);
    let css = |colour: palette::Colour| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02x}{:02x}{:02x}", byte(colour.red), byte(colour.green), byte(colour.blue))
    };
    let swatch_of = |name: &str| -> Vec<String> {
        if let Some(palette) = palettes.get(palette::PaletteKind::Colour, name) {
            return match palette.swatch(palettes) {
                palette::Swatch::Colours(colours) => colours.into_iter().map(css).collect(),
                _ => Vec::new(),
            };
        }
        palettes
            .colour(name)
            .or_else(|| name.split_whitespace().next().and_then(|word| palettes.colour(word)))
            .map(css)
            .into_iter()
            .collect()
    };
    let columns = desk
        .columns
        .iter()
        .map(|column| {
            let state = live.columns.get(&column.id);
            let family = Family::of(
                &serde_json::to_value(column.family)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default(),
            );
            let entries = column
                .entries
                .iter()
                .map(|entry| {
                    let (off, swatch) = match &entry.content {
                        playback::Content::Off => (true, Vec::new()),
                        playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Colour => {
                            (false, swatch_of(&palette.name))
                        }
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
                            playback::Content::Palette { palette } if palette.kind == palette::PaletteKind::Fx => {
                                match palettes.get(palette::PaletteKind::Fx, &palette.name).map(|found| &found.body) {
                                    Some(palette::Body::Fx(fx)) => Some(fx.effect.clone()),
                                    _ => None,
                                }
                            }
                            _ => None,
                        },
                        tags: entry.tags.clone(),
                        level: match &entry.content {
                            playback::Content::Palette { palette }
                                if palette.kind == palette::PaletteKind::Intensity =>
                            {
                                match palettes
                                    .get(palette::PaletteKind::Intensity, &palette.name)
                                    .map(|found| found.swatch(palettes))
                                {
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
            let group = column.target.as_ref().map(|target| {
                column
                    .name
                    .rsplit_once(' ')
                    .map_or_else(|| format!("{target:?}"), |(group, _)| group.to_owned())
            });
            (group, made)
        })
        .collect();
    PhoneDesk::of(columns)
}

/// Convert a `DeskPress` into the engine's `PlaybackAction` and run it.
pub fn run_desk_press(engine: &Engine, press: DeskPress) {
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
        DeskPress::Release { column } => PlaybackAction::ReleaseColumn {
            column: ColumnId(column),
        },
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
        DeskPress::MakeDesk => {
            run_action(engine, Action::DeskConvert(DeskConvert::DeskFromRig));
            return;
        }
        DeskPress::RefreshDesk => {
            run_action(engine, Action::DeskConvert(DeskConvert::RefreshDesk));
            return;
        }
    };
    run_action(engine, Action::Playback(action));
}

fn add_effect_entry(engine: &Engine, column: u32, effect: &str) -> Option<u32> {
    let project = engine.project.state();
    let palettes = &project.show.palettes;
    let found = palettes
        .palettes
        .iter()
        .find(|p| matches!(&p.body, palette::Body::Fx(fx) if fx.effect == effect))
        .map(|p| p.name.clone());
    let name = found.unwrap_or_else(|| {
        run_action(
            engine,
            Action::Palette(palette::PaletteAction::AddPalette {
                palette: palette::Palette::new(
                    effect.to_owned(),
                    palette::Body::Fx(palette::Fx {
                        effect: effect.to_owned(),
                        ..palette::Fx::default()
                    }),
                ),
            }),
        );
        effect.to_owned()
    });
    let into = project.show.desk.column(ColumnId(column))?;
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
    run_action(
        engine,
        Action::Desk(DeskAction::AddDeskEntry {
            column: ColumnId(column),
            entry,
            index: usize::MAX,
        }),
    );
    Some(id)
}

fn run_fx(engine: &Engine, runs: Vec<FxRun>) {
    for run in runs {
        match run {
            FxRun::Press(one) => run_desk_press(engine, one),
            FxRun::Add { column, effect } => {
                if let Some(entry) = add_effect_entry(engine, column, &effect) {
                    run_desk_press(engine, DeskPress::Select { column, entry });
                }
            }
            FxRun::AddFlashed { column, effect } => {
                run_action(engine, Action::Playback(PlaybackAction::FlashEffect { column: playback::ColumnId(column), effect, down: true }));
            }
            FxRun::FlashEffectOff { column, effect } => {
                run_action(engine, Action::Playback(PlaybackAction::FlashEffect { column: playback::ColumnId(column), effect, down: false }));
            }
        }
    }
}

/// Apply `drives` from `Busk::press` / `Busk::tick` to `engine` with the same
/// batching (`hold_lighting_builds`) and action translation as
/// `apps/studio/src/lights_busk.rs::drive_with`.
pub fn apply_drives(engine: &Engine, desk: &PhoneDesk, drives: Vec<Drive>) {
    if drives.is_empty() {
        return;
    }
    let held = drives.iter().any(|d| matches!(d, Drive::Hold { .. }));
    let _built_once = engine.hold_lighting_builds();
    for one in drives {
        match one {
            Drive::Hold { hold, fade } => {
                let look_id = engine
                    .project
                    .state()
                    .show
                    .desk
                    .look_named(hold.name())
                    .map(|l| l.id);
                match look_id {
                    Some(look) => {
                        run_action(
                            engine,
                            Action::Playback(PlaybackAction::RecallLook {
                                look,
                                energy: 0.5,
                                focus: 1.0,
                                fade: (fade > 0.0).then_some(fade),
                                keep: Vec::new(),
                            }),
                        );
                    }
                    None => {
                        for one in desk.hold_presses(hold, fade) {
                            run_desk_press(engine, one);
                        }
                    }
                }
            }
            Drive::Release => run_desk_press(engine, DeskPress::ReleaseAll),
            // As `lights_busk::hold_off`: what the hold took, then the show seen.
            Drive::HoldOff { hold } => {
                let live = desk_live(engine);
                let mut columns: Vec<u32> = live.columns.iter().filter(|(_, c)| c.locked).map(|(id, _)| id.0).collect();
                columns.extend(desk.hold_columns(hold));
                columns.sort_unstable();
                columns.dedup();
                for column in columns {
                    run_desk_press(engine, DeskPress::Release { column });
                }
                run_action(engine, Action::Playback(PlaybackAction::HoldOverShow { on: false }));
            }
            Drive::Hit { item, down } | Drive::Fill { item, down } => {
                run_fx(engine, desk.item_presses(&item, down));
            }
            Drive::Build { item, strength } => {
                if strength <= 0.0 {
                    run_fx(engine, desk.item_presses(&item, true));
                }
                for one in desk.strength_presses(&item, strength) {
                    run_desk_press(engine, one);
                }
            }
            Drive::BuildEnd { item } => run_fx(engine, desk.item_presses(&item, false)),
            Drive::Freeze(level) => {
                run_action(engine, Action::Playback(PlaybackAction::Freeze { level }));
            }
            Drive::Desk(presses) => {
                for one in presses {
                    run_desk_press(engine, one);
                }
            }
            Drive::Speed(by) => {
                for one in desk.speed_presses(by) {
                    run_desk_press(engine, one);
                }
            }
            Drive::Masters(m) => {
                run_action(
                    engine,
                    Action::Playback(PlaybackAction::SetMasters {
                        intensity: Some(m.intensity),
                        fx_size: Some(m.fx_size),
                        fx_speed: Some(m.fx_speed),
                    }),
                );
            }
            Drive::Look { .. }
            | Drive::Talking(_)
            | Drive::Colour { .. }
            | Drive::Leads(_)
            | Drive::View(_)
            | Drive::Audition(_)
            | Drive::SongCues(_) => {}
        }
    }
    if held {
        let locks = desk_live(engine).locks_for(&engine.project.state().show.desk, playback::SongCues::Off);
        for lock in locks {
            run_action(engine, Action::Playback(lock));
        }
        run_action(engine, Action::Playback(PlaybackAction::HoldOverShow { on: true }));
    }
}

/// Pick real desk items for Hit, Fill, Build, and Stop from `desk` so each
/// busk operation drives real fixtures on the rig.
#[derive(Debug, Clone)]
pub struct BuskItems {
    pub hit: Tagged,
    pub fill: FxItem,
    pub build: FxItem,
    pub stop: Tagged,
}

impl BuskItems {
    #[must_use]
    pub fn pick(desk: &PhoneDesk) -> Self {
        let hit_entry = desk
            .groups
            .iter()
            .flat_map(|g| &g.columns)
            .filter(|c| c.family == Family::Hit)
            .flat_map(|c| &c.entries)
            .find(|e| !e.off && e.flash)
            .map(|e| Tagged {
                item: FxItem::Entry(e.name.clone()),
                tags: vec!["hit".into()],
            });
        let fx_entries: Vec<String> = desk
            .groups
            .iter()
            .flat_map(|g| &g.columns)
            .filter(|c| c.family == Family::Fx)
            .flat_map(|c| &c.entries)
            .filter(|e| !e.off)
            .map(|e| e.name.clone())
            .collect();
        let hit = hit_entry
            .or_else(|| desk.action_choices(FxKind::Hit, None, 0.7).choices.into_iter().next())
            .expect("at least one hit item on desk");
        // Prefer an existing FX entry on the desk so repeated busks don't add
        // project entries on iteration 0; fall back to action_choices.
        let pick_fx = |preferred: &[&str], kind: FxKind| -> FxItem {
            for kw in preferred {
                if let Some(name) = fx_entries.iter().find(|n| n.to_lowercase().contains(kw)) {
                    return FxItem::Entry(name.clone());
                }
            }
            if let Some(first) = fx_entries.first() {
                return FxItem::Entry(first.clone());
            }
            desk.action_choices(kind, None, 0.7)
                .choices
                .into_iter()
                .next()
                .map(|t| t.item)
                .expect("at least one FX item")
        };
        let fill = pick_fx(&["strobe", "chase", "pulse", "sparkle", "flash", "wave"], FxKind::Fill);
        let build = pick_fx(&["riser", "build", "strobe", "chase", "pulse", "sweep"], FxKind::Build);
        let stop = hit.clone();
        Self { hit, fill, build, stop }
    }
}

/// Create a `Busk` configured for synced show playback (no hold, no look,
/// AUTO off — the programmed show drives the rig underneath).
#[must_use]
pub fn synced_busk() -> Busk {
    let mut busk = Busk::default();
    busk.auto = false;
    busk.hold = None;
    busk.look = None;
    busk
}

/// Engage `op` on `busk` at `at_ms`, returning the drives to apply.
pub fn engage(busk: &mut Busk, items: &BuskItems, op: BuskOp, at_ms: f64) -> Vec<Drive> {
    match op {
        BuskOp::Hit => busk.press(BuskPress::Hit {
            item: Some(items.hit.clone()),
            at: at_ms,
        }),
        BuskOp::Fill => busk.press(BuskPress::Fill(Some(items.fill.clone()))),
        BuskOp::Build => {
            let mut drives = busk.press(BuskPress::Build {
                item: items.build.clone(),
                at: at_ms,
            });
            // Ramp immediately to 0.75 so the build visibly layers over the show.
            drives.extend(busk.press(BuskPress::BuildFader(0.75)));
            drives
        }
        BuskOp::Stop => busk.press(BuskPress::Stop {
            item: Some(items.stop.clone()),
            at: at_ms,
        }),
        BuskOp::StopGroove => busk.press(BuskPress::Groove { down: true, at: at_ms }),
        BuskOp::BlueOut => busk.press(BuskPress::Hold(Hold::BlueOut)),
        BuskOp::BlackOut => busk.press(BuskPress::Hold(Hold::BlackOut)),
        BuskOp::WalkIn => busk.press(BuskPress::Hold(Hold::WalkIn)),
    }
}

/// Release / end `op` on `busk` at `at_ms`, returning the drives to apply.
pub fn release(busk: &mut Busk, op: BuskOp, at_ms: f64) -> Vec<Drive> {
    match op {
        BuskOp::Hit => busk.press(BuskPress::Hit { item: None, at: at_ms }),
        BuskOp::Fill => busk.press(BuskPress::Fill(None)),
        BuskOp::Build => busk.press(BuskPress::BuildEnd),
        BuskOp::Stop => busk.press(BuskPress::Stop { item: None, at: at_ms }),
        BuskOp::StopGroove => busk.press(BuskPress::Groove { down: false, at: at_ms }),
        BuskOp::BlueOut => busk.press(BuskPress::Hold(Hold::BlueOut)),
        BuskOp::BlackOut => busk.press(BuskPress::Hold(Hold::BlackOut)),
        BuskOp::WalkIn => busk.press(BuskPress::Hold(Hold::WalkIn)),
    }
}

/// Compare two `dmx_outlet::Lights` snapshots across all active universes,
/// returning a human-readable diff of the first differing channels if any.
#[must_use]
pub fn diff_lights(a: &dmx_outlet::Lights, b: &dmx_outlet::Lights) -> Option<String> {
    let mut universes: Vec<u16> = a
        .numbers
        .iter()
        .chain(b.numbers.iter())
        .copied()
        .filter(|u| *u != 0)
        .collect();
    universes.sort_unstable();
    universes.dedup();
    let mut diffs = Vec::new();
    for u in universes {
        let la = a.universe(u).copied().unwrap_or([0u8; 512]);
        let lb = b.universe(u).copied().unwrap_or([0u8; 512]);
        for ch in 0..512 {
            if la[ch] != lb[ch] {
                diffs.push(format!("u{u}:ch{} ({} != {})", ch + 1, la[ch], lb[ch]));
                if diffs.len() >= 12 {
                    break;
                }
            }
        }
        if diffs.len() >= 12 {
            break;
        }
    }
    if diffs.is_empty() {
        None
    } else {
        Some(diffs.join(", "))
    }
}

/// Sum of all DMX bytes across all universes (useful for verifying lit vs dark).
#[must_use]
pub fn dmx_energy(lights: &dmx_outlet::Lights) -> u64 {
    lights
        .numbers
        .iter()
        .zip(&lights.levels)
        .filter(|(u, _)| **u != 0)
        .flat_map(|(_, levels)| levels.iter())
        .map(|b| u64::from(*b))
        .sum()
}

/// A hit or fill as `lights_busk::drive_with` plays one under a library
/// look: its entries on `groups` (an effect added where a column has none),
/// as strong as `strength` while down, full again when up.
pub fn apply_shaped(engine: &Engine, item: &FxItem, down: bool, groups: &[String], strength: f32) {
    let _built_once = engine.hold_lighting_builds();
    let desk = phone_desk(engine);
    run_fx(engine, desk.item_presses_on(item, down, groups));
    let now = phone_desk(engine);
    for one in now.strength_presses_on(item, if down { strength } else { 1.0 }, groups) {
        run_desk_press(engine, one);
    }
}
