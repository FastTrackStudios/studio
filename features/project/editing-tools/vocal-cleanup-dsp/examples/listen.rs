//! What the library finds in a WAV file.
//!
//! `cargo run --release -p vocal-cleanup-dsp --example listen -- <file.wav> [table|attacks|gaps] [from] [to]`

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (samples, rate) = read(&args[1]);
    let number = |n: usize, or: f64| args.get(n).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (from, to) = (number(3, 0.0), number(4, f64::MAX));
    println!("{:.2} s at {rate} Hz", samples.len() as f64 / rate);
    let clock = Instant::now();
    match args.get(2).map_or("gaps", String::as_str) {
        "table" => {
            let rows = vocal_cleanup_dsp::table(&samples, rate);
            eprintln!("{:?}", clock.elapsed());
            for (i, two) in rows.chunks(4).enumerate() {
                let at = i as f64 * 0.02;
                if (from..to).contains(&at) {
                    let (db, look) = &two[0];
                    let max = two.iter().map(|t| t.0).fold(f64::MIN, f64::max);
                    println!(
                        "{at:7.2} {db:6.1} {max:6.1} c{:5.0} f{:.2} p{:.2} b{:5.1}",
                        look.centroid, look.flat, look.pitched, look.bright
                    );
                }
            }
        }
        "attacks" => {
            let found = vocal_cleanup_dsp::attacks(&samples, rate, number(5, 0.5));
            println!("{} attacks in {:?}", found.len(), clock.elapsed());
            let shown: Vec<String> = found
                .iter()
                .filter(|t| (from..to).contains(*t))
                .map(|t| format!("{t:.4}"))
                .collect();
            println!("{}", shown.join(" "));
        }
        _ => {
            let settings = vocal_cleanup_dsp::Settings::default();
            let kept = vocal_cleanup_dsp::sounding(&samples, rate, &settings);
            println!("{} kept in {:?}", kept.len(), clock.elapsed());
            for (a, b) in kept.iter().filter(|k| k.1 > from && k.0 < to) {
                print!("{a:.2}-{b:.2} ");
            }
            let clock = Instant::now();
            let found = vocal_cleanup_dsp::between_phrases(&samples, rate, &settings);
            println!("\n{} found in {:?}", found.len(), clock.elapsed());
            for f in found.iter().filter(|f| f.end > from && f.start < to) {
                println!(
                    "{:?} {:.3}-{:.3} ({:.0} ms) {:.0} dB sure {:.2}",
                    f.kind,
                    f.start,
                    f.end,
                    (f.end - f.start) * 1e3,
                    f.peak_db,
                    f.sure
                );
            }
        }
    }
}

/// The first channel of a WAV of 16, 24 or 32-bit whole numbers or 32-bit floats.
fn read(path: &str) -> (Vec<f32>, f64) {
    let bytes = std::fs::read(path).expect("the file");
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let half = |at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
    let (mut at, mut form) = (12, (1, 1, 48_000, 16));
    while at + 8 <= bytes.len() {
        let (name, len, body) = (&bytes[at..at + 4], word(at + 4), at + 8);
        if name == b"fmt " {
            form = (half(body), half(body + 2), word(body + 4), half(body + 14));
        } else if name == b"data" {
            let (kind, channels, rate, bits) = form;
            let data = &bytes[body..(body + len).min(bytes.len())];
            let samples = data
                .chunks_exact(channels * bits / 8)
                .map(|f| match (bits, kind) {
                    (16, _) => f32::from(i16::from_le_bytes([f[0], f[1]])) / 32_768.0,
                    (24, _) => (i32::from_le_bytes([0, f[0], f[1], f[2]]) >> 8) as f32 / 8_388_608.0,
                    (_, 3) => f32::from_le_bytes([f[0], f[1], f[2], f[3]]),
                    _ => i32::from_le_bytes([f[0], f[1], f[2], f[3]]) as f32 / 2_147_483_648.0,
                })
                .collect();
            return (samples, rate as f64);
        }
        at = body + len + len % 2;
    }
    panic!("no data in {path}")
}
