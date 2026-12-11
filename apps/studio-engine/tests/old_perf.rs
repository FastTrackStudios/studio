//! Old Studio's performance-meter and first-audio tests, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/perf.rs` (1: what
//! each track costs, its media and its effects, summed) and
//! `crates/studio-engine/daw/standalone/src/audio_engine/first_audio.rs`
//! (1: how long play takes to be heard).
//!
//! - Old `TrackCosts` (a table of each track's media and effect time,
//!   written by the renders) has no counterpart: the engine measures every
//!   processor (`architect::rt`'s block meters) and `engine-readings` sums
//!   them by track into the performance meter (`Engine::performance`). The
//!   test is ported as that: a track's effects summed under effects, its
//!   items under media, a track with neither costing no effect time. What
//!   changed: a track's fader is counted under its media (old: not
//!   counted), so a track with no items still has media time; and the new
//!   meter has no table, so no track is past it (old: track 4,096 and on
//!   were not counted).
//! - First audio is not built: nothing times play to the first block that
//!   is heard (old `first_audio::arm`, `observe`, the `transport.play`
//!   span's `play.first_audio_ms`). Ignored, its scenario in its doc.

mod studio_parts;
#[allow(dead_code)] // each old suite's port uses part of it
mod old_support;

use effect_chains::Owner;
use old_support::{RATE, Song};
use track::TrackId;

/// Old `a_track_sums_its_media_and_fx_and_past_the_table_is_not_counted`:
/// track 1 has an effect and no items, track 2 nothing, track 3 an item
/// and two effects. After a second played, track 1's effect time is
/// counted under effects (one effect); track 2 has no effect time; track
/// 3 has media time and both effects' time (two).
#[test]
fn a_track_sums_its_media_and_fx_and_past_the_table_is_not_counted() {
    let song = Song::new("perf-sums", 512, None);
    for track in 1..=3 {
        song.track(track, &format!("T{track}"), None);
    }
    song.effect(Owner::Track(TrackId(1)), 10, "fts:eq", &[]);
    let tone: Vec<f32> = (0..RATE).map(|n| (n as f32 * 0.05).sin() * 0.5).collect();
    song.audio(3, 3, 0.0, &tone);
    song.effect(Owner::Track(TrackId(3)), 11, "fts:eq", &[]);
    song.effect(Owner::Track(TrackId(3)), 12, "fts:eq", &[]);
    song.play_from(0.0);
    let _ = song.render(u64::from(RATE));
    let meter = song.engine().performance();
    let track = |id: u64| meter.tracks.iter().find(|track| track.track == id).cloned().expect("the track");
    let (one, two, three) = (track(1), track(2), track(3));
    assert!(one.fx_cpu_pct > 0.0 && one.fx_count == 1, "{one:?}");
    assert!(two.fx_cpu_pct == 0.0 && two.fx_count == 0, "{two:?}");
    assert!(
        three.fx_cpu_pct > 0.0 && three.fx_count == 2 && three.media_cpu_pct > 0.0,
        "{three:?}"
    );
}

/// Old `a_play_is_heard_at_its_first_loud_block_while_rolling`: play is
/// asked for (`arm`); a silent block while rolling and a loud one while
/// not rolling are not its first audio; a block with one sample of 0.25
/// (over -100 dBFS) while rolling is, and the wait for it ends `After(_)`;
/// once heard it is disarmed, so a later loud block stamps nothing.
#[test]
#[ignore = "not built: first audio (nothing times a play to its first block heard: old `first_audio`, `play.first_audio_ms`)"]
fn a_play_is_heard_at_its_first_loud_block_while_rolling() {
    unimplemented!("first_audio::arm(), observe(block, rolling), wait(..) == Heard::After(_), and disarmed once heard");
}
