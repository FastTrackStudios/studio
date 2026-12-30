//! The page: the mix with its pins, the list, and the field that writes.

use std::rc::Rc;

use comment::{CommentAction, CommentId};
use dioxus::html::{ScrollLogicalPosition, ScrollToOptions};
use dioxus::prelude::*;
use mix_wave::{Lit, MixWave, Travels};

use crate::Review;
use crate::list::{self, Row, Said};
use crate::writing::Writing;

const STYLE: &str = include_str!("../assets/review.css");

/// Pixels per second on Review.
pub(crate) const SCALE: f64 = 13.0;
/// Wave height and room above it for pins, in pixels.
const WAVE: f64 = 148.0;
const OVER: f64 = 26.0;
/// A pin, px across, and how near its middle a press is its own: a finger is
/// wider than one.
const PIN: f64 = 18.0;
const NEAR: f64 = 16.0;

/// What the page's parts share.
#[derive(Clone, Copy, PartialEq)]
struct Page {
    /// Beside an arrangement, whose ruler has everyone's pins.
    beside: bool,
    /// Where the song starts, seconds.
    start: Memo<f64>,
    rows: Memo<Vec<Row>>,
    writing: Signal<Writing>,
    /// Where a finger on the wave has the song, seconds.
    finger: Signal<Option<f64>>,
    /// The comment or reply pressed: what can be done to it is under it.
    open: Signal<Option<CommentId>>,
    /// The one to bring into sight.
    show: Signal<Option<CommentId>>,
    field: Signal<Option<Rc<MountedData>>>,
    focused: Signal<bool>,
}

impl Page {
    /// Where the song is, or the finger along it.
    fn at(self, review: Review) -> f64 {
        (self.finger)().unwrap_or_else(|| (review.playhead)())
    }

    /// The same, read without following it.
    fn at_now(self, review: Review) -> f64 {
        self.finger.peek().unwrap_or_else(|| *review.playhead.peek())
    }

    fn press(mut self, review: Review, row: &Row, id: &CommentId) {
        self.open.set(Some(id.clone()));
        review.go.call(row.at);
    }

    /// The colour of whoever `said` it. One's own is the page's, except where
    /// the ruler beside it shows it too.
    fn colour(self, said: &Said) -> String {
        if said.own && !self.beside {
            "var(--rv-acc)".to_owned()
        } else {
            said.colour.clone()
        }
    }

    /// The field, to type in.
    fn focus(mut self, active: bool) {
        self.focused.set(active);
        let field = self.field.peek().clone();
        spawn(async move {
            if let Some(field) = field {
                // No field to type in: it is pressed instead.
                let _ = field.set_focus(active).await;
            }
        });
    }
}

/// What the page's parts share, made and put in context; and the comment
/// that's playing.
fn use_page(review: Review, beside: bool) -> (Page, Memo<Option<CommentId>>) {
    let page = Page {
        beside,
        start: use_memo(move || progress_view_model::song(&review.project.read()).start),
        rows: use_memo(move || list::rows(&review.project.read().comments, &review.me.read())),
        writing: use_signal(Writing::default),
        finger: use_signal(|| None),
        open: use_signal(|| None),
        show: use_signal(|| None),
        field: use_signal(|| None),
        focused: use_signal(|| false),
    };
    use_context_provider(|| page);
    let playing = use_memo(move || list::playing(&page.rows.read(), page.at(review)).map(|row| row.said.id.clone()));
    // It's kept in sight, unless somebody's words are open.
    use_effect(move || {
        let mut show = page.show;
        if let Some(id) = playing().filter(|_| (review.playing)() && page.open.peek().is_none() && !*page.focused.peek()) {
            show.set(Some(id));
        }
    });
    (page, playing)
}

/// The comments on the song in [`Review`] (in context), `width` logical px
/// wide, filling the box it's in: a phone's page.
#[component]
pub fn ReviewPage(width: f64, #[props(default)] heading: Option<Element>, #[props(default)] after: Option<Element>) -> Element {
    let (page, playing) = use_page(use_context::<Review>(), false);
    let mut short = use_signal(|| false);
    rsx! {
        style { {STYLE} }
        div { class: "rv", "data-review": "",
            onpointerdown: move |_| {
                if *page.focused.peek() {
                    page.focus(false);
                }
            },
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size() {
                    short.set(size.height < WAVE + 140.);
                }
            },
            Comments { rows: page.rows, playing, after,
                if !short() {
                    {heading}
                    Mix { width }
                }
            }
            Field {}
        }
    }
}

/// The same wave beside the arrangement, where the panel has room.
#[component]
pub fn ReviewPanel() -> Element {
    let (page, playing) = use_page(use_context::<Review>(), true);
    let mut width = use_signal(|| None::<f64>);
    rsx! {
        style { {STYLE} }
        div { class: "rv beside", "data-review": "",
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size() {
                    width.set((size.height >= 360. && size.width > 1.).then_some(size.width));
                }
            },
            Comments { rows: page.rows, playing,
                if let Some(width) = width() { Mix { width } }
            }
            Field {}
        }
    }
}

/// The list, in song order.
#[component]
fn Comments(
    rows: Memo<Vec<Row>>,
    playing: Memo<Option<CommentId>>,
    #[props(default)] children: Element,
    #[props(default)] after: Option<Element>,
) -> Element {
    let page = use_context::<Page>();
    let mut show = page.show;
    rsx! {
        div { class: "rv-list",
            onresize: move |_| {
                if !page.beside && *page.focused.peek() {
                    let selected = page.open.peek().clone().or_else(|| playing.peek().clone());
                    if selected.is_some() {
                        show.set(selected);
                    }
                }
            },
            {children}
            for row in rows.read().iter().cloned() {
                CommentRow { key: "{row.said.id}", on: playing.read().as_ref() == Some(&row.said.id), row }
            }
            {after}
        }
    }
}

/// The mix with the comments' pins: a press goes to a comment or a place.
#[component]
fn Mix(width: f64) -> Element {
    let review = use_context::<Review>();
    let page = use_context::<Page>();
    let ink = theme::current::use_look().progress.section.css();
    let lit = use_memo(move || {
        let writing = page.writing.read();
        writing.lit(if writing.has_range() { page.at(review) } else { 0.0 })
    });
    let press = use_callback(move |on: f64| {
        let rows = page.rows.peek();
        // A pin stands to the right of its moment.
        match list::nearest(&rows, on - PIN / 2.0 / SCALE, NEAR / SCALE) {
            Some(row) => {
                let mut show = page.show;
                show.set(Some(row.said.id.clone()));
                page.press(review, row, &row.said.id);
            }
            None => review.go.call(on),
        }
    });
    rsx! {
        MixWave { section_colour: ink, project: review.project, playhead: review.playhead, finger: page.finger, shapes: review.shapes, width, scale: SCALE, height: WAVE, top: OVER, on_go: review.go, on_press: press,
            for row in page.rows.read().iter() {
                if let Some(until) = row.until {
                    Lit { key: "{row.said.id}-through", from: row.at, to: until, colour: page.colour(&row.said), top: OVER }
                }
            }
            if let Some((from, to)) = lit() { Lit { from, to, colour: "var(--rv-acc)", top: OVER } }
            for row in page.rows.read().iter() {
                Travels { key: "{row.said.id}", at: row.at,
                    b { class: "rv-pin", class: if row.done { "done" }, "data-review-pin": "{row.said.id}", style: "--c:{page.colour(&row.said)}", "{row.said.letter}" }
                }
            }
        }
    }
}

/// Bring the exact reply or comment into the visible part of the list.
fn use_scroll(page: Page, id: CommentId) -> Signal<Option<Rc<MountedData>>> {
    let here = use_signal(|| None::<Rc<MountedData>>);

    // Asked for before it was drawn, it's shown as soon as it is.
    use_effect(move || {
        let mut show = page.show;
        let Some(there) = here.read().clone().filter(|_| show.read().as_ref() == Some(&id)) else {
            return;
        };
        show.set(None);
        spawn(async move {
            let nearest = ScrollToOptions {
                vertical: ScrollLogicalPosition::Nearest,
                behavior: if *page.focused.peek() {
                    ScrollBehavior::Instant
                } else {
                    ScrollBehavior::Smooth
                },
                ..ScrollToOptions::default()
            };
            // Gone already: nothing to show.
            let _ = there.scroll_to_with_options(nearest).await;
        });
    });
    here
}

/// A comment: pressed, the song goes there; ticked, it's done.
#[component]
fn CommentRow(row: Row, on: bool) -> Element {
    let review = use_context::<Review>();
    let page = use_context::<Page>();
    let mut here = use_scroll(page, row.said.id.clone());
    let time = row.time((page.start)());
    let ticked = CommentAction::SetCommentDone {
        id: row.said.id.clone(),
        done: !row.done,
        by: review.me.read().clone(),
    };
    let pressed = row.clone();
    rsx! {
        div { class: "rv-comment", class: if row.done { "done" }, "data-review-comment": "{row.said.id}", "data-review-playing": "{on}", aria_current: "{on}",
            onmounted: move |event| here.set(Some(event.data())),
            onclick: move |_| page.press(review, &pressed, &pressed.said.id),
            div { class: "rv-top",
                Who { said: row.said.clone() }
                div { class: "rv-by", span { "{row.said.who}" } b { "{time}" } }
                button { class: "rv-tick", "data-review-done": "{row.done}", aria_label: "Done", aria_pressed: "{row.done}",
                    onclick: move |event| {
                        event.stop_propagation();
                        review.run.call(ticked.clone());
                    },
                    Line { d: "M5 12.5l4.5 4.5L19 7.5" }
                }
            }
            div { class: "rv-under",
                div { class: "rv-text", "data-review-go": "{row.said.id}", "{row.said.text}" }
                Does { row: row.clone(), said: row.said.clone() }
                for reply in row.replies.iter().cloned() {
                    Reply { key: "{reply.id}", row: row.clone(), said: reply }
                }
            }
        }
    }
}

/// What someone answered in `row`, on the thin line from the comment.
#[component]
fn Reply(row: Row, said: Said) -> Element {
    let review = use_context::<Review>();
    let page = use_context::<Page>();
    let (pressed, id) = (row.clone(), said.id.clone());
    let mut here = use_scroll(page, id.clone());
    rsx! {
        div { class: "rv-reply", onmounted: move |event| here.set(Some(event.data())), "data-review-reply": "{said.id}",
            onclick: move |event| {
                event.stop_propagation();
                page.press(review, &pressed, &id);
            },
            Who { said: said.clone() }
            div { class: "rv-answer",
                div { class: "rv-by", span { "{said.who}" } }
                div { class: "rv-text", "data-review-go": "{said.id}", "{said.text}" }
                Does { row: row.clone(), said: said.clone() }
            }
        }
    }
}

/// Whoever said it: their letter in their colour.
#[component]
fn Who(said: Said) -> Element {
    let colour = use_context::<Page>().colour(&said);
    rsx! { span { class: "rv-who", style: "--c:{colour}", "{said.letter}" } }
}

/// What can be done to `said`, once it's pressed.
#[component]
fn Does(row: Row, said: Said) -> Element {
    let review = use_context::<Review>();
    let page = use_context::<Page>();
    let mut writing = page.writing;
    let mut open = page.open;
    if open.read().as_ref() != Some(&said.id) {
        return rsx! {};
    }
    let (own, id) = (said.clone(), said.id.clone());
    rsx! {
        div { class: "rv-does", onclick: move |event| event.stop_propagation(),
            button { "data-review-does": "reply",
                onclick: move |_| {
                    writing.write().reply(&row);
                    page.focus(true);
                },
                "Reply"
            }
            if said.own {
                button { "data-review-does": "edit",
                    onclick: move |_| {
                        writing.write().change(own.id.clone(), own.text.clone());
                        page.focus(true);
                    },
                    "Edit"
                }
                button { "data-review-does": "delete",
                    onclick: move |_| {
                        open.set(None);
                        review.run.call(CommentAction::RemoveComment { id: id.clone(), by: review.me.peek().clone() });
                    },
                    "Delete"
                }
            }
        }
    }
}

/// A sign of one line.
#[component]
fn Line(d: &'static str) -> Element {
    rsx! {
        svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.9", stroke_linecap: "round", stroke_linejoin: "round",
            path { d }
        }
    }
}

/// The keys back to the window, where it has any of its own.
fn rest(review: Review) {
    if let Some(rest) = review.rest {
        rest.call(());
    }
}

/// The field that writes, at the page's foot.
#[component]
fn Field() -> Element {
    let review = use_context::<Review>();
    let page = use_context::<Page>();
    let Page {
        mut writing,
        mut field,
        mut open,
        mut show,
        ..
    } = page;
    let asks = use_memo(move || writing.read().asks(page.at(review), (page.start)()));
    let mut send = move || {
        let at = page.at_now(review);
        let sent = writing
            .write()
            .send(&review.project.peek(), review.me.peek().clone(), review.today.call(()), at);
        if let Some((id, action)) = sent {
            open.set(None);
            show.set(Some(id));
            review.run.call(action);
            if !page.beside {
                page.focus(false);
            }
            rest(review);
        }
    };
    let now = writing.read();
    rsx! {
        div { class: "rv-write", onpointerdown: move |event| event.stop_propagation(),
            input { "data-review-write": "", r#type: "text", value: "{now.text}", placeholder: "{asks}", aria_label: "{asks}", autocomplete: "off", enterkeyhint: "send",
                onmounted: move |event| field.set(Some(event.data())),
                onfocus: move |_| { let mut focused = page.focused; focused.set(true); writing.write().begin(page.at_now(review)); },
                onblur: move |_| { let mut focused = page.focused; focused.set(false); writing.write().rest(); },
                oninput: move |event| writing.write().typed(event.value(), page.at_now(review)),
                onkeydown: move |event| {
                    // A field's keys are its own, never the window's shortcuts.
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => send(),
                        "Escape" => rest(review),
                        _ => {}
                    }
                },
            }
            if now.is_new() {
                button { "data-review-range": "", aria_label: "Comment on a range", aria_pressed: "{now.has_range()}", onclick: move |_| writing.write().press_range(page.at_now(review)),
                    Line { d: "M5 5v14M19 5v14M5 12h14" }
                }
            } else {
                button { "data-review-stop": "", aria_label: "Back to a new comment", onclick: move |_| writing.set(Writing::default()),
                    Line { d: "M6 6l12 12M18 6L6 18" }
                }
            }
            if !now.text.trim().is_empty() {
                button { class: "rv-send", "data-review-send": "", aria_label: "Send", onclick: move |_| send(),
                    Line { d: "M12 19V5M6 11l6-6 6 6" }
                }
            }
        }
    }
}
