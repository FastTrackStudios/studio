//! The example song: something to play, mix and cut on a first run, with
//! no download and no account. Every sound is made here from tones and
//! noise, so it's nobody's recording.
//!
//! Sixteen bars at 120 (a new song's tempo) in four parts, over drums,
//! bass, chords and a melody. [`write`] puts the sound files in the song's
//! folder and gives the actions that build the project in it.

use std::path::Path;

use audio_files::AudioFileError;
use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use marker::{MarkId, MarkerAction, Region};
use mixer::MixerAction;
use project::ProjectAction;
use track::{Track, TrackAction, TrackId};

/// The song's name, and its folder's.
pub const NAME: &str = "Example song";

const RATE: u32 = 48_000;
/// Seconds a beat and a bar last at 120 in 4/4.
const BEAT: f64 = 0.5;
const BAR: f64 = 2.0;
/// The parts, each four bars.
const PARTS: [&str; 4] = ["Intro", "Verse", "Chorus", "Outro"];
const PART: f64 = 4.0 * BAR;

/// The chords' roots by bar, semitones from A: A minor, F, C, G.
const ROOTS: [i32; 4] = [0, -4, 3, -2];
/// Whether each root's chord is minor.
const MINOR: [bool; 4] = [true, false, false, false];
/// The melody over four bars: when (beats), how high (semitones from A), how long (beats).
const MELODY: [(f64, i32, f64); 10] = [
    (0.0, 12, 1.5),
    (2.0, 15, 1.0),
    (3.0, 14, 1.0),
    (4.0, 12, 2.5),
    (7.0, 8, 1.0),
    (8.0, 7, 1.5),
    (10.0, 10, 1.0),
    (11.0, 12, 1.0),
    (12.0, 14, 2.0),
    (14.0, 10, 1.5),
];

/// Why the song couldn't be made.
#[derive(Debug, thiserror::Error)]
pub enum ExampleError {
    #[error("the example song's folder couldn't be made: {0}")]
    Folder(#[from] std::io::Error),
    #[error("the example song's sound couldn't be written: {0}")]
    Sound(#[from] AudioFileError),
}

/// One track of it.
struct Part {
    name: &'static str,
    file: &'static str,
    color: u32,
    gain: f64,
    pan: f64,
    /// The parts of the song it plays in.
    plays: &'static [usize],
    /// Four bars of it.
    sound: fn() -> Vec<f32>,
}

const TRACKS: [Part; 4] = [
    Part {
        name: "Drums",
        file: "drums.wav",
        color: 0x00d9_7706,
        gain: 0.9,
        pan: 0.0,
        plays: &[1, 2],
        sound: drums,
    },
    Part {
        name: "Bass",
        file: "bass.wav",
        color: 0x0025_63eb,
        gain: 0.8,
        pan: 0.0,
        plays: &[1, 2, 3],
        sound: bass,
    },
    Part {
        name: "Chords",
        file: "chords.wav",
        color: 0x0016_a34a,
        gain: 0.6,
        pan: -0.3,
        plays: &[0, 1, 2, 3],
        sound: chords,
    },
    Part {
        name: "Melody",
        file: "melody.wav",
        color: 0x00db_2777,
        gain: 0.6,
        pan: 0.3,
        plays: &[2],
        sound: melody,
    },
];

/// Write the song's sound files into `folder`'s `Media` and give the
/// actions that build it in a new, empty project kept there.
///
/// # Errors
///
/// The folder or a file couldn't be written.
pub fn write(folder: &Path) -> Result<Vec<ProjectAction>, ExampleError> {
    std::fs::create_dir_all(folder.join("Media"))?;
    let mut actions = Vec::new();
    let mut next_item = 1;
    for (at, part) in TRACKS.iter().enumerate() {
        // Beside the project, so the folder can be moved.
        let source = format!("Media/{}", part.file);
        audio_files::write_wav_f32(&folder.join(&source), RATE, &[(part.sound)()])?;
        let id = TrackId(at as u64 + 1);
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(id, part.name),
        }));
        actions.push(ProjectAction::Mixer(MixerAction::SetColor {
            id,
            color: Some(part.color),
        }));
        actions.push(ProjectAction::Mixer(MixerAction::SetVolume {
            id: id.into(),
            gain: part.gain,
        }));
        actions.push(ProjectAction::Mixer(MixerAction::SetPan {
            id: id.into(),
            pan: part.pan,
        }));
        for plays in part.plays {
            let item = AudioItem::new(source.as_str()).item(ItemId(next_item), id, *plays as f64 * PART, PART);
            actions.push(ProjectAction::Item(ItemAction::AddItem { item }));
            next_item += 1;
        }
    }
    for (at, name) in PARTS.into_iter().enumerate() {
        let start = at as f64 * PART;
        let region = Region::new(MarkId(at as u64 + 1), start, start + PART, name);
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion { region }));
    }
    Ok(actions)
}

/// Semitones from the A below middle C, in Hz.
fn hz(semitones: i32) -> f64 {
    220.0 * (f64::from(semitones) / 12.0).exp2()
}

fn silence() -> Vec<f32> {
    vec![0.0; (PART * f64::from(RATE)) as usize]
}

/// `sound` (by its own time, seconds) laid over `out` from `at` for `length` seconds.
fn lay(out: &mut [f32], at: f64, length: f64, mut sound: impl FnMut(f64) -> f64) {
    let start = (at * f64::from(RATE)) as usize;
    let frames = (length * f64::from(RATE)) as usize;
    for (n, sample) in out.iter_mut().skip(start).take(frames).enumerate() {
        *sample += sound(n as f64 / f64::from(RATE)) as f32;
    }
}

/// A note's shape: up in `rise` seconds, down over the last `fall`.
fn shape(t: f64, length: f64, rise: f64, fall: f64) -> f64 {
    (t / rise).min((length - t) / fall).clamp(0.0, 1.0)
}

fn sine(hz: f64, t: f64) -> f64 {
    (std::f64::consts::TAU * hz * t).sin()
}

/// Noise that's the same every time.
fn noise(state: &mut u32) -> f64 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    f64::from(*state) / f64::from(u32::MAX) * 2.0 - 1.0
}

fn drums() -> Vec<f32> {
    let mut out = silence();
    let mut state = 0x9e37_79b9;
    for beat in 0..16 {
        let at = f64::from(beat) * BEAT;
        if beat % 2 == 0 {
            // The kick: a tone falling to its pitch.
            lay(&mut out, at, 0.25, |t| {
                0.6 * (std::f64::consts::TAU * (50.0 * t + 3.0 * (1.0 - (-30.0 * t).exp()))).sin()
                    * (-12.0 * t).exp()
                    * shape(t, 0.25, 0.001, 0.05)
            });
        } else {
            lay(&mut out, at, 0.2, |t| {
                (0.25 * noise(&mut state) + 0.2 * sine(190.0, t)) * (-20.0 * t).exp() * shape(t, 0.2, 0.001, 0.05)
            });
        }
        for half in [0.0, 0.5] {
            lay(&mut out, at + half * BEAT, 0.05, |t| {
                0.08 * noise(&mut state) * (-80.0 * t).exp() * shape(t, 0.05, 0.001, 0.02)
            });
        }
    }
    out
}

fn bass() -> Vec<f32> {
    let mut out = silence();
    for (bar, root) in ROOTS.into_iter().enumerate() {
        for half in 0..4 {
            let hz = hz(root - 24);
            lay(&mut out, bar as f64 * BAR + f64::from(half) * BEAT, 0.45, |t| {
                0.35 * (sine(hz, t) + 0.3 * sine(2.0 * hz, t)) * (-2.0 * t).exp() * shape(t, 0.45, 0.005, 0.05)
            });
        }
    }
    out
}

fn chords() -> Vec<f32> {
    let mut out = silence();
    for (bar, (root, minor)) in ROOTS.into_iter().zip(MINOR).enumerate() {
        for step in [0, if minor { 3 } else { 4 }, 7] {
            let hz = hz(root + step);
            lay(&mut out, bar as f64 * BAR, BAR, |t| {
                0.12 * (sine(hz, t) + 0.25 * sine(2.0 * hz, t) + 0.1 * sine(3.0 * hz, t)) * shape(t, BAR, 0.05, 0.2)
            });
        }
    }
    out
}

fn melody() -> Vec<f32> {
    let mut out = silence();
    for (at, step, length) in MELODY {
        let (hz, length) = (hz(step), length * BEAT);
        lay(&mut out, at * BEAT, length, |t| {
            0.25 * (sine(hz, t) + 0.3 * sine(3.0 * hz, t) / 3.0) * shape(t, length, 0.01, 0.08)
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_sounds_are_heard_and_never_clip() {
        for part in &TRACKS {
            let sound = (part.sound)();
            assert_eq!(sound.len(), 384_000, "{}: four bars", part.name);
            let peak = sound.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            assert!((0.1..0.95).contains(&peak), "{}: {peak}", part.name);
            assert_eq!(sound, (part.sound)(), "{}: the same every time", part.name);
        }
        let mix: Vec<f32> = TRACKS.iter().fold(silence(), |mut mix, part| {
            for (to, from) in mix.iter_mut().zip((part.sound)()) {
                *to += from * part.gain as f32;
            }
            mix
        });
        let peak = mix.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!(peak < 1.0, "all together: {peak}");
    }

    #[test]
    fn it_is_written_beside_the_project_and_every_action_is_taken() {
        let folder = tempfile::tempdir().unwrap();
        let actions = write(folder.path()).unwrap();
        let mut state = project::ProjectState::default();
        for action in &actions {
            state = state.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"));
        }
        assert_eq!(state.tracks.len(), 4);
        assert_eq!(state.items.all().len(), 10);
        for item in state.items.all() {
            let audio = AudioItem::from_data(&item.data).expect("an audio item");
            assert!(audio.source.0.starts_with("Media/"), "it moves with its folder");
            assert!(folder.path().join(&audio.source.0).is_file());
        }
    }
}
