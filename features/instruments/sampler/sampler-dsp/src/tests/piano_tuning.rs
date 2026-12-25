//! A piano pack whose table says middle C's samples are of the B below.

use crate::LibrarySpec;

fn table(c4: u8) -> LibrarySpec {
    let zone = |name: &str, root: u8| {
        format!("    {{ file \"44.1khz16bit/{name}v3.wav\", key_min 59, key_max 61, root_key {root}, articulation Sus }}\n")
    };
    let styx = format!(
        "name Grand\narticulations (\n    {{ id Sus, label Sustain, kind @Sustain, rr 1 }}\n)\nzones (\n{}{}{})\n",
        zone("C4", c4),
        zone("B3", 59),
        zone("A4", 69)
    );
    LibrarySpec::from_styx(&styx).expect("a table")
}

fn roots(spec: &LibrarySpec) -> Vec<u8> {
    spec.zones.iter().map(|zone| zone.root_key).collect()
}

#[test]
fn middle_c_a_semitone_off_is_mended_and_nothing_else_is_touched() {
    for made in [59, 60] {
        let mut spec = table(made);
        crate::pack::in_tune(&mut spec);
        assert_eq!(roots(&spec), [60, 59, 69], "made with C4 at {made}");
    }
}
