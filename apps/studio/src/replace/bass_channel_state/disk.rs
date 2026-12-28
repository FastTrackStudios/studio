//! Read the chosen folder only. Never write imported files or follow links.
use super::read;
use bass_channel::{DEFAULTS, Values};
use signal_view::BassPreset;
use std::path::Path;

pub(crate) fn list(root: &Path) -> Result<Vec<BassPreset>, String> {
    let mut presets = Vec::new();
    let controls = bass_channel::parameters();
    let mut pending = vec![root.to_owned()];
    let mut budget = 20_000usize;
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| format!("{} — {e}", folder.display()))? {
            budget = budget.checked_sub(1).ok_or("Choose a smaller preset folder")?;
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            if !kind.is_file() || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml")) {
                continue;
            }
            use std::io::Read;
            let mut bytes = Vec::new();
            if std::fs::File::open(&path)
                .and_then(|f| f.take(1_048_577).read_to_end(&mut bytes))
                .is_err()
                || bytes.len() > 1_048_576
            {
                continue;
            }
            let mut block = signal::Block::signal("preview", "bass-channel");
            if read(&bytes, &mut block).is_none_or(|n| n < 38) {
                continue;
            }
            let mut values = DEFAULTS;
            for (value, control) in values.iter_mut().zip(&controls) {
                if let Some(&v) = block.params.get(&signal::parameter_key(&control.id)) {
                    *value = v;
                }
            }
            // The editor applies mic settings only with a local pack selected.
            values[40] = f64::from(values[4].round() != 0.);
            values[42] = 1.;
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, " / ");
            presets.push(BassPreset { name, values });
        }
    }
    if presets.is_empty() {
        return Err("No compatible channel presets in this folder".into());
    }
    presets.sort_by_cached_key(|p| p.name.to_lowercase());
    Ok(presets)
}

// Compare both settings on the same short bass probe. Never boost a
// quiet preset to make it hit a target. Check both RMS and peak gain.
fn levels(settings: Values, key: Option<&str>) -> Result<[f64; 2], String> {
    let mut channel = bass_channel_dsp::Channel::new(48000., [[None, None], [None, None]]).map_err(|_| "Cannot prepare audition")?;
    if let Some(k) = key {
        let grid = bass_channel_dsp::pack::load(k).ok();
        channel.set_cabinet(grid.as_ref());
    }
    channel.configure(settings);
    let mut peak = 0.0_f64;
    let mut energy = 0.;
    let delay = channel.base_latency() + if settings[4].round() == 0. { 0 } else { channel.pitch_latency() };
    let frames = 9600;
    for i in 0..frames + delay {
        let t = f64::from(i) * std::f64::consts::TAU / 48000.;
        let sample = if i < frames {
            (0.17 * (60. * t).sin() + 0.064 * (175. * t).sin() + 0.033 * (455. * t).sin() + 0.014 * (1535. * t).sin())
                * if i < 4800 { 1. } else { 0.33 }
        } else {
            0.
        };
        let [a, b] = channel.frame([sample; 2]);
        if i >= delay {
            peak = peak.max(a.abs()).max(b.abs());
            energy += 0.5 * (a * a + b * b);
        }
    }
    Ok([(energy / f64::from(frames)).sqrt(), peak])
}

pub(crate) fn balance(previous: Values, mut next: Values, key: Option<&str>) -> Result<Values, String> {
    let [rms, peak] = levels(previous, key)?;
    let [new_rms, new_peak] = levels(next, key)?;
    let ratio = (new_rms / (rms.max(0.0005) * 1.41253)).max(new_peak / (peak.max(0.0025) * 1.41253).min(0.95));
    let cut = 20. * ratio.max(1.).log10();
    if !cut.is_finite() || next[1] - cut < -24. {
        return Err("Too loud to audition within the output range".into());
    }
    next[1] -= cut;
    Ok(next)
}

pub(crate) fn scan(folder: std::path::PathBuf, done: dioxus::prelude::EventHandler<Result<Vec<BassPreset>, String>>) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(list(&folder));
    });
    dioxus::prelude::spawn(async move {
        loop {
            match rx.try_recv() {
                Ok(result) => {
                    done.call(result);
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(25)).await,
                Err(_) => {
                    done.call(Err("Reading the preset folder was interrupted".into()));
                    break;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audition_caps_peak_and_rms_and_never_boosts_quiet_presets() {
        let mut plain = DEFAULTS;
        plain[24] = 0.;
        let mut hot = plain;
        hot[1] = 18.;
        let safe = balance(plain, hot, None).unwrap();
        assert!((safe[1] - 3.).abs() < 0.01 || safe[1] < 3.);
        let before = levels(plain, None).unwrap();
        let after = levels(safe, None).unwrap();
        assert!(after[0] <= before[0] * 1.413 && after[1] <= before[1] * 1.413 && after[1] <= 0.951);
        let mut quiet = plain;
        quiet[1] = -22.;
        assert_eq!(balance(plain, quiet, None).unwrap(), quiet);
    }
    #[test]
    fn folder_import_keeps_artist_and_ignores_bad_files_and_links() {
        let root = std::env::temp_dir().join(format!("channel-browser-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let group = root.join("Group");
        std::fs::create_dir(&group).unwrap();
        let plain = r#"<appModel selectedMode="0"><parameters inputGain="0" outputGain="0" gateActive="true" gateThreshold="-70" transpose="-5"/><analyserParameters sectionActive="true"/><lowCompression lowCompActive="true" lowCompCompression="0.5" lowCompLowPass="180" lowCompLowLevel="-10"/><midDistortion midDistActive="true" midDistDrive="0.7" midDistLevel="-10"/><highDistortion highDistActive="true" highDistDrive="0.3" highDistHighPass="1100" highDistHighLevel="-10"/><EQ eqActive="true" eqBand1="0" eqBand2="0" eqBand3="0" eqBand4="0" eqBand5="0" eqBand6="0"/><cabParameters sectionActive="true" leftCabActive="true" leftMicType="0" leftCabPosition="0" leftCabDistance="0" leftCabMicLevel="0" leftCabPan="0" leftCabPhase="false" rightCabActive="false" rightMicType="0" rightCabPosition="0" rightCabDistance="0" rightCabMicLevel="0" rightCabPan="0" rightCabPhase="false"/></appModel>"#;
        std::fs::write(group.join("Tone.XML"), plain).unwrap();
        std::fs::write(root.join("invalid.xml"), "broken").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, group.join("loop")).unwrap();
        let result = list(&root);
        std::fs::remove_dir_all(root).unwrap();
        let rows = result.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "Group / Tone");
        assert_eq!(rows[0].values[11], 0.7);
        assert_eq!(rows[0].values[24], 1.);
        assert_eq!(rows[0].values[42], 1.);
    }
}
