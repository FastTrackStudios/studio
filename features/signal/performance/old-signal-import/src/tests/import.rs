//! The import, run on a trimmed copy of a real old rig folder
//! (`tests/fixtures/rig`: the Worship profile whole, a few songs, two
//! sets renamed, the libraries those name).

use std::collections::BTreeMap;
use std::path::Path;

use crate::{Imported, OldRig, import, merge_cues};
use signal_cues::{Cue, CueSheet};

const CAPTURES: &str = "/home/Signal/captures";

fn fixture() -> OldRig {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rig");
    let mut files = BTreeMap::new();
    for (prefix, sub) in [("", dir.clone()), ("profiles/", dir.join("profiles"))] {
        for entry in std::fs::read_dir(&sub).expect("the fixture").flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_file() && (name.ends_with(".styx") || name == ".default") {
                files.insert(
                    format!("{prefix}{name}"),
                    std::fs::read_to_string(entry.path()).expect("a fixture file"),
                );
            }
        }
    }
    OldRig { files }
}

fn imported() -> Imported {
    import(&fixture(), CAPTURES).expect("the fixture imports")
}

fn block<'a>(imported: &'a Imported, patch: &str, id: &str) -> &'a signal::Block {
    let profile = &imported.profiles[0];
    let patch = profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .find(|p| p.id.0 == patch)
        .unwrap_or_else(|| panic!("patch {patch}"));
    patch
        .chain
        .lanes
        .iter()
        .flat_map(|lane| &lane.blocks)
        .find(|b| b.id == id)
        .unwrap_or_else(|| panic!("block {id} in {}", patch.id.0))
}

#[test]
fn the_worship_profile_keeps_its_stacks_patches_and_switches() {
    let imported = imported();
    let profile = &imported.profiles[0];
    assert_eq!(profile.name, "Worship");
    profile.validate().expect("a valid profile");
    let stacks: Vec<(&str, Vec<&str>)> = profile
        .stacks
        .iter()
        .map(|s| (s.id.0.as_str(), s.patches.iter().map(|p| p.id.0.as_str()).collect()))
        .collect();
    assert_eq!(
        stacks[..5],
        [
            ("clean", vec!["clean", "clean-verb", "clean-dry"]),
            ("crunch", vec!["crunch", "crunch-dotted"]),
            ("drive", vec!["drive", "drive-dotted"]),
            ("lead", vec!["lead", "lead-quarter"]),
            ("ambient", vec!["ambient", "swells"]),
        ]
    );
    // A song's own patches: a stack of their own, ids unique in the profile.
    let washed = profile.stacks.iter().find(|s| s.id.0 == "song-washed").expect("WASHED's stack");
    assert_eq!(washed.name, "♪ WASHED");
    assert!(
        washed
            .patches
            .iter()
            .any(|p| p.id.0 == "washed--dry-chorus-clean" && p.name == "Dry Chorus Clean")
    );
    // Old Signal's bank: four stacks and Tap Tempo under the feet; held,
    // the fifth stack, the time FX, the next song, the boost, the tuner.
    use signal_performance::{StackId, Switch};
    let stack = |id: &str| Switch::Stack(StackId(id.into()));
    let toggle = |name: &str, block: &str| Switch::Toggle {
        name: name.into(),
        patch_block: block.into(),
    };
    assert_eq!(
        profile.switches.main,
        [stack("clean"), stack("crunch"), stack("drive"), stack("lead"), Switch::TapTempo]
    );
    assert_eq!(
        profile.switches.hold,
        [
            stack("ambient"),
            toggle("FX Toggle", "delay"),
            Switch::Song,
            toggle("Boost", "boost"),
            Switch::Tuner
        ]
    );
    assert_eq!(profile.playing.patch.0, "clean");
}

#[test]
fn a_patch_plays_its_core_and_its_own_edits_on_the_new_blocks() {
    let imported = imported();
    // The Core's amp: a capture under its amp's folder.
    let amp = block(&imported, "clean", "amp");
    assert_eq!(amp.kind, signal::BlockKind::Signal("nam".into()));
    assert_eq!(
        amp.state.as_deref(),
        Some("/home/Signal/captures/Deluxe + AC30/CLEAN - Fender Deluxe Reverb 1965 _Hyper Accuracy_.nam")
    );
    assert!(!amp.bypass);
    // Clean Verb's own edits: the gate at -51.98 dB, VERB 2 on, on old
    // algorithm 4 (Cloud), its level -16.3 dB as the wet amount.
    let gate = block(&imported, "clean-verb", "gate");
    assert!((gate.params["threshold"] - -51.975_536).abs() < 1e-3, "{:?}", gate.params);
    let verb2 = block(&imported, "clean-verb", "verb2");
    assert!(!verb2.bypass);
    #[allow(clippy::cast_precision_loss)]
    let cloud = reverb::profiles::PROFILES.iter().position(|p| p.name == "Cloud").expect("Cloud") as f64;
    assert_eq!(verb2.params["profile"], cloud);
    assert!((verb2.params["mix"] - 10f64.powf(-16.305_786 / 20.0)).abs() < 1e-4);
    // The hold row's boost and octaver are there, off; the level is the limiter's.
    assert!(block(&imported, "clean", "boost").bypass);
    assert!(block(&imported, "clean", "pitch").bypass);
    assert_eq!(block(&imported, "clean", "limit").kind, signal::BlockKind::Signal("limiter".into()));
}

fn patch<'a>(imported: &'a Imported, id: &str) -> &'a signal_performance::Patch {
    imported.profiles[0]
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .find(|p| p.id.0 == id)
        .unwrap_or_else(|| panic!("patch {id}"))
}

#[test]
fn a_second_amp_in_parallel_is_two_lanes_summed_at_half() {
    let imported = imported();
    // Clean plays "Deluxe + AC30": the Deluxe and the AC30 side by side.
    let chain = &patch(&imported, "clean").chain;
    let names: Vec<&str> = chain.lanes.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Main", "Amp L", "Amp R", "Post"]);
    let ids = |lane: usize| chain.lanes[lane].blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids(1), ["amp", "cab"]);
    assert_eq!(ids(2), ["amp-r"], "the AC30 capture has its cab in it");
    assert!(
        !ids(0).iter().any(|id| id.starts_with("amp") || id.starts_with("cab")),
        "{:?}",
        ids(0)
    );
    assert!(ids(3).contains(&"limit") && ids(3).contains(&"verb"));
    let main = &chain.lanes[0];
    assert_eq!((main.input.as_slice(), main.to.as_deref()), (&[0, 1][..], Some("Amp L")));
    assert_eq!(main.sends, [signal::LayerSend::to("Amp R", 0.0)]);
    for amp in &chain.lanes[1..3] {
        assert_eq!(amp.to.as_deref(), Some("Post"));
        assert!((amp.gain_db - -6.0206).abs() < 1e-3, "{}", amp.gain_db);
        assert!(amp.input.is_empty());
    }
    assert!(chain.lanes[3].to.is_none() && chain.lanes[3].input.is_empty());
    // The AC30: its capture, its level, its drive knob as the input trim.
    let ac30 = block(&imported, "clean", "amp-r");
    assert!(!ac30.bypass);
    assert_eq!(
        ac30.state.as_deref(),
        Some("/home/Signal/captures/Deluxe + AC30/_65 AC30_6 - The Iconic Cleanish.nam")
    );
    assert!((ac30.params["output_db"] - -1.452_892).abs() < 1e-3, "{:?}", ac30.params);
    assert!((ac30.params["input_db"] - crate::convert::drive_input_db(0.167)).abs() < 1e-3);
    assert!(!imported.report.mentions("Amp R (second amp in parallel)"));
}

#[test]
fn the_same_old_files_always_import_the_same() {
    let (a, b) = (imported(), imported());
    let json = |i: &Imported| serde_json::to_string(&i.profiles).expect("profiles as JSON");
    assert_eq!(json(&a), json(&b));
    assert_eq!(a.presets, b.presets);
    assert_eq!(a.setlists, b.setlists);
    assert_eq!(a.cues, b.cues);
    assert_eq!(a.report, b.report);
}

#[test]
fn a_setlist_keeps_its_songs_in_order_with_their_keys_and_tempos() {
    let imported = imported();
    let recital = imported.setlists.iter().find(|s| s.name == "Recital").expect("the recital");
    assert_eq!(recital.id.0, "recital");
    assert_eq!(
        recital.details.date,
        Some(setlist::Date {
            year: 2026,
            month: 12,
            day: 12
        })
    );
    let titles: Vec<&str> = recital
        .entries
        .iter()
        .map(|e| match &e.piece {
            setlist::Piece::Song { title, .. } => title.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(titles, ["Drive To LA", "Hey!"]);
    let youth = imported
        .setlists
        .iter()
        .find(|s| s.name == "Youth Night 9-24-26")
        .expect("the youth night");
    // WASHED is in E; this set plays it in B, and at 139.
    let setlist::Piece::Song { song, key, tempo, .. } = &youth.entries[1].piece else {
        panic!("a song")
    };
    assert_eq!(song.0, "washed");
    assert_eq!(
        *key,
        Some(song_key::Key {
            root: 11,
            minor: false,
            sharps: false
        })
    );
    assert_eq!(*tempo, None, "139 is the song's own");
    let washed = imported.songs.iter().find(|s| s.id.0 == "washed").expect("the song");
    assert_eq!(
        washed.key,
        Some(song_key::Key {
            root: 4,
            minor: false,
            sharps: false
        })
    );
}

#[test]
fn each_part_cues_the_patch_it_recalls() {
    let imported = imported();
    let washed = imported.cues.cues("WASHED");
    assert_eq!(
        washed[0],
        Cue {
            section: "Verse 1".into(),
            patch: "washed--dry-chorus-clean".into(),
            alternate: None,
        }
    );
    // A repeat with no patch of its own plays the part it repeats.
    let dance = washed.iter().find(|c| c.section == "Dance! (V2)").expect("the repeat");
    assert_eq!(dance.patch, "washed--dry-chorus-clean-l");
    // Every cue plays a patch of the profile.
    let profile = &imported.profiles[0];
    for cue in washed.iter().chain(imported.cues.cues("Drive To LA")) {
        assert!(signal_cues::play(profile, &cue.patch).is_some(), "{cue:?} plays nothing");
    }
}

#[test]
fn block_presets_are_on_the_new_blocks_in_their_units() {
    let imported = imported();
    let kinds: std::collections::BTreeSet<&str> = imported.presets.iter().map(|p| p.kind.as_str()).collect();
    assert_eq!(kinds, ["comp", "delay", "eq", "gate", "modulation", "nam", "reverb"].into());
    let off = imported
        .presets
        .iter()
        .find(|p| p.kind == "comp" && p.name == "Comp Off")
        .expect("Comp Off");
    assert!(off.preset.bypass);
    let glue = imported.presets.iter().find(|p| p.name == "Live Glue").expect("Live Glue");
    assert_eq!((glue.preset.params["threshold"], glue.preset.params["ratio"]), (-22.0, 2.0));
    let mut delays = imported.presets.iter().filter(|p| p.kind == "delay");
    let delay = delays.find(|p| !p.preset.params.is_empty()).expect("a delay");
    for key in ["profile", "time_sync", "link"] {
        assert!(delay.preset.params.contains_key(key), "{key} in {:?}", delay.preset.params);
    }
    // A pedal: its level as a `nam` preset, its capture copied.
    assert!(
        imported
            .presets
            .iter()
            .any(|p| p.kind == "nam" && p.name == "King of Tone · Both Sides")
    );
    assert!(
        imported
            .captures
            .iter()
            .any(|c| c.folder == "King of Tone" && c.file == "King of Tone both sides.nam")
    );
}

#[test]
fn whatever_has_no_equivalent_is_reported_never_dropped() {
    let report = imported().report;
    // The empty Special stack.
    assert!(report.mentions("\"Special\""));
    // Every key binding.
    for keys in ["ctrl+1", "ctrl+arrowright", "ctrl+space", "ctrl+r"] {
        assert!(report.mentions(keys), "{keys}");
    }
    // A part's stack layout, a reverb's ducking, the Cores, the old app's state.
    assert!(report.mentions("part \"Bridge\""));
    assert!(report.mentions("reverb duck"), "{}", report.text());
    assert!(report.mentions("master_trim_db"));
    assert!(report.text().starts_with("# Old Signal import"));
}

#[test]
fn the_pedal_map_presses_the_main_row_and_the_hold_row() {
    let c = imported().controller;
    assert_eq!(c.port, "AIRSTEP");
    assert_eq!(c.pressed(0, &[0x90, 1, 100]), Some((0, false)));
    assert_eq!(c.pressed(0, &[0xB0, 106, 0]), Some((0, true)));
    assert_eq!(c.pressed(0, &[0xB0, 105, 127]), Some((4, false)));
}

#[test]
fn merging_cues_never_clobbers_a_song_set_by_hand() {
    let cue = |section: &str, patch: &str| Cue {
        section: section.into(),
        patch: patch.into(),
        alternate: None,
    };
    let sheet = |songs: &[(&str, Vec<Cue>)]| CueSheet {
        pedal: "AIRSTEP".into(),
        songs: songs.iter().cloned().map(|(t, c)| (t.to_owned(), c)).collect(),
        ..CueSheet::default()
    };
    let by_hand = sheet(&[("Fire", vec![cue("Intro", "clean")])]);
    let imported = sheet(&[("Fire", vec![cue("Intro", "drive")]), ("Hey!", vec![cue("Intro", "crunch")])]);
    let (merged, kept) = merge_cues(&by_hand, None, &imported);
    assert_eq!(merged.cues("Fire"), [cue("Intro", "clean")]);
    assert_eq!(merged.cues("Hey!"), [cue("Intro", "crunch")]);
    assert_eq!(kept, ["Fire"]);
    // What the last import wrote may be replaced by this one's.
    let last = sheet(&[("Fire", vec![cue("Intro", "clean")])]);
    let (merged, kept) = merge_cues(&by_hand, Some(&last), &imported);
    assert_eq!(merged.cues("Fire"), [cue("Intro", "drive")]);
    assert!(kept.is_empty());
    // Run again on its own output: nothing changes.
    assert_eq!(merge_cues(&merged, Some(&imported), &imported).0, merged);
}

#[test]
fn a_time_preset_is_a_module_preset_of_its_delay_and_reverb() {
    let imported = imported();
    let time = |name: &str| {
        imported
            .module_presets
            .iter()
            .find(|p| p.module == "Time" && p.name == name)
            .unwrap_or_else(|| panic!("Time {name}"))
            .preset
            .clone()
    };
    // A Time snapshot plays a Delay and a Reverb module snapshot: both sets of blocks.
    let hall = time("Ambience · Hall");
    let ids: Vec<(&str, bool)> = hall.blocks.iter().map(|b| (b.id.as_str(), b.bypass)).collect();
    assert_eq!(ids, [("delay", true), ("delay2", true), ("verb", false), ("verb2", true)]);
    let dotted = time("Rhythmic · Dotted Eighth");
    let delay = dotted.blocks.iter().find(|b| b.id == "delay").expect("its delay");
    assert!(!delay.bypass);
    assert_eq!(delay.kind, signal::BlockKind::Signal("delay".into()));
    assert_eq!(
        (delay.params["time_sync"], delay.params["div_l"]),
        (1.0, 10.0),
        "a dotted eighth: {:?}",
        delay.params
    );
    // Every module, and the Cores and tones, as module presets too.
    let modules: std::collections::BTreeSet<&str> = imported.module_presets.iter().map(|p| p.module.as_str()).collect();
    for m in ["Time", "Delay", "Reverb", "Amp", "Drive", "Core"] {
        assert!(modules.contains(m), "{m} in {modules:?}");
    }
    // An Amp preset holds its capture.
    let amp = imported.module_presets.iter().find(|p| p.module == "Amp").expect("an amp");
    assert!(
        amp.preset
            .blocks
            .iter()
            .any(|b| b.id == "amp" && b.state.as_deref().is_some_and(|s| s.starts_with(CAPTURES)))
    );
}

/// Old values through `convert::values`, every one counted as edited.
fn convert(kind: &str, params: &[(&str, f32)]) -> (&'static str, std::collections::BTreeMap<String, f64>, crate::Report) {
    let params: std::collections::BTreeMap<String, f32> = params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect();
    let edited: Vec<String> = params.keys().cloned().collect();
    let mut report = crate::Report::default();
    let (kind, values) = crate::convert::values(kind, &params, &edited, &mut report, "test").expect("a new block");
    (kind, values, report)
}

#[test]
fn a_compressors_style_is_the_nearest_new_one() {
    for (old, new) in [(0.0, "Clean"), (1.0, "Smash"), (2.0, "Bus"), (3.0, "Opto")] {
        let (kind, values, report) = convert("compressor", &[("style", old), ("threshold", -20.0)]);
        assert_eq!(kind, "comp");
        #[expect(clippy::cast_possible_truncation, reason = "a style's number")]
        let style = comp::CompressionStyle::from_id(values["style"] as i32);
        assert_eq!(format!("{style:?}"), new);
        assert!(!report.mentions("style"), "{}", report.text());
    }
}

/// An old equaliser's bands were bells; a new one's first two are shelves
/// unless it's said.
#[test]
fn an_equalisers_first_bands_are_bells() {
    let (_, values, _) = convert("eq", &[("b2_freq", 212.0), ("b2_gain", 1.5), ("b2_on", 1.0)]);
    let shape = |band: usize| {
        let id = eq::band_id("type", band);
        assert!(eq::position(&id).is_some(), "{id} is the equaliser's");
        values.get(&id).copied()
    };
    assert_eq!(shape(1), Some(0.0), "a bell");
    assert_eq!(shape(0), None, "not one it set");
}

#[test]
fn a_delays_high_cut_is_its_tone_and_its_duck_sens_its_duck() {
    let tone_hz = |tone: f64| 500.0 * 40f64.powf(tone);
    let (_, values, report) = convert("delay", &[("high_cut", 4_000.0), ("duck_sens", 6.0), ("duck_release", 0.35)]);
    assert!((tone_hz(values["tone"]) - 4_000.0).abs() < 1.0, "{}", values["tone"]);
    assert!((values["duck"] - 6.0 / 18.0).abs() < 1e-9);
    assert!(!report.mentions("high_cut") && !report.mentions("duck_sens"));
    assert!(report.mentions("duck_release"), "no release on the new ducker: reported");
    // Unset, the cut is old's 8 kHz; off, no ducking.
    let (_, values, _) = convert("delay", &[("duck_sens", 0.0)]);
    assert!((tone_hz(values["tone"]) - 8_000.0).abs() < 1.0);
    assert_eq!(values["duck"], 0.0);
}

#[test]
fn a_reverbs_variant_picks_its_profile_and_its_cuts_are_post_eq_cuts() {
    #[allow(clippy::cast_precision_loss)]
    let profile = |name: &str| reverb::profiles::PROFILES.iter().position(|p| p.name == name).expect(name) as f64;
    // Hall (1), variant 1: the Cathedral; Plate (2), variant 2: Modern Plate.
    let (_, values, report) = convert("reverb", &[("algorithm", 1.0), ("variant", 1.0)]);
    assert_eq!(values["profile"], profile("Cathedral"));
    assert!(!report.mentions("variant"));
    let (_, values, _) = convert("reverb", &[("algorithm", 2.0), ("variant", 2.0)]);
    assert_eq!(values["profile"], profile("Modern Plate"));
    // Reflections has a profile of its own now.
    let (_, values, _) = convert("reverb", &[("algorithm", 11.0)]);
    assert_eq!(values["profile"], profile("Reflections"));
    // The cuts: band 1 a low cut, band 2 a high cut; the level kept as it
    // was, under the post EQ's make-up.
    let (_, values, report) = convert(
        "reverb",
        &[("low_cut", 250.0), ("high_cut", 6_000.0), ("level", -20.0), ("duck", 0.25)],
    );
    assert_eq!((values["pshape_1"], values["pfreq_1"]), (3.0, 250.0));
    assert_eq!((values["pshape_2"], values["pfreq_2"]), (4.0, 6_000.0));
    assert!(values["mix"] < 0.1 && values["mix"] > 0.02, "{}", values["mix"]);
    assert!(!report.mentions("low_cut") && !report.mentions("high_cut"));
    assert!(report.mentions("duck"), "the new reverb has no ducker parameter: reported");
    // Open cuts are no bands.
    let (_, values, _) = convert("reverb", &[("low_cut", 20.0), ("high_cut", 20_000.0), ("level", -20.0)]);
    assert!(!values.contains_key("pshape_1") && !values.contains_key("pshape_2"));
    assert!((values["mix"] - 0.1).abs() < 1e-6);
}

#[test]
fn the_profile_carries_old_signals_rig_layout_and_its_slots_name_the_imported_blocks() {
    let imported = imported();
    let profile = &imported.profiles[0];
    let modules: Vec<&str> = profile.layout.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        modules,
        [
            "Input",
            "Drive",
            "Pre-FX",
            "Amp",
            "Dynamics",
            "Motion",
            "Modulation",
            "Time",
            "Master"
        ]
    );
    let slotted: Vec<&str> = profile
        .layout
        .iter()
        .flat_map(|m| &m.slots)
        .flat_map(|s| &s.blocks)
        .map(String::as_str)
        .collect();
    // Every block a patch plays has its slot (the cab is drawn with its amp;
    // the transposer, the dive bomb's, has none in old Signal's grid).
    for block in profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .flat_map(|p| &p.chain.lanes)
        .flat_map(|l| &l.blocks)
    {
        assert!(
            slotted.contains(&block.id.as_str()) || ["cab", "cab-r", "transpose"].contains(&block.id.as_str()),
            "{} has no slot",
            block.id
        );
    }
}

#[test]
fn every_patch_has_old_signals_sixteen_knobs_and_its_saved_positions() {
    let imported = imported();
    let profile = &imported.profiles[0];
    for patch in profile.stacks.iter().flat_map(|s| &s.patches) {
        let names: Vec<&str> = patch.chain.macros.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, signal_performance::macros::NAMES, "{}", patch.name);
        for knob in &patch.chain.macros {
            for target in &knob.targets {
                let lane = patch
                    .chain
                    .lanes
                    .iter()
                    .find(|l| l.name == target.lane)
                    .unwrap_or_else(|| panic!("{} {}: lane {}", patch.name, knob.name, target.lane));
                let block = lane
                    .blocks
                    .iter()
                    .find(|b| b.id == target.block)
                    .unwrap_or_else(|| panic!("{} {}: {}", patch.name, knob.name, target.block));
                assert!(
                    block.params.contains_key(&target.param),
                    "{} {}: {}.{}",
                    patch.name,
                    knob.name,
                    target.block,
                    target.param
                );
            }
        }
    }
    // A saved Output offset turns the knob off its middle.
    let moved = profile
        .stacks
        .iter()
        .flat_map(|s| &s.patches)
        .flat_map(|p| &p.chain.macros)
        .any(|m| m.name == "Output" && (m.value.get() - 0.5).abs() > 1e-6);
    assert!(moved, "some patch keeps its Output where old Signal had it");
}
