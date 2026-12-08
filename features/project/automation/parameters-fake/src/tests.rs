use parameters::{Address, Catalogue, Holder, Parameter, ParameterId, Resolution, Taper, Unit, Unresolved, names, strip};

use super::FakeCatalogue;

/// A filter block: a named built-in, and a hosted plug-in's numbered ids.
fn filter() -> Vec<Parameter> {
    vec![
        Parameter::new("cutoff", "Cutoff", Unit::Hertz, 20.0, 20_000.0, 1000.0).with_taper(Taper::Logarithmic),
        Parameter::new(7, "Resonance", Unit::Percent, 0.0, 1.0, 0.2),
    ]
}

fn made() -> FakeCatalogue {
    let catalogue = FakeCatalogue::new();
    catalogue.hold(Holder::Slot(10), filter());
    catalogue.hold(
        Holder::Lighting,
        vec![Parameter::choice("busk/1/effect", "Effect", &["Off", "Chase", "Pulse"])],
    );
    catalogue
}

parameters_conformance::suite!(
    made,
    &[
        Holder::Track(1),
        Holder::Send(2),
        Holder::Master,
        Holder::Item(3),
        Holder::Take { item: 3, lane: 1 },
        Holder::Slot(10),
        Holder::Lighting
    ]
);

#[test]
fn a_replaced_processor_leaves_its_addresses_unresolved_until_it_returns() {
    let catalogue = made();
    let cutoff = Address::new(Holder::Slot(10), "cutoff");
    let saved = catalogue.describe(cutoff.clone()).expect("the filter is there");
    // Replaced by a processor without a cutoff.
    catalogue.hold(
        Holder::Slot(10),
        vec![Parameter::new("drive", "Drive", Unit::Decibels, 0.0, 24.0, 0.0)],
    );
    assert_eq!(
        Resolution::of(&catalogue, &cutoff, Some(&saved)),
        Resolution::Unresolved {
            why: Unresolved::NoParameter,
            last_name: Some("Cutoff".into()),
            last_unit: Some(Unit::Hertz)
        }
    );
    catalogue.release(Holder::Slot(10));
    assert_eq!(catalogue.describe(cutoff.clone()), Err(Unresolved::NoHolder));
    // The filter comes back: the same address resolves again.
    catalogue.hold(Holder::Slot(10), filter());
    assert_eq!(Resolution::of(&catalogue, &cutoff, None), Resolution::Resolved(saved));
}

#[test]
fn a_strip_answers_by_name_and_never_by_number() {
    let catalogue = FakeCatalogue::new();
    assert!(catalogue.describe(Address::new(Holder::Track(1), strip::PAN)).is_ok());
    assert_eq!(catalogue.describe(Address::new(Holder::Track(1), 0)), Err(Unresolved::NoParameter));
    assert_eq!(
        catalogue.describe(Address::new(Holder::Track(1), ParameterId::name("cutoff"))),
        Err(Unresolved::NoParameter)
    );
    assert_eq!(
        catalogue.describe(Address::new(Holder::Slot(4), names::macro_knob(1))),
        Err(Unresolved::NoHolder)
    );
}
