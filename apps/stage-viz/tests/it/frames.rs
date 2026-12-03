//! A frames file (`light_frames::Golden`'s format) picks frame k for second
//! k / hz.

use stage_viz::FramesFile;
use stage_viz::frames::CHANNELS;
use std::io::Write as _;

/// `count` frames of `universes`, each byte of frame k set to k (mod 256)
/// in the first universe and 255 − k in the second, so a frame says which
/// it is.
fn numbered(count: usize, universes: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(count * universes * CHANNELS);
    for k in 0..count {
        let mark = u8::try_from(k % 256).unwrap();
        raw.extend(std::iter::repeat_n(mark, CHANNELS));
        if universes > 1 {
            raw.extend(std::iter::repeat_n(255 - mark, CHANNELS));
        }
    }
    raw
}

#[test]
fn second_k_over_hz_is_frame_k() {
    for hz in [40_u32, 30, 25, 44] {
        let count = 3 * hz as usize + 7;
        let file = FramesFile::from_raw(numbered(count, 1), hz, &[1]).unwrap();
        assert_eq!(file.len(), count);
        for k in 0..count {
            let seconds = k as f64 / f64::from(hz);
            assert_eq!(file.index_at(seconds), k, "second {k}/{hz} is frame {k}");
            // Anywhere inside the frame's span is still frame k.
            let inside = (k as f64 + 0.5) / f64::from(hz);
            assert_eq!(file.index_at(inside), k, "half a frame after {k}/{hz}");
            let mark = u8::try_from(k % 256).unwrap();
            assert!(file.universe(file.index_at(seconds), 1).unwrap().iter().all(|b| *b == mark));
        }
        assert_eq!(file.index_at(-1.0), 0, "before the start is frame 0");
        assert!(file.frame(count).is_none(), "nothing past the end");
    }
}

#[test]
fn a_deflated_file_reads_back_every_universe_of_the_frame_asked_for() {
    let hz = 40;
    let raw = numbered(200, 2);
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&raw).unwrap();
    let dir = std::env::temp_dir().join(format!("stage-viz-frames-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("numbered.frames.zz");
    std::fs::write(&path, packed.finish().unwrap()).unwrap();

    let file = FramesFile::read(&path, hz, &[1, 2]).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((file.len(), file.hz, file.universes.clone()), (200, 40, vec![1, 2]));
    let k = file.index_at(123.0 / 40.0);
    assert_eq!(k, 123);
    assert!(file.universe(k, 1).unwrap().iter().all(|b| *b == 123));
    assert!(file.universe(k, 2).unwrap().iter().all(|b| *b == 255 - 123));
    assert!(file.universe(k, 3).is_none(), "a universe the file doesn't carry");

    let dmx = stage_viz::DmxUniverses::new();
    file.write_frame(k, &dmx);
    let written = dmx.snapshot();
    assert!(written[&1].iter().all(|b| *b == 123));
    assert!(written[&2].iter().all(|b| *b == 132));
}

#[test]
fn a_torn_file_is_refused() {
    let raw = vec![0_u8; CHANNELS * 3 + 1];
    assert!(FramesFile::from_raw(raw, 40, &[1]).is_err());
    assert!(FramesFile::from_raw(vec![0; CHANNELS], 0, &[1]).is_err(), "no rate");
}

/// Out of the Black's golden (`lighting-data`), the file the viewer is
/// pointed at, reads as the README says: 12,965 frames of universe 1.
#[test]
fn the_golden_reads_as_its_readme_says() {
    let path = lighting_data::root().join("data/goldens/out-of-the-black.frames.zz");
    let file = FramesFile::read(&path, 40, &[1]).unwrap();
    assert_eq!(file.len(), 12_965);
    assert!((file.seconds() - 324.125).abs() < 1e-9);
    assert_eq!(file.index_at(60.0), 2400);
}
