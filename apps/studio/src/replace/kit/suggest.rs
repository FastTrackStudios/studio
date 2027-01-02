//! Which samples sound most like the recorded drum: each kit's sound for it
//! struck and set against the drum's own close mic, loudness left out.
use super::{measure, swap, *};
use analysis_dsp::elements::band_profile;
use std::path::PathBuf;

/// How much of a hit is compared, samples: its attack and the start of its
/// ring.
const LONG: usize = 24_000;
/// The recorded hits taken: the ones with the most room after them.
const HITS: usize = 8;
/// The most sounds struck in one go.
const MOST: usize = 120;
/// What's compared, Hz. Under and over it the room and the spill speak.
const FROM_HZ: f64 = 40.;
const TO_HZ: f64 = 12_000.;
/// Further under the loudest part of a sound is silence: what's there is
/// its file's noise, no two alike.
const HEARD_DB: f64 = 50.;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    group: Option<u64>,
    drum: String,
    folder: Option<PathBuf>,
    #[serde(default = "ten")]
    limit: usize,
}

fn ten() -> usize {
    10
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Suggestion {
    pub sound: String,
    pub kit: String,
    /// What `mix.swap_drums` takes.
    pub preset: PathBuf,
    /// How far its tone and ring are from the recorded drum's, dB.
    pub apart_db: f64,
}

/// How a hit sounds, whatever its level: its tone, and how far its ring is
/// under its attack (dB).
struct Sounds {
    tone: Vec<f64>,
    ring: f64,
}

impl Sounds {
    /// `hit` from its first sample on.
    fn of(hit: &[f32]) -> Option<Self> {
        let rate = measure::RATE as f64;
        let mut tone: Vec<f64> = band_profile(hit, rate)?
            .into_iter()
            .filter(|(hz, _)| (FROM_HZ..=TO_HZ).contains(hz))
            .map(|(_, db)| db)
            .collect();
        let floor = tone.iter().copied().fold(f64::MIN, f64::max) - HEARD_DB;
        tone.iter_mut().for_each(|db| *db = db.max(floor));
        let level = |from: usize, to: usize| {
            let part = hit.get(from..to)?;
            let power = part.iter().map(|s| f64::from(s * s)).sum::<f64>() / part.len() as f64;
            Some(10. * power.max(1e-12).log10())
        };
        let ring = level(7200, 19_200)? - level(0, 2400)?;
        tone.iter().all(|db| db.is_finite()).then_some(Self { tone, ring })
    }

    /// The average of several.
    fn mean(all: &[Self]) -> Option<Self> {
        let first = all.first()?;
        let count = all.len() as f64;
        Some(Self {
            tone: (0..first.tone.len())
                .map(|band| all.iter().map(|one| one.tone[band]).sum::<f64>() / count)
                .collect(),
            ring: all.iter().map(|one| one.ring).sum::<f64>() / count,
        })
    }

    fn apart(&self, other: &Self) -> f64 {
        let offset = self.tone.iter().zip(&other.tone).map(|(a, b)| a - b).sum::<f64>() / self.tone.len() as f64;
        let tone = self.tone.iter().zip(&other.tone).map(|(a, b)| (a - b - offset).abs()).sum::<f64>() / self.tone.len() as f64;
        tone + 0.25 * (self.ring - other.ring).abs()
    }
}

fn from_its_start(hit: &[f32]) -> Option<&[f32]> {
    hit.get(swap::start(hit)?..)
}

/// How the recorded drum sounds.
fn recorded(song: &ProjectState, group: &EditGroup, drum: &str, folder: &Path) -> Option<Sounds> {
    let mic = measure::close_mic(group, drum)?;
    let room = |at: f64| {
        let next = group.events.iter().map(|event| event.at).filter(|other| *other > at + 0.03);
        next.fold(f64::MAX, f64::min) - at
    };
    let mut hits: Vec<_> = measure::clear_hits(group, drum).map(|event| (event.at, room(event.at))).collect();
    hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    let all: Vec<_> = hits
        .into_iter()
        .filter_map(|(at, _)| measure::window(song, mic, at, folder, LONG + measure::BEFORE))
        .take(HITS)
        .filter_map(|wave| Sounds::of(from_its_start(wave.get(measure::BEFORE..)?)?))
        .collect();
    Sounds::mean(&all)
}

/// The kits in `folder`, each library kit once: a file whose mics all leave
/// at full level is the kit beside it.
pub(super) fn kits(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let kits: BTreeSet<_> = files
        .filter(|file| swap::is_kit(file) && !file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("Kit-")))
        .map(|file| swap::with_levels(&file))
        .collect();
    kits.into_iter().collect()
}

/// The sounds for `drum` in a folder's kits, the closest first.
pub(crate) fn closest(song: &ProjectState, args: &serde_json::Value, folder: &Path) -> Result<(Vec<Suggestion>, usize), String> {
    let asked: Asked = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let group = group(song, asked.group)?;
    let (drum, note) = swap::drums(group, Some(&asked.drum))?.remove(0);
    let library = asked
        .folder
        .or_else(|| library_of(song, group))
        .ok_or("Name the folder the kits are in")?;
    let like = recorded(song, group, &drum, folder).ok_or_else(|| format!("No clear recorded hit of {drum} to compare with"))?;
    let mut struck = BTreeSet::new();
    let mut found = vec![];
    for preset in kits(&library) {
        let Ok(kit) = swap::Read::from(&preset) else { continue };
        let Some((id, spec)) = kit.close_mics(note) else { continue };
        let sound = swap::sound_name(&spec.engines[0]);
        if struck.len() >= MOST || !struck.insert(id) {
            continue;
        }
        let Ok(mut bank) = swap::bank_of(&spec) else { continue };
        let strike = measure::strike_through(&mut bank, note, LONG + measure::BEFORE, |output| f32::from(u8::from(output == 1)));
        if let Some(sounds) = from_its_start(&strike).and_then(Sounds::of) {
            found.push(Suggestion {
                sound,
                kit: kit.spec.name.clone(),
                preset,
                apart_db: (like.apart(&sounds) * 10.).round() / 10.,
            });
        }
    }
    found.sort_by(|a, b| a.apart_db.total_cmp(&b.apart_db));
    found.truncate(asked.limit.clamp(1, MOST));
    Ok((found, struck.len()))
}

/// The folder the kit playing now came from: a kit of the song's own says
/// where its sounds are.
pub(super) fn library_of(song: &ProjectState, group: &EditGroup) -> Option<PathBuf> {
    let now = swap::now_playing(song, group)?;
    let beside = now.parent()?.to_owned();
    if kits(&beside).len() > 1 {
        return Some(beside);
    }
    // A library keeps its kits in `Presets`, beside `Engines`.
    let kit = swap::Read::from(&now).ok()?;
    let engine = Path::new(&kit.spec.engines.first()?.engine).parent()?;
    [engine.join("../Presets"), engine.to_owned()]
        .into_iter()
        .find(|folder| !kits(folder).is_empty())
        .or(Some(beside))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(hz: f32, ring: f32) -> Vec<f32> {
        (0..LONG)
            .map(|n| {
                let at = n as f32 / measure::RATE as f32;
                let noise = ((n * 7919 % 2003) as f32 / 1001. - 1.) * (-at * 90.).exp();
                0.5 * (at * hz * std::f32::consts::TAU).sin() * (-at * ring).exp() + 0.2 * noise
            })
            .collect()
    }

    #[test]
    fn the_nearer_tone_and_ring_win_whatever_the_level() {
        let drum = Sounds::of(&hit(110., 6.)).expect("heard");
        let apart = |hz, ring, gain: f32| {
            let played: Vec<f32> = hit(hz, ring).iter().map(|s| s * gain).collect();
            drum.apart(&Sounds::of(&played).expect("heard"))
        };
        assert!(apart(110., 6., 0.1) < 0.1, "only quieter: {}", apart(110., 6., 0.1));
        assert!(apart(116., 6., 1.) < apart(220., 6., 1.));
        // A file's noise, far under the sound, makes it no other drum.
        let noisy: Vec<f32> = hit(110., 6.)
            .iter()
            .enumerate()
            .map(|(n, s)| s + 1e-5 * ((n * 104_729 % 1999) as f32 / 1000. - 1.))
            .collect();
        let noisy = drum.apart(&Sounds::of(&noisy).expect("heard"));
        assert!(noisy < 0.5, "{noisy}");
        assert!(apart(110., 7., 1.) < apart(110., 30., 1.));
    }
}
