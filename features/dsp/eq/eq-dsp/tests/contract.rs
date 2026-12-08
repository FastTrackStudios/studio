//! The `eq` contract's tables are this engine's own: its band count, the
//! shapes by canonical index, the placements, and the Neve's stepped
//! frequencies.

use eq_dsp::design::slope::FilterShape;
use eq_dsp::hardware::neve_1073::{Neve1073Hpf, Neve1073LowFreq, Neve1073MidFreq};
use eq_dsp::runtime::band::Placement;

#[test]
fn the_contract_counts_the_engines_bands() {
    assert_eq!(eq_dsp::engine::EQ_BANDS, eq::BANDS);
}

#[test]
fn every_shape_the_contract_names_is_the_engines_at_that_index() {
    assert_eq!(eq::SHAPES.len(), 13);
    for index in 0..eq::SHAPES.len() as u32 {
        assert_eq!(FilterShape::from_canonical_index(index).canonical_index(), index);
    }
    // Past the end is a bell, so the contract names them all.
    assert_eq!(FilterShape::from_canonical_index(eq::SHAPES.len() as u32), FilterShape::Bell);
}

#[test]
fn every_placement_the_contract_names_is_the_engines_at_that_index() {
    let engine = [
        Placement::Stereo,
        Placement::Left,
        Placement::Right,
        Placement::Mid,
        Placement::Side,
    ];
    assert_eq!(eq::PLACEMENTS.len(), engine.len());
    for (index, placement) in engine.into_iter().enumerate() {
        assert_eq!(Placement::from_index(index as u32), placement);
    }
}

#[test]
fn the_neves_steps_are_the_contracts() {
    let hpf = [Neve1073Hpf::Hz50, Neve1073Hpf::Hz80, Neve1073Hpf::Hz160, Neve1073Hpf::Hz300].map(|step| step.hz());
    let low = [
        Neve1073LowFreq::Hz35,
        Neve1073LowFreq::Hz60,
        Neve1073LowFreq::Hz110,
        Neve1073LowFreq::Hz220,
    ]
    .map(|step| step.hz());
    let mid = [
        Neve1073MidFreq::Hz360,
        Neve1073MidFreq::Hz700,
        Neve1073MidFreq::Hz1600,
        Neve1073MidFreq::Hz3200,
        Neve1073MidFreq::Hz4800,
        Neve1073MidFreq::Hz7200,
    ]
    .map(|step| step.hz());
    assert_eq!(hpf.map(Option::unwrap).as_slice(), eq::hardware::NEVE_HPF_HZ);
    assert_eq!(low.map(Option::unwrap).as_slice(), eq::hardware::NEVE_LOW_HZ);
    assert_eq!(mid.map(Option::unwrap).as_slice(), eq::hardware::NEVE_MID_HZ);
}
