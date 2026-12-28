//! What the video monitor, mixer and stale-print button need from the
//! item list. A return to either side of a step uses the same list again.
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

use item::{ItemId, Items};
use project::prints;
use track::TrackId;

#[derive(Clone, Default)]
pub(super) struct Recent(Rc<RefCell<Vec<Rc<View>>>>);

pub(crate) struct View {
    source: Items,
    video: OnceCell<bool>,
    prints: OnceCell<Prints>,
}

struct Prints {
    ids: Vec<ItemId>,
    stale: Vec<TrackId>,
    mixer: OnceCell<Items>,
}

impl Recent {
    pub(super) fn of(&self, source: &Items) -> Rc<View> {
        let mut recent = self.0.borrow_mut();
        if let Some(index) = recent.iter().position(|view| view.source.shares(source)) {
            recent.swap(0, index);
        } else {
            recent.truncate(1);
            recent.insert(
                0,
                Rc::new(View {
                    source: source.clone(),
                    video: OnceCell::new(),
                    prints: OnceCell::new(),
                }),
            );
        }
        recent[0].clone()
    }

    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

impl View {
    pub(super) fn video(&self) -> bool {
        *self.video.get_or_init(|| self.source.all().iter().any(|item| item.kind == "video"))
    }

    fn prints(&self) -> &Prints {
        self.prints.get_or_init(|| {
            let mut ids = Vec::new();
            let mut stale = Vec::new();
            let mut recordings = std::collections::HashSet::new();
            for piece in self.source.all().iter().filter(|piece| prints::printed(piece)) {
                ids.push(piece.id);
                if !piece.muted && prints::stale(piece) {
                    // All slices of a supplied recording are one print.
                    // Generated freezes have individual descriptors.
                    if piece.data.get("supplied_print") == Some(&item::KindValue::Flag(true))
                        && let Some(item::KindValue::Text(source)) = piece.data.get("source")
                        && !recordings.insert((piece.track, source))
                    {
                        continue;
                    }
                    stale.push(piece.track);
                }
            }
            Prints {
                ids,
                stale,
                mixer: OnceCell::new(),
            }
        })
    }

    pub(crate) fn stale(&self) -> &[TrackId] {
        &self.prints().stale
    }

    pub(super) fn mixer(&self) -> Items {
        let prints = self.prints();
        prints
            .mixer
            .get_or_init(|| Items::from_items(prints.ids.iter().filter_map(|id| self.source.get(*id)).cloned()))
            .clone()
    }
}

#[test]
fn returning_to_an_edit_does_not_rescan_items_or_rebuild_prints() {
    use item::{Item, KindValue};
    let recent = Recent::default();
    let before = Items::default();
    let print = |id, source: &str| {
        let mut item = Item::new(ItemId(id), TrackId(1), "audio", id as f64, 1.);
        for name in ["supplied_print", "freeze_post_fx", "print_stale"] {
            item.data.insert(name.into(), KindValue::Flag(true));
        }
        item.data.insert("source".into(), KindValue::Text(source.into()));
        item
    };
    let after = Items::from_items([
        print(1, "one"),
        print(2, "one"),
        print(3, "two"),
        Item::new(ItemId(4), TrackId(2), "video", 0., 1.),
    ]);
    let old = recent.of(&before);
    assert!(!old.video());
    let new = recent.of(&after);
    assert!(new.video());
    assert_eq!(new.stale(), [TrackId(1), TrackId(1)]);
    let mixer = new.mixer();
    assert_eq!(mixer.all().len(), 3);
    for _ in 0..10 {
        assert!(Rc::ptr_eq(&recent.of(&before), &old));
        assert!(recent.of(&after).mixer().shares(&mixer));
    }
    recent.clear();
    assert!(!Rc::ptr_eq(&recent.of(&after), &new));
}
