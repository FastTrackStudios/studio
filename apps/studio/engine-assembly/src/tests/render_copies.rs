//! A render plays a copy of the song with plug-in instances of its own,
//! made by the live engine's host and loaded with the live instances'
//! state: so it hears what playback hears, a change made on a plug-in
//! itself included (its own editor, which the project doesn't hold), and
//! the live instances play on untouched. The host is the live engine's,
//! made to play against a device's clock; the render isn't, so it waits for
//! every block of a sandboxed plug-in (#1612).

use super::old_support;

use std::sync::Arc;

use audio::Audio;
use effect_chains::Owner;
use old_support::{InProcess, Making, Plug, Song, left_of_file};
use parameters::{Normalized, ParameterId};
use plugin_host::PluginHost as _;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use track::TrackId;

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const GAIN_ID: &str = "copies.gain";

/// Its input times its value 0 (normalized, 0 to 1).
struct Gain {
    values: Arc<old_support::Values>,
}

impl Processor for Gain {
    fn name(&self) -> &'static str {
        "gain"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let gain = self.values.get(0) as f32;
        let frames = (block.frames as usize).min(out.frames());
        for channel in 0..out.channels().min(input.channels()) {
            for (out, input) in out.channel_mut(channel)[..frames].iter_mut().zip(&input.channel(channel)[..frames]) {
                *out = input * gain;
            }
        }
    }
}

fn host() -> Arc<InProcess> {
    InProcess::new(vec![
        Plug::new(GAIN_ID, 0, |making: Making| {
            Box::new(Gain { values: making.values }) as Box<dyn Processor>
        })
        .with_values(1),
    ])
}

/// The whole song rendered by the render service: its master's left channel.
fn render_master(song: &Song) -> Vec<f32> {
    use render::Listening as _;
    let files = song
        .engine()
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                source: render::Source::Master,
                naming: render::Naming {
                    folder: "Renders".into(),
                    pattern: "$track".into(),
                },
                ..render::RenderRequest::default()
            },
            bypass_signal: false,
            exact: true,
            full: false,
        })
        .expect("a render");
    left_of_file(&song.folder.join("Song").join(&files[0].path))
}

#[test]
fn a_render_hears_a_value_set_on_the_live_plug_in_itself_and_leaves_it_alone() {
    let host = host();
    let song = Song::new("copies-state", 128, Some(&host));
    song.track(1, "Tone", None);
    let mut click = vec![0.0; 8_192];
    click[1_000] = 0.5;
    song.audio(1, 1, 0.0, &click);
    // At full gain in the project (value 0 at 1.0).
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 1.0)]);
    let _ = song.engine(); // the song's actions, applied
    let [live] = host.instances_of(GAIN_ID)[..] else {
        panic!("one live instance")
    };
    // Turned down on the plug-in itself, not in the project.
    host.set_value(live, ParameterId::Number(0), Normalized::new(0.25)).unwrap();

    let master = render_master(&song);
    let peak = master.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!(
        (peak - 0.125).abs() < 1e-6,
        "the render heard the live instance's value: peak {peak}"
    );
    let instances = host.instances_of(GAIN_ID);
    assert_eq!(instances.len(), 2, "the render made an instance of its own");
    assert_eq!(
        host.value(live, ParameterId::Number(0)).unwrap().get(),
        0.25,
        "the live instance kept its value"
    );
}

/// A render's instances go when it's done, the live one stays: every render
/// left another set of the song's plug-ins loaded, for as long as the app ran.
#[test]
fn a_render_lets_its_plug_ins_go_and_leaves_the_live_one() {
    let host = host();
    let song = Song::new("copies-released", 128, Some(&host));
    song.track(1, "Tone", None);
    song.audio(1, 1, 0.0, &vec![0.5; 8_192]);
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 1.0)]);
    let _ = song.engine();
    assert_eq!(host.released(GAIN_ID), [false]);
    render_master(&song);
    render_master(&song);
    let released = host.released(GAIN_ID);
    assert!(released.len() > 1, "a render made an instance of its own");
    assert!(!released[0], "the live one plays on");
    assert!(released[1..].iter().all(|gone| *gone), "each render's let go: {released:?}");
}

/// As REAPER renders: a plug-in that has other algorithms for it (KClip3's
/// oversampling) uses them in the file, and goes on in real time live.
#[test]
fn a_render_tells_its_plug_ins_they_render_offline_and_the_live_one_plays_on() {
    let host = host();
    let config = crate::Config {
        output: crate::Output::Null,
        block_frames: 128,
        ..crate::Config::default()
    };
    let song = Song::configured("copies-offline", Some(&host), config);
    song.track(1, "Tone", None);
    song.audio(1, 1, 0.0, &vec![0.5; 8_192]);
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 1.0)]);
    render_master(&song);
    let offline = host.offline(GAIN_ID);
    assert!(offline.len() > 1, "a render made an instance of its own");
    assert!(!offline[0], "the live one plays in real time");
    assert!(offline[1..].iter().all(|told| *told), "each render's told: {offline:?}");
}

/// A sandboxed plug-in's child on a thread of this process, hosting the
/// fake host's plug-ins: no process, no plug-in on disk.
struct ThreadChild;

impl plugin_sandbox::launch::Launch for ThreadChild {
    fn launch(&self, _: &plugin_host::Descriptor) -> std::io::Result<plugin_sandbox::launch::Launched> {
        use plugin_sandbox::child::{self, Opened};
        use std::io::BufReader;
        let (asked, to) = std::io::pipe()?;
        let (from, answers) = std::io::pipe()?;
        let thread = std::thread::spawn(move || {
            let host = Arc::new(plugin_host_fake::FakeHost::new());
            // Ends with its pipe, as the engine lets it go.
            let _ = child::run(
                &move |_, _| {
                    Ok(Opened {
                        host: host.clone(),
                        sound: host.clone(),
                        feed: None,
                    })
                },
                Box::new(BufReader::new(asked)),
                Box::new(answers),
            );
        });
        Ok(plugin_sandbox::launch::Launched {
            to: Box::new(to),
            from: Box::new(BufReader::new(from)),
            process: Box::new(Threaded(thread)),
        })
    }
}

struct Threaded(std::thread::JoinHandle<()>);

impl plugin_sandbox::launch::Process for Threaded {
    fn ended(&mut self) -> Option<String> {
        self.0.is_finished().then(|| "its thread ended".into())
    }

    fn kill(&mut self) {}
}

/// The fake host's plug-ins in a sandbox made for an engine playing live,
/// its deadline one no child can meet: live, each block passes dry.
fn sandboxed() -> effect_making::Hosting {
    use plugin_audio::PluginSound as _;
    let sandbox = plugin_sandbox::SandboxHost::new(plugin_sandbox::Setup {
        launch: Arc::new(ThreadChild),
        catalog: Arc::new(plugin_host_fake::FakeHost::new()),
        wait: plugin_sandbox::Wait::Live {
            deadline: std::time::Duration::ZERO,
        },
        answer_within: std::time::Duration::from_secs(20),
        regions: std::env::temp_dir(),
        actions: None,
        most_processes: 4,
    });
    let sound = sandbox.clone();
    effect_making::Hosting {
        host: Arc::new(sandbox),
        sound: Box::new(move |instance, rate, rendering| match rendering {
            effect_making::Rendering::Live => sound.sound(instance, rate),
            effect_making::Rendering::Offline => sound.offline_sound(instance, rate),
        }),
        reloading: None,
        feed: None,
        catalog: None,
        late_answers: None,
    }
}

#[test]
fn a_render_from_an_engine_on_a_devices_clock_passes_no_block_of_a_sandboxed_plug_in_dry() {
    let config = crate::Config {
        output: crate::Output::Null,
        block_frames: 128,
        ..crate::Config::default()
    };
    let song = Song::hosting("copies-sandboxed", Some(sandboxed()), config);
    song.track(1, "Tone", None);
    const LEVEL: f32 = 0.5;
    song.audio(1, 1, 0.0, &vec![LEVEL; 96_000]);
    let catalog = plugin_host_fake::FakeHost::new();
    let described = catalog.instantiate(plugin_host_fake::gain()).unwrap();
    let minus_twelve = catalog.parameters(described).unwrap()[0].normalize(-12.0).get();
    song.effect(
        Owner::Track(TrackId(1)),
        10,
        &plugin_host_fake::gain().to_string(),
        &[(0, minus_twelve)],
    );

    let master = render_master(&song);
    assert!(master.len() >= 96_000, "the whole song: {} frames", master.len());
    // The item's own edges aside (a render's block is longer).
    let wet = LEVEL * 10.0_f32.powf(-12.0 / 20.0);
    let dry: Vec<usize> = (256..95_744).filter(|frame| (master[*frame] - wet).abs() > 1e-3).collect();
    assert!(
        dry.is_empty(),
        "{} frames without the plug-in, the first {:?} at {}",
        dry.len(),
        dry.first(),
        master[dry[0]]
    );
}

#[test]
fn a_direct_hardware_send_is_not_a_second_copy_in_the_master_print() {
    let song = Song::new("master-with-cue", 128, None);
    song.track(1, "Cue", None);
    song.audio(1, 1, 0., &vec![0.25; 8192]);
    song.act(routing::RoutingAction::AddSend {
        send: routing::Send::to_hardware(routing::SendId(1), TrackId(1)),
    });
    let master = render_master(&song);
    assert!((master[4096] - 0.25).abs() < 1e-6, "{}", master[4096]);
}

#[test]
fn imported_master_gain_requires_an_explicit_reset_before_album_limiting() {
    let song = Song::new("imported-master-gain", 128, None);
    let gain = 1.79778653130876;
    let master = |gain| mixer::MixerAction::SetVolume {
        id: mixer::StripId::MASTER,
        gain,
    };
    song.act(master(gain));
    let plan = setlist::AlbumTrack {
        ceiling_tenths_db: Some(-10),
        ..Default::default()
    };
    let mut copy = song.engine().mixdown.as_it_is();
    assert!(copy.master_for_album(&plan).unwrap_err().contains("unity master fader"));
    assert_eq!(copy.state.mixer.master.gain, gain);
    song.act(master(1.0));
    assert_eq!(
        song.engine().mixdown.as_it_is().master_for_album(&plan).unwrap(),
        ["master-limiter"]
    );
}

#[test]
fn physical_outputs_on_the_null_clock() {
    use routing::{Channels, Destination, RoutingAction, Send, SendId};
    for channels in [25, 24, 2, 1] {
        let song = Song::configured(
            "physical-outputs",
            None,
            crate::Config {
                output: crate::Output::Null,
                channels,
                block_frames: 128,
                tape_frames: 240000,
                ..Default::default()
            },
        );
        song.track(1, "Music", None);
        song.audio(1, 1, 0., &vec![0.25; 96000]);
        song.track(2, "Cue", None);
        song.audio(2, 2, 0., &vec![0.125; 96000]);
        song.act(RoutingAction::SetParentSend {
            track: TrackId(2),
            on: false,
        });
        for (id, start, count) in [(1, 24, 1), (2, 3, 2), (3, 24, 2)] {
            song.act(RoutingAction::AddSend {
                send: Send {
                    to: Destination::Hardware {
                        outputs: Channels { start, count },
                    },
                    ..Send::to_hardware(SendId(id), TrackId(2))
                },
            });
        }
        song.act(mixer::MixerAction::SetMasterOutputs {
            outputs: vec![
                mixer::MasterOutput::default(),
                mixer::MasterOutput {
                    outputs: Channels { start: 22, count: 2 },
                    ..Default::default()
                },
                mixer::MasterOutput {
                    outputs: Channels { start: 5, count: 1 },
                    gain: 0.5,
                    muted: false,
                },
                mixer::MasterOutput {
                    outputs: Channels { start: 6, count: 2 },
                    gain: 1.,
                    muted: true,
                },
            ],
        });
        let engine = song.engine();
        assert_eq!(engine.output_channels(), channels);
        engine.report();
        let heard = engine.device_heard().unwrap();
        let start = heard.frames();
        song.play_from(0.);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while heard.frames() < start + 16384 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let (width, tape) = heard.tape().unwrap();
        if channels == 25 {
            assert!((render_master(&song)[4096] - 0.25).abs() < 1e-6);
        }
        let frame = &tape[(start as usize + 12000) * width..][..width];
        println!("outputs {width}: {frame:?}");
        for (i, &sample) in frame.iter().enumerate() {
            let expected = match i {
                0 if width == 1 => 0.,
                0 | 1 | 22 | 23 => 0.25,
                3 | 4 | 5 | 24 => 0.125,
                _ => 0.,
            };
            assert!((sample - expected).abs() < 1e-6, "output {}", i + 1);
        }
    }
}
