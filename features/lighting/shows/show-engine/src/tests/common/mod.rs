//! What the show engine's tests share: a real stage and show from
//! `lighting-data`, the old runtime's per-frame sequence written against
//! the libraries directly (the reference), and the processor run by hand.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::{ShowEngine, ShowEngineController, ShowEngineProcessor};
use dmx::{DmxEvent, Universe};
use dmx_encode::{OutputFrame, Universes, encode};
use light_playback::{Class, Playbacks};
use light_show::{CueList, CuePlayer};
use processor::{Format, Rig};
use show_cook::Stage;
use show_cook::live::Lights;
use show_cook::tick::Tick;
use song_map::{Bars, Section, SongMap};
use tempo_map::TempoMap;
use time::{Block, SampleRate, Samples, Seconds};
use transport::{Timeline, TimelineEvent};

pub const RATE: SampleRate = SampleRate::constant(48_000);

pub fn fixtures() -> light_fixture::Library {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    library
}

/// The Norco venue with the shipped profile, as old Studio's runtime read them.
pub fn norco() -> Stage {
    let data = lighting_data::root().join("data");
    Stage::from_venue(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &fixtures()).expect("Norco reads")
}

/// Bye Bye Bye's cue list as the shipped show has it (`data/songs`),
/// and sections for it: each section its cues name, in order, eight bars
/// long from bar 1 (the song's own map is in its REAPER project, which
/// isn't in the tree).
pub fn bye_bye_bye() -> (CueList, Vec<Section>) {
    let text = std::fs::read_to_string(lighting_data::root().join("data/songs/bye-bye-bye.json")).expect("the song");
    let list: CueList = serde_json::from_str(&text).expect("a cue list");
    let mut names: Vec<String> = Vec::new();
    for cue in &list.cues {
        let value = serde_json::to_value(&cue.at).expect("a position");
        if let Some(section) = value.get("section").and_then(|s| s.as_str())
            && !names.iter().any(|n| n == section)
        {
            names.push(section.to_string());
        }
    }
    let sections = names
        .into_iter()
        .enumerate()
        .map(|(i, name)| Section {
            name,
            start: Bars::bar(1 + 8 * u32::try_from(i).unwrap()),
            bars: 8.0,
        })
        .collect();
    (list, sections)
}

/// `list` with its section positions resolved as the show engine resolves them.
pub fn resolved(list: &CueList, sections: &[Section], tempo: &TempoMap) -> CueList {
    let mut list = list.clone();
    list.resolve_positions(&SongMap {
        name: String::new(),
        tempo: show_cook::list::song_tempo(tempo),
        sections: sections.to_vec(),
    });
    list
}

/// The old runtime's frames, the libraries called directly: for each DMX
/// frame its last sample's time, the `Song` master at the tempo there,
/// the song player's clock set and sought, every playback ticked, the
/// stack folded over the rest values and encoded with the song's intents
/// (`ignition` `Follower::follow`, `ignition-viz` `tick_playback`,
/// `apply_output`), the list's triggers with it.
pub fn reference(stage: &Stage, list: &CueList, tempo: &TempoMap, hz: u32, frames: u64) -> Vec<Universes> {
    let song_tempo = show_cook::list::song_tempo(tempo);
    let mut triggers = light_show::TriggerBus::new(list.triggers.clone());
    let mut last_cue = None;
    let mut playbacks = Playbacks::new();
    playbacks.push(Class::Song, CuePlayer::from_list(list));
    let mut speeds: HashMap<String, f32> = HashMap::from([("Tap".to_string(), 120.0), ("Song".to_string(), 120.0)]);
    let mut out = Vec::new();
    for k in 0..frames {
        let shows = show_player::frame_start(k + 1, RATE.hz(), hz) - 1;
        let at = RATE.seconds(Samples(shows as i64));
        // Clock set, never ticked: the recorder old Studio's frames came
        // from (viz playback.rs:775-778, 827-832).
        let (secs, bpm) = (at.0 as f32, tempo.tempo_at(at) as f32);
        speeds.insert("Song".to_string(), bpm);
        let show = light_show::Show {
            tempo: Some(&song_tempo),
            ..stage.show(&speeds)
        };
        let bar = tempo.bar_at(at);
        let bars = Bars {
            bar: bar.bar as u32,
            beat: f64::from(bar.beat) + bar.fraction,
        };
        let song = playbacks.of_class(Class::Song).unwrap();
        song.set_clock(secs);
        song.seek(bars, &show);
        triggers.advance(bars, secs);
        let song = playbacks.of_class(Class::Song).unwrap();
        let (now, clock) = (song.current_index(), song.clock());
        if now != last_cue {
            triggers.release();
            last_cue = now;
        }
        let ringing = triggers.output(&show, clock);
        let keys: HashSet<_> = ringing.keys().cloned().collect();
        let mut values = playbacks.output_with_defaults(&show, &keys, &stage.defaults);
        for (key, delta) in ringing {
            *values.entry(key).or_insert(0.0) += delta;
        }
        triggers.retire(&show, clock);
        let intents = playbacks.of_class(Class::Song).unwrap().output_intents(&show);
        let mut universes = Universes::new();
        universes.set_channels(encode(
            &stage.table,
            &OutputFrame {
                values: &values,
                intents: &intents,
                parked_dmx: &BTreeMap::new(),
            },
        ));
        out.push(universes);
    }
    out
}

/// How a desk's lighting tick runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ticking {
    /// Inside the processor, before each block reads (an offline render).
    Inline,
    /// Stepped once after each block, as the tick's thread would between
    /// blocks: frames are evaluated ahead, from where the last block was.
    AfterEachBlock,
}

/// The processor and the transport it follows, run by hand: the transport
/// plays from timeline 0 at clock 0 unless moved.
pub struct Desk {
    pub processor: ShowEngineProcessor,
    /// The tick, when the desk steps it.
    pub tick: Option<Tick<Lights>>,
    pub rig: Rig,
    pub block: Block,
    /// The timeline position of the next block's first frame.
    pub at: i64,
    pub playing: bool,
    /// Every DMX event sent, with the timeline sample it was sent on.
    pub sent: Vec<(i64, DmxEvent)>,
}

impl Desk {
    /// Blocks of `frames`, ports of `events`, the tick inline.
    pub fn new(frames: u32, events: u32) -> (ShowEngineController, Desk) {
        Desk::with(frames, events, Ticking::Inline)
    }

    pub fn with(frames: u32, events: u32, ticking: Ticking) -> (ShowEngineController, Desk) {
        let (controller, processor, tick) = match ticking {
            Ticking::Inline => {
                let (controller, processor) = ShowEngine::offline();
                (controller, processor, None)
            }
            Ticking::AfterEachBlock => {
                let (controller, processor, tick) = ShowEngine::by_hand();
                (controller, processor, Some(tick))
            }
        };
        let format = Format {
            max_frames: frames,
            channels: 1,
            events,
        };
        let rig = Rig::new(&processor, &format);
        (
            controller,
            Desk {
                processor,
                tick,
                rig,
                block: Block::new(0, frames, RATE),
                at: 0,
                playing: true,
                sent: Vec::new(),
            },
        )
    }

    /// One block, the playhead at `self.at` on its first frame.
    pub fn block(&mut self) -> Vec<DmxEvent> {
        self.rig.clear_inputs(self.block.frames);
        let input = self.rig.input::<Timeline>(0).expect("a timeline input");
        assert!(input.push(TimelineEvent {
            offset: 0,
            position: Samples(self.at),
            playing: self.playing,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        }));
        self.rig.run(&mut self.processor, &self.block);
        let out: Vec<DmxEvent> = self.rig.output::<dmx::Dmx>(0).expect("a DMX output").iter().copied().collect();
        for event in &out {
            let at = if self.playing { self.at + i64::from(event.offset) } else { self.at };
            self.sent.push((at, *event));
        }
        if self.playing {
            self.at += i64::from(self.block.frames);
        }
        self.block = self.block.next();
        if let Some(tick) = &mut self.tick {
            tick.step();
        }
        out
    }

    /// Let the tick take what the control side just handed over, as its
    /// thread would within a millisecond (inline, the next block does).
    pub fn settle(&mut self) {
        if let Some(tick) = &mut self.tick {
            tick.step();
        }
    }

    /// Blocks until the playhead reaches `until`.
    pub fn play_to(&mut self, until: i64) {
        while self.at < until {
            self.block();
        }
    }
}

/// What every universe held after applying the events sent on timeline
/// samples up to and including `at` (each DMX frame's events are sent on
/// its first sample).
pub fn state_at(sent: &[(i64, DmxEvent)], at: i64, universes: &[u16]) -> Universes {
    let mut held: BTreeMap<u16, Universe> = universes.iter().map(|n| (*n, Universe::new(*n))).collect();
    for (when, event) in sent.iter().filter(|(when, _)| *when <= at) {
        let _ = when;
        if let Some(universe) = held.get_mut(&event.universe)
            && let Some(level) = universe.levels.get_mut(usize::from(event.channel))
        {
            *level = event.level;
        }
    }
    let mut out = Universes::new();
    for (number, universe) in held {
        out.set_channels(universe.levels.iter().enumerate().map(|(c, l)| (number, c as u16, *l)));
    }
    out
}

/// `universes` as the reference holds them: every universe given, 512
/// channels each, zero where nothing was written.
pub fn full(universes: &Universes, numbers: &[u16]) -> Universes {
    let mut out = Universes::new();
    for number in numbers {
        let levels = universes.universe(*number).copied().unwrap_or([0; 512]);
        out.set_channels(levels.iter().enumerate().map(|(c, l)| (*number, c as u16, *l)));
    }
    out
}

pub fn seconds(at: f64) -> i64 {
    RATE.samples(Seconds(at)).0
}
