//! The arrangement as a host of the look's pages: every row, item, band,
//! cursor and control is a page of the pack (`theme::pages`), laid out at
//! the size the view gives it and handed the fields the spec lists for it.
//! Nothing here decides how anything looks: the view decides where things
//! are (the view model's layout and hit rules) and what they say, the pack
//! draws them.
//!
//! A page instance is put in the window as its SVG
//! (`dangerous_inner_html`), with its hit areas as empty boxes on top that
//! carry the `data-` names gestures and scripts find them by.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use ::theme::look::{Color, Look};
use ::theme::pages::{Drawn, Values};

use crate::prelude::*;

/// The pages a view has drawn, by everything a drawing depends on (the
/// look, the page, its size, its fields, its key and what its slots hold):
/// an instance unchanged since the last render costs a lookup, not a
/// drawing. Provided by the arrangement's root; a page drawn with none
/// above it is drawn every time.
#[derive(Clone, Default)]
pub(crate) struct PageCache(Rc<RefCell<HashMap<String, Rc<Drawn>>>>);

/// How many drawings a cache keeps before it starts again: a few screens'
/// worth of instances (a look switched or reloaded leaves its old ones).
const CACHED: usize = 8_192;

/// A page drawn with the look's pages; an empty drawing when no pack draws
/// it (never, for a page of the spec: FTS's is the base of every pack).
pub(crate) fn draw(look: &Look, role: &str, size: (f32, f32), values: &Values, key: &str) -> Rc<Drawn> {
    draw_with(look, role, size, values, key, Some(""), &mut |_, _| String::new())
}

/// [`draw`], the view filling the page's slots: `fill` gets each slot's
/// name and box and returns SVG drawn in `currentColor`. `content` names
/// what the slots will hold (so a drawing can be reused); `None` draws it
/// every time.
pub(crate) fn draw_with(
    look: &Look,
    role: &str,
    size: (f32, f32),
    values: &Values,
    key: &str,
    content: Option<&str>,
    fill: &mut dyn FnMut(&str, kurbo::Rect) -> String,
) -> Rc<Drawn> {
    let cache = content.and_then(|content| {
        let cache = try_consume_context::<PageCache>()?;
        let name = format!("{:p}|{role}|{:x}|{:x}|{key}|{content}|{}", std::ptr::from_ref(look), size.0.to_bits(), size.1.to_bits(), values.key());
        Some((cache, name))
    });
    if let Some((cache, name)) = &cache
        && let Some(drawn) = cache.0.borrow().get(name)
    {
        return drawn.clone();
    }
    let size = (f64::from(size.0.max(0.0)), f64::from(size.1.max(0.0)));
    let drawn = Rc::new(
        look.pages
            .draw(role, size, values, key, look.chrome.text, fill)
            .unwrap_or_else(|| Drawn { svg: String::new(), targets: Vec::new(), slots: Vec::new(), inks: Vec::new() }),
    );
    if let Some((cache, name)) = cache {
        let mut held = cache.0.borrow_mut();
        if held.len() >= CACHED {
            held.clear();
        }
        held.insert(name, drawn.clone());
    }
    drawn
}

/// The picture of `drawn` at `left, top`, the pointer passing through.
pub(crate) fn picture(drawn: &Drawn, left: f32, top: f32) -> Element {
    rsx! {
        div {
            style: "position:absolute; left:{left}px; top:{top}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// The box of hit area `name`, as an inline style (absolute, in the
/// instance's space), when the page shows it.
pub(crate) fn place(drawn: &Drawn, name: &str) -> Option<String> {
    drawn.target(name).map(|at| {
        format!("position:absolute; left:{}px; top:{}px; width:{}px; height:{}px;", at.x0, at.y0, at.width(), at.height())
    })
}

/// A colour of the look as a page's field.
pub(crate) fn rgb(c: u32) -> Color {
    Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Someone else's colour (a hue, 0 to 359) as a colour: their selection's
/// outline and their pointer (`hsl(hue 70% 60%)`).
pub(crate) fn person(hue: u16) -> Color {
    let h = f32::from(hue % 360) / 60.0;
    let (s, l) = (0.7f32, 0.6f32);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(byte(r), byte(g), byte(b))
}

/// The look the view draws with, shared so one is read per render.
pub(crate) type Shared = Arc<Look>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_persons_hue_is_the_colour_css_gives_it() {
        // hsl(200 70% 60%) is #52b1e0, hsl(0 70% 60%) #e05252.
        assert_eq!(person(200), Color::rgb(0x52, 0xb1, 0xe0));
        assert_eq!(person(0), Color::rgb(0xe0, 0x52, 0x52));
    }
}
