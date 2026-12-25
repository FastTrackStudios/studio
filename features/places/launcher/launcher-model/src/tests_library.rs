//! Library looks on the busk: seeded onto a desk through the venue's
//! roles, and the live actions' picks by the look's energy bands.

use std::collections::BTreeMap;

use ignition_library::Library;

use crate::busk::Focus;
use crate::desk::{DeskColumn, DeskEntry, DeskGroup, Family, PhoneDesk, Whose};
use crate::library_looks::{band_at, hit_groups, hit_roles, in_band, intensity_at, role_groups, seed, strength_at};
use crate::live_fx::{FxItem, FxKind, Tagged};

fn entry(id: u32, name: &str, level: Option<f32>, off: bool, effect: Option<&str>) -> DeskEntry {
    DeskEntry {
        id,
        name: name.into(),
        swatch: Vec::new(),
        flash: false,
        live: false,
        held: false,
        off,
        level,
        effect: effect.map(str::to_owned),
        tags: Vec::new(),
    }
}

fn column(id: u32, family: Family, entries: Vec<DeskEntry>) -> DeskColumn {
    DeskColumn {
        id,
        name: format!("{id}"),
        family,
        whose: Whose::Show,
        locked: false,
        active: false,
        level: 1.0,
        rate: 1.0,
        size: 1.0,
        phase: 0.0,
        entries,
    }
}

/// A desk like Room 138's: each group a level column (Low, Half, Full,
/// OFF), a colour column (the scheme's slots and Deep Blue) and an FX
/// column holding `ember glow`.
fn desk() -> PhoneDesk {
    let groups = ["Tower Lamps", "Wall Bars", "Tree Faces", "Tree Colour", "Movers", "RockStrips"]
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let base = u32::try_from(n).unwrap_or(0) * 10;
            DeskGroup {
                name: (*name).to_owned(),
                columns: vec![
                    column(
                        base + 1,
                        Family::Level,
                        vec![
                            entry(1, "Low", Some(0.25), false, None),
                            entry(2, "Half", Some(0.5), false, None),
                            entry(3, "Full", Some(1.0), false, None),
                            entry(4, "OFF", None, true, None),
                        ],
                    ),
                    column(
                        base + 2,
                        Family::Colour,
                        vec![
                            entry(1, "Primary", None, false, None),
                            entry(2, "Secondary", None, false, None),
                            entry(3, "Tertiary", None, false, None),
                            entry(4, "Deep Blue", None, false, None),
                        ],
                    ),
                    column(base + 3, Family::Fx, vec![entry(1, "Glow", None, false, Some("dtla glow"))]),
                ],
            }
        })
        .collect();
    let tags = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
    PhoneDesk {
        groups,
        library: vec![
            ("dtla glow".into(), tags(&["continuous", "light", "glow", "ember", "glimmer"])),
            ("glimmer".into(), tags(&["hit", "light", "glimmer", "back"])),
            ("soft bump".into(), tags(&["hit", "medium", "soft-bump"])),
            ("blast".into(), tags(&["hit", "heavy", "blast", "white"])),
        ],
        ..PhoneDesk::default()
    }
}

/// Room 138's bindings, profile role → groups.
fn bindings() -> BTreeMap<String, Vec<String>> {
    [
        ("Key", "Tree Faces"),
        ("Wash", "Tree Colour"),
        ("Back", "Wall Bars"),
        ("Towers", "Tower Lamps"),
        ("Movers", "Movers"),
        ("Floor", "RockStrips"),
    ]
    .iter()
    .map(|(r, g)| ((*r).to_owned(), vec![(*g).to_owned()]))
    .collect()
}

#[test]
fn roles_reach_the_venues_groups_and_fall_back_where_it_has_none() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    assert_eq!(roles["key"], ["Tree Faces"]);
    assert_eq!(roles["towers"], ["Tower Lamps"]);
    assert_eq!(roles["beams"], ["Movers"], "no beams: the movers");
    assert_eq!(roles["strobe"], ["Tree Colour"], "no strobe: the wash");
    assert!(!roles.contains_key("house"), "nothing stands in for the house");
}

#[test]
fn a_library_look_seeds_a_desk_look_through_the_roles() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    let desk = desk();
    let seeded = seed(library, "cinematic-hang", &desk, &roles, None).unwrap_or_else(|| panic!("no look"));
    assert_eq!(seeded.name, "Cinematic Hang");
    let names: Vec<&str> = seeded.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["Glow", "Bloom", "Bright", "Slam"],
        "no black step: the fader fades Glow to dark below it"
    );
    assert!((seeded.steps[0].at - 0.2).abs() < 1e-6);
    assert_eq!(seeded.cells.len(), 4 * 4, "each step at dark, silhouette, ambient and all");
    assert_eq!(seeded.focus, Focus::Dark.at(), "it opens dark");
    assert_eq!(seeded.preset.as_deref(), Some("night"));
    let cell = |step: u8, focus: Focus| {
        seeded
            .cells
            .iter()
            .find(|c| c.step == step && c.focus == focus)
            .unwrap_or_else(|| panic!("no cell"))
    };
    let level_of = |step: u8, focus: Focus, column: u32| {
        cell(step, focus)
            .columns
            .iter()
            .find(|c| c.column == column)
            .map(|c| (c.entry, c.level))
    };
    // Glow: the back (Wall Bars, 11) at its level on Full (3), the master
    // making it exact: every step on one entry, so a fade between steps fades.
    let (entry, level) = level_of(0, Focus::All, 11).unwrap_or_default();
    assert_eq!(entry, 3);
    assert!(level.is_some_and(|l| l > 0.0 && l < 1.0), "{level:?}");
    let entries: std::collections::BTreeSet<u32> = (0..4)
        .flat_map(|step| {
            [Focus::Dark, Focus::Silhouette, Focus::Ambient, Focus::All]
                .into_iter()
                .filter_map(move |focus| level_of(step, focus, 11).map(|(e, _)| e))
        })
        .collect();
    assert_eq!(entries, std::collections::BTreeSet::from([3]), "one entry in every cell");
    // The key (Tree Faces, 21): never in the dark (Full at a master of 0); at Slam and All, lit.
    assert_eq!(level_of(3, Focus::Dark, 21), Some((3, Some(0.0))));
    assert!(level_of(3, Focus::All, 21).is_some_and(|(_, l)| l.is_some_and(|l| l > 0.0)));
    // Silhouette lifts the back from Glow on: half, on Full.
    let (lifted, master) = level_of(0, Focus::Silhouette, 11).unwrap_or_default();
    assert_eq!(
        (lifted, master.map(|m| (m * 100.0).round())),
        (3, Some(50.0)),
        "back at half in silhouette"
    );
    // Colour from the role's slot of the look's preset (Night).
    assert!(
        cell(2, Focus::All).columns.iter().any(|c| c.column == 12 && c.entry == 4),
        "Night's back, Deep Blue, by name"
    );
    // A colour the desk has no entry for: the scheme slot it's written to.
    assert!(
        cell(2, Focus::All).columns.iter().any(|c| c.column == 32 && c.entry == 2),
        "the wash's accent (Amber): Secondary"
    );
    // The continuous glow runs on the back from Glow, its first step.
    assert!(cell(0, Focus::All).columns.iter().any(|c| c.column == 13 && c.entry == 1));
    assert!(seeded.missing.is_empty(), "{:?}", seeded.missing);
    // Its palettes become the desk look's include and exclude.
    let include = seeded
        .fx
        .iter()
        .find(|(k, _, _)| *k == FxKind::Hit)
        .map(|(_, i, _)| i.clone())
        .unwrap_or_default();
    assert!(
        include.iter().any(|t| t == "glimmer") && include.iter().any(|t| t == "blast"),
        "{include:?}"
    );
}

#[test]
fn an_effect_the_desk_lacks_is_asked_for() {
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    let mut desk = desk();
    if let Some(group) = desk.groups.first_mut() {
        group.columns.retain(|c| c.family != Family::Fx);
        group.columns.push(column(90, Family::Fx, Vec::new()));
    }
    let seeded = seed(library, "cinematic-hang", &desk, &roles, Some("warm")).unwrap_or_else(|| panic!("no look"));
    assert_eq!(seeded.missing, [(90, "dtla glow".to_owned())]);
    assert_eq!(seeded.preset.as_deref(), Some("warm"));
}

#[test]
fn hits_follow_the_looks_bands_and_strength_curve() {
    let library = Library::shared();
    let (_, hang) = library.look_named("Cinematic Hang").unwrap_or_else(|| panic!("no look"));
    assert_eq!(band_at(hang, "hit", 0.2).map(|b| b.weight.as_str()), Some("light"));
    assert_eq!(band_at(hang, "hit", 0.7).map(|b| b.weight.as_str()), Some("medium"));
    assert_eq!(band_at(hang, "hit", 0.95).map(|b| b.weight.as_str()), Some("heavy"));
    let choices: Vec<Tagged> = desk()
        .library
        .iter()
        .map(|(name, tags)| Tagged {
            item: FxItem::Effect(name.clone()),
            tags: tags.clone(),
        })
        .collect();
    let names = |energy: f32| {
        in_band(hang, FxKind::Hit, energy, &choices)
            .into_iter()
            .map(|t| t.item.name().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(0.2), ["glimmer"], "low: a glimmer");
    assert_eq!(names(0.7), ["soft bump"], "the middle: a soft bump");
    assert_eq!(names(1.0), ["blast"], "the top: a blast");
    assert!((strength_at(hang, 1.0) - 1.0).abs() < 1e-6);
    assert!(strength_at(hang, 0.25) > 0.15 && strength_at(hang, 0.25) < 0.35);
    // Below Glow (0.2) the hit fades with the look: dark at 0, half at 0.1.
    assert_eq!(strength_at(hang, 0.0), 0.0);
    let at_glow = strength_at(hang, 0.2);
    assert!((intensity_at(hang, 0.1) - 0.5).abs() < 1e-6);
    assert!(strength_at(hang, 0.1) < at_glow * 0.5 + 1e-6 && strength_at(hang, 0.1) > 0.0);
    assert_eq!(intensity_at(hang, 0.2), 1.0);
    assert_eq!(intensity_at(hang, 0.8), 1.0);
    // Every look fades in from dark, not only the hang: Groove at 0.2.
    let (_, groove) = library.look_named("Groove Drive").unwrap_or_else(|| panic!("no look"));
    assert_eq!(
        (intensity_at(groove, 0.0), intensity_at(groove, 0.1), intensity_at(groove, 0.2)),
        (0.0, 0.5, 1.0)
    );
    assert_eq!(strength_at(groove, 0.0), 0.0);
}

#[test]
fn a_hit_widens_with_energy_and_never_lights_faces_in_silhouette() {
    let roles = role_groups(Library::shared(), &bindings());
    let low = hit_groups(&roles, &hit_roles(0.1, Focus::All));
    assert!(low.contains(&"Wall Bars".to_owned()) && !low.contains(&"Tree Faces".to_owned()));
    let high = hit_groups(&roles, &hit_roles(1.0, Focus::All));
    assert!(high.contains(&"Tree Faces".to_owned()) && high.len() > low.len());
    let dark = hit_groups(&roles, &hit_roles(1.0, Focus::Silhouette));
    assert!(!dark.contains(&"Tree Faces".to_owned()));
}

/// The next FX a pad shows is the one its press fires, and with a library
/// look playing it is picked from the band at the energy now.
#[test]
fn the_next_fx_shown_is_the_band_pick_a_press_fires() {
    use crate::busk::{Busk, BuskPress, Change};
    use crate::live_fx::next_fx;
    let mut desk = desk();
    desk.live_fx = vec![(FxKind::Hit, vec!["hit".into()])];
    let mut busk = Busk::default();
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Cinematic Hang".into())),
        at: 0.0,
    });
    busk.press(BuskPress::Change {
        change: Change::Energy(0.2),
        at: 0.0,
    });
    let low = desk.choices_at(FxKind::Hit, busk.look.as_deref(), busk.energy);
    let shown = next_fx(&busk, FxKind::Hit, &low, 5_000.0).unwrap_or_else(|| panic!("nothing to hit"));
    assert_eq!(shown.item, FxItem::Effect("glimmer".into()), "low energy: a glimmer");
    assert_eq!(
        next_fx(&busk, FxKind::Hit, &low, 5_000.0),
        Some(shown.clone()),
        "shown twice, the same"
    );
    busk.press(BuskPress::Change {
        change: Change::Energy(1.0),
        at: 0.0,
    });
    let top = desk.choices_at(FxKind::Hit, busk.look.as_deref(), busk.energy);
    assert_eq!(
        next_fx(&busk, FxKind::Hit, &top, 5_000.0).map(|t| t.item),
        Some(FxItem::Effect("blast".into())),
        "the top: a blast"
    );
    // A look not from the library: the whole palette.
    assert_eq!(desk.choices_at(FxKind::Hit, Some("Verse"), 0.2).len(), 3);
}

/// docs/ignition/concepts.md, "Energy": every look fades in from dark to
/// its first step, and its palettes were moved with its steps (e' = 0.2 +
/// 0.8e), so the first step still picks each action's lowest band.
#[test]
fn every_looks_first_step_picks_its_lowest_band() {
    let library = Library::shared();
    for (id, look) in library.looks.iter().filter(|(_, l)| l.kind == "look") {
        let first = look.steps.first().map_or(0.0, |s| s.at);
        for (action, bands) in &look.palettes {
            let Some(lowest) = bands.iter().min_by(|a, b| a.energy[0].total_cmp(&b.energy[0])) else {
                continue;
            };
            assert_eq!(
                band_at(look, action, first),
                Some(lowest),
                "{id}: {action} at its first step ({first})"
            );
        }
        let curve_start = look.hit_strength.first().map_or(0.0, |p| p[0]);
        assert!(
            curve_start <= first + 1e-6,
            "{id}: the hit strength curve starts above the first step"
        );
    }
}

/// docs/ignition/concepts.md, "Talking": the talking point, by name.
#[test]
fn talking_lights_a_talking_point_else_the_centre_else_the_lead() {
    use crate::talking::point;
    let points = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<String>>();
    assert_eq!(
        point(&points(&["Drums", "Talking Mic", "Centre"]), &[]).as_deref(),
        Some("Talking Mic")
    );
    assert_eq!(
        point(&points(&["Drums", "Center Vocal"]), &points(&["Drums"])).as_deref(),
        Some("Center Vocal")
    );
    assert_eq!(point(&points(&["Drums", "Keys"]), &points(&["Keys"])).as_deref(), Some("Keys"));
    assert_eq!(point(&[], &[]), None);
}

/// The talking light on Room 138: the key on the groups covering the
/// talking point, the audience through its fallback (the wash), at the
/// overlay's levels, in its white preset's front.
#[test]
fn the_talking_light_is_its_own_layer_at_its_own_level() {
    use crate::talking::{layer, overlay, presses, released};
    let library = Library::shared();
    let roles = role_groups(library, &bindings());
    let desk = desk();
    let talking = overlay(library).unwrap_or_else(|| panic!("no overlay"));
    assert_eq!(talking.name, "House / Talking");
    let lit = layer(&desk, talking, &roles, &["Tree Faces".to_owned(), "Movers".to_owned()]);
    let level = |group: &str| lit.iter().find(|l| l.group == group).map(|l| l.level);
    assert_eq!(level("Tree Faces"), Some(1.0), "the key full on the talking point");
    assert_eq!(level("Tree Colour"), Some(0.6), "the audience, through the wash");
    assert_eq!(level("Movers"), None, "only the key groups covering the point");
    let on = presses(&desk, &lit, library.presets.get(&talking.default_preset));
    use crate::desk::{DeskParam, DeskPress};
    assert!(
        on.contains(&DeskPress::Select { column: 21, entry: 3 })
            && on.contains(&DeskPress::Param {
                column: 21,
                param: DeskParam::Level,
                value: 1.0
            }),
        "{on:?}"
    );
    assert!(
        on.contains(&DeskPress::Select { column: 22, entry: 3 }),
        "white is the front slot: Tertiary on this desk"
    );
    let off = released(&desk, &lit);
    assert!(off.contains(&DeskPress::Release { column: 21 }) && off.contains(&DeskPress::Release { column: 32 }));
}

/// Talking is a toggle of its own: on, it is laid over whatever plays
/// whatever the energy (0 too) and focus; off, what plays comes back.
#[test]
fn talking_is_a_toggle_over_the_stage_not_a_focus_or_an_energy_step() {
    use crate::busk::{Busk, BuskPress, Change, Drive};
    let mut busk = Busk::default();
    busk.hold = None;
    busk.press(BuskPress::Change {
        change: Change::Look(Some("Groove Drive".into())),
        at: 0.0,
    });
    busk.press(BuskPress::Change {
        change: Change::Energy(0.0),
        at: 0.0,
    });
    busk.press(BuskPress::Change {
        change: Change::Focus(0.0),
        at: 0.0,
    });
    assert_eq!(busk.press(BuskPress::Talking), vec![Drive::Talking(true)]);
    let moved = busk.press(BuskPress::Change {
        change: Change::Energy(0.6),
        at: 0.0,
    });
    assert!(
        busk.talking && moved.iter().any(Drive::replaces_stage),
        "the stage driven again: the app lays talking back over it"
    );
    let off = busk.press(BuskPress::Talking);
    assert_eq!(off[0], Drive::Talking(false));
    assert!(matches!(&off[1], Drive::Look { look, .. } if look == "Groove Drive"), "{off:?}");
    assert!(
        (busk.energy - 0.6).abs() < 1e-6 && busk.focus == 0.0,
        "the energy and focus untouched"
    );
}

mod plan {
    use crate::busk::{Focus, Hold};
    use crate::plan_player::{Clock, Meter, PlanAct, PlanPlayer, Section};
    use ignition_library::Library;

    /// A song of the template plan's sections, 4/4: Intro 4 bars, Verse 1
    /// 8, Pre-Chorus 4, Chorus 1 8.
    fn sections() -> Vec<Section> {
        let mut at = 0.0;
        [("Intro", 4.0), ("Verse 1", 8.0), ("Pre-Chorus", 4.0), ("Chorus 1", 8.0)]
            .iter()
            .map(|(name, bars)| {
                let start = at;
                at += bars * 4.0;
                Section {
                    name: (*name).to_owned(),
                    start,
                    end: at,
                    start_bar: start / 4.0 + 1.0,
                    end_bar: at / 4.0 + 1.0,
                }
            })
            .collect()
    }

    fn clock(beat: f64) -> Clock {
        Clock {
            beat,
            bar: beat / 4.0 + 1.0,
            beats_per_bar: 4.0,
            sections: sections(),
            ..Clock::default()
        }
    }

    fn template() -> String {
        serde_json::to_string(&Library::shared().plans["template-rock-song"]).unwrap_or_default()
    }

    /// Played beat by beat (a quarter at a time) from `from` to `to`, the
    /// energy following what it sends unless `held` (a person holding it).
    fn play(player: &mut PlanPlayer, from: f64, to: f64, held: Option<f32>) -> Vec<(f64, PlanAct)> {
        let mut energy = held.unwrap_or(0.0);
        let mut out = Vec::new();
        let mut beat = from;
        while beat <= to {
            for act in player.tick(&clock(beat), energy) {
                if let (PlanAct::Energy(e) | PlanAct::Look { energy: e, .. }, None) = (&act, held) {
                    energy = *e;
                }
                out.push((beat, act));
            }
            beat += 0.25;
        }
        out
    }

    /// A cue of the chorus edited in the verse, where a person picked another
    /// look: nothing is pressed over it. The verse itself edited is.
    #[test]
    fn an_edit_of_the_plan_elsewhere_leaves_the_section_playing() {
        let mut player = PlanPlayer::new(&template(), "");
        play(&mut player, 0.0, 20.0, Some(0.2));
        let looks = |acts: &[(f64, PlanAct)]| acts.iter().filter(|(_, act)| matches!(act, PlanAct::Look { .. })).count();
        let edit = |section: usize| {
            let mut plan: serde_json::Value = serde_json::from_str(&template()).unwrap();
            plan["sections"][section]["look"] = "riff-hammer".into();
            plan.to_string()
        };
        let mut elsewhere = player.edited(&edit(3), "", 20.25).expect("the same song, played on");
        let acts = play(&mut elsewhere, 20.25, 30.0, Some(0.2));
        assert_eq!(looks(&acts), 0, "{acts:?}");
        assert_eq!(looks(&play(&mut elsewhere, 30.25, 70.0, Some(0.2))), 2, "the next sections'");
        assert!(player.edited(&edit(1), "", 20.25).is_none(), "the one playing");
        assert!(player.edited(&edit(3), "", 0.0).is_none(), "another song");
    }

    #[test]
    fn a_plan_presses_each_sections_look_preset_ramp_and_timed_actions() {
        let mut player = PlanPlayer::new(&template(), "");
        let acts = play(&mut player, 0.0, 70.0, None);
        let looks: Vec<(f64, &str, f32)> = acts
            .iter()
            .filter_map(|(at, a)| match a {
                PlanAct::Look { name, energy, .. } => Some((*at, name.as_str(), *energy)),
                _ => None,
            })
            .collect();
        assert_eq!(
            looks.iter().map(|(at, n, _)| (*at, *n)).collect::<Vec<_>>(),
            [
                (0.0, "Riff Hammer"),
                (16.0, "Groove Drive"),
                (48.0, "Groove Drive"),
                (64.0, "Driving Chorus")
            ]
        );
        // The intro in silhouette, the song's preset Warm; the verse Cool.
        assert!(
            acts.iter().any(
                |(at, a)| *at == 0.0 && matches!(a, PlanAct::Look { focus: Some(f), .. } if (*f - Focus::Silhouette.at()).abs() < 1e-6)
            )
        );
        assert!(acts.iter().any(|(at, a)| *at == 0.0
            && *a
                == PlanAct::Preset {
                    preset: "warm".into(),
                    variant: None
                }));
        assert!(acts.iter().any(|(at, a)| *at == 16.0
            && *a
                == PlanAct::Preset {
                    preset: "cool".into(),
                    variant: None
                }));
        // The pre-chorus ramps 0.3 → 0.9 across its bars.
        let ramp: Vec<f32> = acts
            .iter()
            .filter(|(at, _)| (48.0..64.0).contains(at))
            .filter_map(|(_, a)| if let PlanAct::Energy(e) = a { Some(*e) } else { None })
            .collect();
        assert!(
            ramp.len() > 5 && ramp.windows(2).all(|w| w[1] > w[0]) && *ramp.last().unwrap_or(&0.0) > 0.8,
            "{ramp:?}"
        );
        // A riser build a bar before its end; the chorus's downbeat hit.
        assert!(
            acts.iter().any(|(at, a)| *at == 60.0
                && matches!(a, PlanAct::Action { action, fx: Some(fx), .. } if action == "build" && fx.tags == ["riser"]))
        );
        assert!(
            acts.iter()
                .any(|(at, a)| *at == 64.0 && matches!(a, PlanAct::Action { action, .. } if action == "hit"))
        );
    }

    #[test]
    fn a_persons_energy_is_theirs_until_the_next_section() {
        let mut player = PlanPlayer::new(&template(), "");
        play(&mut player, 0.0, 50.0, None);
        // Someone pulls the pre-chorus down to 0.1: the ramp lets it be.
        let held = play(&mut player, 50.25, 63.75, Some(0.1));
        assert!(!held.iter().any(|(_, a)| matches!(a, PlanAct::Energy(_))), "{held:?}");
        // The chorus is the plan's again.
        let next = play(&mut player, 64.0, 64.0, Some(0.1));
        assert!(
            next.iter()
                .any(|(_, a)| matches!(a, PlanAct::Look { name, .. } if name == "Driving Chorus"))
        );
    }

    #[test]
    fn intent_cues_fire_at_their_bars_and_follow_the_beat_in_their_sections() {
        let cues = r#"{"song":"t","about":"t","cues":[
            {"id":"stop","when":{"at":"3.3"},"what":"blackout","duration_beats":2},
            {"id":"stabs","when":{"at":["5.1","5.1.5"]},"what":"stab","strength":"max","target":{"roles":["back"]}},
            {"id":"fall","when":{"follow":{"beat":true,"sections":["Pre-Chorus"]}},"what":"pattern","target":{"roles":["towers"]}}
        ]}"#;
        let mut player = PlanPlayer::new("", cues);
        let acts = play(&mut player, 0.0, 70.0, None);
        assert!(acts.contains(&(
            10.0,
            PlanAct::Hold {
                hold: Hold::BlackOut,
                beats: 2.0
            }
        )));
        assert!(acts.contains(&(12.0, PlanAct::Unhold(Hold::BlackOut))));
        let stabs: Vec<f64> = acts
            .iter()
            .filter(|(_, a)| matches!(a, PlanAct::Action { id, strength: Some(s), .. } if id == "stabs" && (*s - 1.0).abs() < 1e-6))
            .map(|(at, _)| *at)
            .collect();
        assert_eq!(stabs, [16.0, 16.5]);
        let falls = acts
            .iter()
            .filter(|(_, a)| matches!(a, PlanAct::Action { id, .. } if id == "fall"))
            .count();
        assert_eq!(falls, 16, "every beat of the pre-chorus");
        // Played again from the top (a loop): the cues fire again.
        let again = play(&mut player, 0.0, 12.0, None);
        assert!(again.iter().any(|(_, a)| matches!(a, PlanAct::Hold { .. })));
    }

    /// A song with three sections of one name: the plan's first is the song's
    /// first, its last every one from there, each begun (and its timed press
    /// made) as it starts, though one follows the other.
    #[test]
    fn a_section_named_more_than_once_plays_each_time() {
        let plan = r#"{"song":"t","about":"t","preset":"warm","sections":[
            {"section":"Verse","look":"groove-drive"},
            {"section":"Chorus","look":"driving-chorus"},
            {"section":"chorus","look":"payoff-wash","timed":[{"at":"1.2","action":"hit"}]}
        ]}"#;
        let names = ["Verse", "Chorus", "Verse", "Chorus", "Chorus"];
        let sections: Vec<Section> = names
            .iter()
            .zip(0u8..)
            .map(|(name, n)| Section {
                name: (*name).to_owned(),
                start: f64::from(n) * 16.0,
                end: f64::from(n + 1) * 16.0,
                start_bar: f64::from(n) * 4.0 + 1.0,
                end_bar: f64::from(n + 1) * 4.0 + 1.0,
            })
            .collect();
        let mut player = PlanPlayer::new(plan, "");
        let (mut looks, mut hits, mut energy) = (Vec::new(), Vec::new(), 0.0);
        for quarter in 0..320u16 {
            let beat = f64::from(quarter) / 4.0;
            let clock = Clock {
                sections: sections.clone(),
                ..clock(beat)
            };
            for act in player.tick(&clock, energy) {
                match act {
                    PlanAct::Look { look, energy: sent, .. } => {
                        energy = sent;
                        looks.push((beat, look));
                    }
                    PlanAct::Action { action, .. } if action == "hit" => hits.push(beat),
                    _ => {}
                }
            }
        }
        let looks: Vec<(f64, &str)> = looks.iter().map(|(at, look)| (*at, look.as_str())).collect();
        assert_eq!(
            looks,
            [
                (0.0, "groove-drive"),
                (16.0, "driving-chorus"),
                (32.0, "groove-drive"),
                (48.0, "payoff-wash"),
                (64.0, "payoff-wash"),
            ]
        );
        assert_eq!(hits, [49.0, 65.0]);
    }

    /// An older plan's `talking` focus is the Talking toggle: on for its
    /// section (the look at its own focus), off as the next starts; a
    /// House / Talking section is talking over the look before it.
    #[test]
    fn an_older_plans_talking_focus_is_the_talking_toggle() {
        let plan = r#"{"song":"t","about":"t","preset":"warm","sections":[
            {"section":"Intro","look":"groove-drive","focus":"talking"},
            {"section":"Verse 1","look":"house-talking"},
            {"section":"Pre-Chorus","look":"riff-hammer"},
            {"section":"Chorus 1","look":"riff-hammer"}
        ]}"#;
        let mut player = PlanPlayer::new(plan, "");
        let acts = play(&mut player, 0.0, 70.0, None);
        let talking: Vec<(f64, bool)> = acts
            .iter()
            .filter_map(|(at, a)| if let PlanAct::Talking(on) = a { Some((*at, *on)) } else { None })
            .collect();
        assert_eq!(talking, [(0.0, true), (16.0, true), (48.0, false)], "{acts:?}");
        assert!(
            acts.iter()
                .any(|(at, a)| *at == 0.0 && matches!(a, PlanAct::Look { name, focus: None, .. } if name == "Groove Drive")),
            "talking isn't a focus"
        );
        assert!(
            !acts.iter().any(|(at, a)| *at == 16.0 && matches!(a, PlanAct::Look { .. })),
            "the overlay never replaces the look"
        );
    }

    /// Actions pressed at `beats`, one tick each.
    fn pressed(player: &mut PlanPlayer, clocks: impl IntoIterator<Item = Clock>) -> Vec<(f64, String)> {
        let mut out = Vec::new();
        for clock in clocks {
            for act in player.tick(&clock, 0.5) {
                if let PlanAct::Action { id, .. } = act {
                    out.push((clock.beat, id));
                }
            }
        }
        out
    }

    /// Cues on 2.1, 3.1 and 20.1.
    const CUES: &str = r#"{"song": "t", "about": "t", "cues": [
        {"id": "two", "what": "hit", "when": {"at": "2.1"}},
        {"id": "three", "what": "hit", "when": {"at": "3.1"}},
        {"id": "late", "what": "hit", "when": {"at": "20.1"}}
    ]}"#;

    /// Moved on, only what falls where it lands is pressed; in a loop, the
    /// hit on its first beat is on every pass.
    #[test]
    fn a_seek_presses_nothing_it_skips_and_a_loop_its_downbeat() {
        let ticks = |beats: &[f64]| beats.iter().copied().map(clock).collect::<Vec<_>>();
        let mut player = PlanPlayer::new("", CUES);
        assert_eq!(pressed(&mut player, ticks(&[0.0, 0.1, 76.1, 76.2])), [(76.1, "late".to_owned())]);
        let mut player = PlanPlayer::new("", CUES);
        let passes = pressed(&mut player, ticks(&[4.1, 6.0, 7.9, 4.1, 6.0, 7.9, 4.05]));
        assert_eq!(passes.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [4.1, 4.1, 4.05]);
    }

    /// In 6/8 (three quarters a bar), and past a bar of 2/4, a place is where
    /// the song has it.
    #[test]
    fn a_plans_places_follow_the_songs_meters() {
        let six = Meter {
            start: 0.0,
            bar: 1.0,
            long: 3.0,
            beat: 0.5,
        };
        let four = |start: f64, bar: f64| Meter {
            start,
            bar,
            long: 4.0,
            beat: 1.0,
        };
        let two = Meter {
            start: 4.0,
            bar: 2.0,
            long: 2.0,
            beat: 1.0,
        };
        for (meters, at) in [(vec![six], [3.0, 6.0]), (vec![four(0.0, 1.0), two, four(6.0, 3.0)], [4.0, 6.0])] {
            let mut player = PlanPlayer::new("", CUES);
            let clocks = (0..80).map(|n| Clock {
                beat: f64::from(n) / 8.0,
                beats_per_bar: 4.0,
                meters: meters.clone(),
                ..Clock::default()
            });
            let got: Vec<f64> = pressed(&mut player, clocks).into_iter().map(|(at, _)| at).collect();
            assert_eq!(got, at);
        }
    }

    /// A plan's black out ends with its song; a person's stays theirs through
    /// the plan's sections.
    #[test]
    fn a_plans_black_out_goes_with_it_and_a_persons_stays() {
        use crate::busk::{Busk, BuskPress};
        use crate::plan_player::as_presses;
        let dark =
            r#"{"song": "t", "about": "t", "cues": [{"id": "dark", "what": "blackout", "when": {"at": "2.1"}, "duration_beats": 8}]}"#;
        let mut player = PlanPlayer::new(&template(), dark);
        let mut busk = Busk::default();
        busk.hold = None;
        let press = |busk: &mut Busk, acts: Vec<PlanAct>| {
            for act in acts {
                for press in as_presses(&act, busk, &[], 0.0, &clock(0.0)) {
                    let _ = busk.press(press);
                }
            }
        };
        for beat in [3.9, 4.0, 5.0] {
            let acts = player.play(&clock(beat), &busk);
            press(&mut busk, acts);
        }
        assert!(busk.hold == Some(Hold::BlackOut) && player.at_work());
        let acts = player.let_go();
        press(&mut busk, acts);
        assert_eq!(busk.hold, None, "the song stopped in it");

        let _ = busk.press(BuskPress::Hold(Hold::BlackOut));
        for beat in [15.0, 16.0, 17.0] {
            let acts = player.play(&clock(beat), &busk);
            press(&mut busk, acts);
        }
        assert_eq!(busk.hold, Some(Hold::BlackOut), "into the verse");
        let _ = busk.press(BuskPress::Hold(Hold::BlackOut));
        let acts = player.play(&clock(18.0), &busk);
        assert!(
            acts.iter().any(|act| matches!(act, PlanAct::Look { .. })),
            "the verse's look: {acts:?}"
        );
    }

    /// A person's fill put up over the plan's isn't let go with it, nor a
    /// black out laid after its own; its own ending's walk-in is no hold of a
    /// person's: the plan plays on after it.
    #[test]
    fn a_plan_lets_go_only_of_its_own() {
        use crate::busk::{Busk, BuskPress};
        use crate::live_fx::FxItem;
        let cues =
            r#"{"song": "t", "about": "t", "cues": [{"id": "dark", "what": "blackout", "when": {"at": "2.1"}, "duration_beats": 8}]}"#;
        let effect = |name: &str| Some(FxItem::Effect(name.to_owned()));
        let mut player = PlanPlayer::new("", cues);
        let mut busk = Busk::default();
        assert!(player.play(&clock(4.0), &busk).contains(&PlanAct::Hold {
            hold: Hold::BlackOut,
            beats: 8.0
        }));
        let _ = busk.press(BuskPress::Hold(Hold::BlackOut));
        assert!(player.play(&clock(5.0), &busk).is_empty());
        let _ = busk.press(BuskPress::Hold(Hold::BlackOut));
        assert!(player.play(&clock(6.0), &busk).is_empty());
        let _ = busk.press(BuskPress::Hold(Hold::BlackOut));
        for beat in [8.0, 10.0, 12.0, 13.0] {
            assert!(player.play(&clock(beat), &busk).is_empty(), "a person's, at {beat}");
        }

        for (theirs, let_go) in [(effect("theirs"), false), (effect("plans"), true)] {
            let mut player = PlanPlayer::new("", "");
            let mut busk = Busk::default();
            player.play(&clock(0.0), &busk);
            player.press("f".into(), "fill", None, Some(4.0), None, None, &clock(0.0));
            busk.fill = effect("plans");
            player.play(&clock(1.0), &busk);
            busk.fill = theirs;
            let acts: Vec<PlanAct> = [2.0, 3.0, 4.0].iter().flat_map(|beat| player.play(&clock(*beat), &busk)).collect();
            assert_eq!(!acts.is_empty(), let_go, "{acts:?}");
        }

        let mut player = PlanPlayer::new(&template(), "");
        let mut busk = Busk::default();
        busk.hold = Some(Hold::WalkIn);
        assert!(
            player
                .play(&clock(0.0), &busk)
                .iter()
                .any(|act| matches!(act, PlanAct::Look { .. }))
        );
    }

    /// A build of eight beats at 160 with nothing tapped is three seconds.
    #[test]
    fn a_plans_build_is_as_long_as_the_song_plays_it() {
        use crate::busk::{Busk, BuskPress};
        let build = PlanAct::Action {
            id: String::new(),
            action: "build".into(),
            fx: None,
            beats: Some(8.0),
            strength: None,
            target: None,
        };
        let riser = [crate::live_fx::Tagged {
            item: crate::live_fx::FxItem::Effect("riser".into()),
            tags: vec!["build".into()],
        }];
        let fast = Clock { bpm: 160.0, ..clock(0.0) };
        let presses = crate::plan_player::as_presses(&build, &Busk::default(), &riser, 0.0, &fast);
        assert!(presses.contains(&BuskPress::BuildLength(Some(1.5))), "{presses:?}");
    }

    /// The plan drives the busk with a person's presses: the look lands at
    /// its energy and focus (a drive to the desk), the build presses Build.
    #[test]
    fn a_plan_drives_the_busk_through_a_persons_presses() {
        use crate::busk::{Busk, Drive};
        use crate::live_fx::{FxItem, Tagged};
        use crate::plan_player::as_presses;
        let mut player = PlanPlayer::new(&template(), "");
        let mut busk = Busk::default();
        busk.hold = None;
        let riser = vec![Tagged {
            item: FxItem::Effect("riser".into()),
            tags: vec!["build".into(), "riser".into()],
        }];
        let mut drives = Vec::new();
        let mut beat = 0.0;
        while beat <= 61.0 {
            let energy = busk.energy;
            for act in player.tick(&clock(beat), energy) {
                for press in as_presses(&act, &busk, &riser, beat * 500.0, &clock(beat)) {
                    drives.extend(busk.press(press));
                }
            }
            beat += 0.25;
        }
        let first = drives.iter().find_map(|d| match d {
            Drive::Look { look, energy, focus, .. } if look == "Riff Hammer" => Some((*energy, *focus)),
            _ => None,
        });
        let (energy, focus) = first.unwrap_or_else(|| panic!("no look: {drives:?}"));
        assert!(
            (energy - 0.44).abs() < 1e-6 && (focus - Focus::Silhouette.at()).abs() < 1e-6,
            "{energy} {focus}"
        );
        assert_eq!(busk.look.as_deref(), Some("Groove Drive"), "the pre-chorus's look");
        assert!(
            busk.energy > 0.75,
            "the ramp moved the fader (0.44 to 0.92, 13 of 16 beats in): {}",
            busk.energy
        );
        assert!(
            drives
                .iter()
                .any(|d| matches!(d, Drive::Build { item, .. } if *item == FxItem::Effect("riser".into()))),
            "{drives:?}"
        );
    }
}

/// The owner's report: on a desk with no tagged effects to offer (a
/// phone's, its effect list not read), every action of every library look
/// said "nothing in this look". Now each falls back to the generic action's
/// named library effects.
#[test]
fn every_look_has_all_five_fx_actions_on_a_bare_desk() {
    use ignition_library::actions::Source;
    let bare = PhoneDesk {
        library: Vec::new(),
        ..desk()
    };
    let mut looks: Vec<Option<String>> = Library::shared().looks.values().map(|l| Some(l.name.clone())).collect();
    looks.extend([None, Some("A desk look".to_owned())]);
    for look in &looks {
        for kind in [FxKind::Hit, FxKind::Fill, FxKind::Build, FxKind::Stop, FxKind::Swell, FxKind::Final] {
            for energy in [0.0, 0.3, 0.6, 1.0] {
                let got = bare.action_choices(kind, look.as_deref(), energy);
                assert!(!got.choices.is_empty(), "{look:?}: {kind:?} at {energy}");
                assert_eq!(got.source, Some(Source::Factory), "{look:?}: {kind:?}");
                assert!(got.name.starts_with("Generic"), "{}", got.name);
            }
        }
    }
    let hit = bare.action_choices(FxKind::Hit, Some("Groove Drive"), 1.0);
    assert!(
        hit.choices.iter().all(|t| matches!(&t.item, FxItem::Effect(_))),
        "named library effects"
    );
    assert!(
        hit.choices.iter().any(|t| t.item == FxItem::Effect("flash".into())),
        "the top: a flash: {:?}",
        hit.choices
    );
}

/// Look → user → factory on the desk: the look's own pick wins when it
/// finds something; the person's generic action wins over the factory's.
#[test]
fn the_look_wins_then_the_users_generic_then_the_factorys() {
    use ignition_library::actions::Source;
    let mut desk = desk();
    desk.live_fx = vec![(FxKind::Hit, vec!["hit".into()])];
    let own = desk.action_choices(FxKind::Hit, Some("Cinematic Hang"), 0.2);
    assert_eq!(
        (own.source, own.choices.first().map(|t| t.item.clone())),
        (Some(Source::Look), Some(FxItem::Effect("glimmer".into())))
    );
    // Nothing on the desk is a fill: the generic one.
    assert_eq!(
        desk.action_choices(FxKind::Fill, Some("Cinematic Hang"), 0.5).source,
        Some(Source::Factory)
    );
    let mine = r#"{"name":"My Fill","action":"fill","about":"mine","palettes":[],"effects":[{"energy":[0,1],"weight":"heavy","names":["strobe"]}]}"#;
    desk.user_actions = ignition_library::actions::read_user([("fill.json", mine)]).0;
    let fill = desk.action_choices(FxKind::Fill, Some("Cinematic Hang"), 0.5);
    assert_eq!((fill.source, fill.name.as_str()), (Some(Source::User), "My Fill"));
    assert_eq!(
        fill.choices.iter().map(|t| t.item.clone()).collect::<Vec<_>>(),
        vec![FxItem::Effect("strobe".into())]
    );
    assert_eq!(
        desk.generic_action("stop-groove").map(|(s, a)| (s, a.timing.ring_beats)),
        Some((Source::Factory, Some(2.0)))
    );
}

#[test]
fn a_key_says_where_its_fx_comes_from() {
    use crate::console::sourced;
    assert_eq!(sourced("", Some("glimmer".into()), false).as_deref(), Some("glimmer"));
    assert_eq!(sourced("Generic", Some("flash".into()), false).as_deref(), Some("Generic · flash"));
    assert_eq!(
        sourced("Generic", Some("flash".into()), true).as_deref(),
        Some("flash"),
        "running: what plays"
    );
    assert_eq!(sourced("Generic", None, false).as_deref(), Some("Generic"));
    assert_eq!(sourced("", None, false), None);
}
