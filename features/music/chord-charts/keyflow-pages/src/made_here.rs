//! What is on this device and in no account, while somebody is signed in: it
//! goes to the account only when the person says so. Asked once, on Home;
//! left unanswered it stays here, and Setlists goes on offering the move.

use std::rc::Rc;

use app_frame::look::{DIM, INK, RIM};
use dioxus::prelude::*;

use crate::parts::{ACCENT, ON_ACCENT};
use crate::state::Keyflow;

/// This device's own setlists and charts, for the app to move to `account`.
#[derive(Clone)]
pub struct MadeHere {
    /// What the account is called: the person's own name for it.
    pub account: String,
    pub sets: usize,
    pub charts: usize,
    /// It hasn't been asked yet: Home asks.
    pub asks: bool,
    /// They are on their way.
    pub moving: bool,
    /// How the move went, for as long as the window is open.
    pub said: Option<String>,
    /// The question has been shown: it isn't asked again.
    pub seen: Rc<dyn Fn()>,
    /// Moves them, the person having said so.
    pub moves: Rc<dyn Fn()>,
}

impl PartialEq for MadeHere {
    fn eq(&self, other: &MadeHere) -> bool {
        let plain = |made: &MadeHere| (made.sets, made.charts, made.asks, made.moving);
        plain(self) == plain(other) && self.account == other.account && self.said == other.said && Rc::ptr_eq(&self.moves, &other.moves)
    }
}

impl MadeHere {
    fn is_empty(&self) -> bool {
        self.sets + self.charts == 0
    }

    /// How many there are: `2 setlists and 1 chart`.
    #[must_use]
    pub fn counted(&self) -> String {
        let some = |n: usize, what: &str| match n {
            0 => None,
            1 => Some(format!("1 {what}")),
            n => Some(format!("{n} {what}s")),
        };
        let both = [some(self.sets, "setlist"), some(self.charts, "chart")];
        both.into_iter().flatten().collect::<Vec<_>>().join(" and ")
    }

    fn text(&self) -> String {
        let (counted, account) = (self.counted(), &self.account);
        let are = if self.sets + self.charts == 1 { "is" } else { "are" };
        if self.moving {
            return format!("Moving {counted} to {account}…");
        }
        let said = self.said.as_deref().unwrap_or_default();
        let here = match self.is_empty() {
            true => String::new(),
            false if self.asks => {
                format!("{counted} {are} on this device and not in {account}. They stay here unless you move them.")
            }
            false => format!("{counted} {are} on this device only."),
        };
        // A set here is opened with nobody signed in: these pages are the account's.
        let where_to = if self.sets > 0 && !self.asks {
            "Sign out to open what you set up here."
        } else {
            ""
        };
        [said, &here, where_to]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The question on Home; elsewhere (`later`) also once it's been answered.
#[component]
pub(crate) fn MadeHereNote(later: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let made = keyflow.supply.read().as_ref().and_then(|supply| supply.made_here.clone());
    let shown = made.filter(|made| made.asks || made.moving || made.said.is_some() || (later && !made.is_empty()));
    let asks = shown.as_ref().is_some_and(|made| made.asks);
    use_effect(use_reactive!(|asks| {
        let made = keyflow.supply.peek().as_ref().and_then(|supply| supply.made_here.clone());
        if let Some(made) = made.filter(|_| asks) {
            (made.seen)();
        }
    }));
    let Some(made) = shown else { return rsx! {} };
    let size = if keyflow.phone() {
        format!(
            "min-height:{}px; padding:0 18px; font:700 14px system-ui, sans-serif;",
            crate::arrangement::TOUCH
        )
    } else {
        "padding:6px 14px; font:700 12px system-ui, sans-serif;".to_owned()
    };
    let offers = !made.moving && !made.is_empty();
    let answered = move |keeps: bool| {
        let mut supply = keyflow.supply;
        let made = supply.peek().as_ref().and_then(|supply| supply.made_here.clone());
        if let Some(supply) = &mut *supply.write()
            && let Some(made) = &mut supply.made_here
        {
            made.asks = false;
        }
        if let Some(made) = made.filter(|_| !keeps) {
            (made.moves)();
        }
        // The buttons go, and would take the keyboard with them.
        keyflow.page_takes_keys();
    };
    rsx! {
        div {
            "data-made-here": if made.asks { "asks" } else { "offers" },
            role: "status",
            style: "flex:none; display:flex; align-items:center; gap:12px; flex-wrap:wrap; padding:12px 16px; border-radius:10px; border:1px solid {RIM}; background:#1D1E22; color:{INK};",
            span { style: "flex:1 1 220px; min-width:0; font-size:14px; line-height:1.4; color:{DIM};", "{made.text()}" }
            if offers {
                button {
                    "data-action": "made-here.move",
                    style: "{size} max-width:100%; overflow:hidden; text-overflow:ellipsis; border-radius:999px; border:1px solid {RIM}; background:transparent; color:{INK}; cursor:pointer;",
                    onclick: move |_| answered(false),
                    "Move them to {made.account}"
                }
            }
            if made.asks {
                button {
                    "data-action": "made-here.keep",
                    style: "{size} border-radius:999px; border:0; background:{ACCENT}; color:{ON_ACCENT}; cursor:pointer;",
                    onclick: move |_| answered(true),
                    "Keep them on this device"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(sets: usize, charts: usize) -> MadeHere {
        MadeHere {
            account: "ann@example.com".to_owned(),
            sets,
            charts,
            asks: true,
            moving: false,
            said: None,
            seen: Rc::new(|| {}),
            moves: Rc::new(|| {}),
        }
    }

    #[test]
    fn it_says_how_many_and_whose_account() {
        let text = made(2, 1).text();
        assert!(
            text.starts_with("2 setlists and 1 chart are on this device and not in ann@example.com."),
            "{text}"
        );
        assert_eq!(made(0, 1).counted(), "1 chart");
        let after = MadeHere {
            asks: false,
            said: Some("Moved to ann@example.com: 3 charts.".to_owned()),
            ..made(0, 0)
        };
        assert_eq!(after.text(), "Moved to ann@example.com: 3 charts.");
    }
}
