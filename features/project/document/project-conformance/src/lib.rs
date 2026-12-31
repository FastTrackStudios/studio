//! What every [`Project`] promises: it does exactly what the contract's
//! rule says, a refused action or batch changes nothing, and undo takes
//! back one step (one action, or one batch) and redo brings it back. Each
//! implementation runs them with `project_conformance::suite!(<a way to
//! make an empty one>)`.

use automation::{AutomationAction, Envelope, EnvelopeId, Mode, Target};
use curve::Point;
use effect_chains::old::{EffectId, FxAction, Slot};
use effect_chains::{BlockId, EffectsAction, Owner as Chain, slots::block_of};
use group::{GroupAction, GroupId, Role};
use item::{Fade, Item, ItemAction, ItemError, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use mix_snapshot::{SnapshotAction, SnapshotId};
use mixer::{MixerAction, PanMode, StripId};
use project::{HistoryAction, Project, ProjectAction, ProjectError, ProjectRefusal, ProjectState};
use routing::{RoutingAction, Send, SendId};
use signal::{ChainAction, MAIN};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use timebase::{Timebase, TimebaseAction};
use track::{Track, TrackAction, TrackId};

fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), item::KindValue::Text("kick.wav".into()));
    ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], [kick])
}

/// One of every kind of part's actions, then the items', then removing a
/// track with everything hanging on it.
fn actions() -> Vec<ProjectAction> {
    let mut actions = vec![
        // Items on track 1 keep their beats, so the tempo edits move them.
        TimebaseAction::SetProjectTimebase { timebase: Timebase::Beats }.into(),
        TimebaseAction::SetTrackTimebase {
            track: TrackId(2),
            timebase: Some(Timebase::Time),
        }
        .into(),
        TempoAction::SetTempoAt { at: 0.0, bpm: 96.0 }.into(),
        TempoAction::AddTempoPoint {
            point: TempoPoint {
                signature: Some(TimeSignature::new(6, 8)),
                ..TempoPoint::new(8.0, 120.0)
            },
        }
        .into(),
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(1), 0.5, "=START"),
        }
        .into(),
        MarkerAction::AddRegion {
            region: Region::new(MarkId(2), 1.0, 5.0, "Verse"),
        }
        .into(),
        MarkerAction::SetRegionBounds {
            id: MarkId(2),
            start: 1.0,
            end: 9.0,
        }
        .into(),
        MarkerAction::NameRulerLane {
            lane: 1,
            name: "Sections".into(),
        }
        .into(),
        RoutingAction::AddSend {
            send: Send::to_track(SendId(1), TrackId(1), TrackId(2)),
        }
        .into(),
        RoutingAction::SetSendLevel { id: SendId(1), gain: 0.5 }.into(),
        RoutingAction::SetParentSend {
            track: TrackId(1),
            on: false,
        }
        .into(),
        // What a track is for, and one left to what it holds.
        TrackAction::SetTrackType {
            id: TrackId(2),
            kind: Some(track::TrackKind::Midi),
        }
        .into(),
        TrackAction::SetTrackType {
            id: TrackId(1),
            kind: None,
        }
        .into(),
        // A height saved with the song, and one set back to the look's.
        TrackAction::SetHeight {
            id: TrackId(2),
            height: Some(24),
        }
        .into(),
        TrackAction::SetHeight {
            id: TrackId(1),
            height: Some(120),
        }
        .into(),
        TrackAction::SetHeight {
            id: TrackId(1),
            height: None,
        }
        .into(),
        MixerAction::SetVolume {
            id: TrackId(2).into(),
            gain: 0.25,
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
        MixerAction::SetMute {
            id: StripId::MASTER,
            muted: true,
        }
        .into(),
        on_track_1(ChainAction::AddBlock {
            layer: MAIN.into(),
            block: block("1", "clap:fts.eq", "EQ"),
            at: None,
        }),
        on_track_1(ChainAction::AddBlock {
            layer: MAIN.into(),
            block: block("2", "clap:fts.comp", "Comp"),
            at: Some(0),
        }),
        on_track_1(ChainAction::MoveBlock {
            layer: MAIN.into(),
            block: "2".into(),
            to: 1,
            to_layer: None,
        }),
        on_track_1(ChainAction::SetBlockParameter {
            layer: MAIN.into(),
            block: "1".into(),
            parameter: "3".into(),
            value: 0.75,
        }),
        on_track_1(ChainAction::BypassBlock {
            layer: MAIN.into(),
            block: "2".into(),
            bypass: true,
        }),
        // An old slot action, as a saved history holds it: replayed as the
        // chain change it is.
        FxAction::SetEffectWet { id: BlockId(1), wet: 0.5 }.into(),
        // What only a chain holds: a second layer, on the master.
        EffectsAction {
            owner: Chain::Master,
            action: ChainAction::AddLayer {
                layer: signal::Layer {
                    name: "Parallel".into(),
                    ..signal::Layer::default()
                },
                at: None,
            },
        }
        .into(),
        AutomationAction::AddEnvelope {
            envelope: Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1))),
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
        AutomationAction::AddPoint {
            id: EnvelopeId(1),
            point: Point::new(1.0, 0.5),
        }
        .into(),
        AutomationAction::WritePoints {
            id: EnvelopeId(2),
            points: vec![Point::new(0.0, 0.0), Point::new(2.0, 1.0)],
        }
        .into(),
        AutomationAction::SetEnvelopeMode {
            id: EnvelopeId(1),
            mode: Mode::Latch,
        }
        .into(),
    ];
    actions.extend(lane_actions());
    actions.extend(mixing_actions());
    actions.extend(small_actions());
    actions.extend(editing_actions());
    actions.extend(lighting_actions());
    actions.extend(extra_actions());
    actions.extend(item_actions());
    actions.push(TrackAction::RemoveTrack { id: TrackId(1) }.into());
    actions
}

/// Lanes on track 1 with the kick on one of them, a comp across them;
/// takes on the kick, a take chosen, then exploded to lanes and imploded.
fn lane_actions() -> Vec<ProjectAction> {
    use comping::{Area, CompId, CompingAction as C, Lane, LaneId};
    use project::lanes::{LaneAction, Owner, TakesAction};
    let on = |owner, action| ProjectAction::Lanes(LaneAction { owner, action });
    let (track, kick) = (Owner::Track(TrackId(1)), Owner::Item(ItemId(10)));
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
                lane: Lane::new(LaneId(2), "Take 2"),
                at: None,
            },
        ),
        ItemAction::SetItemLane {
            id: ItemId(10),
            lane: Some(LaneId(1)),
        }
        .into(),
        on(
            track,
            C::CreateComp {
                id: CompId(1),
                name: "C1".into(),
            },
        ),
        on(
            track,
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(0.0, 2.0, LaneId(1)),
            },
        ),
        on(
            track,
            C::AddCompArea {
                comp: CompId(1),
                area: Area::new(2.0, 4.0, LaneId(2)),
            },
        ),
        on(
            track,
            C::SetCompAreaFades {
                comp: CompId(1),
                index: 0,
                fade_in: 0.0,
                fade_out: 0.1,
            },
        ),
        on(
            track,
            C::RenameLane {
                id: LaneId(2),
                name: "Best".into(),
            },
        ),
        ItemAction::SetItemLane {
            id: ItemId(10),
            lane: None,
        }
        .into(),
        on(
            kick,
            C::AddLane {
                lane: Lane::new(LaneId(5), "own"),
                at: None,
            },
        ),
        on(
            kick,
            C::AddLane {
                lane: Lane::new(LaneId(6), "second"),
                at: None,
            },
        ),
        ItemAction::SetTake {
            id: ItemId(10),
            take: item::Take::new(LaneId(6), 0.5, Default::default()),
        }
        .into(),
        ItemAction::RateTake {
            id: ItemId(10),
            lane: LaneId(6),
            rating: Some(item::Rating::Up(2)),
        }
        .into(),
        on(kick, C::PlayLane { lane: LaneId(6) }),
        TakesAction::ExplodeTakes {
            item: ItemId(10),
            new_ids: vec![ItemId(20)],
        }
        .into(),
        TakesAction::ImplodeTakes {
            items: vec![ItemId(10), ItemId(20)],
        }
        .into(),
    ]
}

/// The mixer's newer controls, groups and a VCA, a grouped gesture, and a
/// mix snapshot taken, the mix changed, and the snapshot put back.
fn mixing_actions() -> Vec<ProjectAction> {
    vec![
        MixerAction::SetWidth {
            id: TrackId(1).into(),
            width: 0.5,
        }
        .into(),
        MixerAction::SetPanMode {
            id: TrackId(1).into(),
            mode: Some(PanMode::StereoPan),
        }
        .into(),
        MixerAction::SetColor {
            id: TrackId(2),
            color: Some(0x33_66_99),
        }
        .into(),
        MixerAction::SetIcon {
            id: TrackId(2),
            icon: Some("bass.png".into()),
        }
        .into(),
        MixerAction::SetDefaultPanning {
            mode: PanMode::Classic,
            law: 0.5,
        }
        .into(),
        GroupAction::CreateGroup {
            id: GroupId(1),
            name: "Rhythm".into(),
            linked: None,
        }
        .into(),
        GroupAction::AddMember {
            id: GroupId(1),
            track: TrackId(1),
            role: Role::Lead,
        }
        .into(),
        GroupAction::AddMember {
            id: GroupId(1),
            track: TrackId(2),
            role: Role::Follow,
        }
        .into(),
        GroupAction::CreateGroup {
            id: GroupId(2),
            name: "VCA".into(),
            linked: None,
        }
        .into(),
        GroupAction::AssignVca {
            id: GroupId(2),
            track: TrackId(1),
            lead: true,
        }
        .into(),
        GroupAction::AssignVca {
            id: GroupId(2),
            track: TrackId(2),
            lead: false,
        }
        .into(),
        ProjectAction::Grouped {
            grouped: MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain: 0.5,
            },
        },
        SnapshotAction::TakeSnapshot {
            id: SnapshotId(1),
            name: "Rough".into(),
            scope: None,
            only: None,
            parent: None,
        }
        .into(),
        MixerAction::SetVolume {
            id: TrackId(2).into(),
            gain: 2.0,
        }
        .into(),
        SnapshotAction::RecallSnapshot {
            scope: None,
            id: SnapshotId(1),
            only: None,
        }
        .into(),
        GroupAction::SetGanging { on: false }.into(),
        MixerAction::SetMidiOutput {
            id: TrackId(2),
            output: Some(mixer::MidiOutput {
                device: 3,
                channel: Some(10),
            }),
            port: Some(mixer::MidiPort::new("out:Synth", "Synth")),
        }
        .into(),
        MixerAction::SetNotes {
            id: TrackId(2),
            notes: Some("DI and the 121, blended".into()),
        }
        .into(),
        MixerAction::SetTrim { id: TrackId(2), db: -4.5 }.into(),
    ]
}

/// A marker numbered, a parameter's value let go, an envelope moved to
/// another parameter, a send rerouted, a comp moved.
fn small_actions() -> Vec<ProjectAction> {
    use comping::{CompId, CompingAction};
    use project::lanes::{LaneAction, Owner};
    vec![
        MarkerAction::SetMarkerNumber {
            id: MarkId(1),
            number: Some(4),
        }
        .into(),
        on_track_1(ChainAction::ResetBlockParameter {
            layer: MAIN.into(),
            block: "1".into(),
            parameter: "3".into(),
        }),
        AutomationAction::RemapEnvelope {
            id: EnvelopeId(1),
            to: Target::Pan(TrackId(2)).into(),
        }
        .into(),
        RoutingAction::SetSendRoute {
            id: SendId(1),
            from: TrackId(2),
            to: routing::Destination::Track {
                track: TrackId(1),
                channels: routing::Channels::STEREO,
            },
        }
        .into(),
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(1)),
            action: CompingAction::MoveComp { id: CompId(1), to: 0 },
        }),
    ]
}

/// An edit group of both tracks: its lanes, settings, note map, an event
/// added, marked and moved, a zone added and changed, an event removed.
fn editing_actions() -> Vec<ProjectAction> {
    use editing::{
        ClassLabel, EditGroup, EditGroupId, EditLanes, EditingAction as E, Event, EventId, EventMark, GroupTrack, Patch, Preset, Shift,
        Zone, ZoneChange, ZoneId, ZoneKind, ZoneOrigin,
    };
    let g = EditGroupId(1);
    let mut group = EditGroup::new(g, "Kit", Preset::plain());
    group.tracks = vec![
        GroupTrack::new(TrackId(1), [ClassLabel::new("Kick")]),
        GroupTrack::new(TrackId(2), [ClassLabel::new("Snare")]),
    ];
    group.events = vec![Event::new(EventId::new("k1"), ClassLabel::new("Kick"), 1.0)];
    vec![
        E::AddEditGroup { group }.into(),
        E::SetTrackLanes {
            id: g,
            track: TrackId(1),
            lanes: Some(EditLanes {
                source: comping::LaneId(1),
                edit: comping::LaneId(2),
            }),
        }
        .into(),
        E::RenameEditGroup {
            id: g,
            name: "Drums".into(),
        }
        .into(),
        E::SetSettings {
            id: g,
            patch: Patch {
                grid: Some(16),
                ..Patch::default()
            },
            reset: false,
        }
        .into(),
        E::SetNoteMap {
            id: g,
            set: [(ClassLabel::new("Kick"), 36)].into(),
            clear: false,
        }
        .into(),
        E::AddEvent {
            id: g,
            event: Event::new(EventId::new("s1"), ClassLabel::new("Snare"), 2.0),
        }
        .into(),
        E::MarkEvents {
            id: g,
            ids: vec![EventId::new("s1")],
            mark: EventMark {
                ghost: Some(true),
                ..EventMark::default()
            },
        }
        .into(),
        E::MoveEvent {
            id: g,
            event: EventId::new("k1"),
            to: Shift::By { ms: 5.0 },
        }
        .into(),
        E::AddZone {
            id: g,
            zone: Zone {
                id: ZoneId(1),
                start: 4.0,
                end: 6.0,
                kind: ZoneKind::Fill,
                origin: ZoneOrigin::Manual,
                note: String::new(),
                grid: None,
            },
        }
        .into(),
        E::EditZone {
            id: g,
            zone: ZoneId(1),
            change: ZoneChange {
                origin: Some(ZoneOrigin::Approved),
                ..ZoneChange::default()
            },
        }
        .into(),
        E::RemoveEditEvents {
            id: g,
            ids: vec![EventId::new("k1")],
        }
        .into(),
    ]
}

/// A fixture type, two fixtures patched and hung, a group and a focus
/// point; a show with a cue list, a cue edited and given an effect; and a
/// lighting item on track 2 with a clip, edited as its contract says (an
/// item's data).
fn lighting_actions() -> Vec<ProjectAction> {
    use fixture::{Attribute, ChannelMap, Fixture, FixtureAction as F, FixtureType};
    use lighting_item::{Clip, ClipContent, ClipId, Edit, Lane, LaneId, LightingItem, LightingItemAction};
    use patch::{DmxAddress, FocusPoint, Group, PatchAction as P, Placement, Quat, Vec3};
    use show::{Cue, CueId, CueListId, CueTiming, Json, ShowAction as S};
    let fixture = |chan| Fixture {
        chan,
        fixture_type: "Par".into(),
        mode: "7ch".into(),
        name: String::new(),
    };
    let list = CueListId(1);
    let lit = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Wash")],
        clips: [(
            ClipId(1),
            Clip::new(ClipId(1), LaneId(1), 0.0, 4.0, ClipContent::Look { look: "warm".into() }),
        )]
        .into(),
    };
    let lighting_item = lit.item(ItemId(30), TrackId(2), 0.0, 2.0);
    let mut items = item::Items::default();
    items = items
        .apply(&ItemAction::AddItem {
            item: lighting_item.clone(),
        })
        .expect("a lighting item adds");
    let edit = LightingItemAction::EditLighting {
        id: ItemId(30),
        edit: Edit::SetLaneMuted {
            lane: LaneId(1),
            muted: true,
        },
    };
    let mut actions: Vec<ProjectAction> = vec![
        F::AddType {
            fixture_type: FixtureType::new("Par", "7ch", ChannelMap::new(7, vec![(0, Attribute::Dimmer)])),
        }
        .into(),
        P::AddFixture {
            fixture: fixture(1),
            address: Some(DmxAddress {
                universe: 1,
                start_channel: 1,
            }),
            force: false,
        }
        .into(),
        P::AddFixture {
            fixture: fixture(2),
            address: None,
            force: false,
        }
        .into(),
        P::SetAddresses {
            chan: 2,
            addresses: vec![DmxAddress {
                universe: 1,
                start_channel: 8,
            }],
            force: false,
        }
        .into(),
        P::SetLabel {
            chan: 1,
            label: "SL".into(),
        }
        .into(),
        P::SetPlacement {
            chan: 1,
            placement: Some(Placement {
                position: Vec3 { x: 1.0, y: 2.0, z: 3.0 },
                orientation: Quat {
                    w: 1.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }),
        }
        .into(),
        P::AddFixtureGroup {
            group: Group {
                name: "Front".into(),
                chans: vec![1, 2],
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
        S::AddCue {
            list,
            index: 0,
            cue: Cue::new(CueId(1), "Open"),
        }
        .into(),
        S::SetTiming {
            list,
            cue: CueId(1),
            fade_secs: 2.5,
            timing: CueTiming::default(),
        }
        .into(),
        S::AddPart {
            list,
            cue: CueId(1),
            part: show::effect_part("wave"),
        }
        .into(),
        S::SetTriggers {
            list,
            triggers: vec![Json("{\"at\":\"chorus\"}".into())],
        }
        .into(),
        S::SetLibrary { library: library() }.into(),
        P::SetBindings { bindings: bindings() }.into(),
        ItemAction::AddItem { item: lighting_item }.into(),
    ];
    actions.extend(
        edit.to_item_actions(&items)
            .expect("a lane mutes")
            .into_iter()
            .map(ProjectAction::from),
    );
    actions.extend(safety_actions());
    actions.extend(palette_actions());
    actions.extend(desk_actions());
    actions
}

/// The show's desk: a wash colour column and a looks column, an entry
/// added, changed and moved, a column changed, moved and one removed.
fn desk_actions() -> Vec<ProjectAction> {
    use palette::{PaletteKind, PaletteRef, Target};
    use playback::{Column, ColumnFields, ColumnId, Content, DeskAction as D, Entry, EntryId, Exclusive, Family, Mode, Tier};
    let entry = |id: u32, name: &str, content: Content| Entry {
        id: EntryId(id),
        name: name.into(),
        content,
        mode: Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let colour = |name: &str| Content::Palette {
        palette: PaletteRef {
            kind: PaletteKind::Colour,
            name: name.into(),
        },
    };
    let wash = Column {
        entries: vec![entry(1, "Primary", colour("Primary")), entry(2, "OFF", Content::Off)],
        ..Column::new(ColumnId(1), "Wash colour", Some(Target::Role("Wash".into())), Family::Colour)
    };
    let looks = Column {
        entries: vec![Entry {
            releases_all: true,
            ..entry(1, "Blackout", Content::Off)
        }],
        ..Column::new(ColumnId(2), "Looks", None, Family::Look)
    };
    vec![
        D::AddColumn { column: wash, index: 0 }.into(),
        D::AddColumn { column: looks, index: 1 }.into(),
        D::AddDeskEntry {
            column: ColumnId(1),
            entry: entry(3, "Accent", colour("Accent")),
            index: 1,
        }
        .into(),
        D::SetDeskEntry {
            column: ColumnId(1),
            entry: entry(3, "Accent 2", colour("Crimson")),
        }
        .into(),
        D::MoveDeskEntry {
            column: ColumnId(1),
            entry: EntryId(2),
            index: 0,
        }
        .into(),
        D::SetColumn {
            id: ColumnId(1),
            fields: ColumnFields {
                name: "Front colour".into(),
                target: Some(Target::Group("Front".into())),
                family: Family::Colour,
                exclusive: Exclusive::One,
                tier: Tier::Look,
                protected: false,
            },
        }
        .into(),
        D::MoveColumn { id: ColumnId(2), index: 0 }.into(),
        D::AddColumn {
            column: Column::new(ColumnId(3), "Spare", None, Family::Special),
            index: 9,
        }
        .into(),
        D::RemoveColumn { id: ColumnId(3) }.into(),
    ]
}

/// The show's typed palettes: a colour of each kind's body, a split of two
/// colours, a focus point, a beam, a level, an FX; two schemes, one in use;
/// a colour renamed (its split and slot follow), a meta set, a slot
/// cleared, a palette removed.
fn palette_actions() -> Vec<ProjectAction> {
    use palette::{Beam, Body, Colour, Distribute, Fx, Intensity, Meta, Palette, PaletteAction as A, PaletteKind, Position, Scheme, Split};
    let colour = |name: &str, red: f32, green: f32, blue: f32| A::AddPalette {
        palette: Palette::new(name, Body::Colour(Colour::rgb(red, green, blue))),
    };
    vec![
        colour("Red", 1.0, 0.0, 0.0).into(),
        colour("Amber", 1.0, 0.5, 0.0).into(),
        A::AddPalette {
            palette: Palette::new(
                "Embers",
                Body::Split(Split {
                    colours: vec!["Red".into(), "Amber".into()],
                    distribute: Distribute::Block,
                }),
            ),
        }
        .into(),
        A::AddPalette {
            palette: Palette::new("Singer", Body::Position(Position::FocusPoint { x: 0.0, y: 1.5, z: 1.7 })),
        }
        .into(),
        A::AddPalette {
            palette: Palette::new(
                "Tight",
                Body::Beam(Beam {
                    values: vec![(fixture::Attribute::Zoom, 0.1)],
                }),
            ),
        }
        .into(),
        A::AddPalette {
            palette: Palette::new("Half", Body::Intensity(Intensity { level: 0.5 })),
        }
        .into(),
        A::AddPalette {
            palette: Palette::new(
                "Chase",
                Body::Fx(Fx {
                    effect: "chase".into(),
                    bars: Some(2.0),
                    ..Fx::default()
                }),
            ),
        }
        .into(),
        A::AddScheme {
            scheme: Scheme {
                name: "Fire".into(),
                slots: [("Primary".to_owned(), "Red".to_owned()), ("Accent".to_owned(), "Amber".to_owned())].into(),
                meta: Meta::default(),
            },
        }
        .into(),
        A::AddScheme {
            scheme: Scheme {
                name: "Embers".into(),
                slots: [("Primary".to_owned(), "Embers".to_owned())].into(),
                meta: Meta::default(),
            },
        }
        .into(),
        A::SetScheme {
            scheme: Some("Fire".into()),
        }
        .into(),
        A::RenamePalette {
            kind: PaletteKind::Colour,
            name: "Red".into(),
            to: "Crimson".into(),
        }
        .into(),
        A::SetPaletteMeta {
            kind: PaletteKind::Fx,
            name: "Chase".into(),
            meta: Meta {
                about: "the wash chasing".into(),
                tags: vec!["busy".into()],
                folder: "Chases".into(),
            },
        }
        .into(),
        A::SetSchemeSlot {
            scheme: "Fire".into(),
            slot: "Accent".into(),
            colour: None,
        }
        .into(),
        A::RemovePalette {
            kind: PaletteKind::Intensity,
            name: "Half".into(),
        }
        .into(),
    ]
}

/// The lighting safety rules: a venue raising its strobe ceiling, the show
/// setting its own under it and turning strobes off, the house lights
/// protected through a blackout, the movers kept off the audience, a fade on stop that keeps
/// heads where they point, a panic and its clearing.
fn safety_actions() -> Vec<ProjectAction> {
    use light_safety::{KeepOut, MovementLimit, OnStop, Protected, SafetyAction as Z, Turn};
    vec![
        Z::SetVenueCeiling { hz: 5.0 }.into(),
        Z::SetStrobe {
            max_hz: 4.0,
            enabled: false,
        }
        .into(),
        Z::SetProtected {
            protected: vec![Protected {
                target: patch::Selection::Group("House".into()),
                max_level: 0.8,
                min_level: 0.2,
                survives_blackout: true,
            }],
        }
        .into(),
        Z::SetMovement {
            movement: vec![MovementLimit {
                target: patch::Selection::Group("Movers".into()),
                pan: None,
                tilt: Some(Turn {
                    from_deg: -20.0,
                    to_deg: 110.0,
                }),
                max_deg_per_second: Some(180.0),
                keep_out: vec![KeepOut {
                    name: "Audience".into(),
                    from: patch::Vec3 { x: -6.0, y: -12.5, z: 0.0 },
                    to: patch::Vec3 { x: 6.0, y: -3.0, z: 2.2 },
                    margin_deg: 8.0,
                }],
            }],
        }
        .into(),
        Z::SetOnStop {
            on_stop: OnStop::FadeToBlack { seconds: 2.0 },
        }
        .into(),
        Z::SetOnStopKeepsHeads { keep: true }.into(),
        Z::Panic.into(),
        Z::ClearPanic.into(),
        Z::Panic.into(),
    ]
}

/// A profile's playable part: an effect, a look, a beam preset, two named
/// colours, the venue's palettes and its name.
fn library() -> show::Library {
    use show::Json;
    show::Library {
        name: "Ignition".into(),
        effects: [("chase".to_owned(), Json("{\"steps\":4}".into()))].into(),
        looks: [("warm".to_owned(), Json("{\"colour\":\"amber\"}".into()))].into(),
        beams: [("tight".to_owned(), Json("{\"zoom\":0.1}".into()))].into(),
        colours: vec![Json("{\"name\":\"Red\"}".into()), Json("{\"name\":\"Blue\"}".into())],
        palettes: Some(Json("{\"colors\":[]}".into())),
        ..show::Library::default()
    }
}

/// A venue binding the profile's Wash role to the Front group, and its key
/// light's focus point.
fn bindings() -> patch::Bindings {
    patch::Bindings {
        roles: [("Wash".to_owned(), patch::Selection::Group("Front".into()))].into(),
        focus: [("Key".to_owned(), "Riser".to_owned())].into(),
        ..patch::Bindings::default()
    }
}

/// The show's library and the patch's role bindings are stored (and read
/// back) as set, and one undo takes each back.
pub fn the_shows_library_and_the_patchs_bindings_are_stored_and_undone<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    let before = project.state();
    project
        .execute(show::ShowAction::SetLibrary { library: library() }.into())
        .expect("a named library");
    assert_eq!(project.state().show.library, library(), "the library as set");
    project
        .execute(patch::PatchAction::SetBindings { bindings: bindings() }.into())
        .expect("named roles");
    assert_eq!(project.state().patch.bindings(), &bindings(), "the bindings as set");
    let mut fewer = library();
    fewer.effects.clear();
    project
        .execute(show::ShowAction::SetLibrary { library: fewer.clone() }.into())
        .expect("a smaller library");
    assert_eq!(project.state().show.library, fewer, "an entry taken out is gone");
    // Opened again from its building actions, and emptied by its clearing ones.
    let state = project.state();
    assert_eq!(
        ProjectState::default().apply_all(&state.building_actions()),
        Ok(state.clone()),
        "built again whole"
    );
    let cleared = state.apply_all(&state.clearing_actions()).expect("it clears");
    assert!(cleared.show.library.is_empty() && cleared.patch.bindings().is_empty(), "cleared");
    let undo = || project.execute(ProjectAction::History(HistoryAction::Undo));
    assert_eq!((undo(), undo(), undo()), (Ok(()), Ok(()), Ok(())));
    assert_eq!(project.state(), before, "each undone");
}

/// Track marks, a point of interest, a comment on the mix answered and
/// ticked off, the key (and a change of it, which
/// pitches the pitched tracks' items), the chart, comp holds, a leveled
/// item, an automation item on envelope 1, a render-live track, and a group
/// of mix variants switched, rated and kept. Track 1 goes at the end of
/// the suite, and what hangs on it with it.
fn extra_actions() -> Vec<ProjectAction> {
    use automation::{AutomationItem, AutomationItemAction as A, AutomationItemId, Pool, PoolId};
    use comping::{CompHoldAction, Take};
    use marker::{EditKind, Origin, PointOfInterest, PointOfInterestAction as P, TrackMarkAction as T, TrackMarker, TrackRegion};
    use mix_variants::{MixVariantAction as V, VariantBase, VariantGroupId, VariantId, Which};
    use project::CompHoldsAction;
    use render_ahead::LiveTrackAction;
    use song_chart::SongChartAction;
    use song_key::{Key, KeyChange, SongKeyAction as K};
    use vocal_leveling::{LeveledItem, LevelerAction as L, Stage, Stages};
    let variant = |id, name: &str| V::AddMixVariant {
        group: None,
        id: VariantId(id),
        name: name.into(),
        note: String::new(),
        measurements: String::new(),
        from: VariantBase::Mix,
        set: vec![],
    };
    let hold = |action| CompHoldsAction { group: TrackId(2), action };
    let ben = comment::Writer::person(2, "Ben");
    let said = comment::Comment::new(comment::Writer::person(1, "Ana"), 1, comment::Moment::at(3.0), "Snare gets lost")
        .through(comment::Moment::at(5.0))
        .about(Some(TrackId(1)));
    vec![
        T::AddTrackRegion {
            track: TrackId(2),
            region: TrackRegion {
                id: MarkId(1),
                start: 1.0,
                end: 2.0,
                kind: EditKind::NoQuantize,
                origin: Origin::default(),
                note: String::new(),
            },
        }
        .into(),
        T::SetTrackRegionNote {
            track: TrackId(2),
            id: MarkId(1),
            note: "leave the flam".into(),
        }
        .into(),
        T::AddTrackMarker {
            track: TrackId(1),
            marker: TrackMarker {
                id: MarkId(2),
                at: 1.5,
                name: "fill".into(),
            },
        }
        .into(),
        P::AddPointOfInterest {
            point: PointOfInterest {
                id: MarkId(1),
                at: 3.0,
                note: "check the snare".into(),
                done: false,
            },
        }
        .into(),
        P::SetPointOfInterestDone { id: MarkId(1), done: true }.into(),
        comment::CommentAction::AddComment { comment: said.clone() }.into(),
        comment::CommentAction::AddComment {
            comment: said.reply(ben.clone(), 2, "Which mic?"),
        }
        .into(),
        comment::CommentAction::SetCommentDone {
            id: said.id.clone(),
            done: true,
            by: ben,
        }
        .into(),
        comment::CommentAction::EditComment {
            id: said.id.clone(),
            text: "Snare gets lost in the chorus".into(),
            by: said.by.clone(),
        }
        .into(),
        K::SetKeyChange {
            change: KeyChange {
                at: 0.0,
                key: Key {
                    root: 0,
                    minor: false,
                    sharps: false,
                },
            },
        }
        .into(),
        K::ChangeSongKey { root: 2, sharps: false }.into(),
        SongChartAction::SetChart { text: "| C | G |".into() }.into(),
        hold(CompHoldAction::SetMainTake {
            take: Some(Take("1".into())),
        })
        .into(),
        hold(CompHoldAction::KeepCompStretch {
            start: 1.0,
            end: 2.0,
            take: Take("2".into()),
        })
        .into(),
        L::SetLeveledItem {
            track: TrackId(1),
            leveled: LeveledItem {
                item: ItemId(10),
                origin: 0.0,
                curves: Stages::default(),
                bypass: Stages::default(),
            },
        }
        .into(),
        L::SetLevelerStage {
            track: TrackId(1),
            stage: Some(Stage::Ride),
            on: Some(false),
            amount_percent: None,
        }
        .into(),
        A::AddPool {
            pool: Pool {
                id: PoolId(1),
                length: 2.0,
                points: vec![],
            },
        }
        .into(),
        A::AddAutomationItem {
            item: AutomationItem {
                id: AutomationItemId(1),
                envelope: EnvelopeId(1),
                pool: PoolId(1),
                at: 0.0,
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
        LiveTrackAction::SetTrackRenderLive {
            track: TrackId(2),
            live: true,
        }
        .into(),
        V::CreateMixVariantGroup {
            id: VariantGroupId(1),
            name: "Chorus".into(),
            note: String::new(),
            scope: None,
            only: None,
            again: false,
        }
        .into(),
        variant(1, "Wide").into(),
        variant(2, "Dry").into(),
        V::SwitchMixVariant {
            group: None,
            to: Which::Variant { id: VariantId(2) },
        }
        .into(),
        V::RateMixVariant {
            group: None,
            variant: None,
            stars: Some(4),
            pick: None,
            comment: None,
        }
        .into(),
        V::KeepMixVariant {
            group: None,
            variant: None,
        }
        .into(),
    ]
}

fn item_actions() -> Vec<ProjectAction> {
    vec![
        ItemAction::MoveItem {
            id: ItemId(10),
            track: TrackId(2),
            position: 3.0,
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 0.5,
            fade_out: 0.25,
        }
        .into(),
        ItemAction::SplitItem {
            id: ItemId(10),
            at: 4.0,
            new_id: ItemId(11),
        }
        .into(),
        ItemAction::TrimItem {
            id: ItemId(11),
            start: 4.0,
            end: 4.5,
        }
        .into(),
        ItemAction::SetRate { id: ItemId(11), rate: 0.5 }.into(),
        ItemAction::SlipItem { id: ItemId(11), by: 0.1 }.into(),
        ItemAction::SetItemMute {
            id: ItemId(10),
            muted: true,
        }
        .into(),
        ItemAction::SetItemData {
            id: ItemId(11),
            data: Default::default(),
        }
        .into(),
        ItemAction::SetFadeShape {
            id: ItemId(11),
            end: item::FadeEnd::Out,
            shape: item::FadeShape::SlowStartEnd,
            curve: 0.5,
        }
        .into(),
        ItemAction::SetItemOffset {
            id: ItemId(11),
            offset: 0.25,
        }
        .into(),
        ItemAction::SetItemTimebase {
            id: ItemId(11),
            timebase: Some(Timebase::BeatsPosition),
        }
        .into(),
        ItemAction::AddStretchMarker {
            id: ItemId(11),
            marker: item::StretchMarker::new(0.1, 0.4),
        }
        .into(),
        ItemAction::SetPitch {
            id: ItemId(11),
            semitones: 2.0,
        }
        .into(),
        ItemAction::SetItemColor {
            id: ItemId(11),
            color: Some(0x123456),
        }
        .into(),
        ItemAction::SetItemLock {
            id: ItemId(11),
            locked: true,
        }
        .into(),
        ItemAction::RemoveItem { id: ItemId(10) }.into(),
    ]
}

/// A new one is empty; built from a description by its building actions,
/// it holds exactly that project; then every action leaves it as the rule says.
pub fn every_action_does_what_the_rule_says<P: Project>(new: impl Fn() -> P) {
    let project = new();
    assert_eq!(project.state(), ProjectState::default(), "a new one is empty");
    project.execute_all(song().building_actions()).expect("a valid project builds");
    assert_eq!(project.state(), song());
    for action in actions() {
        let before = project.state();
        let mut expected = before.apply(&action).expect("each action in the list is allowed");
        assert_eq!(project.execute(action.clone()), Ok(()), "{action:?}");
        let actual = project.state();
        if let ProjectAction::Automation(AutomationAction::WritePoints { id, points }) = &action {
            // This pass fills an empty lane. The rule has no writer id,
            // but a document must give each writer distinct point ids.
            assert!(before.automation.get(*id).unwrap().points.is_empty());
            let ids = &actual.automation.get(*id).expect("the written lane").point_ids;
            assert_eq!(ids.len(), points.len());
            assert!(ids.iter().all(|id| id.0 != 0));
            assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "distinct ids in write order: {ids:?}");
            let mut lane = expected.automation.get(*id).unwrap().clone();
            lane.point_ids.clone_from(ids);
            expected.automation.put(lane);
        }
        assert_eq!(actual, expected, "after {action:?}");
    }
}

/// A refused action, or a batch with one refusal in it, changes nothing.
pub fn a_refusal_changes_nothing<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    let refused = project.execute(
        ItemAction::AddItem {
            item: Item::new(ItemId(12), TrackId(9), "audio", 0.0, 1.0),
        }
        .into(),
    );
    assert_eq!(
        refused,
        Err(ProjectError::Project(ProjectRefusal::NoTrackForItem { track: TrackId(9) }))
    );
    let nowhere = Target::Parameter {
        slot: BlockId(9),
        index: 0,
    };
    assert_eq!(
        project.execute(
            AutomationAction::AddEnvelope {
                envelope: Envelope::new(EnvelopeId(9), nowhere.clone()),
            }
            .into()
        ),
        Err(ProjectError::Project(ProjectRefusal::NoSuchTarget { target: nowhere.into() }))
    );
    let batch = vec![
        MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        }
        .into(),
        ItemAction::SetFades {
            id: ItemId(10),
            fade_in: 3.0,
            fade_out: 0.0,
        }
        .into(),
    ];
    assert_eq!(
        project.execute_all(batch),
        Err(ProjectError::Item(ItemError::FadesDontFit { id: ItemId(10) }))
    );
    assert_eq!(
        project.execute(
            light_safety::SafetyAction::SetStrobe {
                max_hz: 30.0,
                enabled: true
            }
            .into()
        ),
        Err(ProjectError::Safety(light_safety::SafetyError::AboveVenueCeiling {
            max_hz: 30.0,
            ceiling: 22.0
        }))
    );
    assert_eq!(project.state(), song(), "not even the mute before the refusal");
}

/// Undo takes back one step (a batch is one), redo brings it back, and
/// each says so when there's nothing to take back or bring back.
pub fn undo_takes_back_one_step_and_redo_brings_it_back<P: Project>(new: impl Fn() -> P) {
    let project = new();
    let undo = || project.execute(ProjectAction::History(HistoryAction::Undo));
    let redo = || project.execute(ProjectAction::History(HistoryAction::Redo));
    assert_eq!(undo(), Err(ProjectError::Project(ProjectRefusal::NothingToUndo)));
    project.execute_all(song().building_actions()).expect("a valid project builds");
    project
        .execute(
            ItemAction::SetFades {
                id: ItemId(10),
                fade_in: 0.5,
                fade_out: 0.0,
            }
            .into(),
        )
        .expect("fits");
    let faded = project.state();
    assert_eq!(faded.items.get(ItemId(10)).map(|item| item.fade_in), Some(Fade::linear(0.5)));
    assert_eq!(undo(), Ok(()));
    assert_eq!(project.state(), song(), "the fade is taken back");
    assert_eq!(redo(), Ok(()));
    assert_eq!(project.state(), faded, "and brought back");
    assert_eq!(redo(), Err(ProjectError::Project(ProjectRefusal::NothingToRedo)));
    assert_eq!((undo(), undo()), (Ok(()), Ok(())));
    assert_eq!(project.state(), ProjectState::default(), "the whole build was one step");
}

/// The view a block is shown through, a face or any of an effect's Pros, is
/// saved with the project and undone, and the values dialled stay.
pub fn a_blocks_view_is_saved_and_undone<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    let (layer, id) = (MAIN.to_string(), "7".to_string());
    let mut added = block("7", "fts:eq", "EQ");
    added.params.insert("gain_1".into(), 3.0);
    let add = ChainAction::AddBlock {
        layer: layer.clone(),
        block: added,
        at: None,
    };
    project.execute(on_track_1(add)).expect("room for it");
    let plain = project.state();
    for view in ["someone.eq.night", "fts.eq.pultec"] {
        let face = Some(view.to_string());
        project
            .execute(on_track_1(ChainAction::SetBlockFace {
                layer: layer.clone(),
                block: id.clone(),
                face,
            }))
            .expect("a view");
    }
    let shown = project.state();
    assert_ne!(shown, plain);
    assert_eq!(
        ProjectState::default().apply_all(&shown.building_actions()),
        Ok(shown.clone()),
        "saved"
    );
    let view = || {
        let state = project.state();
        let (_, _, block) = state.effects.block(7).expect("the block");
        (block.face.clone(), block.params["gain_1"])
    };
    let undo = || project.execute(ProjectAction::History(HistoryAction::Undo));
    assert_eq!(view(), (Some("fts.eq.pultec".into()), 3.0));
    assert_eq!(undo(), Ok(()));
    assert_eq!(view(), (Some("someone.eq.night".into()), 3.0));
    assert_eq!(undo(), Ok(()));
    assert_eq!(project.state(), plain);
}

/// A grouped gesture and a snapshot recall each change several strips in
/// one step: one undo takes all of it back.
pub fn a_grouped_gesture_and_a_recall_are_one_step<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    for action in &mixing_actions()[5..8] {
        project.execute(action.clone()).expect("allowed");
    }
    let grouped = project.state();
    project
        .execute(ProjectAction::Grouped {
            grouped: MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain: 0.5,
            },
        })
        .expect("allowed");
    assert_eq!(project.state().mixer.strip(TrackId(2)).gain, 0.5, "the follower moved");
    project.execute(ProjectAction::History(HistoryAction::Undo)).expect("one step");
    assert_eq!(project.state(), grouped, "both strips back in one undo");
    project
        .execute(
            SnapshotAction::TakeSnapshot {
                id: SnapshotId(1),
                name: "Rough".into(),
                scope: None,
                only: None,
                parent: None,
            }
            .into(),
        )
        .expect("allowed");
    project
        .execute_all(vec![
            MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain: 2.0,
            }
            .into(),
            MixerAction::SetPan {
                id: TrackId(2).into(),
                pan: 1.0,
            }
            .into(),
        ])
        .expect("allowed");
    let changed = project.state();
    project
        .execute(
            SnapshotAction::RecallSnapshot {
                scope: None,
                id: SnapshotId(1),
                only: None,
            }
            .into(),
        )
        .expect("allowed");
    assert_eq!(project.state().mixer, grouped.mixer, "the mix as it was taken");
    project.execute(ProjectAction::History(HistoryAction::Undo)).expect("one step");
    assert_eq!(project.state(), changed, "the whole recall taken back in one undo");
}

/// Steps made between `begin_group` and `end_group` (an agent's batch, a
/// script's run) are one undo, and redo brings them all back; a group
/// begun inside an open one joins it.
pub fn a_group_of_steps_is_one_undo<P: Project>(new: impl Fn() -> P) {
    let project = new();
    project.execute_all(song().building_actions()).expect("a valid project builds");
    let built = project.state();
    project.begin_group();
    for (n, gain) in [0.5, 0.6, 0.7, 0.8].into_iter().enumerate() {
        if n == 2 {
            project.begin_group();
        }
        project
            .execute(
                MixerAction::SetVolume {
                    id: TrackId(1).into(),
                    gain,
                }
                .into(),
            )
            .expect("allowed");
    }
    project.end_group();
    let grouped = project.state();
    assert_eq!(grouped.mixer.strip(TrackId(1)).gain, 0.8);
    project.execute(ProjectAction::History(HistoryAction::Undo)).expect("one step");
    assert_eq!(project.state(), built, "all four taken back in one undo");
    project.execute(ProjectAction::History(HistoryAction::Redo)).expect("brought back");
    assert_eq!(project.state(), grouped, "and all four brought back in one redo");
    project
        .execute(
            MixerAction::SetPan {
                id: TrackId(2).into(),
                pan: 0.5,
            }
            .into(),
        )
        .expect("allowed");
    project.execute(ProjectAction::History(HistoryAction::Undo)).expect("one step");
    assert_eq!(project.state(), grouped, "after the group, steps are their own again");
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it `Fn() -> impl Project`, empty.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The project's promises (`project-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn every_action_does_what_the_rule_says() {
                $crate::every_action_does_what_the_rule_says($new);
            }

            #[test]
            fn a_refusal_changes_nothing() {
                $crate::a_refusal_changes_nothing($new);
            }

            #[test]
            fn undo_takes_back_one_step_and_redo_brings_it_back() {
                $crate::undo_takes_back_one_step_and_redo_brings_it_back($new);
            }

            #[test]
            fn a_blocks_view_is_saved_and_undone() {
                $crate::a_blocks_view_is_saved_and_undone($new);
            }

            #[test]
            fn a_grouped_gesture_and_a_recall_are_one_step() {
                $crate::a_grouped_gesture_and_a_recall_are_one_step($new);
            }

            #[test]
            fn a_group_of_steps_is_one_undo() {
                $crate::a_group_of_steps_is_one_undo($new);
            }

            #[test]
            fn the_shows_library_and_the_patchs_bindings_are_stored_and_undone() {
                $crate::the_shows_library_and_the_patchs_bindings_are_stored_and_undone($new);
            }
        }
    };
}

/// A change to track 1's effects chain.
fn on_track_1(action: ChainAction) -> ProjectAction {
    EffectsAction {
        owner: Chain::Track(TrackId(1)),
        action,
    }
    .into()
}

/// A block named by an effect id, as a slot of it was (`slots::block_of`).
fn block(id: &str, effect: &str, name: &str) -> signal::Block {
    let number = id.parse().expect("a block's number");
    block_of(&Slot::new(BlockId(number), EffectId::new(effect), name)).expect("an effect id")
}
