//! What each action is to a show ([`show_mode::Class`]): part of playing
//! it, an edit, or work in the background. An action nobody thought of is
//! an edit, so it's refused in a show until somebody says it's live.

use show_mode::Class;

use crate::{Action, Effect, Entry};

/// Contracts that play the set, move this window's own view, or say who is
/// here: every action of theirs.
const LIVE: &[&str] = &[
    // A key's press comes to actions of its own, each with its class.
    "command",
    "transport",
    "transport_link",
    "perform",
    "set_playback",
    "show_mode",
    "show_log",
    "show_recording",
    "standby",
    "call",
    "clip_launch",
    "recorder",
    "video_capture",
    "automation_writing",
    "hand",
    "playback",
    // A port or a card that dies in the show is put right in the show.
    "midi_device",
    "audio_output",
    "dmx_output",
    "midi_audition",
    "session",
    "sync",
    "connection",
    "room",
    "jobs",
    "timeline",
    "mixer_view",
    "stage_camera",
    "workspace",
    "dock",
    "windows",
    "arrangement",
    "audio_editor_view",
    "midi_selection",
];

/// Of the other contracts, what's played with, by full name.
const LIVE_ONES: &[&str] = &[
    "mixer.set_volume",
    "mixer.set_pan",
    "mixer.set_width",
    "mixer.set_dual_pan",
    "mixer.set_mute",
    "mixer.set_solo",
    "mixer.solo_only",
    "mixer.clear_solo",
    "mixer.mute_all",
    "mixer.set_record_arm",
    "mixer.arm_all",
    "mixer.set_monitoring",
    "routing.set_send_level",
    "routing.set_send_mute",
    "mix_snapshot.recall_snapshot",
    "control_surface.bank_surface",
    "control_surface.go_to_zone",
    "control_surface.set_flip",
    "control_surface.hear_control",
    "light_safety.panic",
    "light_safety.clear_panic",
    "macros.run_macro",
    // Who one is, not who else is in an organisation.
    "account.sign_in",
    "account.sign_out",
    "account.switch_organisation",
    // A plug-in that crashed comes back.
    "plugin_query.reload_plugin",
    "plugin_query.close_editor",
    "signal_live.choose_song",
    "signal_live.step_section",
    "signal_live.go_to_section",
    "signal_live.play_patch",
    "signal_live.load_rig",
    "signal_live.unload_rig",
    "signal_live.play_from",
    "signal_live.choose_rig",
    "signal_live.set_live_macro",
];

/// Contracts whose work goes on beside the sound, reads too.
const BACKGROUND: &[&str] = &[
    "listen",
    "analysis",
    "comp_analysis",
    "gain_staging",
    "mix_check",
    "media_finding",
    "package",
    "project_export",
];

/// Of those, what works nothing out.
const LIGHT: &[&str] = &[
    "listen.open_live_tap",
    "listen.close_live_tap",
    "listen.read_live_taps",
    "listen.read_listen_cache",
    "listen.read_render",
    "listen.cancel_render",
    "listen.list_renders",
    "listen.read_bounce",
];

/// Writes the open song to the disk.
const SAVES: &[&str] = &["project_file.save_session", "project_file.checkpoint_session"];

/// Reads whose answer is beside the point: they play something aloud, or
/// stop a render that may be somebody else's.
const NOT_JUST_READ: &[&str] = &["listen.album", "listen.audition", "listen.cancel_render"];

/// What changes something and no sound: what an agent may do besides reading
/// while somebody listens, whoever began what. Everything else is asked of
/// the app, which holds it unless it only ends what an agent began, so an
/// action nobody thought of is held too.
const UNHEARD: &[&str] = &[
    "show_mode.start_listening",
    "project_file.save_session",
    "project_file.checkpoint_session",
    // A step begun before may be ended.
    "project_history.end_history_step",
];

impl Entry {
    /// Whether an agent may do it while somebody listens: it reads, or is
    /// one of the few that change nothing heard. A read that renders waits
    /// for its turn by itself.
    pub fn leaves_the_sound(&self) -> bool {
        let is = |names: &[&str]| {
            names
                .iter()
                .any(|name| name.split_once('.') == Some((self.name.contract, self.name.action)))
        };
        is(UNHEARD) || self.effect == Effect::Reads && !is(NOT_JUST_READ)
    }

    /// What it is to a show.
    pub fn class(&self) -> Class {
        let is = |names: &[&str]| {
            names
                .iter()
                .any(|name| name.split_once('.') == Some((self.name.contract, self.name.action)))
        };
        if BACKGROUND.contains(&self.name.contract) {
            return if is(LIGHT) { Class::Live } else { Class::Background };
        }
        if is(SAVES) {
            Class::Save
        } else if self.effect == Effect::Reads || LIVE.contains(&self.name.contract) || is(LIVE_ONES) {
            Class::Live
        } else {
            Class::Edit
        }
    }
}

impl Action {
    /// What it is to a show: a grouped mixer gesture is what it gangs.
    pub fn class(&self) -> Class {
        match self {
            Action::Grouped(project::Gesture::Gang { grouped }) => Action::Mixer(grouped.clone()).entry().class(),
            action => action.entry().class(),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;
    use alloc::vec::Vec;

    use super::*;
    use crate::CATALOG;

    fn class(name: &str) -> Class {
        crate::resolve(CATALOG, name).unwrap().class()
    }

    #[test]
    fn every_name_here_is_an_actions() {
        for name in LIVE_ONES.iter().chain(LIGHT).chain(SAVES).chain(NOT_JUST_READ).chain(UNHEARD) {
            assert!(CATALOG.iter().any(|entry| entry.name.to_string() == **name), "{name}");
        }
        for contract in LIVE.iter().chain(BACKGROUND) {
            assert!(CATALOG.iter().any(|entry| entry.name.contract == *contract), "{contract}");
        }
    }

    #[test]
    fn what_plays_the_set_is_live_and_what_changes_the_song_is_not() {
        for name in [
            "perform.next_song",
            "transport.stop",
            "mixer.set_volume",
            "recorder.start_recording",
            "hand.go",
            "light_safety.panic",
            "read.get_project",
            "edit_read.bars",
        ] {
            assert_eq!(class(name), Class::Live, "{name}");
        }
        for name in [
            "item.remove_item",
            "track.remove_track",
            "history.undo",
            "setlist.move_entry",
            "effects.add_block",
            "project_file.open_session",
            "plugin_query.open_editor",
            "key_bindings.bind",
            "marker.move_marker",
        ] {
            assert_eq!(class(name), Class::Edit, "{name}");
        }
        for name in ["listen.start_bounce", "listen.analyze_setlist", "comp_analysis.rank_takes"] {
            assert_eq!(class(name), Class::Background, "{name}");
        }
        assert_eq!(class("project_file.save_session"), Class::Save);
    }

    /// A show's faders work in a show, and aren't an agent's to move while
    /// somebody listens.
    #[test]
    fn what_changes_the_song_or_what_plays_doesnt_leave_the_sound() {
        let leaves = |name: &str| crate::resolve(CATALOG, name).unwrap().leaves_the_sound();
        for name in [
            "mixer.set_volume",
            "mixer.set_solo",
            "routing.set_send_level",
            "mix_snapshot.recall_snapshot",
            "macros.run_macro",
            "hand.go",
            "command.play",
            "transport.stop",
            "audio_output.choose_output",
            "gain_staging.match_loudness",
            "track.rename_track",
            "listen.audition",
            // Somebody else's, maybe: the app says.
            "listen.cancel_render",
            "jobs.cancel_job",
            "show_mode.stop_listening",
        ] {
            assert!(!leaves(name), "{name}");
        }
        for name in [
            "read.get_project",
            "listen.start_bounce",
            "mix_check.check_mix",
            "project_file.save_session",
        ] {
            assert!(leaves(name), "{name}");
        }
    }

    #[test]
    fn nothing_that_destroys_is_live_but_a_take_started_again() {
        let destroys: Vec<_> = CATALOG
            .iter()
            .filter(|entry| entry.effect == Effect::Destroys && entry.class() == Class::Live)
            .map(|entry| entry.name.to_string())
            .filter(|name| !name.starts_with("command."))
            .collect();
        assert_eq!(destroys, ["recorder.restart_recording"]);
    }
}
