//! Snapshots on disk, in the testing crate's `tests/snapshots/`: a
//! structural one as text, a pixel one as PNG. A missing snapshot is
//! written and the test passes (say so in review); `UPDATE_SNAPSHOTS=1`
//! writes every one anew. A mismatch fails with a readable diff: the lines
//! that differ, or how many pixels and where.

use std::path::PathBuf;

fn folder() -> PathBuf {
    // The testing crate's own folder: cargo sets it for the test process.
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").map_or_else(|| PathBuf::from("."), PathBuf::from);
    crate_dir.join("tests").join("snapshots")
}

fn updating() -> bool {
    std::env::var_os("UPDATE_SNAPSHOTS").is_some_and(|value| value != "0")
}

fn write(path: &PathBuf, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a snapshot has a folder")).expect("the snapshot folder can be made");
    std::fs::write(path, bytes).unwrap_or_else(|why| panic!("{} can't be written: {why}", path.display()));
}

/// `actual` is snapshot `name` (`tests/snapshots/<name>.txt`).
///
/// # Panics
/// When it differs, with the lines that do.
pub fn assert_snapshot(name: &str, actual: &str) {
    let path = folder().join(format!("{name}.txt"));
    let expected = std::fs::read_to_string(&path).ok();
    match expected {
        Some(expected) if expected == actual => {}
        Some(_) | None if updating() => write(&path, actual.as_bytes()),
        None => {
            eprintln!("view-test: a new snapshot, {}", path.display());
            write(&path, actual.as_bytes());
        }
        Some(expected) => panic!(
            "snapshot {name} differs ({}); UPDATE_SNAPSHOTS=1 to take the new one\n{}",
            path.display(),
            diff(&expected, actual)
        ),
    }
}

/// The lines that differ between `expected` and `actual`: what's the same at
/// both ends left out, `-` what was, `+` what is.
pub fn diff(expected: &str, actual: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (expected.lines().collect(), actual.lines().collect());
    let same_start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let same_end = old[same_start..]
        .iter()
        .rev()
        .zip(new[same_start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = format!("@@ line {} @@\n", same_start + 1);
    for line in &old[same_start..old.len() - same_end] {
        out.push_str(&format!("- {line}\n"));
    }
    for line in &new[same_start..new.len() - same_end] {
        out.push_str(&format!("+ {line}\n"));
    }
    out
}

/// `pixels` (RGBA, `width × height`) is snapshot `name`
/// (`tests/snapshots/<name>.png`): no more than `tolerance` of the pixels
/// (0.0 to 1.0) differ by more than a few levels in any channel (font
/// rendering differs a little between machines).
///
/// # Panics
/// When more differ, with how many and the box they're in; the new
/// picture is written beside the old as `<name>.new.png` to compare.
pub fn assert_pixels(name: &str, (width, height, pixels): (u32, u32, Vec<u8>), tolerance: f64) {
    let path = folder().join(format!("{name}.png"));
    let old = read_png(&path);
    let differs = match &old {
        Some((w, h, old)) if (*w, *h) == (width, height) => Some(differing(old, &pixels, width)),
        Some(_) | None => None,
    };
    match differs {
        Some((count, _)) if count as f64 <= tolerance * f64::from(width * height) => {}
        _ if updating() => write(&path, &png_bytes(width, height, &pixels)),
        None if old.is_none() => {
            eprintln!("view-test: a new pixel snapshot, {}", path.display());
            write(&path, &png_bytes(width, height, &pixels));
        }
        None => panic!("pixel snapshot {name} is another size; UPDATE_SNAPSHOTS=1 to take the new one"),
        Some((count, (x0, y0, x1, y1))) => {
            let new = path.with_extension("new.png");
            write(&new, &png_bytes(width, height, &pixels));
            panic!(
                "pixel snapshot {name}: {count} pixels differ ({:.2}%, tolerance {:.2}%), within x {x0}..={x1}, y {y0}..={y1}; the new one is {}; UPDATE_SNAPSHOTS=1 to take it",
                100.0 * count as f64 / f64::from(width * height),
                100.0 * tolerance,
                new.display()
            )
        }
    }
}

/// How many pixels differ by more than a few levels, and their bounding box.
fn differing(old: &[u8], new: &[u8], width: u32) -> (usize, (u32, u32, u32, u32)) {
    let mut count = 0;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (n, (a, b)) in old.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0).enumerate() {
        if a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 8) {
            count += 1;
            let (x, y) = (n as u32 % width, n as u32 / width);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    (count, (x0, y0, x1, y1))
}

/// `picture` written to `to` as a PNG.
///
/// # Errors
/// The file couldn't be written.
pub fn write_png(to: &std::path::Path, picture: &crate::Picture) -> std::io::Result<()> {
    std::fs::write(to, png_bytes(picture.width, picture.height, &picture.rgba))
}

fn png_bytes(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a PNG header writes to memory");
        writer.write_image_data(pixels).expect("RGBA of the size given");
    }
    bytes
}

fn read_png(path: &PathBuf) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut pixels).ok()?;
    (info.color_type == png::ColorType::Rgba).then(|| (info.width, info.height, pixels[..info.buffer_size()].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_shows_only_the_lines_that_changed() {
        let out = diff("a\nb\nc\n", "a\nB\nc\n");
        assert_eq!(out, "@@ line 2 @@\n- b\n+ B\n");
    }

    #[test]
    fn pixels_a_few_levels_apart_are_the_same() {
        let (old, mut new) = (vec![100u8; 16], vec![100u8; 16]);
        new[0] = 104;
        assert_eq!(differing(&old, &new, 2).0, 0);
        new[4] = 200;
        assert_eq!(differing(&old, &new, 2), (1, (1, 0, 1, 0)));
    }

    #[test]
    fn a_png_reads_back_as_written() {
        let pixels: Vec<u8> = (0..2 * 3 * 4).map(|n| n as u8).collect();
        let dir = std::env::temp_dir().join(format!("view-test-{}", std::process::id()));
        let path = dir.join("p.png");
        write(&path, &png_bytes(2, 3, &pixels));
        assert_eq!(read_png(&path), Some((2, 3, pixels)));
        // Only what this test made.
        std::fs::remove_file(&path).expect("made above");
    }
}
