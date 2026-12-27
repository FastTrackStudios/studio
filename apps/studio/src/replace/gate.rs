//! Silencer stores normalized doubles in a JUCE ValueTree. Require the
//! complete parameter set before changing any controls.
use signal::Block;

const IDS: [&str; 9] = [
    "bypass",
    "silencer/mode",
    "silencer/sidechain",
    "silencer/debleed",
    "silencer/reduction",
    "silencer/length",
    "silencer/threshold",
    "silencer/ghost",
    "silencer/outputGain/outputGain",
];
fn read(bytes: &[u8]) -> Option<[f64; 9]> {
    let record = bytes.strip_prefix(b"YummyParamTree\0")?;
    let mut values = [0.; 9];
    for (i, key) in IDS.iter().enumerate() {
        let marker = format!("paramId\0\x01{}\x05{key}\0name\0", (key.len() + 2) as u8 as char);
        let mut hits = record.windows(marker.len()).enumerate().filter(|(_, b)| *b == marker.as_bytes());
        let start = hits.next()?.0 + marker.len();
        if hits.next().is_some() {
            return None;
        }
        let name = record.get(start..)?.strip_prefix(&[1])?;
        let raw = name.get(1 + usize::from(*name.first()?)..)?.strip_prefix(b"value\0\x01\x09\x04")?;
        let v = f64::from_le_bytes(*raw.first_chunk()?);
        if !(0.0..=1.0).contains(&v) {
            return None;
        }
        values[i] = v;
    }
    Some(values)
}

pub(super) fn carry(bytes: &[u8], new: &mut Block) -> String {
    let Some([0., mode, key, bleed, reduction, length, threshold, ghost, gain]) = read(bytes) else {
        return "Gate defaults · unknown or bypassed preset".into();
    };
    // The midpoints in the host read -20 dB and 1000 ms.
    let db = -70. + 70. * threshold.powf(-(50_f64 / 70.).log2());
    let ms = 50. + 1950. * length.powf(-(950_f64 / 1950.).log2());
    new.params.extend(
        [
            ("style", 1.),
            ("sidechain", key),
            ("mode", (mode * 3.).round()),
            ("debleed", 200. * bleed - 100.),
            ("threshold", db),
            ("reduction", 80. * reduction - 80.),
            ("length", ms),
            ("ghost", ghost),
            ("output", 54. * gain - 48.),
        ]
        .map(|(k, v)| (k.to_owned(), v)),
    );
    format!("Drum gate · {db:.2} dB · {ms:.0} ms · all controls carried")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_gate_requires_a_complete_tree() {
        let mut b = b"YummyParamTree\0".to_vec();
        for (key, v) in IDS.into_iter().zip([0_f64, 1. / 3., 1., 0.5, 0.5, 1., 0.07658, 0., 48. / 54.]) {
            b.extend(b"paramId\0\x01");
            b.extend([(key.len() + 2) as u8, 5]);
            b.extend(key.as_bytes());
            b.extend(b"\0name\0\x01\x03\x05X\0value\0\x01\x09\x04");
            b.extend(v.to_le_bytes());
        }
        let mut block = Block::signal("1", "gate");
        assert!(carry(&b, &mut block).contains("all controls"));
        assert!((block.params["threshold"] + 49.89).abs() < 0.01);
        assert_eq!(block.params["length"], 2000.);
        assert_eq!(block.params["sidechain"], 1.);
        assert_eq!(block.params["mode"], 1.);
        b.pop();
        assert!(read(&b).is_none());
    }
}
