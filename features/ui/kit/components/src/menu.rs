//! Menu — a dropdown's list of choices, dropped where it's asked for: a
//! heading over each group, a check beside what's chosen, a line between
//! groups. A row lights under the pointer and as the arrow keys move to
//! it; Enter picks it, Escape or a press outside shuts the menu.
//!
//! The list is drawn where its caller says (`left`, `top`), over a layer
//! that takes the press outside it, so a menu asked for by a right press or
//! from inside a clipped group drops where it was asked for and is never
//! cut off. Hover and the keys' highlight come from one stylesheet, as the
//! select's do.

use std::rc::Rc;

use dioxus::prelude::*;

/// The platform's own menus, where the app has them (a Mac's): a [`Menu`]
/// pops one up instead of drawing its own. Given its rows, where in the
/// window (points from its top left) and what to tell of the pick (the
/// row's index, or none when it's dismissed); `false` when it can't, and
/// the menu draws its own.
#[derive(Clone)]
pub struct NativeMenus(pub Rc<PopUp>);

/// What's told of a native menu's pick: the row's index, or none.
pub type Picked = Box<dyn FnOnce(Option<usize>)>;

/// Pops a native menu up: its rows, where, what to tell of the pick;
/// `false` when it can't.
pub type PopUp = dyn Fn(Vec<MenuRow>, (f64, f64), Picked) -> bool;

/// One row of a [`Menu`].
#[derive(Debug, Clone, PartialEq)]
pub enum MenuRow {
    /// A group's heading.
    Heading(String),
    /// A choice: `checked` draws its tick; one not `enabled` is shown, dim,
    /// and can't be picked.
    Item { label: String, checked: bool, enabled: bool },
    /// A line between groups.
    Separator,
    /// Something to read, not pick: its label dim, its value beside it (an
    /// engine's device, its latency).
    Info { label: String, value: String },
}

impl MenuRow {
    /// A choice that can be picked.
    #[must_use]
    pub fn item(label: impl Into<String>, checked: bool) -> MenuRow {
        MenuRow::Item {
            label: label.into(),
            checked,
            enabled: true,
        }
    }

    fn pickable(&self) -> bool {
        matches!(self, MenuRow::Item { enabled: true, .. })
    }
}

/// The row the keys move to from `from` (`down` or up) among `rows`' pickable
/// ones, round from the last to the first; none when none can be picked.
#[must_use]
pub fn next_row(rows: &[MenuRow], from: Option<usize>, down: bool) -> Option<usize> {
    let pickable: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| row.pickable()).map(|(n, _)| n).collect();
    let at = from.and_then(|from| pickable.iter().position(|n| *n == from));
    let next = match (at, down) {
        (None, true) => 0,
        (None, false) => pickable.len().checked_sub(1)?,
        (Some(at), true) => (at + 1) % pickable.len(),
        (Some(at), false) => (at + pickable.len() - 1) % pickable.len(),
    };
    pickable.get(next).copied()
}

/// The menu: `rows` in a list `width` wide at `left`, `top` (px, in the
/// layer it's drawn in). `on_pick` is told a picked row's index, then
/// `on_close`; a press outside or Escape tells `on_close` alone.
#[component]
pub fn Menu(
    rows: Vec<MenuRow>,
    left: f64,
    top: f64,
    #[props(default = 260.0)] width: f64,
    on_pick: EventHandler<usize>,
    on_close: EventHandler<()>,
) -> Element {
    let native = try_use_context::<NativeMenus>();
    // The platform's own, while it says it can: measured where it drops
    // (the window's points), then handed its rows.
    let mut drawn = use_signal(|| native.is_none());
    let mut lit = use_signal(|| None::<usize>);
    if !drawn() {
        let native = native.clone();
        let asked = rows.clone();
        return rsx! {
            div {
                "data-menu-native": "",
                style: "position:absolute; left:{left}px; top:{top}px; width:0; height:0;",
                onmounted: move |event| {
                    let (native, asked) = (native.clone(), asked.clone());
                    async move {
                        let Some(native) = native else { return };
                        let Ok(rect) = event.data().get_client_rect().await else {
                            drawn.set(true);
                            return;
                        };
                        // Told later, from the platform's loop: back in this
                        // window's runtime.
                        let runtime = dioxus::dioxus_vdom::Runtime::current();
                        let told: Box<dyn FnOnce(Option<usize>)> = Box::new(move |picked| {
                            runtime.in_scope(ScopeId::ROOT, || {
                                if let Some(n) = picked {
                                    on_pick.call(n);
                                }
                                on_close.call(());
                            });
                        });
                        if !(native.0)(asked, (rect.origin.x, rect.origin.y), told) {
                            drawn.set(true);
                        }
                    }
                },
            }
        };
    }
    let pick = {
        let rows = rows.clone();
        move |n: usize| {
            if rows.get(n).is_some_and(MenuRow::pickable) {
                on_pick.call(n);
                on_close.call(());
            }
        }
    };
    let keys = {
        let rows = rows.clone();
        let pick = pick.clone();
        move |event: KeyboardEvent| {
            let now = *lit.peek();
            match event.key().to_string().as_str() {
                "ArrowDown" => lit.set(next_row(&rows, now, true)),
                "ArrowUp" => lit.set(next_row(&rows, now, false)),
                "Enter" => {
                    if let Some(n) = now {
                        pick(n);
                    }
                }
                "Escape" => on_close.call(()),
                _ => return,
            }
            event.prevent_default();
            event.stop_propagation();
        }
    };
    rsx! {
        document::Style {
            r#"
                .fts-menu-item {{ color: #e5e7eb; }}
                .fts-menu-item:hover, .fts-menu-item[data-lit="true"] {{ background: #2f6fea; color: #ffffff; }}
                .fts-menu-item:hover .fts-menu-check, .fts-menu-item[data-lit="true"] .fts-menu-check {{ color: #ffffff; }}
                .fts-menu-item[data-enabled="false"] {{ color: #5d6169; background: transparent; }}
            "#
        }
        // The press outside the list shuts it.
        div { "data-menu-shade": "", style: "position:absolute; inset:0; z-index:58;", onmousedown: move |_| on_close.call(()) }
        div {
            "data-menu": "",
            tabindex: "0",
            onmounted: move |event| async move {
                // Focused as it opens: the keys are the menu's.
                let _ = event.data().set_focus(true).await;
            },
            onkeydown: keys,
            onmousedown: move |event| event.stop_propagation(),
            style: "position:absolute; left:{left}px; top:{top}px; z-index:59; width:{width}px; box-sizing:border-box; padding:5px; outline:none; \
                    border-radius:9px; background:#1d1e22; border:1px solid #34363c; box-shadow:0 10px 28px rgba(0,0,0,0.45); \
                    font-family:-apple-system, 'SF Pro Text', system-ui, sans-serif; font-size:13px;",
            for (n, row) in rows.into_iter().enumerate() {
                {
                    match row {
                        MenuRow::Heading(label) => rsx! {
                            div { key: "{n}", style: "padding:7px 10px 3px 26px; font-size:11px; font-weight:600; color:#6b7079;", "{label}" }
                        },
                        MenuRow::Separator => rsx! {
                            div { key: "{n}", style: "height:1px; margin:5px 6px; background:#34363c;" }
                        },
                        MenuRow::Info { label, value } => rsx! {
                            div { key: "{n}", "data-menu-info": "{label}", style: "height:22px; display:flex; align-items:center; gap:8px; padding:0 10px 0 26px; color:#e5e7eb;",
                                span { style: "flex:none; width:64px; color:#8b9099;", "{label}" }
                                span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; font-variant-numeric:tabular-nums;", "{value}" }
                            }
                        },
                        MenuRow::Item { label, checked, enabled } => {
                            let pick = pick.clone();
                            rsx! {
                                div {
                                    key: "{n}",
                                    class: "fts-menu-item",
                                    "data-menu-item": "{label}",
                                    "data-lit": "{lit() == Some(n)}",
                                    "data-enabled": "{enabled}",
                                    style: "height:24px; display:flex; align-items:center; gap:4px; padding:0 10px 0 6px; border-radius:5px; cursor:default;",
                                    onmouseenter: move |_| {
                                        if enabled {
                                            lit.set(Some(n));
                                        }
                                    },
                                    onclick: move |event| {
                                        event.stop_propagation();
                                        pick(n);
                                    },
                                    span { class: "fts-menu-check", style: "flex:none; width:16px; text-align:center; font-size:11px; color:#e5e7eb;", if checked { "✓" } }
                                    span { style: "flex:1 1 auto; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{label}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_move_through_the_pickable_rows_and_round() {
        let rows = vec![
            MenuRow::Heading("Show".into()),
            MenuRow::item("Bars", true),
            MenuRow::Item {
                label: "Off".into(),
                checked: false,
                enabled: false,
            },
            MenuRow::Separator,
            MenuRow::item("Time", false),
        ];
        assert_eq!(next_row(&rows, None, true), Some(1), "down from none: the first that can be picked");
        assert_eq!(next_row(&rows, Some(1), true), Some(4), "past the dim one and the line");
        assert_eq!(next_row(&rows, Some(4), true), Some(1), "round to the first");
        assert_eq!(next_row(&rows, None, false), Some(4), "up from none: the last");
        assert_eq!(next_row(&[MenuRow::Heading("x".into())], None, true), None, "nothing to pick");
    }
}
