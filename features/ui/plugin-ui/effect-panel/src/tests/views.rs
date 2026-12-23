//! Which views an effect has, which one is drawn, and what switching asks
//! for, with two Pros and a face of one effect.

use effect_face::{Held, PackageKind};

use super::small::{self, BENCH, NIGHT, PEDAL};
use crate::view::{self, Change};

#[test]
fn every_pro_is_a_view_by_name_the_effects_own_first() {
    let (library, _) = small::library("views");
    let listed: Vec<_> = view::choices(&library, "tone", &Held::new())
        .into_iter()
        .map(|c| (c.id, c.name, c.kind))
        .collect();
    assert_eq!(
        listed,
        [
            (None, "Pro".to_string(), PackageKind::Pro),
            (Some(NIGHT.to_string()), "Night".to_string(), PackageKind::Pro),
            (Some(PEDAL.to_string()), "Pedal".to_string(), PackageKind::Face),
        ]
    );
}

#[test]
fn a_block_is_drawn_with_the_view_it_saved() {
    let (library, _) = small::library("saved");
    let drawn = |face: Option<&str>| view::shown(&library, "tone", face).expect("a view").face.id().to_string();
    // A person having a Pro of their own changes no block that chose none.
    assert_eq!(drawn(None), BENCH);
    assert_eq!(drawn(Some(NIGHT)), NIGHT);
    assert_eq!(drawn(Some(PEDAL)), PEDAL);
    // One that isn't installed, or is another effect's.
    assert_eq!(drawn(Some("someone.tone.gone")), BENCH);
    assert!(view::is_missing(&library, "tone", Some("someone.tone.gone")));
    assert!(!view::is_missing(&library, "tone", Some(NIGHT)));
    assert!(!view::is_missing(&library, "tone", None));
}

#[test]
fn switching_a_view_changes_the_view_and_no_value() {
    let (library, _) = small::library("switch");
    let held = Held::from([("drive".to_string(), 7.0)]);
    let to = |id: Option<&str>| view::switch(&library, "tone", id, &held);
    assert_eq!(to(Some(NIGHT)), [Change::Face(Some(NIGHT.into()))]);
    assert_eq!(to(Some(PEDAL)), [Change::Face(Some(PEDAL.into()))]);
    assert_eq!(to(None), [Change::Face(None)]);
    assert!(to(Some("someone.tone.gone")).is_empty());
}
