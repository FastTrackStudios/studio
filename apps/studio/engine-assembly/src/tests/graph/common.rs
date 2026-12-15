//! What the graph tests share: sources that play known input on known
//! frames, the one graph with every media kind in it, and a recorder that
//! says on which frame everything came out.

use crate::tests::graph::toys::click_voice::ClickVoice;
use crate::tests::graph::toys::cue_player::{Cue, CuePlayerController, Trigger, cue_player};
use crate::tests::graph::toys::ducker::Ducker;
use crate::tests::graph::toys::fixed_delay::FixedDelay;
use crate::tests::graph::toys::frame_pass::FramePass;
use crate::tests::graph::toys::gain::{GainController, gain};
use audio::Audio;
use dmx::{Dmx, DmxEvent};
use graph::NodeId;
use graph_engine::{GraphController, GraphProcessor, graph};
use midi::{Midi, MidiEvent};
use processor::Format;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use time::SampleRate;
use video::{FrameEvent, FrameHandle, Video};

/// Buffers for blocks of up to 512 frames, stereo audio, 64 events per port.
pub const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 64,
};

/// The engine's clock.
pub const RATE: SampleRate = SampleRate::constant(48_000);

/// The block length the graph tests run at.
pub const FRAMES: u32 = 64;

/// The first block.
pub const FIRST: Block = Block::new(0, FRAMES, RATE);

// ── sources ─────────────────────────────────────────────────────────────

/// Plays one sample of `level`, on every channel, at each frame listed.
pub struct Impulses {
    pub at: Vec<u64>,
    pub level: f32,
}

impl Processor for Impulses {
    fn name(&self) -> &'static str {
        "impulses"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Audio>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Audio>(0) else { return };
        for offset in self.at.iter().filter_map(|at| block.offset_of(*at)) {
            for channel in out.channels_mut() {
                channel[offset as usize] = self.level;
            }
        }
    }
}

/// Plays MIDI messages at the frames listed.
pub struct Notes(pub Vec<(u64, MidiEvent)>);

impl Processor for Notes {
    fn name(&self) -> &'static str {
        "notes"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Midi>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Midi>(0) else { return };
        for (at, event) in &self.0 {
            if let Some(offset) = block.offset_of(*at) {
                out.push(MidiEvent { offset, ..*event });
            }
        }
    }
}

/// Shows frame `n` at engine frame `n * every`.
pub struct Camera {
    pub every: u64,
}

impl Processor for Camera {
    fn name(&self) -> &'static str {
        "camera"
    }
    fn ports(&self) -> &[Port] {
        const PORTS: &[Port] = &[Port::output::<Video>("out")];
        PORTS
    }
    fn process(&mut self, block: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let Some(out) = outputs.get_mut::<Video>(0) else { return };
        let first = block.start.div_ceil(self.every);
        for n in (first..).take_while(|n| n * self.every < block.end()) {
            if let Some(offset) = block.offset_of(n * self.every) {
                out.push(FrameEvent {
                    offset,
                    frame: FrameHandle(n as u32),
                });
            }
        }
    }
}

// ── the graph with everything in it ─────────────────────────────────────

/// The graph and the handles a test needs.
pub struct Demo {
    pub graph: GraphController,
    pub processor: GraphProcessor,
    pub outlets: Outlets,
    /// The kick's fader: its level is a `#[value]`.
    pub kick_fader: GainController,
    pub cues: CuePlayerController,
    pub master: NodeId,
    pub send: NodeId,
    pub bus: NodeId,
}

#[derive(Debug, Clone, Copy)]
pub struct Outlets {
    pub audio: NodeId,
    pub dmx: NodeId,
    pub video: NodeId,
}

/// A kick and a snare, both hitting frame 1,000:
///
/// ```text
/// kick ──┬─▶ kick fader ───────────────────────────┐
///        ├─▶ send (0.5) ─▶ bus ────────────────────┤
///        └─────────────────────┐ sidechain         ├─▶ master ─▶ audio out
/// snare ─▶ look-ahead (100) ─▶ ducker ─────────────┤
/// notes A ─┬─▶ click voice ────────────────────────┘
/// notes B ─┤
///          └─▶ cue player ─▶ dmx out    (and the kick into its `sound`)
/// camera ─▶ frame pass ─▶ video out
/// ```
///
/// The snare's look-ahead declares 100 frames, so everything else is
/// delayed to meet it: the kick, its send and the ducker's sidechain, the
/// clicks, the cues and the pictures.
pub fn demo() -> Demo {
    let (mut graph, processor) = graph(FORMAT, 64);
    let (kick_fader, kick_fader_processor) = gain(1.0);
    let (cues, cue_processor) = cue_player();
    cues.follow(&[
        Cue {
            trigger: Trigger::At(1_000),
            universe: 1,
            channel: 0,
            level: 255,
        },
        Cue {
            trigger: Trigger::Note(60),
            universe: 1,
            channel: 1,
            level: 255,
        },
        Cue {
            trigger: Trigger::Note(61),
            universe: 1,
            channel: 2,
            level: 128,
        },
        Cue {
            trigger: Trigger::Sound(0.5),
            universe: 1,
            channel: 3,
            level: 255,
        },
    ]);

    let mut add = |processor: Box<dyn Processor>| graph_add(&mut graph, processor);
    let kick = add(Box::new(Impulses {
        at: vec![1_000],
        level: 1.0,
    }));
    let snare = add(Box::new(Impulses {
        at: vec![1_000],
        level: 1.0,
    }));
    let kick_fader_id = add(Box::new(kick_fader_processor));
    let send = add(Box::new(gain(0.5).1));
    let bus = add(Box::new(gain(1.0).1));
    let look_ahead = add(Box::new(FixedDelay::new(100, &FORMAT)));
    let ducker = add(Box::new(Ducker {
        threshold: 0.5,
        depth: 0.25,
    }));
    let master = add(Box::new(gain(1.0).1));
    let notes_a = add(Box::new(Notes(vec![(1_500, MidiEvent::note_on(0, 0, 60, 127))])));
    let notes_b = add(Box::new(Notes(vec![(3_000, MidiEvent::note_on(0, 0, 61, 127))])));
    let click = add(Box::new(ClickVoice));
    let cue = add(Box::new(cue_processor));
    let camera = add(Box::new(Camera { every: 800 }));
    let picture = add(Box::new(FramePass::new(0, &FORMAT)));
    let outlets = Outlets {
        audio: graph.add_outlet::<Audio>().unwrap(),
        dmx: graph.add_outlet::<Dmx>().unwrap(),
        video: graph.add_outlet::<Video>().unwrap(),
    };

    for (from, output, to, input) in [
        (kick, "out", kick_fader_id, "in"),
        (kick, "out", send, "in"),
        (send, "out", bus, "in"),
        (snare, "out", look_ahead, "in"),
        (look_ahead, "out", ducker, "in"),
        (kick, "out", ducker, "sidechain"),
        (kick_fader_id, "out", master, "in"),
        (bus, "out", master, "in"),
        (ducker, "out", master, "in"),
        (click, "out", master, "in"),
        (master, "out", outlets.audio, "in"),
        (notes_a, "out", click, "notes"),
        (notes_b, "out", click, "notes"),
        (notes_a, "out", cue, "notes"),
        (notes_b, "out", cue, "notes"),
        (kick, "out", cue, "sound"),
        (cue, "dmx", outlets.dmx, "in"),
        (camera, "out", picture, "in"),
        (picture, "out", outlets.video, "in"),
    ] {
        graph
            .connect(from, output, to, input)
            .unwrap_or_else(|why| panic!("{output} → {input}: {why}"));
    }
    graph.commit().unwrap();
    Demo {
        graph,
        processor,
        outlets,
        kick_fader,
        cues,
        master,
        send,
        bus,
    }
}

fn graph_add(graph: &mut GraphController, processor: Box<dyn Processor>) -> NodeId {
    graph.add_boxed(processor).unwrap()
}

// ── recording what came out ─────────────────────────────────────────────

/// Everything the outlets produced, by the engine frame it came out on.
#[derive(Debug, Default, PartialEq)]
pub struct Recording {
    /// Every frame with sound: (frame, left, right).
    pub audio: Vec<(u64, f32, f32)>,
    pub dmx: Vec<(u64, DmxEvent)>,
    pub midi: Vec<(u64, MidiEvent)>,
    pub video: Vec<(u64, FrameHandle)>,
}

impl Recording {
    /// Take in what `outlets` produced in `block`. Any outlet may be absent.
    pub fn take(
        &mut self,
        processor: &GraphProcessor,
        block: &Block,
        audio: Option<NodeId>,
        dmx: Option<NodeId>,
        midi: Option<NodeId>,
        video: Option<NodeId>,
    ) {
        let at = |offset: u32| block.start + u64::from(offset);
        if let Some(out) = audio.and_then(|id| processor.output::<Audio>(id, 0)) {
            for n in 0..block.frames as usize {
                let (left, right) = (out.channel(0)[n], out.channel(1)[n]);
                if left != 0.0 || right != 0.0 {
                    self.audio.push((at(n as u32), left, right));
                }
            }
        }
        if let Some(out) = dmx.and_then(|id| processor.output::<Dmx>(id, 0)) {
            self.dmx.extend(out.iter().map(|event| (at(event.offset), *event)));
        }
        if let Some(out) = midi.and_then(|id| processor.output::<Midi>(id, 0)) {
            self.midi.extend(out.iter().map(|event| (at(event.offset), *event)));
        }
        if let Some(out) = video.and_then(|id| processor.output::<Video>(id, 0)) {
            self.video.extend(out.iter().map(|event| (at(event.offset), event.frame)));
        }
    }
}

/// Run `blocks` blocks from `block` on, recording the demo's outlets.
/// Returns the block after the last.
pub fn run(demo: &mut Demo, mut block: Block, blocks: u32, recording: &mut Recording) -> Block {
    for _ in 0..blocks {
        demo.processor.process(&block).unwrap();
        recording.take(
            &demo.processor,
            &block,
            Some(demo.outlets.audio),
            Some(demo.outlets.dmx),
            None,
            Some(demo.outlets.video),
        );
        block = block.next();
    }
    block
}
