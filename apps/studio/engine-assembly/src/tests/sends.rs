//! Sends through the assembly, by hand: a send at −6 dB into a bus adds
//! exactly that; its tap (pre-FX, pre-fader, post-fader) takes the track
//! where it says; a bus sums what it's sent; a muted send adds nothing; and
//! the graph's latency compensation lines a sent copy up with the direct
//! path where they meet (an impulse stays one impulse). The sound is the
//! click as MIDI on track 1, so no media is needed.

use super::studio_parts;
use crate::{Config, Engine, Output};
use item::{ItemAction, ItemId};
use midi_conventions::{Role as MidiRole, TRIGGER_LENGTH, click};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::{MixerAction, StripId};
use project::{Project, ProjectAction};
use routing::{RoutingAction, Send, SendId, Tap};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const FRAMES: u64 = 30_000;

/// An offline engine already playing, so [`play`]'s stop, seek and play
/// land on one block and nothing fades in: the click is heard from frame 0.
fn engine() -> Engine {
    let config = Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    };
    studio_parts::start(Config {
        transport: super::already_playing(&config),
        ..config
    })
    .expect("the offline output always opens")
}

/// Track 1 holding the click as MIDI: a click on frame 0 (and 24,000).
fn click_track(engine: &Engine) {
    let mut content = MidiItem::new();
    for beat in 0..2 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 1.0);
    MidiRole::Click.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Click"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
}

/// An empty track: a bus.
fn bus(engine: &Engine, id: u64) {
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(id), "Bus"),
            }
            .into(),
        )
        .unwrap();
}

fn act(engine: &Engine, action: ProjectAction) {
    engine.project.execute(action).unwrap();
}

fn send(engine: &Engine, send: Send) {
    act(engine, ProjectAction::Routing(RoutingAction::AddSend { send }));
}

fn parent_send_off(engine: &Engine, track: u64) {
    act(
        engine,
        ProjectAction::Routing(RoutingAction::SetParentSend {
            track: TrackId(track),
            on: false,
        }),
    );
}

fn add(engine: &Engine, track: u64, block: signal::Block) {
    act(engine, add_block(effect_chains::Owner::Track(TrackId(track)), block));
}

/// The left channel of the first `FRAMES` frames, played from the start.
fn play(engine: &Engine) -> Vec<f32> {
    let _ = engine.transport.execute(TransportAction::Stop);
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    engine.transport.execute(TransportAction::Seek { seconds: 0.0 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let wav = engine.render_wav(FRAMES).unwrap();
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).expect("a WAV file");
    reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect()
}

/// The click alone, straight to the master.
fn dry() -> Vec<f32> {
    let engine = engine();
    click_track(&engine);
    play(&engine)
}

fn to_bus(id: u64, tap: Tap) -> Send {
    Send {
        tap,
        ..Send::to_track(SendId(id), TrackId(1), TrackId(2))
    }
}

/// −6 dB as a gain.
fn minus_6_db() -> f64 {
    10_f64.powf(-6.0 / 20.0)
}

/// Block `id` running `effect` (`fts:synth`, `clap:…`), called `name`.
fn effect_block(id: u64, effect: &str, name: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = name.into();
    block
}

/// `block` added at the end of `owner`'s chain.
fn add_block(owner: effect_chains::Owner, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

#[test]
fn a_send_at_minus_6_db_into_a_bus_adds_exactly_that() {
    let dry = dry();
    assert!(dry.iter().any(|s| s.abs() > 0.1), "the click");
    // Only through the send: the bus plays the click 6 dB down, exactly as
    // a fader at that gain would (`mixer::Mix::of`).
    let engine = engine();
    click_track(&engine);
    bus(&engine, 2);
    parent_send_off(&engine, 1);
    send(
        &engine,
        Send {
            gain: minus_6_db(),
            ..to_bus(1, Tap::PostFader)
        },
    );
    let gain = mixer::Mix::of(minus_6_db(), 0.0).left;
    let expected: Vec<f32> = dry.iter().map(|s| s * gain).collect();
    assert_eq!(play(&engine), expected);
    // With the parent send on too, the master hears both.
    act(
        &engine,
        ProjectAction::Routing(RoutingAction::SetParentSend {
            track: TrackId(1),
            on: true,
        }),
    );
    let both = play(&engine);
    for (k, (heard, dry)) in both.iter().zip(&dry).enumerate() {
        assert!(
            (heard - (dry + dry * gain)).abs() < 1e-6,
            "frame {k}: {heard} against {}",
            dry + dry * gain
        );
    }
}

#[test]
fn a_muted_send_adds_nothing_and_a_panned_one_follows_the_balance_law() {
    let dry = dry();
    let engine = engine();
    click_track(&engine);
    bus(&engine, 2);
    parent_send_off(&engine, 1);
    send(
        &engine,
        Send {
            muted: true,
            ..to_bus(1, Tap::PostFader)
        },
    );
    assert!(play(&engine).iter().all(|s| *s == 0.0), "muted: silence");
    act(&engine, ProjectAction::Routing(RoutingAction::RemoveSend { id: SendId(1) }));
    // Panned half right: the left side 6 dB-ish down (1 − 0.5), by the balance law.
    send(
        &engine,
        Send {
            pan: 0.5,
            ..to_bus(2, Tap::PostFader)
        },
    );
    let left = mixer::Mix::of(1.0, 0.5).left;
    assert_eq!(left, 0.5);
    assert_eq!(play(&engine), dry.iter().map(|s| s * left).collect::<Vec<_>>());
}

#[test]
fn pre_fx_pre_fader_and_post_fader_taps_take_the_track_where_they_say() {
    let dry = dry();
    // Track 1 through a delay (its own sound changes) at −12 dB; each tap
    // into the bus alone.
    let tapped = |tap: Tap| {
        let engine = engine();
        click_track(&engine);
        add(&engine, 1, effect_block(10, "fts:delay", "fts:delay"));
        act(
            &engine,
            ProjectAction::Mixer(MixerAction::SetVolume {
                id: StripId::Track(TrackId(1)),
                gain: 0.25,
            }),
        );
        bus(&engine, 2);
        parent_send_off(&engine, 1);
        send(&engine, to_bus(1, tap));
        play(&engine)
    };
    let (pre_fx, pre_fader, post_fader) = (tapped(Tap::PreFx), tapped(Tap::PreFader), tapped(Tap::PostFader));
    assert_eq!(pre_fx, dry, "before the delay and the fader: the click itself");
    assert_ne!(pre_fader, dry, "after the delay: its repeat");
    assert!(
        pre_fader[11_000..14_000].iter().any(|s| s.abs() > 1e-3),
        "the delay's repeat, an eighth on"
    );
    let quarter = mixer::Mix::of(0.25, 0.0).left;
    assert_eq!(
        post_fader,
        pre_fader.iter().map(|s| s * quarter).collect::<Vec<_>>(),
        "after the fader: 12 dB down"
    );
}

/// A VCA over the click turned down by half: a post-fader send is half as
/// loud with it, a pre-fader one as it was, as with the track's own fader.
#[test]
fn a_post_fader_send_follows_its_tracks_vca_and_a_pre_fader_one_does_not() {
    use group::{Family, Group, GroupAction, GroupId, Member, Role};
    let dry = dry();
    for (tap, gain) in [(Tap::PostFader, 0.5), (Tap::PreFader, 1.0)] {
        let engine = engine();
        click_track(&engine);
        bus(&engine, 2);
        bus(&engine, 3);
        parent_send_off(&engine, 1);
        send(&engine, to_bus(1, tap));
        let members = [(TrackId(3), Member::new(Role::Lead)), (TrackId(1), Member::new(Role::Follow))].into();
        let vca = Group {
            linked: [Family::Vca].into(),
            members,
            ..Group::new("VCA")
        };
        act(
            &engine,
            GroupAction::PutGroup {
                id: GroupId(1),
                group: vca,
            }
            .into(),
        );
        act(
            &engine,
            mixer::MixerAction::SetVolume {
                id: TrackId(3).into(),
                gain: 0.5,
            }
            .into(),
        );
        for (k, (heard, dry)) in play(&engine).iter().zip(&dry).enumerate() {
            assert!(
                (heard - dry * gain).abs() < 1e-6,
                "{tap:?}, frame {k}: {heard} against {}",
                dry * gain
            );
        }
    }
}

#[test]
fn a_bus_sums_two_sends() {
    let dry = dry();
    let engine = engine();
    click_track(&engine);
    bus(&engine, 2);
    parent_send_off(&engine, 1);
    send(
        &engine,
        Send {
            gain: 0.5,
            ..to_bus(1, Tap::PostFader)
        },
    );
    send(
        &engine,
        Send {
            gain: 0.25,
            ..to_bus(2, Tap::PreFx)
        },
    );
    for (k, (heard, dry)) in play(&engine).iter().zip(&dry).enumerate() {
        assert!((heard - dry * 0.75).abs() < 1e-6, "frame {k}");
    }
}

#[test]
fn a_sent_copy_meets_the_direct_path_aligned_when_one_path_is_late() {
    // Track 1 through a Bluebox saturator at mix 0 (37 frames late), to the
    // master; and a pre-FX send of it (before the saturator: not late) into
    // a bus, to the master. The graph delays the send's path to meet the
    // direct one: the click and its copy land on the same frame.
    let parameters = saturation::parameters();
    let at = |id: &str| saturation::position(id).unwrap();
    let value = |index: usize, plain: f64| (index.to_string(), parameters[index].normalize(plain).get());
    let bluebox = saturation::profiles::profile_index("bluebox").unwrap() as f64;
    let saturator = signal::Block {
        params: [value(at(saturation::id::PROFILE), bluebox), value(at(saturation::id::MIX), 0.0)]
            .into_iter()
            .collect(),
        ..effect_block(10, "fts:saturation", "fts:saturation")
    };
    let alone = {
        let engine = engine();
        click_track(&engine);
        add(&engine, 1, saturator.clone());
        play(&engine)
    };
    let engine = engine();
    click_track(&engine);
    add(&engine, 1, saturator);
    bus(&engine, 2);
    send(&engine, to_bus(1, Tap::PreFx));
    let heard = play(&engine);
    let dry = dry();
    let late = 37;
    let onset = |samples: &[f32]| samples.iter().position(|s| s.abs() > 1e-6).unwrap();
    assert_eq!(onset(&alone), late, "the saturator's own path is late by its latency");
    for k in 0..heard.len() {
        let expected = alone[k] + if k >= late { dry[k - late] } else { 0.0 };
        assert!((heard[k] - expected).abs() < 1e-6, "frame {k}: {} against {expected}", heard[k]);
    }
}

/// A point is what its track puts out, however far its sound goes to reach
/// the master: the click inside a folder whose parent send is off, the
/// folder reaching the mix by a −6 dB send to a bus, the bus at half gain
/// under a trim envelope. The Coco mix's stems go so (a folder, a BASS BUS,
/// an INST BUS, a MIX BUS): their points carried each bus's trim ride
/// (−1.2 dB in a verse), because only the folders above a track were made
/// plain. A key the folder sends first (into a track's channels 3 and 4)
/// isn't the way, and another track keying the folder and sending into
/// the bus (the vocal folder that put the lead vocal in a backing vocal's
/// point) isn't in it. The click's post-fader point is the click as it is.
#[test]
fn a_point_is_what_its_track_puts_out_however_its_folder_reaches_the_master() {
    use automation::{AutomationAction, Envelope, EnvelopeId};
    use render::Listening as _;
    let dry = dry();
    let engine = engine();
    bus(&engine, 2);
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(3), "Folder"),
            }
            .into(),
        )
        .unwrap();
    let mut content = MidiItem::new();
    for beat in 0..2 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 1.0);
    MidiRole::Click.write_into(&mut item.data);
    let click = Track {
        parent: Some(TrackId(3)),
        ..Track::new(TrackId(1), "Click")
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack { track: click }.into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    parent_send_off(&engine, 3);
    // First, a key: the folder into a ducked track's channels 3 and 4 (the
    // Coco mix's vocal folder keys eight tracks before its send to its bus).
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(4), "Ducked"),
            }
            .into(),
        )
        .unwrap();
    let key = routing::Destination::Track {
        track: TrackId(4),
        channels: routing::Channels { start: 2, count: 2 },
    };
    send(&engine, Send::new(SendId(0), TrackId(3), key));
    send(
        &engine,
        Send {
            gain: minus_6_db(),
            ..Send::to_track(SendId(1), TrackId(3), TrackId(2))
        },
    );
    // Another sound, keying the folder (so the solo has it feed) and sent
    // into the bus on the click's way: none of it is the click's point.
    let mut other = MidiItem::new();
    other.notes.insert(NoteId(10), Note::new(Q / 2, TRIGGER_LENGTH, click::BEAT, 127));
    let mut other = other.item(ItemId(2), TrackId(5), 0.0, 1.0);
    MidiRole::Click.write_into(&mut other.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(5), "Other"),
            }
            .into(),
            ItemAction::AddItem { item: other }.into(),
        ])
        .unwrap();
    let key_folder = routing::Destination::Track {
        track: TrackId(3),
        channels: routing::Channels { start: 2, count: 2 },
    };
    send(&engine, Send::new(SendId(5), TrackId(5), key_folder));
    send(&engine, Send::to_track(SendId(6), TrackId(5), TrackId(2)));
    act(
        &engine,
        ProjectAction::Mixer(MixerAction::SetVolume {
            id: StripId::Track(TrackId(2)),
            gain: 0.5,
        }),
    );
    let trim = parameters::Address::new(
        parameters::Holder::Track(2),
        parameters::ParameterId::Name(parameters::strip::TRIM_VOLUME.into()),
    );
    let envelope = Envelope {
        points: vec![curve::Point::new(0.0, 0.25)],
        ..Envelope::new(EnvelopeId(1), trim)
    };
    act(&engine, ProjectAction::Automation(AutomationAction::AddEnvelope { envelope }));
    // Played, the click comes out of the bus well down.
    let heard = play(&engine);
    assert!(
        heard.iter().zip(&dry).any(|(heard, dry)| (heard - dry).abs() > 0.05),
        "the route changes the click as played"
    );
    let folder = tempfile::tempdir().unwrap();
    let files = engine
        .listening
        .render_points(render::RenderPoints {
            points: vec![render::Point::post_fader(TrackId(1))],
            span: render::Span::new(0.0, FRAMES as f64 / 48_000.0),
            folder: Some(folder.path().display().to_string()),
            exact: true,
            master: None,
        })
        .unwrap();
    let mut reader = hound::WavReader::open(&files[0].path).expect("the point's file");
    let point: Vec<f32> = reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect();
    assert_eq!(point.len(), dry.len());
    for (k, (point, dry)) in point.iter().zip(&dry).enumerate() {
        assert!((point - dry).abs() < 1e-6, "frame {k}: the point heard {point}, the click is {dry}");
    }
}

/// A point whose way goes nowhere is still heard: the click inside a folder
/// whose parent send is off and that sends nowhere (the Coco mix's vocal
/// folder cut from its bus: its singer's point was silent). REAPER renders
/// a stem whatever comes after it; so does a point.
#[test]
fn a_point_is_heard_when_its_folder_goes_nowhere() {
    use render::Listening as _;
    let dry = dry();
    let engine = engine();
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(3), "Folder"),
            }
            .into(),
        )
        .unwrap();
    let mut content = MidiItem::new();
    for beat in 0..2 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 1.0);
    MidiRole::Click.write_into(&mut item.data);
    let click = Track {
        parent: Some(TrackId(3)),
        ..Track::new(TrackId(1), "Click")
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack { track: click }.into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    parent_send_off(&engine, 3);
    let folder = tempfile::tempdir().unwrap();
    let files = engine
        .listening
        .render_points(render::RenderPoints {
            points: vec![render::Point::post_fader(TrackId(1))],
            span: render::Span::new(0.0, FRAMES as f64 / 48_000.0),
            folder: Some(folder.path().display().to_string()),
            exact: true,
            master: None,
        })
        .unwrap();
    let mut reader = hound::WavReader::open(&files[0].path).expect("the point's file");
    let point: Vec<f32> = reader.samples::<f32>().step_by(2).map(|sample| sample.expect("a sample")).collect();
    for (k, (point, dry)) in point.iter().zip(&dry).enumerate() {
        assert!((point - dry).abs() < 1e-6, "frame {k}: the point heard {point}, the click is {dry}");
    }
}

/// A folder's mute silences a track inside it that goes round the folder:
/// the click with its parent send off, sent to a bus before its fader
/// (REAPER 7.86, measured; an album's lead vocals played on under their
/// muted folder). Muted and opened again on a running engine.
#[test]
fn a_muted_folder_silences_the_sends_of_what_is_in_it() {
    let dry = dry();
    let engine = engine();
    bus(&engine, 2);
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(3), "Folder"),
            }
            .into(),
        )
        .unwrap();
    let mut content = MidiItem::new();
    for beat in 0..2 {
        content
            .notes
            .insert(NoteId(beat as u64), Note::new(beat * Q, TRIGGER_LENGTH, click::BEAT, 127));
    }
    let mut item = content.item(ItemId(1), TrackId(1), 0.0, 1.0);
    MidiRole::Click.write_into(&mut item.data);
    let click = Track {
        parent: Some(TrackId(3)),
        ..Track::new(TrackId(1), "Click")
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack { track: click }.into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    parent_send_off(&engine, 1);
    send(&engine, to_bus(1, Tap::PreFader));
    let mute = |muted| {
        act(
            &engine,
            ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(TrackId(3)),
                muted,
            }),
        )
    };
    let same = |heard: &[f32], said: &str| {
        for (k, (heard, dry)) in heard.iter().zip(&dry).enumerate() {
            assert!((heard - dry).abs() < 1e-6, "{said}, frame {k}: {heard} against {dry}");
        }
    };
    same(&play(&engine), "open");
    mute(true);
    assert!(
        play(&engine).iter().all(|sample| *sample == 0.0),
        "the folder muted, nothing goes round it"
    );
    mute(false);
    same(&play(&engine), "opened again");
}

/// A lead with no output controls track 1. Its own strip never makes sound.
fn control_vca(engine: &Engine) {
    use group::{Family, GroupAction, GroupId, Role};
    bus(engine, 3);
    parent_send_off(engine, 3);
    let id = GroupId(1);
    act(
        engine,
        GroupAction::CreateGroup {
            id,
            name: "Samples".into(),
            linked: Some([Family::Vca].into()),
        }
        .into(),
    );
    for (track, role) in [(TrackId(3), Role::Lead), (TrackId(1), Role::Follow)] {
        act(engine, GroupAction::AddMember { id, track, role }.into());
    }
}

#[test]
fn control_vca_scales_and_mutes_post_fader_audio_without_editing_the_member() {
    let dry = dry();
    let engine = engine();
    click_track(&engine);
    bus(&engine, 2);
    parent_send_off(&engine, 1);
    send(&engine, to_bus(1, Tap::PostFader));
    control_vca(&engine);
    for (track, gain) in [(1, 0.5), (3, 0.25)] {
        act(
            &engine,
            MixerAction::SetVolume {
                id: TrackId(track).into(),
                gain,
            }
            .into(),
        );
    }
    let check = |out: Vec<f32>| {
        assert!(out.iter().zip(&dry).skip(512).all(|(a, b)| (a - b * 0.125).abs() < 1e-6));
        assert!(out.iter().skip(512).any(|v| v.abs() > 1e-5));
    };
    check(play(&engine));
    let own = engine.project.state().mixer.strip(TrackId(1));
    act(
        &engine,
        MixerAction::SetMute {
            id: TrackId(3).into(),
            muted: true,
        }
        .into(),
    );
    assert!(play(&engine).iter().skip(512).all(|v| v.abs() < 1e-6));
    assert_eq!(engine.project.state().mixer.strip(TrackId(1)), own);
    act(&engine, ProjectAction::History(project::HistoryAction::Undo));
    check(play(&engine));
}

#[test]
fn control_vca_solo_keeps_member_effects_running_and_clear_wakes_the_rest_immediately() {
    use project_graph::effects::Effect;
    let engine = engine();
    click_track(&engine);
    bus(&engine, 2);
    control_vca(&engine);
    add(&engine, 1, effect_block(10, "fts:delay", "fts:delay"));
    add(&engine, 2, effect_block(20, "fts:delay", "fts:delay"));
    act(
        &engine,
        MixerAction::SetSolo {
            id: TrackId(3),
            soloed: true,
        }
        .into(),
    );
    assert!(!engine.project.state().mixer.strip(TrackId(1)).soloed);
    {
        let mut mix = engine.mix.lock().unwrap();
        let waited = mix.unheard.clone();
        assert_eq!(waited, [Effect::Block(20)].into());
        mix.quiet_after(&waited);
        assert!(mix.parked_effects.contains_key(&Effect::Block(20)));
        assert!(!mix.parked_effects.contains_key(&Effect::Block(10)));
    }
    act(&engine, MixerAction::ClearSolo.into());
    let mix = engine.mix.lock().unwrap();
    assert!(mix.parked_effects.is_empty());
    assert!(mix.unheard.is_empty());
}
