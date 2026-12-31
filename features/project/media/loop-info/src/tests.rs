use super::*;

fn said(name: &str) -> (Option<f64>, Option<(u8, bool)>) {
    let info = LoopInfo::of_name(name, 3.3);
    (info.bpm, info.key.map(|key| (key.root, key.minor)))
}

#[test]
fn a_name_says_its_tempo_and_its_key() {
    assert_eq!(said("Pluck 120bpm Am.wav"), (Some(120.0), Some((9, true))));
    assert_eq!(said("pad_92.5 BPM_F#min.aif"), (Some(92.5), Some((6, true))));
    assert_eq!(said("BPM174-Reese-Bb major.wav"), (Some(174.0), Some((10, false))));
    assert_eq!(said("Bass 100bpm E"), (Some(100.0), Some((4, false))), "a root beside a tempo");
    assert_eq!(said("A Big Day.wav"), (None, None), "a word isn't a key");
    assert_eq!(said("Kick 101.wav"), (None, None), "nor any number a tempo");
}

#[test]
fn a_number_alone_is_the_tempo_of_whole_bars() {
    let two_bars_at_96 = 2.0 * 240.0 / 96.0;
    assert_eq!(LoopInfo::of_name("Break 96.wav", two_bars_at_96).bpm, Some(96.0));
    assert_eq!(LoopInfo::of_name("Break 96.wav", two_bars_at_96 + 0.4).bpm, None);
}

#[test]
fn an_acid_chunk_says_its_root_and_tempo_and_a_short_one_nothing() {
    let mut chunk = [0_u8; 24];
    chunk[0] = 0b110;
    chunk[4] = 57;
    chunk[20..].copy_from_slice(&128.0_f32.to_le_bytes());
    let info = LoopInfo::of_acid(&chunk).unwrap();
    assert_eq!((info.bpm, info.key, info.one_shot), (Some(128.0), Some(Key::major(9)), false));
    assert_eq!(LoopInfo::of_acid(&chunk[..20]), None);
    chunk[0] = 1;
    let info = LoopInfo::of_acid(&chunk).unwrap();
    assert!(info.one_shot && info.key.is_none());
    assert_eq!(info.fit(90.0, None), Fit::AS_IT_IS, "one sound is never stretched");
}

#[test]
fn a_loop_goes_to_the_song_the_shorter_way() {
    let info = |bpm, key| LoopInfo {
        bpm: Some(bpm),
        key: Some(key),
        one_shot: false,
    };
    let fit = info(120.0, Key::minor(9)).fit(90.0, Some(Key::major(0)));
    assert_eq!(fit, Fit { rate: 0.75, semitones: 0 }, "A minor sits in C major");
    let fit = info(140.0, Key::major(11)).fit(70.0, Some(Key::major(0)));
    assert_eq!(fit, Fit { rate: 1.0, semitones: 1 }, "half time, and up one");
    let fit = info(100.0, Key::major(0)).fit(100.0, Some(Key::major(7)));
    assert_eq!(fit.semitones, -5);
}

#[test]
fn it_is_heard_at_the_songs_length_and_pitch() {
    let rate = 48_000.0;
    let tone: Vec<[f32; 2]> = (0..96_000)
        .map(|at| [(core::f32::consts::TAU * 220.0 * at as f32 / rate as f32).sin() * 0.5; 2])
        .collect();
    let out = play(&tone, rate, Fit { rate: 0.8, semitones: 12 }, usize::MAX);
    assert_eq!(out.len(), 120_000);
    let middle = &out[48_000..96_000];
    let crossings = middle.windows(2).filter(|pair| pair[0][0] <= 0.0 && pair[1][0] > 0.0).count();
    assert!((435..=445).contains(&crossings), "440 Hz for a second: {crossings}");
    assert_eq!(play(&tone, rate, Fit::AS_IT_IS, 10), tone[..10], "as it is: the same samples");
}
