//! Control-side release measurement, with no window, network or device.
//! Each run opens newly generated text and a single shared audio source.

use std::{fmt::Write as _, path::Path, time::Instant};

use super::{AudioRun, Config, Output};

fn fixture(folder: &Path, tracks: usize) -> String {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut file = hound::WavWriter::create(folder.join("wave.wav"), spec).unwrap();
    for frame in 0..96_000 {
        file.write_sample(((frame as f64 * 0.05).sin() * 128.0) as i16).unwrap();
    }
    file.finalize().unwrap();
    let mut song = String::from("version 1\ntempo {bpm 120, signature 4/4}\ntracks (\n");
    for track in 1..=tracks {
        writeln!(song, "    {{id {track}, name Track{track}}}").unwrap();
    }
    song.push_str(")\nitems (\n");
    for track in 1..=tracks {
        for slice in 0..100 {
            let id = 10_000 + track * 100 + slice;
            let at = slice * 64 + ((track - 1) % 16) * 4;
            writeln!(
                song,
                "    {{id {id}, track {track}, kind audio, at {at}, length 4, data {{source \"wave.wav\"}}}}"
            )
            .unwrap();
        }
    }
    song.push_str(")\nsignal-chains (\n");
    for track in 1..=tracks {
        write!(
            song,
            "    {{owner {{track {track}}}, name \"Track\", lanes ({{name \"Main\", blocks ("
        )
        .unwrap();
        for slot in 0..4 {
            let id = 1_000_000 + track * 10 + slot;
            write!(song, " {{id \"{id}\", kind {{signal \"comp\"}}}}").unwrap();
        }
        song.push_str(")})}\n");
    }
    song.push_str(")\n");
    song
}

#[test]
#[ignore = "release measurement on a quiet machine"]
fn five_hundred_tracks_open_edit_save_and_undo() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Test.session");
    std::fs::write(&path, fixture(folder.path(), 500)).unwrap();
    let engine = AudioRun::default()
        .engine(Config {
            output: Output::Offline,
            ..Config::default()
        })
        .unwrap();
    let run = |body| {
        let request = actions::Request::from_value(serde_json::from_value(body).unwrap()).unwrap();
        let start = Instant::now();
        engine.run(request).unwrap();
        start.elapsed()
    };
    let start = Instant::now();
    engine.open(&path).unwrap();
    let open = start.elapsed();
    run(serde_json::json!({"action":"play"}));
    let wav = engine.render_wav(4096).unwrap();
    let rendered = start.elapsed();
    assert_eq!(engine.effects().len(), 2000);
    assert!(engine.effects_off().unwrap().is_empty());
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    let heard = match reader.spec().sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().any(|s| s.unwrap().abs() > 0.0001),
        hound::SampleFormat::Int => reader.samples::<i32>().any(|s| s.unwrap() != 0),
    };
    assert!(heard);
    let mut edits = Vec::new();
    for id in 10_100..10_200 {
        edits.push(run(serde_json::json!({"action":"item.set_item_mute", "id":id, "muted":true})));
        // Take pending graph changes between commands as a live device would.
        engine.render_wav(256).unwrap();
    }
    edits.sort_unstable();
    let start = Instant::now();
    engine.save().unwrap();
    let saved = start.elapsed();
    let undo = run(serde_json::json!({"action":"history.undo"}));
    let redo = run(serde_json::json!({"action":"history.redo"}));
    eprintln!(
        "open={open:?} through first render={rendered:?} edit median={:?} p99={:?} save={saved:?} undo={undo:?} redo={redo:?}",
        edits[49], edits[98]
    );
}
