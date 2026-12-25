use alloc::vec;
use alloc::vec::Vec;

use automation::{Automation, Envelope, EnvelopeId};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackId};

use crate::{Compared, MOST_DB, MOST_UP_DB, ReferenceAction, Refused, after, faders, following, heard, matched, tracks};

const DRUMS: TrackId = TrackId(1);
const REFERENCES: TrackId = TrackId(2);
const ROUGH: TrackId = TrackId(3);
const OTHER: TrackId = TrackId(4);

/// Drums soloed and kept through solos, a muted `References` folder with a
/// rough mix in it, another track, and the master moved.
fn song() -> ProjectState {
    let tracks = [
        Track::new(DRUMS, "Drums"),
        Track::new(REFERENCES, "References"),
        Track {
            parent: Some(REFERENCES),
            ..Track::new(ROUGH, "Rough mix")
        },
        Track::new(OTHER, "Other mix"),
    ];
    let set: Vec<ProjectAction> = vec![
        MixerAction::SetSolo { id: DRUMS, soloed: true }.into(),
        MixerAction::SetSoloSafe { id: DRUMS, safe: true }.into(),
        MixerAction::SetMute {
            id: REFERENCES.into(),
            muted: true,
        }
        .into(),
        MixerAction::SetVolume {
            id: StripId::MASTER,
            gain: 0.25,
        }
        .into(),
        MixerAction::SetPan {
            id: StripId::MASTER,
            pan: 0.5,
        }
        .into(),
    ];
    let mut song = ProjectState::from_parts(tracks, []).apply_all(&set).expect("the song builds");
    let ride = |id, address| Envelope {
        armed: true,
        ..Envelope::new(EnvelopeId(id), address)
    };
    song.automation = Automation::from_envelopes([
        ride(1, automation::Target::MasterVolume),
        ride(2, automation::Target::Volume(ROUGH)),
    ]);
    song
}

fn on() -> Compared {
    Compared {
        on: true,
        db: -6.0,
        track: None,
    }
}

#[test]
fn the_reference_is_a_folder_named_so_and_all_in_it_or_the_track_chosen() {
    assert_eq!(tracks(&song(), None).into_iter().collect::<Vec<_>>(), [REFERENCES, ROUGH]);
    assert_eq!(tracks(&song(), Some(OTHER)).into_iter().collect::<Vec<_>>(), [OTHER]);
    assert_eq!(
        tracks(&song(), Some(REFERENCES)).into_iter().collect::<Vec<_>>(),
        [REFERENCES, ROUGH]
    );
}

#[test]
fn the_reference_is_heard_alone_past_the_master_at_its_level() {
    let now = heard(&song(), &on()).expect("a reference");
    let strip = |id| now.mixer.strip(id);
    assert!(strip(ROUGH).soloed && !strip(ROUGH).muted && !strip(REFERENCES).muted);
    assert!(
        !strip(DRUMS).soloed && !strip(DRUMS).solo_safe,
        "the mix is silent, what was kept through solos too"
    );
    assert!(
        (now.mixer.master.gain - 0.501_187).abs() < 1e-5 && now.mixer.master.pan == 0.0,
        "{:?}",
        now.mixer.master
    );
    let rides: Vec<EnvelopeId> = now.automation.envelopes().iter().map(|envelope| envelope.id).collect();
    assert_eq!(rides, [EnvelopeId(2)], "the reference's own ride stays, the master's doesn't play");
    assert_eq!(now.tracks, song().tracks, "no track comes or goes");
    assert_eq!(now.items, song().items);
}

#[test]
fn the_mix_is_heard_as_it_is() {
    assert_eq!(heard(&song(), &Compared { on: false, ..on() }), None);
    let without = ProjectState::from_parts([Track::new(DRUMS, "Drums")], []);
    assert_eq!(heard(&without, &on()), None);
}

#[test]
fn every_action_sets_what_it_says() {
    let song = song();
    let run = |compared, action| after(compared, &song, &action);
    let off = Compared { on: false, ..on() };
    assert_eq!(run(off, ReferenceAction::HearReference { reference: true }), Ok(on()));
    assert_eq!(run(on(), ReferenceAction::Swap), Ok(off));
    assert_eq!(run(on(), ReferenceAction::SetLevel { db: 3.0 }), Ok(Compared { db: 3.0, ..on() }));
    assert_eq!(
        run(on(), ReferenceAction::SetLevel { db: -90.0 }),
        Ok(Compared { db: -MOST_DB, ..on() })
    );
    let other = Compared {
        on: true,
        db: 0.0,
        track: Some(OTHER),
    };
    assert_eq!(
        run(on(), ReferenceAction::Choose { track: Some(OTHER) }),
        Ok(other),
        "another reference isn't at this one's level"
    );
    assert_eq!(run(on(), ReferenceAction::Choose { track: None }), Ok(on()), "the same one is");
    assert_eq!(
        run(
            on(),
            ReferenceAction::Match {
                from: None,
                to: None,
                mix_lufs: None
            }
        ),
        Ok(on())
    );
}

#[test]
fn the_reference_the_song_keeps_is_followed() {
    let keeps = |track| {
        song()
            .apply(&MixerAction::SetReference { track }.into())
            .expect("a track of the song")
    };
    let other = keeps(Some(OTHER));
    let compared = following(on(), &other);
    assert_eq!(
        compared,
        Compared {
            on: true,
            db: 0.0,
            track: Some(OTHER)
        }
    );
    let matched = Compared { db: 3.0, ..compared };
    assert_eq!(following(matched, &other), matched, "still the same one: its level stays");
    let gone = other
        .apply(&track::TrackAction::RemoveTrack { id: OTHER }.into())
        .expect("a track goes");
    assert_eq!(following(matched, &gone), Compared { db: 0.0, ..on() }, "the song's own again");
}

#[test]
fn what_cant_be_compared_is_refused() {
    let without = ProjectState::from_parts([Track::new(DRUMS, "Drums")], []);
    let off = Compared::default();
    assert_eq!(after(off, &without, &ReferenceAction::Swap), Err(Refused::NoReference));
    assert_eq!(
        after(off, &without, &ReferenceAction::HearReference { reference: false }),
        Ok(off),
        "the mix is always there"
    );
    assert_eq!(
        after(off, &song(), &ReferenceAction::Choose { track: Some(TrackId(9)) }),
        Err(Refused::NoSuchTrack { track: TrackId(9) })
    );
    assert_eq!(
        after(off, &song(), &ReferenceAction::SetLevel { db: f64::NAN }),
        Err(Refused::NotALevel)
    );
}

#[test]
fn a_reference_is_moved_to_the_mixs_loudness_and_silence_matches_nothing() {
    assert_eq!(matched(-14.0, -9.5), Ok(-4.5));
    assert_eq!(matched(-60.0, -9.0), Ok(-MOST_DB));
    assert_eq!(matched(-9.0, -60.0), Ok(MOST_UP_DB));
    assert!(
        mix_variants::db_to_gain(MOST_UP_DB) <= mixer::MAX_GAIN,
        "the master's fader takes it"
    );
    assert_eq!(
        matched(-14.0, -200.0),
        Err(Refused::Silent {
            what: "the reference".into()
        })
    );
    assert_eq!(matched(f64::NEG_INFINITY, -9.0), Err(Refused::Silent { what: "the mix".into() }));
}

/// Measured before its fader, a reference in a folder that's turned down is
/// heard as far down.
#[test]
fn a_references_faders_are_its_own_and_its_folders() {
    let turned = |id: TrackId, gain| ProjectAction::from(MixerAction::SetVolume { id: id.into(), gain });
    let song = song()
        .apply_all(&[turned(ROUGH, 0.5), turned(REFERENCES, 0.5)])
        .expect("two faders");
    assert_eq!(faders(&song, ROUGH), 0.25);
    assert_eq!(faders(&song, REFERENCES), 0.5);
}
