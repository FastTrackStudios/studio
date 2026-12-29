//! Named local microphone grids. Song state contains only a library key.
//! All file access and preparation happens before the first audio block.
use amp_sim_dsp::cab::Cabinet;
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const PREFIX: &str = "cabinet:";
pub fn name(state: Option<&str>) -> Option<&str> {
    state?.strip_prefix(PREFIX)?.split(':').next()
}
/// Optional extra compensation for aligning a live path with existing prints.
pub fn alignment(state: Option<&str>) -> u32 {
    state
        .and_then(|s| s.strip_prefix(PREFIX))
        .and_then(|s| s.split_once(':'))
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0)
        .min(64)
}
pub fn aligned(key: &str, frames: u32) -> String {
    if frames == 0 {
        state(key)
    } else {
        format!("{}:{}", state(key), frames.min(64))
    }
}
pub fn state(name: &str) -> String {
    format!("{PREFIX}{name}")
}
pub fn library() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|p| p.join("fts/cabinets"))
}
fn valid(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 96
        && key.trim() == key
        && !key.starts_with('.')
        && key.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c))
}
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let meta = path.symlink_metadata().map_err(|_| "File missing")?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Invalid pack file".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}
pub fn preferred() -> Option<String> {
    let text = String::from_utf8(read(&library()?.join("default.txt")).ok()?).ok()?;
    valid(text.trim()).then(|| text.trim().to_owned())
}
fn checked(data: &[u8]) -> Result<Cabinet, String> {
    let header = data.get(..24).ok_or("Incomplete grid")?;
    let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|j| header[i + j]));
    if !(1..=6).contains(&word(8)) || word(12) != 6 || word(16) != 3 {
        return Err("Expected one to six microphones on a 6 × 3 grid".into());
    }
    let grid = Cabinet::read(data, word(4)).ok_or("Invalid grid")?;
    for row in data[24..].chunks_exact(4 * (1 + word(20) as usize)) {
        let peak = row[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f32::from_le_bytes(*v).abs())
            .fold(0., f32::max);
        if !(1e-12..=64.).contains(&peak) {
            return Err("Empty or invalid microphone response".into());
        }
    }
    Ok(grid)
}
pub fn load(key: &str) -> Result<Cabinet, String> {
    if !valid(key) {
        return Err("Invalid pack name".into());
    }
    let path = library().ok_or("No local library")?.join(key).join("grid.cab");
    checked(&read(&path)?)
}
/// The pack `state` names when it can't be used on this computer: the
/// cabinet is bypassed then, and whoever hears it should know.
pub fn missing(state: Option<&str>) -> Option<&str> {
    name(state).filter(|key| load(key).is_err())
}
fn encode(folder: &Path) -> Result<Vec<u8>, String> {
    if folder.join("grid.cab").exists() {
        return read(&folder.join("grid.cab"));
    }
    let text = String::from_utf8(read(&folder.join("pack.txt"))?).map_err(|_| "Invalid pack description")?;
    let fields: Vec<_> = text.split_whitespace().collect();
    let ["CAB1", rate, models, "6", "3"] = fields.as_slice() else {
        return Err("Expected CAB1 <rate> <models> 6 3".into());
    };
    let rate: u32 = rate.parse().map_err(|_| "Invalid sample rate")?;
    let count: u32 = models.parse().map_err(|_| "Invalid microphone count")?;
    if !(1..=6).contains(&count) {
        return Err("Expected 1–6 microphones".into());
    }
    let mut bytes = b"CAB1".to_vec();
    let mut length = 0;
    for m in 0..count {
        for d in 0..3 {
            for p in 0..6 {
                let file = format!("m{m:02}-d{d:02}-p{p:02}.wav");
                let wav = read(&folder.join(&file)).map_err(|e| format!("{file}: {e}"))?;
                let mut reader = hound::WavReader::new(&wav[..]).map_err(|e| e.to_string())?;
                let spec = reader.spec();
                if spec.channels != 1 || spec.sample_rate != rate || reader.duration() == 0 || reader.duration() > 4096 {
                    return Err(format!("Check rate, length and mono format of {file}"));
                }
                if length == 0 {
                    length = reader.duration();
                    for word in [rate, count, 6, 3, length] {
                        bytes.extend(word.to_le_bytes())
                    }
                }
                if reader.duration() != length {
                    return Err("Unequal recording lengths".into());
                }
                bytes.extend(0_f32.to_le_bytes());
                for _ in 0..length {
                    let value = match spec.sample_format {
                        hound::SampleFormat::Float => reader.samples::<f32>().next(),
                        hound::SampleFormat::Int => reader
                            .samples::<i32>()
                            .next()
                            .map(|s| s.map(|x| x as f32 / 2_f32.powi(i32::from(spec.bits_per_sample) - 1))),
                    }
                    .ok_or("Truncated WAV")?
                    .map_err(|e| e.to_string())?;
                    bytes.extend(value.to_le_bytes());
                }
            }
        }
    }
    Ok(bytes)
}
pub fn import(folder: &Path) -> Result<String, String> {
    let key = folder
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| valid(s))
        .ok_or("Choose a named microphone folder")?;
    let data = encode(folder)?;
    checked(&data)?;
    let dir = library().ok_or("No local library")?.join(key);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let target = dir.join("grid.cab");
    if target.exists() {
        if read(&target)? != data {
            return Err("Name already in use. Rename the folder.".into());
        }
    } else {
        use std::io::Write;
        fs::File::create_new(target)
            .and_then(|mut f| f.write_all(&data))
            .map_err(|e| e.to_string())?;
    }
    Ok(key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Channel, DEFAULTS};

    #[test]
    fn named_grid_uses_only_a_library_key() {
        for k in ["../x", "/tmp", "a/b", "a:b", "", "..", " ."] {
            assert!(!valid(k))
        }
        let s = aligned("Test 2", 5);
        assert_eq!(name(Some(&s)), Some("Test 2"));
        assert_eq!(alignment(Some(&s)), 5);
        assert_eq!(alignment(Some("cabinet:x:8234")), 64);
        assert_eq!(name(Some("[null,null]")), None);
    }

    #[test]
    fn folder_blends_four_corners_and_resamples() {
        let root = std::env::temp_dir().join(format!("synthetic-cab-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("pack.txt"), "CAB1 48000 1 6 3").unwrap();
        assert!(encode(&root).is_err());
        for d in 0..3 {
            for p in 0..6 {
                let spec = hound::WavSpec {
                    channels: 1,
                    sample_rate: 48000,
                    bits_per_sample: 32,
                    sample_format: hound::SampleFormat::Float,
                };
                let mut w = hound::WavWriter::create(root.join(format!("m00-d{d:02}-p{p:02}.wav")), spec).unwrap();
                w.write_sample((1 + p + 6 * d) as f32 / 32.).unwrap();
                for _ in 0..63 {
                    w.write_sample(0f32).unwrap();
                }
                w.finalize().unwrap();
            }
        }
        let mut data = encode(&root).unwrap();
        fs::remove_dir_all(root).unwrap();
        let grid = checked(&data).unwrap();
        assert_eq!(grid.models(), 1);
        assert_eq!(grid.at_rate(44100).rate(), 44100);
        let mut c = grid.moving(
            &[amp_sim_dsp::cab::Mic {
                model: 0,
                position: 0.1,
                distance: 0.25,
                gain: -1.,
            }],
            true,
        );
        let mut x = [1.];
        c.process(&mut x);
        assert_eq!(x[0], -4.5 / 32.);
        data[28..32].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(checked(&data).is_err());
        data[28..32].fill(0);
        assert!(checked(&data).is_err());
        assert!(checked(&data[..23]).is_err());
    }

    #[test]
    fn missing_grid_is_exactly_cabinet_off() {
        let make = || Channel::new(48000., [[None, None], [None, None]]).unwrap();
        let (mut a, mut b) = (make(), make());
        a.set_cabinet(None);
        a.set_alignment(5);
        a.configure(DEFAULTS);
        let mut v = DEFAULTS;
        v[24] = 0.;
        b.configure(v);
        assert_eq!(a.base_latency(), b.base_latency());
        let mut peak = 0f64;
        for i in 0..256 {
            let x = [if i == 0 { 0.1 } else { 0. }; 2];
            let y = a.frame(x);
            peak = peak.max(y[0].abs());
            assert_eq!(y, b.frame(x));
        }
        assert!(peak > 0.);
    }
}
