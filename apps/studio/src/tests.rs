mod common;
mod app;
mod bays;
mod big_song;
mod chart_keys;
mod your_tools;
mod agent_do;
mod dock_actions;
mod gestures;
#[cfg(feature = "showcase")]
mod harness;
mod keys;
mod launcher;
mod layout;
mod library;
#[cfg(feature = "showcase")]
mod lights;
#[cfg(feature = "showcase")]
mod lights_link;
mod audio_editor;
mod tuning_editor;
mod midi_editor;
mod effects_not_running;
mod missing_media;
mod midi_point;
mod mixer_point;
mod old_live_doc;
mod old_session_sync;
#[cfg(feature = "showcase")]
mod phone;
mod progress;
mod recording_together;
mod rerenders;
mod seeing;
mod setlist_show;
mod stage_keys;
mod staging;
mod strip_lists;
#[cfg(feature = "showcase")]
mod showcase;
#[cfg(feature = "showcase")]
mod signal;
mod socket_session;
#[cfg(feature = "showcase")]
mod threads;
mod together;
mod settings_page;
mod toolbars;
mod two_studios;
mod render_window;
mod drawn_copy;
mod drum_edit;
mod agent_asks;
mod window_point;

/// What `env!("CARGO_TARGET_TMPDIR")` is to an integration test (cargo defines it for those only): `target/tmp`.
#[allow(dead_code, reason = "some of the tests that use it are behind features")]
fn target_tmpdir() -> &'static str {
    let exe = std::env::current_exe().expect("the test program's own path");
    let target = exe.ancestors().nth(3).expect("target/<profile>/deps/<test program>");
    Box::leak(target.join("tmp").to_string_lossy().into_owned().into_boxed_str())
}
