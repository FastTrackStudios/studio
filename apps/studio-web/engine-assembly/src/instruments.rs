//! The sampled instruments MIDI tracks play here (`fts:sampler`): packs the
//! page fetches and hands over, by the name a track's sampler gives.
//!
//! A pack stays compressed. Decoded whole one is hundreds of megabytes,
//! which closes the page on a phone, so only the samples its track's notes
//! play are, before they're played. One takes some milliseconds: stopped,
//! they're decoded as a song is loaded; playing, a little with each block, and
//! a note just written is heard once its sample is in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use item::Item;
use project_graph::Effect;
use sampler_bank::SamplerBank;
use sampler_dsp::engine::{InSteps, NoteSamples};
use sampler_engine::SamplerController;

use crate::struck::VELOCITY;

/// The most decoded sound the instruments hold together before what their
/// notes don't play is let go, bytes.
const MOST_HELD: usize = 60 << 20;

/// How much of a sample is decoded with each block. Whole, one takes longer
/// than a render quantum lasts.
const PACKETS_A_BLOCK: usize = 4;

/// The keys charts and chords sound: on a track a keyboard plays they are
/// decoded too, a little with each block, so what is struck is there already.
const OFTEN: std::ops::RangeInclusive<u8> = 36..=84;

/// The one instrument in a sampler's bank.
const SLOT: &str = "slot";

/// A key and a velocity.
type Stroke = (u8, u8);

/// A track's sampler, and what it plays.
struct Sampler {
    /// Its instrument, as its block names it.
    named: String,
    controller: Arc<SamplerController>,
    /// The instrument's samples, once it's in.
    samples: Option<NoteSamples>,
    /// What it plays was worked out from these.
    items: Vec<Item>,
    /// The notes it plays.
    notes: BTreeSet<Stroke>,
    /// Those whose samples are still to be looked at, and the ones coming in.
    left: Vec<Stroke>,
    coming: Vec<InSteps>,
    /// Whether a keyboard plays it.
    keyboard: bool,
    /// What a keyboard may strike, still to be looked at after the notes.
    ahead: Vec<Stroke>,
    /// What was struck last.
    struck: Vec<Stroke>,
}

impl Sampler {
    fn load(&mut self, rate: u32) -> Result<(), String> {
        let mut bank = SamplerBank::new(rate);
        bank.open_pack(SLOT, Path::new(&self.named)).map_err(|why| why.to_string())?;
        // Every MIDI channel plays it.
        bank.set_default_instrument(SLOT);
        let samples = bank.note_samples(SLOT).ok_or("its keys name no samples")?;
        self.controller.play(bank).map_err(|_| "its sampler was busy")?;
        self.samples = Some(samples);
        self.want();
        Ok(())
    }

    /// The samples its notes play, wanted from now on.
    fn want(&mut self) {
        self.coming.clear();
        self.left = self.notes.iter().copied().collect();
        self.look_ahead(self.keyboard);
    }

    fn look_ahead(&mut self, keyboard: bool) {
        self.keyboard = keyboard;
        let keys = keyboard.then_some(OFTEN).into_iter().flatten();
        self.ahead = keys.map(|key| (key, VELOCITY)).collect();
    }

    /// At most `packets` more decoded of what its notes want, or, `ahead`, of
    /// what may be struck. Whether it has all of that.
    fn step(&mut self, packets: usize, ahead: bool) -> bool {
        // Not in yet: what it wants is looked at when it is.
        let Some(samples) = &self.samples else { return true };
        if let Some(coming) = self.coming.last_mut() {
            // One that doesn't decode is silent.
            if coming.step(packets).unwrap_or(true) {
                self.coming.pop();
            }
            return false;
        }
        let wanted = if ahead { &mut self.ahead } else { &mut self.left };
        while let Some((note, velocity)) = wanted.pop() {
            self.coming = samples.in_steps(note, velocity);
            if !self.coming.is_empty() {
                return false;
            }
        }
        true
    }

    fn bytes(&self) -> usize {
        self.samples.as_ref().map_or(0, NoteSamples::bytes)
    }

    /// Only what its notes play kept, and what was just struck.
    fn let_go(&mut self) {
        self.ahead.clear();
        if let Some(samples) = &self.samples {
            samples.keep_only(self.notes.iter().chain(&self.struck).copied());
        }
    }
}

/// Every sampler of the project, and the packs that are in.
pub struct Instruments {
    rate: u32,
    installed: BTreeSet<String>,
    samplers: BTreeMap<Effect, Sampler>,
    /// Whether more was decoded since all that is held was looked at.
    grew: bool,
}

impl Instruments {
    pub fn new(rate: u32) -> Instruments {
        Instruments {
            rate,
            installed: BTreeSet::new(),
            samplers: BTreeMap::new(),
            grew: false,
        }
    }

    /// The sampler of the block `id`, playing the instrument `named`:
    /// silent until that's in.
    pub fn add(&mut self, id: Effect, named: String, controller: Arc<SamplerController>) {
        let mut sampler = Sampler {
            named,
            controller,
            samples: None,
            items: Vec::new(),
            notes: BTreeSet::new(),
            left: Vec::new(),
            coming: Vec::new(),
            keyboard: false,
            ahead: Vec::new(),
            struck: Vec::new(),
        };
        if self.installed.contains(&sampler.named) {
            // It was read when it came in; refused now, it's silent.
            let _ = sampler.load(self.rate);
        }
        self.samplers.insert(id, sampler);
    }

    pub fn remove(&mut self, id: Effect) {
        self.samplers.remove(&id);
    }

    /// The instruments the project plays that aren't in yet.
    pub fn wanted(&self) -> BTreeSet<&str> {
        let named = self.samplers.values().map(|sampler| sampler.named.as_str());
        named.filter(|name| !name.is_empty() && !self.installed.contains(*name)).collect()
    }

    /// The `.signalpack` in `bytes` is the instrument `name`: every sampler
    /// that names it plays it.
    ///
    /// # Errors
    ///
    /// The bytes aren't a pack.
    pub fn install(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        sampler_dsp::pack_registry::install(name, bytes).map_err(|why| why.to_string())?;
        self.installed.insert(name.to_owned());
        let rate = self.rate;
        let named = self.samplers.values_mut().filter(|sampler| sampler.named == name);
        named.map(|sampler| sampler.load(rate)).collect()
    }

    /// [`install`](Self::install) with every sample as the desktop holds it,
    /// for a comparison with it.
    #[cfg(test)]
    pub fn install_whole(&mut self, name: &str) {
        self.installed.insert(name.to_owned());
        for sampler in self.samplers.values_mut().filter(|sampler| sampler.named == name) {
            let mut bank = SamplerBank::new(self.rate);
            bank.load_pack(SLOT, Path::new(name)).expect("a pack");
            bank.preload_instrument(SLOT).expect("its samples");
            bank.set_default_instrument(SLOT);
            sampler.controller.play(bank).expect("one bank a time");
        }
    }

    /// The samplers the project has.
    pub fn ids(&self) -> Vec<Effect> {
        self.samplers.keys().copied().collect()
    }

    /// The samples of `pitches`, about to be struck, in now.
    pub fn strike(&mut self, pitches: &[u8]) {
        for sampler in self.samplers.values_mut().filter(|sampler| sampler.keyboard) {
            let Some(samples) = &sampler.samples else { continue };
            sampler.struck = pitches.iter().map(|pitch| (*pitch, VELOCITY)).collect();
            for (pitch, velocity) in &sampler.struck {
                // One it has no sample for is silent.
                self.grew |= samples.warm(*pitch, *velocity).loaded > 0;
            }
        }
    }

    /// The sampler `id` plays `items` from now on, `notes` working out the
    /// key and velocity of each of their notes when they've changed.
    pub fn plays(&mut self, id: Effect, items: Vec<Item>, notes: impl FnOnce(&[&Item]) -> BTreeSet<(u8, u8)>) {
        let Some(sampler) = self.samplers.get_mut(&id) else { return };
        if sampler.items == items {
            return;
        }
        let notes = notes(&items.iter().collect::<Vec<_>>());
        sampler.items = items;
        if sampler.notes != notes {
            sampler.notes = notes;
            sampler.want();
        }
    }

    /// Whether a keyboard plays the sampler `id`.
    pub fn listens(&mut self, id: Effect, keyboard: bool) {
        if let Some(sampler) = self.samplers.get_mut(&id)
            && sampler.keyboard != keyboard
        {
            sampler.look_ahead(keyboard);
        }
    }

    /// Everything the instruments' notes want decoded: nothing is due.
    pub fn decode(&mut self) {
        for sampler in self.samplers.values_mut() {
            while !sampler.step(usize::MAX, false) {
                self.grew = true;
            }
        }
        self.let_go();
    }

    /// With each block that is due: what the instruments are done with freed,
    /// and a little more decoded, of one sampler, the songs' notes first.
    pub fn tend(&mut self) {
        for sampler in self.samplers.values() {
            sampler.controller.collect();
        }
        for ahead in [false, true] {
            if self.samplers.values_mut().any(|sampler| !sampler.step(PACKETS_A_BLOCK, ahead)) {
                self.grew = true;
                return;
            }
            self.let_go();
        }
    }

    /// Past [`MOST_HELD`], only what is played is kept.
    fn let_go(&mut self) {
        if std::mem::take(&mut self.grew) && self.bytes() > MOST_HELD {
            self.samplers.values_mut().for_each(Sampler::let_go);
        }
    }

    /// The decoded sound held, bytes.
    pub fn bytes(&self) -> usize {
        self.samplers.values().map(Sampler::bytes).sum()
    }
}
