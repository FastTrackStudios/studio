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
            let diffusion = (v("EarlyDiffusion")? + v("LateDiffusion")?) / 2.;
            let shelf = 24. * (v("HighShelf")? - 1.);
            let corner = high(v("HighFreq")?);
            let cut = high(v("HighCut")?);
            // The high shelf damps recirculating sound. Post EQ alone
            // also darkens the first reflections. On the measured hall
            // and plate, split the shelf and compensate the wet path.
            let low = 10. + 1490. * v("LowCut")?;
            let (level, post, decay, cutoff, low) = match mode {
                8 => (-7.5 - 0.21 * shelf, 0., shelf / 2., (1.4 * cut).min(20000.), low),
                12 => {
                    // On sparse plates the tail filter alone accounts for
                    // the measured treble loss. Fade in the post shelf as
                    // reflections become dense and offset its level change.
                    let dense = ((diffusion - 0.7) / 0.3).clamp(0., 1.);
                    // Our low cut takes more bass off a plate at the same
                    // corner: 5 dB at 125 Hz with the corner at 490 Hz.
                    // The lower corner also gets 1.1 dB less make-up gain, so
                    // with the return the mids and highs drop by 2.6 dB.
                    (
                        -12.7 - 0.135 * shelf - 1.15 * dense,
                        0.4 * dense * shelf,
                        shelf / 2.,
                        cut,
                        0.7 * low,
                    )
                }
                _ => (0., shelf, 0., cut, low),
            };
            let mut params = vec![
                ("profile", profile),
                ("wet_gain", level),
                ("mix", v("Mix")?),
                ("size", v("Size")?),
                ("predelay", skew(v("PreDelay")?, 0., 100., 500.)),
                ("decay_mode", 1.),
                ("decay_time", skew(v("Decay")?, 0.2, 7., 70.)),
                ("diffusion", diffusion),
                ("modulation", v("ModDepth")?),
                ("pshape_1", 3.),
                ("pfreq_1", low.max(20.)),
                ("pshape_2", 4.),
                ("pfreq_2", cutoff),
                ("pshape_3", 2.),
                ("pfreq_3", corner),
                ("pgain_3", post),
                ("dshape_1", 1.),
                ("dfreq_1", skew(v("BassXover")?, 100., 700., 10000.)),
                ("drate_1", (20. * mult.log10()).clamp(-12., 12.)),
            ];
            if decay != 0. {
                params.extend([("dshape_2", 2.), ("dfreq_2", corner), ("drate_2", decay)]);
            }
            (
                params,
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
    fn damping_reaches_the_tail_and_leaves_the_direct_signal_alone() {
        for (mode, diffusion, post, rate, gain) in [
            (0.333333, 1., 0., -12., -2.46),
            (0.5, 1., -9.6, -12., -10.61),
            (0.5, 0.7, 0., -12., -9.46),
            (0.541667, 1., -24., 0., 0.),
        ] {
            let mut block = Block::signal("1", "reverb");
            let xml = format!(
                r#"<ValhallaVintageVerb ReverbMode="{mode}" Mix=".7" Size=".4" PreDelay="0" Decay=".5" BassMult=".5" BassXover=".5" EarlyDiffusion="{diffusion}" LateDiffusion="{diffusion}" ModDepth=".5" LowCut="0" HighCut="1" HighFreq=".5" HighShelf="0"/>"#
            );
            let doc = roxmltree::Document::parse(&xml).unwrap();
            read(doc.root_element(), &mut block).unwrap();
            let p = &block.params;
            assert_eq!(p["mix"], 0.7);
            assert!((p["pgain_3"] - post).abs() < 0.001);
            assert_eq!(p.get("drate_2").copied().unwrap_or_default(), rate);
            assert!((p["wet_gain"] - gain).abs() < 0.001);
            assert!(p["pfreq_2"] <= 20000.);
        }
    }

    #[test]
    fn a_plates_low_cut_comes_over_lower_and_the_others_as_it_is() {
        for (mode, corner) in [(0.5, 340.76), (0.333333, 486.8), (0.541667, 486.8)] {
            let mut block = Block::signal("1", "reverb");
            let xml = format!(
                r#"<ValhallaVintageVerb ReverbMode="{mode}" Mix="1" Size=".4" PreDelay="0" Decay=".5" BassMult=".5" BassXover=".5" EarlyDiffusion="1" LateDiffusion="1" ModDepth=".5" LowCut=".32" HighCut="1" HighFreq=".5" HighShelf="1"/>"#
            );
            let doc = roxmltree::Document::parse(&xml).unwrap();
            read(doc.root_element(), &mut block).unwrap();
            assert!(
                (block.params["pfreq_1"] - corner).abs() < 0.01,
                "{mode}: {}",
                block.params["pfreq_1"]
            );
        }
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
