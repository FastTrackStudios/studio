//! How the window's frames go, said once a second while it draws: Blitz's
//! own counters (`blitz_shell::frame_stats`), read on a thread of their own
//! so a frame stuck on the main thread still shows. Quiet while idle.

use std::time::Duration;

/// Start saying the frames, for as long as the app runs.
pub fn watch() {
    let spawned = std::thread::Builder::new().name("frame-stats".to_owned()).spawn(|| {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = blitz_shell::frame_stats::snapshot();
            if now.fps == 0 && now.update_worst_ms < 8.0 && now.in_frame_ms < 250 {
                continue;
            }
            tracing::info!(
                fps = now.fps,
                mean_ms = now.mean_ms,
                worst_ms = now.worst_ms,
                update_worst_ms = now.update_worst_ms,
                in_frame_ms = now.in_frame_ms,
                layers = now.layers,
                again_animating = now.again_animating,
                again_widgets = now.again_widgets,
                again_unsettled = now.again_unsettled,
                "studio-ios: frames"
            );
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(error = %why, "studio-ios: no frame stats");
    }
}
