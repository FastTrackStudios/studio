use alloc::vec::Vec;

use parameters::{Normalized, ParameterId};

use super::hardware::*;
use super::profiles::{ParamMapping, Profile};
use super::*;

#[test]
fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
    let all = parameters();
    let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
    for p in &all {
        assert_eq!(p.check(), Ok(()), "{:?}", p.id);
    }
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "an id is repeated");
    assert_eq!(count, PARAMETER_COUNT);
    assert_eq!(position(id::MODEL), Some(0));
    assert_eq!(position(id::SSL_TRIM), Some(STAGE_PARAMETERS - 1));
    assert_eq!(position(&band_id(id::BAND_ON, 0)), Some(STAGE_PARAMETERS));
    assert_eq!(position(id::AUTO_RANGE), Some(STAGE_PARAMETERS + BANDS * BAND_PARAMETERS));
    assert_eq!(position(id::PHASE_MODE), Some(STAGE_PARAMETERS + BANDS * BAND_PARAMETERS + 1));
    assert_eq!(position(id::LINEAR_PHASE_RES), Some(STAGE_PARAMETERS + BANDS * BAND_PARAMETERS + 2));
    assert_eq!(position(id::PROPORTIONAL_Q), Some(STAGE_PARAMETERS + BANDS * BAND_PARAMETERS + 3));
    assert_eq!(position(id::PHASE_INVERT), Some(BYPASS_START - 1));
    for band in [0, 9, BANDS - 1] {
        assert_eq!(position(&band_id(id::BAND_BYPASS, band)), Some(bypass_position(band)));
    }
    assert_eq!(position(id::ANALYZER_FREEZE), Some(PARAMETER_COUNT - 1));
    assert_eq!(position("nope"), None);
}

#[test]
fn a_bands_place_is_where_its_parameter_is() {
    for band in [0, 1, 7, BANDS - 1] {
        for field in BAND_IDS {
            assert_eq!(
                band_position(band, field),
                position(&band_id(field, band)),
                "{field} of band {band}"
            );
        }
    }
    assert_eq!(band_position(BANDS, id::BAND_ON), None);
    assert_eq!(band_position(0, "nope"), None);
}

#[test]
fn stages_and_bands_are_named_as_the_plugin_names_them() {
    assert_eq!(stage_id(0, id::OUTPUT), "output_gain");
    assert_eq!(stage_id(1, id::OUTPUT), "s2_output_gain");
    assert_eq!(band_id(id::BAND_FREQ, 0), "freq_1");
    assert_eq!(stage_id(3, &band_id(id::BAND_DYN_KEY, 23)), "s4_dynkey_24");
}

#[test]
fn the_model_is_a_choice_of_every_model_opening_on_the_parametric_engine() {
    let model = &parameters()[0];
    assert_eq!(model.step_count(), Some(MODELS.len() as u32));
    assert_eq!(model.text(model.default), "Default");
    assert_eq!(model.text(5.0), "SSL G");
    assert_eq!(model_index("neve_1073"), Some(2));
    assert_eq!(model_index("nope"), None);
}

#[test]
fn a_new_eq_has_two_flat_shelves_on_and_every_other_band_off() {
    let all = parameters();
    let value = |band: usize, field: &str| all[band_position(band, field).expect("a band parameter")].default;
    assert_eq!(
        (value(0, id::BAND_ON), value(0, id::BAND_SHAPE), value(0, id::BAND_FREQ)),
        (1.0, 1.0, 400.0)
    );
    assert_eq!(
        (value(1, id::BAND_ON), value(1, id::BAND_SHAPE), value(1, id::BAND_FREQ)),
        (1.0, 2.0, 2_500.0)
    );
    let shape = &all[band_position(1, id::BAND_SHAPE).expect("a band parameter")];
    assert_eq!(shape.text(shape.default), "High Shelf");
    for band in 2..BANDS {
        assert_eq!((value(band, id::BAND_ON), value(band, id::BAND_SHAPE)), (0.0, 0.0), "band {band}");
    }
    for band in 0..BANDS {
        assert_eq!(value(band, id::BAND_GAIN), 0.0, "band {band} is flat");
    }
}

#[test]
fn a_bands_gain_knob_travels_skewed_about_zero_as_nice_plugs_does() {
    let gain = &parameters()[band_position(0, id::BAND_GAIN).expect("a band parameter")];
    assert_eq!(gain.normalize(0.0).get(), 0.5);
    // nice-plug's symmetrical skew: 0.5 + ((v − c)/(max − c))^factor / 2 above the centre.
    let n = gain.normalize(6.0).get();
    assert!((n - (0.5 + std_pow(0.2, SKEW_MINUS_0_6) / 2.0)).abs() < 1e-9, "{n}");
    assert!((gain.plain(Normalized::new(n)) - 6.0).abs() < 1e-9);
    assert!((SKEW_MINUS_0_6 - std_pow(2.0, -0.6)).abs() < 1e-15);
}

#[test]
fn each_stepped_controls_labels_name_its_positions() {
    for (hz, labels, off) in [
        (NEVE_HPF_HZ, NEVE_HPF_LABELS, 1),
        (NEVE_LOW_HZ, NEVE_LOW_LABELS, 1),
        (NEVE_MID_HZ, NEVE_MID_LABELS, 1),
        (PULTEC_LOW_HZ, PULTEC_LOW_LABELS, 0),
        (PULTEC_HIGH_BOOST_HZ, PULTEC_HIGH_BOOST_LABELS, 0),
        (PULTEC_HIGH_ATTEN_HZ, PULTEC_HIGH_ATTEN_LABELS, 0),
        (API_LOW_HZ, API_LOW_LABELS, 0),
        (API_MID_HZ, API_MID_LABELS, 0),
        (API_HIGH_HZ, API_HIGH_LABELS, 0),
    ] {
        assert_eq!(hz.len() + off, labels.len(), "{labels:?}");
        assert!(hz.windows(2).all(|pair| pair[0] < pair[1]), "{hz:?} rises");
    }
    assert_eq!(step(API_MID_HZ, 2, 0.0), 1_500.0);
    assert_eq!(step(API_MID_HZ, 99, 1_500.0), 1_500.0);
}

#[test]
fn every_profile_is_named_once_and_its_steps_are_labelled() {
    use profiles::{api_550a, control, neve_1073, pultec, ssl_e, ssl_g};
    let all: [&dyn Profile; 6] = [
        &control::ControlProfile,
        &pultec::PultecProfile,
        &neve_1073::Neve1073Profile,
        &api_550a::Api550aProfile,
        &ssl_e::SslEProfile,
        &ssl_g::SslGProfile,
    ];
    let mut ids: Vec<&str> = all.iter().map(|profile| profile.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all.len());
    for profile in all {
        for control in profile.controls() {
            if let ParamMapping::Stepped { values, labels, .. } = &control.mapping {
                assert_eq!(values.len(), labels.len(), "{} {}", profile.id(), control.id);
            }
        }
    }
}

fn std_pow(base: f64, exponent: f64) -> f64 {
    extern crate std;
    std::primitive::f64::powf(base, exponent)
}
