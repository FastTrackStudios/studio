//! Keys: the default profile (`key-profiles`' FastTrackStudio, read into
//! the `key-bindings` contract) looked up as keys are pressed, and what a
//! binding names turned into the named actions the window's one `execute`
//! runs.
//!
//! A binding runs what its file says. A named action (`transport.play`)
//! runs as it is. A REAPER action id (`40044`, the profiles were written
//! for REAPER) is resolved here, from what the window shows now: play/stop
//! depends on whether it's playing, delete on what's selected. The ids
//! resolved are the default profile's transport and edit keys; any other
//! is said to be not served.

use actions::Action;
use item::ItemAction;
use key_bindings::{Chord, KeyBindings, Modifiers};
use project::HistoryAction;
use timeline::View;
use timeline_view_model::{Edit, gesture};

use crate::studio::named;

/// The profile the window starts with.
pub const DEFAULT_PROFILE: &str = "fasttrackstudio";

/// Every profile shipped, with the default in use.
pub fn bindings() -> KeyBindings {
    let profiles: Vec<key_bindings::Profile> = key_profiles::embedded::PROFILES
        .iter()
        .filter_map(|(slug, _)| key_profiles::embedded::profile(slug))
        .map(|loaded| loaded.profile)
        .collect();
    let active = key_profiles::embedded::profile(DEFAULT_PROFILE).map(|loaded| loaded.profile.name);
    KeyBindings::from_profiles(profiles, active)
}

/// A key as the window reports it (`"a"`, `"Z"`, `" "`, `"Enter"`,
/// `"ArrowLeft"`, `"+"`), with the modifiers held, as the profiles write
/// it: named keys in lower case (`space`, `enter`, `left`, `plus`); a
/// letter typed with Shift alone is the capital (`D`), with Ctrl, Alt or
/// the meta key it's the letter with Shift held (`<C-S-z>`); a symbol is
/// itself, its Shift already in it.
pub fn chord(key: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> Option<Chord> {
    let named = match key {
        " " => Some("space"),
        "+" => Some("plus"),
        "-" => Some("minus"),
        "Enter" => Some("enter"),
        "Escape" => Some("escape"),
        "Delete" => Some("delete"),
        "Backspace" => Some("backspace"),
        "Tab" => Some("tab"),
        "ArrowLeft" => Some("left"),
        "ArrowRight" => Some("right"),
        "ArrowUp" => Some("up"),
        "ArrowDown" => Some("down"),
        "Home" => Some("home"),
        "End" => Some("end"),
        _ => None,
    };
    let held = |shift| Modifiers { ctrl, alt, shift, meta };
    // F1 to F12, as the profiles write them (`<C-F1>`).
    if key.len() > 1 && key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) {
        return Some(Chord { key: key.into(), modifiers: held(shift) });
    }
    if let Some(name) = named {
        // `+` and `-` are symbols the profiles name: their Shift is in them.
        let symbol = matches!(key, "+" | "-");
        return Some(Chord { key: name.into(), modifiers: held(shift && !symbol) });
    }
    let mut chars = key.chars();
    let (Some(one), None) = (chars.next(), chars.next()) else {
        // Shift, Control and the like: not a key the profiles bind here.
        return None;
    };
    if one.is_alphabetic() {
        let plain = !(ctrl || alt || meta);
        return Some(if plain {
            Chord { key: one.to_string(), modifiers: held(false) }
        } else {
            Chord { key: one.to_lowercase().to_string(), modifiers: held(shift) }
        });
    }
    Some(Chord { key: one.to_string(), modifiers: held(false) })
}

/// What the window shows now, which some keys depend on.
#[derive(Debug, Clone, PartialEq)]
pub struct Now {
    pub playing: bool,
    /// The transport repeats (loops).
    pub looping: bool,
    /// This person's time selection: where repeat loops when turned on.
    pub time_selection: Option<timeline::Range>,
    pub edit_cursor: f64,
    /// A bar's length in seconds.
    pub bar: f64,
    pub selected_items: Vec<item::ItemId>,
    pub view: View,
}

/// The named actions a REAPER action id asks for, now: one step. `None`
/// for an id this window doesn't serve.
pub fn reaper(id: &str, now: &Now) -> Option<Vec<Action>> {
    let edit = |edit: Edit| match edit {
        Edit::Project(action) => named(action),
        Edit::Timeline(action) => Some(action.into()),
        Edit::Transport(action) => Some(action.into()),
        // No key asks for several at once, or of the engine.
        Edit::Together(_) | Edit::Engine(_) => None,
    };
    Some(match id {
        // Play/stop, to the start, the edit cursor a bar back or on.
        "40044" | "40042" | "40161" | "40838" | "40837" => {
            vec![edit(gesture::transport_command(id, now.playing, now.edit_cursor, now.bar)?)?]
        }
        // Record (the default profile's `r`): start, or stop with the takes in.
        "1013" => vec![recording::RecorderAction::ToggleRecording.into()],
        // Repeat on or off (the default profile's `c`).
        // Turned on over a time selection, the loop is the selection (REAPER's
        // loop points linked to the time selection).
        "1068" => match (now.looping, now.time_selection) {
            (false, Some(range)) => vec![
                transport::TransportAction::SetLoopRange { start: range.start, end: range.end }.into(),
                transport::TransportAction::SetLooping { on: true }.into(),
            ],
            (looping, _) => vec![transport::TransportAction::SetLooping { on: !looping }.into()],
        },
        "40029" => vec![HistoryAction::Undo.into()],
        "40030" => vec![HistoryAction::Redo.into()],
        // Remove the selected items (REAPER's "Delete" and "Remove items"), as one step.
        "40006" | "40697" => now.selected_items.iter().map(|id| ItemAction::RemoveItem { id: *id }.into()).collect(),
        "1012" => vec![edit(gesture::zoom_by(&now.view, 1.25))?],
        "1011" => vec![edit(gesture::zoom_by(&now.view, 0.8))?],
        // REAPER's "Load screenset 1" to 10 (the REAPER profile's Ctrl+F1 to
        // F10): the workspace's screenset in that slot.
        _ if screenset_slot(id).is_some() => {
            let slot = screenset_slot(id)?;
            vec![workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Slot(slot) }.into()]
        }
        _ => return None,
    })
}

/// The slot REAPER's "Load screenset N" (40454 to 40463) loads.
fn screenset_slot(id: &str) -> Option<u8> {
    let id: u32 = id.parse().ok()?;
    (40454..=40463).contains(&id).then(|| (id - 40453) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(chord: Chord) -> String {
        key_bindings::Keys(vec![chord]).to_string()
    }

    #[test]
    fn keys_are_named_as_the_profiles_write_them() {
        let k = |key, ctrl, alt, shift| keys(chord(key, ctrl, alt, shift, false).expect("a key"));
        assert_eq!(k(" ", false, false, false), "<space>");
        assert_eq!(k(" ", false, false, true), "<S-space>");
        assert_eq!(k("z", true, false, false), "<C-z>");
        assert_eq!(k("Z", true, false, true), "<C-S-z>", "Ctrl+Shift+Z is z with both held");
        assert_eq!(k("D", false, false, true), "D", "Shift+D alone is the capital");
        assert_eq!(k("+", false, false, true), "<plus>", "+'s Shift is in it");
        assert_eq!(k("Delete", false, false, false), "<delete>");
        assert_eq!(k("ArrowLeft", false, false, false), "<left>");
        assert!(chord("Shift", false, false, true, false).is_none(), "a modifier alone is no key");
    }

    fn now(playing: bool) -> Now {
        Now { playing, looping: false, time_selection: None, edit_cursor: 4.0, bar: 2.0, selected_items: vec![item::ItemId(10), item::ItemId(11)], view: View::default() }
    }

    #[test]
    fn play_stop_depends_on_whether_it_plays() {
        assert_eq!(reaper("40044", &now(false)), Some(vec![transport::TransportAction::Play.into()]));
        assert_eq!(reaper("1013", &now(false)), Some(vec![recording::RecorderAction::ToggleRecording.into()]), "r records");
        assert_eq!(reaper("1068", &now(false)), Some(vec![transport::TransportAction::SetLooping { on: true }.into()]), "c repeats");
        let selected = Now { time_selection: Some(timeline::Range { start: 2.0, end: 4.0 }), ..now(false) };
        assert_eq!(
            reaper("1068", &selected),
            Some(vec![transport::TransportAction::SetLoopRange { start: 2.0, end: 4.0 }.into(), transport::TransportAction::SetLooping { on: true }.into()]),
            "over the time selection"
        );
        assert_eq!(reaper("40044", &now(true)), Some(vec![transport::TransportAction::Stop.into()]));
    }

    #[test]
    fn delete_removes_every_selected_item_and_undo_redo_are_history() {
        assert_eq!(reaper("40697", &now(false)).map(|actions| actions.len()), Some(2));
        assert_eq!(reaper("40029", &now(false)), Some(vec![HistoryAction::Undo.into()]));
        assert_eq!(reaper("40030", &now(false)), Some(vec![HistoryAction::Redo.into()]));
    }

    #[test]
    fn reapers_load_screenset_keys_recall_the_workspaces_screenset_in_that_slot() {
        let recall = |slot| Some(vec![workspace::WorkspaceAction::RecallScreenset { screenset: workspace::ScreensetRef::Slot(slot) }.into()]);
        assert_eq!(reaper("40454", &now(false)), recall(1));
        assert_eq!(reaper("40456", &now(false)), recall(3));
        assert_eq!(reaper("40463", &now(false)), recall(10));
        assert_eq!(reaper("40464", &now(false)), None);
        assert_eq!(keys(chord("F3", true, false, false, false).expect("an F-key")), "<C-F3>");
    }

    #[test]
    fn zoom_keys_zoom_and_unknown_ids_are_not_served() {
        assert!(matches!(reaper("1012", &now(false)).as_deref(), Some([Action::Timeline(_)])));
        assert_eq!(reaper("99999", &now(false)), None);
    }
}
