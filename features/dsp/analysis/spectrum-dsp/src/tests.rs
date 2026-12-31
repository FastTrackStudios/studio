use super::*;

const RATE: u32 = 48_000;

/// `seconds` of a sine at `hz`, full scale.
fn sine(hz: f64, seconds: f64) -> Vec<f32> {
    (0..(f64::from(RATE) * seconds) as usize)
        .map(|n| (n as f64 * hz * core::f64::consts::TAU / f64::from(RATE)).sin() as f32)
        .collect()
}

fn tile(samples: &[f32], channels: usize, heard: Range<usize>, level: u32, n: u64) -> Option<Tile> {
    let mut read = |from: u64, into: &mut [f32]| {
        let from = (from as usize * channels).min(samples.len());
        let count = into.len().min(samples.len() - from);
        into[..count].copy_from_slice(&samples[from..from + count]);
        count / channels
    };
    let mut source = Source {
        frames: (samples.len() / channels) as u64,
        channels,
        read: &mut read,
    };
    Analysis::new(RATE).tile(&mut source, heard, level, n)
}

fn loudest(column: &[u8]) -> usize {
    (0..column.len()).max_by_key(|bin| column[*bin]).unwrap()
}

#[test]
fn a_1_khz_sine_peaks_in_the_1_khz_bin_at_every_column() {
    let samples = sine(1_000.0, 4.0);
    let wide = f64::from(RATE) / (2 * (bins(RATE) - 1)) as f64;
    for level in [0, 1] {
        let tile = tile(&samples, 1, 0..1, level, 0).expect("there");
        for n in 0..COLUMNS {
            let column = tile.column(n);
            assert_eq!(loudest(column), (1_000.0 / wide).round() as usize, "column {n} of level {level}");
            // The first windows are half before it begins.
            if n > 4 {
                let level = db(column[loudest(column)]).expect("heard");
                assert!((-1.5..=0.5).contains(&level), "full scale: {level}");
            }
        }
    }
}

#[test]
fn tiles_at_two_zooms_agree_where_they_overlap() {
    // A click, a tone and a gap, over two tiles of level 0.
    let mut samples = sine(440.0, 2.7);
    samples[60_000..70_000].fill(0.0);
    samples[65_000] = 1.0;
    let coarse = tile(&samples, 1, 0..1, 1, 0).expect("there");
    let fine = [0, 1].map(|n| tile(&samples, 1, 0..1, 0, n).expect("there"));
    for n in 0..COLUMNS {
        let of = |n: usize| fine[n / COLUMNS].column(n % COLUMNS);
        let louder: Vec<u8> = of(2 * n).iter().zip(of(2 * n + 1)).map(|(a, b)| *a.max(b)).collect();
        assert_eq!(coarse.column(n), louder, "column {n}");
    }
}

#[test]
fn a_channel_is_heard_alone_and_nothing_is_past_the_end() {
    let (left, right) = (sine(500.0, 1.5), sine(5_000.0, 1.5));
    let both: Vec<f32> = left.iter().zip(&right).flat_map(|(a, b)| [*a, *b]).collect();
    let peak = |heard| loudest(tile(&both, 2, heard, 0, 0).expect("there").column(100));
    assert!(peak(0..1) < 30 && peak(1..2) > 200);
    assert!(tile(&both, 2, 0..2, 0, 2).is_none());
    let quiet = tile(&vec![0.0; 48_000], 1, 0..1, 0, 0).expect("there");
    assert!(quiet.column(10).iter().all(|level| db(*level).is_none()), "silence is nothing");
}

#[test]
fn a_picture_shows_each_tone_at_its_own_height() {
    let scale = Scale { low: 40.0, high: 16_000.0 };
    assert!((scale.hz(scale.height(1_000.0)) - 1_000.0).abs() < 1e-6);
    let rows = scale.rows(RATE, 256);
    for hz in [60.0, 440.0, 1_000.0, 9_000.0] {
        let tile = tile(&sine(hz, 1.5), 1, 0..1, 0, 0).expect("there");
        let picture: Vec<u8> = rows.iter().map(|row| row.of(tile.column(100))).collect();
        let most = picture.iter().copied().max().unwrap();
        let shown: Vec<f64> = (0..256)
            .filter(|row| picture[*row] == most)
            .map(|row| scale.hz(1.0 - (row as f64 + 0.5) / 256.0))
            .collect();
        // Half a bin is 12 Hz.
        assert!(shown.iter().any(|at| (at - hz).abs() < 12.0 + hz * 0.03), "{hz}: {shown:?}");
    }
    let over = Scale { low: 40.0, high: 40_000.0 }.rows(RATE, 64);
    assert_eq!(over[0], Row::Nothing);
}

#[test]
fn a_level_is_drawn_no_wider_than_a_pixel() {
    for pixels in [2_000.0, 187.5, 100.0, 7.0, 0.5] {
        let level = level_for(RATE, pixels);
        assert!(level == 0 || column_seconds(RATE, level) * pixels <= 1.0 + 1e-9, "{pixels}");
        assert!(column_seconds(RATE, level + 1) * pixels > 1.0, "{pixels}");
    }
}

/// `cargo test -p spectrum-dsp -- --ignored --nocapture a_song`: how long a
/// whole song takes.
#[test]
#[ignore = "a measurement"]
fn a_songs_overview_takes() {
    let song = sine(220.0, 240.0);
    let started = std::time::Instant::now();
    let tiles = (0..8).filter_map(|n| tile(&song, 1, 0..1, 5, n)).count();
    println!("{tiles} tiles, 240 s of audio in {:?}", started.elapsed());
}
