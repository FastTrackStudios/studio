//! A window's elements as a script and a snapshot see them: each element
//! that carries a `data-` attribute or text of its own, with its box and the
//! part of it that can be seen; found by attribute selectors
//! (`[data-strip][data-track-name=Bass] [data-control=fader]`).

/// One element drawn, as a script and a snapshot see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    /// Its own text, trimmed.
    pub text: String,
    /// How deep among elements.
    pub depth: usize,
    /// Left, top, width, height in window pixels.
    pub rect: (f32, f32, f32, f32),
    /// The part of `rect` that can be seen: inside the window and every
    /// ancestor that clips what overflows it. Zero-sized when none can.
    pub shown: (f32, f32, f32, f32),
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// A window's elements, depth first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tree {
    pub elements: Vec<Element>,
}

/// The pixels of an element that must be on screen to point at it (or half
/// of it, if it's smaller).
const ENOUGH_SHOWN: f32 = 8.0;

/// The first element matching `selector` drawn inside a window `size` big.
pub fn find_in<'t>(tree: &'t Tree, selector: &str, size: (u32, u32)) -> Option<&'t Element> {
    find_matching(tree, selector, Some(size)).map(|at| &tree.elements[at])
}

/// Where in `tree` the first element matching `selector` is: drawn inside
/// a window `size` big, or (none) anywhere.
pub fn find_matching(tree: &Tree, selector: &str, size: Option<(u32, u32)>) -> Option<usize> {
    let steps: Vec<Vec<(String, Option<String>)>> = selector.split(' ').filter(|s| !s.is_empty()).map(compound).collect();
    if steps.is_empty() {
        return None;
    }
    let shown = |e: &Element| {
        let Some(size) = size else { return true };
        let (x, y, w, h) = e.shown;
        // Enough of it to point at: a sliver at the edge of a scrolled
        // panel is cut off (a click there lands on the edge, or on what
        // covers it), so it's scrolled to first.
        let enough = |seen: f32, whole: f32| seen >= (whole * 0.5).min(ENOUGH_SHOWN);
        enough(w, e.rect.2)
            && enough(h, e.rect.3)
            && w > 0.0
            && h > 0.0
            && x < size.0 as f32
            && y < size.1 as f32
            && x + w > 0.0
            && y + h > 0.0
    };
    // Descend: each step's matches inside the previous step's.
    let mut scopes: Vec<(usize, usize)> = vec![(0, tree.elements.len())];
    for (n, step) in steps.iter().enumerate() {
        let last = n + 1 == steps.len();
        let mut next = Vec::new();
        for &(from, to) in &scopes {
            for i in from..to {
                let e = &tree.elements[i];
                if matches(e, step) {
                    if last {
                        if shown(e) {
                            return Some(i);
                        }
                    } else {
                        next.push((i + 1, end_of(tree, i)));
                    }
                }
            }
        }
        scopes = next;
    }
    None
}

/// The index past the last element inside element `i`.
fn end_of(tree: &Tree, i: usize) -> usize {
    let depth = tree.elements[i].depth;
    tree.elements[i + 1..]
        .iter()
        .position(|e| e.depth <= depth)
        .map_or(tree.elements.len(), |n| i + 1 + n)
}

/// `[data-a][data-b=c]` → [(data-a, None), (data-b, Some(c))]
pub fn compound(text: &str) -> Vec<(String, Option<String>)> {
    text.split('[')
        .filter_map(|part| part.strip_suffix(']'))
        .map(|part| match part.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.trim_matches('"').replace('\u{a0}', " "))),
            None => (part.to_owned(), None),
        })
        .collect()
}

pub fn matches(e: &Element, step: &[(String, Option<String>)]) -> bool {
    step.iter().all(|(name, value)| match (e.attr(name), value) {
        (Some(_), None) => true,
        (Some(have), Some(want)) => have.eq_ignore_ascii_case(want),
        (None, _) => false,
    })
}

impl Tree {
    /// One line per element, indented by depth, its box in whole pixels:
    /// stable across runs, compared in tests as a structural snapshot.
    pub fn snapshot(&self) -> String {
        let mut out = String::new();
        for e in &self.elements {
            let data: Vec<String> = e.attrs.iter().map(|(n, v)| format!("{n}={v}")).collect();
            let (x, y, w, h) = e.rect;
            let text = if e.text.is_empty() {
                String::new()
            } else {
                format!(" {:?}", e.text)
            };
            out.push_str(&format!(
                "{}{} [{}] @{:.0},{:.0} {:.0}x{:.0}{text}\n",
                "  ".repeat(e.depth.min(40)),
                e.tag,
                data.join(" "),
                x,
                y,
                w,
                h
            ));
        }
        out
    }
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
    let Some(at) = tree
        .elements
        .iter()
        .position(|element| element.attr("data-geometry") == Some(geometry.view.as_str()))
        .or_else(|| {
            tree.elements
                .iter()
                .position(|element| element.attr("data-lanes") == Some("origin"))
        })
    else {
        return tree;
    };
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
        let (x, clip_x) = if rect.x + rect.w > 0.0 {
            (left + (rect.x - visible.x) as f32, (left, left + width))
        } else {
            (left + rect.x as f32, (f32::NEG_INFINITY, left))
        };
        let (y, clip_y) = if rect.y + rect.h > 0.0 {
            (top + (rect.y - visible.y) as f32, (top, top + height))
        } else {
            (top + rect.y as f32, (f32::NEG_INFINITY, top))
        };
        let (w, h) = (rect.w as f32, rect.h as f32);
        let (x0, x1) = within(within((x, x + w), clip_x), window_x);
        let (y0, y1) = within(within((y, y + h), clip_y), window_y);
        let placed = (x, y, w, h);
        let mut attrs = vec![
            ("data-anchor".to_owned(), anchor.kind.to_string()),
            ("data-anchor-id".to_owned(), anchor.id.to_string()),
        ];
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
                tool::Value::Text(text) => text.to_string(),
            };
            (format!("data-{}", name.replace('_', "-")), value)
        }));
        Element {
            tag: "anchor".into(),
            attrs,
            text: String::new(),
            depth,
            rect: placed,
            shown: (x0, y0, x1 - x0, y1 - y0),
        }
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
        stack.extend(
            children
                .get(anchor.id.as_str())
                .into_iter()
                .flatten()
                .map(|child| (*child, depth + 1)),
        );
    }
    let end = tree.elements[at + 1..]
        .iter()
        .position(|element| element.depth <= origin.depth)
        .map_or(tree.elements.len(), |n| at + 1 + n);
    let mut elements = tree.elements;
    elements.splice(end..end, placed);
    Tree { elements }
}
