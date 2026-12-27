//! FabFilter program files are little-endian plain values, not normalized
//! host automation. Decode the entire program before sending a single edit.
use super::*;
mod calibration;
type Result<T> = std::result::Result<T, &'static str>;
pub(super) const LIMIT: usize = 1024 * 1024;

pub(super) struct Program {
    pub edits: gestures::Edits,
    pub routes: usize,
    pub skipped: usize,
    pub limited: usize,
    pub legacy: bool,
}

fn index(value: f64, max: usize) -> Result<usize> {
    if value.fract() != 0. || !(0. ..=max as f64).contains(&value) {
        return Err("Invalid preset index or count");
    }
    Ok(value as usize)
}

fn fields(bytes: &[u8]) -> Result<(Vec<f64>, bool)> {
    if !(12..=LIMIT).contains(&bytes.len()) {
        return Err("Invalid preset size");
    }
    // A project VST3 slot prefixes the component with its byte length and
    // appends a separate controller state. Never read values from that tail.
    let bytes = if &bytes[4..8] == b"FFBS" {
        let size = u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
        bytes[4..].get(..size).filter(|b| b.len() >= 12).ok_or("Truncated component")?
    } else {
        bytes
    };
    let word = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let count = word(8) as usize;
    let version = match (&bytes[..4], word(4), count) {
        (b"FS2a", 3 | 4, 951) | (b"FS2a", 2, 943) | (b"FSat", 4, 893) => word(4),
        // Both CLAP and VST3 save v4 destinations in component state v1.
        (b"FFBS", 1, 951) => 4,
        _ => return Err("Unsupported preset. Choose a Saturn 2 .ffp file"),
    };
    let data = bytes.get(12..12 + 4 * count).ok_or("Truncated preset")?;
    let mut v: Vec<_> = data.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b) as f64).collect();
    if v.iter().any(|x| !x.is_finite()) {
        return Err("Non-finite preset value");
    }
    if count == 893 {
        v = legacy(&v)?;
    }
    if v.len() == 943 {
        // Four instead of six XY pads. All later source IDs move by four.
        v.splice(126..126, [0., 0., 1., 1., 0., 0., 1., 1.]);
        for i in 0..index(v[700], 50)? {
            let s = &mut v[701 + i * 5];
            if *s > 8. {
                *s += 4.;
            }
        }
    }
    if version < 4 || count == 893 {
        // Phase offset was added as a fifth XLFO destination in v4.
        for i in 0..index(v[700], 50)? {
            let t = &mut v[705 + i * 5];
            let id = index(*t, 225)?;
            *t += match id {
                84..=107 => ((id - 84) / 4) as f64,
                108.. => 6.,
                _ => 0.,
            };
        }
    }
    Ok((v, count == 893))
}

// Saturn 1 programs included in the Saturn 2 library. Only import layouts
// whose old sources and targets can be identified unambiguously.
fn legacy(old: &[f64]) -> Result<Vec<f64>> {
    if old[96] != 0. || old[105] != 0. || old[544] != 0. || old[606] != 0. {
        return Err("Open this legacy program in Saturn 2 and save it as a new .ffp");
    }
    let mut v = vec![0.; 943];
    v[..4].copy_from_slice(&old[..4]);
    v[5..7].copy_from_slice(&old[4..6]);
    for i in 0..index(old[5], 6)? {
        let b = 7 + i * 17;
        let a = 6 + i * 15;
        v[b..b + 14].copy_from_slice(&old[a..a + 14]);
        v[b + 3] = [1., 2., 3., 5., 6., 7., 12., 13., 14., 15., 16., 18., 19., 23., 24., 25., 26., 27.][index(old[a + 3], 17)?];
        v[b + 15] = old[a + 14];
        v[b + 16] = 2.;
    }
    v[638] = old[593];
    for j in 0..index(old[593], 4)? {
        let at = 639 + 4 * j;
        let src = 594 + 3 * j;
        v[at] = old[src];
        v[at + 2..at + 4].copy_from_slice(&old[src + 1..src + 3]);
    }
    v[690] = old[640];
    v[692..].copy_from_slice(&old[642..]);
    Ok(v)
}

/// A single tape stage already follows the attack and sustained level.
/// Keep global envelope routes editable, but avoid applying a second
/// envelope on offline replacement. File imports retain the live routing.
pub(super) fn replacement(bytes: &[u8], params: &[Parameter]) -> Result<(Program, usize)> {
    let mut program = decode(bytes, params)?;
    let mut muted = 0;
    let value = |index| program.edits.iter().find(|edit| edit.0 == index).map(|edit| edit.1);
    if value(1) == Some(0.) && value(MB_GLOBAL_PARAMETERS) == saturation::styles::style_index("punch_tape").map(|i| i as f64) {
        let followers: [bool; MAX_MOD_SLOTS] = std::array::from_fn(|i| {
            let Some(source) = value(ROUTES + i * 3) else {
                return false;
            };
            let at = SOURCES + source as usize * MOD_SOURCE_PARAMETERS;
            source < MAX_MOD_SOURCES as f64 && value(at) == Some(2.) && value(at + 4) == Some(0.)
        });
        for (index, v) in &mut program.edits {
            if (SLOT_FLAGS..SOURCE_OPTIONS).contains(index)
                && (*index - SLOT_FLAGS) % 2 == 0
                && followers[(*index - SLOT_FLAGS) / 2]
                && *v < 0.5
            {
                *v = 1.;
                muted += 1;
            }
        }
    }
    Ok((program, muted))
}

pub(super) fn decode(bytes: &[u8], params: &[Parameter]) -> Result<Program> {
    let (v, legacy) = fields(bytes)?;
    let count = index(v[6], 6)?;
    if count == 0 {
        return Err("Preset has no active bands");
    }
    let mut edits = vec![
        (0, 1.),
        (1, v[6] - 1.),
        (2, v[696]),
        (6, v[0]),
        (7, v[2]),
        (8, v[5] / 100.),
        (MASTER, v[695]),
        (MASTER + 1, v[1]),
        (MASTER + 2, v[3]),
        (MASTER + 3, v[697]),
        (MASTER + 4, v[4]),
    ];
    let quality = index(v[698], 2)?;
    // Use the closest live setting up to 4x. Keep the higher render quality offline.
    edits.extend([(4, [0., 2., 2.][quality]), (5, [0., 2., 4.][quality])]);
    for i in 0..count {
        band(&mut edits, &v, i, count)?;
    }
    let sources = sources(&mut edits, &v)?;
    let mut skipped = 0;
    let total = index(v[700], MAX_MOD_SLOTS)?;
    for i in 0..total {
        let a = 701 + 5 * i;
        let src = sources[index(v[a], 38)?];
        let target = destination(index(v[a + 4], 231)?, &sources);
        let (Some(src), Some(target)) = (src, target) else {
            skipped += 1;
            continue;
        };
        let r = ROUTES + 3 * i;
        edits.extend([
            (r, src as f64),
            (r + 1, target.to_index() as f64),
            (r + 2, calibration::depth(v[a + 1])),
            (SLOT_FLAGS + 2 * i, v[a + 2]),
            (SLOT_FLAGS + 2 * i + 1, v[a + 3]),
        ]);
    }
    let mut limited = 0;
    for (i, x) in &mut edits {
        let p = &params[BASE + *i];
        if !x.is_finite() {
            return Err("Invalid preset range");
        }
        let safe = p.clamp(*x);
        if (*x - safe).abs() > 1e-4 {
            limited += 1;
        }
        *x = safe;
    }
    Ok(Program {
        edits,
        routes: total - skipped,
        skipped,
        limited,
        legacy,
    })
}

fn band(out: &mut gestures::Edits, v: &[f64], i: usize, count: usize) -> Result<()> {
    let f = &v[7 + 17 * i..];
    let b = MB_GLOBAL_PARAMETERS + i * MB_BAND_PARAMETERS;
    let c = COLOR + i * 6;
    let (style, drive, trim) = calibration::translate(index(f[3], 27)?, f[4]);
    let state = index(f[14], 3)?;
    let mix = f[10] / 100.;
    let gain = 1. + mix * (10f64.powf(trim / 20.) - 1.);
    out.extend([
        (b, style as f64),
        (b + 1, drive),
        (b + 2, f[2]),
        (b + 4, f[0]),
        (b + 5, f[1].exp2()),
        (b + 6, mix),
        (b + 7, f[11] + 20. * gain.log10()),
        (b + 9, (state & 1) as f64),
        (b + 10, (state >> 1) as f64),
        (b + 11, 1. - f[13]),
        (c, f[5]),
        (c + 1, f[12]),
    ]);
    for j in 0..4 {
        out.push((c + 2 + j, f[6 + j]));
    }
    if i + 1 < count {
        if i > 0 && f[15] <= v[7 + 17 * (i - 1) + 15] {
            return Err("Unordered crossover points");
        }
        out.extend([(10 + i, f[15].exp2()), (SPLIT_SLOPES + i, 1. + index(f[16], 4)? as f64)]);
    }
    Ok(())
}

type Sources = [Option<usize>; 39];
fn sources(out: &mut gestures::Edits, v: &[f64]) -> Result<Sources> {
    let mut map = [None; 39];
    for i in 0..index(v[109], PADS)? {
        let a = 110 + i * 4;
        let bipolar = v[a + 3] > 0.;
        for axis in 0..2 {
            let x = v[a + axis];
            out.push((XY + 3 * i + axis, if bipolar { (x + 1.) / 2. } else { x }));
            map[1 + 2 * i + axis] = Some(MAX_MOD_SOURCES + 2 * i + axis);
        }
        out.push((XY + 3 * i + 2, v[a + 3]));
    }
    let mut next = 0;
    for (base, at, max, stride) in [(13, 134, 6, 73), (19, 573, 6, 12), (25, 646, 4, 4), (29, 663, 10, 3)] {
        for j in 0..index(v[at], max)? {
            if next == MAX_MOD_SOURCES {
                return Err("Preset exceeds eight independent modulation sources");
            }
            let s = SOURCES + next * MOD_SOURCE_PARAMETERS;
            let o = SOURCE_OPTIONS + next * SOURCE_STRIDE;
            let h = SOURCE_SHAPE + next * SHAPE_STRIDE;
            let f = &v[at + 1 + j * stride..];
            match base {
                13 => xlfo(out, next, f)?,
                19 => {
                    let mode = [7., 8., 0., 1., 2., 3., 4., 5., 6.][index(f[3], 8)?];
                    out.extend([
                        (s, 1.),
                        (s + 4, mode),
                        (s + 5, calibration::attack(f[4])),
                        (s + 6, calibration::release(f[10])),
                        (o + 18, calibration::delay(f[0])),
                        (o + 19, 3.8 * calibration::delay(f[9])),
                        (o + 20, 1.451 + 0.6 * calibration::delay(f[6])),
                        (o + 21, f[8]),
                        (o + 22, calibration::threshold(f[2])),
                        (o + 26, f[1]),
                        (h + 2, f[5]),
                        (h + 3, f[7]),
                        (h + 4, f[11]),
                    ]);
                }
                25 => out.extend([
                    (s, 2.),
                    (s + 4, [0., 8., 1., 2., 3., 4., 5., 6.][index(f[0], 7)?]),
                    (o + 23, f[1]),
                    (s + 5, calibration::follower(f[2], false)),
                    (s + 6, calibration::follower(f[3], true)),
                ]),
                _ => out.extend([
                    (s, 3.),
                    (s + 4, [2., 4., 0., 3., 1., 5.][index(f[0], 5)?]),
                    (o + 17, f[1]),
                    (o + 25, [0., 1., 2., 1., 2., 3.][index(f[2], 5)?]),
                ]),
            }
            map[base + j] = Some(next);
            next += 1;
        }
    }
    Ok(map)
}

fn xlfo(out: &mut gestures::Edits, i: usize, f: &[f64]) -> Result<()> {
    let s = SOURCES + i * MOD_SOURCE_PARAMETERS;
    let o = SOURCE_OPTIONS + i * SOURCE_STRIDE;
    let h = SOURCE_SHAPE + i * SHAPE_STRIDE;
    let sync = index(f[5], 11)?;
    let n = index(f[8], 16)?;
    if n == 0 {
        return Err("Empty XLFO sequence");
    }
    out.extend([
        (s, 0.),
        (s + 1, if sync > 0 { 1. } else { 0. }),
        (s + 2, 3. * sync.saturating_sub(5) as f64),
        (h + 5, if sync > 0 { 5usize.saturating_sub(sync) as f64 } else { 0. }),
        (s + 3, calibration::hz(f[0])),
        (s + 4, 6.),
        (s + 5, f[3]),
        (s + 6, 0.),
        (h, f[1]),
        (h + 1, f[2]),
        (h + 6, f[7]),
        (o + 16, f[8]),
        (o + 24, f[6]),
    ]);
    for j in 0..n {
        let a = 9 + j * 4;
        let t = STEP_OPTIONS + 48 * i + 3 * j;
        let glide = f[a + 1] + if f[4] > 0. { f[4] * (1. - f[a + 1]) } else { f[4] * f[a + 1] };
        out.extend([(o + j, f[a]), (t, glide), (t + 1, f[a + 2]), (t + 2, f[a + 3])]);
    }
    Ok(())
}

fn destination(id: usize, map: &Sources) -> Option<ModTarget> {
    use ModTarget::*;
    let control = |source, control| SourceControl { source, control };
    Some(match id {
        1 => GlobalInput,
        2 => InputPan,
        3 => GlobalOutput,
        4 => OutputPan,
        5 => GlobalMix,
        6..=83 => {
            let band = (id - 6) / 13;
            let k = (id - 6) % 13;
            let param = match k {
                0 if band < 5 => return Some(CrossoverFreq(band)),
                1 => BandModParam::Dynamics,
                2 => BandModParam::Drive,
                4 => BandModParam::Level,
                3 | 5..=9 => {
                    return Some(Color {
                        band,
                        control: if k == 3 { 0 } else { k - 4 },
                    });
                }
                10 => BandModParam::Feedback,
                11 => BandModParam::FeedbackFreq,
                12 => BandModParam::Mix,
                _ => return Option::None,
            };
            Band { band, param }
        }
        84..=113 => {
            let i = map[13 + (id - 84) / 5]?;
            [SourceRate(i), control(i, 6), control(i, 7), SourceRelease(i), SourceAttack(i)][(id - 84) % 5]
        }
        114..=173 => {
            let i = map[19 + (id - 114) / 10]?;
            [
                control(i, 4),
                control(i, 0),
                SourceAttack(i),
                control(i, 8),
                control(i, 2),
                control(i, 9),
                control(i, 3),
                control(i, 1),
                SourceRelease(i),
                control(i, 10),
            ][(id - 114) % 10]
        }
        174..=181 => {
            let i = map[25 + (id - 174) / 2]?;
            if id % 2 == 0 { SourceAttack(i) } else { SourceRelease(i) }
        }
        182..=231 => RouteDepth(id - 182),
        _ => return Option::None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Vec<u8> {
        let mut v = [0f32; 951];
        v[5] = 100.;
        v[6] = 2.;
        v[8] = 250f32.log2();
        v[25] = 250f32.log2();
        v[10] = 6.;
        v[11] = 0.5;
        v[17] = 100.;
        v[20] = 1.;
        v[22] = 240f32.log2();
        v[23] = 2.;
        v[134] = 1.;
        v[137] = 0.5;
        v[140] = 7.;
        v[143] = 2.;
        v[144] = -1.;
        v[148] = 1.;
        v[700] = 2.;
        v[701] = 13.;
        v[702] = 0.5;
        v[705] = 8.;
        v[706] = 13.;
        v[707] = 1.;
        v[710] = 182.;
        let mut bytes = b"FS2a".to_vec();
        bytes.extend(4u32.to_le_bytes());
        bytes.extend(951u32.to_le_bytes());
        bytes.extend(v.iter().flat_map(|v| v.to_le_bytes()));
        bytes
    }
    #[test]
    fn replacement_keeps_follower_routes_editable_without_double_tracking() {
        let mut bytes = fixture();
        for (field, value) in [(6, 1f32), (646, 1.), (701, 25.)] {
            let start = 12 + field * 4;
            bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        let params = saturation::parameters();
        let original = decode(&bytes, &params).unwrap();
        let (replaced, muted) = replacement(&bytes, &params).unwrap();
        assert_eq!(muted, 1);
        assert!(original.edits.contains(&(SLOT_FLAGS, 0.)));
        assert!(replaced.edits.contains(&(SLOT_FLAGS, 1.)));
        assert!(replaced.edits.contains(&(SLOT_FLAGS + 2, 0.)));
        assert_eq!(original.routes, replaced.routes);
    }

    #[test]
    fn imports_bands_steps_and_depth_routing() {
        let p = decode(&fixture(), &saturation::parameters()).unwrap();
        let value = |i| p.edits.iter().find(|v| v.0 == i).unwrap().1;
        assert_eq!(p.routes, 2);
        assert_eq!(value(1), 1.);
        assert!((value(10) - 240.).abs() < 0.01);
        assert_eq!(value(SOURCES + 2), 6.);
        assert_eq!(value(SOURCE_OPTIONS), -1.);
        assert_eq!(value(ROUTES + 2), 0.16);
        assert_eq!(value(ROUTES + 4), ModTarget::RouteDepth(0).to_index() as f64);
        assert_eq!(value(MB_GLOBAL_PARAMETERS + 1), 0.5);
    }
    #[test]
    fn saved_component_keeps_current_modulation_destinations() {
        let params = saturation::parameters();
        let mut bytes = fixture();
        let preset = decode(&bytes, &params).unwrap();
        bytes[..4].copy_from_slice(b"FFBS");
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        let component = decode(&bytes, &params).unwrap();
        assert_eq!(component.edits, preset.edits);
        let mut slot = (bytes.len() as u32).to_le_bytes().to_vec();
        slot.extend_from_slice(&bytes);
        slot.extend_from_slice(b"FFed");
        assert_eq!(decode(&slot, &params).unwrap().edits, preset.edits);
        for size in [0, 11, bytes.len() as u32 - 1, u32::MAX] {
            slot[..4].copy_from_slice(&size.to_le_bytes());
            assert!(decode(&slot, &params).is_err());
        }
        bytes[4] = 2;
        assert!(decode(&bytes, &params).is_err());
    }

    #[test]
    fn earlier_layouts_keep_route_depth_and_source_numbers() {
        let params = saturation::parameters();
        for version in [2u32, 3] {
            let mut f = fixture();
            f[4..8].copy_from_slice(&version.to_le_bytes());
            let mut write = |i: usize, x: f32| f[12 + 4 * i..16 + 4 * i].copy_from_slice(&x.to_le_bytes());
            write(710, 176.);
            if version == 2 {
                write(701, 9.);
                write(706, 9.);
                f.drain(12 + 126 * 4..12 + 134 * 4);
                f[8..12].copy_from_slice(&943u32.to_le_bytes());
            }
            let p = decode(&f, &params).unwrap();
            assert_eq!(p.routes, 2);
            assert_eq!(p.skipped, 0);
            assert!(p.edits.contains(&(ROUTES, 0.)));
            assert!(p.edits.contains(&(ROUTES + 4, ModTarget::RouteDepth(0).to_index() as f64)));
        }
    }

    #[test]
    fn invalid_files_are_rejected_before_any_edit() {
        let p = saturation::parameters();
        let mut f = fixture();
        for n in [0, 4, 12, f.len() - 1] {
            assert!(decode(&f[..n], &p).is_err())
        }
        for value in [7., -1., 1.5, f32::NAN, f32::INFINITY] {
            f[36..40].copy_from_slice(&value.to_le_bytes());
            assert!(decode(&f, &p).is_err())
        }
    }
    #[test]
    fn local_library() {
        let Some(dir) = std::env::var_os("SATURN_PRESETS") else { return };
        let params = saturation::parameters();
        let mut dirs = vec![std::path::PathBuf::from(dir)];
        let mut total = [0; 5];
        while let Some(dir) = dirs.pop() {
            for file in std::fs::read_dir(dir).unwrap() {
                let path = file.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "ffp") {
                    continue;
                }
                match decode(&std::fs::read(&path).unwrap(), &params) {
                    Ok(p) => {
                        let mut values = core::array::from_fn(|i| params[i].default);
                        for &(i, x) in &p.edits {
                            values[BASE + i] = x;
                        }
                        let config = saturation_dsp::multiband::MultibandConfig::from_parameters(&values);
                        use saturation_dsp::multiband::{MultibandProcessor, ProcessSpec};
                        let prepared = config
                            .prepare(ProcessSpec::new(48000., 256).unwrap())
                            .unwrap_or_else(|e| panic!("{path:?} {e:?}"));
                        let mut dsp = MultibandProcessor::new(&prepared).unwrap();
                        let mut left: Vec<_> = (0..8192)
                            .map(|i| 0.1 * (i as f64 * 0.04).sin() + 0.02 * (i as f64 * 0.75).sin())
                            .collect();
                        let mut right = left.clone();
                        dsp.process_stereo(&mut left, &mut right).unwrap();
                        assert!(left.iter().chain(&right).all(|x| x.is_finite()), "{path:?}");
                        total[0] += 1;
                        total[1] += p.routes;
                        total[2] += p.skipped;
                        total[3] += p.limited;
                        if p.skipped > 0 || p.limited > 0 {
                            eprintln!("adjustments {:?} {} {}", path.file_name(), p.skipped, p.limited);
                        }
                    }
                    Err(e) => {
                        total[4] += 1;
                        eprintln!("rejected {:?}: {e}", path.file_name());
                    }
                }
            }
        }
        eprintln!("files, routes, skipped, limited, failed: {total:?}");
        assert_eq!(total[4], 0);
        assert!(total[0] > 0);
    }
}
