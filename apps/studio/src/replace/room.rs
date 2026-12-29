//! Pro-R 2 stores what its knobs show: percent, seconds on a drawn scale,
//! frequencies and rates as powers of two. Its direct path follows an
//! equal-power curve, whereas Session's return is mixed linearly.
use signal::Block;

const VALUES: usize = 136;
/// Space and pre-delay as the host shows them, at every tenth of the knob.
const SPACE_S: [f64; 11] = [0.2, 0.4, 0.75, 1.25, 1.85, 2.5, 3.2, 4., 5.2, 7., 10.];
const PREDELAY_MS: [f64; 11] = [0., 1., 5., 15., 30., 50., 90., 150., 230., 350., 500.];
/// Our spaces nearest to it, by a click through both: how full the first
/// 80 ms are, and the tail. Below half a second a plate rings too long.
const DIGITAL_PLATE: f64 = 5.;
const CHAMBER: f64 = 8.;
const SHORTEST_PLATE_S: f64 = 0.5;
const BANDS: usize = 6;
/// Our number for each of its choices of a tone band's shape (bell, low
/// shelf, low cut, high shelf, high cut), slope (6, 12, 24, 48 and 96 dB an
/// octave) and place (left, right, both, mid, side).
const TONE_SHAPES: [f64; 5] = [0., 1., 3., 2., 4.];
const TONE_SLOPES: [f64; 5] = [0., 1., 3., 6., 8.];
const TONE_PLACES: [f64; 5] = [1., 2., 0., 3., 4.];

fn values(data: &[u8]) -> Option<Vec<f64>> {
    let data = data.strip_prefix(b"FFBS\x01\0\0\0\x88\0\0\0")?.get(..VALUES * 4)?;
    let values: Vec<f64> = data
        .chunks_exact(4)
        .map(|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])))
        .collect();
    let known = |i: usize, top: f64| (0.0..=top).contains(&values[i]);
    let whole = known(0, 1.) && (-1.0..=1.).contains(&values[1]) && known(7, 1.2) && known(9, 100.) && known(16, 1.);
    (whole && values.iter().all(|v| v.is_finite())).then_some(values)
}

/// The scale at `x`, 0 to 1, straight between its marks.
fn on_scale(scale: &[f64; 11], x: f64) -> f64 {
    let at = x * 10.;
    let mark = (at as usize).min(9);
    scale[mark] + (at - mark as f64) * (scale[mark + 1] - scale[mark])
}

pub(super) fn carry(data: &[u8], new: &mut Block) -> String {
    let Some(v) = values(data) else {
        return "Reverb defaults · unknown or incomplete program".into();
    };
    let mut set = |key: &str, value: f64| new.params.insert(key.into(), value);
    let (time, rate) = (on_scale(&SPACE_S, v[0]), 4_f64.powf(v[1]));
    let short = time * rate < SHORTEST_PLATE_S;

    // Match the direct signal first, then the return, measured with a click
    // through both.
    let angle = v[9] * std::f64::consts::FRAC_PI_2 / 100.;
    let mix = 1. - angle.cos();
    let gain = if mix == 0. {
        0.
    } else {
        let ours = if short { -0.1 } else { -5.1 };
        (20. * (angle.sin() / mix).log10() + ours).clamp(-36., 36.)
    };
    for (key, value) in [
        ("profile", if short { CHAMBER } else { DIGITAL_PLATE }),
        ("mix", mix),
        ("wet_gain", gain),
        // Its sides are independent at 70 %, ours at 100 %.
        ("width", (v[7] / 0.7).min(2.)),
        ("decay_mode", 1.),
        ("decay_time", time),
        ("decay_rate", rate),
        ("predelay", on_scale(&PREDELAY_MS, v[16])),
        ("damping", 0.4),
    ] {
        set(key, value);
    }

    let (mut rates, mut tones) = (0, 0);
    let mut free = None;
    for band in 0..BANDS {
        let n = band + 1;
        let hz = |i: usize| v[i].exp2().clamp(20., 20_000.);
        let at = 19 + 7 * band;
        let shape = v[at + 5];
        if v[at] == 1. && v[at + 1] == 1. && matches!(shape, 0. | 1. | 2. | 3.) {
            // Its shelves are as steep as ours at 1.4 times the Q.
            let steeper = if matches!(shape, 1. | 2.) { std::f64::consts::SQRT_2 } else { 1. };
            set(&format!("dshape_{n}"), if shape == 3. { 0. } else { shape });
            set(&format!("dnotch_{n}"), f64::from(shape == 3.));
            set(&format!("dfreq_{n}"), hz(at + 2));
            set(&format!("drate_{n}"), (20. * v[at + 3].exp2().log10()).clamp(-12., 12.));
            set(&format!("dq_{n}"), (0.05 * 400_f64.powf(v[at + 4]) * steeper).clamp(0.1, 18.));
            rates += 1;
        }
        let at = 61 + 9 * band;
        let ours = |list: [f64; 5], i: usize| (0..5).find(|n| v[i] == *n as f64).map(|n| list[n]);
        let tone = (v[at] == 1. && v[at + 1] == 1.)
            .then(|| Some((ours(TONE_SHAPES, at + 5)?, ours(TONE_SLOPES, at + 6)?, ours(TONE_PLACES, at + 7)?)))
            .flatten();
        if let Some((shape, slope, place)) = tone {
            set(&format!("pshape_{n}"), shape);
            set(&format!("pslope_{n}"), slope);
            set(&format!("pplace_{n}"), place);
            set(&format!("pfreq_{n}"), hz(at + 2));
            set(&format!("pgain_{n}"), if shape < 3. { v[at + 3].clamp(-24., 24.) } else { 0. });
            set(
                &format!("pq_{n}"),
                (0.025 * 1600_f64.powf(v[at + 4]) / std::f64::consts::SQRT_2).clamp(0.1, 18.),
            );
            tones += 1;
        } else {
            free = Some(n);
        }
    }
    // Our tail starts brighter, whatever the program.
    if let Some(n) = free {
        for (key, value) in [("pshape", 2.), ("pfreq", 6300.), ("pgain", -10.5), ("pq", 0.5)] {
            set(&format!("{key}_{n}"), value);
        }
    }

    // What it has besides, when this program uses it.
    let left: Vec<&str> = [
        (v[3] != 0.5, "brightness"),
        (v[4] != 0., "style"),
        (v[6] != 0., "thickness"),
        (v[8] != 0., "ducking"),
        (v[11] != 0., "freeze"),
        (v[13] != 0., "auto gate"),
        (v[18] != 0., "pre-delay sync"),
        (
            free.is_none(),
            "a darker top (all six tone bands are taken, so ours is brighter over 6 kHz)",
        ),
    ]
    .into_iter()
    .filter_map(|(used, name)| used.then_some(name))
    .collect();
    let left = if left.is_empty() {
        String::new()
    } else {
        format!(", {}", left.join(", "))
    };
    format!(
        "Decay {:.2} s at {:.0}%, {rates} decay and {tones} tone bands, pre-delay, equal-power mix, width and measured return · original only: distance and character{left}",
        time,
        rate * 100.
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program with nothing in it: 2.5 s, no bands, 22.5 % of it mixed in.
    fn program(edit: &[(usize, f32)]) -> Vec<u8> {
        let mut v = [0_f32; VALUES];
        for (i, x) in [(0, 0.5), (2, 0.5), (3, 0.5), (5, 0.3), (7, 0.7), (9, 22.5)].iter().chain(edit) {
            v[*i] = *x;
        }
        let head = b"FFBS\x01\0\0\0\x88\0\0\0".iter().copied();
        head.chain(v.into_iter().flat_map(f32::to_le_bytes)).collect()
    }

    fn carried(edit: &[(usize, f32)]) -> (Block, String) {
        let mut block = Block::signal("1", "reverb");
        let report = carry(&program(edit), &mut block);
        (block, report)
    }

    #[track_caller]
    fn near(block: &Block, key: &str, value: f64, off: f64) {
        let ours = block.params[key];
        assert!((ours - value).abs() <= off, "{key}: {ours}, not {value}");
    }

    #[test]
    fn equal_power_blend_preserves_the_direct_path() {
        for percent in [0_f32, 25., 50., 100.] {
            let (block, _) = carried(&[(9, percent)]);
            let angle = f64::from(percent) * std::f64::consts::PI / 200.;
            let mix = block.params["mix"];
            assert!((1. - mix - angle.cos()).abs() < 1e-9);
            assert!((mix * 10_f64.powf((block.params["wet_gain"] + 5.1) / 20.) - angle.sin()).abs() < 1e-9);
        }
    }

    #[test]
    fn a_tail_keeps_its_length_as_the_original_shows_it() {
        // Knob, rate, and what the two read: seconds and percent.
        for (space, rate, seconds, percent) in [(0.5, 0., 2.5, 100.), (0.325, 0.2925, 1.4, 150.), (1., -1., 10., 25.)] {
            let (block, report) = carried(&[(0, space), (1, rate)]);
            near(&block, "decay_mode", 1., 0.);
            near(&block, "decay_time", seconds, 0.001);
            near(&block, "decay_rate", percent / 100., 0.001);
            near(&block, "profile", DIGITAL_PLATE, 0.);
            assert!(report.starts_with(&format!("Decay {seconds:.2} s at {percent:.0}%")), "{report}");
        }
        let (block, _) = carried(&[(16, 0.064_527_78)]);
        near(&block, "predelay", 0.645, 0.001);
        near(&block, "width", 1., 1e-6);
    }

    #[test]
    fn a_tail_too_short_for_a_plate_is_a_chamber() {
        let (block, _) = carried(&[(0, 0.)]);
        near(&block, "profile", CHAMBER, 0.);
        near(&block, "decay_time", 0.2, 1e-9);
    }

    #[test]
    fn its_bands_come_over_with_their_shape_steepness_and_side() {
        let (block, report) = carried(&[
            // Decay: a high shelf, 4395 Hz at 36.4 %; a notch.
            (19, 1.),
            (20, 1.),
            (21, 12.1016),
            (22, -1.4593),
            (23, 0.26),
            (24, 2.),
            (26, 1.),
            (27, 1.),
            (28, 10.),
            (31, 3.),
            // Tone: a high shelf, 4 dB; a 24 dB low cut on the sides; one switched off.
            (61, 1.),
            (62, 1.),
            (63, 12.),
            (64, 4.),
            (65, 0.5),
            (66, 3.),
            (67, 1.),
            (68, 2.),
            (70, 1.),
            (71, 1.),
            (72, 7.),
            (73, 4.),
            (74, 0.5),
            (75, 2.),
            (76, 2.),
            (77, 4.),
            (79, 1.),
            (81, 9.),
            (82, 6.),
        ]);
        for (key, value, off) in [
            ("dshape_1", 2., 0.),
            ("dfreq_1", 4394.8, 1.),
            ("drate_1", -8.786, 0.001),
            ("dq_1", 0.3357, 0.001),
            ("dshape_2", 0., 0.),
            ("dnotch_2", 1., 0.),
            ("pshape_1", 2., 0.),
            ("pfreq_1", 4096., 0.1),
            ("pgain_1", 4., 0.),
            ("pq_1", 0.7071, 0.001),
            ("pplace_1", 0., 0.),
            ("pshape_2", 3., 0.),
            ("pgain_2", 0., 0.),
            ("pslope_2", 3., 0.),
            ("pplace_2", 4., 0.),
            // Ours, in the last band nobody uses.
            ("pshape_6", 2., 0.),
            ("pgain_6", -10.5, 0.),
        ] {
            near(&block, key, value, off);
        }
        assert!(!block.params.contains_key("pfreq_3"));
        assert!(report.contains("2 decay and 2 tone bands"), "{report}");
    }

    #[test]
    fn only_what_a_program_uses_is_named_as_left_behind() {
        assert!(carried(&[]).1.ends_with("original only: distance and character"));
        let used = carried(&[(4, 1.), (8, -3.), (13, 1.)]).1;
        assert!(used.ends_with("distance and character, style, ducking, auto gate"), "{used}");
    }

    #[test]
    fn a_program_it_cannot_read_changes_nothing() {
        for bad in [program(&[(9, f32::NAN)]), program(&[(0, 2.)]), program(&[])[..100].to_vec()] {
            let mut block = Block::signal("1", "reverb");
            assert!(carry(&bad, &mut block).starts_with("Reverb defaults"));
            assert!(block.params.is_empty());
        }
    }
}
