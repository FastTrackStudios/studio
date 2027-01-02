//! Old Studio's delay-compensation suites, ported: `6985ad98f`
//! `crates/studio-engine/daw/standalone/src/audio_engine/render/pdc_tests.rs`
//! (10: delay compensation and offline renders, end to end on the
//! renderer) and the 3 unit tests of `render/pdc.rs` (its delay line).
//!
//! What changed in the meaning, said once:
//! - The old test plug-ins (`Late`, `Unreported`, `Clock`, `Halve`) were
//!   in-process `PluginInstance`s; here each is a processor hosted by an
//!   in-process plug-in host (`old_support::InProcess`), so the engine
//!   makes, activates and compensates it exactly as a CLAP plug-in: its
//!   latency is what its host reports.
//! - The old song was seeded media; here it is audio items on generated
//!   WAVs. Drums (1) is a folder holding Kick (2) and Snare (3); Bus (4)
//!   is at the top. Every item is one click of 0.5 at frame 1,000.
//! - Old `ProjectRenderer::render_block` rendered from any frame; here the
//!   song plays from 0 and blocks follow on (`render_wav`).
//! - Old offline renders (`ProjectRenderer::offline`, a copy of every
//!   plug-in) are the render service's (`listening.render_mix`): a copy of
//!   the song, its own plug-ins, the result lined up (the song's latency
//!   taken off the front, as old `MIX_RENDER` did, where old
//!   `render_block` left it on: hits there at 1,064 are at 1,000 here).
//! - `render/pdc.rs`'s delay line is `graph-engine`'s `AudioLine` now
//!   (crate-private): its tests are ported as the behaviour they protect,
//!   through the engine: a path delayed to meet a latent one.

use super::old_support;

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use audio::Audio;
use effect_chains::Owner;
use mixer::{MixerAction, StripId};
use old_support::{InProcess, Making, Plug, Song, hits, left_of_file};
use processor::{Inputs, Outputs, Port, Processor};
use project::{Project as _, ProjectAction};
use routing::{RoutingAction, Send, SendId, Tap};
use time::Block;
use track::TrackId;
use transport::Timeline;

/// Where every item's one click is, frames.
const CLICK: usize = 1_000;
/// The test plug-in's delay.
const LATE: usize = 64;
const BLOCK: u32 = 128;

const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
const CLOCKED: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

/// A plug-in `delay` frames late that says it is `says` late (old `Late`:
/// both 64; old `Unreported`: says 0).
struct Late {
    line: Vec<[f32; 2]>,
    at: usize,
    says: u32,
    ran: Arc<AtomicU64>,
}

impl Late {
    fn new(delay: usize, says: u32, making: &Making) -> Late {
        Late {
            line: vec![[0.0; 2]; delay],
            at: 0,
            says,
            ran: making.ran.clone(),
        }
    }
}

impl Processor for Late {
    fn name(&self) -> &'static str {
        "late"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn latency(&self) -> u32 {
        self.says
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.ran.fetch_add(1, Ordering::Relaxed);
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        for f in 0..frames {
            let frame = [input.channel(0)[f], input.channel(1.min(input.channels() - 1))[f]];
            let late = if self.line.is_empty() {
                frame
            } else {
                let late = std::mem::replace(&mut self.line[self.at], frame);
                self.at = (self.at + 1) % self.line.len();
                late
            };
            out.channel_mut(0)[f] = late[0];
            if out.channels() > 1 {
                out.channel_mut(1)[f] = late[1];
            }
        }
    }
}

/// A plug-in that passes its input through and tells its probe the
/// timeline position (frames) of the first frame of each block it is
/// handed (old `Clock`, which noted `render_transport().seconds`).
struct Clock {
    follow: transport::Follow,
    probe: Arc<std::sync::atomic::AtomicI64>,
}

impl Processor for Clock {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn ports(&self) -> &[Port] {
        CLOCKED
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if let Some(timeline) = inputs.get::<Timeline>(1) {
            let probe = &self.probe;
            self.follow.block(timeline, block.frames, |run| {
                if run.offset == 0 {
                    probe.store(run.position.0, Ordering::Relaxed);
                }
            });
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        for channel in 0..out.channels().min(input.channels()) {
            out.channel_mut(channel)[..frames].copy_from_slice(&input.channel(channel)[..frames]);
        }
    }
}

/// A plug-in that halves what it hears and, as a CLAP plug-in does,
/// refuses a block bigger than it was activated for (its output silent;
/// each refusal counted on its probe).
struct Halve {
    max_frames: u32,
    refused: Arc<std::sync::atomic::AtomicI64>,
}

impl Processor for Halve {
    fn name(&self) -> &'static str {
        "halve"
    }

    fn ports(&self) -> &[Port] {
        THROUGH
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        if block.frames > self.max_frames {
            self.refused
                .store(self.refused.load(Ordering::Relaxed).max(0) + 1, Ordering::Relaxed);
            return;
        }
        let frames = (block.frames as usize).min(out.frames());
        for channel in 0..out.channels().min(input.channels()) {
            for (out, input) in out.channel_mut(channel)[..frames].iter_mut().zip(&input.channel(channel)[..frames]) {
                *out = input * 0.5;
            }
        }
    }
}

const LATE_ID: &str = "old.late";
const UNREPORTED_ID: &str = "old.unreported";
const HALVE_ID: &str = "old.halve";
const CLOCK_DRUMS: &str = "old.clock.drums";
const CLOCK_SNARE: &str = "old.clock.snare";
const CLOCK_KICK: &str = "old.clock.kick";

/// A plug-in `delay` frames late, saying so, as `old.late.<delay>`.
pub(super) fn late_by(id: &'static str, delay: usize) -> Plug {
    Plug::new(id, delay as u32, move |making| Box::new(Late::new(delay, delay as u32, &making)))
}

fn clock(id: &'static str) -> Plug {
    Plug::new(id, 0, |making| {
        Box::new(Clock {
            follow: transport::Follow::default(),
            probe: making.probe,
        })
    })
}

/// Every plug-in these tests use.
fn host() -> Arc<InProcess> {
    InProcess::new(vec![
        late_by(LATE_ID, LATE),
        Plug::new(UNREPORTED_ID, 0, |making| Box::new(Late::new(LATE, 0, &making))),
        Plug::new(HALVE_ID, 0, |making| {
            Box::new(Halve {
                max_frames: making.max_frames,
                refused: making.probe,
            })
        }),
        clock(CLOCK_DRUMS),
        clock(CLOCK_SNARE),
        clock(CLOCK_KICK),
    ])
}

const DRUMS: u64 = 1;
const KICK: u64 = 2;
const SNARE: u64 = 3;
const BUS: u64 = 4;

/// Drums{Kick, Snare} and a top-level Bus, every item one click of 0.5 at
/// [`CLICK`]; the Bus muted (old `clicks`).
fn clicks(name: &str, host: &Arc<InProcess>, block: u32) -> Song {
    let song = Song::new(&format!("pdc-{name}"), block, Some(host));
    song.track(DRUMS, "Drums", None);
    song.track(KICK, "Kick", Some(DRUMS));
    song.track(SNARE, "Snare", Some(DRUMS));
    song.track(BUS, "Bus", None);
    let mut click = vec![0.0; 8192];
    click[CLICK] = 0.5;
    for track in [KICK, SNARE, BUS] {
        song.audio(track, track, 0.0, &click);
    }
    mute(&song, BUS, true);
    song
}

fn mute(song: &Song, track: u64, muted: bool) {
    song.act(ProjectAction::Mixer(MixerAction::SetMute {
        id: StripId::Track(TrackId(track)),
        muted,
    }));
}

fn plug_on(song: &Song, track: u64, block: u64, id: &str) {
    song.effect(Owner::Track(TrackId(track)), block, &format!("clap:{id}"), &[]);
}

fn send(song: &Song, send: Send) {
    song.act(ProjectAction::Routing(RoutingAction::AddSend { send }));
}

/// `blocks` blocks of [`BLOCK`] played from frame 0: the master's left channel.
fn render(song: &Song, blocks: u64) -> Vec<f32> {
    song.play_from(0.0);
    song.render_left(blocks * u64::from(BLOCK))
}

/// The whole song rendered by the render service: its file's left channel.
pub(super) fn render_service(song: &Song, source: render::Source) -> Vec<Vec<f32>> {
    use render::Listening as _;
    let files = song
        .engine()
        .listening
        .render_mix(render::RenderMix {
            request: render::RenderRequest {
                source,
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
    files
        .iter()
        .map(|file| left_of_file(&song.folder.join("Song").join(&file.path)))
        .collect()
}

#[test]
fn two_tracks_of_different_latency_meet_sample_aligned_at_their_folder() {
    let host = host();
    let song = clicks("meet", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    let master = render(&song, 12);
    assert_eq!(
        song.engine().latency().unwrap(),
        LATE as u32,
        "the song is the plug-in's delay late"
    );
    // One click, both tracks in it, LATE after where they are.
    assert_eq!(hits(&master), vec![(CLICK + LATE, 1.0)], "kick and snare meet");
}

/// A render's points come out of one pass of the mix, as REAPER renders
/// stems: each tapped in time with the master (lined up, the song's
/// latency taken off the front, so its click is at CLICK), so Snare (no
/// latency) is where the master hears it, as Kick (behind its plug-in)
/// is, and the folder holds both in one click. Tapped as soon as its
/// place has it, Snare would be early by Kick's latency. The master that
/// pass played is written too: the master a render of it alone makes.
#[test]
fn points_rendered_in_one_pass_are_in_time_with_the_master() {
    use render::Listening as _;
    let host = host();
    let song = clicks("points", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    let point = |track: u64| render::Point {
        track: TrackId(track),
        at: render::Tap::PostFader,
    };
    let frames = 4_096.0;
    let files = song
        .engine()
        .listening
        .render_points(render::RenderPoints {
            points: vec![point(KICK), point(SNARE), point(DRUMS)],
            span: render::Span::new(0.0, frames / f64::from(old_support::RATE)),
            folder: Some(song.folder.join("Points").display().to_string()),
            exact: true,
            master: Some("Master".into()),
        })
        .expect("the points render");
    let heard: Vec<Vec<(usize, f32)>> = files
        .iter()
        .map(|file| hits(&left_of_file(std::path::Path::new(&file.path))))
        .collect();
    let rendered = render_service(&song, render::Source::Master).remove(0);
    assert_eq!(hits(&rendered), vec![(CLICK, 1.0)]);
    assert_eq!(
        heard,
        [vec![(CLICK, 0.5)], vec![(CLICK, 0.5)], vec![(CLICK, 1.0)]],
        "each where the master hears it"
    );
    // The master that pass played: the master a render of it alone makes.
    let master = left_of_file(&song.folder.join("Points").join("Master.wav"));
    assert_eq!(master.len(), frames as usize);
    assert!(
        master == rendered[..master.len()],
        "the pass's master is the master's render, sample for sample"
    );
}

#[test]
fn without_compensation_they_would_not() {
    // The same song, the plug-in's delay not reported: two clicks apart.
    let host = host();
    let song = clicks("unreported", &host, BLOCK);
    plug_on(&song, KICK, 10, UNREPORTED_ID);
    let master = render(&song, 12);
    assert_eq!(hits(&master), vec![(CLICK, 0.5), (CLICK + LATE, 0.5)]);
}

#[test]
fn sends_into_a_bus_are_aligned_with_each_other_and_with_its_own_items() {
    let host = host();
    let song = clicks("bus", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    // Kick and Snare reach the master only through the Bus, which has a
    // click of its own.
    mute(&song, BUS, false);
    song.act(ProjectAction::Routing(RoutingAction::SetParentSend {
        track: TrackId(DRUMS),
        on: false,
    }));
    send(&song, Send::to_track(SendId(1), TrackId(KICK), TrackId(BUS)));
    send(&song, Send::to_track(SendId(2), TrackId(SNARE), TrackId(BUS)));
    let master = render(&song, 12);
    // Kick (late), Snare and the Bus's own click, as one.
    assert_eq!(hits(&master), vec![(CLICK + LATE, 1.5)]);
}

#[test]
fn a_pre_fx_send_taps_before_the_latency() {
    let host = host();
    let song = clicks("pre-fx", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    mute(&song, BUS, false);
    // Its folder down, not muted: a muted folder silences the send too.
    song.act(ProjectAction::Mixer(MixerAction::SetVolume {
        id: StripId::Track(TrackId(DRUMS)),
        gain: 0.0,
    }));
    send(
        &song,
        Send {
            tap: Tap::PreFx,
            ..Send::to_track(SendId(1), TrackId(KICK), TrackId(BUS))
        },
    );
    let master = render(&song, 12);
    // The dry kick (tapped before its plug-in) and the bus's click arrive
    // together. The song stays as late as its latest path, the silent
    // folder's included: a fader does not move the song in time.
    assert_eq!(hits(&master), vec![(CLICK + LATE, 1.0)]);
}

/// The render service plays a copy of the song with plug-ins of its own:
/// compensated from its first block (lined up, the click at [`CLICK`];
/// old `render_block` left the latency on: `CLICK + LATE`), each track's
/// own latency known (old `track_latencies`: Kick 64, Snare 0; Drums 64
/// there, its output's, where the performance meter's per-track figure is
/// a track's own effects', 0), a file for every track (old: a tap for
/// every track), and the live instance runs no block of it.
#[test]
fn an_offline_render_runs_copies_and_leaves_the_live_plugins_alone() {
    let host = host();
    let song = clicks("copies", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    assert_eq!(song.engine().latency().unwrap(), LATE as u32, "the latency is known at once");
    let live_before = host.ran(LATE_ID);
    assert_eq!(live_before.len(), 1, "the live instance");
    let master = render_service(&song, render::Source::Master);
    assert_eq!(hits(&master[0]), vec![(CLICK, 1.0)], "compensated from the first block");
    let ran = host.ran(LATE_ID);
    assert_eq!(ran.len(), 2, "the render made a copy of the plug-in: {ran:?}");
    assert_eq!(ran[0], live_before[0], "the live instance ran no block of the render");
    assert!(ran[1] > 0, "the copy ran the render");
    let stems = render_service(
        &song,
        render::Source::Stems {
            tracks: [DRUMS, KICK, SNARE, BUS].map(TrackId).into(),
        },
    );
    assert_eq!(stems.len(), 4, "a file for every track");
    let meter = song.engine().performance();
    let pdc = |id: u64| meter.tracks.iter().find(|track| track.track == id).map(|track| track.pdc_samples);
    assert_eq!((pdc(KICK), pdc(SNARE)), (Some(LATE as u32), Some(0)));
}

/// A render solos for itself only: the snare alone (old: with Kick's
/// plug-in bypassed for the render too, "nothing late"), and the song
/// keeps its effects on and nothing soloed.
#[test]
#[ignore = "not built: an effect bypassed for one render only (render::RenderMix has no per-effect bypass; its bypass_signal is refused NotYet)"]
fn an_offline_render_bypasses_and_solos_for_itself_only() {
    let host = host();
    let song = clicks("solo", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    let master = render_service(
        &song,
        render::Source::Solo {
            tracks: [TrackId(SNARE)].into(),
        },
    );
    assert_eq!(hits(&master[0]), vec![(CLICK, 0.5)], "the snare alone, nothing late");
    let state = song.engine().project.state();
    let on = state.effects.block(10).map(|(_, _, block)| !block.bypass);
    assert_eq!(on, Some(true), "the song's effect is on");
    assert!(state.mixer.strips().all(|(_, strip)| !strip.soloed), "nothing soloed in the song");
    unimplemented!("Kick's Late bypassed for this render only (old `Offline::bypass_fx`), and the song's left on");
}

/// Played live, a tap before a track's chain hears its input and one after
/// the chain's effect hears it through the effect: the click at the
/// pre-FX tap on frame 1,000, at the effect's output 64 later. (Old: the
/// realtime render's lane pool with chains on two tracks, its tap
/// samples' peaks compared; here the live taps' last frames are measured
/// as the song plays past each, `listen.read_live_taps`.)
#[test]
fn a_live_tap_before_a_chain_hears_it_unprocessed_in_a_realtime_render() {
    use render::Listening as _;
    let host = host();
    let song = clicks("taps", &host, BLOCK);
    // Two chains at one depth.
    plug_on(&song, KICK, 10, LATE_ID);
    plug_on(&song, SNARE, 11, LATE_ID);
    let pre = render::Point {
        track: TrackId(KICK),
        at: render::Tap::PreFx,
    };
    let out = render::Point {
        track: TrackId(KICK),
        at: render::Tap::FxOut { place: 1 },
    };
    for point in [&pre, &out] {
        song.engine().listening.open_live_tap(point.clone(), None).expect("a tap");
    }
    // The peak of a tap's last 8 frames, dBFS.
    let peak = |point: &render::Point| {
        let read = song.engine().listening.read_live_taps(render::ReadTaps {
            point: Some(point.clone()),
            seconds: Some(8.0 / f64::from(old_support::RATE)),
        });
        read[0].figures.as_ref().map_or(-200.0, |figures| figures.loudness.peak_dbfs)
    };
    song.play_from(0.0);
    let _ = song.render(CLICK as u64 + 8);
    assert!(
        peak(&pre) > -10.0 && peak(&out) < -100.0,
        "frames 1,000 to 1,008: the click in, not out ({} {})",
        peak(&pre),
        peak(&out)
    );
    let _ = song.render(LATE as u64);
    assert!(
        peak(&out) > -10.0 && peak(&pre) < -100.0,
        "frames 1,064 to 1,072: the click out, {LATE} late ({} {})",
        peak(&pre),
        peak(&out)
    );
}

/// A plug-in is told the song time of the audio it is handed: on a folder
/// whose input compensation holds back behind a latent child, the block's
/// start less that latency; after a latent effect on its own track, less
/// that effect's; on a track nothing holds back, the block's start. (Old:
/// in seconds, of the block rendered at frame 1,280; here in frames, of
/// the eleventh block played from 0, which starts there.)
#[test]
fn a_plugin_is_told_the_song_time_of_the_audio_it_is_handed() {
    let host = host();
    let song = clicks("clock", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    plug_on(&song, DRUMS, 11, CLOCK_DRUMS); // behind Kick's Late
    plug_on(&song, SNARE, 12, CLOCK_SNARE); // nothing before it
    plug_on(&song, KICK, 13, CLOCK_KICK); // after Kick's own Late
    let _ = render(&song, 11);
    let start = 10 * i64::from(BLOCK);
    let late = LATE as i64;
    let told = |id| host.probes(id);
    assert_eq!(told(CLOCK_SNARE), vec![start]);
    assert_eq!(told(CLOCK_DRUMS), vec![start - late]);
    assert_eq!(told(CLOCK_KICK), vec![start - late]);
}

/// Tracks played back from a full render's recordings, a latent one
/// feeding another (Kick, 64 late, into Drums), sound as the full render
/// did: a replayed track is as late as its recording, not its recording's
/// latency on top of what feeds it.
///
/// The old scenario: the Bus unmuted; a render with probes after Kick's
/// and Drums's faders (their latencies 64 and 64), 24 blocks of 128; then
/// the same render with Kick and Drums fed from those probes' samples
/// (old `Fed { start: 0, samples, latency }`) instead of rendering them:
/// the master is the full render's, sample for sample.
#[test]
#[ignore = "not built: a track played back from a render's recording in place of its own (old `Offline::fed`, a frozen track)"]
fn replayed_tracks_keep_the_delay_compensation_of_the_render_they_came_from() {
    let host = host();
    let song = clicks("replayed", &host, BLOCK);
    plug_on(&song, KICK, 10, LATE_ID);
    mute(&song, BUS, false);
    let full = render(&song, 24);
    assert!(full.iter().any(|s| s.abs() > 0.1));
    unimplemented!("Kick and Drums replayed from their post-fader recordings, latency 64 each, and the master rendered again");
}

/// The device's first block is small and later ones (old: the render
/// ahead's chunks, up to 4,096) bigger: a plug-in activated for the first
/// block alone refused the bigger ones, and its track played dry. Here the
/// engine's longest block is 4,096; a 128-frame block plays first, then
/// one of 4,096 from the start.
#[test]
fn a_plugin_first_run_at_a_small_block_still_runs_at_a_bigger_one() {
    let host = host();
    let song = clicks("halve", &host, 4096);
    plug_on(&song, KICK, 10, HALVE_ID);
    song.play_from(0.0);
    let _ = song.render(128);
    song.play_from(0.0);
    let master = song.render_left(4096);
    // The kick halved (0.25) beside the snare (0.5): not the dry 1.0.
    assert_eq!(hits(&master), vec![(CLICK, 0.75)]);
    assert!(
        host.probes(HALVE_ID).iter().all(|refused| *refused <= 0),
        "no block was refused: {:?}",
        host.probes(HALVE_ID)
    );
}

// ── render/pdc.rs: the delay line, through the engine ───────────────────

/// Track 1 silent through a plug-in `delay` late; track 2 playing `audio`
/// with no effect, so the graph delays it `delay` frames to meet track 1:
/// the master's left channel over `frames`, in blocks of `block`, nothing
/// faded in.
fn through_a_line(name: &str, delay: usize, audio: &[f32], block: u32, frames: u64) -> Vec<f32> {
    let id: &'static str = Box::leak(format!("old.late.{delay}").into_boxed_str());
    let host = InProcess::new(vec![late_by(id, delay)]);
    let song = Song::playing(&format!("line-{name}-{delay}"), block, Some(&host));
    song.track(1, "Late", None);
    song.track(2, "Heard", None);
    song.audio(2, 2, 0.0, audio);
    plug_on(&song, 1, 10, id);
    assert_eq!(song.engine().latency().unwrap(), delay as u32);
    song.play_from(0.0);
    song.render_left(frames)
}

/// Old `a_delay_line_delays_by_its_length_across_blocks`: a line of 6 in
/// blocks of 4: an impulse comes out on frame 6, the second block's third
/// frame, once.
#[test]
fn a_delay_line_delays_by_its_length_across_blocks() {
    let mut impulse = vec![0.0; 16];
    impulse[0] = 1.0;
    let heard = through_a_line("across", 6, &impulse, 4, 16);
    assert!(heard[..6].iter().all(|s| *s == 0.0));
    assert_eq!(hits(&heard), vec![(6, 1.0)]);
}

/// Old `a_delay_line_is_a_delay_whatever_its_length_against_the_block`:
/// lines of 1, 3, 4, 5, 64 and 100 frames in blocks of 4, a ramp through
/// each: every frame is the ramp's `delay` frames earlier.
#[test]
fn a_delay_line_is_a_delay_whatever_its_length_against_the_block() {
    let ramp: Vec<f32> = (1..=48).map(|i| i as f32 / 64.0).collect();
    for delay in [1, 3, 4, 5, 64, 100] {
        let heard = through_a_line("ramp", delay, &ramp, 4, 48 + delay as u64);
        for (f, h) in heard.iter().enumerate() {
            let want = f.checked_sub(delay).and_then(|s| ramp.get(s)).copied().unwrap_or(0.0);
            assert_eq!(*h, want, "delay {delay}, frame {f}");
        }
    }
}

/// Old `a_line_with_nothing_in_it_goes_cold`: a line of 3 that was sent 4
/// frames of 0.5 holds nothing once silence has run through it: what comes
/// out after is exact silence.
#[test]
fn a_line_with_nothing_in_it_goes_cold() {
    let heard = through_a_line("cold", 3, &[0.5; 4], 4, 64);
    assert_eq!(hits(&heard), (3..7).map(|f| (f, 0.5)).collect::<Vec<_>>());
    assert!(heard[7..].iter().all(|s| *s == 0.0), "nothing left in the line");
}

/// Run the playback graph block by block on the test clock. The export
/// service builds its own offline graph and takes the reported delay off
/// the file. The two slopes start between block boundaries.
#[test]
fn a_ride_after_a_long_delay_matches_the_print_on_every_sample() {
    use automation::{AutomationAction as A, Envelope, EnvelopeId, Mode, ModeOwner, Target};
    const DELAY: usize = 4097;
    const FRAMES: usize = 24_000;
    let host = InProcess::new(vec![late_by("ride.delay", DELAY)]);
    let song = Song::playing("pdc-ride", BLOCK, Some(&host));
    song.track(KICK, "Ride", None);
    song.audio(KICK, 1, 0., &vec![0.5; FRAMES]);
    plug_on(&song, KICK, 10, "ride.delay");
    let seconds = |frame: usize| frame as f64 / f64::from(old_support::RATE);
    let envelope = Envelope {
        points: [(0, 1.), (5201, 1.), (6249, 0.25), (13541, 0.25), (14677, 1.)]
            .into_iter()
            .map(|(at, gain)| curve::Point::new(seconds(at), gain))
            .collect(),
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(KICK)))
    };
    song.act(ProjectAction::Automation(A::AddEnvelope {
        envelope: envelope.clone(),
    }));
    song.act(ProjectAction::Automation(A::SetTrackMode {
        owner: ModeOwner::Track(TrackId(KICK)),
        mode: Mode::Read,
    }));
    let playback = render(&song, (FRAMES + DELAY).div_ceil(BLOCK as usize) as u64);
    assert_eq!(song.engine().latency().unwrap(), DELAY as u32);
    let print = render_service(&song, render::Source::Master).remove(0);
    assert!(print.len() >= FRAMES);
    for (frame, &sample) in print.iter().take(FRAMES - 512).enumerate().skip(512) {
        let expected = 0.5 * envelope.value_at(seconds(frame)).unwrap() as f32;
        let heard = playback[frame + DELAY];
        assert!(
            (heard - expected).abs() < 1e-6,
            "playback at {frame}: {heard} instead of {expected}"
        );
        assert!((sample - expected).abs() < 1e-6, "print at {frame}: {sample} instead of {expected}");
    }
}

/// The wrap is emitted after more than 64 device blocks and before the
/// first position has left the delay line. Extrapolating the last position
/// would play on past the wrap if any of those events were dropped.
#[test]
fn a_long_compensation_line_keeps_a_loop_wrap_at_small_device_blocks() {
    const DELAY: usize = 4132;
    let host = InProcess::new(vec![late_by(LATE_ID, DELAY), clock(CLOCK_DRUMS)]);
    let song = clicks("clock-wrap", &host, 32);
    plug_on(&song, KICK, 10, LATE_ID);
    plug_on(&song, DRUMS, 11, CLOCK_DRUMS);
    song.transport(transport::TransportAction::SetLoopRange {
        start: 0.,
        end: 3000. / 48000.,
    });
    song.transport(transport::TransportAction::SetLooping { on: true });
    song.play_from(0.);
    song.render(7680);
    assert_eq!(song.engine().timeline_drops(), 0);
    assert_eq!(host.probes(CLOCK_DRUMS), vec![7680 - 32 - DELAY as i64 - 3000]);
}

#[test]
fn a_touch_after_a_delayed_loop_wrap_uses_the_frame_being_heard() {
    use automation::{AutomationAction, Mode, ModeOwner};
    use automation_writing::WritingAction;
    const DELAY: usize = 4097;
    let host = InProcess::new(vec![late_by(LATE_ID, DELAY)]);
    let song = Song::playing("touch-wrap", BLOCK, Some(&host));
    song.track(KICK, "Ride", None);
    song.audio(KICK, 1, 0., &vec![0.5; 24000]);
    plug_on(&song, KICK, 10, LATE_ID);
    song.act(ProjectAction::Automation(AutomationAction::SetTrackMode {
        owner: ModeOwner::Track(TrackId(KICK)),
        mode: Mode::Touch,
    }));
    song.transport(transport::TransportAction::SetLoopRange {
        start: 0.,
        end: 8192. / 48000.,
    });
    song.transport(transport::TransportAction::SetLooping { on: true });
    song.play_from(0.);
    song.render(14336);
    let engine = song.engine();
    assert_eq!(engine.latency().unwrap(), DELAY as u32);
    let run = |action| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::AutomationWriting(action),
            })
            .unwrap()
    };
    let address = parameters::Address::new(
        parameters::Holder::Track(KICK),
        parameters::ParameterId::from(parameters::strip::VOLUME),
    );
    let touch = serde_json::from_value(
        run(WritingAction::BeginTouch {
            address: address.clone(),
            at: None,
        })
        .unwrap(),
    )
    .unwrap();
    run(WritingAction::TouchValue {
        touch,
        value: 0.25,
        at: None,
    });
    song.render(512);
    run(WritingAction::EndTouch { touch, at: None });
    let state = engine.project.state();
    let points = &state.automation.on(&address).unwrap().points;
    let start = points.iter().find(|p| p.value == 0.25).unwrap();
    assert_eq!((start.at * 48000.).round() as usize, 14336 - DELAY - 8192);
}
