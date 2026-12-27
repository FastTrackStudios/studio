//! REAPER Main section shortcuts and numeric action IDs. Imported scripts never run.
use key_bindings::{Binding, Chord, Context, Keys, Modifiers, Profile, ReaperKeys, WheelBinding, WheelMotion};

const MAIN: &[(u32, &str, &str)] = &[
    (40406, "v", "command.toggle_volume_envelope"),
    (40407, "p", "command.toggle_pan_envelope"),
    (40155, "<S-up>", "command.peaks_up"),
    (40156, "<S-down>", "command.peaks_down"),
    (40791, "z", "command.next_zero"),
    (40790, "Z", "command.previous_zero"),
    (41342, "y", "command.play_hovered_take"),
    (40037, "<", "command.shift_range_left"),
    (40038, ">", "command.shift_range_right"),
    (40108, "<C-S-n>", "command.normalize_peaks"),
    (40254, "N", "command.normalize_together"),
    (40307, "<C-delete>", "command.cut_area"),
    (41589, "<F2>", "command.toggle_inspector"),
    (40039, ",", "command.nudge_time_left"),
    (40040, ".", "command.nudge_time_right"),
    (40084, "<C-left>", "command.move_cursor_beats by=-1"),
    (40085, "<C-right>", "command.move_cursor_beats by=1"),
    (40435, "<C-l>", "command.toggle_takes"),
    (40646, "<C-S-left>", "command.previous_grid"),
    (40647, "<C-S-right>", "command.next_grid"),
    (1011, "<minus>", "command.zoom_out"),
    (1011, "<down>", "command.zoom_out"),
    (1012, "<plus>", "command.zoom_in"),
    (1012, "=", "command.zoom_in"),
    (1012, "<up>", "command.zoom_in"),
    (1013, "<C-r>", "command.toggle_recording"),
    (1068, "r", "command.toggle_repeat"),
    (1155, "<A-p>", "command.cycle_ripple"),
    (1157, "<A-s>", "command.toggle_snap"),
    (40018, "<insert>", "command.insert_media"),
    (40001, "<C-t>", "command.insert_track"),
    (40012, "s", "command.split_right"),
    (40015, "<C-A-r>", "command.open_render"),
    (40016, "<C-p>", "command.open_settings"),
    (40020, "<esc>", "command.clear_time"),
    (40023, "<C-n>", "command.new_project"),
    (40025, "<C-o>", "command.open_project"),
    (40026, "<C-s>", "project_file.save_session"),
    (40029, "<C-z>", "command.undo"),
    (40030, "<C-S-z>", "command.redo"),
    (40031, "<C-pageup>", "command.zoom_selection"),
    (40032, "g", "command.group_items"),
    (40033, "u", "command.ungroup_items"),
    (40034, "<C-g>", "command.select_groups"),
    (40035, "<C-a>", "command.select_all_items"),
    (40042, "w", "command.project_start"),
    (40042, "<home>", "command.project_start"),
    (40043, "<end>", "command.project_end"),
    (40044, "<space>", "command.play_stop"),
    (40057, "<C-c>", "command.copy_items"),
    (40059, "<C-x>", "command.cut_items"),
    (40061, "S", "command.split_selection"),
    (40073, "<enter>", "command.play_pause"),
    (40073, "<C-space>", "command.play_pause"),
    (40078, "<C-m>", "command.toggle_mixer"),
    (40102, "<S-left>", "command.extend_left"),
    (40103, "<S-right>", "command.extend_right"),
    (40104, "<left>", "command.cursor_left"),
    (40105, "<right>", "command.cursor_right"),
    (40111, "<pageup>", "command.zoom_rows_in"),
    (40111, "<C-S-up>", "command.zoom_rows_in"),
    (40112, "<C-S-down>", "command.zoom_rows_out"),
    (40112, "<pagedown>", "command.zoom_rows_out"),
    (40157, "m", "command.insert_marker"),
    (40160, "0", "command.go_to_marker number=10"),
    (40161, "1", "command.go_to_marker number=1"),
    (40162, "2", "command.go_to_marker number=2"),
    (40163, "3", "command.go_to_marker number=3"),
    (40164, "4", "command.go_to_marker number=4"),
    (40165, "5", "command.go_to_marker number=5"),
    (40166, "6", "command.go_to_marker number=6"),
    (40167, "7", "command.go_to_marker number=7"),
    (40168, "8", "command.go_to_marker number=8"),
    (40169, "9", "command.go_to_marker number=9"),
    (40172, "[", "command.previous_mark"),
    (40173, "]", "command.next_mark"),
    (40174, "R", "command.insert_region"),
    (40183, "<A-m>", "command.mute_selected_items"),
    (40251, "<A-r>", "command.toggle_routing_matrix"),
    (40285, "<C-A-down>", "command.step_track by=1 extend=false"),
    (40286, "<C-A-up>", "command.step_track by=-1 extend=false"),
    (40287, "<C-A-S-down>", "command.step_track by=1 extend=true"),
    (40288, "<C-A-S-up>", "command.step_track by=-1 extend=true"),
    (40295, "<C-pagedown>", "command.zoom_song"),
    (40318, "<C-[>", "command.previous_edge"),
    (40319, "<C-]>", "command.next_edge"),
    (40375, "<tab>", "command.next_attack"),
    (40376, "<S-tab>", "command.next_attack back=true"),
    (40454, "<F7>", "command.recall_screenset slot=1"),
    (40455, "<F8>", "command.recall_screenset slot=2"),
    (40456, "<F9>", "command.recall_screenset slot=3"),
    (40605, "?", "command.toggle_action_list"),
    (40697, "<delete>", "command.delete_selected_items"),
    (40760, "d", "command.toggle_clean_up"),
    (40906, "<C-S-m>", "command.toggle_track_manager"),
    (40916, "x", "command.crossfade_items"),
    (41157, "<C-b>", "command.toggle_media_bay"),
    (41295, "<C-d>", "command.duplicate_items"),
    (41296, "<C-S-d>", "command.smart_duplicate"),
    (41383, "<C-S-c>", "command.smart_copy"),
    (41384, "<C-S-x>", "command.smart_cut"),
    (41622, "_", "command.zoom_items"),
    (41748, "V", "command.paste_insert"),
    (42398, "<C-v>", "command.paste_items"),
    (42432, "<C-S-g>", "command.glue_items"),
    (42611, "t", "command.next_take"),
    (42612, "T", "command.previous_take"),
    (50124, "<C-A-x>", "command.toggle_browser"),
];

// Some actions have no factory shortcut but can be bound in reaper-kb.ini.
const EXTRA: &[(u32, &str)] = &[
    (40062, "command.duplicate_tracks"),
    (40036, "command.toggle_follow"),
    (40528, "command.select_items_on_selected_tracks"),
    (40717, "command.select_items_in_time_selection"),
    (40290, "command.time_selection_to_items"),
    (40757, "command.split_at_cursor"),
    (40698, "command.copy_items"),
    (40699, "command.cut_items"),
    (41305, "command.trim_start_to_cursor"),
    (41311, "command.trim_end_to_cursor"),
    (40509, "command.fade_in_to_cursor"),
    (40510, "command.fade_out_from_cursor"),
    (40548, "command.join_items"),
    (41051, "command.reverse_items"),
    (40719, "command.mute_selected_items"),
    (40280, "command.solo_selected_tracks"),
    (40281, "command.mute_selected_tracks"),
];

fn binding(keys: Keys, context: Context, action: &str) -> Binding {
    Binding {
        keys,
        context,
        run: key_profiles::bridge::call_of(action),
        description: None,
        release: None,
    }
}

/// Main keys fall back to Session where the set has no assignment.
/// Apply the user's own files and device changes last, including unbindings.
pub fn layer(mut profile: Profile, set: &ReaperKeys, personal: &Profile) -> Profile {
    // REAPER adjusts the waveform display here. Never change audio gain
    // or switch snapping while someone is trying to change a view.
    for keys in ["n", "f"] {
        let Some(keys) = Keys::parse(keys) else { continue };
        profile
            .bindings
            .retain(|b| b.keys != keys || b.context != Context::Global || personal.bindings.contains(b));
    }
    profile
        .bindings
        .retain(|b| !(b.is_held() && b.keys.to_string() == "z" && b.context == Context::Main) || personal.bindings.contains(b));
    let defaults = MAIN
        .iter()
        .filter_map(|(_, keys, action)| Some(binding(Keys::parse(keys)?, Context::Global, action)));
    for b in defaults.chain(set.bindings.iter().cloned()) {
        if personal
            .bindings
            .iter()
            .any(|p| p.keys == b.keys && (p.context == b.context || p.context == Context::Global))
        {
            continue;
        }
        profile.bindings.retain(|old| !b.replaces(old));
        profile.bindings.push(b);
    }
    profile.name = "REAPER".into();
    profile
}

fn wheel(code: u32, action: &str) -> Option<WheelBinding> {
    use WheelMotion::*;
    let (horizontal, ctrl, alt, shift) = match code {
        14588 => (false, false, false, true),
        216 => (true, false, false, false),
        14584 => (false, false, false, false),
        251 => (false, true, true, false),
        14585 => (false, true, false, false),
        218 => (true, false, true, false),
        14586 => (false, false, true, false),
        _ => return None,
    };
    let motion = match action {
        "977" => AcrossReversed,
        "988" => Across,
        "989" => Down,
        "990" => ZoomTime,
        "1000" => ZoomTracks,
        _ => return None,
    };
    Some(WheelBinding {
        horizontal,
        held: Modifiers {
            ctrl,
            alt,
            shift,
            meta: false,
        },
        motion,
    })
}

/// Wheel gestures in the Main section, overridden by the imported file.
pub fn wheels(set: &ReaperKeys) -> Vec<WheelBinding> {
    let mut result = Vec::new();
    for b in [
        (14584, "990"),
        (14585, "1000"),
        (14586, "988"),
        (216, "988"),
        (218, "990"),
        (251, "989"),
    ]
    .into_iter()
    .filter_map(|(code, id)| wheel(code, id))
    .chain(set.wheel.iter().copied())
    {
        result.retain(|old: &WheelBinding| old.horizontal != b.horizontal || old.held != b.held);
        result.push(b);
    }
    result
}

fn chord(flags: u32, code: u32) -> Option<Keys> {
    if flags & !29 != 0 {
        return None;
    }
    let held = Modifiers {
        ctrl: flags & 8 != 0,
        alt: flags & 16 != 0,
        shift: flags & 4 != 0,
        meta: false,
    };
    let text = match code {
        65..=90 if !held.shift => char::from_u32(code)?.to_ascii_lowercase().to_string(),
        48..=57 | 65..=90 => char::from_u32(code)?.to_string(),
        112..=123 => format!("F{}", code - 111),
        _ => match code {
            8 => "Backspace",
            9 => "Tab",
            13 => "Enter",
            27 => "Escape",
            32 => " ",
            33 => "PageUp",
            34 => "PageDown",
            35 => "End",
            36 => "Home",
            37 => "ArrowLeft",
            38 => "ArrowUp",
            39 => "ArrowRight",
            40 => "ArrowDown",
            45 => "Insert",
            46 => "Delete",
            186 => {
                if held.shift {
                    ":"
                } else {
                    ";"
                }
            }
            187 => {
                if held.shift {
                    "+"
                } else {
                    "="
                }
            }
            189 => {
                if held.shift {
                    "_"
                } else {
                    "-"
                }
            }
            191 => {
                if held.shift {
                    "?"
                } else {
                    "/"
                }
            }
            219 => "[",
            221 => "]",
            188 => {
                if held.shift {
                    "<"
                } else {
                    ","
                }
            }
            190 => {
                if held.shift {
                    ">"
                } else {
                    "."
                }
            }
            _ => return None,
        }
        .into(),
    };
    Some(Keys(vec![Chord::from_key(&text, held)?]))
}

#[derive(Clone, Default, PartialEq)]
pub struct Preview {
    pub set: ReaperKeys,
    pub rows: Vec<String>,
}

/// Parse numeric KEY records only. Comments, scripts and custom commands
/// are never evaluated. Unknown sections cannot spill into Main.
pub fn preview(text: &str, current: &[Binding], personal: &[Binding]) -> Preview {
    let mut out = Preview::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("KEY") => {}
            Some("SCR" | "ACT") => {
                out.rows.push(format!(
                    "No match · {}",
                    line.split('"').nth(1).unwrap_or("script or custom action")
                ));
                continue;
            }
            _ => continue,
        }
        let mut read = || words.next().unwrap_or_default();
        let (flags, code, id, section) = (read(), read(), read(), read());
        let label = line.split_once('#').and_then(|(_, s)| s.split(" : ").nth(1)).unwrap_or(code);
        let miss = format!("No match · {label} · {id}");
        let (Ok(flags), Ok(code)) = (flags.parse::<u32>(), code.parse::<u32>()) else {
            out.rows.push(miss);
            continue;
        };
        if flags == 255 && section == "0" {
            if let Some(b) = wheel(code, id) {
                let before = wheels(&out.set);
                let same = |old: &WheelBinding| old.horizontal == b.horizontal && old.held == b.held;
                let status = if before.iter().any(|old| same(old) && old.motion != b.motion) {
                    "Conflict · replace wheel"
                } else {
                    "Mapped"
                };
                out.rows.push(format!("{status} · {label} · {:?}", b.motion));
                out.set.wheel.retain(|old| !same(old));
                out.set.wheel.push(b);
            } else {
                out.rows.push(miss);
            }
            continue;
        }
        let template =
            key_bindings::NewTracks::of_reaper_command(id).map(|kind| format!("command.create_new_tracks tracks={}", kind.slug()));
        let action = match (section, id) {
            ("0", _) if template.is_some() => template.as_deref(),
            ("0", fx) if fx.starts_with("_FX") && line.contains("Insert FX: CLAP: FTS EQ (") => Some("command.insert_eq"),
            ("0", fx) if fx.starts_with("_FX") && line.contains("Insert FX: CLAP: FTS Compressor (") => Some("command.insert_compressor"),
            ("32060", "2") | ("0", "40153") => Some("command.toggle_piano_roll"),
            ("0", _) => id.parse::<u32>().ok().and_then(|number| {
                MAIN.iter()
                    .map(|&(i, _, a)| (i, a))
                    .chain(EXTRA.iter().copied())
                    .find(|(i, _)| *i == number)
                    .map(|r| r.1)
            }),
            _ => None,
        };
        let (Some(keys), Some(action)) = (chord(flags, code), action) else {
            out.rows.push(miss);
            continue;
        };
        let context = if section == "0" { Context::Global } else { Context::Midi };
        let b = binding(keys, context, action);
        let same = |old: &&Binding| old.keys == b.keys && (old.context == b.context || old.context == Context::Global);
        if let Some(old) = personal.iter().find(same) {
            out.rows.push(format!("Conflict · {} · keep yours ({})", b.keys, old.run.name));
            continue;
        }
        let status = out
            .set
            .bindings
            .iter()
            .rev()
            .chain(current)
            .find(same)
            .filter(|old| old.run != b.run)
            .map_or_else(|| "Mapped".into(), |old| format!("Conflict ({})", old.run.name));
        out.rows.push(format!("{status} · {} · {action}", b.keys));
        out.set.bindings.retain(|old| !b.replaces(old));
        out.set.bindings.push(b);
    }
    out.rows.sort_by_key(|r| r.starts_with("No match"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_reaper_default_resolves() {
        for (_, a) in EXTRA {
            assert!(key_bindings::Command::of_call(&key_profiles::bridge::call_of(a)).is_some(), "{a}");
        }
        for (_, k, a) in MAIN {
            assert!(Keys::parse(k).is_some(), "{k}");
            assert!(
                *a == "project_file.save_session" || key_bindings::Command::of_call(&key_profiles::bridge::call_of(a)).is_some(),
                "{a}"
            );
        }
    }
    #[test]
    fn layer_is_reversible_and_keeps_personal_files_and_device_keys() {
        let factory = crate::keymaps::keymap(None).0;
        let mut personal = Profile::default();
        personal
            .bindings
            .push(binding(Keys::parse("s").unwrap(), Context::Global, "command.undo"));
        let base = key_bindings::over(factory.clone(), Some(&personal));
        let mut device = Profile::default();
        device
            .bindings
            .push(binding(Keys::parse("r").unwrap(), Context::Global, "command.redo"));
        let mapped = key_bindings::over(layer(base, &ReaperKeys::default(), &personal), Some(&device));
        let read = |k: &str| {
            mapped
                .bindings
                .iter()
                .find(|b| b.context == Context::Global && b.keys == Keys::parse(k).unwrap())
                .map(|b| b.run.name.as_str())
        };
        assert_eq!(read("s"), Some("command.undo"));
        assert_eq!(read("r"), Some("command.redo"));
        assert_eq!(read("<S-up>"), Some("command.peaks_up"));
        assert_eq!(read("<C-delete>"), Some("command.cut_area"));
        assert_eq!(factory, crate::keymaps::keymap(None).0);
        assert_eq!(Keys::parse("<F2>"), chord(1, 113));
    }

    #[test]
    fn imported_keys_protect_personal_bindings_and_never_run_scripts() {
        let personal = binding(Keys::parse("x").unwrap(), Context::Global, "command.undo");
        let p = preview(
            "KEY 1 88 40078 0\nKEY 1 69 2 32060\nKEY 255 14584 989 0\nKEY 1 49 _FXfake 0\nSCR 4 0 id \"test\"",
            &[],
            &[personal],
        );
        assert_eq!(p.set.bindings.len(), 1);
        assert_eq!(p.set.bindings[0].context, Context::Midi);
        assert_eq!(p.set.wheel[0].motion, WheelMotion::Down);
        assert!(p.rows[0].starts_with("Conflict"));
        assert_eq!(p.rows.iter().filter(|r| r.starts_with("No match")).count(), 2);
    }
}
