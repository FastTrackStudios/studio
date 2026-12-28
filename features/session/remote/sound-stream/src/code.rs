//! Stereo sound to bytes and back without losing a bit.
//!
//! FLAC's way, for runs as short as a few milliseconds that each stand
//! alone: guess every sample from the ones before it (a polynomial of order
//! 0 to 4), send how wrong the guess was (Rice codes, a parameter for every
//! [`PART`] samples), and send the sides' difference when that's shorter.
//!
//! The numbers coded are the sound at 24 bits when every sample is one
//! (`x * 2^23` is whole), which a mix sent at [`Depth::Bits24`] always is.
//! Else they're the `f32`s' own bits, put in order, so floating point comes
//! back exactly too, at about twice the size.

use crate::{
    StreamError,
    bits::{Reader, Writer},
};

/// The most frames one run may hold.
pub const MOST_FRAMES: usize = 8_192;
/// Samples that share a Rice parameter.
const PART: usize = 64;
/// From this many ones on, the number follows as it is.
const LONGEST: u32 = 24;
/// Bits of a number sent as it is: 32-bit samples' difference, guessed at
/// order 4, with its sign.
const WHOLE: u32 = 40;
/// Full scale at 24 bits.
const FULL: f32 = 8_388_608.0;
/// Loudest sample coded at 24 bits: 18 dB over full scale. A mix over full
/// scale is sent as it is; the listener's own output clips it, as home's does.
const LOUDEST: f32 = 8.0;

/// How exactly the mix is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Depth {
    /// Every sample rounded to 24 bits first, what a sound card is sent.
    #[default]
    Bits24,
    /// The engine's own 32-bit floating point.
    Float,
}

/// `sample` as [`Depth::Bits24`] sends it. Rounding twice is rounding once.
#[must_use]
pub fn round_to_24(sample: f32) -> f32 {
    if !sample.is_finite() || sample.abs() > LOUDEST {
        return sample;
    }
    // Adding zero makes a negative zero a plain one.
    (sample * FULL).round_ties_even() / FULL + 0.0
}

const SILENCE: u8 = 0;
const NUMBERS: u8 = 1;
const FLOATS: u8 = 2;

/// Code `samples` (interleaved stereo) onto the end of `out`.
///
/// # Panics
///
/// When they aren't whole frames, or more than [`MOST_FRAMES`].
pub fn encode(samples: &[f32], depth: Depth, out: &mut Vec<u8>) {
    let frames = samples.len() / 2;
    assert!(
        samples.len().is_multiple_of(2) && frames <= MOST_FRAMES,
        "{} samples",
        samples.len()
    );
    let sent = |sample: f32| match depth {
        Depth::Bits24 => round_to_24(sample),
        Depth::Float => sample,
    };
    if samples.iter().all(|sample| sent(*sample).to_bits() == 0) {
        out.push(SILENCE);
        return;
    }
    let side = |side: usize, number: &dyn Fn(f32) -> i64| -> Vec<i64> {
        samples.iter().skip(side).step_by(2).map(|sample| number(sent(*sample))).collect()
    };
    let whole = samples.iter().all(|sample| is_whole(sent(*sample)));
    out.push(if whole { NUMBERS } else { FLOATS });
    let number: &dyn Fn(f32) -> i64 = if whole { &|sample| (sample * FULL) as i64 } else { &in_order };
    let (left, right) = (side(0, number), side(1, number));
    let difference: Vec<i64> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
    let (left, right, difference) = (Guessed::best(&left), Guessed::best(&right), Guessed::best(&difference));
    // One side and the difference, or both sides.
    let (first, second, kind) = if difference.bits < left.bits.max(right.bits) {
        if left.bits <= right.bits {
            (left, difference, 1)
        } else {
            (right, difference, 2)
        }
    } else {
        (left, right, 0)
    };
    let mut bits = Writer::new(out);
    bits.put(kind, 2);
    first.write(&mut bits);
    second.write(&mut bits);
    bits.finish();
}

/// `frames` frames from what [`encode`] wrote: all of `bytes`.
///
/// # Errors
///
/// When `bytes` isn't that. Any bytes at all are safe to hand in.
pub fn decode(bytes: &[u8], frames: usize) -> Result<Vec<f32>, StreamError> {
    let (form, rest) = bytes.split_first().ok_or(StreamError::Short)?;
    if frames > MOST_FRAMES {
        return Err(StreamError::Garbled);
    }
    let sample: fn(i64) -> Result<f32, StreamError> = match *form {
        SILENCE if rest.is_empty() => return Ok(vec![0.0; frames * 2]),
        NUMBERS => from_number,
        FLOATS => from_order,
        _ => return Err(StreamError::Garbled),
    };
    let mut bits = Reader::new(rest);
    let kind = bits.take(2)?;
    let first = read(&mut bits, frames)?;
    let second = read(&mut bits, frames)?;
    if !bits.is_done() {
        return Err(StreamError::Garbled);
    }
    let mut samples = Vec::with_capacity(frames * 2);
    for (first, second) in first.into_iter().zip(second) {
        let (left, right) = match kind {
            0 => (first, second),
            1 => (first, first.wrapping_sub(second)),
            2 => (first.wrapping_add(second), first),
            _ => return Err(StreamError::Garbled),
        };
        samples.extend([sample(left)?, sample(right)?]);
    }
    Ok(samples)
}

fn is_whole(sample: f32) -> bool {
    let number = sample * FULL;
    sample.abs() <= LOUDEST && number.fract() == 0.0 && sample.to_bits() != (-0.0f32).to_bits()
}

fn from_number(number: i64) -> Result<f32, StreamError> {
    let most = (LOUDEST * FULL) as i64;
    if (-most..=most).contains(&number) {
        Ok(number as f32 / FULL)
    } else {
        Err(StreamError::Garbled)
    }
}

/// An `f32`'s bits as a number that grows as it does: neighbours are close.
fn in_order(sample: f32) -> i64 {
    let bits = sample.to_bits();
    let size = i64::from(bits & 0x7fff_ffff);
    if bits >> 31 == 0 { size } else { -size - 1 }
}

fn from_order(number: i64) -> Result<f32, StreamError> {
    let (sign, size) = if number < 0 { (1 << 31, -(number + 1)) } else { (0, number) };
    match u32::try_from(size) {
        Ok(size) if size >> 31 == 0 => Ok(f32::from_bits(sign | size)),
        _ => Err(StreamError::Garbled),
    }
}

/// One side, guessed.
struct Guessed {
    order: usize,
    /// How wrong each guess was, its sign folded in.
    wrong: Vec<u64>,
    /// The Rice parameter of each part.
    parameters: Vec<u32>,
    bits: usize,
}

impl Guessed {
    fn best(numbers: &[i64]) -> Guessed {
        // Each order's misses are the differences of the one before's; a
        // number too early for its order is guessed at the most it can.
        let mut misses = numbers.to_vec();
        let mut best = (0, misses.clone(), total(&misses));
        for order in 1..=4 {
            for at in (order..misses.len()).rev() {
                misses[at] -= misses[at - 1];
            }
            let size = total(&misses);
            if size < best.2 {
                best = (order, misses.clone(), size);
            }
        }
        let (order, misses, _) = best;
        let wrong: Vec<u64> = misses.into_iter().map(|miss| ((miss << 1) ^ (miss >> 63)) as u64).collect();
        let parameters: Vec<u32> = wrong.chunks(PART).map(parameter).collect();
        let bits = 3 + wrong
            .chunks(PART)
            .zip(&parameters)
            .map(|(part, k)| 6 + length(part, *k))
            .sum::<usize>();
        Guessed {
            order,
            wrong,
            parameters,
            bits,
        }
    }

    fn write(&self, bits: &mut Writer<'_>) {
        bits.put(self.order as u64, 3);
        for (part, k) in self.wrong.chunks(PART).zip(&self.parameters) {
            bits.put(u64::from(*k), 6);
            for wrong in part {
                let ones = wrong >> k;
                if ones < u64::from(LONGEST) {
                    // The ones, their zero, then the rest.
                    bits.put((1 << (ones + 1)) - 2, ones as u32 + 1);
                    bits.put(*wrong, *k);
                } else {
                    bits.put((1 << LONGEST) - 1, LONGEST);
                    bits.put(*wrong, WHOLE);
                }
            }
        }
    }
}

fn total(misses: &[i64]) -> u64 {
    misses.iter().map(|miss| miss.unsigned_abs()).sum()
}

/// The parameter that codes `part` shortest, near its mean's size.
fn parameter(part: &[u64]) -> u32 {
    let mean = part.iter().sum::<u64>() / part.len() as u64;
    let about = (u64::BITS - mean.leading_zeros()).min(WHOLE - 1);
    (about.saturating_sub(2)..=about).min_by_key(|k| length(part, *k)).unwrap_or(about)
}

fn length(part: &[u64], k: u32) -> usize {
    part.iter()
        .map(|wrong| match wrong >> k {
            ones if ones < u64::from(LONGEST) => ones as usize + 1 + k as usize,
            _ => (LONGEST + WHOLE) as usize,
        })
        .sum()
}

fn read(bits: &mut Reader<'_>, frames: usize) -> Result<Vec<i64>, StreamError> {
    let order = bits.take(3)? as usize;
    if order > 4 {
        return Err(StreamError::Garbled);
    }
    let mut numbers = Vec::with_capacity(frames);
    while numbers.len() < frames {
        let k = bits.take(6)? as u32;
        if k >= WHOLE {
            return Err(StreamError::Garbled);
        }
        for _ in 0..PART.min(frames - numbers.len()) {
            let ones = bits.ones(LONGEST)?;
            let wrong = if ones < LONGEST {
                (u64::from(ones) << k) | bits.take(k)?
            } else {
                bits.take(WHOLE)?
            };
            numbers.push((wrong >> 1) as i64 ^ -((wrong & 1) as i64));
        }
    }
    for order in (1..=order).rev() {
        for at in order..numbers.len() {
            numbers[at] = numbers[at].wrapping_add(numbers[at - 1]);
        }
    }
    Ok(numbers)
}
