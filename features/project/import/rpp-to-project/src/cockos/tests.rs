use std::collections::BTreeMap;

use rpp::stock_fx::{ReaComp, ReaEq, ReaVerbate, StockFx};

use super::*;

/// What a new one's state is (REAPER 7.86's own bytes, past its header).
const NEW_COMP: &str =
    "776t3g3wrd4AAIA/ED74PKabxDsK16M8AAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAnNEHMwAAgD8AAAAAzcxMPQAAAAAAAAAAAAAAAAAAgD4AAAAAAAAAAAAAAAA=";
const NEW_VERB: &str = "776t3g3wrd5DAgA/AACAP5eWlj4AAAA/AACAPwAAAAAAAIA/AAAAAA==";

fn bytes(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}

fn converted(fx: impl StockFx) -> (BTreeMap<String, f64>, Option<String>) {
    let plugin = fx.into_fx_plugin();
    let converted = Stock::of(&plugin).expect("one of the three").convert(&plugin).expect("converts");
    (converted.values.into_iter().collect(), converted.near)
}

#[track_caller]
fn near(values: &BTreeMap<String, f64>, expected: &[(&str, f64)]) {
    for (key, value) in expected {
        assert!(
            (values[*key] - value).abs() < 1e-3 * value.abs().max(1.0),
            "{key}: {} for {value}",
            values[*key]
        );
    }
}

#[test]
fn every_value_is_one_of_its_effects_parameters() {
    let check = |parameters: Vec<parameters::Parameter>, values: BTreeMap<String, f64>| {
        for (key, value) in values {
            let id = parameters::ParameterId::name(key.as_str());
            let parameter = parameters
                .iter()
                .find(|parameter| parameter.id == id)
                .unwrap_or_else(|| panic!("{key}"));
            assert_eq!(parameter.clamp(value), value, "{key}");
        }
    };
    check(eq::parameters(), converted(ReaEq::new().bell(0, 1000.0, 6.0, 1.0)).0);
    check(comp::parameters(), converted(ReaComp::new()).0);
    check(
        reverb::parameters(),
        converted(ReaVerbate::new().lowpass_hz(5000.0).highpass_hz(200.0)).0,
    );
}

#[test]
fn each_reaeq_band_becomes_the_shape_it_plays() {
    let (values, said) = converted(
        ReaEq::new()
            .low_shelf(0, 100.0, -3.0, 2.0)
            .bell(1, 300.0, 6.0, 1.0)
            .high_shelf(2, 5000.0, 4.0, 2.0)
            .high_pass(3, 80.0, 2.0)
            .low_pass(4, 9000.0, 2.0),
    );
    // One octave wide is a Q of 1.414, which Studio's scale has at twice.
    near(&values, &[("on_1", 1.0), ("type_1", 1.0), ("freq_1", 100.0), ("gain_1", -3.0)]);
    near(
        &values,
        &[
            ("type_2", 0.0),
            ("freq_2", 300.0),
            ("gain_2", 6.0),
            ("q_2", 2.0 * 1.4142),
            ("slope_2", 2.0),
        ],
    );
    near(
        &values,
        &[
            ("type_3", 2.0),
            ("gain_3", 4.0),
            ("type_4", 3.0),
            ("freq_4", 80.0),
            ("q_4", 2.0 * 0.6667),
            ("type_5", 4.0),
            ("freq_5", 9000.0),
        ],
    );
    near(&values, &[("on_6", 0.0), ("on_24", 0.0), ("output_gain", 0.0)]);
    assert_eq!(said, None, "every setting is carried");
}

#[test]
fn a_reaeq_shelf_is_the_cookbooks() {
    // Its Q in dB: the curve at the corner is half the gain whatever the
    // width, and at 0.9142 octaves and under it's as steep as it goes.
    let q = |octaves| band_shape(0, 2.0, octaves).unwrap().2;
    assert_eq!(q(0.5), q(0.9142));
    assert!(q(0.9142) > q(2.0) && q(2.0) > q(4.0), "wider is gentler");
}

#[test]
fn a_reaeq_state_reaper_plays_flat_is_flat_and_what_cannot_be_carried_stays() {
    let flat = |state: &[u8]| {
        let values: BTreeMap<_, _> = equalizer(state).unwrap().into_iter().collect();
        assert!((1..=24).all(|band| values[&format!("on_{band}")] == 0.0) && values["output_gain"] == 0.0);
    };
    flat(&[]);
    // Three bands said, none there.
    flat(&[0x21, 0, 0, 0, 3, 0, 0, 0, 8, 0, 0, 0]);
    assert!(equalizer(&[0x20, 0, 0, 0, 0, 0, 0, 0]).is_err(), "a version REAPER 7 is silent on");
    let mut two_parallel = vec![0x21, 0, 0, 0, 2, 0, 0, 0];
    for hertz in [200.0_f64, 2000.0] {
        two_parallel.extend([10, 0, 0, 0, 1, 0, 0, 0]);
        for number in [hertz, 1.0, 1.0] {
            two_parallel.extend(number.to_le_bytes());
        }
        two_parallel.push(1);
    }
    assert!(equalizer(&two_parallel).unwrap_err().contains("add up"));
}

#[test]
fn reacomps_settings_become_the_compressors() {
    let (values, said) = converted(
        ReaComp::new()
            .threshold_db(-20.0)
            .ratio(8.0)
            .attack_ms(10.0)
            .release_ms(100.0)
            .pre_comp_ms(5.0)
            .knee(0.5)
            .rms_size(0.0)
            .output_db(3.0),
    );
    near(
        &values,
        &[
            ("threshold", -20.0),
            ("sclevel", 0.0),
            ("ratio", 8.0),
            ("attack", 5.5),
            ("release", 200.0),
            ("lookahead", 5.0),
        ],
    );
    // 12 dB of the old curve's knee.
    near(
        &values,
        &[
            ("knee", 21.0),
            ("rmsmix", 0.0),
            ("makeup", 3.0),
            ("mix", 1.0),
            ("drygain", -60.0),
            ("schp", 20.0),
            ("sclp", 20.0),
            ("style", 0.0),
        ],
    );
    assert_eq!(said, None);
}

#[test]
fn a_threshold_past_the_compressors_moves_its_detector_and_auto_makeup_is_added() {
    let (values, _) = converted(ReaComp::new().threshold_db(-70.0));
    near(&values, &[("threshold", -60.0), ("sclevel", 10.0)]);
    let (values, _) = converted(ReaComp::new().threshold_db(-20.0).ratio(4.0).auto_makeup());
    // Half of the 15 dB a full-scale peak loses.
    near(&values, &[("makeup", 7.5), ("automake", 0.0)]);
}

#[test]
fn a_state_reaper_refuses_is_its_defaults() {
    let mut near = Vec::new();
    let same = |refused: Values, new: Values| {
        assert_eq!(refused.len(), new.len());
        // REAPER's own are 32-bit.
        self::near(
            &refused.into_iter().collect(),
            &new.iter().map(|(key, value)| (key.as_str(), *value)).collect::<Vec<_>>(),
        );
    };
    for refused in [&[][..], &[1; 80]] {
        same(
            compressor(refused, &mut near).unwrap(),
            compressor(&bytes(NEW_COMP), &mut near).unwrap(),
        );
        same(
            reverberation(refused, &mut near).unwrap(),
            reverberation(&bytes(NEW_VERB), &mut near).unwrap(),
        );
    }
    // As the old builder wrote one: its size where REAPER doesn't look.
    let mut plugin = ReaComp::new().threshold_db(-30.0).ratio(10.0).into_fx_plugin();
    let mut header = bytes(&plugin.state_data[0]);
    let size: [u8; 4] = header[64..68].try_into().unwrap();
    header[60..64].copy_from_slice(&size);
    header[64..68].fill(0);
    plugin.raw_block.clear();
    use base64::Engine as _;
    plugin.state_data[0] = base64::engine::general_purpose::STANDARD.encode(header);
    let values: BTreeMap<_, _> = Stock::Compressor
        .convert(&plugin)
        .unwrap_or_else(|why| panic!("{why}"))
        .values
        .into_iter()
        .collect();
    self::near(
        &values,
        &[
            ("threshold", 0.0),
            ("ratio", 4.0),
            ("attack", 1.65),
            ("release", 200.0),
            ("rmsmix", 1.0),
        ],
    );
}

#[test]
fn a_reacomp_hearing_another_input_stays() {
    let mut state = bytes(NEW_COMP);
    state[8 + 8 * 4..][..4].copy_from_slice(&0.002_f32.to_le_bytes());
    assert!(compressor(&state, &mut Vec::new()).is_err());
}

#[test]
fn reaverbates_settings_become_the_reverbs() {
    let (values, said) = converted(
        ReaVerbate::new()
            .wet(1.0)
            .dry(0.0)
            .room_size(0.5)
            .damping(0.7)
            .stereo_width(0.6)
            .initial_delay_ms(30.0),
    );
    near(
        &values,
        &[
            ("profile", 21.0),
            ("mix", 1.0),
            ("wet_gain", -LOUDER_DB),
            ("size", 0.5),
            ("damping", 0.7),
            ("width", 0.6),
            ("predelay", 30.0),
        ],
    );
    assert!(!values.contains_key("pon_1"), "no filter, no band");
    assert_eq!(said, None);
    // The dry is whole but for the least mix the wet needs.
    let (values, _) = converted(ReaVerbate::new().wet(0.5).dry(1.0));
    assert!(values["mix"] < 0.01 && values["wet_gain"] > 35.9, "{values:?}");
    let (values, _) = converted(ReaVerbate::new().wet(0.5).dry(0.25));
    near(&values, &[("mix", 0.75), ("wet_gain", decibels(0.5 / 0.75) - LOUDER_DB)]);
    let (_, said) = converted(ReaVerbate::new().stereo_width(-1.0));
    assert!(said.unwrap().contains("swapped"));
}

#[test]
fn the_reverbs_decay_feeds_back_as_reaverbates() {
    for room in [0.0, 0.2, 0.5, 0.8, 1.0] {
        let (decay, rate) = decay(room);
        let feedback = ((0.7 + 0.28 * room) * (0.7 + 0.29 * decay)).powf(1.0 / rate);
        assert!((feedback - (0.33 + 0.65 * room)).abs() < 1e-6, "{room}: {feedback}");
    }
}

/// The level the reverb's EQ gives back is the one taken off the wet.
#[test]
fn the_filters_makeup_is_the_reverbs_own() {
    use reverb_dsp::post_eq::{PostEq, PostEqBand};
    for (low_cut, high_cut) in [(Some(300.0), None), (None, Some(4000.0)), (Some(150.0), Some(8000.0))] {
        let band = |shape, hertz: Option<f64>| PostEqBand {
            shape,
            freq_hz: hertz.unwrap_or(1000.0),
            q: 1.0,
            on: hertz.is_some(),
            slope_db: 12,
            ..PostEqBand::default()
        };
        let mut bands = [PostEqBand {
            on: false,
            ..PostEqBand::default()
        }; reverb::POST_EQ_BANDS];
        (bands[0], bands[1]) = (band(3, low_cut), band(4, high_cut));
        let mut equalizer = PostEq::new();
        equalizer.design(&bands, 48_000.0);
        assert!((decibels(equalizer.compensation()) - cut_makeup(low_cut, high_cut)).abs() < 1e-6);
    }
}

/// A track with ReaComp on it, as `lines` around it and its switches say.
fn project(bypass: &str, after: &str) -> rpp::ReaperProject {
    let block = Original::of(&ReaComp::new().threshold_db(-18.0).into_fx_plugin(), "", &[])
        .block("")
        .unwrap()
        .join("\n");
    rpp::parse_project_text(&format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n<FXCHAIN\nBYPASS {bypass}\n{block}\nFLOATPOS 0 0 0 0\n{after}WAK 0 0\n>\n>\n>\n"
    ))
    .unwrap()
}

fn block(file: &rpp::ReaperProject) -> (signal::Block, Vec<crate::NotCarried>) {
    let opened = crate::open(file);
    let state = project::ProjectState::default().apply_all(&opened.actions).unwrap();
    let chain = state.effects.chain(effect_chains::Owner::Track(track::TrackId(1))).unwrap();
    (chain.lanes[0].blocks[0].clone(), opened.not_carried)
}

#[test]
fn an_import_plays_reacomp_as_the_compressor_switched_as_it_was() {
    for (switches, bypass, offline) in [("0 0 0", false, false), ("1 0 0", true, false), ("0 1 0", false, true)] {
        let (block, notes) = block(&project(switches, ""));
        assert_eq!(
            (block.kind.processor().to_string().as_str(), block.name.as_str()),
            ("fts:comp", "Studio Compressor")
        );
        assert_eq!(
            (block.bypass, block.unloaded, block.params["threshold"].round()),
            (bypass, offline, -18.0)
        );
        assert!(Original::parse(block.state.as_deref().unwrap()).unwrap().untouched(&block.params));
        assert_eq!(notes, []);
    }
}

#[test]
fn an_automated_one_stays_reapers_and_says_so() {
    let envelope = |name: &str| format!("<PARMENV {name} 0 1 0.5\nACT 1 -1\nPT 0 0.5 0\n>\n");
    let (automated, notes) = block(&project("0 0 0", &envelope("0")));
    assert_eq!(automated.kind.processor().to_string(), "vst:reacomp.vst.dylib");
    assert!(
        notes.iter().any(|note| note.to_string().contains("its parameters are automated")),
        "{notes:?}"
    );
    let (bypassed, _) = block(&project("0 0 0", &envelope("19:bypass")));
    assert_eq!(bypassed.kind.processor().to_string(), "fts:comp", "its bypass is the slot's");
}
