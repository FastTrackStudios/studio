//! A track's MIDI ports in the document: each inside the value that has its
//! device's number, so a pick is one fact, and a document from before them
//! still opens.

use mixer::{Input, MidiOutput, MidiPort, MixerAction, TrackPorts};
use track::{Track, TrackAction, TrackId};

use super::super::*;

const KEYS: TrackId = TrackId(1);

fn port(name: &str) -> MidiPort {
    MidiPort::new(format!("in:{name}"), name)
}

fn listens(device: u8, channel: Option<u8>, port: Option<MidiPort>) -> ProjectAction {
    MixerAction::SetInput {
        id: KEYS,
        input: Some(Input::Midi {
            device: Some(device),
            channel,
        }),
        port,
    }
    .into()
}

/// A document with one track, whose input is device 0, the Keystation.
fn song() -> LoroProject {
    let mut song = LoroProject::new(1);
    song.execute_all(&[
        TrackAction::AddTrack {
            track: Track::new(KEYS, "Keys"),
        }
        .into(),
        listens(0, None, Some(port("Keystation"))),
    ])
    .unwrap();
    song
}

/// Another person's copy of `song`.
fn copy_of(song: &LoroProject, peer: u64) -> LoroProject {
    let mut copy = LoroProject::new(peer);
    copy.import_all(&[song.missing_from(&copy.version())]).unwrap();
    copy
}

#[test]
fn a_track_s_ports_are_read_back_in_another_copy_and_undone_with_their_input() {
    let mut song = song();
    let output = MidiOutput {
        device: 1,
        channel: Some(2),
    };
    song.execute_all(&[MixerAction::SetMidiOutput {
        id: KEYS,
        output: Some(output),
        port: Some(port("Synth")),
    }
    .into()])
        .unwrap();
    let there = copy_of(&song, 2);
    let kept = TrackPorts {
        input: Some(port("Keystation")),
        output: Some(port("Synth")),
    };
    assert_eq!(there.state().mixer.ports(KEYS), &kept);
    assert_eq!(there.state(), song.state());
    assert_eq!(there.state().mixer.strip(KEYS).midi_output, Some(output), "the number beside it");
    song.execute_all(&[listens(1, None, Some(port("Launchpad")))]).unwrap();
    song.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).unwrap();
    assert_eq!(song.state().mixer.ports(KEYS), &kept);
}

/// A session saved before ports were kept, and an older Studio in the same
/// session: each writes the number alone, whole, so what it leaves is the
/// number alone, never beside the port of the pick before it.
#[test]
fn a_number_written_alone_is_a_number_alone() {
    let song = song();
    let track = song
        .doc
        .get_map(TRACKS)
        .get("1")
        .and_then(|value| value.into_container().ok()?.into_map().ok())
        .expect("the track's record");
    track
        .insert("input", to_loro(&serde_json::json!({"midi": {"device": 3, "channel": null}})))
        .unwrap();
    song.doc.commit();
    let read = view(&song.doc);
    assert_eq!(
        read.mixer.strip(KEYS).input,
        Some(Input::Midi {
            device: Some(3),
            channel: None
        })
    );
    assert_eq!(read.mixer.ports(KEYS), &TrackPorts::default());
}

/// Two people at once, one picking another keyboard and one only a channel:
/// one of the two picks, whole.
#[test]
fn picks_made_at_once_never_mix_one_s_number_with_the_other_s_port() {
    let song = song();
    let (mut ours, mut theirs) = (copy_of(&song, 7), copy_of(&song, 8));
    let picked = ours.execute_all(&[listens(1, None, Some(port("Launchpad")))]).unwrap();
    let narrowed = theirs.execute_all(&[listens(0, Some(10), Some(port("Keystation")))]).unwrap();
    ours.receive(&[narrowed]).unwrap();
    theirs.receive(&[picked]).unwrap();
    assert_eq!(ours.state(), theirs.state(), "the same in both");
    let (state, launchpad) = (ours.state(), port("Launchpad"));
    let whole = match state.mixer.strip(KEYS).input {
        Some(Input::Midi {
            device: Some(1),
            channel: None,
        }) => launchpad,
        Some(Input::Midi {
            device: Some(0),
            channel: Some(10),
        }) => port("Keystation"),
        other => panic!("neither pick: {other:?}"),
    };
    assert_eq!(state.mixer.ports(KEYS).input, Some(whole));
}
