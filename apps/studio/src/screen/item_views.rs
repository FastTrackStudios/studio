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

impl Prints {
    /// Of a list's printed items, in its order.
    fn of<'a>(printed: impl Iterator<Item = &'a item::Item>) -> Prints {
        let mut ids = Vec::new();
        let mut stale = Vec::new();
        let mut recordings = std::collections::HashSet::new();
        for piece in printed {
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
    }
}

impl Recent {
    pub(super) fn of(&self, source: &Items) -> Rc<View> {
        let mut recent = self.0.borrow_mut();
        if let Some(index) = recent.iter().position(|view| view.source.shares(source)) {
            recent.swap(0, index);
        } else {
            recent.truncate(1);
            let view = View::after(recent.first().map(|view| &**view), source);
            recent.insert(0, Rc::new(view));
        }
        recent[0].clone()
    }

    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

impl View {
    /// `source` after the list `before` looked at: what that found is kept,
    /// and only the items changed since are looked at. (Every item's fields
    /// read for its prints was 10 ms of the frame after each move in a song of
    /// 25,000 items.)
    fn after(before: Option<&View>, source: &Items) -> View {
        let (video, prints) = (OnceCell::new(), OnceCell::new());
        if let Some(before) = before {
            let changed = source.changed_since(&before.source);
            let now = || changed.iter().filter_map(|id| source.get(*id));
            if before.video.get() == Some(&false) {
                let _ = video.set(now().any(|item| item.kind == "video"));
            }
            if let Some(had) = before.prints.get() {
                let mut ids: std::collections::BTreeSet<ItemId> = had.ids.iter().copied().collect();
                for id in changed.iter() {
                    ids.remove(id);
                }
                ids.extend(now().filter(|item| prints::printed(item)).map(|item| item.id));
                let _ = prints.set(Prints::of(ids.iter().filter_map(|id| source.get(*id))));
            }
        }
        View {
            source: source.clone(),
            video,
            prints,
        }
    }

    pub(super) fn video(&self) -> bool {
        *self.video.get_or_init(|| self.source.all().iter().any(|item| item.kind == "video"))
    }

    fn prints(&self) -> &Prints {
        self.prints
            .get_or_init(|| Prints::of(self.source.all().iter().filter(|piece| prints::printed(piece))))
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

/// After any edit, the prints and whether there's video are as a first look
/// at the list finds them.
#[test]
fn what_is_kept_over_an_edit_is_what_a_first_look_finds() {
    use item::{Item, ItemAction, KindValue};
    let print = |id: u64, track: u64, stale: bool| {
        let mut item = Item::new(ItemId(id), TrackId(track), "audio", id as f64, 1.);
        item.data.insert("freeze_post_fx".into(), KindValue::Flag(true));
        item.data.insert("print_stale".into(), KindValue::Flag(stale));
        item
    };
    let plain = |id: u64| Item::new(ItemId(id), TrackId(3), "audio", id as f64, 1.);
    let mut items = Items::from_items([print(1, 1, false), plain(2), print(5, 2, true)]);
    let recent = Recent::default();
    let edits = [
        ItemAction::SetItemData {
            id: ItemId(1),
            data: print(1, 1, true).data,
        },
        ItemAction::AddItem { item: print(3, 3, true) },
        ItemAction::MoveItem {
            id: ItemId(2),
            track: TrackId(1),
            position: 8.,
        },
        ItemAction::AddItem {
            item: Item::new(ItemId(6), TrackId(3), "video", 0., 1.),
        },
        ItemAction::SetItemData {
            id: ItemId(5),
            data: plain(5).data,
        },
        ItemAction::RemoveItem { id: ItemId(6) },
        ItemAction::RemoveItem { id: ItemId(1) },
    ];
    for edit in edits {
        let look = |view: &View| (view.video(), view.stale().to_vec(), view.mixer());
        look(&recent.of(&items));
        items = items.apply(&edit).unwrap();
        let (kept, first) = (look(&recent.of(&items)), look(&View::after(None, &items)));
        assert!(kept == first, "{edit:?}");
    }
}
