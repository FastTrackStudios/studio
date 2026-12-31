//! The recorder driven by hand: the capture run block by block with the
//! timeline written as the transport would, its input a known signal (frame
//! `n` of the device's clock is `n / 1e6` on input 0, minus that on input
//! 1), files written to a folder of the test's own. No device, no sleeps
//! but the writer's (a thread of its own, waited for by its stop).

architect::rt::count_allocations!();

use std::{
    io::{self, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use crate::{Armed, Capture, Done, Files, InputTap, MidiIn, Recorder, RecorderError, Setup, Sink, StartContext, StopContext, TakeAction};
use ::audio::{Audio, AudioBuffer};
use comping::{Comping, CompingAction, LaneId};
use item::{Item, ItemAction, ItemId};
use mixer::{Input, Monitoring};
use processor::{Format, Rig};
use recording::{Compensation, InputQuantize, LanePolicy, MidiMerge, RecordMode, RecordingError, RecordingSettings};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

/// 120 in 4/4: 25 frames a tick.
static TEMPO: std::sync::LazyLock<tempo_map::TempoMap> = std::sync::LazyLock::new(tempo_map::TempoMap::default);
const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
const FORMAT: Format = Format {
    max_frames: BLOCK,
    channels: 2,
    events: 16,
};
const SETUP: Setup = Setup {
    rate: RATE,
    inputs: 2,
    block_frames: BLOCK,
    headroom: 2.0,
};

fn signal(frame: u64) -> f32 {
    frame as f32 / 1e6
}

/// The recorder and everything around it, the device clock at 0.
struct Bench {
    recorder: Recorder,
    capture: Capture,
    tap: InputTap,
    midi: MidiIn,
    rig: Rig,
    input: AudioBuffer,
    clock: u64,
    source: fn(u64) -> f32,
    folder: tempfile::TempDir,
    /// The media the song names.
    named: Vec<String>,
}

impl Bench {
    fn new() -> Bench {
        Bench::with(SETUP, Arc::new(crate::Disk))
    }

    fn with(setup: Setup, files: Arc<dyn Files>) -> Bench {
        let (recorder, capture, tap, midi) = crate::recorder(setup, files);
        let rig = Rig::new(&capture, &FORMAT);
        Bench {
            recorder,
            capture,
            tap,
            midi,
            rig,
            input: AudioBuffer::new(2, BLOCK),
            clock: 0,
            source: signal,
            folder: tempfile::tempdir().unwrap(),
            named: Vec::new(),
        }
    }

    /// One block, the playhead at `position` from its first frame (a jump
    /// to `then` at `jump` frames in, when given); the monitor's left out.
    fn block(&mut self, position: i64, playing: bool, jump: Option<(u32, i64)>) -> Vec<f32> {
        self.block_at(position as f64, 1.0, playing, jump)
    }

    /// [`block`](Self::block) at a play rate, from an exact place.
    fn block_at(&mut self, place: f64, rate: f64, playing: bool, jump: Option<(u32, i64)>) -> Vec<f32> {
        let position = place.floor() as i64;
        for k in 0..BLOCK as usize {
            let frame = self.clock + k as u64;
            self.input.channel_mut(0)[k] = (self.source)(frame);
            self.input.channel_mut(1)[k] = -(self.source)(frame);
        }
        self.tap.push(BLOCK, &self.input);
        self.rig.clear_inputs(BLOCK);
        let event = |offset, position| TimelineEvent {
            offset,
            position: Samples(position),
            playing,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate,
            fraction: place.fract(),
            looping: Default::default(),
            meter: Default::default(),
        };
        let timeline = self.rig.input::<Timeline>(0).unwrap();
        timeline.push(event(0, position));
        if let Some((at, to)) = jump {
            timeline.push(event(at, to));
        }
        self.rig
            .run(&mut self.capture, &Block::new(self.clock, BLOCK, SampleRate::constant(RATE)));
        self.clock += u64::from(BLOCK);
        self.rig.output::<Audio>(0).unwrap().channel(0).to_vec()
    }

    /// Play `blocks` blocks from timeline frame `from`.
    fn play(&mut self, from: i64, blocks: u32) {
        for n in 0..blocks {
            self.block(from + i64::from(n * BLOCK), true, None);
        }
    }

    fn start(&self, settings: &RecordingSettings, armed: Vec<Armed>, at: f64) -> Result<recording::Start, RecorderError> {
        self.recorder.start(StartContext {
            settings,
            armed,
            at,
            measure_seconds: 2.0,
            folder: self.folder.path(),
            song: Some(self.folder.path()),
            named: &self.named,
            compensation: Compensation::default(),
        })
    }

    fn stop(&self, compensation: Compensation, policy: LanePolicy) -> Result<Done, RecorderError> {
        let (mut items, mut lanes) = (100, 500);
        self.recorder.stop(StopContext {
            folder: self.folder.path(),
            compensation,
            policy,
            lanes: &|_| Comping::default(),
            items: &|_| Vec::new(),
            next_item: &mut || {
                items += 1;
                ItemId(items)
            },
            next_lane: &mut || {
                lanes += 1;
                LaneId(lanes)
            },
            next_comp: &mut || comping::CompId(1),
            tempo: &TEMPO,
            midi_merge: MidiMerge::NewTake,
            input_quantize: None,
            midi_slot: &|device, _| Some(u16::from(device)),
        })
    }

    fn file(&self, name: &str) -> Vec<f32> {
        read(&self.folder.path().join(name))
    }
}

fn read(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path).unwrap().samples::<f32>().map(Result::unwrap).collect()
}

fn vocal(channel: u32) -> Armed {
    Armed {
        track: TrackId(1),
        name: "Vocal".into(),
        input: Input::Audio { channel },
        port: None,
        midi_slot: None,
    }
}

/// Track `id` armed for MIDI from anywhere.
fn midi_keys(id: u64) -> Armed {
    Armed {
        track: TrackId(id),
        name: "Keys".into(),
        input: Input::Midi {
            device: None,
            channel: None,
        },
        port: None,
        midi_slot: None,
    }
}

fn seconds(frames: i64) -> f64 {
    frames as f64 / f64::from(RATE)
}

/// Seconds back to whole frames, for comparing.
fn frames(seconds: f64) -> i64 {
    (seconds * f64::from(RATE)).round() as i64
}

fn items(done: &Done) -> Vec<&Item> {
    done.actions
        .iter()
        .filter_map(|action| match action {
            TakeAction::Item(ItemAction::AddItem { item }) => Some(item),
            _ => None,
        })
        .collect()
}

#[test]
fn a_take_is_what_its_input_heard_from_where_recording_started_shifted_by_the_compensation() {
    let mut bench = Bench::new();
    let settings = RecordingSettings::default();
    assert!(bench.capture.rings.is_none());
    assert!(bench.recorder.first.lock().unwrap().is_some());
    let start = bench.start(&settings, vec![vocal(0)], seconds(1_024)).unwrap();
    assert!(bench.recorder.first.lock().unwrap().is_none());
    assert_eq!(start.play_from, seconds(1_024));
    // The playhead at 1,024 while the device clock is at 0.
    bench.play(1_024, 10);
    assert!(bench.capture.rings.is_some());
    let compensation = Compensation {
        input_frames: 30,
        output_frames: 34,
        manual_frames: 0,
    };
    let done = bench.stop(compensation, LanePolicy::LowestFree).unwrap();
    assert_eq!(done.media, ["Vocal-01.wav"]);
    let file = bench.folder.path().join("Vocal-01.wav");
    let bytes = std::fs::read(&file).unwrap();
    let at = bytes.windows(4).position(|v| v == b"bext").expect("broadcast time reference");
    assert_eq!(u64::from_le_bytes(bytes[at + 346..at + 354].try_into().unwrap()), 1024);
    // A log left behind after finalization must not trim the BWF chunk or audio.
    audio_files::wave::recover_take(&file, 128, 48000).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    let heard = bench.file("Vocal-01.wav");
    assert_eq!(heard.len(), 10 * BLOCK as usize);
    assert!(
        heard.iter().enumerate().all(|(n, sample)| *sample == signal(n as u64)),
        "input 0, every frame"
    );
    let [take] = done.takes.as_slice() else {
        panic!("{:?}", done.takes)
    };
    assert_eq!((frames(take.position), frames(take.length)), (1_024, 10 * i64::from(BLOCK)));
    assert_eq!(frames(take.offset), 64, "moved earlier by the round trip");
    // A lane made for it, the item on it, and that lane playing.
    assert!(matches!(
        &done.actions[0],
        TakeAction::Lanes {
            action: CompingAction::AddLane { .. },
            ..
        }
    ));
    let [item] = items(&done)[..] else { panic!() };
    assert_eq!(
        (item.kind.as_str(), item.lane, frames(item.offset)),
        (audio_item::KIND, Some(LaneId(501)), 64)
    );
    assert!(matches!(
        done.actions.last(),
        Some(TakeAction::Lanes {
            action: CompingAction::PlayLane { lane: LaneId(501) },
            ..
        })
    ));
    assert_eq!((done.dropped, done.lost), (0, 0));
}

/// A stereo pair (inputs 1 and 2) is one two-channel file, left and right
/// as heard; beside it a mono track on input 2 hears the same right.
/// The pair past the last input isn't recorded.
#[test]
fn a_stereo_pair_is_one_file_of_both_its_inputs() {
    let mut bench = Bench::new();
    let keys = Armed {
        track: TrackId(2),
        name: "Keys".into(),
        input: Input::Stereo { channel: 0 },
        port: None,
        midi_slot: None,
    };
    let right = Armed {
        track: TrackId(3),
        name: "Right".into(),
        input: Input::Audio { channel: 1 },
        port: None,
        midi_slot: None,
    };
    let past = Armed {
        track: TrackId(4),
        name: "Past".into(),
        input: Input::Stereo { channel: 1 },
        port: None,
        midi_slot: None,
    };
    bench.start(&RecordingSettings::default(), vec![keys, right, past], 0.0).unwrap();
    bench.play(0, 4);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(
        done.media,
        ["Keys-01.wav", "Right-01.wav"],
        "inputs 2 and 3 aren't both open: Past records nothing"
    );
    let spec = hound::WavReader::open(bench.folder.path().join("Keys-01.wav")).unwrap().spec();
    assert_eq!(spec.channels, 2);
    let keys = bench.file("Keys-01.wav");
    assert_eq!(keys.len(), 2 * 4 * BLOCK as usize);
    assert!(
        keys.as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .all(|(n, pair)| *pair == [signal(n as u64), -signal(n as u64)]),
        "left input 1, right input 2"
    );
    let right = bench.file("Right-01.wav");
    assert!(
        right.iter().enumerate().all(|(n, sample)| *sample == -signal(n as u64)),
        "the mono track: input 2"
    );
    let [take, _] = done.takes.as_slice() else {
        panic!("{:?}", done.takes)
    };
    assert_eq!(
        frames(take.length),
        4 * i64::from(BLOCK),
        "a pair's take is as long as its frames, not its samples"
    );
}

#[test]
fn a_punch_records_exactly_its_span() {
    let mut bench = Bench::new();
    let settings = RecordingSettings {
        mode: RecordMode::Punch {
            start: seconds(1_000),
            end: seconds(2_000),
        },
        ..RecordingSettings::default()
    };
    bench.start(&settings, vec![vocal(1)], 0.0).unwrap();
    bench.play(0, 12);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let heard = bench.file("Vocal-01.wav");
    let wanted: Vec<f32> = (1_000..2_000).map(|frame| -signal(frame)).collect();
    assert_eq!(heard, wanted, "frames 1,000 to 2,000 of input 1, and nothing else");
    assert_eq!((frames(done.takes[0].position), frames(done.takes[0].length)), (1_000, 1_000));
}

#[test]
fn loop_recording_three_passes_makes_three_takes_on_three_lanes_and_the_last_plays() {
    let mut bench = Bench::new();
    let (start, end) = (512, 1_280);
    let settings = RecordingSettings {
        mode: RecordMode::Loop {
            start: seconds(start),
            end: seconds(end),
        },
        ..RecordingSettings::default()
    };
    bench.start(&settings, vec![vocal(0)], 0.0).unwrap();
    // The transport going round 512..1280 (768 frames, three blocks), three
    // times, then into a fourth pass for half a block before the stop.
    let mut position = start;
    for _ in 0..(3 * 3 + 1) {
        let left = end - position;
        let jump = (left < i64::from(BLOCK)).then_some((left as u32, start));
        bench.block(position, true, jump);
        position = match jump {
            Some((at, to)) => to + i64::from(BLOCK - at),
            None if position + i64::from(BLOCK) == end => start,
            None => position + i64::from(BLOCK),
        };
    }
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let spans: Vec<(i64, i64, i64)> = done
        .takes
        .iter()
        .map(|take| (frames(take.position), frames(take.length), frames(take.offset)))
        .collect();
    assert_eq!(
        spans,
        [(start, 768, 0), (start, 768, 768), (start, 768, 1_536), (start, 256, 2_304)],
        "each pass a take, one after the other in the file"
    );
    let lanes: Vec<Option<LaneId>> = items(&done).iter().map(|item| item.lane).collect();
    assert_eq!(
        lanes,
        [Some(LaneId(501)), Some(LaneId(502)), Some(LaneId(503)), Some(LaneId(504))],
        "a lane each: they overlap"
    );
    // Stopped a block into the fourth: that plays, and the third after it.
    let after = lanes_after(&done);
    let Some(comping::Choice::Comp(comp)) = after.active() else {
        panic!("{:?}", done.actions)
    };
    let plays: Vec<LaneId> = after.comp(comp).unwrap().areas.iter().map(|area| area.lane).collect();
    assert_eq!(plays, [LaneId(504), LaneId(503)]);
    assert_eq!(bench.file("Vocal-01.wav").len(), 3 * 768 + 256);
}

#[test]
fn a_take_lane_free_over_the_take_is_reused_when_the_policy_says_lowest_free() {
    let mut bench = Bench::new();
    // From 1.25 s: lane 7's item ends at 1 s.
    bench.start(&RecordingSettings::default(), vec![vocal(0)], seconds(60_000)).unwrap();
    bench.play(60_000, 2);
    let (mut items, mut lanes) = (0, 0);
    let existing = Comping::default()
        .apply(&CompingAction::AddLane {
            lane: comping::Lane::new(LaneId(7), "1"),
            at: None,
        })
        .unwrap();
    let earlier = Item {
        lane: Some(LaneId(7)),
        ..Item::new(ItemId(1), TrackId(1), audio_item::KIND, 0.0, 1.0)
    };
    let done = bench
        .recorder
        .stop(StopContext {
            folder: bench.folder.path(),
            compensation: Compensation::default(),
            policy: LanePolicy::LowestFree,
            lanes: &|_| existing.clone(),
            items: &|_| vec![earlier.clone()],
            next_item: &mut || {
                items += 1;
                ItemId(items + 100)
            },
            next_lane: &mut || {
                lanes += 1;
                LaneId(lanes + 500)
            },
            next_comp: &mut || comping::CompId(1),
            tempo: &TEMPO,
            midi_merge: MidiMerge::NewTake,
            input_quantize: None,
            midi_slot: &|_, _| None,
        })
        .unwrap();
    assert_eq!(items_of(&done), [Some(LaneId(7))], "lane 7 is free after the first second");
    assert!(!done.actions.iter().any(|action| matches!(
        action,
        TakeAction::Lanes {
            action: CompingAction::AddLane { .. },
            ..
        }
    )));
}

/// The snare had two more takes than the kick: the pass over both of them
/// is on a lane of the same name, which is what comps a kit together.
#[test]
fn a_pass_is_called_the_same_on_every_mic_however_many_takes_each_had() {
    let mut bench = Bench::new();
    let snare = Armed {
        track: TrackId(2),
        name: "Snare".into(),
        ..vocal(1)
    };
    bench.start(&RecordingSettings::default(), vec![vocal(0), snare], 0.0).unwrap();
    bench.play(0, 2);
    let takes = |track: TrackId| 1..=if track == TrackId(1) { 1 } else { 3 };
    let had = |track: TrackId| {
        let lanes = takes(track).map(|n: u64| comping::Lane::new(LaneId(n), n.to_string()));
        Comping::from_parts(lanes, None, [], None)
    };
    let (mut items, mut lanes) = (100, 500);
    let done = bench
        .recorder
        .stop(StopContext {
            folder: bench.folder.path(),
            compensation: Compensation::default(),
            policy: LanePolicy::LowestFree,
            lanes: &had,
            items: &|track| {
                let on = |n: u64| Item {
                    lane: Some(LaneId(n)),
                    ..Item::new(ItemId(track.0 * 10 + n), track, audio_item::KIND, 0.0, 10.0)
                };
                takes(track).map(on).collect()
            },
            next_item: &mut || {
                items += 1;
                ItemId(items)
            },
            next_lane: &mut || {
                lanes += 1;
                LaneId(lanes)
            },
            next_comp: &mut || comping::CompId(1),
            tempo: &TEMPO,
            midi_merge: MidiMerge::NewTake,
            input_quantize: None,
            midi_slot: &|_, _| None,
        })
        .unwrap();
    let named: Vec<(TrackId, &str)> = done
        .actions
        .iter()
        .filter_map(|action| match action {
            TakeAction::Lanes {
                track,
                action: CompingAction::AddLane { lane, .. },
            } => Some((*track, lane.name.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(named, [(TrackId(1), "4"), (TrackId(2), "4")]);
}

/// An imported recording on no lane, 10 s of it, and a punch in its middle.
#[test]
fn a_punch_over_an_imported_recording_plays_inside_it_and_not_on_top_of_it() {
    let mut bench = Bench::new();
    bench.start(&RecordingSettings::default(), vec![vocal(0)], seconds(48_000)).unwrap();
    bench.play(48_000, 40);
    let imported = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 0.0, 10.0);
    let (mut items, mut lanes) = (100, 500);
    let done = bench
        .recorder
        .stop(StopContext {
            folder: bench.folder.path(),
            compensation: Compensation {
                input_frames: 480,
                ..Compensation::default()
            },
            policy: LanePolicy::LowestFree,
            lanes: &|_| Comping::default(),
            items: &|_| vec![imported.clone()],
            next_item: &mut || {
                items += 1;
                ItemId(items)
            },
            next_lane: &mut || {
                lanes += 1;
                LaneId(lanes)
            },
            next_comp: &mut || comping::CompId(1),
            tempo: &TEMPO,
            midi_merge: MidiMerge::NewTake,
            input_quantize: None,
            midi_slot: &|_, _| None,
        })
        .unwrap();
    let after = done.actions.iter().fold(Comping::default(), |lanes, action| match action {
        TakeAction::Lanes { action, .. } => lanes.apply(action).expect("every action is taken"),
        TakeAction::Item(_) | TakeAction::Midi(_) => lanes,
    });
    let heard: Vec<LaneId> = after.segments().iter().map(|part| part.lane).collect();
    assert_eq!(heard, [LaneId(501), LaneId(502), LaneId(501)]);
    // The file ends 480 frames (the round trip) before the item: what was
    // there is back by then.
    let end = seconds(48_000 + 40 * i64::from(BLOCK) - 480);
    let back = after.segments()[2];
    assert!(back.start + back.fade_in / 2.0 <= end, "{back:?}, the recording ends at {end}");
    assert_eq!(items_of(&done), [Some(LaneId(502))]);
    assert!(done.actions.iter().any(|action| matches!(
        action,
        TakeAction::Item(ItemAction::SetItemLane {
            id: ItemId(1),
            lane: Some(LaneId(501))
        })
    )));
}

/// The recorded track's lanes once the project has the takes.
fn lanes_after(done: &Done) -> Comping {
    done.actions.iter().fold(Comping::default(), |lanes, action| match action {
        TakeAction::Lanes { action, .. } => lanes.apply(action).expect("every action is taken"),
        TakeAction::Item(_) | TakeAction::Midi(_) => lanes,
    })
}

fn items_of(done: &Done) -> Vec<Option<LaneId>> {
    items(done).iter().map(|item| item.lane).collect()
}

/// At practice speed, or pulled to a clock it follows, a recording is one
/// take on the timeline it was played over, not one a block.
#[test]
fn a_take_at_another_speed_is_one_take_where_it_was_played() {
    for (rate, blocks) in [(0.8, 100), (1.5, 100), (1.000_02, 1_000), (0.999, 1_000)] {
        let mut bench = Bench::new();
        bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
        for n in 0..blocks {
            bench.block_at(f64::from(n) * f64::from(BLOCK) * rate, rate, true, None);
        }
        let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
        let [take] = done.takes.as_slice() else {
            panic!("{} takes at {rate}", done.takes.len())
        };
        let passed = f64::from(blocks) * f64::from(BLOCK) * rate / f64::from(RATE);
        // Pulled, it's as long as it was heard: a hair off what it passed.
        let hair = if (rate - 1.0_f64).abs() < 0.02 { passed * 0.002 } else { 0.000_1 };
        assert!((take.length - passed).abs() < hair, "{} s for {passed} at {rate}", take.length);
        assert_eq!(
            bench.file("Vocal-01.wav").len(),
            frames(take.length) as usize,
            "the file is as long at {rate}"
        );
    }
}

/// Recording started while playing, with a pre-roll: what still plays
/// before the jump back is no take.
#[test]
fn a_pre_roll_from_where_it_plays_leaves_no_sliver() {
    let mut bench = Bench::new();
    let settings = RecordingSettings {
        pre_roll: recording::PreRoll {
            on: true,
            measures: 0.25,
            count_in: false,
        },
        ..RecordingSettings::default()
    };
    let start = bench.start(&settings, vec![vocal(0)], 2.0).unwrap();
    assert!(start.play_from < 2.0);
    bench.play(96_000, 2);
    let from = frames(start.play_from);
    bench.play(from, u32::try_from(96_000 - from).unwrap() / BLOCK + 4);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let [take] = done.takes.as_slice() else {
        panic!("{:?}", done.takes)
    };
    assert_eq!(frames(take.position), 96_000);
}

#[test]
fn stopping_mid_pass_keeps_what_was_recorded() {
    let mut bench = Bench::new();
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.play(0, 3);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(bench.file("Vocal-01.wav").len(), 3 * BLOCK as usize);
    assert_eq!(frames(done.takes[0].length), 3 * i64::from(BLOCK));
    // Stopped, nothing more is written; the next recording is the next file.
    bench.play(768, 2);
    bench.start(&RecordingSettings::default(), vec![vocal(0)], seconds(1_280)).unwrap();
    bench.play(1_280, 1);
    let next = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(next.media, ["Vocal-02.wav"]);
    assert_eq!(bench.file("Vocal-01.wav").len(), 3 * BLOCK as usize);
}

#[test]
fn the_contracts_refusals_come_through() {
    let bench = Bench::new();
    assert_eq!(
        bench.start(&RecordingSettings::default(), Vec::new(), 0.0),
        Err(RecorderError::Refused(RecordingError::NothingArmed))
    );
    // An input the device doesn't have records nothing: as if unarmed.
    assert_eq!(
        bench.start(&RecordingSettings::default(), vec![vocal(9)], 0.0),
        Err(RecorderError::Refused(RecordingError::NothingArmed))
    );
    assert_eq!(
        bench.stop(Compensation::default(), LanePolicy::LowestFree),
        Err(RecorderError::Refused(RecordingError::NotRecording))
    );
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    assert_eq!(
        bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0),
        Err(RecorderError::Refused(RecordingError::AlreadyRecording))
    );
}

#[test]
fn an_unwritable_folder_refuses_the_start_and_leaves_the_recorder_idle() {
    let mut bench = Bench::new();
    let locked = bench.folder.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    let refused = bench.recorder.start(StartContext {
        settings: &RecordingSettings::default(),
        armed: vec![vocal(0)],
        at: 0.0,
        measure_seconds: 2.0,
        folder: &locked,
        song: None,
        named: &[],
        compensation: Compensation::default(),
    });
    assert!(matches!(refused, Err(RecorderError::Create { .. })), "{refused:?}");
    assert_eq!(bench.recorder.state(), recording::Recorder::Idle);
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.play(0, 1);
    assert!(bench.stop(Compensation::default(), LanePolicy::LowestFree).is_ok());
}

/// A disk that fills after `room` bytes.
struct Small {
    room: usize,
}

struct Filling {
    written: Vec<u8>,
    at: usize,
    room: usize,
}

impl Write for Filling {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.at + bytes.len() > self.room {
            return Err(io::Error::new(io::ErrorKind::StorageFull, "no space left on device"));
        }
        if self.written.len() < self.at + bytes.len() {
            self.written.resize(self.at + bytes.len(), 0);
        }
        self.written[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Filling {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => at as usize,
            SeekFrom::Current(by) => (self.at as i64 + by) as usize,
            SeekFrom::End(by) => (self.written.len() as i64 + by) as usize,
        };
        Ok(self.at as u64)
    }
}

impl Files for Small {
    fn create(&self, _: &Path) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(Filling {
            written: Vec::new(),
            at: 0,
            room: self.room,
        }))
    }

    fn exists(&self, _: &Path) -> bool {
        false
    }
}

#[test]
fn a_full_disk_ends_the_take_where_the_file_does_and_says_why() {
    // Room for the header and about 25,000 frames: two flushes, not three.
    let mut bench = Bench::with(SETUP, Arc::new(Small { room: 100_000 }));
    let keys = midi_keys(2);
    bench.start(&RecordingSettings::default(), vec![vocal(0), keys], 0.0).unwrap();
    for n in 0..160 {
        if n == 150 {
            // After the disk is full: in no file, and not lost.
            assert!(bench.midi.push(bench.clock, 0, [0x90, 60, 100]));
        }
        bench.block(i64::from(n * BLOCK), true, None);
    }
    for _ in 0..4_000 {
        if bench.recorder.failed() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(bench.recorder.failed(), "said while it runs: the engine stops it");
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let failed = done.failed.clone().expect("why it stopped");
    assert!(failed.why.contains("no space"), "{failed}");
    assert_eq!(done.takes.len(), 2, "{:?}", done.takes);
    let sung = done.takes.iter().find(|take| take.track == TrackId(1)).unwrap();
    let frames = (sung.length * f64::from(RATE)).round() as u32;
    assert!((12_000..=25_000).contains(&frames), "as long as what is whole on disk: {frames}");
    let played = done.takes.iter().find(|take| take.track == TrackId(2)).unwrap();
    assert_eq!(
        (played.length * f64::from(RATE)).round() as i32,
        160 * BLOCK as i32,
        "the MIDI all of it"
    );
    assert_eq!(
        bench.recorder.state(),
        recording::Recorder::Idle,
        "stopped cleanly: ready for the next"
    );
}

/// `left`'s takes, as a song whose media is in `folder` takes them.
pub(crate) fn placed(left: crate::LeftOver, folder: &Path) -> Option<Done> {
    left.place(StopContext {
        folder,
        compensation: Compensation::default(),
        policy: LanePolicy::LowestFree,
        lanes: &|_| Comping::default(),
        items: &|_| Vec::new(),
        next_item: &mut || ItemId(1),
        next_lane: &mut || LaneId(1),
        next_comp: &mut || comping::CompId(1),
        tempo: &TEMPO,
        midi_merge: MidiMerge::NewTake,
        input_quantize: None,
        midi_slot: &|_, _| None,
    })
}

/// Rolled into the next song: the old one plays on till that lands, and is
/// recorded till that frame, in the middle of a block, and not past it.
#[test]
fn a_recording_cut_at_a_frame_goes_on_till_then() {
    let mut bench = Bench::new();
    bench
        .start(&RecordingSettings::default(), vec![vocal(0), midi_keys(2)], 0.0)
        .unwrap();
    bench.play(0, 1);
    assert!(!bench.recorder.is_cut());
    bench.recorder.cut(Some(2 * u64::from(BLOCK) + 100));
    assert!(bench.recorder.is_cut() && bench.recorder.cutting());
    bench.play(i64::from(BLOCK), 1);
    assert!(bench.recorder.cutting(), "not there yet");
    // One in what's left of it, one after.
    assert!(bench.midi.push(2 * u64::from(BLOCK) + 50, 0, [0x90, 60, 100]));
    assert!(bench.midi.push(2 * u64::from(BLOCK) + 150, 0, [0x90, 62, 100]));
    bench.play(2 * i64::from(BLOCK), 2);
    assert!(!bench.recorder.cutting() && bench.recorder.is_cut());
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(bench.file("Vocal-01.wav").len(), 2 * BLOCK as usize + 100);
    let keys = items(&done).into_iter().find(|item| item.track == TrackId(2)).unwrap();
    assert_eq!(midi_item::MidiItem::from_data(&keys.data).unwrap().notes.len(), 1);
    // Cut at once: nothing to wait for.
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.recorder.cut(None);
    assert!(bench.recorder.is_cut() && !bench.recorder.cutting());
}

/// The song's media is in a folder that isn't its own: its log is beside
/// the song, and its files are named by where they are.
#[test]
fn a_recording_whose_files_are_elsewhere_is_found_beside_its_song() {
    let mut bench = Bench::new();
    let song = tempfile::tempdir().unwrap();
    let start = |bench: &Bench, song: Option<&Path>| {
        bench
            .recorder
            .start(StartContext {
                settings: &RecordingSettings::default(),
                armed: vec![vocal(0)],
                at: 0.0,
                measure_seconds: 2.0,
                folder: bench.folder.path(),
                song,
                named: &[],
                compensation: Compensation {
                    input_frames: 0,
                    output_frames: 1_000,
                    manual_frames: 0,
                },
            })
            .unwrap();
    };
    start(&bench, Some(song.path()));
    bench.play(2_048, 4);
    assert!(crate::left_over(bench.folder.path()).is_empty(), "not the files' folder's");
    // Closed, so its files are whole, and its takes put nowhere.
    let stopped = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(stopped.media, ["Vocal-01.wav"], "the song's media is in the files' folder by now");
    let found = crate::left_over(song.path());
    assert_eq!(found.len(), 1);
    let done = placed(found[0].clone(), song.path()).unwrap();
    let file = bench.folder.path().join("Vocal-01.wav");
    assert_eq!(done.media, [file.display().to_string()]);
    assert_eq!(
        (frames(done.takes[0].position), frames(done.takes[0].offset)),
        (2_048, 1_000),
        "placed as the device was when it started"
    );
    // Its file not there (a drive that hasn't brought it yet): it waits.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(placed(found[0].clone(), song.path()), None);
    assert_eq!(crate::left_over(song.path()).len(), 1);
    // A song with no folder of its own: no log, that another could take.
    start(&bench, None);
    bench.play(2_048, 1);
    assert!(crate::left_over(bench.folder.path()).is_empty());
}

/// The app ends while it records (nothing stops it): its files and its log
/// give the same takes a stop would, up to the last flush, MIDI too.
#[test]
fn a_recording_never_stopped_is_found_and_placed() {
    let mut bench = Bench::new();
    bench
        .start(&RecordingSettings::default(), vec![vocal(0), midi_keys(2)], 0.0)
        .unwrap();
    assert!(bench.midi.push(10, 0, [0x90, 60, 100]));
    assert!(bench.midi.push(9_000, 0, [0x80, 60, 0]));
    bench.play(0, 100);
    let log = bench.folder.path().join(".session-recording");
    // Until the writer brought the files up to date twice (24,000 frames).
    for _ in 0..4_000 {
        if std::fs::read_to_string(&log).unwrap().lines().count() >= 3 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // As the crash leaves it, a line cut short at its end.
    let after = tempfile::tempdir().unwrap();
    for name in [".session-recording", "Vocal-01.wav"] {
        std::fs::copy(bench.folder.path().join(name), after.path().join(name)).unwrap();
    }
    let cut = after.path().join(".session-recording");
    let whole = std::fs::read_to_string(&cut).unwrap();
    std::fs::write(&cut, format!("{whole}{{\"from\":0,\"pas")).unwrap();

    let mut found = crate::left_over(after.path());
    assert_eq!(found.len(), 1);
    let done = placed(found.remove(0), after.path()).expect("its file is there");
    assert_eq!(done.media, ["Vocal-01.wav"]);
    let frames = |take: &recording::Take| (take.length * f64::from(RATE)).round() as u32;
    let sung = done.takes.iter().find(|take| take.track == TrackId(1)).unwrap();
    assert!(frames(sung) >= 24_000, "{}", frames(sung));
    let on_disk = hound::WavReader::open(after.path().join("Vocal-01.wav")).unwrap().duration();
    assert!(frames(sung) <= on_disk, "no longer than its file");
    let notes = done
        .actions
        .iter()
        .find_map(|action| match action {
            TakeAction::Item(ItemAction::AddItem { item }) if item.track == TrackId(2) => midi_item::MidiItem::from_data(&item.data),
            _ => None,
        })
        .unwrap();
    assert_eq!(notes.notes.len(), 1, "the MIDI, which is in no file");
    done.placed();
    assert!(crate::left_over(after.path()).is_empty(), "found once");
    // Stopped as usual, nothing is left to find once the takes are placed.
    bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap().placed();
    assert!(crate::left_over(bench.folder.path()).is_empty());
}

/// A disk that holds every write until let go: a writer running late.
struct Stalled {
    open: Arc<AtomicBool>,
}

struct Held {
    open: Arc<AtomicBool>,
    inner: io::Cursor<Vec<u8>>,
}

impl Write for Held {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        while !self.open.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.inner.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Held {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

impl Files for Stalled {
    fn create(&self, _: &Path) -> io::Result<Box<dyn Sink>> {
        // The header goes through; then it holds.
        Ok(Box::new(Held {
            open: Arc::clone(&self.open),
            inner: io::Cursor::new(Vec::new()),
        }))
    }

    fn exists(&self, _: &Path) -> bool {
        false
    }
}

#[test]
fn a_writer_running_late_loses_nothing_until_the_ring_is_full_then_counts_what_has_no_room() {
    // A tenth of a second of headroom, two inputs: 4,800 frames of both.
    let setup = Setup { headroom: 0.1, ..SETUP };
    let open = Arc::new(AtomicBool::new(true));
    let mut bench = Bench::with(setup, Arc::new(Stalled { open: Arc::clone(&open) }));
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.play(0, 1);
    // The writer is stuck from now on (its first write blocks).
    open.store(false, Ordering::Release);
    // One input recording: the ring's 9,600 samples hold 9,600 frames of it.
    bench.play(256, 37);
    let held = 38 * BLOCK;
    bench.play(i64::from(held), 2);
    open.store(true, Ordering::Release);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    // 9,600 frames fit. Held after its first block (taken or not before it
    // stuck): 37 or 38 blocks wait, so the last two or three blocks of the
    // 40 had no room.
    assert!(
        (u64::from(2 * BLOCK)..=u64::from(3 * BLOCK)).contains(&done.dropped),
        "the blocks past the ring's room: {}",
        done.dropped
    );
    assert_eq!(done.lost, 0);
    let expected = serde_json::json!([[40 * u64::from(BLOCK) - done.dropped, done.dropped]]);
    assert_eq!(serde_json::to_value(&done.takes[0]).unwrap()["gaps"], expected);
    assert!(items(&done)[0].data.contains_key("recording_gaps"));
    assert!(done.high_water >= 9_000, "it waited nearly the whole ring: {}", done.high_water);
    assert_eq!(
        frames(done.takes[0].length),
        40 * i64::from(BLOCK),
        "dropped frames stay, as silence: the take keeps time"
    );
}

#[test]
fn a_file_is_readable_up_to_its_last_flush_while_it_is_still_being_written() {
    let mut bench = Bench::new();
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.play(0, 60); // 15,360 frames: past one flush
    let path = bench.folder.path().join("Vocal-01.wav");
    // The writer runs on its own thread: wait (bounded) for its flush.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut readable = 0;
    while std::time::Instant::now() < deadline {
        readable = hound::WavReader::open(&path).map_or(0, |reader| reader.len());
        if readable >= crate::writer::FLUSH_FRAMES as u32 {
            break;
        }
        std::thread::yield_now();
    }
    assert!(
        readable >= crate::writer::FLUSH_FRAMES as u32,
        "readable mid-take: {readable} frames"
    );
    let partial = read(&path);
    assert!(partial.iter().enumerate().all(|(n, sample)| *sample == signal(n as u64)));
    bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
}

#[test]
fn monitoring_hears_an_input_on_always_on_auto_when_stopped_or_recording_and_never_off() {
    let mut bench = Bench::new();
    let heard = |bench: &mut Bench, playing: bool| bench.block(0, playing, None).iter().any(|sample| *sample != 0.0);
    bench.recorder.monitor(&[(0, Monitoring::Off)]);
    assert!(!heard(&mut bench, false));
    bench.recorder.monitor(&[(0, Monitoring::On)]);
    assert!(heard(&mut bench, true));
    bench.recorder.monitor(&[(0, Monitoring::Auto)]);
    assert!(heard(&mut bench, false), "auto: heard when stopped");
    assert!(!heard(&mut bench, true), "auto: not while playing back");
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    assert!(heard(&mut bench, true), "auto: heard while recording");
    let out = bench.block(256, true, None);
    let clock = bench.clock - u64::from(BLOCK);
    assert_eq!(out[5], signal(clock + 5), "the input itself, on its frame");
}

#[test]
fn midi_is_recorded_into_a_midi_item_on_its_frames() {
    let mut bench = Bench::new();
    let keys = Armed {
        track: TrackId(2),
        name: "Keys".into(),
        input: Input::Midi {
            device: Some(0),
            channel: Some(1),
        },
        port: None,
        midi_slot: None,
    };
    bench.start(&RecordingSettings::default(), vec![keys], 0.0).unwrap();
    // A note on at device frame 300 (block 1), off at 12,300: a quarter
    // second at 120 bpm is half a beat, 480 ticks.
    bench.midi.push(300, 0, [0x90, 60, 100]);
    bench.play(0, 2);
    bench.midi.push(12_300, 0, [0x80, 60, 0]);
    // Another device's note, and one on a channel it doesn't listen to: not recorded.
    bench.midi.push(12_310, 1, [0x90, 62, 100]);
    bench.midi.push(12_320, 0, [0x91, 64, 100]);
    bench.play(512, 47);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let [item] = items(&done)[..] else { panic!("{:?}", done.actions) };
    assert_eq!(item.kind, midi_item::KIND);
    let content = midi_item::MidiItem::of(item).unwrap();
    let notes: Vec<(i64, i64, u8, u8)> = content
        .notes
        .values()
        .map(|note| (note.start, note.length, note.pitch, note.velocity))
        .collect();
    // 300 frames is 0.00625 s, 12 ticks.
    assert_eq!(notes, [(12, 480, 60, 100)]);
}

/// Pitch, start and length in ticks of each note of each take.
fn notes(done: &Done) -> Vec<Vec<(u8, i64, i64)>> {
    let of = |item: &&Item| {
        let content = midi_item::MidiItem::of(item).unwrap();
        content.notes.values().map(|note| (note.pitch, note.start, note.length)).collect()
    };
    items(done).iter().map(of).collect()
}

#[test]
fn each_pass_of_a_midi_loop_has_its_own_notes() {
    let mut bench = Bench::new();
    let settings = RecordingSettings {
        mode: RecordMode::Loop {
            start: 0.0,
            end: seconds(512),
        },
        ..RecordingSettings::default()
    };
    bench.start(&settings, vec![midi_keys(2)], 0.0).unwrap();
    // Twice round 0..512, a hit in each at the same place: 25 frames a tick.
    bench.midi.push(100, 0, [0x90, 36, 100]);
    bench.midi.push(200, 0, [0x80, 36, 0]);
    // Held over the end of the first pass.
    bench.midi.push(462, 0, [0x90, 42, 100]);
    bench.midi.push(562, 0, [0x80, 42, 0]);
    bench.midi.push(612, 0, [0x90, 38, 100]);
    bench.midi.push(712, 0, [0x80, 38, 0]);
    for _ in 0..2 {
        bench.play(0, 2);
    }
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(notes(&done), [vec![(36, 4, 4), (42, 18, 2)], vec![(38, 4, 4)]]);
}

#[test]
fn midi_is_moved_earlier_by_how_late_it_was_heard_and_a_key_struck_again_is_two_notes() {
    let mut bench = Bench::new();
    bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
    // Played to what came out 250 frames late, the first a little early.
    bench.midi.push(200, 0, [0x90, 38, 100]);
    bench.midi.push(1_250, 0, [0x90, 38, 90]);
    bench.midi.push(1_500, 0, [0x80, 38, 0]);
    bench.play(0, 8);
    let late = Compensation {
        input_frames: 100,
        output_frames: 250,
        manual_frames: 0,
    };
    let done = bench.stop(late, LanePolicy::LowestFree).unwrap();
    assert_eq!(notes(&done), [[(38, 0, 40), (38, 40, 10)]]);
}

/// A MIDI take is of the device its track had as it started, by its slot,
/// not of what the number means when it stops; one that came later is found
/// by its number then.
#[test]
fn a_midi_take_is_of_the_slot_its_device_started_on() {
    let pitches = |midi_slot| {
        let mut bench = Bench::new();
        let input = Input::Midi {
            device: Some(0),
            channel: None,
        };
        let keys = Armed {
            track: TrackId(2),
            name: "Keys".into(),
            input,
            port: None,
            midi_slot,
        };
        bench.start(&RecordingSettings::default(), vec![keys], 0.0).unwrap();
        bench.midi.push(300, 0, [0x90, 60, 100]);
        bench.midi.push(310, 7, [0x90, 72, 100]);
        bench.play(0, 8);
        // Device 0 is on slot 0 as it stops.
        let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
        let content = midi_item::MidiItem::of(items(&done)[0]).unwrap();
        content.notes.values().map(|note| note.pitch).collect::<Vec<_>>()
    };
    assert_eq!(pitches(Some(7)), [72], "the slot it started on");
    assert_eq!(pitches(None), [60], "not there at the start: where it is now");
}

#[test]
fn a_block_allocates_nothing_while_recording_with_every_core_busy() {
    let mut bench = Bench::new();
    bench.recorder.monitor(&[(0, Monitoring::On), (1, Monitoring::Auto)]);
    bench
        .start(
            &RecordingSettings::default(),
            vec![
                vocal(0),
                Armed {
                    track: TrackId(2),
                    name: "Guitar".into(),
                    input: Input::Audio { channel: 1 },
                    port: None,
                    midi_slot: None,
                },
            ],
            0.0,
        )
        .unwrap();
    bench.play(0, 1);
    let stop = Arc::new(AtomicBool::new(false));
    let spinning: Vec<_> = (0..std::thread::available_parallelism().map_or(2, |n| n.get()).max(2))
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                }
            })
        })
        .collect();
    let midi = AtomicU64::new(0);
    for n in 1..2_000u32 {
        if n % 50 == 0 {
            bench.midi.push(bench.clock + 10, 0, [0x90, 60, 90]);
            midi.fetch_add(1, Ordering::Relaxed);
        }
        let position = i64::from(n * BLOCK);
        for k in 0..BLOCK as usize {
            let frame = bench.clock + k as u64;
            bench.input.channel_mut(0)[k] = signal(frame);
        }
        bench.tap.push(BLOCK, &bench.input);
        bench.rig.clear_inputs(BLOCK);
        bench.rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
            offset: 0,
            position: Samples(position),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        });
        let block = Block::new(bench.clock, BLOCK, SampleRate::constant(RATE));
        architect::rt::assert_no_alloc(|| bench.rig.run(&mut bench.capture, &block));
        bench.clock += u64::from(BLOCK);
    }
    stop.store(true, Ordering::Relaxed);
    spinning.into_iter().for_each(|spinning| spinning.join().unwrap());
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    // The blocks ran far faster than real time with every core busy, so the
    // writer fell behind: what had no room is counted and kept as silence.
    assert_eq!(done.lost, 0, "nothing lost outright");
    assert_eq!(bench.file("Vocal-01.wav").len(), 2_000 * BLOCK as usize, "the file keeps time");
    assert_eq!(bench.file("Guitar-01.wav").len(), 2_000 * BLOCK as usize);
}

mod capture_conformance {
    processor_conformance::suite!(|| {
        let (_recorder, capture, _tap, _midi) = crate::recorder(crate::tests::recorder::SETUP, std::sync::Arc::new(crate::Disk));
        capture
    });
}

/// A take the song names that isn't on this disk (somebody else's, a disk
/// that's away) keeps its name: a new one is given the next.
#[test]
fn a_take_is_never_given_the_name_of_one_the_song_has_elsewhere() {
    let mut bench = Bench::new();
    bench.named = ["Media/vocal-01.WAV", "/Volumes/Away/Vocal-02.wav", "C:\\Takes\\Vocal-03.wav"]
        .map(str::to_owned)
        .to_vec();
    bench.start(&RecordingSettings::default(), vec![vocal(0)], 0.0).unwrap();
    bench.play(0, 4);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(done.media, ["Vocal-04.wav"]);
}

#[test]
fn a_monitor_started_after_idle_hears_the_current_block() {
    let mut bench = Bench::new();
    for _ in 0..6 {
        bench.block(0, false, None);
    }
    bench.recorder.monitor(&[(0, Monitoring::On)]);
    let heard = bench.block(0, false, None);
    for (index, sample) in heard.iter().take(BLOCK as usize).enumerate() {
        assert_eq!(*sample, signal(6 * u64::from(BLOCK) + index as u64));
    }
}

#[test]
#[ignore = "release timing for the idle device input path"]
fn stopped_input_cost() {
    let mut bench = Bench::new();
    const COUNT: u64 = 20000;
    let block = Block::new(0, BLOCK, SampleRate::constant(RATE));
    bench.rig.clear_inputs(BLOCK);
    let start = std::time::Instant::now();
    for _ in 0..COUNT {
        bench.tap.push(BLOCK, &bench.input);
        bench.rig.run(&mut bench.capture, &block);
    }
    eprintln!(
        "{BLOCK} frames, {} ns per idle block",
        start.elapsed().as_nanos() / u128::from(COUNT)
    );
}

#[test]
fn a_loop_pass_on_four_tracks_shares_one_pass_id() {
    let mut bench = Bench::new();
    let settings = RecordingSettings {
        mode: RecordMode::Loop {
            start: 0.,
            end: seconds(3 * i64::from(BLOCK)),
        },
        ..RecordingSettings::default()
    };
    let armed = (1..=4)
        .map(|id| Armed {
            track: TrackId(id),
            name: format!("Mic {id}"),
            ..vocal((id % 2) as u32)
        })
        .collect();
    bench.start(&settings, armed, 0.).unwrap();
    for _ in 0..2 {
        bench.play(0, 3);
    }
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let placed = items(&done);
    assert_eq!(placed.len(), 8);
    let mut passes = std::collections::BTreeMap::new();
    for item in placed {
        let Some(pass) = recording::PassId::of(item) else {
            panic!("missing pass on {:?}", item.id);
        };
        assert!(
            passes
                .entry(pass)
                .or_insert_with(std::collections::BTreeSet::new)
                .insert(item.track)
        );
    }
    assert_eq!(passes.len(), 2);
    assert!(passes.values().all(|tracks| tracks.len() == 4));
}

#[test]
fn two_seconds_of_one_kilohertz_on_two_tracks_is_96000_frames() {
    let mut bench = Bench::with(Setup { headroom: 4., ..SETUP }, Arc::new(crate::Disk));
    bench.source = |frame| ((frame % 48) as f32 * std::f32::consts::TAU / 48.).sin();
    let second = Armed {
        track: TrackId(2),
        name: "Second".into(),
        ..vocal(1)
    };
    bench.start(&RecordingSettings::default(), vec![vocal(0), second], 0.).unwrap();
    bench.play(0, 96_000 / BLOCK);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(done.takes.len(), 2);
    for take in done.takes {
        let samples = bench.file(&take.media);
        assert_eq!(samples.len(), 96_000);
        let sign = if take.track == TrackId(1) { 1. } else { -1. };
        assert!(samples.iter().enumerate().all(|(i, s)| *s == sign * (bench.source)(i as u64)));
    }
}

/// A MIDI item 10 on track 2 from `start` to `end` seconds, holding
/// `notes` (pitch, start, length).
fn there(start: f64, end: f64, notes: &[(u8, i64, i64)]) -> Item {
    let mut content = midi_item::MidiItem::new();
    for (n, (pitch, start, length)) in notes.iter().enumerate() {
        let note = midi_item::Note::new(*start, *length, *pitch, 100);
        content.notes.insert(midi_item::NoteId(n as u64), note);
    }
    content.item(ItemId(10), TrackId(2), start, end - start)
}

impl Bench {
    /// Stopped with `on_track` on track 2, MIDI going where `merge` says.
    fn stop_into(&self, on_track: &[Item], merge: MidiMerge, quantize: Option<InputQuantize>) -> Done {
        self.with_context(on_track, merge, quantize, |context| self.recorder.stop(context).unwrap())
    }

    fn with_context<T>(
        &self,
        on_track: &[Item],
        midi_merge: MidiMerge,
        input_quantize: Option<InputQuantize>,
        act: impl FnOnce(StopContext<'_>) -> T,
    ) -> T {
        let (mut items, mut lanes) = (100, 500);
        act(StopContext {
            folder: self.folder.path(),
            compensation: Compensation::default(),
            policy: LanePolicy::LowestFree,
            lanes: &|_| Comping::default(),
            items: &|_| on_track.to_vec(),
            next_item: &mut || {
                items += 1;
                ItemId(items)
            },
            next_lane: &mut || {
                lanes += 1;
                LaneId(lanes)
            },
            next_comp: &mut || comping::CompId(1),
            tempo: &TEMPO,
            midi_merge,
            input_quantize,
            midi_slot: &|device, _| Some(u16::from(device)),
        })
    }

    /// Key `pitch` held from tick `from` to `to` of the timeline, which is
    /// the clock here (25 frames a tick), through one input.
    fn key(&mut self, pitch: u8, from: u64, to: u64) {
        assert!(self.midi.push(from * 25, 0, [0x90, pitch, 90]));
        assert!(self.midi.push(to * 25, 0, [0x80, pitch, 0]));
    }
}

/// `on_track` after `done`: pitch, start, length by start, and where each ends.
fn after(on_track: &[Item], done: &Done) -> Vec<(Vec<(u8, i64, i64)>, f64)> {
    let mut all = item::Items::default();
    for item in on_track {
        all = all.apply(&ItemAction::AddItem { item: item.clone() }).unwrap();
    }
    for action in &done.actions {
        let actions = match action {
            TakeAction::Item(action) => vec![action.clone()],
            TakeAction::Midi(action) => action.to_item_actions(&all, &TEMPO).unwrap(),
            TakeAction::Lanes { .. } => Vec::new(),
        };
        for action in actions {
            all = all.apply(&action).unwrap();
        }
    }
    all.all()
        .iter()
        .map(|item| {
            let content = midi_item::MidiItem::of(item).unwrap();
            let mut notes: Vec<_> = content.notes.values().map(|note| (note.pitch, note.start, note.length)).collect();
            notes.sort_by_key(|note| (note.1, note.0));
            (notes, item.end())
        })
        .collect()
}

/// Punched from tick 960 to 1920 over an item with a note before, one
/// ringing into it, one in it and one after, a key played in its middle.
fn punched(merge: MidiMerge) -> Vec<(u8, i64, i64)> {
    let mut bench = Bench::new();
    let there = [there(
        0.0,
        2.0,
        &[(40, 0, 400), (41, 480, 960), (42, 1000, 100), (43, 1600, 100), (44, 2000, 100)],
    )];
    let settings = RecordingSettings {
        mode: RecordMode::Punch { start: 0.5, end: 1.0 },
        ..RecordingSettings::default()
    };
    bench.start(&settings, vec![midi_keys(2)], 0.0).unwrap();
    bench.key(60, 1200, 1500);
    bench.play(0, 200);
    let done = bench.stop_into(&there, merge, None);
    assert!(done.takes.is_empty(), "no take of its own");
    let [(notes, end)] = &after(&there, &done)[..] else {
        panic!("one item")
    };
    assert_eq!(*end, 2.0);
    notes.clone()
}

#[test]
fn overdubbed_notes_go_beside_those_there() {
    let all = [
        (40, 0, 400),
        (41, 480, 960),
        (42, 1000, 100),
        (60, 1200, 300),
        (43, 1600, 100),
        (44, 2000, 100),
    ];
    assert_eq!(punched(MidiMerge::Overdub), all);
}

#[test]
fn replace_clears_only_the_punched_range() {
    assert_eq!(
        punched(MidiMerge::Replace),
        [(40, 0, 400), (41, 480, 480), (60, 1200, 300), (44, 2000, 100)]
    );
}

/// The held note is cut where the key went down, not where the punch did,
/// and what was there before and after the key stays.
#[test]
fn touch_replace_clears_only_under_the_keys() {
    let left = [
        (40, 0, 400),
        (41, 480, 720),
        (42, 1000, 100),
        (60, 1200, 300),
        (43, 1600, 100),
        (44, 2000, 100),
    ];
    assert_eq!(punched(MidiMerge::TouchReplace), left);
}

/// The span a key clears is from its strike up to its release: a note
/// struck as it's let go stays, one struck with it goes.
#[test]
fn a_touched_span_holds_its_first_tick_and_not_its_last() {
    let mut bench = Bench::new();
    let there = [there(0.0, 2.0, &[(50, 1199, 1), (51, 1200, 10), (52, 1499, 10), (53, 1500, 10)])];
    bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
    bench.key(60, 1200, 1500);
    bench.play(0, 200);
    let done = bench.stop_into(&there, MidiMerge::TouchReplace, None);
    assert_eq!(after(&there, &done)[0].0, [(50, 1199, 1), (60, 1200, 300), (53, 1500, 10)]);
}

#[test]
fn an_overdub_past_the_items_end_makes_it_longer_and_a_locked_one_is_left() {
    let played = |item: Item| {
        let mut bench = Bench::new();
        bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
        bench.key(60, 1200, 2400);
        bench.play(0, 300);
        let done = bench.stop_into(std::slice::from_ref(&item), MidiMerge::Overdub, None);
        after(&[item], &done)
    };
    assert_eq!(played(there(0.0, 1.0, &[])), [(vec![(60, 1200, 1200)], 1.25)]);
    let mut locked = there(0.0, 1.0, &[]);
    locked.locked = true;
    assert_eq!(played(locked).len(), 2, "a take of its own");
}

/// Building a beat up over a loop: each time round goes into the take the
/// first made.
#[test]
fn a_loop_overdubbed_with_nothing_there_is_one_take() {
    let mut bench = Bench::new();
    let settings = RecordingSettings {
        mode: RecordMode::Loop {
            start: 0.0,
            end: seconds(512),
        },
        ..RecordingSettings::default()
    };
    bench.start(&settings, vec![midi_keys(2)], 0.0).unwrap();
    for (at, pitch) in [(100, 36), (612, 38)] {
        bench.midi.push(at, 0, [0x90, pitch, 100]);
        bench.midi.push(at + 100, 0, [0x80, pitch, 0]);
    }
    for _ in 0..2 {
        bench.play(0, 2);
    }
    let done = bench.stop_into(&[], MidiMerge::Overdub, None);
    assert_eq!(notes(&done), [[(36, 4, 4), (38, 4, 4)]]);
}

#[test]
fn input_quantize_is_kept_as_data_and_restore_played_gives_the_exact_performance() {
    let sixteenths = InputQuantize {
        grid: 240,
        swing: 0.0,
        strength: 1.0,
    };
    let mut bench = Bench::new();
    let there = [there(0.0, 2.0, &[(40, 0, 100)])];
    bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
    bench.key(60, 470, 700);
    bench.key(62, 733, 900);
    bench.key(64, 960, 1000);
    bench.play(0, 200);
    let done = bench.stop_into(&there, MidiMerge::Overdub, Some(sixteenths));
    let mut items = item::Items::default();
    items = items.apply(&ItemAction::AddItem { item: there[0].clone() }).unwrap();
    let mut act = |edit: &midi_item::MidiItemAction| {
        for action in edit.to_item_actions(&items, &TEMPO).unwrap() {
            items = items.apply(&action).unwrap();
        }
        // As the song keeps it: through its data and back.
        let content = midi_item::MidiItem::of(items.get(ItemId(10)).unwrap()).unwrap();
        let mut notes: Vec<_> = content.notes.values().map(|note| (note.pitch, note.start, note.length)).collect();
        notes.sort_by_key(|note| note.1);
        notes
    };
    let mut written = Vec::new();
    for action in &done.actions {
        if let TakeAction::Midi(edit) = action {
            written = act(edit);
        }
    }
    assert_eq!(written, [(40, 0, 100), (60, 480, 230), (62, 720, 167), (64, 960, 40)]);
    let all = midi_item::Target::Notes((0..4).map(midi_item::NoteId).collect());
    // To the grid again, a coarser one with their ends: played is still when it was.
    act(&midi_item::MidiItemAction::Quantize {
        id: ItemId(10),
        notes: all.clone(),
        grid: 960,
        offset: 0,
        strength: 1.0,
        ends: true,
    });
    let restore = midi_item::MidiItemAction::RestorePlayed {
        id: ItemId(10),
        notes: all,
    };
    let restored = act(&restore);
    assert_eq!(restored[1..], [(60, 470, 230), (62, 733, 167), (64, 960, 40)]);
}

/// Pedal, bend and pressure are part of a performance.
#[test]
fn controllers_are_recorded_with_the_notes() {
    let mut bench = Bench::new();
    bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
    bench.midi.push(250, 0, [0xb0, 64, 127]);
    bench.midi.push(500, 0, [0xe0, 0, 0x60]);
    bench.midi.push(600, 0, [0xb0, 123, 0]);
    bench.play(0, 8);
    let done = bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    let content = midi_item::MidiItem::of(items(&done)[0]).unwrap();
    let events: Vec<_> = content.events.values().map(|event| (event.at, event.body.clone())).collect();
    let channel = |message| midi_item::Body::Channel {
        channel: 0,
        message,
        shape: midi_item::CurveShape::Square,
    };
    let (pedal, bend) = (
        midi_item::Message::Controller {
            controller: 64,
            value: 127,
        },
        midi_item::Message::PitchBend { value: 4096 },
    );
    assert_eq!(events, [(10, channel(pedal)), (20, channel(bend))]);
}

/// Nothing armed the recorder; what was played while the song ran is put
/// where it was played, on whole bars.
#[test]
fn what_was_just_played_is_captured_where_it_was_played() {
    let mut bench = Bench::new();
    assert_eq!(
        bench.with_context(&[], MidiMerge::NewTake, None, |context| bench.recorder.capture_recent(
            midi_keys(2),
            0.0,
            context
        )),
        Err(RecordingError::NothingCaptured.into())
    );
    // Struck in the second bar of 4/4 at 120 (3,840 ticks).
    bench.key(60, 4_800, 5_280);
    bench.play(0, 1_000);
    let captured = bench
        .with_context(&[], MidiMerge::NewTake, None, |context| {
            bench.recorder.capture_recent(midi_keys(2), 9.0, context)
        })
        .unwrap();
    assert_eq!(captured.tempo, None);
    let [item] = items(&captured.done)[..] else { panic!("one take") };
    assert_eq!((item.position, item.end()), (2.0, 4.0));
    assert_eq!(notes(&captured.done), [[(60, 960, 480)]]);
}

/// Stopped, there's no place it was played at: it starts at the playhead's
/// bar, its beats the song's though it was played at 90.
#[test]
fn captured_with_the_transport_stopped_its_beats_are_the_songs() {
    let mut bench = Bench::new();
    for beat in 0..8u64 {
        let at = 5_000 + beat * 32_000;
        bench.midi.push(at, 0, [0x90, 60 + beat as u8, 100]);
        bench.midi.push(at + 16_000, 0, [0x80, 60 + beat as u8, 0]);
    }
    for _ in 0..1_100 {
        bench.block(0, false, None);
    }
    let captured = bench
        .with_context(&[], MidiMerge::NewTake, None, |context| {
            bench.recorder.capture_recent(midi_keys(2), 3.0, context)
        })
        .unwrap();
    assert!((captured.tempo.unwrap() - 90.0).abs() < 0.3, "{:?}", captured.tempo);
    let [item] = items(&captured.done)[..] else { panic!("one take") };
    assert_eq!((item.position, item.end()), (2.0, 6.0), "the playhead's bar, and whole ones");
    for (n, (_, start, length)) in notes(&captured.done)[0].iter().enumerate() {
        assert!(
            (start - n as i64 * 960).abs() <= 10 && (length - 480).abs() <= 5,
            "{n}: {start} {length}"
        );
    }
}

#[test]
fn notes_are_seen_as_they_are_recorded() {
    let mut bench = Bench::new();
    bench.midi.push(10, 0, [0x90, 50, 100]);
    bench.play(0, 4);
    assert_eq!(bench.recorder.live_notes(), [], "nothing records");
    bench.start(&RecordingSettings::default(), vec![midi_keys(2)], 0.0).unwrap();
    let from = bench.clock;
    bench.midi.push(from + 480, 0, [0x90, 60, 100]);
    bench.midi.push(from + 960, 0, [0x90, 62, 80]);
    bench.midi.push(from + 1_440, 0, [0x80, 60, 0]);
    bench.play(i64::from(4 * BLOCK), 8);
    let base = seconds(i64::from(4 * BLOCK));
    let live = bench.recorder.live_notes();
    let seen: Vec<_> = live
        .iter()
        .map(|note| (note.pitch, note.start - base, note.end.map(|end| end - base)))
        .collect();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert_eq!((seen[0].0, seen[1].0, seen.len()), (60, 62, 2));
    assert!(near(seen[0].1, 0.01) && near(seen[0].2.unwrap(), 0.03) && near(seen[1].1, 0.02) && seen[1].2.is_none());
    bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    assert_eq!(bench.recorder.live_notes(), []);
}

/// What the armed inputs heard with nothing recording, kept (`seconds` of
/// it) from the first block on.
fn keeping(seconds: u16) -> Bench {
    let bench = Bench::new();
    bench.recorder.keep_before(seconds);
    bench.recorder.listen_to([Input::Audio { channel: 0 }]);
    bench
}

fn captured(bench: &Bench, armed: &[Armed], playhead: f64) -> Result<Done, RecorderError> {
    let with = crate::CaptureContext {
        playhead,
        depth: recording::Depth::Float32,
        folder: bench.folder.path().into(),
        named: &bench.named,
    };
    bench.with_context(&[], MidiMerge::NewTake, None, |context| {
        bench.recorder.capture_audio(armed, &with, context)
    })
}

#[test]
fn audio_just_played_is_a_take_where_it_was_played_as_far_back_as_its_kept() {
    let mut bench = keeping(1);
    bench.play(48_000, 300);
    // Stopped a moment ago: it's still what was played last.
    for _ in 0..10 {
        bench.block(0, false, None);
    }
    let done = captured(&bench, &[vocal(0)], 9.0).unwrap();
    let kept = 48_000 - 10 * u64::from(BLOCK);
    let [item] = items(&done)[..] else { panic!("one take") };
    let start = 48_000 + 76_800 - kept;
    assert_eq!((item.position * 48_000.0).round() as u64, start);
    assert_eq!((item.length * 48_000.0).round() as u64, kept);
    let heard = bench.file("Vocal-01.wav");
    assert_eq!(heard.len() as u64, kept);
    assert_eq!((heard[0], heard.last().copied()), (signal(76_800 - kept), Some(signal(76_799))));
    assert_eq!((done.lost, done.dropped), (0, 0));
}

#[test]
fn audio_played_round_a_loop_is_a_take_a_pass() {
    let mut bench = keeping(60);
    for _ in 0..2 {
        bench.play(0, 100);
    }
    // It had just come round.
    bench.play(0, 3);
    let done = captured(&bench, &[vocal(0)], 0.0).unwrap();
    let placed: Vec<_> = items(&done)
        .iter()
        .map(|item| (item.position, (item.offset * 48_000.0).round() as u64))
        .collect();
    assert_eq!(placed, [(0.0, 0), (0.0, 25_600)]);
    assert_eq!(bench.file("Vocal-01.wav").len(), 51_200);
}

#[test]
fn audio_played_with_the_transport_stopped_starts_at_the_playhead() {
    let mut bench = keeping(60);
    bench.source = |frame| if frame < 20_000 { 0.0 } else { 0.5 };
    for _ in 0..200 {
        bench.block(0, false, None);
    }
    let done = captured(&bench, &[vocal(0)], 3.0).unwrap();
    let [item] = items(&done)[..] else { panic!("one take") };
    assert_eq!((item.position, item.offset), (3.0, 0.0));
    let heard = bench.file("Vocal-01.wav");
    let sound = heard.iter().position(|sample| *sample != 0.0).unwrap();
    assert!(
        sound < 4_800 && heard.len() - sound == 51_200 - 20_000,
        "{sound} of {}",
        heard.len()
    );
}

#[test]
fn what_a_recording_has_is_left_to_it_and_what_was_before_it_is_kept() {
    let mut bench = keeping(60);
    bench.play(0, 100);
    bench
        .start(&RecordingSettings::default(), vec![vocal(0)], 25_600.0 / 48_000.0)
        .unwrap();
    assert_eq!(captured(&bench, &[vocal(0)], 0.0), Err(RecordingError::AlreadyRecording.into()));
    bench.play(25_600, 100);
    bench.stop(Compensation::default(), LanePolicy::LowestFree).unwrap();
    bench.block(0, false, None);
    let done = captured(&bench, &[vocal(0)], 0.0).unwrap();
    let [item] = items(&done)[..] else { panic!("one take") };
    assert_eq!((item.position, (item.length * 48_000.0).round() as u64), (0.0, 25_600));
    assert_eq!(done.media, ["Vocal-02.wav"], "beside the recording's own");
}

#[test]
fn with_nothing_kept_or_nothing_played_no_file_is_left() {
    let mut off = keeping(0);
    off.play(0, 100);
    assert_eq!(captured(&off, &[vocal(0)], 0.0), Err(RecordingError::NothingKept.into()));

    let mut silent = keeping(60);
    silent.source = |_| 0.0;
    silent.play(0, 100);
    assert_eq!(captured(&silent, &[vocal(0)], 0.0), Err(RecordingError::NothingCaptured.into()));
    // Armed a moment ago: none of its own is there.
    assert_eq!(captured(&silent, &[vocal(1)], 0.0), Err(RecordingError::NothingCaptured.into()));
    for bench in [off, silent] {
        assert_eq!(std::fs::read_dir(bench.folder.path()).unwrap().count(), 0);
    }
}

#[test]
fn keeping_what_comes_in_allocates_nothing_on_the_audio_thread_while_it_changes() {
    let mut bench = keeping(1);
    for n in 0..400u16 {
        if n % 100 == 50 {
            bench
                .recorder
                .listen_to([Input::Stereo { channel: 0 }].into_iter().take(usize::from(n / 100 % 2)));
        }
        bench.tap.push(BLOCK, &bench.input);
        bench.rig.clear_inputs(BLOCK);
        let block = Block::new(bench.clock, BLOCK, SampleRate::constant(RATE));
        architect::rt::assert_no_alloc(|| bench.rig.run(&mut bench.capture, &block));
        bench.clock += u64::from(BLOCK);
    }
}
