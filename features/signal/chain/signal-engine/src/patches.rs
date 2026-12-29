//! A Signal block's patches ([`signal::Patches`]): every patch built and
//! prepared when the block is made, one playing, the instrument's input
//! through it. The block is the track's Signal fx like any other; its
//! patches are what makes it a live rig (Signal Live's profile).
//!
//! Each patch is its chain's lanes of blocks made by the assembly's
//! registry, as a track's chain makes them ([`MakeBlock`]: the engine's
//! own effects, the sound a chain on a track has), run in order by hand
//! ([`processor::Rig`]), their buffers made here, on the control side. A
//! chain of one lane runs in place; several run side by side, routed by
//! each lane's `to` and `sends` and summed at the output at their gains
//! (two amps in parallel), each waiting for the latest where they meet
//! ([`crate::align`]). A send by a block's port isn't run here.
//!
//! **In time with the tracks beside it** ([`PatchesControl::line_up`]): a
//! part recorded through the rig waits, whichever patch plays, as long as
//! for the patch that holds its sound back the most, its blocks switched
//! off counted, and says so as its [`Processor::latency`]. So a switch, of a
//! patch or of a block, moves nothing in time. Somebody playing live is
//! never made to wait: without it (as it is built), a patch is as late as
//! its own blocks that are switched on, and declares nothing.
//! A block whose latency is another now takes it once the graph waits that
//! long ([`Processor::compensate`]).
//!
//! **A switch** ([`PatchesControl::play`], or the block's
//! [`signal::PATCH`] value) fades the input out of the patch that was
//! playing and into the new one over [`signal::FADE_MS`] (equal power, old
//! Signal's), and the one left keeps running on silence for up to
//! [`signal::TAIL_SECONDS`], so its delay and reverb ring on across the
//! switch ([`crate::ringing`]). Switched again meanwhile, up to [`TAILS`] of
//! them ring on; past that the quietest fades out. A block bypassed does the
//! same inside its patch: the sound goes past it over the fade, and what was
//! in it rings out. Nothing is built, allocated or locked on the audio
//! thread: a switch is an atomic.
//!
//! **An instrument** in a layer is a block that hears MIDI and takes no
//! sound: whichever the registry makes, a synth, a sampler, a kit. It plays
//! its layer's notes into the sound that passes it, so two of them in a
//! layer are both heard and what follows works on them together. A switch
//! strikes nothing again: a key held goes on in the patch it was struck in,
//! until it's let go. Switched off, it lets go of its keys and rings out.
//!
//! **Its blocks' values** go to each block's own controller from the
//! control side ([`PatchesControl::set`]), every value of the block at once
//! (as a slot sends them); bypass is an atomic the audio thread reads.
//! **The tempo** ([`PatchesControl::follow_tempo`]) goes to every block that
//! takes a timeline, as a transport that always plays: a synced tremolo
//! turns with the song, not at a stand.
//! Moved here from Signal Live's rig (`signal-live`, then `studio-engine`).

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{
            AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    time::{Duration, Instant},
};

use audio::{Audio, AudioBuffer};
use midi::{Midi, MidiEvent};
use processor::{Direction, Event as _, Events, Format, Inputs, Kind, Outputs, Port, Processor};
use signal::{Chain, ChainAction, HEARD_FRAMES, Notes, Patches, PatchesError};
use signal_dsp::layer_notes::LayerNotes;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

use crate::align::{LONGEST, Wait};
use crate::ringing::{Lengths, Ringing, equal_power};

/// How many patches left ring on at once: each costs what a patch playing
/// does.
pub const TAILS: usize = 2;
/// Room for the patches rebuilt while they sounded, ringing out: those in
/// [`TAILS`], and those fading as they're over it.
const RETIRED: usize = 16;
/// Room for changes on their way to the audio thread: a split dragged
/// changes a layer's every block, many times a second.
const CHANGES: usize = 256;

/// The rig's MIDI goes to every block that listens (a pitch corrector's notes).
const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

/// A block's values by key (`signal::Block::params`).
pub type Values = BTreeMap<String, f64>;

/// One block, made by the assembly: its processor, what sets its values
/// (all of them at once), and what frees on the control side what its
/// audio side has finished with.
pub struct MadeBlock {
    pub processor: Box<dyn Processor>,
    pub parameters: Setter,
    /// The most latency it can have, when its values change it: 0 for one
    /// whose latency is always its processor's.
    pub most_latency: u32,
    pub collect: Box<dyn Fn() + Send + Sync>,
    /// For one that follows its state while it plays.
    pub state: Option<TakeState>,
}

/// Gives a block its new state (`signal::Block::state`) while it plays. The
/// newest taken wins, also over one still loading. `true`: taken, loaded or
/// not. `false`: it can't be followed, nothing has changed, and the block is
/// made again.
pub type TakeState = Box<dyn Fn(Option<&str>) -> bool + Send + Sync>;

/// Which patches have what they play from loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loads {
    /// Every one: a switch may come at any frame.
    All,
    /// The one playing, those left last (they ring on) and the ones beside
    /// it in the rig's order. Another is silent until it's loaded.
    Near,
}

/// How the assembly makes a block for a patch (its registry), or why not.
pub type MakeBlock = Arc<dyn Fn(&signal::Block, Making) -> Result<MadeBlock, String> + Send + Sync>;

/// What the patches' blocks are made for.
#[derive(Clone, Copy, Debug)]
pub struct Making {
    pub rate: SampleRate,
    pub max_frames: u32,
    /// Its patch isn't about to be played: a block that takes its state
    /// needn't load it. It's given it before it is ([`Loads::Near`]).
    pub far: bool,
}

/// The MIDI of the engine's block, of which a part is played: the part's
/// first frame in it.
#[derive(Clone, Copy)]
struct Told<'a> {
    midi: &'a [MidiEvent],
    /// The keys down when the block began.
    down: &'a Keys,
    at: u32,
    /// The tempo followed, bpm, when there's one.
    tempo: Option<f64>,
}

/// Says a turn is over, though what was built in it panicked.
struct Done<'a>(&'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(false, Release);
    }
}

/// The keys down, a bit a pitch, by channel, and where the channel's pedal
/// and wheels were left, where they've been touched.
#[derive(Clone, Copy, Default)]
struct Keys {
    down: [u128; 16],
    /// Heard from: a bit a channel.
    used: u16,
    pedal: [Option<u8>; 16],
    mod_wheel: [Option<u8>; 16],
    pitch_wheel: [Option<[u8; 2]>; 16],
}

/// The most keys down a stage that missed them is told of.
const KEYS_TOLD: usize = 16;

impl Keys {
    fn hear(&mut self, event: &MidiEvent) {
        let [status, key, velocity] = event.bytes;
        if !(0x80..0xf0).contains(&status) {
            return;
        }
        let channel = usize::from(status & 0x0f);
        self.used |= 1 << channel;
        let keys = &mut self.down[channel];
        let bit = 1u128 << (key & 0x7f);
        match status & 0xf0 {
            0x90 if velocity > 0 => *keys |= bit,
            0x80 | 0x90 => *keys &= !bit,
            0xb0 if key == 120 || key >= 123 => *keys = 0,
            0xb0 if key == 1 => self.mod_wheel[channel] = Some(velocity),
            0xb0 if key == 64 => self.pedal[channel] = Some(velocity),
            0xb0 if key == 121 => {
                self.mod_wheel[channel] = Some(0);
                self.pedal[channel] = Some(0);
                self.pitch_wheel[channel] = Some([0, 64]);
            }
            0xe0 => self.pitch_wheel[channel] = Some([key, velocity]),
            _ => {}
        }
    }

    /// For a stage that missed some: on every channel heard from, the notes
    /// it has let go of, and the pedal and the wheels as they are.
    fn caught_up(self) -> impl Iterator<Item = MidiEvent> {
        (0u8..16)
            .filter(move |channel| self.used & (1 << channel) != 0)
            .flat_map(move |channel| {
                let at = usize::from(channel);
                let control = move |number, value| [0xb0 | channel, number, value];
                [
                    Some(control(123, 0)),
                    self.pedal[at].map(|value| control(64, value)),
                    self.mod_wheel[at].map(|value| control(1, value)),
                    self.pitch_wheel[at].map(|[low, high]| [0xe0 | channel, low, high]),
                ]
                .into_iter()
                .flatten()
                .map(|bytes| MidiEvent { offset: 0, bytes })
            })
    }

    /// On every channel heard from, every key and the pedal let go.
    fn let_go(self) -> impl Iterator<Item = MidiEvent> {
        let used = (0u8..16).filter(move |channel| self.used & (1 << channel) != 0);
        used.flat_map(|channel| [[0xb0 | channel, 123, 0], [0xb0 | channel, 64, 0]])
            .map(|bytes| MidiEvent { offset: 0, bytes })
    }

    /// Each as a note-on at frame 0.
    fn events(self) -> impl Iterator<Item = MidiEvent> {
        (0u8..16).zip(self.down).flat_map(|(channel, keys)| {
            (0u8..128).filter(move |key| keys & (1u128 << key) != 0).map(move |key| MidiEvent {
                offset: 0,
                bytes: [0x90 | channel, key, 100],
            })
        })
    }
}

/// A change on its way to the audio thread, and what it replaced on its way
/// back.
enum Change {
    /// The patch, built again.
    Patch(Box<Patch>),
    /// The notes of layer `layer`, for its block `block`.
    Notes { layer: usize, block: usize, notes: Box<Notes> },
}

/// One block of a patch, ready to run.
struct Stage {
    processor: Box<dyn Processor>,
    buffers: processor::Rig,
    /// Its first audio input, among its inputs. None: an instrument, which
    /// plays its layer's notes into the sound that passes it.
    input: Option<usize>,
    /// Its first audio output, among its outputs.
    output: usize,
    /// Its MIDI input, among its inputs, when it has one.
    midi: Option<usize>,
    /// Which of the rig's notes reach it: its layer's.
    notes: LayerNotes,
    /// Its MIDI input holds what it must hear of its layer's notes changed
    /// since it last ran.
    told_of_change: bool,
    /// Its timeline input, among its inputs, when it has one.
    timeline: Option<usize>,
    /// The tempo it's told while none is followed. Only what stands still
    /// without one has it: a delay plays the time it's set to instead.
    unled: Option<f64>,
    /// The engine's frame it has heard MIDI up to.
    heard_to: u64,
    /// A key went down that it wasn't told of: it was the left patch's.
    missed: bool,
    /// It was switched on in the block before.
    was_on: bool,
    bypass: Arc<AtomicBool>,
    /// The latency its values ask for, and the one it plays with.
    asked: Arc<AtomicU32>,
    holds: usize,
    /// Its values change its latency: it's told which to play with.
    told: bool,
    /// It takes its state while it plays, or is given a turn to
    /// ([`PatchesProcessor::give_a_turn`]).
    takes_state: bool,
    /// What goes past it, as late as what goes through it.
    past: Wait,
    /// The sound going through it or past it, and what it rings on with.
    ring: Ringing,
    running: bool,
}

impl Stage {
    const fn is_instrument(&self) -> bool {
        self.input.is_none()
    }

    /// Whether it must be told what it missed: it wasn't run for a while, or
    /// keys went down that weren't its. An instrument has heard those let
    /// go of all along, and goes on with what it holds; only one switched
    /// off was told to let go.
    const fn is_behind(&self, block: &Block, on: bool, run: &Run<'_>) -> bool {
        let missed = if self.is_instrument() {
            on && !self.was_on
        } else {
            self.missed && !run.left
        };
        block.start != self.heard_to || missed
    }

    /// Run on silence, unheard: it takes what it was given. Real-time safe.
    fn take_a_turn(&mut self, block: &Block) {
        let told = std::mem::take(&mut self.told_of_change);
        if let Some(heard) = self.midi.filter(|_| !told).and_then(|port| self.buffers.input::<Midi>(port)) {
            heard.clear();
        }
        if let Some(timeline) = self.timeline.and_then(|port| self.buffers.input::<Timeline>(port)) {
            timeline.clear();
        }
        if let Some(input) = self.input.and_then(|port| self.buffers.input::<Audio>(port)) {
            input.channels_mut().for_each(|channel| channel.fill(0.0));
        }
        self.buffers.run(self.processor.as_mut(), block);
    }

    /// It plays `notes` from its next block on; those it played are left in
    /// their place. Real-time safe.
    fn change_notes(&mut self, notes: &mut Notes) {
        let Some(heard) = self.midi.and_then(|port| self.buffers.input::<Midi>(port)) else {
            return;
        };
        if !std::mem::replace(&mut self.told_of_change, true) {
            heard.clear();
        }
        self.notes.change(notes, &mut |bytes| {
            heard.push(MidiEvent { offset: 0, bytes });
        });
    }
}

/// A patch's blocks, lane by lane (the chain's layers).
///
/// One lane, a plain chain, runs in place on the patch's input. Several
/// (two amps in parallel, old Signal's "Deluxe + AC30") run in
/// [`Patch::order`]: each lane hears the patch's input if it takes one,
/// plus what other lanes route into it (`to`, `sends`); a lane routed
/// nowhere goes to the output, at its gain. Every buffer is made on the
/// control side; running allocates nothing.
struct Patch {
    lanes: Vec<Lane>,
    /// Each lane after every lane that feeds it.
    order: Vec<usize>,
    /// What the lanes to the output sum into (two lanes or more).
    out: AudioBuffer,
    ring: Ringing,
    /// It is run: playing, or ringing on.
    running: bool,
    /// The tempo while it was last playing.
    tempo: Option<f64>,
    /// It hasn't run since it was last at rest: its blocks start as their
    /// bypasses are, with no fade.
    fresh: bool,
    /// It was stopped with sound left in it, which it would play when it's
    /// next picked: to be built again ([`PatchesControl::freshen`]).
    stale: Arc<AtomicBool>,
    /// How late its sound was behind its input as it last ran, frames.
    late: usize,
    /// Its sound waiting for the slowest patch of the rig.
    waits: Wait,
}

/// Where a lane's sound goes, and when it's there.
#[derive(Clone)]
struct Route {
    mute: bool,
    /// The lane it feeds, by place, instead of the output.
    to: Option<usize>,
    /// The lanes it sends to, by place, and whether before its blocks.
    sends: Vec<(usize, bool)>,
    /// How many frames its blocks hold the sound back.
    holds: usize,
    /// How late the sound is as it goes into its blocks, and as it comes
    /// out of them, frames after the instrument.
    starts: usize,
    ends: usize,
}

/// How late each lane's sound is, `order` having each after those that feed
/// it: a lane starts with the latest that feeds it. How late the output is.
/// Real-time safe.
fn line_up<L>(lanes: &mut [L], order: &[usize], route: impl Fn(&mut L) -> &mut Route) -> usize {
    lanes.iter_mut().for_each(|lane| route(lane).starts = 0);
    let mut latest = 0;
    for &i in order {
        let from = route(&mut lanes[i]);
        if from.mute {
            continue;
        }
        from.ends = from.starts + from.holds;
        let (starts, ends, to) = (from.starts, from.ends, from.to);
        for s in 0..from.sends.len() {
            let (to, pre) = route(&mut lanes[i]).sends[s];
            let to = route(&mut lanes[to]);
            to.starts = to.starts.max(if pre { starts } else { ends });
        }
        match to {
            Some(to) => {
                let to = route(&mut lanes[to]);
                to.starts = to.starts.max(ends);
            }
            None => latest = latest.max(ends),
        }
    }
    latest
}

/// One lane of a patch: its blocks, where its sound comes from and goes.
struct Lane {
    stages: Vec<Stage>,
    /// It hears the patch's input (a layer with input channels).
    takes_input: bool,
    gain: f32,
    route: Route,
    /// Copies into other lanes, as `route` has them.
    sends: Vec<SendTo>,
    /// The instrument waiting for the lanes that feed it, and it for the
    /// lanes it's summed with.
    instrument: Wait,
    summed: Wait,
    /// What runs through it.
    work: AudioBuffer,
    /// What other lanes routed into it this block.
    fed: AudioBuffer,
}

/// A copy of a lane's sound into another lane.
struct SendTo {
    to: usize,
    gain: f32,
    /// Taken before its blocks.
    pre: bool,
    wait: Wait,
}

/// What a patch sounds through: the instrument as it goes into the chain,
/// room to work in, and where the patches are summed.
struct Through<'a> {
    lengths: &'a Lengths,
    /// Lined up with the tracks beside the rig: how late all of it is.
    lined_up: Option<usize>,
    instrument: &'a AudioBuffer,
    work: &'a mut AudioBuffer,
    out: &'a mut AudioBuffer,
}

/// How the patch being run is.
#[derive(Clone, Copy)]
struct Run<'a> {
    lengths: &'a Lengths,
    lined_up: Option<usize>,
    fresh: bool,
    /// It was left, and rings on: a note played now is the next patch's.
    left: bool,
}

/// `event` into a block's MIDI `heard`, as `notes` play it.
fn hear(notes: &mut LayerNotes, event: MidiEvent, heard: &mut Events<MidiEvent>) {
    let offset = event.offset;
    notes.hear(event.bytes, &mut |bytes| {
        heard.push(MidiEvent { offset, bytes });
    });
}

/// `work` through every block of `stages` not bypassed (and what the
/// bypassed ones still ring with). Real-time safe.
fn run_stages(stages: &mut [Stage], block: &Block, told: Told<'_>, run: Run<'_>, work: &mut AudioBuffer) {
    let frames = block.frames as usize;
    let lengths = run.lengths;
    for stage in stages {
        let on = !stage.bypass.load(Relaxed);
        if run.fresh {
            stage.ring = Ringing::new(on, lengths);
            stage.running = on;
            stage.past.clear();
        }
        stage.running |= on;
        // Played live, what goes past it waits for nothing.
        let waits = if run.lined_up.is_some() { stage.holds } else { 0 };
        if !stage.running {
            stage.past.hold(waits, work, frames);
            continue;
        }
        let steady = stage.ring.steady(on, lengths);
        let (instrument, behind) = (stage.is_instrument(), stage.is_behind(block, on, &run));
        let switched_off = std::mem::replace(&mut stage.was_on, on) && !on;
        if let Some(heard) = stage.midi.and_then(|port| stage.buffers.input::<Midi>(port)) {
            if !std::mem::take(&mut stage.told_of_change) {
                heard.clear();
            }
            // Bypassed or in another patch, it missed notes ending.
            if behind {
                stage.missed = false;
                let mut down = *told.down;
                for event in told.midi.iter().filter(|event| event.offset < told.at) {
                    down.hear(event);
                }
                for event in down.caught_up() {
                    hear(&mut stage.notes, event, heard);
                }
                // And keys going down: a chord held over the switch steers
                // this one's pitch too. An instrument would strike it again.
                if !run.left && !instrument {
                    for event in down.events().take(KEYS_TOLD) {
                        hear(&mut stage.notes, event, heard);
                    }
                }
            }
            // Switched off, an instrument lets go of its keys and rings on.
            if instrument && switched_off {
                for event in told.down.let_go() {
                    heard.push(event);
                }
            }
            stage.heard_to = block.start + u64::from(block.frames);
            let part = told.at..told.at + block.frames;
            let deaf = run.left || (instrument && !on);
            let not_its = |event: &MidiEvent| deaf && event.bytes[0] & 0xf0 == 0x90 && event.bytes[2] > 0;
            for event in told.midi.iter().filter(|event| part.contains(&event.offset)) {
                if not_its(event) {
                    stage.missed = true;
                } else {
                    hear(&mut stage.notes, event.at(event.offset - told.at), heard);
                }
            }
        }
        if let Some(timeline) = stage.timeline.and_then(|port| stage.buffers.input::<Timeline>(port)) {
            timeline.clear();
            if let Some(bpm) = told.tempo.or(stage.unled) {
                timeline.push(TimelineEvent {
                    position: Samples(i64::try_from(block.start).unwrap_or(0)),
                    playing: true,
                    bpm,
                    ..TimelineEvent::default()
                });
            }
        }
        if let Some(input) = stage.input.and_then(|port| stage.buffers.input::<Audio>(port)) {
            for (n, to) in input.channels_mut().enumerate() {
                let from = work.channel(n.min(work.channels().saturating_sub(1)));
                to[..frames].copy_from_slice(&from[..frames]);
                if !steady {
                    let mut ring = stage.ring;
                    to[..frames].iter_mut().for_each(|sample| *sample *= ring.next_in(on, lengths));
                }
            }
        }
        stage.buffers.run(stage.processor.as_mut(), block);
        let Some(output) = stage.buffers.output::<Audio>(stage.output) else {
            continue;
        };
        let last = output.channels().saturating_sub(1);
        if steady && !instrument && stage.past.is_silent() {
            for (n, to) in work.channels_mut().enumerate() {
                to[..frames].copy_from_slice(&output.channel(n.min(last))[..frames]);
            }
            continue;
        }
        // What didn't go in goes past: all of it past an instrument.
        if !instrument {
            for channel in work.channels_mut() {
                let mut ring = stage.ring;
                for sample in &mut channel[..frames] {
                    *sample *= 1.0 - ring.next_in(on, lengths);
                }
            }
        }
        stage.past.hold(waits, work, frames);
        let mut loudest = 0.0f32;
        for (n, to) in work.channels_mut().enumerate() {
            let mut ring = stage.ring;
            for (to, from) in to[..frames].iter_mut().zip(&output.channel(n.min(last))[..frames]) {
                *to += from * ring.next_out(on, lengths);
                loudest = loudest.max(from.abs());
            }
        }
        stage.ring.pass(on, block.frames, lengths);
        stage.ring.ran(on, block.frames, loudest, lengths);
        // Silent once its tail is ended, but run on a while: what is left in
        // it must not sound when it's switched on again.
        if !on && (stage.ring.is_quiet(lengths) || stage.ring.is_given_up(lengths)) {
            stage.running = false;
            stage.ring = stage.ring.let_go(lengths);
        }
    }
}

/// Lanes `from` and `to`: `None` when they're the same lane.
fn both(lanes: &mut [Lane], from: usize, to: usize) -> Option<(&mut Lane, &mut Lane)> {
    lanes.get_disjoint_mut([from, to]).ok().map(|[from, to]| (from, to))
}

/// Lane `from`'s sends taken before its blocks (`pre`) or after them, into
/// the lanes they go to, each as late as that lane's sound is.
fn send(lanes: &mut [Lane], from: usize, pre: bool, frames: usize) {
    for s in 0..lanes[from].sends.len() {
        let to = lanes[from].sends[s].to;
        let Some((source, target)) = both(lanes, from, to) else { continue };
        let Lane {
            sends, work, gain, route, ..
        } = source;
        let send = &mut sends[s];
        if send.pre != pre {
            continue;
        }
        let (late, gain) = if pre {
            (route.starts, send.gain)
        } else {
            (route.ends, send.gain * *gain)
        };
        send.wait
            .add(target.route.starts.saturating_sub(late), work, &mut target.fed, gain, frames);
    }
}

/// How many frames `stages` hold the sound back: those switched on, or
/// (`all`) every one, what goes past one switched off waiting as long.
fn latency(stages: &[Stage], all: bool) -> usize {
    let holding = stages.iter().filter(|stage| all || !stage.bypass.load(Relaxed));
    holding.map(|stage| stage.holds).sum()
}

fn silence(buffer: &mut AudioBuffer, frames: usize) {
    for channel in buffer.channels_mut() {
        channel[..frames].fill(0.0);
    }
}

impl Patch {
    /// How late it is with its blocks holding back what `holds` says.
    fn late(&mut self, holds: impl Fn(&[Stage]) -> usize) -> usize {
        for lane in &mut self.lanes {
            lane.route.holds = holds(&lane.stages);
        }
        line_up(&mut self.lanes, &self.order, |lane| &mut lane.route)
    }

    /// Each block plays with the latency its values ask for: lined up, one
    /// that holds back longer only once the whole patch is within what the
    /// graph waits for it. How late the patch is. Real-time safe.
    fn hold_back(&mut self, lined_up: Option<usize>) -> usize {
        let asked = |stage: &Stage| stage.asked.load(Relaxed) as usize;
        let stages = self.lanes.iter().flat_map(|lane| &lane.stages);
        if stages.clone().any(|stage| stage.told && asked(stage) != stage.holds) {
            let fits = lined_up.is_none_or(|within| self.late(|stages| stages.iter().map(asked).sum()) <= within);
            for stage in self.lanes.iter_mut().flat_map(|lane| &mut lane.stages).filter(|stage| stage.told) {
                let asked = asked(stage);
                if asked < stage.holds || (fits && asked != stage.holds) {
                    stage.holds = asked;
                    stage.processor.compensate(asked as u32);
                }
            }
        }
        for stage in self.lanes.iter_mut().flat_map(|lane| &mut lane.stages).filter(|stage| !stage.told) {
            stage.holds = stage.processor.latency() as usize;
        }
        self.late(|stages| latency(stages, lined_up.is_some()))
    }

    /// `work` (the patch's input; its output after) through the patch.
    /// Real-time safe.
    fn run(&mut self, on: bool, block: &Block, told: Told<'_>, through: (&Lengths, Option<usize>), work: &mut AudioBuffer) {
        let (lengths, lined_up) = through;
        let run = Run {
            lengths,
            lined_up,
            fresh: std::mem::take(&mut self.fresh),
            left: !on,
        };
        if run.fresh {
            self.waits.clear();
        }
        self.late = self.hold_back(lined_up);
        self.run_lanes(block, told, run, work);
        let waits = lined_up.map_or(0, |slowest| slowest.saturating_sub(self.late));
        self.waits.hold(waits, work, block.frames as usize);
    }

    /// `work` through the lanes. Real-time safe.
    fn run_lanes(&mut self, block: &Block, told: Told<'_>, run: Run<'_>, work: &mut AudioBuffer) {
        if let [lane] = self.lanes.as_mut_slice() {
            // A keyboard's one layer, which asked for no input.
            if !lane.takes_input && lane.stages.iter().any(Stage::is_instrument) {
                silence(work, block.frames as usize);
            }
            run_stages(&mut lane.stages, block, told, run, work);
            // The patch's level.
            let gain = if lane.route.mute { 0.0 } else { lane.gain };
            if gain != 1.0 {
                let frames = block.frames as usize;
                work.channels_mut()
                    .flat_map(|channel| &mut channel[..frames])
                    .for_each(|sample| *sample *= gain);
            }
            return;
        }
        let frames = block.frames as usize;
        for lane in &mut self.lanes {
            silence(&mut lane.fed, frames);
            if run.fresh {
                lane.instrument.clear();
                lane.summed.clear();
                lane.sends.iter_mut().for_each(|send| send.wait.clear());
            }
        }
        let latest = self.late;
        silence(&mut self.out, frames);
        for at in 0..self.order.len() {
            let i = self.order[at];
            {
                let Lane {
                    work: lane_work,
                    fed,
                    takes_input,
                    route,
                    instrument,
                    ..
                } = &mut self.lanes[i];
                silence(lane_work, frames);
                if *takes_input {
                    instrument.add(route.starts, work, lane_work, 1.0, frames);
                }
                for (n, to) in lane_work.channels_mut().enumerate() {
                    let fed = &fed.channel(n)[..frames];
                    to[..frames].iter_mut().zip(fed).for_each(|(to, fed)| *to += fed);
                }
            }
            if self.lanes[i].route.mute {
                continue;
            }
            send(&mut self.lanes, i, true, frames);
            let lane = &mut self.lanes[i];
            run_stages(&mut lane.stages, block, told, run, &mut lane.work);
            send(&mut self.lanes, i, false, frames);
            match self.lanes[i].route.to {
                Some(to) => {
                    if let Some((lane, target)) = both(&mut self.lanes, i, to) {
                        let wait = target.route.starts.saturating_sub(lane.route.ends);
                        lane.summed.add(wait, &lane.work, &mut target.fed, lane.gain, frames);
                    }
                }
                None => {
                    let lane = &mut self.lanes[i];
                    let wait = latest.saturating_sub(lane.route.ends);
                    lane.summed.add(wait, &lane.work, &mut self.out, lane.gain, frames);
                }
            }
        }
        for (n, to) in work.channels_mut().enumerate() {
            to[..frames].copy_from_slice(&self.out.channel(n.min(1))[..frames]);
        }
    }

    /// Its blocks that take their state and aren't run: it was left and is
    /// silent, or they are switched off.
    fn resting(&mut self) -> impl Iterator<Item = &mut Stage> {
        let at_rest = !self.running;
        let stages = self.lanes.iter_mut().flat_map(|lane| &mut lane.stages);
        stages.filter(move |stage| stage.takes_state && (at_rest || !stage.running))
    }

    /// `through`'s instrument (for `block`) through it, faded in or out as
    /// it is playing (`on`) or left, added into its output from frame
    /// `told.at`. Real-time safe.
    fn sound(&mut self, on: bool, block: &Block, told: Told<'_>, through: &mut Through<'_>) {
        let Through {
            lengths,
            lined_up,
            instrument,
            work,
            out,
        } = through;
        if on && !self.running {
            (self.running, self.fresh) = (true, true);
            self.stale.store(false, Relaxed);
        }
        if !self.running {
            return;
        }
        let (at, frames) = (told.at as usize, block.frames as usize);
        let steady = self.ring.steady(on, lengths);
        for (n, to) in work.channels_mut().enumerate() {
            to[..frames].copy_from_slice(&instrument.channel(n)[..frames]);
            if !steady {
                let mut ring = self.ring;
                to[..frames]
                    .iter_mut()
                    .for_each(|sample| *sample *= equal_power(ring.next_in(on, lengths)));
            }
        }
        // One left rings on at the tempo it was played at.
        if on {
            self.tempo = told.tempo;
        }
        let told = Told { tempo: self.tempo, ..told };
        self.run(on, block, told, (lengths, *lined_up), work);
        let (mut loudest, mut ran_away) = (0.0f32, false);
        for (n, to) in out.channels_mut().enumerate() {
            let mut ring = self.ring;
            for (to, from) in to[at..at + frames].iter_mut().zip(&work.channel(n.min(1))[..frames]) {
                let level = if steady { 1.0 } else { ring.next_out(on, lengths) };
                if from.is_finite() {
                    *to += from * level;
                    loudest = loudest.max(from.abs());
                } else {
                    ran_away = true;
                }
            }
        }
        self.ring.pass(on, block.frames, lengths);
        self.ring.ran(on, block.frames, loudest, lengths);
        if on && ran_away {
            // What a block holds is no sound any more, and stays so (a
            // follower fed it): silent till it's built again.
            self.stale.store(true, Relaxed);
        }
        let quiet = self.ring.is_quiet(lengths);
        if !on && (ran_away || quiet || self.ring.is_ended()) {
            // A block given up on in it (a loop that never ends) still
            // holds that, however quiet the patch is.
            let mut stages = self.lanes.iter().flat_map(|lane| &lane.stages);
            let given_up = stages.any(|stage| stage.ring.is_ended() && stage.ring.holds_sound());
            self.stale
                .store(ran_away || given_up || (!quiet && self.ring.holds_sound()), Relaxed);
            self.rest(lengths);
        }
    }

    /// Not run any more, until it's picked.
    fn rest(&mut self, lengths: &Lengths) {
        self.running = false;
        self.ring = Ringing::new(false, lengths);
    }

    /// It rings on, and isn't being ended to make room.
    fn rings(&self) -> bool {
        self.running && !self.ring.is_dropped()
    }
}

/// The order a chain's lanes run in: each after every lane that feeds it
/// (`to`, `sends`). A loop can't run: the lanes in it are put last, in
/// their own order, their routing dropped (to the output).
fn run_order(lanes: &mut [Lane]) -> Vec<usize> {
    let n = lanes.len();
    let mut order = Vec::with_capacity(n);
    let mut done = vec![false; n];
    loop {
        let mut progressed = false;
        for i in 0..n {
            if done[i] {
                continue;
            }
            let fed_by_waiting =
                (0..n).any(|j| !done[j] && j != i && (lanes[j].route.to == Some(i) || lanes[j].sends.iter().any(|send| send.to == i)));
            if !fed_by_waiting {
                done[i] = true;
                order.push(i);
                progressed = true;
            }
        }
        if order.len() == n {
            return order;
        }
        if !progressed {
            for i in (0..n).filter(|i| !done[*i]) {
                lanes[i].route.to = None;
                lanes[i].route.sends.clear();
                lanes[i].sends.clear();
            }
        }
    }
}

/// What the screen and the switches reach while the rig plays: the
/// controller of [`PatchesProcessor`].
pub struct PatchesControl {
    /// The patch asked to play, by its place in [`PatchesControl::patches`].
    wanted: Arc<AtomicUsize>,
    /// What the control side knows of each patch, in the rig's order.
    tables: Mutex<Vec<Built>>,
    /// What changed in a patch, on its way to the audio thread, in order;
    /// what it replaces comes back on `returns`, freed here.
    swaps: Mutex<rtrb::Producer<(usize, Change)>>,
    returns: Mutex<rtrb::Consumer<Change>>,
    making: Making,
    make: MakeBlock,
    loads: Loads,
    /// The patches that played before the one playing, the last one first.
    before: [AtomicUsize; TAILS],
    /// The output's peak since it was last read, as `f32` bits.
    peak: Arc<AtomicU32>,
    /// How late the patch playing is, frames.
    late: Arc<AtomicU32>,
    /// In time with the tracks beside it ([`Self::line_up`]).
    lined_up: Arc<AtomicBool>,
    /// Blocks the rig processed.
    blocks: Arc<AtomicU64>,
    /// The instrument muted into the chain (the tuner's), tails ringing on.
    muted: Arc<AtomicBool>,
    /// The tempo followed, bpm, as `f64` bits: 0 while there's none.
    tempo: Arc<AtomicU64>,
    /// The panics asked for, and those whose patches are built again.
    panics: Arc<Panics>,
    /// What the instrument plays (its first channel, before the mute), and
    /// the latest [`HEARD_FRAMES`] frames of it read out.
    heard: Mutex<(rtrb::Consumer<f32>, Vec<f32>)>,
    /// When patches were last built again ([`Self::freshen`]), and whether
    /// they are now: one that breaks each time isn't built without end.
    freshened: Mutex<Option<Instant>>,
    freshening: AtomicBool,
}

/// The least time from one [`PatchesControl::freshen`] to the next.
const FRESHEN_EVERY: Duration = Duration::from_secs(3);

impl PatchesControl {
    /// Follow a song (or a tapped tempo) at `bpm`: every synced block of
    /// every patch, from the next block on. One that makes no sense is
    /// ignored.
    pub fn follow_tempo(&self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.tempo.store(bpm.to_bits(), Relaxed);
        }
    }

    /// The patches, as `stack/patch` ids, in the rig's order.
    pub fn patches(&self) -> Vec<String> {
        self.tables().iter().map(|built| built.id.clone()).collect()
    }

    /// Play patch `id` (`stack/patch`), with the fade. False: no such patch.
    pub fn play(&self, id: &str) -> bool {
        let at = self.tables().iter().position(|built| built.id == id);
        at.is_some_and(|at| self.play_at(at))
    }

    /// Play the patch at place `at` (a [`signal::PATCH`] value's pick),
    /// with the fade. False: there's no patch there.
    pub fn play_at(&self, at: usize) -> bool {
        let mut tables = self.tables();
        if at >= tables.len() {
            return false;
        }
        let mut left = self.wanted.swap(at, Relaxed);
        if left != at {
            for before in &self.before {
                left = before.swap(left, Relaxed);
            }
        }
        if self.loads == Loads::Near {
            let before = self.before.each_ref().map(|before| before.load(Relaxed));
            for (place, built) in tables.iter_mut().enumerate() {
                built.come_near(is_near(place, at, before));
            }
        }
        true
    }

    /// The patch playing (or fading in).
    pub fn playing(&self) -> String {
        self.tables()
            .get(self.wanted.load(Relaxed))
            .map(|built| built.id.clone())
            .unwrap_or_default()
    }

    /// Set `parameter` of block `block` of patch `patch` to `value` (plain,
    /// as the block's contract has it). False: no such block.
    pub fn set(&self, patch: &str, block: &str, parameter: &str, value: f64) -> bool {
        let mut tables = self.tables();
        let Some((p, b)) = place(&tables, patch, block) else { return false };
        let built = &mut tables[p];
        let (block_values, send) = &mut built.values[b];
        block_values.insert(parameter.to_owned(), value);
        if let Some(latency) = send(block_values) {
            built.asked[b].1.store(latency, Relaxed);
        }
        if let Some(kept) = blocks_of(&mut built.chain).nth(b) {
            kept.params.clone_from(block_values);
        }
        (built.collect)();
        true
    }

    /// Bypass block `block` of patch `patch`, or put it back.
    pub fn bypass(&self, patch: &str, block: &str, bypass: bool) -> bool {
        let mut tables = self.tables();
        let Some((p, b)) = place(&tables, patch, block) else { return false };
        tables[p].bypass[b].store(bypass, Relaxed);
        if let Some(kept) = blocks_of(&mut tables[p].chain).nth(b) {
            kept.bypass = bypass;
        }
        true
    }

    /// Which notes layer `layer` of patch `patch` plays, from the next block
    /// on, with nothing built and nothing cut: a held key goes on until it's
    /// released, and the layer's pedals are where the player has them, or up
    /// when it no longer follows them.
    ///
    /// # Errors
    ///
    /// No such patch or layer, notes no layer can play, or the audio thread
    /// hasn't taken the last changes yet.
    pub fn set_notes(&self, patch: &str, layer: &str, notes: &Notes) -> Result<(), PatchesError> {
        self.collect_returns();
        let mut tables = self.tables();
        let at = tables
            .iter()
            .position(|built| built.id == patch)
            .ok_or_else(|| PatchesError::NoPatch { id: patch.to_owned() })?;
        let action = ChainAction::SetLayerNotes {
            layer: layer.to_owned(),
            notes: notes.clone(),
        };
        let chain = tables[at].chain.apply(&action).map_err(|why| PatchesError::Refused {
            patch: patch.to_owned(),
            why: Box::new(why),
        })?;
        let place = chain.lanes.iter().position(|lane| lane.name == layer).unwrap_or_default();
        let blocks = chain.lanes[place].blocks.len();
        let mut swaps = self.swaps.lock().unwrap_or_else(PoisonError::into_inner);
        if swaps.slots() < blocks {
            return Err(PatchesError::Busy);
        }
        for block in 0..blocks {
            let change = Change::Notes {
                layer: place,
                block,
                notes: Box::new(notes.clone()),
            };
            swaps.push((at, change)).map_err(|_| PatchesError::Busy)?;
        }
        tables[at].chain = chain;
        Ok(())
    }

    /// Whether block `block` of patch `patch` is bypassed.
    pub fn bypassed(&self, patch: &str, block: &str) -> Option<bool> {
        let tables = self.tables();
        let (p, b) = place(&tables, patch, block)?;
        Some(tables[p].bypass[b].load(Relaxed))
    }

    /// The output's peak since the last read, linear.
    ///
    /// Read as often as a meter is drawn, so it also tends the blocks of the
    /// patch playing, and those that take their state in any patch: what
    /// they're done with is freed, and what they had no room for is sent
    /// again.
    pub fn take_peak(&self) -> f32 {
        let playing = self.wanted.load(Relaxed);
        for (at, built) in self.tables().iter().enumerate() {
            if at == playing || built.takes.iter().any(Option::is_some) {
                (built.collect)();
            }
        }
        f32::from_bits(self.peak.swap(0, Relaxed))
    }

    /// How late the patch playing is behind the instrument, frames: what its
    /// blocks that are switched on hold the sound back by, as of the last
    /// block played (0 before the first, and while it's lined up: the graph
    /// has it in its own latency).
    pub fn latency(&self) -> u32 {
        self.late.load(Relaxed)
    }

    /// The most any of the patches holds its sound back, frames, its blocks
    /// switched off counted: how long the graph is to wait for the rig while
    /// it's lined up.
    pub fn holds_back(&self) -> u32 {
        let mut tables = self.tables();
        let slowest = tables.iter_mut().map(Built::holds_back).max().unwrap_or(0);
        slowest.min(LONGEST - 1) as u32
    }

    /// Keep what plays in time with the tracks beside the rig (`on`: a part
    /// recorded through it), all of it as late as the slowest patch; or play
    /// each patch as soon as it can (somebody playing live).
    pub fn line_up(&self, on: bool) {
        self.lined_up.store(on, Release);
    }

    /// The patches as they are now: their values and bypasses as last set,
    /// and the one playing.
    pub fn now(&self) -> Patches {
        let playing = self.playing();
        let patches = self.tables().iter().map(|built| (built.id.clone(), built.chain.clone())).collect();
        Patches { patches, playing }
    }

    /// Blocks processed so far.
    pub fn blocks(&self) -> u64 {
        self.blocks.load(Relaxed)
    }

    /// Mute the instrument into the chain, or bring it back (with the
    /// fade): the tuner's silence, under which delays and reverbs ring out
    /// (old Signal's `set_input_mute`).
    pub fn mute_input(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
    }

    /// Whether the instrument is muted into the chain.
    pub fn input_muted(&self) -> bool {
        self.muted.load(Relaxed)
    }

    /// The latest [`HEARD_FRAMES`] frames the instrument played (fewer at
    /// first), oldest first, for the tuner to read. Control side.
    pub fn heard(&self) -> Vec<f32> {
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let (ring, window) = &mut *heard;
        let fresh = ring.slots();
        // Full, it holds what was played when it filled, long before now for
        // a tuner just opened: nothing of it is the note sounding.
        let stale = fresh >= ring.buffer().capacity();
        if let Ok(chunk) = ring.read_chunk(fresh) {
            window.extend(chunk);
        }
        if stale {
            window.clear();
        }
        let excess = window.len().saturating_sub(HEARD_FRAMES);
        window.drain(..excess);
        window.clone()
    }

    /// Patch `id` built again as `chain` (blocks added, taken out, moved,
    /// replaced, a capture changed) and swapped in on the audio thread: if
    /// it's playing, with the switch's fade, the old one ringing on. Built
    /// here, on the control side; the patch it replaces is freed here too.
    ///
    /// When all that changed are the states of blocks that take theirs
    /// while they play, nothing is built and nothing is cut.
    ///
    /// # Errors
    ///
    /// No such patch, a block that can't be built, or the audio thread
    /// hasn't taken the last swaps yet.
    pub fn replace_patch(&self, id: &str, chain: &Chain) -> Result<(), PatchesError> {
        if self.hand_over(id, chain) {
            return Ok(());
        }
        self.rebuild(id, chain)
    }

    /// Whether `chain` was patch `id` but for the states of some blocks, and
    /// each of those took its new one.
    fn hand_over(&self, id: &str, chain: &Chain) -> bool {
        let mut tables = self.tables();
        let Some(built) = tables.iter_mut().find(|built| built.id == id) else {
            return false;
        };
        let mut now = built.chain.clone();
        let new = chain.lanes.iter().flat_map(|lane| &lane.blocks);
        let mut changed = Vec::new();
        for (at, (block, new)) in blocks_of(&mut now).zip(new).enumerate() {
            if block.state != new.state {
                block.state.clone_from(&new.state);
                changed.push(at);
            }
        }
        if changed.is_empty() || now != *chain || changed.iter().any(|at| built.takes[*at].is_none()) {
            return false;
        }
        let was = std::mem::replace(&mut built.chain, now);
        // One too far to be loaded has it when it comes near.
        let taken = !built.near || changed.into_iter().all(|at| built.take_state(at, true));
        if !taken {
            built.chain = was;
        }
        taken
    }

    /// Everything sounding cut off now, tails too: the output fades out at
    /// once and stays silent while `patches` (the one playing, and any whose
    /// tail is still in it) are built again with nothing in them, and is
    /// heard again as soon as they are.
    ///
    /// # Errors
    ///
    /// As [`replace_patch`](Self::replace_patch), the first; the others are
    /// built all the same, and the rig is heard again.
    pub fn panic(&self, patches: &[(String, Chain)]) -> Result<(), PatchesError> {
        self.panics.asked.fetch_add(1, Release);
        let built = patches.iter().map(|(id, chain)| self.rebuild(id, chain)).fold(Ok(()), Result::and);
        self.panics.built.fetch_add(1, Release);
        built
    }

    /// The patches stopped with sound left in them (their tail too long, or
    /// one too many), and one a block ran away in, built again as they are, so that picking one later
    /// doesn't play the end of an earlier song. Control side, now and then;
    /// it reads captures, so not on a screen's thread
    /// ([`Self::has_stale`]).
    pub fn freshen(&self) {
        if self.freshening.swap(true, Acquire) {
            return;
        }
        let _done = Done(&self.freshening);
        self.collect_returns();
        let stale: Vec<(String, Chain)> = self
            .tables()
            .iter()
            .filter(|built| built.stale.swap(false, Relaxed))
            .map(|built| (built.id.clone(), built.chain.clone()))
            .collect();
        for (id, chain) in stale {
            let made = build_patch(&id, &chain, self.making_of(&id), &format_of(self.making), &self.make);
            // Edited while it was made: made again from that.
            if made.and_then(|made| self.swap_in(&id, made, Some(&chain))).is_err()
                && let Some(built) = self.tables().iter().find(|built| built.id == id)
            {
                // Tried again next time.
                built.stale.store(true, Relaxed);
            }
        }
        *self.freshened.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }

    fn rebuild(&self, id: &str, chain: &Chain) -> Result<(), PatchesError> {
        self.collect_returns();
        let made = build_patch(id, chain, self.making_of(id), &format_of(self.making), &self.make)?;
        self.swap_in(id, made, None)
    }

    /// What patch `id`'s blocks are made for.
    fn making_of(&self, id: &str) -> Making {
        let far = self.tables().iter().any(|built| built.id == id && !built.near);
        Making { far, ..self.making }
    }

    /// Whether there's something for [`Self::freshen`] to do, now.
    pub fn has_stale(&self) -> bool {
        let last = *self.freshened.lock().unwrap_or_else(PoisonError::into_inner);
        !self.freshening.load(Acquire)
            && last.is_none_or(|last| last.elapsed() >= FRESHEN_EVERY)
            && self.tables().iter().any(|built| built.stale.load(Relaxed))
    }

    /// Patch `id` as `made`, on its way to the audio thread: only while it is
    /// still `was`, when that's said.
    fn swap_in(&self, id: &str, (patch, built): (Patch, Built), was: Option<&Chain>) -> Result<(), PatchesError> {
        let mut tables = self.tables();
        let at = tables
            .iter()
            .position(|built| built.id == id)
            .ok_or_else(|| PatchesError::NoPatch { id: id.to_owned() })?;
        if was.is_some_and(|was| tables[at].chain != *was) {
            return Err(PatchesError::Busy);
        }
        self.swaps
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((at, Change::Patch(Box::new(patch))))
            .map_err(|_| PatchesError::Busy)?;
        let near = tables[at].near;
        tables[at] = built;
        // It came near, or went, while it was built.
        tables[at].come_near(near);
        Ok(())
    }

    /// Free the patches the audio thread handed back.
    fn collect_returns(&self) {
        let mut returns = self.returns.lock().unwrap_or_else(PoisonError::into_inner);
        while returns.pop().is_ok() {}
    }

    fn tables(&self) -> MutexGuard<'_, Vec<Built>> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Panics, counted: the audio side is silent while it has answered fewer
/// than were asked for, and answers those that are built.
#[derive(Default)]
struct Panics {
    asked: AtomicU64,
    built: AtomicU64,
}

/// What sets all of one block's values at once: the latency they ask for,
/// when they change it.
pub type Setter = Box<dyn Fn(&Values) -> Option<u32> + Send + Sync>;

/// What the control side knows of one patch: its id (`stack/patch`), its
/// blocks' ids, each block's values (whole) and where they go, its bypass
/// switches, and what collects its blocks' leftovers.
struct Built {
    id: String,
    blocks: Vec<String>,
    values: Vec<(Values, Setter)>,
    /// Each block's lane, and the latency its values ask for.
    asked: Vec<(usize, Arc<AtomicU32>)>,
    /// Its lanes, and the order they run in.
    routes: Vec<Route>,
    order: Vec<usize>,
    bypass: Vec<Arc<AtomicBool>>,
    collect: Box<dyn Fn() + Send + Sync>,
    /// It as it is now: its values and bypasses as last set.
    chain: Chain,
    stale: Arc<AtomicBool>,
    /// What gives each block its state, for those that take it.
    takes: Vec<Option<TakeState>>,
    /// Those have theirs ([`Loads`]).
    near: bool,
}

impl Built {
    /// Its blocks that take their states given them, or relieved of them.
    fn come_near(&mut self, near: bool) {
        if std::mem::replace(&mut self.near, near) != near {
            for block in 0..self.takes.len() {
                self.take_state(block, near);
            }
        }
    }

    /// Block `block` given its state, or none (`near`), if it takes one.
    fn take_state(&mut self, block: usize, near: bool) -> bool {
        let Some(take) = &self.takes[block] else { return false };
        let state = blocks_of(&mut self.chain).nth(block).and_then(|block| block.state.as_deref());
        let taken = take(state.filter(|_| near));
        let (values, send) = &self.values[block];
        if let Some(latency) = send(values) {
            self.asked[block].1.store(latency, Relaxed);
        }
        taken
    }

    /// How late the patch is with every block holding back what it's asked
    /// for, switched off or not.
    fn holds_back(&mut self) -> usize {
        self.routes.iter_mut().for_each(|route| route.holds = 0);
        for (lane, asked) in &self.asked {
            self.routes[*lane].holds += asked.load(Relaxed) as usize;
        }
        line_up(&mut self.routes, &self.order, |route| route)
    }
}

/// Whether the patch at `place` may sound or is a step away: `playing` does,
/// and those of `before` ring on.
fn is_near(place: usize, playing: usize, before: [usize; TAILS]) -> bool {
    place.abs_diff(playing) <= 1 || before.contains(&place)
}

/// `chain`'s blocks in the order [`Built`] keeps them.
fn blocks_of(chain: &mut Chain) -> impl Iterator<Item = &mut signal::Block> {
    chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut())
}

fn place(tables: &[Built], patch: &str, block: &str) -> Option<(usize, usize)> {
    let p = tables.iter().position(|built| built.id == patch)?;
    let b = tables[p].blocks.iter().position(|id| id == block)?;
    Some((p, b))
}

fn format_of(making: Making) -> Format {
    Format {
        max_frames: making.max_frames,
        channels: 2,
        events: 256,
    }
}

/// Patch `id`'s blocks built for `making`, ready to run, and what the
/// control side keeps of it. A block that can't be built fails it, named.
fn build_patch(id: &str, chain: &Chain, making: Making, format: &Format, make: &MakeBlock) -> Result<(Patch, Built), PatchesError> {
    let mut values = Vec::new();
    let mut asked = Vec::new();
    let mut bypass = Vec::new();
    let mut blocks = Vec::new();
    let mut collects = Vec::new();
    let mut takes = Vec::new();
    let place = |name: &str| chain.lanes.iter().position(|layer| layer.name == name);
    let mut lanes = Vec::with_capacity(chain.lanes.len());
    let met = chain.lanes.len() > 1;
    for (at, layer) in chain.lanes.iter().enumerate() {
        let stages = build_stages(
            id,
            layer,
            making,
            format,
            make,
            (&mut values, &mut bypass, &mut blocks, &mut collects, &mut takes),
        )?;
        asked.extend(stages.iter().map(|stage| (at, stage.asked.clone())));
        // A send by a block's port has no equivalent here: left out.
        let sends: Vec<SendTo> = layer
            .sends
            .iter()
            .filter(|send| send.port.is_none())
            .filter_map(|send| {
                Some(SendTo {
                    to: place(&send.to).filter(|to| *to != at)?,
                    gain: 10f32.powf(send.gain_db / 20.0),
                    pre: send.pre,
                    wait: Wait::new(met),
                })
            })
            .collect();
        lanes.push(Lane {
            stages,
            takes_input: !layer.input.is_empty(),
            gain: 10f32.powf(layer.gain_db / 20.0),
            route: Route {
                mute: layer.mute,
                to: layer.to.as_deref().and_then(place).filter(|to| *to != at),
                sends: sends.iter().map(|send| (send.to, send.pre)).collect(),
                holds: 0,
                starts: 0,
                ends: 0,
            },
            sends,
            instrument: Wait::new(met),
            summed: Wait::new(met),
            work: AudioBuffer::new(2, making.max_frames),
            fed: AudioBuffer::new(2, making.max_frames),
        });
    }
    let order = run_order(&mut lanes);
    let stale = Arc::new(AtomicBool::new(false));
    let built = Built {
        chain: chain.clone(),
        stale: stale.clone(),
        id: id.to_owned(),
        blocks,
        values,
        asked,
        routes: lanes.iter().map(|lane| lane.route.clone()).collect(),
        order: order.clone(),
        bypass,
        collect: Box::new(move || collects.iter().for_each(|collect| collect())),
        takes,
        near: !making.far,
    };
    let out = AudioBuffer::new(2, making.max_frames);
    let patch = Patch {
        lanes,
        order,
        out,
        ring: Ringing::new(false, &Lengths::at(f64::from(making.rate.hz()))),
        running: false,
        tempo: None,
        fresh: true,
        stale,
        late: 0,
        waits: Wait::new(true),
    };
    Ok((patch, built))
}

/// What the control side keeps of each block, as it's built: values and
/// their setter, bypass switches, ids, collectors, what gives it its state.
type Kept<'a> = (
    &'a mut Vec<(Values, Setter)>,
    &'a mut Vec<Arc<AtomicBool>>,
    &'a mut Vec<String>,
    &'a mut Vec<Box<dyn Fn() + Send + Sync>>,
    &'a mut Vec<Option<TakeState>>,
);

/// Layer `layer`'s blocks of patch `id`, built, ready to run.
fn build_stages(
    id: &str,
    layer: &signal::Layer,
    making: Making,
    format: &Format,
    make: &MakeBlock,
    kept: Kept<'_>,
) -> Result<Vec<Stage>, PatchesError> {
    let (values, bypass, blocks, collects, takes) = kept;
    let mut stages = Vec::new();
    let lengths = Lengths::at(f64::from(making.rate.hz()));
    for block in &layer.blocks {
        let MadeBlock {
            mut processor,
            parameters,
            most_latency,
            collect,
            state,
        } = make(block, making).map_err(|why| PatchesError::Unbuilt {
            patch: id.to_owned(),
            block: block.id.clone(),
            why,
        })?;
        let first = |direction, kind| {
            processor
                .ports()
                .iter()
                .filter(|port| port.direction == direction)
                .position(|port| port.kind == kind)
        };
        let sound = Kind::of::<Audio>();
        let input = first(Direction::Input, sound);
        let midi = first(Direction::Input, Kind::of::<Midi>());
        let Some(output) = first(Direction::Output, sound).filter(|_| input.or(midi).is_some()) else {
            return Err(PatchesError::TakesNoSound {
                patch: id.to_owned(),
                block: block.id.clone(),
            });
        };
        let block_values: Values = block.params.clone();
        let asks = parameters(&block_values);
        let off = Arc::new(AtomicBool::new(block.bypass));
        let timeline = first(Direction::Input, Kind::of::<Timeline>());
        let latency = asks.unwrap_or_else(|| processor.latency());
        if most_latency > 0 {
            processor.compensate(latency);
        }
        let asked = Arc::new(AtomicU32::new(latency));
        stages.push(Stage {
            midi,
            notes: LayerNotes::new(layer.notes.clone()),
            told_of_change: false,
            timeline,
            unled: (block.kind == signal::BlockKind::Signal("modulation".into())).then_some(120.0),
            heard_to: 0,
            missed: false,
            was_on: !block.bypass,
            buffers: processor::Rig::new(processor.as_ref(), format),
            processor,
            input,
            output,
            bypass: off.clone(),
            asked,
            holds: latency as usize,
            told: most_latency > 0,
            takes_state: state.is_some(),
            past: Wait::up_to(most_latency.max(latency) as usize),
            ring: Ringing::new(!block.bypass, &lengths),
            running: !block.bypass,
        });
        values.push((block_values, parameters));
        bypass.push(off);
        blocks.push(block.id.clone());
        collects.push(collect);
        takes.push(state);
    }
    Ok(stages)
}

/// Every patch of `patches` built for `making` by `make`: the rig's
/// processor and its control. A block that can't be built fails the rig,
/// naming it.
///
/// # Errors
///
/// No patches, or a block that couldn't be built or neither takes sound nor
/// plays notes.
pub fn build(patches: &Patches, making: Making, make: MakeBlock) -> Result<(Arc<PatchesControl>, PatchesProcessor), PatchesError> {
    build_loading(patches, Loads::All, making, make)
}

/// [`build`], with what `loads` says loaded.
///
/// # Errors
///
/// As [`build`].
pub fn build_loading(
    patches: &Patches,
    loads: Loads,
    making: Making,
    make: MakeBlock,
) -> Result<(Arc<PatchesControl>, PatchesProcessor), PatchesError> {
    let format = format_of(making);
    let mut built = Vec::new();
    let mut tables = Vec::new();
    let first = patches.playing_place();
    for (at, (id, chain)) in patches.patches.iter().enumerate() {
        let far = loads == Loads::Near && !is_near(at, first, [first; TAILS]);
        let (patch, table) = build_patch(id, chain, Making { far, ..making }, &format, &make)?;
        built.push(Box::new(patch));
        tables.push(table);
    }
    if built.is_empty() {
        return Err(PatchesError::NoPatches);
    }
    let lengths = Lengths::at(f64::from(making.rate.hz()));
    if let Some(patch) = built.get_mut(first) {
        // The one it starts on starts at once, with no fade.
        (patch.running, patch.ring) = (true, Ringing::new(true, &lengths));
    }
    let wanted = Arc::new(AtomicUsize::new(first));
    let peak = Arc::new(AtomicU32::new(0));
    let late = Arc::new(AtomicU32::new(0));
    let lined_up = Arc::new(AtomicBool::new(false));
    let blocks = Arc::new(AtomicU64::new(0));
    let muted = Arc::new(AtomicBool::new(false));
    let panics = Arc::new(Panics::default());
    // A second's room: a tuner reading a few times a second keeps up.
    let (taps, ring) = rtrb::RingBuffer::new(making.rate.hz() as usize);
    let (give, swaps) = rtrb::RingBuffer::new(CHANGES);
    let (returns, taken_back) = rtrb::RingBuffer::new(CHANGES + RETIRED);
    let tempo = Arc::new(AtomicU64::new(0));
    let control = Arc::new(PatchesControl {
        freshened: Mutex::default(),
        freshening: AtomicBool::new(false),
        wanted: wanted.clone(),
        tables: Mutex::new(tables),
        swaps: Mutex::new(give),
        returns: Mutex::new(taken_back),
        making,
        make,
        loads,
        before: std::array::from_fn(|_| AtomicUsize::new(first)),
        peak: peak.clone(),
        late: late.clone(),
        lined_up: lined_up.clone(),
        blocks: blocks.clone(),
        muted: muted.clone(),
        tempo: tempo.clone(),
        panics: panics.clone(),
        heard: Mutex::new((ring, Vec::with_capacity(2 * HEARD_FRAMES))),
    });
    let processor = PatchesProcessor {
        waited: control.holds_back(),
        lined_up,
        patches: built,
        playing: first,
        retired: Vec::with_capacity(RETIRED),
        swaps,
        returns,
        lengths,
        wanted,
        peak,
        late,
        blocks,
        tempo,
        transport: 0.0,
        instrument: AudioBuffer::new(2, making.max_frames),
        work: AudioBuffer::new(2, making.max_frames),
        muted,
        level: 1.0,
        panics,
        answered: 0,
        out_level: 1.0,
        down: Keys::default(),
        taps,
        pending: None,
        turns: 0,
    };
    Ok((control, processor))
}

/// The rig on the audio thread.
pub struct PatchesProcessor {
    #[expect(clippy::vec_box, reason = "a patch is swapped in and handed back through the rings as a box")]
    patches: Vec<Box<Patch>>,
    playing: usize,
    /// Patches as they were before they were rebuilt while they sounded,
    /// ringing on (they go back to the control side when they're done).
    #[expect(clippy::vec_box, reason = "handed back through the ring as a box")]
    retired: Vec<Box<Patch>>,
    swaps: rtrb::Consumer<(usize, Change)>,
    returns: rtrb::Producer<Change>,
    lengths: Lengths,
    wanted: Arc<AtomicUsize>,
    peak: Arc<AtomicU32>,
    late: Arc<AtomicU32>,
    lined_up: Arc<AtomicBool>,
    /// How long the graph waits for it, frames, while it's lined up.
    waited: u32,
    blocks: Arc<AtomicU64>,
    tempo: Arc<AtomicU64>,
    /// The transport's tempo, where the rig is on a track: bpm, 0 while unheard.
    transport: f64,
    /// The instrument into the patches, and a patch's sound.
    instrument: AudioBuffer,
    work: AudioBuffer,
    muted: Arc<AtomicBool>,
    /// The instrument's level into the chain now, fading to 0 or 1.
    level: f32,
    panics: Arc<Panics>,
    /// Panics answered: silent until the ones asked for are.
    answered: u64,
    /// The output's level, fading to 0 for a panic and back.
    out_level: f32,
    /// The keys down when the block began.
    down: Keys,
    /// The instrument's first channel, for the tuner (dropped when full).
    taps: rtrb::Producer<f32>,
    /// A switch a `patch` value asked for: at which frame, to which place.
    pending: Option<(u64, usize)>,
    /// How many turns were given ([`Self::give_a_turn`]).
    turns: usize,
}

impl PatchesProcessor {
    /// Whether a patch rebuilt while playing is still ringing out.
    #[must_use]
    pub fn retired_ringing(&self) -> bool {
        !self.retired.is_empty()
    }

    /// Whether a patch of it holds an instrument, one ringing out among
    /// them. Real-time safe.
    #[must_use]
    pub fn has_an_instrument(&self) -> bool {
        self.patches
            .iter()
            .chain(&self.retired)
            .flat_map(|patch| &patch.lanes)
            .flat_map(|lane| &lane.stages)
            .any(Stage::is_instrument)
    }

    /// What a change replaced, handed back to the control side to be freed.
    /// Real-time safe: the ring is emptied at every change; were it
    /// ever full, it is leaked rather than freed on the audio thread.
    fn give_back(&mut self, change: Change) {
        if let Err(rtrb::PushError::Full(change)) = self.returns.push(change) {
            std::mem::forget(change);
        }
    }

    /// A panic asked for: once the output has faded out and the patches are
    /// built again, they're swapped in and what rang is dropped. Whether the
    /// output is still to be silent. Real-time safe.
    fn answer_panic(&mut self) -> bool {
        let asked = self.panics.asked.load(Acquire);
        if asked == self.answered {
            return false;
        }
        if self.out_level > 0.0 || self.panics.built.load(Acquire) < asked {
            return true;
        }
        self.take_swaps();
        while let Some(retired) = self.retired.pop() {
            self.give_back(Change::Patch(retired));
        }
        for (at, patch) in self.patches.iter_mut().enumerate() {
            if at != self.playing && patch.running {
                patch.stale.store(true, Relaxed);
                patch.rest(&self.lengths);
            }
        }
        self.answered = asked;
        false
    }

    /// What changed on the control side, taken in: patches rebuilt, layers'
    /// notes. Real-time safe.
    fn take_swaps(&mut self) {
        // Room for the one it replaces to ring out in: else, next block.
        while self.retired.len() < RETIRED
            && let Ok((at, change)) = self.swaps.pop()
        {
            let Some(slot) = self.patches.get_mut(at) else {
                self.give_back(change);
                continue;
            };
            let patch = match change {
                Change::Patch(patch) => patch,
                Change::Notes { layer, block, mut notes } => {
                    if let Some(stage) = slot.lanes.get_mut(layer).and_then(|lane| lane.stages.get_mut(block)) {
                        stage.change_notes(&mut notes);
                    }
                    self.give_back(Change::Notes { layer, block, notes });
                    continue;
                }
            };
            let old = std::mem::replace(slot, patch);
            if old.running {
                // As a switch: the old one fades out and rings on.
                self.retired.push(old);
            } else {
                self.give_back(Change::Patch(old));
            }
        }
    }

    /// A block that takes its state does so as it runs, and what that
    /// replaced goes back to be freed then. So of those that rest, in a patch
    /// left or switched off, one is run each block, in turn. Real-time safe.
    fn give_a_turn(&mut self, block: &Block) {
        let count = self.patches.iter_mut().flat_map(|patch| patch.resting()).count();
        if count == 0 {
            return;
        }
        self.turns = self.turns.wrapping_add(1);
        if let Some(stage) = self.patches.iter_mut().flat_map(|patch| patch.resting()).nth(self.turns % count) {
            stage.take_a_turn(block);
        }
    }

    /// While more than [`TAILS`] ring on, the quietest is faded out.
    /// Real-time safe.
    fn make_room(&mut self) {
        loop {
            let playing = self.playing;
            let left = self
                .patches
                .iter_mut()
                .enumerate()
                .filter(|(at, _)| *at != playing)
                .map(|(_, patch)| patch);
            let (mut ringing, mut quietest) = (0, None::<&mut Box<Patch>>);
            for patch in left.chain(&mut self.retired).filter(|patch| patch.rings()) {
                ringing += 1;
                if quietest.as_ref().is_none_or(|least| patch.ring.loud() < least.ring.loud()) {
                    quietest = Some(patch);
                }
            }
            match quietest {
                Some(patch) if ringing > TAILS => patch.ring.drop_tail(),
                _ => return,
            }
        }
    }
}

impl Processor for PatchesProcessor {
    fn name(&self) -> &'static str {
        "signal patches"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn never_ahead(&self) -> bool {
        true
    }

    /// Declared while it's lined up; played live it's as late as it is.
    fn latency(&self) -> u32 {
        if self.lined_up.load(Acquire) { self.waited } else { 0 }
    }

    fn compensate(&mut self, frames: u32) {
        self.waited = frames;
    }

    /// One block. Real-time safe.
    /// A `patch` value (parameter 0, normalized over [`signal::LAST_PATCH`])
    /// moved at frame `at`: the switch starts at that frame.
    fn automate(&mut self, at: u64, index: u32, value: f64) {
        if index == 0 && !self.patches.is_empty() {
            let place = ((value.clamp(0.0, 1.0) * signal::LAST_PATCH).round() as usize).min(self.patches.len() - 1);
            self.pending = Some((at, place));
        }
    }

    /// One block. Real-time safe. A switch asked for at a frame inside it
    /// (a `patch` value) splits it there.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        self.blocks.fetch_add(1, Relaxed);
        let silent = self.answer_panic();
        if !silent {
            self.take_swaps();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let midi = inputs.get::<Midi>(1).map_or(&[][..], |events| events.as_slice());
        if let Some(event) = inputs.get::<Timeline>(2).and_then(|events| events.iter().last()) {
            self.transport = event.bpm;
        }
        let followed = f64::from_bits(self.tempo.load(Relaxed));
        let tempo = [followed, self.transport].into_iter().find(|bpm| *bpm > 0.0);
        let down = self.down;
        for event in midi {
            self.down.hear(event);
        }
        let split = self
            .pending
            .map(|(at, place)| (at.saturating_sub(block.start).min(frames as u64) as usize, place));
        let peak = match split {
            Some((k, place)) if k < frames => {
                let before = if k > 0 {
                    self.render(
                        &Block::new(block.start, k as u32, block.rate),
                        Told {
                            midi,
                            down: &down,
                            at: 0,
                            tempo,
                        },
                        input,
                        out,
                    )
                } else {
                    0.0
                };
                self.pending = None;
                self.wanted.store(place, Relaxed);
                let after = self.render(
                    &Block::new(block.start + k as u64, (frames - k) as u32, block.rate),
                    Told {
                        midi,
                        down: &down,
                        at: k as u32,
                        tempo,
                    },
                    input,
                    out,
                );
                before.max(after)
            }
            _ => self.render(
                block,
                Told {
                    midi,
                    down: &down,
                    at: 0,
                    tempo,
                },
                input,
                out,
            ),
        };
        self.give_a_turn(block);
        let peak = if silent || self.out_level < 1.0 {
            self.fade_out(silent, frames, out)
        } else {
            peak
        };
        // The previous peak is not needed: only the larger one is kept.
        let _ = self.peak.fetch_max(peak.to_bits(), Relaxed);
    }
}

impl PatchesProcessor {
    /// The panic's silence over what was rendered: to nothing while
    /// `silent`, and back. A patch that ran away (not a number) is nothing
    /// at once. The loudest sample left. Real-time safe.
    fn fade_out(&mut self, silent: bool, frames: usize, out: &mut AudioBuffer) -> f32 {
        let step = 1.0 / self.lengths.fade as f32;
        let from = self.out_level;
        let level = |k: usize| {
            let moved = (k + 1) as f32 * step;
            if silent { (from - moved).max(0.0) } else { (from + moved).min(1.0) }
        };
        let mut peak = 0.0f32;
        for channel in out.channels_mut() {
            for (k, sample) in channel[..frames].iter_mut().enumerate() {
                *sample = if sample.is_finite() { *sample * level(k) } else { 0.0 };
                peak = peak.max(sample.abs());
            }
        }
        if frames > 0 {
            self.out_level = level(frames - 1);
        }
        peak
    }

    /// `block` (a part of the engine's block, from frame `told.at` of `input`
    /// and `out`) through the playing patch and the one ringing: the
    /// switch's fade, the tuner's mute. Its loudest sample. Real-time safe.
    fn render(&mut self, block: &Block, told: Told<'_>, input: &AudioBuffer, out: &mut AudioBuffer) -> f32 {
        let at = told.at as usize;
        let frames = block.frames as usize;
        // Another patch asked for: from here on the one that played is left.
        self.playing = self.wanted.load(Relaxed).min(self.patches.len() - 1);
        for (n, to) in self.instrument.channels_mut().enumerate() {
            let from = input.channel(n.min(input.channels().saturating_sub(1)));
            to[..frames].copy_from_slice(&from[at..at + frames]);
        }
        // The instrument for the tuner; then muted into the chain (or
        // back), with the fade.
        for &sample in &input.channel(0)[at..at + frames] {
            if self.taps.push(sample).is_err() {
                break;
            }
        }
        let target = if self.muted.load(Relaxed) { 0.0 } else { 1.0 };
        if self.level != target || target == 0.0 {
            let step = 1.0 / self.lengths.fade as f32;
            for k in 0..frames {
                self.level = if target > self.level {
                    (self.level + step).min(1.0)
                } else {
                    (self.level - step).max(0.0)
                };
                for n in 0..2 {
                    self.instrument.channel_mut(n)[k] *= self.level;
                }
            }
        }
        self.make_room();
        let lined_up = self.lined_up.load(Acquire).then_some(self.waited as usize);
        for channel in out.channels_mut() {
            channel[at..at + frames].fill(0.0);
        }
        let mut through = Through {
            lengths: &self.lengths,
            lined_up,
            instrument: &self.instrument,
            work: &mut self.work,
            out: &mut *out,
        };
        for (n, patch) in self.patches.iter_mut().enumerate() {
            patch.sound(n == self.playing, block, told, &mut through);
        }
        // Lined up, the graph says how late: it waits for the slowest.
        let late = if lined_up.is_some() { 0 } else { self.patches[self.playing].late };
        self.late.store(late as u32, Relaxed);
        for patch in &mut self.retired {
            patch.sound(false, block, told, &mut through);
        }
        let mut n = 0;
        while n < self.retired.len() {
            if self.retired[n].running {
                n += 1;
            } else {
                let patch = self.retired.swap_remove(n);
                self.give_back(Change::Patch(patch));
            }
        }
        out.channels_mut()
            .flat_map(|channel| channel[at..at + frames].iter())
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()))
    }
}
