//! The window: app-shell's `AppShell` (the title strip, the window's
//! buttons) around the control bar, the toolbar row, the sidebars, the
//! centre and the status line, each slot filled as the [`Layout`] says
//! from the app's [`Registry`].

use app_shell::{Theme, WindowId, ui::AppShell};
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
/// - `control_bar`: the bar under the strip (the transport, the clock).
/// - `layout` and `registry`: the toolbar row, the sidebars and the status
///   line. [`Layout::CENTRE_ONLY`] draws the centre alone.
/// - `children`: the centre.
/// - `over`: drawn over everything after the shell (menus dropped from the
///   bars).
///
/// `phone`: a phone-sized window, with no strip and no control bar (a
/// phone has no title bar, and every point of height is the page's).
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
    children: Element,
) -> Element {
    let top_bar = phone.then(|| rsx! {});
    // The window's width, where the platform measures it: the sidebars give
    // the centre its room ([`Layout::fitted`]).
    let viewport: Option<app_shell::ui::ViewportSize> = try_use_context();
    let layout = viewport.map_or(layout, |app_shell::ui::ViewportSize(size)| layout.fitted(size().0));
    let shown = |slot: Slot| layout.slot(slot).showing().and_then(|id| registry.get(id).copied());
    let (toolbar, left, right, status) = (shown(Slot::Toolbar), shown(Slot::Left), shown(Slot::Right), shown(Slot::Status));
    let sides = left.is_some() || right.is_some();
    let (left_w, right_w) = (layout.left.width, layout.right.width);
    rsx! {
        AppShell { title, window, top_bar, keymap, theme: theme(grounds),
            if let Some(inside) = inside {
                {inside}
            }
            div { style: "position:relative; flex:1; width:100%; height:100%; display:flex; flex-direction:column;",
                if !phone {
                    div { "data-control-bar": "", style: "flex:none; height:{CONTROL_BAR_H}px; display:flex; background:{grounds.bar}; border-bottom:2px solid {grounds.seam};",
                        if let Some(bar) = control_bar {
                            {bar}
                        }
                    }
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
                        div { "data-slot": "centre", style: "position:relative; flex:1 1 0; min-width:0; min-height:0;", {children} }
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
