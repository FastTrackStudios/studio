//! The patches hardware synths are on in a set: a date's own in place of
//! the song's, and the next song's sent a little before it lands, by each
//! output's lead (`midi_device::OutputSettings::patch_lead_ms`), so a slow
//! synth has loaded it by then.

use std::collections::BTreeMap;

use crate::*;
use midi_ports::Patch;

/// An output's slot and a channel of it, 0 to 15.
type Place = (u16, u8);

/// A patch the coming song needs, and the frame it's sent on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ahead {
    place: Place,
    patch: Patch,
    at: u64,
}

/// Every track's items whose MIDI leaves for a synth, with where it goes.
fn leaving<'p>(
    live: &parts::mix::Live,
    project: &'p ProjectState,
    rate: SampleRate,
) -> Vec<(u16, midi_ports::track_out::Sending, midi_item_player::Schedule)> {
    let song = item::Song::new(&project.tempo, &project.timebases);
    let heard = |track: &&track::Track| !project.mixer.strip(track.id).muted && !project.mixer.in_a_muted_folder(&project.tracks, track.id);
    let of = |track: &'p track::Track| {
        let sending = live.sending(project, track.id);
        let items: Vec<_> = project
            .items
            .all()
            .iter()
            .filter(|item| item.track == track.id && item.kind.as_str() == midi_item::KIND)
            .collect();
        Some((sending.slot?, sending, midi_item_player::schedule(&items, &song, rate)))
    };
    project.tracks.all().iter().filter(heard).filter_map(of).collect()
}

/// The patch each synth is on where `project` plays `from`.
fn patches(live: &parts::mix::Live, project: &ProjectState, from: i64, rate: SampleRate) -> BTreeMap<Place, Patch> {
    let mut patches = BTreeMap::new();
    for (slot, sending, schedule) in leaving(live, project, rate) {
        for (channel, [high, low], program) in schedule.patches(from) {
            let channel = sending.channel.map_or(channel, |channel| channel - 1);
            patches.insert((slot, channel), Patch { high, low, program });
        }
        let chosen = (0..16_u8).zip(sending.patches);
        patches.extend(chosen.filter_map(|(channel, patch)| Some(((slot, channel), patch?))));
    }
    patches
}

/// The frame each synth's last note of `project` before `end` ends on.
fn last_notes(live: &parts::mix::Live, project: &ProjectState, end: i64, rate: SampleRate) -> BTreeMap<Place, i64> {
    let mut last = BTreeMap::new();
    for (slot, sending, schedule) in leaving(live, project, rate) {
        for note in schedule.notes.iter().filter(|note| note.start < end) {
            let channel = sending.channel.map_or(note.channel, |channel| channel - 1);
            let until = last.entry((slot, channel)).or_insert(i64::MIN);
            *until = note.end.min(end).max(*until);
        }
    }
    last
}

impl Engine {
    /// Where the open song, ending at `end` seconds, last plays each synth:
    /// asked before the set goes on, for [`patches_come`](Self::patches_come).
    pub(crate) fn synths_until(&self, end: f64) -> BTreeMap<Place, i64> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.live.ports.is_none() {
            return BTreeMap::new();
        }
        let end = self.config.rate.samples(time::Seconds(end)).0;
        last_notes(&mix.live, &self.project.state(), end, self.config.rate)
    }

    /// The song now open lands on frame `lands`, the one before it playing
    /// out until then to `end` seconds at `speed`: its patches wait to be
    /// sent, each once the song before is done with the synth (`last`).
    pub(crate) fn patches_come(&self, lands: u64, end: f64, speed: f64, last: &BTreeMap<Place, i64>) {
        use transport::Transport as _;
        let rate = self.config.rate;
        let Some(from) = self.transport.sent().locating.map(|locate| locate.to.0) else {
            return;
        };
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(ports) = &mix.live.ports else { return };
        let settings = ports.listed();
        let lead = |slot| {
            let port = settings
                .outputs
                .iter()
                .find(|(id, _)| ports.output_slot(id) == Some(usize::from(slot)));
            let ms = port.map_or(0, |(_, output)| u64::from(output.patch_lead_ms));
            ms * u64::from(rate.hz()) / 1_000
        };
        let end = rate.samples(time::Seconds(end)).0;
        let coming = patches(&mix.live, &self.project.state(), from, rate)
            .into_iter()
            .map(|(place, patch)| {
                let quiet = last.get(&place).map_or(0, |last| {
                    let before = (end - last).max(0) as f64 / speed;
                    lands.saturating_sub(before as u64)
                });
                let at = lands.saturating_sub(lead(place.0)).max(quiet);
                Ahead { place, patch, at }
            })
            // The song's own, as it lands, is as soon.
            .filter(|ahead| ahead.at < lands)
            .collect();
        drop(mix);
        *self.patches_ahead.lock().unwrap_or_else(PoisonError::into_inner) = coming;
    }

    /// The coming song's patches whose time it is, sent; none of them once
    /// it isn't coming (a stop, a jump).
    pub(crate) fn send_patches_ahead(&self) {
        use transport::Transport as _;
        let mut waiting = self.patches_ahead.lock().unwrap_or_else(PoisonError::into_inner);
        if waiting.is_empty() {
            return;
        }
        if !self.comes_in(&self.transport.sent()) {
            waiting.clear();
            return;
        }
        let (Some(ports), now) = (self.midi_ports(), self.transport.now()) else {
            return;
        };
        waiting.retain(|ahead| {
            let due = now >= ahead.at;
            if due {
                ports.send_patch(usize::from(ahead.place.0), ahead.place.1, ahead.patch, true);
            }
            !due
        });
    }

    /// The set has come to a song and stands still: the synths are put on
    /// its patches at once, so what's played by hand before it is right.
    pub(crate) fn patches_of_a_song_come_to(&self) {
        use transport::Transport as _;
        if !self.transport.sent().playing {
            self.patches_now();
        }
    }

    /// The synths put on the patches of where the song is, playing or not:
    /// what they were on is another computer's doing.
    pub(crate) fn patches_now(&self) {
        use transport::Transport as _;
        let state = self.transport.sent();
        let Some(ports) = self.midi_ports() else { return };
        let from = state
            .locating
            .map_or_else(|| state.position_at(self.transport.now()), |locate| locate.to);
        let coming = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            patches(&mix.live, &self.project.state(), from.0, self.config.rate)
        };
        for ((slot, channel), patch) in coming {
            ports.send_patch(usize::from(slot), channel, patch, false);
        }
    }
}
