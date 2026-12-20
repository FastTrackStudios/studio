//! Render an isolated Studio insert at 48 kHz with its plain project parameters.
//! Arguments are name=value pairs. stdin is interleaved stereo f32le with an
//! extra key pair for external detection. stdout is interleaved stereo f32le.
use std::io::{self, Read, Write};

use comp_engine::{Values, oversampling_of, pro_c_config};
use dynamics_dsp::comp::ProcessSpec;

type Error = Box<dyn std::error::Error>;

fn settings(args: impl Iterator<Item = String>) -> Result<Values, Error> {
    let mut values = Values::default();
    let parameters = comp::parameters();
    for pair in args {
        let (key, text) = pair.split_once('=').ok_or("expected name=value")?;
        let index = comp::position(key).ok_or_else(|| format!("unknown parameter {key}"))?;
        let p = &parameters[index];
        let value = text.parse::<f64>()?;
        if !(p.min..=p.max).contains(&value) {
            return Err(format!("out of range {pair}").into());
        }
        values.0[index] = value;
    }
    Ok(values)
}

fn main() -> Result<(), Error> {
    let values = settings(std::env::args().skip(1))?;
    let keyed = values.get(comp::id::SC_SOURCE) >= 0.5 || values.get(comp::id::DUCKING) >= 0.5;
    let config = pro_c_config(&values, None, values.get(comp::id::LOOKAHEAD), oversampling_of(&values));
    let mut processor = config.prepare(ProcessSpec::new(48_000.0, 512)?)?.processor();
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let stride = if keyed { 16 } else { 8 };
    if !input.len().is_multiple_of(stride) {
        return Err("incomplete input frame".into());
    }
    let mut output = io::BufWriter::new(io::stdout().lock());
    for block in input.chunks(512 * stride) {
        let frames = block.len() / stride;
        let mut channels = [[0.0; 512]; 4];
        for (i, frame) in block.chunks_exact(stride).enumerate() {
            for (channel, sample) in channels.iter_mut().zip(frame.as_chunks::<4>().0) {
                channel[i] = f64::from(f32::from_le_bytes(*sample));
            }
        }
        let [left, right, key_l, key_r] = &mut channels;
        if keyed {
            processor.process_stereo_with_sidechain(&mut left[..frames], &mut right[..frames], &key_l[..frames], &key_r[..frames])?;
        } else {
            processor.process_stereo(&mut left[..frames], &mut right[..frames])?;
        }
        for i in 0..frames {
            output.write_all(&(left[i] as f32).to_le_bytes())?;
            output.write_all(&(right[i] as f32).to_le_bytes())?;
        }
    }
    output.flush()?;
    Ok(())
}
