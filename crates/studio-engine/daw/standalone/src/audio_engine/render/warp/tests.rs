use std::sync::Arc;

use super::{EngineId, Kind, Pool, Voices};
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
                .voice(
                    item.key,
                    Kind::Stretch(EngineId::PHASE_VOCODER),
                    &pool,
                    true,
                )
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
            .voice(7, Kind::Stretch(EngineId::PHASE_VOCODER), &pool, false)
            .is_none()
    );
    pool.fill();
    let have = pool.free.lock().unwrap().len();
    assert!(have > super::SPARE, "the miss asked for more: {have}");
    assert!(
        voices
            .voice(7, Kind::Stretch(EngineId::PHASE_VOCODER), &pool, false)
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
    voices.voice(1, Kind::Stretch(EngineId::PHASE_VOCODER), &pool, false);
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
    stems_slowed_cost(EngineId::PHASE_VOCODER);
}

/// The phase vocoder at 128-frame blocks, staggered and not:
/// `-- --ignored twelve_stems_at_128`.
#[test]
#[ignore = "a measurement, not a check"]
fn twelve_stems_at_128_staggered_or_not_cost() {
    stems_slowed_cost_at(EngineId::PHASE_VOCODER, 128, false);
    stems_slowed_cost_at(EngineId::PHASE_VOCODER, 128, true);
}

/// The same through the windowed engine: `-- --ignored twelve_stems_windowed`.
#[test]
#[ignore = "a measurement, not a check"]
fn twelve_stems_windowed_cost() {
    stems_slowed_cost(EngineId::WINDOWED);
}

fn stems_slowed_cost(engine: EngineId) {
    stems_slowed_cost_at(engine, BLOCK, true);
}

/// The twelve stems at 0.8 in `block`-frame blocks, `staggered` or with
/// every voice seeking without a lead-in (as before the stagger).
fn stems_slowed_cost_at(engine: EngineId, block: usize, staggered: bool) {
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
    let blocks = (seconds * f64::from(SR)) as usize / block;
    let mut bus = StereoBuffer::zeroed(block, SR);
    let (mut times, mut first) = (Vec::with_capacity(blocks), std::time::Duration::ZERO);
    let began = std::time::Instant::now();
    for b in 0..blocks {
        let start = (b * block) as f64 * rate / f64::from(SR);
        let t = std::time::Instant::now();
        bus.fill(0.0);
        voices.begin();
        for item in &items {
            let audio = item.audio.clone().expect("audio");
            let voice = voices
                .voice(item.key, Kind::Stretch(engine), &pool, true)
                .expect("voice");
            if !staggered {
                voice.lead = 0;
            }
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
    let budget = block as f64 / f64::from(SR) * 1e3;
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    let over = times.iter().filter(|&&t| t > budget).count();
    println!(
        "12 stems at {rate} ({engine:?}, {block} frames, staggered {staggered}): {:.1}% of real time; first block (voices made) {:.2} ms; \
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
    assert_eq!(
        engines::find("fts.stretch.windowed"),
        Some(EngineId::WINDOWED)
    );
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
            .voice(item.key, Kind::Stretch(EngineId::WSOLA), &pool, true)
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

/// `seconds` of a sine at `hz`, sampled at `rate`.
fn tone_at(hz: f64, seconds: f64, rate: u32) -> Arc<AudioSource> {
    let frames = (seconds * f64::from(rate)) as usize;
    let samples = (0..frames)
        .map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin()) as f32)
        .collect();
    Arc::new(AudioSource::Memory(DecodedAudio::new(samples, 1, rate)))
}

/// `seconds` of output through a varispeed voice from timeline `from`, at
/// transport `rate`: the left channel, and where the voice ended up.
fn play_varispeed(
    item: &ItemSnapshot,
    rate: f64,
    from: f64,
    seconds: f64,
) -> (Vec<f32>, Option<f64>) {
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let audio = item.audio.clone().expect("audio");
    let blocks = (seconds * f64::from(SR)) as usize / BLOCK;
    let mut out = Vec::with_capacity(blocks * BLOCK);
    let mut last = None;
    for b in 0..blocks {
        let start = from + (b * BLOCK) as f64 * rate / f64::from(SR);
        let mut bus = StereoBuffer::zeroed(BLOCK, SR);
        voices.begin();
        let voice = voices
            .voice(item.key, Kind::Varispeed, &pool, true)
            .expect("an offline render makes its voice");
        assert!(voice.is_varispeed());
        mix_item_warped(&mut bus, &audio, item, voice, start, SR, rate);
        last = voice.at;
        voices.end(&pool);
        out.extend(bus.samples.chunks(2).map(|f| f[0]));
    }
    (out, last)
}

/// RMS of `x`.
fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
}

/// The residual of `x` against the best-fitting sine at `hz` (sampled at
/// [`SR`]), as dB below the sine.
fn snr(x: &[f32], hz: f64) -> f64 {
    let w = |n: usize| std::f64::consts::TAU * hz * n as f64 / f64::from(SR);
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (n, &v) in x.iter().enumerate() {
        let (s, c) = w(n).sin_cos();
        let v = f64::from(v);
        (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + v * s, xc + v * c);
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let err: f64 = x
        .iter()
        .enumerate()
        .map(|(n, &v)| {
            let (s, c) = w(n).sin_cos();
            (f64::from(v) - a * s - b * c).powi(2)
        })
        .sum();
    20.0 * (a.hypot(b) / std::f64::consts::SQRT_2 / (err / x.len() as f64).sqrt()).log10()
}

#[test]
fn varispeed_at_half_speed_drops_an_octave_on_the_map() {
    let mut item = ItemSnapshot::of(tone(440.0, 4.0), 8.0);
    item.play_rate = 0.5;
    item.warped = true;
    item.warp = None;
    let (out, at) = play_varispeed(&item, 1.0, 0.0, 2.0);
    let hz = frequency(&out);
    assert!(near(hz, 220.0, 0.02), "{hz} Hz");
    // Whole blocks of two seconds, at half speed: to the sample.
    let played = ((2.0 * f64::from(SR)) as usize / BLOCK * BLOCK) as f64 * 0.5;
    let at = at.expect("played");
    assert!((at - played).abs() < 0.01, "source at {at}, not {played}");
}

#[test]
fn varispeed_converts_a_44k1_source_cleanly_across_blocks() {
    // A 44.1 kHz source at speed into 48 kHz: the sinc's quality, block
    // after block, with no seam where one block meets the next.
    let item = ItemSnapshot::of(tone_at(1_000.0, 3.0, 44_100), 3.0);
    let (out, _) = play_varispeed(&item, 1.0, 0.0, 2.0);
    let s = snr(&out[4_800..out.len() - 4_800], 1_000.0);
    println!("44.1k -> 48k through the varispeed voice: SNR {s:.1} dB");
    assert!(s > 70.0, "SNR {s:.1} dB");
}

#[test]
fn varispeed_does_not_alias_what_it_speeds_past_nyquist() {
    // 18 kHz at 1.5× is 27 kHz: past 24 kHz, so it must go, not fold back
    // to 21 kHz as linear interpolation folds it.
    let mut item = ItemSnapshot::of(tone(18_000.0, 4.0), 2.0);
    item.play_rate = 1.5;
    item.warped = true;
    item.warp = None;
    let (sinc, _) = play_varispeed(&item, 1.0, 0.0, 1.0);
    let sinc = 20.0 * (rms(&sinc[4_800..]) / (0.5 / std::f64::consts::SQRT_2)).log10();
    // The linear path, for comparison.
    let audio = item.audio.clone().expect("audio");
    let mut linear = Vec::new();
    for b in 0..(f64::from(SR) as usize / BLOCK) {
        let start = (b * BLOCK) as f64 / f64::from(SR);
        let mut bus = StereoBuffer::zeroed(BLOCK, SR);
        mix_item_into_bus(
            &mut bus,
            &audio,
            &item,
            start,
            start + BLOCK as f64 / f64::from(SR),
            SR,
            1.0,
        );
        linear.extend(bus.samples.chunks(2).map(|f| f[0]));
    }
    let linear = 20.0 * (rms(&linear[4_800..]) / (0.5 / std::f64::consts::SQRT_2)).log10();
    println!("18 kHz at 1.5x: sinc {sinc:.1} dB, linear {linear:.1} dB");
    assert!(sinc < -60.0, "sinc lets {sinc:.1} dB through");
    assert!(sinc < linear - 40.0);
}

#[test]
fn varispeed_starts_a_locate_on_the_signal_not_from_silence() {
    // Starting 1 s into an item: the first frames are already the tone
    // (the seek led in on the source), not a ramp from the primed zeros.
    let item = ItemSnapshot::of(tone_at(1_000.0, 3.0, 44_100), 3.0);
    let (out, _) = play_varispeed(&item, 1.0, 1.0, 0.1);
    let head = &out[..64];
    let want: Vec<f32> = (0..64)
        .map(|n| {
            let t = 1.0 + n as f64 / f64::from(SR);
            (0.5 * (std::f64::consts::TAU * 1_000.0 * t).sin()) as f32
        })
        .collect();
    let worst = head
        .iter()
        .zip(&want)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-3, "the first 64 frames are off by {worst}");
}

/// What the sinc varispeed costs: twelve 44.1 kHz stems into 48 kHz at
/// speed, ten seconds, as a share of real time. `-- --ignored
/// twelve_stems_resampled`.
#[test]
#[ignore = "a measurement, not a check"]
fn twelve_stems_resampled_cost() {
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let items: Vec<_> = (0..12)
        .map(|i| {
            let mut item = ItemSnapshot::of(tone_at(110.0 * f64::from(i + 1), 12.0, 44_100), 12.0);
            item.key = i as u64;
            item.warp = None;
            item
        })
        .collect();
    let seconds = 10.0;
    let blocks = (seconds * f64::from(SR)) as usize / BLOCK;
    let mut bus = StereoBuffer::zeroed(BLOCK, SR);
    let mut times = Vec::with_capacity(blocks);
    let began = std::time::Instant::now();
    for b in 0..blocks {
        let start = (b * BLOCK) as f64 / f64::from(SR);
        let t = std::time::Instant::now();
        bus.fill(0.0);
        voices.begin();
        for item in &items {
            let audio = item.audio.clone().expect("audio");
            let voice = voices
                .voice(item.key, Kind::Varispeed, &pool, true)
                .expect("voice");
            mix_item_warped(&mut bus, &audio, item, voice, start, SR, 1.0);
        }
        voices.end(&pool);
        if b > 0 {
            times.push(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    let total = began.elapsed().as_secs_f64();
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    println!(
        "12 stems 44.1k->48k, sinc 64: {:.1}% of real time; blocks p50 {:.3} p99 {:.3} max {:.3} ms of {:.2}",
        100.0 * total / seconds,
        at(0.5),
        at(0.99),
        at(1.0),
        BLOCK as f64 / f64::from(SR) * 1e3
    );
}

#[test]
fn the_windowed_engine_plays_an_item_slowed_its_pitch_kept() {
    let mut item = ItemSnapshot::of(tone(440.0, 4.0), 8.0);
    item.play_rate = 0.5;
    item.warped = true;
    item.warp = Some(EngineId::WINDOWED);
    let pool = Pool::new(SR);
    let mut voices = Voices::default();
    let audio = item.audio.clone().expect("audio");
    let mut out = Vec::new();
    let mut last = None;
    let blocks = (2.0 * f64::from(SR)) as usize / BLOCK;
    for b in 0..blocks {
        let start = (b * BLOCK) as f64 / f64::from(SR);
        let mut bus = StereoBuffer::zeroed(BLOCK, SR);
        voices.begin();
        let voice = voices
            .voice(item.key, Kind::Stretch(EngineId::WINDOWED), &pool, true)
            .expect("an offline render makes a windowed voice");
        mix_item_warped(&mut bus, &audio, &item, voice, start, SR, 1.0);
        last = voice.at;
        voices.end(&pool);
        out.extend(bus.samples.chunks(2).map(|f| f[0]));
    }
    let hz = frequency(&out);
    assert!(near(hz, 440.0, 0.02), "{hz} Hz");
    let played = (blocks * BLOCK) as f64 * 0.5;
    let at = last.expect("played");
    assert!((at - played).abs() < 1.0, "source at {at}, not {played}");
}

/// A render that goes back a little (the render ahead rewinding to an
/// edit's cut, under the seek distance): the voice seeks rather than
/// freezing until the map catches it up.
#[test]
fn a_voice_taken_back_a_little_seeks_rather_than_freezing() {
    for kind in [Kind::Stretch(EngineId::PHASE_VOCODER), Kind::Varispeed] {
        let mut item = ItemSnapshot::of(tone(440.0, 4.0), 8.0);
        item.play_rate = 0.5;
        item.warped = true;
        let pool = Pool::new(SR);
        let mut voices = Voices::default();
        let audio = item.audio.clone().expect("audio");
        let mut render = |start: f64| {
            let mut bus = StereoBuffer::zeroed(BLOCK, SR);
            voices.begin();
            let voice = voices.voice(item.key, kind, &pool, true).expect("voice");
            mix_item_warped(&mut bus, &audio, &item, voice, start, SR, 1.0);
            let at = voice.at.expect("played");
            voices.end(&pool);
            at
        };
        let block = BLOCK as f64 / f64::from(SR);
        for b in 0..20 {
            render(f64::from(b) * block);
        }
        // Back 10 ms, and on from there.
        let back = 20.0 * block - 0.01;
        let at = render(back);
        let want = (back + block) * 0.5 * f64::from(SR);
        assert!(
            (at - want).abs() < 1.0,
            "{kind:?}: at {at}, the map says {want}"
        );
    }
}

#[test]
fn lead_ins_spread_over_the_stagger() {
    // Neighbouring keys (twelve stems, keyed 0..12) land all over the hop.
    let leads: Vec<usize> = (0..12).map(super::lead_in).collect();
    assert!(leads.iter().all(|&l| l < super::STAGGER));
    let mut sorted = leads.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 12, "distinct: {leads:?}");
    let spread = sorted[11] - sorted[0];
    assert!(
        spread > super::STAGGER / 2,
        "spread over the hop: {leads:?}"
    );
}
