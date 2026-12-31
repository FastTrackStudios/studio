//! A section's own level (`over.rs`): on a strip, refused where it can't be
//! heard or mustn't change, and gone along with the section.

use automation::{Envelope, EnvelopeTime, Mode, ModeOwner, Over, Span};
use marker::Marks;
use mix_snapshot::SnapshotId;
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

// ── by section ─────────────────────────────────────────────────────────

fn by_section(values: &[(&str, f64)]) -> automation::BySection {
    let value = |(section, value): &(&str, f64)| automation::by_section::SectionValue {
        section: (*section).into(),
        value: *value,
    };
    automation::BySection {
        address: Address::new(Holder::Track(1), parameters::strip::TRIM_VOLUME),
        values: values.iter().map(value).collect(),
        rest: 1.0,
        as_items: false,
        heard: Vec::new(),
    }
}

fn automate(project: &ProjectState, by_section: automation::BySection) -> Result<ProjectState, ProjectError> {
    project.apply(&AutomationAction::AutomateBySection { by_section }.into())
}

/// Two choruses, one of them loud and sung.
fn two_choruses() -> ProjectState {
    let mut project = charted();
    let rename = |id, name: &str| MarkerAction::RenameRegion { id, name: name.into() };
    for action in [rename(VERSE, "CH 1"), rename(CHORUS, "VS 1"), rename(BRIDGE, "CH 2")] {
        project = project.apply(&action.into()).unwrap();
    }
    project
}

#[test]
fn vocals_up_two_db_in_every_chorus_writes_ramped_steps_at_each_chorus() {
    let up = 10f64.powf(2.0 / 20.0);
    let project = automate(&two_choruses(), by_section(&[("ch", up)])).unwrap();
    assert_eq!(levels(&project), [(0.0, 8.0, up), (16.0, 24.0, up)]);
    let ride = &project.automation.envelopes()[0];
    assert!(ride.identified().all(|(id, _)| ride.author_of(id) == automation::Author::Sections));
    // Asked again it replaces what it wrote, and nothing is left behind.
    let less = automate(&project, by_section(&[("CH 2", 0.5)])).unwrap();
    assert_eq!(levels(&less), [(16.0, 24.0, 0.5)]);
}

#[test]
fn a_section_is_picked_by_how_it_sounds_once_it_is_measured() {
    let project = two_choruses();
    let mut by = by_section(&[("loud vocal", 0.8)]);
    let not_measured = automation::by_section::SectionHeard {
        region: VERSE.0,
        level_db: -30.0,
        sung: 0.0,
    };
    by.heard = vec![not_measured];
    assert!(matches!(
        automate(&project, by.clone()),
        Err(ProjectError::Automation(AutomationError::SectionsNotMeasured { .. }))
    ));
    let heard = |region: MarkId, level_db, sung| automation::by_section::SectionHeard {
        region: region.0,
        level_db,
        sung,
    };
    by.heard = vec![heard(VERSE, -30.0, 0.0), heard(CHORUS, -20.0, 0.9), heard(BRIDGE, -10.0, 0.6)];
    assert_eq!(levels(&automate(&project, by.clone()).unwrap()), [(16.0, 24.0, 0.8)]);
    by.values[0].section = "quiet vocal instrumental".into();
    assert!(matches!(
        automate(&project, by),
        Err(ProjectError::Automation(AutomationError::NothingPicked { .. }))
    ));
    assert!(matches!(
        automate(&project, by_section(&[("solo", 0.8)])),
        Err(ProjectError::Automation(AutomationError::NoSuchSection { .. }))
    ));
}

#[test]
fn as_items_makes_one_pool_per_section_kind() {
    let mut by = by_section(&[("ch", 1.2), ("vs", 0.8)]);
    by.as_items = true;
    let project = automate(&two_choruses(), by.clone()).unwrap();
    let (items, ride) = (&project.automation_items, &project.automation.envelopes()[0]);
    assert_eq!(items.pools().len(), 2);
    let pools: Vec<_> = items.on(ride.id).map(|item| (item.at, item.pool)).collect();
    assert_eq!(pools.len(), 3);
    assert_eq!(
        pools.iter().filter(|(_, pool)| *pool == pools[0].1).count(),
        2,
        "both choruses are one"
    );
    let played = automation::flatten_in_seconds(ride, items, &project.tempo);
    let at = |t| curve::value_at(&played, t).unwrap();
    assert_eq!([at(4.0), at(12.0), at(20.0)], [1.2, 0.8, 1.2]);
    // Its items are there: changed in their pools, or cleared first.
    assert!(matches!(
        automate(&project, by),
        Err(ProjectError::Automation(AutomationError::RiddenByHand { .. }))
    ));
}

#[test]
fn a_placed_snapshot_leaves_an_authored_envelope_alone() {
    let mut project = charted();
    let take = SnapshotAction::TakeSnapshot {
        id: SnapshotId(1),
        name: "Low".into(),
        scope: None,
        only: None,
        parent: None,
    };
    project = project.apply(&take.into()).unwrap();
    let up = MixerAction::SetVolume { id: GUITAR, gain: 0.25 };
    let place = |at| SnapshotAction::PlaceSnapshot {
        id: SnapshotId(1),
        at,
        glide: 1.0,
    };
    project = project.apply(&up.into()).unwrap().apply(&place(10.0).into()).unwrap();
    let volume = Address::from(automation::Target::Volume(TrackId(1)));
    let was = charted().mixer.strip(TrackId(1)).gain;
    let ride = project.placed_ride(&volume).expect("it goes there");
    assert_eq!((ride[0].value, ride[1].value), (0.25, was));
    // Opened up before it, it goes along; its part cut out, it goes.
    let later = project.placed_snapshots_at(|at| Some(at + 2.0));
    let later: Vec<ProjectAction> = later.into_iter().map(Into::into).collect();
    assert_eq!(project.apply_all(&later).unwrap().snapshots.placed()[0].0.at, 12.0);
    assert_eq!(
        project.placed_snapshots_at(|_| None),
        [SnapshotAction::RemovePlacedSnapshot { at: 10.0 }]
    );

    let mut ride = Envelope::new(automation::EnvelopeId(1), volume.clone());
    ride.points = vec![curve::Point::new(0.0, 0.7)];
    let drawn = project.apply(&AutomationAction::AddEnvelope { envelope: ride }.into()).unwrap();
    assert_eq!(drawn.placed_ride(&volume), None);
}

/// A ride of its own on the guitar's volume and pan, and a snapshot of it
/// louder and hard left.
fn ridden_and_kept(mode: Mode) -> ProjectState {
    let ride = |id, target: automation::Target, value| AutomationAction::AddEnvelope {
        envelope: Envelope {
            points: vec![curve::Point::new(0.0, value)],
            ..Envelope::new(automation::EnvelopeId(id), target)
        },
    };
    let rides = [
        ride(1, automation::Target::Volume(TrackId(1)), 0.5),
        ride(2, automation::Target::Pan(TrackId(1)), 0.25),
    ];
    let keep = SnapshotAction::TakeSnapshot {
        id: SnapshotId(1),
        name: "Loud".into(),
        scope: None,
        only: Some([mix_snapshot::Category::Volume, mix_snapshot::Category::Pan].into()),
        parent: None,
    };
    let mode = AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TrackId(1)),
        mode,
    };
    let mut steps: Vec<ProjectAction> = vec![
        MixerAction::SetVolume { id: GUITAR, gain: 0.8 }.into(),
        MixerAction::SetPan { id: GUITAR, pan: -0.5 }.into(),
        keep.into(),
        MixerAction::SetVolume { id: GUITAR, gain: 0.4 }.into(),
        MixerAction::SetPan { id: GUITAR, pan: 0.1 }.into(),
        mode.into(),
    ];
    steps.extend(rides.map(Into::into));
    charted().apply_all(&steps).expect("allowed")
}

fn recall_loud() -> ProjectAction {
    let recall = SnapshotAction::RecallSnapshot {
        id: SnapshotId(1),
        scope: None,
        only: None,
    };
    recall.into()
}

fn write_loud() -> ProjectAction {
    let write = SnapshotAction::WriteSnapshot {
        id: SnapshotId(1),
        from: 4.0,
        to: 6.0,
        scope: None,
        only: None,
    };
    write.into()
}

fn ride_at(song: &ProjectState, id: u64, at: f64) -> f64 {
    let value = song.automation.get(automation::EnvelopeId(id)).unwrap().value_at(at).unwrap();
    (value * 1e9).round() / 1e9
}

/// The four ways a recall meets an automated control: it trims it, its
/// envelope is heard over it, it's safe, or it's written into the envelope.
#[test]
fn a_recall_trims_reads_over_leaves_or_writes_what_is_automated() {
    let pan = Address::from(automation::Target::Pan(TrackId(1)));
    let trimmed = ridden_and_kept(Mode::TrimRead);
    assert_eq!(trimmed.heard_over(SnapshotId(1), None, None), []);
    let back = trimmed.apply(&recall_loud()).unwrap();
    assert_eq!((back.mixer.strip(TrackId(1)).gain, back.mixer.strip(TrackId(1)).pan), (0.8, -0.5));
    assert_eq!(back.automation, trimmed.automation, "the envelopes stay, trimmed");

    let read = ridden_and_kept(Mode::Read);
    assert_eq!(read.heard_over(SnapshotId(1), None, None), std::slice::from_ref(&pan));
    assert_eq!(read.apply(&recall_loud()).unwrap().automation, read.automation);
    let volume = [mix_snapshot::Category::Volume].into();
    assert_eq!(read.heard_over(SnapshotId(1), None, Some(&volume)), []);

    // Written: what is heard from 4 to 6 is the snapshot's, over the
    // strip's own level, and the curve around it stays.
    let written = read.apply(&write_loud()).unwrap();
    assert_eq!([3.9, 4.0, 5.9, 6.0].map(|at| ride_at(&written, 1, at)), [0.5, 2.0, 2.0, 0.5]);
    assert_eq!([3.9, 4.0, 5.9, 6.0].map(|at| ride_at(&written, 2, at)), [0.25, -0.5, -0.5, 0.25]);
    assert_eq!(written.mixer, read.mixer);
    let trims = trimmed.apply(&write_loud()).unwrap();
    assert_eq!(ride_at(&trims, 2, 5.0), -0.6, "with the strip's own pan of 0.1");

    let safe = SnapshotAction::SetRecallSafe {
        strips: [GUITAR].into(),
        only: [mix_snapshot::Category::Pan].into(),
    };
    let safe = read.apply(&safe.into()).unwrap();
    assert_eq!(safe.heard_over(SnapshotId(1), None, None), []);
    let back = safe.apply(&recall_loud()).unwrap();
    assert_eq!((back.mixer.strip(TrackId(1)).gain, back.mixer.strip(TrackId(1)).pan), (0.8, 0.1));
    assert_eq!(back.at_snapshot(), Some((SnapshotId(1), true)), "it's there, but for what's safe");
    let written = safe.apply(&write_loud()).unwrap();
    assert_eq!((ride_at(&written, 1, 5.0), ride_at(&written, 2, 5.0)), (2.0, 0.25));
    assert_eq!(safe.apply_all(&safe.clearing_actions()), Ok(ProjectState::default()));

    let backwards = SnapshotAction::WriteSnapshot {
        id: SnapshotId(1),
        from: 6.0,
        to: 4.0,
        scope: None,
        only: None,
    };
    assert!(read.apply(&backwards.into()).is_err());
}

#[test]
fn a_safe_ride_is_not_put_back_and_a_safe_fader_not_moved_by_a_placed_snapshot() {
    let song = ridden_and_kept(Mode::TrimRead);
    let keep = SnapshotAction::TakeSnapshot {
        id: SnapshotId(2),
        name: "With rides".into(),
        scope: None,
        only: None,
        parent: None,
    };
    let ride = AutomationAction::WritePoints {
        id: automation::EnvelopeId(1),
        points: vec![curve::Point::new(0.0, 0.9)],
    };
    let safe = SnapshotAction::SetRecallSafe {
        strips: [GUITAR].into(),
        only: [mix_snapshot::Category::Automation].into(),
    };
    let back = SnapshotAction::RecallSnapshot {
        id: SnapshotId(2),
        scope: None,
        only: None,
    };
    let song = song.apply_all(&[keep.into(), ride.into()]).unwrap();
    let recalled = |song: &ProjectState| song.apply(&back.clone().into()).unwrap();
    assert_eq!(ride_at(&recalled(&song), 1, 1.0), 0.5);
    let song = song.apply(&safe.into()).unwrap();
    let kept = recalled(&song);
    assert_eq!(ride_at(&kept, 1, 1.0), 0.9);
    assert_eq!(kept.at_snapshot(), Some((SnapshotId(2), true)));

    let place = SnapshotAction::PlaceSnapshot {
        id: SnapshotId(1),
        at: 10.0,
        glide: 1.0,
    };
    let volume = Address::from(automation::Target::Volume(TrackId(1)));
    let off = AutomationAction::SetEnvelopeBypassed {
        id: automation::EnvelopeId(1),
        bypassed: true,
    };
    let placed = song.apply(&place.into()).unwrap();
    assert!(placed.rides_over_a_placed(&volume) && placed.placed_ride(&volume).is_none());
    let placed = placed.apply(&off.into()).unwrap();
    assert!(!placed.rides_over_a_placed(&volume) && placed.placed_ride(&volume).is_some());
    let safe = SnapshotAction::SetRecallSafe {
        strips: [GUITAR].into(),
        only: [mix_snapshot::Category::Volume].into(),
    };
    assert_eq!(placed.apply(&safe.into()).unwrap().placed_ride(&volume), None);

    // For a format with no snapshots: the same, as an envelope.
    let written = placed.placed_as_rides().expect("one is placed");
    assert!(written.snapshots.placed().is_empty());
    let level = |at| ride_at(&written, 1, at) * written.mixer.strip(TrackId(1)).gain;
    assert_eq!([level(9.0), level(11.0), level(20.0)], [0.4, 0.8, 0.8]);
    assert_eq!(song.placed_as_rides(), None);
}
