//! Decode the FFBS parameter order shared with Pro-Q 4 text presets.
//! Scaling follows the measured curves in Studio's legacy signal importer.
//! Keep band numbers, including holes, so edits address the original band.
use eq::id::*;
use rpp::{FxPlugin, PluginType, plugin_state::SavedState};

const STRIDE: usize = 23;
const GLOBAL: usize = STRIDE * eq::BANDS;
const TILT: usize = GLOBAL + 24;
pub(super) const OUTPUT_INDEX: u32 = 1;
type Values = Vec<(String, f64)>;

pub(super) fn matches(plugin: &FxPlugin) -> bool {
    plugin.vst3_class_id().as_deref() == Some("ED57BD725C60467EA64DD2F400758B6F")
        || (plugin.plugin_type == PluginType::Vst
            && plugin
                .header_extra
                .as_ref()
                .is_some_and(|h| h.tail.starts_with("1179726960<5653544651347066616266696C746572>")))
        || (plugin.plugin_type == PluginType::Clap && plugin.file == "com.FabFilter.Pro-Q.4")
}

/// REAPER stores CLAP pin overrides as zero-based channel numbers.
/// A PIN line with no channels explicitly disconnects that input.
pub(super) fn clap_key(plugin: &FxPlugin, carried: u32) -> bool {
    clap_key_channels(plugin, carried).is_some()
}

/// The channels (zero-based, 2 and up, of the `carried`) a CLAP's sidechain
/// reads in REAPER: the lowest and the highest; `None` when it reads none.
///
/// REAPER numbers a CLAP's input pins port after port, so a stereo main's
/// are 0 and 1 and its sidechain's 2 and 3 (pins past those are none of its
/// ports'). A pin `<IN_PINS` doesn't list reads its own channel, REAPER's
/// default; a listed one reads the channels after it (none: nothing). The
/// Coco mix: Overheads' CLAP Pro-Q 4 lists pins 4 to 7 empty (none of its
/// own) and hears the snare on channels 3 and 4 through pins 2 and 3; the
/// BGVs' lists pins 2 and 3 empty and hears no key at all.
pub(super) fn clap_key_channels(plugin: &FxPlugin, carried: u32) -> Option<(u32, u32)> {
    if plugin.plugin_type != PluginType::Clap || carried <= 2 {
        return None;
    }
    let mut overrides: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut lines = plugin.state_data.iter().map(|line| line.trim());
    if lines.any(|line| line == "<IN_PINS") {
        for line in lines.take_while(|line| *line != ">") {
            let mut fields = line.split_whitespace();
            if fields.next() != Some("PIN") {
                continue;
            }
            let Some(pin) = fields.next().and_then(|pin| pin.parse::<u32>().ok()) else { continue };
            overrides.push((pin, fields.filter_map(|channel| channel.parse::<u32>().ok()).collect()));
        }
    }
    let read: Vec<u32> = [2, 3]
        .into_iter()
        .flat_map(|pin| overrides.iter().find(|(at, _)| *at == pin).map_or_else(|| vec![pin], |(_, channels)| channels.clone()))
        .filter(|channel| (2..carried).contains(channel))
        .collect();
    Some((*read.iter().min()?, *read.iter().max()?))
}

pub(super) fn uses_key(values: &Values) -> bool {
    values.iter().any(|(name, value)| *value == 1.0 && name.starts_with(BAND_DYN_KEY))
}

pub(super) fn translate(plugin: &FxPlugin) -> Result<Values, &'static str> {
    if plugin.parallel {
        return Err("parallel processing needs review");
    }
    // Both output controls are linear from -36 to +36 dB. All other
    // automation needs its own index and taper conversion before swapping.
    if plugin.param_envelopes.iter().any(|lane| {
        lane.param.index != 556
            || lane.range_max != 1.0
            || !lane.automation_items.is_empty()
            || lane
                .points
                .iter()
                .any(|p| !(0.0..=1.0).contains(&p.value) || p.flags.first().is_some_and(|shape| *shape != 0.0))
    }) {
        return Err("its automation needs manual mapping");
    }
    match plugin.saved_state() {
        Some(SavedState::Vst3 { component, .. } | SavedState::Vst2(component) | SavedState::Clap(component)) => decode(&component),
        _ => Err("its plug-in state could not be read"),
    }
}

fn decode(bytes: &[u8]) -> Result<Values, &'static str> {
    const INVALID: &str = "its saved state is incomplete or unsupported";
    if !bytes.starts_with(b"FFBS\x01\0\0\0") {
        return Err(INVALID);
    }
    let count = u32::from_le_bytes(bytes.get(8..12).ok_or(INVALID)?.try_into().unwrap()) as usize;
    if !matches!(count, 576 | 600) {
        return Err(INVALID);
    }
    let p: Vec<_> = bytes
        .get(12..12 + count * 4)
        .ok_or(INVALID)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| f64::from(f32::from_le_bytes(*word)))
        .collect();
    if !p.iter().all(|x| x.is_finite()) {
        return Err(INVALID);
    }
    let g = &p[GLOBAL..];
    if g[7..9] != [0.0, 0.0] {
        return Err("non-default output switches need review");
    }
    let mut values = Vec::new();
    for (key, value) in [
        (PHASE_MODE, g[0]),
        (LINEAR_PHASE_RES, g[1]),
        (CHARACTER, g[2]),
        (GAIN_SCALE, 100.0 * g[3]),
        (OUTPUT, 36.0 * g[4]),
        (OUTPUT_PAN, g[5]),
        (OUTPUT_PAN_MID_SIDE, g[6]),
        (AUTO_GAIN, g[9]),
    ] {
        values.push((key.to_owned(), value));
    }
    for (i, band) in p[..GLOBAL].as_chunks::<STRIDE>().0.iter().enumerate() {
        add_band(&mut values, i, band, p.get(TILT + i).copied().unwrap_or_default())?;
    }
    // A host clamps on installation. Refuse values that would silently
    // change the mix. Allow only the rounding of a stored f32 log frequency.
    let contract = eq::parameters();
    for (name, value) in &mut values {
        let id = parameters::ParameterId::name(name.as_str());
        let param = contract.iter().find(|p| p.id == id).ok_or("its parameter is unknown")?;
        let plain = param.clamp(*value);
        if (*value - plain).abs() > 1e-6 * plain.abs().max(1.0) {
            return Err("a setting falls outside Studio EQ's range");
        }
        *value = plain;
    }
    Ok(values)
}

fn add_band(values: &mut Values, index: usize, b: &[f64], tilt: f64) -> Result<(), &'static str> {
    let mut set = |key, value| values.push((eq::band_id(key, index), value));
    if !matches!(b[0], 0.0 | 1.0) || !matches!(b[1], 0.0 | 1.0) || !matches!(b[10], 0.0 | 1.0) {
        return Err("its band switches are invalid");
    }
    set(BAND_ON, b[0] * b[1]);
    if b[0] == 0.0 {
        return Ok(());
    }
    if !matches!(b[8], 0.0 | 1.0 | 4.0) || b[19] != 0.0 || b[22] != 0.0 {
        return Err("speaker selection or audition needs review");
    }
    if !(0.0..=1.0).contains(&b[4]) || !(0.0..=1.0).contains(&b[12]) {
        return Err("its Q or threshold is invalid");
    }
    let shape = match b[5] {
        2.0 => 3.0,
        3.0 => 2.0,
        n if n.fract() == 0.0 && (0.0..=9.0).contains(&n) => n,
        _ => return Err("its filter shape is unsupported"),
    };
    let place = match b[7] {
        0.0 => 1.0,
        1.0 => 2.0,
        2.0 => 0.0,
        3.0 | 4.0 => b[7],
        _ => return Err("its stereo placement is unsupported"),
    };
    set(BAND_SHAPE, shape);
    // Host automation quantization can store a nominal 20 Hz cut at
    // 19.9995 Hz. Accept the last millihertz at this boundary only.
    let hz = b[2].exp2();
    set(BAND_FREQ, if (19.999..20.0).contains(&hz) { 20.0 } else { hz });
    set(BAND_GAIN, b[3]);
    set(BAND_Q, eq::Q_SCALE * 0.025 * 1600_f64.powf(b[4]));
    set(BAND_SLOPE, b[6]);
    set(BAND_PLACEMENT, place);
    if b[10] == 1.0 && b[9] != 0.0 {
        set(BAND_DYN_RANGE, b[9]);
        // Auto Dynamics leaves the last manual settings in the preset.
        // Manual dynamics can also select Auto for just the threshold.
        let automatic = b[11] == 1.0;
        set(BAND_DYN_AUTO, f64::from(automatic || b[12] == 1.0));
        if !automatic && b[12] != 1.0 {
            set(BAND_DYN_THRESHOLD, threshold(b[12]));
        }
        set(BAND_DYN_ATTACK, if automatic { 50.0 } else { b[13] });
        set(BAND_DYN_RELEASE, if automatic { 50.0 } else { b[14] });
        set(BAND_DYN_KEY, if automatic { 0.0 } else { b[15] });
        set(BAND_SIDE_FILTERED, if automatic { 0.0 } else { b[16] });
        if !automatic && b[16] == 1.0 {
            set(BAND_SIDE_LOW, b[17].exp2());
            set(BAND_SIDE_HIGH, b[18].exp2());
        }
        set(BAND_SPECTRAL, b[20]);
        set(BAND_SPECTRAL_DENSITY, b[21]);
        set(BAND_SPECTRAL_TILT, tilt);
    }
    Ok(())
}

fn threshold(x: f64) -> f64 {
    if x < 0.1 {
        -90.0 + 180.0 * x
    } else if x < 0.2 {
        -72.0 + 240.0 * (x - 0.1)
    } else {
        (x - 1.0) * 60.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{What, open, open_with_studio_eq};
    use base64::{Engine, engine::general_purpose::STANDARD};
    use project::ProjectState;

    fn state() -> Vec<u8> {
        let mut p = [0.0_f32; 600];
        p[GLOBAL + 3] = 1.0;
        p[GLOBAL + 4] = -0.25;
        let b = &mut p[STRIDE * 2..][..STRIDE];
        b[..13].copy_from_slice(&[1., 1., 10., -3., 0.5, 2., 4., 2., 1., -5., 1., 0., 0.15]);
        b[20] = 1.;
        p[TILT + 2] = 1.;
        let mut bytes = b"FFBS\x01\0\0\0".to_vec();
        bytes.extend(600_u32.to_le_bytes());
        bytes.extend(p.into_iter().flat_map(f32::to_le_bytes));
        bytes
    }

    #[test]
    fn decodes_the_original_slots_and_curves() {
        let values = decode(&state()).unwrap();
        let get = |key: &str| values.iter().find(|(k, _)| k == key).unwrap().1;
        assert_eq!(get("on_1"), 0.0);
        assert_eq!(get("on_2"), 0.0);
        assert_eq!(get("on_3"), 1.0);
        assert_eq!(get("freq_3"), 1024.0);
        assert!((get("q_3") - eq::Q_SCALE).abs() < 1e-12);
        assert_eq!(get("type_3"), 3.0);
        assert_eq!(get("place_3"), 0.0);
        assert_eq!(get("spectilt_3"), 1.0);
        assert_eq!(get("dynauto_3"), 0.0);
        assert!((get("dynthr_3") + 60.0).abs() < 0.001);
        assert_eq!(get(OUTPUT), -9.0);
        assert_eq!(eq::parameters()[OUTPUT_INDEX as usize].id, parameters::ParameterId::name(OUTPUT));
    }

    #[test]
    fn automatic_dynamics_ignores_dormant_manual_controls() {
        let mut bytes = state();
        let start = 12 + 2 * STRIDE * 4;
        for (field, value) in [(11, 1_f32), (13, 10.), (14, 20.), (15, 1.), (16, 1.)] {
            let at = start + field * 4;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let values = decode(&bytes).unwrap();
        for (key, expected) in [("dynauto_3", 1.), ("dynatk_3", 50.), ("dynrel_3", 50.), ("scfilt_3", 0.)] {
            assert!(values.contains(&(key.to_owned(), expected)));
        }
        assert!(!uses_key(&values));
        assert!(!values.iter().any(|(key, _)| key == "dynthr_3"));
    }

    #[test]
    fn accepts_sub_millihertz_rounding_at_the_lower_limit_only() {
        let mut bytes = state();
        let offset = 12 + (2 * STRIDE + 2) * 4;
        bytes[offset..offset + 4].copy_from_slice(&19.9995_f32.log2().to_le_bytes());
        assert!(decode(&bytes).unwrap().contains(&(eq::band_id(BAND_FREQ, 2), 20.0)));
        bytes[offset..offset + 4].copy_from_slice(&19.99_f32.log2().to_le_bytes());
        assert!(decode(&bytes).is_err());
    }

    #[test]
    fn refuses_truncated_nonfinite_and_out_of_range_states() {
        let mut bytes = state();
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        for bad in [f32::NAN, 99.0] {
            let offset = 12 + (GLOBAL + 4) * 4;
            bytes[offset..offset + 4].copy_from_slice(&bad.to_le_bytes());
            assert!(decode(&bytes).is_err());
        }
    }

    #[test]
    fn vst_formats_translate_only_the_pro_q_identity() {
        for vst3 in [true, false] {
            let (name, tail) = if vst3 {
                ("VST3", "934538646{ED57BD725C60467EA64DD2F400758B6F}")
            } else {
                ("VST", "1179726960<5653544651347066616266696C746572>")
            };
            let mut payload = state();
            if vst3 {
                let mut component = (payload.len() as u64).to_le_bytes().to_vec();
                component.append(&mut payload);
                component.extend([0; 8]);
                payload = component;
            }
            let mut bytes: Vec<_> = [1179726960_u32, 0xfeed_5eee, 0, 0, payload.len() as u32, 0, 0]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            bytes.extend(payload);
            let text = format!(
                "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\n<FXCHAIN\nBYPASS 0 0 0\n<VST \"{name}: Pro-Q 4 (FabFilter)\" \"eq.vst\" 0 \"\" {tail} \"\"\n{}\n>\nFXID {{1}}\n>\n>\n>\n",
                STANDARD.encode(bytes)
            );
            for (input, expected) in [(&text, true), (&text.replace(tail, "123"), false)] {
                let opened = open_with_studio_eq(&rpp::parse_project_text(input).unwrap());
                let project = ProjectState::default().apply_all(&opened.actions).unwrap();
                let chain = project.effects.chain(effect_chains::Owner::Track(track::TrackId(1))).unwrap();
                assert_eq!(chain.lanes[0].blocks[0].kind.processor().to_string() == "fts:eq", expected);
            }
        }
    }

    /// A CLAP Pro-Q 4 with no pin overrides on a 4-channel bus hears its
    /// key on channels 3 and 4 by REAPER's default (its sidechain pins 2
    /// and 3), whatever sends into them: nothing to recover. On a stereo
    /// bus it hears none, and none is recovered.
    #[test]
    fn a_claps_detector_hears_its_default_pins_and_nothing_is_recovered() {
        let mut bytes = state();
        let key = 12 + (2 * STRIDE + 15) * 4;
        bytes[key..key + 4].copy_from_slice(&1_f32.to_le_bytes());
        let send = "AUXRECV 0 0 1 0 0 0 0 0 2 -1:U 0 -1 ''\n";
        for (channels, count, keyed) in [(4, 1, true), (4, 0, true), (4, 2, true), (2, 1, false)] {
            let text = format!(
                "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Trigger\n>\n<TRACK\nNAME Bus\nNCHAN {channels}\n{}<FXCHAIN\nBYPASS 0 0 0\n<CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\n<STATE\n{}\n>\n>\nFXID {{1}}\n>\n>\n>\n",
                send.repeat(count),
                STANDARD.encode(&bytes)
            );
            let file = rpp::parse_project_text(&text).unwrap();
            let opened = open_with_studio_eq(&file);
            let project = ProjectState::default().apply_all(&opened.actions).unwrap();
            let bus = project.effects.chain(effect_chains::Owner::Track(track::TrackId(2))).unwrap();
            assert_eq!(bus.lanes[0].blocks[0].key.as_deref(), keyed.then_some("sidechain:3-4"), "{channels} channels, {count} sends");
            assert!(!opened.not_carried.iter().any(|entry| matches!(entry.what, What::EqKeyRecovered { .. })));
        }
    }

    /// A CLAP's sidechain pins in REAPER are its third and fourth (2 and 3),
    /// each reading its own channel unless `<IN_PINS` says otherwise: the
    /// Coco mix's Overheads (pins 4 to 7 listed empty, none of its own)
    /// hears channels 3 and 4; its BGVs (pins 2 and 3 listed empty) hears
    /// none; with no overrides on a 4-channel track, 3 and 4; on a stereo
    /// track, none.
    #[test]
    fn a_claps_sidechain_reads_its_pins_2_and_3_by_reapers_default() {
        let clap = |pins: &str| {
            let text = format!("<FXCHAIN\n<CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\n{pins}<STATE\nAAAA\n>\n>\n>");
            match rpp::types::fx_chain::FxChain::parse(&text).unwrap().nodes.remove(0) {
                rpp::types::fx_chain::FxChainNode::Plugin(plugin) => plugin,
                rpp::types::fx_chain::FxChainNode::Container(_) => panic!("a plugin"),
            }
        };
        let overheads = clap("<IN_PINS\nPIN 4\nPIN 5\nPIN 6\nPIN 7\n>\n");
        let bgvs = clap("<IN_PINS\nPIN 2\nPIN 3\nPIN 4 2\nPIN 5 3\n>\n");
        let plain = clap("");
        assert_eq!(clap_key_channels(&overheads, 4), Some((2, 3)));
        assert_eq!(clap_key_channels(&bgvs, 4), None);
        assert_eq!(clap_key_channels(&plain, 4), Some((2, 3)));
        assert_eq!(clap_key_channels(&plain, 2), None);
    }

    #[test]
    fn replacement_is_opt_in_and_unknown_lanes_keep_the_original_state() {
        for lane in [556, 3] {
            let text = format!(
                "<REAPER_PROJECT 0.1 \"7.0\" 0\n<TRACK\nNAME Test\nNCHAN 4\n<FXCHAIN\nBYPASS 1 0 0\n<CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\n<IN_PINS\nPIN 4\nPIN 5\nPIN 6\nPIN 7\n>\n<STATE\n{}\n>\n>\nFXID {{1}}\n<PARMENV {lane}:{lane} 0 1 0.5\nACT 1 -1\nPT 1 0.535 0\n>\nWAK 0 0\n>\n>\n>\n",
                STANDARD.encode(state())
            );
            let file = rpp::parse_project_text(&text).unwrap();
            let regular = ProjectState::default().apply_all(&open(&file).actions).unwrap();
            let opened = open_with_studio_eq(&file);
            let converted = ProjectState::default().apply_all(&opened.actions).unwrap();
            let owner = effect_chains::Owner::Track(track::TrackId(1));
            let old = &regular.effects.chain(owner).unwrap().lanes[0].blocks[0];
            let new = &converted.effects.chain(owner).unwrap().lanes[0].blocks[0];
            assert!(old.state.is_some() && new.bypass);
            // Not replaced, the CLAP still hears the key its sidechain pins
            // read (2 and 3, by REAPER's default: the Coco mix's Overheads).
            assert_eq!(old.key.as_deref(), Some("sidechain:3-4"));
            if lane == 556 {
                assert_eq!(new.kind.processor().to_string(), "fts:eq");
                assert_eq!(new.name, "Studio EQ");
                assert!(new.state.is_none());
                assert_eq!(new.key.as_deref(), Some("sidechain:3-4"));
                let target = automation::Target::Parameter {
                    slot: effect_chains::BlockId(new.id.parse().unwrap()),
                    index: OUTPUT_INDEX,
                };
                assert_eq!(converted.automation.on(&target.address()).unwrap().points[0].value, 0.535);
            } else {
                assert_eq!(old, new);
                assert!(
                    opened
                        .not_carried
                        .iter()
                        .any(|note| matches!(note.what, What::ProQ4 { kept: Some(_), .. }))
                );
            }
        }
    }
}
