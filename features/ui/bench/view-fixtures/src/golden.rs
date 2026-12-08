//! The golden multitrack: the band (`band`) with real audio behind every
//! audio item, so an arrangement draws waveforms, not "Offline". Every
//! item keeps its file's name (so its own: "Bass Intro"), and every file
//! of one instrument is the same audio, an 8-bar pattern at 120 BPM. The audio is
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
        if item.kind != audio_item::KIND {
            continue;
        }
        // No item plays past its file's end (the click ran the whole song).
        if item.length > SECONDS {
            actions.push(
                ItemAction::TrimItem {
                    id: item.id,
                    start: item.position,
                    end: item.position + SECONDS,
                }
                .into(),
            );
        }
        if item.offset != 0.0 {
            actions.push(ItemAction::SetItemOffset { id: item.id, offset: 0.0 }.into());
        }
    }
    // Each track coloured by its name, by the golden template's rules (what
    // the engine does when a track is named: `studio_engine::colours`).
    if let Ok(template) = golden_template::golden().template() {
        for track in project.tracks.all() {
            let color = template.find(&track.name).and_then(|path| {
                path.iter()
                    .rev()
                    .find_map(|key| template.tracks.get(key.0 as usize).and_then(|t| t.look.color))
            });
            if color.is_some() {
                actions.push(mixer::MixerAction::SetColor { id: track.id, color }.into());
            }
        }
    }
    let project = project
        .apply_all(&actions)
        .expect("the golden fixture's items are plain values the project takes");
    // Its lights: a made-up rig and show, played by a "Lights" track.
    let project = project
        .apply_all(&crate::lighting::lit(&project, SECONDS))
        .expect("the made-up rig and show are plain values the project takes");
    Fixture {
        name: "golden",
        project,
        timeline,
        people: Vec::new(),
    }
}

/// The instruments, each one file's worth of audio.
pub const INSTRUMENTS: [&str; 10] = [
    "Kick",
    "Snare",
    "Overheads",
    "Bass",
    "Guitar L",
    "Guitar R",
    "Keys",
    "Vocal",
    "Harmony",
    "Click",
];

/// The instrument media file `id` plays: its name's first words
/// ("media/Bass Intro.wav" is the bass; "media/Vocal Verse take 1.wav" the vocal).
pub fn instrument_of(id: &str) -> Option<&'static str> {
    let stem = id.strip_prefix("media/")?.strip_suffix(".wav")?;
    INSTRUMENTS
        .iter()
        .copied()
        .filter(|name| stem == *name || stem.starts_with(&format!("{name} ")))
        .max_by_key(|name| name.len())
}

/// Every media file `project` reads that the fixture makes.
pub fn files(project: &project::ProjectState) -> Vec<String> {
    let mut files: Vec<String> = project
        .items
        .all()
        .iter()
        .filter_map(|item| AudioItem::from_data(&item.data).filter(|_| item.kind == audio_item::KIND))
        .map(|audio| audio.source.0)
        .filter(|id| instrument_of(id).is_some())
        .collect();
    files.sort();
    files.dedup();
    files
}

/// The samples of golden media file `id`: its instrument's, mono, at
/// [`RATE`], [`SECONDS`] long. None for a file the fixture doesn't make.
pub fn audio(id: &str) -> Option<Vec<f32>> {
    let track = instrument_of(id)?;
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
    Some(
        (0..frames)
            .map(|n| (voice(n as f64 / f64::from(RATE), &mut noise) * 0.8).clamp(-1.0, 1.0) as f32)
            .collect(),
    )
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

/// The golden multitrack with its song marked out: three tempo changes, a
/// bar of 7/8 and back, the key, and its chords (what the tempo, key and
/// chord bands show).
pub fn tempo_changes() -> Fixture {
    use song_chart::SongChartAction;
    use song_key::{Key, KeyChange, SongKeyAction};
    use tempo_map::{TempoAction, TempoPoint, TimeSignature};
    let Fixture { project, timeline, .. } = golden();
    let meter = |numerator, denominator| Some(TimeSignature { numerator, denominator });
    let actions: Vec<ProjectAction> = vec![
        TempoAction::AddTempoPoint {
            point: TempoPoint::new(4.0, 132.0),
        }
        .into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint::new(8.0, 140.0),
        }
        .into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint::new(12.0, 110.0),
        }
        .into(),
        TempoAction::SetPointSignature {
            index: 1,
            signature: meter(7, 8),
        }
        .into(),
        TempoAction::SetPointSignature {
            index: 2,
            signature: meter(4, 4),
        }
        .into(),
        ProjectAction::SongKey(SongKeyAction::SetKeyChange {
            change: KeyChange {
                at: 0.0,
                key: Key::major(3),
            },
        }),
        ProjectAction::SongChart(SongChartAction::SetChart {
            text: "Song - Studio\n120bpm 4/4 #Eb\n\nVS 4\nEb | Cm | Ab | Bb\n".into(),
        }),
    ];
    let project = project
        .apply_all(&actions)
        .expect("the tempo fixture's song is plain values the project takes");
    Fixture {
        name: "tempo-changes",
        project,
        timeline,
        people: Vec::new(),
    }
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
        let kick = audio("media/Kick Intro.wav").expect("a kick");
        assert_eq!(kick, audio("media/Kick Intro.wav").unwrap());
        assert_eq!(kick.len(), (SECONDS * f64::from(RATE)) as usize);
        assert!(kick.iter().any(|s| s.abs() > 0.5), "it's loud somewhere");
        assert_eq!(audio("media/Nothing.wav"), None);
        assert_eq!(instrument_of("media/Guitar L Verse 1.wav"), Some("Guitar L"));
        assert_eq!(instrument_of("media/Vocal Verse take 2.wav"), Some("Vocal"));
        assert_eq!(audio("media/Kick Chorus.wav"), Some(kick), "every kick file is the kick");
    }
}

/// The golden session with two other people in it, each doing something,
/// and a third gone quiet, all within the first bars (what the opening
/// view shows): what a theme's presence pages draw (#1137).
///
/// - Sam has the second and third seconds selected in time, a razor area
///   on Guitar R, the keys track selected, their edit cursor at 6.5 s and
///   their pointer over Guitar L holding the razor.
/// - Ana is copying the bass intro onto Guitar L (the copy on its way),
///   her pointer where she holds it, her edit cursor at 8.6 s.
/// - Carter has the snare's intro selected and is dragging the bass in the
///   track panel to under the keys, but has done nothing for two minutes.
pub fn people() -> Fixture {
    use crate::song::*;
    use timeline::{Gesture, Range, RazorArea, Reshape, Spot, Tool};
    use timeline_view_model::people::{Someone, initials};
    let person = |key: &str, name: &str, hue: u16| Someone {
        key: key.into(),
        name: name.into(),
        initials: initials(name),
        role: "member".into(),
        seat: "desktop".into(),
        hue,
        ..Someone::default()
    };
    let snare_intro = golden()
        .project
        .items
        .all()
        .iter()
        .find(|item| item.track == SNARE)
        .map(|item| item.id)
        .expect("the snare's intro");
    let mut sam = person("2-2", "Sam Lee", 222);
    sam.presence.edit_cursor = 6.5;
    sam.presence.time_selection = Some(Range { start: 1.0, end: 3.0 });
    sam.presence.razor = vec![RazorArea {
        track: GUITAR_R,
        range: Range { start: 4.0, end: 6.0 },
    }];
    sam.presence.tracks = vec![KEYS];
    sam.pointer = Some((
        Spot {
            seconds: 5.0,
            track: Some(GUITAR_L),
            down: 0.3,
        },
        Tool::Razor,
    ));
    let mut ana = person("3-3", "Ana Ruiz", 84);
    ana.presence.edit_cursor = 8.6;
    ana.presence.items = vec![BASS_INTRO];
    ana.pointer = Some((
        Spot {
            seconds: 2.5,
            track: Some(GUITAR_L),
            down: 0.6,
        },
        Tool::Move,
    ));
    ana.gesture = Some(Gesture::Item {
        item: BASS_INTRO,
        how: Reshape::Copy,
        track: GUITAR_L,
        start: 0.5,
        end: 8.5,
        fade_in: 0.0,
        fade_out: 0.0,
    });
    let mut carter = person("4-4", "Carter", 307);
    carter.presence.edit_cursor = 7.5;
    carter.presence.items = vec![snare_intro];
    carter.gesture = Some(Gesture::Tracks {
        tracks: vec![BASS],
        after: Some(KEYS),
        parent: None,
    });
    carter.idle_seconds = 120.0;
    Fixture {
        name: "people",
        people: vec![sam, ana, carter],
        ..golden()
    }
}
