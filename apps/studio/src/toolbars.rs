//! The window's toolbars, as REAPER's: a toolbar is a list of items, and
//! each slot of the window shows one (the owner, 2026-12-15). The slots:
//!
//!   Top    the row under the title bar, across the arrangement (its zoom
//!          is the arrangement's own, at the row's right)
//!   Track  over the track panel, the ruler's height: what acts on tracks
//!          and the ruler's global tracks
//!   Tcp    in the track panel under the last track, scrolled with the
//!          tracks (REAPER's TCP toolbar): a new track where tracks go
//!
//! Which toolbar a slot shows is chosen here, per slot for now; choosing
//! one per screenset or mode, and keeping your own, come with commands as
//! items (an item that runs a named action, as a key binding does).

use dioxus::prelude::*;

use crate::screen::Screen;

/// A place in the window a toolbar is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Top,
    Track,
    Tcp,
}

/// What a toolbar holds, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Widget(Widget),
    /// A thin line between groups.
    Separator,
    /// Room that grows: what follows sits at the right.
    Spacer,
}

/// A control with its own behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Widget {
    /// A new track at the end.
    AddTrack,
    /// A marker where the edit cursor is (`command.insert_marker`).
    InsertMarker,
    /// The ruler's global tracks open or condensed (Logic's).
    GlobalTracks,
    /// A new track at the end, as a large + under the last one (the TCP
    /// toolbar's): plain to see where tracks go.
    NewTrackBelow,
    /// Every track's automation shown or hidden (its envelope lanes and its
    /// button for them; hidden by default).
    Automation,
}

/// A toolbar: its name and its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolbar {
    pub name: &'static str,
    pub items: Vec<Item>,
}

/// The toolbar `slot` shows.
#[must_use]
pub fn toolbar(slot: Slot) -> Toolbar {
    match slot {
        // Automation shown or hidden; the arrangement's zoom at its right.
        Slot::Top => Toolbar {
            name: "Arrange",
            items: vec![Item::Widget(Widget::Automation)],
        },
        Slot::Tcp => Toolbar {
            name: "Track panel",
            items: vec![Item::Widget(Widget::NewTrackBelow)],
        },
        Slot::Track => Toolbar {
            name: "Tracks",
            items: vec![
                Item::Widget(Widget::AddTrack),
                Item::Widget(Widget::InsertMarker),
                Item::Spacer,
                Item::Widget(Widget::GlobalTracks),
            ],
        },
    }
}

/// The toolbar `slot` shows, drawn.
#[component]
pub fn ToolbarHere(slot: Slot) -> Element {
    let screen: Screen = use_context();
    let items = toolbar(slot).items;
    rsx! {
        for (n, item) in items.into_iter().enumerate() {
            {
                match item {
                    Item::Spacer => rsx! { div { key: "{n}", style: "flex:1 1 0; min-width:0;" } },
                    Item::Separator => rsx! { div { key: "{n}", style: "flex:none; width:1px; height:16px; margin:0 4px; background:#2e3036;" } },
                    Item::Widget(widget) => rsx! { WidgetHere { key: "{n}", widget, screen: crate::screen::ScreenHandle(screen.clone()) } },
                }
            }
        }
    }
}

/// One widget, as its toolbar draws it.
#[component]
fn WidgetHere(widget: Widget, screen: crate::screen::ScreenHandle) -> Element {
    let screen = screen.0;
    if widget == Widget::NewTrackBelow {
        let adding = screen.clone();
        return rsx! {
            document::Style { ".fts-new-track:hover {{ border-color: #6b7079; border-style: solid; background: #24262b; }}" }
            div {
                "data-toolbar-widget": "{widget:?}",
                title: "New track",
                class: "fts-new-track",
                style: "flex:none; width:26px; height:26px; display:flex; align-items:center; justify-content:center; border-radius:7px; \
                        border:1px dashed #3a3c42; background:transparent; cursor:pointer;",
                onclick: move |_| {
                    let edit = timeline_view_model::gesture::add_track(&adding.project.peek());
                    adding.run(edit);
                },
                svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                    path { d: "M8 3v10M3 8h10", fill: "none", stroke: "#9ca0a8", stroke_width: "1.8", stroke_linecap: "round" }
                }
            }
        };
    }
    let (title, lit, glyph, press): (&str, bool, &str, Callback<()>) = match widget {
        Widget::AddTrack => {
            let adding = screen.clone();
            (
                "New track",
                false,
                "M8 3.5v9M3.5 8h9",
                Callback::new(move |()| {
                    let edit = timeline_view_model::gesture::add_track(&adding.project.peek());
                    adding.run(edit);
                }),
            )
        }
        Widget::InsertMarker => {
            let marking = screen.clone();
            (
                "Insert a marker at the edit cursor",
                false,
                "M5 13.5V2.5M5 2.5h6.5l-1.8 2.5 1.8 2.5H5",
                Callback::new(move |()| marking.run_named("command.insert_marker")),
            )
        }
        Widget::NewTrackBelow => unreachable!("drawn above"),
        Widget::Automation => {
            let lit = screen.timeline.read().view.automation;
            let turning = screen.clone();
            (
                if lit { "Hide automation" } else { "Show automation" },
                lit,
                "M2 11.5 5.5 6l3 3.5L14 3",
                Callback::new(move |()| {
                    let on = !turning.timeline.peek().view.automation;
                    turning.run(timeline::TimelineAction::ShowAllAutomation { on }.into());
                }),
            )
        }
        Widget::GlobalTracks => {
            let mut open = screen.ruler_open;
            let lit = open();
            (
                if lit {
                    "Fold the global tracks into the ruler"
                } else {
                    "Open the global tracks (tempo, signature, key, chords)"
                },
                lit,
                if lit { "M4 10l4-4 4 4" } else { "M4 6l4 4 4-4" },
                Callback::new(move |()| open.toggle()),
            )
        }
    };
    let (bg, ink) = if lit { ("#3b82f6", "#ffffff") } else { ("#1f2024", "#c9ccd2") };
    rsx! {
        div {
            "data-toolbar-widget": "{widget:?}",
            title: "{title}",
            style: "flex:none; width:24px; height:16px; display:flex; align-items:center; justify-content:center; border-radius:4px; border:1px solid #2e3036; background:{bg}; cursor:pointer;",
            onclick: move |_| press.call(()),
            svg { width: "14", height: "14", view_box: "0 0 16 16", style: "width:14px; height:14px;",
                path { d: glyph, fill: "none", stroke: ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_toolbar_shows_or_hides_the_automation() {
        assert_eq!(toolbar(Slot::Top).items, vec![Item::Widget(Widget::Automation)]);
    }

    #[test]
    fn the_tcp_toolbar_offers_a_new_track_under_the_last() {
        assert_eq!(toolbar(Slot::Tcp).items, vec![Item::Widget(Widget::NewTrackBelow)]);
    }

    #[test]
    fn the_track_toolbar_adds_a_track_and_opens_the_global_tracks_at_its_right() {
        let items = toolbar(Slot::Track).items;
        assert_eq!(items.first(), Some(&Item::Widget(Widget::AddTrack)));
        assert_eq!(items.last(), Some(&Item::Widget(Widget::GlobalTracks)));
        assert!(items.contains(&Item::Spacer), "the global tracks' button at the right");
    }
}
