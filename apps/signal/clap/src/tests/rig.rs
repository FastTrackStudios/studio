//! Signal's rig after the sampler: patches built from Signal's own data,
//! one playing; a switch fades the patch left out under the new one over
//! Signal's fade, a jump (a seek) doesn't; the timeline's switches are found
//! by frame.

use signal::{AssetRef, Block, Chain, Patches};

use crate::rig::{Rig, program_at};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// A patch that is one gain block at `db`.
fn gain(name: &str, db: f32) -> (String, Chain) {
    (
        name.into(),
        Chain::serial(name, vec![Block::signal("gain", "gain").param("gain", db)]),
    )
}

fn rig() -> Rig {
    let patches = Patches {
        patches: vec![gain("clean", 0.0), gain("quiet", -20.0)],
        playing: "clean".into(),
    };
    Rig::build(&patches, RATE, BLOCK).expect("gain blocks run anywhere")
}

/// `blocks` blocks of a steady 0.5 through `rig`; the left channel.
fn run(rig: &mut Rig, blocks: usize, mut each: impl FnMut(&mut Rig, usize)) -> Vec<f32> {
    let mut heard = Vec::new();
    for n in 0..blocks {
        each(rig, n);
        let (mut left, mut right) = (vec![0.5f32; BLOCK], vec![0.5f32; BLOCK]);
        rig.process(&mut left, &mut right);
        heard.extend(left);
    }
    heard
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_switch_fades_the_patch_left_out_over_signals_fade_and_a_jump_doesnt() {
    let quiet = 0.5 * 10f32.powf(-20.0 / 20.0);
    let mut switched = rig();
    assert_eq!((switched.len(), switched.playing(), switched.patch_of_program(9)), (2, 0, 1));
    let heard = run(&mut switched, 8, |rig, n| {
        if n == 2 {
            rig.switch(1);
        }
    });
    let at = 2 * BLOCK;
    let fade = (signal::FADE_MS * f64::from(RATE) / 1000.0).round() as usize;
    assert!(close(heard[at - 1], 0.5), "the first patch until the switch: {}", heard[at - 1]);
    let mid = heard[at + fade / 2];
    assert!(mid < 0.5 && mid > quiet, "between the two halfway through the fade: {mid}");
    assert!(close(heard[at + fade + 1], quiet), "the second after it: {}", heard[at + fade + 1]);

    let mut jumped = rig();
    let heard = run(&mut jumped, 4, |rig, n| {
        if n == 2 {
            rig.jump_to(1);
        }
    });
    assert!(close(heard[2 * BLOCK], quiet), "a jump is at once: {}", heard[2 * BLOCK]);
}

#[test]
fn a_patch_chosen_while_stopped_is_the_one_play_starts_on() {
    let mut rig = rig();
    rig.choose(1);
    rig.place_at(0, &[]);
    assert_eq!(rig.playing(), 1);
    rig.place_at(2_000, &[(1_000, 0)]);
    assert_eq!(rig.playing(), 0, "the timeline's own switches still have it");
}

#[test]
fn the_program_in_force_is_the_last_switch_at_or_before_a_frame() {
    let switches = [(1_000, 2), (5_000, 0)];
    assert_eq!(program_at(&switches, 999), None);
    assert_eq!(program_at(&switches, 1_000), Some(2));
    assert_eq!(program_at(&switches, 4_999), Some(2));
    assert_eq!(program_at(&switches, 9_000), Some(0));
}

/// A delay's repeats belong to what was played before it was left: come
/// back to minutes later, it starts clear.
#[test]
fn a_patch_come_back_to_doesnt_play_the_echo_it_was_left_with() {
    let delay = Block::signal("delay", "delay")
        .algorithm("clean")
        .param("time", 100.0)
        .param("mix", 1.0);
    let patches = Patches {
        patches: vec![("echo".into(), Chain::serial("echo", vec![delay])), gain("clean", 0.0)],
        playing: "echo".into(),
    };
    let play = |leave: bool| {
        let mut rig = Rig::build(&patches, RATE, BLOCK).expect("a delay runs anywhere");
        let mut after = 0.0f32;
        for n in 0..200 {
            if leave && n == 10 {
                rig.switch(1);
            }
            if leave && n == 100 {
                rig.switch(0);
            }
            // Something is played only until the patch is left.
            let level = if n < 10 { 0.5 } else { 0.0 };
            let (mut left, mut right) = (vec![level; BLOCK], vec![level; BLOCK]);
            rig.process(&mut left, &mut right);
            if n >= if leave { 100 } else { 12 } {
                after = left.iter().fold(after, |most, s| most.max(s.abs()));
            }
        }
        after
    };
    assert!(play(false) > 0.05, "the echo is there to be heard when it isn't left");
    let old = play(true);
    assert!(old < 1e-4, "it comes back clear: {old}");
}

#[test]
fn a_switch_back_during_the_fade_doesnt_jump() {
    let fade = (signal::FADE_MS * f64::from(RATE) / 1000.0).round() as usize;
    let mut rig = rig();
    let mut heard = Vec::new();
    for (n, frames) in [BLOCK, fade / 4, BLOCK, BLOCK].into_iter().enumerate() {
        match n {
            1 => rig.switch(1),
            2 => rig.switch(0),
            _ => {}
        }
        let (mut left, mut right) = (vec![0.5f32; frames], vec![0.5f32; frames]);
        rig.process(&mut left, &mut right);
        heard.extend(left);
    }
    let jump = heard.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
    assert!(jump < 0.01, "the level moves smoothly: {jump}");
    assert!(close(heard[heard.len() - 1], 0.5));
}

/// A capture whose file is gone is passed by: the rest of the rig plays.
#[test]
fn a_missing_capture_leaves_the_rest_of_the_rig() {
    let mut patches = Patches {
        patches: vec![gain("quiet", -20.0)],
        playing: "quiet".into(),
    };
    let missing = Block::signal("amp", "nam").asset(AssetRef::path("/nowhere/gone.nam"));
    patches.patches[0].1.lanes[0].blocks.insert(0, missing);
    let mut rig = Rig::build(&patches, RATE, BLOCK).expect("the rig is built without it");
    let heard = run(&mut rig, 4, |_, _| {});
    assert!(
        close(heard[heard.len() - 1], 0.05),
        "the gain after it plays: {}",
        heard[heard.len() - 1]
    );
}

/// So is an amp whose cabinet's file is gone.
#[test]
fn a_missing_cab_leaves_the_rest_of_the_rig() {
    let mut patches = Patches {
        patches: vec![gain("quiet", -20.0)],
        playing: "quiet".into(),
    };
    let mut missing = Block::signal("amp", "amp-sim");
    missing.state = Some(r#"{"amp":"/nowhere/gone.nam","cab":"/nowhere/gone.wav"}"#.into());
    patches.patches[0].1.lanes[0].blocks.insert(0, missing);
    let mut rig = Rig::build(&patches, RATE, BLOCK).expect("the rig is built without it");
    let heard = run(&mut rig, 4, |_, _| {});
    assert!(close(heard[heard.len() - 1], 0.05));
}

/// A file the list named by its place in the Signal home is looked for
/// there, not under the folder the host was started in: it sounds as the
/// same file named by its path does.
#[test]
fn a_file_named_by_its_place_in_the_signal_home_plays() {
    const HOME: &str = "SIGNAL_HOME";
    /// Set in the run of this test that has a Signal home of its own.
    const INSIDE: &str = "SIGNAL_CLAP_TEST_INSIDE";
    const NAMED: &str = "rig-library/guitar/cabs/2x12.wav";
    if std::env::var_os(INSIDE).is_none() {
        let home = tempfile::tempdir().expect("a folder");
        let file = home.path().join(NAMED);
        std::fs::create_dir_all(file.parent().expect("its folder")).expect("made");
        std::fs::write(&file, signal_dsp::wav::write_mono_f32(&[1.0, -0.5, 0.25], 48_000)).expect("written");
        let ran = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args(["--exact", "tests::rig::a_file_named_by_its_place_in_the_signal_home_plays"])
            .env(HOME, home.path())
            .env(INSIDE, "1")
            .output()
            .expect("run");
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
        return;
    }
    let heard = |path: &str| {
        let cabinet = Block::signal("cab", "cab").asset(AssetRef::path(path));
        let patches = Patches {
            patches: vec![("amp".into(), Chain::serial("amp", vec![cabinet]))],
            playing: "amp".into(),
        };
        run(&mut Rig::build(&patches, RATE, BLOCK).expect("built"), 8, |_, _| {})
    };
    let home = std::path::PathBuf::from(std::env::var_os(HOME).expect("a home"));
    let by_path = heard(&home.join(NAMED).display().to_string());
    assert_ne!(by_path, heard("/nowhere/gone.wav"), "the cabinet is heard");
    assert_eq!(heard(NAMED), by_path);
}

/// A state loaded while it plays may name another patch: that one, and no
/// other word, is one to load.
#[test]
fn a_state_naming_another_patch_is_one_to_load() {
    let plugin = crate::plugin::SignalClap::default();
    let shared = plugin.shared();
    assert!(shared.is_another("/nowhere/a.styx"), "none was asked for yet");
    shared.activated_for(48_000, 256, false);
    shared.open("/nowhere/a.styx".into());
    assert!(!shared.is_another("/nowhere/a.styx"));
    assert!(!shared.is_another(""), "a state that names none keeps the one it has");
    assert!(shared.is_another("/nowhere/b.styx"));
}

/// A patch that didn't open (its drive not there yet) is tried again at the
/// next activation.
#[test]
fn a_patch_that_didnt_open_is_tried_again() {
    let plugin = crate::plugin::SignalClap::default();
    let shared = plugin.shared();
    shared.activated_for(48_000, 256, false);
    shared.open("/nowhere/a.styx".into());
    assert_eq!(shared.loads(), 1);
    shared.open("/nowhere/a.styx".into());
    assert_eq!(shared.loads(), 2);
}

/// Three patches, the last late (an advance it waits for): all of
/// them are as late as it is.
fn late_rig() -> Rig {
    let late = (
        "late".to_owned(),
        Chain::serial("late", vec![Block::signal("align", "align").param("delay_samples", -300.0)]),
    );
    let patches = Patches {
        patches: vec![gain("clean", 0.0), gain("same", 0.0), late],
        playing: "clean".into(),
    };
    let rig = Rig::build(&patches, RATE, BLOCK).expect("built");
    assert!(rig.latency() >= 300, "{}", rig.latency());
    rig
}

/// A patch come to is heard only once its latency has passed: the one left
/// plays on till then, no hole between them, nor when a third is pressed or
/// the first again meanwhile.
#[test]
fn a_switch_on_a_late_rig_leaves_no_hole() {
    for presses in [&[(8, 1)][..], &[(8, 1), (9, 2)], &[(8, 1), (9, 0)], &[(8, 1), (12, 0)]] {
        let heard = run(&mut late_rig(), 32, |rig, n| {
            for (at, patch) in presses {
                if *at == n {
                    rig.switch(*patch);
                }
            }
        });
        let lowest = heard[8 * BLOCK..].iter().copied().fold(1.0, f32::min);
        assert!(lowest > 0.49, "{presses:?}: {lowest}");
    }
}

/// A pedal's program change comes in on its own frame, not at the block's
/// start.
#[test]
fn a_pedal_switches_on_its_frame() {
    let quiet = 0.05;
    let mut plugin = crate::plugin::SignalClap::default();
    let heard = plugin.rig_block(Some(rig()), BLOCK, Some(0), Some((200, 1)));
    assert!(heard[..200].iter().all(|x| close(*x, 0.5)), "the first patch till then");
    let heard: Vec<f32> = (1..8)
        .flat_map(|n| plugin.rig_block(None, BLOCK, Some(n * BLOCK as i64), None))
        .collect();
    assert!(close(heard[heard.len() - 1], quiet));
}

/// A patch pressed on a pedal is the player's: a loop's wrap doesn't undo
/// it, and the project saves it.
#[test]
fn a_pedals_patch_outlasts_the_loop_and_is_saved() {
    use std::sync::atomic::Ordering;
    let mut plugin = crate::plugin::SignalClap::default();
    let shared = plugin.shared().clone();
    shared.set_claimed(true);
    *shared.status.patches.lock().unwrap() = vec!["clean".into(), "quiet".into()];
    plugin.rig_block(Some(rig()), BLOCK, Some(48_000), None);
    plugin.rig_block(None, BLOCK, Some(48_000 + BLOCK as i64), Some((0, 1)));
    plugin.rig_block(None, BLOCK, Some(48_000), None);
    assert_eq!(plugin.rig_plays(), Some(1), "round the loop");
    assert!(shared.status.dirty.load(Ordering::Relaxed), "the host is told");
    shared.status.keep_choice();
    assert_eq!(*plugin.saved().rig_patch.read().unwrap(), "quiet");
    assert_eq!(shared.status.keep.load(Ordering::Relaxed), -1);
}

/// A host that sends the track's own program changes as events, and says
/// nothing of a timeline: none of them is saved as the player's choice.
#[test]
fn the_tracks_own_program_change_isnt_saved() {
    use std::sync::atomic::Ordering;
    let mut plugin = crate::plugin::SignalClap::default();
    plugin.rig_block(Some(rig()), BLOCK, Some(0), Some((0, 1)));
    assert_eq!(plugin.rig_plays(), Some(1));
    assert!(!plugin.shared().status.dirty.load(Ordering::Relaxed));
}
