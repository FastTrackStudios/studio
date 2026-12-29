use super::*;
use crate::trem::fts_modulation::{TriggerMode, tempo::SyncDivision};
use dsp_core::time::{Flavour, MusicalTime, NoteValue};
use modulation::profiles::PROFILES;

const EIGHTH: MusicalTime = MusicalTime::new(NoteValue::Eighth, Flavour::Straight);

fn chains(profile: &Profile, controls: &Controls) -> (ChorusChain, TremChain, WahChain) {
    let (mut chorus, mut trem, mut wah) = (ChorusChain::new(), TremChain::new(), WahChain::new());
    apply(profile, controls, &mut chorus, &mut trem, &mut wah, &mut PhaserChain::new());
    (chorus, trem, wah)
}

/// Every circuit whose movement comes from a trigger clock: the tremolos,
/// and the wahs a pattern sweeps (an envelope wah moves when you play).
fn clocked() -> impl Iterator<Item = &'static Profile> {
    PROFILES.iter().filter(|p| match p.voicing.circuit {
        Circuit::Tremolo { .. } => true,
        Circuit::Wah { source, .. } => source != WahSource::Envelope,
        Circuit::Delay { .. } | Circuit::Phaser => false,
    })
}

#[test]
fn the_clock_is_the_one_the_controls_choose() {
    for profile in clocked() {
        for (clock, mode, division) in [
            (Clock::Free, TriggerMode::Free, SyncDivision::FreeHz),
            (Clock::Synced(EIGHTH), TriggerMode::Sync, SyncDivision::Beat(0.5)),
        ] {
            let controls = Controls {
                clock,
                ..Controls::default()
            };
            let (_, trem, wah) = chains(profile, &controls);
            let trigger = match profile.voicing.circuit {
                Circuit::Tremolo { .. } => &trem.modulator.trigger,
                _ => &wah.modulator.trigger,
            };
            assert_eq!((trigger.mode, trigger.division), (mode, division), "{} on {clock:?}", profile.id,);
        }
    }
}

#[test]
fn every_clocked_circuit_draws_movement_free_and_synced() {
    for profile in clocked() {
        for clock in [Clock::Free, Clock::Synced(EIGHTH)] {
            let controls = Controls {
                depth: 1.0,
                clock,
                ..Controls::default()
            };
            let mut out = [0.0f64; 180];
            shape(profile, &controls, &mut out);
            let (lo, hi) = out.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            assert!(hi - lo > 0.1, "{} on {clock:?} draws a still line: {lo}..{hi}", profile.id);
        }
    }
}

/// Each of a phaser's knobs reaches it, in its own unit.
#[test]
fn a_phasers_controls_reach_it() {
    let profile = modulation::profiles::profile_by_id("phaser").expect("the phaser");
    let of = |knobs: [f32; 4]| {
        let controls = Controls {
            depth: 0.8,
            mix: 0.7,
            knobs,
            clock: Clock::Synced(EIGHTH),
            ..Controls::default()
        };
        let mut phaser = PhaserChain::new();
        apply(
            profile,
            &controls,
            &mut ChorusChain::new(),
            &mut TremChain::new(),
            &mut WahChain::new(),
            &mut phaser,
        );
        phaser
    };
    let noon = of([0.5; 4]);
    assert_eq!((noon.notches, noon.feedback, noon.cycle_quarters), (2, 0.0, Some(0.5)));
    assert!((noon.depth - 0.8).abs() < 1.0e-6 && (noon.mix - 0.7).abs() < 1.0e-6);
    assert!((noon.centre_hz - 700.0).abs() < 0.01 && (noon.width - 0.3).abs() < 1.0e-6);
    let most = of([1.0; 4]);
    assert_eq!((most.notches, most.width), (4, 1.0));
    assert!((most.centre_hz - 2_800.0).abs() < 0.1 && most.feedback > 0.9);
}
