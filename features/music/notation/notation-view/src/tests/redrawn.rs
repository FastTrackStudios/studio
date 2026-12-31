//! What an edit draws again: the page it is on. The others keep their
//! pictures, and a browser their elements.

use std::sync::Arc;

use crate::engraving::Room;
use crate::pictures::{Ask, Drawn, draw};
use theme::look::Look;

/// Four pages of one eight-bar section after another.
fn long(edited: usize, chord: &str) -> String {
    let sections = (0..16).map(|n| {
        format!(
            "\nVS 8\n{} | Am7 | D7 // G // | Cadd9\nEm7 | Am7 // D7 // | G | %\n",
            if n == edited { chord } else { "Gmaj7" }
        )
    });
    std::iter::once("Long - Nobody\n120bpm 4/4 #G\n".to_owned())
        .chain(sections)
        .collect()
}

fn asked(text: String, look: &Arc<Look>) -> Ask {
    Ask {
        song: "long".into(),
        text: text.into(),
        revision: 1,
        fit: crate::pictures::Fit::Room(Room::FULL),
        look: look.clone(),
    }
}

fn kept(before: &Drawn, after: &Drawn) -> Vec<bool> {
    before
        .pictures
        .iter()
        .zip(after.pictures.iter())
        .map(|(a, b)| Arc::ptr_eq(a, b))
        .collect()
}

#[test]
fn an_edit_paints_its_own_page_and_the_others_keep_theirs() {
    let look = Look::fts();
    let first = draw(1, &asked(long(99, ""), &look), Ok(Room::FULL), None);
    let pages = first.pictures.len();
    assert!(pages >= 4, "{pages} pages");
    // The eighth of sixteen sections: on one page, nowhere near the first or last.
    let after = draw(2, &asked(long(7, "Bm7"), &look), Ok(Room::FULL), Some((&look, &first)));
    let kept_now = kept(&first, &after);
    assert_eq!(
        kept_now.iter().filter(|kept| !**kept).count(),
        1,
        "one page painted again: {kept_now:?}"
    );
    assert!(kept_now[0] && kept_now[pages - 1], "{kept_now:?}");
    // In another look, or with nothing before, every page is.
    assert!(!kept(&first, &draw(3, &asked(long(99, ""), &look), Ok(Room::FULL), None)).contains(&true));
}

#[test]
fn a_bar_added_early_paints_what_moved() {
    let look = Look::fts();
    let text = long(99, "");
    let first = draw(1, &asked(text.clone(), &look), Ok(Room::FULL), None);
    let more = text.replacen("VS 8\n", "VS 9\nG\n", 1);
    let after = draw(2, &asked(more, &look), Ok(Room::FULL), Some((&look, &first)));
    assert!(!kept(&first, &after)[0], "the first page has the new bar");
    // Every bar after it is numbered one more: each page says so.
    assert!(kept(&first, &after).iter().all(|kept| !kept));
}

/// A chart engraved where a dropped one was: its selections are drawn on it,
/// not the overlays from before.
#[test]
fn selections_are_drawn_again_on_a_chart_where_a_dropped_one_was() {
    let mut highlights = crate::Highlights::default();
    let mut drawn = 0;
    let mut show = |engraved: &Arc<crate::engraving::Engraved>| {
        highlights.of(engraved, Default::default(), |_| {
            drawn += 1;
            Vec::new()
        });
        drawn
    };
    let first = Arc::new(crate::engraving::engrave("One\n120bpm 4/4 #G\n\nVS 1\nG\n", 1, Room::FULL).expect("engraves"));
    // Ready beforehand: nothing else takes the freed place.
    let others = vec![(*first).clone(); 4_096];
    let mut placed = Vec::with_capacity(others.len());
    assert_eq!((show(&first), show(&first)), (1, 1));
    let gone = Arc::as_ptr(&first);
    drop(first);
    placed.extend(others.into_iter().map(Arc::new));
    let second = placed.iter().find(|engraved| Arc::as_ptr(engraved) == gone).unwrap_or(&placed[0]);
    assert_eq!(show(second), 2, "the overlays from before stayed");
}
