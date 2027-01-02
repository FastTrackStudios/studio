//! Two exact passes of one frozen mix. No file is written. The original
//! figures and residual preserve level changes. The audition and picture
//! use the quieter of the two levels so a gain boost cannot win by volume.
use crate::{Work, files, measure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use jobs::JobsRef;
use render::{Bands, Figures, Hears, ListenError, Mixdown, PlannedFile, SILENCE, Span};
use serde_json::{Value, json};

fn failed(why: impl ToString) -> ListenError {
    ListenError::Failed { why: why.to_string() }
}

/// What of a comparison is answered.
#[derive(Debug, Clone, Copy, Default)]
pub struct Answers {
    /// Both excerpts as sound.
    pub inline: bool,
    /// Only what matters ([`render::SoundsShort`]), with no picture.
    pub short: bool,
}

/// The song's sections that `span` holds a second or more of, when it's
/// over several: one alone is the whole of what's compared.
fn sections_in(mix: &impl Mixdown, span: Span) -> Option<Vec<marker::Region>> {
    let held = |region: &marker::Region| region.end.min(span.to) - region.start.max(span.from) >= 1.0;
    let held: Vec<_> = mix.song().marks.regions().iter().filter(|region| held(region)).cloned().collect();
    (held.len() > 1).then_some(held)
}

pub fn compare<M: Mixdown>(
    mut mix: M,
    change: impl FnOnce(&mut M),
    span: Span,
    source: Hears,
    answers: Answers,
    jobs: &JobsRef,
) -> Result<Value, ListenError> {
    let Answers { inline, short } = answers;
    span.check()?;
    let rate = mix.rate();
    let file = PlannedFile {
        path: String::new(),
        from: span.from,
        to: span.to,
        hears: source,
    };
    let frames = file.frames(rate);
    if frames == 0 || frames > 14_400_000 || span.to > 86400. || span.from < -3600. || (inline && span.seconds() > 10.) {
        return Err(failed(
            "compare one frame to 14,400,000 frames, within the first day and one hour of pre-roll. Inline audio is limited to 10 seconds",
        ));
    }
    let mut work = Work::start(Some(jobs), "Compare mix".into());
    work.total(2 * frames);
    let pass = |mix: &M, work: &mut Work<'_>| {
        let samples = files::rendered(mix, &file.hears, &file, 0., None, work)?;
        if !work.losses.is_empty() {
            return Err(failed(work.losses.join(", ")));
        }
        Ok(samples)
    };
    let mut a = pass(&mix, &mut work)?;
    change(&mut mix);
    let mut b = pass(&mix, &mut work)?;
    let before = measure::figures(&a, rate, Bands::Octave);
    let after = measure::figures(&b, rate, Bands::Octave);
    let delta = after.minus(&before);
    let null_db = residual(&a, &b);
    let said = short.then(|| {
        let sections = sections_in(&mix, span);
        crate::sounds::compared(&a, &b, rate, crate::sounds::From::A(span.from), sections.as_deref()).short()
    });
    let (left, right) = matching(&before, &after);
    for (samples, gain) in [(&mut a, left), (&mut b, right)] {
        let scale = 10_f32.powf(gain as f32 / 20.);
        for sample in samples {
            *sample *= scale;
        }
    }
    let audio = if inline {
        Some(json!({"before":wav(&a,rate)?,"after":wav(&b,rate)?}))
    } else {
        None
    };
    if let Some(said) = said {
        let mut said = serde_json::to_value(said).map_err(failed)?;
        said["audible"] = json!(null_db > -90.);
        said["clipped_samples"] = json!({"a": before.clipped_samples, "b": after.clipped_samples});
        if audio.is_some() {
            said["wav_base64"] = json!(audio);
        }
        return Ok(said);
    }
    Ok(
        json!({"span":span,"before":before,"after":after,"delta":delta,"audible":null_db > -90.,"null_db":null_db,
        "match_db":{"before":left,"after":right},"matched_null_db":residual(&a,&b),
        "waveform_png_base64":picture(&a,&b)?,"wav_base64":audio,"exact":true}),
    )
}

fn matching(a: &Figures, b: &Figures) -> (f64, f64) {
    if a.rms_dbfs <= SILENCE || b.rms_dbfs <= SILENCE {
        return (0., 0.);
    }
    let delta = if a.loudness.integrated_lufs > SILENCE && b.loudness.integrated_lufs > SILENCE {
        b.loudness.integrated_lufs - a.loudness.integrated_lufs
    } else {
        b.rms_dbfs - a.rms_dbfs
    };
    (delta.min(0.), (-delta).min(0.))
}

fn residual(a: &[f32], b: &[f32]) -> f64 {
    let peak = a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0_f32, f32::max);
    (20. * f64::from(peak).log10()).max(SILENCE)
}

fn wav(stereo: &[f32], rate: u32) -> Result<String, ListenError> {
    let frames = (stereo.len() / 2 * 16000 + rate as usize / 2) / rate as usize;
    let samples = files::resample(stereo, rate, 16000, frames)?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::new(&mut bytes, spec).map_err(failed)?;
    for pair in samples.chunks_exact(2) {
        writer
            .write_sample(((pair[0] + pair[1]) * 0.5 * 32767.).round() as i16)
            .map_err(failed)?;
    }
    writer.finalize().map_err(failed)?;
    Ok(STANDARD.encode(bytes.into_inner()))
}

fn picture(a: &[f32], b: &[f32]) -> Result<String, ListenError> {
    const WIDTH: usize = 640;
    const HEIGHT: usize = 192;
    let mut pixels = [15, 20, 27].repeat(WIDTH * HEIGHT);
    for (samples, mid, colour) in [(a, 48, [93, 192, 255]), (b, 144, [111, 224, 167])] {
        let frames = samples.len() / 2;
        for x in 0..WIDTH {
            let start = x * frames / WIDTH;
            let end = ((x + 1) * frames / WIDTH).max(start + 1);
            let peak = samples[2 * start..2 * end].iter().map(|s| s.abs()).fold(0_f32, f32::max);
            let height = (peak.min(1.) * 45.).round() as usize;
            for y in mid - height..=mid + height {
                let offset = (y * WIDTH + x) * 3;
                pixels[offset..offset + 3].copy_from_slice(if peak >= 1. { &[255, 92, 79] } else { &colour });
            }
        }
    }
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, WIDTH as u32, HEIGHT as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().map_err(failed)?.write_image_data(&pixels).map_err(failed)?;
    Ok(STANDARD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_measures_clipping_bias_and_quiet_spans_per_channel() {
        let mut audio = vec![0.; 96000];
        for pair in audio[48000..].chunks_exact_mut(2) {
            pair.copy_from_slice(&[0.25, -0.5]);
        }
        audio[48000] = 1.;
        audio[48001] = -1.;
        let read = measure::figures(&audio, 48000, Bands::Octave);
        assert_eq!(read.clipped_samples, 2);
        assert_eq!(read.silence, [Span::new(0., 0.5)]);
        assert!((read.dc[0] - 0.125).abs() < 0.0001);
        assert!((read.dc[1] + 0.25).abs() < 0.0001);
        let quiet = measure::figures(&vec![0.; 96000], 48000, Bands::Octave);
        assert_eq!(quiet.silence, [Span::new(0., 1.)]);
        assert_eq!(quiet.minus(&read).clipped_samples, -2);
        assert_eq!(matching(&read, &quiet), (0., 0.));
    }

    #[test]
    fn compare_picture_places_a_column_at_each_click() {
        let mut audio = vec![0.; 12800];
        for x in [42, 104, 351] {
            audio[x * 20] = 0.75;
        }
        let bytes = STANDARD.decode(picture(&audio, &audio).unwrap()).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels).unwrap();
        for y in [28, 124] {
            let peaks = (0..640).filter(|x| pixels[(y * 640 + x) * 3] != 15).collect::<Vec<_>>();
            assert_eq!(peaks, [42, 104, 351]);
        }
    }
}
