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
