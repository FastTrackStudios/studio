//! What can be pointed at, by name.
//!
//! A script never says pixels: it says "the fader of track Drums" or "the
//! lane of track Bass at bar 3". Each view crate says what its own names
//! mean, beside its own markup, as a list of [`Word`]s: a phrase with
//! `{holes}`, and the elements it means as attribute selectors over the
//! `data-` attributes the view draws. A [`Vocabulary`] gathers the lists of
//! every view a window shows; the runner knows no view by type.
//!
//! The selector language is a small part of CSS's: `[data-a]` (has it),
//! `[data-a=value]` (equals it, after the holes are filled), several in a
//! row for one element, a space for "inside". A trailing `@ fx,fy` picks the
//! point at that fraction of the element's box (the middle when left out).
//!
//! A word whose phrase starts with `… ` is a **place along**: it ends
//! another phrase and gives only the horizontal position ("… at bar {bar}"
//! finds the ruler's mark for that bar and takes its left edge).

use std::fmt;

use headless_window::{Element, Tree, find_in};
use headless_window::{compound, find_matching, matches};

/// One name a view gives something it draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    /// "the fader of track {track}"; `… ` first for a place along.
    pub phrase: &'static str,
    /// `[data-strip][data-track-name={track}] [data-fader] @ 0.5,0.5`
    pub find: &'static str,
}

/// Why a name points at nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// No view gives this name.
    Unknown { phrase: String, known: Vec<String> },
    /// A view gives it, and nothing on screen is it.
    NotShown { phrase: String, looked_for: String },
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Missing::Unknown { phrase, known } => write!(f, "no view names \"{phrase}\" ({} names known)", known.len()),
            Missing::NotShown { phrase, looked_for } => write!(f, "\"{phrase}\" isn't on screen (looked for `{looked_for}`)"),
        }
    }
}

impl std::error::Error for Missing {}

/// Every name the views in a window give, gathered by area.
#[derive(Debug, Clone, Default)]
pub struct Vocabulary {
    words: Vec<(&'static str, Word)>,
}

impl Vocabulary {
    pub fn new() -> Vocabulary {
        Vocabulary::default()
    }

    /// Add `area`'s words ("arrangement", "mixer", later "chart", "lighting", "signal").
    pub fn with(mut self, area: &'static str, words: &[Word]) -> Vocabulary {
        self.words.extend(words.iter().map(|word| (area, *word)));
        self
    }

    /// The same, from a view's plain list of `(phrase, find)`: how a view
    /// crate gives its words without depending on this one.
    pub fn with_pairs(mut self, area: &'static str, pairs: &[(&'static str, &'static str)]) -> Vocabulary {
        self.words.extend(pairs.iter().map(|(phrase, find)| (area, Word { phrase, find })));
        self
    }

    pub fn areas(&self) -> Vec<&'static str> {
        let mut areas: Vec<_> = self.words.iter().map(|(area, _)| *area).collect();
        areas.dedup();
        areas
    }

    fn known(&self) -> Vec<String> {
        self.words.iter().map(|(_, word)| word.phrase.to_owned()).collect()
    }

    /// The selector `phrase` means, its holes filled, and the place along
    /// it ends with, if any.
    pub fn meaning(&self, phrase: &str) -> Result<(String, Option<String>), Missing> {
        let phrase = phrase.trim();
        let unknown = || Missing::Unknown { phrase: phrase.to_owned(), known: self.known() };
        // A place along: the longest match at the end.
        let mut main = phrase.to_owned();
        let mut along = None;
        for (_, word) in &self.words {
            let Some(pattern) = word.phrase.strip_prefix("… ") else { continue };
            if let Some((start, holes)) = match_end(pattern, phrase) {
                main = phrase[..start].trim_end().to_owned();
                along = Some(fill(word.find, &holes));
                break;
            }
        }
        // Of every phrase that matches, the one that says the most in words
        // (its holes filled least): "the foot of the {envelope} lane" over
        // "the {envelope} lane", whatever order the views gave them in.
        let literal = |phrase: &str| pieces(phrase).iter().filter(|(hole, _)| !hole).map(|(_, text)| text.len()).sum::<usize>();
        self.words
            .iter()
            .filter(|(_, word)| !word.phrase.starts_with("… "))
            .filter_map(|(_, word)| match_whole(word.phrase, &main).map(|holes| (literal(word.phrase), fill(word.find, &holes))))
            .max_by_key(|(said, _)| *said)
            .map(|(_, find)| (find, along))
            .ok_or_else(unknown)
    }

    /// The element `phrase` names, on screen in `tree` (within `size`).
    pub fn element<'t>(&self, phrase: &str, tree: &'t Tree, size: (u32, u32)) -> Result<&'t Element, Missing> {
        let (find, _) = self.meaning(phrase)?;
        let (selector, _) = split_at_fraction(&find);
        find_in(tree, selector, size).ok_or_else(|| Missing::NotShown { phrase: phrase.trim().to_owned(), looked_for: selector.to_owned() })
    }

    /// Where `phrase`'s element is, shown or not, and the elements around it
    /// that are shown, nearest first (what to scroll it into view over):
    /// none when nothing in the window is it.
    pub fn hidden<'t>(&self, phrase: &str, tree: &'t Tree, size: (u32, u32)) -> Option<(&'t Element, Vec<&'t Element>)> {
        let (find, _) = self.meaning(phrase).ok()?;
        let (selector, _) = split_at_fraction(&find);
        let at = find_matching(tree, selector, None)?;
        let target = &tree.elements[at];
        let shown = |e: &Element| e.shown.2 > 1.0 && e.shown.3 > 1.0 && e.shown.0 < size.0 as f32 && e.shown.1 < size.1 as f32;
        // Its ancestors: before it, each shallower than the last found.
        let mut depth = target.depth;
        let around = tree.elements[..at]
            .iter()
            .rev()
            .filter(|e| {
                let ancestor = e.depth < depth;
                if ancestor {
                    depth = e.depth;
                }
                ancestor
            })
            .filter(|e| shown(e))
            .collect();
        Some((target, around))
    }

    /// How many elements on screen `phrase` names (its first step's matches
    /// that are drawn; a selector of one step only).
    pub fn count(&self, phrase: &str, tree: &Tree, size: (u32, u32)) -> Result<usize, Missing> {
        let (find, _) = self.meaning(phrase)?;
        let (selector, _) = split_at_fraction(&find);
        let step = compound(selector);
        Ok(tree
            .elements
            .iter()
            .filter(|e| matches(e, &step) && e.shown.2 > 0.0 && e.shown.3 > 0.0 && e.shown.0 < size.0 as f32 && e.shown.1 < size.1 as f32)
            .count())
    }

    /// The point `phrase` names, on screen in `tree` (within `size`).
    pub fn point(&self, phrase: &str, tree: &Tree, size: (u32, u32)) -> Result<(f32, f32), Missing> {
        let (find, along) = self.meaning(phrase)?;
        let (selector, (fx, fy)) = split_at_fraction(&find);
        let not_shown = |looked_for: &str| Missing::NotShown { phrase: phrase.trim().to_owned(), looked_for: looked_for.to_owned() };
        let element = find_in(tree, selector, size).ok_or_else(|| not_shown(selector))?;
        let (x, y, w, h) = element.rect;
        let seen = element.shown;
        let mut at = (x + w * fx, y + h * fy);
        // A point named on a part of the element that's cut off: the
        // nearest point that can be seen, a pixel inside its edge.
        let inside = |at: f32, from: f32, length: f32| at.clamp(from + length.min(2.0) / 2.0, from + length - length.min(2.0) / 2.0);
        at = (inside(at.0, seen.0, seen.2), inside(at.1, seen.1, seen.3));
        if let Some(along) = along {
            let (selector, _) = split_at_fraction(&along);
            let mark = find_in(tree, selector, size).ok_or_else(|| not_shown(selector))?;
            // Just inside the mark's start, not on the edge (where the element
            // before it ends).
            at.0 = mark.rect.0 + 2.0;
            if at.0 < x || at.0 > x + w {
                return Err(not_shown(&format!("{selector} within {}", split_at_fraction(&find).0)));
            }
        }
        Ok(at)
    }
}

/// `[data-a=b] [data-c] @ 0.5,0.2` → the selector and the fraction.
fn split_at_fraction(find: &str) -> (&str, (f32, f32)) {
    match find.rsplit_once('@') {
        Some((selector, fraction)) => {
            let mut parts = fraction.split(',').map(|part| part.trim().parse::<f32>().unwrap_or(0.5));
            (selector.trim(), (parts.next().unwrap_or(0.5), parts.next().unwrap_or(0.5)))
        }
        None => (find.trim(), (0.5, 0.5)),
    }
}

/// Fill `{hole}`s in `find`. A value's spaces travel as no-break spaces so
/// the selector still splits on its own spaces only.
fn fill(find: &str, holes: &[(String, String)]) -> String {
    holes.iter().fold(find.to_owned(), |out, (name, value)| out.replace(&format!("{{{name}}}"), &value.replace(' ', "\u{a0}")))
}

/// Pieces of a pattern: literal text and holes.
fn pieces(pattern: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            out.push((false, rest[..open].to_owned()));
        }
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
        out.push((true, rest[open + 1..close].to_owned()));
        rest = &rest[(close + 1).min(rest.len())..];
    }
    if !rest.is_empty() {
        out.push((false, rest.to_owned()));
    }
    out
}

/// `text` is `pattern` with its holes filled: the holes, if so.
fn match_whole(pattern: &str, text: &str) -> Option<Vec<(String, String)>> {
    match_from(&pieces(pattern), &text.to_lowercase(), text, 0)
}

/// `text` ends with `pattern`: where the match starts, and the holes.
fn match_end(pattern: &str, text: &str) -> Option<(usize, Vec<(String, String)>)> {
    let lower = text.to_lowercase();
    let pieces = pieces(pattern);
    // Try every start at a word boundary, earliest last so the longest wins.
    (0..text.len()).filter(|&i| text.is_char_boundary(i) && (i == 0 || text.as_bytes()[i - 1] == b' ')).find_map(|start| {
        match_from(&pieces, &lower[start..], &text[start..], 0).map(|holes| (start, holes))
    })
}

fn match_from(pieces: &[(bool, String)], lower: &str, text: &str, at: usize) -> Option<Vec<(String, String)>> {
    let Some(((hole, piece), rest)) = pieces.split_first() else {
        return (at == lower.len()).then(Vec::new);
    };
    if !hole {
        let piece = piece.to_lowercase();
        return lower[at..].starts_with(&piece).then(|| match_from(rest, lower, text, at + piece.len())).flatten();
    }
    // A hole takes at least one character; the shortest that lets the rest match.
    (at + 1..=lower.len()).filter(|&end| lower.is_char_boundary(end)).find_map(|end| {
        let mut holes = match_from(rest, lower, text, end)?;
        holes.insert(0, (piece.clone(), text[at..end].trim().to_owned()));
        Some(holes)
    })
}

/// `tree` with what the arrangement's canvas draws in it, as elements a
/// selector can find: each anchor of `geometry` an `anchor` element with
/// `data-anchor` its kind, `data-anchor-id` its id, `data-area` the hit
/// area it is (`item@start`: `start`) and `data-<field>` each field
/// (`track_name` as `data-track-name`), inside the lanes' box
/// (`data-lanes=origin`) and inside its parent anchor, placed and cut off
/// as the canvas draws it in a window `size` big. The canvas is one widget
/// with no elements of its own; this is how a script's words ("the mute
/// button of track Bass") still name what it draws. A tree with no lanes'
/// box is given back as it was.
#[must_use]
pub fn with_anchors(tree: Tree, geometry: &tool::Geometry, size: (u32, u32)) -> Tree {
    // The box the geometry is laid out in: the element naming its view
    // (`data-geometry`), or the arrangement's lanes (`data-lanes=origin`).
    let Some(at) = tree.elements.iter().position(|element| element.attr("data-geometry") == Some(geometry.view.as_str())).or_else(|| tree.elements.iter().position(|element| element.attr("data-lanes") == Some("origin"))) else { return tree };
    let origin = tree.elements[at].clone();
    let (left, top, width, height) = origin.rect;
    let visible = geometry.visible;
    // What can be seen, as edges: the window, and the lanes' box along
    // each axis an anchor scrolls on.
    let (window_x, window_y) = ((0.0, size.0 as f32), (0.0, size.1 as f32));
    let within = |(from, to): (f32, f32), (low, high): (f32, f32)| (from.max(low), to.min(high).max(from.max(low)));
    let element = |anchor: &tool::Anchor, depth: usize| {
        let rect = anchor.rect;
        // Reaching right of the lanes' left edge it scrolls across with them
        // and is cut off at their edges (an item's start edge sticks out
        // left, and is drawn only inside); wholly left of it (the track
        // panel) it doesn't and isn't. Likewise down, the ruler and bands
        // above.
        let (x, clip_x) = if rect.x + rect.w > 0.0 { (left + (rect.x - visible.x) as f32, (left, left + width)) } else { (left + rect.x as f32, (f32::NEG_INFINITY, left)) };
        let (y, clip_y) = if rect.y + rect.h > 0.0 { (top + (rect.y - visible.y) as f32, (top, top + height)) } else { (top + rect.y as f32, (f32::NEG_INFINITY, top)) };
        let (w, h) = (rect.w as f32, rect.h as f32);
        let (x0, x1) = within(within((x, x + w), clip_x), window_x);
        let (y0, y1) = within(within((y, y + h), clip_y), window_y);
        let placed = (x, y, w, h);
        let mut attrs = vec![("data-anchor".to_owned(), anchor.kind.clone()), ("data-anchor-id".to_owned(), anchor.id.clone())];
        // A page's hit area (`item@start`) and slot (`item%peaks`) by its
        // own name too: a selector's `@` is where it says where to point.
        if let Some((_, area)) = anchor.kind.split_once('@') {
            attrs.push(("data-area".to_owned(), area.to_owned()));
        }
        if let Some((_, slot)) = anchor.kind.split_once('%') {
            attrs.push(("data-slot".to_owned(), slot.to_owned()));
        }
        attrs.extend(anchor.fields.iter().map(|(name, value)| {
            let value = match value {
                tool::Value::Flag(flag) => flag.to_string(),
                tool::Value::Num(n) if n.fract() == 0.0 => format!("{n:.0}"),
                tool::Value::Num(n) => n.to_string(),
                tool::Value::Text(text) => text.clone(),
            };
            (format!("data-{}", name.replace('_', "-")), value)
        }));
        Element { tag: "anchor".into(), attrs, text: String::new(), depth, rect: placed, shown: (x0, y0, x1 - x0, y1 - y0) }
    };
    // Each anchor after its parent, deeper by one; one whose parent isn't
    // published sits in the lanes' box.
    let known: std::collections::HashSet<&str> = geometry.anchors.iter().map(|anchor| anchor.id.as_str()).collect();
    let mut children: std::collections::HashMap<&str, Vec<&tool::Anchor>> = std::collections::HashMap::new();
    let mut stack = Vec::new();
    for anchor in geometry.anchors.iter().rev() {
        match anchor.parent.as_deref().filter(|parent| known.contains(parent)) {
            Some(parent) => children.entry(parent).or_default().push(anchor),
            None => stack.push((anchor, origin.depth + 1)),
        }
    }
    let mut placed = Vec::with_capacity(geometry.anchors.len());
    while let Some((anchor, depth)) = stack.pop() {
        placed.push(element(anchor, depth));
        // Reversed above: popped in the order they were published.
        stack.extend(children.get(anchor.id.as_str()).into_iter().flatten().map(|child| (*child, depth + 1)));
    }
    let end = tree.elements[at + 1..].iter().position(|element| element.depth <= origin.depth).map_or(tree.elements.len(), |n| at + 1 + n);
    let mut elements = tree.elements;
    elements.splice(end..end, placed);
    Tree { elements }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(depth: usize, attrs: &[(&str, &str)], rect: (f32, f32, f32, f32)) -> Element {
        Element {
            tag: "div".into(),
            attrs: attrs.iter().map(|(n, v)| ((*n).into(), (*v).into())).collect(),
            text: String::new(),
            depth,
            rect,
            shown: rect,
        }
    }

    const WORDS: &[Word] = &[
        Word { phrase: "the fader of track {track}", find: "[data-strip][data-track-name={track}] [data-fader] @ 0.5,0.25" },
        Word { phrase: "the lane of track {track}", find: "[data-lane][data-track-name={track}]" },
        Word { phrase: "… at bar {bar}", find: "[data-bar={bar}]" },
    ];

    fn tree() -> Tree {
        Tree {
            elements: vec![
                el(0, &[("data-strip", ""), ("data-track-name", "Lead Vox")], (0.0, 0.0, 50.0, 200.0)),
                el(1, &[("data-fader", "")], (10.0, 100.0, 20.0, 80.0)),
                el(0, &[("data-strip", ""), ("data-track-name", "Drums")], (50.0, 0.0, 50.0, 200.0)),
                el(1, &[("data-fader", "")], (60.0, 100.0, 20.0, 80.0)),
                el(0, &[("data-bar", "3")], (300.0, 0.0, 1.0, 10.0)),
                el(0, &[("data-lane", ""), ("data-track-name", "Drums")], (200.0, 300.0, 600.0, 40.0)),
            ],
        }
    }

    #[test]
    fn a_name_with_a_hole_finds_its_element_inside_another() {
        let words = Vocabulary::new().with("mixer", WORDS);
        assert_eq!(words.point("the fader of track Drums", &tree(), (1000, 1000)), Ok((70.0, 120.0)));
        assert_eq!(words.point("the fader of track lead vox", &tree(), (1000, 1000)), Ok((20.0, 120.0)), "a name with a space, any case");
    }

    #[test]
    fn a_place_along_gives_the_horizontal_position() {
        let words = Vocabulary::new().with("arrangement", WORDS);
        assert_eq!(words.point("the lane of track Drums at bar 3", &tree(), (1000, 1000)), Ok((302.0, 320.0)));
    }

    #[test]
    fn what_isnt_there_says_what_was_looked_for() {
        let words = Vocabulary::new().with("mixer", WORDS);
        let missing = words.point("the fader of track Bass", &tree(), (1000, 1000)).unwrap_err();
        assert!(matches!(&missing, Missing::NotShown { looked_for, .. } if looked_for.contains("Bass")), "{missing}");
        let unknown = words.point("the knob of track Bass", &tree(), (1000, 1000)).unwrap_err();
        assert!(matches!(unknown, Missing::Unknown { .. }));
        let off = words.point("the lane of track Drums at bar 9", &tree(), (1000, 1000)).unwrap_err();
        assert!(off.to_string().contains("data-bar=9"), "{off}");
    }

    #[test]
    fn the_phrase_that_says_the_most_wins() {
        const MORE: &[Word] = &[
            Word { phrase: "the {envelope} lane of track {track}", find: "[data-lane={envelope}][data-track-name={track}]" },
            Word { phrase: "the foot of the {envelope} lane of track {track}", find: "[data-foot={envelope}][data-track-name={track}]" },
        ];
        let words = Vocabulary::new().with("arrangement", MORE);
        let (find, _) = words.meaning("the foot of the volume lane of track Bass").unwrap();
        assert_eq!(find, "[data-foot=volume][data-track-name=Bass]");
    }

    #[test]
    fn something_cut_off_by_its_parent_is_not_shown() {
        let words = Vocabulary::new().with("mixer", WORDS);
        let mut cut = tree();
        // Drums' fader, inside a box that shows nothing past x 55.
        cut.elements[3].shown = (60.0, 100.0, 0.0, 80.0);
        assert!(matches!(words.point("the fader of track Drums", &cut, (1000, 1000)), Err(Missing::NotShown { .. })));
        // A sliver (5 of its 20 pixels): too little to point at.
        cut.elements[3].shown = (60.0, 100.0, 5.0, 80.0);
        assert!(matches!(words.point("the fader of track Drums", &cut, (1000, 1000)), Err(Missing::NotShown { .. })));
        // Half of it shown: the point named is moved into the half that is,
        // a pixel inside its edge.
        cut.elements[3].shown = (60.0, 100.0, 10.0, 80.0);
        assert_eq!(words.point("the fader of track Drums", &cut, (1000, 1000)), Ok((69.0, 120.0)));
    }

    #[test]
    fn something_drawn_outside_the_window_is_not_shown() {
        let words = Vocabulary::new().with("mixer", WORDS);
        assert!(words.point("the fader of track Drums", &tree(), (40, 1000)).is_err());
    }

    /// A painted view's anchors become elements a script's words find:
    /// inside the lanes' box and their parent, placed by the scroll, cut off
    /// where the canvas cuts them, a hit area by its own name.
    #[test]
    fn a_painted_views_anchors_are_found_as_elements_where_they_are_drawn() {
        use tool::{Anchor, Geometry, Rect, Value};
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let anchors = vec![
            Anchor::new("tcp:1", "tcp-row", rect(-100.0, 0.0, 100.0, 40.0)).with("name", Value::Text("Bass".into())),
            Anchor::new("lane:1", "lane", rect(0.0, 0.0, 2_000.0, 40.0)).with("name", Value::Text("Bass".into())),
            Anchor::new("item:7", "item", rect(400.0, 1.0, 200.0, 37.0)).inside("lane:1").with("name", Value::Text("Bass DI".into())),
            Anchor::new("item:7@start", "item@start", rect(394.0, 1.0, 12.0, 37.0)).inside("item:7"),
            Anchor::new("tcp:1@mute", "tcp-row@mute", rect(-30.0, 8.0, 20.0, 20.0)).inside("tcp:1"),
            Anchor::new("item:8", "item", rect(0.0, 1.0, 50.0, 37.0)).inside("lane:1"),
            Anchor::new("item:8@start", "item@start", rect(-6.0, 1.0, 12.0, 37.0)).inside("item:8"),
        ];
        // Scrolled 300 px across; the lanes' box at (100, 20), 500 x 300.
        let geometry = Geometry { view: "arrangement".into(), revision: 1, size: (2_000.0, 40.0), visible: rect(300.0, 0.0, 500.0, 300.0), anchors, axes: Vec::new() };
        let window = Tree { elements: vec![el(0, &[("data-view", "")], (0.0, 0.0, 800.0, 400.0)), el(1, &[("data-lanes", "origin")], (100.0, 20.0, 500.0, 300.0)), el(0, &[("data-status", "")], (0.0, 380.0, 800.0, 20.0))] };
        let tree = with_anchors(window, &geometry, (800, 400));
        let found = |selector: &str| find_in(&tree, selector, (800, 400)).map(|element| (element.rect, element.shown));
        // The panel doesn't scroll across; its button is inside its row.
        assert_eq!(found("[data-anchor=tcp-row][data-name=Bass] [data-area=mute]"), Some(((70.0, 28.0, 20.0, 20.0), (70.0, 28.0, 20.0, 20.0))));
        // An item scrolls with the lanes, inside its lane (a space in a
        // value is a no-break space in a selector, as a filled hole has it).
        assert_eq!(found("[data-anchor=lane][data-name=Bass] [data-anchor=item][data-name=Bass\u{a0}DI]").map(|(rect, _)| rect), Some((200.0, 21.0, 200.0, 37.0)));
        assert!(found("[data-anchor=item][data-name=Bass\u{a0}DI] [data-area=start]").is_some(), "its edge, by the area's name");
        // Scrolled off to the left: not on screen, though published.
        assert_eq!(found("[data-anchor-id=item:8]"), None);
        assert_eq!(tree.elements.last().and_then(|element| element.attr("data-status")), Some(""), "what came after the lanes' box still does");
        // Nothing past the lanes' box changes: a tree with none is as it was.
        let none = Tree { elements: vec![el(0, &[("data-view", "")], (0.0, 0.0, 10.0, 10.0))] };
        assert_eq!(with_anchors(none.clone(), &geometry, (10, 10)), none);
    }

    /// An edge sticking out left of the lanes is drawn, and pointed at,
    /// only inside them.
    #[test]
    fn an_edge_sticking_out_of_the_lanes_is_cut_off_at_them() {
        use tool::{Anchor, Geometry, Rect};
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let anchors = vec![Anchor::new("item:8@start", "item@start", rect(-6.0, 1.0, 12.0, 37.0))];
        let geometry = Geometry { view: "arrangement".into(), revision: 1, size: (2_000.0, 40.0), visible: rect(0.0, 0.0, 500.0, 300.0), anchors, axes: Vec::new() };
        let window = Tree { elements: vec![el(0, &[("data-lanes", "origin")], (100.0, 20.0, 500.0, 300.0))] };
        let tree = with_anchors(window, &geometry, (800, 400));
        let edge = find_in(&tree, "[data-area=start]", (800, 400)).expect("on screen");
        assert_eq!((edge.rect, edge.shown), ((94.0, 21.0, 12.0, 37.0), (100.0, 21.0, 6.0, 37.0)));
    }
}
