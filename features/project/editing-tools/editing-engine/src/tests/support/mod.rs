//! What the engine's tests hear: media held in memory, made by the test
//! (clicks, plucks and noise bursts; no files, no sample packs).

#![allow(dead_code)]

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use media::{Decoded, MediaError, MediaId, MediaInfo, MediaStore, MediaStoreRef};

pub const RATE: u32 = 48_000;

/// Media a test made, by id.
#[derive(Default)]
pub struct Memory {
    held: Mutex<BTreeMap<MediaId, Arc<Decoded>>>,
}

impl Memory {
    pub fn with(media: impl IntoIterator<Item = (&'static str, Vec<f32>)>) -> MediaStoreRef {
        Memory::with_channels(media.into_iter().map(|(id, samples)| (id, vec![samples])))
    }

    /// What `there` holds of `ids`, and `more`.
    pub fn beside(there: &MediaStoreRef, ids: &[&str], more: impl IntoIterator<Item = (&'static str, Vec<f32>)>) -> MediaStoreRef {
        let mut held: BTreeMap<MediaId, Arc<Decoded>> = BTreeMap::new();
        for id in ids {
            held.insert(MediaId::from(*id), there.audio(MediaId::from(*id)).expect("held"));
        }
        for (id, samples) in more {
            held.insert(MediaId::from(id), Arc::new(Decoded::new(RATE, RATE, vec![samples])));
        }
        Arc::new(Memory { held: Mutex::new(held) })
    }

    pub fn with_channels(media: impl IntoIterator<Item = (&'static str, Vec<Vec<f32>>)>) -> MediaStoreRef {
        let memory = Memory::default();
        {
            let mut held = memory.held.lock().unwrap();
            for (id, channels) in media {
                held.insert(MediaId::from(id), Arc::new(Decoded::new(RATE, RATE, channels)));
            }
        }
        Arc::new(memory)
    }
}

impl MediaStore for Memory {
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        self.held
            .lock()
            .unwrap()
            .get(&id)
            .map(|d| d.info)
            .ok_or(MediaError::NotFound { id })
    }

    fn audio(&self, id: MediaId) -> Option<Arc<Decoded>> {
        self.held.lock().unwrap().get(&id).cloned()
    }

    fn set_folder(&self, _folder: String) {}

    /// Held whole: nothing streams.
    fn stream(&self, _id: MediaId, _from: u64, _way: media::Way) -> Option<Arc<media::Window>> {
        None
    }

    fn underruns(&self) -> u64 {
        0
    }

    fn availability(&self, id: MediaId) -> media::Availability {
        if self.held.lock().unwrap().contains_key(&id) {
            media::Availability::Here
        } else {
            media::Availability::Offline
        }
    }

    fn read(&self, id: MediaId) -> Result<Box<dyn media::Frames>, MediaError> {
        let decoded = self.audio(id.clone()).ok_or(MediaError::NotFound { id })?;
        let channels = (0..decoded.channel_count()).map(|n| decoded.channel(n).to_vec()).collect();
        Ok(Box::new(media::Planar {
            rate: decoded.info.rate,
            channels,
        }))
    }

    fn load_later(&self, id: MediaId) -> media::Loading {
        media::load_now(self, id)
    }

    fn on_loaded(&self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) {}

    fn loads_pending(&self) -> usize {
        0
    }

    fn loads_ended(&self) -> u64 {
        0
    }

    fn wait_loaded(&self, _most: std::time::Duration) -> bool {
        true
    }
}

/// A small deterministic noise (xorshift), -1..1.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Noise {
        Noise(seed.max(1))
    }

    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

/// `seconds` of silence (with a hiss under -80 dB, so nothing is exactly 0).
pub fn silence(seconds: f64, seed: u64) -> Vec<f32> {
    let mut noise = Noise::new(seed);
    (0..(seconds * f64::from(RATE)) as usize).map(|_| noise.next() * 1e-4).collect()
}

/// A struck sound added at `at` seconds: a sharp attack (a 1 ms noise
/// click) into a decaying sine of `hz`, `peak` loud, `decay` seconds to
/// fall 60 dB.
pub fn strike(into: &mut [f32], at: f64, hz: f64, peak: f32, decay: f64, seed: u64) {
    let start = (at * f64::from(RATE)).round() as usize;
    let mut noise = Noise::new(seed);
    let length = (decay * f64::from(RATE)) as usize;
    for n in 0..length {
        let Some(out) = into.get_mut(start + n) else { break };
        let t = n as f64 / f64::from(RATE);
        let envelope = (-6.9 * t / decay).exp() as f32;
        let click = if n < 48 { noise.next() * (1.0 - n as f32 / 48.0) } else { 0.0 };
        *out += peak * envelope * ((2.0 * std::f64::consts::PI * hz * t).sin() as f32 * 0.8 + click * 0.6);
    }
}
