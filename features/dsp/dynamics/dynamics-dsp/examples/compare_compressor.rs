//! Stream stereo f32le from stdin to stdout for offline audio comparisons.
//! Arguments are style, threshold (dB), ratio, knee (dB), attack and release (ms),
//! range (dB) and sample rate (Hz). No makeup, colour, EQ or lookahead.
//! Add --keyed first to read L/R/key L/key R frames. Output is always stereo.
use std::io::{self, Read, Write};

use comp::CompressionStyle;
use dynamics_dsp::comp::{CompressorConfig, Model, ProCControls, ProcessSpec};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let keyed = args.next_if(|s| s == "--keyed").is_some();
    let name = args.next().ok_or("missing style")?;
    let style = CompressionStyle::ALL
        .into_iter()
        .find(|s| s.label().eq_ignore_ascii_case(&name))
        .ok_or("unknown style")?;
    let mut number = || -> Result<f64, Box<dyn std::error::Error>> { Ok(args.next().ok_or("missing parameter")?.parse()?) };
    let controls = ProCControls {
        style,
        ducking: keyed,
        threshold_db: number()?,
        ratio: number()?,
        knee_db: number()?,
        attack_ms: number()?,
        release_ms: number()?,
        range_db: number()?,
        ..Default::default()
    };
    let spec = ProcessSpec::new(number()?, 512)?;
    let mut processor = CompressorConfig::new(Model::ProC(controls)).prepare(spec)?.processor();
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut bytes = [0u8; 512 * 16];
    let stride = if keyed { 16 } else { 8 };
    loop {
        let block = &mut bytes[..512 * stride];
        let mut len = 0;
        while len < block.len() {
            let n = input.read(&mut block[len..])?;
            if n == 0 {
                break;
            }
            len += n;
        }
        if len == 0 {
            break;
        }
        if !len.is_multiple_of(stride) {
            return Err("incomplete input frame".into());
        }
        let mut channels = [[0.0; 512]; 4];
        for (i, frame) in block[..len].chunks_exact(stride).enumerate() {
            for (channel, sample) in channels.iter_mut().zip(frame.chunks_exact(4)) {
                channel[i] = f32::from_le_bytes(sample.try_into()?) as f64;
            }
        }
        let [left, right, key_l, key_r] = &mut channels;
        let n = len / stride;
        if keyed {
            processor.process_stereo_with_sidechain(&mut left[..n], &mut right[..n], &key_l[..n], &key_r[..n])?;
        } else {
            processor.process_stereo(&mut left[..n], &mut right[..n])?;
        }
        for i in 0..n {
            output.write_all(&(left[i] as f32).to_le_bytes())?;
            output.write_all(&(right[i] as f32).to_le_bytes())?;
        }
    }
    output.flush()?;
    Ok(())
}
