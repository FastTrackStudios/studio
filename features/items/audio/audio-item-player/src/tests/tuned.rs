//! Takes whose notes are tuned: what's heard is the take as it's tuned, to
//! the sample, however the item reads it; made once, and with nothing
//! allocated on the audio thread.

use std::{
    f64::consts::TAU,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use architect::rt::assert_no_alloc;
use audio::Audio;
use audio_item::{AudioItem, Guide};
use item::{Item, ItemId, KindPlayer as _};
use media::{Decoded, FakeMediaStore, Frames, MediaInfo, Shape, Source, Window};
use processor::{Format, Processor, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};
use vocal_tuning::{FakeTuner, NoteEdit, Tuning};
use vocal_tuning_dsp::{Heard, Plan};

use crate::{AudioItemPlayer, AudioItems, Clip, Room, Tuned, clip};

const HZ: u32 = 48_000;
const RATE: SampleRate = SampleRate::constant(HZ);
const BLOCK: u32 = 160;

/// A second and a half of a voice-like tone at 220 Hz, quiet either side.
static SUNG: LazyLock<Arc<Decoded>> = LazyLock::new(|| {
    let samples = (0..72_000)
        .map(|n| {
            let level = ((n.min(72_000 - n) as f64 - 4_800.0) / 2_400.0).clamp(0.0, 1.0);
            let sample = (1..12)
                .map(|h| (TAU * 220.0 * f64::from(h) * f64::from(n) / f64::from(HZ)).sin() / f64::from(h))
                .sum::<f64>();
            (0.2 * level * sample) as f32
        })
        .collect();
    Arc::new(Decoded::new(HZ, HZ, vec![samples]))
});

/// It, a semitone and a half up.
static TUNING: LazyLock<Tuning> = LazyLock::new(|| {
    let mut notes = Heard::listen(SUNG.channel(0), f64::from(HZ)).notes();
    assert_eq!(notes.len(), 1, "one note is sung");
    notes.iter_mut().for_each(|note| {
        note.edit = NoteEdit {
            shift: 1.5,
            ..NoteEdit::NONE
        }
    });
    // As it's kept with the item, to the digits written.
    Tuning::from_data(&Tuning { notes, bypass: false }.write_into(&item::KindData::new())).expect("its notes")
});

static PLAN: LazyLock<Arc<Plan>> = LazyLock::new(|| Arc::new(Plan::new(&Heard::listen(SUNG.channel(0), f64::from(HZ)), &TUNING)));

/// The whole take tuned.
static HEARD: LazyLock<Vec<f32>> = LazyLock::new(|| PLAN.render_whole(SUNG.channel(0)));

/// The take's item, playing it all from the start of the timeline.
fn item() -> Item {
    let mut item = AudioItem::new("lead.wav").item(ItemId(1), TrackId(1), 0.0, 1.5);
    item.data = TUNING.write_into(&item.data);
    item
}

fn tuned(item: &Item, source: impl Into<Source>) -> Clip {
    let source = source.into();
    let mut clip = clip(item, RATE, |_| Some(source.clone())).expect("it plays");
    clip.tuned = Some(Tuned {
        take: PLAN.clone(),
        room: Arc::new(Room::new()),
    });
    clip
}

/// Blocks of `processor` from `from` until `until`, its left channel.
fn play(processor: &mut dyn Processor, from: i64, until: i64, mut between: impl FnMut()) -> Vec<f32> {
    let mut rig = Rig::new(
        &*processor,
        &Format {
            max_frames: BLOCK,
            channels: 2,
            events: 8,
        },
    );
    let mut block = Block::new(0, BLOCK, RATE);
    let mut heard = Vec::with_capacity((until - from) as usize + BLOCK as usize);
    let mut at = from;
    while at < until {
        rig.clear_inputs(BLOCK);
        let event = TimelineEvent {
            offset: 0,
            position: Samples(at),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        };
        assert!(rig.input::<Timeline>(0).expect("a timeline").push(event));
        assert_no_alloc(|| rig.run(processor, &block));
        heard.extend_from_slice(&rig.output::<Audio>(0).expect("audio out").channel(0)[..BLOCK as usize]);
        between();
        block = block.next();
        at += i64::from(BLOCK);
    }
    heard
}

fn heard_of(clip: Clip, from: i64, until: i64) -> Vec<f32> {
    let (controller, mut processor) = AudioItemPlayer::pair();
    controller.play([clip]);
    play(&mut processor, from, until, || {})
}

/// Frames of a decoded take, as a file gives them.
struct File(Arc<Decoded>);

impl Frames for File {
    fn channels(&self) -> usize {
        1
    }
    fn rate(&self) -> u32 {
        HZ
    }
    fn frames(&self) -> u64 {
        self.0.frames() as u64
    }
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let samples = self.0.channel(0).get(from as usize..).unwrap_or(&[]);
        into.iter_mut().zip(samples).map(|(x, sample)| *x = *sample).count()
    }
}

#[test]
fn a_tuned_take_plays_to_the_sample_what_it_renders_wherever_playing_starts_and_allocates_nothing() {
    let (whole, part) = (
        heard_of(tuned(&item(), SUNG.clone()), 0, 72_000),
        heard_of(tuned(&item(), SUNG.clone()), 30_001, 40_000),
    );
    assert_eq!(whole[..72_000], HEARD[..]);
    assert_eq!(part[..], HEARD[30_001..30_001 + part.len()]);
    assert!(
        whole.iter().zip(SUNG.channel(0)).any(|(tuned, sung)| (tuned - sung).abs() > 0.05),
        "it isn't the recording"
    );
}

#[test]
fn an_item_trimmed_and_moved_plays_the_same_notes() {
    let mut trimmed = item();
    (trimmed.position, trimmed.offset, trimmed.length) = (1.0, 0.5, 0.5);
    let heard = heard_of(tuned(&trimmed, SUNG.clone()), 48_000, 72_000);
    assert_eq!(heard[..], HEARD[24_000..48_000]);
}

#[test]
fn a_looped_item_plays_the_take_tuned_every_time_round() {
    let mut looped = item();
    (looped.loop_source, looped.length) = (true, 4.0);
    let heard = heard_of(tuned(&looped, SUNG.clone()), 0, 192_000);
    for (n, sample) in heard.iter().enumerate() {
        assert_eq!(*sample, HEARD[n % 72_000], "frame {n}");
    }
}

#[test]
fn a_varispeed_reads_between_the_tuned_samples() {
    let mut fast = item();
    (fast.rate, fast.preserve_pitch, fast.length) = (1.5, false, 1.0);
    let heard = heard_of(tuned(&fast, SUNG.clone()), 0, 47_000);
    for (n, sample) in heard.iter().enumerate() {
        let at = n as f64 * 1.5;
        let (below, frac) = (at as usize, at.fract() as f32);
        let expected = HEARD[below] + (HEARD[below + 1] - HEARD[below]) * frac;
        assert!((sample - expected).abs() < 1e-6, "frame {n}: {sample} for {expected}");
    }
}

#[test]
fn a_rate_that_keeps_its_pitch_stretches_the_tuned_take() {
    // The same item playing a file of the tuned take is what it should be.
    let mut slow = item();
    (slow.rate, slow.preserve_pitch, slow.length) = (0.8, true, 1.5);
    let file = Arc::new(Decoded::new(HZ, HZ, vec![HEARD.clone()]));
    let expected = heard_of(clip(&slow, RATE, |_| Some(file.clone())).expect("it plays"), 0, 72_000);
    assert_eq!(heard_of(tuned(&slow, SUNG.clone()), 0, 72_000), expected);
}

#[test]
fn a_tuned_take_stretches_by_its_own_sound_not_by_its_guides() {
    // Another mic of the same take: a guide as recorded, not as tuned.
    let mut slow = item();
    (slow.rate, slow.preserve_pitch, slow.length) = (0.8, true, 1.5);
    let mut guided = slow.clone();
    let mut audio = AudioItem::from_data(&slow.data).expect("audio");
    audio.guide = Some(Guide {
        source: "room.wav".into(),
        later: 0.002,
    });
    guided.data = audio.write_into(&slow.data);
    let clip = tuned(&guided, SUNG.clone());
    assert!(clip.guide.is_some(), "it has one");
    assert_eq!(heard_of(clip, 0, 72_000), heard_of(tuned(&slow, SUNG.clone()), 0, 72_000));
}

#[test]
fn a_streamed_take_plays_to_the_sample_what_a_decoded_one_does() {
    let info = MediaInfo {
        source_rate: HZ,
        rate: HZ,
        channels: 1,
        frames: 72_000,
    };
    let shape = Shape {
        head: 4_800,
        ring: 24_000,
        behind: 4_800,
    };
    let window = Arc::new(Window::open(info, &mut File(SUNG.clone()), 0, shape));
    let mut scratch = Vec::new();
    let (controller, mut processor) = AudioItemPlayer::pair();
    controller.play([tuned(&item(), Source::Streamed(window.clone()))]);
    let heard = play(&mut processor, 0, 72_000, || {
        while window.fill(&mut File(SUNG.clone()), &mut scratch, 4_800) > 0 {}
    });
    assert_eq!(window.underruns(), 0);
    assert_eq!(heard[..72_000], HEARD[..]);
}

/// Following a document: as recorded until the take's been heard, tuned
/// from the next follow, and nothing asked again for an edit elsewhere.
#[test]
fn an_item_plays_tuned_once_its_take_has_been_heard_and_is_asked_about_once() {
    let store = FakeMediaStore::new();
    store
        .on_stream(|_, _, _| None)
        .on_load_later(|_| media::Loading::Ready)
        .on_audio(|_| Some(SUNG.clone()));
    let (asked, tuner) = (Arc::new(AtomicUsize::new(0)), FakeTuner::new());
    tuner.on_take({
        let asked = asked.clone();
        move |source, tuning, rate| {
            assert_eq!((source.0.as_str(), &tuning, rate), ("lead.wav", &*TUNING, HZ));
            // Still being heard, the first time.
            (asked.fetch_add(1, Ordering::Relaxed) > 0).then(|| PLAN.clone() as Arc<dyn vocal_tuning::TunedTake>)
        }
    });
    let items = AudioItems {
        media: Arc::new(store),
        rate: RATE,
        keep_pitch: Default::default(),
        tuner: Arc::new(tuner),
    };
    let (mut processor, follower) = items.player();
    let (tempo, timebases) = (tempo_map::TempoMap::default(), timebase::Timebases::default());
    let song = item::Song::new(&tempo, &timebases);
    let mut item = item();
    let mut heard = |item: &Item| {
        follower.follow(&[item], &song);
        play(&mut *processor, 24_000, 28_800, || {})
    };
    assert_eq!(heard(&item)[..], SUNG.channel(0)[24_000..28_800], "as recorded meanwhile");
    assert_eq!(heard(&item)[..], HEARD[24_000..28_800]);
    item.fade_out = item::Fade::linear(0.01);
    assert_eq!(heard(&item)[..], HEARD[24_000..28_800]);
    assert_eq!(asked.load(Ordering::Relaxed), 2, "its notes are the same");
    // Heard as recorded again: nothing's asked at all.
    item.data = Tuning {
        bypass: true,
        ..TUNING.clone()
    }
    .write_into(&item.data);
    assert_eq!(heard(&item)[..], SUNG.channel(0)[24_000..28_800]);
    assert_eq!(asked.load(Ordering::Relaxed), 2);
}

/// A song that plays as it opens: an item stretched by a guide that isn't
/// loaded yet is silent, as one whose own sound isn't, and then starts as it
/// always does. One whose guide can't be had, or that's playing already,
/// plays by its own sound.
#[test]
fn an_item_waits_for_its_guide_and_starts_as_it_always_does() {
    use media::Loading;
    let guided = {
        let mut slow = Item::new(ItemId(1), TrackId(1), audio_item::KIND, 0.0, 1.5);
        (slow.rate, slow.preserve_pitch) = (0.8, true);
        let mut audio = AudioItem::new("lead.wav");
        audio.guide = Some(Guide {
            source: "room.wav".into(),
            later: 0.0,
        });
        slow.data = audio.to_data();
        slow
    };
    let alone = Item {
        data: AudioItem::new("lead.wav").to_data(),
        ..guided.clone()
    };
    // Another take of the same, its turns at other times.
    let room: Arc<Decoded> = Arc::new(Decoded::new(
        HZ,
        HZ,
        vec![SUNG.channel(0).iter().rev().map(|sample| sample * sample).collect()],
    ));
    let player = |guide: Arc<Mutex<Loading>>| {
        let (store, room) = (FakeMediaStore::new(), room.clone());
        store
            .on_stream(|_, _, _| None)
            .on_load_later(move |source| {
                if source.0 == "room.wav" {
                    guide.lock().unwrap().clone()
                } else {
                    Loading::Ready
                }
            })
            .on_audio(move |source| Some(if source.0 == "room.wav" { room.clone() } else { SUNG.clone() }));
        AudioItems {
            media: Arc::new(store),
            rate: RATE,
            keep_pitch: Default::default(),
            tuner: Arc::new(FakeTuner::new()),
        }
        .player()
    };
    let (tempo, timebases) = (tempo_map::TempoMap::default(), timebase::Timebases::default());
    let song = item::Song::new(&tempo, &timebases);
    let heard = |guide: Loading, items: &[&Item]| {
        let (mut processor, follower) = player(Arc::new(Mutex::new(guide)));
        for item in items {
            follower.follow(&[item], &song);
        }
        play(&mut *processor, 0, 48_000, || {})
    };
    let (ready, unguided) = (heard(Loading::Ready, &[&guided]), heard(Loading::Ready, &[&alone]));
    assert_ne!(ready, unguided, "the guide is heard");
    let failed = Loading::Failed {
        why: media::MediaError::NotFound { id: "room.wav".into() },
    };
    assert_eq!(heard(failed, &[&guided]), unguided);
    assert_eq!(heard(Loading::Pending, &[&alone, &guided]), unguided, "it goes on");
    // Stretched otherwise by an edit too: it never stops for its guide.
    let edited = Item {
        rate: 0.9,
        ..guided.clone()
    };
    let sounds = heard(Loading::Pending, &[&alone, &edited]).iter().any(|sample| *sample != 0.0);
    assert!(sounds, "it goes on");

    let guide = Arc::new(Mutex::new(Loading::Pending));
    let (mut processor, follower) = player(guide.clone());
    follower.follow(&[&guided], &song);
    assert!(play(&mut *processor, 0, 48_000, || {}).iter().all(|sample| *sample == 0.0));
    *guide.lock().unwrap() = Loading::Ready;
    follower.follow(&[&guided], &song);
    assert_eq!(play(&mut *processor, 0, 48_000, || {}), ready);
}

/// The note sung `seconds` later than it was.
fn moved(seconds: f64) -> Arc<Plan> {
    moved_in(&SUNG, seconds)
}

fn moved_in(sung: &Decoded, seconds: f64) -> Arc<Plan> {
    let heard = Heard::listen(sung.channel(0), f64::from(HZ));
    let mut notes = heard.notes();
    for note in &mut notes {
        note.edit = NoteEdit {
            shift: 1.5,
            start: seconds,
            end: seconds,
            ..NoteEdit::NONE
        };
    }
    Arc::new(Plan::new(&heard, &Tuning { notes, bypass: false }))
}

/// Locate `item`, of `sung` played as `plan`, to `from` and play on: nothing
/// is missed once it has landed, and it's what the decoded take plays.
fn plays_on_streamed(item: &Item, sung: &Arc<Decoded>, plan: &Arc<Plan>, from: i64) {
    let playing = |source: Source| {
        let mut clip = tuned(item, source);
        clip.tuned.as_mut().expect("tuned").take = plan.clone();
        clip
    };
    let info = MediaInfo {
        source_rate: HZ,
        rate: HZ,
        channels: 1,
        frames: sung.frames() as u64,
    };
    let shape = Shape {
        head: 4_800,
        ring: 24_000,
        behind: 4_800,
    };
    let way = media::Way {
        reversed: item.reversed,
        looped: item.loop_source,
    };
    let first = if item.reversed { info.frames - 1 } else { 0 };
    let window = Arc::new(Window::open_way(info, &mut File(sung.clone()), first, shape, way));
    let (controller, mut processor) = AudioItemPlayer::pair();
    controller.play([playing(Source::Streamed(window.clone()))]);
    let mut scratch = Vec::new();
    let mut fill = || while window.fill(&mut File(sung.clone()), &mut scratch, 4_800) > 0 {};
    // Landed: the reader comes to it.
    play(&mut processor, from, from + i64::from(BLOCK), &mut fill);
    let landing = window.underruns();
    let heard = play(&mut processor, from, from + 24_000, &mut fill);
    assert_eq!(window.underruns(), landing, "{way:?} from {from}");
    assert!(
        heard == heard_of(playing(sung.clone().into()), from, from + 24_000),
        "{way:?} from {from}"
    );
    assert!(heard.iter().any(|sample| sample.abs() > 0.05), "it's the note");
}

/// What's read to play a frame of a note moved in time is somewhere else in
/// the file: a locate into the middle of it, streamed, has that read first,
/// whichever way it plays and however many times round.
#[test]
fn a_streamed_item_backwards_or_looped_plays_on_in_a_moved_note() {
    let backwards = Item { reversed: true, ..item() };
    let looped = Item {
        loop_source: true,
        length: 4.0,
        ..item()
    };
    for (item, plan, from) in [
        (&backwards, moved(-0.05), 24_000),
        (&backwards, moved(0.05), 24_000),
        (&looped, moved(0.05), 112_000),
        (&looped, moved(-0.05), 112_000),
    ] {
        plays_on_streamed(item, &SUNG, &plan, from);
    }
}

/// A locate to just before a note that's heard later than it was sung (and,
/// backwards, to just after one heard earlier) misses none of it: what's
/// read for it is on the other side of where playing started.
#[test]
fn a_streamed_item_started_just_before_a_moved_note_misses_none_of_it() {
    let quiet = [0.0; 24_000];
    let sung = Arc::new(Decoded::new(HZ, HZ, vec![[&quiet, SUNG.channel(0), &quiet].concat()]));
    let frames = sung.frames() as i64;
    let forwards = Item { length: 2.5, ..item() };
    let backwards = Item {
        reversed: true,
        ..forwards.clone()
    };
    // Where a frame of the plan starts being read from elsewhere.
    let read = |plan: &Plan, at: i64| {
        let mut from = at;
        plan.render(at, &mut [0.0], &mut [0.0; 9_000], |first, _| from = first);
        from
    };
    let later = moved_in(&sung, 0.05);
    let turn = (0..frames).find(|at| at - read(&later, *at) > 2_000).expect("it's moved");
    assert!(turn > 10_000, "past what's read as it opens: {turn}");
    plays_on_streamed(&forwards, &sung, &later, turn - 480);

    let sooner = moved_in(&sung, -0.05);
    let turn = (0..frames).rev().find(|at| read(&sooner, *at) - at > 2_000).expect("it's moved");
    assert!(turn < frames - 10_000, "past what's read as it opens: {turn}");
    plays_on_streamed(&backwards, &sung, &sooner, frames - 1 - (turn + 480));
}
