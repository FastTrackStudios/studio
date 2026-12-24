//! The window: app-shell's `AppShell` (the title strip, the window's
//! buttons) around the control bar, the toolbar row, the sidebars, the
//! centre and the status line, each slot filled as the [`Layout`] says
//! from the app's [`Registry`].

use app_shell::{
    Theme, WindowId,
    ui::{AppShell, Destination, FormFactor, PrimaryAction},
};
use dioxus::prelude::*;

use crate::look::{CONTROL_BAR_H, Grounds, STATUS_H, STRIP_H, TOOLBAR_H};
use crate::slots::{Layout, Part, Registry, Slot};

/// The shell's theme for `grounds`: a Mac's own title strip, 28 pt, the
/// traffic lights and the tabs, running on into the control bar with no
/// line between them (Logic's).
#[must_use]
pub fn theme(grounds: Grounds) -> Theme {
    Theme::dark()
        .set("--as-topbar-h", format!("{STRIP_H}px"))
        .set("--as-topbar-border", "none")
        .set("--as-topbar-bg", grounds.strip)
}

/// Fill the title strip's middle (right of the traffic lights) with
/// `render`. Call it from a component inside the [`Frame`] (its `inside`):
/// the strip is the shell's, asked for in its context.
pub fn use_strip(owner: &str, render: impl Fn() -> Element + 'static) {
    app_shell::ui::use_top_bar_span(owner, app_shell::ui::BarSpan::Middle, render);
}

/// One window of an app.
///
/// - `inside`: mounted first inside the shell, where its context is (what
///   fills the strip through [`use_strip`], the window's title).
/// - `control_bar`: the bar under the strip (the transport, the clock);
///   none: the centre has its own.
/// - `layout` and `registry`: the toolbar row, the sidebars and the status
///   line. [`Layout::CENTRE_ONLY`] draws the centre alone.
/// - `children`: the centre.
/// - `over`: drawn over everything after the shell (menus dropped from the
///   bars).
///
/// `phone`: a phone-sized window, with no strip and no control bar (a
/// phone has no title bar, and every point of height is the page's).
///
/// What an app that takes the shell's phone form adds, all of it unset by
/// default (a frame without them is drawn as it always was):
///
/// - `form`: the form the shell takes, in place of the one it measures from
///   its width (600 points): the app's rule, held for the shell too, so the
///   two never disagree.
/// - `phone_top_bar`: with `phone`, the shell's top bar in place of the
///   blank one (a [`app_shell::ui::TopBar`], its `lead` and `phone_actions`).
/// - `theme`: the shell's theme in place of the frame's own (the strip's).
/// - `destinations`, `destination`, `on_destination`, `action`, `accessory`:
///   the shell's foot on a phone: the tab pill, the one lit, the round
///   button beside it, and what docks over them.
#[allow(clippy::too_many_arguments)]
#[component]
pub fn Frame(
    title: String,
    #[props(default = WindowId::main())] window: WindowId,
    #[props(default)] phone: bool,
    #[props(default = Grounds::SESSION)] grounds: Grounds,
    inside: Option<Element>,
    control_bar: Option<Element>,
    #[props(default = Layout::CENTRE_ONLY)] layout: Layout,
    #[props(default)] registry: Registry,
    over: Option<Element>,
    /// The window's own keys (the shell's tabs, its search box); none:
    /// the shell's defaults.
    #[props(default)]
    keymap: app_shell::ui::KeymapHandle,
    form: Option<FormFactor>,
    phone_top_bar: Option<Element>,
    theme: Option<Theme>,
    #[props(default)] destinations: Vec<Destination>,
    destination: Option<String>,
    on_destination: Option<EventHandler<String>>,
    action: Option<PrimaryAction>,
    accessory: Option<Element>,
    children: Element,
) -> Element {
    let top_bar = phone.then(|| phone_top_bar.unwrap_or_else(|| rsx! {}));
    let theme = theme.unwrap_or_else(|| self::theme(grounds));
    // The window's width, where the platform measures it: the sidebars give
    // the centre its room ([`Layout::fitted`]).
    let viewport: Option<app_shell::ui::ViewportSize> = try_use_context();
    let layout = viewport.map_or(layout, |app_shell::ui::ViewportSize(size)| layout.fitted(size().0));
    let shown = |slot: Slot| layout.slot(slot).showing().and_then(|id| registry.get(id).copied());
    let (toolbar, left, right, status) = (shown(Slot::Toolbar), shown(Slot::Left), shown(Slot::Right), shown(Slot::Status));
    // Docked, the centre stands in the same place with and without sidebars:
    // one hidden or shown doesn't build the page again.
    let sides = !phone || left.is_some() || right.is_some();
    let beside = (left.is_some() || right.is_some()).then_some("centre");
    let (left_w, right_w) = (layout.left.width, layout.right.width);
    rsx! {
        AppShell { title, window, top_bar, keymap, theme, form, destinations, destination, on_destination, action, accessory,
            if let Some(inside) = inside {
                {inside}
            }
            div { style: "position:relative; flex:1; width:100%; height:100%; display:flex; flex-direction:column;",
                if let Some(bar) = control_bar.filter(|_| !phone) {
                    div { "data-control-bar": "", style: "flex:none; height:{CONTROL_BAR_H}px; display:flex; background:{grounds.bar}; border-bottom:2px solid {grounds.seam};", {bar} }
                }
                if let Some(part) = toolbar {
                    div { "data-slot": "toolbar", "data-part": part.id, style: "flex:none; height:{TOOLBAR_H}px; display:flex; align-items:center; gap:6px; padding:0 8px; overflow-x:auto; overflow-y:hidden; background:{grounds.bar}; border-bottom:1px solid {grounds.seam};",
                        PartHere { key: "{part.id}", part }
                    }
                }
                if sides {
                    div { style: "position:relative; flex:1 1 0; min-height:0; width:100%; display:flex;",
                        if let Some(part) = left {
                            div { "data-slot": "left", "data-part": part.id, style: "flex:none; width:{left_w}px; min-height:0; display:flex; flex-direction:column; overflow:hidden; background:{grounds.panel}; border-right:1px solid {grounds.rule};",
                                PartHere { key: "{part.id}", part }
                            }
                        }
                        div { "data-slot": beside, style: "position:relative; flex:1 1 0; min-width:0; min-height:0;", {children} }
                        if let Some(part) = right {
                            div { "data-slot": "right", "data-part": part.id, style: "flex:none; width:{right_w}px; min-height:0; display:flex; flex-direction:column; overflow:hidden; background:{grounds.panel}; border-left:1px solid {grounds.rule};",
                                PartHere { key: "{part.id}", part }
                            }
                        }
                    }
                } else {
                    div { style: "position:relative; flex:1 1 0; min-height:0; width:100%;", {children} }
                }
                if let Some(part) = status {
                    div { "data-slot": "status", "data-part": part.id, style: "flex:none; height:{STATUS_H}px; display:flex; align-items:center; gap:12px; padding:0 10px; background:{grounds.panel}; border-top:1px solid {grounds.rule}; font-size:11px;",
                        PartHere { key: "{part.id}", part }
                    }
                }
            }
        }
        if let Some(over) = over.filter(|_| !phone) {
            {over}
        }
    }
}

/// A part in a scope of its own: swapped for another, its state goes with it.
#[component]
fn PartHere(part: Part) -> Element {
    (part.draw)()
}
