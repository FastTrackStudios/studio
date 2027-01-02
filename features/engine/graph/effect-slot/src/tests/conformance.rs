//! The processor contract's promises, kept by a slot and by the
//! unavailable node.

mod slot {
    processor_conformance::suite!(|| crate::EffectSlot::new(
        Box::new(crate::Unavailable::default()),
        time::SampleRate::constant(48_000),
        2,
        true,
        0.5
    )
    .1);
}

mod unavailable {
    processor_conformance::suite!(|| crate::Unavailable::new(false, true));
}

mod unavailable_notes {
    processor_conformance::suite!(|| crate::Unavailable::notes());
}

mod front_capsule {
    processor_conformance::suite!(|| crate::FrontCapsule);
}

mod mastering {
    processor_conformance::suite!(|| crate::mastering::MasteringMatch::new(time::SampleRate::constant(48_000)).1);
}
