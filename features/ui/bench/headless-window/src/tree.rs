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
        enough(w, e.rect.2) && enough(h, e.rect.3) && w > 0.0 && h > 0.0 && x < size.0 as f32 && y < size.1 as f32 && x + w > 0.0 && y + h > 0.0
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
    tree.elements[i + 1..].iter().position(|e| e.depth <= depth).map_or(tree.elements.len(), |n| i + 1 + n)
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
            let text = if e.text.is_empty() { String::new() } else { format!(" {:?}", e.text) };
            out.push_str(&format!("{}{} [{}] @{:.0},{:.0} {:.0}x{:.0}{text}\n", "  ".repeat(e.depth.min(40)), e.tag, data.join(" "), x, y, w, h));
        }
        out
    }
}

