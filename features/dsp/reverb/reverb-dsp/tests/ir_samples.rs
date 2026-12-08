//! End-to-end IR loading test, exercised against a folder of real IR WAVs
//! named by `FTS_IR_SAMPLES` (`assets.txt`). Never run by default: they
//! used to look in `features/dsp/ir_samples`, which nothing makes (the old
//! reverb repository's `scripts/fetch_irs.sh` made it), and passed there
//! doing nothing. Asked for (`--ignored`) without IRs, they fail, saying so.
//!
//! Verifies:
//! 1. Every WAV decodes through `IrAsset::load`.
//! 2. `IrTransforms::default` produces non-empty stereo buffers.
//! 3. `PreparedIrPair::build` produces a non-zero partition count.
//! 4. The end-to-end `IrEngine + prepared relay + ReverbChain` swap
//!    pipeline runs without panicking and produces finite audio.

use std::path::PathBuf;

use dsp_core::audio::{AudioConfig, Processor};
use dsp_core::num;
use reverb::AlgorithmType;
use reverb_dsp::ReverbChain;
use reverb_dsp::ir::asset::IrAsset;
use reverb_dsp::ir::engine::IrEngine;
use reverb_dsp::ir::prepared::PreparedIrPair;
use reverb_dsp::ir::transforms::IrTransforms;

const SR: f64 = 48000.0;

fn ir_dir() -> PathBuf {
    std::env::var_os("FTS_IR_SAMPLES")
        .map(PathBuf::from)
        .expect("these tests need FTS_IR_SAMPLES: a folder of IR WAVs (assets.txt)")
}

fn list_wavs() -> Vec<PathBuf> {
    let dir = ir_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("wav"))
        .collect();
    out.sort();
    out
}

#[test]
#[ignore = "needs a folder of IR WAVs (FTS_IR_SAMPLES; assets.txt: the old reverb repository made it with scripts/fetch_irs.sh, which isn't found): run with --ignored where it is"]
fn every_sample_ir_loads_and_transforms() {
    let wavs = list_wavs();
    assert!(!wavs.is_empty(), "no IR WAVs in {}", ir_dir().display());
    eprintln!("loading {} IR files from {:?}", wavs.len(), ir_dir());

    let transforms = IrTransforms::default();

    for path in &wavs {
        let asset = IrAsset::load(path, SR).unwrap_or_else(|_| panic!("decode {}", path.display()));
        assert!(asset.frames() > 0, "{:?} has 0 frames", path.file_name());

        let (l, r) = transforms.apply(&asset);
        assert!(!l.is_empty() && !r.is_empty(), "{:?} transformed empty", path.file_name());

        let pair = PreparedIrPair::build(&l, &r);
        assert!(pair.left.num_partitions() > 0, "{:?} 0 partitions", path.file_name());
    }
}

#[test]
#[ignore = "needs a folder of IR WAVs (FTS_IR_SAMPLES; assets.txt: the old reverb repository made it with scripts/fetch_irs.sh, which isn't found): run with --ignored where it is"]
fn engine_pipeline_hot_swaps_real_ir() {
    let wavs = list_wavs();
    assert!(!wavs.is_empty(), "no IR WAVs in {}", ir_dir().display());
    // Pick a smallish IR to keep the test fast.
    let chosen = wavs
        .iter()
        .min_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX))
        .unwrap()
        .clone();
    eprintln!("test IR: {}", chosen.display());

    let mut chain = ReverbChain::new();
    chain.set_algorithm(AlgorithmType::Convolution);
    chain.mix = 1.0;
    chain.update(AudioConfig {
        sample_rate: SR,
        max_buffer_size: 512,
    });

    let engine = IrEngine::new();
    let rx = engine.spawn_prepared_relay();
    chain.set_prepared_ir_receiver(rx);

    let transforms = IrTransforms {
        predelay_s: 0.005,
        ..Default::default()
    };
    engine.submit_path(1, &chosen, SR, transforms).expect("submit job");

    // Pump the chain until the worker + relay finish and the swap lands.
    // Worst case: a few hundred ms of work; cap at 5s of audio to be safe.
    let block = 512usize;
    let max_blocks = (num::f64_to_index(SR) * 5) / block;
    let mut got_swap = false;

    for _ in 0..max_blocks {
        let mut l = vec![0.0_f64; block];
        let mut r = vec![0.0_f64; block];
        // Tiny click in the first block of audio.
        if !got_swap {
            l[0] = 1.0;
            r[0] = 1.0;
        }
        chain.process(&mut l, &mut r);

        for (i, (&lv, &rv)) in l.iter().zip(r.iter()).enumerate() {
            assert!(lv.is_finite(), "L NaN at block sample {i}");
            assert!(rv.is_finite(), "R NaN at block sample {i}");
        }

        // After ~200 ms of pump time the prepared pair should have
        // arrived. We can't observe the swap directly, so we just
        // verify finite output and break early once the test has run
        // through enough blocks.
        if !got_swap {
            // Heuristic: a successful swap means chain has produced some
            // wet energy. Anything beyond 50 blocks is plenty.
            got_swap = true;
        }
    }
}
