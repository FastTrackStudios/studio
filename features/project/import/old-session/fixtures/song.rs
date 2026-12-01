// The song every old-session fixture is made from, in old Studio's own
// model (`session_sync::model`, 6985ad98f). Included twice: by the fixture
// writer (fixtures/writer, against old Studio's crate) and by this crate's
// tests (against the model ported from it), each with its model's types in
// scope, so a test compares what it reads with exactly what was written.
//
// Small on purpose: a folder of two tracks and a bass, items with takes,
// fades, stretch markers and a MIDI clip, fixed lanes and a comp, effects
// with values and a saved state, a send, automation, tempo and meter
// changes, markers and regions, the master's mix and effect.

/// The saved state of the comp, as the store keeps it (a blob).
pub const COMP_STATE: &[u8] = b"comp-state: threshold -18, ratio 4";

/// The song. `comp_state` is the name the store gave [`COMP_STATE`].
pub fn song(comp_state: &str) -> SessionModel {
    let track = |guid: &str, name: &str, parent: Option<&str>| TrackState {
        guid: guid.into(),
        parent: parent.map(Into::into),
        name: name.into(),
        volume: 1.0,
        parent_send: true,
        visible_in_tcp: true,
        visible_in_mixer: true,
        automation_mode: "read".into(),
        monitor: "off".into(),
        record_input: "none".into(),
        channels: 2,
        lane_display: "small".into(),
        ..TrackState::default()
    };
    let eq = FxState {
        guid: "{FX-EQ}".into(),
        plugin: "clap:com.fasttrackstudio.eq".into(),
        name: "FTS EQ".into(),
        enabled: true,
        params: [(0, 0.25), (3, 0.75)].into_iter().collect(),
        param_count: 8,
        ..FxState::default()
    };
    let comp = FxState {
        guid: "{FX-COMP}".into(),
        plugin: "clap:com.fasttrackstudio.comp".into(),
        name: "FTS Comp".into(),
        enabled: false,
        state: Some(comp_state.into()),
        param_count: 6,
        ..FxState::default()
    };
    let limiter = FxState {
        guid: "{FX-LIMIT}".into(),
        plugin: "clap:com.fasttrackstudio.limit".into(),
        name: "FTS Limit".into(),
        enabled: true,
        ..FxState::default()
    };
    let point = |at: f64, value: f64| EnvelopePointState { at, value, shape: 0, tension: 0.0 };
    let envelope = |points: Vec<EnvelopePointState>| EnvelopeState {
        mode: "read".into(),
        visible: true,
        points,
        own_lane: true,
        lane_height: 40,
        ..EnvelopeState::default()
    };

    let mut drums = track("{T-DRUMS}", "Drums", None);
    drums.color = Some(0x00cc_3333);
    let mut kick = track("{T-KICK}", "Kick", Some("{T-DRUMS}"));
    kick.volume = 0.5;
    kick.pan = -0.25;
    kick.fx = vec![eq, comp];
    kick.envelopes.insert("volume".into(), envelope(vec![point(0.0, 0.5), point(4.0, 1.0)]));
    kick.envelopes.insert("fx:{FX-EQ}:3".into(), envelope(vec![point(2.0, 0.75), point(6.0, 0.25)]));
    let mut snare = track("{T-SNARE}", "Snare", Some("{T-DRUMS}"));
    snare.muted = true;
    snare.phase_inverted = true;
    snare.sends = vec![SendState {
        dest: "{T-BASS}".into(),
        mode: "post_fader".into(),
        volume: 0.5,
        pan: 0.25,
        from_count: 2,
        to_count: 2,
        automation_mode: "read".into(),
        ..SendState::default()
    }];
    let mut bass = track("{T-BASS}", "Bass", None);
    bass.soloed = true;
    bass.pan = 0.5;
    bass.envelopes.insert("pan".into(), envelope(vec![point(0.0, 0.0), point(8.0, -0.5)]));
    // Two fixed lanes, the second the comp: the first lane's take from 0 s
    // to 2 s, the second's from 2 s to 4 s.
    let mut vocal = track("{T-VOCAL}", "Vocal", None);
    vocal.lanes = LaneState { count: 2, names: vec!["Take 1".into(), "Take 2".into()], play_mask: 0b01 };
    vocal.comping = CompingState {
        record_lane: None,
        comp_lane: Some(0),
        last_comp_lane: None,
        areas: vec![
            CompAreaState { start: 0.0, end: 2.0, source_lane: 0, comp_lane: 0, fade_in: 0.0, fade_out: 0.01 },
            CompAreaState { start: 2.0, end: 4.0, source_lane: 1, comp_lane: 0, fade_in: 0.01, fade_out: 0.0 },
        ],
    };

    let audio = |name: &str, source: &str| TakeState {
        name: name.into(),
        source: Some(source.into()),
        source_type: "audio".into(),
        ..TakeState::default()
    };
    let mut items = BTreeMap::new();
    let mut kick_item = ItemState {
        track: "{T-KICK}".into(),
        position: 1.0,
        length: 4.0,
        volume: 0.8,
        fade_in: 0.01,
        fade_out: 0.5,
        fade_in_shape: "linear".into(),
        fade_out_shape: "linear".into(),
        take: TakeState { start_offset: 0.5, ..audio("Kick", "Media/Kick.wav") },
        ..ItemState::default()
    };
    kick_item.take.stretch = vec![StretchPoint { at: 0.0, source: 0.0, slope: 0.0 }, StretchPoint { at: 2.0, source: 2.1, slope: 0.0 }];
    kick_item.other_takes = vec![audio("Kick 2", "Media/Kick 2.wav")];
    kick_item.active_take = 0;
    items.insert("{I-KICK}".into(), kick_item);
    items.insert(
        "{I-SNARE}".into(),
        ItemState {
            track: "{T-SNARE}".into(),
            position: 0.0,
            length: 8.0,
            volume: 1.0,
            muted: true,
            fade_in_shape: "linear".into(),
            fade_out_shape: "linear".into(),
            take: audio("Snare", "Media/Snare.wav"),
            ..ItemState::default()
        },
    );
    items.insert(
        "{I-BASS}".into(),
        ItemState {
            track: "{T-BASS}".into(),
            position: 0.0,
            length: 8.0,
            volume: 1.0,
            fade_in_shape: "linear".into(),
            fade_out_shape: "linear".into(),
            take: TakeState {
                name: "Bass line".into(),
                midi: true,
                source_type: "midi".into(),
                notes: vec![
                    NoteState { start: 0.0, length: 1.0, pitch: 40, velocity: 100, channel: 0, muted: false },
                    NoteState { start: 2.0, length: 2.0, pitch: 43, velocity: 90, channel: 0, muted: false },
                ],
                ..TakeState::default()
            },
            ..ItemState::default()
        },
    );
    for (n, (guid, source)) in [("{I-VOX-1}", "Media/Vocal 1.wav"), ("{I-VOX-2}", "Media/Vocal 2.wav")].into_iter().enumerate() {
        items.insert(
            guid.into(),
            ItemState {
                track: "{T-VOCAL}".into(),
                position: 0.0,
                length: 4.0,
                volume: 1.0,
                fade_in_shape: "linear".into(),
                fade_out_shape: "linear".into(),
                take: audio(&format!("Vocal {}", n + 1), source),
                fixed_lane: Some(u32::try_from(n).unwrap_or(0)),
                ..ItemState::default()
            },
        );
    }

    let mut markers = BTreeMap::new();
    markers.insert("{M-1}".into(), MarkerState { at: 2.0, name: "Fill".into(), color: None, lane: None });
    let mut regions = BTreeMap::new();
    regions.insert("{R-1}".into(), RegionState { start: 0.0, end: 4.0, name: "Intro".into(), color: Some(0x0033_66cc), lane: None });
    regions.insert("{R-2}".into(), RegionState { start: 4.0, end: 8.0, name: "Verse".into(), color: None, lane: None });

    let mut project = ProjectSettings::default();
    project.master.volume = 0.9;
    project.master.fx = vec![limiter];

    SessionModel {
        tracks: vec![drums, kick, snare, bass, vocal],
        items,
        markers,
        regions,
        tempo: vec![
            TempoPoint { at: 0.0, bpm: 120.0, beats_per_bar: 4, beat_unit: 4 },
            TempoPoint { at: 4.0, bpm: 90.0, beats_per_bar: 3, beat_unit: 4 },
        ],
        chart: "Small Song\n\nIntro 4\nVerse 4\n".into(),
        take_markers: BTreeMap::new(),
        project,
    }
}
