//! JUCE XML chunks (also nested in the VST2 compatibility wrapper).
use roxmltree::Node;
use signal::Block;

fn xml(data: &[u8]) -> Option<&str> {
    let chunk = data.get(data.windows(4).position(|b| b == b"VC2!")? + 4..)?;
    let size = u32::from_le_bytes(*chunk.first_chunk()?) as usize;
    std::str::from_utf8(chunk.get(4..)?.get(..size)?).ok()
}

fn unit(text: &str) -> Option<f64> {
    text.parse().ok().filter(|v| (0.0..=1.0).contains(v))
}

// A normalized host control whose physical midpoint isn't the arithmetic mean.
fn skew(x: f64, min: f64, mid: f64, max: f64) -> f64 {
    min + (max - min) * x.powf(-((mid - min) / (max - min)).log2())
}

fn read(root: Node<'_, '_>, new: &mut Block) -> Option<&'static str> {
    let v = |key: &str| unit(root.attribute(key)?);
    let kind = new.kind.processor();
    let (params, details) = match (kind.id.as_str(), root.tag_name().name()) {
        ("reverb", "ValhallaVintageVerb") => {
            // Reference wet returns sit below our plate and hall at equal mix.
            // Match the return only, leaving the direct path unchanged.
            let mode = (v("ReverbMode")? * 24.).round() as usize;
            let profile = match mode {
                2 | 12 => 4.,
                13 => 7.,
                4 | 16 => 8.,
                _ => 1.,
            };
            let high = |x| skew(x, 100., 6000., 20000.);
            let mult = skew(v("BassMult")?, 0.25, 1., 4.);
            (
                vec![
                    ("profile", profile),
                    (
                        "wet_gain",
                        match mode {
                            12 => -12.,
                            8 => -7.5,
                            _ => 0.,
                        },
                    ),
                    ("mix", v("Mix")?),
                    ("size", v("Size")?),
                    ("predelay", skew(v("PreDelay")?, 0., 100., 500.)),
                    ("decay_mode", 1.),
                    ("decay_time", skew(v("Decay")?, 0.2, 7., 70.)),
                    ("diffusion", (v("EarlyDiffusion")? + v("LateDiffusion")?) / 2.),
                    ("modulation", v("ModDepth")?),
                    ("pshape_1", 3.),
                    ("pfreq_1", (10. + 1490. * v("LowCut")?).max(20.)),
                    ("pshape_2", 4.),
                    ("pfreq_2", high(v("HighCut")?)),
                    ("pshape_3", 2.),
                    ("pfreq_3", high(v("HighFreq")?)),
                    ("pgain_3", 24. * (v("HighShelf")? - 1.)),
                    ("dshape_1", 1.),
                    ("dfreq_1", skew(v("BassXover")?, 100., 700., 10000.)),
                    ("drate_1", (20. * mult.log10()).clamp(-12., 12.)),
                ],
                "Approximate space, time, calibrated return, mix, size, tone, bass decay, averaged diffusion and modulation depth · original only: Attack, ColorMode, ModRate, exact ReverbMode and mixLock",
            )
        }
        ("reverb", "ValhallaRoom") => (
            vec![
                ("profile", 7.),
                ("wet_gain", if (v("type")? - 2. / 3.).abs() < 0.001 { 7. } else { 0. }),
                ("mix", v("mix")?),
                ("size", v("lateSize")?),
                ("predelay", 500. * v("predelay")?),
                ("decay_mode", 1.),
                ("decay_time", 0.1 + 99.9 * v("decay")?),
                ("diffusion", v("diffusion")?),
                ("modulation", v("lateModDepth")?),
                ("pshape_1", 3.),
                ("pfreq_1", (1000. * v("LoCut")?).max(20.)),
                ("pshape_2", 4.),
                ("pfreq_2", 100. + 14900. * v("HiCut")?),
            ],
            "Room, calibrated return, mix, timing, late size and depth, diffusion and cuts · original only: type, space, earlyLateMix, earlySize, earlyCross, earlySend, earlyModRate, earlyModDepth, lateCross, lateModRate, RTBassMultiply, RTXover, RTHighMultiply, RTHighXover, mixLock",
        ),
        ("pitch-correction", "Properties") if root.attribute("Map") == Some("4095") => {
            let p = |k: &str| {
                unit(
                    root.children()
                        .find(|n| n.has_tag_name("PARAM") && n.attribute("id") == Some(k))?
                        .attribute("value")?,
                )
            };
            if p("Scale")? != 0. || p("Transparent")? != 1. || p("Modern")? != 0. {
                return None;
            }
            (
                vec![
                    ("scale", 0.),
                    ("key", 0.),
                    ("amount", p("Amount")?),
                    ("formant", 8. * p("Formant")? - 4.),
                    ("reference", 420. + (49. * p("Tune")?).round()),
                    ("output", 24. * p("Input")? - 12.),
                    ("speed", 50.),
                ],
                "Chromatic, amount, formant, reference, input trim as output · Transparent host speed 50 ms · original only: variable Speed, Vibrato, Reverb, Blend, Bypass, Key, CustomMap, TuneType, Transparent and Modern voicing",
            )
        }
        _ => return None,
    };
    new.params.extend(params.into_iter().map(|(k, v)| (k.to_owned(), v)));
    Some(details)
}

pub(super) fn carry(data: &[u8], new: &mut Block) -> String {
    xml(data)
        .and_then(|s| roxmltree::Document::parse(s).ok())
        .and_then(|doc| read(doc.root_element(), new))
        .unwrap_or("Defaults · unknown or incomplete saved XML settings")
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times_use_plugin_midpoints() {
        assert!((skew(0.26443928, 0.2, 7., 70.) - 1.).abs() < 0.001);
        assert!((skew(0.15906727, 0., 100., 500.) - 7.).abs() < 0.001);
    }
    #[test]
    fn only_read_the_declared_chunk() {
        let mut bytes = b"VstWVC2!\x04\0\0\0<a/>junk".to_vec();
        assert_eq!(xml(&bytes), Some("<a/>"));
        bytes.truncate(15);
        assert_eq!(xml(&bytes), None);
    }
    #[test]
    fn room_uses_seconds_for_the_tail() {
        let mut block = Block::signal("1", "reverb");
        let doc=roxmltree::Document::parse(r#"<ValhallaRoom type="0.666667" mix="1" lateSize=".17" predelay="0" decay="0.0007007007" diffusion="1" lateModDepth=".05" LoCut="0" HiCut="1"/>"#).unwrap();
        read(doc.root_element(), &mut block).unwrap();
        assert!((block.params["decay_time"] - 0.17).abs() < 0.001);
        assert_eq!(block.params["pfreq_2"], 15000.);
    }
}

/// Keep the insert live in the document when its samples cannot be loaded.
/// A detector alone would put the raw trigger track into the mix.
pub(super) fn trigger(data: &[u8]) -> Option<String> {
    let doc = roxmltree::Document::parse(xml(data)?).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("TRIGGER2") {
        return None;
    }
    let mut names = Vec::new();
    for slot in 0..8 {
        if let Some(file) = root
            .attribute(format!("SID{slot}_m_instrumentFileName").as_str())
            .filter(|s| !s.is_empty())
        {
            names.push(file.rsplit(['/', '\\']).next()?);
        }
    }
    let v = |key: &str| unit(root.attribute(key)?);
    Some(format!(
        "Sampler cannot load {} · detector sensitivity {:.0}%, detail {:.0}%, retrigger {:.0} ms · detector, filters, gain, mix, gate, MIDI and all slot controls stay on the original",
        names.join(", "),
        100. * v("m_detectorSens")?,
        100. * v("m_detectorDetail")?,
        100. * v("m_detectorRetrig")?
    ))
}

#[cfg(test)]
#[test]
fn sampler_preview_lists_files_without_library_paths() {
    let text =
        br#"<TRIGGER2 m_detectorSens=".5" m_detectorDetail=".2" m_detectorRetrig=".3" SID0_m_instrumentFileName="/library/Kick.tci"/>"#;
    let mut bytes = b"VC2!".to_vec();
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text);
    let report = trigger(&bytes).unwrap();
    assert!(report.contains("Kick.tci"));
    assert!(report.contains("30 ms"));
    assert!(!report.contains("/library"));
}
