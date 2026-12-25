//! The open chart shared by a link: whoever has the link opens it in a
//! browser, to look or to edit, with no account of their own. The app makes
//! and keeps the links ([`Links`]); this is where one is asked for, copied
//! and taken back.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use app_frame::look::{DIM, FAINT, INK, RIM};
use dioxus::prelude::*;

use crate::state::Keyflow;
use crate::supply::Copier;

/// A link to a chart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// What it's taken back by.
    pub id: String,
    pub address: String,
    /// Whoever has it may edit, not only look.
    pub edits: bool,
    /// It opens more than the chart: what that's called.
    pub beyond: Option<String>,
}

/// What the app answers, when it can.
pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// Makes and keeps the links to charts (the app's). `from`: where the chart is kept.
pub trait Links {
    /// Whether a chart kept there is one links can be made to: a device's own isn't.
    fn holds(&self, from: &str) -> bool;
    /// Whether links can be made here: until it's known that they can,
    /// nothing is said of them.
    fn are_offered(&self) -> Pin<Box<dyn Future<Output = bool>>>;
    /// The links there are to the chart, the newest first.
    fn made(&self, from: &str) -> Answer<Vec<Link>>;
    /// A new one.
    fn make(&self, from: &str, title: &str, edits: bool) -> Answer<Link>;
    /// The link `id` opens nothing any more.
    fn take_back(&self, from: &str, id: &str) -> Answer<()>;
}

/// What makes and keeps them: equal to itself only.
#[derive(Clone)]
pub struct Sharing(pub Rc<dyn Links>);

impl PartialEq for Sharing {
    fn eq(&self, other: &Sharing) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// `links` with `new` among them, first.
fn with(links: &[Link], new: &Link) -> Vec<Link> {
    let others = links.iter().filter(|link| link.id != new.id).cloned();
    std::iter::once(new.clone()).chain(others).collect()
}

/// Info's part for it: the links there are, and new ones.
#[component]
pub fn ShareChoice() -> Element {
    let keyflow: Keyflow = use_context();
    let sharing = use_memo(move || keyflow.supply.read().as_ref().and_then(|supply| supply.sharing.clone()));
    let from = use_memo(move || keyflow.chart.read().from.clone());
    let mut links = use_signal(Vec::<Link>::new);
    let mut asking = use_signal(|| false);
    let mut copied = use_signal(|| None::<String>);
    let mut offered = use_signal(|| false);
    let mut said = keyflow.said;
    // Asked again for each chart: an answer that comes for the last one is passed over.
    use_effect(move || {
        let from = from();
        links.set(Vec::new());
        copied.set(None);
        let Some(Sharing(by)) = sharing() else { return };
        if !by.holds(&from) {
            return;
        }
        spawn(async move {
            let can = by.are_offered().await;
            if *offered.peek() != can {
                offered.set(can);
            }
            if !can {
                return;
            }
            let made = by.made(&from).await;
            if from != *keyflow.chart.peek().from {
                return;
            }
            if let Ok(made) = made {
                links.set(made);
            }
        });
    });
    let height = if keyflow.phone() { crate::arrangement::TOUCH } else { 28.0 };
    let button = format!(
        "height:{height}px; padding:0 12px; box-sizing:border-box; border-radius:8px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; \
         font-size:12px; font-weight:700; cursor:pointer;"
    );
    let size = if keyflow.phone() { 12 } else { 10 };
    let heading = rsx! {
        div { style: "font-size:{size}px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:14px 0 8px;", "Share" }
    };
    let Some(Sharing(by)) = sharing() else { return rsx! {} };
    if !offered() || !by.holds(&from()) {
        return rsx! {};
    }
    let copy = move |link: &Link| {
        let id = link.id.clone();
        let mut then = move |done: bool| copied.set(done.then_some(id));
        match keyflow.supply.peek().as_ref().and_then(|supply| supply.copy.clone()) {
            Some(Copier(copy)) => then(copy(&link.address)),
            None => crate::clipboard::copy(&link.address, then),
        }
    };
    let make = {
        let by = by.clone();
        move |edits: bool| {
            if asking() {
                return;
            }
            asking.set(true);
            said.set(None);
            let (by, from, title) = (by.clone(), from(), keyflow.chart.peek().title.clone());
            spawn(async move {
                let made = by.make(&from, &title, edits).await;
                asking.set(false);
                match made {
                    Ok(link) if from == *keyflow.chart.peek().from => {
                        copy(&link);
                        let all = with(&links.peek(), &link);
                        links.set(all);
                    }
                    Ok(_) => {}
                    Err(why) => said.set(Some(why)),
                }
            });
        }
    };
    let take_back = move |id: String| {
        let (by, from) = (by.clone(), from());
        spawn(async move {
            match by.take_back(&from, &id).await {
                Ok(()) => links.write().retain(|link| link.id != id),
                Err(why) => said.set(Some(why)),
            }
        });
    };
    rsx! {
        {heading}
        div { style: "display:flex; flex-wrap:wrap; gap:6px;",
            for (edits, words) in [(false, "New view link"), (true, "New edit link")] {
                button {
                    key: "{words}",
                    "data-share": if edits { "edit" } else { "view" },
                    disabled: asking(),
                    style: "{button}",
                    onclick: {
                        let mut make = make.clone();
                        move |_| make(edits)
                    },
                    "{words}"
                }
            }
        }
        for link in links() {
            div {
                key: "{link.id}",
                "data-share-link": if link.edits { "edit" } else { "view" },
                style: "display:flex; align-items:center; gap:6px; margin-top:6px;",
                span { style: "flex:none; width:30px; font-size:12px; color:{DIM};", if link.edits { "Edit" } else { "View" } }
                if let Some(beyond) = &link.beyond {
                    span { style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{DIM};", "{beyond}" }
                }
                // There to be copied by hand where the browser refuses to.
                input {
                    readonly: true,
                    value: "{link.address}",
                    "aria-label": if link.edits { "Edit link" } else { "View link" },
                    style: "flex:1 1 0; min-width:0; height:{height}px; box-sizing:border-box; padding:0 8px; border-radius:8px; border:1px solid {RIM}; background:#131417; color:{INK}; font-size:12px;",
                }
                button {
                    style: "{button}",
                    onclick: {
                        let link = link.clone();
                        move |_| copy(&link)
                    },
                    if copied().as_ref() == Some(&link.id) { "Copied" } else { "Copy" }
                }
                button {
                    "data-share-remove": "",
                    style: "{button}",
                    onclick: {
                        let (id, take_back) = (link.id.clone(), take_back.clone());
                        move |_| take_back(id.clone())
                    },
                    "Remove"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Link, with};

    #[test]
    fn a_new_link_is_first_and_there_once() {
        let link = |id: &str| Link {
            id: id.to_owned(),
            address: format!("https://example.com/{id}"),
            edits: false,
            beyond: None,
        };
        let all = with(&[link("a"), link("b")], &link("b"));
        assert_eq!(all.iter().map(|link| link.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }
}
