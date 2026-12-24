//! The engine by hand, with no browser: a chart followed, the piano and a
//! recording landed, rendered 128 frames at a time as the worklet does.

use std::sync::Arc;

use keyflow_pages::chart::OpenChart;
use keyflow_pages::playback::{Heard, heard};
use keyflow_pages::practise::Practice;
use keyflow_playback::{Follow, Recording};
use media::Decoded;
use midi_item_player::MidiItemPlayer;
use time::SampleRate;
use transport::{TransportAction, TransportState};

use crate::KeyflowEngine;
use crate::chain::{Chain, Mix};

const RATE: u32 = 48_000;
/// A render quantum.
const QUANTUM: u32 = 128;

/// The piano pack, where the desktop looks (`KEYFLOW_PIANO`, else the content folder).
fn piano_pack() -> Option<Vec<u8>> {
    let path = std::env::var_os("KEYFLOW_PIANO").map(std::path::PathBuf::from).unwrap_or_else(|| {
        std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join(".local/share/FastTrackStudio/content/Salamander Grand.signalpack")
    });
    let bytes = std::fs::read(&path).ok();
    if bytes.is_none() {
        eprintln!("skipped: no piano at {}", path.display());
    }
    bytes
}

/// What the window tells the worklet of `heard`.
fn follow_of(heard: &Heard) -> Follow {
    Follow {
        item: heard.item.clone(),
        tempo: heard.tempo.clone(),
        references: heard
            .references
            .iter()
            .map(|reference| Recording {
                item: reference.item.clone(),
                media: reference.file.display().to_string(),
            })
            .collect(),
        count_in: heard.count_in,
        click: heard.click,
        looped: heard.looped,
        band: heard.band.clone(),
    }
}

/// A recording: a quiet tone, `seconds` long, on both sides.
fn tone(seconds: u32, hz: f64) -> Vec<f32> {
    (0..seconds * RATE)
        .map(|n| 0.25 * (f64::from(n) * hz * std::f64::consts::TAU / f64::from(RATE)).sin() as f32)
        .collect()
}

/// `samples` landed as the page lands a recording: begun, written in pieces, ended.
fn land(engine: &mut KeyflowEngine, id: &str, channels: &[Vec<f32>]) {
    engine.media_begin(id.to_owned(), channels.len(), channels[0].len());
    for (channel, samples) in channels.iter().enumerate() {
        for (n, piece) in samples.chunks(RATE as usize / 2).enumerate() {
            engine.media_write(channel, n * (RATE as usize / 2), piece).expect("a piece fits");
        }
    }
    engine.media_end().expect("it lands");
}

/// The root-mean-square of `seconds` of the left side from `from` seconds.
fn rms(heard: &[f32], from: f64, to: f64) -> f64 {
    let (a, b) = (
        (from * f64::from(RATE)) as usize * 2,
        ((to * f64::from(RATE)) as usize * 2).min(heard.len()),
    );
    let left: Vec<f64> = heard[a..b].iter().step_by(2).map(|s| f64::from(*s)).collect();
    (left.iter().map(|s| s * s).sum::<f64>() / left.len().max(1) as f64).sqrt()
}

#[test]
fn a_stopped_engine_is_silent_and_says_where_it_is() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let heard = engine.render_interleaved(u64::from(RATE), QUANTUM);
    assert!(heard.iter().all(|s| *s == 0.0), "nothing playing, nothing heard");
    let report = engine.report();
    assert!(!report.playing && report.seconds == 0.0 && report.frames == u64::from(RATE));
    assert_eq!(report.piano, 0, "no piano yet");
    assert!(KeyflowEngine::new(0).is_err(), "a rate of 0 isn't one");
}

#[test]
fn what_is_followed_names_the_recordings_still_to_come_and_none_twice() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let chart = OpenChart::new("Along", "Along - Test\n#C 120bpm 4/4\n\\media = \"take.wav\"\n\nVS 1\nC\n");
    let follow = follow_of(&heard(&chart).expect("heard"));
    assert_eq!(engine.follow(follow.clone()), ["take.wav"], "the chart's own recording, beside it");
    land(&mut engine, "take.wav", &[tone(1, 440.0)]);
    assert!(engine.follow(follow).is_empty(), "landed: nothing more to come");
    assert!(engine.follow_json("not json").is_err());
    assert_eq!(engine.report().recordings, 1);
}

#[test]
fn a_recording_no_chart_followed_names_is_let_go() {
    let along = |file: &str| {
        let chart = OpenChart::new("Along", format!("Along - Test\n#C 120bpm 4/4\n\\media = \"{file}\"\n\nVS 1\nC\n"));
        follow_of(&heard(&chart).expect("heard"))
    };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.follow(along("one.wav"));
    land(&mut engine, "one.wav", &[tone(1, 440.0)]);
    assert_eq!(engine.follow(along("two.wav")), ["two.wav"]);
    assert_eq!(engine.report().recordings, 0, "the first song's recording is let go");
    // One that was still landing when its chart went.
    land(&mut engine, "one.wav", &[tone(1, 440.0)]);
    assert_eq!(engine.report().recordings, 0, "and isn't kept when it comes late");
    assert_eq!(
        engine.follow(along("one.wav")),
        ["one.wav"],
        "asked for again when it's wanted again"
    );
}

#[test]
fn a_recording_plays_at_its_place_and_the_mix_chooses_what_is_heard() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    // Bar 1 is where the recording's `\downbeat` (1 s into it) falls: the
    // recording starts a second before it, and bar 1 is itself at 0 here.
    let chart = OpenChart::new(
        "Along",
        "Along - Test\n#C 120bpm 4/4\n\\media = \"take.wav\"\n\\downbeat = 1.0\n\nVS 2\nC\nF\n",
    );
    let heard = heard(&chart).expect("heard");
    let item = &heard.references[0].item;
    assert!(
        (item.position, item.offset) == (0.0, 1.0),
        "placed so its downbeat is bar 1: {item:?}"
    );
    let mut engine_follow = follow_of(&heard);
    engine_follow.references[0].media = "take.wav".to_owned();
    engine.follow(engine_follow);
    land(&mut engine, "take.wav", &[tone(2, 440.0), tone(2, 440.0)]);
    engine.mix(0.0);
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE) * 3, QUANTUM);
    // The recording's second second is bar 1: heard from the start, for a second, then over.
    assert!(rms(&out, 0.0, 0.9) > 0.1, "the recording at bar 1: {}", rms(&out, 0.0, 0.9));
    assert!(rms(&out, 1.2, 2.9) < 1e-6, "and over after its length: {}", rms(&out, 1.2, 2.9));
    let peaks = engine.report().peaks;
    assert!(
        peaks.reference > 0.2 && peaks.piano == 0.0,
        "the recording heard, not the piano: {peaks:?}"
    );

    // The piano alone: the recording is silent.
    engine.stop();
    engine.mix(1.0);
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE), QUANTUM);
    assert!(out.iter().all(|s| s.abs() < 1e-6), "the piano alone, with none loaded: silence");
}

#[test]
fn a_chart_with_no_recording_plays_the_piano_alone() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack).expect("the pack loads");
    assert_eq!(engine.report().piano, 1);
    // Every key's samples are held decoded, for no decoder is there to make them in a worklet.
    assert!(engine.piano_bytes() > 1_000_000, "{} bytes of piano", engine.piano_bytes());
    let chart = OpenChart::new("Out Loud", "Out Loud - Test\n#G 120bpm 4/4\n\nVS 4\nG\nEm7\nC // D //\nG\n");
    assert!(
        engine.follow(follow_of(&heard(&chart).expect("heard"))).is_empty(),
        "no recording to fetch"
    );
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE) * 9, QUANTUM);
    for bar in 0..4 {
        let start = f64::from(bar) * 2.0;
        assert!(
            rms(&out, start, start + 0.5) > 0.01,
            "bar {} sounds: {}",
            bar + 1,
            rms(&out, start, start + 0.5)
        );
    }
    assert!(out.iter().all(|s| s.is_finite() && s.abs() < 4.0), "no blow-ups");
    let report = engine.report();
    assert!(
        report.playing && report.peaks.piano > 0.05 && report.peaks.reference == 0.0,
        "{report:?}"
    );
}

#[test]
fn the_count_in_clicks_its_beats_and_stops_for_bar_one() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let counted = OpenChart::new("Counted", "Counted - Test\n#C 120bpm 4/4\n\nCount 1\n\nVS 2\nC\nF\n");
    let heard_one = heard(&counted).expect("heard");
    assert_eq!(heard_one.count_in, Some((0.0, 2.0)), "a bar at 120");
    engine.follow(follow_of(&heard_one));
    engine.play(0.0);
    // No piano is in, so what sounds is the click.
    let out = engine.render_interleaved(u64::from(RATE) * 6, QUANTUM);
    for beat in 0..4 {
        let at = f64::from(beat) * 0.5;
        assert!(
            rms(&out, at, at + 0.03) > 0.05,
            "beat {} clicks: {}",
            beat + 1,
            rms(&out, at, at + 0.03)
        );
        assert!(rms(&out, at + 0.05, at + 0.48) < 1e-6, "and is over before the next");
    }
    assert!(rms(&out, 2.0, 6.0) < 1e-6, "none once the song starts: {}", rms(&out, 2.0, 6.0));
    let peaks = engine.report().peaks;
    assert!(peaks.click > 0.4 && peaks.piano == 0.0 && peaks.reference == 0.0, "{peaks:?}");

    // The recording alone is the recording: no click in it.
    engine.stop();
    engine.mix(0.0);
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE) * 2, QUANTUM);
    assert!(out.iter().all(|s| s.abs() < 1e-6), "the recording's end of the mix has no click");

    // A chart with no count-in has no click.
    let plain = OpenChart::new("Plain", "Plain - Test\n#C 120bpm 4/4\n\nVS 2\nC\nF\n");
    let heard_two = heard(&plain).expect("heard");
    assert_eq!(heard_two.count_in, None);
    engine.stop();
    engine.mix(0.5);
    engine.follow(follow_of(&heard_two));
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE) * 4, QUANTUM);
    assert!(out.iter().all(|s| s.abs() < 1e-6), "no count-in, no click");
}

#[test]
fn an_edit_while_playing_is_heard_without_a_restart() {
    let Some(pack) = piano_pack() else { return };
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    engine.install_piano(pack).expect("the pack loads");
    let first = OpenChart::new("Edit", "Edit - Test\n#C 120bpm 4/4\n\nVS 4\nC\nC\nC\nC\n");
    engine.follow(follow_of(&heard(&first).expect("heard")));
    engine.play(0.0);
    let _ = engine.render_interleaved(u64::from(RATE), QUANTUM);
    // Bar 3 changed to F while bar 1 sounded: the transport carries on.
    let edited = OpenChart::new("Edit", "Edit - Test\n#C 120bpm 4/4\n\nVS 4\nC\nC\nF\nC\n");
    engine.follow(follow_of(&heard(&edited).expect("heard")));
    let at = engine.report().seconds;
    assert!(
        engine.report().playing && (1.0..1.2).contains(&at),
        "still playing on, not restarted: {at}"
    );
}

/// The desktop's way to put the same `Heard` on the same chain: its `Piano::follow`'s
/// schedule and clips, by hand.
fn desktop_render(heard: &Heard, pack: Option<Vec<u8>>, recordings: &[(&str, Vec<Vec<f32>>)], piano: f32, seconds: u64) -> Vec<f32> {
    let rate = SampleRate::new(RATE).expect("a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = MidiItemPlayer::pair();
    let (sampler, sampler_processor) = sampler_engine::Sampler::new(crate::chain::MAX_FRAMES);
    let (references, references_processor) = audio_item_player::AudioItemPlayer::pair();
    let (metronome, metronome_processor) = crate::chain::click(rate);
    let (band, band_processors) = crate::chain::band(rate);
    crate::chain::play_along(&band, heard.band.as_ref(), &heard.tempo, rate);
    crate::chain::count_in(&metronome, &heard.tempo, heard.count_in);
    let mix = Arc::new(Mix::default());
    mix.set(piano);
    let mut chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        band_processors,
        references_processor,
        metronome_processor,
        mix,
    );
    if let Some(pack) = pack {
        sampler_dsp::pack_registry::install("desktop-piano", pack).expect("a pack");
        let mut bank = sampler_bank::SamplerBank::new(RATE);
        bank.load_pack(crate::chain::PIANO, std::path::Path::new("desktop-piano"))
            .expect("loads");
        bank.preload_instrument(crate::chain::PIANO).expect("decodes");
        bank.set_default_instrument(crate::chain::PIANO);
        sampler.play(bank).expect("taken");
    }
    items.play(midi_item_player::schedule(
        &[&heard.item],
        &item::Song::new(&heard.tempo, &timebase::Timebases::default()),
        rate,
    ));
    let clips: Vec<_> = heard
        .references
        .iter()
        .filter_map(|reference| {
            let (_, channels) = recordings.iter().find(|(id, _)| *id == reference.file.display().to_string())?;
            let media = Arc::new(Decoded::new(RATE, RATE, channels.clone()));
            crate::chain::clip_of(&reference.item, &media, rate)
        })
        .collect();
    references.play(clips);
    transport.execute(TransportAction::Seek { seconds: 0.0 }).expect("seeks");
    transport.execute(TransportAction::Play).expect("plays");
    let mut block = time::Block::new(0, QUANTUM, rate);
    let (mut left, mut right) = (vec![0.0; QUANTUM as usize], vec![0.0; QUANTUM as usize]);
    let mut out = Vec::new();
    for _ in 0..(seconds * u64::from(RATE) / u64::from(QUANTUM)) {
        chain.process(&block, &mut left, &mut right);
        block = block.next();
        for (l, r) in left.iter().zip(&right) {
            out.extend([*l, *r]);
        }
    }
    out
}

/// No piano landed, so all that sounds is the bass and drums: at half speed,
/// round a loop, and let go.
#[test]
fn the_bass_and_drums_keep_the_loop_and_the_practice_speed() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    // Bars of two seconds, the third silent; at half speed, of four.
    let chart = OpenChart::new("Along", "Along - Test\n#C 120bpm 4/4\n\nVS 4\nC\nF\nr1\nG\n");
    let both = chart_midi::band::Players { bass: true, drums: true };
    let half = Practice::default().at(0.5);
    let alone = heard(&chart).expect("heard");
    let joined = alone.clone().joined_by(both, &chart).practised(half, Some((2.0, 6.0)));
    engine.follow(follow_of(&joined));
    engine.play(4.0);
    let played = engine.render_interleaved(16 * u64::from(RATE), QUANTUM);
    // The loop is a bar played and a bar of rest, four seconds each. The
    // second half of the rest, when the last drum has rung out, is silent.
    assert!(rms(&played, 0.0, 3.5) > 0.01, "the F");
    assert!(rms(&played, 6.5, 7.9) < 1e-4, "the rest: {}", rms(&played, 6.5, 7.9));
    assert!(rms(&played, 8.0, 11.5) > 0.01, "the F again");
    assert!(engine.report().peaks.band > 0.05);
    engine.follow(follow_of(&alone));
    engine.play(0.0);
    engine.render_interleaved(3 * u64::from(RATE), QUANTUM);
    engine.report();
    let after = engine.render_interleaved(u64::from(RATE), QUANTUM);
    assert!(rms(&after, 0.0, 1.0) < 1e-4, "let go, and no piano: silence");
}

#[test]
fn the_worklets_engine_sounds_as_the_desktops_chain_does_for_the_same_heard() {
    let Some(pack) = piano_pack() else { return };
    let chart = OpenChart::new(
        "Same",
        "Same - Test\n#G 120bpm 4/4\n\\media = \"take.wav\"\n\\downbeat = 0.5\n\nCount 1\n\nVS 4\nG\nEm7\nC // D //\nG\n",
    );
    let both = chart_midi::band::Players { bass: true, drums: true };
    let heard = heard(&chart).expect("heard").joined_by(both, &chart);
    let take = vec![tone(8, 330.0), tone(8, 331.0)];
    for piano in [0.5, 1.0, 0.0] {
        let wanted = desktop_render(&heard, Some(pack.clone()), &[("take.wav", take.clone())], piano, 9);
        let mut engine = KeyflowEngine::new(RATE).expect("an engine");
        engine.install_piano(pack.clone()).expect("the pack loads");
        let mut follow = follow_of(&heard);
        follow.references[0].media = "take.wav".to_owned();
        engine.follow(follow);
        land(&mut engine, "take.wav", &take);
        engine.mix(piano);
        engine.play(0.0);
        let got = engine.render_interleaved(9 * u64::from(RATE), QUANTUM);
        assert_eq!(got.len(), wanted.len());
        assert!(
            got.iter().zip(&wanted).all(|(a, b)| a == b),
            "mix {piano}: the same samples as the desktop chain's"
        );
        assert!(rms(&got, 0.0, 8.0) > 0.01, "and something to be the same as");
    }
}

#[test]
fn the_piano_pack_that_isnt_one_is_refused_and_said() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let why = engine.install_piano(vec![1, 2, 3]).expect_err("not a pack");
    assert!(why.to_string().starts_with("the piano didn't load"), "{why}");
    assert_eq!(engine.report().piano, 2, "failed, said so");
}

/// How often a second the left side goes up through nothing, from `from` to
/// `to` seconds: a tone's pitch.
fn pitch(heard: &[f32], from: f64, to: f64) -> f64 {
    let (a, b) = ((from * f64::from(RATE)) as usize * 2, (to * f64::from(RATE)) as usize * 2);
    let left: Vec<f32> = heard[a..b].iter().step_by(2).copied().collect();
    left.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count() as f64 / (to - from)
}

#[test]
fn practised_at_half_speed_a_recording_lasts_twice_as_long_at_its_own_pitch() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let chart = OpenChart::new("Along", "Along - Test\n#C 120bpm 4/4\n\\media = \"take.wav\"\n\nVS 2\nC\nF\n");
    let half = heard(&chart).expect("heard").practised(Practice::default().at(0.5), None);
    let mut follow = follow_of(&half);
    follow.references[0].media = "take.wav".to_owned();
    engine.follow(follow);
    land(&mut engine, "take.wav", &[tone(2, 440.0), tone(2, 440.0)]);
    engine.mix(0.0);
    engine.play(0.0);
    let out = engine.render_interleaved(u64::from(RATE) * 5, QUANTUM);
    let tuned = pitch(&out, 1.0, 3.0);
    assert!((tuned - 440.0).abs() < 4.0, "still an A: {tuned} Hz");
    assert!(rms(&out, 3.0, 3.8) > 0.1, "two seconds last four: {}", rms(&out, 3.0, 3.8));
    assert!(rms(&out, 4.3, 5.0) < 1e-3, "and no more: {}", rms(&out, 4.3, 5.0));
}

#[test]
fn a_looped_bar_comes_round_and_the_click_goes_on_under_it() {
    let mut engine = KeyflowEngine::new(RATE).expect("an engine");
    let chart = OpenChart::new("Round", "Round - Test\n#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n");
    let practice = Practice {
        looped: Some((2, 2)),
        click: true,
        ..Practice::default()
    };
    let round = heard(&chart).expect("heard").practised(practice, Some((2.0, 4.0)));
    engine.follow(follow_of(&round));
    engine.play(2.0);
    let out = engine.render_interleaved(u64::from(RATE) * 5, QUANTUM);
    // Two times and a half round a bar of two seconds.
    let at = engine.report().seconds;
    assert!((3.0 - at).abs() < 0.01, "a beat into the loop's third time: {at}");
    for beat in 0..10 {
        let at = f64::from(beat) * 0.5;
        assert!(
            rms(&out, at, at + 0.03) > 0.05,
            "beat {} clicks: {}",
            beat + 1,
            rms(&out, at, at + 0.03)
        );
    }
    // Looped no more, it goes on to the end.
    engine.follow(follow_of(&heard(&chart).expect("heard")));
    engine.render_interleaved(u64::from(RATE) * 2, QUANTUM);
    let at = engine.report().seconds;
    assert!(at > 4.9, "past the loop's end: {at}");
}
