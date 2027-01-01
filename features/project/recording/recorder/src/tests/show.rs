use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use audio::AudioBuffer;
use show_recording::{Print, Show};

use crate::{
    Disk,
    show::{ShowRecorder, ShowStart, ShowTap, read_show, show_recorder},
};

const RATE: u32 = 48_000;
const BLOCK: u32 = 128;

/// The device, by hand: each block's input is the clock's frame (and, on
/// the second channel, the same less than nothing), and the house plays
/// half of it.
struct Card {
    tap: ShowTap,
    clock: u64,
    input: AudioBuffer,
    out: AudioBuffer,
}

fn value(clock: u64) -> f32 {
    (clock % 8_192) as f32 / 8_192.0
}

impl Card {
    fn plays(&mut self, blocks: u32) {
        for _ in 0..blocks {
            for frame in 0..BLOCK as usize {
                let sample = value(self.clock + frame as u64);
                self.input.channel_mut(0)[frame] = sample;
                self.input.channel_mut(1)[frame] = -sample;
                self.out.channel_mut(0)[frame] = sample / 2.0;
                self.out.channel_mut(1)[frame] = sample / 4.0;
            }
            let (tap, clock) = (&mut self.tap, self.clock);
            let (input, out) = (&self.input, &self.out);
            architect::rt::assert_no_alloc(|| tap.block(clock, BLOCK, input, out));
            self.clock += u64::from(BLOCK);
        }
    }
}

fn card() -> (ShowRecorder, Card) {
    let (recorder, tap) = show_recorder(RATE, Arc::new(Disk));
    let card = Card {
        tap,
        clock: 1_000,
        input: AudioBuffer::new(2, BLOCK),
        out: AudioBuffer::new(2, BLOCK),
    };
    (recorder, card)
}

fn start(folder: &Path) -> ShowStart<'_> {
    ShowStart {
        folder,
        name: "Friday",
        set: "Friday".into(),
        began: 5,
        log: None,
        inputs: vec![(0, "Kick".into()), (1, "Snare".into())],
        prints: vec![Print::House],
        depth: recording::Depth::Float32,
    }
}

fn samples(folder: &Path, file: &str) -> Vec<f32> {
    let mut wave = audio_files::wave::Reader::open(folder.join(file)).unwrap();
    wave.samples::<f32>().map(Result::unwrap).collect()
}

fn lengths(show: &Show) -> Vec<(u64, Option<u64>)> {
    show.pieces.iter().map(|piece| (piece.at, piece.frames)).collect()
}

#[test]
fn every_block_of_the_device_is_in_the_files_from_the_first_and_allocates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (recorder, mut card) = card();
    card.plays(3);
    let folder = recorder.start(start(dir.path()), Instant::now()).unwrap();
    assert!(recorder.start(start(dir.path()), Instant::now()).is_err(), "one at a time");
    let first = card.clock;
    card.plays(100);
    assert_eq!(recorder.look(false, Instant::now()), None);
    let rolling = recorder.rolling().unwrap();
    assert_eq!((rolling.channels, rolling.waits, rolling.dropped), (4, false, 0));
    assert_eq!(recorder.stop().unwrap().unwrap(), folder);
    assert_eq!(recorder.rolling(), None);
    assert!(recorder.stop().is_none());
    card.plays(2);

    let show = read_show(&folder).unwrap();
    let frames = 100 * u64::from(BLOCK);
    assert_eq!(lengths(&show), [(0, Some(frames))]);
    assert_eq!(show.pieces[0].clock, Some(first));
    assert_eq!(show.frame_of(first + 77), Some(77));
    let files: Vec<&str> = show.pieces[0].files.iter().map(|file| file.file.as_str()).collect();
    assert_eq!(files, ["Kick-01.wav", "Snare-01.wav", "House-01.wav"]);
    let expected: Vec<f32> = (first..first + frames).map(value).collect();
    assert_eq!(samples(&folder, files[0]), expected);
    assert_eq!(samples(&folder, files[1])[5], -expected[5]);
    assert_eq!(
        samples(&folder, files[2])[10..12],
        [expected[5] / 2.0, expected[5] / 4.0],
        "the house is one stereo file"
    );
    assert!(!folder.join(".session-recording").exists(), "whole, it needs no log");
}

#[test]
fn a_second_show_of_the_day_has_a_folder_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (recorder, mut card) = card();
    let mut folders = Vec::new();
    for _ in 0..2 {
        folders.push(recorder.start(start(dir.path()), Instant::now()).unwrap());
        card.plays(4);
        recorder.stop().unwrap().unwrap();
    }
    assert_ne!(folders[0], folders[1]);
    let show = read_show(&folders[1]).unwrap();
    assert_eq!(lengths(&show), [(0, Some(4 * u64::from(BLOCK)))], "nothing of the first");
}

#[test]
fn a_device_loss_leaves_one_marked_gap_and_the_file_continues() {
    let dir = tempfile::tempdir().unwrap();
    let (recorder, mut card) = card();
    let began = Instant::now();
    let folder = recorder.start(start(dir.path()), began).unwrap();
    card.plays(10);
    recorder.look(false, began);
    // Gone, and looked at a few times before it's back.
    recorder.look(true, began + Duration::from_millis(100));
    recorder.look(true, began + Duration::from_secs(1));
    assert!(recorder.rolling().unwrap().waits);
    recorder.look(false, began + Duration::from_secs(2));
    assert!(!recorder.rolling().unwrap().waits);
    let back = card.clock;
    card.plays(20);
    recorder.look(false, began + Duration::from_secs(3));
    recorder.stop().unwrap().unwrap();

    let show = read_show(&folder).unwrap();
    let (first, second) = (10 * u64::from(BLOCK), 20 * u64::from(BLOCK));
    let later = first + 2 * u64::from(RATE);
    assert_eq!(lengths(&show), [(0, Some(first)), (later, Some(second))]);
    assert_eq!(show.frame_of(back + 3), Some(later + 3));
    let names = |piece: usize| show.pieces[piece].files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>();
    assert_eq!(names(0), names(1));
    let again = samples(&folder, &show.pieces[1].files[0].file);
    assert_eq!(again[0], value(back), "from its very first frame");
}

#[test]
fn a_clock_that_skipped_is_silence_so_the_show_stays_in_time() {
    let dir = tempfile::tempdir().unwrap();
    let (recorder, mut card) = card();
    let folder = recorder.start(start(dir.path()), Instant::now()).unwrap();
    let first = card.clock;
    card.plays(1);
    card.clock += 300;
    card.plays(1);
    recorder.stop().unwrap().unwrap();
    let show = read_show(&folder).unwrap();
    let block = u64::from(BLOCK);
    assert_eq!(lengths(&show), [(0, Some(2 * block + 300))]);
    assert_eq!(show.pieces[0].gaps, [(block, 300)]);
    let kick = samples(&folder, "Kick-01.wav");
    assert!(kick[BLOCK as usize..BLOCK as usize + 300].iter().all(|sample| *sample == 0.0));
    let after = block + 300 + 9;
    assert_eq!(kick[after as usize], value(first + after));
}

#[test]
fn a_killed_show_recording_recovers_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let (recorder, mut card) = card();
    let folder = recorder.start(start(dir.path()), Instant::now()).unwrap();
    card.plays(400);
    recorder.look(false, Instant::now());
    assert!(read_show(&folder).is_err(), "it's being recorded: nobody touches it");
    // What the disk has the moment the power goes: a copy of the folder,
    // once all of it that is brought up to date there was: 4 times 12,032.
    let log = folder.join(".session-recording");
    let waited = Instant::now();
    while std::fs::read_to_string(&log).unwrap().lines().count() < 5 {
        assert!(
            waited.elapsed() < Duration::from_secs(20),
            "the writer never brought its files up to date"
        );
        std::thread::yield_now();
    }
    let killed = dir.path().join("killed");
    std::fs::create_dir(&killed).unwrap();
    for file in std::fs::read_dir(&folder).unwrap().flatten() {
        std::fs::copy(file.path(), killed.join(file.file_name())).unwrap();
    }
    let show = read_show(&killed).unwrap();
    assert!(!show.cut_short());
    let whole = show.pieces[0].frames.unwrap();
    assert_eq!(whole, 4 * 12_032);
    let kick = samples(&killed, "Kick-01.wav");
    assert_eq!(kick.len() as u64, whole);
    assert_eq!(kick[whole as usize - 1], value(show.pieces[0].clock.unwrap() + whole - 1));
    assert_eq!(read_show(&killed).unwrap(), show, "once");
    recorder.stop().unwrap().unwrap();
}

#[test]
fn a_folder_that_cant_be_made_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a file");
    std::fs::write(&file, "").unwrap();
    let (recorder, _card) = card();
    let why = recorder.start(start(&file), Instant::now()).unwrap_err();
    assert!(why.to_string().contains("a file"), "{why}");
    assert_eq!(recorder.rolling(), None);
}
