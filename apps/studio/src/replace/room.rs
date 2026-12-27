//! Pro-R 2 stores Mix in percent. Its direct path follows an equal-power
//! curve, whereas Session's return is mixed linearly.
use signal::Block;

fn levels(data: &[u8]) -> Option<(f64, f64, f64)> {
    let data = data.strip_prefix(b"FFBS\x01\0\0\0\x88\0\0\0")?.get(..136 * 4)?;
    let at = |i: usize| f64::from(f32::from_le_bytes(data[i * 4..][..4].try_into().unwrap()));
    let (width, percent) = (at(7), at(9));
    if !(0.0..=1.2).contains(&width) || !(0.0..=100.).contains(&percent) {
        return None;
    }
    let angle = percent * std::f64::consts::FRAC_PI_2 / 100.;
    let mix = 1. - angle.cos();
    // Match the direct signal first. Estimate the difference in return
    // levels from stereo probes through the two reverbs.
    let gain = if mix == 0. {
        0.
    } else {
        (20. * (angle.sin() / mix).log10() - 10.).clamp(-36., 36.)
    };
    Some((mix, gain, width))
}

pub(super) fn carry(data: &[u8], new: &mut Block) -> String {
    let Some((mix, gain, width)) = levels(data) else {
        return "Reverb defaults · unknown or incomplete program".into();
    };
    for (key, value) in [("mix", mix), ("wet_gain", gain), ("width", width)] {
        new.params.insert(key.into(), value);
    }
    "Approximate equal-power mix, estimated return and stereo width · original only: space, decay, pre-delay, style, tone, filters, dynamics and modulation".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_power_blend_preserves_the_direct_path() {
        let mut data = b"FFBS\x01\0\0\0\x88\0\0\0".to_vec();
        data.extend([0; 136 * 4]);
        data[40..44].copy_from_slice(&0.75f32.to_le_bytes());
        for percent in [0_f32, 25., 50., 100.] {
            data[48..52].copy_from_slice(&percent.to_le_bytes());
            let mut block = Block::signal("1", "reverb");
            carry(&data, &mut block);
            let angle = f64::from(percent) * std::f64::consts::PI / 200.;
            let mix = block.params["mix"];
            let gain = block.params["wet_gain"];
            assert!((1. - mix - angle.cos()).abs() < 1e-9);
            assert!((mix * 10_f64.powf((gain + 10.) / 20.) - angle.sin()).abs() < 1e-9);
            assert_eq!(block.params["width"], 0.75);
        }
        assert!(levels(&data[..100]).is_none());
        data[48..52].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(levels(&data).is_none());
    }
}
