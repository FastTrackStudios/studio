#[cfg(not(feature = "phone"))]
mod accent;
mod agent_asks;
mod agent_do;
mod another_song;
mod app;
mod audio_editor;
mod bays;
mod browsing;
mod came_back;
mod chart_keys;
mod claims;
#[cfg(feature = "showcase")]
mod closed_there;
pub(crate) mod common;
mod copy_merge;
mod dock_actions;
mod drawn_copy;
mod drum_edit;
mod effects_not_running;
mod exports;
mod gestures;
mod grouped_move;
#[cfg(feature = "showcase")]
mod harness;
#[cfg(feature = "showcase")]
mod ignition_alone;
mod inspector;
mod item_effects;
#[cfg(feature = "window")]
mod kept_view;
mod keyboard;
mod keys;
mod laptop;
mod late_parts;
mod launcher;
mod layout;
mod library;
#[cfg(feature = "showcase")]
mod lights;
#[cfg(feature = "showcase")]
mod lights_link;
mod long;
mod macros;
mod mastering;
mod midi_editor;
mod midi_point;
mod midi_together;
mod missing_media;
mod mix_check;
mod mixer_point;
mod moved_song;
mod no_hit_markers;
mod old_live_doc;
mod old_session_sync;
mod open_over;
mod overlap;
mod own_song;
mod own_windows;
mod passes;
#[cfg(feature = "showcase")]
mod phone;
mod progress;
mod recording_together;
mod render_window;
mod rerenders;
mod reverted_step;
mod review;
mod saved_whole;
mod seeing;
#[cfg(feature = "showcase")]
mod setlist_everywhere;
mod setlist_import;
mod setlist_show;
mod settings_page;
#[cfg(feature = "showcase")]
mod showcase;
#[cfg(feature = "showcase")]
mod signal;
mod socket_session;
mod songs_drive;
mod stage_keys;
mod staging;
#[cfg(not(feature = "phone"))]
mod status_bar;
mod strip_lists;
#[cfg(feature = "showcase")]
mod threads;
mod together;
mod toolbars;
mod tuning_editor;
mod two_studios;
mod typed_words;
#[cfg(feature = "showcase")]
mod uncovered;
mod unwritten;
pub(crate) mod window_point;
mod workflows;
mod your_tools;

/// What `env!("CARGO_TARGET_TMPDIR")` is to an integration test (cargo defines it for those only): `target/tmp`.
#[allow(dead_code, reason = "some of the tests that use it are behind features")]
pub(crate) fn target_tmpdir() -> &'static str {
    let exe = std::env::current_exe().expect("the test program's own path");
    let target = exe.ancestors().nth(3).expect("target/<profile>/deps/<test program>");
    Box::leak(target.join("tmp").to_string_lossy().into_owned().into_boxed_str())
}
