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

/// What the older Vocal plays as here. It finds the level from the peaks and
/// is down before them; our own Vocal averages the level over 20 ms, so the
/// loud beginnings of words came through about 1 dB too loud. Our Versatile
/// finds the peaks too. Knee, recovery and look-ahead are the nearest to the
/// original over twelve sung lines, compared every 10 ms in third octaves.
struct OlderVocal {
    style: f64,
    /// Decibels the style adds to the knee.
    style_knee: f64,
    knee: f64,
    /// Of the original's time.
    release: f64,
    /// Of the original's time.
    lookahead: f64,
    /// Automatic gain, dB per dB of threshold, where singing comes out as
    /// loud. A sound under about -35 dB gains 0.67 there: 1 dB more at a
    /// threshold of -12 dB.
    gain: f64,
}

const OLDER_VOCAL: OlderVocal = OlderVocal {
    style: 8.,
    style_knee: 4.,
    knee: 32.,
    release: 0.365,
    lookahead: 0.5,
    gain: 0.59,
};

// The 46-word bank predates Auto Threshold, Character and the newer styles.
// Its first eight styles follow Studio's order. Only reuse a conversion for
// fields with the same units. Keep all other words visible in the preview.
fn older_settings(label: &str, bank: &[f32; 46]) -> (Settings, String) {
    let mut values = vec![];
    let mut manual = vec![];
    for (i, &raw) in bank.iter().enumerate() {
        let x = f64::from(raw);
        let setting = match i {
            0 if x == 3. => Some((id::STYLE, OLDER_VOCAL.style)),
            0 if x.fract() == 0. && (0.0..8.).contains(&x) => Some((id::STYLE, x)),
            1 => translate(1, x),
            // In Vocal, sweeping the stored ratio and knee leaves the
            // response unchanged.
            2 if bank[0] == 3. && (0.0..=1.).contains(&x) => Some((id::RATIO, comp::RATIO_INFINITY_SENTINEL)),
            3 if bank[0] == 3. && (0.0..=72.).contains(&x) => Some((id::KNEE, OLDER_VOCAL.knee)),
            6 if bank[0] == 3. => translate(8, x).map(|(key, ms)| (key, (ms * OLDER_VOCAL.release).max(comp::MIN_RELEASE_MS))),
            2..=7 => translate(i + 2, x),
            8 if (0.0..=comp::MAX_LOOKAHEAD_MS).contains(&x) => {
                Some((id::LOOKAHEAD, if bank[0] == 3. { x * OLDER_VOCAL.lookahead } else { x }))
            }
            9 => translate(11, x),
            10..=14 => translate(i + 5, x),
            17 => translate(22, x),
            18 => translate(26, x),
            _ => None,
        };
        if let Some((key, value)) = setting {
            values.push((key.to_owned(), value));
        } else {
            manual.push(format!("#{i}={raw}"));
        }
    }
    let mut estimate = String::new();
    if bank[0] == 3. {
        estimate.push_str(" · estimated fixed Vocal ratio, knee and recovery in our Versatile style");
        if bank[14] == 1.
            && let Some((_, average)) = curve_gain(&values, OLDER_VOCAL.style_knee)
            && let Some(trim) = vocal_adjustment(bank[5], OLDER_VOCAL.gain, average, &mut values)
        {
            estimate.push_str(&format!(" · estimated Vocal auto gain adjustment {trim:+.2} dB on wet gain"));
        }
    }
    (
        values,
        format!(
            "Pro-C 2 preset {label:?} · saved fields with estimated timing and ratio{estimate} · original only (zero-based) {}",
            manual.join(", ")
        ),
    )
}

// Mirror the soft knee in dynamics-dsp (styles and DynamicsCurve), its own
// Vocal's at 44.
fn curve_gain(settings: &Settings, knee_offset: f64) -> Option<(f64, f64)> {
    let get = |key: &str| settings.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let threshold = get(id::THRESHOLD)?;
    let slope = 1. - get(id::RATIO)?.recip();
    let knee = (get(id::KNEE)? + knee_offset).min(72.);
    let range = get(id::RANGE)?;
    let reduction = |db: f64| {
        let over = db - threshold;
        let excursion = if over >= knee / 2. {
            over
        } else {
            (over + knee / 2.).max(0.).powi(2) / (2. * knee)
        };
        (excursion * slope).min(range)
    };
    let peak = reduction(-6.);
    let average = 0.5 * reduction(-18.) + 0.35 * reduction(-12.) + 0.15 * peak;
    Some((peak.min(24.), average.min(24.)))
}

// A quiet signal through both Vocal versions gains about 0.67 dB
// per dB of threshold, capped by Range before the attack taper. Ratio,
// release and knee had no effect on that gain. Compensate the difference
// from the native auto gain on the wet path, leaving the dry path alone.
fn vocal_makeup(bank: &[f32; 100], settings: &mut Settings) -> Option<f64> {
    if bank[0] != 10. || bank[19] != 1. || bank[2] != 0. || bank[88] != 1. {
        return None;
    }
    let (_, average) = curve_gain(settings, 44.)?;
    vocal_adjustment(bank[7], 0.67, average, settings)
}

/// Make the automatic gain `gain` dB per dB of threshold, where ours alone
/// makes it `average` dB.
fn vocal_adjustment(attack: f32, gain: f64, average: f64, settings: &mut Settings) -> Option<f64> {
    let get = |key: &str| settings.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let depth = (-get(id::THRESHOLD)?).min(get(id::RANGE)?);
    if !(0.0..=1.0).contains(&attack) {
        return None;
    }
    let target = gain * depth * (-5. * f64::from(attack).powi(2)).exp();
    let trim = target - average;
    let (_, makeup) = settings.iter_mut().find(|(k, _)| k == id::MAKEUP)?;
    if !(-36.0..=36.0).contains(&(*makeup + trim)) {
        return None;
    }
    *makeup += trim;
    Some(trim)
}

// Quiet probes with different ranges and attack times show the same
// attack taper on Versatile and Pumping. Their gain follows the slope
// up to the range limit. Keep the native Auto Gain switch working.
fn parallel_gain(p: &[f32; 100], values: &mut Settings) -> Option<String> {
    let offset = match p[0] {
        1. => 4.,
        13. => 0.,
        _ => return None,
    };
    if p[2] != 0. || p[19] != 1. || !(0.0..=1.).contains(&p[7]) {
        return None;
    }
    let mut adjusted = values.clone();
    let get = |key: &str| values.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let slope = 1. - get(id::RATIO)?.recip();
    let range = get(id::RANGE)?;
    let attack = f64::from(p[7]);
    let gain = (-get(id::THRESHOLD)? * slope).min(range) * (-1. - 5. * attack * attack).exp();
    let mix = f64::from(p[88]);
    let mut wet = get(id::MAKEUP)? + gain;
    let mut note = String::new();
    if mix != 1. {
        // With an independent dry fader the original scales wet and
        // output dB by Mix, adding a linear share of the parallel dry
        // signal. Fold those into the two faders before summing. Scale
        // the reduction slope below unity. Above unity the measured
        // transfer still has a finite slope. Scale the excess ratio
        // there so a moderate ratio cannot turn into a brick wall.
        let dry = get(id::DRY_GAIN)?;
        let output = get(id::OUTPUT_LEVEL)?;
        if dry <= comp::DRY_OFF_DB || !(0.0..=2.).contains(&mix) || mix == 0. {
            return None;
        }
        let pan = |x: f32| if p[27] == 2. { 1. - f64::from(x).abs() } else { 1. };
        let parallel = dry + 20. * (mix * pan(p[18])).log10();
        wet = wet * mix + 20. * pan(p[16]).log10();
        if !(comp::DRY_OFF_DB..=36.).contains(&parallel) || (output * mix).abs() > 36. {
            return None;
        }
        adjusted.retain(|(k, _)| k != id::MIX_OVER);
        for (k, x) in &mut adjusted {
            *x = match k.as_str() {
                id::MIX => 1.,
                id::RATIO if mix > 1. && p[0] == 1. => (1. + mix * (*x - 1.)).min(comp::RATIO_INFINITY_SENTINEL),
                id::RATIO => (1. - mix * slope).max(comp::RATIO_INFINITY_SENTINEL.recip()).recip(),
                id::RANGE => (range * mix).min(60.),
                id::OUTPUT_LEVEL => output * mix,
                id::DRY_GAIN => parallel,
                _ => continue,
            };
        }
        note = format!(
            " · {:.1}% mix estimated in ratio, range, parallel levels and output at full mix",
            100. * mix
        );
    }
    let (_, average) = curve_gain(&adjusted, offset)?;
    let makeup = wet - average;
    if !(-36.0..=36.).contains(&makeup) {
        return None;
    }
    adjusted.iter_mut().find(|(k, _)| k == id::MAKEUP)?.1 = makeup;
    *values = adjusted;
    Some(format!(" · estimated auto gain {gain:+.2} dB, wet trim {makeup:+.2} dB{note}"))
}

// The driven pre stage has unity small-signal gain. Sine sweeps put
// its soft knee near +10 dBFS before drive. Approximate the bend with
// the native soft ceiling. The compressor takes off what it takes off
// without the stage: level steps and bursts with the stage on are the sum,
// in dB, of the stage alone and the compressor alone. So the detector's
// level and the attack stay as saved.
// Below 10 dB the required ceiling exceeds the native maximum.
fn pre_drive(p: &[f32; 100], values: &mut Settings) -> Option<String> {
    if p[0] != 1. || p[12] != 3. || p[13] != 0. || p[17] != -1. || p[88] != 1. || !(10.0..=24.0).contains(&p[14]) {
        return None;
    }
    let ceiling = 10_f64.powf((10. - f64::from(p[14])) / 20.);
    values.push((id::CHARACTER_PLACE.into(), 1.));
    values.push((id::CEILING.into(), ceiling));
    Some(format!(" · pre-drive estimated with soft ceiling {:.1} dB", 20. * ceiling.log10()))
}

// Low-ratio TTM lifts quiet material as well as reducing peaks. The
// measured middle band rises about 0.54 times the slope below its lower
// knee (native 0.46). Match the quiet 997 Hz probe at -80 dBFS and
// subtract the native middle band's automatic gain at its three anchors.
// Limit this approximation to the low-ratio branch of the native curve.
fn ttm_gain(p: &[f32; 100], values: &mut Settings) -> Option<String> {
    if p[0] != 5. || p[2] != 0. || p[19] != 1. || p[88] != 1. {
        return None;
    }
    let mut middle = values.clone();
    let get = |key: &str| values.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let ratio = get(id::RATIO)?;
    let threshold = get(id::THRESHOLD)?;
    let range = get(id::RANGE)?;
    if !(1.0..2.0).contains(&ratio) || threshold > -12. || get(id::KNEE)? > 6. {
        return None;
    }
    for (key, value) in &mut middle {
        match key.as_str() {
            id::RATIO => *value = (1. - 0.25 * (ratio - 1.)).recip(),
            id::THRESHOLD => *value += 4.,
            _ => {}
        }
    }
    let (_, native) = curve_gain(&middle, 4.)?;
    let slope = 1. - ratio.recip();
    let lift = (80. + threshold - 5.8) * slope;
    let extra = (0.54 * lift).min(0.6 * range) - (0.46 * lift).min(0.6 * range);
    let auto = 0.6 * ((-threshold - 4.7) * slope).min(range);
    let delta = auto + extra - native;
    let wet = get(id::MAKEUP)? + delta;
    if !(-36.0..=36.).contains(&wet) {
        return None;
    }
    values.iter_mut().find(|(k, _)| k == id::MAKEUP)?.1 = wet;
    Some(format!(" · estimated TTM auto gain and quiet lift {delta:+.2} dB on wet gain"))
}

fn decode(processor: &str, bytes: &[u8]) -> Option<(Settings, String)> {
    if processor == "79F415E3C8E74807AD5DA3CF7024F618" {
        let (label, rest) = preset(bytes.strip_prefix(b"FabF\x02\0\0\0")?)?;
        let bank = bank::<46>(rest.strip_prefix(b"\0\0\0\0.\0\0\0")?)?;
        return Some(older_settings(label, &bank));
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
    let mut adjustment = vocal_makeup(&p, &mut values)
        .map(|trim| format!(" · estimated Vocal auto gain adjustment {trim:+.2} dB on wet gain"))
        .or_else(|| parallel_gain(&p, &mut values))
        .or_else(|| ttm_gain(&p, &mut values))
        .unwrap_or_default();
    if let Some(note) = pre_drive(&p, &mut values) {
        adjustment.push_str(&note);
    }
    let summary = format!(
        "Pro-C 3 preset {label:?} · {} settings carried (ratio, release and hold use measured curves){adjustment} · saved fields (original only, raw values): {}",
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
        10 if (0.0..=comp::MAX_LOOKAHEAD_MS).contains(&x) => (id::LOOKAHEAD, x),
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
        assert_eq!(get(id::LOOKAHEAD), 2.);
        assert!(!line.contains("Lookahead=2"));
        assert_eq!(translate(0, 2.), None);
        assert_eq!(translate(1, -61.), None);
    }
    #[test]
    fn vocal_makeup_tracks_threshold_range_and_attack_without_changing_dry_gain() {
        let read = |threshold: f32, range: f32, attack: f32, auto: f32| {
            let mut data = component();
            for (i, value) in [(1, threshold), (4, 0.6), (6, range), (7, attack), (19, auto), (88, 1.)] {
                data[12 + i * 4..16 + i * 4].copy_from_slice(&value.to_le_bytes());
            }
            let (settings, summary) = studio_compressor_settings(V3, &data);
            let get = |key: &str| settings.iter().find(|(k, _)| k == key).unwrap().1;
            assert_eq!(get(id::DRY_GAIN), comp::DRY_OFF_DB);
            assert_eq!(get(id::AUTO_MAKEUP), f64::from(auto));
            assert_eq!(summary.contains("estimated Vocal"), auto == 1.);
            get(id::MAKEUP) + curve_gain(&settings, 44.).unwrap().1 * f64::from(auto)
        };
        for (threshold, range, attack, gain) in [
            (-12., 60., 0., 8.041),
            (-20.122, 60., 0., 13.48),
            (-12., 5., 0., 3.349),
            (-12., 60., 0.5, 2.302),
        ] {
            assert!((read(threshold, range, attack, 1.) - gain).abs() < 0.01);
        }
        assert_eq!(read(-12., 60., 0., 0.), 0.);
    }

    #[test]
    fn parallel_mix_scales_db_and_adds_a_linear_share_of_dry() {
        let read = |mix: f32, dry: f32, auto: f32| {
            let mut data = component();
            for (i, value) in [
                (0, 1.),
                (1, -10.),
                (5, 0.),
                (6, 10.),
                (7, 0.),
                (15, -0.25),
                (17, dry),
                (19, auto),
                (88, mix),
                (91, 0.25),
            ] {
                data[12 + i * 4..16 + i * 4].copy_from_slice(&value.to_le_bytes());
            }
            studio_compressor_settings(V3, &data)
        };
        let (values, note) = read(0.5, 0., 1.);
        let get = |key: &str| values.iter().find(|(k, _)| k == key).unwrap().1;
        assert!((get(id::DRY_GAIN) + 6.0206).abs() < 0.001);
        assert_eq!(get(id::OUTPUT_LEVEL), 4.5);
        assert_eq!(get(id::RANGE), 5.);
        assert_eq!(get(id::MIX), 1.);
        assert_eq!(get(id::AUTO_MAKEUP), 1.);
        assert!(note.contains("50.0% mix"));
        for (m, d, a) in [(0., 0., 1.), (0.5, -1., 1.), (0.5, 0., 0.)] {
            assert!(!read(m, d, a).1.contains("mix estimated"));
        }
        let (over, _) = read(1.5, 0., 1.);
        assert!(!over.iter().any(|(k, _)| k == id::MIX_OVER));
        let ratio = over.iter().find(|(k, _)| k == id::RATIO).unwrap().1;
        assert!((ratio - (1. + 1.5 * (curves::interpolate(0.5, 1) - 1.))).abs() < 0.001);
    }

    #[test]
    fn a_driven_pre_stage_leaves_the_detector_and_attack_as_saved() {
        let mut data = component();
        for (i, value) in [(0, 1_f32), (12, 3.), (14, 12.), (22, -3.), (88, 1.)] {
            data[12 + i * 4..16 + i * 4].copy_from_slice(&value.to_le_bytes());
        }
        let (values, note) = studio_compressor_settings(V3, &data);
        let get = |key: &str| values.iter().find(|(k, _)| k == key).unwrap().1;
        assert!(note.contains("pre-drive estimated"));
        assert_eq!(get(id::CHARACTER_PLACE), 1.);
        assert_eq!(get(id::SC_LEVEL), -3.);
        assert!((get(id::ATTACK) - 16.005).abs() < 0.001);
        assert!((get(id::CEILING) - 0.7943).abs() < 0.001);
        data[64..68].copy_from_slice(&1_f32.to_le_bytes());
        assert!(!studio_compressor_settings(V3, &data).1.contains("pre-drive estimated"));
    }

    #[test]
    fn low_ratio_ttm_accounts_for_lift_only_with_auto_gain() {
        let mut data = component();
        for (i, value) in [(0, 5_f32), (1, -20.), (4, 0.325), (5, 2.), (6, 30.), (17, -0.4), (19, 1.), (88, 1.)] {
            data[12 + i * 4..16 + i * 4].copy_from_slice(&value.to_le_bytes());
        }
        let (settings, note) = studio_compressor_settings(V3, &data);
        assert!(note.contains("quiet lift"));
        let wet = settings.iter().find(|(k, _)| k == id::MAKEUP).unwrap().1;
        assert!((4.0..5.0).contains(&wet));
        data[88..92].copy_from_slice(&0_f32.to_le_bytes());
        let (manual, note) = studio_compressor_settings(V3, &data);
        assert!(!note.contains("quiet lift"));
        assert!(manual.contains(&(id::MAKEUP.into(), 0.)));
    }

    #[test]
    fn older_vocal_uses_a_fixed_curve_and_range_limited_auto_gain() {
        let mut bank = [0_f32; 46];
        bank[..7].copy_from_slice(&[3., -18., 0., 0., 6., 0., 0.2]);
        bank[14] = 1.;
        let read = |p: &[f32; 46]| {
            let (settings, _) = older_settings("", p);
            let get = |key: &str| settings.iter().find(|(k, _)| k == key).unwrap().1;
            (
                get(id::RATIO),
                get(id::KNEE),
                get(id::RELEASE),
                get(id::MAKEUP) + curve_gain(&settings, 4.).unwrap().1,
            )
        };
        let first = read(&bank);
        bank[2] = 1.;
        bank[3] = 72.;
        assert_eq!(first, read(&bank));
        assert!((first.3 - 3.54).abs() < 0.001);
        bank[4] = 60.;
        assert!((read(&bank).3 - 10.62).abs() < 0.001);
        bank[0] = 0.;
        let (clean, _) = older_settings("", &bank);
        let get = |key: &str| clean.iter().find(|(k, _)| k == key).unwrap().1;
        assert_eq!(get(id::KNEE), 72.);
        assert!((get(id::RELEASE) * OLDER_VOCAL.release - first.2).abs() < 1e-9);
        assert!(!clean.iter().any(|(key, _)| key == id::OUTPUT_LEVEL));
    }

    #[test]
    fn older_bank_carries_vocal_controls_and_reports_untranslated_words() {
        let mut b = b"FabF\x02\0\0\0\x03\0\0\0Vox\0\0\0\0.\0\0\0".to_vec();
        let mut p = [0f32; 46];
        p[..19].copy_from_slice(&[
            3., -12., 0.6, 18., 60., 0., 0.2, 0., 2., 0., 0.075, 0., -1., 0., 1., 0., 0., -2., 0.5,
        ]);
        b.extend(p.into_iter().flat_map(f32::to_le_bytes));
        let (params, line) = studio_compressor_settings(V2, &b);
        let get = |id: &str| params.iter().find(|v| v.0 == id).unwrap().1;
        assert_eq!(get(id::STYLE), 8., "ours finds the level from the peaks, as it does");
        assert_eq!(get(id::THRESHOLD), -12.);
        assert_eq!(get(id::RATIO), comp::RATIO_INFINITY_SENTINEL);
        assert_eq!(get(id::KNEE), 32.);
        assert_eq!(get(id::RANGE), 60.);
        assert_eq!(get(id::LOOKAHEAD), 1.);
        assert_eq!(get(id::AUTO_MAKEUP), 1.);
        assert_eq!(get(id::DRY_GAIN), comp::DRY_OFF_DB);
        assert_eq!(get(id::SC_LEVEL), -2.);
        assert!((get(id::MAKEUP) + curve_gain(&params, 4.).unwrap().1 - 9.78).abs() < 0.001);
        assert!(line.contains("Vox") && line.contains("estimated Vocal") && line.contains("#45=0"));
        p[14] = 0.;
        let wet = |p: &[f32; 46]| older_settings("", p).0.into_iter().find(|(k, _)| k == id::MAKEUP).unwrap().1;
        assert!((wet(&p) - 2.7).abs() < 0.001);
        p[14] = 1.;
        p[4] = 0.;
        assert!((wet(&p) - 2.7).abs() < 0.001);
        p[2] = 2.;
        assert!(curve_gain(&older_settings("", &p).0, 4.).is_none());
        assert!(decode(V2, &b[..b.len() - 1]).is_none());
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
