//! The Mac's menu bar: File, Edit, View, Transport and Window, each item a
//! named action the main window runs, as a key binding does (the owner,
//! 2026-12-15). New and Open live in File, not on the window's bar.
//!
//! The bar is made as the app launches, before any window: a pick goes to
//! the main window's screen, which registers itself as it mounts
//! ([`use_menu_target`]), and runs inside that window's runtime.

use std::cell::RefCell;
use std::rc::Rc;

use app_shell::menu::{Menu, MenuBar, MenuItem, Standard};
use dioxus::prelude::*;

use crate::screen::Screen;

/// A pick the screen does itself rather than as an action by name.
const NEW: &str = "studio.new_session";
const OPEN: &str = "studio.open_session";
const SETTINGS: &str = "studio.settings";
const AUDIO_SETTINGS: &str = "studio.settings_audio";

/// The menu bar. Shortcuts only on ⌘ chords: a plain key is the window's
/// own binding (Space plays wherever the focus is).
#[must_use]
pub fn bar() -> MenuBar {
    let action = MenuItem::action;
    MenuBar {
        menus: vec![
            Menu::new(
                "File",
                vec![
                    action(NEW, "New Session…", Some("CmdOrCtrl+N")),
                    action(OPEN, "Open Session…", Some("CmdOrCtrl+O")),
                ],
            ),
            Menu::new(
                "Edit",
                vec![
                    action("command.undo", "Undo", Some("CmdOrCtrl+Z")),
                    action("command.redo", "Redo", Some("CmdOrCtrl+Shift+Z")),
                    MenuItem::Separator,
                    action("command.select_all_items", "Select All", Some("CmdOrCtrl+A")),
                    action("command.clear_selection", "Select None", None),
                    MenuItem::Separator,
                    action("command.split_at_cursor", "Split at Edit Cursor", None),
                    action("command.delete_selected_items", "Delete", None),
                    action("command.insert_marker", "Insert Marker", None),
                ],
            ),
            Menu::new(
                "View",
                vec![
                    action("command.toggle_mixer", "Mixer", None),
                    MenuItem::Separator,
                    action("command.toggle_media_bay", "Project Media Bay", None),
                    action("command.toggle_fx_bay", "FX Bay", None),
                    action("command.toggle_track_manager", "Track Manager", None),
                    MenuItem::Separator,
                    action("command.zoom_in", "Zoom In", None),
                    action("command.zoom_out", "Zoom Out", None),
                    action("command.zoom_song", "Zoom to Song", None),
                    action("command.toggle_snap", "Snap", None),
                    MenuItem::Separator,
                    action(SETTINGS, "Settings…", Some("CmdOrCtrl+Comma")),
                    action(AUDIO_SETTINGS, "Audio Settings…", Some("CmdOrCtrl+Shift+Comma")),
                ],
            ),
            Menu::new(
                "Transport",
                vec![
                    action("command.play_stop", "Play / Stop", None),
                    action("command.toggle_recording", "Record", None),
                    action("command.toggle_repeat", "Loop", None),
                    action("command.toggle_metronome", "Click", None),
                    MenuItem::Separator,
                    action("command.go_to_start", "Go to Start", None),
                    action("command.go_to_end", "Go to End", None),
                ],
            ),
            Menu::new(
                "Window",
                vec![
                    MenuItem::Standard(Standard::Minimize),
                    MenuItem::Standard(Standard::Zoom),
                    MenuItem::Standard(Standard::Fullscreen),
                    MenuItem::Separator,
                    MenuItem::Standard(Standard::BringAllToFront),
                ],
            ),
        ],
    }
}

/// The platform's own menus for the window `window`, for the kit's menus
/// to pop up there (a Mac's): every dropdown the window draws, native.
pub fn use_native_menus(window: app_shell::WindowId) {
    let windows = try_use_context::<app_shell::ui::Windows>();
    use_context_provider(move || {
        components::NativeMenus(Rc::new(
            move |rows: Vec<components::MenuRow>, at: (f64, f64), told: Box<dyn FnOnce(Option<usize>)>| {
                let Some(windows) = windows.as_ref() else { return false };
                windows.0.popup_menu(
                    &window,
                    native_menu(&rows),
                    at,
                    Box::new(move |id: Option<String>| told(id.and_then(|id| id.parse().ok()))),
                )
            },
        ))
    });
}

/// The kit's `rows` as the platform's menu: each pickable one's id its
/// index (in `components::flatten`'s count, a submenu's rows straight
/// after it); a heading and what's only read, shown and not picked; a
/// submenu, the platform's own.
#[must_use]
pub fn native_menu(rows: &[components::MenuRow]) -> Menu {
    Menu::new("", native_items(rows, 0))
}

/// `rows` as the platform's items, the first numbered `first`.
fn native_items(rows: &[components::MenuRow], first: usize) -> Vec<MenuItem> {
    use components::MenuRow;
    let mut next = first;
    rows.iter()
        .map(|row| {
            let n = next;
            next += components::flatten(std::slice::from_ref(row)).len();
            (n, row)
        })
        .map(|(n, row)| match row {
            MenuRow::Submenu { label, rows } => MenuItem::Submenu(Menu::new(label.clone(), native_items(rows, n + 1))),
            MenuRow::Heading(label) => MenuItem::Action {
                id: n.to_string(),
                label: label.clone(),
                shortcut: None,
                enabled: false,
            },
            MenuRow::Item { label, checked, enabled } => MenuItem::Check {
                id: n.to_string(),
                label: label.clone(),
                checked: *checked,
                enabled: *enabled,
            },
            MenuRow::Info { label, value } => MenuItem::Action {
                id: n.to_string(),
                label: format!("{label}:  {value}"),
                shortcut: None,
                enabled: false,
            },
            MenuRow::Separator => MenuItem::Separator,
        })
        .collect()
}

/// What a pick runs: the main window's screen, in its runtime.
type Target = Rc<dyn Fn(&str)>;

thread_local! {
    // layout:allow(static) the main window's screen, for the menu bar the app made before any window (a pick arrives from the app's loop, outside every window's runtime)
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

/// What the menu bar tells of each pick: the main window runs it.
pub fn picked(id: &str) {
    let target = TARGET.with(|slot| slot.borrow().clone());
    match target {
        Some(run) => run(id),
        None => tracing::warn!(id, "menu: picked with no window to run it"),
    }
}

/// The main window's screen takes the menu bar's picks, from now on.
pub fn use_menu_target(screen: &Screen) {
    let open_settings = crate::screen::use_open_settings_on(screen);
    let screen = screen.clone();
    use_hook(move || {
        let runtime = dioxus::dioxus_vdom::Runtime::current();
        let run: Target = Rc::new(move |id: &str| {
            let screen = screen.clone();
            runtime.in_scope(ScopeId::ROOT, || match id {
                NEW => crate::launcher::press_new(&screen),
                OPEN => {
                    let mut listing = screen.sessions_menu;
                    listing.toggle();
                }
                SETTINGS => open_settings.call(None),
                AUDIO_SETTINGS => open_settings.call(Some(crate::settings::Section::Audio)),
                named => screen.run_named(named),
            });
        });
        TARGET.with(|slot| *slot.borrow_mut() = Some(run));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kit_menu_is_the_platforms_its_rows_picked_by_index() {
        use components::MenuRow;
        let menu = native_menu(&[
            MenuRow::Heading("Show".into()),
            MenuRow::item("Bars", true),
            MenuRow::Separator,
            MenuRow::Info {
                label: "Rate".into(),
                value: "48 kHz".into(),
            },
        ]);
        assert_eq!(
            menu.items[1],
            MenuItem::Check {
                id: "1".into(),
                label: "Bars".into(),
                checked: true,
                enabled: true
            }
        );
        assert_eq!(menu.items[2], MenuItem::Separator);
        assert!(matches!(&menu.items[3], MenuItem::Action { label, enabled: false, .. } if label == "Rate:  48 kHz"));
        assert!(
            matches!(&menu.items[0], MenuItem::Action { enabled: false, .. }),
            "a heading: shown, not picked"
        );
    }

    /// A submenu is the platform's own, its rows numbered straight after
    /// it as the drawn menu numbers them: a pick from inside one reads the
    /// same index either way.
    #[test]
    fn a_kit_submenu_is_the_platforms_its_rows_numbered_after_it() {
        use components::MenuRow;
        let menu = native_menu(&[
            MenuRow::item("No input", false),
            MenuRow::submenu("MIDI", vec![MenuRow::submenu("Keys", vec![MenuRow::item("Channel 1", true)]), MenuRow::item("Pads", false)]),
            MenuRow::item("Off", false),
        ]);
        let MenuItem::Submenu(midi) = &menu.items[1] else { panic!("MIDI is a submenu: {:?}", menu.items[1]) };
        assert_eq!(midi.title, "MIDI");
        let MenuItem::Submenu(keys) = &midi.items[0] else { panic!("Keys is a submenu") };
        assert!(matches!(&keys.items[0], MenuItem::Check { id, .. } if id == "3"));
        assert!(matches!(&midi.items[1], MenuItem::Check { id, .. } if id == "4"));
        assert!(matches!(&menu.items[2], MenuItem::Check { id, .. } if id == "5"));
    }

    #[test]
    fn new_and_open_are_in_file_and_every_pick_is_named() {
        let bar = bar();
        let file = bar.menus.iter().find(|menu| menu.title == "File").expect("a File menu");
        assert_eq!(file.ids(), [NEW, OPEN]);
        for menu in &bar.menus {
            for id in menu.ids() {
                assert!(
                    id.starts_with("command.") || id.starts_with("studio."),
                    "{id} is a command or the screen's own"
                );
            }
        }
    }
}
