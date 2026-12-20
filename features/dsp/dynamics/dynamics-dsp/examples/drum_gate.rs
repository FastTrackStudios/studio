//! Render mono f32le (interleaved with an optional mono key) to aligned f32le.
//! Arguments are mode index, threshold dB, floor dB, length ms, debleed and optionally "key".
use dynamics_dsp::gate::{DrumGate, Settings};
use gate::Mode;
use std::io::{self, Read, Write};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut next = || args.next().ok_or("expected mode threshold floor length debleed [key]");
    let settings = Settings {
        mode: Mode::from_index(next()?.parse()?),
        threshold_db: next()?.parse()?,
        reduction_db: next()?.parse()?,
        length_ms: next()?.parse()?,
        debleed: next()?.parse()?,
        ..Settings::default()
    };
    let keyed = args.next().as_deref() == Some("key");
    let mut gate = DrumGate::new(48_000.0, 1, settings);
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let stride = if keyed { 8 } else { 4 };
    if !input.len().is_multiple_of(stride) {
        return Err("incomplete input frame".into());
    }
    let latency = gate.latency();
    input.resize(input.len() + stride * latency, 0);
    let mut out = io::BufWriter::new(io::stdout().lock());
    for (i, bytes) in input.chunks_exact(stride).enumerate() {
        let mut frame = [f64::from(f32::from_le_bytes(bytes[..4].try_into()?))];
        let key = [f64::from(f32::from_le_bytes(bytes[stride - 4..].try_into()?))];
        gate.process_frame(&mut frame, keyed.then_some(&key));
        if i >= latency {
            out.write_all(&(frame[0] as f32).to_le_bytes())?;
        }
    }
    out.flush()?;
    Ok(())
}
