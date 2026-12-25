use std::collections::BTreeMap;

use rpp::stock_fx::{ReaComp, ReaEq, ReaGate, ReaVerbate, StockFx};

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
    let converted = Stock::of(&plugin)
        .expect("one of them")
        .convert(&plugin, &[], &[])
        .expect("converts");
    (converted.values.into_iter().collect(), converted.near)
}

/// What `stock` in `state` plays as.
fn played(stock: Stock, state: &[u8]) -> Result<Values, &'static str> {
    Settings::read(stock, state)?.studio(&stock.parameters(), &mut Vec::new())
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
    check(gate::parameters(), converted(ReaGate::new()).0);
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
        let values: BTreeMap<_, _> = played(Stock::Equalizer, state).unwrap().into_iter().collect();
        assert!((1..=24).all(|band| values[&format!("on_{band}")] == 0.0) && values["output_gain"] == 0.0);
    };
    flat(&[]);
    // Three bands said, none there.
    flat(&[0x21, 0, 0, 0, 3, 0, 0, 0, 8, 0, 0, 0]);
    assert!(
        played(Stock::Equalizer, &[0x20, 0, 0, 0, 0, 0, 0, 0]).is_err(),
        "a version REAPER 7 is silent on"
    );
    let mut two_parallel = vec![0x21, 0, 0, 0, 2, 0, 0, 0];
    for hertz in [200.0_f64, 2000.0] {
        two_parallel.extend([10, 0, 0, 0, 1, 0, 0, 0]);
        for number in [hertz, 1.0, 1.0] {
            two_parallel.extend(number.to_le_bytes());
        }
        two_parallel.push(1);
    }
    assert!(played(Stock::Equalizer, &two_parallel).unwrap_err().contains("add up"));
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
    let same = |stock: Stock, refused: &[u8], new: &str| {
        let [refused, new] = [refused, &bytes(new)].map(|state| played(stock, state).unwrap());
        assert_eq!(refused.len(), new.len());
        // REAPER's own are 32-bit.
        self::near(
            &refused.into_iter().collect(),
            &new.iter().map(|(key, value)| (key.as_str(), *value)).collect::<Vec<_>>(),
        );
    };
    for refused in [&[][..], &[1; 80]] {
        same(Stock::Compressor, refused, NEW_COMP);
        same(Stock::Reverb, refused, NEW_VERB);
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
        .convert(&plugin, &[], &[])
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

/// A new ReaComp whose SignIn is `code`: whether it's keyed, its source, and
/// what isn't followed.
fn hearing(code: f64) -> (bool, f64, Vec<&'static str>) {
    let mut state = bytes(NEW_COMP);
    state[8 + 8 * 4..][..4].copy_from_slice(&((code / 1084.0) as f32).to_le_bytes());
    let settings = Settings::read(Stock::Compressor, &state).unwrap();
    let mut near = Vec::new();
    let values: BTreeMap<_, _> = settings.studio(&comp::parameters(), &mut near).unwrap().into_iter().collect();
    (settings.keyed(), values["scsrc"], near)
}

#[test]
fn a_detector_on_the_aux_input_hears_the_key() {
    assert_eq!(hearing(0.0), (false, 0.0, vec![]));
    assert_eq!(hearing(2.0), (true, 1.0, vec![]));
    let (keyed, source, near) = hearing(1026.0);
    assert!(keyed && source == 1.0 && near[0].contains("both sides of its key"));
    let (keyed, source, near) = hearing(1024.0);
    assert!(!keyed && source == 0.0 && near[0].contains("both sides of its own input"));
}

#[test]
fn reagates_settings_become_the_gates() {
    let gate = || ReaGate::new().threshold_db(-30.0).attack_ms(4.0).release_ms(100.0).hold_ms(20.0);
    let (values, said) = converted(gate());
    near(
        &values,
        &[
            ("style", 0.0),
            ("key", 0.0),
            ("threshold", -30.0),
            ("attack", 2.0),
            ("release", 80.0),
            ("hold", 24.0),
            ("range", 90.0),
            ("hysteresis", 0.0),
        ],
    );
    assert_eq!(said, None);
    // Shut, it plays its dry: with a tenth left, 20.8 dB under open.
    let (values, _) = converted(ReaGate { dry: 0.1, ..gate() });
    near(&values, &[("range", 20.828)]);
    let (_, said) = converted(gate().pre_open_ms(5.0));
    assert!(said.unwrap().contains("pre-open"));
    // A new one is open whatever it hears.
    let new: BTreeMap<_, _> = played(Stock::Gate, &[]).unwrap().into_iter().collect();
    assert_eq!(new["range"], 0.0);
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

/// A track with `fx` on it and `envelopes` on that, as opened: its lanes on
/// the effect (by the parameter's id), and what is said.
fn automated(fx: impl StockFx, envelopes: &str) -> (BTreeMap<String, Vec<curve::Point>>, Vec<String>) {
    let plugin = fx.into_fx_plugin();
    let parameters = Stock::of(&plugin).unwrap().parameters();
    let block = Original::of(&plugin, "", &[]).block("").unwrap().join("\n");
    let file = rpp::parse_project_text(&format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n<FXCHAIN\nBYPASS 0 0 0\n{block}\nFLOATPOS 0 0 0 0\n{envelopes}WAK 0 0\n>\n>\n>\n"
    ))
    .unwrap();
    let opened = crate::open(&file);
    let state = project::ProjectState::default().apply_all(&opened.actions).unwrap();
    let lanes = state
        .automation
        .envelopes()
        .iter()
        .filter_map(|envelope| match automation::Target::from_address(&envelope.target)? {
            automation::Target::Parameter { index, .. } => {
                let name = match &parameters[index as usize].id {
                    parameters::ParameterId::Name(name) => name.to_string(),
                    other => format!("{other:?}"),
                };
                Some((name, envelope.points.clone()))
            }
            _ => None,
        })
        .collect();
    (lanes, opened.not_carried.iter().map(ToString::to_string).collect())
}

/// An envelope on parameter `name` (`0:_Threshold 0 2 1`), its points
/// `(time, value, shape)`.
fn envelope(name: &str, points: &[(f64, f64, u32)]) -> String {
    let points: String = points
        .iter()
        .map(|(at, value, shape)| format!("PT {at} {value} {shape}\n"))
        .collect();
    format!("<PARMENV {name}\nACT 1 -1\n{points}>\n")
}

/// What `points` give parameter `id` of `parameters` at `at`, in its units.
#[track_caller]
fn plays(parameters: &[parameters::Parameter], lanes: &BTreeMap<String, Vec<curve::Point>>, id: &str, at: f64) -> f64 {
    let parameter = parameters
        .iter()
        .find(|parameter| parameter.id == parameters::ParameterId::name(id))
        .unwrap();
    let points = lanes.get(id).unwrap_or_else(|| panic!("no lane for {id}: {:?}", lanes.keys()));
    parameter.plain(parameters::Normalized::new(curve::value_at(points, at).unwrap()))
}

#[test]
fn an_automated_threshold_moves_the_compressors_threshold() {
    let (lanes, said) = automated(
        ReaComp::new().threshold_db(-18.0),
        &envelope("0:_Threshold 0 2 1", &[(0.0, 1.0, 0), (4.0, 0.1, 0)]),
    );
    assert_eq!(lanes.keys().collect::<Vec<_>>(), ["threshold"], "nothing else moves");
    let all = comp::parameters();
    for (at, expected) in [
        (0.0, 0.0),
        (2.0, decibels(0.55)),
        (3.5, decibels(0.2125)),
        (4.0, -20.0),
        (9.0, -20.0),
    ] {
        let value = plays(&all, &lanes, "threshold", at);
        assert!((value - expected).abs() < 0.2, "{at}: {value} for {expected}");
    }
    assert!(lanes["threshold"].len() < 40, "{}", lanes["threshold"].len());
    assert_eq!(said, [""; 0]);
}

#[test]
fn a_reaeq_band_follows_reapers_curves() {
    let (lanes, _) = automated(
        ReaEq::new().bell(0, 1000.0, 6.0, 1.0),
        &[
            envelope("0:_Freq_Band 0 1 0.5", &[(0.0, 0.25, 0), (1.0, 0.5, 0)]),
            envelope("1:_Gain_Band 0 1 0.25", &[(0.0, 0.25, 0), (1.0, 0.5, 0)]),
        ]
        .concat(),
    );
    let all = eq::parameters();
    for (id, at, expected) in [
        ("freq_1", 0.0, 228.3),
        ("freq_1", 1.0, 1160.5),
        ("gain_1", 0.0, 0.0),
        ("gain_1", 1.0, 6.02),
    ] {
        let value = plays(&all, &lanes, id, at);
        assert!((value - expected).abs() < 0.005 * expected.max(1.0), "{id}: {value} for {expected}");
    }
}

#[test]
fn a_square_point_stays_square() {
    let (lanes, _) = automated(
        ReaComp::new(),
        &envelope("0:_Threshold 0 2 1", &[(0.0, 1.0, 1), (1.0, 0.1, 1), (2.0, 1.0, 0)]),
    );
    let shapes: Vec<_> = lanes["threshold"].iter().map(|point| (point.at, point.shape)).collect();
    assert_eq!(
        shapes[..2],
        [(0.0, curve::Shape::Square), (1.0, curve::Shape::Square)],
        "{shapes:?}"
    );
    assert_eq!(shapes.len(), 3);
}

#[test]
fn two_envelopes_on_one_reverb_play_together() {
    let (lanes, said) = automated(
        ReaVerbate::new().wet(0.5).dry(0.5),
        &[
            envelope("0:_Wet 0 1 0.5", &[(0.0, 0.0, 0), (2.0, 1.0, 0)]),
            envelope("1:_Dry 0 1 0.5", &[(1.0, 1.0, 0), (2.0, 0.0, 0)]),
        ]
        .concat(),
    );
    let all = reverb::parameters();
    // Wet alone at the end, its level what a whole wet's is.
    assert!((plays(&all, &lanes, "mix", 2.0) - 1.0).abs() < 0.01);
    assert!((plays(&all, &lanes, "wet_gain", 2.0) + LOUDER_DB).abs() < 0.2);
    assert!(plays(&all, &lanes, "mix", 1.0) < 0.02);
    assert_eq!(said, [""; 0]);
}

#[test]
fn a_swell_of_the_wet_under_a_whole_dry_is_one_of_the_level() {
    let (lanes, _) = automated(
        ReaVerbate::new().dry(1.0),
        &envelope("0:_Wet 0 1 0.5", &[(0.0, 0.1, 0), (2.0, 0.18, 0), (4.0, 0.1, 0)]),
    );
    assert_eq!(lanes.keys().collect::<Vec<_>>(), ["wet_gain"]);
    let level = |at| plays(&reverb::parameters(), &lanes, "wet_gain", at);
    assert!((level(2.0) - level(0.0) - 5.1).abs() < 0.2, "{} then {}", level(0.0), level(2.0));
}

#[test]
fn a_reverbs_filter_going_on_is_the_filter_at_once() {
    // A minute's sweep down from off (20 kHz) to 2 kHz.
    let (lanes, _) = automated(ReaVerbate::new(), &envelope("6:_Lowpass 0 1 1", &[(0.0, 1.0, 0), (60.0, 0.1, 0)]));
    assert!(!lanes.contains_key("pshape_2"), "{:?}", lanes.keys());
    let all = reverb::parameters();
    assert_eq!((plays(&all, &lanes, "pon_2", 0.0), plays(&all, &lanes, "pon_2", 3.0)), (0.0, 1.0));
    assert!(lanes["pon_2"].iter().any(|point| point.shape == curve::Shape::Square));
    assert!((plays(&all, &lanes, "pfreq_2", 60.0) / 2000.0 - 1.0).abs() < 0.01);
}

#[test]
fn a_jump_at_the_first_point_is_from_the_one_before_it() {
    let (lanes, _) = automated(
        ReaComp::new(),
        &envelope("0:_Threshold 0 2 1", &[(1.0, 1.0, 0), (1.0, 0.1, 0), (2.0, 0.1, 0)]),
    );
    let all = comp::parameters();
    assert!(plays(&all, &lanes, "threshold", 0.0).abs() < 0.1);
    assert!((plays(&all, &lanes, "threshold", 1.5) + 20.0).abs() < 0.1);
}

#[test]
fn more_points_than_an_import_takes_leave_the_effect_reapers() {
    let curve = Curve {
        index: 0,
        name: "Threshold".to_owned(),
        envelope: automation::Envelope {
            points: (0..=100_000).map(|n| Point::new(f64::from(n) * 0.01, 0.5)).collect(),
            ..automation::Envelope::new(
                automation::EnvelopeId(1),
                automation::Target::Parameter {
                    slot: effect_chains::BlockId(1),
                    index: 0,
                },
            )
        },
        range: automation::ParameterRange {
            minimum: 0.0,
            maximum: 2.0,
            default: 1.0,
        },
    };
    let why = Stock::Compressor.convert(&ReaComp::new().into_fx_plugin(), &[curve], &[]).err();
    assert!(why.is_some_and(|why| why.contains("more points")));
}

#[test]
fn a_parameter_with_no_counterpart_is_held_and_said() {
    let (lanes, said) = automated(
        ReaComp::new().threshold_db(-18.0),
        &[
            envelope("21:wet 0 1 0.5", &[(0.0, 0.2, 0), (1.0, 1.0, 0)]),
            envelope("4:_Pre_comp 0 1 0", &[(0.0, 0.0, 0), (1.0, 0.02, 0)]),
        ]
        .concat(),
    );
    assert!(lanes.is_empty());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("Pre comp: held where it starts; its wet: left out"), "{said:?}");
    // A ReaEQ with no bands saved plays a new one's, not its gain.
    let (lanes, said) = automated(
        ReaEq::new().bell(0, 1000.0, 6.0, 1.0),
        &envelope("40:_Wet 0 1 0.5", &[(0.0, 0.25, 0)]),
    );
    assert!(lanes.is_empty() && said[0].contains("Wet: left out"), "{said:?}");
    let empty = Settings::read(Stock::Equalizer, &[]).unwrap();
    assert!(!empty.has(0) && !empty.moves(0));
}

#[test]
fn an_envelope_switched_off_leaves_the_setting_and_a_bypass_is_the_slots() {
    let off = envelope("0:_Threshold 0 2 1", &[(0.0, 0.1, 0)]).replace("ACT 1", "ACT 0");
    let file = project("0 0 0", &off);
    let opened = crate::open(&file);
    let state = project::ProjectState::default().apply_all(&opened.actions).unwrap();
    let [envelope] = state.automation.envelopes() else {
        panic!("{:?}", state.automation.envelopes())
    };
    assert!(envelope.bypassed, "there to be switched on");
    let (kept, _) = block(&file);
    assert_eq!(kept.params["threshold"].round(), -18.0, "it plays what it's set to");
    let (bypassed, _) = block(&project("0 0 0", "<PARMENV 19:bypass 0 1 0.5\nACT 1 -1\nPT 0 0.5 0\n>\n"));
    assert_eq!(bypassed.kind.processor().to_string(), "fts:comp");
}

/// A compressor keyed by its aux input on a track of four channels, fed by
/// `receives`.
fn keyed(receives: &str) -> (signal::Block, Vec<crate::NotCarried>) {
    use base64::Engine as _;
    let mut plugin = ReaComp::new().threshold_db(-18.0).into_fx_plugin();
    let engine = base64::engine::general_purpose::STANDARD;
    let mut state = engine.decode(plugin.state_data.concat()).unwrap();
    // SignIn, past the header and the sentinel.
    state[76 + 8 + 8 * 4..][..4].copy_from_slice(&(2.0_f32 / 1084.0).to_le_bytes());
    plugin.raw_block.clear();
    plugin.state_data = vec![engine.encode(state)];
    let block = Original::of(&plugin, "", &[]).block("").unwrap().join("\n");
    let file = rpp::parse_project_text(&format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Bass\nNCHAN 4\n{receives}<FXCHAIN\nBYPASS 0 0 0\n{block}\nFLOATPOS 0 0 0 0\nWAK 0 0\n>\n>\n<TRACK\nNAME Kick\n>\n<TRACK\nNAME Kick 2\n>\n>\n"
    ))
    .unwrap();
    self::block(&file)
}

#[test]
fn a_reacomp_on_its_aux_input_is_keyed_by_what_is_sent_there() {
    let receive = |from: u32| format!("AUXRECV {from} 0 1 0 0 0 0 0 2 -1:U 0 -1 ''\n");
    for receives in [receive(1), receive(1) + &receive(2)] {
        let (block, said) = keyed(&receives);
        assert_eq!(block.key.as_deref(), Some("sidechain:3-4"));
        assert_eq!(block.params["scsrc"], 1.0);
        assert_eq!(said, []);
    }
    let (_, said) = keyed("");
    assert!(
        said.iter()
            .any(|note| note.to_string().contains("nothing is sent to its key input")),
        "{said:?}"
    );
}

#[test]
fn one_of_reapers_that_nothing_plays_is_said() {
    let mut plugin = ReaComp::new().into_fx_plugin();
    (plugin.name, plugin.file) = ("VST: ReaTune (Cockos)".to_owned(), "reatune.vst.dylib".to_owned());
    plugin.header_extra.as_mut().unwrap().tail = "1919251566<5653547265746E7265617475> \"\"".to_owned();
    let block = Original::of(&plugin, "", &[]).block("").unwrap().join("\n");
    let file = rpp::parse_project_text(&format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n<FXCHAIN\nBYPASS 0 0 0\n{block}\nFLOATPOS 0 0 0 0\nWAK 0 0\n>\n>\n>\n"
    ))
    .unwrap();
    let (_, said) = self::block(&file);
    assert!(
        said.iter().any(|note| note.to_string().contains("Studio has none like it")),
        "{said:?}"
    );
}

#[test]
fn an_effect_on_a_take_is_said() {
    let file = rpp::parse_project_text(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Vox\n<ITEM\nPOSITION 0\nLENGTH 1\nNAME lead\n<SOURCE WAVE\nFILE \"lead.wav\"\n>\n<TAKEFX\nSHOW 0\nBYPASS 0 0 0\n<VST \"VST: ReaTune (Cockos)\" reatune.vst.dylib 0 \"\" 1919251566<5653547265746E7265617475> \"\"\n>\nWAK 0 0\n>\n>\n>\n>\n",
    )
    .unwrap();
    let said: Vec<String> = crate::open(&file).not_carried.iter().map(ToString::to_string).collect();
    assert!(
        said.iter().any(|note| note.contains("effects on a take (VST: ReaTune (Cockos))")),
        "{said:?}"
    );
}

#[test]
fn an_effects_wet_is_its_slots_and_whats_after_it_is_read() {
    // As REAPER 7.86 writes one.
    let after = envelope("0:_Threshold 0 2 1", &[(0.0, 1.0, 0), (4.0, 0.1, 0)]);
    let file = project("0 0 0", &format!("SAMPLE_ACCURATE_WETDRY 1\nWET 0.3 1\nMULTIFXLINK 0\n{after}"));
    let (block, said) = block(&file);
    assert_eq!(block.wet, 0.3);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].to_string().contains("only what it changes"), "{said:?}");
    let opened = crate::open(&file);
    let state = project::ProjectState::default().apply_all(&opened.actions).unwrap();
    assert_eq!(state.automation.envelopes().len(), 1, "its envelope, after the line");
}
