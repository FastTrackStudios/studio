//! Room 138 (lighting-data's), read as a page would (through a reader),
//! with the shipped effect library: a desk is made and the busk lights it.

use std::path::Path;

use launcher_model::busk::{BuskPress, Hold};

use launcher_model::busk::{Change, Drive};
use launcher_model::live_fx::{FxItem, LightAsk};
use launcher_model::looks::LookPress;

use super::{At, Ignition, Rig};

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
                ..Clock::default()
            },
            at,
        );
        lit_at.push(lit(&mut ignition, at));
    }
    assert!(ignition.desk().looks.iter().any(|l| l.name == "Tide"), "seeded");
    assert!(lit_at.iter().skip(40).any(|n| *n > 40), "Tide lights the rig: {:?}", &lit_at[..20]);
}

const SONG: &str = "version 1\nlight-show \"Test\"\ntempo {bpm 120, signature 4/4}\ntimebase time\n";
/// An effect clip on a lane aimed at a group of the venue, from beat 8, for 32 beats.
const SHOW: &str = "version 1\ntempo {bpm 120, signature 4/4}\ntimebase time\ntracks (\n    {id 900, name Floor}\n)\nitems (\n    {id 901, track 900, kind lighting, at 0, length 30, data {clip.1.blend \"ltp\", clip.1.content \"effect\", clip.1.fade_in 0, clip.1.fade_out 0, clip.1.intensity 1, clip.1.lane 1, clip.1.length 32, clip.1.looped false, clip.1.muted false, clip.1.name \"flash\", clip.1.offset 0, clip.1.phase 0, clip.1.priority 3, clip.1.speed 1, clip.1.start 8, lane.1.locked false, lane.1.muted false, lane.1.name \"Floor\", lane.1.order 1, lane.1.target \"group:Towers\"}}\n)\n";

/// A song's show (session text: the lighting tracks and items), joined to the
/// song's text, plays on the venue's rig at the song's seconds: dark before its
/// first clip, lit while it plays, and the same seconds give the same lights.
#[test]
fn a_song_s_show_plays_at_the_song_s_seconds() {
    let mut ignition = room();
    let items = ignition.play_song(SONG, SHOW).unwrap_or_else(|why| panic!("{why}"));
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

fn total(frame: &show_cook::live::Frame) -> u64 {
    frame.levels.iter().flatten().map(|level| u64::from(*level)).sum()
}

/// A look pressed over a song's show plays while the song does, and goes on
/// while it's stopped, wherever the song then is.
#[test]
fn the_desk_plays_over_a_songs_show_and_goes_on_while_the_song_is_stopped() {
    let (mut shown, mut pressed) = (room(), room());
    for ignition in [&mut shown, &mut pressed] {
        ignition.play_song(SONG, SHOW).unwrap_or_else(|why| panic!("{why}"));
    }
    let look = |ignition: &mut Ignition| {
        ignition.busk_press(BuskPress::Change {
            change: Change::Look(Some("Tide".to_owned())),
            at: 0.0,
        });
    };
    let run = |ignition: &mut Ignition, from: u32, song: &dyn Fn(f64) -> At| {
        (from..from + 40)
            .map(|k| total(ignition.frame_or_song(f64::from(k) * 25.0, song(f64::from(k) * 0.025))))
            .max()
            .unwrap_or(0)
    };
    let playing = |seconds: f64| At { seconds, playing: true };
    let _ = (run(&mut shown, 0, &playing), run(&mut pressed, 0, &playing));
    look(&mut pressed);
    let (was, now) = (run(&mut shown, 40, &playing), run(&mut pressed, 40, &playing));
    assert!(now > was, "pressed while it plays: {now} over {was}");
    let stopped = |_: f64| At {
        seconds: 2.0,
        playing: false,
    };
    let (was, now) = (run(&mut shown, 80, &stopped), run(&mut pressed, 80, &stopped));
    assert!(now > was, "still up once it stops: {now} over {was}");
    look(&mut shown);
    assert!(run(&mut shown, 120, &stopped) > was, "a look pressed while it's stopped plays");
    let elsewhere = |seconds: f64| At {
        seconds: seconds + 10.0,
        playing: true,
    };
    let _ = run(&mut pressed, 120, &elsewhere);
    assert!(
        pressed.live().columns.values().any(|column| !column.live.is_empty()),
        "the hands still hold it"
    );
}

#[test]
fn the_grand_master_and_a_freeze_are_what_goes_out() {
    let mut ignition = room();
    ignition.busk_press(BuskPress::Hold(Hold::WalkIn));
    let _ = frames(&mut ignition, 1, 80);
    let full = total(ignition.frame(2_025.0));
    let _ = ignition.press(&playback::PlaybackAction::SetMasters {
        intensity: Some(0.0),
        fx_size: None,
        fx_speed: None,
    });
    let down = total(ignition.frame(2_050.0));
    assert!(down < full, "the grand master down: {down} of {full}");
    let _ = ignition.press(&playback::PlaybackAction::SetMasters {
        intensity: Some(1.0),
        fx_size: None,
        fx_speed: None,
    });
    let _ = ignition.frame(2_075.0);
    let _ = ignition.press(&playback::PlaybackAction::Freeze { level: Some(1.0) });
    let held = ignition.frame(2_085.0).clone();
    ignition.busk_press(BuskPress::Hold(Hold::BlackOut));
    let _ = frames(&mut ignition, 84, 200);
    assert_eq!(total(ignition.frame(5_025.0)), total(&held), "held through a black out");
    let _ = ignition.press(&playback::PlaybackAction::Freeze { level: None });
    assert!(total(ignition.frame(5_050.0)) < total(&held), "and let go to it");
}

/// The pages' asks change the desk they're shown, each change is told, and
/// a look's edit is taken back.
#[test]
fn the_pages_asks_change_the_desk_they_are_shown() {
    let mut ignition = room();
    let (was, told) = (ignition.phone_desk(), ignition.changes());
    let column = was
        .groups
        .iter()
        .flat_map(|group| &group.columns)
        .find(|column| column.family == launcher_model::desk::Family::Colour)
        .expect("a colour column")
        .id;
    ignition.ask(LightAsk::Gel {
        name: "L201 Test".to_owned(),
        css: "#a8c8ff".to_owned(),
        columns: vec![column],
    });
    assert!(ignition.changes() > told, "told");
    assert!(ignition.phone_desk().colours.iter().any(|(name, _)| name == "L201 Test"));
    ignition.ask(LightAsk::Look(LookPress::New("Verse".to_owned())));
    assert!(ignition.phone_desk().look_named("Verse").is_some() && ignition.phone_desk().can_undo);
    ignition.ask(LightAsk::Undo);
    assert!(ignition.phone_desk().look_named("Verse").is_none() && ignition.phone_desk().can_redo);
    // A colour preset's colours go into the desk's scheme.
    let before = total(ignition.frame(25.0));
    ignition.ask(LightAsk::FromLibrary("tide".to_owned()));
    ignition.ask(LightAsk::Drives(vec![
        Drive::Look {
            look: "Tide".to_owned(),
            energy: 0.8,
            focus: 1.0,
            fade: 0.0,
        },
        Drive::Colour { preset: 0, colour: 0 },
    ]));
    let _ = frames(&mut ignition, 2, 60);
    assert!(total(ignition.frame(1_525.0)) > before, "the library look plays");
}

/// A tap on a hit is seen: let go at once, it plays out first.
#[test]
fn a_tapped_hit_plays_out() {
    let mut ignition = room();
    let _ = frames(&mut ignition, 1, 4);
    let item = FxItem::Effect("flash".to_owned());
    for down in [true, false] {
        ignition.ask(LightAsk::Drives(vec![Drive::Hit { item: item.clone(), down }]));
    }
    let flashed = |ignition: &Ignition| {
        ignition
            .live()
            .columns
            .values()
            .any(|c| !c.effects.is_empty() || !c.held.is_empty())
    };
    let _ = frames(&mut ignition, 5, 20);
    assert!(flashed(&ignition), "still down");
    let _ = frames(&mut ignition, 21, 60);
    assert!(!flashed(&ignition), "let go");
}

/// A build of a library effect let go at a third leaves its columns at full:
/// the next hit isn't that faint.
#[test]
fn a_build_let_go_leaves_the_next_hit_at_full() {
    let mut ignition = room();
    let _ = frames(&mut ignition, 1, 4);
    let item = FxItem::Effect("flash".to_owned());
    let build = |strength| Drive::Build {
        item: item.clone(),
        strength,
    };
    ignition.ask(LightAsk::Drives(vec![build(0.0), build(0.3)]));
    let levels = |ignition: &Ignition| ignition.live().columns.values().map(|c| c.params.level).fold(1.0, f32::min);
    assert!((levels(&ignition) - 0.3).abs() < 0.01, "built to a third");
    ignition.ask(LightAsk::Drives(vec![Drive::BuildEnd { item: item.clone() }]));
    assert!((levels(&ignition) - 1.0).abs() < 0.01, "let go: {}", levels(&ignition));
}

/// A cue taken while the song is stopped shows the stage there, and holds it.
#[test]
fn a_stopped_song_moved_shows_the_show_there() {
    let mut ignition = room();
    // A level, which holds (a flash rings out).
    let level = SHOW.replace(
        "clip.1.content \"effect\"",
        "clip.1.content \"preset\", clip.1.preset \"set\", clip.1.level 1",
    );
    ignition.play_song(SONG, &level).unwrap_or_else(|why| panic!("{why}"));
    let mut run = |from: u32, seconds: f64| {
        (from..from + 40)
            .map(|k| total(ignition.frame_or_song(f64::from(k) * 25.0, At { seconds, playing: false })))
            .last()
            .unwrap_or(0)
    };
    let (before, during, back) = (run(0, 1.0), run(40, 4.05), run(80, 1.0));
    assert!(
        during > before && back == before,
        "{before}, {during} in the clip, {back} back before it"
    );
}

/// A look taken up while the song is stopped before its show starts lights
/// the stage: opened stopped, played a moment, stopped, then pressed.
#[test]
fn a_look_taken_before_the_first_cue_lights_the_stage() {
    let mut ignition = room();
    ignition.play_song(SONG, SHOW).unwrap_or_else(|why| panic!("{why}"));
    let run = |ignition: &mut Ignition, from: u32, frames: u32, song: &dyn Fn(u32) -> At| {
        (0..frames)
            .map(|n| total(ignition.frame_or_song(f64::from(from + n) * 25.0, song(n))))
            .last()
            .unwrap_or(0)
    };
    let stopped = |seconds: f64| move |_: u32| At { seconds, playing: false };
    let _ = run(&mut ignition, 0, 200, &stopped(0.0));
    let _ = run(&mut ignition, 200, 60, &|n| At {
        seconds: f64::from(n) * 0.025,
        playing: true,
    });
    let dark = run(&mut ignition, 260, 80, &stopped(1.5));
    let mut busk = launcher_model::busk::Busk::default();
    ignition.ask(LightAsk::FromLibrary("tide".to_owned()));
    let drives = busk.take_library_look("tide", 8_500.0);
    ignition.ask(LightAsk::Drives(drives));
    let lit = run(&mut ignition, 340, 40, &stopped(1.5));
    assert!(lit > dark, "{lit} over {dark}");
    // Another look made changes nothing that plays, however soon after.
    for (from, name) in [(380, "Look 1"), (460, "Look 2")] {
        ignition.ask(LightAsk::Look(LookPress::New(name.to_owned())));
        let still = run(&mut ignition, from, 40, &stopped(1.5));
        assert!(still > dark, "{name} made: {still} over {dark}");
    }
}

/// At half time a look taken runs its effects at half their speed too.
#[test]
fn a_look_taken_at_half_time_runs_at_half() {
    let rates = |half: bool| {
        let mut ignition = room();
        if half {
            ignition.busk_press(BuskPress::Time(launcher_model::busk::TimeScale::Half));
        }
        for energy in [0.6, 0.8] {
            ignition.busk_press(BuskPress::Change {
                change: Change::Look(Some("Groove Drive".to_owned())),
                at: 100.0,
            });
            ignition.busk_press(BuskPress::Change {
                change: Change::Energy(energy),
                at: 200.0,
            });
        }
        let running = ignition.phone_desk().running();
        running.into_iter().map(|each| each.rate).collect::<Vec<f32>>()
    };
    let (own, half) = (rates(false), rates(true));
    assert!(!own.is_empty(), "the look runs an effect");
    let halved: Vec<f32> = own.iter().map(|rate| (rate * 0.5).clamp(0.125, 8.0)).collect();
    assert_eq!(half, halved);
}

/// Song cues switched while a hold is up: what the hold took stays its own.
#[test]
fn song_cues_switched_in_a_hold_leave_it_locked() {
    let mut ignition = room();
    ignition.busk_press(BuskPress::Hold(Hold::WalkIn));
    let locked = |ignition: &Ignition| ignition.live().columns.values().filter(|c| c.locked).count();
    let held = locked(&ignition);
    assert!(held > 0, "the hold locks what it takes");
    for cues in [launcher_model::busk::SongCues::Off, launcher_model::busk::SongCues::All] {
        ignition.busk_press(BuskPress::SongCues(cues));
        assert_eq!(locked(&ignition), held, "{cues:?}");
    }
}
