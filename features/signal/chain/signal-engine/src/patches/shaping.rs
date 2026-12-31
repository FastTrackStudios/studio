//! A layer's MIDI effects: blocks with notes in, notes out and no sound.
//! They come before everything in the layer that hears its notes, in their
//! order and wherever they sit among its blocks. What the layer's keys play
//! goes through them, and its blocks hear what they put out.
//!
//! With the patch left, nothing new they play is heard: a note is the patch
//! playing's.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use midi::{Midi, MidiEvent};
use processor::{Direction, Events, Format, Kind, Media as _, Processor};
use signal::Notes;
use signal_dsp::layer_notes::LayerNotes;
use time::Block;
use transport::Timeline;

use super::{Keys, Run, Told, following, hear};

/// The lane a MIDI effect is told on that it's bypassed (1) or on (0):
/// `effect_slot::BYPASS_LANE`.
const BYPASS: u32 = u32::MAX;

/// One MIDI effect.
pub(super) struct Shaper {
    processor: Box<dyn Processor>,
    buffers: processor::Rig,
    midi: usize,
    out: usize,
    timeline: Option<usize>,
    bypass: Arc<AtomicBool>,
    told: Option<bool>,
}

impl Shaper {
    /// `processor` as one, if that's what it is.
    pub fn new(processor: Box<dyn Processor>, bypass: &Arc<AtomicBool>, format: &Format) -> Result<Shaper, Box<dyn Processor>> {
        let first = |direction, kind| {
            let mut facing = processor.ports().iter().filter(|port| port.direction == direction);
            facing.position(|port| port.kind == kind)
        };
        let notes = Kind::of::<Midi>();
        let sound = processor.ports().iter().any(|port| port.kind == Kind::of::<audio::Audio>());
        let (Some(midi), Some(out), false) = (first(Direction::Input, notes), first(Direction::Output, notes), sound) else {
            return Err(processor);
        };
        Ok(Shaper {
            timeline: first(Direction::Input, Kind::of::<Timeline>()),
            buffers: processor::Rig::new(processor.as_ref(), format),
            midi,
            out,
            bypass: bypass.clone(),
            told: None,
            processor,
        })
    }

    /// `notes` through it. Real-time safe.
    fn run(&mut self, block: &Block, tempo: Option<f64>, notes: &mut Events<MidiEvent>) {
        let off = self.bypass.load(Relaxed);
        if self.told.replace(off) != Some(off) {
            self.processor.automate(block.start, BYPASS, f64::from(u8::from(off)));
        }
        if let Some(input) = self.buffers.input::<Midi>(self.midi) {
            Midi::clear(input, block.frames);
            Midi::merge(input, notes, block.frames);
        }
        if let Some(timeline) = self.timeline.and_then(|port| self.buffers.input::<Timeline>(port)) {
            following(timeline, block, tempo);
        }
        self.buffers.run(self.processor.as_mut(), block);
        if let Some(output) = self.buffers.output::<Midi>(self.out) {
            Midi::clear(notes, block.frames);
            Midi::merge(notes, output, block.frames);
        }
    }
}

/// A layer's, in order.
pub(super) struct Shaping {
    shapers: Vec<Shaper>,
    /// Which of the rig's notes reach them: their layer's.
    notes: LayerNotes,
    /// What the layer's blocks hear this block.
    heard: Events<MidiEvent>,
    /// It holds what they must hear of the layer's notes changed since they
    /// last ran.
    told_of_change: bool,
    /// The engine's frame they have heard MIDI up to.
    heard_to: u64,
    /// The keys they put down: when the block began, and since.
    before: Keys,
    down: Keys,
}

impl Shaping {
    pub fn new(shapers: Vec<Shaper>, notes: Notes, format: &Format) -> Shaping {
        Shaping {
            shapers,
            notes: LayerNotes::new(notes),
            heard: Midi::buffer(format),
            told_of_change: false,
            heard_to: 0,
            before: Keys::default(),
            down: Keys::default(),
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.shapers.is_empty()
    }

    /// The layer plays `notes` from its next block on; those it played are
    /// left in their place. Real-time safe.
    pub fn change_notes(&mut self, notes: &mut Notes) {
        if !std::mem::replace(&mut self.told_of_change, true) {
            self.heard.clear();
        }
        let heard = &mut self.heard;
        self.notes.change(notes, &mut |bytes| {
            heard.push(MidiEvent {
                offset: 0,
                bytes,
                turn: None,
            });
        });
    }

    /// What the layer's blocks hear in place of `told`. Real-time safe.
    pub fn run<'a>(&'a mut self, block: &Block, told: Told<'a>, run: &Run<'_>) -> Told<'a> {
        if self.shapers.is_empty() {
            return told;
        }
        if !std::mem::take(&mut self.told_of_change) {
            self.heard.clear();
        }
        // Not run for a while: keys let go of since are let go of now.
        if run.fresh || block.start != self.heard_to {
            let mut down = *told.down;
            for event in told.midi.iter().filter(|event| event.offset < told.at) {
                down.hear(event);
            }
            for event in down.caught_up() {
                hear(&mut self.notes, event, &mut self.heard);
            }
        }
        self.heard_to = block.start + u64::from(block.frames);
        let part = told.at..told.at + block.frames;
        let not_its = |event: &MidiEvent| run.left && event.started_note().is_some();
        for event in told.midi.iter().filter(|event| part.contains(&event.offset) && !not_its(event)) {
            let event = MidiEvent {
                offset: event.offset - told.at,
                ..*event
            };
            hear(&mut self.notes, event, &mut self.heard);
        }
        for shaper in &mut self.shapers {
            shaper.run(block, told.tempo, &mut self.heard);
        }
        self.before = self.down;
        for event in self.heard.iter() {
            self.down.hear(event);
        }
        Told {
            midi: self.heard.as_slice(),
            down: &self.before,
            at: 0,
            ..told
        }
    }
}
