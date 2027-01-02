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

/// The menu bar, every item an action by name, its shortcut the keymap's
/// (`keys`): what the window would run for that chord. Shortcuts only on
/// ⌘ (Ctrl) chords: a plain key is the window's own binding (Space plays
/// wherever the focus is).
#[must_use]
pub fn bar(keys: &key_bindings::KeyBindings) -> MenuBar {
    let action = |id: &str, label: &str| MenuItem::action(id, label, shortcut(keys, id).as_deref());
    MenuBar {
        menus: vec![
            Menu::new(
                "File",
                vec![
                    action("command.new_project", "New Session…"),
                    action("command.open_project", "Open Session or DAW project…"),
                    MenuItem::Separator,
                    action("project_file.save_session", "Save"),
                    action("command.bring_in_copy", "Bring in a Copy of This Song…"),
                    MenuItem::Separator,
                    action("command.toggle_collect", "Collect…"),
                    action("command.open_render", "Render…"),
                ],
            ),
            Menu::new(
                "Edit",
                vec![
                    action("command.undo", "Undo"),
                    action("command.redo", "Redo"),
                    MenuItem::Separator,
                    action("command.select_all_items", "Select All"),
                    action("command.clear_selection", "Select None"),
                    MenuItem::Separator,
                    action("command.split_at_cursor", "Split at Edit Cursor"),
                    action("command.cut_items", "Cut"),
                    action("command.copy_items", "Copy"),
                    action("command.paste_items", "Paste"),
                    action("command.duplicate_items", "Duplicate"),
                    action("command.duplicate_tracks", "Duplicate Tracks"),
                    action("command.align_tracks", "Align microphones…"),
                    action("command.wrap_tracks", "Wrap Tracks in Folder"),
                    action("command.dissolve_folders", "Dissolve Folders"),
                    action("command.crossfade_items", "Crossfade"),
                    action("command.join_items", "Join"),
                    action("command.reverse_items", "Reverse"),
                    action("command.print_effects", "Print MIDI Effects"),
                    action("command.delete_selected_items", "Delete"),
                    action("command.ripple_delete", "Delete and Close Up"),
                    action("command.toggle_clean_up", "Clean Up…"),
                    action("command.toggle_no_hit_markers", "Drum Markers Without a Hit…"),
                    MenuItem::Separator,
                    action("command.insert_marker", "Insert Marker"),
                    action("command.insert_section", "Section from Time Selection"),
                ],
            ),
            Menu::new("Insert", vec![action("command.insert_media", "Audio, MIDI or image file…")]),
            Menu::new(
                "View",
                vec![
                    action("command.toggle_progress_bar", "Progress Bar"),
                    action("command.toggle_big_clock", "Clock"),
                    action("command.toggle_performer", "Performer"),
                    action("command.toggle_show", "Show"),
                    action("command.toggle_takes_panel", "Takes"),
                    action("command.toggle_players", "Players"),
                    action("command.toggle_clips", "Clips"),
                    action("command.toggle_show_buttons", "Show Buttons"),
                    action("command.toggle_overview", "Overview"),
                    action("command.toggle_mixer", "Mixer"),
                    action("command.toggle_keyboard", "Keyboard"),
                    action("command.toggle_master_track", "Arrangement Master Track"),
                    action("command.toggle_mixer_master", "Mixer Master Strip"),
                    action("command.toggle_multi_tool", "Multi-tool"),
                    MenuItem::Separator,
                    action("command.toggle_media_bay", "Project Media Bay"),
                    action("command.toggle_fx_bay", "FX Bay"),
                    action("command.toggle_effect_chain", "Effect Chain"),
                    action("command.toggle_review", "Review"),
                    action("command.toggle_track_manager", "Track Manager"),
                    action("command.toggle_track_organizer", "Organize Tracks"),
                    action("command.toggle_mark_manager", "Markers"),
                    action("command.toggle_envelope_manager", "Envelope Manager"),
                    action("command.toggle_routing_matrix", "Routing Matrix"),
                    action("command.toggle_mix_check", "Mix Check"),
                    action("command.toggle_performance", "Performance Meter"),
                    action("command.toggle_action_list", "Action List…"),
                    MenuItem::Separator,
                    action("command.zoom_in", "Zoom In"),
                    action("command.zoom_out", "Zoom Out"),
                    action("command.zoom_song", "Zoom to Song"),
                    action("command.toggle_snap", "Snap"),
                    MenuItem::Separator,
                    action("command.open_settings", "Settings…"),
                    action("command.open_audio_settings", "Audio Settings…"),
                ],
            ),
            Menu::new(
                "Transport",
                vec![
                    action("command.play_stop", "Play / Stop"),
                    action("command.toggle_recording", "Record"),
                    action("command.toggle_repeat", "Loop"),
                    action("command.toggle_metronome", "Click"),
                    MenuItem::Separator,
                    action("command.go_to_start", "Go to Start"),
                    action("command.go_to_end", "Go to End"),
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
            Menu::new(
                "Help",
                vec![
                    action("command.show_start_here", "Show Start Here"),
                    action("command.open_example_song", "Open the Example Song"),
                    action("command.bring_old_settings", "Bring Old Studio's Settings…"),
                ],
            ),
        ],
    }
}

/// The menu's text for the first ⌘ (Ctrl) chord bound to `name`
/// (`CmdOrCtrl+Shift+Z`); none when only plain keys or sequences are.
fn shortcut(keys: &key_bindings::KeyBindings, name: &str) -> Option<String> {
    keys.keys_for(name).into_iter().find_map(accelerator)
}

/// One chord with ⌘ or Ctrl held, as a menu writes it.
fn accelerator(keys: &key_bindings::Keys) -> Option<String> {
    let [chord] = keys.0.as_slice() else { return None };
    let held = chord.modifiers;
    if !(held.ctrl || held.meta) {
        return None;
    }
    let key = match chord.key.as_str() {
        "," => "Comma".to_owned(),
        "plus" => "Plus".to_owned(),
        "minus" => "-".to_owned(),
        "space" => "Space".to_owned(),
        one if one.chars().count() == 1 => one.to_uppercase(),
        _ => return None,
    };
    let shift = if held.shift { "Shift+" } else { "" };
    let alt = if held.alt { "Alt+" } else { "" };
    Some(format!("CmdOrCtrl+{shift}{alt}{key}"))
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
            MenuRow::Dotted { label, checked, .. } => MenuItem::Check {
                id: n.to_string(),
                label: label.clone(),
                checked: *checked,
                enabled: true,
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
    // layout:allow(static) consulted on the main thread before the native window is destroyed
    static CLOSE: RefCell<Option<Rc<dyn Fn() -> bool>>> = const { RefCell::new(None) };
    static TARGET: RefCell<Option<Target>> = const { RefCell::new(None) };
}

/// A compositor disconnect can skip the window close event.
pub(crate) fn clear_target() {
    drop(TARGET.take());
    drop(CLOSE.take());
}

pub(crate) fn can_close() -> bool {
    CLOSE.with(|slot| slot.borrow().as_ref().is_none_or(|ask| ask()))
}

/// What the menu bar tells of each pick: the main window runs it.
pub fn picked(id: &str) {
    let target = TARGET.with(|slot| slot.borrow().clone());
    match target {
        Some(run) => run(id),
        None => tracing::warn!(id, "menu: picked with no window to run it"),
    }
}

/// The main window's screen takes the menu bar's picks, from now on; another
/// window's (not `main`) takes none.
pub fn use_menu_target(screen: &Screen, main: bool) {
    let screen = screen.clone();
    use_hook(move || {
        if !main {
            return;
        }
        let runtime = dioxus::dioxus_vdom::Runtime::current();
        let main = screen.clone();
        let root = runtime.clone();
        CLOSE.with(|slot| *slot.borrow_mut() = Some(Rc::new(move || root.in_scope(ScopeId::ROOT, || crate::closing::request(&main)))));
        let run: Target = Rc::new(move |id: &str| {
            let screen = screen.clone();
            // The key a menu shows comes here, not to the window (⌘A, ⌘X).
            let by_key = screen.keys.borrow().keys_for(id).into_iter().find_map(accelerator).is_some();
            if by_key
                && screen
                    .over
                    .covers()
                    .is_some_and(|covers| !crate::keys::passes(covers, &key_bindings::Context::Main, id))
            {
                return;
            }
            runtime.in_scope(ScopeId::ROOT, || screen.from(crate::studio::Source::Menu, || screen.run_named(id)));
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
            MenuRow::submenu(
                "MIDI",
                vec![
                    MenuRow::submenu("Keys", vec![MenuRow::item("Channel 1", true)]),
                    MenuRow::item("Pads", false),
                ],
            ),
            MenuRow::item("Off", false),
        ]);
        let MenuItem::Submenu(midi) = &menu.items[1] else {
            panic!("MIDI is a submenu: {:?}", menu.items[1])
        };
        assert_eq!(midi.title, "MIDI");
        let MenuItem::Submenu(keys) = &midi.items[0] else {
            panic!("Keys is a submenu")
        };
        assert!(matches!(&keys.items[0], MenuItem::Check { id, .. } if id == "3"));
        assert!(matches!(&midi.items[1], MenuItem::Check { id, .. } if id == "4"));
        assert!(matches!(&menu.items[2], MenuItem::Check { id, .. } if id == "5"));
    }

    #[test]
    fn new_and_open_are_in_file_and_every_pick_is_an_action() {
        let bar = bar(&crate::keys::bindings(None, None));
        let file = bar.menus.iter().find(|menu| menu.title == "File").expect("a File menu");
        assert_eq!(
            file.ids(),
            [
                "command.new_project",
                "command.open_project",
                "project_file.save_session",
                "command.bring_in_copy",
                "command.toggle_collect",
                "command.open_render"
            ],
            "New, Open, Save, Bring in a Copy, Collect, then Render…"
        );
        for menu in &bar.menus {
            for id in menu.ids() {
                assert!(actions::is_action(id), "{id} is an action in the catalog");
            }
        }
    }

    /// A menu shows the keymap's chord for its action, so a rebinding
    /// shows there too; a plain key or a sequence shows none.
    #[test]
    fn a_menu_items_shortcut_is_the_keymaps() {
        let bar = bar(&crate::keys::bindings(None, None));
        let shortcut = |id: &str| {
            bar.menus.iter().flat_map(|menu| menu.items.iter()).find_map(|item| match item {
                MenuItem::Action { id: found, shortcut, .. } if found == id => Some(shortcut.clone()),
                _ => None,
            })
        };
        assert_eq!(shortcut("command.undo"), Some(Some("CmdOrCtrl+Z".into())));
        assert_eq!(
            shortcut("command.redo"),
            Some(Some("CmdOrCtrl+R".into())),
            "its first chord: the keymap has Ctrl+R before Ctrl+Shift+Z"
        );
        assert_eq!(shortcut("command.open_settings"), Some(Some("CmdOrCtrl+Comma".into())));
        assert_eq!(shortcut("command.open_audio_settings"), Some(Some("CmdOrCtrl+Shift+Comma".into())));
        assert_eq!(shortcut("command.new_project"), Some(Some("CmdOrCtrl+N".into())));
        assert_eq!(shortcut("project_file.save_session"), Some(Some("CmdOrCtrl+S".into())));
        assert_eq!(shortcut("command.toggle_mixer"), Some(None), "x alone: no menu shortcut");
    }
}
