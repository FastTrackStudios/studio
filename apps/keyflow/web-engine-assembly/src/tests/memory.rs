//! What the piano holds decoded: only what the charts need, so a phone's page
//! stays open, and all of that, before it is due.

use keyflow_pages::chart::OpenChart;
use keyflow_pages::playback::heard;

use super::{QUANTUM, RATE, follow_of, piano_pack, rms};
use crate::{KeyflowEngine, MOST_HELD};

/// Two pages: 48 bars in four sections, louder and softer, with a melody.
fn two_pages(key: &str) -> String {
    let verse = "Gmaj7\nEm9\nC // D/F# //\nG\nBm7\nCadd9\nAm7\nD13\n";
    let bars = |dynamic: &str| format!("dyn {dynamic}\n{verse}");
    format!(
        "Two Pages - Test\n#{key} 96bpm 4/4\n\nVS 8\n{}\nCH 8\n{}\nVS 8\n{}\nm {{ D5_4 E5 G5 B5 | A5_2 G5 }}\nCH 8\n{}\nBR 8\n{}\nCH 8\n{}\n",
        bars("mp"),
        bars("f"),
        bars("mp"),
        bars("f"),
        bars("p"),
        bars("f"),
    )
}

fn following(engine: &mut KeyflowEngine, text: &str) {
    let chart = OpenChart::new("Song", text);
    engine.follow(follow_of(&heard(&chart).expect("heard")));
}

/// Every sample the followed notes play is in: none of them would be silent.
fn all_in(engine: &KeyflowEngine) {
    let samples = engine.samples.as_ref().expect("a piano");
    assert!(!engine.notes.is_empty());
    for &(note, velocity) in &engine.notes {
        let left = samples.warm(note, velocity);
        assert_eq!((left.loaded, left.failed), (0, 0), "{note} at {velocity} wasn't in");
    }
}

#[test]
fn a_two_page_chart_holds_a_fraction_of_the_piano_and_every_note_of_it_before_play() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack.clone()).expect("the pack loads");
    following(&mut engine, &two_pages("G"));
    assert!(engine.decoded() > 0);
    all_in(&engine);
    eprintln!(
        "two pages: {} notes, {} samples, {} bytes",
        engine.notes.len(),
        engine.decoded(),
        engine.piano_bytes()
    );
    assert!(engine.piano_bytes() < 60_000_000, "{} bytes", engine.piano_bytes());
    // The same chart again asks for nothing more; the chart first and the piano after is the same.
    let held = engine.piano_bytes();
    following(&mut engine, &two_pages("G"));
    assert_eq!((engine.decoded(), engine.piano_bytes()), (0, held));
    let mut other = KeyflowEngine::new(RATE).expect("an engine");
    following(&mut other, &two_pages("G"));
    other.install_piano(pack).expect("the pack loads");
    all_in(&other);
    assert_eq!(other.piano_bytes(), held);
}

#[test]
fn a_chart_moved_while_it_plays_is_heard_whole_once_its_samples_are_in() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack).expect("the pack loads");
    following(&mut engine, &two_pages("G"));
    engine.play(0.0);
    engine.render_interleaved(u64::from(RATE), QUANTUM);
    let held = engine.piano_bytes();
    let moved = two_pages("G").replace("Gmaj7", "Abmaj7").replace("Em9", "Fm9");
    following(&mut engine, &moved);
    assert_eq!((engine.decoded(), engine.piano_bytes()), (0, held), "nothing held the sound up");
    assert!(engine.coming.is_some());
    let mut blocks = 0;
    let mut longest = std::time::Duration::ZERO;
    while engine.coming.is_some() {
        let began = std::time::Instant::now();
        engine.bring_nearer();
        longest = longest.max(began.elapsed());
        assert!(engine.render_interleaved(u64::from(QUANTUM), QUANTUM).len() == 2 * QUANTUM as usize);
        blocks += 1;
        assert!(blocks < 5 * RATE / QUANTUM, "it never came");
    }
    all_in(&engine);
    assert!(engine.report().playing);
    eprintln!(
        "moved: {} bytes more in {blocks} blocks, {longest:?} at most",
        engine.piano_bytes() - held
    );
    // Stopped, the rest is decoded at once, as ever.
    engine.stop();
    engine.render_interleaved(u64::from(RATE), QUANTUM);
    following(&mut engine, &two_pages("Db"));
    assert!(engine.coming.is_none());
    all_in(&engine);
}

#[test]
fn a_sample_decoded_in_steps_is_the_one_decoded_whole() {
    let Some(pack) = piano_pack() else { return };
    let heard = |in_steps: bool| {
        let mut engine = KeyflowEngine::new(RATE).expect("an engine");
        engine.install_piano(pack.clone()).expect("the pack loads");
        let samples = engine.samples.clone().expect("a piano");
        for key in [48, 60, 67] {
            if in_steps {
                let mut decoding = samples.in_steps(key, crate::STRUCK_VELOCITY).pop().expect("not in yet");
                while !decoding.step(crate::PACKETS_A_BLOCK).expect("decodes") {}
                assert!(samples.in_steps(key, crate::STRUCK_VELOCITY).is_empty());
            } else {
                assert_eq!(samples.warm(key, crate::STRUCK_VELOCITY).loaded, 1);
            }
        }
        engine.strike(&[48, 60, 67]);
        (engine.piano_bytes(), engine.render_interleaved(2 * u64::from(RATE), QUANTUM))
    };
    let (whole, in_steps) = (heard(false), heard(true));
    assert!(rms(&whole.1, 0.0, 0.4) > 0.001);
    assert!(whole == in_steps);
}

#[test]
fn songs_one_after_another_dont_add_up() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack).expect("the pack loads");
    let mut most = 0;
    for key in ["G", "Bb", "Db", "E"] {
        following(&mut engine, &two_pages(key).replace("dyn p\n", "dyn ff\n"));
        all_in(&engine);
        while engine.decode_ahead() {}
        most = most.max(engine.piano_bytes());
    }
    // At most a chart's own samples past the line, before the rest is let go.
    assert!(most < MOST_HELD + 2_000_000, "{most} bytes");
}

#[test]
fn a_key_no_chart_plays_is_heard_when_struck_and_ahead_waits_for_quiet() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack).expect("the pack loads");
    following(&mut engine, "One - Test\n#C 120bpm 4/4\n\nVS 2\nC\nC\n");
    let held = engine.piano_bytes();
    engine.strike(&[96]);
    assert!(engine.piano_bytes() > held, "its sample is decoded as it is struck");
    let heard = engine.render_interleaved(u64::from(RATE) / 2, QUANTUM);
    assert!(rms(&heard, 0.0, 0.4) > 0.001, "{}", rms(&heard, 0.0, 0.4));
    // It still rings: nothing holds the thread up.
    let held = engine.piano_bytes();
    assert!(engine.decode_ahead());
    assert_eq!(engine.piano_bytes(), held);
    engine.render_interleaved(2 * u64::from(RATE), QUANTUM);
    assert!(engine.decode_ahead());
    assert!(engine.piano_bytes() > held);
    // Nor while the chart plays, when a strike comes to nothing too.
    engine.play(0.0);
    engine.render_interleaved(u64::from(RATE) / 4, QUANTUM);
    let held = engine.piano_bytes();
    engine.strike(&[22]);
    assert!(engine.decode_ahead());
    assert_eq!(engine.piano_bytes(), held);
    // Nor in what rings on after Stop.
    engine.stop();
    engine.render_interleaved(u64::from(RATE), QUANTUM);
    assert!(engine.decode_ahead());
    assert_eq!(engine.piano_bytes(), held);
    engine.render_interleaved(2 * u64::from(RATE), QUANTUM);
    while engine.decode_ahead() {}
    let often = engine.samples.as_ref().expect("a piano");
    assert!((36..=84).all(|key| often.warm(key, crate::STRUCK_VELOCITY).loaded == 0));
}
