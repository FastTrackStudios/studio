//! A run of the mix, and how it's written.

use crate::{Depth, StreamError, code};

/// Where the song is from one frame on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Home's device frame it's heard from.
    pub clock: u64,
    /// The song's sample on that frame, and how far past it.
    pub position: f64,
    /// Samples of the song a frame; 0 when stopped.
    pub rate: f64,
}

impl Place {
    /// The place on the frame `clock`, at or after this one.
    #[must_use]
    pub fn at(&self, clock: u64) -> Place {
        let on = clock.saturating_sub(self.clock) as f64;
        Place {
            clock,
            position: self.position + on * self.rate,
            rate: self.rate,
        }
    }
}

/// A run of the mix on home's device clock.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Packet {
    /// The first frame. One that isn't where the last packet ended says
    /// home itself lost sound in between.
    pub clock: u64,
    /// Where the song is, at each change: what the last one says holds until
    /// the next, over packets too.
    pub places: Vec<Place>,
    /// Interleaved stereo.
    pub samples: Vec<f32>,
}

impl Packet {
    /// The most bytes one is written in: a longer one is refused unread.
    pub const MOST_BYTES: usize = 256 * 1024;
    /// The most changes of place one holds.
    pub const MOST_PLACES: usize = 255;

    #[must_use]
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// The frame after its last.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.clock + self.frames() as u64
    }

    /// Its first `frames` frames, and the rest.
    #[must_use]
    pub fn split(mut self, frames: usize) -> (Packet, Packet) {
        let frames = frames.min(self.frames());
        let clock = self.clock + frames as u64;
        let second = Packet {
            clock,
            places: self.places.split_off(self.places.partition_point(|place| place.clock < clock)),
            samples: self.samples.split_off(frames * 2),
        };
        (self, second)
    }

    /// Write it onto the end of `out`. Changes of place past
    /// [`Self::MOST_PLACES`] are left out, the oldest first: the last is
    /// what holds from there on.
    ///
    /// # Panics
    ///
    /// When it holds more than [`code::MOST_FRAMES`].
    pub fn write(&self, depth: Depth, out: &mut Vec<u8>) {
        let places = &self.places[self.places.len().saturating_sub(Self::MOST_PLACES)..];
        out.extend((self.frames() as u16).to_le_bytes());
        out.push(places.len() as u8);
        out.extend(self.clock.to_le_bytes());
        for place in places {
            out.extend((place.clock.saturating_sub(self.clock) as u16).to_le_bytes());
            out.extend(place.position.to_le_bytes());
            out.extend(place.rate.to_le_bytes());
        }
        code::encode(&self.samples, depth, out);
    }

    /// The packet [`Self::write`] wrote as `bytes`.
    ///
    /// # Errors
    ///
    /// When `bytes` isn't one. Any bytes at all are safe to hand in.
    pub fn read(bytes: &[u8]) -> Result<Packet, StreamError> {
        let mut rest = bytes;
        let frames = usize::from(u16::from_le_bytes(take(&mut rest)?));
        let [count] = take(&mut rest)?;
        let clock = u64::from_le_bytes(take(&mut rest)?);
        clock.checked_add(frames as u64).ok_or(StreamError::Garbled)?;
        let mut places: Vec<Place> = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let offset = u16::from_le_bytes(take(&mut rest)?);
            let place = Place {
                clock: clock.saturating_add(u64::from(offset)),
                position: f64::from_le_bytes(take(&mut rest)?),
                rate: f64::from_le_bytes(take(&mut rest)?),
            };
            let in_order = places.last().is_none_or(|last| last.clock <= place.clock);
            if usize::from(offset) >= frames || !in_order || !place.position.is_finite() || !place.rate.is_finite() {
                return Err(StreamError::Garbled);
            }
            places.push(place);
        }
        Ok(Packet {
            clock,
            places,
            samples: code::decode(rest, frames)?,
        })
    }
}

/// The next `N` bytes of `rest`.
pub(crate) fn take<const N: usize>(rest: &mut &[u8]) -> Result<[u8; N], StreamError> {
    let (first, after) = rest.split_first_chunk::<N>().ok_or(StreamError::Short)?;
    *rest = after;
    Ok(*first)
}
