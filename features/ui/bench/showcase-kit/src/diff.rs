//! Whether two pictures look different to a person: each pixel's lightness
//! compared, a pixel counted as changed when it moved by more than
//! [`LEVELS`] of 255 (anti-aliasing and font hinting move a few levels
//! between machines), and the share of changed pixels compared with a
//! threshold the caller states.

use headless_window::Picture;

/// How far a pixel's lightness must move to count as changed.
pub const LEVELS: u8 = 24;

/// The share of pixels (0 to 1) whose lightness moved by more than
/// [`LEVELS`]; 1 when the sizes differ.
pub fn changed_share(a: &Picture, b: &Picture) -> f64 {
    if (a.width, a.height) != (b.width, b.height) || a.rgba.is_empty() {
        return 1.0;
    }
    let light = |px: &[u8; 4]| (u32::from(px[0]) * 299 + u32::from(px[1]) * 587 + u32::from(px[2]) * 114) / 1000;
    let moved = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(x, y)| light(x).abs_diff(light(y)) > u32::from(LEVELS))
        .count();
    moved as f64 / (a.rgba.len() / 4) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_levels_are_the_same_and_a_new_box_is_not() {
        let a = Picture {
            width: 10,
            height: 10,
            rgba: [40, 40, 40, 255].repeat(100),
        };
        let mut b = a.clone();
        b.rgba[0] = 50;
        assert_eq!(changed_share(&a, &b), 0.0);
        for px in b.rgba.as_chunks_mut::<4>().0.iter_mut().take(10) {
            px.copy_from_slice(&[200, 200, 200, 255]);
        }
        assert_eq!(changed_share(&a, &b), 0.1);
    }
}
