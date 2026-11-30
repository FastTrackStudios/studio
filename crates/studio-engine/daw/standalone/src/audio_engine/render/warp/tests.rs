use std::sync::Arc;

use super::{EngineId, Pool, Voices};
use crate::audio_engine::DecodedAudio;
use crate::audio_engine::render::StereoBuffer;
use crate::audio_engine::render::item_mix::{mix_item_into_bus, mix_item_warped};
use crate::audio_engine::render::snapshot::ItemSnapshot;
use crate::audio_engine::source::AudioSource;

const SR: u32 = 48_000;
const BLOCK: usize = 512;

/// `seconds` of a sine at `hz`.
fn tone(hz: f64, seconds: f64) -> Arc<AudioSource> {
    let frames = (seconds * f64::from(SR)) as usize;
    let samples = (0..frames)
        .map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(SR)).sin()) as f32)
        .collect();
    Arc::new(AudioSource::Memory(DecodedAudio::new(samples, 1, SR)))
}

/// `seconds` of output, block by block from timeline 0 at transport
/// `rate`: through a warp voice when `warped`, varispeed otherwise. The
/// left channel, and where the voice ended up in the source.
fn play(item: &ItemSnapshot, rate: f64, seconds: f64, warped: bool) -> (Vec<f32>, Option<f64>) {
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let blocks = (seconds * f64::from(SR)) as usize / BLOCK;
    let audio = item.audio.clone().expect("audio");
    let mut out = Vec::with_capacity(blocks * BLOCK);
    let mut last = None;
    for b in 0..blocks {
        let start = (b * BLOCK) as f64 * rate / f64::from(SR);
        let end = start + BLOCK as f64 * rate / f64::from(SR);
        let mut bus = StereoBuffer::zeroed(BLOCK, SR);
        voices.begin();
        if warped {
            let voice = voices
                .voice(item.key, EngineId::PHASE_VOCODER, &pool, true)
                .expect("an offline render makes its voice");
            mix_item_warped(&mut bus, &audio, item, voice, start, SR, rate);
            last = voice.at;
        } else {
            mix_item_into_bus(&mut bus, &audio, item, start, end, SR, rate);
        }
        voices.end(&pool);
        out.extend(bus.samples.chunks(2).map(|f| f[0]));
    }
    (out, last)
}

/// A signal's frequency, from its upward zero crossings — past its first
/// quarter, where a stretcher has settled.
fn frequency(signal: &[f32]) -> f64 {
    let s = &signal[signal.len() / 4..];
    let crossings = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    crossings as f64 * f64::from(SR) / s.len() as f64
}

fn near(got: f64, want: f64, tolerance: f64) -> bool {
    (got - want).abs() <= want * tolerance
}

#[test]
fn a_take_at_half_speed_keeps_its_pitch() {
    let mut item = ItemSnapshot::of(tone(440.0, 4.0), 8.0);
    item.play_rate = 0.5;
    item.warped = true;
    let (warped, at) = play(&item, 1.0, 2.0, true);
    let hz = frequency(&warped);
    assert!(near(hz, 440.0, 0.02), "warped: {hz} Hz");
    // Two seconds played one second of the source.
    let at = at.expect("played") / f64::from(SR);
    assert!((at - 1.0).abs() < 0.03, "source at {at} s");
    // Varispeed, as before: an octave down.
    let (vari, _) = play(&item, 1.0, 2.0, false);
    let hz = frequency(&vari);
    assert!(near(hz, 220.0, 0.02), "varispeed: {hz} Hz");
}

#[test]
fn the_transport_slowed_keeps_the_pitch() {
    let item = ItemSnapshot::of(tone(440.0, 4.0), 4.0);
    let (out, at) = play(&item, 0.8, 2.0, true);
    let hz = frequency(&out);
    assert!(near(hz, 440.0, 0.02), "{hz} Hz");
    let at = at.expect("played") / f64::from(SR);
    assert!((at - 1.6).abs() < 0.03, "source at {at} s");
}

#[test]
fn a_take_pitched_up_keeps_its_speed() {
    let mut item = ItemSnapshot::of(tone(440.0, 4.0), 4.0);
    item.take_pitch_semitones = 12.0;
    item.warped = true;
    let (out, at) = play(&item, 1.0, 2.0, true);
    let hz = frequency(&out);
    assert!(near(hz, 880.0, 0.02), "{hz} Hz");
    let at = at.expect("played") / f64::from(SR);
    assert!((at - 2.0).abs() < 0.03, "source at {at} s");
}

#[test]
fn a_long_slow_take_does_not_drift_from_the_map() {
    let mut item = ItemSnapshot::of(tone(440.0, 20.0), 30.0);
    item.play_rate = 0.75;
    item.warped = true;
    let (_, at) = play(&item, 1.0, 20.0, true);
    let at = at.expect("played") / f64::from(SR);
    // Within a hop of 15 s, however many blocks it took.
    assert!((at - 15.0).abs() < 0.03, "source at {at} s");
}

#[test]
fn stretch_markers_play_through_the_voice() {
    use daw_proto::StretchMarker;
    // The first second of take time plays two of source (twice the
    // speed), then at speed.
    let mut item = ItemSnapshot::of(tone(440.0, 6.0), 4.0);
    item.stretch_markers = vec![StretchMarker::new(0.0, 0.0), StretchMarker::new(1.0, 2.0)];
    item.warped = true;
    let (out, at) = play(&item, 1.0, 1.0, true);
    let hz = frequency(&out);
    assert!(near(hz, 440.0, 0.02), "{hz} Hz");
    let at = at.expect("played") / f64::from(SR);
    assert!((at - 2.0).abs() < 0.03, "source at {at} s");
}

#[test]
fn a_realtime_renderer_never_makes_a_voice() {
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    voices.begin();
    // Nothing spare, no refill thread: none, and the miss counted.
    assert!(
        voices
            .voice(7, EngineId::PHASE_VOCODER, &pool, false)
            .is_none()
    );
    pool.fill();
    let have = pool.free.lock().unwrap().len();
    assert!(have > super::SPARE, "the miss asked for more: {have}");
    assert!(
        voices
            .voice(7, EngineId::PHASE_VOCODER, &pool, false)
            .is_some()
    );
    assert_eq!(pool.free.lock().unwrap().len(), have - 1);
}

#[test]
fn a_voice_goes_back_once_its_item_stops() {
    let pool = Pool::new(SR);
    pool.fill();
    let spare = pool.free.lock().unwrap().len();
    let mut voices = Voices::default();
    voices.begin();
    voices.voice(1, EngineId::PHASE_VOCODER, &pool, false);
    voices.end(&pool);
    assert_eq!(voices.len(), 1);
    // A block it does not play in.
    voices.begin();
    voices.end(&pool);
    assert_eq!(voices.len(), 0);
    assert_eq!(pool.free.lock().unwrap().len(), spare);
}

/// What a song of stems costs slowed down: twelve items at 0.8, ten
/// seconds, as a share of real time. `cargo test --release -- --ignored
/// twelve_stems`.
#[test]
#[ignore = "a measurement, not a check"]
fn twelve_stems_slowed_cost() {
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let items: Vec<_> = (0..12)
        .map(|i| {
            let mut item = ItemSnapshot::of(tone(110.0 * f64::from(i + 1), 12.0), 12.0);
            item.key = i as u64;
            item
        })
        .collect();
    let (rate, seconds) = (0.8, 10.0);
    let blocks = (seconds * f64::from(SR)) as usize / BLOCK;
    let mut bus = StereoBuffer::zeroed(BLOCK, SR);
    let (mut times, mut first) = (Vec::with_capacity(blocks), std::time::Duration::ZERO);
    let began = std::time::Instant::now();
    for b in 0..blocks {
        let start = (b * BLOCK) as f64 * rate / f64::from(SR);
        let t = std::time::Instant::now();
        bus.fill(0.0);
        voices.begin();
        for item in &items {
            let audio = item.audio.clone().expect("audio");
            let voice = voices
                .voice(item.key, EngineId::PHASE_VOCODER, &pool, true)
                .expect("voice");
            mix_item_warped(&mut bus, &audio, item, voice, start, SR, rate);
        }
        voices.end(&pool);
        if b == 0 {
            first = t.elapsed();
        } else {
            times.push(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    let total = began.elapsed().as_secs_f64();
    let budget = BLOCK as f64 / f64::from(SR) * 1e3;
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    let over = times.iter().filter(|&&t| t > budget).count();
    println!(
        "12 stems at {rate}: {:.1}% of real time; first block (voices made) {:.2} ms; \
         blocks p50 {:.2} p99 {:.2} max {:.2} ms of {budget:.2}; {over} of {} over",
        100.0 * total / seconds,
        first.as_secs_f64() * 1e3,
        at(0.5),
        at(0.99),
        at(1.0),
        times.len()
    );
}

#[test]
fn the_linked_engines_are_in_the_catalogue() {
    use super::engines;
    assert_eq!(
        engines::find("fts.stretch.pv"),
        Some(EngineId::PHASE_VOCODER)
    );
    assert_eq!(engines::find("fts.stretch.wsola"), Some(EngineId::WSOLA));
    for mode in [
        daw_proto::StretchMode::ProjectDefault,
        daw_proto::StretchMode::Balanced,
        daw_proto::StretchMode::Tonal,
        daw_proto::StretchMode::Transient,
        daw_proto::StretchMode::NoPreEcho,
    ] {
        let id = EngineId::for_mode(mode);
        assert!(
            engines::get(id).is_some(),
            "{mode:?} plays through {id:?}, which is there"
        );
    }
}

#[test]
fn any_engine_plays_through_the_same_voices() {
    // WSOLA, by its slot like any other: an offline render makes its voice
    // and it plays the item at the map's speed.
    let mut item = ItemSnapshot::of(tone(440.0, 4.0), 8.0);
    item.play_rate = 0.5;
    item.warped = true;
    item.warp = Some(EngineId::WSOLA);
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let audio = item.audio.clone().expect("audio");
    let mut last = None;
    for b in 0..(f64::from(SR) as usize / BLOCK) {
        let start = (b * BLOCK) as f64 / f64::from(SR);
        let mut bus = StereoBuffer::zeroed(BLOCK, SR);
        voices.begin();
        let voice = voices
            .voice(item.key, EngineId::WSOLA, &pool, true)
            .expect("an offline render makes a WSOLA voice");
        assert!(mix_item_warped(
            &mut bus, &audio, &item, voice, start, SR, 1.0
        ));
        last = voice.at;
        voices.end(&pool);
    }
    let at = last.expect("played") / f64::from(SR);
    assert!((at - 0.5).abs() < 0.03, "source at {at} s");
}

#[test]
fn a_registered_engine_gets_a_slot_and_replaces_its_namesake() {
    use super::engines;
    // A library's engine arrives as a stretch_abi::Engine like the linked
    // ones; registering one with an id already there takes its slot.
    // SAFETY: stretch-pv's vtable implements the ABI.
    #[allow(unsafe_code)]
    let again = unsafe { stretch_abi::Engine::from_static(stretch_pv::vtable()) }.expect("engine");
    assert_eq!(engines::register(again), Some(EngineId::PHASE_VOCODER));
    assert!(engines::get(EngineId::PHASE_VOCODER).is_some());
}
