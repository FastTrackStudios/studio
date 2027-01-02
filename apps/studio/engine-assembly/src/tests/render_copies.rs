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
    ran: Arc<std::sync::atomic::AtomicU64>,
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
        self.ran.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
            Box::new(Gain {
                values: making.values,
                ran: making.ran,
            }) as Box<dyn Processor>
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
            change: Vec::new(),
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
    with_launcher(Arc::new(ThreadChild))
}

fn with_launcher(launch: Arc<dyn plugin_sandbox::launch::Launch>) -> effect_making::Hosting {
    use plugin_audio::PluginSound as _;
    let sandbox = plugin_sandbox::SandboxHost::new(plugin_sandbox::Setup {
        launch,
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
        host: Arc::new(sandbox.clone()),
        sound: Box::new(move |instance, rate, rendering| match rendering {
            effect_making::Rendering::Live => sound.sound(instance, rate),
            effect_making::Rendering::Offline => sound.offline_sound(instance, rate),
        }),
        reloading: None,
        feed: None,
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: Some(Arc::new(move |id| sandbox.offline_failure(id))),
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

mod dying_plugin {
    use super::*;
    use device_settings::{DeviceAction, PluginFailure};
    use plugin_sandbox::launch::{Launch, Launched, Process};
    use render::Mixdown as _;
    use std::io::{self, BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    struct Child(std::process::Child);
    impl Process for Child {
        fn ended(&mut self) -> Option<String> {
            self.0.try_wait().unwrap().map(|status| status.to_string())
        }
        fn kill(&mut self) {
            // The sandbox also asks a child that exited on its own to stop.
            drop(self.0.kill());
        }
    }
    struct Launcher;
    impl Launch for Launcher {
        fn launch(&self, _: &plugin_host::Descriptor) -> io::Result<Launched> {
            let mut child = Command::new(std::env::current_exe()?)
                .args(["dying_plugin::serve_child", "--nocapture", "--test-threads=1"])
                .env("STUDIO_TEST_DYING_CHILD", "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut from = BufReader::new(child.stdout.take().unwrap());
            // libtest prints its heading before our child takes over stdout.
            let mut line = String::new();
            while !line.ends_with("ready for blocks\n") {
                line.clear();
                if from.read_line(&mut line)? == 0 {
                    return Err(io::Error::other("test child did not start"));
                }
            }
            Ok(Launched {
                to: Box::new(child.stdin.take().unwrap()),
                from: Box::new(from),
                process: Box::new(Child(child)),
            })
        }
    }

    struct Dies;
    impl plugin_audio::PluginSound for Dies {
        fn sound(&self, _: plugin_host::InstanceId, _: f32) -> Result<Box<dyn Processor>, plugin_host::PluginError> {
            Ok(Box::new(Dies))
        }
    }
    impl Processor for Dies {
        fn name(&self) -> &'static str {
            "Test gain"
        }
        fn ports(&self) -> &[Port] {
            THROUGH
        }
        fn process(&mut self, block: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {
            if block.start > 0 {
                std::process::exit(42);
            }
        }
    }
    #[test]
    fn serve_child() {
        if std::env::var_os("STUDIO_TEST_DYING_CHILD").is_none() {
            return;
        }
        println!("ready for blocks");
        io::stdout().flush().unwrap();
        plugin_sandbox::child::run(
            &|_, _| {
                Ok(plugin_sandbox::child::Opened {
                    host: Arc::new(plugin_host_fake::FakeHost::new()),
                    sound: Arc::new(Dies),
                    feed: None,
                })
            },
            Box::new(BufReader::new(io::stdin())),
            Box::new(io::stdout()),
        )
        .unwrap();
    }

    fn vocal(name: &str) -> Song {
        let song = Song::hosting(
            name,
            Some(with_launcher(Arc::new(Launcher))),
            crate::Config {
                output: crate::Output::Offline,
                ..Default::default()
            },
        );
        song.track(1, "Voice", None);
        song.audio(1, 1, 0., &vec![0.5; 96000]);
        song.effect(Owner::Track(TrackId(1)), 10, &plugin_host_fake::gain().to_string(), &[]);
        song.engine()
            .change_settings(DeviceAction::PluginFailure(PluginFailure::Report))
            .unwrap();
        song
    }

    #[test]
    fn a_dying_plugin_is_reported_on_mixes_stems_and_frozen_files() {
        use render::Listening as _;
        let song = vocal("loss-mix");
        let printed = song
            .engine()
            .listening
            .render_mix(render::RenderMix {
                request: render::RenderRequest {
                    source: render::Source::Master,
                    naming: render::Naming {
                        folder: "Renders".into(),
                        pattern: "$track".into(),
                    },
                    ..Default::default()
                },
                change: Vec::new(),
                bypass_signal: false,
                exact: true,
                full: false,
            })
            .unwrap();
        assert!(printed[0].losses[0].contains("Voice"));
        let song = vocal("loss-freeze");
        let action = song.engine().freeze_track(TrackId(1), 0.).unwrap();
        let item::ItemAction::AddItem { item } = action else {
            panic!("expected print")
        };
        assert!(matches!(item.data.get("freeze_losses"),Some(item::KindValue::Text(s)) if s.contains("Voice")));
        let song = vocal("loss-bounce");
        let engine = song.engine();
        engine
            .start_bounce(render::BounceRequest {
                stems: true,
                buses: vec!["Voice".into()],
                ..Default::default()
            })
            .unwrap();
        engine.bounces.wait();
        let report = engine.bounces.read(None).unwrap();
        let files = &report.songs[0].files;
        assert_eq!(files.len(), 2, "{report:?}");
        assert!(files.iter().all(|f| f.losses.len() == 1 && f.losses[0].contains("Voice")));
    }

    /// An amp plays on without its speaker, so nothing stopped: the report
    /// says it all the same, on the mix and on its stem.
    #[test]
    fn an_amp_without_its_speaker_is_said_on_the_mix_and_its_stem() {
        let said = |state: Option<&str>| {
            let song = Song::new(state.map_or("built-in-speaker", |_| "no-speaker"), 512, None);
            song.track(1, "Low", None);
            song.audio(1, 1, 0., &vec![0.5; 9600]);
            let mut amp = signal::Block::signal("10", "bass-channel");
            amp.state = state.map(str::to_owned);
            song.act(project::ProjectAction::Effects(effect_chains::EffectsAction {
                owner: Owner::Track(TrackId(1)),
                action: signal::ChainAction::AddBlock {
                    layer: signal::MAIN.into(),
                    block: amp,
                    at: None,
                },
            }));
            let engine = song.engine();
            engine
                .start_bounce(render::BounceRequest {
                    stems: true,
                    buses: vec!["Low".into()],
                    ..Default::default()
                })
                .unwrap();
            engine.bounces.wait();
            let report = engine.bounces.read(None).unwrap();
            assert_eq!(report.songs[0].files.len(), 2, "{report:?}");
            report.songs[0].files.iter().map(|file| file.losses.clone()).collect::<Vec<_>>()
        };
        // No pack is ever called this.
        for losses in said(Some("cabinet:../gone")) {
            assert_eq!(losses.len(), 1);
            assert!(
                losses[0].starts_with("Low: ") && losses[0].contains("plays without its speaker"),
                "{losses:?}"
            );
        }
        assert!(said(None).iter().all(Vec::is_empty));
    }

    #[test]
    fn a_dying_plugin_follows_the_prepared_album_into_its_delivery_reports() {
        use render_engine::album::{MixChange, Source};
        let song = vocal("loss-album");
        let engine = song.engine();
        let mut copy = engine.mixdown.as_it_is();
        let source = Source {
            settings: Default::default(),
            key: "voice".into(),
            inspect: Arc::new(|| MixChange::Current),
            crossfade_ms: 0,
            entry: 1,
            title: "Voice".into(),
            artist: String::new(),
            isrc: String::new(),
            gap_ms: 0,
            fade_in_ms: 0,
            fade_out_ms: 0,
            span: Some(render::Span::new(0., 2.)),
            load: Box::new(move || {
                let (factory, why) = copy.split_album()?;
                Ok((Arc::new(copy), factory, why))
            }),
        };
        engine.album.prepare("loss".into(), vec![source], None).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while engine.album.read().preparing {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let report = engine.album.read();
        assert_eq!(report.error, None);
        assert_eq!(report.measured[0].losses.len(), 1);
        let audio = engine.album.prepared().unwrap();
        let reports = crate::delivery::export_album(&audio, &song.folder, "Album", "Artist", -1.).unwrap();
        assert_eq!(reports.len(), 4);
        assert!(
            reports
                .iter()
                .all(|file| file.losses.len() == 1 && file.losses[0].contains("Voice"))
        );
    }

    #[test]
    fn losing_a_real_process_obeys_all_three_export_settings() {
        for (name, mode, cancel) in [
            ("report", PluginFailure::Report, false),
            ("stop", PluginFailure::Stop, false),
            ("warn", PluginFailure::Warn, true),
            ("continue", PluginFailure::Warn, false),
        ] {
            let song = vocal(name);
            let engine = song.engine();
            engine.change_settings(DeviceAction::PluginFailure(mode)).unwrap();
            std::thread::scope(|scope| {
                let print = scope.spawn(|| {
                    let mut copy = engine.mixdown.start(&render::Hears::Master, 0., 2.).unwrap();
                    let result = copy.render(48000, &mut Vec::new());
                    (result, copy.losses().to_vec())
                });
                if mode == PluginFailure::Warn {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    loop {
                        if let Some((id, warning)) = engine.export_warnings().first() {
                            assert!(warning.contains("Voice"), "{warning}");
                            if cancel {
                                assert!(engine.cancel_export_warning(*id));
                            }
                            break;
                        }
                        assert!(!print.is_finished() && std::time::Instant::now() < deadline);
                        std::thread::yield_now();
                    }
                }
                let (result, losses) = print.join().unwrap();
                assert_eq!(result.is_err(), cancel || mode == PluginFailure::Stop, "{name} {result:?}");
                assert_eq!(losses.len(), 1, "{name} {losses:?}");
                assert!(losses[0].contains("Voice") && losses[0].contains("stopped at"), "{losses:?}");
                assert!(engine.export_warnings().is_empty());
            });
        }
    }
}

#[test]
fn master_skips_muted_effects_but_a_tap_or_pre_fader_send_still_hears_them() {
    use render::Mixdown as _;
    use routing::{RoutingAction, Send, SendId, Tap};

    let host = host();
    let song = Song::new("muted-master", 128, Some(&host));
    song.track(1, "Tone", None);
    song.track(2, "Bus", None);
    song.audio(1, 1, 0., &[0.5; 4096]);
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 0.5)]);
    song.act(mixer::MixerAction::SetMute {
        id: mixer::StripId::Track(TrackId(1)),
        muted: true,
    });
    let master = || {
        let mut copy = song.engine().mixdown.start(&render::Hears::Master, 0., 1.).unwrap();
        let mut samples = Vec::new();
        copy.render(2048, &mut samples).unwrap();
        samples
    };
    let silent = master();
    assert!(silent.iter().all(|&s| s == 0.));
    assert_eq!(host.ran(GAIN_ID).len(), 2);
    assert_eq!(host.ran(GAIN_ID)[1], 0);

    let point = render::Point {
        track: TrackId(1),
        at: render::Tap::FxOut { place: 1 },
    };
    let mut copy = song.engine().mixdown.start_tapped(&[point], true, 0., 1., 2048).unwrap();
    let mut reference = Vec::new();
    copy.render(2048, &mut reference).unwrap();
    assert_eq!(reference, silent);
    assert!(copy.tapped(2048)[0].iter().any(|&s| s.abs() > 0.2));
    drop(copy);

    song.act(RoutingAction::AddSend {
        send: Send {
            tap: Tap::PreFader,
            ..Send::to_track(SendId(1), TrackId(1), TrackId(2))
        },
    });
    assert!(master().iter().any(|&s| s.abs() > 0.2));
    assert!(host.ran(GAIN_ID).last().is_some_and(|&n| n > 0));
}

#[test]
fn a_point_at_an_effect_the_chain_hasnt_is_refused_and_not_rendered_silent() {
    use render::{Listening as _, Mixdown as _};
    let host = host();
    let song = Song::playing("no-such-place", 128, Some(&host));
    song.track(1, "Tone", None);
    song.track(2, "Plain", None);
    song.audio(1, 1, 0., &[0.5; 4096]);
    song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 0.5)]);
    let refused = |track, at: render::Tap| {
        let point = render::Point { track: TrackId(track), at };
        let engine = song.engine();
        let tapped = engine.mixdown.start_tapped(std::slice::from_ref(&point), true, 0., 1., 2048).err();
        let alone = engine.mixdown.start(&render::Hears::Point { point: point.clone() }, 0., 1.).err();
        let live = engine.listening.open_live_tap(point, None).err().map(|why| why.to_string());
        assert_eq!(tapped, alone, "a render says the same either way");
        assert_eq!(live.is_some(), tapped.is_some(), "and so does a live tap: {live:?}");
        tapped
    };
    assert_eq!(refused(1, render::Tap::FxIn { place: 1 }), None);
    assert_eq!(refused(1, render::Tap::FxOut { place: 1 }), None);
    let past = Some("track 1 has no effect at place 2: its last is at 1".to_owned());
    assert_eq!(refused(1, render::Tap::FxIn { place: 2 }), past);
    assert_eq!(refused(1, render::Tap::FxOut { place: 2 }), past);
    let none = Some("track 2 has no effects, so no place 1".to_owned());
    assert_eq!(refused(2, render::Tap::FxIn { place: 1 }), none);
}

#[test]
fn a_playing_mute_and_unmute_match_an_effect_kept_running() {
    fn play(rest: bool) -> Vec<f32> {
        let host = host();
        let song = Song::playing(if rest { "mute-rest" } else { "mute-through" }, 128, Some(&host));
        song.track(1, "Tone", None);
        song.audio(1, 1, 0., &[0.5; 8192]);
        song.effect(Owner::Track(TrackId(1)), 10, &format!("clap:{GAIN_ID}"), &[(0, 0.5)]);
        song.play_from(0.);
        let mut all = song.render_left(1024);
        let mute = |muted| {
            song.act(mixer::MixerAction::SetMute {
                id: mixer::StripId::Track(TrackId(1)),
                muted,
            })
        };
        mute(true);
        all.extend(song.render_left(1024));
        // Run the timer's action explicitly once the fade has finished.
        if rest {
            let mut mix = song.engine().mix.lock().unwrap();
            let unheard = mix.unheard.clone();
            mix.quiet_after(&unheard);
        }
        let before = host.ran(GAIN_ID)[0];
        all.extend(song.render_left(1024));
        assert_eq!(before == host.ran(GAIN_ID)[0], rest);
        mute(false);
        all.extend(song.render_left(1024));
        assert!(host.ran(GAIN_ID)[0] > before);
        all
    }
    let samples = play(true);
    assert_eq!(samples, play(false));
    assert!(samples[1023] > 0.2 && samples[4095] > 0.2);
    assert!(samples[2048..3072].iter().all(|s| s.abs() < 1e-6));
    assert!(samples[1023..].windows(2).all(|w| (w[1] - w[0]).abs() < 0.01));
}

/// An export with a plug-in or a model missing said nothing: only the log
/// had it. Each is named with its track now, before and after; what nobody
/// hears there is not (muted, or the headphones' only).
#[test]
fn an_export_names_each_effect_it_is_heard_without() {
    use project::Project as _;
    use render::Mixdown as _;
    use routing::{RoutingAction, Send, SendId};

    let host = host();
    let song = Song::new("left-out", 128, Some(&host));
    for (track, name) in [(1, "Lead"), (2, "Old take"), (3, "Bass"), (4, "Click"), (5, "Choir")] {
        song.track(track, name, None);
        song.audio(track, track, 0., &[0.5; 4096]);
    }
    for track in 1..=4 {
        song.effect(Owner::Track(TrackId(track)), 10 + track, "clap:com.example.not-here", &[]);
    }
    // A layer with a gain of its own runs whole, or not at all.
    let mut chain = signal::Chain::serial("", vec![signal::Block::signal("20", "nothing-here")]);
    chain.lanes[0].gain_db = -3.0;
    song.act(project::ProjectAction::Effects(effect_chains::EffectsAction {
        owner: Owner::Track(TrackId(5)),
        action: signal::ChainAction::ReplaceChain { chain },
    }));
    // The click goes to the headphones, not into the mix.
    song.act(RoutingAction::SetParentSend {
        track: TrackId(4),
        on: false,
    });
    song.act(RoutingAction::AddSend {
        send: Send::to_hardware(SendId(1), TrackId(4)),
    });
    song.act(mixer::MixerAction::SetMute {
        id: mixer::StripId::Track(TrackId(2)),
        muted: true,
    });
    let state = song.engine().project.state();
    // Apply the pending graph edits before reading the live mix.
    drop(song.render(128));
    let off = song.engine().effects_off().expect("settled");
    let without = |place: &str, slot: u64| {
        let name = state.effects.block(slot).expect("there").2.shown_name();
        format!("{place}: {name} isn't running (not on this computer), its sound passes through")
    };
    let (lead, bass) = (without("Lead", 11), without("Bass", 13));
    let before = |state: &project::ProjectState, tracks: &[u64]| {
        let tracks: Vec<TrackId> = tracks.iter().copied().map(TrackId).collect();
        crate::left_out_of_exports(state, &off, &tracks)
    };
    let plain = before(&state, &[1, 3]);
    let choir = plain.mix.last().expect("the choir's").clone();
    assert!(choir.starts_with("Choir: Whole chain isn't running ("), "{choir}");
    assert_eq!(plain.mix, [lead.clone(), bass.clone(), choir.clone()], "before");
    assert_eq!(plain.whole_mix, plain.mix);
    for of_the_two in [plain.stems, plain.alone] {
        assert_eq!(of_the_two, [lead.clone(), bass.clone()]);
    }
    // A solo is what the plain mix has, and nothing else.
    let soloed = mixer::MixerAction::SetSolo {
        id: TrackId(3),
        soloed: true,
    };
    let soloed = before(&state.apply(&soloed.into()).unwrap(), &[1]);
    assert_eq!((soloed.mix, soloed.whole_mix), (vec![bass.clone()], plain.mix));
    assert_eq!((soloed.stems, soloed.alone), (vec![lead.clone()], vec![lead.clone()]));

    let mut copy = song.engine().mixdown.start(&render::Hears::Master, 0., 1.).unwrap();
    copy.render(2048, &mut Vec::new()).unwrap();
    assert_eq!(copy.warnings(), [lead.clone(), bass.clone(), choir.clone()], "and after");
    let on_the_album: Vec<_> = [&lead, &bass, &choir].map(|said| (None, said.clone())).into();
    assert_eq!(copy.unavailable(), on_the_album, "on the album page too");
    drop(copy);

    let points = [1, 3].map(|track| render::Point::post_fader(TrackId(track)));
    let mut copy = song.engine().mixdown.start_tapped(&points, true, 0., 1., 2048).unwrap();
    copy.render(2048, &mut Vec::new()).unwrap();
    assert_eq!(
        [copy.tapped_warnings(0), copy.tapped_warnings(1)],
        [[lead], [bass]],
        "a stem names its own"
    );
}

/// Two mixes compared in a quiet loop were levelled and heard with the loud
/// part after it.
#[test]
fn a_comparison_stays_in_the_loop() {
    let song = Song::new("copies-loop", 128, None);
    song.track(1, "Tone", None);
    let second = old_support::RATE as usize;
    let sound: Vec<f32> = (0..3 * second).map(|n| if n < 2 * second { 0.1 } else { 0.8 }).collect();
    song.audio(1, 1, 0.0, &sound);
    let id = mix_snapshot::SnapshotId(1);
    song.act(mix_snapshot::SnapshotAction::TakeSnapshot {
        id,
        name: "Mix 1".into(),
        scope: None,
        only: None,
        parent: None,
    });
    let pair = |from, until| song.engine().snapshot_pair(id, from, until);
    let peak = |audio: &[f32]| audio.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    // Both channels of each frame.
    for heard in pair(0.5, None).expect("from the cursor to the song's end") {
        assert_eq!(heard.len(), 5 * second);
        assert!(peak(&heard) > 0.5);
    }
    for heard in pair(0.5, Some(1.75)).expect("a loop") {
        assert_eq!(heard.len(), 5 * second / 2);
        assert!((0.05..0.2).contains(&peak(&heard)), "as quiet as the loop is: {}", peak(&heard));
    }
    for heard in pair(0.5, Some(0.75)).expect("a loop too short to measure once") {
        assert_eq!(heard.len(), 2 * second, "a second of it");
        let once = second / 2;
        assert!(heard[..once] == heard[3 * once..], "the loop, four times");
    }
    let past = pair(5.0, Some(9.0)).expect_err("nothing plays there");
    assert!(past.contains("loop"), "{past}");
}

#[test]
fn a_review_render_and_its_cancellation_leave_live_playback_alone() {
    use project::Project as _;
    use transport::{Transport as _, TransportAction};
    let song = Song::configured(
        "copies-review",
        None,
        crate::Config {
            output: crate::Output::Null,
            block_frames: 512,
            ..Default::default()
        },
    );
    song.track(1, "Tone", None);
    song.audio(1, 1, 0., &vec![0.25; 96_000]);
    let engine = song.engine();
    let before = engine.project.state();
    engine.transport.execute(TransportAction::Play).unwrap();
    let (_, wav, frames) = engine.render_range_wav(render::Range::WholeSong, Arc::default(), |_| {}).unwrap();
    assert!(frames >= 96_000 && wav.starts_with(b"RIFF"));
    assert!(engine.transport.sent().playing);
    assert!(engine.project.state() == before);
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(true));
    assert!(engine.render_range_wav(render::Range::WholeSong, cancelled, |_| {}).is_err());
    assert!(engine.transport.sent().playing);
    assert!(engine.project.state() == before);
}

/// Five tracks over 12 s of a large song took as long as its export: every
/// other track played too, its effects with it. A point asked for without the
/// master plays only what is heard in it, and is the same to the sample.
#[test]
fn points_play_only_what_they_hear_and_sound_the_same_to_the_sample() {
    use render::{Mixdown as _, Point, Tap};
    use routing::{RoutingAction, Send, SendId};

    const STRANGER: &str = "copies.stranger";
    let gain = |making: Making| {
        Box::new(Gain {
            values: making.values,
            ran: making.ran,
        }) as Box<dyn Processor>
    };
    // The stranger is late, so the whole mix is.
    let host = InProcess::new(vec![
        Plug::new(GAIN_ID, 0, gain).with_values(1),
        Plug::new(STRANGER, 300, gain).with_values(1),
    ]);
    let song = Song::new("only-the-heard", 128, Some(&host));
    let second = old_support::RATE as usize;
    for (id, name, folder) in [
        (1, "Drums", None),
        (2, "Kick", Some(1)),
        (3, "Room", None),
        (4, "Snare", None),
        (5, "Bass", None),
        (6, "Key", None),
        (7, "Guitar", None),
        (8, "Vocal", None),
    ] {
        song.track(id, name, folder);
        if matches!(id, 1 | 3) {
            continue;
        }
        let hz = 90.0 * id as f64;
        let sound: Vec<f32> = (0..8 * second)
            .map(|n| {
                let t = n as f64 / second as f64;
                ((t * hz * std::f64::consts::TAU).sin() * (-5.0 * t.rem_euclid(0.4)).exp() * 0.6) as f32
            })
            .collect();
        song.audio(id, id, 0.0, &sound);
    }
    let on = |track| Owner::Track(TrackId(track));
    for track in [1, 2, 4] {
        song.effect(on(track), 10 + track, &format!("clap:{GAIN_ID}"), &[(0, 0.7)]);
    }
    // Ones with a past: where their blocks begin shows in what they put out.
    song.effect(on(3), 30, "fts:reverb", &[]);
    song.effect(on(5), 50, "fts:comp", &[]);
    song.effect(Owner::Master, 90, "fts:comp", &[]);
    for track in [7, 8] {
        song.effect(on(track), 60 + track, &format!("clap:{STRANGER}"), &[(0, 0.9)]);
    }
    // The snare into the room though its own fader is shut; a key to the bass.
    song.act(RoutingAction::AddSend {
        send: Send {
            tap: routing::Tap::PreFader,
            ..Send::to_track(SendId(1), TrackId(4), TrackId(3))
        },
    });
    song.act(mixer::MixerAction::SetMute {
        id: mixer::StripId::Track(TrackId(4)),
        muted: true,
    });
    let key = routing::Destination::Track {
        track: TrackId(5),
        channels: routing::Channels { start: 2, count: 2 },
    };
    song.act(RoutingAction::AddSend {
        send: Send::new(SendId(2), TrackId(6), key),
    });

    let points = [
        Point::post_fader(TrackId(1)),
        Point::post_fader(TrackId(3)),
        Point::post_fader(TrackId(5)),
        Point {
            track: TrackId(2),
            at: Tap::PostFx,
        },
    ];
    let heard = |mix: bool| {
        let mut copy = song.engine().mixdown.start_tapped(&points, mix, 5.0, 7.0, second).unwrap();
        let mut all = vec![Vec::new(); points.len()];
        for _ in 0..2 {
            copy.render(second as u64, &mut Vec::new()).unwrap();
            for (all, heard) in all.iter_mut().zip(copy.tapped(second)) {
                all.extend(heard);
            }
        }
        all
    };
    let _ = song.engine();
    let made = || (host.instances_of(GAIN_ID).len(), host.instances_of(STRANGER).len());
    let live = made();
    assert_eq!(live, (3, 2));
    let whole = heard(true);
    assert!(
        host.ran(STRANGER)[2..].iter().all(|blocks| *blocks > 0),
        "with the master, everything plays"
    );
    let strangers = host.ran(STRANGER).len();
    let gains = host.ran(GAIN_ID).len();
    let only = heard(false);
    for (n, (only, whole)) in only.iter().zip(&whole).enumerate() {
        assert!(whole.iter().any(|sample| sample.abs() > 0.01), "point {n} is silent");
        assert_eq!(only.len(), 4 * second);
        let differs = only.iter().zip(whole).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(differs, None, "point {n}");
    }
    assert_eq!(host.ran(STRANGER).len(), strangers, "nobody hears them: not even made");
    assert_eq!(host.ran(GAIN_ID).len(), gains + 3, "the folder's, the kick's and the sent snare's");
}

/// The target of #2964 (12 s of five tracks within 3 s) as work, which no
/// busy machine changes: in a song of 120 tracks five points play five
/// tracks' effects, and twenty play twenty.
#[test]
fn a_few_points_of_a_large_song_are_a_few_tracks_work() {
    use render::{Listening as _, Point};
    let host = host();
    let song = Song::new("large-song", 512, Some(&host));
    let tracks = 120;
    for track in 1..=tracks {
        song.track(track, &format!("Track {track}"), None);
        song.audio(track, track, 0.0, &[0.25; 24_000]);
        song.effect(Owner::Track(TrackId(track)), 1_000 + track, &format!("clap:{GAIN_ID}"), &[(0, 1.0)]);
    }
    let _ = song.engine();
    let render = |count: u64| {
        let before = host.ran(GAIN_ID).len();
        let files = song
            .engine()
            .listening
            .render_points(render::RenderPoints {
                points: (1..=count).map(|track| Point::post_fader(TrackId(track * 6))).collect(),
                span: render::Span::new(0.0, 0.5),
                folder: Some(song.folder.join("Points").display().to_string()),
                exact: true,
                master: None,
            })
            .unwrap();
        assert!(files.iter().all(|file| file.loudness.peak_dbfs > -20.0));
        assert_eq!((files[0].rendered.passes, &files[0].rendered.apart), (1, &None));
        host.ran(GAIN_ID).len() - before
    };
    assert_eq!([render(1), render(5), render(20)], [1, 5, 20]);
}
