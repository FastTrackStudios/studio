//! A look of Ignition's library on a real desk (docs/ignition, "Looks"):
//! Cinematic Hang seeded onto Room 138's starting desk through the venue's
//! roles, recalled as the busk does (`playback.recall_look`), read back as
//! the stage reads the wire: the back up with the energy, the faces only
//! with focus.

use std::sync::Arc;

use ignition_library::Library;
use launcher_model::busk::Focus;
use launcher_model::desk::{DeskColumn, DeskEntry, DeskGroup, Family, PhoneDesk, Whose};
use launcher_model::desk::{DeskParam, DeskPress, FxRun};
use launcher_model::library_looks::{hit_groups, hit_roles, role_groups, seed, strength_at};
use launcher_model::live_fx::FxItem;
use palette::{Body, PaletteKind, Target};
use playback::{CellColumn, ColumnId, Content, EntryId, Live, LookCell, LookId, Owner, Params, PlaybackAction};
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::tests::pilot::{of_group, room};

const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

/// The desk as the phone shows it (what `apps/studio`'s `phone_desk`
/// makes): each group's columns, each entry's level, colour name or effect.
fn phone(project: &project::ProjectState) -> PhoneDesk {
    let palettes = &project.show.palettes;
    let mut desk = PhoneDesk::default();
    for column in &project.show.desk.columns {
        let Some(Target::Group(group)) = &column.target else { continue };
        let family = match column.family {
            playback::Family::Intensity => Family::Level,
            playback::Family::Colour => Family::Colour,
            playback::Family::Fx => Family::Fx,
            _ => continue,
        };
        let entries = column
            .entries
            .iter()
            .map(|e| {
                let (level, effect, off) = match &e.content {
                    Content::Off => (None, None, true),
                    Content::Palette { palette } => match palettes.get(palette.kind, &palette.name).map(|p| &p.body) {
                        Some(Body::Intensity(i)) if palette.kind == PaletteKind::Intensity => (Some(i.level), None, false),
                        Some(Body::Fx(fx)) => (None, Some(fx.effect.clone()), false),
                        _ => (None, None, false),
                    },
                    _ => (None, None, false),
                };
                DeskEntry {
                    id: e.id.0,
                    name: e.name.clone(),
                    swatch: Vec::new(),
                    flash: false,
                    live: false,
                    held: false,
                    off,
                    level,
                    effect,
                    tags: e.tags.clone(),
                }
            })
            .collect();
        let made = DeskColumn {
            id: column.id.0,
            name: column.name.clone(),
            family,
            whose: Whose::Show,
            locked: false,
            active: false,
            level: 1.0,
            rate: 1.0,
            size: 1.0,
            phase: 0.0,
            entries,
        };
        match desk.groups.iter_mut().find(|g| &g.name == group) {
            Some(g) => g.columns.push(made),
            None => desk.groups.push(DeskGroup {
                name: group.clone(),
                columns: vec![made],
            }),
        }
    }
    desk.library = light_effect_library::Library::shipped()
        .effects()
        .filter(|e| e.alias.is_none())
        .map(|e| (e.name.clone(), e.selectable_tags()))
        .collect();
    desk
}

/// The venue's bindings, profile role → its groups.
fn bindings(project: &project::ProjectState) -> std::collections::BTreeMap<String, Vec<String>> {
    project
        .patch
        .bindings()
        .roles
        .iter()
        .filter_map(|(role, selection)| match selection {
            patch::Selection::Group(name) => Some((role.clone(), vec![name.clone()])),
            _ => None,
        })
        .collect()
}

/// What the rig shows at 2 s with `live` on the desk.
fn shown(project: &project::ProjectState, live: &Live) -> Vec<stage_picture::Reading> {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let played = desk_items::played(&[], &project.show.desk, live, &project.show.palettes, &tempo, DESK);
    let stage = Arc::new(Stage::from_project(&project.patch, &project.fixtures, &project.show));
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let mut frame = Vec::new();
    for k in 0..=80 {
        frame = lights.evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0).levels.to_vec();
    }
    let numbers = lights.evaluate_at(80, time::Seconds(2.0), 0.0).numbers;
    stage_picture::readings(&project.patch, &project.fixtures, |u| {
        numbers.iter().position(|n| *n == u && u != 0).map(|i| &frame[i])
    })
}

fn focus_of(focus: Focus) -> playback::Focus {
    match focus {
        Focus::Dark => playback::Focus::Dark,
        Focus::Silhouette => playback::Focus::Silhouette,
        Focus::Ambient => playback::Focus::Ambient,
        Focus::Lead => playback::Focus::Lead,
        Focus::All => playback::Focus::All,
    }
}

#[test]
fn a_library_look_seeded_onto_room_138_plays_by_energy_and_focus() {
    let room = room();
    let library = Library::shared();
    let roles = role_groups(library, &bindings(&room));
    assert!(roles.contains_key("key") && roles.contains_key("back"), "{roles:?}");
    let seeded = seed(library, "cinematic-hang", &phone(&room), &roles, None).unwrap();
    // As the busk stores it (apps/studio lights_busk::add_look).
    let look = playback::Look {
        id: LookId(1),
        name: seeded.name.clone(),
        cells: seeded
            .cells
            .iter()
            .map(|cell| LookCell {
                energy: cell.step,
                focus: focus_of(cell.focus),
                columns: cell
                    .columns
                    .iter()
                    .map(|c| CellColumn {
                        column: ColumnId(c.column),
                        live: vec![EntryId(c.entry)],
                        params: Params {
                            level: c.level.unwrap_or(1.0),
                            ..Params::default()
                        },
                    })
                    .collect(),
            })
            .collect(),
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
    let lit = room
        .apply(&project::ProjectAction::Desk(playback::DeskAction::AddLook { look, index: 0 }))
        .unwrap();
    let recall = |energy: f32, focus: f32| {
        let by = Owner::Hand { by: "busk".into() };
        let live = Live::default()
            .apply(
                &lit.show.desk,
                &PlaybackAction::RecallLook {
                    look: LookId(1),
                    energy,
                    focus,
                    fade: None,
                    keep: Vec::new(),
                },
                &by,
                0.0,
            )
            .unwrap();
        shown(&lit, &live)
    };
    let level = |read: &[stage_picture::Reading], group: &str| {
        of_group(&lit, read, group)
            .iter()
            .map(|r| r.fixture.intensity)
            .fold(0.0_f32, f32::max)
    };
    let back = roles["back"][0].clone();
    let key = roles["key"][0].clone();
    // Energy 0: dark (no black step: the fader is also the intensity, and
    // below Glow, the first step, the whole look fades).
    let black = recall(0.0, 1.0);
    assert!(level(&black, &back) < 0.05, "0: the back out ({})", level(&black, &back));
    let (at_glow, half) = (recall(0.2, 1.0), recall(0.1, 1.0));
    let (g, h) = (level(&at_glow, &back), level(&half, &back));
    assert!(
        g > 0.05 && (h - g / 2.0).abs() < 0.03,
        "half of Glow's place: half its level ({h} of {g})"
    );
    // Slam at All: the back full, the faces lit.
    let slam = recall(1.0, 1.0);
    assert!(level(&slam, &back) > 0.6, "slam: the back up ({})", level(&slam, &back));
    assert!(level(&slam, &key) > 0.3, "slam at All: faces lit ({})", level(&slam, &key));
    // Slam in the dark: the back still up, the faces dark.
    let dark = recall(1.0, 0.0);
    assert!(
        level(&dark, &back) > 0.6 && level(&dark, &key) < 0.05,
        "dark: back {} key {}",
        level(&dark, &back),
        level(&dark, &key)
    );
    // Glow sits between.
    let glow = recall(0.25, 0.0);
    let (g, s) = (level(&glow, &back), level(&slam, &back));
    assert!(g > 0.05 && g < s, "glow: the back low ({g} under {s})");

    // A hit at Glow in the dark (`lights_busk::drive`): a glimmer, on the
    // roles a low energy reaches (the back, not the faces), as strong as
    // the look's curve says.
    let live = Live::default()
        .apply(
            &lit.show.desk,
            &PlaybackAction::RecallLook {
                look: LookId(1),
                energy: 0.25,
                focus: 0.0,
                fade: None,
                keep: Vec::new(),
            },
            &Owner::Hand { by: "busk".into() },
            0.0,
        )
        .unwrap();
    let groups = hit_groups(&roles, &hit_roles(0.25, Focus::Dark));
    assert!(groups.contains(&back) && !groups.contains(&key), "{groups:?}");
    let (_, hang) = library.look_named("Cinematic Hang").unwrap();
    let strength = strength_at(hang, 0.25);
    let item = FxItem::Effect("glimmer".into());
    let mut played = lit.clone();
    let desk = phone(&played);
    let mut live = live;
    let by = Owner::Hand { by: "busk".into() };
    for run in desk.item_presses_on(&item, true, &groups) {
        let (column, entry) = match run {
            FxRun::AddFlashed { column, effect } | FxRun::Add { column, effect } => {
                // As lights_busk::add_effect_entry: an FX palette and an entry.
                let palette = palette::Palette::new(
                    effect.clone(),
                    Body::Fx(palette::Fx {
                        effect: effect.clone(),
                        ..palette::Fx::default()
                    }),
                );
                if let Ok(with) = played.apply(&project::ProjectAction::Palette(palette::PaletteAction::AddPalette { palette })) {
                    played = with;
                }
                let id = played
                    .show
                    .desk
                    .column(ColumnId(column))
                    .unwrap()
                    .entries
                    .iter()
                    .map(|e| e.id.0)
                    .max()
                    .unwrap_or(0)
                    + 1;
                let entry = playback::Entry {
                    id: EntryId(id),
                    name: effect.clone(),
                    content: Content::Palette {
                        palette: palette::PaletteRef {
                            kind: PaletteKind::Fx,
                            name: effect,
                        },
                    },
                    mode: playback::Mode::Latch,
                    releases_all: false,
                    tags: Vec::new(),
                };
                played = played
                    .apply(&project::ProjectAction::Desk(playback::DeskAction::AddDeskEntry {
                        column: ColumnId(column),
                        entry,
                        index: usize::MAX,
                    }))
                    .unwrap();
                (column, id)
            }
            FxRun::Press(DeskPress::Select { column, entry } | DeskPress::Flash { column, entry, .. }) => (column, entry),
            other => panic!("{other:?}"),
        };
        live = live
            .apply(
                &played.show.desk,
                &PlaybackAction::FlashEntry {
                    column: ColumnId(column),
                    entry: EntryId(entry),
                    down: true,
                },
                &by,
                0.0,
            )
            .unwrap();
    }
    let hit_columns: Vec<u32> = phone(&played)
        .strength_presses_on(&item, strength, &groups)
        .iter()
        .filter_map(|p| match p {
            DeskPress::Param {
                column,
                param: DeskParam::Level,
                value,
            } => {
                assert!((value - strength).abs() < 1e-6);
                Some(*column)
            }
            _ => None,
        })
        .collect();
    assert!(!hit_columns.is_empty(), "the glimmer plays on the back's FX columns");
    let key_columns: Vec<u32> = phone(&played)
        .groups
        .iter()
        .filter(|g| g.name == key)
        .flat_map(|g| g.columns.iter().map(|c| c.id))
        .collect();
    assert!(
        hit_columns.iter().all(|c| !key_columns.contains(c)),
        "never on the faces in the dark"
    );
    let after = shown(&played, &live);
    assert!(level(&after, &key) < 0.05, "the faces stay dark: {}", level(&after, &key));
}
