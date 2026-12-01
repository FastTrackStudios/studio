//! The golden multitrack: the band (`band`) with real audio behind every
//! audio item, so an arrangement draws waveforms, not "Offline". Each
//! track plays one media file, `media/<Track>.wav`: an 8-bar pattern at
//! 120 BPM that every section's item plays from its start. The audio is
//! synthesized here, the same samples every time: a kick on 1 and 3, a
//! snare on 2 and 4, hats in eighths, a bass and guitars on E♭ C A♭ B♭, a
//! vocal line with breaths between its phrases.

use audio_item::AudioItem;
use item::ItemAction;
use project::ProjectAction;

use crate::Fixture;

/// The samples a second every golden file is written at (mono).
pub const RATE: u32 = 24_000;

/// How long each file is: eight bars at 120 BPM.
pub const SECONDS: f64 = 16.0;

/// The golden fixture: the band's audio items each reading its track's file.
pub fn golden() -> Fixture {
    let Fixture { project, timeline, .. } = crate::band();
    let mut actions: Vec<ProjectAction> = Vec::new();
    for item in project.items.all() {
        let Some(audio) = AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND) else { continue };
        let Some(track) = project.tracks.get(item.track) else { continue };
        // No item plays past its file's end (the click ran the whole song).
        if item.length > SECONDS {
            actions.push(ItemAction::TrimItem { id: item.id, start: item.position, end: item.position + SECONDS }.into());
        }
        let source = media_of(&track.name);
        if audio.source.0 == source {
            continue;
        }
        let data = AudioItem { source: media::MediaId(source), ..audio }.to_data();
        actions.push(ItemAction::SetItemData { id: item.id, data }.into());
        actions.push(ItemAction::SetItemOffset { id: item.id, offset: 0.0 }.into());
    }
    let project = project.apply_all(&actions).expect("the golden fixture's items are plain values the project takes");
    Fixture { name: "golden", project, timeline }
}

/// The media file a track's items read.
pub fn media_of(track: &str) -> String {
    format!("media/{track}.wav")
}

/// The samples of golden media file `id` (`media/<Track>.wav`): mono, at
/// [`RATE`], [`SECONDS`] long. None for a file the fixture doesn't make.
pub fn audio(id: &str) -> Option<Vec<f32>> {
    let track = id.strip_prefix("media/")?.strip_suffix(".wav")?;
    let frames = (SECONDS * f64::from(RATE)) as usize;
    let voice: fn(f64, &mut Noise) -> f64 = match track {
        "Kick" => kick,
        "Snare" => snare,
        "Overheads" => hats,
        "Bass" => bass,
        "Guitar L" => guitar_left,
        "Guitar R" => guitar_right,
        "Keys" => keys,
        "Vocal" => vocal,
        "Harmony" => harmony,
        "Click" => click,
        _ => return None,
    };
    let mut noise = Noise(0x5EED ^ track.len() as u32);
    Some((0..frames).map(|n| (voice(n as f64 / f64::from(RATE), &mut noise) * 0.8).clamp(-1.0, 1.0) as f32).collect())
}

/// Every golden media file, by id.
pub fn files() -> Vec<String> {
    ["Kick", "Snare", "Overheads", "Bass", "Guitar L", "Guitar R", "Keys", "Vocal", "Harmony", "Click"].iter().map(|track| media_of(track)).collect()
}

/// A repeatable noise: the same samples for the same seed.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}

const BEAT: f64 = 0.5;
const BAR: f64 = 4.0 * BEAT;
const TAU: f64 = std::f64::consts::TAU;

/// The chord root under `t`, in Hz (E♭ C A♭ B♭, a bar each, around E♭2).
fn root(t: f64) -> f64 {
    let semitones = [3.0, 0.0, -4.0, -2.0][((t / BAR) as usize) % 4];
    65.41 * 2f64.powf(semitones / 12.0)
}

/// Time since the last of `every` seconds (offset by `from`).
fn since(t: f64, every: f64, from: f64) -> f64 {
    (t - from).rem_euclid(every)
}

fn kick(t: f64, _: &mut Noise) -> f64 {
    let s = since(t, 2.0 * BEAT, 0.0);
    let pitch = 50.0 + 90.0 * (-s * 30.0).exp();
    (TAU * pitch * s).sin() * (-s * 9.0).exp()
}

fn snare(t: f64, noise: &mut Noise) -> f64 {
    let s = since(t, 2.0 * BEAT, BEAT);
    (0.6 * noise.next() + 0.4 * (TAU * 190.0 * s).sin()) * (-s * 18.0).exp()
}

fn hats(t: f64, noise: &mut Noise) -> f64 {
    let hat = since(t, BEAT / 2.0, 0.0);
    let crash = since(t, 4.0 * BAR, 0.0);
    noise.next() * (0.35 * (-hat * 60.0).exp() + 0.6 * (-crash * 1.5).exp())
}

fn bass(t: f64, _: &mut Noise) -> f64 {
    let s = since(t, BEAT / 2.0, 0.0);
    let f = root(t);
    ((TAU * f * t).sin() + 0.3 * (TAU * 2.0 * f * t).sin()) * (0.4 + 0.6 * (-s * 6.0).exp()) * 0.7
}

fn guitar(t: f64, offset: f64) -> f64 {
    let s = since(t, 2.0 * BEAT, offset);
    let f = 2.0 * root(t);
    let chord = [1.0, 1.26, 1.5, 2.0].iter().map(|ratio| saw(f * ratio * t)).sum::<f64>() / 4.0;
    chord * (0.15 + 0.85 * (-s * 4.0).exp()) * 0.6
}

fn guitar_left(t: f64, _: &mut Noise) -> f64 {
    guitar(t, 0.0)
}

fn guitar_right(t: f64, _: &mut Noise) -> f64 {
    guitar(t, BEAT)
}

/// Soft chords, struck each bar.
fn keys(t: f64, _: &mut Noise) -> f64 {
    let s = since(t, BAR, 0.0);
    let f = 4.0 * root(t);
    let chord = [1.0, 1.26, 1.5].iter().map(|ratio| (TAU * f * ratio * t).sin()).sum::<f64>() / 3.0;
    chord * (0.25 + 0.75 * (-s * 1.5).exp()) * 0.7
}

fn saw(phase: f64) -> f64 {
    2.0 * (phase - phase.floor()) - 1.0
}

/// A sung line: a note a beat, two-bar phrases with a beat's breath after.
fn line(t: f64, up: f64) -> f64 {
    let in_phrase = since(t, 2.0 * BAR, 0.0);
    if in_phrase > 2.0 * BAR - BEAT {
        return 0.0;
    }
    let steps = [0.0, 2.0, 4.0, 7.0, 4.0, 2.0, 0.0, -1.0];
    let note = steps[((t / BEAT) as usize) % steps.len()] + up;
    let f = 4.0 * root(t) * 2f64.powf(note / 12.0);
    let vibrato = 0.004 * (TAU * 5.5 * t).sin();
    let swell = (in_phrase * 3.0).min(1.0) * (1.0 - since(t, BEAT, 0.0) * 0.3);
    (TAU * f * t * (1.0 + vibrato)).sin() * swell * 0.7
}

fn vocal(t: f64, _: &mut Noise) -> f64 {
    line(t, 0.0)
}

fn harmony(t: f64, _: &mut Noise) -> f64 {
    line(t, 4.0) * 0.6
}

fn click(t: f64, _: &mut Noise) -> f64 {
    let s = since(t, BEAT, 0.0);
    (TAU * 1500.0 * s).sin() * (-s * 200.0).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_audio_item_reads_a_file_the_fixture_makes() {
        let fixture = golden();
        for item in fixture.project.items.all() {
            if let Some(sound) = AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND) {
                assert!(audio(&sound.source.0).is_some(), "{} has its audio", sound.source.0);
                assert!(item.length <= SECONDS, "{} fits its file", sound.source.0);
            }
        }
    }

    #[test]
    fn the_same_file_is_the_same_samples_and_has_sound() {
        let kick = audio("media/Kick.wav").expect("a kick");
        assert_eq!(kick, audio("media/Kick.wav").unwrap());
        assert_eq!(kick.len(), (SECONDS * f64::from(RATE)) as usize);
        assert!(kick.iter().any(|s| s.abs() > 0.5), "it's loud somewhere");
        assert_eq!(audio("media/Nothing.wav"), None);
    }
}
