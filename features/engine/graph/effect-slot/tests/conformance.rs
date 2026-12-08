//! The processor contract's promises, kept by a slot and by the
//! unavailable node.

mod slot {
    processor_conformance::suite!(|| effect_slot::EffectSlot::new(
        Box::new(effect_slot::Unavailable::default()),
        time::SampleRate::constant(48_000),
        2,
        true,
        0.5
    )
    .1);
}

mod unavailable {
    processor_conformance::suite!(|| effect_slot::Unavailable::new(false, true));
}
