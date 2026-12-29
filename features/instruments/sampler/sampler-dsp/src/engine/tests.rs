use std::fmt::Write;

use super::*;

#[test]
fn ms_to_frames_44100() {
    assert_eq!(ms_to_frames(0, 44100), 0);
    assert_eq!(ms_to_frames(1000, 44100), 44100);
    assert_eq!(ms_to_frames(100, 44100), 4410);
}

#[test]
fn numeric_dynamic_labels_use_nearest_recorded_velocity() {
    let dynamics = [
        "24", "35", "42", "45", "54", "61", "68", "76", "82", "84", "89", "96", "102", "106", "110", "114", "118", "121", "124", "126",
        "127",
    ]
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();

    assert_eq!(dynamic_label_for_velocity(&dynamics, 40), Some("42"));
    assert_eq!(dynamic_label_for_velocity(&dynamics, 100), Some("102"));
    assert_eq!(dynamic_label_for_velocity(&dynamics, 120), Some("121"));
}

#[test]
fn named_dynamic_labels_keep_even_velocity_bands() {
    let dynamics = ["pp", "mp", "f", "fff"].into_iter().map(str::to_string).collect::<Vec<_>>();

    assert_eq!(dynamic_label_for_velocity(&dynamics, 31), Some("pp"));
    assert_eq!(dynamic_label_for_velocity(&dynamics, 32), Some("mp"));
    assert_eq!(dynamic_label_for_velocity(&dynamics, 96), Some("fff"));
}

fn test_zone(rr_index: u32) -> crate::spec::ZoneSpec {
    crate::spec::ZoneSpec {
        file: format!("rr-{rr_index}.wav"),
        key_min: 60,
        key_max: 60,
        root_key: 60,
        vel_min: 0,
        vel_max: 127,
        rr_index,
        rr_mode: String::new(),
        gain_db: 0.0,
        pan: 0.0,
        tune_cents: 0.0,
        sample_start: 0,
        // Fields ZoneSpec gained after b79cf3475 cut this file: zero values.
        start_mod: None,
        tm2_block: 0,
        fixed_pitch: false,
        velocity_trim_db: Vec::new(),
        variant_starts: Vec::new(),
        disabled: false,
        borrowed: false,
        marcato_start: 0,
        marcato_gains_db: Vec::new(),
        string: 0,
        stroke: String::new(),
        sample_end: 0,
        loop_start: 0,
        loop_end: 0,
        loop_xfade: 0,
        fade_in: 0,
        release_start: 0,
        playback_mode: String::new(),
        trigger_mode: String::new(),
        trigger_cc: 0,
        trigger_value_min: 0,
        trigger_value_max: 0,
        pedal_state: String::new(),
        mic: String::new(),
        articulation: String::new(),
        dynamic: String::new(),
        direction: String::new(),
        interval: 0,
        lead_in_ms: 0.0,
        arrival_ms: 0.0,
        group: String::new(),
        group_polyphony: 0,
        choke_group: String::new(),
        off_by: Vec::new(),
        section: String::new(),
        variant: String::new(),
    }
}

#[test]
fn zone_rr_selection_uses_declared_rr_index() {
    let zones = vec![test_zone(10), test_zone(20), test_zone(30)];
    let indices = vec![0, 1, 2];
    let mut rng = 1;

    assert_eq!(
        select_zone_rr_slot(&zones, &indices, 0, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new()),
        10
    );
    assert_eq!(
        select_zone_rr_slot(&zones, &indices, 1, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new()),
        20
    );
    assert_eq!(
        select_zone_rr_slot(&zones, &indices, 2, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new()),
        30
    );
    assert_eq!(
        select_zone_rr_slot(&zones, &indices, 3, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new()),
        10
    );
    assert_eq!(select_zone_rr_index_by_slot(&zones, &indices, 20), 1);
}

#[test]
fn zone_rr_selection_keeps_multimic_slots_aligned() {
    let zones = vec![test_zone(2), test_zone(0), test_zone(2), test_zone(0)];
    let left_mic = vec![0, 1];
    let right_mic = vec![2, 3];
    let mut rng = 1;
    let first_slot = select_zone_rr_slot(&zones, &left_mic, 0, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new());
    let second_slot = select_zone_rr_slot(&zones, &left_mic, 1, None, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new());

    assert_eq!(first_slot, 0);
    assert_eq!(second_slot, 2);
    assert_eq!(select_zone_rr_index_by_slot(&zones, &left_mic, first_slot), 1);
    assert_eq!(select_zone_rr_index_by_slot(&zones, &right_mic, first_slot), 3);
    assert_eq!(select_zone_rr_index_by_slot(&zones, &left_mic, second_slot), 0);
    assert_eq!(select_zone_rr_index_by_slot(&zones, &right_mic, second_slot), 2);
}

#[test]
fn zone_rr_no_repeat_random_avoids_previous_slot() {
    let mut zones = vec![test_zone(0), test_zone(1), test_zone(2)];
    for zone in &mut zones {
        zone.rr_mode = "no-repeat-random".to_string();
    }
    let indices = vec![0, 1, 2];
    let mut rng = 0x9e37_79b9_7f4a_7c15;
    let mut last = None;

    for _ in 0..64 {
        let slot = select_zone_rr_slot(&zones, &indices, 0, last, &mut rng, None::<fn(usize) -> usize>, &mut Vec::new());
        assert_ne!(Some(slot), last);
        last = Some(slot);
    }
}

/// b79cf3475^'s default ceiling, used when a spec authors none; the engine
/// has had no such default since (0.0 now means no scaling).
const HALF_PEDAL_MAX_RELEASE_MULTIPLIER: f32 = 4.0;

#[test]
#[ignore = "asserts b79cf3475^'s 4x default half-pedal ceiling; the engine changed after the cut (an unauthored ceiling now scales nothing), so this fails at 6985ad98f too"]
fn half_pedal_scales_release_frames() {
    let base = 24_000;

    assert_eq!(half_pedal_release_frames(base, 0, "", 0.0), base);
    assert!(half_pedal_release_frames(base, 32, "", 0.0) > base);
    assert_eq!(
        half_pedal_release_frames(base, 63, "", 0.0),
        (base as f32 * HALF_PEDAL_MAX_RELEASE_MULTIPLIER).round() as usize
    );
    assert_eq!(half_pedal_release_frames(base, 64, "", 0.0), base);
}

#[test]
fn half_pedal_uses_authored_curve_and_multiplier() {
    let base = 24_000;
    let linear = half_pedal_release_frames(base, 32, "linear", 3.0);
    let squared = half_pedal_release_frames(base, 32, "squared", 3.0);
    let sqrt = half_pedal_release_frames(base, 32, "sqrt", 3.0);

    assert!(squared < linear);
    assert!(sqrt > linear);
    assert_eq!(half_pedal_release_frames(base, 63, "linear", 2.0), base * 2);
}

#[test]
fn pedal_zone_triggers_are_exclusive_to_pedal_events() {
    let mut pedal_down = test_zone(0);
    pedal_down.trigger_mode = "pedal-down".to_string();
    let mut pedal_up = test_zone(0);
    pedal_up.trigger_mode = "pedal-up".to_string();

    assert!(zone_trigger_matches(&pedal_down, ZoneTrigger::PedalDown));
    assert!(!zone_trigger_matches(&pedal_down, ZoneTrigger::Attack));
    assert!(!zone_trigger_matches(&pedal_down, ZoneTrigger::Release));
    assert!(zone_trigger_matches(&pedal_up, ZoneTrigger::PedalUp));
    assert!(!zone_trigger_matches(&pedal_up, ZoneTrigger::Attack));
    assert!(!zone_trigger_matches(&pedal_up, ZoneTrigger::Release));
}

#[test]
fn cc_zone_trigger_fires_on_threshold_entry_only() {
    let mut zone = test_zone(0);
    zone.trigger_mode = "cc-threshold".to_string();
    zone.trigger_cc = 11;
    zone.trigger_value_min = 40;
    zone.trigger_value_max = 80;

    assert!(zone_cc_trigger_crossed(&zone, 11, 39, 40));
    assert!(!zone_cc_trigger_crossed(&zone, 11, 40, 60));
    assert!(!zone_cc_trigger_crossed(&zone, 11, 20, 90));
    assert!(!zone_cc_trigger_crossed(&zone, 1, 39, 40));
    assert!(!zone_trigger_matches(&zone, ZoneTrigger::Attack));
}

#[test]
fn aftertouch_zone_trigger_fires_on_threshold_entry_only() {
    let mut zone = test_zone(0);
    zone.trigger_mode = "aftertouch".to_string();
    zone.trigger_value_min = 30;
    zone.trigger_value_max = 90;

    assert!(zone_aftertouch_trigger_crossed(&zone, None, 29, 30));
    assert!(!zone_aftertouch_trigger_crossed(&zone, None, 40, 80));
    assert!(!zone_aftertouch_trigger_crossed(&zone, None, 29, 100));
    assert!(zone_aftertouch_trigger_crossed(&zone, Some(60), 29, 30));
    assert!(!zone_aftertouch_trigger_crossed(&zone, Some(61), 29, 30));
    assert!(!zone_trigger_matches(&zone, ZoneTrigger::Attack));
}

#[test]
fn cc1_layer_selection() {
    // Simulate a 3-layer [p=0-42, mf=33-94, ff=85-127] setup.
    use crate::spec::Cc1Layer;

    // Build a minimal PlayerPatch-less engine via a stub spec.
    // We test current_layers_owned() logic in isolation by constructing
    // a mock layers slice and exercising the algorithm directly.
    let layers: &[Cc1Layer] = &[
        Cc1Layer {
            label: "p".into(),
            cc_range: [0, 42],
        },
        Cc1Layer {
            label: "mf".into(),
            cc_range: [33, 94],
        },
        Cc1Layer {
            label: "ff".into(),
            cc_range: [85, 127],
        },
    ];

    // Inline the algorithm (same logic as current_layers_owned).
    let probe = |cc1: u8| -> (String, String, f32) {
        for i in 0..layers.len().saturating_sub(1) {
            let lo = &layers[i];
            let hi = &layers[i + 1];
            let xs = hi.cc_range[0];
            let xe = lo.cc_range[1];
            if cc1 <= xe {
                if cc1 < xs {
                    return (lo.label.clone(), lo.label.clone(), 0.0);
                }
                let span = (xe - xs + 1).max(1) as f32;
                let blend = (cc1 - xs) as f32 / span;
                return (lo.label.clone(), hi.label.clone(), blend);
            }
        }
        let top = &layers[layers.len() - 1];
        (top.label.clone(), top.label.clone(), 0.0)
    };

    let (lo, hi, blend) = probe(10);
    assert_eq!(lo, "p");
    assert_eq!(hi, "p");
    assert_eq!(blend, 0.0);

    let (lo, hi, blend) = probe(33);
    assert_eq!(lo, "p");
    assert_eq!(hi, "mf");
    assert!((0.0..=1.0).contains(&blend));

    let (lo, hi, blend) = probe(50);
    assert_eq!(lo, "mf");
    assert_eq!(hi, "mf");
    assert_eq!(blend, 0.0);

    let (lo, hi, _blend) = probe(127);
    assert_eq!(lo, "ff");
    assert_eq!(hi, "ff");
}

#[test]
fn recent_miss_ring_keeps_bounded_latest_values() {
    let mut recent = VecDeque::new();
    for idx in 0..10 {
        push_recent(&mut recent, format_args!("miss-{idx}"), 4);
    }
    push_recent(&mut recent, format_args!("miss-9"), 4);

    assert_eq!(recent.len(), 4);
    assert_eq!(recent.front().map(|miss| miss.as_str()), Some("miss-6"));
    assert_eq!(recent.back().map(|miss| miss.as_str()), Some("miss-9"));
}

#[test]
fn con_sordino_remap() {
    // Load the CSS spec and exercise the sordino switch logic using the
    // real articulation list.
    let specs_dir = {
        let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        std::path::Path::new(&manifest).parent().unwrap().parent().unwrap().join("specs")
    };
    let spec_path = specs_dir.join("cinematic-strings.toml");
    if !spec_path.exists() {
        return;
    }

    let spec = crate::LibrarySpec::from_file(&spec_path).expect("load CSS spec");
    let patch = crate::PlayerPatch::from_spec(spec);

    let mut engine = SampleEngine::new(patch, 44100, "1v", "Mix");
    engine.set_articulation("Vibsus");
    assert!(!engine.con_sordino());

    // Enable Con Sordino — should remap to SordVibsus.
    engine.set_con_sordino(true);
    assert!(engine.con_sordino());
    assert_eq!(engine.articulation(), "SordVibsus");

    // Disable — should revert to Vibsus.
    engine.set_con_sordino(false);
    assert_eq!(engine.articulation(), "Vibsus");

    // Nonvib → SordNonvib and back.
    engine.set_articulation("Nonvib");
    engine.set_con_sordino(true);
    assert_eq!(engine.articulation(), "SordNonvib");
    engine.set_con_sordino(false);
    assert_eq!(engine.articulation(), "Nonvib");
}

fn engine_from_styx(styx: &str) -> SampleEngine {
    let spec = crate::LibrarySpec::from_styx(styx).expect("parse styx");
    let patch = crate::PlayerPatch::from_spec(spec);
    SampleEngine::new(patch, 48_000, "", "")
}

/// A two-velocity-layer piano note: soft below 64, hard above.
///
/// `from_spec` leaves `zone_paths` empty, and `is_zoned()` keys off that,
/// so a zone-mode patch has to have them filled in or every `resolve_zone`
/// silently returns `None`.
fn two_layer_piano() -> SampleEngine {
    let spec = crate::LibrarySpec::from_styx(
        "name \"p\"\n\
             zones (\n\
               {file \"soft.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 63, articulation \"DryTones\"}\n\
               {file \"hard.wav\", key_min 60, key_max 60, root_key 60, vel_min 64, vel_max 127, articulation \"DryTones\"}\n\
             )\n",
    )
    .expect("parse styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.zone_paths = patch.spec.zones.iter().map(|z| std::path::PathBuf::from(&z.file)).collect();
    SampleEngine::new(patch, 48_000, "main", "Main")
}

/// Color must reach zone selection: a note played soft, with Color hard
/// up, has to pick the hard-struck recording. Selecting the same sample
/// and merely turning it up is the failure this guards
/// (`r[keys.piano.color.three-effects]`).
#[test]
fn piano_color_shifts_which_velocity_layer_plays() {
    use crate::piano_voice::{PianoOffsets, PianoVoice};
    let mut eng = two_layer_piano();

    let played = 40u8;
    let soft = eng.patch().resolve_zone(60, played, 0).expect("soft zone");
    assert!(soft.path.ends_with("soft.wav"), "as played picks soft");

    let mut pv = PianoVoice::new(PianoOffsets::GRANDEUR);
    pv.color = 50;
    let shifted = pv.apply(played).velocity;
    assert_eq!(shifted, 90);
    let hard = eng.patch().resolve_zone(60, shifted, 0).expect("hard zone");
    assert!(hard.path.ends_with("hard.wav"), "Color reaches the hard layer");

    // And the engine actually runs it on note-on, recording the
    // compensating trim for the voice about to spawn.
    eng.set_piano_voice(Some(pv));
    eng.note_on(60, played);
    // (-40 + 150) * -120 mdB at this velocity — the hard layer is louder,
    // so the trim pulls it back down — on top of the Grandeur's own
    // note-on voicing at the velocity the note now plays at.
    let voicing = crate::piano_note_law::NoteOnLaw::of(crate::piano_release::NiPiano::Grandeur, crate::piano_release::Snapshot::Factory)
        .gain_db(60, shifted);
    assert!(
        (eng.piano_trim_db - (voicing - 13.2 + crate::piano_release::DRY_GROUP_DB)).abs() < 0.01,
        "compensating trim applied, got {}",
        eng.piano_trim_db
    );
}

/// The resonance bed must not be *allocated* with the pedal up, not merely
/// faded out — on a ~1000-zone resonance pack that is the difference
/// between free and expensive.
#[test]
fn resonance_zones_are_rejected_until_the_pedal_goes_down() {
    use crate::piano_voice::{PianoOffsets, PianoVoice};
    let spec = crate::LibrarySpec::from_styx(
        "name \"p\"\n\
             zones (\n\
               {file \"body.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"DryTones\"}\n\
               {file \"reso.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Resonance\"}\n\
             )\n",
    )
    .expect("parse styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.zone_paths = patch.spec.zones.iter().map(|z| std::path::PathBuf::from(&z.file)).collect();
    let mut eng = SampleEngine::new(patch, 48_000, "main", "Main");
    let body = eng.patch().spec.zones[0].clone();
    let reso = eng.patch().spec.zones[1].clone();

    eng.set_piano_voice(Some(PianoVoice::new(PianoOffsets::GRANDEUR)));

    // Pedal up: the body sounds, the resonance does not.
    assert!(eng.zone_selected(&body, 60, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&reso, 60, 100, ZoneTrigger::Attack));

    // Pedal down: both.
    eng.cc(64, 127);
    assert!(eng.zone_selected(&body, 60, 100, ZoneTrigger::Attack));
    assert!(eng.zone_selected(&reso, 60, 100, ZoneTrigger::Attack));

    // Control at zero silences it even with the pedal held.
    let mut pv = PianoVoice::new(PianoOffsets::GRANDEUR);
    pv.resonance = 0.0;
    eng.set_piano_voice(Some(pv));
    assert!(!eng.zone_selected(&reso, 60, 100, ZoneTrigger::Attack));
    assert!(eng.zone_selected(&body, 60, 100, ZoneTrigger::Attack), "body unaffected");

    // And with no piano voice installed, a pack that happens to name an
    // articulation "Resonance" is not gated behind a control it has not got.
    eng.set_piano_voice(None);
    eng.cc(64, 0);
    assert!(eng.zone_selected(&reso, 60, 100, ZoneTrigger::Attack));
}

/// An NI piano's key-up plays the release layer its script picks — from
/// the struck velocity and the held time — never the key's own velocity.
#[test]
fn a_piano_release_plays_the_layer_the_law_picks() {
    use crate::piano_release::{NiPiano, ReleaseLaw};
    use crate::piano_voice::{PianoOffsets, PianoVoice};
    let mut eng = engine_from_styx(
        "name \"p\"\n\
             zones (\n\
               {file \"body.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"DryTones\"}\n\
               {file \"rel_soft.wav\", key_min 60, key_max 60, root_key 60, vel_min 1, vel_max 13, articulation \"Release\"}\n\
               {file \"rel_mid.wav\", key_min 60, key_max 60, root_key 60, vel_min 14, vel_max 98, articulation \"Release\"}\n\
               {file \"rel_hard.wav\", key_min 60, key_max 60, root_key 60, vel_min 99, vel_max 127, articulation \"Release\"}\n\
             )\n",
    );
    eng.set_piano_voice(Some(PianoVoice::new(PianoOffsets::GRANDEUR)));
    eng.note_on(60, 100);
    let (vel, _) = eng.strike[60];
    assert!(vel > 0, "the strike is remembered for the release");

    let law = ReleaseLaw::of(NiPiano::Grandeur);
    let short = law.release(60, vel, 50.0).expect("a short hold plays a release");
    let long = law.release(60, vel, 20_000.0).expect("so does a long one");
    let file = |layer: u8| {
        let picks = eng.piano_release_zones(60, layer);
        assert_eq!(picks.len(), 1, "one mic, one round-robin set");
        eng.patch().spec.zones[picks[0].1[0]].file.clone()
    };
    assert_eq!(file(short.layer_velocity), "rel_hard.wav");
    assert_eq!(file(long.layer_velocity), "rel_soft.wav");
    // A short, hard release is cut well below unity (before the Release
    // group's own volume); the long hold's layer 1 is the softest
    // recording, so it needs less cut.
    assert!(short.gain_db < -6.0, "{short:?}");
    assert!(long.fade_in_ms > short.fade_in_ms, "softer layers fade in slower");
}

#[test]
fn without_a_piano_voice_nothing_changes() {
    let mut eng = two_layer_piano();
    assert!(eng.piano_voice().is_none());
    eng.note_on(60, 40);
    assert_eq!(eng.piano_trim_db, 0.0, "no trim when no piano voice");
}

/// A keyswitch is a command, not a note. Re-aiming it with a tone control
/// would silently select the wrong articulation.
#[test]
fn piano_color_leaves_keyswitches_alone() {
    use crate::piano_voice::{PianoOffsets, PianoVoice};
    let mut eng = engine_from_styx(
        "name \"p\"\n\
             keyswitch {\n\
               notes (\n\
                 {\n\
                   note \"C0\"\n\
                   label \"A\"\n\
                   vel_map { 0-127 \"A\" }\n\
                 }\n\
               )\n\
             }\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"A\"}\n\
               {file \"b.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"B\"}\n\
             )\n",
    );
    let mut pv = PianoVoice::new(PianoOffsets::GRANDEUR);
    pv.color = -50;
    eng.set_piano_voice(Some(pv));
    eng.note_on(12, 100);
    assert_eq!(eng.piano_trim_db, 0.0, "a keyswitch takes no trim and no velocity shift");
}

#[test]
fn percussion_single_key_fires_on_any_note() {
    // Kick-style pack: drum-kit, one articulation on a single key.
    let eng = engine_from_styx(
        "name \"k\"\n\
             category \"drum-kit\"\n\
             zones (\n\
               {\n\
                 file \"a.wav\"\n\
                 key_min 36\n\
                 key_max 36\n\
                 root_key 36\n\
                 vel_min 0\n\
                 vel_max 127\n\
                 articulation \"Hit\"\n\
               }\n\
             )\n",
    );
    assert!(eng.percussion && eng.single_attack_key);
    let z = &eng.patch().spec.zones[0];
    // Plays on the routed note even though it's off the zone's key.
    assert!(eng.zone_selected(z, 35, 100, ZoneTrigger::Attack));
    assert!(eng.zone_selected(z, 48, 100, ZoneTrigger::Attack));
    // Velocity still gates.
    assert!(!eng.zone_selected(
        &crate::spec::ZoneSpec {
            vel_min: 64,
            vel_max: 127,
            ..z.clone()
        },
        35,
        10,
        ZoneTrigger::Attack
    ));
}

#[test]
fn keyswitch_note_selects_articulation_velocity_sensitive() {
    // Melodic patch (no drum category) with two-articulation zones + a
    // velocity-sensitive keyswitch note (CSS-style).
    let mut eng = engine_from_styx(
        "name \"s\"\n\
             keyswitch {\n\
               notes (\n\
                 {\n\
                   note \"C0\"\n\
                   label \"Sustain\"\n\
                   vel_map { 0-127 \"Leg\" }\n\
                 }\n\
                 {\n\
                   note \"C#0\"\n\
                   label \"Shorts\"\n\
                   vel_map {\n\
                     0-64 \"Spiccato\"\n\
                     65-127 \"Staccato\"\n\
                   }\n\
                 }\n\
               )\n\
             }\n\
             zones (\n\
               {file \"leg.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Leg\"}\n\
               {file \"spic.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Spiccato\"}\n\
               {file \"stac.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Staccato\"}\n\
             )\n",
    );
    let leg = eng.patch().spec.zones[0].clone();
    let spic = eng.patch().spec.zones[1].clone();
    let stac = eng.patch().spec.zones[2].clone();

    // A keyswitch note is consumed (returns true) and selects its artic.
    assert!(eng.try_keyswitch(12, 100)); // C0 = MIDI 12 → Leg
    assert_eq!(eng.articulation(), "Leg");
    assert!(eng.zone_selected(&leg, 60, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&spic, 60, 100, ZoneTrigger::Attack));

    // Velocity on C#0 picks the variant: soft = Spiccato, hard = Staccato.
    assert!(eng.try_keyswitch(13, 30));
    assert_eq!(eng.articulation(), "Spiccato");
    assert!(eng.zone_selected(&spic, 60, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&stac, 60, 100, ZoneTrigger::Attack));

    assert!(eng.try_keyswitch(13, 120));
    assert_eq!(eng.articulation(), "Staccato");
    assert!(eng.zone_selected(&stac, 60, 100, ZoneTrigger::Attack));

    // A normal (non-keyswitch) note is NOT consumed — it should sound.
    assert!(!eng.try_keyswitch(60, 100));
}

/// Build a zoned `NVLeg` legato engine with directional zones for a set of
/// notes (synthetic paths so it reads as zoned; samples never load).
fn mono_legato_engine(notes: &[u8]) -> SampleEngine {
    let mut styx = String::from(
        "name \"s\"\n\
             articulations ( {id NVLeg, label NVLeg, kind @Legato} )\n\
             zones (\n",
    );
    for &n in notes {
        for dir in ["up", "down"] {
            let _ = writeln!(
                styx,
                "{{file \"{n}_{dir}.wav\", key_min {n}, key_max {n}, root_key {n}, vel_min 0, vel_max 127, articulation \"NVLeg\", direction \"{dir}\"}}"
            );
        }
    }
    styx.push_str(")\n");
    let spec = crate::LibrarySpec::from_styx(&styx).expect("parse styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.zone_paths = (0..patch.spec.zones.len())
        .map(|i| std::path::PathBuf::from(format!("z{i}.wav")))
        .collect();
    let mut eng = SampleEngine::new(patch, 48_000, "", "");
    eng.set_articulation("NVLeg");
    eng
}

fn render_ms(eng: &mut SampleEngine, ms: usize) {
    let frames = (eng.sample_rate as usize / 1000) * ms;
    let mut out = vec![0.0f32; frames * 2];
    eng.render(&mut out);
}

#[test]
fn mono_legato_falls_back_to_held_on_release() {
    let mut eng = mono_legato_engine(&[60, 62]);

    // First note sounds immediately and becomes the line head. Soft
    // velocity (≤64) so the Overlap-Delay is non-zero (real O+D is only
    // non-zero for soft+fast playing; loud legato fires immediately).
    eng.note_on(60, 40);
    assert_eq!(eng.lines[0].note, Some(60));

    // Second note transitions (delayed): soft velocity + a fast (20 ms)
    // inter-onset interval → the ~77 ms O+D delay, so it is Pending.
    render_ms(&mut eng, 50);
    eng.note_on(62, 40);
    assert!(matches!(eng.lines[0].state, LegatoState::Pending { .. }));
    render_ms(&mut eng, 200);
    assert_eq!(eng.lines[0].note, Some(62));

    // Releasing the SOUNDING note (62) while 60 is still held falls back to
    // 60 via a legato transition. The fallback velocity (80) is in the
    // upper range → zero O+D → it fires immediately (no Pending).
    eng.note_off(62);
    assert_eq!(eng.lines[0].note, Some(60));

    // Releasing the last held note ends the line.
    eng.note_off(60);
    assert_eq!(eng.lines[0].note, None);
}

/// The pedal up ends a legato line whose keys are up: nothing falls back to
/// a note that was let go of under it.
#[test]
fn a_legato_line_ends_when_the_pedal_comes_up_after_its_keys() {
    let mut eng = mono_legato_engine(&[60, 62]);
    eng.cc(64, 127);
    eng.note_on(60, 100);
    render_ms(&mut eng, 200);
    eng.note_off(60);
    eng.cc(64, 0);
    assert_eq!(eng.lines[0].note, None, "the line ended with the pedal");
    assert!(eng.lines[0].order.is_empty());
    eng.note_on(62, 100);
    render_ms(&mut eng, 200);
    assert_eq!(eng.lines[0].note, Some(62));
    eng.note_off(62);
    assert_eq!(eng.lines[0].note, None, "and no note comes back with no key down");
}

/// Two keys played fast and let go of before the second is reached: the line
/// reaches it and ends, with or without the pedal.
#[test]
fn a_note_let_go_of_before_its_reached_doesnt_stay() {
    for pedal in [false, true] {
        let mut eng = mono_legato_engine(&[60, 62]);
        if pedal {
            eng.cc(64, 127);
        }
        eng.note_on(60, 40);
        render_ms(&mut eng, 50);
        eng.note_on(62, 40);
        assert!(matches!(eng.lines[0].state, LegatoState::Pending { .. }));
        eng.note_off(60);
        eng.note_off(62);
        if pedal {
            eng.cc(64, 0);
        }
        render_ms(&mut eng, 300);
        assert_eq!(eng.lines[0].note, None, "pedal {pedal}: nothing is held");
    }
}

/// A pedal that sends every step on its way up damps what it held as one
/// that only sends 0 does: not as it was at the first step past the middle.
#[test]
fn a_pedal_lifted_in_steps_damps_as_one_lifted_at_once() {
    for legato in [false, true] {
        let rings = |lift: &[u8]| {
            let mut eng = mono_legato_engine(&[60, 62]);
            eng.legato_enabled = legato;
            eng.set_own_release(true);
            eng.cc(64, 127);
            eng.note_on(60, 100);
            let sound = Arc::new(crate::engine::cache::SampleData::from_f32(vec![0.5; 480_000], 1, 48_000, 480_000));
            eng.voices.spawn(Voice::new(sound, 60, VoiceKind::SustainLo, 0, 1.0, 48_000));
            render_ms(&mut eng, 200);
            eng.note_off(60);
            lift.iter().for_each(|value| eng.cc(64, *value));
            (0..400)
                .take_while(|_| {
                    render_ms(&mut eng, 10);
                    eng.voices.active_count() > 0
                })
                .count()
        };
        let (at_once, in_steps, half) = (rings(&[0]), rings(&[90, 60, 40, 10, 0]), rings(&[60]));
        let fluttered = rings(&[60, 20, 60, 20, 60, 20, 60, 0]);
        assert!(fluttered + 1 >= at_once, "never less than let go of at once: {fluttered}");
        assert!(half > at_once + 1, "half-way it rings longer: {half} against {at_once}");
        assert!(in_steps.abs_diff(at_once) <= 1, "{in_steps} against {at_once} tens of ms");
    }
}

/// Struck again under the pedal and held, a key is still held when the
/// pedal comes up.
#[test]
fn the_pedal_up_leaves_a_key_struck_again_and_held() {
    let mut eng = mono_legato_engine(&[60, 62]);
    eng.legato_enabled = false;
    eng.cc(64, 127);
    eng.note_on(60, 100);
    eng.note_off(60);
    eng.note_on(60, 100);
    eng.note_on(62, 100);
    eng.note_off(62);
    eng.cc(64, 0);
    assert!(eng.held_notes.contains_key(&60), "its key is down");
    assert!(!eng.held_notes.contains_key(&62), "the other's isn't");
}

/// A note held as legato is turned on, let go of while a melody sounds: it
/// ends, and the melody plays on.
#[test]
fn a_note_from_before_legato_ends_with_its_key() {
    let mut eng = mono_legato_engine(&[48, 72]);
    eng.legato_enabled = false;
    eng.note_on(48, 100);
    let sound = Arc::new(crate::engine::cache::SampleData::from_f32(vec![0.5; 480_000], 1, 48_000, 480_000));
    eng.voices.spawn(Voice::new(sound, 48, VoiceKind::SustainLo, 0, 1.0, 48_000));
    eng.legato_enabled = true;
    eng.note_on(72, 100);
    render_ms(&mut eng, 200);
    assert_eq!(eng.lines[0].note, Some(72));
    let ringing = |eng: &SampleEngine| eng.voices.held_count(48);
    assert!(ringing(&eng) > 0, "it sounds");
    eng.note_off(48);
    assert_eq!(ringing(&eng), 0, "let go of");
    assert_eq!(eng.lines[0].note, Some(72), "the melody plays on");
}

/// Legato turned off under a held note: the note's key-up still ends its
/// line, so the next phrase doesn't slur from it.
#[test]
fn a_line_ends_with_its_key_though_legato_is_off() {
    for pedal in [false, true] {
        let mut eng = mono_legato_engine(&[60, 62]);
        eng.note_on(60, 100);
        render_ms(&mut eng, 200);
        if pedal {
            eng.cc(64, 127);
        }
        eng.legato_enabled = false;
        eng.note_off(60);
        eng.cc(64, 0);
        assert_eq!(eng.lines[0].note, None, "pedal: {pedal}");
    }
}

/// The pedal lifted lets a note fade as long as its key does; the player's
/// own release is taken as it is.
#[test]
fn a_note_fades_the_same_by_key_or_pedal() {
    let mut eng = mono_legato_engine(&[60]);
    let short = eng.release_frames;
    let pack = super::ms_to_frames(eng.patch.spec.performance.sustain_noteoff_ms, 48_000);
    assert!(short < pack);
    assert_eq!(eng.key_up_frames(60, short), pack);
    eng.set_own_release(true);
    assert_eq!(eng.key_up_frames(60, short), short);
}

/// The volume pedal moved between two blocks: the level crosses over.
#[test]
fn a_swept_volume_glides_across_the_block() {
    let mut block = vec![1.0_f32; 256];
    super::glide_level(&mut block, 1.0, 0.2);
    let mut before = 1.0;
    for frame in block.chunks(2) {
        assert!((before - frame[0]).abs() < 0.01 && frame[0] == frame[1], "{before} to {}", frame[0]);
        before = frame[0];
    }
    assert!((before - 0.2).abs() < 1e-4, "there at its end: {before}");
}

/// Pacific-style engine: sustain (`sus` w/ atk+rel links) + destination-
/// rooted interval transitions, `legato_engine { style @Pacific }`.
fn pacific_legato_engine(notes: &[u8]) -> SampleEngine {
    let mut styx = String::from(
        "name \"p\"\n\
             articulations (\n\
               {id sus, label Sus, kind @Sustain, release_artic rel, attack_artic atk}\n\
               {id atk, label Atk, kind @Short}\n\
               {id rel, label Rel, kind @Release}\n\
               {id leg, label Leg, kind @Legato, legato_role transition, directional true}\n\
             )\n\
             legato_engine {\n\
               style @Pacific\n\
               outgoing_fade_ms 115\n\
               destination_fade_ms 500\n\
               release_overlap { fade_ms 1500 }\n\
             }\n\
             zones (\n",
    );
    for &n in notes {
        for artic in ["sus", "atk", "rel"] {
            let _ = writeln!(
                styx,
                "{{file \"{artic}_{n}.wav\", key_min {n}, key_max {n}, root_key {n}, vel_min 0, vel_max 127, articulation \"{artic}\"}}"
            );
        }
        // Destination-rooted transitions: every interval 1..=12, both dirs.
        for dir in ["up", "down"] {
            for iv in 1..=12u8 {
                let _ = writeln!(
                    styx,
                    "{{file \"leg_{dir}{iv}_{n}.wav\", key_min {n}, key_max {n}, root_key {n}, vel_min 0, vel_max 127, articulation \"leg\", direction \"{dir}\", interval {iv}}}"
                );
            }
        }
    }
    styx.push_str(")\n");
    let spec = crate::LibrarySpec::from_styx(&styx).expect("parse pacific styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.zone_paths = (0..patch.spec.zones.len())
        .map(|i| std::path::PathBuf::from(format!("p{i}.wav")))
        .collect();
    let mut eng = SampleEngine::new(patch, 48_000, "", "");
    eng.set_articulation("sus");
    eng
}

#[test]
fn pacific_legato_fires_immediately_and_returns_on_release() {
    let mut eng = pacific_legato_engine(&[60, 62, 64]);
    eng.set_legato_fire_log_enabled(true);

    // Sustains are legato-capable under @Pacific with NO vibrato pair.
    assert!(eng.is_legato_capable_artic("sus"));

    eng.note_on(60, 40);
    assert_eq!(eng.lines[0].note, Some(60));

    // Soft velocity + fast IOI would arm the CSS Overlap-Delay countdown;
    // Pacific must fire IMMEDIATELY — never Pending. (Gaps > the 30 ms
    // auto-divisi chord window so the notes read as a line, not a chord.)
    render_ms(&mut eng, 50);
    eng.note_on(62, 40);
    assert!(
        matches!(eng.lines[0].state, LegatoState::Idle),
        "pacific transition must not arm a delay countdown"
    );
    assert_eq!(eng.lines[0].note, Some(62));

    render_ms(&mut eng, 50);
    eng.note_on(64, 40);
    assert_eq!(eng.lines[0].note, Some(64));

    // Return legato: releasing the sounding note falls back to a held one
    // immediately (also style Pacific → no Pending).
    eng.note_off(64);
    assert!(matches!(eng.lines[0].state, LegatoState::Idle));
    assert_eq!(eng.lines[0].note, Some(62));

    // Fire log: two forward transitions + one return, all reactive.
    let log = eng.legato_fire_log();
    assert_eq!(log.len(), 3, "expected 3 legato fires, got {log:?}");
    assert_eq!((log[0].from_note, log[0].to_note), (60, 62));
    assert_eq!((log[1].from_note, log[1].to_note), (62, 64));
    assert_eq!((log[2].from_note, log[2].to_note), (64, 62));
}

#[test]
fn per_line_mono_legato_is_independent() {
    // Two divisi lines on one engine: each keeps its own mono cursor,
    // and a prefire on line 1 must not disturb line 0's sounding note.
    let mut eng = mono_legato_engine(&[60, 62, 64, 67]);

    eng.note_on_line(0, 60, 40);
    eng.note_on_line(1, 64, 40);
    assert_eq!(eng.lines[0].note, Some(60));
    assert_eq!(eng.lines[1].note, Some(64));

    // Reactive transition on line 0 only. The O+D countdown is armed only
    // for soft velocity + a fast inter-onset gap (real O+D model).
    render_ms(&mut eng, 50);
    eng.note_on_line(0, 62, 40);
    assert!(matches!(eng.lines[0].state, LegatoState::Pending { .. }));
    assert!(matches!(eng.lines[1].state, LegatoState::Idle));

    // Document prefire on line 1 fires immediately, line 0 unaffected.
    eng.legato_prefire_line(1, 67, 100);
    assert_eq!(eng.lines[1].note, Some(67));
    assert!(matches!(eng.lines[0].state, LegatoState::Pending { .. }));

    render_ms(&mut eng, 200);
    assert_eq!(eng.lines[0].note, Some(62));
    assert_eq!(eng.lines[1].note, Some(67));

    // Note-offs on line 1 end only line 1 (release the silent key first
    // so the mono line doesn't fall back to it).
    eng.note_off_line(1, 64);
    eng.note_off_line(1, 67);
    assert_eq!(eng.lines[1].note, None);
    assert_eq!(eng.lines[0].note, Some(62));

    // Exactly one reactive trigger: line 0's overlapping note-on. The
    // prefire and the plain note-offs are not reactive.
    assert_eq!(eng.reactive_legato_fires(), 1);
}

// ── Live auto-divisi gating (StrictLive) ─────────────────────────────────

#[test]
fn live_chord_within_window_fans_out_as_fresh_attacks() {
    let mut eng = mono_legato_engine(&[60, 64, 67]);
    eng.set_legato_fire_log_enabled(true);

    // A triad struck at once: three fresh attacks on three lines, in
    // arrival order — never legato.
    eng.note_on(60, 100);
    eng.note_on(64, 100);
    eng.note_on(67, 100);
    assert_eq!(eng.lines[0].note, Some(60));
    assert_eq!(eng.lines[1].note, Some(64));
    assert_eq!(eng.lines[2].note, Some(67));

    render_ms(&mut eng, 200);
    assert!(eng.legato_fire_log().is_empty(), "a chord must not fire legato transitions");
    assert_eq!(eng.reactive_legato_fires(), 0);
}

#[test]
fn live_stepwise_line_stays_legato_on_one_line() {
    let mut eng = mono_legato_engine(&[60, 62, 64]);
    eng.set_legato_fire_log_enabled(true);

    eng.note_on(60, 100);
    render_ms(&mut eng, 50);
    eng.note_on(62, 100); // whole step ≤ live_legato_interval_max (2)
    render_ms(&mut eng, 200); // countdown elapses (low_latency)
    eng.note_off(60);
    eng.note_on(64, 100);
    render_ms(&mut eng, 200);

    let log = eng.legato_fire_log();
    assert_eq!(log.len(), 2, "both steps transitioned");
    assert!(log.iter().all(|e| e.line == 0), "one mono line throughout");
    assert_eq!(eng.lines[0].note, Some(64));
    assert!(eng.lines[1].note.is_none(), "no divisi for a mono line");
}

#[test]
fn live_wide_leap_takes_a_fresh_line_not_legato() {
    let mut eng = mono_legato_engine(&[60, 69]);
    eng.set_legato_fire_log_enabled(true);

    eng.note_on(60, 100);
    render_ms(&mut eng, 50);
    eng.note_on(69, 100); // major 6th > interval gate
    render_ms(&mut eng, 200);

    assert_eq!(eng.lines[0].note, Some(60), "held note keeps its line");
    assert_eq!(eng.lines[1].note, Some(69), "leap starts a fresh line");
    assert!(eng.legato_fire_log().is_empty(), "wide leaps must not legato in strict live mode");
}

#[test]
fn live_held_top_with_moving_bass_keeps_lines_apart() {
    let mut eng = mono_legato_engine(&[72, 50, 52]);
    eng.set_legato_fire_log_enabled(true);

    eng.note_on(72, 100); // held top → line 0
    render_ms(&mut eng, 50);
    eng.note_on(50, 100); // far below → its own line
    render_ms(&mut eng, 50);
    eng.note_on(52, 100); // whole step from the bass → bass line legato
    render_ms(&mut eng, 200);

    assert_eq!(eng.lines[0].note, Some(72), "top never stolen");
    assert_eq!(eng.lines[1].note, Some(52), "bass moved on its own line");
    let log = eng.legato_fire_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].line, 1);
    assert_eq!(log[0].from_note, 50);
    assert_eq!(log[0].to_note, 52);
}

#[test]
fn zoned_legato_delays_then_fires_directional() {
    // Legato articulation with directional zones (up/down) for two notes.
    // Build with synthetic zone_paths so the patch reads as zoned (is_zoned
    // checks resolved paths; the samples themselves never load in a test).
    let spec = crate::LibrarySpec::from_styx(
        "name \"s\"\n\
             articulations (\n\
               {id Leg, label Leg, kind @Legato}\n\
             )\n\
             zones (\n\
               {file \"u60.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Leg\", direction \"up\"}\n\
               {file \"d60.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Leg\", direction \"down\"}\n\
               {file \"u62.wav\", key_min 62, key_max 62, root_key 62, vel_min 0, vel_max 127, articulation \"Leg\", direction \"up\"}\n\
               {file \"d62.wav\", key_min 62, key_max 62, root_key 62, vel_min 0, vel_max 127, articulation \"Leg\", direction \"down\"}\n\
             )\n",
    )
    .expect("parse styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.zone_paths = (0..patch.spec.zones.len())
        .map(|i| std::path::PathBuf::from(format!("z{i}.wav")))
        .collect();
    let mut eng = SampleEngine::new(patch, 48_000, "", "");
    eng.set_articulation("Leg");
    assert!(eng.legato_enabled, "legato on by default");
    assert_eq!(eng.articulation(), "Leg");
    assert!(
        matches!(
            eng.patch().spec.articulation("Leg").map(|a| a.kind.clone()),
            Some(ArticulationKind::Legato)
        ),
        "Leg parsed as @Legato"
    );
    let u62 = eng.patch().spec.zones[2].clone();
    let d62 = eng.patch().spec.zones[3].clone();

    // First note sounds immediately — no pending legato.
    eng.note_on(60, 40);
    assert!(matches!(eng.lines[0].state, LegatoState::Idle));

    // Second note while the first is held → delayed (the CSS latency):
    // pending, not yet fired. Real O+D is non-zero only for soft velocity
    // (≤64) + a fast inter-onset gap (< ~100 ms), giving the ~77 ms delay.
    render_ms(&mut eng, 50);
    eng.note_on(62, 40);
    assert!(
        matches!(eng.lines[0].state, LegatoState::Pending { .. }),
        "soft+fast legato note should delay (latency), not fire instantly"
    );

    // Render past the (default 100ms) delay → fires; direction up (62 > 60).
    let frames = (eng.sample_rate as usize / 1000) * 200; // 200 ms
    let mut out = vec![0.0f32; frames * 2];
    eng.render(&mut out);
    assert!(matches!(eng.lines[0].state, LegatoState::Idle), "legato fired");
    assert_eq!(eng.play_direction, "up");
    // The up-zone for the target is now selected; the down-zone is not.
    assert!(eng.zone_selected(&u62, 62, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&d62, 62, 100, ZoneTrigger::Attack));
}

#[test]
fn decoded_short_velocity_layers_and_velvol() {
    // Decoded CSS Spiccato (KSP g25wo=0): %g1qri=[1,25,55,108],
    // %bcez1=[-9,-10,-12,-6], ktuur=1 (4 bands). Verifies band selection and
    // the $arhiq intra-layer velocity→volume law against hand-computed values.
    // `apply_short_velvol` gates the $arhiq trim (off for CSS; on here to test
    // the curve).
    let eng = engine_from_styx(
        "name \"s\"\n\
             dynamics { enable_velocity_layers true\n apply_short_velvol true }\n\
             articulations (\n\
               {id Spiccato, label Spicc, kind @Short, dynamics (pp p mf ff),\n\
                vel_thresholds (25 55 108), vel_layer_db (-9 -10 -12 -6)}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Spiccato\"}\n\
             )\n",
    );
    let cases = [
        (10u8, "pp", -5.87f32), // band0: (25-10)*-9/23
        (40, "p", -5.17),       // band1: (55-40)*-10/29
        (80, "mf", -6.46),      // band2: (108-80)*-12/52
        (120, "ff", -2.21),     // top:   (127-120)*-6/19
    ];
    for (vel, want_dyn, db) in cases {
        let (got_dyn, got_db) = eng.short_layer_and_velvol("Spiccato", vel);
        assert_eq!(got_dyn.as_str(), want_dyn, "dynamic for vel {vel}");
        assert!((got_db - db).abs() < 0.05, "velvol for vel {vel}: got {got_db:.2}, want {db:.2}");
    }
    // Gate off → falls back to the even split with no velvol trim.
    let plain = engine_from_styx(
        "name \"s\"\n\
             articulations (\n\
               {id Spiccato, label Spicc, kind @Short, dynamics (pp p mf ff),\n\
                vel_thresholds (25 55 108), vel_layer_db (-9 -10 -12 -6)}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Spiccato\"}\n\
             )\n",
    );
    let (_, db) = plain.short_layer_and_velvol("Spiccato", 40);
    assert_eq!(db, 0.0, "gated off → no velocity-volume trim");
}

#[test]
fn short_velocity_selects_layer_and_cc1_selects_type() {
    // KSP-confirmed CSS short model: VELOCITY selects the recorded dynamic
    // LAYER (via the type's `%g1qri` thresholds, mapped 1:1 onto the recorded
    // dynamics) AND scales volume within the band (`$arhiq`); CC1 selects the
    // short TYPE via `short_note_cc1_map`, never the dynamic.
    let styx = "name \"s\"\n\
             dynamics {\n\
               enable_velocity_layers true\n\
               short_note_cc1_map {\n\
                 0-63   Spiccato\n\
                 64-127 Staccato\n\
               }\n\
             }\n\
             articulations (\n\
               {id Spiccato, label Spicc, kind @Short, dyn_ctrl velocity, dynamics (pp p mf ff),\n\
                vel_thresholds (25 55 108), vel_layer_db (-9 -10 -12 -6)}\n\
               {id Staccato, label Stacc, kind @Short, dyn_ctrl velocity, dynamics (pp mp f fff),\n\
                vel_thresholds (51 83 127), vel_layer_db (-17 -8 -13 0)}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Spiccato\"}\n\
             )\n";
    let eng = engine_from_styx(styx);

    // VELOCITY → LAYER via %g1qri. Staccato (pp mp f fff) thresholds
    // (51 83 127): trailing 127 is the open-top marker → 3 bands
    // [1,50][51,82][83,127]; 4 dynamics > 3 bands → TOP-align (drop the
    // unreachable pp) → mp/f/fff. Matches the reference render's collapsed
    // Staccato ladder (vel 40/80/120 → mp/f/fff, not pp/mp/f).
    for (vel, want) in [(40u8, "mp"), (80, "f"), (120, "fff"), (127, "fff")] {
        let (dynamic, _) = eng.short_layer_and_velvol("Staccato", vel);
        assert_eq!(dynamic.as_str(), want, "Staccato vel {vel} → layer");
    }

    // A trailing terminal 127 is the open-top marker, NOT an extra band:
    // Sfz (mf f fff) thresholds (45 65 127) → 3 bands [1,44]mf [45,64]f
    // [65,127]fff, counts match → 1:1.
    let sfz = engine_from_styx(
        "name \"s\"\n\
             dynamics { enable_velocity_layers true }\n\
             articulations (\n\
               {id Sfz, label Sfz, kind @Short, dyn_ctrl velocity, dynamics (mf f fff),\n\
                vel_thresholds (45 65 127), vel_layer_db (-17 -6 -9 0)}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"Sfz\"}\n\
             )\n",
    );
    for (vel, want) in [(40u8, "mf"), (60, "f"), (80, "fff"), (120, "fff")] {
        let (dynamic, _) = sfz.short_layer_and_velvol("Sfz", vel);
        assert_eq!(dynamic.as_str(), want, "Sfz vel {vel} → layer");
    }

    // CC1 selects the short TYPE (collapse to the CC1=90 type), never dynamic.
    let mut eng = engine_from_styx(styx);
    eng.set_articulation("Spiccato");
    eng.cc(1, 90); // 90 → Staccato via short_note_cc1_map
    assert_eq!(eng.articulation(), "Staccato", "CC1 selects the short TYPE via short_note_cc1_map");
}

// r[verify signal.sampling.articulation.select]
#[test]
fn latched_cc_selector_latches_articulation_live() {
    // `selector uacc`: a CC32 value arriving BEFORE a note-on latches the
    // articulation the following notes play — keyswitch semantics on a CC.
    let styx = "name \"u\"\n\
             selector uacc\n\
             articulations (\n\
               {id Vibsus, label Sustain, kind @Sustain}\n\
               {id Spiccato, label Spiccato, kind @Short}\n\
               {id Stac, label Staccato, kind @Short}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 0, key_max 127, root_key 60, articulation \"Vibsus\"}\n\
               {file \"b.wav\", key_min 0, key_max 127, root_key 60, articulation \"Spiccato\"}\n\
               {file \"c.wav\", key_min 0, key_max 127, root_key 60, articulation \"Stac\"}\n\
             )\n";
    let mut eng = engine_from_styx(styx);
    eng.set_articulation("Vibsus");

    // CC32=42 (Very Short / spiccato) latches Spiccato for the next note.
    eng.cc(32, 42);
    assert_eq!(eng.articulation(), "Spiccato", "CC latch before note-on");
    eng.note_on(60, 100);
    assert_eq!(eng.articulation(), "Spiccato", "note plays the latch");
    eng.note_off(60);

    // Re-latch switches; the latch persists across notes until re-sent.
    eng.cc(32, 40);
    assert_eq!(eng.articulation(), "Stac");
    eng.note_on(62, 100);
    eng.note_off(62);
    eng.note_on(64, 100);
    assert_eq!(eng.articulation(), "Stac", "latch persists across notes");
    eng.note_off(64);

    // Unknown code (a gap in the table) keeps the previous latch.
    eng.cc(32, 99);
    assert_eq!(eng.articulation(), "Stac", "unknown code keeps the latch");

    // Back to Long (1).
    eng.cc(32, 1);
    assert_eq!(eng.articulation(), "Vibsus");

    // No `selector` in the spec → CC32 is inert (defaults untouched).
    let mut plain = engine_from_styx(
        "name \"p\"\n\
             articulations (\n\
               {id Vibsus, label Sustain, kind @Sustain}\n\
               {id Spiccato, label Spiccato, kind @Short}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 0, key_max 127, root_key 60, articulation \"Vibsus\"}\n\
             )\n",
    );
    plain.set_articulation("Vibsus");
    plain.cc(32, 42);
    assert_eq!(plain.articulation(), "Vibsus", "no selector: CC32 inert");
}

#[test]
fn legato_pairs_nonvib_and_vibrato_for_cc2() {
    // CC2 vibrato crossfades a non-vib / vib pair. CSS has them for legato
    // (Leg ↔ NVLeg) as well as sustains — the pair lookup must find both.
    let eng = engine_from_styx(
        "name \"s\"\n\
             dynamics { vibrato_controller CC2 }\n\
             articulations (\n\
               {id NVLeg, label NVLeg, kind @Legato}\n\
               {id Leg, label Leg, kind @Legato}\n\
             )\n\
             zones (\n\
               {file \"a.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, articulation \"NVLeg\"}\n\
             )\n",
    );
    assert_eq!(eng.find_vibrato_pair_id("NVLeg").as_deref(), Some("Leg"));
    assert_eq!(eng.find_vibrato_pair_id("Leg").as_deref(), Some("NVLeg"));
}

#[test]
fn pinned_articulation_selects_by_artic_ignoring_key() {
    // Hats-style pack: multiple articulations on different keys.
    let mut eng = engine_from_styx(
        "name \"h\"\n\
             category \"drum-kit\"\n\
             zones (\n\
               {\n\
                 file \"c.wav\"\n\
                 key_min 42\n\
                 key_max 42\n\
                 root_key 42\n\
                 vel_min 0\n\
                 vel_max 127\n\
                 articulation \"Closed Tip\"\n\
               }\n\
               {\n\
                 file \"o.wav\"\n\
                 key_min 46\n\
                 key_max 46\n\
                 root_key 46\n\
                 vel_min 0\n\
                 vel_max 127\n\
                 articulation \"Open 1\"\n\
               }\n\
             )\n",
    );
    assert!(eng.percussion && !eng.single_attack_key);
    let closed = eng.patch().spec.zones[0].clone();
    let open = eng.patch().spec.zones[1].clone();

    // No pin: multi-key drum is addressed by its native keys.
    assert!(eng.zone_selected(&closed, 42, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&closed, 49, 100, ZoneTrigger::Attack));

    // Pin "Open 1": fires Open on any note, never Closed.
    eng.pin_articulation(Some("open 1".to_string())); // case-insensitive
    assert!(eng.zone_selected(&open, 53, 100, ZoneTrigger::Attack));
    assert!(eng.zone_selected(&open, 99, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&closed, 53, 100, ZoneTrigger::Attack));

    // Per-trigger (per-route) articulation takes precedence over the pin,
    // so one shared engine can serve many routed notes; cleared after.
    eng.trigger_articulation = Some("Closed Tip".to_string());
    assert!(eng.zone_selected(&closed, 49, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(&open, 49, 100, ZoneTrigger::Attack));
    eng.trigger_articulation = None;
    // Falls back to the pin once the transient clears.
    assert!(eng.zone_selected(&open, 49, 100, ZoneTrigger::Attack));

    // note_on_articulated must leave no residual state.
    eng.note_on_articulated(49, 100, Some("Closed Tip"));
    assert!(eng.trigger_articulation.is_none());
}

#[test]
fn choke_group_setter_and_percussion_one_shot() {
    let mut eng = engine_from_styx(
        "name \"h\"\n\
             category \"drum-kit\"\n\
             zones (\n\
               {\n\
                 file \"c.wav\"\n\
                 key_min 42\n\
                 key_max 42\n\
                 root_key 42\n\
                 vel_min 0\n\
                 vel_max 127\n\
                 articulation \"Closed Tip\"\n\
               }\n\
             )\n",
    );
    // Percussion → voices spawn one-shot (Short) and ignore note-off.
    assert!(eng.percussion);
    // Mono choke (hats): group set, no choke_on → every hit chokes.
    assert!(eng.engine_choke_group.is_none());
    eng.set_choke_group(Some("hats"), &[]);
    assert_eq!(eng.engine_choke_group, Some(stable_group_hash("hats")));
    assert!(eng.should_engine_choke(), "mono: any hit chokes");
    eng.set_choke_group(Some(""), &[]); // empty clears
    assert!(eng.engine_choke_group.is_none());
    assert!(!eng.should_engine_choke());

    // Selective choke (cymbals): only the "Choke" articulation chokes;
    // crashes ring and overlap.
    eng.set_choke_group(Some("ride"), &["Choke".to_string()]);
    eng.trigger_articulation = Some("Crash".to_string());
    assert!(!eng.should_engine_choke(), "crash must not choke the ring");
    eng.trigger_articulation = Some("choke".to_string()); // case-insensitive
    assert!(eng.should_engine_choke(), "choke articulation stops the ring");
}

#[test]
fn pitched_sampler_still_gates_on_key() {
    // No drum category → pitched: key range gates, no collapse.
    let eng = engine_from_styx(
        "name \"p\"\n\
             instrument \"piano\"\n\
             zones (\n\
               {\n\
                 file \"p.wav\"\n\
                 key_min 60\n\
                 key_max 72\n\
                 root_key 60\n\
                 vel_min 0\n\
                 vel_max 127\n\
               }\n\
             )\n",
    );
    assert!(!eng.percussion);
    let z = &eng.patch().spec.zones[0];
    assert!(eng.zone_selected(z, 65, 100, ZoneTrigger::Attack));
    assert!(!eng.zone_selected(z, 40, 100, ZoneTrigger::Attack));
}

/// Build a `SampleEngine` from an inline styx spec plus a synthetic sample
/// map (parsed from filenames — no files touched).
fn engine_from_styx_and_paths(styx: &str, paths: Vec<std::path::PathBuf>) -> SampleEngine {
    let spec = crate::LibrarySpec::from_styx(styx).expect("parse styx");
    let mut patch = crate::PlayerPatch::from_spec(spec);
    patch.map = crate::SampleMap::from_paths(paths);
    SampleEngine::new(patch, 48_000, "main", "Main")
}

#[test]
fn pedal_pair_rejects_noise_body_and_release_follows_pedal() {
    // Rhodes-style multi-sample pack: a full-keyboard body (`lacrm`), a
    // directional release (`lacr`, rel/relsl variants), and a pedal-NOISE
    // articulation (`lacrped`) whose only "notes" are the pedal-state
    // index (0 = up, 1 = down).
    let styx = "name \"r\"\n\
             sections ({\n\
               id main\n\
               label m\n\
               note_grid ()\n\
               lowest_note C-1\n\
               highest_note C8\n\
             })\n\
             mics ({\n\
               id Main\n\
               label Main\n\
               kind blended\n\
             })\n\
             articulations (\n\
             {\n\
               id lacr\n\
               label \"lacr\"\n\
               kind @Release\n\
               dynamics (\n\
                 \"100\"\n\
               )\n\
               rr 1\n\
               dyn_ctrl velocity\n\
             } {\n\
               id lacrm\n\
               label \"lacrm\"\n\
               kind @OneShot\n\
               dynamics (\n\
                 \"100\"\n\
               )\n\
               rr 1\n\
               dyn_ctrl velocity\n\
               release_artic lacr\n\
             } {\n\
               id lacrped\n\
               label \"lacrped\"\n\
               kind @OneShot\n\
               dynamics (\n\
                 \"127\"\n\
               )\n\
               rr 1\n\
               dyn_ctrl velocity\n\
             })\n";
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    for n in 21u8..=108 {
        paths.push(format!("RR01 lacrm {n} 100.flac").into());
        paths.push(format!("RR01 lacr {n} 100 rel.flac").into());
        paths.push(format!("RR01 lacr {n} 100 relsl.flac").into());
    }
    // Pedal noise: two fixed samples at the pedal-state index.
    paths.push("RR01_SL01 LACR Ped_0 r03.flac".into());
    paths.push("RR01_SL01 LACR Ped_1 r03.flac".into());
    let eng = engine_from_styx_and_paths(styx, paths);

    // The body spans the keyboard; the pedal noise spans ≤2 notes.
    assert!(eng.artic_note_span("lacrm") >= 80, "body should span the keyboard");
    assert!(eng.artic_note_span("lacrped") <= 2, "pedal noise spans ≤2 notes");

    // find_pedal_pair must NOT mistake pedal noise for a pedal-down body —
    // otherwise every note held under the pedal plays the clunk instead of
    // the instrument tone.
    assert_eq!(eng.find_pedal_pair("lacrm"), None, "noise must never be the body");
}

/// The key-indexed zone lookup picks exactly what the full scan picks —
/// for every key, velocity, round-robin slot and layer filter, over a
/// randomly laid-out zone map (overlapping key and velocity ranges, mixed
/// case labels, release / pedal / CC zones that note-on must skip, keys no
/// zone covers).
#[test]
fn indexed_zone_lookup_matches_the_full_scan() {
    let mut seed = 0x9e37_79b9_u32;
    let mut rnd = |n: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % n
    };
    let pick = |r: u32, xs: &[&'static str]| xs[r as usize % xs.len()];
    let mut text = String::from("name \"idx\"\nzones (\n");
    for i in 0..400 {
        // Mostly single keys on a whole-tone-ish grid (gaps), some spans.
        let lo = (rnd(44) * 2 + 20) as u8;
        let hi = if rnd(4) == 0 {
            lo.saturating_add(rnd(9) as u8).min(127)
        } else {
            lo
        };
        let v0 = (rnd(4) * 32) as u8;
        let v1 = (v0 as u32 + 16 + rnd(48)).min(127) as u8;
        let artic = pick(rnd(3), &["Body", "body", "Other"]);
        let mic = pick(rnd(3), &["Close", "room", ""]);
        let dir = pick(rnd(3), &["", "up", "Down"]);
        let dynamic = pick(rnd(3), &["", "p", "F"]);
        let trig = pick(rnd(8), &["", "", "", "", "release", "pedal-down", "cc", ""]);
        text.push_str(&format!(
            "  {{file \"z{i}.wav\", key_min {lo}, key_max {hi}, root_key {lo}, vel_min {v0}, vel_max {v1}, \
             articulation \"{artic}\", mic \"{mic}\", direction \"{dir}\", dynamic \"{dynamic}\", trigger_mode \"{trig}\"}}\n"
        ));
    }
    text.push_str(")\n");
    let spec = crate::LibrarySpec::from_styx(&text).expect("parse styx");
    let patch = crate::PlayerPatch::from_spec(spec);
    let mut eng = SampleEngine::new(patch, 48_000, "", "");
    let mut checked = 0;
    for solo in [None, Some("ROOM".to_string())] {
        eng.solo_mic = solo;
        for vel in [1u8, 40, 64, 100, 127] {
            eng.last_velocity = vel;
            for note in 0..128u8 {
                for artic in ["body", "OTHER", "Missing"] {
                    for dir in ["", "UP"] {
                        for dynamic in ["", "p"] {
                            for rr in 0..5 {
                                let a = eng.find_layer_zone(artic, dir, dynamic, note, rr);
                                let b = eng.find_layer_zone_scan(artic, dir, dynamic, note, rr);
                                assert_eq!(a, b, "note {note} vel {vel} artic {artic} dir {dir:?} dyn {dynamic:?} rr {rr}");
                                checked += 1;
                            }
                        }
                    }
                }
                // `trigger_zoned`'s selection, attack and release.
                for trigger in [ZoneTrigger::Attack, ZoneTrigger::Release] {
                    for artic in ["", "body"] {
                        eng.articulation = name(artic);
                        for dir in ["", "up"] {
                            eng.play_direction = dir;
                            assert_eq!(
                                eng.zoned_selection(note, vel, trigger, true),
                                eng.zoned_selection(note, vel, trigger, false),
                                "zoned: note {note} vel {vel} {trigger:?} artic {artic:?} dir {dir:?}"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 70_000);
}

/// An articulation's AHDSR with a CC81 release route and a velocity attack
/// route (KONTRA c81bc2111, 980aebf7e): the note's start sets both, and the
/// key-up reads the release route again.
#[test]
fn envelope_time_routes_set_the_attack_and_release() {
    let spec = crate::LibrarySpec::from_styx(
        "name \"r\"\n\
         articulations ( {id Sus, label Sus, kind @Sustain,\n\
           amp_ahdsr {attack_ms 19.307165, sustain 1, release_ms 10000,\n\
             routes ( {stage attack, source velocity, intensity -1}\n\
                      {stage release, cc 81, intensity 1} )}} )\n",
    )
    .expect("parse styx");
    let rate = 48_000;
    let cc81 = std::cell::Cell::new(85u8);
    let cc = |n: u8| if n == 81 { cc81.get() } else { 0 };
    let sources = TimeRouteSources { velocity: 4, cc: &cc };
    let mut env = amp_env_for(&spec, "Sus", "", &VoiceKind::SustainLayer, true, rate, &sources).expect("an AHDSR");
    let s = env.kontakt_settings().expect("Kontakt's AHDSR");
    // velocity 4 at intensity −1: 25 steps; CC81 at 85: 596 ms
    assert_eq!(s.attack, 25);
    assert_eq!(
        s.release,
        kontakt_ahdsr::routed_steps(15_000, 85.0 / 127.0, 1.0, kontakt_ahdsr::RELEASE_KNOB, rate)
    );
    assert!((s.release as f32 / 1.5 - 596.1).abs() < 1.0, "{}", s.release);
    // CC81 down to 20 before the key-up: the release is read again
    cc81.set(20);
    env.reread_release(cc);
    let short = env.kontakt_settings().unwrap().release;
    assert_eq!(
        short,
        kontakt_ahdsr::routed_steps(15_000, 20.0 / 127.0, 1.0, kontakt_ahdsr::RELEASE_KNOB, rate)
    );
    assert!(short < s.release);
}

/// A spec written before time routes (no `routes`) loads and plays its
/// AHDSR's fixed times.
#[test]
fn an_ahdsr_without_routes_keeps_its_times() {
    let spec = crate::LibrarySpec::from_styx(
        "name \"r\"\n\
         articulations ( {id Sus, label Sus, kind @Sustain, amp_ahdsr {attack_ms 20, sustain 1, release_ms 400}} )\n",
    )
    .expect("an old spec parses");
    let cc = |_: u8| 127;
    let sources = TimeRouteSources { velocity: 1, cc: &cc };
    let env = amp_env_for(&spec, "Sus", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    let s = env.kontakt_settings().unwrap();
    assert_eq!((s.attack, s.release), (30, 600));
}

/// `amp_env_law kontakt` runs the articulation's envelope by Kontakt's flex
/// stage law (`kontakt_flex`), its key-up taking the stage after the
/// sustain; without it the fitted segments play as before.
#[test]
fn a_kontakt_flex_law_runs_the_stage_table() {
    let styx = |law: &str| {
        format!(
            "name \"f\"\n\
             articulations ( {{id Sus, label Sus, kind @Sustain, amp_env_hold true, {law}\n\
               amp_env ( {{time_ms 10, level 1, curve 0.5}} {{time_ms 300, level 0.5, curve 0.75}} {{time_ms 20, level 0, curve 0.5}} )}} )\n"
        )
    };
    let cc = |_: u8| 0;
    let sources = TimeRouteSources { velocity: 100, cc: &cc };
    let spec = crate::LibrarySpec::from_styx(&styx("amp_env_law kontakt,")).expect("parse");
    let mut env = amp_env_for(&spec, "Sus", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    let mut want = kontakt_flex::Flex::new(
        kontakt_flex::Table::new(&[(10.0, 1.0, 0.5), (300.0, 0.5, 0.75), (20.0, 0.0, 0.5)], Some(1), None, 48_000).unwrap(),
    );
    for _ in 0..48_000 {
        assert!((env.next(false) - want.tick()).abs() < 1e-6);
    }
    want.release();
    let mut frames = 0;
    while !env.ended() {
        assert!((env.next(true) - want.tick()).abs() < 1e-6);
        frames += 1;
        assert!(frames < 48_000);
    }
    // the release: about 20 ms less the swing the level has left, in steps
    assert!((400..=800).contains(&frames), "{frames}");
    // the fitted law is still the default
    let fitted = crate::LibrarySpec::from_styx(&styx("")).expect("parse");
    let mut old = amp_env_for(&fitted, "Sus", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    let mut fresh = amp_env_for(&spec, "Sus", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    assert!((0..480).any(|_| (old.next(false) - fresh.next(false)).abs() > 1e-6));
}

/// A point route by CC36 whose table is 0 at the controller's value
/// silences the levels it moves: CSSS Violin I's "rel p" release groups
/// (KONTRA d3747195d).
#[test]
fn a_point_route_can_silence_a_flex_envelope() {
    let spec = crate::LibrarySpec::from_styx(
        "name \"p\"\n\
         articulations ( {id Rel, label Rel, kind @Release, amp_env_law kontakt,\n\
           amp_env ( {time_ms 5, level 1, curve 0.5} {time_ms 800, level 0.6, curve 0.5} {time_ms 400, level 0, curve 0.5} ),\n\
           amp_env_points ( {point 1, param level, cc 36, intensity 1, points (1 0 1 0 0)}\n\
                            {point 2, param level, cc 36, intensity 1, points (1 0 1 0 0)} )} )\n",
    )
    .expect("parse");
    let level_at_cc = |v: u8| {
        let cc = move |n: u8| if n == 36 { v } else { 0 };
        let sources = TimeRouteSources { velocity: 100, cc: &cc };
        let mut env = amp_env_for(&spec, "Rel", "", &VoiceKind::Release, false, 48_000, &sources).unwrap();
        (0..4800).map(|_| env.next(false)).fold(0.0f32, f32::max)
    };
    assert!(level_at_cc(127) < 1e-6, "{}", level_at_cc(127));
    assert!(level_at_cc(0) > 0.9);
}

/// An articulation's `interpolation` overrides the patch's for its voices:
/// High reads through the 9-tap sinc, so a DC sample pitched up plays at
/// unity through it (KONTRA 46eab28de: CSSS Violin I probes −21..−48 →
/// −101..−109 dB with the resampler).
#[test]
fn an_articulation_can_play_at_high_quality() {
    use std::sync::Arc;
    let data = Arc::new(crate::engine::cache::SampleData::from_f32(vec![0.5; 4800], 1, 48_000, 4800));
    let run = |interp: Option<resample::Interp>| {
        let mut pool = voice::VoicePool::new();
        pool.set_interp(resample::Interp::KontaktNormal);
        pool.spawn(voice::Voice::with_rate(Arc::clone(&data), 60, VoiceKind::SustainLayer, 1.5, 1.0, 64).with_interp(interp));
        let mut out = vec![0.0f32; 2 * 1000];
        pool.render(&mut out);
        out
    };
    let high = run(Some(resample::Interp::KontaktHigh));
    let normal = run(None);
    // mid-sample, both pass the DC through; the sinc's window differs from
    // the Lagrange's at the start (frames before 0 are silence)
    assert!(
        (high[1000] - normal[1000]).abs() < 0.02 * normal[1000].abs().max(1e-3),
        "{} {}",
        high[1000],
        normal[1000]
    );
    assert!(high[..40].iter().zip(&normal[..40]).any(|(h, n)| (h - n).abs() > 1e-4));
}

/// A script's start offset on a zone that limits it (KONTRA d19bc0220):
/// a DFD zone takes no offset once its S.Mod range is no more than the
/// offset (`(float)range <= offset`), one that allows none takes none, and
/// a zone without a limit takes it whole, formed in f32 and truncated.
#[test]
fn a_zone_ignores_a_script_offset_at_or_past_its_start_range() {
    let engine = engine_from_styx(
        "name \"o\"\n\
         zones (\n\
           {file \"a.wav\", key_min 60, key_max 60, root_key 60, start_mod 24000}\n\
           {file \"b.wav\", key_min 61, key_max 61, root_key 61, start_mod -1}\n\
           {file \"c.wav\", key_min 62, key_max 62, root_key 62}\n\
         )\n",
    );
    let at = |ms: f32| kontakt_offset_frames(ms, 48_000);
    assert_eq!(at(447.0), 21_455);
    assert_eq!(engine.script_offset(0, at(500.0)), 0);
    assert_eq!(engine.script_offset(0, at(444.0)), 21_312);
    assert_eq!(engine.script_offset(1, at(444.0)), 0);
    assert_eq!(engine.script_offset(2, at(500.0)), 24_000);
}

/// A flex envelope beside a Kontakt AHDSR multiplies its control steps,
/// the product ramped one step late (KONTRA 7c3c77980's test): the first
/// step's value holds over the first 32 frames, the next is reached at
/// frame 64; at half intensity the flex pulls the level to `1 − (1 − 0.5)/2`.
#[test]
fn a_flex_envelope_beside_the_ahdsr_multiplies_its_steps() {
    let styx = |beside: &str| {
        format!(
            "name \"b\"\n\
             articulations ( {{id Rel, label Rel, kind @Sustain, amp_env_law kontakt, amp_env_hold true, amp_env_release 2, {beside}\n\
               amp_ahdsr {{attack_ms 0, sustain 1, release_ms 10}},\n\
               amp_env ( {{time_ms 1, level 0.5, curve 0.5}} {{time_ms 4000, level 0.5, curve 0.5}} {{time_ms 10, level 0, curve 0.5}} )}} )\n"
        )
    };
    let cc = |_: u8| 0;
    let sources = TimeRouteSources { velocity: 100, cc: &cc };
    let spec = crate::LibrarySpec::from_styx(&styx("")).expect("parse");
    let mut env = amp_env_for(&spec, "Rel", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    let out: Vec<f32> = (0..32 * 6).map(|_| env.next(false)).collect();
    assert!(out[..33].iter().all(|&g| (g - 0.25).abs() < 1e-6), "{:?}", &out[..34]);
    assert!((out[48] - 0.375).abs() < 1e-6, "{}", out[48]);
    assert!((out[64] - 0.5).abs() < 1e-6, "{}", out[64]);
    let half = crate::LibrarySpec::from_styx(&styx("amp_env_beside 0.5,")).expect("parse");
    let mut env2 = amp_env_for(&half, "Rel", "", &VoiceKind::SustainLayer, true, 48_000, &sources).unwrap();
    let out: Vec<f32> = (0..32 * 6).map(|_| env2.next(false)).collect();
    assert!((out[191] - 0.75).abs() < 1e-6, "{}", out[191]);
    // the key-up ends it within the AHDSR's and the flex's releases
    let mut n = 0;
    while !env.ended() && n < 48_000 {
        env.next(true);
        n += 1;
    }
    assert!(n < 2_000, "{n}");
}

/// A chord of more keys than lines: the key whose line was taken still ends
/// what it sounds when it comes up.
#[test]
fn a_key_whose_line_was_taken_still_lets_go() {
    let mut eng = mono_legato_engine(&[60, 62]);
    for n in 0..MAX_LINES {
        let line = eng.alloc_free_line();
        eng.lines[line].note = Some(60 + n as u8);
        eng.lines[line].last_activity = 1 + n as u64;
    }
    let line = eng.alloc_free_line();
    eng.lines[line].note = Some(90);
    assert_eq!(eng.line_owning(60), None, "the first one's was taken");
    let sound = Arc::new(crate::engine::cache::SampleData::from_f32(vec![0.5; 480_000], 1, 48_000, 480_000));
    eng.voices
        .spawn(Voice::new(sound, 60, VoiceKind::SustainLo, 0, 1.0, 48_000).with_line(line as u8));
    eng.note_off(60);
    render_ms(&mut eng, 3000);
    assert_eq!(eng.voices.active_count(), 0, "its key is up");
}

#[test]
fn velocity_trim_starts_at_the_layer_boundary() {
    let mut zone = test_zone(2);
    zone.vel_min = 96;
    zone.gain_db = -2.0;
    assert_eq!(zone.trigger_gain_db(96), -2.0);
    zone.velocity_trim_db = vec![-3.0, -1.0, 0.5];
    assert_eq!(zone.trigger_gain_db(95), -2.0);
    assert_eq!(zone.trigger_gain_db(96), -5.0);
    assert_eq!(zone.trigger_gain_db(98), -1.5);
    assert_eq!(zone.trigger_gain_db(99), -2.0);
}

/// An overlay is struck softer than its note, on other recordings: a song's
/// hits go through those one after the other, in the library's order for
/// them or without one.
#[test]
fn an_overlays_alternates_take_turns() {
    for order in ["", ", rr_sequence (1 2 3)"] {
        let zone = |dynamic: &str, n: u32| {
            format!(
                "{{file \"{dynamic}{n}.wav\", key_min 60, key_max 60, root_key 60, vel_min 0, vel_max 127, \
                 articulation Over, dynamic {dynamic}, rr_index {n}}}\n"
            )
        };
        let zones: String = ["p", "f"]
            .iter()
            .flat_map(|dynamic| (0..3).map(move |n| zone(dynamic, n)))
            .collect();
        let spec = crate::LibrarySpec::from_styx(&format!(
            "name \"overlay\"\n\
             dynamics {{ enable_velocity_layers true }}\n\
             articulations (\n\
               {{id Long, label Long, kind @Sustain, overlay {{ articulation Over, cc1_scale (50) }}}}\n\
               {{id Over, label Over, kind @Short, dynamics (p f), rr 3, vel_thresholds (64){order}}}\n\
             )\n\
             zones (\n{zones})\n"
        ))
        .expect("parse styx");
        let mut patch = crate::PlayerPatch::from_spec(spec);
        patch.zone_paths = patch.spec.zones.iter().map(|z| std::path::PathBuf::from(&z.file)).collect();
        let mut eng = SampleEngine::new(patch, 48_000, "main", "Main");
        let sound = Arc::new(crate::engine::cache::SampleData::from_f32(vec![0.5; 4_800], 1, 48_000, 4_800));
        for path in &Arc::clone(&eng.patch).zone_paths {
            assert!(eng.insert_decoded_sample(path, Arc::clone(&sound), true));
        }
        eng.articulation = name("Long");
        eng.cc1 = 0;
        eng.last_velocity = 120;
        eng.set_trace_enabled(true);
        let mut turn = ::midi::Turn::first(0);
        for _ in 0..4 {
            eng.in_turn(Some(turn), 60, |eng| eng.spawn_marcato_overlay_unconditional(60, 120));
            turn = turn.next(120).expect("a short run");
        }
        let trace = eng.render_trace();
        let heard: Vec<&str> = trace.spawns_of_note(60).iter().map(|voice| voice.file.as_str()).collect();
        assert_eq!(heard, ["p0.wav", "p1.wav", "p2.wav", "p0.wav"], "order: {order:?}");
    }
}
