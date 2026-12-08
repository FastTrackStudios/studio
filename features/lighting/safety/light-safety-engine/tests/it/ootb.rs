//! Out of the Black's golden frames (old Studio's show, which the
//! translation reproduces) through the strobe ceiling: before it, one
//! fixture or more flashes faster than 3 Hz in 18 stretches (the recital show, voyager f2941105)
//! (`light-frames`' `safety` test); after it, in none.

use dmx_encode::{PatchTable, VenueFixture};
use light_frames::{CHANNELS, Golden, Kind, Kinds, STROBE_CEILING_HZ, flashing};
use light_safety::SafetyRules;
use light_safety_engine::{SafetyState, clamp_dimmer_bytes};

const HZ: u32 = 40;

fn data() -> std::path::PathBuf {
    lighting_data::root().join("data")
}

/// The venue the golden was recorded in, Room 138: each channel's kind.
fn kinds() -> Kinds {
    let mut library = light_fixture::Library::load_dir(data().join("fixtures"));
    library.load_aliases(data().join("gdtf/aliases.json"));
    let records: Vec<VenueFixture> =
        serde_json::from_str(&std::fs::read_to_string(data().join("venues/room138-cbu/fixtures.json")).unwrap()).unwrap();
    Kinds::of_patch(&PatchTable::from_venue(&records, &library))
}

#[test]
fn out_of_the_black_flashes_no_faster_than_three_hertz_after_the_clamp() {
    let kinds = kinds();
    let mut golden = Golden::read(&data().join("goldens/out-of-the-black.frames.zz"), HZ, &[1]).unwrap();
    let dimmers: Vec<usize> = golden
        .universes
        .iter()
        .enumerate()
        .flat_map(|(slot, universe)| {
            let kinds = &kinds;
            (0..512u16)
                .filter(move |c| kinds.get(*universe, *c) == Kind::Dimmer)
                .map(move |c| slot * CHANNELS + usize::from(c))
        })
        .collect();
    assert!(!dimmers.is_empty());
    let single = |golden: &Golden| merged(&flashing(golden, &kinds, STROBE_CEILING_HZ));
    let before = single(&golden);
    let rules = SafetyRules::default()
        .apply(&light_safety::SafetyAction::SetVenueCeiling {
            hz: light_safety::BROADCAST_MAX_HZ,
        })
        .unwrap();
    let mut state = SafetyState::for_channels(dimmers.len());
    let (mut changed, mut limited) = (0usize, 0u64);
    for frame in &mut golden.frames {
        let was = frame.clone();
        let reading = clamp_dimmer_bytes(frame, &dimmers, &rules, &mut state, 1.0 / HZ as f32);
        limited += u64::from(reading.strobe_limited);
        changed += usize::from(*frame != was);
    }
    let after = single(&golden);
    println!(
        "{} dimmer channels; a fixture over {STROBE_CEILING_HZ} Hz in {before} stretches before, {after} after; \
         {changed} of {} frames changed, {limited} fixture-frames held",
        dimmers.len(),
        golden.frames.len()
    );
    assert_eq!(before, 18, "light-frames' safety test counts 18");
    assert_eq!(after, 0, "{:?}", flashing(&golden, &kinds, STROBE_CEILING_HZ));
    assert!(changed > 0);
}

/// One fixture's stretches over the ceiling, merged in time (within a
/// second of each other), as `light-frames`' safety test counts them.
fn merged(over: &[light_frames::Flashing]) -> usize {
    let mut single: Vec<_> = over.iter().filter(|f| f.channel.is_some()).collect();
    single.sort_by_key(|f| f.from_frame);
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for f in single {
        match spans.last_mut() {
            Some(last) if f.from_frame <= last.1 + 40 => last.1 = last.1.max(f.to_frame),
            _ => spans.push((f.from_frame, f.to_frame)),
        }
    }
    spans.len()
}
