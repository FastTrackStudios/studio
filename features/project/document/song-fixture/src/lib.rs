//! A made-up song for tests, on disk as a person's is: `<folder>.session`
//! beside its media. [`session`] is its base (drums, a bass line, a chord, a
//! muted vocal and a bus, with volumes, pans, fades, an offset and a send);
//! each [`Part`] adds one thing a song can have, so a test that hears two
//! engines or apps differ says which thing it is.
//!
//! Every file is longer than a few chunks, so streaming is heard too. The
//! media ids are the files' names, as in the folder.

use std::path::{Path, PathBuf};

use audio_item::AudioItem;
use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use curve::Point;
use effect_chains::{EffectsAction, Owner};
use group::{GroupAction, GroupId};
use item::{Fade, ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, RoutingAction, Send, SendId};
use tempo_map::TempoAction;
use track::{Track, TrackAction, TrackId};

pub const RATE: u32 = 48_000;
/// How long the song is rendered, frames: 4 seconds.
pub const FRAMES: u64 = 4 * RATE as u64;

pub const DRUMS: TrackId = TrackId(1);
pub const BASS: TrackId = TrackId(2);
pub const KEYS: TrackId = TrackId(3);
/// Muted.
pub const VOX: TrackId = TrackId(4);
pub const BUS: TrackId = TrackId(5);
/// [`Part::Reference`]'s track: the song's reference recording, muted.
pub const REFERENCE: TrackId = TrackId(6);
/// [`Part::Folder`]'s track, the drums and the bass in it.
pub const FOLDER: TrackId = TrackId(7);
/// [`Part::Vca`]'s lead.
pub const LEAD: TrackId = TrackId(8);
/// [`Part::Instruments`]' tracks.
pub const SYNTH: TrackId = TrackId(9);
pub const GUIDE: TrackId = TrackId(10);

/// The base's media files.
pub const MEDIA: [&str; 4] = ["drums.wav", "bass.wav", "keys.wav", "vox.wav"];
/// The reference's file: a tone no track has.
pub const REFERENCE_MEDIA: &str = "reference.wav";

/// A repeatable noise.
fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
}

fn write(path: &Path, channels: u16, sample: impl Fn(u32, u16) -> f32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("the folder takes a file");
    for n in 0..RATE * 5 {
        for channel in 0..channels {
            writer.write_sample(sample(n, channel)).expect("the file takes a sample");
        }
    }
    writer.finalize().expect("the file closes");
}

/// The song's media, 5 seconds each, written into `folder`.
pub fn write_media(folder: &Path) {
    let tau = std::f32::consts::TAU;
    let rate = RATE as f32;
    let hits: Vec<f32> = {
        let mut seed = 7;
        (0..RATE * 5).map(|_| noise(&mut seed)).collect()
    };
    write(&folder.join("drums.wav"), 2, |n, channel| {
        let t = (n % (RATE / 2)) as f32 / rate; // a hit every half second
        hits[n as usize] * (-t * 30.0).exp() * if channel == 0 { 0.5 } else { 0.4 }
    });
    write(&folder.join("bass.wav"), 1, |n, _| (n as f32 * 55.0 * tau / rate).sin() * 0.5);
    write(&folder.join("keys.wav"), 2, |n, channel| {
        let t = n as f32 / rate;
        let notes = if channel == 0 { [261.6, 329.6] } else { [392.0, 523.3] };
        notes.iter().map(|hz| (t * hz * tau).sin() * 0.15).sum()
    });
    write(&folder.join("vox.wav"), 1, |n, _| {
        let t = n as f32 / rate;
        (t * 440.0 * tau + (t * 5.0 * tau).sin() * 2.0).sin() * 0.3
    });
    write(&folder.join(REFERENCE_MEDIA), 2, |n, _| {
        (n as f32 * 700.0 * tau / rate).sin() * 0.25
    });
}

fn add_track(track: Track) -> ProjectAction {
    TrackAction::AddTrack { track }.into()
}

fn add_item(item: item::Item) -> ProjectAction {
    ItemAction::AddItem { item }.into()
}

fn strip(track: TrackId) -> StripId {
    StripId::Track(track)
}

/// The base song's actions, on an empty project.
#[must_use]
pub fn session() -> Vec<ProjectAction> {
    let item = |id, track, file: &str, position, length| AudioItem::new(file).item(ItemId(id), track, position, length);
    let mut keys = item(3, KEYS, "keys.wav", 1.0, 2.5);
    keys.offset = 0.25;
    keys.fade_in = Fade::linear(0.1);
    keys.fade_out = Fade::linear(0.2);
    let mut send = Send::new(
        SendId(1),
        KEYS,
        Destination::Track {
            track: BUS,
            channels: Channels::STEREO,
        },
    );
    send.gain = 0.5;
    let volume = |track, gain| MixerAction::SetVolume { id: strip(track), gain }.into();
    let pan = |track, pan| MixerAction::SetPan { id: strip(track), pan }.into();
    vec![
        add_track(Track::new(DRUMS, "Drums")),
        add_track(Track::new(BASS, "Bass")),
        add_track(Track::new(KEYS, "Keys")),
        add_track(Track::new(VOX, "Vox")),
        add_track(Track::new(BUS, "Bus")),
        add_item(item(1, DRUMS, "drums.wav", 0.0, 4.0)),
        add_item(item(2, BASS, "bass.wav", 0.5, 3.0)),
        add_item(keys),
        add_item(item(4, VOX, "vox.wav", 0.0, 4.0)),
        volume(BASS, 0.5),
        pan(BASS, -0.4),
        pan(KEYS, 0.3),
        MixerAction::SetMute {
            id: strip(VOX),
            muted: true,
        }
        .into(),
        volume(BUS, 0.8),
        RoutingAction::AddSend { send }.into(),
    ]
}

/// One thing a song can have beside the base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// The drums and the bass in a folder track with a volume and a pan.
    Folder,
    /// A `Reference` track, muted.
    Reference,
    /// 90 bpm, then 150 from second 2; the master and a track with it.
    Tempo,
    /// Volume, pan and mute envelopes on tracks, a send's, the master's.
    Automation,
    /// A track's trim, and an envelope on it.
    Trim,
    /// A VCA over the bass and the keys, its fader ridden.
    Vca,
    /// An item played slower at its pitch, and one shifted in pitch.
    Stretch,
    /// Our EQ, compressor, saturation, gate and limiter.
    Tone,
    /// Our de-esser, transient shaper, pitch shifter and unison.
    Voice,
    /// Compressor, EQ and de-esser ducked by the drums: sends into channels
    /// 3 and 4 of their tracks.
    Sidechain,
    /// Notes on our synth and on the guide's own voices.
    Instruments,
    /// Our reverb and modulation.
    Space,
    /// Our delay in note values, at the song's own tempo.
    SyncedDelay,
}

impl Part {
    pub const ALL: [Part; 13] = [
        Part::Folder,
        Part::Reference,
        Part::Tempo,
        Part::Automation,
        Part::Trim,
        Part::Vca,
        Part::Stretch,
        Part::Tone,
        Part::Voice,
        Part::Sidechain,
        Part::Instruments,
        Part::Space,
        Part::SyncedDelay,
    ];

    /// Its actions, on the base ([`session`]).
    #[must_use]
    pub fn actions(self) -> Vec<ProjectAction> {
        match self {
            Part::Folder => vec![
                add_track(Track::new(FOLDER, "Rhythm")),
                TrackAction::MoveTrack {
                    id: FOLDER,
                    to: 0,
                    parent: None,
                }
                .into(),
                TrackAction::MoveTrack {
                    id: DRUMS,
                    to: 1,
                    parent: Some(FOLDER),
                }
                .into(),
                TrackAction::MoveTrack {
                    id: BASS,
                    to: 2,
                    parent: Some(FOLDER),
                }
                .into(),
                MixerAction::SetVolume {
                    id: strip(FOLDER),
                    gain: 0.6,
                }
                .into(),
                MixerAction::SetPan {
                    id: strip(FOLDER),
                    pan: 0.25,
                }
                .into(),
            ],
            Part::Reference => vec![
                add_track(Track::new(REFERENCE, "Reference")),
                add_item(AudioItem::new(REFERENCE_MEDIA).item(ItemId(6), REFERENCE, 0.0, 4.0)),
                MixerAction::SetMute {
                    id: strip(REFERENCE),
                    muted: true,
                }
                .into(),
            ],
            Part::Tempo => vec![
                TempoAction::SetSongTempo { bpm: 90.0 }.into(),
                TempoAction::SetTempoAt { at: 2.0, bpm: 150.0 }.into(),
            ],
            Part::Automation => vec![
                envelope(1, Target::Volume(BASS), &[(0.0, 1.0), (1.5, 0.2), (3.0, 0.9)]),
                envelope(2, Target::Pan(DRUMS), &[(0.0, -0.8), (4.0, 0.8)]),
                envelope(3, Target::Mute(KEYS), &[(0.0, 0.0), (2.0, 1.0), (2.5, 0.0)]),
                envelope(4, Target::SendVolume(SendId(1)), &[(1.0, 0.1), (3.0, 1.0)]),
                envelope(5, Target::MasterVolume, &[(0.0, 1.0), (3.5, 0.5)]),
                envelope(6, Target::VolumePreFx(DRUMS), &[(0.0, 0.5), (2.0, 1.0)]),
            ],
            Part::Trim => vec![
                MixerAction::SetTrim { id: BASS, db: -4.5 }.into(),
                AutomationAction::AddEnvelope {
                    envelope: with_points(
                        Envelope::new(
                            EnvelopeId(20),
                            parameters::Address::new(parameters::Holder::Track(KEYS.0), parameters::strip::TRIM_VOLUME),
                        ),
                        &[(0.0, 1.0), (3.0, 0.3)],
                    ),
                }
                .into(),
            ],
            Part::Vca => {
                let id = GroupId(1);
                let assign = |track, lead| GroupAction::AssignVca { id, track, lead }.into();
                vec![
                    add_track(Track::new(LEAD, "Band VCA")),
                    GroupAction::CreateGroup {
                        id,
                        name: "Band".into(),
                        linked: None,
                    }
                    .into(),
                    assign(LEAD, true),
                    assign(BASS, false),
                    assign(KEYS, false),
                    MixerAction::SetVolume {
                        id: strip(LEAD),
                        gain: 0.5,
                    }
                    .into(),
                    envelope(30, Target::Volume(LEAD), &[(0.0, 1.0), (3.0, 0.4)]),
                ]
            }
            Part::Stretch => {
                let mut slower = AudioItem::new("keys.wav").item(ItemId(40), KEYS, 0.0, 1.0);
                (slower.rate, slower.preserve_pitch) = (0.8, true);
                let mut higher = AudioItem::new("vox.wav").item(ItemId(41), DRUMS, 1.0, 2.0);
                higher.pitch = 3.0;
                vec![add_item(slower), add_item(higher)]
            }
            Part::Tone => vec![
                insert(
                    DRUMS,
                    50,
                    "eq",
                    &[
                        (eq::band_id(eq::id::BAND_ON, 0), 1.0),
                        (eq::band_id(eq::id::BAND_FREQ, 0), 400.0),
                        (eq::band_id(eq::id::BAND_GAIN, 0), -9.0),
                    ],
                ),
                insert(DRUMS, 51, "comp", &[("threshold".into(), -30.0), ("ratio".into(), 6.0)]),
                insert(BASS, 52, "saturation", &[]),
                insert(KEYS, 53, "gate", &[]),
                insert(BUS, 54, "limiter", &[]),
            ],
            Part::Voice => vec![
                insert(DRUMS, 80, "de-esser", &[("threshold".into(), -40.0)]),
                insert(DRUMS, 81, "transient", &[("attack".into(), 0.8)]),
                insert(KEYS, 82, "pitch", &[]),
                insert(BASS, 83, "unison", &[]),
            ],
            Part::Sidechain => {
                let key = |id, to| {
                    let channels = Channels { start: 2, count: 2 };
                    RoutingAction::AddSend {
                        send: Send::new(SendId(id), DRUMS, Destination::Track { track: to, channels }),
                    }
                    .into()
                };
                vec![
                    insert(BASS, 90, "comp", &[("threshold".into(), -40.0), ("ratio".into(), 10.0)]),
                    insert(KEYS, 91, "eq", &[]),
                    insert(BUS, 92, "de-esser", &[]),
                    key(90, BASS),
                    key(91, KEYS),
                    key(92, BUS),
                ]
            }
            Part::Instruments => {
                let mut notes = MidiItem::new();
                for (id, at, pitch) in [(1, 0, 60), (2, 1, 64), (3, 2, 67), (4, 3, 72)] {
                    notes
                        .notes
                        .insert(NoteId(id), Note::new(TICKS_PER_QUARTER * at, TICKS_PER_QUARTER, pitch, 100));
                }
                vec![
                    add_track(Track::new(SYNTH, "Synth")),
                    add_item(notes.item(ItemId(9), SYNTH, 0.5, 3.0)),
                    insert(SYNTH, 95, "synth", &[]),
                    add_track(Track::new(GUIDE, "Count")),
                    add_item(notes.item(ItemId(10), GUIDE, 0.0, 3.0)),
                    insert(GUIDE, 96, "guide", &[]),
                ]
            }
            Part::Space => vec![insert(DRUMS, 60, "reverb", &[]), insert(KEYS, 61, "modulation", &[])],
            Part::SyncedDelay => vec![
                TempoAction::SetSongTempo { bpm: 90.0 }.into(),
                insert(DRUMS, 70, "delay", &[(delay::id::TIME_SYNC.into(), 1.0)]),
            ],
        }
    }
}

fn with_points(mut envelope: Envelope, points: &[(f64, f64)]) -> Envelope {
    envelope.points = points.iter().map(|(at, value)| Point::new(*at, *value)).collect();
    envelope
}

fn envelope(id: u64, target: Target, points: &[(f64, f64)]) -> ProjectAction {
    AutomationAction::AddEnvelope {
        envelope: with_points(Envelope::new(EnvelopeId(id), target), points),
    }
    .into()
}

/// Our own effect `name` at the end of `track`'s chain, set to `values`.
fn insert(track: TrackId, id: u64, name: &str, values: &[(String, f64)]) -> ProjectAction {
    let mut block = signal::Block::signal(id.to_string(), name);
    block.params.extend(values.iter().cloned());
    ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(track),
        action: signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        },
    })
}

/// The base with `parts`, as a project.
#[must_use]
pub fn project(parts: &[Part]) -> ProjectState {
    let mut actions = session();
    actions.extend(parts.iter().flat_map(|part| part.actions()));
    ProjectState::default()
        .apply_all(&actions)
        .expect("the fixture's own actions are kept")
}

/// The song on disk in `folder`: its media, and [`project`] as the
/// `.session` named as the folder is. Where the session is.
pub fn write_song(folder: &Path, parts: &[Part]) -> PathBuf {
    write_media(folder);
    let name = folder.file_name().expect("a named folder").to_string_lossy();
    let session = folder.join(format!("{name}.session"));
    std::fs::write(&session, session_text::to_text(&project(parts))).expect("the folder takes the session");
    session
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_changes_the_song_and_comes_back_from_its_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let base = project(&[]);
        for part in Part::ALL {
            let song = project(&[part]);
            assert_ne!(song, base, "{part:?} changes the song");
            let text = std::fs::read_to_string(write_song(folder.path(), &[part])).expect("the session");
            let read = session_text::from_text(&text).unwrap_or_else(|why| panic!("{part:?} reads: {why}"));
            assert_eq!(read, song, "{part:?} is the same read back");
        }
        for file in MEDIA.iter().chain([&REFERENCE_MEDIA]) {
            assert!(folder.path().join(file).is_file(), "{file}");
        }
        // All of it at once is one song too.
        assert!(project(&Part::ALL).tracks.get(LEAD).is_some());
    }
}
