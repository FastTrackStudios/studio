//! The notes an effect has started and not ended, so that it ends each.

use midi::MidiEvent;
use processor::Events;

use crate::later::Strike;

/// How many can sound at once; one more isn't started.
const MOST: usize = 512;

#[derive(Clone, Copy)]
struct Sound {
    tag: u32,
    channel: u8,
    key: u8,
}

pub(crate) struct Sounding(Vec<Sound>);

impl Sounding {
    pub(crate) fn new() -> Sounding {
        Sounding(Vec::with_capacity(MOST))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn has(&self, tag: u32) -> bool {
        self.0.iter().any(|sound| sound.tag == tag)
    }

    fn plays(&self, channel: u8, key: u8) -> bool {
        self.0.iter().any(|sound| (sound.channel, sound.key) == (channel, key))
    }

    /// Start `strike` on frame `at`. A key already sounding is ended first,
    /// so starts and ends stay one to one; it then sounds until the last
    /// that struck it ends.
    pub(crate) fn start(&mut self, strike: Strike, at: u32, out: &mut Events<MidiEvent>) {
        let Strike {
            tag,
            channel,
            key,
            velocity,
            turn,
        } = strike;
        // Room for its end (and this one's) is checked first: a start whose
        // end was dropped would sound for good.
        if self.0.len() == MOST || (self.plays(channel, key) && !out.push(MidiEvent::note_off(at, channel, key))) {
            return;
        }
        let started = out.push(MidiEvent {
            turn,
            ..MidiEvent::note_on(at, channel, key, velocity)
        });
        if started {
            self.0.push(Sound { tag, channel, key });
        } else {
            self.0.retain(|sound| (sound.channel, sound.key) != (channel, key));
        }
    }

    /// End the note tagged `tag` on frame `at`, if it sounds.
    pub(crate) fn end(&mut self, tag: u32, at: u32, out: &mut Events<MidiEvent>) {
        let Some(n) = self.0.iter().position(|sound| sound.tag == tag) else {
            return;
        };
        let Sound { channel, key, .. } = self.0.remove(n);
        if !self.plays(channel, key) {
            let _full = !out.push(MidiEvent::note_off(at, channel, key));
        }
    }

    pub(crate) fn end_all(&mut self, at: u32, out: &mut Events<MidiEvent>) {
        while let Some(Sound { channel, key, .. }) = self.0.pop() {
            if !self.plays(channel, key) {
                let _full = !out.push(MidiEvent::note_off(at, channel, key));
            }
        }
    }
}
