//! What a player changes over a song of the set, rendered (#1011).

use super::{
    within::{BEAT, at, hear, playing, sectioned},
    *,
};

const fn frame(milliseconds: usize) -> usize {
    RATE as usize / 1_000 * milliseconds
}

#[test]
fn a_stem_trimmed_and_muted_is_heard_without_a_step_and_the_song_is_as_it_was() {
    let (engine, root) = playing(Some(0.5), false);
    let run = |json| by_name(&engine, json).unwrap();
    let file = || walk(&root.path().join("Songs/One"));
    let (song, on_disk) = (project::Project::state(&*engine.project), file());
    let before = hear(&engine, 1.0);
    let level = before[frame(900)];
    assert!(level > 0.1, "{level}");
    run(serde_json::json!({"action": "set_stem_level", "stem": "tone", "db": -6.0}));
    let trimmed = hear(&engine, 0.5);
    let quieter = trimmed[frame(400)];
    assert!((quieter / level - 0.5012).abs() < 0.005, "{quieter} of {level}");
    run(serde_json::json!({"action": "set_stem_mute", "stem": "Tone", "muted": true}));
    let muted = hear(&engine, 0.5);
    assert!(muted[frame(400)..].iter().all(|sample| sample.abs() < 1e-5));
    run(serde_json::json!({"action": "reset_stems"}));
    let back = hear(&engine, 0.5);
    assert!((back[frame(400)] - level).abs() < 1e-3);
    let all: Vec<f32> = [&before[frame(500)..], &trimmed, &muted, &back].concat();
    let step = all.windows(2).map(|at| (at[1] - at[0]).abs()).fold(0.0, f32::max);
    assert!(step < level / 20.0, "a click of {step}");
    assert_eq!(project::Project::state(&*engine.project), song);
    engine.save().unwrap();
    assert_eq!(file(), on_disk, "the song's session file is byte for byte as it was");
}

/// The files of the song in `folder` but its history, read.
fn walk(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .filter(|file| file.is_file() && !file.file_name().unwrap().to_string_lossy().starts_with('.'))
        .map(|file| (file.clone(), std::fs::read(file).unwrap()))
        .collect();
    files.sort();
    files
}

/// The pitch of a tone, Hz: the middle one of the lengths of its cycles,
/// each from where it crosses nought upwards.
fn pitch(heard: &[f32]) -> f64 {
    let crossed = heard.windows(2).enumerate().filter(|(_, at)| at[0] <= 0.0 && at[1] > 0.0);
    let places: Vec<f64> = crossed.map(|(n, at)| n as f64 + f64::from(at[0] / (at[0] - at[1]))).collect();
    let mut cycles: Vec<f64> = places.windows(2).map(|at| at[1] - at[0]).collect();
    cycles.sort_by(f64::total_cmp);
    f64::from(RATE) / cycles[cycles.len() / 2]
}

#[test]
fn a_nudged_tempo_moves_the_click_from_the_bar_line_on_and_keeps_the_pitch() {
    let (engine, _root) = playing(None, true);
    let run = |json| by_name(&engine, json).unwrap();
    let mut heard = hear(&engine, 1.3);
    run(serde_json::json!({"action": "nudge_tempo", "percent": 10.0}));
    heard.extend(hear(&engine, 2.7));
    // The next bar line is 2 s: beats a quarter second apart to it, a tenth
    // as many more a second after it.
    let clicks = onsets(&heard);
    let faster = BEAT as f64 / 1.1;
    for (n, click) in clicks.iter().enumerate() {
        let due = if n <= 8 {
            (n * BEAT) as f64
        } else {
            (8 * BEAT) as f64 + (n - 8) as f64 * faster
        };
        assert!((*click as f64 - due).abs() <= 2.0, "beat {n} at {click}, not {due}");
    }
    assert_eq!(clicks.len(), 17);
    assert!((at(&engine) - 4.2).abs() < 1e-3, "{}", at(&engine));

    // A tone recorded at 440 is one still.
    let root = tempfile::tempdir().unwrap();
    let folders = Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = super::engine();
    sectioned(&engine, &folders.songs, "One", Some(0.5));
    let file = folders.songs.join("One/Media/tone.wav");
    let spec = hound::WavReader::open(&file).unwrap().spec();
    let mut wav = hound::WavWriter::create(&file, spec).unwrap();
    for n in 0..7 * RATE {
        let sample = (f64::from(n) * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() as f32 * 0.5;
        wav.write_sample(sample).unwrap();
    }
    wav.finalize().unwrap();
    // One that hasn't the file as it was in memory.
    drop(engine);
    let engine = super::engine();
    engine.open_setlists(folders);
    let run = |json| by_name(&engine, json).unwrap();
    run(serde_json::json!({"action": "create_setlist", "id": "gig", "name": "Gig"}));
    run(serde_json::json!({"action": "add_entry", "setlist": "gig", "piece": {"kind": "song", "song": "one"}}));
    run(serde_json::json!({"action": "open_setlist", "setlist": "gig"}));
    run(serde_json::json!({"action": "set_metronome", "on": false}));
    run(serde_json::json!({"action": "play_setlist"}));
    let own = pitch(&hear(&engine, 1.0)[frame(200)..]);
    run(serde_json::json!({"action": "nudge_tempo", "percent": 10.0}));
    let nudged = hear(&engine, 3.0);
    let kept = pitch(&nudged[frame(1_500)..frame(2_500)]);
    assert!((own - 440.0).abs() < 1.0 && (kept - 440.0).abs() < 2.0, "{own}, then {kept}");
    assert!((at(&engine) - 4.2).abs() < 1e-3, "{}", at(&engine));
}

#[test]
fn a_pad_in_the_songs_key_carries_over_into_the_next_song_and_goes() {
    let (engine, root) = playing(None, false);
    let run = |json| by_name(&engine, json).unwrap();
    let pads = root.path().join("Songs/Pads");
    std::fs::create_dir_all(&pads).unwrap();
    for (key, level) in [("C", 0.1), ("G", 0.2), ("A", 0.3)] {
        write_wav(&pads.join(format!("{key}.wav")), level, 4 * RATE);
    }
    run(serde_json::json!({"action": "set_entry_key", "setlist": "gig", "entry": 1, "key": {"root": 7, "minor": false}}));
    run(serde_json::json!({"action": "set_entry_pad", "setlist": "gig", "entry": 1, "pad": "Pads"}));
    run(serde_json::json!({"action": "set_entry_transition", "setlist": "gig", "entry": 1, "transition": {"pad": {"fade_ms": 500}}}));
    run(serde_json::json!({"action": "set_live", "on": true}));
    let heard = hear(&engine, 9.0);
    assert_eq!(engine.performer().unwrap().performance().unwrap().current, EntryId(2));
    // Nothing till its last bar, at 6 s; up by its end, at 7 s; through the
    // hand-over; gone half a second into the next.
    let near = |ms, level: f32| assert!((heard[frame(ms)] - level).abs() < 0.01, "{ms} ms: {}", heard[frame(ms)]);
    assert!(heard[..frame(5_990)].iter().all(|sample| *sample == 0.0));
    // At an equal power: 3 dB under halfway up.
    near(6_500, 0.2 * std::f32::consts::FRAC_1_SQRT_2);
    near(6_990, 0.2);
    near(7_000, 0.2);
    assert!(heard[frame(7_600)..].iter().all(|sample| sample.abs() < 1e-5));
    let step = heard.windows(2).map(|at| (at[1] - at[0]).abs()).fold(0.0, f32::max);
    assert!(step < 0.001, "a click of {step}");
}
