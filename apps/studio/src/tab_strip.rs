//! The window's title strip, as Logic's: macOS's own 28 pt title bar, the
//! traffic lights at its left, and after them where Logic writes the
//! project's name, tabs: the set's songs, the one open lit, and a + that
//! opens another (the owner, 2026-12-15). The window's controls (the
//! transport, the clock, the status) are a bar of their own under it.

use dioxus::prelude::*;

use crate::screen::ScreenHandle;

/// The strip's height, points: a Mac's own title bar (Logic's).
pub const STRIP_H: f64 = app_frame::look::STRIP_H;
/// How far in the first traffic light sits, points: where macOS puts it.
pub const LIGHTS_LEFT: f64 = app_frame::look::LIGHTS_LEFT;
/// The control bar under the strip, points.
pub const CONTROL_BAR_H: f64 = app_frame::look::CONTROL_BAR_H;
/// The strip and the control bar under it, one ground: the window's top
/// reads as one bar (the owner, 2026-12-15).
pub const STRIP_GROUND: &str = app_frame::look::Grounds::SESSION.strip;
pub const BAR_GROUND: &str = app_frame::look::Grounds::SESSION.bar;
/// The dark seam under the window's top bar (Logic's).
pub const SEAM: &str = app_frame::look::Grounds::SESSION.seam;

/// A tab: what it says, its colour (`0xRRGGBB`), and the set's entry it
/// goes to (none: the window's own project, with no set).
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub title: String,
    pub colour: Option<u32>,
    pub entry: Option<setlist::EntryId>,
    pub open: bool,
}

/// The tabs `set` makes: its songs, the current one open; none in it, the
/// window's own song, called `title`.
#[must_use]
pub fn tabs(set: &setlist_bar::model::Set, title: &str) -> Vec<Tab> {
    if set.songs.is_empty() {
        return vec![Tab {
            title: title.to_owned(),
            colour: None,
            entry: None,
            open: true,
        }];
    }
    set.songs
        .iter()
        .map(|song| Tab {
            title: song.title.clone(),
            colour: Some(song.colour),
            entry: Some(song.entry.clone()),
            open: set.current.as_ref() == Some(&song.entry),
        })
        .collect()
}

/// The strip's tabs and its +, for the shell's top bar.
#[component]
pub fn TabStrip(screen: ScreenHandle, title: String) -> Element {
    let screen = screen.0;
    // As the shell's bar fills once (`use_top_bar_span`), a remount's old
    // screen may draw it once more: nothing then.
    if screen.lights_chip.try_peek().is_err() {
        return rsx! {};
    }
    rsx! { TabStripBody { screen: ScreenHandle(screen), title } }
}

/// [`TabStrip`] for a screen that's still there.
#[component]
fn TabStripBody(screen: ScreenHandle, title: String) -> Element {
    let screen = screen.0;
    let shown = tabs(&(screen.set)(), &(screen.song_name)().unwrap_or(title));
    let mut listing = screen.sessions_menu;
    let mut menu_at = screen.title_menu_at;
    let looking = screen.clone();
    let read_status = use_callback(move |()| looking.status_now());
    let open_settings = crate::screen::use_open_settings(&screen);
    rsx! {
        crate::screen::TitleDrag { style: "position:relative; width:100%; height:100%; display:flex; align-items:center; gap:2px; padding:0; min-width:0;",
            for (n, tab) in shown.into_iter().enumerate() {
                TabFace { key: "{n}", tab, screen: ScreenHandle(screen.clone()) }
            }
            app_frame::tabs::NewTab {
                title: "New, open, setlists and render",
                onpress: move |x: f64| {
                    menu_at.set(x);
                    listing.toggle();
                },
            }
            // The rest of the strip moves the window, as a title bar does.
            crate::screen::TitleSpace {}
            // Sync, MIDI and Audio at the very top right: always in sight,
            // whatever the bars under the strip show (the owner, 2026-12-15).
            div { style: "flex:none; height:100%; display:flex; align-items:stretch;",
                crate::status_icons::StatusIcons {
                    read: read_status,
                    open: screen.status_menu,
                    shown: vec![crate::status_icons::Panel::Sync, crate::status_icons::Panel::Midi, crate::status_icons::Panel::Audio],
                    on_settings: open_settings,
                }
            }
        }
    }
}

/// One tab: a press goes to its song.
#[component]
fn TabFace(tab: Tab, screen: ScreenHandle) -> Element {
    let going = screen.0.clone();
    let entry = tab.entry.clone();
    rsx! {
        app_frame::tabs::TabFace {
            title: tab.title.clone(),
            colour: tab.colour,
            open: tab.open,
            onpress: move |()| {
                if let Some(entry) = entry.clone() {
                    going.perform(setlist::PerformAction::GoToSong { entry });
                }
            },
        }
    }
}

/// The menus dropped from the window's top row, over everything: the +'s
/// (a new session, a recent one opened) under the +, and a status icon's
/// under the icons at the top right. In the window's own layer, so each
/// drops where it was asked for.
#[component]
pub fn TopMenus(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let looking = screen.clone();
    let read = use_callback(move |()| looking.status_now());
    let open_settings = crate::screen::use_open_settings_on(&screen);
    let wide = try_use_context::<crate::screen::Viewport>().map_or(1440.0, |crate::screen::Viewport(size)| size().0);
    let mut listing = screen.sessions_menu;
    let sessions = if listing() {
        crate::launcher::recent_sessions(&screen)
    } else {
        Vec::new()
    };
    let mut rows = vec![
        components::MenuRow::item("New Session…", false),
        components::MenuRow::item("Open Session or REAPER project…", false),
    ];
    let in_sets = screen.screenset_read().as_deref() == Some(crate::launcher::LAUNCHER);
    let session = crate::launch::product() == crate::launch::Product::Session;
    if session {
        rows.push(components::MenuRow::item(if in_sets { "Back to song" } else { "Setlists…" }, false));
        rows.push(components::MenuRow::item("Render…", false));
    }
    rows.push(components::MenuRow::Separator);
    rows.push(components::MenuRow::Heading("Open recent".into()));
    let first_recent = rows.len();
    if sessions.is_empty() {
        rows.push(components::MenuRow::Item {
            label: "No sessions yet".into(),
            checked: false,
            enabled: false,
        });
    }
    rows.extend(sessions.iter().map(|(title, _)| components::MenuRow::item(title.clone(), false)));
    let picking = screen.clone();
    let left = ((screen.title_menu_at)() - 12.0).clamp(8.0, (wide - SESSIONS_W - 8.0).max(8.0));
    rsx! {
        crate::status_icons::StatusMenu {
            read,
            open: screen.status_menu,
            left: (wide - crate::status_icons::STATUS_MENU_W - 8.0).max(8.0),
            top: STRIP_H,
            on_settings: move |section| open_settings.call(Some(section)),
        }
        if listing() {
            div { "data-session-list": "", style: "display:contents;",
                components::Menu {
                    rows,
                    left,
                    top: STRIP_H,
                    width: SESSIONS_W,
                    on_pick: move |n: usize| match n {
                        0 => crate::launcher::press_new(&picking),
                        1 => picking.choose_project(),
                        2 if session => crate::launcher::recall(&picking, if in_sets {crate::launcher::PROJECT} else {crate::launcher::LAUNCHER}),
                        3 if session => picking.run_named("command.open_render"),
                        n if n >= first_recent => {
                            if let Some((_, path)) = sessions.get(n - first_recent) {
                                crate::launcher::press_open(&picking, path);
                            }
                        }
                        _ => {}
                    },
                    on_close: move |()| listing.set(false),
                }
            }
        }
    }
}

/// The + menu's width, px.
const SESSIONS_W: f64 = 300.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_set_the_one_tab_is_the_project() {
        let shown = tabs(&setlist_bar::model::Set::default(), "Untitled 3");
        assert_eq!(
            shown,
            vec![Tab {
                title: "Untitled 3".into(),
                colour: None,
                entry: None,
                open: true
            }]
        );
    }
}
