//! Audition a two-model grid on a mono 48 kHz float WAV.
use amp_sim_dsp::cab::{Cabinet, Mic};
use std::{env, error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let bytes = fs::read(args.next().ok_or("expected grid.cab")?)?;
    let mut input = hound::WavReader::open(args.next().ok_or("expected mono input.wav")?)?;
    let spec = input.spec();
    if spec.channels != 1 || spec.sample_rate != 48000 {
        return Err("expected mono 48 kHz".into());
    }
    let cab = Cabinet::read(&bytes, spec.sample_rate).ok_or("invalid grid")?;
    let mut out = hound::WavWriter::create(args.next().ok_or("expected output.wav")?, spec)?;
    let travel = args.any(|arg| arg == "--travel");
    let pair = |x| {
        [
            Mic {
                model: 0,
                position: x,
                distance: x,
                gain: 0.6,
            },
            Mic {
                model: 1,
                position: 0.35,
                distance: 0.25,
                gain: 0.4,
            },
        ]
    };
    let mut voice = cab.moving(&pair(0.), travel);
    let mut audio = input.samples::<f32>().collect::<Result<Vec<_>, _>>()?;
    let length = audio.len() as f32;
    for (i, block) in audio.chunks_mut(480).enumerate() {
        let phase = std::f32::consts::TAU * (i * 480) as f32 / length;
        voice.move_to(&pair(0.5 - 0.5 * phase.cos()), travel);
        voice.process(block);
        for &sample in block.iter() {
            out.write_sample(sample)?;
        }
    }
    out.finalize()?;
    Ok(())
}
