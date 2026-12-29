//! Decode a saved harmonic generator tree. VST2 chunks, the VST3 component
//! and the data field of the host's binary AU plist contain the same records.
use std::collections::BTreeMap;

pub(super) fn matches(id: &str) -> bool {
    if matches!(id, "ABCDEF019182FAEB44336E6142586C31" | "aumf.BXl1.D3na" | "BXl1" | "1113091121") {
        return true;
    }
    let file = id.rsplit(['/', '\\']).next().unwrap_or(id);
    ["Bass XXL.dll", "Bass XXL.vst", "Bass XXL.vst3", "Bass XXL.component"]
        .iter()
        .any(|s| file.eq_ignore_ascii_case(s))
}

const PREFIX: &[u8] = b"PARAM\0\x01\x02id\0\x01";
const VALUE: &[u8] = b"value\0\x01\x09\x04";

fn field(bytes: &[u8], key: &str) -> Option<f64> {
    let body = bytes.strip_prefix(PREFIX)?;
    let body = body.strip_prefix(&[u8::try_from(key.len() + 2).ok()?, 5])?;
    let number = body.strip_prefix(key.as_bytes())?.strip_prefix(&[0])?.strip_prefix(VALUE)?;
    let value = f64::from_le_bytes(*number.first_chunk()?);
    if number.get(8) != Some(&0) || !value.is_finite() {
        return None;
    }
    Some(value)
}

const FIELDS: [(&str, &str); 15] = [
    ("focus", "focus"),
    ("focusNotes", "note"),
    ("harmonics", "harmonics"),
    ("host_bypass", "bypass"),
    ("input_gain", "input"),
    ("key", "key"),
    ("mix", "boost"),
    ("mono", "mono"),
    ("output_gain", "output"),
    ("oversampling", "oversampling"),
    ("power", "power"),
    ("preDelay", "pre_delay"),
    ("range", "range"),
    ("slope", "slope"),
    ("solo", "solo"),
];

fn decode(bytes: &[u8]) -> Option<BTreeMap<String, f64>> {
    let mut values = BTreeMap::new();
    for (offset, window) in bytes.windows(PREFIX.len()).enumerate() {
        if window != PREFIX {
            continue;
        }
        let record = &bytes[offset..];
        let Some((id, v)) = FIELDS.iter().find_map(|(key, id)| field(record, key).map(|v| (*id, v))) else {
            continue;
        };
        let value = match id {
            "harmonics" | "boost" | "mono" => v / 100.,
            "range" => 1. + v / 50.,
            _ => v,
        };
        if values.insert(id.to_owned(), value).is_some() {
            return None;
        }
    }
    (values.len() == FIELDS.len()).then_some(values)
}

pub(super) fn carry(component: &[u8], new: &mut signal::Block) -> String {
    let Some(values) = decode(component) else {
        return "Bass enhancer defaults · incomplete or unsupported saved state".into();
    };
    let count = values.len();
    new.params.extend(values);
    format!("{count} Bass enhancer settings carried")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bass_enhancer_ids_and_state_are_all_or_nothing() {
        for id in [
            "aumf.BXl1.D3na",
            "BXl1",
            "1113091121",
            "ABCDEF019182FAEB44336E6142586C31",
            "Bass XXL.dll",
        ] {
            assert!(matches(id));
        }
        assert!(!matches("other.BXl1.D3na"));
        let mut data = b"bplist00".to_vec();
        for ((key, _), value) in FIELDS
            .iter()
            .zip([63.5f64, 17., 33., 0., -2., 1., 52., 80., -1., 1., 1., 11., 12., 2., 1.])
        {
            data.extend_from_slice(PREFIX);
            data.extend_from_slice(&[(key.len() + 2) as u8, 5]);
            data.extend_from_slice(key.as_bytes());
            data.push(0);
            data.extend_from_slice(VALUE);
            data.extend_from_slice(&value.to_le_bytes());
            data.push(0);
        }
        let values = decode(&data).unwrap();
        assert_eq!(values.len(), 15);
        assert_eq!(values["boost"], 0.52);
        assert_eq!(values["mono"], 0.8);
        assert_eq!(values["range"], 1.24);
        assert_eq!(values["pre_delay"], 11.);
        assert_eq!(values["note"], 17.);
        assert_eq!(values["bypass"], 0.);
        assert!(decode(&data[..data.len() - 1]).is_none());
        use base64::Engine as _;
        use plugin_host::{Format, PluginId};
        for (format, id) in [
            (Format::Vst, "BXl1"),
            (Format::Au, "aumf.BXl1.D3na"),
            (Format::Vst3, "ABCDEF019182FAEB44336E6142586C31"),
        ] {
            let mut old = signal::Block::new("1", signal::BlockKind::from_processor(&PluginId::new(format, id), "Old"));
            let bytes = match format {
                Format::Vst3 => plugin_host::State::vst3(&data[8..], &[]).0,
                Format::Au => data.clone(),
                _ => data[8..].to_vec(),
            };
            old.state = Some(base64::engine::general_purpose::STANDARD.encode(bytes));
            let native = super::super::substitute(&old.kind.processor().id).unwrap();
            let mut new = signal::Block::signal("2", native);
            assert!(super::super::settings(&old, &mut new).contains("15 Bass enhancer settings carried"));
            assert_eq!(new.params, values);
        }
    }
}
