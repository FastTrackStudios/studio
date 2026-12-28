//! Which views an effect has, which one is drawn, and what switching asks
//! for, with two Pros and a face of one effect.

use effect_face::{Held, PackageKind};

use super::small::{self, BENCH, NIGHT, PEDAL};
use crate::view::{self, Change, Looks};

#[test]
fn every_pro_is_a_view_by_name_the_effects_own_first() {
    let (library, _) = small::library("views");
    let listed: Vec<_> = view::choices(&library, &Looks::default(), "tone", &Held::new())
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

fn looks(id: &str) -> Looks {
    Looks([("tone".to_string(), id.to_string())].into())
}

#[test]
fn a_block_that_chose_no_view_opens_with_this_persons_look() {
    let (library, _) = small::library("look");
    let drawn = |looks: &Looks, face: Option<&str>| looks.shown(&library, "tone", face).expect("a view").face.id().to_string();
    let night = looks(NIGHT);
    assert_eq!(drawn(&night, None), NIGHT);
    // A block's own choice stays, the factory's Pro and a face included.
    assert_eq!(drawn(&night, Some(BENCH)), BENCH);
    assert_eq!(drawn(&night, Some(PEDAL)), PEDAL);
    assert_eq!(drawn(&night, Some("someone.tone.gone")), NIGHT);
    // One that isn't installed, or isn't a Pro: the factory's.
    assert_eq!(drawn(&looks("someone.tone.gone"), None), BENCH);
    assert_eq!(drawn(&looks(PEDAL), None), BENCH);
}

#[test]
fn the_factorys_pro_can_be_chosen_by_hand_under_another_look() {
    let (library, _) = small::library("pinned");
    let listed: Vec<_> = view::choices(&library, &looks(NIGHT), "tone", &Held::new())
        .into_iter()
        .map(|c| (c.id, c.name))
        .collect();
    assert_eq!(
        listed,
        [
            (None, "Night".to_string()),
            (Some(BENCH.to_string()), "Pro".to_string()),
            (Some(PEDAL.to_string()), "Pedal".to_string()),
        ]
    );
}

#[test]
fn an_effect_with_a_second_pro_can_be_dressed() {
    let (library, _) = small::library("dressed");
    let dressed = view::dressed(&library);
    assert_eq!(dressed.len(), 1);
    assert_eq!(dressed[0].effect, "tone");
    let pros: Vec<&str> = dressed[0].pros.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(pros, [BENCH, NIGHT], "the factory's first");
}
