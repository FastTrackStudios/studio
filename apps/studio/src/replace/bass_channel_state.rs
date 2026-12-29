//! Read a saved channel without loading a plug-in. The project wrapper
//! carries XML, the preset format a binary tree with the same properties.
pub(crate) mod disk;
use signal::Block;
use std::collections::BTreeMap;
type Fields<'a> = BTreeMap<(&'a str, &'a str), &'a str>;

fn count(data: &mut &[u8]) -> Option<usize> {
    let bytes = usize::from(*data.split_off_first()?);
    if bytes > 4 {
        return None;
    }
    let mut raw = [0; 4];
    raw[..bytes].copy_from_slice(data.split_off(..bytes)?);
    Some(u32::from_le_bytes(raw) as usize)
}
fn string<'a>(data: &mut &'a [u8]) -> Option<&'a str> {
    let end = data.iter().position(|&b| b == 0)?;
    std::str::from_utf8(&data.split_off(..=end)?[..end]).ok()
}
fn tree<'a>(input: &mut &'a [u8], out: &mut Fields<'a>, legacy: &mut BTreeMap<&'a str, f64>, depth: u32) -> Option<()> {
    if depth > 32 {
        return None;
    }
    let name = string(input)?;
    let mut id = None;
    let mut number = None;
    for _ in 0..count(input)? {
        let key = string(input)?;
        let size = count(input)?;
        let value = input.split_off(..size)?;
        if let Some(text) = value.strip_prefix(&[5]).and_then(|b| b.strip_suffix(&[0])) {
            let text = std::str::from_utf8(text).ok()?;
            if name == "PARAM" && key == "id" {
                id = Some(text);
            } else {
                out.insert((name, key), text);
            }
        } else if name == "PARAM" && key == "value" {
            number = Some(f64::from_le_bytes(value.strip_prefix(&[4])?.try_into().ok()?));
        }
    }
    if let (Some(key), Some(value)) = (id, number) {
        legacy.insert(key, value);
    }
    for _ in 0..count(input)? {
        tree(input, out, legacy, depth + 1)?;
    }
    Some(())
}

// Earlier files store one double per PARAM child. Their EQ sliders
// are normalized, whereas the newer tree stores dB. There is no
// transpose or separate gate switch, and quality is host-specific.
fn read_legacy(fields: &BTreeMap<&str, f64>, new: &mut Block) -> Option<usize> {
    let keys = [
        "inputGain",
        "outputGain",
        "",
        "gateThreshold",
        "",
        "pedalBypass",
        "lowEnabled",
        "lowComp",
        "lowPass",
        "lowLevel",
        "midEnabled",
        "midDrive",
        "midLevel",
        "highEnabled",
        "highDrive",
        "highPass",
        "highLevel",
        "eqEnabled",
        "eqBand1",
        "eqBand2",
        "eqBand3",
        "eqBand4",
        "eqBand5",
        "eqBand6",
        "cabsimBypass",
        "cabsim1Enable",
        "cabsim1MicType",
        "cabsim1PosX",
        "cabsim1PosY",
        "cabsim1Gain",
        "cabsim1Pan",
        "cabsim1Phase",
        "cabsim2Enable",
        "cabsim2MicType",
        "cabsim2PosX",
        "cabsim2PosY",
        "cabsim2Gain",
        "cabsim2Pan",
        "cabsim2Phase",
        "routing",
    ];
    let mut params = BTreeMap::new();
    for (i, (key, control)) in keys.into_iter().zip(bass_channel::parameters()).enumerate() {
        if key.is_empty() {
            continue;
        }
        let mut value = *fields.get(key)?;
        if (18..24).contains(&i) {
            value = value * 24. - 12.;
        }
        if !value.is_finite() || value < control.min - 1e-4 || value > control.max + 1e-4 {
            return None;
        }
        params.insert(signal::parameter_key(&control.id), control.clamp(value));
    }
    let count = params.len();
    new.params.extend(params);
    Some(count)
}

fn read(data: &[u8], new: &mut Block) -> Option<usize> {
    let mut fields = Fields::new();
    let xml;
    if let Some(start) = data.windows(9).position(|w| w == b"<appModel") {
        let data = &data[start..];
        let end = data.windows(11).position(|w| w == b"</appModel>")? + 11;
        xml = roxmltree::Document::parse(std::str::from_utf8(&data[..end]).ok()?).ok()?;
        for node in xml.descendants().filter(|n| n.is_element()) {
            for a in node.attributes() {
                fields.insert((node.tag_name().name(), a.name()), a.value());
            }
        }
    } else {
        let mut legacy = BTreeMap::new();
        tree(&mut &data[..], &mut fields, &mut legacy, 0)?;
        if !legacy.is_empty() {
            return read_legacy(&legacy, new);
        }
    }
    let mut params = BTreeMap::new();
    let groups = [
        (
            "parameters",
            0,
            &["inputGain", "outputGain", "gateActive", "gateThreshold", "transpose"][..],
        ),
        ("analyserParameters", 5, &["sectionActive"]),
        (
            "lowCompression",
            6,
            &["lowCompActive", "lowCompCompression", "lowCompLowPass", "lowCompLowLevel"],
        ),
        ("midDistortion", 10, &["midDistActive", "midDistDrive", "midDistLevel"]),
        (
            "highDistortion",
            13,
            &["highDistActive", "highDistDrive", "highDistHighPass", "highDistHighLevel"],
        ),
        (
            "EQ",
            17,
            &["eqActive", "eqBand1", "eqBand2", "eqBand3", "eqBand4", "eqBand5", "eqBand6"],
        ),
        (
            "cabParameters",
            24,
            &[
                "sectionActive",
                "leftCabActive",
                "leftMicType",
                "leftCabPosition",
                "leftCabDistance",
                "leftCabMicLevel",
                "leftCabPan",
                "leftCabPhase",
                "rightCabActive",
                "rightMicType",
                "rightCabPosition",
                "rightCabDistance",
                "rightCabMicLevel",
                "rightCabPan",
                "rightCabPhase",
            ],
        ),
    ];
    let controls = bass_channel::parameters();
    for (section, offset, keys) in groups {
        for (i, &key) in keys.iter().enumerate() {
            let Some(&text) = fields.get(&(section, key)) else { continue };
            let value = match text {
                "true" => 1.,
                "false" => 0.,
                s => s.parse::<f64>().ok()?,
            };
            let control = &controls[offset + i];
            if !value.is_finite() || value < control.min - 1e-4 || value > control.max + 1e-4 {
                return None;
            }
            params.insert(signal::parameter_key(&control.id), control.clamp(value));
        }
    }
    if !params.contains_key("low_pass") || !params.contains_key("mid_drive") || !params.contains_key("high_pass") {
        return None;
    }
    if let Some(mode) = fields.get(&("appModel", "selectedMode")) {
        params.insert(
            "stereo".into(),
            match *mode {
                "0" => 0.,
                "1" => 1.,
                _ => return None,
            },
        );
    }
    let paths =
        ["leftChosenIRFilePath", "rightChosenIRFilePath"].map(|key| fields.get(&("cabParameters", key)).copied().filter(|s| !s.is_empty()));
    if paths.iter().any(Option::is_some) {
        new.state = Some(serde_json::to_string(&paths).ok()?);
    }
    let count = params.len();
    new.params.extend(params);
    Some(count)
}
// The library is opt-in and local. Match the mic and both axes, never
// substitute a nearby position or override an explicit custom response.
fn microphones(new: &mut Block, root: Option<&std::path::Path>) -> String {
    let mut files: [Option<String>; 2] = new.state.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let mut notes = Vec::new();
    for (slot, prefix) in ["a", "b"].into_iter().enumerate() {
        let key = format!("{prefix}_mic");
        let Some(&mic) = new.params.get(&key) else { continue };
        let custom = mic.round() == 6.;
        let path = if custom {
            files[slot].as_ref().map(std::path::PathBuf::from)
        } else {
            let pos = new.params.get(&format!("{prefix}_position")).copied().unwrap_or(0.5);
            let dist = new.params.get(&format!("{prefix}_distance")).copied().unwrap_or(0.);
            root.map(|dir| dir.join(format!("mic-{mic:.0}-{pos:.6}-{dist:.6}.wav")))
        };
        let label = if slot == 0 { "A" } else { "B" };
        if let Some(path) = path
            .filter(|p| p.is_absolute() && p.is_file())
            .and_then(|p| p.into_os_string().into_string().ok())
        {
            files[slot] = Some(path);
            new.params.insert(key, 6.);
            notes.push(format!("{label} custom response"));
        } else {
            files[slot] = None;
            if custom {
                new.params.insert(key, if slot == 0 { 0. } else { 4. });
            }
            notes.push(format!("{label} response missing, using built-in mic"));
        }
    }
    new.state = files
        .iter()
        .any(Option::is_some)
        .then(|| serde_json::to_string(&files).ok())
        .flatten();
    notes.join(" · ")
}
/// The microphones a carried amp plays through: the pack this computer
/// prefers, else the built-in ones. Without either the amp would have no
/// speaker, which is another sound altogether.
fn speaker(new: &mut Block, preferred: Option<String>) -> String {
    use bass_channel_dsp::pack;
    let Some(key) = preferred else {
        return "no microphone pack on this computer · built-in microphones instead".into();
    };
    new.params.insert("link_cab".into(), 1.);
    let state = pack::state(&key);
    let note = match pack::missing(Some(&state)) {
        Some(_) => format!("microphone pack {key} isn't on this computer · no speaker until it is"),
        None => format!("microphone pack {key}"),
    };
    new.state = Some(state);
    note
}
pub(super) fn carry(data: &[u8], new: &mut Block) -> String {
    use bass_channel_dsp::pack;
    match read(data, new) {
        Some(n) if new.params.get("cab") == Some(&1.) && ["a_mic", "b_mic"].iter().all(|k| new.params.get(*k).is_none_or(|v| *v < 5.5)) => {
            format!("{n} settings carried · {}", speaker(new, pack::preferred()))
        }
        Some(38) if data.windows(6).any(|s| s == b"PARAM\0") => {
            "38 legacy settings · check section switches and mic choices · quality unavailable".into()
        }
        Some(n) => {
            let dir = std::env::var_os("FTS_BASS_CHANNEL_IR_DIR").map(std::path::PathBuf::from);
            let mics = microphones(new, dir.as_deref());
            format!("{n} channel settings carried · {mics} · drive modeled")
        }
        None => "Bass Channel defaults · unrecognized or incomplete state".into(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_amp_without_a_pack_keeps_a_speaker() {
        let mut block = Block::signal("1", "bass-channel");
        block.params.insert("cab".into(), 1.);
        assert!(speaker(&mut block, None).contains("built-in microphones"));
        assert_eq!((block.params["cab"], block.state.as_deref()), (1., None));
        // A pack chosen here and gone since: said, and named for later.
        assert!(speaker(&mut block, Some("../gone".into())).contains("no speaker"));
        assert_eq!(block.state.as_deref(), Some("cabinet:../gone"));
    }
    #[test]
    fn unavailable_responses_revert_to_built_in_mics() {
        let mut block = Block::signal("1", "bass-channel");
        block.params.insert("a_mic".into(), 6.);
        block.params.insert("b_mic".into(), 3.);
        block.state = Some(r#"["relative.wav",null]"#.into());
        let note = microphones(&mut block, None);
        assert!(note.contains("response missing"));
        assert_eq!(block.params["a_mic"], 0.);
        assert_eq!(block.params["b_mic"], 3.);
        assert!(block.state.is_none());
    }
    #[test]
    fn older_parameters_keep_each_id_and_its_little_endian_number() {
        let mut bytes = b"root\0\0\x01\x02".to_vec();
        for (name, v) in [("eqBand1", 0.75_f64), ("lowPass", 120.)] {
            bytes.extend(b"PARAM\0\x01\x02id\0\x01");
            bytes.push((name.len() + 2) as u8);
            bytes.push(5);
            bytes.extend(name.as_bytes());
            bytes.extend(b"\0value\0\x01\x09\x04");
            bytes.extend(v.to_le_bytes());
            bytes.push(0);
        }
        let mut legacy = BTreeMap::new();
        tree(&mut bytes.as_slice(), &mut Fields::new(), &mut legacy, 0).unwrap();
        assert_eq!(legacy["lowPass"], 120.);
        assert_eq!(legacy["eqBand1"], 0.75);
        let mut block = Block::signal("1", "bass-channel");
        assert_eq!(read(&bytes, &mut block), None);
        assert!(block.params.is_empty());
    }
    #[test]
    fn maps_both_microphones_and_keeps_switches_distinct() {
        let mut new = Block::signal("1", "bass-channel");
        let data=br#"VC2!....<appModel selectedMode="1"><analyserParameters sectionActive="true"/><lowCompression lowCompLowPass="158"/><midDistortion midDistDrive="0.05"/><highDistortion highDistHighPass="1390"/><cabParameters sectionActive="false" leftMicType="5" rightMicType="4" rightCabDistance="0.5" rightChosenIRFilePath="my cab.wav"/></appModel>"#;
        assert_eq!(read(data, &mut new), Some(9));
        for (key, value) in [
            ("stereo", 1.),
            ("strip", 1.),
            ("cab", 0.),
            ("a_mic", 5.),
            ("b_mic", 4.),
            ("b_distance", 0.5),
        ] {
            assert_eq!(new.params[key], value);
        }
        assert_eq!(new.state.as_deref(), Some(r#"[null,"my cab.wav"]"#));
    }
    #[test]
    fn a_short_tree_or_bad_number_never_applies_a_partial_preset() {
        let mut new = Block::signal("1", "bass-channel");
        for data in [
            &b"x\0\x01\x01key\0\x04\xff"[..],
            br#"<appModel><parameters inputGain="4"/><lowCompression lowCompLowPass="NaN"/></appModel>"#,
        ] {
            assert_eq!(read(data, &mut new), None);
            assert!(new.params.is_empty());
        }
    }
}
