//! Timeless 3 stereo delay. The time knob has six linear
//! segments. Breakpoints read from the host's parameter display, in ms.
use signal::Block;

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
    // comparable shapes; resonance and drive styles have different scales.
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
        let gain = value(offset + 1);
        if !freq.is_finite() || !gain.is_finite() {
            continue;
        }
        filters += 1;
        for (key, v) in [
            ("on", 1.),
            ("shape", shape),
            ("freq", freq.clamp(20., 20000.)),
            ("gain", gain.clamp(-24., 24.)),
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
    // At full wet a unity tap overstates the reference return by
    // roughly 12 dB before the first repeat.
    if value(83) == 1. {
        new.params.insert("taps".into(), 1.);
        new.params.insert("main_level".into(), 0.25);
    }
    let time = ms.min(4000.);
    let feedback = fb.min(1.1);
    new.params.extend(
        [
            ("time_l", time),
            ("time_r", time),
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
        "{timing}, feedback {:.1}%, mix {:.1}% (unity at center), {filters} loop filters, crossfeed, polarity and calibrated main tap · original only: time and feedback pan, offset, read mode, additional taps, filter styles, slopes, Q and pan, effects, levels, ducking, modulation, MIDI and routing",
        feedback * 100.,
        mix * 100.
    )
}

#[cfg(test)]
mod tests {
    use super::*;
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
