//! Room 138 (lighting-data's), read as a page would (through a reader),
//! with the shipped effect library: a desk is made and the busk lights it.

use std::path::Path;

use launcher_model::busk::{BuskPress, Hold};

use super::{Ignition, Rig};

fn room() -> Ignition {
    let data = lighting_data::root().join("data");
    let read = |path: &Path| light_show::show_file::read_file(&data.join(path));
    let rig = Rig::read(Path::new("venues/room138-cbu"), lighting_data::IGNITION_PROFILE, &read).unwrap_or_else(|why| panic!("{why}"));
    Ignition::new(rig, &light_effect_library::Library::shipped())
}

fn lit(ignition: &mut Ignition, at: f64) -> usize {
    let frame = ignition.frame(at);
    frame
        .numbers
        .iter()
        .zip(frame.levels.iter())
        .filter(|(n, _)| **n != 0)
        .map(|(_, levels)| levels.iter().filter(|l| **l > 0).count())
        .sum()
}

#[test]
fn a_desk_is_made_from_the_rig() {
    let ignition = room();
    assert!(!ignition.desk().columns.is_empty(), "no desk");
}

#[test]
fn opening_holds_nothing_over_the_show_and_a_walk_in_pressed_then_black_out_takes_it_down() {
    let mut ignition = room();
    assert_eq!(ignition.busk().hold, None, "no hold at launch: the show is seen");
    assert!(!ignition.live().over_show, "nothing over the show at launch");
    ignition.busk_press(BuskPress::Hold(Hold::WalkIn));
    let walk_in = (1..=40).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).max().unwrap_or(0);
    ignition.busk_press(BuskPress::Hold(Hold::BlackOut));
    let black = (41..=200).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).last().unwrap_or(0);
    assert!(walk_in > black, "the walk-in lit {walk_in} channels, black out {black}");
}

#[test]
fn a_hit_lights_the_stage() {
    let mut ignition = room();
    ignition.busk_press(BuskPress::Hold(Hold::BlackOut));
    let black = (1..=120).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).last().unwrap_or(0);
    // The hits column's "Full" (what the app's palette of hits picks from).
    let item = launcher_model::live_fx::Tagged {
        item: launcher_model::live_fx::FxItem::Entry("Full".to_owned()),
        tags: Vec::new(),
    };
    ignition.busk_press(BuskPress::Hit {
        item: Some(item),
        at: 3000.0,
    });
    let hit = (121..=140).map(|i| lit(&mut ignition, f64::from(i) * 25.0)).max().unwrap_or(0);
    assert!(hit > black, "the hit lit {hit} channels, black out {black}");
}

/// Every frame's levels from `from` to `to` (25 ms apart).
fn frames(ignition: &mut Ignition, from: u32, to: u32) -> Vec<Vec<u8>> {
    (from..=to)
        .map(|i| ignition.frame(f64::from(i) * 25.0).levels.iter().flatten().copied().collect())
        .collect()
}

/// The generic actions on a library look the desk has nothing tagged for
/// (the phone's case): each of Hit, Fill, Build, Stop and Ending fires a
/// library effect and the rig's output changes from what it was without
/// the press; Stop Groove freezes.
#[test]
fn every_generic_action_changes_what_the_rig_does() {
    use launcher_model::busk::{BuskPress, Change, Drive};
    use launcher_model::console::{Action, Controls, fire};
    use launcher_model::live_fx::FxKind;
    let look = "Groove Drive";
    let start = |ignition: &mut Ignition| {
        let _ = frames(ignition, 1, 4);
        ignition.busk_press(BuskPress::Change {
            change: Change::Look(Some(look.to_owned())),
            at: 100.0,
        });
        ignition.busk_press(BuskPress::Change {
            change: Change::Energy(0.8),
            at: 100.0,
        });
        let _ = frames(ignition, 5, 40);
    };
    for action in [Action::Hit, Action::Fill, Action::Build, Action::Stop, Action::Ending] {
        let (mut plain, mut pressed) = (room(), room());
        start(&mut plain);
        start(&mut pressed);
        // The phone's case: a desk whose effect list wasn't read.
        let desk = launcher_model::desk::PhoneDesk {
            library: Vec::new(),
            ..pressed.phone_desk()
        };
        let kind = action.kind().unwrap_or(FxKind::Hit);
        let resolved = desk.action_choices(kind, Some(look), 0.8);
        assert_eq!(resolved.source.map(|s| s.word()), Some("Generic"), "{action:?}: {resolved:?}");
        let next = resolved.choices.first().cloned();
        let crash = desk.action_choices(FxKind::Final, Some(look), 0.8).choices.first().cloned();
        let presses = fire(action, pressed.busk(), next.clone(), &Controls::default(), crash, &[], 1_025.0);
        assert!(!presses.is_empty(), "{action:?} fires nothing ({next:?})");
        for press in presses {
            pressed.busk_press(press);
        }
        let (was, now) = (frames(&mut plain, 41, 120), frames(&mut pressed, 41, 120));
        assert_ne!(was, now, "{action:?} with {next:?} changed nothing");
    }
    let mut groove = room();
    start(&mut groove);
    let presses = fire(Action::Groove, groove.busk(), None, &Controls::default(), None, &[], 1_025.0);
    let mut busk = groove.busk().clone();
    let drives: Vec<Drive> = presses.into_iter().flat_map(|p| busk.press(p)).collect();
    assert!(drives.contains(&Drive::Freeze(Some(1.0))), "Stop Groove freezes: {drives:?}");
}

/// The engine's phone desk offers the effect library (with its tags), so a
/// library look's own palette picks: the look's own, not the generic.
#[test]
fn the_desk_offers_the_effect_library() {
    let ignition = room();
    let desk = ignition.phone_desk();
    assert!(
        desk.library
            .iter()
            .any(|(name, tags)| name == "flash" && tags.contains(&"hit".to_owned()))
    );
    let hit = desk.action_choices(launcher_model::live_fx::FxKind::Hit, Some("Groove Drive"), 0.8);
    assert_eq!(hit.source.map(|s| s.word()), Some(""), "{hit:?}");
}

/// A library look seeded onto the desk plays, and a plan of library looks
/// and generic actions lights the rig (the recital rebuilds' renderer).
#[test]
fn a_plan_of_library_looks_lights_the_rig() {
    use launcher_model::plan_player::{Clock, PlanPlayer};
    let mut ignition = room();
    let plan = r#"{"song":"t","about":"t","preset":"warm","sections":[{"bars":[1,8],"look":"tide","energy":0.7,"focus":"all","timed":[{"at":"3.1","action":"hit"}]}]}"#;
    let mut player = PlanPlayer::new(plan, "");
    let mut lit_at = Vec::new();
    for k in 0..320u32 {
        let at = f64::from(k) * 25.0;
        let beat = at / 500.0;
        ignition.play_plan(
            &mut player,
            &Clock {
                beat,
                bar: beat / 4.0 + 1.0,
                beats_per_bar: 4.0,
                sections: Vec::new(),
            },
            at,
        );
        lit_at.push(lit(&mut ignition, at));
    }
    assert!(ignition.desk().looks.iter().any(|l| l.name == "Tide"), "seeded");
    assert!(lit_at.iter().skip(40).any(|n| *n > 40), "Tide lights the rig: {:?}", &lit_at[..20]);
}

/// A song's show (session text: the lighting tracks and items), joined to the
/// song's text, plays on the venue's rig at the song's seconds: dark before its
/// first clip, lit while it plays, and the same seconds give the same lights.
#[test]
fn a_song_s_show_plays_at_the_song_s_seconds() {
    let song = "version 1\nlight-show \"Test\"\ntempo {bpm 120, signature 4/4}\ntimebase time\n";
    // An effect clip on a lane aimed at a group of the venue, from beat 8, for 32 beats.
    let show = "version 1\ntempo {bpm 120, signature 4/4}\ntimebase time\ntracks (\n    {id 900, name Floor}\n)\nitems (\n    {id 901, track 900, kind lighting, at 0, length 30, data {clip.1.blend \"ltp\", clip.1.content \"effect\", clip.1.fade_in 0, clip.1.fade_out 0, clip.1.intensity 1, clip.1.lane 1, clip.1.length 32, clip.1.looped false, clip.1.muted false, clip.1.name \"flash\", clip.1.offset 0, clip.1.phase 0, clip.1.priority 3, clip.1.speed 1, clip.1.start 8, lane.1.locked false, lane.1.muted false, lane.1.name \"Floor\", lane.1.order 1, lane.1.target \"group:Towers\"}}\n)\n";
    let mut ignition = room();
    let items = ignition.play_song(song, show).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(items, 1, "one lighting item");
    let count = |frame: &show_cook::live::Frame| {
        frame
            .numbers
            .iter()
            .zip(frame.levels.iter())
            .filter(|(n, _)| **n != 0)
            .map(|(_, levels)| levels.iter().filter(|l| **l > 0).count())
            .sum::<usize>()
    };
    let before = count(ignition.song_frame(1.0).expect("a song plays"));
    // Beat 8 is 4 s in; a flash rings from it.
    let during = (0..10)
        .map(|k| count(ignition.song_frame(4.0 + f64::from(k) * 0.05).expect("a song plays")))
        .max()
        .unwrap_or(0);
    assert!(during > before, "the clip lit {during} channels, {before} before it");
    let (a, b) = (
        ignition.song_frame(4.1).expect("a song plays").clone(),
        ignition.song_frame(4.1).expect("a song plays").clone(),
    );
    assert_eq!(a, b, "the same seconds, the same lights");
    // The desk plays again once the song is let go of.
    ignition.leave_song();
    assert!(ignition.song_frame(8.0).is_none());
}
