//! Hand-built models for the engine's tests: `mic-modeling-dsp`'s
//! `tests/engine.rs` model (the real ones are measurements of a commercial
//! product and are not in the repository), each mic's kernels scaled by a
//! gain of its own so that a change of mic is heard.

#![allow(dead_code)]

use std::sync::Arc;

use crate::{Models, Wanted};
use mic_modeling_dsp::model::{AXES, PATTERNS};
use mic_modeling_dsp::{LATENCY, MicModel, ModelError};

const TAPS: usize = 128;

/// Every mic at every source and both directions, at 48 kHz only: mic `n`'s
/// kernels scaled by `1 + n / 40`, the backward models' by half again, a
/// curve on the LX pair's.
pub fn models() -> Models {
    Arc::new(|wanted: Wanted| {
        if wanted.rate != 48_000 || wanted.mic >= mic_modeling::MICS.len() {
            return None;
        }
        let gain = (1.0 + wanted.mic as f32 / 40.0) * if wanted.backward { 0.5 } else { 1.0 };
        let curve = (wanted.source == 1).then_some([0.1, 0.05]);
        model(curve, gain).ok()
    })
}

/// No models at all.
pub fn none() -> Models {
    Arc::new(|_| None)
}

/// A model whose anchor (pattern, axis) kernels are distinct short pulses:
/// P = δ[LATENCY]·(1 + axis) , G = δ[LATENCY + 3]·(0.5 + pattern/10).
pub fn model(curve: Option<[f64; 2]>, gain: f32) -> Result<MicModel, ModelError> {
    MicModel::from_bytes(&bytes(curve, gain))
}

pub fn bytes(curve: Option<[f64; 2]>, gain: f32) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"MICM");
    for v in [6u32, 48_000, u32::try_from(TAPS).unwrap_or(0), 9, 5] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for v in [10.0f64, 60.0, 100.0, 200.0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for _ in 0..PATTERNS {
        b.extend_from_slice(&100.0f64.to_le_bytes());
    }
    b.extend_from_slice(&0u32.to_le_bytes()); // corner law
    for v in [20.0f64, 500.0, 0.0, 0.0] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for k in 0..4 {
        match (k, curve) {
            (0, Some([a2, a3])) => {
                b.extend_from_slice(&1u32.to_le_bytes());
                b.extend_from_slice(&2u32.to_le_bytes());
                b.extend_from_slice(&a2.to_le_bytes());
                b.extend_from_slice(&a3.to_le_bytes());
                b.extend_from_slice(&0u32.to_le_bytes()); // no sections after it
            }
            _ => b.extend_from_slice(&0u32.to_le_bytes()),
        }
    }
    b.extend_from_slice(&1u32.to_le_bytes()); // only the off set
    // stored whole: a head the full length, no tail modes
    b.extend_from_slice(&u32::try_from(TAPS).unwrap_or(0).to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // no modes
    b.extend_from_slice(&0u32.to_le_bytes()); // no Laguerre functions
    let pulse = |at: usize, height: f32| (0..TAPS).map(move |i| if i == at { height } else { 0.0 });
    for p in 0..u8::try_from(PATTERNS).unwrap_or(0) {
        for a in 0..u8::try_from(AXES).unwrap_or(0) {
            let pk = pulse(LATENCY, gain * (1.0 + f32::from(a)));
            let gk = pulse(LATENCY.saturating_add(3), gain * (0.5 + f32::from(p) / 10.0));
            for v in pk.chain(gk) {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    // delay, shelf k, dual weights
    for v in core::iter::once(0.146_03).chain([1.0f64; 2 * PATTERNS]) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // low ends: the built-in corner moved by the switch; pressure blocks: none
    let block = |b: &mut Vec<u8>, hp: Option<f64>| {
        b.extend_from_slice(&1.0f64.to_le_bytes());
        b.extend_from_slice(&u32::from(hp.is_some()).to_le_bytes());
        if let Some(hz) = hp {
            b.extend_from_slice(&0u32.to_le_bytes());
            for v in [hz, 0.0, 0.0] {
                b.extend_from_slice(&v.to_le_bytes());
            }
        }
    };
    for hz in [10.0, 60.0, 100.0, 200.0] {
        block(&mut b, Some(hz));
    }
    for _ in 0..PATTERNS {
        block(&mut b, None);
    }
    b.extend_from_slice(&0u32.to_le_bytes()); // no dual gradient block
    b
}
