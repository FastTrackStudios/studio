use audio_item::{AudioItem, ChannelMode};
use automation::Target;
use effect_chains::Owner as Chain;
use item::Fade;
use mixer::{Input, Monitoring};
use project::{ProjectAction, ProjectState};
use routing::{Channels, Destination, Tap};
use tempo_map::TimeSignature;
use track::TrackId;

use super::*;

/// The reference sessions, as committed (`reference/6985ad98f/sessions`).
const MULTITRACK: &str = include_str!("../../../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
const DRUM_KIT: &str = include_str!("../../../../../reference/6985ad98f/sessions/drum-kit/drum-kit.RPP");
const WALTZ: &str = include_str!("../../../../../reference/6985ad98f/sessions/Waltz/Waltz.RPP");

fn read(text: &str) -> ReaperProject {
    rpp::parse_project_text(text).expect("a project")
}

/// Opening is applying the actions to an empty document.
fn opened(text: &str) -> (ProjectState, Vec<NotCarried>) {
    let opened = open(&read(text));
    let state = ProjectState::default().apply_all(&opened.actions).expect("every action applies");
    (state, opened.not_carried)
}

fn whats(notes: &[NotCarried]) -> Vec<&What> {
    notes.iter().map(|note| &note.what).collect()
}

/// A project with one track holding `item`, its lines indented as REAPER's.
fn one_item(lines: &str) -> String {
    format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n{lines}\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n    >\n  >\n>\n"
    )
}

#[test]
fn a_multitrack_session_opens_as_three_tracks_of_one_audio_item_each() {
    let (state, notes) = opened(MULTITRACK);
    let names: Vec<&str> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
    assert_eq!(names, ["Click", "Bass", "Keys"]);
    assert!(
        state
            .tracks
            .all()
            .iter()
            .all(|track| state.mixer.strip(track.id).gain == 1.0 && track.parent.is_none())
    );
    let items = state.items.all();
    assert_eq!(items.len(), 3);
    for (item, (track, file)) in items
        .iter()
        .zip([(1, "Media/click.wav"), (2, "Media/bass.wav"), (3, "Media/keys.wav")])
    {
        assert_eq!(
            (item.track, item.position, item.length, item.offset),
            (TrackId(track), 0.0, 16.0, 0.0)
        );
        assert_eq!(AudioItem::from_data(&item.data), Some(AudioItem::new(file)));
    }
    assert_eq!(notes, [], "the tempo and the regions are carried now");
    assert_eq!((state.tempo.bpm, state.tempo.signature), (120.0, TimeSignature::COMMON));
    assert_eq!(state.marks.regions().len(), 3);
}

#[test]
fn folders_nest_by_the_depth_change_and_a_track_off_its_parent_is_noted() {
    let (state, notes) = opened(DRUM_KIT);
    let parent = |name: &str, nth: usize| {
        let track = state.tracks.all().iter().filter(|track| track.name == name).nth(nth).expect(name);
        track.parent.map(|parent| state.tracks.get(parent).expect("a parent").name.clone())
    };
    assert_eq!(parent("Click", 0), None);
    assert_eq!(parent("Drums", 0), None);
    assert_eq!(parent("Kick", 0).as_deref(), Some("Drums"));
    assert_eq!(parent("In", 0).as_deref(), Some("Kick"));
    assert_eq!(parent("Trig", 0).as_deref(), Some("Kick"), "ISBUS 2 -1 is still inside");
    assert_eq!(parent("Snare", 0).as_deref(), Some("Drums"), "and closes Kick after it");
    assert_eq!(parent("Trig", 1).as_deref(), Some("Snare"));
    assert_eq!(parent("OH", 0).as_deref(), Some("Drums"));
    let off: Vec<String> = state
        .routing
        .parent_send_off()
        .iter()
        .map(|id| state.tracks.get(*id).expect("a track").name.clone())
        .collect();
    assert_eq!(off, ["Trig", "Trig"], "carried: MAINSEND 0 on both triggers");
    assert_eq!(state.routing.parent_send_off(), [TrackId(6), TrackId(10)]);
    let _ = notes;
    assert_eq!(state.items.all().len(), 8);
}

/// `ISBUS 0 -1` closes a folder too, and `ISBUS 2 -2` closes two (the old
/// loader's rule, `project_loader.rs:391-402`).
#[test]
fn a_last_track_closes_as_many_folders_as_it_says() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME A\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME B\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME C\n    ISBUS 2 -2\n  >\n  <TRACK\n    NAME D\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME E\n    ISBUS 0 -1\n  >\n  <TRACK\n    NAME F\n  >\n>\n";
    assert_eq!(parents(&read(file).tracks), [None, Some(0), Some(1), None, Some(3), None]);
}

#[test]
fn an_item_keeps_its_offset_gain_fades_mute_and_channel_mode() {
    let (state, notes) = opened(&one_item(
        "      SOFFS 0.5\n      VOLPAN 0.5 0 0.5 -1\n      FADEIN 0 0.25 0 0 0 0 0\n      FADEOUT 0 0.5 0 0 0 0 0\n      MUTE 1 0\n      CHANMODE 3",
    ));
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length, item.offset, item.muted), (1.0, 2.0, 0.5, true));
    assert_eq!((item.fade_in, item.fade_out), (Fade::linear(0.25), Fade::linear(0.5)));
    let audio = AudioItem::from_data(&item.data).expect("audio");
    assert_eq!((audio.gain, audio.channels), (0.25, ChannelMode::Left), "item volume × take volume");
    assert_eq!(notes, []);
}

#[test]
fn the_waltz_second_vox_item_starts_3_6_s_into_its_media() {
    let (state, notes) = opened(WALTZ);
    let offsets: Vec<(f64, f64)> = state.items.all().iter().map(|item| (item.position, item.offset)).collect();
    assert_eq!(offsets, [(0.0, 0.0), (0.0, 0.0), (3.6, 3.6)]);
    assert_eq!((state.marks.markers().len(), state.marks.regions().len()), (1, 2));
    assert!(whats(&notes).is_empty(), "{notes:?}");
}

#[test]
fn what_an_item_holds_beyond_the_contracts_is_noted_where_it_is() {
    let (state, notes) = opened(&one_item(
        "      PLAYRATE 2 1 3 -1 0 0.0025\n      FADEIN 1 0.25 0 0 0 0 0\n      VOLPAN 2000 0.5 1 -1\n      CHANMODE 1\n      LOOP 1",
    ));
    let item = &state.items.all()[0];
    assert_eq!(item.rate, 2.0, "kept: the document holds a rate");
    let place = "track 1 \"T\", item \"it\" at 1 s";
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            format!("{place}: gain 2000: held at 1000"),
            format!("{place}: channel mode ReverseStereo: played as normal"),
        ]
    );
    assert_eq!((item.pitch, item.preserve_pitch, item.loop_source), (3.0, true, true));
    assert_eq!(item.fade_in.shape, item::FadeShape::FastStart, "REAPER's item fade shape 1");
    assert_eq!(
        audio_item::AudioItem::from_data(&item.data).map(|audio| audio.pan),
        Some(0.5),
        "the take's pan, carried"
    );
}

#[test]
fn empty_items_are_left_out_and_midi_ones_kept() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE MIDI\n        HASDATA 1 960 QN\n      >\n    >\n    <ITEM\n      POSITION 1\n      LENGTH 1\n      <SOURCE EMPTY\n      >\n    >\n    <ITEM\n      POSITION 2\n      LENGTH 0\n      <SOURCE WAVE\n        FILE \"a.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    assert_eq!(state.items.all().len(), 1);
    assert_eq!(state.items.all()[0].kind, midi_item::KIND);
    assert_eq!(
        whats(&notes),
        [&What::NoAudio { source: "Empty".into() }, &What::Unplayable { length: 0.0 }]
    );
}

/// REAPER can leave a sliver a hair under 0 long where a split met an
/// edge. Keep the source without sounding an extra attack.
#[test]
fn an_item_of_negative_length_is_recoverable_and_silent() {
    let sliver = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n    <ITEM\n      POSITION 0\n      LENGTH -0.0055625\n      <SOURCE WAVE\n        FILE \"a.wav\"\n      >\n    >\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      <SOURCE WAVE\n        FILE \"a.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(sliver);
    assert_eq!(state.items.all().iter().map(|item| item.position).collect::<Vec<_>>(), [0.0, 1.0]);
    assert!(state.items.all()[0].muted);
    assert_eq!(state.items.all()[0].length, 0.0055625);
    assert_eq!(whats(&notes), [&What::RecoveredLength { length: -0.0055625 }]);
}

/// REAPER plays silence where an item starts before its source; trimmed to
/// the source, it plays the same. (The old loader played the source from
/// the item's start instead: `project_loader.rs:924`. Not copied.)
#[test]
fn an_item_starting_before_its_source_is_trimmed_to_it() {
    let (state, notes) = opened(&one_item("      SOFFS -0.5"));
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length, item.offset), (1.5, 1.5, 0.0));
    assert_eq!(notes, []);
}

#[test]
fn a_track_left_out_of_the_mixer_or_the_track_panel_is_so_here() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Print\n    SHOWINMIX 0 0.6667 0.5 1 0.5 0 0 0\n  >\n  <TRACK\n    NAME Stem\n    SHOWINMIX 1 0.6667 0.5 0 0.5 0 0 0\n  >\n  <TRACK\n    NAME Plain\n  >\n>\n";
    let (state, _) = opened(file);
    let shown = |id| {
        let look = state.mixer.look(TrackId(id));
        (look.hidden_in_arrangement, look.hidden_in_mixer)
    };
    assert_eq!(shown(1), (false, true), "out of the mixer only");
    assert_eq!(shown(2), (true, false), "out of the track panel only");
    assert_eq!(shown(3), (false, false), "no SHOWINMIX: shown in both");
}

#[test]
fn a_track_s_mix_and_routing_are_carried() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  MASTER_VOLUME 0.5 0 -1 -1 1\n  MASTERMUTESOLO 1\n  <TRACK\n    NAME Bus\n    VOLPAN 0.5 -0.25 -1 -1 1\n    MUTESOLO 1 1 0\n    IPHASE 1\n    ISBUS 1 1\n    REC 1 2 2 0 0 0 0 0\n    MIDIOUT 74\n  >\n  <TRACK\n    NAME In\n    ISBUS 2 -1\n    MAINSEND 0 0\n    MIDIOUT -1 -1\n    AUXRECV 0 3 0.5 -1 1 0 1 2 0 -1:U 0 -1 ''\n    AUXRECV 7 0 1 0 0 0 0 0 0 -1:U 0 -1 ''\n    HWOUT 2 0 0.25 0 0 0 0 -1:U -1\n  >\n>\n";
    let (state, notes) = opened(file);
    let bus = state.mixer.strip(TrackId(1));
    assert_eq!(
        (bus.gain, bus.pan, bus.muted, bus.soloed, bus.inverted),
        (0.5, -0.25, true, true, true)
    );
    assert_eq!(
        (bus.armed, bus.monitoring, bus.input),
        (true, Monitoring::Auto, Some(Input::Audio { channel: 2 }))
    );
    // `MIDIOUT 74`: device 2 (74 / 32), channel 10 (74 & 31); `-1`, none.
    assert_eq!(
        bus.midi_output,
        Some(mixer::MidiOutput {
            device: 2,
            channel: Some(10)
        })
    );
    assert_eq!(state.mixer.strip(TrackId(2)).midi_output, None);
    assert_eq!((state.mixer.master.gain, state.mixer.master.muted), (0.5, true));
    assert_eq!(state.tracks.all()[1].parent, Some(TrackId(1)));
    assert!(!state.routing.parent_send(TrackId(2)));
    // The receive on In from Bus (track 0 in the file) is a send from Bus,
    // pre-fader (mode 3), its source channels 3/4 (2); and In's hardware
    // output to outputs 3/4.
    let sends = state.routing.sends();
    assert_eq!(sends.len(), 2);
    assert_eq!(
        (sends[0].from, sends[0].to_track_id(), sends[0].gain, sends[0].pan),
        (TrackId(1), Some(TrackId(2)), 0.5, -1.0)
    );
    assert_eq!((sends[0].tap, sends[0].muted, sends[0].inverted), (Tap::PreFader, true, true));
    assert_eq!(sends[0].audio, Some(Channels { start: 2, count: 2 }));
    assert_eq!(
        sends[1].to,
        Destination::Hardware {
            outputs: Channels { start: 2, count: 2 }
        }
    );
    assert_eq!(sends[1].gain, 0.25);
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert_eq!(said, ["track 2 \"In\": 1 receives from no track in the file: left out"]);
}

#[test]
fn effects_are_carried_as_their_id_and_raw_state_with_their_envelopes() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Vox\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n      BYPASS 1 0 0\n      <VST \"VST3: Pro-Q 3 (FabFilter)\" \"Pro-Q 3.vst3\" 0 \"\" 1234<5678> \"\"\n        c3RhdGU=\n      >\n      FXID {1}\n      <PARMENV 2:Gain 0 1 0.5\n        ACT 1 -1\n        VIS 1 1 1\n        ARM 0\n        PT 0 0.25 0\n        PT 2 0.75 0\n      >\n    >\n    <VOLENV2\n      ACT 1 -1\n      VIS 1 1 1\n      LANEHEIGHT 0 0\n      ARM 0\n      DEFSHAPE 0 -1 -1\n      PT 0 1 0\n      PT 4 0.5 0\n    >\n    <MUTEENV\n      ACT 1 -1\n      VIS 0 1 1\n      LANEHEIGHT 0 0\n      ARM 0\n      DEFSHAPE 1 -1 -1\n      PT 0 1 1\n      PT 2 0 1\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    assert_eq!(notes, []);
    let chain = state.effects.chain(Chain::Track(TrackId(1))).expect("the track's chain");
    let [layer] = chain.lanes.as_slice() else {
        panic!("one layer: {chain:?}")
    };
    let [eq] = layer.blocks.as_slice() else {
        panic!("one block: {layer:?}")
    };
    assert_eq!(eq.kind.processor().to_string(), "vst3:Pro-Q 3.vst3");
    assert!(eq.bypass, "BYPASS 1");
    assert!(
        eq.state.as_deref().is_some_and(|state| state.contains("c3RhdGU=")),
        "{:?}",
        eq.state
    );
    let id = effect_chains::BlockId(eq.id.parse().expect("a number"));
    let gain = state
        .automation
        .on(&Target::Parameter { slot: id, index: 2 }.address())
        .expect("the parameter's envelope");
    assert_eq!(gain.value_at(1.0), Some(0.5));
    let volume = state
        .automation
        .on(&Target::Volume(TrackId(1)).address())
        .expect("the volume envelope");
    assert_eq!(
        (volume.value_at(2.0), state.mode_for(&volume.target)),
        (Some(0.75), automation::Mode::TrimRead)
    );
    let mute = state.automation.on(&Target::Mute(TrackId(1)).address()).expect("the mute envelope");
    assert_eq!(
        (mute.value_at(0.0), mute.value_at(3.0)),
        (Some(0.0), Some(1.0)),
        "REAPER's 1 plays: turned over"
    );
}

#[test]
fn a_parameters_envelope_in_its_own_units_is_read_over_its_range_and_keeps_it() {
    // An Audio Unit's cutoff, 10 to 23 760 Hz, its points in hertz.
    let chain = "      BYPASS 0 0 0\n      <AU \"AU: AULowpass (Apple)\" \"Apple: AULowpass\" \"\" 1635083896<1819304307<1634758764\n        AAAA\n      >\n      FXID {1}\n      <PARMENV 0:0 10 23760 11885 \"Cutoff Frequency / Lowpass\"\n        ACT 1 -1\n        VIS 1 1 1\n        ARM 0\n        PT 0 10 0\n        PT 2 11885 0\n      >";
    let (state, _) = opened(&one_chain(chain));
    let [envelope] = state.automation.envelopes() else {
        panic!("one envelope")
    };
    let range = automation::ParameterRange {
        minimum: 10.0,
        maximum: 23760.0,
        default: 11885.0,
    };
    assert_eq!(envelope.range, Some(range));
    let values: Vec<f64> = envelope.points.iter().map(|point| point.value).collect();
    assert_eq!(values, [0.0, 0.5], "0 to 1 over the range");
    assert_eq!(envelope.saved_mode, None, "the header's 10 is the range's bottom, not a mode");
}

/// A track whose chain is `chain` (REAPER's lines, indented as it writes them).
fn one_chain(chain: &str) -> String {
    format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Kick\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n{chain}\n    >\n  >\n>\n"
    )
}

/// REAPER's VST3 block around `component` and `controller`: its header (two
/// pins in, two out), the plug-in's bytes, the trailer; each its own base64.
fn reaper_vst3(component: &[u8], controller: &[u8]) -> String {
    use base64::Engine as _;
    let mut payload = Vec::new();
    for (part, flag) in [(component, 1u32), (controller, 0)] {
        payload.extend((part.len() as u32).to_le_bytes());
        payload.extend(flag.to_le_bytes());
        payload.extend(part);
    }
    let mut header: Vec<u8> = Vec::new();
    for word in [0x7c87_9f8cu32, 0xfeed_5eee, 2, 1, 0, 2, 0, 2, 1, 0, 2, 0] {
        header.extend(word.to_le_bytes());
    }
    header.extend((payload.len() as u32).to_le_bytes());
    header.extend([1, 0, 0, 0, 0xff, 0xff, 0, 0]);
    let lines: Vec<String> = [header, payload, vec![0; 6]]
        .iter()
        .map(|segment| base64::engine::general_purpose::STANDARD.encode(segment))
        .collect();
    format!(
        "      <VST \"VST3: ValhallaRoom (Valhalla DSP, LLC)\" ValhallaRoom.vst3 0 \"\" 2089262988{{5653545275756D76616C68616C6C6172}} \"\"\n        {}\n      >\n      FXID {{1}}",
        lines.join("\n        ")
    )
}

#[test]
fn a_vst3_opens_by_its_class_id_with_its_own_state_as_its_host_keeps_it() {
    use base64::Engine as _;
    let (state, notes) = opened(&one_chain(&format!("      BYPASS 0 0 0\n{}", reaper_vst3(b"VstW room", b"ctl"))));
    assert_eq!(notes, []);
    let chain = state.effects.chain(Chain::Track(TrackId(1))).expect("the track's chain");
    let [room] = chain.lanes[0].blocks.as_slice() else {
        panic!("one block: {chain:?}")
    };
    assert_eq!(room.kind.processor().to_string(), "vst3:5653545275756D76616C68616C6C6172");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(room.state.as_deref().expect("a state"))
        .expect("base64");
    assert_eq!(plugin_host::State(bytes).vst3_parts(), Some((&b"VstW room"[..], &b"ctl"[..])));
}

/// REAPER's VST2 block around `chunk`: its header (two pins in, two out),
/// the chunk, the trailer (the program's name); each its own base64.
fn reaper_vst2(chunk: &[u8]) -> String {
    use base64::Engine as _;
    let mut header: Vec<u8> = Vec::new();
    for word in [0x7046_4346u32, 0xfeed_5eee, 2, 1, 0, 2, 0, 2, 1, 0, 2, 0] {
        header.extend(word.to_le_bytes());
    }
    header.extend((chunk.len() as u32).to_le_bytes());
    header.extend([1, 0, 0, 0, 0, 0, 0x10, 0]);
    let lines: Vec<String> = [header, chunk.to_vec(), b"\0Drumbus Magic\0".to_vec()]
        .iter()
        .map(|segment| base64::engine::general_purpose::STANDARD.encode(segment))
        .collect();
    format!(
        "      <VST \"VST: FabFilter Pro-C 3 (FabFilter)\" \"FabFilter Pro-C 3.vst\" 0 \"\" 1178809200<5653544643337066616266696C746572> \"\"\n        {}\n      >\n      FXID {{1}}",
        lines.join("\n        ")
    )
}

#[test]
fn a_vst2_keeps_its_file_and_its_chunk_for_the_vst3_that_stands_in() {
    use base64::Engine as _;
    let chunk = b"FFBS\x01\x00\x00\x00\x00\x00\x00\x00FC3p";
    let (state, notes) = opened(&one_chain(&format!("      BYPASS 0 0 0\n{}", reaper_vst2(chunk))));
    assert_eq!(notes, []);
    let chain = state.effects.chain(Chain::Track(TrackId(1))).expect("the track's chain");
    let [comp] = chain.lanes[0].blocks.as_slice() else {
        panic!("one block: {chain:?}")
    };
    assert_eq!(comp.kind.processor().to_string(), "vst:FabFilter Pro-C 3.vst");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(comp.state.as_deref().expect("a state"))
        .expect("base64");
    assert_eq!(bytes, chunk, "the chunk alone, REAPER's header and trailer left out");
}

#[test]
fn a_containers_effects_play_in_its_place_and_bypassing_it_bypasses_them() {
    let js = |name: &str, n: u32| format!("      BYPASS 0 0 0\n      <JS {name} \"\"\n        0 - -\n      >\n      FXID {{{n}}}");
    let container = |name: &str, bypass: u32, cfg: &str, inside: &str| {
        format!(
            "      BYPASS {bypass} 0 0\n      <CONTAINER Container {name}\n        CONTAINER_CFG {cfg}\n        SHOW 0\n        LASTSEL 0\n        DOCKED 0\n{inside}\n      >\n      FXID {{9}}"
        )
    };
    let chain = [
        js("utility/first", 1),
        container("Rescue", 0, "2 2 2 0", &js("utility/rescue", 2)),
        container(
            "Tone",
            1,
            "2 4 2 0",
            &format!(
                "{}\n{}",
                js("utility/tone", 3),
                container("Inner", 0, "2 2 2 0", &js("utility/inner", 4))
            ),
        ),
        js("utility/last", 5),
    ]
    .join("\n");
    let (state, notes) = opened(&one_chain(&chain));
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "track 1 \"Kick\": effect container \"Tone\" routes 4 channels: its effects play in the chain, in order, on the first two (channels 3 and up reach only sidechains)"
        ]
    );
    let blocks = &state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks;
    let played: Vec<(String, bool)> = blocks
        .iter()
        .map(|block| (block.kind.processor().to_string(), block.bypass))
        .collect();
    assert_eq!(
        played,
        [
            ("js:utility/first".to_owned(), false),
            ("js:utility/rescue".to_owned(), false),
            ("js:utility/tone".to_owned(), true),
            ("js:utility/inner".to_owned(), true),
            ("js:utility/last".to_owned(), false),
        ]
    );
}

#[test]
fn a_container_mixed_with_its_input_is_said_and_one_all_dry_is_off() {
    let wet = |wet: &str| {
        format!(
            "      BYPASS 0 0 0\n      <CONTAINER Container Par\n        CONTAINER_CFG 2 2 2 0\n        BYPASS 0 0 0\n        <JS utility/in \"\"\n          0 - -\n        >\n        FXID {{1}}\n      >\n      FXID {{9}}\n      WET {wet} 0"
        )
    };
    let bypassed = |state: &ProjectState| state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks[0].bypass;
    let (state, notes) = opened(&one_chain(&wet("0.4")));
    assert_eq!(
        whats(&notes),
        [&What::ContainerWet {
            name: "Par".into(),
            wet: 0.4
        }]
    );
    assert!(!bypassed(&state));
    let (state, notes) = opened(&one_chain(&wet("0")));
    assert!(notes.is_empty() && bypassed(&state), "{notes:?}");
}

#[test]
fn a_tracks_and_the_masters_effects_switched_off_as_one_are_their_chains_bypass_and_kept() {
    let chain = |fx: u32| {
        format!(
            "    FX {fx}\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n      BYPASS 0 0 0\n      <JS utility/volume \"\"\n        0 - -\n      >\n      FXID {{1}}\n    >"
        )
    };
    let file = format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  MASTER_FX 0\n  <MASTERFXLIST\n    SHOW 0\n    LASTSEL 0\n    DOCKED 0\n    BYPASS 0 0 0\n    <JS utility/volume \"\"\n      0 - -\n    >\n    FXID {{9}}\n  >\n  <TRACK\n    NAME Off\n{}\n  >\n  <TRACK\n    NAME On\n{}\n  >\n>\n",
        chain(0),
        chain(1)
    );
    let (state, _) = opened(&file);
    let bypassed = |owner| state.effects.chain(owner).map(|chain| chain.bypass);
    assert_eq!(
        [
            bypassed(Chain::Track(TrackId(1))),
            bypassed(Chain::Track(TrackId(2))),
            bypassed(Chain::Master)
        ],
        [Some(true), Some(false), Some(true)]
    );
    // The master's `<MASTERFXLIST>` is its chain, kept (it used to be read as nothing).
    let master = state.effects.chain(Chain::Master).expect("the master's chain");
    let kinds: Vec<String> = master
        .lanes
        .iter()
        .flat_map(|layer| &layer.blocks)
        .map(|block| block.kind.processor().to_string())
        .collect();
    assert_eq!(kinds, ["js:utility/volume"]);
}

#[test]
fn an_items_take_envelopes_are_the_items_own() {
    let envelopes = "      <VOLENV\n        ACT 1 -1\n        VIS 1 1 1\n        LANEHEIGHT 0 0\n        ARM 0\n        DEFSHAPE 0 -1 -1\n        VOLTYPE 1\n        PT 0 1 0\n        PT 1 0.5 0\n      >\n      <PANENV\n        ACT 0 -1\n        PT 0 -0.5 0\n      >\n      <PITCHENV\n        ACT 1 -1\n        PT 0 2 0\n      >";
    let file = one_item("").replace(
        "        FILE \"Media/a.wav\"\n      >\n",
        &format!("        FILE \"Media/a.wav\"\n      >\n{envelopes}\n"),
    );
    let (state, notes) = opened(&file);
    let item = state.items.all()[0].id;
    let volume = state
        .automation
        .on(&Target::ItemVolume(item).address())
        .expect("the item's volume envelope");
    assert_eq!((volume.value_at(0.0), volume.value_at(1.0)), (Some(1.0), Some(0.5)));
    // `VOLTYPE 1`: half way along REAPER's fader.
    let taper = curve::Scaling::Fader;
    let half = taper.gain((taper.to_curve(1.0) + taper.to_curve(0.5)) / 2.0);
    assert!((volume.value_at(0.5).expect("a level") - half).abs() < 1e-9);
    let pan = state
        .automation
        .on(&Target::ItemPan(item).address())
        .expect("the item's pan envelope");
    assert!(pan.bypassed, "ACT 0");
    assert_eq!(whats(&notes), [&What::Envelopes { count: 1 }], "the pitch envelope, noted");
}

#[test]
fn a_video_effect_is_noted_and_left_out_and_the_rest_of_its_chain_kept() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Vox\n    <FXCHAIN\n      SHOW 0\n      LASTSEL 0\n      DOCKED 0\n      BYPASS 0 0 0\n      <VIDEO_EFFECT \"Video processor\" \"\"\n      >\n      FXID {1}\n      BYPASS 0 0 0\n      <JS \"utility/volume\" \"\"\n        0.000000 - - - - -\n      >\n      FXID {2}\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert!(said.iter().any(|note| note.contains("no host loads its format")), "{said:?}");
    let chain = state.effects.chain(Chain::Track(TrackId(1))).expect("the track's chain");
    let kinds: Vec<String> = chain.lanes[0]
        .blocks
        .iter()
        .map(|block| block.kind.processor().to_string())
        .collect();
    assert_eq!(kinds, ["js:utility/volume"]);
}

/// What the seven reference sessions still hold that isn't carried.
#[test]
fn the_reference_sessions_carry_everything_but_what_is_listed() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../reference/6985ad98f/sessions");
    let mut report = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .expect("the sessions")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    names.sort();
    for session in names {
        let Some(rpp) = std::fs::read_dir(&session)
            .expect("a session")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("rpp")))
        else {
            continue;
        };
        let (state, notes) = opened(&std::fs::read_to_string(&rpp).expect("readable"));
        let kinds: std::collections::BTreeSet<String> = notes
            .iter()
            .map(|note| {
                serde_json::to_value(&note.what).expect("JSON")["what"]
                    .as_str()
                    .expect("a word")
                    .to_string()
            })
            .collect();
        report.push(format!(
            "{}: {} tracks, {} items, {} tempo changes, {} marks, {} sends, {} effects, {} envelopes; not carried: {kinds:?}",
            session.file_name().expect("a name").to_string_lossy(),
            state.tracks.len(),
            state.items.all().len(),
            state.tempo.points().len(),
            state.marks.markers().len() + state.marks.regions().len(),
            state.routing.sends().len(),
            state
                .effects
                .chains()
                .iter()
                .flat_map(|owned| &owned.chain.lanes)
                .map(|layer| layer.blocks.len())
                .sum::<usize>(),
            state.automation.envelopes().len(),
        ));
    }
    assert_eq!(report.len(), 7, "{report:#?}");
    println!("{}", report.join("\n"));
}

#[test]
fn opening_twice_gives_the_same_actions_and_they_name_no_file_format() {
    let first = open(&read(DRUM_KIT));
    assert_eq!(first, open(&read(DRUM_KIT)));
    assert!(first.actions.iter().all(|action| !matches!(action, ProjectAction::History(_))));
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  PANMODE 4\n>\n";
    let json = serde_json::to_value(&open(&read(file)).not_carried).expect("JSON");
    assert_eq!(json[0]["place"]["place"], "project");
    assert_eq!(json[0]["what"]["what"], "pan_mode");
}

/// REAPER 7's fixed lanes and comps, and an item's takes: the rpp crate's
/// fixture, where lane 4 of track "In" feeds comp lanes 0 and 1.
const LANES: &str = include_str!("../../rpp/resources/Template-with-takes-lanes.RPP");

fn track_named<'a>(state: &'a ProjectState, name: &str) -> &'a track::Track {
    state.tracks.all().iter().find(|track| track.name == name).expect(name)
}

#[test]
fn fixed_lanes_and_their_comps_are_carried_with_ids_for_indices() {
    use comping::{Choice, Comping};
    use project::lanes::Owner;
    let (state, notes) = opened(LANES);
    let input = track_named(&state, "In").id;
    let lanes: Comping = state.comping(Owner::Track(input));
    let names: Vec<&str> = lanes.lanes().iter().map(|lane| lane.name.as_str()).collect();
    assert_eq!(names, ["Custom Lane Name", "C1", "1", "2", "3"]);
    let lane = |n: usize| lanes.lanes()[n].id;
    assert_eq!(lanes.active(), Some(Choice::Lane(lane(0))), "LANESOLO 1: the first lane plays");
    type Comp<'a> = (&'a str, Vec<(f64, f64, comping::LaneId, f64)>);
    let comps: Vec<Comp<'_>> = lanes
        .comps()
        .iter()
        .map(|comp| {
            (
                comp.name.as_str(),
                comp.areas
                    .iter()
                    .map(|area| (area.start, area.end, area.lane, area.fade_in))
                    .collect(),
            )
        })
        .collect();
    let area = vec![(2.0, 5.20533333333333, lane(4), 0.01)];
    assert_eq!(comps, [("Custom Lane Name", area.clone()), ("C1", area)]);
    // Every item on In sits on one of its lanes, by id.
    let on_lanes: Vec<Option<comping::LaneId>> = state.items.on(input).map(|item| item.lane).collect();
    assert!(
        on_lanes.iter().all(|lane| lane.is_some_and(|lane| lanes.lane(lane).is_some())),
        "{on_lanes:?}"
    );
    assert!(!whats(&notes).iter().any(|what| matches!(what, What::SeveralLanesPlay { .. })));
}

#[test]
fn an_item_s_takes_are_its_own_lanes_with_the_selected_one_chosen() {
    use comping::Choice;
    use project::lanes::Owner;
    let (state, _) = opened(LANES);
    let input = track_named(&state, "In").id;
    let item = state
        .items
        .on(input)
        .find(|item| state.compings.get(Owner::Item(item.id)).is_some())
        .expect("the three-take item");
    let takes = state.comping(Owner::Item(item.id));
    let names: Vec<&str> = takes.lanes().iter().map(|lane| lane.name.as_str()).collect();
    assert_eq!(
        names,
        ["04-In-250919_0640.wav", "04-In-250919_0641.wav", "04-In-250919_0641-01.wav"]
    );
    let third = takes.lanes()[2].id;
    assert_eq!(takes.active(), Some(Choice::Lane(third)), "TAKE SEL");
    let source = |lane| AudioItem::from_data(item.content(lane).1).map(|audio| audio.source.0);
    assert_eq!(
        source(third).as_deref(),
        Some("Media/04-In-250919_0641-01.wav"),
        "the item's own content"
    );
    assert_eq!(source(takes.lanes()[0].id).as_deref(), Some("Media/04-In-250919_0640.wav"));
    // And it opens through the document's actions: built again, equal.
    let built = ProjectState::default().apply_all(&state.building_actions()).unwrap();
    assert_eq!(built, state);
}

/// Groups and VCAs, solo defeat, a track's pan law, its colour, its parent
/// send's channel, and the project's and master's pan mode, carried.
#[test]
fn groups_vcas_and_the_mixers_settings_are_carried() {
    // Slot 1: Kick leads volume and mute, Snare follows them. Slot 2: the
    // VCA track leads the VCA, Kick and Snare follow it (Snare pre-FX).
    // GROUP_FLAGS fields: 1 volume lead, 2 follow, 5 mute lead, 6 follow,
    // 21 VCA lead, 22 follow, 23 pre-FX follow.
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0
  PANMODE 5
  MASTER_PANMODE 6
  <TRACK
    NAME VCA
    GROUP_FLAGS 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 0 0 0 0
  >
  <TRACK
    NAME Kick
    PEAKCOL 16777471
    WIDTH -1
    VOLPAN 1 0 0.5 -1
    MUTESOLO 0 0 1
    MAINSEND 1 2
    GROUP_FLAGS 1 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 0 0 0
  >
  <TRACK
    NAME Snare
    VOLPAN 1 0 -1 -1 1
    GROUP_FLAGS 0 1 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 2 2 0 0
  >
>
";
    let (state, notes) = opened(file);
    assert!(notes.is_empty(), "{notes:#?}");
    let (vca, kick, snare) = (TrackId(1), TrackId(2), TrackId(3));
    let slot1 = state.groups.get(group::GroupId(1)).expect("slot 1");
    assert_eq!(slot1.role(kick, group::Family::Volume), Some(group::Role::Lead));
    assert_eq!(slot1.role(snare, group::Family::Mute), Some(group::Role::Follow));
    assert_eq!(slot1.role(snare, group::Family::Pan), None, "pan isn't linked");
    assert_eq!(state.groups.vca_leads(kick), [vca].into());
    assert_eq!(
        state.groups.vca_leads(snare),
        [vca].into(),
        "a pre-FX follower (fields 22 and 23) follows"
    );
    let snare_member = &state.groups.get(group::GroupId(2)).expect("slot 2").members[&snare];
    assert!(snare_member.modifiers.contains(&group::Modifier::VcaPreFx));
    let strip = state.mixer.strip(kick);
    assert!(strip.solo_safe);
    assert_eq!(strip.pan_law, Some(0.5));
    assert_eq!(strip.parent_offset, 2);
    assert_eq!(strip.width, -1.0, "swapped stereo");
    assert_eq!(state.mixer.strip(snare).width, 1.0, "normal by default");
    assert_eq!(state.mixer.strip(snare).pan_law, None, "-1 is the project's");
    assert_eq!(state.mixer.look(kick).color, Some(0xFF_00_00), "PEAKCOL 0x010000FF: red");
    assert_eq!(state.mixer.pan_mode, mixer::PanMode::StereoPan);
    assert_eq!(state.mixer.master.pan_mode, Some(mixer::PanMode::DualPan));
    // Grouped as REAPER would: moving Kick's fader moves Snare's.
    let moved = state
        .apply(&ProjectAction::Grouped {
            grouped: mixer::MixerAction::SetVolume {
                id: kick.into(),
                gain: 0.5,
            },
        })
        .expect("allowed");
    assert_eq!(moved.mixer.strip(snare).gain, 0.5);
}

#[test]
fn every_master_hardware_output_is_carried_in_order() {
    // Outputs 1/2, then 33/34 muted: both kept, 1/2 first, as REAPER lists them.
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  MASTERHWOUT 0 0 1 0 0 0 0 -1\n  MASTERHWOUT 32 0 0.75 0 1 0 0 -1\n  MASTERHWOUT 1048 0 0.5 0 0 0 0 -1\n>\n";
    let (state, _) = opened(file);
    let outputs: Vec<(u32, bool)> = state
        .mixer
        .master_outputs
        .iter()
        .map(|output| (output.outputs.start, output.muted))
        .collect();
    assert_eq!(outputs, [(0, false), (32, true), (24, false)]);
    assert_eq!(state.mixer.master_outputs[2].outputs.count, 1);
    assert_eq!(state.mixer.master_outputs[2].gain, 0.5);
}

#[test]
fn the_reference_sessions_still_open_whole() {
    for text in [MULTITRACK, DRUM_KIT, WALTZ] {
        let (state, _) = opened(text);
        assert_eq!(state.mixer.master_outputs.len(), 1);
    }
}

/// A MIDI source at 480 ticks a quarter: a C for a quarter, a CC, a pitch
/// bend, a marker and sysex in `<X>` blocks, an E still open at the end,
/// and REAPER's all-notes-off at the source's length (two bars).
const MIDI_ITEM: &str = "<REAPER_PROJECT 0.1 \"7.0\" 0
  TIMELOCKMODE 1
  <TRACK
    NAME Keys
    BEAT 0
    <ITEM
      POSITION 2
      LENGTH 4
      SNAPOFFS 0.5
      BEAT 2
      COLOR 33489151 B
      LOOP 1
      NAME m
      <SOURCE MIDI
        HASDATA 1 480 QN
        E 0 90 3c 64
        E 0 b0 01 40
        E 480 80 3c 20
        E 0 e0 00 60
        <X 240 0
          /wZBbTc=
        >
        <X 0 0
          8H4B9w==
        >
        E 0 90 40 50
        E 3120 b0 7b 00
        IGNTEMPO 1 90.00000000 3 4
      >
    >
  >
>
";

#[test]
fn a_midi_item_carries_its_notes_events_length_and_own_tempo() {
    let (state, notes) = opened(MIDI_ITEM);
    let item = &state.items.all()[0];
    let content = midi_item::MidiItem::of(item).expect("a MIDI item");
    let mut notes_in: Vec<midi_item::Note> = content.notes.values().copied().collect();
    notes_in.sort_by_key(|note| note.start);
    assert_eq!(
        notes_in,
        [
            midi_item::Note {
                release: 32,
                ..midi_item::Note::new(0, 960, 60, 100)
            },
            midi_item::Note::new(1440, 6240, 64, 80),
        ],
        "ticks at 960 a quarter; the open E lasts to the end"
    );
    assert_eq!(content.length, 7680, "two bars: REAPER's all-notes-off");
    let bodies: Vec<&midi_item::Body> = content.events.values().map(|event| &event.body).collect();
    assert_eq!(bodies.len(), 4, "{bodies:?}");
    assert!(bodies.contains(&&midi_item::Body::Channel {
        channel: 0,
        message: midi_item::Message::PitchBend { value: 4096 },
        shape: midi_item::CurveShape::Square,
    }));
    assert!(bodies.contains(&&midi_item::Body::Text {
        kind: midi_item::TextKind::Marker,
        text: "Am7".into()
    }));
    assert!(bodies.contains(&&midi_item::Body::Sysex {
        bytes: vec![0xf0, 0x7e, 0x01, 0xf7]
    }));
    assert_eq!(item.ruler, timebase::Ruler::from_igntempo(true, 90.0, 3, 4));
    assert!(notes.is_empty(), "a MIDI item and its loop are carried and played: {notes:#?}");
}

#[test]
fn timebases_snap_offset_and_colour_are_carried() {
    let (state, _) = opened(MIDI_ITEM);
    let item = &state.items.all()[0];
    assert_eq!(state.timebases.project, timebase::Timebase::Beats, "TIMELOCKMODE 1");
    assert_eq!(state.timebases.track(TrackId(1)), Some(timebase::Timebase::Time), "track BEAT 0");
    assert_eq!(item.timebase, Some(timebase::Timebase::BeatsPosition), "item BEAT 2");
    assert_eq!(
        state.timebases.resolve(item.timebase, item.track),
        timebase::Timebase::BeatsPosition
    );
    assert!(item.beats.is_some());
    assert_eq!(
        (item.snap_offset, item.color, item.loop_source),
        (0.5, Some(0xff00ff), true),
        "COLOR with REAPER's chosen flag"
    );
}

#[test]
fn stretch_markers_are_carried() {
    let (state, notes) = opened(&one_item("      SM 0 0\n      SM 1 1.5 0.25"));
    let markers = &state.items.all()[0].stretch_markers;
    assert!(whats(&notes).is_empty(), "stretch markers are played now: {notes:?}");
    assert_eq!(
        markers,
        &[
            item::StretchMarker::new(0.0, 0.0),
            item::StretchMarker {
                slope: 0.25,
                ..item::StretchMarker::new(1.0, 1.5)
            }
        ]
    );
}

/// REAPER's video items are carried as video items (picture only for now,
/// what the file is left for a decoder), keeping their place, slip, rate,
/// fades and mute.
#[test]
fn a_video_item_is_carried_as_a_video_item() {
    let text = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"V\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      FADEIN 0 0.5 0 0 0 0 0\n      NAME clip\n      SOFFS 3\n      <SOURCE VIDEO\n        FILE \"Media/clip.mp4\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(text);
    let item = &state.items.all()[0];
    assert_eq!(item.kind, video_item::KIND);
    assert_eq!(
        (item.position, item.length, item.offset, item.fade_in.seconds),
        (1.0, 2.0, 3.0, 0.5)
    );
    let video = VideoItem::of(item).expect("a video item");
    assert_eq!((video.source.0.as_str(), video.info, video.audio), ("Media/clip.mp4", None, None));
    assert_eq!(whats(&notes), [&What::VideoSound]);
}

/// REAPER writes a colour `0x01BBGGRR` (red in the low byte, the
/// `0x01000000` flag set when one was chosen); the project keeps
/// `0xRRGGBB`. Each kind with a colour whose bytes differ, so a swap shows,
/// and each with no colour chosen carried as none, not black.
mod colours {
    use super::*;

    /// `0x01BBGGRR` for `0xRRGGBB`, as REAPER writes it.
    fn native(rgb: u32) -> u32 {
        0x0100_0000 | (rgb & 0xff) << 16 | (rgb & 0xff00) | (rgb >> 16)
    }

    fn file(track: Option<u32>, item: Option<u32>, marker: Option<u32>, region: Option<u32>) -> String {
        let (t, i, m, r) = (
            track.map_or(16576, native),
            item.map_or(0, native),
            marker.map_or(0, native),
            region.map_or(0, native),
        );
        format!(
            "<REAPER_PROJECT 0.1 \"7.0\" 0\n  MARKER 1 1 Hit 0 {m} 1 B {{00000000-0000-0000-0000-000000000001}} 0\n  MARKER 2 2 Chorus 1 {r} 1 B {{00000000-0000-0000-0000-000000000002}} 0\n  MARKER 2 6 \"\" 1\n  <TRACK\n    NAME Lead\n    PEAKCOL {t}\n    <ITEM\n      POSITION 0\n      LENGTH 1\n      COLOR {i} B\n      <SOURCE MIDI\n        HASDATA 1 960 QN\n        E 3840 b0 7b 00\n      >\n    >\n  >\n>\n"
        )
    }

    #[test]
    fn a_tracks_colour_is_read_red_as_red() {
        let (state, _) = opened(&file(Some(0xC9_45_40), None, None, None));
        assert_eq!(state.mixer.look(TrackId(1)).color, Some(0xC9_45_40));
    }

    #[test]
    fn an_items_colour_is_read_blue_as_blue() {
        let (state, _) = opened(&file(None, Some(0x00_00_FF), None, None));
        assert_eq!(state.items.all()[0].color, Some(0x00_00_FF));
    }

    #[test]
    fn a_markers_colour_is_read_as_chosen() {
        let (state, _) = opened(&file(None, None, Some(0x99_66_33), None));
        assert_eq!(state.marks.markers()[0].color, Some(0x99_66_33));
    }

    #[test]
    fn a_regions_colour_is_read_as_chosen() {
        let (state, _) = opened(&file(None, None, None, Some(0x00_80_FF)));
        assert_eq!(state.marks.regions()[0].color, Some(0x00_80_FF));
    }

    #[test]
    fn reapers_own_numbers_read_as_the_colours_they_are() {
        // `MARKER … "Intro" 1 20132812`: 0x013333CC, REAPER's red.
        assert_eq!(crate::carry::color(20_132_812), Some(0xCC_33_33));
        assert_eq!(crate::carry::color(0x01_FF_00_FF), Some(0xFF_00_FF));
        assert_eq!(crate::carry::color(0x0000_00FF), None, "no flag: none chosen");
    }

    #[test]
    fn no_colour_chosen_is_none_not_black() {
        // PEAKCOL 16576 is what REAPER writes for a track left alone (no flag).
        let (state, _) = opened(&file(None, None, None, None));
        assert_eq!(state.mixer.look(TrackId(1)).color, None);
        assert_eq!(state.items.all()[0].color, None);
        assert_eq!((state.marks.markers()[0].color, state.marks.regions()[0].color), (None, None));
        // Black chosen is black.
        let (state, _) = opened(&file(Some(0), None, None, None));
        assert_eq!(state.mixer.look(TrackId(1)).color, Some(0));
    }
}

/// `FADEIN`/`FADEOUT`'s third field is the automatic crossfade's length
/// (in vienna_couch it's each item's overlap with its neighbour, exactly),
/// and that's what plays; it isn't a curve.
#[test]
fn an_automatic_crossfade_plays_for_its_own_length() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    <ITEM\n      POSITION 0\n      LENGTH 1\n      FADEIN 1 0.01 0.0231561445469 1 1 0 0\n      FADEOUT 1 0.01 0 1 0 0 0\n      <SOURCE MIDI\n        HASDATA 1 960 QN\n        E 3840 b0 7b 00\n      >\n    >\n  >\n>\n";
    let (state, _) = opened(file);
    let item = &state.items.all()[0];
    assert_eq!(
        item.fade_in.seconds, 0.0231561445469,
        "the crossfade's length, not the manual 10 ms"
    );
    assert_eq!(item.fade_in.curve, 0.0, "field 3 isn't a curve");
    assert_eq!(item.fade_out.seconds, 0.01, "no crossfade: the manual length");
}

/// `PANLAW` is a gain at the centre, a fraction (ReaScript's `D_PANLAW`:
/// 0.5 is -6 dB): the mixer's project law, not its whole part.
#[test]
#[expect(
    clippy::approx_constant,
    reason = "the pan law as REAPER writes it, to 14 digits: not the constant"
)]
fn the_projects_pan_law_is_carried_as_the_fraction_it_is() {
    let (state, notes) = opened("<REAPER_PROJECT 0.1 \"7.0\" 0\n  PANLAW 0.70710678118655\n>\n");
    assert!(notes.is_empty(), "{notes:#?}");
    assert_eq!(state.mixer.settings().pan_law, 0.70710678118655);
}

/// Item `BEAT 2` is REAPER's "beats (position only)" (`C_BEATATTACHMODE`).
#[test]
fn an_items_beats_position_only_is_named_and_carried() {
    let file = rpp::parse_project_text(MIDI_ITEM).expect("a project");
    assert_eq!(file.tracks[0].items[0].beat, Some(crate::ItemTimebase::BeatsPositionOnly));
}

/// `Em` is a muted event and `e` a selected one; each one's delta counts,
/// so what comes after stays where it was. A note muted by its note-on is
/// carried muted.
#[test]
fn a_muted_midi_note_keeps_its_place_and_whats_after_it_too() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    <ITEM\n      POSITION 0\n      LENGTH 4\n      <SOURCE MIDI\n        HASDATA 1 960 QN\n        E 0 90 3c 60\n        Em 960 90 3e 60\n        E 960 80 3c 00\n        Em 0 80 3e 00\n        e 960 90 40 60\n        e 960 80 40 00\n        E 960 b0 7b 00\n      >\n    >\n  >\n>\n";
    let parsed = read(file);
    let midi = parsed.tracks[0].items[0].takes[0]
        .source
        .as_ref()
        .and_then(|source| source.midi_data.as_ref())
        .expect("MIDI");
    let flags: Vec<(bool, bool)> = midi.events.iter().map(|event| (event.selected, event.muted)).collect();
    assert_eq!(
        flags,
        [
            (false, false),
            (false, true),
            (false, false),
            (false, true),
            (true, false),
            (true, false),
            (false, false)
        ]
    );
    let (state, _) = opened(file);
    let content = midi_item::MidiItem::of(&state.items.all()[0]).expect("a MIDI item");
    let mut notes: Vec<(i64, i64, u8, bool)> = content
        .notes
        .values()
        .map(|note| (note.start, note.length, note.pitch, note.muted))
        .collect();
    notes.sort();
    assert_eq!(
        notes,
        [(0, 1920, 60, false), (960, 960, 62, true), (2880, 960, 64, false)],
        "after the muted note, nothing moves"
    );
}

/// One item of `length` s at 1 s, its take offset `soffs` into a SECTION
/// source (`section`'s lines) of `Media/a.wav`. Written by hand from
/// REAPER's chunk format: unverified against a file REAPER saved
/// (`section.rs`).
fn sectioned(length: f64, soffs: f64, section: &str) -> String {
    format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T\"\n    <ITEM\n      POSITION 1\n      LENGTH {length}\n      SOFFS {soffs}\n      NAME it\n      <SOURCE SECTION\n{section}\n        <SOURCE WAVE\n          FILE \"Media/a.wav\"\n        >\n      >\n    >\n  >\n>\n"
    )
}

#[test]
fn a_reversed_section_is_a_reversed_item_from_where_its_run_ends() {
    // The section: 3 s of the source from 0.5 s, reversed. The take starts
    // 0.25 s into it (from its end, 3.25 s of the source) and plays 2 s
    // backwards, to 1.25 s: the item's content, held forward, from 1.25 s.
    let (state, notes) = opened(&sectioned(
        2.0,
        0.25,
        "        LENGTH 3\n        MODE 2\n        STARTPOS 0.5\n        OVERLAP 0.01",
    ));
    let item = &state.items.all()[0];
    assert!(item.reversed);
    assert!((item.offset - 1.25).abs() < 1e-12, "{}", item.offset);
    assert_eq!(AudioItem::from_data(&item.data), Some(AudioItem::new("Media/a.wav")));
    assert!(whats(&notes).is_empty(), "{notes:?}");
}

#[test]
fn a_forward_section_offsets_the_item_and_running_past_its_end_is_noted() {
    let forward = "        LENGTH 3\n        MODE 0\n        STARTPOS 0.5";
    let (state, notes) = opened(&sectioned(2.0, 0.25, forward));
    let item = &state.items.all()[0];
    assert!(!item.reversed);
    assert!((item.offset - 0.75).abs() < 1e-12, "the section's start and the take's offset");
    assert!(whats(&notes).is_empty());
    // 4 s from 0.25 s of a 3 s section: 1.25 s past its end.
    let (_, notes) = opened(&sectioned(4.0, 0.25, forward));
    assert!(
        matches!(whats(&notes).as_slice(), [What::PastItsSection { seconds }] if (seconds - 1.25).abs() < 1e-12),
        "{notes:?}"
    );
    // Reversed to the source's end (LENGTH 0): played forward, noted.
    let (state, notes) = opened(&sectioned(2.0, 0.0, "        LENGTH 0\n        MODE 2\n        STARTPOS 0.5"));
    assert!(!state.items.all()[0].reversed);
    assert_eq!(whats(&notes), [&What::ReversedToTheSourcesEnd]);
}

/// Two takes, the second playing: a section 10 s into its file. The first,
/// chosen, starts where its own offset says, not 10 s on.
#[test]
fn a_take_beside_one_from_a_section_keeps_its_own_place() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      SOFFS 0.5\n      NAME one\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n      TAKE SEL\n      NAME two\n      SOFFS 0.25\n      <SOURCE SECTION\n        LENGTH 3\n        MODE 0\n        STARTPOS 10\n        <SOURCE WAVE\n          FILE \"Media/b.wav\"\n        >\n      >\n    >\n  >\n>\n";
    let (state, _) = opened(file);
    let item = &state.items.all()[0];
    assert!((item.offset - 10.25).abs() < 1e-12, "{}", item.offset);
    assert_eq!(item.takes.iter().map(|take| take.offset).collect::<Vec<_>>(), [0.5]);
}

/// What REAPER does with a track's or a project's time that the project
/// can't, and what of the file couldn't be read, are said.
#[test]
fn an_offset_track_another_rate_and_an_unread_line_are_said() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  PLAYRATE 1.05 0 0.25 4\n  <TRACK\n    NAME \"Late\"\n    PLAYOFFS 0.02 0\n    PERF loud\n  >\n  <TRACK\n    NAME \"Off\"\n    PLAYOFFS 0.02 1\n  >\n>\n";
    let (state, notes) = opened(file);
    assert_eq!(state.tracks.all().len(), 2, "a line that can't be read costs no track");
    let what = whats(&notes);
    assert!(
        matches!(what[0], What::ProjectRate { rate } if (rate - 1.05).abs() < 1e-9),
        "{what:?}"
    );
    assert!(
        matches!(what[1], What::Unread { part } if part.starts_with("PERF loud")),
        "{what:?}"
    );
    assert_eq!(what[2..], [&What::PlayOffset { by: 0.02, samples: false }]);
}

/// REAPER's rating of a take is the take's here too, on the lane its item
/// is on; the playing take of several is the item itself, which has none
/// (a copy of it would play on when the item is changed), and it's said.
#[test]
fn a_takes_rating_comes_with_it() {
    let rated = one_item("      YPOS 0 1 2\n      TKM 0 :) 0 2").replace(
        "    NAME \"T\"\n",
        "    NAME \"T\"\n    FREEMODE 2\n    FIXEDLANES 9 0 0 0 0\n    LANESOLO 1 0 0 0 0 0 0 0\n    ITEMLANES 1\n",
    );
    let (state, notes) = opened(&rated);
    let item = &state.items.all()[0];
    assert!(notes.is_empty(), "{notes:?}");
    let take = item.take(item.lane.expect("on a lane")).expect("its lane's take");
    assert_eq!((take.rating, take.markers.len()), (Some(item::Rating::Up(1)), 1));

    let two = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      NAME one\n      TKM 0 :( 0 2\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n      TAKE SEL\n      NAME two\n      SOFFS 3\n      TKM 3 :))) 0 2\n      <SOURCE WAVE\n        FILE \"Media/b.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(two);
    let item = &state.items.all()[0];
    assert_eq!(
        item.takes.iter().map(|take| (take.rating, take.offset)).collect::<Vec<_>>(),
        [(Some(item::Rating::Down), 0.0)]
    );
    let left = What::TakeMarkers { count: 1, kept: false };
    assert_eq!(whats(&notes), [&left]);
    let (_, notes) = opened(&one_item("      TKM 0 :) 0 2"));
    assert_eq!(whats(&notes), [&left]);
}

/// REAPER keeps a flipped polarity as a volume below 0: the item's own, flipped.
#[test]
fn a_take_with_its_polarity_flipped_is_flipped_not_silent() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"Snare Bottom\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n      VOLPAN 1 0 -0.5 -1\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    assert_eq!(AudioItem::from_data(&state.items.all()[0].data).map(|audio| audio.gain), Some(0.5));
    assert!(audio_item::inverted(&state.items.all()[0].data));
    assert!(notes.is_empty(), "{notes:?}");
}

/// REAPER's "record: disable (input monitoring only)" (`REC`'s fourth
/// field, 2) is a track armed to play through, writing nothing.
#[test]
fn a_track_recording_nothing_in_reaper_is_monitor_only_here() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Amp\n    REC 1 0 1 2 0 0 0 0\n  >\n  <TRACK\n    NAME Vox\n    REC 1 0 1 0 0 0 0 0\n  >\n>\n";
    let (state, _) = opened(file);
    assert_eq!(state.mixer.strip(TrackId(1)).record, mixer::Record::MonitorOnly);
    assert!(!state.mixer.strip(TrackId(1)).records());
    assert_eq!(state.mixer.strip(TrackId(2)).record, mixer::Record::Input);
}

// ── old data: envelopes REAPER keeps (automation 15, #1127) ──────────────

/// Written by hand from REAPER's file format, `POOLEDENVINST`'s fields in
/// the order `rpp` reads them (pool first): a pool, in quarter notes and
/// `PPT` points as REAPER 7 saves one (checked against a file it saved: a
/// 2 s pool at 120 bpm is `SRCLEN 4`); track 1 in latch with a trim
/// envelope and a pooled item on its volume; track 2 receiving track 1
/// with the send's volume enveloped.
const KEPT: &str = "<REAPER_PROJECT 0.1 \"7.0\" 0
  TEMPO 120 4 4 0
  <POOLEDENV
    ID 3
    NAME \"Swell\"
    SRCLEN 4
    PPT 0 0.25 0 0 0
    PPT 4 0.75 0 0 0
  >
  <TRACK
    NAME \"Vox\"
    AUTOMODE 4
    <VOLENV2
      EGUID {11111111-1111-1111-1111-111111111111}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 1
      DEFSHAPE 0 -1 -1
      PT 0 1 0
      PT 10 1 0
      POOLEDENVINST 3 4 4 0 1 0 0.5 1 1 0 0 1 0 0 0 0
    >
    <TRIMVOLENV
      EGUID {22222222-2222-2222-2222-222222222222}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
    >
  >
  <TRACK
    NAME \"Bus\"
    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 0 -1 ''
    <AUXVOLENV
      EGUID {33333333-3333-3333-3333-333333333333}
      ACT 1 -1
      VIS 1 1 1
      LANEHEIGHT 0 0
      ARM 0
      DEFSHAPE 0 -1 -1
      PT 0 0.5 0
      PT 4 1 0
    >
  >
>
";

#[test]
fn a_send_envelope_lands_on_the_send_and_a_trim_on_the_trim() {
    let (state, _) = opened(KEPT);
    let send = state.routing.sends().first().expect("track 2's receive is a send").id;
    let on_send = state
        .automation
        .on(&Target::SendVolume(send).address())
        .expect("the send's volume envelope");
    assert_eq!(
        on_send.points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>(),
        [(0.0, 0.5), (4.0, 1.0)]
    );
    let trim = parameters::Address::new(parameters::Holder::Track(1), parameters::strip::TRIM_VOLUME);
    assert_eq!(
        state.automation.on(&trim).map(|e| e.points.len()),
        Some(1),
        "TRIMVOLENV is the trim envelope"
    );
    let by_name =
        |e: &&automation::Envelope| matches!(&e.target.parameter, parameters::ParameterId::Name(name) if name.starts_with("other/"));
    assert!(!state.automation.envelopes().iter().any(|e| by_name(&e)), "nothing left by name");
}

#[test]
fn a_tracks_automode_is_its_mode() {
    let (state, _) = opened(KEPT);
    assert_eq!(
        state.automation.mode_of(automation::ModeOwner::Track(TrackId(1))),
        automation::Mode::Latch
    );
    assert_eq!(
        state.automation.mode_of(automation::ModeOwner::Track(TrackId(2))),
        automation::Mode::TrimRead
    );
}

#[test]
fn pooled_items_are_carried_on_their_pool() {
    let (state, notes) = opened(KEPT);
    let pool = state.automation_items.pool(automation::PoolId(3)).expect("the pool");
    assert_eq!((pool.length, pool.points.len()), (2.0, 2));
    let item = state.automation_items.items().first().expect("the instance");
    let volume = state.automation.on(&Target::Volume(TrackId(1)).address()).expect("the volume");
    assert_eq!(
        (item.envelope, item.pool, item.at, item.length, item.loops),
        (volume.id, automation::PoolId(3), 4.0, 4.0, true)
    );
    // REAPER's baseline 0.5 with amplitude 1 leaves the curve as it is.
    assert_eq!((item.baseline, item.amplitude), (0.0, 1.0));
    assert_eq!(
        state.automation_items.value_at(volume, 5.0),
        Some(0.5),
        "half way up the pool's ramp, a second in"
    );
    assert!(
        !whats(&notes).iter().any(|what| matches!(what, What::AutomationItems { .. })),
        "no items left out: {notes:?}"
    );
}

/// `REC`'s input `| 1024` is a stereo pair from that channel (1026: inputs
/// 3 and 4); without it, one channel.
#[test]
fn every_midi_input_is_every_one_in_either_of_reapers_numbers() {
    let every = Some(Input::Midi {
        device: None,
        channel: None,
    });
    assert_eq!((carry::input(5088), carry::input(6112)), (every, every));
}

#[test]
fn a_stereo_record_input_is_carried_as_a_pair() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME Keys\n    REC 1 1026 1 0 0 0 0 0\n  >\n  <TRACK\n    NAME Vox\n    REC 1 3 1 0 0 0 0 0\n  >\n>\n";
    let (state, _) = opened(file);
    assert_eq!(state.mixer.strip(TrackId(1)).input, Some(Input::Stereo { channel: 2 }));
    assert_eq!(state.mixer.strip(TrackId(2)).input, Some(Input::Audio { channel: 3 }));
}

/// REAPER 7 writes a strip's trim volume envelope as `VOLENV3` (the Coco
/// mix's INST BUS, VOX BUS and Vox FX ride their level with it).
#[test]
fn reapers_volenv3_is_the_trim_envelope_on_a_track_and_the_master() {
    let envelope = |indent: &str| {
        format!(
            "{indent}<VOLENV3\n{indent}  ACT 1 -1\n{indent}  VIS 1 1 1\n{indent}  ARM 0\n{indent}  DEFSHAPE 0 -1 -1\n{indent}  VOLTYPE 1\n{indent}  PT 0 1 0\n{indent}  PT 2 0.5 0\n{indent}>\n"
        )
    };
    let file = format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n{}  <TRACK\n    NAME Bus\n{}  >\n>\n",
        envelope("  "),
        envelope("    ")
    );
    let (state, _) = opened(&file);
    for holder in [parameters::Holder::Track(1), parameters::Holder::Master] {
        let trim = parameters::Address::new(holder, parameters::strip::TRIM_VOLUME);
        let points = state
            .automation
            .on(&trim)
            .map(|e| e.points.iter().map(|p| (p.at, p.value)).collect::<Vec<_>>());
        assert_eq!(points, Some(vec![(0.0, 1.0), (2.0, 0.5)]), "{holder:?}'s VOLENV3");
        assert_eq!(
            state.automation.on(&trim).map(|e| e.scaling),
            Some(curve::Scaling::Fader),
            "VOLTYPE 1: along the fader"
        );
    }
}

/// `VOLTYPE 1` joins a volume envelope's points along the fader (REAPER's
/// fader scaling); with none, in amplitude.
#[test]
fn a_volume_envelopes_voltype_is_its_scaling() {
    let file = |voltype: &str| {
        format!(
            "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n    <VOLENV2\n      ACT 1 -1\n      DEFSHAPE 0 -1 -1\n{voltype}      PT 0 1 0\n      PT 1 0.25 0\n    >\n  >\n>\n"
        )
    };
    for (voltype, scaling) in [("      VOLTYPE 1\n", curve::Scaling::Fader), ("", curve::Scaling::Amplitude)] {
        let (state, _) = opened(&file(voltype));
        let envelope = state
            .automation
            .on(&Target::Volume(TrackId(1)).address())
            .expect("the volume envelope");
        assert_eq!(envelope.scaling, scaling, "{voltype:?}");
    }
}

/// Two 71 ms tom slices in the Coco mix fade out over 71.5 ms after a
/// 10 ms fade in; REAPER plays them, the fade out cut to what the fade in
/// leaves (its render: 0.825 halfway, as `x(2 − x)` over 61.2 ms says).
/// They were left out as items no item can be.
#[test]
fn fades_longer_than_their_item_play_as_reaper_cuts_them() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T2\n    <ITEM\n      POSITION 1\n      LENGTH 0.0712\n      FADEIN 1 0.01 0 1 0 0 0\n      FADEOUT 1 0.0715 0 1 0 0 0\n      <SOURCE WAVE\n        FILE \"t2.wav\"\n      >\n    >\n    <ITEM\n      POSITION 2\n      LENGTH 0.1\n      FADEIN 1 0 0 1 0 0 0\n      FADEOUT 1 0.15 0 1 0 0 0\n      <SOURCE WAVE\n        FILE \"t2.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    assert!(notes.is_empty(), "{notes:?}");
    let fades: Vec<(f64, f64)> = state
        .items
        .all()
        .iter()
        .map(|item| (item.fade_in.seconds, item.fade_out.seconds))
        .collect();
    assert_eq!(fades.len(), 2);
    assert!(
        (fades[0].0 - 0.01).abs() < 1e-12 && (fades[0].1 - 0.0612).abs() < 1e-12,
        "{fades:?}"
    );
    assert!(fades[1].0 == 0.0 && (fades[1].1 - 0.1).abs() < 1e-12, "{fades:?}");
}

/// REAPER writes its automatic crossfades' shape as `1.1` (40 fade ends in
/// the Coco mix); it plays close to equal power, not as shape 1, and
/// `5.1` plays as 6 (its renders).
#[test]
fn reapers_automatic_crossfade_shape_is_equal_power() {
    let (state, notes) = opened(&one_item("      FADEIN 1.1 0.01 0.5 1 1 0 0\n      FADEOUT 5.1 0.2 0 1 0 0 0"));
    assert!(notes.is_empty(), "{notes:?}");
    let item = &state.items.all()[0];
    assert_eq!(
        (item.fade_in.shape, item.fade_out.shape),
        (item::FadeShape::EqualPower, item::FadeShape::SlowStartEndSteep)
    );
}

/// An FX switched off whose REAPER bypass envelope plays (`<n>:bypass`,
/// past its parameters): the envelope decides, so the slot is on and the
/// envelope is the slot's own bypass ([`automation::SLOT_BYPASS`]), not a
/// parameter of its effect.
#[test]
fn an_fx_bypass_envelope_is_the_slots_own_bypass() {
    let chain = "      BYPASS 1 0 0\n      <JS utility/volume_pan_sample_accurate_auto \"\"\n        0 0 0 - - - -\n      >\n      FXID {1}\n      <PARMENV 5:bypass 0 1 0.5 \"Bypass / Volume\"\n        ACT 1 -1\n        VIS 1 1 1\n        PT 0 0 1\n        PT 10 1 1\n      >";
    let (state, _) = opened(&one_chain(chain).replace(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n",
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  SAMPLERATE 48000 0 0\n",
    ));
    let block = &state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks[0];
    assert!(!block.bypass, "the envelope decides: the slot is on");
    let bypassing: Vec<_> = state
        .automation
        .envelopes()
        .iter()
        .filter(|envelope| {
            matches!(
                automation::Target::from_address(&envelope.target),
                Some(automation::Target::Parameter {
                    index: automation::SLOT_BYPASS,
                    ..
                })
            )
        })
        .map(|envelope| envelope.points.iter().map(|point| (point.at, point.value)).collect::<Vec<_>>())
        .collect();
    assert_eq!(bypassing, [vec![(0.0, 0.0), (10.0, 1.0)]]);
}

/// Every REAPER JS effect, REAPER's own included (the Coco mix's level
/// and time adjustments, centred or panned, the delay alone or mixed), is
/// the JSFX itself, hosted, with its sliders and its `@serialize` data (the
/// `<JS_SER` block after a `<JS` block) as its state: no Signal block
/// stands in for one, and nothing is said.
#[test]
fn every_reaper_js_is_hosted_as_itself_with_its_state() {
    use base64::Engine as _;
    let js = |name: &str, sliders: &str, n: u32| {
        format!("      BYPASS 0 0 0\n      <JS {name} \"\"\n        {sliders} - - - -\n      >\n      FXID {{{n}}}")
    };
    let chain = [
        js("utility/volume_pan_sample_accurate_auto", "2.7 0 0", 1),
        js("delay/time_adjustment", "0 0 -120 61", 2),
        js("delay/time_adjustment", "2 0 -120 0", 3),
        js("utility/volume_pan_sample_accurate_auto", "-1 50 -3", 4),
        js("delay/time_adjustment", "1 -6 0 0", 5),
        js("dynamics/general_dynamics", "0 0 0 0 5 250", 6).replace(
            "      >\n      FXID",
            "      >\n      <JS_SER\n        AAB6Qw==\n      >\n      FXID",
        ),
    ]
    .join("\n");
    let (state, notes) = opened(&one_chain(&chain).replace(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n",
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  SAMPLERATE 48000 0 0\n",
    ));
    assert!(notes.is_empty(), "{notes:?}");
    let blocks = &state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks;
    let played: Vec<(String, Vec<(String, f64)>)> = blocks
        .iter()
        .map(|block| (block.kind.processor().to_string(), block.params.clone().into_iter().collect()))
        .collect();
    assert_eq!(
        played,
        [
            ("js:utility/volume_pan_sample_accurate_auto".to_owned(), vec![]),
            ("js:delay/time_adjustment".to_owned(), vec![]),
            ("js:delay/time_adjustment".to_owned(), vec![]),
            ("js:utility/volume_pan_sample_accurate_auto".to_owned(), vec![]),
            ("js:delay/time_adjustment".to_owned(), vec![]),
            ("js:dynamics/general_dynamics".to_owned(), vec![]),
        ]
    );
    let state_of = |at: usize| {
        base64::engine::general_purpose::STANDARD
            .decode(blocks[at].state.as_deref().expect("a state"))
            .expect("base64")
    };
    assert_eq!(state_of(0), b"2.7 0 0 - - - -\0");
    assert_eq!(state_of(1), b"0 0 -120 61 - - - -\0");
    assert_eq!(state_of(2), b"2 0 -120 0 - - - -\0");
    assert_eq!(state_of(3), b"-1 50 -3 - - - -\0");
    assert_eq!(state_of(4), b"1 -6 0 0 - - - -\0");
    assert_eq!(state_of(5), b"0 0 0 0 5 250 - - - -\0\0\0\x7a\x43");
}

/// A VST3 block whose input pins hear `pins` (track channel masks): its
/// header, a small state, the trailer.
fn vst3_on_pins(name: &str, pins: &[u64], fxid: u32) -> String {
    use base64::Engine as _;
    let payload: Vec<u8> = [4u32, 1]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .chain(*b"stat")
        .chain([0u8; 8])
        .collect();
    let mut header: Vec<u8> = [0x7c87_9f8cu32, 0xfeed_5eee, pins.len() as u32]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    header.extend(pins.iter().flat_map(|pin| pin.to_le_bytes()));
    header.extend(2u32.to_le_bytes());
    header.extend([1u64, 2].iter().flat_map(|pin| pin.to_le_bytes()));
    header.extend((payload.len() as u32).to_le_bytes());
    header.extend([1, 0, 0, 0, 0xff, 0xff, 0, 0]);
    let lines: Vec<String> = [header, payload, vec![0; 6]]
        .iter()
        .map(|segment| base64::engine::general_purpose::STANDARD.encode(segment))
        .collect();
    format!(
        "      BYPASS 0 0 0\n      <VST \"VST3: {name} (FabFilter)\" \"{name}.vst3\" 0 \"\" 3397891{{72C4DB717A4D459AB97E51745D84B39D}} \"\"\n        {}\n      >\n      FXID {{{fxid}}}",
        lines.join("\n        ")
    )
}

#[test]
fn a_plug_in_whose_sidechain_reaper_feeds_from_channels_3_and_4_listens_for_a_key() {
    let container = |pins_in: u32, inner: String| {
        format!(
            "      BYPASS 0 0 0\n      <CONTAINER Container \"Tone\" \"\"\n        CONTAINER_CFG 4 {pins_in} 2 0\n{inner}\n      >\n      FXID {{9{pins_in}}}"
        )
    };
    let chain = [
        // Pins 3 and 4 on channels 3 and 4: keyed.
        vst3_on_pins("Pro-C 3", &[1, 2, 4, 8], 1),
        // Its sidechain pins on no channel.
        vst3_on_pins("Pro-Q 4", &[1, 2, 0, 0], 2),
        // Inside a container passing in all four: keyed.
        container(4, vst3_on_pins("Pro-MB", &[1, 2, 4, 8], 3)),
        // Inside one passing in two: its sidechain hears nothing.
        container(2, vst3_on_pins("Pro-DS", &[1, 2, 4, 8], 4)),
    ]
    .join("\n");
    let four = one_chain(&chain).replace("    NAME Kick\n", "    NAME Kick\n    NCHAN 4\n");
    let (state, _) = opened(&four);
    let blocks = &state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks;
    let keys: Vec<Option<&str>> = blocks.iter().map(|block| block.key.as_deref()).collect();
    assert_eq!(keys, [Some("sidechain:3-4"), None, Some("sidechain:3-4"), None]);
    // On a stereo track nothing reaches a sidechain.
    let (stereo, _) = opened(&one_chain(&chain));
    let blocks = &stereo.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks;
    assert!(blocks.iter().all(|block| block.key.is_none()));
}

/// Each keyed plug-in says which channels its sidechain reads: the Coco
/// mix's Bass folder (6 channels) has a Pro-MB reading 3 and 4 and one
/// reading 5 and 6, where the vocal folder's key lands. A key into 5 and 6
/// keys only the second (the graph's `listens`).
#[test]
fn a_keyed_plug_in_says_which_channels_its_sidechain_reads() {
    let chain = [vst3_on_pins("Pro-MB", &[1, 2, 4, 8], 1), vst3_on_pins("Pro-MB", &[1, 2, 16, 32], 2)].join("\n");
    let six = one_chain(&chain).replace("    NAME Kick\n", "    NAME Kick\n    NCHAN 6\n");
    let (state, _) = opened(&six);
    let blocks = &state.effects.chain(Chain::Track(TrackId(1))).expect("the chain").lanes[0].blocks;
    let keys: Vec<Option<&str>> = blocks.iter().map(|block| block.key.as_deref()).collect();
    assert_eq!(keys, [Some("sidechain:3-4"), Some("sidechain:5-6")]);
}

/// On a track wider than a pair (REAPER's NCHAN), the chain says how many
/// channels it runs over, and each plug-in keeps the pins REAPER's pin
/// connector gave it: a VST3's header names every pin (the helper's two
/// outputs on channels 1 and 2), a CLAP's `<IN_PINS` the ones it moved
/// (the Coco mix's Overheads: pins 4 to 7 on nothing). On a stereo track
/// neither is kept.
#[test]
fn a_wide_tracks_chain_keeps_its_width_and_each_plug_ins_pins() {
    let clap = "      BYPASS 0 0 0\n      <CLAP \"CLAP: Pro-Q 4 (FabFilter)\" com.FabFilter.Pro-Q.4 \"\"\n        <IN_PINS\n          PIN 4\n          PIN 5\n          PIN 6\n          PIN 7\n        >\n        <STATE\n          AAAA\n        >\n      >\n      FXID {2}";
    let chain = [vst3_on_pins("Pro-MB", &[1, 2, 4, 8], 1), clap.to_string()].join("\n");
    let wide = one_chain(&chain).replace("    NAME Kick\n", "    NAME Kick\n    NCHAN 4\n");
    let (state, _) = opened(&wide);
    let owned = state.effects.chain(Chain::Track(TrackId(1))).expect("the chain");
    assert_eq!((owned.inputs, owned.outputs), (4, 4));
    let pins: Vec<Option<signal::Pins>> = owned.lanes[0].blocks.iter().map(|block| block.pins.clone()).collect();
    assert_eq!(
        pins,
        [
            Some(signal::Pins {
                inputs: vec![(0, 1), (1, 2), (2, 4), (3, 8)],
                outputs: vec![(0, 1), (1, 2)]
            }),
            Some(signal::Pins {
                inputs: vec![(4, 0), (5, 0), (6, 0), (7, 0)],
                outputs: vec![]
            }),
        ]
    );
    let pins = pins[1].clone().unwrap();
    assert_eq!(
        (pins.input(2), pins.input(4), pins.output(3)),
        (4, 0, 8),
        "an unnamed pin keeps its own channel"
    );
    let (stereo, _) = opened(&one_chain(&chain));
    let owned = stereo.effects.chain(Chain::Track(TrackId(1))).expect("the chain");
    assert_eq!((owned.inputs, owned.lanes[0].blocks[1].pins.clone()), (2, None));
}

mod not_carried;
mod open_one;

/// A project REAPER saved (`rpp`'s `tests/fixtures/envelopes`): ReaEQ with
/// one gain driven by an LFO, one linked to another parameter, one by audio
/// control. Modulation isn't carried yet, so each is noted, by its
/// parameter and what drives it, never left out in silence; the effect
/// itself is carried.
#[test]
fn a_parameters_modulation_is_noted_by_what_drives_it() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rpp/tests/fixtures/envelopes/reaper-saved-parameter-modulation.RPP");
    let (state, notes) = opened(&std::fs::read_to_string(path).expect("the fixture"));
    let modulated: Vec<(&str, &str)> = whats(&notes)
        .into_iter()
        .filter_map(|what| match what {
            What::ParameterModulation { parameter, kind, .. } => Some((parameter.as_str(), kind.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        modulated,
        [
            ("Gain Low Shelf", "an LFO"),
            ("Gain Band 2", "a parameter link"),
            ("Gain Band 3", "audio control")
        ],
        "{notes:#?}"
    );
    let track = state.tracks.all()[0].id;
    assert!(state.effects.chain(Chain::Track(track)).is_some(), "ReaEQ is carried");
}

#[test]
fn imported_lane_keeps_its_own_colour_and_marker_span() {
    let text = one_item("      YPOS 0 1 2\n      TAKECOLOR 16777217\n      TKM 0.25 breath 0 0.5").replace(
        "    NAME \"T\"\n",
        "    NAME \"T\"\n    FREEMODE 2\n    FIXEDLANES 9 0 0 0 0\n    LANESOLO 1 0 0 0 0 0 0 0\n    ITEMLANES 1\n",
    );
    let (state, notes) = opened(&text);
    assert!(notes.is_empty(), "{notes:?}");
    let take = &state.items.all()[0].takes[0];
    assert_eq!(take.color, Some(0x010000));
    assert_eq!((take.markers[0].at, take.markers[0].length), (0.25, Some(0.5)));
}

#[test]
fn pooled_midi_keeps_its_source_identity() {
    let text = one_item("").replace(
        "<SOURCE WAVE\n        FILE \"Media/a.wav\"",
        "<SOURCE MIDI\n        HASDATA 1 960 QN\n        POOLEDEVTS {abcd}\n        E 0 90 40 60\n        E 960 80 40 00",
    );
    let (state, notes) = opened(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(state.items.all()[0].data[midi_item::POOL], item::KindValue::Text("{abcd}".into()));
}

#[test]
fn click_source_is_a_native_click_over_its_own_span() {
    let text = one_item("").replace("<SOURCE WAVE\n        FILE \"Media/a.wav\"", "<SOURCE CLICK\n        AUTO 1 0");
    let (state, notes) = opened(&text);
    assert_eq!(whats(&notes), [&What::NativeClick]);
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length), (1.0, 2.0));
    assert_eq!(item.data["role"], item::KindValue::Text("click".into()));
    assert_eq!(midi_item::MidiItem::of(item).unwrap().notes.len(), 4);
}

#[test]
fn the_playing_take_keeps_its_colour_without_a_second_source() {
    let (state, notes) = opened(&one_item("      TAKECOLOR 16777217"));
    assert!(notes.is_empty());
    let item = &state.items.all()[0];
    assert_eq!(item.data["take_color"], item::KindValue::Number(65536.0));
    assert!(item.takes.is_empty());
}

#[test]
fn a_tonal_click_keeps_its_two_pitches_but_a_sample_does_not_claim_them() {
    use midi_conventions::click;
    let source = one_item("").replace("<SOURCE WAVE\n        FILE \"Media/a.wav\"", "<SOURCE CLICK\n        AUTO 1 0\n        VOL 0.5 0.25\n        FREQ 1760 880 1\n        SAMPLES \"\" \"\" \"\" \"\"\n        PATTERNSTR ABBB");
    let pitches = |file: &str| {
        let (state, _) = opened(file);
        let midi = midi_item::MidiItem::of(&state.items.all()[0]).unwrap();
        midi.notes.values().map(|n| n.pitch).collect::<Vec<_>>()
    };
    let notes = pitches(&source);
    assert!(notes.contains(&click::HIGH_TONE) && notes.contains(&click::LOW_TONE), "{notes:?}");
    assert!(pitches(&source.replace("SAMPLES \"\"", "SAMPLES \"custom.wav\"")).contains(&click::ACCENT));
}

#[test]
fn coincident_comp_links_keep_the_silent_copy_available_to_unmute() {
    let file = one_item("      YPOS 0 0.5 2").replace("    <ITEM", "    FREEMODE 2\n    FIXEDLANES 9 0 1 0 2\n    LANESOLO 1 0 0 0 0 0 0 0\n    ITEMLANES 2\n    LINKEDLANE 1 1.01 1 0 -1 0.01 0.01\n    LINKEDLANE 1 3 1 0 -1 0.01 0.01\n    <ITEM");
    let (state, notes) = opened(&file);
    assert!(state.items.all()[0].muted);
    assert!(whats(&notes).contains(&&What::ShadowedCompItem));
    for other in [
        file.replace("YPOS 0 ", "YPOS 0.5 "),
        file.replace("1 1.01", "0.99 1.01"),
        file.replace("1.01 1 0", "1.01 2 0"),
    ] {
        assert!(!opened(&other).0.items.all()[0].muted);
    }
}

#[test]
fn a_split_auto_click_stays_on_the_grid_without_looping_the_file_offset() {
    let file = one_item("      LOOP 1\n      SOFFS 426.582")
        .replace("POSITION 1", "POSITION 1.1")
        .replace("<SOURCE WAVE\n        FILE \"Media/a.wav\"", "<SOURCE CLICK\n        AUTO 1 0");
    let (state, _) = opened(&file);
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length, item.loop_source), (1.1, 2.0, false));
    assert!((item.offset - 1.1).abs() < 1e-9);
    let notes = midi_item::MidiItem::of(item).unwrap().notes;
    assert_eq!(notes.values().next().unwrap().start, 3 * midi_item::TICKS_PER_QUARTER);
}

#[test]
fn linked_cuts_within_one_continuous_take_sum_to_unity() {
    let file = one_item("      YPOS 0 0.5 2\n      FADEOUT 0 0.01 0.01 1 1 0 0");
    let (head, rest) = file.split_once("    <ITEM").unwrap();
    let (left, _) = rest.split_once("\n  >").unwrap();
    let right = rest
        .replace("POSITION 1", "POSITION 2.99\n      SOFFS 1.99")
        .replace("FADEOUT 0", "FADEIN 1");
    let source = format!(
        "{head}    FREEMODE 2\n    FIXEDLANES 9 0 1 0 2\n    ITEMLANES 2\n    LINKEDLANE 1 3 1 0 -1 0.01 0.01\n    LINKEDLANE 2.99 4.99 1 0 -1 0.01 0.01\n    <ITEM{left}\n    <ITEM{right}"
    );
    let incoming = |s: &str| opened(s).0.items.all()[1].fade_in;
    assert_eq!(incoming(&source), Fade::linear(0.01));
    assert_ne!(incoming(&source.replace("SOFFS 1.99", "SOFFS 2")), Fade::linear(0.01));
    assert_ne!(incoming(&source.replace("4.99 1", "4.99 2")), Fade::linear(0.01));
    assert_ne!(incoming(&source.replace(" 1 0 -1", " 0 0 -1")), Fade::linear(0.01));
}

/// The amp modeller keeps its slot and its state, and Studio's own amp has
/// its model for a computer without it.
#[test]
fn an_amp_modellers_model_is_there_for_studios_own_amp() {
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    let part = |text: &str| {
        let mut out = (text.len() as u32).to_le_bytes().to_vec();
        out.extend(text.as_bytes());
        out
    };
    let state = ["###NeuralAmpModeler###", "0.7.8", "/amps/clean.nam", "/cabs/one.wav"]
        .map(part)
        .concat();
    let clap = format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"Guitar\"\n    <FXCHAIN\n      BYPASS 0 0 0\n      <CLAP \"CLAP: Amp\" com.amp \"\"\n        CFG 4 760 335 \"\"\n        <STATE\n          {}\n        >\n      >\n    >\n  >\n>\n",
        BASE64.encode(&state)
    );
    let (project, notes) = opened(&clap);
    let chain = project
        .effects
        .chains()
        .iter()
        .find(|chain| !chain.chain.lanes.is_empty())
        .expect("its chain");
    let block = &chain.chain.lanes[0].blocks[0];
    assert_eq!(
        block.state.as_deref(),
        Some(BASE64.encode(&state).as_str()),
        "its own state as it was"
    );
    let amp = block.fallback.as_deref().expect("Studio's amp");
    assert_eq!(amp.kind, signal::BlockKind::Signal("nam".into()));
    assert_eq!(amp.asset.as_ref().map(|asset| asset.path.as_str()), Some("/amps/clean.nam"));
    assert!(matches!(
        whats(&notes)[..],
        [What::AmpModel { model, impulse_response: Some(ir), .. }] if model == "/amps/clean.nam" && ir == "/cabs/one.wav"
    ));
    assert!(notes[0].to_string().contains("/cabs/one.wav"), "{}", notes[0]);
    // Another plug-in's state names nothing.
    let other = clap.replace(&BASE64.encode(&state), &BASE64.encode(b"anything else"));
    let (project, notes) = opened(&other);
    let chain = project
        .effects
        .chains()
        .iter()
        .find(|chain| !chain.chain.lanes.is_empty())
        .expect("its chain");
    assert!(chain.chain.lanes[0].blocks[0].fallback.is_none() && notes.is_empty());
}
