//! Timeless 3 stereo delay. The time knob has six linear
//! segments. Breakpoints read from the host's parameter display, in ms.
use signal::Block;

/// How late our right side plays, ms.
const SIDE_OFFSET_MS: f64 = 8.;
/// How far over its start our ducking is all the way down, dB.
const DUCK_OVER_DB: f64 = 24.;

fn milliseconds(x: f64) -> f64 {
    let mut left = (0., 5.);
    for right in [(0.1, 14.99), (0.25, 254.75), (0.5, 804.2), (0.7, 1803.), (0.9, 4550.), (1., 5000.)] {
        if x <= right.0 {
            return left.1 + (x - left.0) * (right.1 - left.1) / (right.0 - left.0);
        }
        left = right;
    }
    5000.
}

/// The Q our delay needs for a filter of its, and the slope's number (6, 12,
/// 24 or 48 dB an octave), from noise through every style of both. The styles
/// differ in how the resonance grows; without it only the clean one does.
fn filter_shape(cut: bool, slope: f64, peak: f64, style: f64) -> Option<(f64, f64)> {
    const CLEAN: f64 = 10.;
    let (ours, steps) = match slope {
        0. => (0., 1.),
        1. => (1., 1.),
        2. => (3., 2.),
        3. => (5., 3.3),
        _ => return None,
    };
    let peak = peak.clamp(0., 1.);
    let damping: f64 = if style == CLEAN { 1.64 - 2.5 * peak } else { 2.44 - 8. * peak };
    // Our steep cuts turn only their sharpest section by the Q.
    let q = if cut { damping.max(0.1).recip().powf(steps) } else { 0.4 };
    Some((ours, q.clamp(0.1, 24.)))
}

/// How loud the first repeat comes back, from its input and output levels, and
/// how far an envelope that turns either down lets it sink: our main level,
/// duck depth and where the ducking starts, dBFS.
fn loudness(value: impl Fn(usize) -> f64) -> [(&'static str, f64); 3] {
    const ENVELOPES: [f64; 2] = [25., 26.];
    const LEVELS: [f64; 2] = [85., 88.];
    // Fitted on 24 s of a voice through both: under -48 dBFS nothing, evenly
    // more up to -24.
    const FROM_DB: f64 = -48.;
    const WHOLE_DB: f64 = 16.5;
    let ducked: f64 = (0..value(756).clamp(0., 40.) as usize)
        .map(|slot| 757 + 5 * slot)
        .filter(|at| ENVELOPES.contains(&value(*at)) && value(at + 3) == 1. && LEVELS.contains(&value(at + 4)))
        .map(|at| WHOLE_DB * value(at + 1).clamp(0., 1.).powf(2.6))
        .sum();
    let level = 20. * value(83).max(1e-6).log10() + value(747) + value(749);
    let level = if level.is_finite() { level } else { 0. };
    // Ours is never louder than what went in: what it would be over that, the
    // ducking takes off first.
    let over = level.clamp(0., ducked);
    let from = if ducked > 0. {
        FROM_DB + DUCK_OVER_DB * over / ducked
    } else {
        FROM_DB
    };
    [
        ("main_level", 10_f64.powf(level.min(0.) / 20.)),
        ("duck_depth", ducked - over),
        ("duck_from", from),
    ]
}

fn decode(data: &[u8]) -> Option<(f64, f64, f64, Option<f64>)> {
    let data = data.strip_prefix(b"FFBS\x01\0\0\0\xef\x03\0\0")?.get(..1007 * 4)?;
    let at = |i: usize| f32::from_le_bytes(data[i * 4..][..4].try_into().unwrap()) as f64;
    let (time, feedback, mix) = (at(0), at(85), at(160));
    // Straight notes are three entries apart in MusicalTime (plain,
    // dotted, triplet). A continuous offset cannot be represented here.
    let note = match at(3) {
        0. => None,
        sync @ (1. | 2. | 3. | 4.) if at(2) == 0. => Some(sync * 3.),
        _ => return None,
    };
    if !(0.0..=1.).contains(&time) || !(0.0..=2.).contains(&feedback) || !(-1.0..=1.).contains(&mix) {
        return None;
    }
    Some((milliseconds(time), feedback, 0.5 * (mix + 1.), note))
}

pub(super) fn carry(bytes: &[u8], new: &mut Block) -> String {
    let Some((ms, fb, mix, note)) = decode(bytes) else {
        return "Delay defaults · offset sync, unknown or incomplete program".into();
    };
    // FFBS stores the six filters in nine-word records. Carry the
    // comparable shapes; what a style does to a loud sound stays behind.
    let value = |i: usize| f32::from_le_bytes(bytes[12 + i * 4..][..4].try_into().unwrap()) as f64;
    let mut filters = 0;
    for i in 0..6 {
        let offset = 90 + i * 9;
        if value(offset + 7) != 1. || value(offset + 8) != 1. {
            continue;
        }
        let shape = match value(offset + 5) {
            0. => 1.,
            1. => 0.,
            2. => 5.,
            3. => 2.,
            4. => 3.,
            5. => 4.,
            6. => 6.,
            _ => continue,
        };
        let freq = value(offset).exp2();
        let (gain, pan) = (value(offset + 1), value(offset + 2));
        if !freq.is_finite() || !gain.is_finite() || !pan.is_finite() {
            continue;
        }
        let (slope, peak, style) = (value(offset + 6), value(offset + 3), value(offset + 4));
        let Some((slope, q)) = filter_shape(matches!(value(offset + 5), 0. | 1.), slope, peak, style) else {
            continue;
        };
        filters += 1;
        for (key, v) in [
            ("on", 1.),
            ("shape", shape),
            ("freq", freq.clamp(20., 20000.)),
            ("gain", gain.clamp(-24., 24.)),
            ("slope", slope),
            ("q", q),
            ("pan", pan.clamp(-1., 1.)),
        ] {
            new.params.insert(format!("fb_{key}_{}", i + 1), v);
        }
    }
    for (key, index) in [("fb_cross", 87), ("fb_inv_l", 88), ("fb_inv_r", 89), ("freeze", 5)] {
        let x = value(index);
        if (0.0..=1.).contains(&x) {
            new.params.insert(key.into(), x);
        }
    }
    if value(82) == 1. {
        new.params.insert("taps".into(), 1.);
        new.params.extend(loudness(value).map(|(k, v)| (k.to_owned(), v)));
    }
    let time = ms.min(4000.);
    let feedback = fb.min(1.1);
    new.params.extend(
        [
            ("time_l", time),
            // Ours plays the right side late, to spread a linked pair; its
            // two sides come back together.
            ("time_r", (time - SIDE_OFFSET_MS).max(1.)),
            ("link", f64::from(note.is_some())),
            ("time_sync", f64::from(note.is_some())),
            ("feedback", feedback),
            ("mix", mix),
            ("unity_center", 1.),
        ]
        .map(|(k, v)| (k.to_owned(), v)),
    );
    let timing = if let Some(div) = note {
        new.params.insert("div_l".into(), div);
        new.params.insert("div_r".into(), div);
        format!("Synced 1/{} note", 1 << (div as u32 / 3))
    } else {
        format!("Free time {time:.1} ms")
    };
    format!(
        "{timing}, feedback {:.1}%, mix {:.1}% (unity at center), {filters} loop filters with slope, resonance and pan, crossfeed, polarity, level and ducking · original only: time and feedback pan, offset, read mode, additional taps, filter styles, effects, other modulation, MIDI and routing",
        feedback * 100.,
        mix * 100.
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carried(edit: &[(usize, f32)]) -> Block {
        let mut v = [0_f32; 1007];
        // 200 ms, the first repeat on and as loud as it went in.
        for (i, x) in [(0, 0.2157), (82, 1.), (83, 1.)].iter().chain(edit) {
            v[*i] = *x;
        }
        let mut data = b"FFBS\x01\0\0\0\xef\x03\0\0".to_vec();
        data.extend(v.into_iter().flat_map(f32::to_le_bytes));
        let mut block = Block::signal("1", "delay");
        carry(&data, &mut block);
        block
    }

    #[test]
    fn its_filters_keep_their_slope_and_resonance() {
        let filter = |style: f32, shape: f32, slope: f32, peak: f32| {
            let edit = [
                (90, 8.6),
                (92, 0.25),
                (93, peak),
                (94, style),
                (95, shape),
                (96, slope),
                (97, 1.),
                (98, 1.),
            ];
            let p = carried(&edit).params;
            assert_eq!(p["fb_pan_1"], 0.25);
            (p["fb_slope_1"], p["fb_q_1"])
        };
        // What the noise showed at the corner: -7.8, -4.1, -14.3 and -26.7 dB.
        // Ours goes down to -20, the lowest Q there is.
        for (style, slope, ours, db) in [(3., 1., 1., -7.8), (10., 1., 1., -4.1), (3., 2., 3., -14.3), (3., 3., 5., -20.)] {
            let (number, q) = filter(style, 1., slope, 0.);
            assert_eq!(number, ours);
            assert!((20. * q.log10() - db).abs() < 1.3, "style {style}, slope {slope}: {q}");
        }
        assert!(filter(10., 1., 1., 0.6).1 > 5., "a resonance is heard");
        assert_eq!(filter(10., 4., 1., -0.35).1, 0.4);
        assert!(!carried(&[(90, 8.6), (96, 9.), (97, 1.), (98, 1.)]).params.contains_key("fb_on_1"));
    }

    #[test]
    fn a_repeat_is_as_loud_as_its_levels_and_its_ducking_leave_it() {
        let level = |edit: &[(usize, f32)]| carried(edit).params["main_level"];
        assert_eq!(level(&[]), 1.);
        assert!((level(&[(747, -6.), (749, 2.)]) - 0.631).abs() < 0.001);
        assert_eq!(level(&[(749, 4.)]), 1., "never louder than ours goes");
        // Two envelopes, one on the input and one on the repeats: 12 dB, of
        // which 2 go for the level ours hasn't.
        let ducked = [
            (749, 2.),
            (756, 2.),
            (757, 25.),
            (758, 0.6105),
            (760, 1.),
            (761, 88.),
            (762, 25.),
            (763, 0.7344),
            (765, 1.),
            (766, 85.),
        ];
        let p = carried(&ducked).params;
        assert_eq!(p["main_level"], 1.);
        assert!((p["duck_depth"] - 9.94).abs() < 0.05, "{}", p["duck_depth"]);
        assert!((p["duck_from"] + 44.).abs() < 0.05, "{}", p["duck_from"]);
        let mut quiet = ducked;
        quiet[0].1 = -4.;
        let p = carried(&quiet).params;
        assert!((p["main_level"] - 0.631).abs() < 0.001);
        assert_eq!(p["duck_from"], -48.);
        let mut upward = ducked;
        upward[4].1 = 0.;
        upward[8].1 = 0.;
        assert_eq!(level(&upward), 1.);
        assert_eq!(carried(&upward).params["duck_depth"], 0.);
        assert!(!carried(&[(82, 0.)]).params.contains_key("main_level"));
    }

    #[test]
    fn its_sides_come_back_together() {
        let p = carried(&[]).params;
        assert!((p["time_l"] - p["time_r"] - SIDE_OFFSET_MS).abs() < 1e-9);
        assert_eq!(p["link"], 0.);
        assert_eq!(carried(&[(3, 3.)]).params["link"], 1.);
    }

    #[test]
    fn free_delay_and_bipolar_mix() {
        let mut data = b"FFBS\x01\0\0\0\xef\x03\0\0".to_vec();
        let mut v = [0f32; 1007];
        v[0] = 0.2157;
        v[85] = 0.25;
        v[160] = -0.5;
        data.extend(v.into_iter().flat_map(f32::to_le_bytes));
        let (time, feedback, mix, note) = decode(&data).unwrap();
        assert_eq!(note, None);
        assert!((time - 200.).abs() < 0.2);
        assert_eq!((feedback, mix), (0.25, 0.25));
        let mut block = Block::signal("1", "delay");
        carry(&data, &mut block);
        assert_eq!(block.params["unity_center"], 1.);
        assert_eq!(block.params["mix"], 0.25);
        for sync in 1..=4 {
            data[24..28].copy_from_slice(&(sync as f32).to_le_bytes());
            let mut block = Block::signal("1", "delay");
            carry(&data, &mut block);
            assert_eq!(block.params["time_sync"], 1.);
            assert_eq!(block.params["div_l"], f64::from(sync * 3));
            assert_eq!(block.params["div_r"], block.params["div_l"]);
            assert_eq!(block.params["mix"], 0.25);
        }
        data[20..24].copy_from_slice(&0.5f32.to_le_bytes());
        assert!(decode(&data).is_none());
        data[20..24].copy_from_slice(&0f32.to_le_bytes());
        data[24..28].copy_from_slice(&5f32.to_le_bytes());
        assert!(decode(&data).is_none());
        assert!(decode(&data[..120]).is_none());
    }
}
