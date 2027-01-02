extern crate std;

use alloc::vec;

use super::*;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + b.abs())
}

/// Old Studio's `plugin-processors` specs (`param.rs` tests, `6985ad98f`).
fn specs() -> Vec<Parameter> {
    vec![
        Parameter::new("gain", "Gain", Unit::Decibels, -60.0, 24.0, 0.0),
        Parameter::toggle("on", "On", true),
        Parameter::new("f", "Freq", Unit::Hertz, 20.0, 20_000.0, 1000.0).with_taper(Taper::Logarithmic),
        Parameter::new("t", "Time", Unit::Milliseconds, 1.0, 2000.0, 250.0).with_taper(Taper::Skewed { factor: 0.5 }),
        Parameter::new("m", "Mix", Unit::Percent, 0.0, 1.0, 0.5),
        Parameter::new("q", "Q", Unit::Number { decimals: 2 }, 0.1, 10.0, 0.71),
        Parameter::choice("mode", "Mode", &["Kick", "Snare", "Tom"]),
        Parameter::new("pan", "Pan", Unit::Number { decimals: 2 }, -1.0, 1.0, 0.0)
            .with_taper(Taper::SymmetricalSkewed { factor: 0.5, center: 0.0 }),
        Parameter::new("bands", "Bands", Unit::Number { decimals: 0 }, 1.0, 8.0, 4.0).with_steps(8),
        Parameter::new("ratio", "Ratio", Unit::Ratio, 1.0, 20.0, 4.0),
    ]
}

#[test]
fn every_spec_is_a_valid_description() {
    for spec in specs() {
        assert_eq!(spec.check(), Ok(()), "{}", spec.name);
    }
}

#[test]
fn every_value_prints_text_that_reads_back_as_itself() {
    for spec in specs() {
        for n in 0..=20 {
            let plain = spec.plain(Normalized::new(f64::from(n) / 20.0));
            let text = spec.text(plain);
            let back = spec.parse(&text).unwrap_or_else(|why| panic!("{}: {why}", spec.name));
            // The text is rounded: it reads back as the value it shows.
            assert_eq!(spec.text(back), text, "{} at {plain}", spec.name);
        }
    }
}

#[test]
fn text_is_in_the_units_a_person_reads() {
    let all = specs();
    let [gain, on, freq, time, mix, q, mode, ..] = &all[..] else {
        unreachable!()
    };
    assert_eq!(gain.text(-12.0), "-12.0 dB");
    assert_eq!((on.text(1.0), on.text(0.0)), ("On".into(), "Off".into()));
    assert_eq!((freq.text(5500.0), freq.text(440.0)), ("5.50 kHz".into(), "440.0 Hz".into()));
    assert_eq!(freq.text(999.96), "1.00 kHz", "decided on the printed value");
    assert_eq!(time.text(250.0), "250.0 ms");
    assert_eq!(mix.text(0.5), "50.0 %");
    assert_eq!(q.text(0.707), "0.71");
    assert_eq!(mode.text(1.0), "Snare");
}

#[test]
fn text_is_read_with_or_without_its_unit_in_any_case() {
    let all = specs();
    let [gain, on, freq, _, mix, _, mode, ..] = &all[..] else {
        unreachable!()
    };
    assert_eq!(gain.parse("-6 dB"), Ok(-6.0));
    assert_eq!(gain.parse("-6db"), Ok(-6.0));
    assert_eq!(gain.parse("-6"), Ok(-6.0));
    assert_eq!(freq.parse("2.5 kHz"), Ok(2500.0));
    assert_eq!(freq.parse("440hz"), Ok(440.0));
    assert_eq!(mix.parse("25%"), Ok(0.25));
    assert_eq!(on.parse("TRUE"), Ok(1.0));
    assert_eq!(mode.parse("tom"), Ok(2.0));
    assert_eq!(mode.parse("1"), Ok(1.0));
    assert_eq!(gain.parse("+99 dB"), Ok(24.0), "held in range");
}

#[test]
fn text_that_isnt_a_value_is_refused() {
    let all = specs();
    let [gain, on, ..] = &all[..] else { unreachable!() };
    assert_eq!(
        gain.parse("loud"),
        Err(ParameterError::Unreadable {
            name: "Gain".into(),
            text: "loud".into()
        })
    );
    assert!(on.parse("maybe").is_err());
    assert!(gain.parse("inf").is_err(), "an infinity is no value");
}

#[test]
fn every_position_comes_back_from_its_plain_value() {
    for spec in specs().into_iter().filter(|spec| spec.step_count().is_none()) {
        for n in 0..=100 {
            let position = Normalized::new(f64::from(n) / 100.0);
            let back = spec.normalize(spec.plain(position));
            assert!(close(back.get(), position.get()), "{} at {position:?}: {back:?}", spec.name);
        }
    }
}

#[test]
fn a_logarithmic_range_is_even_in_ratio() {
    let freq = Parameter::new("f", "Freq", Unit::Hertz, 20.0, 20_000.0, 1000.0).with_taper(Taper::Logarithmic);
    // The midpoint is the geometric mean (macromod's `range.rs`).
    assert!(close(freq.plain(Normalized::new(0.5)), (20.0f64 * 20_000.0).sqrt()));
    assert!(close(freq.normalize(200.0).get(), 1.0 / 3.0));
}

#[test]
fn a_logarithmic_range_touching_zero_is_linear() {
    let level = Parameter::new("l", "Level", Unit::Decibels, 0.0, 10.0, 0.0).with_taper(Taper::Logarithmic);
    assert!(close(level.plain(Normalized::new(0.5)), 5.0));
    assert!(close(level.normalize(2.5).get(), 0.25));
}

#[test]
fn a_skew_bends_the_knob_and_a_symmetrical_one_keeps_its_centre_at_half() {
    let time = Parameter::new("t", "Time", Unit::Milliseconds, 0.0, 100.0, 0.0).with_taper(Taper::Skewed { factor: 0.5 });
    assert!(
        close(time.normalize(25.0).get(), 0.5),
        "nice-plug: normalized = proportion ^ factor"
    );
    let pan = Parameter::new("p", "Pan", Unit::Number { decimals: 2 }, -1.0, 1.0, 0.0)
        .with_taper(Taper::SymmetricalSkewed { factor: 0.5, center: 0.0 });
    assert!(close(pan.normalize(0.0).get(), 0.5));
    assert!(close(pan.plain(Normalized::new(0.5)), 0.0));
}

#[test]
fn steps_snap_both_ways_and_choices_and_toggles_are_stepped() {
    let bands = Parameter::new("b", "Bands", Unit::Number { decimals: 0 }, 1.0, 8.0, 4.0).with_steps(8);
    assert_eq!(bands.clamp(3.4), 3.0);
    assert_eq!(bands.plain(Normalized::new(0.5)), 5.0, "7 · 0.5 = 3.5 rounds away from zero");
    assert_eq!(bands.step_count(), Some(8));
    assert_eq!(Parameter::choice("m", "Mode", &["A", "B", "C"]).step_count(), Some(3));
    assert_eq!(Parameter::toggle("t", "On", false).clamp(0.7), 1.0);
    assert_eq!(Parameter::new("g", "Gain", Unit::Decibels, -1.0, 1.0, 0.0).step_count(), None);
}

#[test]
fn nan_is_the_default_and_out_of_range_is_held_in() {
    let gain = Parameter::new("g", "Gain", Unit::Decibels, -60.0, 24.0, -3.0);
    assert_eq!(gain.clamp(f64::NAN), -3.0);
    assert_eq!(gain.normalize(1000.0), Normalized::MAX);
    assert_eq!(Normalized::new(f64::NAN), Normalized::MIN);
    assert_eq!(Normalized::new(-2.0), Normalized::MIN);
    assert!(close(gain.default_position().get(), 57.0 / 84.0));
}

#[test]
fn a_range_with_no_span_is_always_its_one_value() {
    let fixed = Parameter::new("x", "X", Unit::Number { decimals: 1 }, 2.0, 2.0, 2.0);
    assert_eq!((fixed.normalize(5.0), fixed.plain(Normalized::MAX)), (Normalized::MIN, 2.0));
}

#[test]
fn a_bad_description_is_refused_for_its_reason() {
    let ok = Parameter::new("g", "Gain", Unit::Decibels, -60.0, 24.0, 0.0);
    assert_eq!(
        Parameter {
            name: " ".into(),
            ..ok.clone()
        }
        .check(),
        Err(ParameterError::NoName)
    );
    assert_eq!(
        Parameter {
            max: f64::INFINITY,
            ..ok.clone()
        }
        .check(),
        Err(ParameterError::NotARange {
            min: -60.0,
            max: f64::INFINITY
        })
    );
    assert_eq!(
        Parameter {
            default: 30.0,
            ..ok.clone()
        }
        .check(),
        Err(ParameterError::DefaultOutOfRange {
            default: 30.0,
            min: -60.0,
            max: 24.0
        })
    );
    assert_eq!(ok.clone().with_steps(1).check(), Err(ParameterError::TooFewSteps { steps: 1 }));
    assert_eq!(Parameter::choice("m", "Mode", &[]).check(), Err(ParameterError::NoChoices));
    assert_eq!(
        ok.with_taper(Taper::Skewed { factor: 0.0 }).check(),
        Err(ParameterError::BadSkew { factor: 0.0 })
    );
}

#[test]
fn a_stored_position_outside_zero_to_one_is_refused_not_changed() {
    assert_eq!(serde_json::from_str::<Normalized>("0.25").unwrap(), Normalized::new(0.25));
    assert!(serde_json::from_str::<Normalized>("1.5").is_err());
    assert_eq!(Normalized::try_from(-0.1), Err(ParameterError::NotNormalized { value: -0.1 }));
}

#[test]
fn an_address_names_its_holder_and_the_parameter_there() {
    let fader = Address::new(Holder::Track(3), strip::VOLUME);
    let plug_in = Address::new(Holder::Slot(9), 42);
    assert_eq!(
        serde_json::to_string(&fader).unwrap(),
        r#"{"holder":{"track":3},"parameter":"volume"}"#
    );
    assert_eq!(serde_json::to_string(&plug_in).unwrap(), r#"{"holder":{"slot":9},"parameter":42}"#);
    assert_eq!(
        serde_json::from_str::<Address>(r#"{"holder":"master","parameter":"pan"}"#).unwrap(),
        Address::new(Holder::Master, strip::PAN)
    );
}

#[test]
fn a_description_reads_back_as_itself() {
    for spec in specs() {
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<Parameter>(&json).unwrap(), spec);
    }
}

#[test]
fn a_gain_reads_and_prints_in_decibels() {
    let volume = strip::describe(Holder::Track(1), strip::VOLUME).expect("a track has a volume");
    assert_eq!(volume.text(1.0), "0.0 dB");
    assert_eq!(volume.text(0.0), "-inf dB");
    assert!(close(volume.parse("-6 dB").unwrap(), 0.501_187_233_627_272_2));
    assert!(close(volume.parse("+6").unwrap(), 1.995_262_314_968_879_5));
    assert_eq!(volume.parse("-inf dB").unwrap(), 0.0);
    // Held in range: +20 dB is past the most a strip takes.
    assert_eq!(volume.parse("20 dB").unwrap(), strip::MAX_GAIN);
    assert!(volume.parse("loud").is_err());
}

#[test]
fn a_balance_reads_and_prints_by_side() {
    let pan = strip::describe(Holder::Track(1), strip::PAN).expect("a track has a pan");
    assert_eq!(pan.text(0.0), "C");
    assert_eq!(pan.text(-0.3), "30%L");
    assert_eq!(pan.text(1.0), "100%R");
    for text in ["30%L", "30L", "L30", "-0.3"] {
        assert!(close(pan.parse(text).unwrap(), -0.3), "{text}");
    }
    assert_eq!(pan.parse("c").unwrap(), 0.0);
    assert!(close(pan.parse("45%R").unwrap(), 0.45));
}

#[test]
fn every_strip_parameter_is_described_and_round_trips_its_text() {
    let holders = [
        Holder::Track(1),
        Holder::Send(2),
        Holder::Master,
        Holder::Item(3),
        Holder::Take { item: 3, lane: 1 },
    ];
    for holder in holders {
        let listed = strip::list(holder);
        assert_eq!(listed.len(), strip::names(holder).len(), "{holder:?}");
        for parameter in listed {
            parameter.check().unwrap();
            for plain in [parameter.min, parameter.default, parameter.max] {
                let text = parameter.text(plain);
                assert_eq!(
                    parameter.text(parameter.parse(&text).unwrap()),
                    text,
                    "{holder:?} {}",
                    parameter.name
                );
            }
        }
    }
    // Not a strip: nothing listed, nothing described.
    for holder in [Holder::Slot(4), Holder::Project, Holder::Lighting, Holder::Video] {
        assert!(strip::list(holder).is_empty());
        assert_eq!(strip::describe(holder, strip::VOLUME), None);
    }
    // A take has a volume and nothing else; an item a pitch, a track none.
    assert_eq!(strip::describe(Holder::Take { item: 1, lane: 1 }, strip::PAN), None);
    assert!(strip::describe(Holder::Item(1), strip::PITCH).is_some());
    assert_eq!(strip::describe(Holder::Track(1), strip::PITCH), None);
}

#[test]
fn a_macro_knob_is_named_by_its_number() {
    assert_eq!(names::macro_knob(3), ParameterId::name("macro/3"));
    assert_eq!(names::macro_number(&names::macro_knob(8)), Some(8));
    assert_eq!(names::macro_number(&ParameterId::name("macro/9")), None);
    assert_eq!(names::macro_number(&ParameterId::name("macro/0")), None);
    assert_eq!(names::macro_number(&ParameterId::Number(3)), None);
    assert!(names::is_block_parameter(&ParameterId::name("Main|amp.1|gain")));
    assert!(!names::is_block_parameter(&names::macro_knob(1)));
    assert!(!names::is_block_parameter(&ParameterId::name(strip::VOLUME)));
}

#[test]
fn the_new_holders_read_and_write_as_plain_names() {
    for (holder, json) in [
        (Holder::Project, r#""project""#),
        (Holder::Lighting, r#""lighting""#),
        (Holder::Video, r#""video""#),
    ] {
        assert_eq!(serde_json::to_string(&holder).unwrap(), json);
        assert_eq!(serde_json::from_str::<Holder>(json).unwrap(), holder);
    }
}

#[test]
fn what_envelopes_hold_is_over_what_was_set_until_its_let_go() {
    let parameters = alloc::vec![
        Parameter::new("gain", "Gain", Unit::Decibels, -20.0, 20.0, 0.0),
        Parameter::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 1.0),
        Parameter {
            automatable: false,
            ..Parameter::toggle("listen", "Listen", false)
        },
    ];
    let mut automated = Automated::new(parameters);
    let over = |automated: &Automated| {
        let mut values = [3.0, 0.5, 0.0];
        automated.over(&mut values, |_| true);
        values
    };
    assert!(!automated.moved() && !automated.holds());
    automated.hold(0, 0.75);
    automated.hold(2, 1.0);
    automated.hold(9, 1.0);
    automated.hold(1, f64::NAN);
    assert_eq!(over(&automated), [10.0, 0.5, 0.0], "only what takes automation");
    assert!(automated.moved() && !automated.moved(), "said once");
    automated.hold(0, 0.75);
    assert!(!automated.moved(), "where it was");
    let mut values = [3.0, 0.5, 0.0];
    automated.over(&mut values, |next| next[0] < 5.0);
    assert_eq!(values, [3.0, 0.5, over(&automated)[2]], "what doesn't fit alone is passed over");
    automated.release();
    assert!(automated.moved() && !automated.holds());
    assert_eq!(over(&automated), [3.0, 0.5, 0.0]);
}

#[test]
fn a_reading_changes_what_is_said_never_what_is_held() {
    // The EQ's Q: √2 times what its window shows.
    let root = core::f64::consts::SQRT_2;
    let q = Parameter::new("q", "Q", Unit::Number { decimals: 2 }, 0.025 * root, 40.0 * root, 1.0).with_reading(Reading::Times(1.0 / root));
    assert_eq!((q.default, q.text(1.0).as_str()), (1.0, "0.71"));
    assert!(close(q.parse("0.7").unwrap(), 0.7 * root));
    assert!(close(q.shown(q.max), 40.0) && close(q.held(40.0), q.max));
    assert_eq!(q.parse("100").unwrap(), q.max, "held in range by what is held");
    assert!(close(q.read("100").unwrap(), 100.0 * root), "read says what was written");
    // Its place on the knob is the held value's, as it was.
    let bare = Parameter {
        reading: Reading::AsHeld,
        ..q.clone()
    };
    assert_eq!(q.normalize(1.0), bare.normalize(1.0));
    assert_eq!(bare.text(1.0), "1.00");
}

#[test]
fn a_place_between_two_rates_reads_in_hertz() {
    let rate = Parameter::new("rate", "Rate", Unit::Hertz, 0.0, 1.0, 0.5).with_reading(Reading::Between { low: 0.05, high: 20.0 });
    assert_eq!(rate.text(0.5), "1.0 Hz");
    assert!(close(rate.shown(0.0), 0.05) && close(rate.shown(1.0), 20.0));
    assert!(close(rate.held(rate.shown(0.3)), 0.3));
    assert_eq!(rate.parse("0 Hz").unwrap(), 0.0, "below the slowest");
    assert_eq!(rate.parse("20 Hz").unwrap(), 1.0);
}

#[test]
fn the_shown_number_is_the_one_printed() {
    let of = |unit| Parameter::new("a", "A", unit, 0.0, 2.0, 1.0);
    for (unit, plain, shown, called) in [
        (Unit::Percent, 0.35, 35.0, "%"),
        (Unit::Balance, 1.0, 100.0, "% (left below 0, right above)"),
        (Unit::Gain, 1.0, 0.0, "dB"),
        (Unit::Gain, 0.0, SILENCE_DB, "dB"),
        (Unit::Hertz, 2.0, 2.0, "Hz"),
        (Unit::Toggle, 1.0, 1.0, "switch"),
    ] {
        let parameter = of(unit);
        assert!(close(parameter.shown(plain), shown), "{parameter:?}");
        assert!(close(parameter.held(shown), plain), "{parameter:?}");
        assert_eq!(parameter.unit_text(), called);
    }
}

#[test]
fn what_each_does_is_said_once_for_all_numbered_alike() {
    let all = vec![
        Parameter::toggle("gain_2", "Two", false),
        Parameter::toggle("gain_13", "Thirteen", false),
        Parameter::toggle("step_2_1", "Step", false),
        Parameter::toggle("odd_1", "Odd", false),
        Parameter::toggle("new", "New", false),
    ];
    let said = described(all, |id| match id {
        "gain_#" => "How much.",
        "step_#_#" => "How high.",
        "odd_1" => "Its own.",
        _ => "",
    });
    let said: Vec<&str> = said.iter().map(|parameter| &*parameter.about).collect();
    assert_eq!(said, ["How much.", "How much.", "How high.", "Its own.", ""]);
    assert_eq!(unnumbered("split-band"), "split-band");
}

#[test]
fn what_it_does_is_kept_and_an_old_description_still_reads() {
    let told = Parameter::toggle("on", "On", false).with_about("Turns it on.");
    let json = serde_json::to_string(&told).unwrap();
    assert_eq!(serde_json::from_str::<Parameter>(&json).unwrap(), told);
    let bare = serde_json::to_string(&Parameter::toggle("on", "On", false)).unwrap();
    assert!(!bare.contains("about") && !bare.contains("reading"), "{bare}");
}
