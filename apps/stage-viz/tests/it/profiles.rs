//! The GDTF profiles `lighting-data` carries load, and every fixture Room
//! 138 patches finds one: without them every fixture draws as its
//! category's box.

use stage_viz::Venue;
use stage_viz::gdtf_geometry::GdtfLibrary;

#[test]
fn every_fixture_room_138_patches_draws_from_a_profile() {
    let library = GdtfLibrary::load_dir(&lighting_data::root().join("data/gdtf")).expect("the profiles load");
    // Old Studio's 11 downloaded profiles and its 20 generated ones.
    assert!(library.len() >= 30, "{} profiles", library.len());
    let venue = Venue::load(lighting_data::root().join("data/venues/room138-cbu")).unwrap();
    let (mut found, mut missing) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    for fixture in venue.fixtures.iter().filter(|f| f.patched) {
        let Some(model) = fixture.model.as_deref() else { continue };
        match library.find(fixture.manufacturer.as_deref().unwrap_or(""), model) {
            Some(_) => found.insert(model.to_owned()),
            None => missing.insert(model.to_owned()),
        };
    }
    // The towers' strips, patched cell by cell: no profile names them in
    // old Studio either (its `aliases.json` has no "Strip Section"), so
    // they draw from their category's mesh, as they did there.
    missing.remove("Strip Section");
    assert!(missing.is_empty(), "no profile for {missing:?}");
    assert_eq!(
        found.len(),
        3,
        "the movers, the pars and the blinder rings each find theirs: {found:?}"
    );
}
