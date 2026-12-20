use super::*;

#[test]
fn the_compressor_pro_draws_every_parameter_once() {
    let pro = comp();
    let schema = effect_schemas::comp();
    let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
    let missing: Vec<&str> = schema.ids().filter(|id| !drawn.contains(id)).collect();
    assert!(missing.is_empty(), "not drawn: {missing:?}");
    assert_eq!(drawn.len(), schema.parameters.len());
}

#[test]
fn the_compressor_pros_manifest_checks() {
    let pro = comp();
    let face = effect_face::load(&manifest(&pro), &effect_schemas::comp(), "pro").unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(face.kind(), effect_face::PackageKind::Pro);
    assert!(face.control("comp/threshold").is_some());
}

#[test]
fn every_pro_draws_every_parameter_and_checks() {
    for pro in all() {
        let schema = effect_schemas::all().into_iter().find(|s| s.effect == pro.effect).expect("a schema");
        let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
        let missing: Vec<&str> = schema.ids().filter(|id| !drawn.contains(id)).collect();
        assert!(missing.is_empty(), "{}: not drawn: {missing:?}", pro.effect);
        effect_face::load(&manifest(&pro), &schema, pro.effect).unwrap_or_else(|why| panic!("{why}"));
    }
}

#[test]
fn the_eq_pro_draws_every_parameter_once() {
    let pro = eq();
    let schema = effect_schemas::eq();
    let drawn: Vec<&str> = pro.controls.iter().filter(|c| !c.local).map(ProControl::id).collect();
    let missing: Vec<&str> = schema.ids().filter(|id| !drawn.contains(id)).collect();
    assert!(missing.is_empty(), "not drawn: {missing:?}");
    assert_eq!(drawn.len(), schema.parameters.len());
}

#[test]
fn the_eq_pros_manifest_checks() {
    let pro = eq();
    let face = effect_face::load(&manifest(&pro), &effect_schemas::eq(), "pro").unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(face.kind(), effect_face::PackageKind::Pro);
    // The graph's band 3 writes the contract's band 3, its Q through the √2.
    let q = face.control("eq/b3_q").expect("band 3's Q on the graph");
    assert_eq!(q.writes[0].0, "q_3");
    assert!((q.writes[0].1.to_engine(1.0) - ::eq::Q_SCALE).abs() < 1e-9);
    assert!(face.control("eq/dynthr_24").is_some());
}

#[test]
fn the_eq_graphs_shapes_are_the_contracts_first() {
    let pro = eq();
    let shape = pro.controls.iter().find(|c| c.address == "eq/b1_shape").expect("band 1's shape");
    let (shown, _) = shape.shown.as_ref().expect("in the graph's units");
    let Unit::Choice(names) = &shown.unit else { panic!("a choice") };
    assert_eq!(names.as_slice(), &::eq::SHAPES[..names.len()]);
}

#[test]
fn every_hardware_face_maps_onto_its_engine() {
    let faces = plugin_faces::all();
    for hardware in hardware::HARDWARE {
        let face = faces.iter().find(|f| f.file == hardware.file).unwrap_or_else(|| panic!("no face {}", hardware.file));
        let schema = effect_schemas::all().into_iter().find(|s| s.effect == hardware.effect).expect("a schema");
        let text = hardware::manifest(hardware, face).unwrap_or_else(|why| panic!("{why}"));
        let checked = effect_face::load(&text, &schema, hardware.name).unwrap_or_else(|why| panic!("{why}"));
        // Every row's control is on the face and writes its parameter.
        for (leaf, param, _) in hardware.rows {
            let written = checked.controls().iter().any(|c| c.address.ends_with(&format!("/{leaf}")) && c.writes.iter().any(|(p, _)| p == param));
            assert!(written, "{}: {leaf} writes {param}", hardware.name);
        }
    }
}
