//! The tools of a view, in the window (#1138): [`host::Host`] decides which
//! tool an input goes to and what follows (pure, tested); [`Marks`] draws
//! the tools' marks with the look's pages, inside the view's content, in
//! its coordinates; [`Shared`] is the handle a view keeps.
//!
//! A view takes part by publishing its `tool::Geometry`, keeping a
//! [`Shared`] host, turning its pointer and key events into
//! [`host::Raw`] in its own coordinates, and doing what the
//! [`host::Effects`] say: show the cursor, draw the preview (its actions
//! applied to a copy of its document), write the commit as one undo step.

pub mod host;

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use theme::current::use_look;
use theme::pages::Values;
use tool::{Mark, Value};

/// A view's tools, shared between its handlers and what it draws.
pub struct Shared<A>(pub Rc<RefCell<host::Host<A>>>);

impl<A> Clone for Shared<A> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<A> PartialEq for Shared<A> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<A> Shared<A> {
    #[must_use]
    pub fn new(host: host::Host<A>) -> Shared<A> {
        Shared(Rc::new(RefCell::new(host)))
    }
}

/// A mark's fields, as its page is handed them.
fn values(mark: &Mark) -> Values {
    mark.fields.iter().fold(Values::new(), |values, (name, value)| match value {
        Value::Flag(on) => values.flag(name, *on),
        Value::Num(n) => values.num(name, *n),
        Value::Text(text) => values.text(name, text),
    })
}

/// The tools' marks, each drawn by its page of the look (a page no pack
/// draws shows nothing), placed in the view's content coordinates. Each
/// carries `data-tool` and `data-mark`, what scripts and tests find it by;
/// a mark with a hit area shows its cursor.
#[component]
pub fn Marks(marks: Vec<(String, Mark)>) -> Element {
    let look = use_look();
    rsx! {
        for (tool, mark) in marks.iter() {
            {
                let svg = look
                    .pages
                    .draw(&mark.page, (mark.rect.w, mark.rect.h), &values(mark), &format!("{tool}-{}", mark.name), look.chrome.text, &mut |_, _| {})
                    .map(|drawn| drawn.svg)
                    .unwrap_or_default();
                let cursor = mark.hit.as_ref().map_or("inherit", |hit| hit.cursor.as_str());
                let events = if mark.hit.is_some() { "auto" } else { "none" };
                rsx! {
                    div {
                        key: "{tool}-{mark.name}",
                        "data-tool": "{tool}",
                        "data-mark": "{mark.name}",
                        style: "position:absolute; left:{mark.rect.x}px; top:{mark.rect.y}px; width:{mark.rect.w}px; height:{mark.rect.h}px; \
                                line-height:0; cursor:{cursor}; pointer-events:{events}; z-index:20;",
                        dangerous_inner_html: "{svg}",
                    }
                }
            }
        }
    }
}
