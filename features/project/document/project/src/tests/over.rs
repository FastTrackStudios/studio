//! A section's own level (`over.rs`): on a strip, refused where it can't be
//! heard or mustn't change, and gone along with the section.

use automation::{Envelope, EnvelopeTime, Mode, ModeOwner, Over, Span};
use marker::Marks;
use mixer::{MixerError, StripId};
use parameters::{Address, Holder};

use super::*;

const VERSE: MarkId = MarkId(1);
const CHORUS: MarkId = MarkId(2);
const BRIDGE: MarkId = MarkId(3);
const SONG: MarkId = MarkId(4);

const GUITAR: StripId = StripId::Track(TrackId(1));

/// Verse 0–8, Chorus 8–16 and Bridge 16–24 s, on a lane of their own under
/// a region over the whole song.
fn charted() -> ProjectState {
    let section = |id, start, end, name: &str| Region {
        lane: Some(2),
        ..Region::new(id, start, end, name)
    };
    ProjectState {
        marks: Marks::from_parts(
            [],
            [
                section(VERSE, 0.0, 8.0, "Verse"),
                section(CHORUS, 8.0, 16.0, "Chorus"),
                section(BRIDGE, 16.0, 24.0, "Bridge"),
                Region::new(SONG, 0.0, 24.0, "Song"),
            ],
            [],
        ),
        ..song()
    }
}

fn span(from: f64, to: f64) -> Span {
    Span { from, to }
}

fn set(project: &ProjectState, gain: f64, spans: &[Span]) -> ProjectState {
    let action = project.set_fader_over(GUITAR, Some(gain), spans);
    project.apply(&action.into()).expect("it is set")
}

/// Where the guitar has levels of its own, and what they are.
fn levels(project: &ProjectState) -> Vec<(f64, f64, f64)> {
    let near = |seconds: f64| (seconds * 1e6).round() / 1e6;
    let trim = Address::new(Holder::Track(1), parameters::strip::TRIM_VOLUME);
    let parts = project.parts_on(&trim);
    let held = parts.into_iter().flat_map(|parts| parts.held);
    held.map(|held| (near(held.from), near(held.to), held.value)).collect()
}

/// `project` with the section `id` put there, and what goes with it.
fn dragged(project: &ProjectState, id: MarkId, start: f64, end: f64) -> ProjectState {
    let change = MarkerAction::SetRegionBounds { id, start, end };
    let rides = project.rides_carried(core::slice::from_ref(&change));
    let actions: Vec<ProjectAction> = [change.into()].into_iter().chain(rides.map(ProjectAction::from)).collect();
    project.apply_all(&actions).expect("it is dragged")
}

#[test]
fn a_faders_level_over_a_section_leaves_the_fader_alone() {
    let before = charted();
    let after = set(&before, 1.5, &[span(8.0, 16.0)]);
    assert_eq!(after.mixer, before.mixer);
    assert_eq!(after.fader_over(GUITAR, span(8.0, 16.0)), Some(1.5));
    assert_eq!(after.fader_over(GUITAR, span(0.0, 8.0)), None);
    let back = after.apply(&after.set_fader_over(GUITAR, None, &[span(8.0, 16.0)]).into()).unwrap();
    assert_eq!(back, before);
    // The master has one too.
    let master = before.set_fader_over(StripId::MASTER, Some(0.5), &[span(0.0, 8.0)]);
    let after = before.apply(&master.into()).unwrap();
    assert_eq!(after.fader_over(StripId::MASTER, span(0.0, 8.0)), Some(0.5));
}

#[test]
fn a_locked_fader_keeps_every_sections_level() {
    let set_first = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    for project in [charted(), set_first] {
        let lock = MixerAction::SetVolumeLocked {
            id: GUITAR,
            locked: true,
            level: None,
        };
        let locked = project.apply(&lock.into()).unwrap();
        // One with a level under its lock is still built as it is.
        let built = ProjectState::default().apply_all(&locked.building_actions());
        assert_eq!(built.map(|built| built.automation), Ok(locked.automation.clone()));
        for gain in [Some(1.2), None] {
            let change = locked.set_fader_over(GUITAR, gain, &[span(8.0, 16.0)]);
            assert_eq!(locked.apply(&change.into()), Err(MixerError::Locked.into()), "{gain:?}");
        }
    }
}

#[test]
fn what_could_not_be_heard_or_is_somebody_elses_is_refused() {
    let project = charted();
    let chorus = [span(8.0, 16.0)];
    let off = AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TrackId(1)),
        mode: Mode::Off,
    };
    let off = project.apply(&off.into()).unwrap();
    assert_eq!(
        off.apply(&off.set_fader_over(GUITAR, Some(1.5), &chorus).into()),
        Err(ProjectRefusal::AutomationOff.into())
    );
    let nobody = project.set_fader_over(StripId::Track(TrackId(99)), Some(1.5), &chorus);
    assert!(matches!(
        project.apply(&nobody.into()),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { .. }))
    ));
    let trim = Address::new(Holder::Track(1), parameters::strip::TRIM_VOLUME);
    let by_hand = Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(4.0, 1.2)],
        ..Envelope::new(EnvelopeId(7), trim)
    };
    let ridden = project.apply(&AutomationAction::AddEnvelope { envelope: by_hand }.into()).unwrap();
    assert_eq!(
        ridden.apply(&ridden.set_fader_over(GUITAR, Some(1.5), &chorus).into()),
        Err(AutomationError::RiddenByHand { id: EnvelopeId(7) }.into())
    );
}

/// A ride somebody counts in beats is still in seconds what it was.
#[test]
fn a_ride_counted_in_beats_is_set_in_the_songs_seconds() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let id = project.automation.envelopes()[0].id;
    let beats = AutomationAction::SetEnvelopeTime {
        id,
        time: EnvelopeTime::Beats,
        tempo: project.tempo.clone(),
    };
    let beats = project.apply(&beats.into()).unwrap();
    let both = set(&beats, 0.5, &[span(16.0, 24.0)]);
    assert_eq!(both.automation.envelopes()[0].time, EnvelopeTime::Beats);
    assert_eq!(levels(&both), [(8.0, 16.0, 1.5), (16.0, 24.0, 0.5)]);
}

#[test]
fn a_section_dragged_by_an_edge_takes_its_level_along() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    assert_eq!(levels(&dragged(&project, CHORUS, 8.5, 16.0)), [(8.5, 16.0, 1.5)]);
    assert_eq!(levels(&dragged(&project, CHORUS, 8.0, 18.0)), [(8.0, 18.0, 1.5)]);
    // Its neighbours' edges at the same places are theirs, and so are the song's.
    assert_eq!(levels(&dragged(&project, VERSE, 0.0, 6.0)), [(8.0, 16.0, 1.5)]);
    assert_eq!(levels(&dragged(&project, BRIDGE, 18.0, 24.0)), [(8.0, 16.0, 1.5)]);
    let first = set(&charted(), 1.5, &[span(0.0, 8.0)]);
    assert_eq!(levels(&dragged(&first, SONG, 2.0, 24.0)), [(0.0, 8.0, 1.5)]);
    assert_eq!(levels(&dragged(&first, VERSE, 2.0, 8.0)), [(2.0, 8.0, 1.5)]);
}

/// An edge two sections share is dragged one section after the other.
#[test]
fn neighbours_with_levels_of_their_own_keep_them_as_their_edge_moves() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let project = set(&project, 0.5, &[span(16.0, 24.0)]);
    let later = dragged(&dragged(&project, CHORUS, 8.0, 17.0), BRIDGE, 17.0, 24.0);
    assert_eq!(levels(&later), [(8.0, 17.0, 1.5), (17.0, 24.0, 0.5)]);
    let earlier = dragged(&dragged(&project, CHORUS, 8.0, 15.0), BRIDGE, 15.0, 24.0);
    assert_eq!(levels(&earlier), [(8.0, 15.0, 1.5), (15.0, 24.0, 0.5)]);
}

#[test]
fn a_whole_section_moved_takes_its_level_along() {
    let project = set(&charted(), 1.5, &[span(16.0, 24.0)]);
    assert_eq!(levels(&dragged(&project, BRIDGE, 20.0, 28.0)), [(20.0, 28.0, 1.5)]);
    // Two that change places at once each take their own.
    let both = set(&project, 0.5, &[span(8.0, 16.0)]);
    let swap = [
        MarkerAction::SetRegionBounds {
            id: CHORUS,
            start: 16.0,
            end: 24.0,
        },
        MarkerAction::SetRegionBounds {
            id: BRIDGE,
            start: 8.0,
            end: 16.0,
        },
    ];
    let rides = both.rides_carried(&swap).expect("both have one");
    let actions: Vec<ProjectAction> = swap.into_iter().map(ProjectAction::from).chain([rides.into()]).collect();
    assert_eq!(levels(&both.apply_all(&actions).unwrap()), [(8.0, 16.0, 1.5), (16.0, 24.0, 0.5)]);
}

/// A song brought to what a file says has its regions and its rides from the
/// file: an edit to the marks moves nothing by itself.
#[test]
fn moving_a_region_by_itself_moves_no_ride() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let change = MarkerAction::SetRegionBounds {
        id: CHORUS,
        start: 9.0,
        end: 16.0,
    };
    let after = project.apply(&change.clone().into()).unwrap();
    assert_eq!(after.automation, project.automation);
    // And with nothing written there is nothing to carry.
    assert_eq!(charted().rides_carried(&[change]), None);
}

/// A ride by hand over the same places stays where its points are.
#[test]
fn a_ride_made_by_hand_stays_when_a_section_is_dragged() {
    let ours = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let by_hand = Envelope {
        authors: Default::default(),
        ..ours.automation.envelopes()[0].clone()
    };
    let project = charted()
        .apply(&AutomationAction::AddEnvelope { envelope: by_hand }.into())
        .unwrap();
    assert_eq!(dragged(&project, CHORUS, 9.0, 16.0).automation, project.automation);
}

#[test]
fn an_effects_own_value_over_a_section_is_refused_where_the_effect_is_gone() {
    let gone = Over::one(Address::new(Holder::Slot(99), "gain"), 0.5, span(8.0, 16.0), Some(0.7));
    assert!(matches!(
        charted().apply(&AutomationAction::SetOver { rides: vec![gone] }.into()),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { .. }))
    ));
}

#[test]
fn a_locked_or_bypassed_ride_moves_without_changing_its_switches() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let id = project.automation.envelopes()[0].id;
    let locked = MixerAction::SetVolumeLocked {
        id: GUITAR,
        locked: true,
        level: None,
    };
    let bypass = AutomationAction::SetEnvelopeBypassed { id, bypassed: true };
    let off = AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TrackId(1)),
        mode: Mode::Off,
    };
    for action in [ProjectAction::from(locked), bypass.into(), off.into()] {
        let before = project.apply(&action).unwrap();
        let after = dragged(&before, CHORUS, 9.0, 17.0);
        let ride = after.automation.get(id).unwrap();
        let parts = after.parts_of(ride).unwrap();
        assert_eq!(parts.held.len(), 1);
        assert_eq!(parts.over(span(9.0, 17.0)), Some(1.5));
        assert!((parts.held[0].from - 9.0).abs() < 1e-6);
        assert!((parts.held[0].to - 17.0).abs() < 1e-6);
        assert_eq!(after.mixer, before.mixer);
        assert_eq!(ride.bypassed, before.automation.get(id).unwrap().bypassed);
        assert_eq!(after.mode_for(&ride.target), before.mode_for(&ride.target));
    }
}

#[test]
fn removing_a_section_drops_only_its_own_level() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let both = set(&project, 0.5, &[span(16.0, 24.0)]);
    let remove = |song: &ProjectState| {
        let change = MarkerAction::RemoveRegion { id: CHORUS };
        let rides = song.rides_carried(core::slice::from_ref(&change)).unwrap();
        song.apply_all(&[change.into(), rides.into()]).unwrap()
    };
    assert_eq!(levels(&remove(&both)), [(16.0, 24.0, 0.5)]);
    assert!(remove(&project).automation.envelopes().is_empty());
}

#[test]
fn a_tempo_change_keeps_the_ride_at_the_sections_edges() {
    let project = set(&charted(), 1.5, &[span(8.0, 16.0)]);
    let beats = AutomationAction::SetEnvelopeTime {
        id: project.automation.envelopes()[0].id,
        time: EnvelopeTime::Beats,
        tempo: project.tempo.clone(),
    };
    for song in [project.apply(&beats.into()).unwrap(), project] {
        for timebase in [Timebase::Beats, Timebase::Time] {
            let slower = song
                .apply_all(&[
                    TimebaseAction::SetProjectTimebase { timebase }.into(),
                    TempoAction::SetSongTempo { bpm: 60.0 }.into(),
                ])
                .unwrap();
            let chorus = slower.marks.region(CHORUS).unwrap();
            let expected = if timebase == Timebase::Time { (8.0, 16.0) } else { (16.0, 32.0) };
            assert_eq!((chorus.start, chorus.end), expected);
            assert_eq!(levels(&slower), [(chorus.start, chorus.end, 1.5)]);
            assert_eq!(
                levels(&dragged(&slower, CHORUS, chorus.start, chorus.end + 1.0)),
                [(chorus.start, chorus.end + 1.0, 1.5)]
            );
        }
    }
}
