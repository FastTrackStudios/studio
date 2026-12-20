//! Read-only comparison of ordinary and Studio EQ imports. Optional second
//! argument is a stereo float WAV for exercising every translated processor.
//! For one isolated insert, a third path compares a latency-compensated
//! reference render. The input must have the same level and start time.
use eq_dsp::stage::{self, Values};
use project::ProjectState;
use rpp_to_project::{What, open, open_with_studio_eq};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let file = rpp::parse_project_text(&std::fs::read_to_string(args.next().ok_or("expected an RPP path")?)?)?;
    let original = ProjectState::default().apply_all(&open(&file).actions).expect("ordinary import");
    let opened = open_with_studio_eq(&file);
    let state = ProjectState::default().apply_all(&opened.actions).expect("Studio EQ import");
    let mut kept = 0;
    for note in &opened.not_carried {
        if let What::ProQ4 { slot, kept: Some(why) } = &note.what {
            eprintln!("Kept slot {slot} because {why}");
            kept += 1;
        }
    }
    let contract = eq::parameters();
    let mut settings = Vec::new();
    let mut slots = Vec::new();
    let mut bands = 0;
    let mut dynamic = 0;
    let mut spectral = 0;
    let mut external = 0;
    let mut bypassed = 0;
    let mut found = 0;
    let mut points = 0;
    assert_eq!(state.effects.chains().len(), original.effects.chains().len());
    for before in original.effects.chains() {
        let after = state.effects.chain(before.owner).expect("same chain");
        assert_eq!(before.chain.bypass, after.bypass);
        let old = &before.chain.lanes[0].blocks;
        let new = &after.lanes[0].blocks;
        assert_eq!(old.len(), new.len());
        for (source, target) in old.iter().zip(new) {
            let id = source.kind.processor().to_string();
            if !matches!(
                id.as_str(),
                "vst3:ED57BD725C60467EA64DD2F400758B6F" | "clap:com.FabFilter.Pro-Q.4" | "vst:FabFilter Pro-Q 4.vst"
            ) {
                assert_eq!(source, target);
                continue;
            }
            found += 1;
            if source == target {
                continue;
            }
            assert_eq!(target.kind.processor().to_string(), "fts:eq");
            assert_eq!(
                (&source.id, source.bypass, source.unloaded, source.wet),
                (&target.id, target.bypass, target.unloaded, target.wet)
            );
            bypassed += usize::from(target.bypass || target.unloaded || after.bypass);
            let slot = effect_chains::BlockId(source.id.parse()?);
            let lane = |index| automation::Target::Parameter { slot, index }.address();
            if let Some(original_lane) = original.automation.on(&lane(556)) {
                let native_lane = state.automation.on(&lane(1)).expect("output automation");
                assert_eq!(original_lane.points, native_lane.points);
                points += native_lane.points.len();
            }
            let mut values = Values::default();
            for (key, value) in &target.params {
                let i = contract
                    .iter()
                    .position(|p| signal::parameter_key(&p.id) == *key)
                    .expect("known parameter");
                let p = &contract[i];
                values.0[i] = p.plain(p.normalize(*value));
                assert!((values.0[i] - value).abs() < 0.01, "{key} {value} became {}", values.0[i]);
            }
            for i in 0..eq::BANDS {
                if values.band(i, eq::id::BAND_ON) == 0.0 {
                    continue;
                }
                bands += 1;
                dynamic += usize::from(values.band(i, eq::id::BAND_DYN_RANGE) != 0.0);
                spectral += usize::from(values.band(i, eq::id::BAND_SPECTRAL) != 0.0);
                if values.band(i, eq::id::BAND_DYN_KEY) != 0.0 {
                    external += 1;
                    if target.key.is_none() {
                        eprintln!("External detector on slot {} ({id}) has no explicit key route", target.id);
                    }
                }
            }
            slots.push(source.id.as_str());
            settings.push(values);
        }
    }
    println!(
        "{found} source inserts, {} translated ({bypassed} bypassed/offline), {kept} kept, {bands} enabled bands, {dynamic} dynamic, {spectral} spectral, {external} external, {points} output automation points",
        settings.len()
    );
    assert_eq!(found, settings.len() + kept);
    if let Some(path) = args.next() {
        if let Some(reference) = args.next() {
            let [values] = settings.as_slice() else {
                return Err("comparison requires exactly one translated EQ".into());
            };
            compare(values, path, reference)?;
        } else {
            exercise(&settings, &slots, path)?;
        }
    }
    Ok(())
}

fn exercise(settings: &[Values], slots: &[&str], path: std::ffi::OsString) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    assert_eq!(spec.channels, 2);
    let mut audio = reader.samples::<f32>();
    let mut samples = [0.0; 512];
    let mut frames = 0_u64;
    let mut processors: Vec<_> = settings.iter().map(|v| stage::stage(v, spec.sample_rate, 256)).collect();
    let mut peaks = vec![0.0_f64; settings.len()];
    loop {
        let mut count = 0;
        for (dst, sample) in samples.iter_mut().zip(audio.by_ref()) {
            *dst = f64::from(sample?);
            count += 1;
        }
        if count == 0 {
            break;
        }
        samples[count..].fill(0.0);
        frames += (count / 2) as u64;
        let frame = &samples;
        let l: [f64; 256] = std::array::from_fn(|i| frame[2 * i]);
        let r: [f64; 256] = std::array::from_fn(|i| frame[2 * i + 1]);
        for (processor, peak) in processors.iter_mut().zip(&mut peaks) {
            let (mut left, mut right) = (l, r);
            processor.process_keyed(&mut left, &mut right, Some((&l, &r)));
            for sample in left.into_iter().chain(right) {
                assert!(sample.is_finite());
                *peak = peak.max(sample.abs());
            }
        }
    }
    for (slot, peak) in slots.iter().zip(&peaks) {
        if *peak > 1.0 {
            println!("Slot {slot} peaked at {:+.2} dBFS on the shared test input", 20.0 * peak.log10());
        }
    }
    let peak = peaks.into_iter().fold(0.0_f64, f64::max);
    println!(
        "{} stereo frames per insert at {} Hz, maximum absolute output {peak:.5}",
        frames, spec.sample_rate
    );
    Ok(())
}

fn compare(values: &Values, path: std::ffi::OsString, reference: std::ffi::OsString) -> Result<(), Box<dyn std::error::Error>> {
    let mut input = hound::WavReader::open(path)?;
    let mut reference = hound::WavReader::open(reference)?;
    if input.spec() != reference.spec() || input.spec().channels != 2 || input.duration() != reference.duration() {
        return Err("expected matching stereo WAVs".into());
    }
    let mut processor = stage::stage(values, input.spec().sample_rate, 256);
    let delay = processor.latency() as usize;
    let frames = input.duration() as usize;
    let mut source = input.samples::<f32>();
    let mut expected = reference.samples::<f32>();
    let (mut energy, mut error, mut peak) = (0.0, 0.0, 0.0_f64);
    let (mut actual, mut cross) = (0.0, 0.0);
    for offset in (0..frames + delay).step_by(256) {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        for (left, right) in l.iter_mut().zip(&mut r).take(frames.saturating_sub(offset)) {
            *left = f64::from(source.next().ok_or("short input")??);
            *right = f64::from(source.next().ok_or("short input")??);
        }
        processor.process(&mut l, &mut r);
        for (i, pair) in l.into_iter().zip(r).enumerate() {
            if !(delay..delay + frames).contains(&(offset + i)) {
                continue;
            }
            for sample in [pair.0, pair.1] {
                let reference = f64::from(expected.next().ok_or("short reference")??);
                let diff = sample - reference;
                energy += reference * reference;
                actual += sample * sample;
                cross += sample * reference;
                error += diff * diff;
                peak = peak.max(diff.abs());
            }
        }
    }
    if energy == 0.0 || !error.is_finite() {
        return Err("silent reference or invalid output".into());
    }
    println!(
        "Level difference {:+.3} dB, correlation {:.7}, Studio auto gain {:+.3} dB",
        10.0 * (actual / energy).log10(),
        cross / (actual * energy).sqrt(),
        processor.parametric.auto_gain_db()
    );
    println!(
        "{frames} frames, {delay} samples compensated, residual {:.2} dB relative to reference RMS, peak error {peak:.7}",
        10.0 * (error / energy).log10()
    );
    Ok(())
}
