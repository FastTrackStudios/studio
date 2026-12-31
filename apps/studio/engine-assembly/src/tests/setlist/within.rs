//! Moves within a song of the set, rendered (#1013): the click has every
//! beat across a vamp, a jump and a hand-over, and a stop is on its frame.

use super::*;

/// A beat at 240, a bar of four, frames.
pub(super) const BEAT: usize = RATE as usize / 4;

/// `Songs/<name>/` at 240: Intro 2 bars (its second bar's end 2 s), Verse 2,
/// Chorus 2, Outro 1: 7 s; with a constant tone all through if `tone`.
pub(super) fn sectioned(engine: &Engine, songs: &Path, name: &str, tone: Option<f32>) {
    use project::Project as _;
    let folder = make_song_at(engine, songs, name, 240.0);
    for (id, name, start, end) in [
        (1, "Intro", 0.0, 2.0),
        (2, "Verse", 2.0, 4.0),
        (3, "Chorus", 4.0, 6.0),
        (4, "Outro", 6.0, 7.0),
    ] {
        engine
            .project
            .execute(
                marker::MarkerAction::AddRegion {
                    region: marker::Region::new(marker::MarkId(id), start, end, name),
                }
                .into(),
            )
            .unwrap();
    }
    if let Some(level) = tone {
        write_wav(&folder.join("Media/tone.wav"), level, 7 * RATE);
        let actions = [
            serde_json::json!({"action": "add_track", "track": {"id": 1, "name": "Tone"}}),
            serde_json::json!({"action": "add_item", "item": {"id": 1, "track": 1, "kind": "audio", "position": 0.0, "length": 7.0, "data": {"source": "Media/tone.wav"}}}),
        ];
        for action in actions {
            by_name(engine, action).unwrap();
        }
    }
    engine.save().unwrap();
}

/// A set of `One` and `Two`, open and playing with the click `on`.
pub(super) fn playing(tone: Option<f32>, click: bool) -> (Engine, tempfile::TempDir) {
    playing_on(engine(), tone, click)
}

/// [`playing`], on `engine`.
pub(super) fn playing_on(engine: Engine, tone: Option<f32>, click: bool) -> (Engine, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    for name in ["One", "Two"] {
        sectioned(&engine, &folders.songs, name, tone);
    }
    engine.open_setlists(folders);
    let run = |json| by_name(&engine, json).unwrap();
    run(serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"}));
    for song in ["one", "two"] {
        run(serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": song}}));
    }
    run(serde_json::json!({"action": "open_setlist", "setlist": "gig"}));
    run(serde_json::json!({"action": "set_metronome", "on": click}));
    run(serde_json::json!({"action": "play_setlist"}));
    (engine, root)
}

/// The left side of the next `seconds`.
pub(super) fn hear(engine: &Engine, seconds: f64) -> Vec<f32> {
    let mut samples = Vec::new();
    engine.render_into((seconds * f64::from(RATE)) as u64, &mut samples).unwrap();
    samples.iter().step_by(2).copied().collect()
}

/// `seconds` of the set heard, looked at every 50 ms as a window does.
pub(super) fn on(engine: &Engine, seconds: f64) -> Vec<f32> {
    let mut heard = Vec::new();
    for _ in 0..(seconds * 20.0).round() as usize {
        engine.link_tick(0);
        heard.extend(hear(engine, 0.05));
    }
    engine.link_tick(0);
    heard
}

pub(super) fn at(engine: &Engine) -> f64 {
    use transport::Transport as _;
    let state = engine.transport.sent();
    state.position_at(engine.transport.now()).0 as f64 / f64::from(RATE)
}

#[test]
fn the_click_has_every_beat_once_across_a_vamp_a_jump_and_a_hand_over() {
    let (engine, _root) = playing(None, true);
    let run = |json| by_name(&engine, json).unwrap();
    let mut heard = hear(&engine, 2.6);
    run(serde_json::json!({"action": "vamp_section"}));
    // Round twice: 2.6 to 4, 2 to 4, 2 to 3.1.
    heard.extend(hear(&engine, 4.5));
    assert!((at(&engine) - 3.1).abs() < 1e-3, "{}", at(&engine));
    run(serde_json::json!({"action": "release_vamp"}));
    run(serde_json::json!({"action": "jump_to_section", "section": 4, "when": "end_of_section"}));
    run(serde_json::json!({"action": "set_live", "on": true}));
    // 0.9 to the verse's end, the outro's second, then into the next song.
    heard.extend(hear(&engine, 2.9));
    let set = engine.performer().unwrap().performance().unwrap();
    assert_eq!((set.current, set.vamping, set.queued), (EntryId(2), None, None));
    assert!((at(&engine) - 1.0).abs() < 1e-3, "{}", at(&engine));
    let clicks = onsets(&heard);
    assert_eq!(clicks.len(), 40, "ten seconds of four a second: {clicks:?}");
    for (n, click) in clicks.iter().enumerate() {
        assert!(click.abs_diff(n * BEAT) <= 1, "beat {n} at {click}");
    }
}

#[test]
fn a_set_stopped_at_a_sections_end_is_faded_to_nothing_on_its_frame() {
    let (engine, _root) = playing(Some(0.5), false);
    let run = |json| by_name(&engine, json).unwrap();
    let before = hear(&engine, 2.5);
    let level = before[RATE as usize];
    assert!(level > 0.1, "{level}");
    run(serde_json::json!({"action": "stop_set_at", "when": "end_of_section", "fade_ms": 1000}));
    let heard = hear(&engine, 3.0);
    // It ends 1.5 s on, faded over the last of them.
    let frame = |seconds: f64| (seconds * f64::from(RATE)) as usize;
    assert!((heard[frame(0.4)] - level).abs() < 1e-3);
    assert!((heard[frame(1.0)] - level / 2.0).abs() < 1e-2, "{}", heard[frame(1.0)]);
    assert!(heard[frame(1.5) - 1].abs() < 1e-3);
    assert!(heard[frame(1.5)..].iter().all(|sample| *sample == 0.0));
    assert!((at(&engine) - 4.0).abs() < 1e-6, "{}", at(&engine));
    // Played again it's as loud as it was.
    run(serde_json::json!({"action": "play_setlist"}));
    assert!((hear(&engine, 0.5)[frame(0.4)] - level).abs() < 1e-3);
}

#[test]
fn a_count_in_clicks_its_bars_with_the_metronome_off_and_no_more() {
    let (engine, _root) = playing(None, false);
    let run = |json| by_name(&engine, json).unwrap();
    hear(&engine, 2.1);
    run(serde_json::json!({"action": "next_section", "when": "end_of_section"}));
    run(serde_json::json!({"action": "count_in", "bars": 1}));
    let clicks = onsets(&hear(&engine, 3.4));
    // From 3 s to 4 s, heard from 2.1 s on.
    let first = (0.9 * f64::from(RATE)) as usize;
    assert_eq!(clicks.len(), 4, "{clicks:?}");
    for (n, click) in clicks.iter().enumerate() {
        assert!(click.abs_diff(first + n * BEAT) <= 1, "count {n} at {click}");
    }
}
