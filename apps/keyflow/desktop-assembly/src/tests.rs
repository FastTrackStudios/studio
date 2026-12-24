//! The chain by hand, with no device: the transport plays, the chart's
//! notes reach the piano on their blocks.

use keyflow_pages::chart::OpenChart;
use keyflow_pages::playback::heard;
use midi::Midi;
use time::{Block, SampleRate};
use transport::{TransportAction, TransportState};

use crate::{BLOCK, Chain, RATE};

/// The notes (pitch) sent to the piano in each of `blocks` blocks.
fn played(chain: &mut Chain, blocks: usize) -> Vec<Vec<u8>> {
    let rate = SampleRate::new(RATE).expect("a rate");
    let mut block = Block::new(0, BLOCK, rate);
    let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
    (0..blocks)
        .map(|_| {
            chain.process(&block, &mut left, &mut right);
            block = block.next();
            chain.midi[0]
                .get::<Midi>()
                .expect("MIDI out")
                .iter()
                .filter(|event| event.bytes[0] & 0xf0 == 0x90 && event.bytes[2] > 0)
                .map(|event| event.bytes[1])
                .collect()
        })
        .collect()
}

#[test]
fn the_chart_playing_sends_its_voiced_chords_to_the_piano_on_their_beats() {
    let rate = SampleRate::new(RATE).expect("a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = midi_item_player::MidiItemPlayer::pair();
    let (_sampler, sampler_processor) = sampler_engine::Sampler::new(crate::MAX_FRAMES);
    let (references, references_processor) = audio_item_player::AudioItemPlayer::pair();
    let (metronome, metronome_processor) = crate::chain::click(rate);
    let mix = std::sync::Arc::new(crate::Mix::default());
    let mut chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        metronome_processor,
        mix.clone(),
    );
    let chart = OpenChart::new("Two Bars", "Two Bars - Test\n#C 120bpm 4/4\n\nVS 2\nC\nF\n");
    let heard = heard(&chart).expect("the chart is heard");
    let piano = crate::Piano {
        transport: transport.clone(),
        items,
        references,
        metronome,
        mix,
        strikes: chain.strikes(),
        decoded: std::sync::Arc::default(),
        followed: std::sync::Mutex::default(),
        rate,
        silent: std::sync::Arc::default(),
        _card: None,
    };
    keyflow_pages::playback::Playback::follow(&piano, &heard);
    assert!(played(&mut chain, 4).iter().all(Vec::is_empty), "stopped: nothing");
    transport.execute(TransportAction::Play).expect("it plays");
    // Two bars at 120 bpm: four seconds; at 256 frames a block, 750 blocks.
    let blocks = played(&mut chain, 760);
    let chords: Vec<(usize, Vec<u8>)> = blocks.into_iter().enumerate().filter(|(_, notes)| !notes.is_empty()).collect();
    assert_eq!(chords.len(), 2, "two chords: {chords:?}");
    let [(first, c), (second, f)] = [chords[0].clone(), chords[1].clone()];
    assert!(c.len() >= 4 && f.len() >= 4, "a bass and a voicing each: {c:?} {f:?}");
    assert!(
        c.iter().any(|pitch| pitch % 12 == 0) && f.iter().any(|pitch| pitch % 12 == 5),
        "C then F: {c:?} {f:?}"
    );
    // The second bar two seconds after the first: 375 blocks on.
    assert!((second - first).abs_diff(375) <= 1, "a bar apart: blocks {first} and {second}");
    assert!(piano.position().is_some(), "the playhead moves while it plays");
}

use keyflow_pages::playback::Playback as _;

/// The chart out loud, through the real piano (`piano_pack()`; skipped
/// where it isn't installed): its chords sound, and between the bars they
/// ring on. `KEYFLOW_WAV=<path>` writes what was heard, to listen to.
#[test]
fn the_piano_plays_the_chart_out_loud() {
    let pack = crate::piano_pack();
    if !pack.is_file() {
        eprintln!("skipped: no piano at {}", pack.display());
        return;
    }
    let rate = SampleRate::new(RATE).expect("a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = midi_item_player::MidiItemPlayer::pair();
    let (sampler, sampler_processor) = sampler_engine::Sampler::new(crate::MAX_FRAMES);
    let mut bank = sampler_bank::SamplerBank::new(RATE);
    bank.load_pack(crate::PIANO, &pack).expect("the pack loads");
    bank.preload_instrument(crate::PIANO).expect("its samples decode");
    bank.set_default_instrument(crate::PIANO);
    sampler.play(bank).expect("the sampler takes it");
    let (references, references_processor) = audio_item_player::AudioItemPlayer::pair();
    let (metronome, metronome_processor) = crate::chain::click(rate);
    let mix = std::sync::Arc::new(crate::Mix::default());
    let mut chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        metronome_processor,
        mix.clone(),
    );
    let chart = OpenChart::new("Out Loud", "Out Loud - Test\n#G 120bpm 4/4\n\nVS 4\nG\nEm7\nC // D //\nG\n");
    let piano = crate::Piano {
        transport: transport.clone(),
        items,
        references,
        metronome,
        mix,
        strikes: chain.strikes(),
        decoded: std::sync::Arc::default(),
        followed: std::sync::Mutex::default(),
        rate,
        silent: std::sync::Arc::default(),
        _card: None,
    };
    piano.follow(&heard(&chart).expect("the chart is heard"));
    transport.execute(TransportAction::Play).expect("it plays");
    let mut block = Block::new(0, BLOCK, rate);
    let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
    let mut heard_out: Vec<f32> = Vec::new();
    // Four bars at 120 bpm and a second to ring: nine seconds.
    for _ in 0..(9 * RATE / BLOCK) {
        chain.process(&block, &mut left, &mut right);
        block = block.next();
        for (l, r) in left.iter().zip(&right) {
            heard_out.extend([*l, *r]);
        }
    }
    let rms = |from: f64, to: f64| {
        let (a, b) = ((from * f64::from(RATE)) as usize * 2, (to * f64::from(RATE)) as usize * 2);
        let part = &heard_out[a..b.min(heard_out.len())];
        (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len().max(1) as f64).sqrt()
    };
    for bar in 0..4 {
        let start = f64::from(bar) * 2.0;
        assert!(
            rms(start, start + 0.5) > 0.01,
            "bar {} sounds: rms {}",
            bar + 1,
            rms(start, start + 0.5)
        );
    }
    assert!(heard_out.iter().all(|s| s.is_finite() && s.abs() < 4.0), "no blow-ups");
    if let Some(path) = std::env::var_os("KEYFLOW_WAV") {
        let sides: Vec<Vec<f32>> = (0..2)
            .map(|side| heard_out.iter().skip(side).step_by(2).copied().collect())
            .collect();
        sample_stream::write_wav_f32(std::path::Path::new(&path), RATE, &sides).expect("the WAV is written");
    }
}

/// A note struck by itself, through the real piano (skipped where it isn't
/// installed): it sounds, a new one cuts it short, silence comes back, and
/// the transport is where it was; while the chart plays nothing is struck.
#[test]
fn a_note_struck_sounds_for_a_moment_and_the_transport_stays() {
    let pack = crate::piano_pack();
    if !pack.is_file() {
        eprintln!("skipped: no piano at {}", pack.display());
        return;
    }
    let rate = SampleRate::new(RATE).expect("a rate");
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (items, items_processor) = midi_item_player::MidiItemPlayer::pair();
    let (sampler, sampler_processor) = sampler_engine::Sampler::new(crate::MAX_FRAMES);
    let mut bank = sampler_bank::SamplerBank::new(RATE);
    bank.load_pack(crate::PIANO, &pack).expect("the pack loads");
    bank.preload_instrument(crate::PIANO).expect("its samples decode");
    bank.set_default_instrument(crate::PIANO);
    sampler.play(bank).expect("the sampler takes it");
    let (references, references_processor) = audio_item_player::AudioItemPlayer::pair();
    let (metronome, metronome_processor) = crate::chain::click(rate);
    let mix = std::sync::Arc::new(crate::Mix::default());
    let mut chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        metronome_processor,
        mix.clone(),
    );
    let piano = crate::Piano {
        transport: transport.clone(),
        items,
        references,
        metronome,
        mix,
        strikes: chain.strikes(),
        decoded: std::sync::Arc::default(),
        followed: std::sync::Mutex::default(),
        rate,
        silent: std::sync::Arc::default(),
        _card: None,
    };
    transport.execute(TransportAction::Seek { seconds: 3.0 }).expect("it seeks");
    let mut block = Block::new(0, BLOCK, rate);
    let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
    // The loudest sample of `seconds`, and every note on and off sent to the piano.
    let mut listen = |seconds: f64| {
        let (mut peak, mut sent) = (0.0_f32, Vec::new());
        for _ in 0..(seconds * f64::from(RATE) / f64::from(BLOCK)) as u32 {
            chain.process(&block, &mut left, &mut right);
            block = block.next();
            peak = left.iter().fold(peak, |peak, sample| peak.max(sample.abs()));
            let midi = chain.piano_in[0].get::<Midi>().expect("MIDI in");
            sent.extend(midi.iter().map(|event| (event.bytes[0] & 0xf0 == 0x90, event.bytes[1])));
            sampler.collect();
        }
        (peak, sent)
    };
    assert_eq!(listen(0.2), (0.0, vec![]), "nothing asked: silence");
    let before = transport.state().anchor;

    piano.strike(&[60, 64]);
    let (peak, sent) = listen(0.2);
    assert!(peak > 0.01, "it sounds: {peak}");
    assert_eq!(sent, [(true, 60), (true, 64)]);
    piano.strike(&[67]);
    assert_eq!(listen(0.2).1, [(false, 60), (false, 64), (true, 67)], "the last cut short");
    assert_eq!(listen(0.4).1, [(false, 67)], "let go after its moment");
    listen(3.0);
    let (peak, _) = listen(0.5);
    assert!(peak < 1e-3, "silence again: {peak}");
    assert_eq!(piano.position(), None, "it never played");
    assert_eq!(transport.state().anchor, before, "nor moved");

    piano.strike(&[60]);
    listen(0.1);
    transport.execute(TransportAction::Play).expect("it plays");
    assert_eq!(listen(0.1).1, [(false, 60)], "let go as the chart plays");
    piano.strike(&[60]);
    assert!(listen(0.6).1.is_empty(), "and nothing struck while it does");
    piano.stop();
    assert!(listen(0.6).1.is_empty(), "nor once it stops");
}

#[test]
fn the_mix_is_both_full_in_the_middle_and_one_alone_at_an_end() {
    assert_eq!(crate::Mix::gains(0.5), (1.0, 1.0));
    assert_eq!(crate::Mix::gains(1.0), (1.0, 0.0), "the piano alone");
    assert_eq!(crate::Mix::gains(0.0), (0.0, 1.0), "the reference alone");
    assert_eq!(crate::Mix::gains(0.75), (1.0, 0.5));
    assert_eq!(crate::Mix::gains(7.0), (1.0, 0.0), "held to the ends");
}

/// A chart's own recording (`\media`, `\downbeat`) plays along with the
/// piano, mixed: at the reference's end only the recording is heard, at the
/// piano's end it's gone.
#[test]
fn a_charts_recording_plays_along_and_the_mix_chooses_what_is_heard() {
    let rate = SampleRate::new(RATE).expect("a rate");
    let folder = tempfile::tempdir().expect("a folder");
    // Three seconds of a quiet tone: the recording.
    let tone: Vec<f32> = (0..3 * RATE)
        .map(|n| 0.25 * (f64::from(n) * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() as f32)
        .collect();
    sample_stream::write_wav_f32(&folder.path().join("take.wav"), RATE, &[tone.clone(), tone]).expect("the recording is written");
    let mut chart = OpenChart::new(
        "Along",
        "Along - Test\n#C 120bpm 4/4\n\\media = \"take.wav\"\n\\downbeat = 0.5\n\nVS 1\nC\n",
    );
    chart.from = folder.path().join("along.kf").display().to_string();
    let heard = heard(&chart).expect("heard");
    assert_eq!(heard.references.len(), 1, "the chart's recording");
    assert_eq!(heard.references[0].file, folder.path().join("take.wav"));
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(rate, 120.0));
    let (_items, items_processor) = midi_item_player::MidiItemPlayer::pair();
    let (_sampler, sampler_processor) = sampler_engine::Sampler::new(crate::MAX_FRAMES);
    let (references, references_processor) = audio_item_player::AudioItemPlayer::pair();
    let (_metronome, metronome_processor) = crate::chain::click(rate);
    let mix = std::sync::Arc::new(crate::Mix::default());
    let mut chain = Chain::new(
        transport_processor,
        items_processor,
        sampler_processor,
        references_processor,
        metronome_processor,
        mix.clone(),
    );
    let decoded = std::sync::Mutex::default();
    references.play(crate::clips(heard.references.clone(), &decoded, rate));
    transport.execute(TransportAction::Play).expect("it plays");
    let mut block = Block::new(0, BLOCK, rate);
    let (mut left, mut right) = (vec![0.0; BLOCK as usize], vec![0.0; BLOCK as usize]);
    let mut loudness = |piano: f32, blocks: usize| {
        mix.set(piano);
        let mut sum = 0.0;
        for _ in 0..blocks {
            chain.process(&block, &mut left, &mut right);
            block = block.next();
            sum += left.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        }
        (sum / (blocks * BLOCK as usize) as f64).sqrt()
    };
    assert!(loudness(0.0, 40) > 0.1, "the reference alone: its tone");
    assert!(loudness(1.0, 40) < 1e-6, "the piano alone (no piano loaded): silence");
}

mod live {
    //! A chart's shared document: the first to open a chart hosts it, the
    //! next joins, and what each does reaches the other.

    use std::time::{Duration, Instant};

    use project::{HistoryAction, Project as _, ProjectAction};
    use song_chart::SongChartAction;

    use crate::live::{Person, live, live_here};

    fn set(text: &str) -> ProjectAction {
        ProjectAction::SongChart(SongChartAction::SetChart { text: text.into() })
    }

    /// The chart's text as `copy` has it, once `until` holds (a bounded wait:
    /// the copies talk over a socket).
    fn text_once(copy: &keyflow_pages::live::Live, until: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = copy.project.latest().project.chart.text.unwrap_or_default();
            if until(&text) || Instant::now() > deadline {
                return text;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_second_to_open_a_chart_joins_the_first_and_each_undoes_their_own() {
        let dir = tempfile::tempdir().expect("a folder");
        let chart = dir.path().join("song.kf");
        let folder = dir.path().join("host");
        let ann = live(&chart, &folder, || vec![set("VS 2\nG\nC\n")], &Person { name: "Ann".into() }).expect("Ann hosts");
        let bob = live(&chart, &folder, Vec::new, &Person { name: "Bob".into() }).expect("Bob joins");
        assert!(ann.keeper.is_here(), "the first hosts and saves");
        assert!(!bob.keeper.is_here(), "the second joins: {:?}", bob.keeper.with());

        assert_eq!(
            text_once(&bob, |text| text == "VS 2\nG\nC\n"),
            "VS 2\nG\nC\n",
            "the chart reaches Bob"
        );
        bob.project.execute(set("VS 2\nG\nC Em\n")).expect("Bob types");
        ann.project.execute(set("VS 2\nG D\nC\n")).expect("Ann types");
        let both = "VS 2\nG D\nC Em\n";
        assert_eq!(text_once(&ann, |text| text == both), both, "Bob's edit reaches Ann, hers kept");
        assert_eq!(text_once(&bob, |text| text == both), both, "Ann's edit reaches Bob, his kept");

        assert!(
            ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_ok(),
            "Ann's own step"
        );
        ann.project
            .execute(ProjectAction::History(HistoryAction::Redo))
            .expect("Ann's step back");
        assert!(
            ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_ok()
                && ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_err(),
            "the chart as it opened is no one's to undo"
        );
        ann.project
            .execute(ProjectAction::History(HistoryAction::Redo))
            .expect("Ann's step back");
        bob.project
            .execute(ProjectAction::History(HistoryAction::Undo))
            .expect("Bob's own step");
        let undone = "VS 2\nG D\nC\n";
        assert_eq!(
            text_once(&ann, |text| text == undone),
            undone,
            "Bob's undo takes back his edit only"
        );
    }

    #[test]
    fn a_joined_chart_is_kept_by_us_once_the_one_who_kept_it_closes() {
        let dir = tempfile::tempdir().expect("a folder");
        let (chart, folder) = (dir.path().join("song.kf"), dir.path().join("host"));
        let person = |name: &str| Person { name: name.into() };
        let ann = live(&chart, &folder, || vec![set("VS 2\nG\nC\n")], &person("Ann")).expect("Ann hosts");
        let bob = live(&chart, &folder, Vec::new, &person("Bob")).expect("Bob joins");
        text_once(&bob, |text| text == "VS 2\nG\nC\n");
        drop(ann);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !bob.keeper.is_here() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bob.keeper.is_here(), "still saved by {:?}", bob.keeper.with());
        assert!(bob.keeper.owed() && !bob.keeper.owed(), "what Ann hadn't written is Bob's to, once");

        // And he hosts: the next to open it joins him, with all of it.
        bob.project.execute(set("VS 2\nG\nC Em\n")).expect("Bob types");
        let cat = live(&chart, &folder, Vec::new, &person("Cat")).expect("Cat joins");
        assert!(!cat.keeper.is_here(), "joined to Bob");
        assert_eq!(text_once(&cat, |text| text.contains("Em")), "VS 2\nG\nC Em\n");
    }

    /// What Session does as it plays: its playhead, on a clock of its own.
    #[test]
    fn a_joined_chart_is_where_the_other_plays() {
        use session::{Playhead, Presence, SessionAction, SessionHost as _};
        let dir = tempfile::tempdir().expect("a folder");
        let (chart, folder) = (dir.path().join("song.kf"), dir.path().join("host"));
        let ann = live(&chart, &folder, || vec![set("VS 2\nG\nC\n")], &Person { name: "Ann".into() }).expect("Ann hosts");
        let bob = live(&chart, &folder, Vec::new, &Person { name: "Bob".into() }).expect("Bob joins");
        let mut heard = keyflow_pages::live::HeardAt::default();
        let mut once = |copy: &keyflow_pages::live::Live, until: &dyn Fn(Option<f64>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let at = copy.playing(&mut heard);
                if until(at) || Instant::now() > deadline {
                    return at;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let plays = |playing: bool, seconds: f64| {
            let playhead = Some(Playhead {
                playing,
                seconds,
                at_ms: 1_234.0,
                rate: 1.0,
            });
            ann.host
                .act(
                    ann.me,
                    SessionAction::SetPresence {
                        presence: Presence {
                            playhead,
                            ..Presence::default()
                        },
                        at_ms: (ann.clock)(),
                    },
                )
                .expect("Ann is here");
        };
        plays(true, 8.0);
        let at = once(&bob, &|at| at.is_some()).expect("Ann's playing reaches Bob");
        assert!((8.0..18.0).contains(&at), "from where she is: {at}");
        assert!(once(&bob, &|now| now > Some(at)) > Some(at), "and on");
        plays(false, 12.0);
        assert_eq!(once(&bob, &|at| at.is_none()), None, "she stopped");
        plays(true, 3.0);
        assert_eq!(once(&ann, &|_| true), None, "the one who hosts follows nobody");
    }

    #[test]
    fn a_chart_opened_again_while_its_open_here_is_the_same_document_and_still_saves() {
        let dir = tempfile::tempdir().expect("a folder");
        let chart = dir.path().join("song.kf");
        let folder = dir.path().join("host");
        let me = Person { name: "Ann".into() };
        let first = live_here(&chart, &folder, || vec![set("VS 2\nG\n")], &me).expect("hosted");
        assert!(first.keeper.is_here() && !first.open_already);
        first.project.execute(set("VS 2\nG D\n")).expect("typed");
        let again = live_here(&chart, &folder, || vec![set("VS 2\nG\n")], &me).expect("the same");
        assert!(
            again.keeper.is_here() && again.open_already,
            "not its own guest: {:?}",
            again.keeper.with()
        );
        assert_eq!(text_once(&again, |text| text == "VS 2\nG D\n"), "VS 2\nG D\n", "as it was edited");
        drop(first);
        again.project.execute(set("VS 2\nG D Em\n")).expect("typed");
        assert!(again.changed() > 0);
        drop(again);
        let afresh = live_here(&chart, &folder, || vec![set("VS 2\nC\n")], &me).expect("hosted afresh");
        assert!(!afresh.open_already, "closed, it's kept no longer");
        assert_eq!(text_once(&afresh, |text| text == "VS 2\nC\n"), "VS 2\nC\n");
    }
}

#[test]
fn with_no_piano_it_is_silent_and_says_where_the_pack_goes() {
    let folder = tempfile::tempdir().expect("a folder");
    let pack = folder.path().join("Salamander Grand.signalpack");
    let (sampler, _processor) = sampler_engine::Sampler::new(crate::MAX_FRAMES);
    let silent = std::sync::Arc::new(std::sync::Mutex::new(Some("The piano is loading".to_owned())));
    crate::load(pack.clone(), sampler, silent.clone());
    let said = format!("No piano: put the Salamander Grand pack at {}", pack.display());
    // The loading thread's one look at the file.
    let started = std::time::Instant::now();
    while silent.lock().expect("not poisoned").as_deref() != Some(said.as_str()) {
        assert!(started.elapsed().as_secs() < 30, "never said: {:?}", silent.lock());
        std::thread::yield_now();
    }
}
