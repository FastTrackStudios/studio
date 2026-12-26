//! Read only the component in the song. Field order and curves follow
//! Studio 1dcad370ec (fabfilter/proc3.rs). The Coco comparisons in
//! dynamics-dsp/AUDIO-CHECKS.md used additional song-specific adjustments.
use comp::id;
mod curves;

const STYLES: [&str; 14] = [
    "Clean",
    "Versatile",
    "Smooth",
    "Punch",
    "Upward",
    "TTM",
    "Op-El",
    "Vari-Mu",
    "Classic",
    "Opto",
    "Vocal",
    "Mastering",
    "Bus",
    "Pumping",
];
const HEAD: [&str; 32] = [
    "Style",
    "Threshold",
    "Auto threshold",
    "Lock auto threshold",
    "Ratio",
    "Knee",
    "Range",
    "Attack",
    "Release",
    "Auto release",
    "Lookahead",
    "Hold",
    "Character",
    "Character routing",
    "Character drive",
    "Wet gain",
    "Wet pan",
    "Dry gain",
    "Dry pan",
    "Auto gain",
    "Show side chain",
    "Side chain input",
    "Side chain level",
    "Trigger sync",
    "Trigger offset",
    "Trigger length",
    "Stereo link",
    "Stereo link mode",
    "Link center",
    "Link surrounds",
    "Link tops",
    "Link LFE",
];
const BAND: [&str; 9] = [
    "used",
    "enabled",
    "frequency",
    "gain",
    "Q",
    "shape",
    "slope",
    "placement",
    "speakers",
];
const END: [&str; 14] = [
    "Audition side chain",
    "Audition triggering",
    "Mix",
    "Input level",
    "Input pan",
    "Output level",
    "Output pan",
    "Bypass",
    "Oversampling",
    "Maximum lookahead",
    "MIDI state",
    "Meter scale",
    "Knee display",
    "Show input meter",
];

fn name(i: usize) -> String {
    match i {
        0..32 => HEAD[i].into(),
        32..86 => format!("SC {} {}", 1 + (i - 32) / 9, BAND[(i - 32) % 9]),
        _ => END[i - 86].into(),
    }
}

fn bank<const N: usize>(bytes: &[u8]) -> Option<[f32; N]> {
    let mut values = [0.; N];
    for (v, b) in values.iter_mut().zip(bytes.get(..4 * N)?.chunks_exact(4)) {
        *v = f32::from_le_bytes(b.try_into().ok()?);
        if !v.is_finite() {
            return None;
        }
    }
    Some(values)
}

fn preset(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let n = u32::from_le_bytes(*bytes.first_chunk()?) as usize;
    let (label, rest) = bytes.get(4..)?.split_at_checked(n)?;
    Some((std::str::from_utf8(label).ok()?, rest))
}

type Settings = Vec<(String, f64)>;

/// Native plain parameters plus a preview listing every untranslated field.
/// Unknown versions are never interpreted as a prefix of the current one.
pub fn studio_compressor_settings(processor: &str, component: &[u8]) -> (Settings, String) {
    decode(processor, component).unwrap_or_else(|| (vec![], "Default Clean compressor · unrecognized or incomplete saved state".into()))
}

fn decode(processor: &str, bytes: &[u8]) -> Option<(Settings, String)> {
    if processor == "79F415E3C8E74807AD5DA3CF7024F618" {
        let (label, rest) = preset(bytes.strip_prefix(b"FabF\x02\0\0\0")?)?;
        let bank = bank::<46>(rest.strip_prefix(b"\0\0\0\0.\0\0\0")?)?;
        let fields = bank.iter().enumerate().map(|(i, v)| format!("#{i}={v}")).collect::<Vec<_>>();
        return Some((
            vec![],
            format!(
                "Pro-C 2 preset {label:?} · Default Clean compressor · saved fields (names and units unknown, zero-based): {}",
                fields.join(", ")
            ),
        ));
    }
    if !matches!(processor, "com.FabFilter.Pro-C.3" | "B0A765D64EFE42FA8C7EFA87BF5DA0A9") {
        return None;
    }
    let data = bytes.strip_prefix(b"FFBS\x01\0\0\0d\0\0\0")?;
    let p = bank::<100>(data)?;
    let (label, _) = preset(data.get(400..)?.strip_prefix(b"FC3p\x03\0\0\0")?)?;
    let mut values = vec![];
    let mut manual = vec![];
    for (i, &v) in p.iter().enumerate() {
        if (32..86).contains(&i) {
            let band = (i - 32) / 9;
            let start = 32 + band * 9;
            if let Some((key, value)) = side_chain(&p[start..start + 9], i - start) {
                values.push((comp::band_id(key, band), value));
            } else {
                manual.push(format!("{}={v}", name(i)));
            }
        } else if let Some((key, value)) = translate(i, v.into()) {
            values.push((key.to_owned(), value));
            if i == 88 && v > 1. {
                values.push((id::MIX_OVER.into(), f64::from(v) - 1.));
            }
        } else if i == 0 && v.fract() == 0. && v >= 0. && (v as usize) < STYLES.len() {
            manual.push(format!("Style={} ({v})", STYLES[v as usize]));
        } else {
            manual.push(format!("{}={v}", name(i)));
        }
    }
    let summary = format!(
        "Pro-C 3 preset {label:?} · {} settings carried (ratio, release and hold use measured curves) · saved fields (original only, raw values): {}",
        values.len(),
        manual.join(", ")
    );
    Some((values, summary))
}

// The detector accepts physical Q directly (comp/model.rs). The older
// converter and pro_q disagree on shapes 2 and 3. Leave those bands for
// review, as well as non-stereo placements and unsupported shapes.
fn side_chain(b: &[f32], field: usize) -> Option<(&'static str, f64)> {
    if !matches!(b[0], 0. | 1.) || !matches!(b[1], 0. | 1.) {
        return None;
    }
    if b[0] == 0. || b[1] == 0. {
        return (field == 1).then_some((id::SC_ON, 0.));
    }
    let hz = f64::from(b[2]).exp2();
    let q = 0.025 * 1600_f64.powf(b[4].into());
    if !matches!(b[5], 0. | 1. | 4.)
        || b[7] != 0.
        || b[8] != 1.
        || !(20.0..=20000.0).contains(&hz)
        || !(0.1..=18.).contains(&q)
        || b[3].abs() > 24.
    {
        return None;
    }
    Some(match field {
        1 => (id::SC_ON, 1.),
        2 => (id::SC_FREQ, hz),
        3 => (id::SC_GAIN, b[3].into()),
        4 => (id::SC_Q, q),
        5 => (id::SC_SHAPE, b[5].into()),
        _ => return None,
    })
}

fn translate(i: usize, x: f64) -> Option<(&'static str, f64)> {
    let unit = (0.0..=1.0).contains(&x);
    let toggle = x == 0. || x == 1.;
    Some(match i {
        0 if x >= 0. && x.fract() == 0. => {
            let style = STYLES.get(x as usize)?;
            (id::STYLE, comp::STYLE_LABELS.iter().position(|s| s == style)? as f64)
        }
        1 if (-60.0..=0.0).contains(&x) => (id::THRESHOLD, x),
        2 if toggle => (id::AUTO_THRESHOLD, x),
        4 if unit => (id::RATIO, curves::interpolate(x, 1)),
        5 if (0.0..=72.0).contains(&x) => (id::KNEE, x),
        6 if (0.0..=60.0).contains(&x) => (id::RANGE, x),
        7 if unit => (id::ATTACK, 0.005 + 250. * x.powi(3)),
        8 if unit => (id::RELEASE, curves::interpolate(x, 2)),
        9 if toggle => (id::AUTO_RELEASE, x),
        11 if unit => (id::HOLD, curves::interpolate(x, 3)),
        17 if x == -1. => (id::DRY_GAIN, comp::DRY_OFF_DB),
        15 | 17 | 89 | 91 if x > -1. && x <= 1. => {
            let db = if x >= -0.6 {
                x * 36.
            } else {
                40. * ((x + 1.) / 0.4).log10() - 21.6
            };
            if db < -36. && (i != 17 || db <= comp::DRY_OFF_DB) {
                return None;
            }
            (
                match i {
                    15 => id::MAKEUP,
                    17 => id::DRY_GAIN,
                    89 => id::INPUT,
                    _ => id::OUTPUT_LEVEL,
                },
                db,
            )
        }
        19 if toggle => (id::AUTO_MAKEUP, x),
        22 if x.abs() <= 36. => (id::SC_LEVEL, x),
        26 if (0.0..=0.5).contains(&x) => (id::LINK, 2. * x),
        88 if (0.0..=2.0).contains(&x) => (id::MIX, x.min(1.)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const V3: &str = "com.FabFilter.Pro-C.3";
    const V2: &str = "79F415E3C8E74807AD5DA3CF7024F618";
    fn component() -> Vec<u8> {
        let mut b = b"FFBS\x01\0\0\0d\0\0\0".to_vec();
        let mut p = [0f32; 100];
        p[..12].copy_from_slice(&[10., -14., 0., 0., 0.5, 18., 60., 0.4, 0.5, 1., 2., 0.5]);
        p[17] = -1.;
        p[88] = 1.25;
        b.extend(p.into_iter().flat_map(f32::to_le_bytes));
        b.extend(b"FC3p\x03\0\0\0\x03\0\0\0Vox");
        b
    }
    #[test]
    fn detector_bands_need_unambiguous_shapes_and_units() {
        let mut b = [1., 1., 10., -2., 0.5, 0., 1., 0., 1.];
        assert_eq!(side_chain(&b, 2), Some((id::SC_FREQ, 1024.)));
        assert_eq!(side_chain(&b, 4), Some((id::SC_Q, 1.)));
        b[5] = 2.;
        assert_eq!(side_chain(&b, 5), None);
        b[0] = 0.;
        assert_eq!(side_chain(&b, 1), Some((id::SC_ON, 0.)));
    }

    #[test]
    fn measured_controls_and_only_matching_styles() {
        let (params, line) = studio_compressor_settings(V3, &component());
        let get = |id: &str| params.iter().find(|v| v.0 == id).unwrap().1;
        assert_eq!(get(id::STYLE), 3.);
        assert_eq!(get(id::THRESHOLD), -14.);
        assert_eq!(get(id::RATIO), 2.75);
        assert!((get(id::ATTACK) - 16.005).abs() < 0.00001);
        assert_eq!(get(id::RELEASE), 309.5);
        assert_eq!(get(id::HOLD), 40.);
        assert_eq!(get(id::MIX_OVER), 0.25);
        assert_eq!(get(id::DRY_GAIN), comp::DRY_OFF_DB);
        assert!(line.contains("Lookahead=2"));
        assert_eq!(translate(0, 2.), None);
        assert_eq!(translate(1, -61.), None);
    }
    #[test]
    fn older_bank_retains_preset_and_unlabelled_values() {
        let mut b = b"FabF\x02\0\0\0\x03\0\0\0Vox\0\0\0\0.\0\0\0".to_vec();
        b.extend([3f32, -12.].into_iter().flat_map(f32::to_le_bytes));
        b.extend([0; 44 * 4]);
        let (params, line) = studio_compressor_settings(V2, &b);
        assert!(params.is_empty() && line.contains("Vox") && line.contains("#1=-12") && line.contains("#45=0"));
        assert!(decode(V3, &b).is_none());
    }
    #[test]
    fn reject_damaged_banks_and_wrong_identity() {
        let mut b = component();
        assert!(decode(V2, &b).is_none());
        for n in 0..b.len() {
            assert!(decode(V3, &b[..n]).is_none());
        }
        b[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(V3, &b).is_none());
    }
}
