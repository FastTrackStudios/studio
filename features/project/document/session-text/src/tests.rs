use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
use curve::{Point, Shape};
use effect_chains::old::{ChainSlots, EffectId, FxAction, Slot};
use effect_chains::{BlockId, Owner as Chain, ParamValue};
use item::{Fade, Item, ItemAction, ItemId, KindValue};
use marker::{MarkId, Marker, MarkerAction, Marks, Region};
use mixer::{Input, MidiPort, MixerAction, Monitoring, Strip, StripId, TrackPorts};
use project::{Parts, ProjectAction, ProjectState, TrackEntry};
use proptest::prelude::*;
use routing::{Channels, Destination, MidiRoute, RoutingAction, Send, SendId, Tap};
use tempo_map::{TempoAction, TempoPoint, TempoShape, TimeSignature};
use track::{Track, TrackAction, TrackId};

use crate::{Problem, TextError, from_text, import, to_text};

/// A song with one of everything the contracts hold.
fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(2), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), KindValue::Text("media/kick 01.wav".into()));
    kick.data.insert("gain".into(), KindValue::Number(0.5));
    kick.data.insert("loop".into(), KindValue::Flag(true));
    kick.data.insert("note".into(), KindValue::Text("12".into()));
    let base = ProjectState::from_parts(
        [
            Track::new(TrackId(1), "Drums"),
            Track::new(TrackId(2), "Kick \"In\""),
            Track::new(TrackId(3), "Bass"),
        ],
        [kick],
    );
    let actions: Vec<ProjectAction> = vec![
        TrackAction::MoveTrack {
            id: TrackId(2),
            to: 1,
            parent: Some(TrackId(1)),
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 0.25,
            fade_out: 0.125,
        }
        .into(),
        ItemAction::SetRate { id: ItemId(10), rate: 2.0 }.into(),
        TempoAction::SetSongTempo { bpm: 96.5 }.into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint {
                signature: Some(TimeSignature::new(6, 8)),
                shape: TempoShape::Linear,
                tension: 0.25,
                ..TempoPoint::new(8.0, 120.0)
            },
        }
        .into(),
        MarkerAction::AddMarker {
            marker: Marker {
                color: Some(0x1ff8800),
                lane: Some(1),
                number: Some(3),
                ..Marker::new(MarkId(1), 0.5, "=START")
            },
        }
        .into(),
        MarkerAction::AddRegion {
            region: Region::new(MarkId(2), 1.0, 9.0, "Verse 1"),
        }
        .into(),
        MarkerAction::NameRulerLane {
            lane: 1,
            name: "Sections".into(),
        }
        .into(),
        RoutingAction::AddSend {
            send: Send {
                gain: 0.5,
                pan: 0.25,
                tap: Tap::PreFx,
                midi: Some(MidiRoute {
                    from_channel: Some(1),
                    to_channel: None,
                }),
                ..Send::to_track(SendId(1), TrackId(1), TrackId(3))
            },
        }
        .into(),
        RoutingAction::AddSend {
            send: Send {
                to: Destination::Hardware {
                    outputs: Channels { start: 2, count: 2 },
                },
                audio: None,
                muted: true,
                ..Send::to_track(SendId(2), TrackId(3), TrackId(1))
            },
        }
        .into(),
        RoutingAction::SetParentSend {
            track: TrackId(3),
            on: false,
        }
        .into(),
        MixerAction::SetVolume {
            id: TrackId(3).into(),
            gain: 0.25,
        }
        .into(),
        MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain: 0.7,
        }
        .into(),
        MixerAction::SetPan {
            id: TrackId(1).into(),
            pan: -0.5,
        }
        .into(),
        MixerAction::SetSolo {
            id: TrackId(1),
            soloed: true,
        }
        .into(),
        MixerAction::SetMonitoring {
            id: TrackId(3),
            monitoring: Monitoring::Auto,
        }
        .into(),
        MixerAction::SetInput {
            id: TrackId(3),
            input: Some(Input::Midi {
                device: Some(2),
                channel: None,
            }),
            port: Some(MidiPort::new("in:Keystation 61", "Keystation 61")),
        }
        .into(),
        MixerAction::SetInput {
            id: TrackId(1),
            input: Some(Input::Audio { channel: 4 }),
            port: None,
        }
        .into(),
        MixerAction::SetMidiOutput {
            id: TrackId(3),
            output: Some(mixer::MidiOutput {
                device: 1,
                channel: Some(10),
            }),
            port: Some(MidiPort::new("out:\"Big\" Synth", "\"Big\" Synth")),
        }
        .into(),
        MixerAction::SetMute {
            id: StripId::MASTER,
            muted: true,
        }
        .into(),
        FxAction::AddEffect {
            chain: Chain::Track(TrackId(1)),
            slot: Slot {
                state: Some("AAEC\"line\nbreak\"==".into()),
                wet: 0.5,
                ..Slot::new(BlockId(1), EffectId::new("clap:fts.eq"), "EQ")
            },
            at: None,
        }
        .into(),
        FxAction::AddEffect {
            chain: Chain::Item(ItemId(10)),
            slot: Slot::new(BlockId(2), EffectId::new("vst3:Comp"), ""),
            at: None,
        }
        .into(),
        FxAction::AddEffect {
            chain: Chain::Master,
            slot: Slot::new(BlockId(3), EffectId::new("clap:fts.limit"), "Limit"),
            at: None,
        }
        .into(),
        FxAction::SetParameter {
            id: BlockId(1),
            index: 3,
            value: 0.75,
        }
        .into(),
        FxAction::SetEffectEnabled {
            id: BlockId(3),
            enabled: false,
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope {
                visible: true,
                height: Some(40),
                points: vec![
                    Point::new(0.0, 0.5),
                    Point {
                        shape: Shape::Bezier,
                        tension: -0.5,
                        ..Point::new(2.0, 1.0)
                    },
                ],
                ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
            },
        }
        .into(),
        AutomationAction::SetTrackMode {
            owner: automation::ModeOwner::Track(TrackId(1)),
            mode: Mode::Latch,
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(
                EnvelopeId(2),
                Target::Parameter {
                    slot: BlockId(1),
                    index: 3,
                },
            ),
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(
                EnvelopeId(3),
                Target::Other {
                    track: TrackId(3),
                    name: "Trim Volume".into(),
                },
            ),
        }
        .into(),
    ];
    let mut song = base.apply_all(&actions).expect("every action in the song is allowed");
    song = song.apply_all(&comping_actions()).expect("the comping is allowed");
    song = song
        .apply_all(&[
            recording::RecordingAction::SetRecordMode {
                mode: recording::RecordMode::Punch { start: 4.0, end: 8.5 },
            }
            .into(),
            recording::RecordingAction::SetPreRoll { measures: 2.0 }.into(),
            recording::RecordingAction::SetPreRollOn { on: true }.into(),
            recording::RecordingAction::SetCountIn { on: true }.into(),
            recording::RecordingAction::SetRecordOffset { frames: -64 }.into(),
        ])
        .expect("the recording settings are allowed");
    song = song
        .apply_all(&[
            MixerAction::SetWidth {
                id: TrackId(1).into(),
                width: 0.5,
            }
            .into(),
            MixerAction::SetColor {
                id: TrackId(3),
                color: Some(0x33_66_99),
            }
            .into(),
            MixerAction::SetIcon {
                id: TrackId(3),
                icon: Some("bass.png".into()),
            }
            .into(),
            MixerAction::SetShownInMixer {
                id: TrackId(3),
                shown: false,
            }
            .into(),
            MixerAction::SetShownInArrangement {
                id: TrackId(3),
                shown: false,
            }
            .into(),
            MixerAction::SetDefaultPanning {
                mode: mixer::PanMode::StereoPan,
                law: 0.5,
            }
            .into(),
            MixerAction::SetReference { track: Some(TrackId(2)) }.into(),
            group::GroupAction::CreateGroup {
                id: group::GroupId(1),
                name: "Rhythm".into(),
                linked: None,
            }
            .into(),
            group::GroupAction::AddMember {
                id: group::GroupId(1),
                track: TrackId(1),
                role: group::Role::Lead,
            }
            .into(),
            group::GroupAction::AddMember {
                id: group::GroupId(1),
                track: TrackId(3),
                role: group::Role::Follow,
            }
            .into(),
            mix_snapshot::SnapshotAction::TakeSnapshot {
                id: mix_snapshot::SnapshotId(1),
                name: "Verse".into(),
                scope: Some([TrackId(3)].into()),
                only: Some([mix_snapshot::Category::Volume, mix_snapshot::Category::Pan].into()),
                parent: None,
            }
            .into(),
        ])
        .expect("the mixing is allowed");
    let mut kit = editing::EditGroup::new(editing::EditGroupId(1), "Kit", editing::Preset::plain());
    kit.tracks = vec![editing::GroupTrack::new(TrackId(2), [editing::ClassLabel::new("Kick")])];
    kit.events = vec![editing::Event::new(
        editing::EventId::new("k1"),
        editing::ClassLabel::new("Kick"),
        1.5,
    )];
    kit.zones = vec![editing::Zone {
        id: editing::ZoneId(1),
        start: 4.0,
        end: 6.0,
        kind: editing::ZoneKind::Fill,
        origin: editing::ZoneOrigin::Manual,
        note: String::new(),
        grid: None,
    }];
    song = song
        .apply_all(&[
            editing::EditingAction::AddEditGroup { group: kit }.into(),
            editing::EditingAction::SetTrackLanes {
                id: editing::EditGroupId(1),
                track: TrackId(2),
                lanes: Some(editing::EditLanes {
                    source: comping::LaneId(1),
                    edit: comping::LaneId(2),
                }),
            }
            .into(),
        ])
        .expect("the edit group is allowed");
    let song = song.apply_all(&lighting_actions()).expect("the lighting is allowed");
    song.apply_all(&extra_actions()).expect("the rest is allowed")
}
/// A region and a marker on the kick's track, a point of interest, the key
/// with a change, a two-line chart, comp holds on the drums folder, the
/// kick leveled, an automation item on envelope 1, the bass rendered live,
/// and a group of two mix variants, one kept.
fn extra_actions() -> Vec<ProjectAction> {
    use automation::{AutomationItem, AutomationItemAction as A, AutomationItemId, Pool, PoolId};
    use comping::{CompHoldAction, Take};
    use marker::{Division, EditKind, Origin, PointOfInterest, PointOfInterestAction as P, TrackMarkAction as T, TrackMarker, TrackRegion};
    use mix_variants::{MixVariantAction as V, VariantBase, VariantGroupId, VariantId};
    use song_key::{Key, KeyChange, SongKeyAction as K};
    use vocal_leveling::{LeveledItem, LevelerAction as L, Stage, StagePoint, Stages};
    let variant = |id, name: &str| V::AddMixVariant {
        group: None,
        id: VariantId(id),
        name: name.into(),
        note: String::new(),
        measurements: String::new(),
        from: VariantBase::Mix,
        set: vec![],
    };
    let key = |at, root, minor| KeyChange {
        at,
        key: Key {
            root,
            minor,
            sharps: false,
        },
    };
    // Two lines, a range, on the kick; and an agent's answer.
    let said = comment::Comment::new(
        comment::Writer::person(u64::MAX, "Ana"),
        1_767_000_000_000,
        comment::Moment::at(6.1),
        "Kick is too clicky\nthrough this part",
    )
    .through(comment::Moment::at(9.3))
    .about(Some(TrackId(2)));
    let ride = Stages {
        ride: vec![
            StagePoint {
                t: 0.0,
                db: -3.0,
                hold: false,
            },
            StagePoint {
                t: 1.0,
                db: 1.5,
                hold: true,
            },
        ],
        ..Stages::default()
    };
    vec![
        T::AddTrackRegion {
            track: TrackId(2),
            region: TrackRegion {
                id: MarkId(30),
                start: 2.0,
                end: 4.0,
                kind: EditKind::Fill {
                    division: Division::parse("16"),
                },
                origin: Origin::default(),
                note: "leave the flam".into(),
            },
        }
        .into(),
        T::AddTrackMarker {
            track: TrackId(2),
            marker: TrackMarker {
                id: MarkId(31),
                at: 3.5,
                name: "flam".into(),
            },
        }
        .into(),
        comment::CommentAction::AddComment { comment: said.clone() }.into(),
        comment::CommentAction::AddComment {
            comment: said.reply(comment::Writer::agent("Claude"), 1_767_000_060_000, "Up 1.5 dB in the \"Chorus\""),
        }
        .into(),
        P::AddPointOfInterest {
            point: PointOfInterest {
                id: MarkId(32),
                at: 6.0,
                note: "check the snare".into(),
                done: false,
            },
        }
        .into(),
        K::SetKeyChange { change: key(0.0, 9, true) }.into(),
        K::SetKeyChange {
            change: key(8.0, 0, false),
        }
        .into(),
        song_chart::SongChartAction::SetChart {
            text: "| Am | F |\n| C | G |\n".into(),
        }
        .into(),
        project::CompHoldsAction {
            group: TrackId(1),
            action: CompHoldAction::KeepCompStretch {
                start: 1.0,
                end: 2.0,
                take: Take("2".into()),
            },
        }
        .into(),
        L::SetLeveledItem {
            track: TrackId(2),
            leveled: LeveledItem {
                item: ItemId(10),
                origin: 0.0,
                curves: ride,
                bypass: Stages::default(),
            },
        }
        .into(),
        L::SetLevelerStage {
            track: TrackId(2),
            stage: Some(Stage::Gate),
            on: Some(false),
            amount_percent: Some(50.0),
        }
        .into(),
        A::AddPool {
            pool: Pool {
                id: PoolId(1),
                length: 2.0,
                points: vec![Point::new(0.0, 0.5), Point::new(1.0, 1.0)],
            },
        }
        .into(),
        A::AddAutomationItem {
            item: AutomationItem {
                id: AutomationItemId(1),
                envelope: EnvelopeId(1),
                pool: PoolId(1),
                at: 4.0,
                length: 4.0,
                offset: 0.0,
                loops: true,
                rate: 1.0,
                baseline: 0.0,
                amplitude: 1.0,
                combine: automation::Combine::Replace,
                muted: false,
                transition: 0.0,
            },
        }
        .into(),
        render_ahead::LiveTrackAction::SetTrackRenderLive {
            track: TrackId(3),
            live: true,
        }
        .into(),
        V::CreateMixVariantGroup {
            id: VariantGroupId(1),
            name: "Chorus".into(),
            note: String::new(),
            scope: Some([TrackId(3)].into()),
            only: None,
            again: false,
        }
        .into(),
        variant(1, "Wide").into(),
        variant(2, "Dry").into(),
        light_safety::SafetyAction::SetStrobe {
            max_hz: 2.0,
            enabled: false,
        }
        .into(),
    ]
}

/// One step of work on the rest of the song's state: which action, small
/// numbers, a number and a name.
type ExtraSeed = (u8, u8, u8, u8, f64, String);

fn extra_seeds() -> impl Strategy<Value = Vec<ExtraSeed>> {
    proptest::collection::vec(
        (
            0u8..37,
            0u8..8,
            0u8..8,
            0u8..8,
            0.0..10.0f64,
            prop_oneof![Just(String::new()), name()],
        ),
        0..30,
    )
}

/// That state made by its contracts' own actions, those refused left out.
fn with_extras(project: ProjectState, seeds: Vec<ExtraSeed>) -> ProjectState {
    let mut project = project;
    for seed in seeds {
        let Some(action) = extra_action(&project, seed) else { continue };
        if let Ok(next) = project.apply(&action) {
            project = next;
        }
    }
    project
}

fn extra_action(project: &ProjectState, (op, a, b, c, x, text): ExtraSeed) -> Option<ProjectAction> {
    use automation::{AutomationItem, AutomationItemAction as A, AutomationItemId, Pool, PoolId};
    use comping::{CompHoldAction, Take};
    use marker::{EditKind, Origin, PointOfInterest, PointOfInterestAction as P, TrackMarkAction as T, TrackMarker, TrackRegion};
    use mix_variants::{MixVariantAction as V, VariantBase, VariantGroupId, VariantId, Which};
    use song_key::{Key, KeyChange, SongKeyAction as K};
    use vocal_leveling::{LeveledItem, LevelerAction as L, Stage, StagePoint, Stages};
    let tracks = project.tracks.all();
    let track = (!tracks.is_empty()).then(|| tracks[usize::from(a) % tracks.len()].id);
    let mark = MarkId(u64::from(b % 6) + 100);
    let at = (x * 4.0).round() / 4.0;
    Some(match op {
        0 | 1 => T::AddTrackRegion {
            track: track?,
            region: TrackRegion {
                id: mark,
                start: at,
                end: at + f64::from(c % 4) + 0.5,
                kind: [EditKind::NoQuantize, EditKind::Note, EditKind::Fill { division: None }][usize::from(c % 3)],
                origin: Origin::default(),
                note: text,
            },
        }
        .into(),
        2 => T::AddTrackMarker {
            track: track?,
            marker: TrackMarker { id: mark, at, name: text },
        }
        .into(),
        3 => T::SetTrackRegionBounds {
            track: track?,
            id: mark,
            start: at,
            end: at + 1.0,
        }
        .into(),
        4 => T::SetTrackRegionNote {
            track: track?,
            id: mark,
            note: text,
        }
        .into(),
        5 => T::RemoveTrackMarks {
            track: track?,
            ids: vec![mark],
        }
        .into(),
        6 => P::AddPointOfInterest {
            point: PointOfInterest {
                id: mark,
                at,
                note: text,
                done: c % 2 == 0,
            },
        }
        .into(),
        7 => P::MovePointOfInterest { id: mark, at }.into(),
        8 => P::SetPointOfInterestDone {
            id: mark,
            done: c % 2 == 0,
        }
        .into(),
        9 => P::RemovePointsOfInterest { ids: vec![mark] }.into(),
        10 => K::SetKeyChange {
            change: KeyChange {
                at: f64::from(b % 3) * 4.0,
                key: Key {
                    root: c % 12,
                    minor: a % 2 == 0,
                    sharps: b % 2 == 0,
                },
            },
        }
        .into(),
        11 => K::RemoveKeyChange {
            at: f64::from(b % 3) * 4.0,
        }
        .into(),
        12 if text.is_empty() => song_chart::SongChartAction::ClearChart.into(),
        12 => song_chart::SongChartAction::SetChart {
            text: format!("| {text} |\n| C |"),
        }
        .into(),
        13 => {
            let action = match c % 3 {
                0 => CompHoldAction::SetMainTake {
                    take: (b % 2 == 0).then(|| Take(text.clone())),
                },
                1 => CompHoldAction::KeepCompStretch {
                    start: at,
                    end: at + 1.0,
                    take: Take(format!("{b}")),
                },
                _ => CompHoldAction::ReleaseCompStretch { start: at, end: at + 1.0 },
            };
            project::CompHoldsAction { group: track?, action }.into()
        }
        14 | 15 => {
            let items: Vec<&Item> = project.items.all().iter().collect();
            let item = items.get(usize::from(b) % items.len().max(1))?;
            let curves = Stages {
                ride: vec![StagePoint {
                    t: 0.0,
                    db: -x,
                    hold: c % 2 == 0,
                }],
                ..Stages::default()
            };
            L::SetLeveledItem {
                track: item.track,
                leveled: LeveledItem {
                    item: item.id,
                    origin: at,
                    curves,
                    bypass: Stages::default(),
                },
            }
            .into()
        }
        16 => L::SetLevelerStage {
            track: track?,
            stage: Some([Stage::DeEss, Stage::DeBreath, Stage::Ride, Stage::Gate][usize::from(c % 4)]),
            on: Some(b % 2 == 0),
            amount_percent: Some(x * 10.0),
        }
        .into(),
        17 => L::SetLevelerExpanded {
            track: track?,
            expanded: b % 2 == 0,
        }
        .into(),
        18 => L::RemoveLeveler { track: track? }.into(),
        19 => A::AddPool {
            pool: Pool {
                id: PoolId(u64::from(b % 3) + 1),
                length: f64::from(c % 4) + 1.0,
                points: vec![Point::new(0.0, x / 10.0)],
            },
        }
        .into(),
        20 => {
            let envelopes = project.automation.envelopes();
            let envelope = envelopes.get(usize::from(a) % envelopes.len().max(1))?;
            A::AddAutomationItem {
                item: AutomationItem {
                    id: AutomationItemId(u64::from(c % 3) + 1),
                    envelope: envelope.id,
                    pool: PoolId(u64::from(b % 3) + 1),
                    at,
                    length: f64::from(c % 3) + 1.0,
                    offset: 0.0,
                    loops: b % 2 == 0,
                    rate: 1.0,
                    baseline: 0.0,
                    amplitude: 1.0,
                    combine: automation::Combine::Replace,
                    muted: false,
                    transition: 0.0,
                },
            }
            .into()
        }
        21 => A::MoveAutomationItem {
            id: AutomationItemId(u64::from(c % 3) + 1),
            at,
        }
        .into(),
        22 => A::RemoveAutomationItem {
            id: AutomationItemId(u64::from(c % 3) + 1),
        }
        .into(),
        32..=36 => {
            use comment::{Comment, CommentAction, Moment, Writer};
            let by = [Writer::person(7, "Ana"), Writer::agent("Claude")][usize::from(a % 2)].clone();
            let said = project.comments.all();
            let one = said.get(usize::from(b) % said.len().max(1));
            let words = format!("{text} {c}");
            match (op, one) {
                (32, _) | (_, None) => {
                    let comment = Comment::new(by, u64::from(b), Moment::at(at), &words).about(track.filter(|_| c % 2 == 0));
                    let comment = if c % 3 == 0 { comment.through(Moment::at(x)) } else { comment };
                    CommentAction::AddComment { comment }
                }
                (33, Some(one)) => CommentAction::AddComment {
                    comment: one.reply(by, u64::from(c), &words),
                },
                (34, Some(one)) => CommentAction::EditComment {
                    id: one.id.clone(),
                    text: words,
                    by,
                },
                (35, Some(one)) => CommentAction::RemoveComment { id: one.id.clone(), by },
                (_, Some(one)) => CommentAction::SetCommentDone {
                    id: one.id.clone(),
                    done: c % 2 == 0,
                    by,
                },
            }
            .into()
        }
        23 => render_ahead::LiveTrackAction::SetTrackRenderLive {
            track: track?,
            live: b % 2 == 0,
        }
        .into(),
        24 => V::CreateMixVariantGroup {
            id: VariantGroupId(u64::from(b % 2) + 1),
            name: format!("Group {}", b % 2),
            note: text,
            scope: None,
            only: None,
            again: false,
        }
        .into(),
        25 => V::AddMixVariant {
            group: None,
            id: VariantId(u64::from(c % 4) + 1),
            name: format!("V{c}"),
            note: text,
            measurements: String::new(),
            from: VariantBase::Mix,
            set: vec![],
        }
        .into(),
        26 => V::RateMixVariant {
            group: None,
            variant: Some(Which::Variant {
                id: VariantId(u64::from(c % 4) + 1),
            }),
            stars: Some(b % 6),
            pick: Some(a % 2 == 0),
            comment: (!text.is_empty()).then_some(text),
        }
        .into(),
        27 => V::SetActiveMixVariantGroup {
            group: VariantGroupId(u64::from(b % 2) + 1),
        }
        .into(),
        28 => V::EndMixVariants {
            group: None,
            drop: b % 2 == 0,
        }
        .into(),
        29 => light_safety::SafetyAction::SetStrobe {
            max_hz: f32::from(b % 5) * 1.5,
            enabled: a % 2 == 0,
        }
        .into(),
        30 => match c % 6 {
            0 => light_safety::SafetyAction::SetVenueCeiling { hz: f32::from(b) * 2.5 },
            1 => light_safety::SafetyAction::SetProtected {
                protected: (0..a % 3)
                    .map(|n| light_safety::Protected {
                        target: patch::Selection::Chans(vec![u32::from(n) + 1]),
                        max_level: f32::from(b % 5) / 4.0,
                        min_level: f32::from(c % 3) / 8.0,
                        survives_blackout: n % 2 == 0,
                    })
                    .collect(),
            },
            2 => light_safety::SafetyAction::SetOnStop {
                on_stop: [
                    light_safety::OnStop::Hold,
                    light_safety::OnStop::Black,
                    light_safety::OnStop::FadeToBlack { seconds: x as f32 },
                ][usize::from(b % 3)],
            },
            3 => light_safety::SafetyAction::SetMovement {
                movement: (0..a % 3)
                    .map(|n| light_safety::MovementLimit {
                        target: patch::Selection::Chans(vec![u32::from(n) + 1]),
                        pan: (b % 2 == 0).then_some(light_safety::Turn {
                            from_deg: -f32::from(b),
                            to_deg: f32::from(a),
                        }),
                        tilt: None,
                        max_deg_per_second: (c % 2 == 0).then_some(f32::from(b) * 1.5),
                        keep_out: (0..c % 3)
                            .map(|n| light_safety::KeepOut {
                                name: format!("Zone \"{n}\""),
                                from: patch::Vec3 {
                                    x,
                                    y: f64::from(b) / 3.0,
                                    z: 0.0,
                                },
                                to: patch::Vec3 { x: 1.0, y: -x, z: 2.2 },
                                margin_deg: f32::from(a % 10),
                            })
                            .collect(),
                    })
                    .collect(),
            },
            4 => light_safety::SafetyAction::SetOnStopKeepsHeads { keep: b % 2 == 0 },
            _ if b % 2 == 0 => light_safety::SafetyAction::Panic,
            _ => light_safety::SafetyAction::ClearPanic,
        }
        .into(),
        _ => T::SetTrackRegionOrigin {
            track: track?,
            id: mark,
            origin: Origin::default(),
        }
        .into(),
    })
}

/// A par type with an alias; two pars patched (one hung, one gelled) in a
/// group, a focus point, a venue; a show with a list of two cues, one with
/// a level and an effect.
fn lighting_actions() -> Vec<ProjectAction> {
    use fixture::{Attribute, ChannelMap, Fixture, FixtureAction as F, FixtureType};
    use patch::{DmxAddress, FocusPoint, Group, PatchAction as P, Placement, Quat, Vec3};
    use show::{Cue, CueId, CueListId, CueValue, ShowAction as S};
    let par = FixtureType {
        aliases: vec!["Uking Par".into()],
        ..FixtureType::new(
            "Par",
            "7ch",
            ChannelMap::new(7, vec![(0, Attribute::Dimmer), (1, Attribute::Strobe)]),
        )
    };
    let fixture = |chan| Fixture {
        chan,
        fixture_type: "Par".into(),
        mode: "7ch".into(),
        name: String::new(),
    };
    let list = CueListId(1);
    let open = Cue {
        fade_secs: 2.5,
        values: vec![CueValue {
            chan: 1,
            attr: Attribute::Dimmer,
            value: 0.8,
        }],
        parts: vec![show::effect_part("wave")],
        ..Cue::new(CueId(1), "Open")
    };
    vec![
        F::AddType { fixture_type: par }.into(),
        P::SetVenue { venue: "norco".into() }.into(),
        P::AddFixture {
            fixture: fixture(1),
            address: Some(DmxAddress {
                universe: 1,
                start_channel: 1,
            }),
            force: false,
        }
        .into(),
        P::SetPlacement {
            chan: 1,
            placement: Some(Placement {
                position: Vec3 { x: -2.0, y: 1.5, z: 4.0 },
                orientation: Quat {
                    w: 1.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }),
        }
        .into(),
        P::AddFixture {
            fixture: fixture(2),
            address: Some(DmxAddress {
                universe: 1,
                start_channel: 8,
            }),
            force: false,
        }
        .into(),
        P::SetGel {
            chan: 2,
            gel: "R02".into(),
        }
        .into(),
        P::AddFixtureGroup {
            group: Group {
                name: "Front".into(),
                chans: vec![2, 1],
            },
        }
        .into(),
        P::SetFocusPoint {
            point: FocusPoint {
                name: "Riser".into(),
                at: Vec3 { x: 0.0, y: 4.0, z: 1.0 },
            },
        }
        .into(),
        S::RenameShow { name: "Tour".into() }.into(),
        S::AddList { list, name: "Song".into() }.into(),
        S::AddCue { list, index: 0, cue: open }.into(),
        S::AddCue {
            list,
            index: 1,
            cue: Cue::new(CueId(2), "Chorus"),
        }
        .into(),
    ]
}

/// One step of lighting work: which action, and the small numbers, the
/// number and the name it takes.
type LightSeed = (u8, u8, u8, u8, f64, String);

fn light_seeds() -> impl Strategy<Value = Vec<LightSeed>> {
    proptest::collection::vec(
        (
            0u8..24,
            0u8..8,
            0u8..8,
            0u8..8,
            0.0..10.0f64,
            prop_oneof![Just(String::new()), name()],
        ),
        0..40,
    )
}

/// Lighting made by its contracts' own actions, each step the seed says,
/// those refused left out: every project here is one the actions reach.
fn with_lighting(project: ProjectState, seeds: Vec<LightSeed>) -> ProjectState {
    let mut project = project;
    for seed in seeds {
        if let Ok(next) = project.apply(&light_action(seed)) {
            project = next;
        }
    }
    project
}

fn light_action((op, a, b, c, x, text): LightSeed) -> ProjectAction {
    use fixture::{Attribute, FixtureAction as F};
    use patch::{FocusPoint, Group, PatchAction as P, Placement, Quat, Vec3};
    use show::{Bars, CueId, CueTiming, Json, ListRestart, Part, Position, ShowAction as S, Trig};
    let types = ["Par", "Wash", "Spot"];
    let chan = |n: u8| u32::from(n % 6) + 1;
    let (l, id) = (light_list(a), CueId(u64::from(b % 8) + 1));
    match op {
        0 if c % 3 == 0 => F::AddType {
            fixture_type: light_type(a, b, c, text),
        }
        .into(),
        0 => F::ReplaceType {
            name: types[usize::from(a % 3)].into(),
            fixture_type: light_type(a, b, c, text),
        }
        .into(),
        1 => F::RemoveType {
            name: types[usize::from(a % 3)].into(),
        }
        .into(),
        2 | 3 => P::AddFixture {
            fixture: light_fixture(a, b, c),
            address: (c % 3 != 0).then(|| light_address(b, c)),
            force: op == 3,
        }
        .into(),
        4 => P::RemoveFixture { chan: chan(a) }.into(),
        5 => P::SetAddresses {
            chan: chan(a),
            addresses: (0..b % 3).map(|n| light_address(n, c + n)).collect(),
            force: c % 2 == 0,
        }
        .into(),
        6 => {
            let turn = x / 10.0 * std::f64::consts::PI;
            P::SetPlacement {
                chan: chan(a),
                placement: (b % 4 != 0).then(|| Placement {
                    position: Vec3 { x, y: -x, z: 2.5 },
                    orientation: Quat {
                        w: turn.cos(),
                        x: 0.0,
                        y: 0.0,
                        z: turn.sin(),
                    },
                }),
            }
            .into()
        }
        7 => match b % 4 {
            0 => P::SetLabel {
                chan: chan(a),
                label: text,
            }
            .into(),
            1 => P::SetGel { chan: chan(a), gel: text }.into(),
            2 => P::SetName { chan: chan(a), name: text }.into(),
            _ => P::SetTags {
                chan: chan(a),
                tags: vec!["wash".into(); usize::from(c % 2)],
            }
            .into(),
        },
        8 => {
            let to = light_fixture(a, b, c);
            P::SetType {
                chan: chan(c),
                fixture_type: to.fixture_type,
                mode: to.mode,
                force: true,
            }
            .into()
        }
        9 => P::RenumberFixture {
            chan: chan(a),
            to: chan(b),
        }
        .into(),
        10 => {
            let name = ["Front", "Back", "Side"][usize::from(a % 3)].to_string();
            match b % 5 {
                0 => P::AddFixtureGroup {
                    group: Group {
                        name,
                        chans: (1..=u32::from(c % 4)).collect(),
                    },
                }
                .into(),
                1 => P::SetFixtureGroup {
                    name,
                    chans: (1..=u32::from(c % 4)).rev().collect(),
                }
                .into(),
                2 => P::RenameFixtureGroup {
                    name,
                    to: ["Front", "Back", "Side"][usize::from(c % 3)].into(),
                }
                .into(),
                3 => P::MoveFixtureGroup {
                    name,
                    to: usize::from(c % 3),
                }
                .into(),
                _ => P::RemoveFixtureGroup { name }.into(),
            }
        }
        11 => {
            let name = ["Riser", "Lectern"][usize::from(a % 2)].to_string();
            if b % 3 == 0 {
                P::RemoveFocusPoint { name }.into()
            } else {
                P::SetFocusPoint {
                    point: FocusPoint {
                        name,
                        at: Vec3 {
                            x,
                            y: 1.0,
                            z: f64::from(c),
                        },
                    },
                }
                .into()
            }
        }
        12 => match a % 4 {
            0 => P::SetVenue { venue: text }.into(),
            1 => S::RenameShow { name: text }.into(),
            2 => S::SetProfile { profile: text }.into(),
            _ => S::SetShowVenue { venue: text }.into(),
        },
        13 => S::AddList { list: l, name: text }.into(),
        14 => S::RemoveList { list: l }.into(),
        15 | 16 => S::AddCue {
            list: l,
            index: usize::from(c),
            cue: light_cue(b, x, &text),
        }
        .into(),
        17 => match c % 3 {
            0 => S::MoveCue {
                list: l,
                cue: id,
                index: usize::from(a),
            }
            .into(),
            1 => S::DeleteCue { list: l, cue: id }.into(),
            _ => S::CopyCue {
                list: l,
                cue: id,
                index: usize::from(a),
                new_id: CueId(u64::from(c) + 9),
            }
            .into(),
        },
        18 => match c % 6 {
            0 => S::RenumberCues { list: l }.into(),
            1 => S::SetCueNumber {
                list: l,
                cue: id,
                number: (x > 2.0).then_some((x as f32 * 2.0).round() / 2.0 + 0.5),
            }
            .into(),
            2 => S::SetTiming {
                list: l,
                cue: id,
                fade_secs: x as f32,
                timing: CueTiming::default(),
            }
            .into(),
            3 => S::SetTrigger {
                list: l,
                cue: id,
                trig: if x > 5.0 { Trig::Follow { beats: x as f32 } } else { Trig::Go },
            }
            .into(),
            4 => S::SetPosition {
                list: l,
                cue: id,
                at: match a % 3 {
                    0 => None,
                    1 => Some(Position::Absolute(Bars {
                        bar: u32::from(a) + 1,
                        beat: 1.0,
                    })),
                    _ => Some(Position::at("Verse", u32::from(a))),
                },
            }
            .into(),
            _ => S::SetCueNote {
                list: l,
                cue: id,
                note: text,
            }
            .into(),
        },
        19 => match c % 4 {
            0 => S::AddPart {
                list: l,
                cue: id,
                part: Part::Look { look: "warm".into() },
            }
            .into(),
            1 => S::RemovePart {
                list: l,
                cue: id,
                index: usize::from(a % 2),
            }
            .into(),
            2 => S::SetEffectParam {
                list: l,
                cue: id,
                index: 0,
                name: "depth".into(),
                value: (x / 10.0) as f32,
            }
            .into(),
            _ => S::SetValues {
                list: l,
                cue: id,
                values: vec![show::CueValue {
                    chan: chan(a),
                    attr: Attribute::Pan,
                    value: (x / 10.0) as f32,
                }],
            }
            .into(),
        },
        20 => S::SetListPlayback {
            list: l,
            wrap: b % 2 == 0,
            restart: [ListRestart::First, ListRestart::Current, ListRestart::Next][usize::from(c % 3)],
        }
        .into(),
        21 => S::SetTriggers {
            list: l,
            triggers: vec![Json(format!("{{\"bar\":{c}}}")); usize::from(b % 2)],
        }
        .into(),
        22 => S::ReplaceCues {
            list: l,
            cues: (0..b % 3).map(|n| light_cue(c + n * 3, x, &text)).collect(),
        }
        .into(),
        _ => S::RenameList { list: l, name: text }.into(),
    }
}

fn light_list(n: u8) -> show::CueListId {
    show::CueListId(u64::from(n % 3) + 1)
}

fn light_type(a: u8, b: u8, c: u8, alias: String) -> fixture::FixtureType {
    use fixture::{Attribute, ChannelMap, FixtureType, Mode};
    let mut kind = FixtureType::new(
        ["Par", "Wash", "Spot"][usize::from(a % 3)],
        "1ch",
        ChannelMap::new(1, vec![(0, Attribute::Dimmer)]),
    );
    if b.is_multiple_of(2) {
        let channels = ChannelMap::new(7, vec![(0, Attribute::Dimmer), (6, Attribute::Strobe)]);
        kind.modes.insert(
            "7ch".into(),
            Mode {
                channels,
                rest: vec![(6, 0)],
                strobes: vec![fixture::StrobeRange {
                    from: 10,
                    to: 250,
                    hz: Some((1.0, 20.0)),
                    falling: false,
                }],
            },
        );
    }
    if !alias.is_empty() {
        kind.aliases = vec![alias];
    }
    kind.manufacturer = "Acme".repeat(usize::from(c % 2));
    kind
}

fn light_fixture(chan: u8, kind: u8, mode: u8) -> fixture::Fixture {
    fixture::Fixture {
        chan: u32::from(chan % 6) + 1,
        fixture_type: ["Par", "Wash", "Spot"][usize::from(kind % 3)].into(),
        mode: format!("{}ch", 1 + mode % 2 * 6),
        name: String::new(),
    }
}

fn light_address(a: u8, b: u8) -> patch::DmxAddress {
    patch::DmxAddress {
        universe: u16::from(a % 2) + 1,
        start_channel: u16::from(b % 9) * 64 + 1,
    }
}

/// A cue: some with an effect, a number, a fan and morph (fields no action
/// of its own sets).
fn light_cue(id: u8, x: f64, name: &str) -> show::Cue {
    use show::{Cue, CueId, CueValue, Json};
    let mut cue = Cue::new(CueId(u64::from(id % 8) + 1), name);
    cue.fade_secs = (x as f32 * 4.0).round() / 4.0;
    cue.values = vec![CueValue {
        chan: u32::from(id % 6) + 1,
        attr: fixture::Attribute::Dimmer,
        value: (x / 10.0) as f32,
    }];
    if id.is_multiple_of(3) {
        cue.parts = vec![show::effect_part("wave")];
    }
    if id % 4 == 1 {
        cue.number = Some(f32::from(id) + 0.5);
    }
    if id % 5 == 2 {
        cue.morph = true;
        cue.fan = Some(Json("{\"spread\":1}".into()));
    }
    cue
}

/// Lanes and a comp on the kick's track, the kick on a lane, takes in the
/// kick with a rating and a marker.
fn comping_actions() -> Vec<ProjectAction> {
    use comping::{Area, CompId, CompingAction as C, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    let on = |owner, action| ProjectAction::Lanes(LaneAction { owner, action });
    let (track, kick) = (Owner::Track(TrackId(2)), Owner::Item(ItemId(10)));
    vec![
        on(
            track,
            C::AddLane {
                lane: Lane::new(LaneId(1), "Take 1"),
                at: None,
            },
        ),
        on(
            track,
            C::AddLane {
                lane: Lane::new(LaneId(2), ""),
                at: None,
            },
        ),
        on(track, C::SetRecordLane { lane: Some(LaneId(2)) }),
        ItemAction::SetItemLane {
            id: ItemId(10),
            lane: Some(LaneId(1)),
        }
        .into(),
        on(
            track,
            C::CreateComp {
                id: CompId(1),
                name: "Best".into(),
            },
        ),
        on(
            track,
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(0.0, 1.5, LaneId(1)),
            },
        ),
        on(
            track,
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(1.5, 4.0, LaneId(2)),
            },
        ),
        on(
            track,
            C::SetCompAreaFades {
                comp: CompId(1),
                index: 0,
                fade_in: 0.0,
                fade_out: 0.25,
            },
        ),
        on(
            track,
            C::CreateComp {
                id: CompId(2),
                name: String::new(),
            },
        ),
        on(track, C::SetActiveComp { id: Some(CompId(1)) }),
        on(
            kick,
            C::AddLane {
                lane: Lane::new(LaneId(5), "Kick A"),
                at: None,
            },
        ),
        on(
            kick,
            C::AddLane {
                lane: Lane::new(LaneId(6), "Kick B"),
                at: None,
            },
        ),
        on(kick, C::PlayLane { lane: LaneId(6) }),
        ItemAction::SetTake {
            id: ItemId(10),
            take: item::Take::new(
                LaneId(6),
                0.5,
                [("source".to_string(), KindValue::Text("media/kick b.wav".into()))].into(),
            ),
        }
        .into(),
        ItemAction::RateTake {
            id: ItemId(10),
            lane: LaneId(6),
            rating: Some(item::Rating::Up(4)),
        }
        .into(),
        ItemAction::RateTake {
            id: ItemId(10),
            lane: LaneId(5),
            rating: Some(item::Rating::Down),
        }
        .into(),
        ItemAction::AddTakeMarker {
            id: ItemId(10),
            lane: LaneId(6),
            marker: item::TakeMarker {
                length: Some(0.2),
                id: item::TakeMarkerId(1),
                at: 0.25,
                name: "hit".into(),
                color: Some(0xff0000),
            },
        }
        .into(),
    ]
}

/// An item whose track another person took out plays nowhere: the text is
/// read back without it, and importing the text doesn't take it out.
#[test]
fn an_item_whose_track_is_gone_isnt_in_the_text_and_isnt_taken_out_by_it() {
    let song = song();
    let mut parts = Parts::from(song.clone());
    parts.items.push(Item::new(ItemId(77), TrackId(99), "audio", 3.0, 1.0));
    let merged = ProjectState::from(parts);
    let text = to_text(&merged);
    assert_eq!(from_text(&text).expect("the text reads").items, song.items);
    assert_eq!(import(&text, &merged), Ok(Vec::new()));
}

/// The text says what's chosen, whatever is auditioned over it (saved and
/// opened again, the comp is still the choice): the song's own text taken in
/// changes nothing, and going back to a project brings its choice and its
/// audition both.
#[test]
fn a_lane_auditioned_leaves_the_choice_in_the_text_and_stays_an_audition() {
    use comping::{Choice, CompId, CompingAction as C, LaneId};
    use project::lanes::{LaneAction, Owner};
    let track = Owner::Track(TrackId(2));
    let chosen = song()
        .apply(
            &LaneAction {
                owner: track,
                action: C::SetActiveComp { id: Some(CompId(1)) },
            }
            .into(),
        )
        .unwrap();
    let heard = chosen
        .apply(
            &LaneAction {
                owner: track,
                action: C::AuditionLane { lane: Some(LaneId(1)) },
            }
            .into(),
        )
        .unwrap();
    let text = to_text(&heard);
    assert_eq!(from_text(&text).unwrap().comping(track).active(), Some(Choice::Comp(CompId(1))));
    assert_eq!(import(&text, &heard), Ok(vec![]));
    for (from, to) in [(&chosen, &heard), (&heard, &chosen)] {
        assert_eq!(from.apply_all(&crate::diff::changes(from, to)).as_ref(), Ok(to));
    }
}

#[test]
fn everything_the_project_holds_is_written_and_read_back() {
    let song = song();
    let text = to_text(&song);
    assert_eq!(from_text(&text), Ok(song.clone()), "{text}");
    // Each part is there, not left at its default by accident.
    let read = from_text(&text).unwrap();
    assert_eq!(read.tracks.len(), 3);
    assert_eq!(read.items.all().len(), 1);
    assert_eq!(read.tempo.points().len(), 1);
    assert_eq!(read.marks.markers().len() + read.marks.regions().len(), 2);
    assert_eq!(read.marks.lanes().len(), 2);
    assert_eq!(read.routing.sends().len(), 2);
    assert_eq!(read.routing.parent_send_off(), &[TrackId(3)]);
    assert!(read.mixer.master.muted);
    assert_eq!(effect_chains::slots::flat_view(&read.effects).chains().len(), 3);
    assert_eq!(read.automation.envelopes().len(), 3);
    assert_eq!(
        read.items.get(ItemId(10)).unwrap().data["source"],
        KindValue::Text("media/kick 01.wav".into())
    );
    assert_eq!(read.compings.all().len(), 2, "the track's and the kick's");
    assert_eq!(read.items.get(ItemId(10)).unwrap().takes.len(), 2);
    assert_eq!(read.items.get(ItemId(10)).unwrap().lane, Some(comping::LaneId(1)));
    assert_eq!(read.recording.pre_roll.measures, 2.0);
    assert_eq!(read.groups.all().count(), 1);
    assert_eq!(read.snapshots.all().count(), 1);
    assert_eq!(read.mixer.look(TrackId(3)).icon.as_deref(), Some("bass.png"));
    assert!(read.mixer.look(TrackId(3)).hidden_in_mixer && read.mixer.look(TrackId(3)).hidden_in_arrangement);
    assert!(
        text.contains("hidden-in-mixer true") && text.contains("hidden-in-arrangement true"),
        "{text}"
    );
    assert!(text.contains("mixing {pan-mode stereo-pan, pan-law 0.5, reference 2}"), "{text}");
    assert!(
        text.contains("{id 1, name Rhythm, members ({track 1, role lead} {track 3, role follow})}"),
        "{text}"
    );
    assert!(
        text.contains("{id 1, name Verse, head true, scope (3), only (volume pan), strips ({track 3, mix {"),
        "{text}"
    );
    assert!(
        text.contains("recording {mode punch, start 4, end 8.5, pre-roll 2, count-in true, offset -64}"),
        "{text}"
    );
}

#[test]
fn a_pre_roll_written_before_the_switch_reads_as_on_and_a_post_roll_reads_back() {
    let old = "version 1\ntempo {bpm 120, signature 4/4}\nrecording {pre-roll 2, count-in true}\n";
    let read = from_text(old).unwrap();
    assert!(read.recording.pre_roll.on, "a length then was a pre-roll that played");
    assert_eq!(read.recording.post_roll, recording::PostRoll::default());
    let mut song = read.clone();
    song = song
        .apply_all(&[
            recording::RecordingAction::SetPreRollOn { on: false }.into(),
            recording::RecordingAction::SetPostRoll { measures: 2.0 }.into(),
            recording::RecordingAction::SetPostRollOn { on: true }.into(),
        ])
        .unwrap();
    let text = to_text(&song);
    assert!(
        text.contains("recording {pre-roll 2, pre-roll-on false, count-in true, post-roll 2}"),
        "{text}"
    );
    assert_eq!(from_text(&text).unwrap().recording, song.recording);
}

#[test]
fn what_midi_doesnt_chase_is_written_and_read_back() {
    let plain = song();
    assert!(!to_text(&plain).contains("midi-chase"), "the default isn't written");
    let off = midi_item::ChaseAction::SetMidiChase {
        what: midi_item::Chased::Bend,
        on: false,
    };
    let song = plain.apply_all(&[off.into()]).unwrap();
    let read = from_text(&to_text(&song)).unwrap();
    assert!(!read.midi_chase.bend && read.midi_chase.notes);
    assert_eq!(read.midi_chase, song.midi_chase);
}

#[test]
fn the_track_template_is_written_when_it_isnt_the_golden_one_and_read_back() {
    let plain = song();
    assert!(!to_text(&plain).contains("song-tracks"), "the default isn't written");
    let own = project::SongTracksAction::UseTemplate {
        template: Box::new(track_template::TrackTemplate {
            name: "Live".into(),
            tracks: vec![track_template::TemplateTrack::new("Band")],
            metadata: Vec::new(),
        }),
    };
    for action in [project::SongTracksAction::UseNoTemplate, own] {
        let song = plain.apply_all(&[action.into()]).unwrap();
        let text = to_text(&song);
        assert_eq!(from_text(&text).unwrap().song_tracks, song.song_tracks, "{text}");
    }
}

#[test]
fn a_seek_preroll_is_written_when_it_isnt_the_default_and_read_back() {
    let plain = song();
    assert!(!to_text(&plain).contains("seek-preroll"), "the default isn't written");
    let song = plain
        .apply_all(&[
            project::SeekPrerollAction::SetForPlayback { on: false }.into(),
            project::SeekPrerollAction::SetLength { ms: 200 }.into(),
        ])
        .unwrap();
    let text = to_text(&song);
    assert!(text.contains("seek-preroll"), "{text}");
    assert_eq!(from_text(&text).unwrap().seek_preroll, song.seek_preroll);
    let too_long = text.replace("200", "5000");
    assert!(from_text(&too_long).is_err(), "a pre-roll over a second is refused");
}

#[test]
fn comping_is_written_one_record_per_owner_and_takes_one_per_line() {
    let text = to_text(&song());
    assert!(
        text.contains(
            "{owner @track(2), lanes ((1 \"Take 1\") (2)), record 2, comps ({id 1, name Best, areas ((0 1.5 1 0 0.25) (1.5 4 2))} {id 2, areas ()}), play @comp(1)}"
        ),
        "{text}"
    );
    assert!(
        text.contains("{owner @item(10), lanes ((5 \"Kick A\") (6 \"Kick B\")), play @lane(6)}"),
        "{text}"
    );
    assert!(
        text.contains("{item 10, lane 5, offset 0, data {gain 0.5, loop true, note \"12\", source \"media/kick 01.wav\"}, rating down}"),
        "{text}"
    );
    assert!(
        text.contains("{item 10, lane 6, offset 0.5, data {source \"media/kick b.wav\"}, rating 4, markers ({id 1, at 0.25, length 0.2, name hit, color #ff0000})}"),
        "{text}"
    );
    assert!(text.contains(", lane 1, data {"), "the item's lane: {text}");
}

#[test]
fn moving_one_areas_edge_in_the_text_is_exactly_one_action() {
    use comping::{CompId, CompingAction, Edge};
    use project::lanes::{LaneAction, Owner};
    let song = song();
    let text = to_text(&song).replace("areas ((0 1.5 1 0 0.25) (1.5 4 2))", "areas ((0 1.5 1 0 0.25) (1.5 5 2))");
    assert_eq!(
        import(&text, &song),
        Ok(vec![ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: CompingAction::MoveCompAreaEdge {
                comp: CompId(1),
                index: 1,
                edge: Edge::End,
                to: 5.0
            },
        })])
    );
    // A shared edge moves both areas: still one action.
    let text = to_text(&song).replace("areas ((0 1.5 1 0 0.25) (1.5 4 2))", "areas ((0 2 1 0 0.25) (2 4 2))");
    assert_eq!(import(&text, &song).map(|actions| actions.len()), Ok(1));
    // Choosing another take is one action too.
    let text = to_text(&song).replace("play @lane(6)", "play @lane(5)");
    assert_eq!(import(&text, &song).map(|actions| actions.len()), Ok(1));
}

#[test]
fn the_same_project_is_the_same_bytes_and_text_reads_back_to_itself() {
    let song = song();
    assert_eq!(to_text(&song), to_text(&song.clone()));
    let text = to_text(&song);
    assert_eq!(to_text(&from_text(&text).unwrap()), text);
}

#[test]
fn the_view_isnt_written() {
    let text = to_text(&song());
    // A heredoc's lines (the chart's) are its section's, up to its end tag.
    let mut heredoc: Option<String> = None;
    let sections: Vec<&str> = text
        .lines()
        .filter(|line| match &heredoc {
            Some(end) if line == end => {
                heredoc = None;
                false
            }
            Some(_) => false,
            None => {
                heredoc = line.split_once("<<").map(|(_, tag)| tag.to_owned());
                true
            }
        })
        .filter(|line| !line.starts_with(' ') && !line.starts_with(')') && !line.starts_with("//"))
        .map(|line| line.split([' ', '(']).next().unwrap())
        .collect();
    assert_eq!(
        sections,
        [
            "version",
            "tempo",
            "tempo-changes",
            "timebase",
            "recording",
            "master",
            "mixing",
            "tracks",
            "items",
            "takes",
            "comping",
            "markers",
            "regions",
            "ruler-lanes",
            "sends",
            "effects",
            "envelopes",
            "automation-modes",
            "groups",
            "editing",
            "edit-events",
            "edit-zones",
            "mix-snapshots",
            "recall-safes",
            "fixture-types",
            "patch",
            "fixtures",
            "fixture-groups",
            "focus-points",
            "show",
            "cue-lists",
            "cues",
            "track-regions",
            "track-markers",
            "points-of-interest",
            "comments",
            "mix-variants",
            "comp-holds",
            "key-changes",
            "chart",
            "light-safety",
            "levelers",
            "automation-pools",
            "automation-items",
            "live-tracks"
        ]
    );
    for view in ["playhead", "selection", "zoom", "scroll"] {
        assert!(!text.contains(view));
    }
}

#[test]
fn a_song_without_comments_has_no_comments_section() {
    let has = |song: &ProjectState| to_text(song).lines().any(|line| line.starts_with("comments"));
    let mut song = song();
    song.comments = comment::Comments::default();
    assert!(!has(&song), "an older Session refuses a section it doesn't know");
    assert_eq!(from_text(&to_text(&song)).unwrap().comments, song.comments);
    let said = comment::Comment::new(comment::Writer::person(1, "Ana"), 1, comment::Moment::at(1.0), "Louder");
    song.comments = comment::Comments::from_parts([said]);
    assert!(has(&song));
}

#[test]
fn named_notes_are_kept_and_a_song_without_any_has_no_section_for_them() {
    let has = |song: &ProjectState| to_text(song).lines().any(|line| line.starts_with("note-names"));
    let song = song();
    assert!(!has(&song), "an older Session refuses a section it doesn't know");
    let owner = note_map::MapOwner::Track(TrackId(1));
    let map: note_map::NoteMap = serde_json::from_str(r#"{"name": "Kit", "rows": [{"pitch": 38, "name": "Snare"}], "programs": [{"name": "Warm pad", "program": 4, "bank": 130, "channel": 9}, {"name": "Bell", "program": 0}]}"#).unwrap();
    let named = song
        .apply(&ProjectAction::NoteMap(note_map::NoteMapAction::SetNoteNames { owner, map }))
        .unwrap();
    assert!(has(&named));
    let read = from_text(&to_text(&named)).unwrap().note_maps;
    assert_eq!(read, named.note_maps);
    assert_eq!(read.programs(TrackId(1)).len(), 2, "its programs' names too");
}

#[test]
fn what_scripts_keep_is_written_when_theres_some() {
    let has = |song: &ProjectState| to_text(song).lines().any(|line| line.starts_with("script-state"));
    let mut song = song();
    song.script_state = Vec::new().into();
    assert!(!has(&song), "an older Session refuses a section it doesn't know");
    let kept = |track, value: &str| script_state::Entry {
        track,
        section: "my script".into(),
        key: "last \"run\"".into(),
        value: value.into(),
    };
    let first = song.tracks.all()[0].id;
    song.script_state = vec![kept(None, "1\n2 // {3}"), kept(Some(first), "")].into();
    assert!(has(&song));
    assert_eq!(from_text(&to_text(&song)).unwrap().script_state, song.script_state);
}

#[test]
fn the_clip_grid_is_written_when_theres_one() {
    let has = |song: &ProjectState| to_text(song).lines().any(|line| line.starts_with("clip-grid"));
    let mut song = song();
    song.clip_grid = Vec::new().into();
    assert!(!has(&song), "an older Session refuses a section it doesn't know");
    let item = song.items.all().iter().next().expect("an item");
    let scene = clip_grid::Scene {
        id: clip_grid::SceneId(4),
        name: "Verse \"1\"".into(),
    };
    let clip = clip_grid::Clip {
        start: 0.1,
        length: Some(8.0),
        follow: Some(clip_grid::Follow {
            after_bars: None,
            to: clip_grid::FollowTo::Other,
        }),
        ..clip_grid::Clip::new(item.track, scene.id, item.id)
    };
    let to = clip_grid::Quantize::TwoBars;
    song.clip_grid = vec![
        clip_grid::Entry::Scene { row: 0, scene },
        clip_grid::Entry::Clip(clip),
        clip_grid::Entry::Quantize { to },
    ]
    .into();
    assert!(has(&song));
    let text = to_text(&song);
    assert_eq!(from_text(&text).unwrap().clip_grid, song.clip_grid);
    let astray = text.replace("scene 4", "scene 5");
    assert_ne!(astray, text);
    assert!(from_text(&astray).is_err(), "a clip in no scene is said, not lost");
}

#[test]
fn it_reads_as_a_person_would_write_it() {
    let text = to_text(&song());
    let mut lines = text.lines().filter(|line| !line.starts_with("//"));
    assert_eq!(lines.next(), Some("version 1"), "a version line at the top");
    // Unity is left out; a gain whose dB reads back exactly is in dB; one
    // that doesn't (0.7) keeps its exact factor.
    assert!(
        text.contains("{id 3, name Bass, gain -12.041199826559248dB") || text.contains("{id 3, name Bass, gain 0.25,"),
        "{text}"
    );
    assert!(
        text.contains("{id 1, name Drums, gain -3.098039199714864dB, pan -0.5, solo true, input @audio(4), width 0.5}"),
        "{text}"
    );
    assert!(text.contains("ruler-lanes (\"\" \"Sections\")"), "{text}");
    assert!(text.contains("{id 2, name \"Kick \\\"In\\\"\", parent 1}"), "{text}");
    assert!(
        text.contains("data {gain 0.5, loop true, note \"12\", source \"media/kick 01.wav\"}"),
        "{text}"
    );
    // One thing per line.
    assert!(text.lines().filter(|line| line.starts_with("    {")).count() >= 13);
}

#[test]
fn a_gain_written_in_db_reads_as_that_gain() {
    let mut text = to_text(&ProjectState::from_parts([Track::new(TrackId(1), "One")], []));
    text = text.replace("{id 1, name One}", "{id 1, name One, gain -6dB}");
    let read = from_text(&text).unwrap();
    assert_eq!(read.mixer.strip(TrackId(1)).gain, 10f64.powf(-6.0 / 20.0));
    assert_eq!(crate::write::gain(1.0), "0dB");
    assert_eq!(crate::write::gain(0.0), "-infdB");
    assert_eq!(from_text(&to_text(&read)).unwrap(), read);
}

#[test]
fn an_entry_without_an_id_gets_the_next_free_one() {
    let song = song();
    let text = to_text(&song).replace("tracks (\n", "tracks (\n    {name Keys}\n    {name Pads, gain -3dB}\n");
    let actions = import(&text, &song).unwrap();
    let after = song.apply_all(&actions).unwrap();
    let keys = after.tracks.all().iter().find(|t| t.name == "Keys").unwrap();
    let pads = after.tracks.all().iter().find(|t| t.name == "Pads").unwrap();
    assert_eq!((keys.id, pads.id), (TrackId(4), TrackId(5)));
    assert_eq!(after.mixer.strip(pads.id).gain, 10f64.powf(-3.0 / 20.0));
    // Saved again, they have their ids in the text.
    assert!(to_text(&after).contains("{id 4, name Keys}"));
}

#[test]
fn the_readmes_example_reads_and_writes_back_as_it_is() {
    let readme = include_str!("../../README.md");
    let example = readme
        .split("```styx\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("the README has a styx example");
    let read = from_text(example).unwrap_or_else(|why| panic!("the README's example: {why}"));
    assert_eq!(to_text(&read), example, "it's what the writer writes");
}

// ── import ──────────────────────────────────────────────────────────────

#[test]
fn importing_the_file_just_saved_changes_nothing() {
    let song = song();
    assert_eq!(import(&to_text(&song), &song), Ok(Vec::new()));
}

#[test]
fn editing_one_gain_is_exactly_one_action() {
    let song = song();
    let text = to_text(&song).replace("{id 1, name Drums, gain -3.098039199714864dB,", "{id 1, name Drums, gain -3dB,");
    assert_eq!(
        import(&text, &song),
        Ok(vec![
            MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain: 10f64.powf(-3.0 / 20.0),
            }
            .into()
        ])
    );
}

#[test]
fn removing_a_tracks_line_removes_the_track() {
    let song = song();
    let text = to_text(&song);
    let bass = text.lines().find(|line| line.contains("name Bass")).unwrap();
    let text = text.replace(&format!("{bass}\n"), "");
    let actions = import(&text, &song).unwrap();
    assert!(actions.contains(&TrackAction::RemoveTrack { id: TrackId(3) }.into()), "{actions:?}");
    let after = song.apply_all(&actions).unwrap();
    assert!(after.tracks.get(TrackId(3)).is_none());
    // What hung on it went with it: its sends, and the envelope on it.
    assert!(after.routing.sends().is_empty());
    assert!(after.automation.get(EnvelopeId(3)).is_none());
    assert_eq!(import(&to_text(&after), &after), Ok(Vec::new()));
}

#[test]
fn every_kind_of_edit_lands_exactly() {
    let song = song();
    let text = to_text(&song)
        .replace("name Drums", "name Drum-Kit")
        .replace("{id 2, name \"Kick \\\"In\\\"\", parent 1}", "{id 2, name Kick, parent 3}")
        .replace("at 1, length", "at 1.5, length")
        .replace("tempo {bpm 96.5,", "tempo {bpm 100,")
        .replace("name Verse 1", "name Chorus")
        .replace("\"Verse 1\"", "Chorus")
        .replace("effect clap:fts.limit", "effect clap:fts.clip")
        .replace("params ((3 0.75))", "params ((3 0.5) (4 1))")
        .replace("points ((0 0.5) (2 1 bezier -0.5))", "points ((0 0.25))");
    let target = from_text(&text).unwrap();
    let actions = import(&text, &song).unwrap();
    assert_eq!(song.apply_all(&actions).unwrap(), target);
    // Edits, not a rebuild.
    assert!(actions.len() < 20, "{actions:?}");
    assert!(
        actions.contains(
            &TrackAction::RenameTrack {
                id: TrackId(1),
                name: "Drum-Kit".into()
            }
            .into()
        )
    );
}

/// Each of these text edits was a removal and an addition before its
/// contract had the action; now it's that one action.
#[test]
fn what_only_the_players_hear_is_written_read_back_and_diffed() {
    use routing::Audience;
    let plain = song();
    assert!(!to_text(&plain).contains("\nears "), "nobody declared, nothing written");
    let outputs = Channels { start: 6, count: 2 };
    let heard = plain
        .apply_all(&[RoutingAction::SetOutputAudience {
            outputs,
            audience: Audience::Ears,
        }
        .into()])
        .unwrap();
    let text = to_text(&heard);
    assert_eq!(from_text(&text).unwrap().routing.ears(), heard.routing.ears(), "{text}");
    for (from, to) in [(&plain, &heard), (&heard, &plain)] {
        let steps = crate::diff::changes(from, to);
        assert_eq!(steps.len(), 1, "{steps:?}");
        assert_eq!(from.apply_all(&steps).unwrap().routing, to.routing);
    }
}

#[test]
fn a_number_a_parameter_a_target_a_route_and_a_comps_order_are_each_one_action() {
    use comping::{CompId, CompingAction};
    use project::lanes::{LaneAction, Owner};
    let song = song();
    let text = to_text(&song);
    let one = |from: &str, to: &str| {
        assert!(text.contains(from), "{from} in:\n{text}");
        let actions = import(&text.replace(from, to), &song).unwrap();
        assert_eq!(actions.len(), 1, "{from} -> {to}: {actions:?}");
        actions.into_iter().next().unwrap()
    };
    assert_eq!(
        one("lane 1, number 3}", "lane 1, number 4}"),
        MarkerAction::SetMarkerNumber {
            id: MarkId(1),
            number: Some(4)
        }
        .into()
    );
    assert_eq!(
        one("wet 0.5, params ((3 0.75)),", "wet 0.5,"),
        effect_chains::EffectsAction {
            owner: Chain::Track(TrackId(1)),
            action: signal::ChainAction::ResetBlockParameter {
                layer: signal::MAIN.into(),
                block: "1".into(),
                parameter: "3".into(),
            },
        }
        .into()
    );
    assert_eq!(
        one("{id 1, target @volume(1),", "{id 1, target @pan(1),"),
        AutomationAction::RemapEnvelope {
            id: EnvelopeId(1),
            to: Target::Pan(TrackId(1)).into()
        }
        .into()
    );
    assert_eq!(
        one("{id 1, from 1, to @track(3),", "{id 1, from 2, to @track(3),"),
        RoutingAction::SetSendRoute {
            id: SendId(1),
            from: TrackId(2),
            to: Destination::Track {
                track: TrackId(3),
                channels: Channels::STEREO
            },
        }
        .into()
    );
    let comps = "comps ({id 1, name Best, areas ((0 1.5 1 0 0.25) (1.5 4 2))} {id 2, areas ()})";
    assert_eq!(
        one(
            comps,
            "comps ({id 2, areas ()} {id 1, name Best, areas ((0 1.5 1 0 0.25) (1.5 4 2))})"
        ),
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(2)),
            action: CompingAction::MoveComp { id: CompId(2), to: 0 },
        })
    );
}

/// An event marked, a zone approved, a group renamed: one line, one action each.
#[test]
fn an_edit_groups_events_and_zones_are_edited_one_action_each() {
    use editing::{EditGroupId, EditingAction as E, EventId, EventMark, ZoneChange, ZoneId, ZoneOrigin};
    let song = song();
    let text = to_text(&song);
    let event = text
        .lines()
        .find(|line| line.contains("id \"k1\""))
        .expect("the event's line")
        .to_owned();
    let ghosted = text.replace(&event, &event.replace("flags ()", "flags (\"ghost\")"));
    assert_eq!(
        import(&ghosted, &song),
        Ok(vec![
            E::MarkEvents {
                id: EditGroupId(1),
                ids: vec![EventId::new("k1")],
                mark: EventMark {
                    ghost: Some(true),
                    ..EventMark::default()
                },
            }
            .into()
        ]),
        "{event}"
    );
    let zone = text
        .lines()
        .find(|line| line.contains("kind \"Fill\""))
        .expect("the zone's line")
        .to_owned();
    let approved = text.replace(&zone, &zone.replace("origin \"Manual\"", "origin \"Approved\""));
    assert_eq!(
        import(&approved, &song),
        Ok(vec![
            E::EditZone {
                id: EditGroupId(1),
                zone: ZoneId(1),
                change: ZoneChange {
                    origin: Some(ZoneOrigin::Approved),
                    ..ZoneChange::default()
                },
            }
            .into()
        ]),
        "{zone}"
    );
    let renamed = text.replace("name \"Kit\"", "name \"Drums\"");
    assert_eq!(
        import(&renamed, &song),
        Ok(vec![
            E::RenameEditGroup {
                id: EditGroupId(1),
                name: "Drums".into()
            }
            .into()
        ])
    );
}

/// Three nested folders and a send whose way round turns about: turning the
/// middle one's parent send on closes a loop until the inner one's is off,
/// though it comes first in the tracks' order (#1609).
#[test]
fn a_parent_send_going_on_waits_for_the_one_going_off_that_would_close_a_loop() {
    let [outer, middle, inner] = [TrackId(1), TrackId(2), TrackId(3)];
    let folders = [
        Track::new(outer, "Outer"),
        Track {
            parent: Some(outer),
            ..Track::new(middle, "Middle")
        },
        Track {
            parent: Some(middle),
            ..Track::new(inner, "Inner")
        },
    ];
    let nested = ProjectState::from_parts(folders, []);
    let off = |track| ProjectAction::from(RoutingAction::SetParentSend { track, on: false });
    let send = |from, to| Send::to_track(SendId(1), from, to);
    let add = |send| ProjectAction::from(RoutingAction::AddSend { send });
    let from = nested.apply_all(&[off(middle), add(send(inner, outer))]).unwrap();
    let to = nested.apply_all(&[off(inner), add(send(outer, inner))]).unwrap();

    let actions = import(&to_text(&to), &from).unwrap();
    assert_eq!(
        actions,
        [
            RoutingAction::SetSendRoute {
                id: SendId(1),
                from: outer,
                to: send(outer, inner).to
            }
            .into(),
            off(inner),
            RoutingAction::SetParentSend { track: middle, on: true }.into(),
        ]
    );
    assert_eq!(from.apply_all(&actions), Ok(to));
}

#[test]
fn an_import_from_nothing_builds_the_project() {
    let song = song();
    let actions = import(&to_text(&song), &ProjectState::default()).unwrap();
    assert_eq!(ProjectState::default().apply_all(&actions).unwrap(), song);
}

// ── refusals ────────────────────────────────────────────────────────────

fn refusal(text: &str) -> TextError {
    from_text(text).expect_err("refused")
}

#[test]
fn bad_text_is_refused_with_where() {
    let good = to_text(&ProjectState::from_parts([Track::new(TrackId(1), "One")], []));
    // The track's line, wherever the sections before it put it.
    let track_line = good
        .lines()
        .position(|line| line.contains("{id 1, name One}"))
        .expect("the track's line") as u32
        + 1;
    let error = refusal(&good.replace("{id 1, name One}", "{id 1, name One, colour red}"));
    assert_eq!((error.line, error.column), (track_line, 22), "{error}");
    assert!(matches!(&error.problem, Problem::Newer { what } if what.contains("colour")));

    let error = refusal(&good.replace("{id 1, name One}", "{id 1, name One, gain loud}"));
    assert!(matches!(error.problem, Problem::Expected { .. }), "{error}");
    assert_eq!(error.line, track_line);

    let error = refusal(&good.replace("version 1", "version 7"));
    assert_eq!(error.problem, Problem::Version { found: "7".into() });

    let error = refusal(&good.replace("{id 1, name One}", "{id 1, name One"));
    assert!(matches!(error.problem, Problem::Syntax { .. }), "{error}");

    let error = refusal(&good.replace("{id 1, name One}", "{id 1, name One}\n    {id 1, name Two}"));
    assert_eq!(error.problem, Problem::Repeated { what: "track", id: 1 });
    assert_eq!(error.line, track_line + 1);

    let error = refusal(&good.replace("\nitems ()", "\nitems (\n    {id 4, track 9, kind audio, at 0, length 1}\n)"));
    assert!(matches!(error.problem, Problem::NotKept { what: "item", .. }), "{error}");

    // A number too far names itself, and how far it goes.
    let track = |with: &str| refusal(&good.replace("{id 1, name One}", &format!("{{id 1, name One, {with}}}")));
    let error = track("pan 3");
    assert_eq!(error.line, track_line);
    assert_eq!(error.problem.to_string(), "this track's pan is 3, and it goes from -1 to 1");
    let error = track("gain 13.5dB").problem.to_string();
    assert_eq!(error, "this track's gain is 13.50 dB, and it goes from -inf dB to 12.04 dB");

    let error = refusal("tracks ()\n");
    assert_eq!(error.problem, Problem::Missing { field: "version" });
}

// ── random projects ─────────────────────────────────────────────────────

fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        "[A-Za-z0-9 _.:#=+\\-]{0,12}",
        any::<String>().prop_map(|s| s.chars().take(8).collect()),
        Just("true".to_string()),
        Just("r#x".to_string()),
        Just("#1".to_string()),
        Just("// not a comment".to_string()),
        Just("12".to_string()),
    ]
}

fn unit() -> impl Strategy<Value = f64> {
    prop_oneof![0.0..=1.0f64, Just(0.0), Just(1.0), Just(0.5)]
}

fn strip(track: bool) -> impl Strategy<Value = Strip> {
    (
        prop_oneof![0.0..=4.0f64, Just(1.0), Just(0.5), Just(0.0)],
        -1.0..=1.0f64,
        any::<[bool; 4]>(),
        prop_oneof![Just(Monitoring::Off), Just(Monitoring::On), Just(Monitoring::Auto)],
        prop_oneof![
            Just(None),
            (0u32..8).prop_map(|channel| Some(Input::Audio { channel })),
            (proptest::option::of(0u8..4), proptest::option::of(0u8..16))
                .prop_map(|(device, channel)| Some(Input::Midi { device, channel })),
        ],
        (
            prop_oneof![Just(1.0), -1.0..=1.0f64],
            proptest::option::of(prop_oneof![
                Just(mixer::PanMode::Balance),
                Just(mixer::PanMode::Classic),
                Just(mixer::PanMode::StereoPan),
                Just(mixer::PanMode::DualPan)
            ]),
            proptest::option::of(mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW),
            prop_oneof![
                Just(mixer::DualPan::default()),
                (-1.0..=1.0f64, -1.0..=1.0f64).prop_map(|(left, right)| mixer::DualPan { left, right })
            ],
            any::<bool>(),
            prop_oneof![Just(0u32), 0u32..8],
            proptest::option::of(
                (0u8..=31, proptest::option::of(1u8..=16)).prop_map(|(device, channel)| mixer::MidiOutput { device, channel }),
            ),
            prop_oneof![Just(mixer::Record::Input), Just(mixer::Record::MonitorOnly)],
            prop_oneof![Just(0.0), mixer::MIN_TRIM..=mixer::MAX_TRIM],
        ),
    )
        .prop_map(
            move |(
                gain,
                pan,
                [muted, soloed, inverted, armed],
                monitoring,
                input,
                (width, pan_mode, pan_law, dual, solo_safe, parent_offset, midi_output, record, trim),
            )| Strip {
                volume_locked: false,
                locked_level: None,
                gain,
                pan,
                muted,
                soloed: soloed && track,
                inverted,
                armed: armed && track,
                monitoring: if track { monitoring } else { Monitoring::Off },
                input: if track { input } else { None },
                trim: if track { trim } else { 0.0 },
                width,
                pan_mode,
                pan_law,
                dual,
                solo_safe: solo_safe && track,
                parent_offset: if track { parent_offset } else { 0 },
                midi_output: midi_output.filter(|_| track),
                record: if track { record } else { mixer::Record::Input },
            },
        )
}

/// An item's fields beyond place, rate, fades and data: fade shapes and
/// curves, timebase, ruler, snap, lock, group, loop, reverse, pitch,
/// preserve-pitch, stretch markers, colour and notes.
#[derive(Debug, Clone)]
struct ItemExtras {
    shapes: (u8, f64, u8, f64),
    timebase: Option<u8>,
    ruler: u8,
    own_bpm: f64,
    snap: f64,
    locked: bool,
    group: Option<u32>,
    looped: bool,
    reversed: bool,
    pitch: f64,
    preserve: bool,
    stretch: Vec<(f64, f64, f64)>,
    color: Option<u32>,
    notes: String,
}

impl ItemExtras {
    fn put_on(self, item: &mut Item) {
        use item::{FadeShape, StretchMarker};
        use timebase::{Ruler, Timebase};
        let shapes = [
            FadeShape::Linear,
            FadeShape::FastStart,
            FadeShape::FastEnd,
            FadeShape::FastStartSteep,
            FadeShape::FastEndSteep,
            FadeShape::SlowStartEnd,
            FadeShape::SlowStartEndSteep,
        ];
        let (in_shape, in_curve, out_shape, out_curve) = self.shapes;
        item.fade_in.shape = shapes[in_shape as usize];
        item.fade_in.curve = in_curve;
        item.fade_out.shape = shapes[out_shape as usize];
        item.fade_out.curve = out_curve;
        item.timebase = self
            .timebase
            .map(|n| [Timebase::Time, Timebase::Beats, Timebase::BeatsPosition, Timebase::BeatsStretch][n as usize]);
        item.ruler = match self.ruler {
            0 => Ruler::Time,
            1 => Ruler::Project,
            _ => Ruler::Own {
                bpm: self.own_bpm,
                signature: tempo_map::TimeSignature::new(6, 8),
            },
        };
        item.snap_offset = self.snap * item.length;
        item.locked = self.locked;
        item.group = self.group;
        item.loop_source = self.looped;
        item.reversed = self.reversed;
        item.pitch = self.pitch;
        item.preserve_pitch = self.preserve;
        // In order of position and of source.
        let (mut position, mut source) = (0.0, item.offset);
        item.stretch_markers = self
            .stretch
            .into_iter()
            .map(|(step, ahead, slope)| {
                position += step;
                source += ahead;
                StretchMarker {
                    slope,
                    ..StretchMarker::new(position, source)
                }
            })
            .collect();
        item.color = self.color;
        item.notes = self.notes;
    }
}

fn item_extras() -> impl Strategy<Value = ItemExtras> {
    (
        (
            0u8..7,
            prop_oneof![Just(0.0), -1.0..=1.0f64],
            0u8..7,
            prop_oneof![Just(0.0), -1.0..=1.0f64],
        ),
        proptest::option::of(0u8..4),
        (0u8..3, 20.0..300.0f64),
        unit(),
        any::<[bool; 4]>(),
        proptest::option::of(0u32..8),
        prop_oneof![Just(0.0), -48.0..=48.0f64],
        proptest::collection::vec((0.01..2.0f64, 0.01..2.0f64, prop_oneof![Just(0.0), -1.0..=1.0f64]), 0..3),
        proptest::option::of(0u32..0x0100_0000),
        prop_oneof![Just(String::new()), name()],
    )
        .prop_map(
            |(shapes, timebase, (ruler, own_bpm), snap, [locked, looped, reversed, preserve], group, pitch, stretch, color, notes)| {
                ItemExtras {
                    shapes,
                    timebase,
                    ruler,
                    own_bpm,
                    snap,
                    locked,
                    group,
                    looped,
                    reversed,
                    pitch,
                    preserve,
                    stretch,
                    color,
                    notes,
                }
            },
        )
}

/// A track's look.
fn look() -> impl Strategy<Value = mixer::Look> {
    (
        proptest::option::of(0u32..0x0100_0000),
        proptest::option::of("[a-z]{1,8}\\.png"),
        proptest::option::of("[a-z][a-z \"\n]{0,20}"),
        any::<(bool, bool)>(),
    )
        .prop_map(|(color, icon, notes, (hidden_in_arrangement, hidden_in_mixer))| mixer::Look {
            color,
            icon,
            notes,
            hidden_in_arrangement,
            hidden_in_mixer,
        })
}

fn parts() -> impl Strategy<Value = Parts> {
    let tracks = proptest::collection::vec(
        (
            name(),
            any::<prop::sample::Index>(),
            any::<bool>(),
            strip(true),
            any::<bool>(),
            look(),
            proptest::option::of(0u8..4),
        ),
        0..5,
    );
    let items = proptest::collection::vec(
        (
            any::<prop::sample::Index>(),
            0.0..100.0f64,
            0.01..10.0f64,
            0.0..5.0f64,
            0.5..2.0f64,
            unit(),
            unit(),
            any::<bool>(),
            proptest::collection::btree_map(
                "[a-z]{1,6}",
                prop_oneof![
                    any::<bool>().prop_map(KindValue::Flag),
                    (-1e6..1e6f64).prop_map(KindValue::Number),
                    name().prop_map(KindValue::Text),
                ],
                0..3,
            ),
            item_extras(),
        ),
        0..5,
    );
    let tempo = (
        30.0..300.0f64,
        (1u32..13, prop_oneof![Just(2u32), Just(4), Just(8), Just(16)]),
        proptest::collection::vec((0.1..100.0f64, 30.0..300.0f64, any::<bool>(), 0u8..3, -1.0..1.0f64), 0..3),
    );
    let marks = proptest::collection::vec(
        (
            0.0..100.0f64,
            0.0..10.0f64,
            any::<bool>(),
            name(),
            proptest::option::of(any::<u32>()),
            proptest::option::of(0u32..4),
            proptest::option::of(0u32..99),
        ),
        0..4,
    );
    let sends = proptest::collection::vec(
        (
            any::<prop::sample::Index>(),
            any::<prop::sample::Index>(),
            any::<bool>(),
            unit(),
            -1.0..1.0f64,
            any::<[bool; 3]>(),
            0u8..3,
            proptest::option::of((0u32..4, 1u32..4)),
            proptest::option::of((proptest::option::of(0u8..16), proptest::option::of(0u8..16))),
        ),
        0..3,
    );
    let effects = proptest::collection::vec(
        (
            0u8..5,
            any::<prop::sample::Index>(),
            "(clap|vst3|fts|lv2):[a-z.]{1,8}",
            name(),
            any::<[bool; 2]>(),
            unit(),
            proptest::collection::btree_map(0u32..8, unit(), 0..3),
            proptest::option::of(name()),
            // A second layer on its chain (a chain written whole).
            proptest::bool::weighted(0.2),
        ),
        0..4,
    );
    let envelopes = proptest::collection::vec(
        (
            0u8..6,
            any::<prop::sample::Index>(),
            0u8..7,
            any::<[bool; 2]>(),
            proptest::option::of(0u32..200),
            proptest::collection::vec((0.0..100.0f64, unit(), 0u8..6, -1.0..1.0f64), 0..4),
        ),
        0..4,
    );
    (
        tracks,
        items,
        tempo,
        marks,
        sends,
        effects,
        envelopes,
        strip(false),
        proptest::collection::vec(name(), 0..3),
    )
        .prop_map(|(tracks, items, tempo, marks, sends, effects, envelopes, master, lanes)| {
            let mut parts = Parts {
                master,
                ..Parts::default()
            };
            for (n, (name, parent, has_parent, strip, parent_send, look, timebase)) in tracks.iter().enumerate() {
                let id = TrackId(n as u64 + 1);
                let parent = (*has_parent && n > 0).then(|| TrackId(parent.index(n) as u64 + 1));
                parts.tracks.push(TrackEntry {
                    track: Track {
                        id,
                        name: name.clone(),
                        parent,
                        // Some tracks at a height of their own, read back.
                        edit_locked: false,
                        kind: track::TrackKind::ALL.get(n % 8).copied(),
                        height: (n % 3 == 1).then_some(20 + n as u32),
                    },
                    strip: *strip,
                    look: look.clone(),
                    // Ports beside the devices some of them number.
                    ports: TrackPorts {
                        input: (n % 2 == 0 && mixer::input_device(strip.input).is_some())
                            .then(|| MidiPort::new(format!("in:{name}"), name.as_str())),
                        output: (n % 2 == 1 && strip.midi_output.is_some()).then(|| MidiPort::new("out:Synth", "")),
                    },
                    timebase: timebase.map(|n| {
                        [
                            timebase::Timebase::Time,
                            timebase::Timebase::Beats,
                            timebase::Timebase::BeatsPosition,
                            timebase::Timebase::BeatsStretch,
                        ][n as usize]
                    }),
                });
                if !parent_send {
                    parts.parent_send_off.push(id);
                }
            }
            let track_count = tracks.len();
            if track_count > 0 {
                for (n, (track, at, length, offset, rate, fade_in, fade_out, muted, data, extras)) in items.into_iter().enumerate() {
                    let mut item = Item::new(
                        ItemId(n as u64 + 10),
                        TrackId(track.index(track_count) as u64 + 1),
                        "audio",
                        at,
                        length,
                    );
                    item.offset = offset;
                    item.rate = rate;
                    item.fade_in = Fade::linear(fade_in * length / 2.0);
                    item.fade_out = Fade::linear(fade_out * length / 2.0);
                    item.muted = muted;
                    item.data = data.into();
                    extras.put_on(&mut item);
                    parts.items.push(item);
                }
            }
            let (bpm, (numerator, denominator), points) = tempo;
            parts.tempo = tempo_map::TempoMap::default()
                .apply(&TempoAction::ReplaceTempoMap {
                    bpm,
                    signature: TimeSignature::new(numerator, denominator),
                    points: points
                        .into_iter()
                        .map(|(at, bpm, signed, shape, tension)| TempoPoint {
                            at,
                            bpm,
                            signature: signed.then(|| TimeSignature::new(3, 4)),
                            shape: [TempoShape::Hold, TempoShape::Linear, TempoShape::Bezier][shape as usize],
                            tension,
                        })
                        .collect(),
                })
                .expect("a valid tempo map");
            let (mut markers, mut regions) = (Vec::new(), Vec::new());
            for (n, (at, length, region, name, color, lane, number)) in marks.into_iter().enumerate() {
                let id = MarkId(n as u64 + 1);
                if region {
                    regions.push(Region {
                        color,
                        lane,
                        number,
                        ..Region::new(id, at, at + length + 0.01, name)
                    });
                } else {
                    markers.push(Marker {
                        color,
                        lane,
                        number,
                        ..Marker::new(id, at, name)
                    });
                }
            }
            let mut lanes = lanes;
            while lanes.last().is_some_and(String::is_empty) {
                lanes.pop();
            }
            parts.marks = Marks::from_parts(markers, regions, lanes);
            if track_count > 0 {
                for (n, (from, to, hardware, gain, pan, [muted, mono, inverted], tap, audio, midi)) in sends.into_iter().enumerate() {
                    let from = TrackId(from.index(track_count) as u64 + 1);
                    let to = TrackId(to.index(track_count) as u64 + 1);
                    let mut send = Send::to_track(SendId(n as u64 + 1), from, to);
                    if hardware {
                        send.to = Destination::Hardware {
                            outputs: Channels { start: 0, count: 2 },
                        };
                    }
                    send.gain = gain;
                    send.pan = pan;
                    (send.muted, send.mono, send.inverted, send.output) = (muted, mono, inverted, Some(muted != mono));
                    send.tap = [Tap::PostFader, Tap::PreFader, Tap::PreFx][tap as usize];
                    send.audio = audio.map(|(start, count)| Channels { start, count });
                    send.midi = midi.map(|(from_channel, to_channel)| MidiRoute { from_channel, to_channel });
                    parts.sends.push(send);
                }
            }
            let mut layered = Vec::new();
            for (n, (chain, owner, effect, name, [enabled, offline], wet, params, state, layer)) in effects.into_iter().enumerate() {
                let chain = match (chain, track_count, parts.items.len()) {
                    (0, t, _) if t > 0 => Chain::Track(TrackId(owner.index(t) as u64 + 1)),
                    (1, t, _) if t > 0 => Chain::Input(TrackId(owner.index(t) as u64 + 1)),
                    (2, _, i) if i > 0 => Chain::Item(parts.items[owner.index(i)].id),
                    (3, ..) => Chain::Monitoring,
                    _ => Chain::Master,
                };
                let slot = Slot {
                    enabled,
                    offline,
                    wet,
                    params: params.into_iter().map(|(index, value)| ParamValue { index, value }).collect(),
                    state,
                    ..Slot::new(BlockId(n as u64 + 1), EffectId::new(effect), name)
                };
                if layer {
                    layered.push(chain);
                }
                match parts.fx.iter_mut().find(|c| c.chain == chain) {
                    Some(chains) => chains.slots.push(slot),
                    None => parts.fx.push(ChainSlots { chain, slots: vec![slot] }),
                }
            }
            // The effects as chains, a layered one with its last block on a
            // second layer.
            for ChainSlots { chain: owner, slots } in core::mem::take(&mut parts.fx) {
                let mut chain = effect_chains::slots::chain_of(&effect_chains::owner_name(owner), &slots).expect("ids that are ids");
                if layered.contains(&owner) {
                    let mut parallel = chain.lanes[0].clone();
                    parallel.name = "Parallel".into();
                    parallel.gain_db = -6.0;
                    parallel.blocks = chain.lanes[0].blocks.pop().into_iter().collect();
                    chain.lanes.push(parallel);
                }
                parts.effects.push(effect_chains::OwnedChain { owner, chain });
            }
            for (n, (kind, owner, mode, [visible, armed], height, points)) in envelopes.into_iter().enumerate() {
                let target = match (kind, track_count, parts.sends.len()) {
                    (0, t, _) if t > 0 => Target::Volume(TrackId(owner.index(t) as u64 + 1)),
                    (1, t, _) if t > 0 => Target::Mute(TrackId(owner.index(t) as u64 + 1)),
                    (2, _, s) if s > 0 => Target::SendPan(parts.sends[owner.index(s)].id),
                    (3, t, _) if t > 0 => Target::Other {
                        track: TrackId(owner.index(t) as u64 + 1),
                        name: "Width \"x\"".into(),
                    },
                    (4, ..) => Target::MasterPan,
                    _ => Target::MasterVolume,
                };
                parts.envelopes.push(Envelope {
                    bypassed: mode == 6,
                    placement: if mode == 3 {
                        automation::Placement::OverMedia
                    } else {
                        automation::Placement::Lane
                    },
                    time: if mode == 2 {
                        automation::EnvelopeTime::Beats
                    } else {
                        automation::EnvelopeTime::Seconds
                    },
                    visible,
                    armed,
                    height,
                    points: points
                        .into_iter()
                        .map(|(at, value, shape, tension)| Point {
                            shape: [
                                Shape::Linear,
                                Shape::Square,
                                Shape::SlowStartEnd,
                                Shape::FastStart,
                                Shape::FastEnd,
                                Shape::Bezier,
                            ][shape as usize],
                            tension,
                            ..Point::new(at, value)
                        })
                        .collect(),
                    ..Envelope::new(EnvelopeId(n as u64 + 1), target)
                });
            }
            parts
        })
}

/// A comp's areas from seeds: each after the last, never overlapping.
type AreaSeed = (f64, f64, prop::sample::Index, f64, f64);
/// An owner's comping from seeds: whose, lane names, comps, record, choice.
type CompingSeed = (
    bool,
    prop::sample::Index,
    Vec<String>,
    Vec<(String, Vec<AreaSeed>)>,
    Option<prop::sample::Index>,
    u8,
    prop::sample::Index,
);
/// An item's lane and takes from seeds.
type TakeSeed = (
    prop::sample::Index,
    Option<prop::sample::Index>,
    Vec<(prop::sample::Index, f64, bool, Option<u8>, Vec<(f64, String)>)>,
);

fn comping_seed() -> impl Strategy<Value = (Vec<CompingSeed>, Vec<TakeSeed>)> {
    let area = (0.0..2.0f64, 0.01..4.0f64, any::<prop::sample::Index>(), 0.0..0.5f64, 0.0..0.5f64);
    let owner = (
        any::<bool>(),
        any::<prop::sample::Index>(),
        proptest::collection::vec(name(), 1..4),
        proptest::collection::vec((name(), proptest::collection::vec(area, 0..4)), 0..3),
        proptest::option::of(any::<prop::sample::Index>()),
        0u8..3,
        any::<prop::sample::Index>(),
    );
    let take = (
        any::<prop::sample::Index>(),
        proptest::option::of(any::<prop::sample::Index>()),
        proptest::collection::vec(
            (
                any::<prop::sample::Index>(),
                0.0..5.0f64,
                any::<bool>(),
                proptest::option::of(0u8..6),
                proptest::collection::vec((0.0..5.0f64, name()), 0..3),
            ),
            0..3,
        ),
    );
    (proptest::collection::vec(owner, 0..4), proptest::collection::vec(take, 0..4))
}

/// Comping on random tracks and items, items on their tracks' lanes, and
/// takes on items' lanes, added to `parts`.
fn with_comping(mut parts: Parts, (owners, takes): (Vec<CompingSeed>, Vec<TakeSeed>)) -> ProjectState {
    use comping::{Area, Choice, Comp, CompId, Comping, Lane, LaneId};
    use project::lanes::{OwnedComping, Owner};
    for (on_item, which, names, comps, record, choice, chosen) in owners {
        let owner = match (on_item, parts.items.len(), parts.tracks.len()) {
            (true, n, _) if n > 0 => Owner::Item(parts.items[which.index(n)].id),
            (_, _, n) if n > 0 => Owner::Track(parts.tracks[which.index(n)].track.id),
            _ => continue,
        };
        let base = if on_item { 100 } else { 1 };
        let lanes: Vec<Lane> = names
            .into_iter()
            .enumerate()
            .map(|(n, name)| Lane::new(LaneId(base + n as u64), name))
            .collect();
        let comps: Vec<Comp> = comps
            .into_iter()
            .enumerate()
            .map(|(n, (name, seeds))| {
                let mut at = 0.0;
                let areas = seeds
                    .into_iter()
                    .map(|(gap, length, lane, fade_in, fade_out)| {
                        let start = at + gap;
                        at = start + length;
                        Area {
                            fade_in: fade_in * length,
                            fade_out: fade_out * length,
                            ..Area::new(start, at, lanes[lane.index(lanes.len())].id)
                        }
                    })
                    .collect();
                Comp {
                    id: CompId(n as u64 + 1),
                    name,
                    areas,
                }
            })
            .collect();
        let active = match choice {
            0 => Some(Choice::Lane(lanes[chosen.index(lanes.len())].id)),
            1 if !comps.is_empty() => Some(Choice::Comp(comps[chosen.index(comps.len())].id)),
            _ => None,
        };
        let record = record.map(|lane| lanes[lane.index(lanes.len())].id);
        parts.compings.push(OwnedComping {
            owner,
            comping: Comping::from_parts(lanes, record, comps, active),
        });
    }
    let lanes_of = |parts: &Parts, owner: Owner| -> Vec<LaneId> {
        parts
            .compings
            .iter()
            .find(|owned| owned.owner == owner)
            .map(|owned| owned.comping.lanes().iter().map(|lane| lane.id).collect())
            .unwrap_or_default()
    };
    for (which, lane, seeds) in takes {
        if parts.items.is_empty() {
            break;
        }
        let n = which.index(parts.items.len());
        let (id, track) = (parts.items[n].id, parts.items[n].track);
        let track_lanes = lanes_of(&parts, Owner::Track(track));
        let item_lanes = lanes_of(&parts, Owner::Item(id));
        if let Some(lane) = lane.filter(|_| !track_lanes.is_empty()) {
            parts.items[n].lane = Some(track_lanes[lane.index(track_lanes.len())]);
        }
        if item_lanes.is_empty() {
            continue;
        }
        for (lane, offset, with_data, rating, marks) in seeds {
            let lane = item_lanes[lane.index(item_lanes.len())];
            if parts.items[n].takes.iter().any(|take| take.lane == lane) {
                continue;
            }
            let mut take = item::Take::new(lane, offset, Default::default());
            if with_data {
                take.data.insert("source".into(), KindValue::Text(format!("take {}.wav", lane.0)));
            }
            take.color = Some(0x345678);
            take.rating = rating.map(|stars| if stars == 0 { item::Rating::Down } else { item::Rating::Up(stars) });
            take.markers = marks
                .into_iter()
                .enumerate()
                .map(|(m, (at, name))| item::TakeMarker {
                    length: Some(0.2),
                    id: item::TakeMarkerId(m as u64 + 1),
                    at,
                    name,
                    color: None,
                })
                .collect();
            parts.items[n].takes.push(take);
        }
    }
    ProjectState::from(parts)
}

/// How a random project records: made by the contract's own actions.
fn recording_settings() -> impl Strategy<Value = recording::RecordingSettings> {
    use recording::{LanePolicy, RecordMode, RecordingAction as R, RecordingSettings};
    (
        (0u8..3, 0.0..50.0f64, 0.1..20.0f64, any::<bool>()),
        (proptest::option::of(0.125..16.0f64), any::<bool>(), any::<bool>()),
        (proptest::option::of(0.5..16.0f64), any::<bool>()),
        -192_000i32..192_000,
    )
        .prop_map(
            |((mode, start, length, always_new), (pre_roll, pre_roll_on, count_in), (post_roll, post_roll_on), offset)| {
                let mode = match mode {
                    0 => RecordMode::Normal,
                    1 => RecordMode::Punch {
                        start,
                        end: start + length,
                    },
                    _ => RecordMode::Loop {
                        start,
                        end: start + length,
                    },
                };
                let mut actions = vec![
                    R::SetRecordMode { mode },
                    R::SetTakeLanePolicy {
                        policy: if always_new {
                            LanePolicy::AlwaysNew
                        } else {
                            LanePolicy::LowestFree
                        },
                    },
                    R::SetCountIn { on: count_in },
                    R::SetRecordOffset { frames: offset },
                ];
                actions.extend(pre_roll.map(|measures| R::SetPreRoll { measures }));
                actions.push(R::SetPreRollOn { on: pre_roll_on });
                actions.extend(post_roll.map(|measures| R::SetPostRoll { measures }));
                actions.push(R::SetPostRollOn { on: post_roll_on });
                actions
                    .iter()
                    .try_fold(RecordingSettings::default(), |settings, action| settings.apply(action))
                    .expect("valid settings")
            },
        )
}

/// The mixer's settings: pan mode and law, solo mode, exclusive solo, the master's outputs.
fn mixing() -> impl Strategy<Value = mixer::Settings> {
    (
        prop_oneof![
            Just(mixer::PanMode::Balance),
            Just(mixer::PanMode::Classic),
            Just(mixer::PanMode::StereoPan),
            Just(mixer::PanMode::DualPan)
        ],
        prop_oneof![Just(1.0), mixer::MIN_PAN_LAW..=mixer::MAX_PAN_LAW],
        any::<[bool; 2]>(),
        proptest::option::of(proptest::collection::vec((0u32..8, 1u32..3, unit(), any::<bool>()), 1..3)),
    )
        .prop_map(|(pan_mode, pan_law, [ignore_routing, exclusive_solo], outputs)| {
            let mut settings = mixer::Settings {
                pan_mode,
                pan_law,
                solo_mode: if ignore_routing {
                    mixer::SoloMode::IgnoreRouting
                } else {
                    mixer::SoloMode::InPlace
                },
                exclusive_solo,
                ..mixer::Settings::default()
            };
            if let Some(outputs) = outputs {
                settings.master_outputs = outputs
                    .into_iter()
                    .map(|(start, count, gain, muted)| mixer::MasterOutput {
                        outputs: Channels { start, count },
                        gain,
                        muted,
                    })
                    .collect();
            }
            settings
        })
}

/// Groups from seeds: slot, name, on, what it links, members (track,
/// role, one exception, modifiers); then whether groups gang.
type GroupSeed = (
    u32,
    String,
    bool,
    Option<Vec<u8>>,
    Vec<(prop::sample::Index, u8, Option<(u8, Option<u8>)>, Vec<u8>)>,
);

fn group_seeds() -> impl Strategy<Value = (Vec<GroupSeed>, bool)> {
    let member = (
        any::<prop::sample::Index>(),
        0u8..3,
        proptest::option::of((0u8..10, proptest::option::of(0u8..3))),
        proptest::collection::vec(0u8..5, 0..2),
    );
    (
        proptest::collection::vec(
            (
                1u32..=128,
                name(),
                any::<bool>(),
                proptest::option::of(proptest::collection::vec(0u8..10, 0..4)),
                proptest::collection::vec(member, 0..3),
            ),
            0..3,
        ),
        any::<bool>(),
    )
}

/// Snapshots from seeds: each taken from the project's own mix by the
/// contract's `capture`, with a scope and categories; one may be the head.
type SnapshotSeed = (String, Option<Vec<prop::sample::Index>>, Option<Vec<u8>>);

fn snapshot_seeds() -> impl Strategy<Value = (Vec<SnapshotSeed>, Option<prop::sample::Index>)> {
    (
        proptest::collection::vec(
            (
                name(),
                proptest::option::of(proptest::collection::vec(any::<prop::sample::Index>(), 0..3)),
                proptest::option::of(proptest::collection::vec(0u8..10, 1..4)),
            ),
            0..3,
        ),
        proptest::option::of(any::<prop::sample::Index>()),
    )
}

fn with_mixing(mut parts: Parts, settings: mixer::Settings, (groups, ganging): (Vec<GroupSeed>, bool)) -> Parts {
    use group::{Family, Group, GroupId, Member, Modifier, Role};
    let roles = [Role::Lead, Role::Follow, Role::Both];
    let modifiers = [
        Modifier::VolumeReverse,
        Modifier::PanReverse,
        Modifier::WidthReverse,
        Modifier::NoLeadWhenFollow,
        Modifier::VcaPreFx,
        Modifier::VolumeBalance,
    ];
    parts.mixing = mixer::Settings {
        // The song's own (none), or one of its tracks.
        reference: parts.tracks.last().filter(|_| settings.exclusive_solo).map(|entry| entry.track.id),
        ..settings
    };
    let tracks = track::Tracks::from_tracks(parts.tracks.iter().map(|entry| entry.track.clone()));
    let mut made = Vec::new();
    for (slot, name, enabled, linked, members) in groups {
        let mut group = Group {
            name,
            enabled,
            linked: linked.map_or_else(Family::gang, |linked| linked.into_iter().map(|n| Family::ALL[n as usize]).collect()),
            members: Default::default(),
        };
        if !parts.tracks.is_empty() {
            for (track, role, except, flags) in members {
                let track = parts.tracks[track.index(parts.tracks.len())].track.id;
                let mut member = Member {
                    role: roles[role as usize],
                    except: Default::default(),
                    modifiers: flags.into_iter().map(|n| modifiers[n as usize]).collect(),
                };
                if let Some((family, role)) = except {
                    member
                        .except
                        .insert(Family::ALL[family as usize], role.map(|role| roles[role as usize]));
                }
                group.members.insert(track, member);
            }
        }
        made.push((GroupId(slot), group));
    }
    parts.groups = group::Groups::from_parts(made, ganging, &tracks);
    parts
}

fn with_snapshots(project: ProjectState, (seeds, head): (Vec<SnapshotSeed>, Option<prop::sample::Index>)) -> ProjectState {
    use mix_snapshot::{Category, Mix, MixSnapshots, SnapshotId};
    let categories = [
        Category::Volume,
        Category::Pan,
        Category::Width,
        Category::Mute,
        Category::Solo,
        Category::Polarity,
        Category::Sends,
        Category::FxEnabled,
        Category::FxParams,
        Category::FxState,
    ];
    let mix = Mix {
        tracks: &project.tracks,
        mixer: &project.mixer,
        routing: &project.routing,
        effects: &project.effects,
    };
    let mut names = std::collections::BTreeSet::new();
    let taken: Vec<(SnapshotId, mix_snapshot::Snapshot)> = seeds
        .into_iter()
        // Names are unique, as the contract keeps them.
        .filter(|(name, ..)| !name.trim().is_empty() && names.insert(name.clone()))
        .enumerate()
        .map(|(n, (name, scope, only))| {
            let all = project.tracks.all();
            let scope = scope
                .filter(|_| !all.is_empty())
                .map(|roots| roots.into_iter().map(|root| all[root.index(all.len())].id).collect());
            let only = only.map(|only| only.into_iter().map(|n| categories[n as usize]).collect());
            (
                SnapshotId(n as u64 + 1),
                mix_snapshot::capture(name, scope.as_ref(), only.as_ref(), mix),
            )
        })
        .collect();
    let head = head.filter(|_| !taken.is_empty()).map(|head| taken[head.index(taken.len())].0);
    let mut parts = Parts::from(project);
    let tracks = parts.tracks.iter().map(|entry| entry.track.id.into());
    let safes = tracks.chain([mixer::StripId::MASTER]).enumerate().filter(|(n, _)| n % 2 == 0);
    let safes = safes.map(|(n, strip)| mix_snapshot::Safe {
        strip,
        only: [categories[n % 6], Category::Automation].into(),
    });
    parts.snapshots = MixSnapshots::from_parts(taken, head).with_safes(safes);
    ProjectState::from(parts)
}

/// One event as the property test draws it.
type EventSeed = (f64, u8, f64, [bool; 3], u8, String, Option<f64>, Option<u8>, bool);

/// Edit groups from seeds: each over tracks no earlier group has, its
/// tracks' lanes where they have two, some settings, a note map, a plan
/// step, events (some riding an earlier one) and zones.
#[derive(Debug, Clone)]
struct EditSeed {
    name: String,
    tracks: Vec<(prop::sample::Index, bool, bool, f64, bool)>,
    grid: u32,
    strength: f64,
    note: Option<u8>,
    planned: bool,
    events: Vec<EventSeed>,
    zones: Vec<(f64, f64, u8, u8, Option<u32>)>,
}

fn edit_seeds() -> impl Strategy<Value = Vec<EditSeed>> {
    let one = (
        name(),
        proptest::collection::vec(
            (
                any::<prop::sample::Index>(),
                any::<bool>(),
                any::<bool>(),
                0.0..=1.0f64,
                any::<bool>(),
            ),
            0..3,
        ),
        (1u32..33, 0.0..=1.0f64, proptest::option::of(1u8..128), any::<bool>()),
        proptest::collection::vec(
            (
                0.0..100.0f64,
                0u8..3,
                0.0..=1.0f64,
                any::<[bool; 3]>(),
                0u8..3,
                prop_oneof![Just(String::new()), name()],
                proptest::option::of(0.0..100.0f64),
                proptest::option::of(1u8..128),
                any::<bool>(),
            ),
            0..5,
        ),
        proptest::collection::vec((0.0..100.0f64, 0.01..10.0f64, 0u8..3, 0u8..4, proptest::option::of(1u32..33)), 0..3),
    )
        .prop_map(|(name, tracks, (grid, strength, note, planned), events, zones)| EditSeed {
            name,
            tracks,
            grid,
            strength,
            note,
            planned,
            events,
            zones,
        });
    proptest::collection::vec(one, 0..3)
}

fn with_editing(project: ProjectState, seeds: Vec<EditSeed>) -> ProjectState {
    use editing::{
        ClassLabel, EditGroup, EditGroupId, EditLanes, Event, EventId, Flag, GroupTrack, Origin, PlanStep, Preset, Ride, RideKind, Zone,
        ZoneId, ZoneKind, ZoneOrigin,
    };
    use project::lanes::Owner;
    let classes = ["Kick", "Snare", "Bass"];
    let mut taken = std::collections::BTreeSet::new();
    let mut groups = Vec::new();
    for (n, seed) in seeds.into_iter().enumerate() {
        let mut group = EditGroup::new(EditGroupId(n as u64 + 1), seed.name, Preset::plain());
        for (which, key, reference, weight, laned) in seed.tracks {
            let all = project.tracks.all();
            if all.is_empty() {
                break;
            }
            let track = all[which.index(all.len())].id;
            if !taken.insert(track) {
                continue;
            }
            let mut entry = GroupTrack::new(track, [ClassLabel::new(classes[n % 3])]);
            (entry.key, entry.reference, entry.weight) = (key, reference, weight);
            let lanes = project.comping(Owner::Track(track));
            if laned && lanes.lanes().len() >= 2 {
                entry.lanes = Some(EditLanes {
                    source: lanes.lanes()[0].id,
                    edit: lanes.lanes()[1].id,
                });
            }
            group.tracks.push(entry);
        }
        group.settings.grid = seed.grid;
        group.settings.strength = seed.strength;
        if let Some(note) = seed.note {
            group.note_map.insert(ClassLabel::new("Kick"), note);
        }
        if seed.planned {
            group.plan = vec![PlanStep {
                lock: Some(ClassLabel::new("Kick")),
                ..PlanStep::default()
            }];
        }
        for (e, (at, class, confidence, [ghost, bleed, rides], origin, note, placed, velocity, pair)) in seed.events.into_iter().enumerate()
        {
            let mut event = Event::new(EventId::new(format!("e{e}")), ClassLabel::new(classes[class as usize]), at);
            event.confidence = confidence;
            if ghost {
                event.flags.insert(Flag::Ghost);
            }
            if bleed {
                event.flags.insert(Flag::Bleed);
            }
            event.origin = [Origin::Auto, Origin::Manual, Origin::Approved][origin as usize];
            event.note = note;
            event.placed = placed;
            event.velocity = velocity;
            if rides && e > 0 {
                let kind = if pair { RideKind::Pair } else { RideKind::Grace };
                if kind == RideKind::Pair {
                    event.flags.insert(Flag::Pair);
                }
                event.ride = Some(Ride {
                    leader: EventId::new(format!("e{}", e - 1)),
                    kind,
                });
            }
            group.events.push(event);
        }
        for (z, (start, length, kind, origin, grid)) in seed.zones.into_iter().enumerate() {
            group.zones.push(Zone {
                id: ZoneId(z as u64 + 1),
                start,
                end: start + length,
                kind: [ZoneKind::Fill, ZoneKind::Protect, ZoneKind::Grid][kind as usize],
                origin: [ZoneOrigin::Auto, ZoneOrigin::Manual, ZoneOrigin::Approved, ZoneOrigin::Rejected][origin as usize],
                note: String::new(),
                grid,
            });
        }
        groups.push(group);
    }
    let mut parts = Parts::from(project);
    parts.editing = editing::Editing::from_groups(groups);
    ProjectState::from(parts)
}

fn project() -> impl Strategy<Value = ProjectState> {
    (
        parts(),
        comping_seed(),
        recording_settings(),
        mixing(),
        group_seeds(),
        snapshot_seeds(),
        0u8..4,
        edit_seeds(),
        light_seeds(),
        extra_seeds(),
    )
        .prop_map(
            |(mut parts, seed, recording, settings, groups, snapshots, timebase, edits, lights, extras)| {
                parts.recording = recording;
                parts.timebase = [
                    timebase::Timebase::Time,
                    timebase::Timebase::Beats,
                    timebase::Timebase::BeatsPosition,
                    timebase::Timebase::BeatsStretch,
                ][timebase as usize];
                let parts = with_mixing(parts, settings, groups);
                with_extras(
                    with_lighting(with_editing(with_snapshots(with_comping(parts, seed), snapshots), edits), lights),
                    extras,
                )
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn a_random_project_round_trips(project in project()) {
        let text = to_text(&project);
        let read = from_text(&text);
        prop_assert_eq!(read.as_ref(), Ok(&project), "{}", text);
        prop_assert_eq!(to_text(&read.unwrap()), text);
        prop_assert_eq!(import(&to_text(&project), &project), Ok(Vec::new()));
    }

    /// The generator does reach comping: not every project is without it.
    #[test]
    fn a_random_project_with_comping_round_trips(project in project().prop_filter("with comping", |p| !p.compings.all().is_empty())) {
        let text = to_text(&project);
        let read = from_text(&text);
        prop_assert_eq!(read.as_ref(), Ok(&project), "{}", text);
    }

    #[test]
    fn an_import_between_two_random_projects_lands_on_the_second(from in project(), to in project()) {
        let actions = import(&to_text(&to), &from).unwrap();
        match from.apply_all(&actions) {
            // A session paired with a venue refuses a text that would give
            // it the venue's parts back (features/lighting/WIRING.md).
            Err(project::ProjectError::Project(project::ProjectRefusal::Paired { .. })) if !from.show.venue.is_empty() => {}
            landed => prop_assert_eq!(landed, Ok(to)),
        }
    }

    #[test]
    fn any_text_is_read_or_refused_never_a_panic(text in any::<String>()) {
        let _ = from_text(&text); // either is fine: it mustn't panic
    }

    #[test]
    fn a_saved_file_cut_anywhere_is_read_or_refused(project in project(), cut in any::<prop::sample::Index>()) {
        let text = to_text(&project);
        let at = cut.index(text.len() + 1);
        if text.is_char_boundary(at) {
            let _ = from_text(&text[..at]); // either is fine: it mustn't panic
        }
    }
}

#[test]
fn lighting_is_edited_one_action_each() {
    use patch::PatchAction as P;
    use show::{CueId, CueListId, ShowAction as S};
    let song = song();
    let text = to_text(&song);
    let edit = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        import(&text.replacen(from, to, 1), &song)
    };
    let list = CueListId(1);
    assert_eq!(
        edit("name \"Open\"", "name \"Opening\""),
        Ok(vec![
            S::SetCueName {
                list,
                cue: CueId(1),
                name: "Opening".into()
            }
            .into()
        ])
    );
    assert_eq!(
        edit("fade_secs 2.5", "fade_secs 3"),
        Ok(vec![
            S::SetTiming {
                list,
                cue: CueId(1),
                fade_secs: 3.0,
                timing: show::CueTiming::default()
            }
            .into()
        ])
    );
    assert_eq!(
        edit("value 0.8}", "value 0.6}"),
        Ok(vec![
            S::SetValues {
                list,
                cue: CueId(1),
                values: vec![show::CueValue {
                    chan: 1,
                    attr: fixture::Attribute::Dimmer,
                    value: 0.6
                }]
            }
            .into()
        ])
    );
    let (open, chorus) = (
        text.lines().find(|l| l.contains("\"Open\"")).unwrap(),
        text.lines().find(|l| l.contains("\"Chorus\"")).unwrap(),
    );
    let swapped = text.replace(open, "SWAP").replace(chorus, open).replace("SWAP", chorus);
    assert_eq!(
        import(&swapped, &song),
        Ok(vec![
            S::MoveCue {
                list,
                cue: CueId(2),
                index: 0
            }
            .into()
        ])
    );
    assert_eq!(
        edit("gel \"R02\"", "gel \"R26\""),
        Ok(vec![
            P::SetGel {
                chan: 2,
                gel: "R26".into()
            }
            .into()
        ])
    );
    assert_eq!(
        edit("chans (2 1)", "chans (1 2)"),
        Ok(vec![
            P::SetFixtureGroup {
                name: "Front".into(),
                chans: vec![1, 2]
            }
            .into()
        ])
    );
    assert_eq!(
        edit("{name \"Front\"", "{name \"Stage\""),
        Ok(vec![
            P::RenameFixtureGroup {
                name: "Front".into(),
                to: "Stage".into()
            }
            .into()
        ])
    );
    assert_eq!(
        edit("show {name \"Tour\"}", "show {name \"Tour\", profile \"house\"}"),
        Ok(vec![S::SetProfile { profile: "house".into() }.into()])
    );
    let aliased = edit("aliases (\"Uking Par\")", "aliases (\"Uking Par\" \"Par 7\")").unwrap();
    assert!(
        matches!(
            aliased.as_slice(),
            [ProjectAction::Fixture(fixture::FixtureAction::ReplaceType { .. })]
        ),
        "{aliased:?}"
    );
}

/// Fixture types and the fixtures patched to them that wait on each other
/// (#1152): a type renamed with its alias kept, two that trade aliases, one
/// that becomes another's alias. Each lands, and only the rig is touched.
#[test]
fn fixture_types_that_trade_names_under_their_fixtures_land() {
    let dimmer = || fixture::ChannelMap::new(1, vec![(0, fixture::Attribute::Dimmer)]);
    let kind = |name: &str, aliases: &[&str]| fixture::FixtureType {
        aliases: aliases.iter().map(|alias| (*alias).to_string()).collect(),
        ..fixture::FixtureType::new(name, "1ch", dimmer())
    };
    let rig = |types: &[fixture::FixtureType], patched: &str| {
        let mut actions: Vec<ProjectAction> = vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Lights"),
            }
            .into(),
        ];
        actions.extend(
            types
                .iter()
                .map(|t| fixture::FixtureAction::AddType { fixture_type: t.clone() }.into()),
        );
        let fixture = fixture::Fixture {
            chan: 5,
            fixture_type: patched.into(),
            mode: "1ch".into(),
            name: String::new(),
        };
        actions.push(
            patch::PatchAction::AddFixture {
                fixture,
                address: None,
                force: true,
            }
            .into(),
        );
        actions.push(
            patch::PatchAction::AddFixtureGroup {
                group: patch::Group {
                    name: "Front".into(),
                    chans: vec![5],
                },
            }
            .into(),
        );
        ProjectState::default().apply_all(&actions).expect("a rig")
    };
    let cases = [
        (
            "renamed, its alias kept",
            rig(&[kind("Par", &["Uking"])], "Par"),
            rig(&[kind("Wash", &["Uking"])], "Wash"),
        ),
        (
            "aliases traded",
            rig(&[kind("Par", &["Uking"]), kind("Wash", &["Chauvet"])], "Par"),
            rig(&[kind("Par", &["Chauvet"]), kind("Wash", &["Uking"])], "Par"),
        ),
        (
            "become another's alias",
            rig(&[kind("Par", &[]), kind("Wash", &[])], "Par"),
            rig(&[kind("Wash", &["Par"])], "Par"),
        ),
    ];
    for (case, from, to) in cases {
        let actions = import(&to_text(&to), &from).unwrap();
        assert_eq!(from.apply_all(&actions).unwrap(), to, "{case}");
        assert!(
            actions
                .iter()
                .all(|action| matches!(action, ProjectAction::Fixture(_) | ProjectAction::Patch(_))),
            "{case}: the rig alone, {actions:?}"
        );
    }
    // One renamed that nothing waits for is still edited, not put in again.
    let (from, to) = (rig(&[kind("Par", &[])], "Par"), rig(&[kind("Wash", &[])], "Wash"));
    assert_eq!(
        import(&to_text(&to), &from).unwrap().len(),
        3,
        "added, the fixture moved to it, the old one gone"
    );
}

#[test]
fn lighting_the_contracts_would_refuse_is_refused_with_their_reason() {
    let song = song();
    let text = to_text(&song);
    let refused = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        match import(&text.replacen(from, to, 1), &song) {
            Err(TextError { problem, .. }) => problem,
            Ok(actions) => panic!("{to} was taken: {actions:?}"),
        }
    };
    assert!(matches!(
        refused("fade_secs 2.5", "fade_secs -1"),
        Problem::Refused {
            why: project::ProjectError::Show(show::ShowError::BadTime { .. })
        }
    ));
    assert!(matches!(
        refused("fixture_type \"Par\", gel", "fixture_type \"Mover\", gel"),
        Problem::Refused {
            why: project::ProjectError::Patch(patch::PatchError::Fixture(fixture::FixtureError::NoSuchType { .. }))
        }
    ));
    assert!(matches!(
        refused("{start_channel 8, universe 1}", "{start_channel 510, universe 1}"),
        Problem::Refused {
            why: project::ProjectError::Patch(patch::PatchError::PastTheUniverse { chan: 2, .. })
        }
    ));
    assert!(matches!(
        refused("chans (2 1)", "chans (2 9)"),
        Problem::Refused {
            why: project::ProjectError::Patch(patch::PatchError::NoSuchFixture { chan: 9 })
        }
    ));
    assert_eq!(
        refused("gel \"R02\"", "gell \"R02\""),
        Problem::UnknownField { name: "gell".into() }
    );
    assert!(matches!(
        refused("{list 1, id 2,", "{list 4, id 2,"),
        Problem::NotKept { what: "cue", .. }
    ));
    // A type a fixture uses can't go from the text either.
    let typeless = text.replace(text.lines().find(|l| l.contains("\"Uking Par\"")).unwrap(), "");
    assert!(matches!(
        import(&typeless, &song),
        Err(TextError {
            problem: Problem::Refused {
                why: project::ProjectError::Patch(patch::PatchError::Fixture(fixture::FixtureError::NoSuchType { .. }))
            },
            ..
        })
    ));
}

#[test]
fn a_lighting_items_timeline_is_its_items_data_and_an_edit_to_it_is_its_contracts() {
    use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem, LightingItemAction};
    let timeline = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: [(
            ClipId(1),
            Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: "warm".into() }),
        )]
        .into(),
    };
    let song = song()
        .apply(
            &ItemAction::AddItem {
                item: timeline.item(ItemId(40), TrackId(1), 0.0, 2.0),
            }
            .into(),
        )
        .unwrap();
    let text = to_text(&song);
    assert_eq!(from_text(&text), Ok(song.clone()), "written and read back");
    let muted = LightingItemAction::EditLighting {
        id: ItemId(40),
        edit: Edit::SetLaneMuted {
            lane: LaneId(1),
            muted: true,
        },
    };
    let theirs: Vec<ProjectAction> = muted
        .to_item_actions(&song.items)
        .unwrap()
        .into_iter()
        .map(ProjectAction::from)
        .collect();
    let edited = song.apply_all(&theirs).unwrap();
    assert_eq!(
        import(&to_text(&edited), &song),
        Ok(theirs),
        "the text's edit is the lighting contract's own"
    );
}

#[test]
fn a_lighting_clips_matricks_and_fan_are_written_and_read_back() {
    use lighting_item::{
        Clip, ClipContent, ClipFan, ClipId, Direction, Edit, FromTo, Lane, LaneId, LightingItem, LightingItemAction, TimingOverride, Trick,
    };
    let chase = ClipContent::Effect {
        effect: "chase".into(),
        bars: Some(2.0),
        params: Default::default(),
        tricks: Some(vec![Trick::Shuffle(3), Trick::OnAxis(patch::Axis::Y, Box::new(Trick::Wings(2)))]),
        trick_preset: Some("Pairs".into()),
        timing: TimingOverride {
            phase_x: Some(FromTo { from: 0.0, to: 360.0 }),
            speed: Some(FromTo { from: 120.0, to: 90.0 }),
            direction: Some(Direction::Bounce),
            ..TimingOverride::default()
        },
    };
    let timeline = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: [(
            ClipId(1),
            Clip {
                fan: Some(ClipFan {
                    fade: FromTo { from: 0.0, to: 1.0 },
                    delay: FromTo { from: 2.0, to: 0.0 },
                    tricks: vec![Trick::Mirror],
                }),
                ..Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, chase)
            },
        )]
        .into(),
    };
    let song = song()
        .apply(
            &ItemAction::AddItem {
                item: timeline.item(ItemId(40), TrackId(1), 0.0, 2.0),
            }
            .into(),
        )
        .unwrap();
    let text = to_text(&song);
    assert!(text.contains("on y (wings 2)"), "the chain is written as text");
    assert_eq!(from_text(&text), Ok(song.clone()), "written and read back");
    let retimed = LightingItemAction::EditLighting {
        id: ItemId(40),
        edit: Edit::SetEffectTiming {
            clip: ClipId(1),
            timing: TimingOverride::default(),
        },
    };
    let theirs: Vec<ProjectAction> = retimed
        .to_item_actions(&song.items)
        .unwrap()
        .into_iter()
        .map(ProjectAction::from)
        .collect();
    let edited = song.apply_all(&theirs).unwrap();
    assert_eq!(
        import(&to_text(&edited), &song),
        Ok(theirs),
        "the text's edit is the lighting contract's own"
    );
}

#[test]
fn the_rest_of_the_songs_state_is_edited_one_action_each() {
    use automation::{AutomationItemAction as A, AutomationItemId};
    use marker::{PointOfInterestAction as P, TrackMarkAction as T};
    use vocal_leveling::{LevelerAction as L, Stage};
    let song = song();
    let text = to_text(&song);
    let edit = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        import(&text.replacen(from, to, 1), &song)
    };
    assert_eq!(
        edit("note \"leave the flam\"", "note \"keep the flam\""),
        Ok(vec![
            T::SetTrackRegionNote {
                track: TrackId(2),
                id: MarkId(30),
                note: "keep the flam".into()
            }
            .into()
        ])
    );
    assert_eq!(
        edit("done false", "done true"),
        Ok(vec![
            P::SetPointOfInterestDone {
                id: MarkId(32),
                done: true
            }
            .into()
        ])
    );
    let changed = edit("{at 8, key {minor false, root 0,", "{at 8, key {minor false, root 2,").unwrap();
    assert!(
        matches!(
            changed.as_slice(),
            [ProjectAction::SongKey(song_key::SongKeyAction::SetKeyChange { .. })]
        ),
        "{changed:?}"
    );
    let charted = edit("| C | G |", "| C | D |").unwrap();
    assert!(
        matches!(
            charted.as_slice(),
            [ProjectAction::SongChart(song_chart::SongChartAction::SetChart { .. })]
        ),
        "{charted:?}"
    );
    assert_eq!(
        edit("live-tracks (3)", "live-tracks ()"),
        Ok(vec![
            render_ahead::LiveTrackAction::SetTrackRenderLive {
                track: TrackId(3),
                live: false
            }
            .into()
        ])
    );
    assert_eq!(
        edit("{id 1, at 4, envelope 1", "{id 1, at 6, envelope 1"),
        Ok(vec![
            A::MoveAutomationItem {
                id: AutomationItemId(1),
                at: 6.0
            }
            .into()
        ])
    );
    assert_eq!(
        edit("gate {amount_percent 50, on false}", "gate {amount_percent 75, on false}"),
        Ok(vec![
            L::SetLevelerStage {
                track: TrackId(2),
                stage: Some(Stage::Gate),
                on: Some(false),
                amount_percent: Some(75.0)
            }
            .into()
        ])
    );
    let moved = text.replacen("{track 2, id 30,", "{track 9, id 30,", 1);
    assert!(
        matches!(
            import(&moved, &song),
            Err(TextError {
                problem: Problem::NotKept { what: "track mark", .. },
                ..
            })
        ),
        "a mark on a track that isn't there"
    );
    assert!(
        text.contains("chart <<CHART\n| Am | F |\n| C | G |\nCHART\n"),
        "a chart is a heredoc"
    );
    assert!(
        text.contains("light-safety {on_stop \"Hold\", panic false, strobe {enabled false, max_hz 2}, venue_ceiling_hz 22}\n"),
        "{text}"
    );
    assert_eq!(
        edit("{enabled false, max_hz 2}", "{enabled false, max_hz 3}"),
        Ok(vec![
            light_safety::SafetyAction::SetStrobe {
                max_hz: 3.0,
                enabled: false
            }
            .into()
        ])
    );
    assert_eq!(
        edit("panic false", "panic true"),
        Ok(vec![light_safety::SafetyAction::Panic.into()])
    );
    assert!(
        matches!(
            edit("max_hz 2}", "max_hz 30}"),
            Err(TextError {
                problem: Problem::NotKept { what: "light safety", .. },
                ..
            })
        ),
        "a strobe ceiling above the venue's"
    );
}

#[test]
fn a_flat_chain_is_written_as_effects_are_today_and_a_layered_one_round_trips() {
    use effect_chains::{EffectsAction, Owner};
    use signal::{ChainAction, Layer};
    let song = song();
    let text = to_text(&song);
    assert!(text.contains("effects (\n    {id "), "flat chains are `effects` lines: {text}");
    assert!(!text.contains("signal-chains"), "and nothing else");
    assert_eq!(from_text(&text), Ok(song.clone()));
    let add_layer = EffectsAction {
        owner: Owner::Track(TrackId(1)),
        action: ChainAction::AddLayer {
            layer: Layer {
                name: "Parallel".into(),
                gain_db: -6.0,
                ..Layer::default()
            },
            at: None,
        },
    };
    let layered = song.apply(&add_layer.into()).expect("a layer is added");
    let layered_text = to_text(&layered);
    assert!(layered_text.contains("signal-chains (\n    {owner {track 1}"), "{layered_text}");
    assert_eq!(from_text(&layered_text), Ok(layered.clone()));
    let replace = EffectsAction {
        owner: Owner::Track(TrackId(1)),
        action: ChainAction::ReplaceChain {
            chain: layered.effects.chain(Owner::Track(TrackId(1))).expect("its chain").clone(),
        },
    };
    assert_eq!(
        import(&layered_text, &song),
        Ok(vec![replace.into()]),
        "a chain written whole is replaced whole"
    );
    assert_eq!(import(&text, &layered).map(|actions| actions.len()), Ok(1), "and back");
    let broken = text.replacen(
        "effects (",
        "signal-chains (\n    {owner {track 1}, name \"x\", lanes (), colour 3}\n)\neffects (",
        1,
    );
    assert!(matches!(
        from_text(&broken),
        Err(TextError {
            problem: Problem::UnknownField { .. } | Problem::NotKept { .. },
            ..
        })
    ));
}

#[test]
fn an_envelopes_target_reads_from_its_tag_or_its_address() {
    let song = song();
    let text = to_text(&song);
    assert!(text.contains("target @volume(1)"), "a target is written as it was");
    let by_address = text.replacen("target @volume(1)", "target @address{holder {track 1}, parameter \"volume\"}", 1);
    assert_eq!(from_text(&by_address), Ok(song.clone()));
    let nowhere = text.replacen("target @volume(1)", "target @address{holder {track 1}, parameter \"sparkle\"}", 1);
    assert!(matches!(
        from_text(&nowhere),
        Err(TextError {
            problem: Problem::Newer { .. },
            ..
        })
    ));
}

#[test]
fn a_takes_volume_envelope_is_written_by_its_take() {
    let mut envelope = Envelope::new(
        EnvelopeId(9),
        Target::TakeVolume {
            item: ItemId(10),
            lane: comping::LaneId(6),
        },
    );
    envelope.points = vec![Point::new(0.0, 0.5), Point::new(0.5, 1.0)];
    let song = song()
        .apply(&AutomationAction::AddEnvelope { envelope }.into())
        .expect("the take is there");
    let text = to_text(&song);
    assert!(
        text.contains("{id 9, target @take-volume(10 6), points ((0 0.5) (0.5 1))}"),
        "{text}"
    );
    assert_eq!(from_text(&text), Ok(song));
}

#[test]
fn a_fader_scaled_envelope_keeps_its_scaling_and_changing_it_is_one_action() {
    let mut envelope = Envelope::new(
        EnvelopeId(9),
        Target::TakeVolume {
            item: ItemId(10),
            lane: comping::LaneId(6),
        },
    );
    envelope.points = vec![Point::new(0.0, 0.5), Point::new(0.5, 1.0)];
    envelope.scaling = curve::Scaling::Fader;
    let song = song()
        .apply(&AutomationAction::AddEnvelope { envelope }.into())
        .expect("the take is there");
    let text = to_text(&song);
    assert!(text.contains("target @take-volume(10 6), scaling fader, points"), "{text}");
    assert_eq!(from_text(&text), Ok(song.clone()));
    let amplitude = text.replacen(", scaling fader", "", 1);
    assert_eq!(
        import(&amplitude, &song),
        Ok(vec![
            AutomationAction::SetEnvelopeScaling {
                id: EnvelopeId(9),
                scaling: curve::Scaling::Amplitude
            }
            .into()
        ])
    );
}

#[test]
fn a_kit_tracks_kind_is_one_line_edit_and_one_action() {
    let song = song();
    let text = to_text(&song);
    assert!(text.contains("tracks ({track 2, classes (\"Kick\")"), "{text}");
    let marked = text.replacen(
        "tracks ({track 2, classes (\"Kick\")",
        "tracks ({track 2, classes (\"Kick\"), kind \"mic\"",
        1,
    );
    assert_eq!(
        import(&marked, &song),
        Ok(vec![
            editing::EditingAction::SetTrackKind {
                id: editing::EditGroupId(1),
                track: TrackId(2),
                kind: Some(editing::KitKind::Mic)
            }
            .into()
        ])
    );
}

#[test]
fn a_session_written_before_chains_opens_to_the_same_chains_the_signal_actions_build() {
    use effect_chains::{EffectsAction, Owner};
    use signal::{Block, BlockKind, ChainAction, MAIN};
    // As a build from before chains wrote it: each effect an `effects` line.
    let old = "version 1
tracks (
    {id 1, name Vocal}
)
effects (
    {id 7, chain @track(1), effect fts:eq, name EQ, params ((2 0.25))}
    {id 8, chain @track(1), effect clap:com.x.verb, name Verb, on false, wet 0.5}
    {id 9, chain @master, effect fts:limit, name Limit}
)
";
    let opened = from_text(old).expect("the old file reads");
    let add = |owner: Owner, block: Block| -> ProjectAction {
        EffectsAction {
            owner,
            action: ChainAction::AddBlock {
                layer: MAIN.into(),
                block,
                at: None,
            },
        }
        .into()
    };
    let named = |mut block: Block, name: &str| {
        block.name = name.into();
        block
    };
    let mut eq = named(Block::new("7", BlockKind::Signal("eq".into())), "EQ");
    eq.params.insert("2".into(), 0.25);
    let mut verb = named(
        Block::new(
            "8",
            BlockKind::from_processor(&plugin_host::PluginId::parse("clap:com.x.verb").unwrap(), String::new()),
        ),
        "Verb",
    );
    (verb.bypass, verb.wet) = (true, 0.5);
    let limit = named(Block::new("9", BlockKind::Signal("limit".into())), "Limit");
    let built = ProjectState::default()
        .apply_all(&[
            track::TrackAction::AddTrack {
                track: track::Track::new(TrackId(1), "Vocal"),
            }
            .into(),
            add(Owner::Track(TrackId(1)), eq),
            add(Owner::Track(TrackId(1)), verb),
            add(Owner::Master, limit),
        ])
        .expect("built by chain actions");
    assert_eq!(opened.effects, built.effects);
    assert_eq!(from_text(&to_text(&opened)), Ok(opened), "and it writes back to itself");
}

#[test]
fn a_session_with_an_old_delay_keeps_its_times_and_writes_them_down() {
    use effect_chains::Owner;
    let old = "version 1
tracks (
    {id 1, name Vocal}
)
effects (
    {id 7, chain @track(1), effect fts:delay, name Echo, params ((1 0.4))}
)
";
    let opened = from_text(old).expect("the old file reads");
    let of = |project: &ProjectState| {
        project.effects.chain(Owner::Track(TrackId(1))).expect("its chain").lanes[0].blocks[0]
            .params
            .clone()
    };
    let params = of(&opened);
    assert_eq!(
        (params["1"], params["3"], params["4"], params["5"]),
        (0.4, 0.0, 0.5, 0.5),
        "milliseconds, as it was"
    );
    let text = to_text(&opened);
    assert!(text.contains("(3 0"), "{text}");
    assert_eq!(from_text(&text), Ok(opened));
    // A layered chain is written whole, a block at a time: one that leaves
    // its times out is an old one there too.
    let layered = old.replace(
        "effects (
    {id 7, chain @track(1), effect fts:delay, name Echo, params ((1 0.4))}
)",
        r#"signal-chains (
    {owner {track 1}, name "Vocal", lanes ({name "Main", blocks ({id "7", kind {signal "delay"}, params {"1" 0.4}})} {name "Wet", blocks ()})}
)"#,
    );
    let params = of(&from_text(&layered).expect("the layered file reads"));
    assert_eq!((params["1"], params["3"], params["4"]), (0.4, 0.0, 0.5));
}

/// Effects written twice for one track are refused as that, with both lines
/// (a chain written by hand beside the track's own `effects`).
#[test]
fn a_tracks_effects_in_two_places_are_named() {
    let text = to_text(&song());
    let flat = text.lines().position(|line| line == "effects (").expect("its effects") as u32 + 2;
    let chain = "{owner {track 1}, name \"Extra\", lanes ({name \"Main\", blocks ({id \"99\", kind {signal \"delay\"}})})}";
    let error = refusal(&format!("{text}signal-chains (\n    {chain}\n)\n"));
    assert_eq!(error.problem, Problem::EffectsTwice { first: flat }, "{error}");
    assert_eq!(error.line as usize, text.lines().count() + 2, "{error}");
}

/// A chain that breaks a rule of its own says which.
#[test]
fn a_chain_refused_says_the_chains_reason() {
    let good = to_text(&ProjectState::from_parts([Track::new(TrackId(1), "One")], []));
    let layer = |id| format!("{{name \"Main\", blocks ({{id \"{id}\", kind {{signal \"delay\"}}}})}}");
    let lanes = format!("{} {}", layer(7), layer(8));
    let error = refusal(&format!(
        "{good}signal-chains (\n    {{owner {{track 1}}, name \"One\", lanes ({lanes})}}\n)\n"
    ));
    assert!(matches!(error.problem, Problem::Refused { .. }), "{error}");
    assert!(error.to_string().contains("Main"), "it names the layer: {error}");
}

#[test]
fn an_old_texts_envelope_mode_becomes_its_tracks_mode() {
    let song = song();
    let text = to_text(&song);
    assert!(text.contains("automation-modes (\n    {owner @track(1), mode latch}\n)"), "{text}");
    // As written before modes were the track's: on the envelope itself.
    let old = text
        .replacen("automation-modes (\n    {owner @track(1), mode latch}\n)\n", "", 1)
        .replacen("{id 1, target @volume(1),", "{id 1, target @volume(1), mode latch,", 1);
    assert_eq!(from_text(&old), Ok(song.clone()));
    assert_eq!(import(&old, &song), Ok(vec![]), "nothing to change");
}

/// A song as the first build with a `.session` text wrote it (the writer of
/// cd405e9188, 2026-11-30): sections since then missing, an envelope with
/// its mode on it, its points numbered by their place, its target by name.
#[test]
fn the_oldest_saved_songs_envelopes_open_and_play_the_same() {
    let old = "// A Studio session. Edit it and import it: what changed is applied as one undo step.
version 1
tempo {bpm 120, signature 4/4}
tempo-changes ()
master {}
tracks (
    {id 1, name One}
    {id 2, name Two}
)
items (
    {id 5, track 1, kind midi, at 0, length 4}
)
markers ()
regions ()
ruler-lanes ()
sends (
    {id 3, from 1, to @track(2)}
)
effects (
    {id 7, chain @track(1), effect fts:eq, name EQ}
)
envelopes (
    {id 1, target @volume(1), mode read, visible true, arm true, height 90, points ((0 1) (1.5 0.5 bezier -0.6) (3 0.25 square) (4 1))}
    {id 2, target @mute(2), points ((0 0 square) (2 1 square))}
    {id 3, target @send-pan(3), points ((0 -0.5))}
    {id 4, target @item-volume(5), points ((0 0.5) (4 1))}
    {id 5, target @master-pan, points ((0 0.25))}
    {id 6, target @parameter(7 2), points ((0 0.1) (4 0.9))}
    {id 7, target @other(1 \"PITCHENV\"), points ((0 1))}
)
";
    let opened = from_text(old).expect("the old song opens");
    let envelopes = opened.automation.envelopes();
    assert_eq!(envelopes.len(), 7);
    let volume = &envelopes[0];
    assert_eq!(
        opened.mode_for(&volume.target),
        automation::Mode::Read,
        "the mode is its track's now"
    );
    assert!(volume.visible && volume.armed && volume.height == Some(90));
    let numbers: Vec<u64> = volume.point_ids.iter().map(|id| id.0).collect();
    assert_eq!(numbers, [1, 2, 3, 4]);
    let points = [
        Point::new(0.0, 1.0),
        Point {
            shape: curve::Shape::Bezier,
            tension: -0.6,
            ..Point::new(1.5, 0.5)
        },
        Point {
            shape: curve::Shape::Square,
            ..Point::new(3.0, 0.25)
        },
        Point::new(4.0, 1.0),
    ];
    assert_eq!(volume.points, points);
    let targets = [
        Target::Mute(TrackId(2)),
        Target::SendPan(routing::SendId(3)),
        Target::ItemVolume(ItemId(5)),
        Target::MasterPan,
        Target::Parameter {
            slot: effect_chains::BlockId(7),
            index: 2,
        },
        Target::Other {
            track: TrackId(1),
            name: "PITCHENV".into(),
        },
    ];
    for (envelope, target) in envelopes[1..].iter().zip(targets) {
        assert_eq!(envelope.target, target.address());
    }
    assert_eq!(from_text(&to_text(&opened)), Ok(opened), "saved by today's Session, the same song");
}

#[test]
fn point_ids_out_of_their_first_order_are_written_and_read_back() {
    use automation::{Placement, PointId};
    let moved = song()
        .apply_all(&[
            AutomationAction::MovePoint {
                id: EnvelopeId(1),
                point: PointId(1),
                to: Point::new(3.0, 0.25),
            }
            .into(),
            AutomationAction::SetEnvelopePlacement {
                id: EnvelopeId(1),
                placement: Placement::OverMedia,
            }
            .into(),
            AutomationAction::SetEnvelopeBypassed {
                id: EnvelopeId(1),
                bypassed: true,
            }
            .into(),
        ])
        .expect("the moves fit");
    let text = to_text(&moved);
    assert!(
        text.contains("point-ids (2 1)") && text.contains("placement over-media") && text.contains("bypass true"),
        "{text}"
    );
    assert_eq!(from_text(&text), Ok(moved.clone()));
    // Moving the point back in the text is one action on that point.
    let back = to_text(&song());
    assert_eq!(
        import(&back, &moved).map(|actions| actions.len()),
        Ok(3),
        "the placement, the bypass and the point (its ids back in order)"
    );
}

#[test]
fn who_wrote_a_point_is_written_and_read_back() {
    let written = song()
        .apply_all(&[
            AutomationAction::WriteAuthored {
                id: EnvelopeId(1),
                author: automation::Author::Leveler,
                points: vec![Point::new(5.0, 0.5), Point::new(6.0, 0.25)],
                keep_user_edits: true,
            }
            .into(),
            AutomationAction::WriteAuthored {
                id: EnvelopeId(1),
                author: automation::Author::Agent("helper \"one\"".into()),
                points: vec![Point::new(8.0, 0.75)],
                keep_user_edits: true,
            }
            .into(),
        ])
        .expect("the writes fit");
    let text = to_text(&written);
    assert!(text.contains("authors ((3 leveler) (4 leveler) (5 agent "), "{text}");
    assert_eq!(from_text(&text), Ok(written.clone()));
    assert!(import(&text, &song()).is_ok_and(|actions| !actions.is_empty()));
}

#[test]
fn a_light_show_file_takes_the_lighting_and_joining_gives_the_song_back() {
    use crate::light_show::{choosing, chosen, join, split};
    let text = "version 1\ntempo {bpm 120, signature 4/4}\ntracks (\n    {id 1, name Drums}\n    {id 2, name Lights}\n)\nitems (\n    {id 10, track 1, kind audio, at 0, length 2, data {source \"kick.wav\"}}\n    {id 11, track 2, kind lighting, at 0, length 2}\n)\n";
    let lit = from_text(text)
        .expect("the song reads")
        .apply_all(&lighting_actions())
        .expect("lit");
    let (song, show) = split(&lit);
    assert!(song.tracks.get(TrackId(2)).is_none() && song.tracks.get(TrackId(1)).is_some());
    assert!(show.tracks.get(TrackId(2)).is_some() && show.tracks.get(TrackId(1)).is_none());
    assert_eq!(show.items.all().len(), 1);
    assert_eq!(show.show, lit.show);
    assert_eq!(song.show, show::ShowDocument::default());
    let song_text = to_text(&song);
    let joined = join(&song_text, &to_text(&show)).expect("joins");
    assert_eq!(from_text(&joined).expect("the joined song reads"), lit);
    let named = choosing(&song_text, "Recital 2026");
    assert!(named.contains("\nlight-show \"Recital 2026\"\n"));
    // Another chosen takes its line's place: a second line is no session text.
    assert_eq!(choosing(&choosing(&song_text, "Rehearsal"), "Recital 2026"), named);
    assert_eq!(chosen(&named), (Some("Recital 2026".to_string()), song_text));
}

#[test]
fn a_folder_holding_only_the_shows_tracks_goes_with_them() {
    let text = "version 1\ntempo {bpm 120, signature 4/4}\ntracks (\n    {id 1, name Drums}\n    {id 2, name Ignition}\n    {id 3, name Looks, parent 2}\n)\nitems (\n    {id 10, track 1, kind audio, at 0, length 2, data {source \"kick.wav\"}}\n    {id 11, track 3, kind lighting, at 0, length 2}\n)\n";
    let song = from_text(text).expect("the song reads");
    let (rest, show) = crate::light_show::split(&song);
    assert!(show.tracks.get(TrackId(2)).is_some() && show.tracks.get(TrackId(3)).is_some());
    assert!(rest.tracks.get(TrackId(2)).is_none() && rest.tracks.get(TrackId(1)).is_some());
    let joined = crate::light_show::join(&to_text(&rest), &to_text(&show)).expect("joins");
    assert_eq!(from_text(&joined).expect("reads"), song);
}

/// The show's folder in the song's Utility folder (#668), beside a track
/// that's the song's: the show still has its own file, and joined it's in
/// the folder again, which is the song's own.
#[test]
fn the_show_in_the_utility_folder_is_still_in_its_own_file() {
    let text = "version 1\ntempo {bpm 120, signature 4/4}\ntracks (\n    {id 1, name Drums}\n    {id 2, name Utility, mute true}\n    {id 5, name Patches, parent 2}\n    {id 3, name Ignition, parent 2}\n    {id 4, name Looks, parent 3}\n    {id 6, name Keys}\n)\nitems (\n    {id 10, track 1, kind audio, at 0, length 2, data {source \"kick.wav\"}}\n    {id 11, track 4, kind lighting, at 0, length 2}\n    {id 12, track 5, kind patch-change, at 0, length 2}\n)\n";
    let song = from_text(text).expect("the song reads");
    let (rest, show) = crate::light_show::split(&song);
    let ids = |state: &ProjectState| -> Vec<u64> { state.tracks.all().iter().map(|t| t.id.0).collect() };
    assert_eq!(ids(&rest), [1, 2, 5, 6]);
    assert_eq!(ids(&show), [2, 3, 4]);
    assert_eq!(show.items.all().len(), 1);
    let joined = crate::light_show::join(&to_text(&rest), &to_text(&show)).expect("joins");
    assert_eq!(from_text(&joined).expect("reads"), song);
}

#[test]
fn what_is_in_the_ignition_folder_is_the_shows_midi_and_all() {
    let text = "version 1\ntempo {bpm 120, signature 4/4}\ntracks (\n    {id 1, name Drums}\n    {id 2, name Ignition}\n    {id 3, name Looks, parent 2}\n    {id 4, name \"Drum hits\", parent 2}\n    {id 5, name Kick, parent 4}\n)\nitems (\n    {id 10, track 1, kind audio, at 0, length 2, data {source \"kick.wav\"}}\n    {id 11, track 3, kind lighting, at 0, length 2}\n    {id 12, track 5, kind midi, at 0, length 2}\n)\nsignal-chains (\n    {owner {track 1}, name \"track 1\", bypass true, inputs 2, lanes ({name \"Main\", blocks (), gain_db 0, input (0 1), mute false, output 0}), outputs 2}\n    {owner {track 2}, name \"track 2\", bypass true, inputs 2, lanes ({name \"Main\", blocks (), gain_db 0, input (0 1), mute false, output 0}), outputs 2}\n    {owner {track 3}, name \"track 3\", bypass true, inputs 2, lanes ({name \"Main\", blocks (), gain_db 0, input (0 1), mute false, output 0}), outputs 2}\n    {owner {track 4}, name \"track 4\", bypass true, inputs 2, lanes ({name \"Main\", blocks (), gain_db 0, input (0 1), mute false, output 0}), outputs 2}\n    {owner {track 5}, name \"track 5\", bypass true, inputs 2, lanes ({name \"Main\", blocks (), gain_db 0, input (0 1), mute false, output 0}), outputs 2}\n)\n";
    let song = from_text(text).expect("the song reads");

    // Every track with a chain of its own, as an imported song has them.
    assert_eq!(song.effects.chains().len(), 5);
    let (rest, show) = crate::light_show::split(&song);
    assert_eq!(rest.tracks.all().len(), 1);
    assert_eq!(show.tracks.all().len(), 4);
    let joined = crate::light_show::join(&to_text(&rest), &to_text(&show)).expect("joins");
    assert_eq!(from_text(&joined).expect("reads"), song);
}

/// The MIDI port is beside the number; a session from before it was, or a
/// REAPER project's, has the number alone and opens as it did.
#[test]
fn a_midi_port_is_written_beside_its_number_and_a_number_alone_still_reads() {
    let keys = |input: &str| {
        let text = to_text(&ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []));
        text.replace("{id 1, name Keys}", &format!("{{id 1, name Keys, {input}}}"))
    };
    let before = from_text(&keys("input @midi{device 2, channel 1}, midi-out {device 3}")).expect("an old session opens");
    assert_eq!(
        before.mixer.strip(TrackId(1)).input,
        Some(Input::Midi {
            device: Some(2),
            channel: Some(1)
        })
    );
    assert_eq!(before.mixer.ports(TrackId(1)), &TrackPorts::default());
    assert!(
        to_text(&before).contains("input @midi{device 2, channel 1}, midi-out {device 3}"),
        "and is written as it was"
    );

    let line = r#"input @midi{device 2, port "in:Keystation 61", name "Keystation 61", channel 1}, midi-out {device 3, port "out:Synth", name "Synth"}"#;
    let kept = from_text(&keys(line)).unwrap();
    let ports = TrackPorts {
        input: Some(MidiPort::new("in:Keystation 61", "Keystation 61")),
        output: Some(MidiPort::new("out:Synth", "Synth")),
    };
    assert_eq!(kept.mixer.ports(TrackId(1)), &ports);
    assert!(to_text(&kept).contains(line), "{}", to_text(&kept));
    // A port picked again for the same number is one edit, not a rebuild.
    let moved = keys(&line.replace("Keystation 61", "Launchpad"));
    assert_eq!(import(&moved, &kept).unwrap().len(), 1);

    // By hand, a name alone will do; a port with no device's number won't.
    let named = from_text(&keys("input @midi{device 0, name Launchpad}")).unwrap();
    assert_eq!(named.mixer.ports(TrackId(1)).input, Some(MidiPort::new("", "Launchpad")));
    let refused = from_text(&keys("input @midi{name Launchpad}"));
    assert!(
        matches!(
            refused,
            Err(TextError {
                problem: Problem::NotKept { what: "track", .. },
                ..
            })
        ),
        "{refused:?}"
    );
}

#[test]
fn a_stereo_input_is_written_as_its_left_channel_and_read_back() {
    let mut text = to_text(&ProjectState::from_parts([Track::new(TrackId(1), "Keys")], []));
    text = text.replace("{id 1, name Keys}", "{id 1, name Keys, input @stereo(2)}");
    let read = from_text(&text).unwrap();
    assert_eq!(read.mixer.strip(TrackId(1)).input, Some(Input::Stereo { channel: 2 }));
    assert!(to_text(&read).contains("input @stereo(2)"), "{}", to_text(&read));
    assert_eq!(from_text(&to_text(&read)).unwrap(), read);
}

mod conformance;
mod old_session_sync;

/// A song whose chart is typed: a verse that is region 4, two bars, the
/// second's chord pushed and accented.
fn typed_chart() -> chart_document::ChartDocument {
    use chart_document::{Bar, BarId, Chord, ChordId, Event, Header, Length, Marks, Push, Section, SectionId};
    let chord = |id, symbol: &str, push: Option<Push>, accent| {
        Event::Chord(Chord {
            id: ChordId(id),
            symbol: symbol.into(),
            length: Length::default(),
            push,
            marks: Marks {
                accent,
                ..Marks::default()
            },
            cue: None,
        })
    };
    chart_document::ChartDocument {
        header: Header {
            title: "Steady".into(),
            key: Some("G".into()),
            tempo: Some(92.0),
            meter: (4, 4),
            count_in: 1,
            settings: vec![("repeat_chord_symbols".into(), "clusters".into())],
            ..Header::default()
        },
        sections: vec![Section {
            id: SectionId(1),
            region: MarkId(4),
            note: Some("keys only".into()),
            key: None,
            bars: vec![
                Bar {
                    id: BarId(10),
                    events: vec![chord(100, "G", None, false)],
                    meter: None,
                    before: vec!["dyn mp".into()],
                },
                Bar {
                    id: BarId(11),
                    events: vec![
                        chord(101, "C", Some(Push::eighth()), true),
                        Event::Rest {
                            length: Length("_2".into()),
                        },
                    ],
                    meter: None,
                    before: vec![],
                },
            ],
            after: vec![],
            link: None,
        }],
        contents: vec![],
    }
}

#[test]
fn a_typed_chart_is_written_field_by_field_and_reads_back() {
    let mut song = ProjectState::default();
    song.chart.document = Some(typed_chart());
    let text = to_text(&song);
    assert!(text.contains("chart-header {"), "{text}");
    assert!(text.contains("chart-sections (\n    {id 1, bars ("), "a section a line:\n{text}");
    assert!(text.contains("region 4}\n)"), "its region by id:\n{text}");
    assert!(text.contains("push {amount \"'\", early true}"), "the push its own field:\n{text}");
    assert!(text.contains("marks {accent true,"), "the accent its own field:\n{text}");
    assert_eq!(from_text(&text).expect("reads back").chart, song.chart);
    assert_eq!(import(&text, &song), Ok(vec![]), "its own text changes nothing");
}

#[test]
fn a_typed_chart_changed_in_the_text_is_imported_as_its_action() {
    let mut song = ProjectState::default();
    song.chart.document = Some(typed_chart());
    let text = to_text(&song);
    let changed = text.replacen("symbol \"C\"", "symbol \"Cmaj7\"", 1);
    assert_ne!(changed, text, "the chord is written as `symbol \"C\"`:\n{text}");
    let actions = import(&changed, &song).expect("imports");
    let mut want = typed_chart();
    want.sections[0].bars[1].events[0] = match &want.sections[0].bars[1].events[0] {
        chart_document::Event::Chord(chord) => chart_document::Event::Chord(chart_document::Chord {
            symbol: "Cmaj7".into(),
            ..chord.clone()
        }),
        other => other.clone(),
    };
    assert_eq!(
        actions,
        vec![ProjectAction::SongChart(song_chart::SongChartAction::SetDocument {
            document: want
        })]
    );
    let cleared = text
        .lines()
        .filter(|line| !line.starts_with("chart-header"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(from_text(&cleared).is_err(), "sections with no header before them are refused");
}

#[test]
fn an_item_that_plays_backwards_is_cut_at_either_end_by_its_text() {
    let whole = Item {
        offset: 2.0,
        rate: 2.0,
        reversed: true,
        ..Item::new(ItemId(1), TrackId(1), "audio", 4.0, 3.0)
    };
    let holding = |item: Item| ProjectState::from_parts([track::Track::new(TrackId(1), "Vox")], [item]);
    let from = holding(whole.clone());
    for (position, length, offset) in [
        (4.0, 2.0, 4.0),
        (5.0, 2.0, 2.0),
        (4.5, 1.0, 5.0),
        (4.0, 4.0, 0.0),
        (9.0, 1.0, 3.0),
        (4.0, 4.0, 2.0),
        (0.0, 9.0, 2.0),
    ] {
        let to = holding(Item {
            position,
            length,
            offset,
            ..whole.clone()
        });
        let edits = crate::diff::changes(&from, &to);
        // In place: taken out and put in again, what hangs on it would go.
        let anew = |edit: &ProjectAction| {
            matches!(
                edit,
                ProjectAction::Item(ItemAction::RemoveItem { .. } | ItemAction::AddItem { .. })
            )
        };
        assert!(!edits.iter().any(anew), "to {position}, {length} s, from {offset}: {edits:?}");
        assert_eq!(from.apply_all(&edits).as_ref(), Ok(&to), "to {position}, {length} s, from {offset}");
    }
}

#[test]
fn an_item_shortened_under_its_old_fades_by_its_text_is_cut() {
    let whole = Item {
        offset: 2.0,
        fade_in: item::Fade::linear(1.0),
        fade_out: item::Fade::linear(2.0),
        snap_offset: 0.5,
        ..Item::new(ItemId(1), TrackId(1), "audio", 4.0, 4.0)
    };
    let holding = |item: Item| ProjectState::from_parts([track::Track::new(TrackId(1), "Vox")], [item]);
    let from = holding(whole.clone());
    for (length, rate, fades) in [(1.0, 1.0, 0.25), (1.0, 2.0, 0.5), (3.0, 1.0, 0.0), (8.0, 0.5, 4.0)] {
        let to = holding(Item {
            length,
            rate,
            fade_in: item::Fade::linear(fades),
            fade_out: item::Fade::linear(fades),
            ..whole.clone()
        });
        let edits = crate::diff::changes(&from, &to);
        let anew = |edit: &ProjectAction| {
            matches!(
                edit,
                ProjectAction::Item(ItemAction::RemoveItem { .. } | ItemAction::AddItem { .. })
            )
        };
        assert!(!edits.iter().any(anew), "in place: {edits:?}");
        assert_eq!(
            from.apply_all(&edits).as_ref(),
            Ok(&to),
            "{length} s at {rate}, fades of {fades}: {edits:?}"
        );
    }
}

/// A track added that reached the other place before this one heard so: it's
/// there once, with what each changed besides.
#[test]
fn what_both_places_did_is_done_once() {
    let base = song();
    let volume = |id, gain| {
        ProjectAction::from(MixerAction::SetVolume {
            id: TrackId(id).into(),
            gain,
        })
    };
    let added = ProjectAction::from(TrackAction::AddTrack {
        track: Track::new(TrackId(9), "Tuba"),
    });
    let here = base.apply_all(&[added.clone(), volume(1, 0.5)]).unwrap();
    let there = base.apply_all(&[added.clone(), volume(3, 0.5)]).unwrap();
    let both = base.apply_all(&[added, volume(1, 0.5), volume(3, 0.5)]).unwrap();
    assert_eq!(crate::together::states(&base, &here, &there), Some((both, true)));
}

/// The other place gave the song a light show's file, while its lighting
/// changed here: the change isn't in the text put together, and that is said.
#[test]
fn lighting_changed_here_isnt_certain_when_the_other_names_a_show() {
    let base = song();
    let louder = base
        .apply_all(&[MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain: 0.5,
        }
        .into()])
        .unwrap();
    let relit = louder
        .apply_all(&[show::ShowAction::RenameShow { name: "Elsewhere".into() }.into()])
        .unwrap();
    let there = crate::light_show::choosing(&to_text(&crate::light_show::split(&base).0), "Club");
    let certain = |here| crate::together::texts(Some(&to_text(&base)), &to_text(here), &there).1;
    assert!(certain(&louder));
    assert!(!certain(&relit));
}

#[test]
fn an_automation_items_rate_alone_is_an_edit() {
    let before = song();
    let rate = automation::AutomationItemAction::SetAutomationItemRate {
        id: automation::AutomationItemId(1),
        rate: 2.0,
    };
    let after = before.apply(&rate.clone().into()).unwrap();
    assert_eq!(crate::changes(&before, &after), vec![rate.into()]);
}

#[test]
fn automation_item_levels_mode_mute_and_transition_survive_a_diff() {
    use automation::{AutomationItemAction as A, AutomationItemId, Combine};
    let before = song();
    let id = AutomationItemId(1);
    for action in [
        A::SetAutomationItemLevel {
            id,
            baseline: 0.2,
            amplitude: 0.6,
        },
        A::SetAutomationItemCombine { id, combine: Combine::Add },
        A::SetAutomationItemMuted { id, muted: true },
    ] {
        let after = before.apply(&action.clone().into()).unwrap();
        assert_eq!(crate::changes(&before, &after), vec![action.into()]);
    }
    let mut item = *before.automation_items.item(id).unwrap();
    item.transition = 0.012;
    let after = before
        .apply_all(&[A::RemoveAutomationItem { id }.into(), A::AddAutomationItem { item }.into()])
        .unwrap();
    assert_eq!(before.apply_all(&crate::changes(&before, &after)).unwrap(), after);
}

#[test]
fn automation_follows_items_defaults_on_and_remembers_off() {
    let plain = song();
    assert!(!to_text(&plain).contains("leave-points"));
    let off = plain
        .apply(&automation::AutomationAction::SetAutomationFollowsItems { on: false }.into())
        .unwrap();
    assert!(from_text(&to_text(&off)).unwrap().automation.leave_points);
}

#[test]
fn snapshot_rides_survive_reopening_and_restore_a_removed_envelope() {
    use mix_snapshot::{Category, SnapshotAction as S, SnapshotId};
    let id = SnapshotId(55);
    let project = song()
        .apply(
            &S::TakeSnapshot {
                id,
                name: "First rides".into(),
                scope: None,
                only: Some([Category::Automation].into()),
                parent: None,
            }
            .into(),
        )
        .unwrap();
    let changed = project
        .apply(&AutomationAction::RemoveEnvelope { id: EnvelopeId(1) }.into())
        .unwrap();
    let reopened = from_text(&to_text(&changed)).unwrap();
    assert_eq!(reopened.snapshots, changed.snapshots);
    let back = reopened
        .apply(
            &S::RecallSnapshot {
                id,
                scope: None,
                only: None,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(back.automation.get(EnvelopeId(1)), project.automation.get(EnvelopeId(1)));
}

#[test]
fn the_level_a_fader_is_locked_at_reopens_with_it() {
    let track = TrackId(1);
    let original = ProjectState::from_parts([Track::new(track, "Drums")], []);
    for tolerance_lu in [mixer::LEVEL_TOLERANCE, 0.5] {
        let level = mixer::LockedLevel {
            target_lufs: -20.0,
            measured_lufs: -19.94,
            tolerance_lu,
        };
        let lock = |level| MixerAction::SetVolumeLocked {
            id: track.into(),
            locked: true,
            level,
        };
        let locked = original.apply(&lock(Some(level)).into()).unwrap();
        let text = to_text(&locked);
        assert_eq!(from_text(&text).unwrap(), locked, "{text}");
        // And from one level to another, or none, as an edit of the file.
        for to in [
            None,
            Some(mixer::LockedLevel {
                target_lufs: -18.0,
                ..level
            }),
        ] {
            let next = locked.apply(&lock(to).into()).unwrap();
            assert_eq!(locked.apply_all(&crate::changes(&locked, &next)).unwrap(), next);
        }
    }
}

#[test]
fn volume_lock_reopens_with_existing_automation_and_refuses_new_writes() {
    let track = TrackId(1);
    let id = EnvelopeId(1);
    let mut envelope = Envelope::new(id, Target::Volume(track));
    envelope.points.push(Point::new(1.0, 0.75));
    let original = ProjectState::from_parts([Track::new(track, "Drums")], [])
        .apply_all(&[
            AutomationAction::AddEnvelope { envelope }.into(),
            MixerAction::SetVolumeLocked {
                id: track.into(),
                locked: true,
                level: None,
            }
            .into(),
        ])
        .unwrap();
    let reopened = from_text(&to_text(&original)).unwrap();
    assert!(reopened.mixer.strip(track).volume_locked);
    let writing = reopened
        .apply(
            &AutomationAction::SetTrackMode {
                owner: automation::ModeOwner::Track(track),
                mode: Mode::Write,
            }
            .into(),
        )
        .unwrap();
    let ride = writing.automation.get(id).unwrap();
    assert!(writing.plays(ride));
    assert_eq!(writing.mode_for(&ride.target), Mode::Read);
    assert_eq!(writing.mode_for(&Target::Pan(track).into()), Mode::Write);
    assert_eq!(reopened.automation.get(id).unwrap().points[0].value, 0.75);
    ProjectState::default().apply_all(&reopened.building_actions()).unwrap();
    for change in [
        AutomationAction::WritePoints {
            id,
            points: vec![Point::new(2.0, 0.4)],
        },
        AutomationAction::AddPoint {
            id,
            point: Point::new(2.0, 0.3),
        },
    ] {
        assert_eq!(reopened.apply(&change.into()).unwrap_err().to_string(), "Locked");
    }
}

#[test]
fn control_vca_round_trips_the_original_group_and_strip_fields() {
    use group::{Family, GroupAction, GroupId, Role};
    let (lead, member) = (TrackId(1), TrackId(2));
    let id = GroupId(1);
    let project = ProjectState::from_parts([Track::new(lead, "Samples"), Track::new(member, "Snare")], [])
        .apply_all(&[
            RoutingAction::SetParentSend { track: lead, on: false }.into(),
            GroupAction::CreateGroup {
                id,
                name: "Samples".into(),
                linked: Some([Family::Vca].into()),
            }
            .into(),
            GroupAction::AddMember {
                id,
                track: lead,
                role: Role::Lead,
            }
            .into(),
            GroupAction::AddMember {
                id,
                track: member,
                role: Role::Follow,
            }
            .into(),
            MixerAction::SetVolume {
                id: lead.into(),
                gain: 0.5,
            }
            .into(),
            MixerAction::SetMute {
                id: lead.into(),
                muted: true,
            }
            .into(),
            MixerAction::SetSolo { id: lead, soloed: true }.into(),
        ])
        .unwrap();
    let read = from_text(&to_text(&project)).unwrap();
    assert!(read.vca_control(lead));
    assert!(read.vca_muted(member));
    assert!(read.solo_mix().strip(member).soloed);
    assert_eq!(read.mixer.strip(member), Strip::default());
    assert_eq!(read.groups.vca(&read.mixer, member).gain, 0.5);
    assert_eq!(read.groups, project.groups);
}

#[test]
fn track_views_survive_text_and_import_without_changing_the_mix() {
    let before = song();
    let view = track::TrackView {
        name: "Rhythm".into(),
        tracks: vec![TrackId(1), TrackId(2)],
        arrangement: vec![TrackId(1)],
        mixer: vec![TrackId(2)],
        folded: vec![TrackId(1)],
    };
    let saved = before.apply(&MixerAction::SetTrackViews { views: vec![view] }.into()).unwrap();
    let text = to_text(&saved);
    assert_eq!(from_text(&text).unwrap(), saved);
    let changes = import(&text, &before).unwrap();
    assert_eq!(before.apply_all(&changes).unwrap(), saved);
}

#[test]
fn edit_lock_round_trips_and_blocks_changes_to_track_items() {
    let track = TrackId(1);
    let base = ProjectState::from_parts([Track::new(track, "One")], [Item::new(ItemId(1), track, "audio", 0., 2.)]);
    let text = to_text(&base).replace("{id 1, name One}", "{id 1, name One, edit-lock true}");
    let locked = from_text(&text).unwrap();
    assert!(to_text(&locked).contains("edit-lock true"));
    assert!(locked.apply(&ItemAction::RemoveItem { id: ItemId(1) }.into()).is_err());
    assert_eq!(base.apply_all(&import(&text, &base).unwrap()).unwrap(), locked);
}

#[test]
fn how_midi_is_recorded_is_written_when_it_isnt_the_default_and_read_back() {
    let plain = song();
    assert!(!to_text(&plain).contains("quantize"), "the default isn't written");
    let song = plain
        .apply_all(&[
            recording::RecordingAction::SetMidiMerge {
                merge: recording::MidiMerge::TouchReplace,
            }
            .into(),
            recording::RecordingAction::SetInputQuantize {
                quantize: Some(recording::InputQuantize {
                    grid: 320,
                    swing: 0.0,
                    strength: 0.75,
                }),
            }
            .into(),
        ])
        .unwrap();
    let text = to_text(&song);
    assert!(text.contains("midi touch-replace, quantize 320, quantize-strength 0.75}"), "{text}");
    assert_eq!(from_text(&text).unwrap().recording, song.recording);
}
