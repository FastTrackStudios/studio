//! A song a test makes: tracks of generated stereo, mixed as the solo
//! buttons would (the master sums every track, or the soloed ones), a
//! point being its track's own signal.

#![allow(dead_code)]

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use marker::Marks;
use render::{Hears, Mixdown, Mixing, SongNow};
use track::{Track, TrackId, Tracks};

pub const RATE: u32 = 48_000;

pub struct Tones {
    tracks: Vec<(Track, Vec<f32>)>,
    pub marks: Marks,
    pub folder: String,
    pub key: AtomicU64,
    media: Mutex<Vec<String>>,
}

impl Tones {
    /// `tracks` of interleaved stereo at [`RATE`].
    pub fn new(tracks: Vec<(Track, Vec<f32>)>, marks: Marks, folder: &str) -> Arc<Tones> {
        Arc::new(Tones {
            tracks,
            marks,
            folder: folder.to_string(),
            key: AtomicU64::new(1),
            media: Mutex::default(),
        })
    }

    /// Tracks of a second of silence each.
    pub fn silent(ids: &[TrackId]) -> Arc<Tones> {
        Tones::new(
            ids.iter()
                .map(|id| (Track::new(*id, format!("Track {}", id.0)), vec![0.0; 2 * RATE as usize]))
                .collect(),
            Marks::default(),
            ".",
        )
    }

    /// The sound files the song plays, as it names them.
    pub fn plays(&self, media: &[&str]) {
        *self.media.lock().unwrap() = media.iter().map(|file| (*file).to_owned()).collect();
    }

    /// Something in the song changed.
    pub fn edit(&self) {
        self.key.fetch_add(1, Ordering::SeqCst);
    }

    fn mixed(&self, hears: &Hears) -> Vec<f32> {
        let heard: Vec<&Vec<f32>> = match hears {
            Hears::Master => self.tracks.iter().map(|(_, s)| s).collect(),
            Hears::Solo { tracks } => self.tracks.iter().filter(|(t, _)| tracks.contains(&t.id)).map(|(_, s)| s).collect(),
            Hears::Version { silent, .. } => self
                .tracks
                .iter()
                .filter(|(t, _)| !silent.contains(&t.id))
                .map(|(_, s)| s)
                .collect(),
            Hears::Point { point } => self.tracks.iter().filter(|(t, _)| t.id == point.track).map(|(_, s)| s).collect(),
        };
        let longest = heard.iter().map(|s| s.len()).max().unwrap_or(0);
        let mut out = vec![0.0_f32; longest];
        for s in heard {
            out.iter_mut().zip(s).for_each(|(o, x)| *o += x);
        }
        out
    }
}

struct Playing {
    samples: Vec<f32>,
    at: usize,
}

impl Mixing for Playing {
    fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String> {
        for _ in 0..frames {
            out.push(self.samples.get(self.at).copied().unwrap_or(0.0));
            out.push(self.samples.get(self.at + 1).copied().unwrap_or(0.0));
            self.at += 2;
        }
        Ok(())
    }
}

impl Mixdown for Tones {
    fn rate(&self) -> u32 {
        RATE
    }

    fn song(&self) -> SongNow {
        let items_end = self
            .tracks
            .iter()
            .map(|(_, s)| s.len() as f64 / 2.0 / f64::from(RATE))
            .fold(0.0, f64::max);
        SongNow {
            title: "Song".into(),
            folder: self.folder.clone(),
            tracks: Tracks::from_tracks(self.tracks.iter().map(|(t, _)| t.clone())),
            marks: self.marks.clone(),
            items_end,
            longer: Vec::new(),
            selection: None,
            media: self.media.lock().unwrap().clone(),
            key: self.key.load(Ordering::SeqCst),
        }
    }

    fn sound_file(&self, path: &str, rate: u32) -> Result<Vec<f32>, String> {
        assert_eq!(rate, RATE, "a test's files are at the mix's rate");
        crate::files::read_float(&crate::files::on_disk(&self.folder, path)).map_err(|why| why.to_string())
    }

    fn start(&self, hears: &Hears, from: f64, _upto: f64) -> Result<Box<dyn Mixing>, String> {
        let at = 2 * (from * f64::from(RATE)).round().max(0.0) as usize;
        Ok(Box::new(Playing {
            samples: self.mixed(hears),
            at,
        }))
    }
}

/// A decaying stereo tone of `hz` at `peak`, `seconds` long, from `at`.
pub fn tone(hz: f64, peak: f64, at: f64, seconds: f64, length: f64) -> Vec<f32> {
    let mut out = vec![0.0_f32; 2 * (length * f64::from(RATE)) as usize];
    let start = (at * f64::from(RATE)) as usize;
    for n in 0..(seconds * f64::from(RATE)) as usize {
        let t = n as f64 / f64::from(RATE);
        let s = (peak * (std::f64::consts::TAU * hz * t).sin() * (-3.0 * t).exp()) as f32;
        if let Some(frame) = out.get_mut(2 * (start + n)..2 * (start + n) + 2) {
            frame[0] = s;
            frame[1] = s * 0.5;
        }
    }
    out
}
