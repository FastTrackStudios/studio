//! The control side: which layers are loaded and where they sit.

use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

use sampler_bank::SamplerBlock;
use sound_layers::{Hit, Instrument, Layer, LayerId, MAX_LAYERS, Part};

use crate::{plan::Plan, slot::Slot};

/// More keys than this and a layer loads its pack whole.
const FEW_KEYS: u8 = 24;

/// How many threads load at once: an engine may be playing meanwhile.
const LOADERS: usize = 6;

/// The file of the pack of that name; `None`: there is no such pack.
pub type FindPack = Box<dyn Fn(&str) -> Option<PathBuf> + Send>;

/// Packs named by their file, as a song names a sampler's: its place in the
/// Signal home, the same on every computer, or a path on this one.
#[must_use]
pub fn on_this_computer() -> FindPack {
    Box::new(|pack| sampler_dsp::assets::on_disk(Path::new(pack)).ok().filter(|file| file.is_file()))
}

/// How the player is set up, for good.
pub struct Setup {
    /// Frames a second.
    pub rate: u32,
    /// The longest block.
    pub max_frames: u32,
    pub find: FindPack,
}

/// What one hit of a layer plays, as the instrument asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    key: Option<u8>,
    articulation: Option<String>,
    /// The first and the last key that play it.
    keys: (u8, u8),
}

/// What one hit of a layer plays, as its sampler is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sound {
    /// `None`: the key that was struck.
    pub key: Option<u8>,
    /// Play everything of this name, whatever the key; `None`: what is
    /// under the key.
    pub named: Option<String>,
}

/// Everything about a layer that needs its samples loaded again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    pack: String,
    sounds: Vec<Asked>,
}

/// A layer that is loaded, or couldn't be.
pub(crate) struct Seat {
    pub layer: LayerId,
    /// The names of its sound's mics.
    pub mics: Vec<String>,
    wanted: Wanted,
    /// Why it isn't there at all.
    missing: Option<Why>,
    /// The hits its pack has nothing for, by their place in the part.
    nothing_for: Vec<usize>,
}

impl Seat {
    /// What is wrong with it as `layer` of `part`.
    fn trouble(&self, part: &Part, layer: &Layer) -> Option<Why> {
        let hits = self.nothing_for.iter().filter_map(|&at| part.hits.get(at));
        self.missing.clone().or_else(|| {
            let hit = hits.into_iter().find(|hit| layer.hits.has(&hit.name))?;
            Some(Why::NothingForHit {
                pack: self.wanted.pack.clone(),
                hit: hit.name.clone(),
            })
        })
    }
}

/// A layer that doesn't sound as it should.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub layer: LayerId,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Why {
    #[error("there is no sound pack called {pack:?}")]
    NoSuchPack { pack: String },
    #[error("the sound pack {pack:?} can't be read: {reason}")]
    Unreadable { pack: String, reason: String },
    /// The rest of the layer plays.
    #[error("the sound pack {pack:?} has nothing to play for the hit {hit:?}")]
    NothingForHit { pack: String, hit: String },
}

impl Why {
    /// The sound pack it is about.
    #[must_use]
    pub fn pack(&self) -> &str {
        match self {
            Why::NoSuchPack { pack } | Why::Unreadable { pack, .. } | Why::NothingForHit { pack, .. } => pack,
        }
    }
}

/// What is loaded, seat by seat, as the real-time side has it once it has
/// taken every change.
pub(crate) struct Seats {
    setup: Setup,
    seats: Vec<Option<Seat>>,
    /// Layers whose pack couldn't be loaded, so it isn't tried at every edit.
    empty: Vec<Seat>,
    lead: u32,
}

impl Seats {
    pub(crate) fn new(setup: Setup) -> Seats {
        Seats {
            setup,
            seats: std::iter::repeat_with(|| None).take(MAX_LAYERS).collect(),
            empty: Vec::new(),
            lead: 0,
        }
    }

    /// Load what `instrument` needs and isn't there. Returns the seats that
    /// change hands, each with the layer that takes it.
    pub(crate) fn follow(&mut self, instrument: &Instrument) -> Vec<(usize, Option<Box<Slot>>)> {
        let wanted: Vec<(LayerId, Wanted)> = instrument
            .parts
            .iter()
            .flat_map(|part| part.layers.iter().map(|layer| (layer.id, Wanted::of(part, layer))))
            .collect();
        let still = |seat: &Seat| wanted.iter().any(|(id, wanted)| *id == seat.layer && *wanted == seat.wanted);
        self.empty.retain(|seat| still(seat));
        let mut arrivals: Vec<(usize, Option<Box<Slot>>)> = Vec::new();
        // The seat a layer had, for its next sound: what waits to be played
        // is handed over there.
        let mut had: Vec<(LayerId, usize)> = Vec::new();
        for (at, seat) in self.seats.iter_mut().enumerate() {
            if let Some(gone) = seat.take_if(|seat| !still(seat)) {
                arrivals.push((at, None));
                had.push((gone.layer, at));
            }
        }
        let there = |id| self.seats.iter().flatten().chain(&self.empty).any(|seat| seat.layer == id);
        let new: Vec<(LayerId, Wanted)> = wanted.into_iter().filter(|(id, _)| !there(*id)).collect();
        let loaded = self.load(&new);
        for ((id, wanted), loaded) in new.into_iter().zip(loaded) {
            let own = had.iter().find(|(layer, _)| *layer == id).map(|(_, at)| *at);
            let free = |at: &usize| self.seats[*at].is_none();
            let not_had = |at: &usize| had.iter().all(|(_, other)| other != at);
            let mut places = 0..self.seats.len();
            let at = own
                .or_else(|| places.clone().find(|at| free(at) && not_had(at)))
                .or_else(|| places.find(free))
                .expect("a seat for each of an instrument's layers");
            match loaded {
                Ok(Loaded { slot, mics, nothing_for }) => {
                    let arrival = Some(slot);
                    match arrivals.iter_mut().find(|(other, _)| *other == at) {
                        Some(place) => place.1 = arrival,
                        None => arrivals.push((at, arrival)),
                    }
                    self.seats[at] = Some(Seat {
                        layer: id,
                        mics,
                        wanted,
                        missing: None,
                        nothing_for,
                    });
                }
                Err(why) => self.empty.push(Seat {
                    layer: id,
                    mics: Vec::new(),
                    wanted,
                    missing: Some(why),
                    nothing_for: Vec::new(),
                }),
            }
        }
        arrivals
    }

    /// `instrument`, as [`follow`](Self::follow) has just seated it.
    pub(crate) fn plan(&mut self, instrument: &Instrument) -> Plan {
        let plan = Plan::of(instrument, &self.seats, f64::from(self.setup.rate));
        self.lead = plan.lead;
        plan
    }

    pub(crate) fn lead(&self) -> u32 {
        self.lead
    }

    pub(crate) fn look_again(&mut self) {
        self.empty.clear();
    }

    /// What doesn't sound as `instrument` says.
    pub(crate) fn troubles(&self, instrument: &Instrument) -> Vec<Trouble> {
        let seat_of = |layer: &Layer| self.seats.iter().flatten().chain(&self.empty).find(|seat| seat.layer == layer.id);
        let trouble = |part: &Part, layer: &Layer| {
            let why = seat_of(layer)?.trouble(part, layer)?;
            Some(Trouble { layer: layer.id, why })
        };
        let in_part = |part: &Part| part.layers.iter().filter_map(|layer| trouble(part, layer)).collect::<Vec<_>>();
        instrument.parts.iter().flat_map(in_part).collect()
    }

    /// Each of `new`, in its order: decoding is most of the work and none
    /// needs another, so several threads share them.
    fn load(&self, new: &[(LayerId, Wanted)]) -> Vec<Result<Loaded, Why>> {
        let (rate, max_frames) = (self.setup.rate, self.setup.max_frames);
        let paths: Vec<Option<PathBuf>> = new.iter().map(|(_, wanted)| (self.setup.find)(&wanted.pack)).collect();
        let done: Vec<Mutex<Option<Result<Loaded, Why>>>> = new.iter().map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some((_, wanted)) = new.get(at) else { return };
                let loaded = Loaded::from(wanted, paths[at].as_deref(), rate, max_frames);
                *done[at].lock().unwrap_or_else(PoisonError::into_inner) = Some(loaded);
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..new.len().min(LOADERS) {
                // Without another thread (a browser has none) this one does it all.
                let _ = std::thread::Builder::new().name("sound-layers".into()).spawn_scoped(scope, work);
            }
            work();
        });
        done.into_iter()
            .map(|loaded| loaded.into_inner().unwrap_or_else(PoisonError::into_inner))
            .map(|loaded| loaded.expect("every one was taken by a thread that finished it"))
            .collect()
    }
}

/// One layer's sound, ready to play.
struct Loaded {
    slot: Box<Slot>,
    mics: Vec<String>,
    /// As [`Seat::nothing_for`].
    nothing_for: Vec<usize>,
}

impl Loaded {
    fn from(wanted: &Wanted, path: Option<&Path>, rate: u32, max_frames: u32) -> Result<Loaded, Why> {
        let pack = || wanted.pack.clone();
        let path = path.ok_or_else(|| Why::NoSuchPack { pack: pack() })?;
        let mut block = SamplerBlock::from_pack(path, rate).map_err(|error| Why::Unreadable {
            pack: pack(),
            reason: error.to_string(),
        })?;
        let (sounds, nothing_for) = find(&mut block, &wanted.sounds);
        warm(&mut block, &sounds, &wanted.sounds);
        let mut mics = block.mics().to_vec();
        if mics.is_empty() {
            mics.push(String::new());
        }
        let slot = Box::new(Slot::new(block, sounds, max_frames, f64::from(rate)));
        Ok(Loaded { slot, mics, nothing_for })
    }
}

/// How `block` is told to play what is `asked` of it, and which of those,
/// by their place, it has nothing for.
///
/// An articulation recorded for one key, a drum's rim, is played by its
/// name: any key will do. One laid out across the keys, a keyboard's
/// sustain, is chosen once for the whole layer, and the key finds its place
/// in it; so a layer has one of those at most.
fn find(block: &mut SamplerBlock, asked: &[Asked]) -> (Vec<Sound>, Vec<usize>) {
    let zones = &block.patch().spec.zones;
    let of = |name: &str| {
        let own = zones.iter().filter(|zone| zone.articulation.eq_ignore_ascii_case(name));
        own.map(|zone| (zone.key_min, zone.key_max)).collect::<Vec<_>>()
    };
    let across_keys = |name: &str| of(name).windows(2).any(|pair| pair[0] != pair[1]) || of(name).iter().any(|(low, high)| low != high);
    let mut names = asked.iter().filter_map(|asked| asked.articulation.as_deref());
    let chosen = names.find(|name| across_keys(name)).map(str::to_owned);
    let is_chosen = |name: &str| chosen.as_deref().is_some_and(|chosen| chosen.eq_ignore_ascii_case(name));
    // A pack that doesn't lay its samples out by key is taken at its word.
    let finds = |asked: &Asked| match (asked.articulation.as_deref(), asked.key) {
        _ if zones.is_empty() => true,
        (None, None) => true,
        (None, Some(key)) => zones.iter().any(|zone| (zone.key_min..=zone.key_max).contains(&key)),
        (Some(name), None) => is_chosen(name) || (!across_keys(name) && !of(name).is_empty()),
        (Some(name), Some(key)) if is_chosen(name) => of(name).iter().any(|(low, high)| (*low..=*high).contains(&key)),
        (Some(name), Some(_)) => !across_keys(name) && !of(name).is_empty(),
    };
    let sound = |asked: &Asked| Sound {
        key: asked.key,
        named: asked.articulation.clone().filter(|name| !is_chosen(name)),
    };
    let sounds = asked.iter().map(sound).collect();
    let nothing_for = (0..asked.len()).filter(|&at| !finds(&asked[at])).collect();
    if let Some(chosen) = chosen {
        block.set_articulation(chosen);
    }
    (sounds, nothing_for)
}

/// Have ready every sample `sounds` may play for what is `asked`.
fn warm(block: &mut SamplerBlock, sounds: &[Sound], asked: &[Asked]) {
    let keys = |(sound, asked): (&Sound, &Asked)| sound.key.map_or(asked.keys, |key| (key, key));
    if sounds.iter().zip(asked).map(keys).any(|(low, high)| high - low > FEW_KEYS) {
        block.preload_samples();
        return;
    }
    let zones = &block.patch().spec.zones;
    let named = |name: &String| {
        zones
            .iter()
            .find(|zone| zone.articulation.eq_ignore_ascii_case(name))
            .map(|zone| zone.key_min)
    };
    let of_names: Vec<Option<u8>> = sounds.iter().map(|sound| sound.named.as_ref().and_then(named)).collect();
    for ((sound, asked), of_name) in sounds.iter().zip(asked).zip(of_names) {
        block.pin_articulation(sound.named.clone());
        // By its name it plays from where it was recorded.
        let (low, high) = of_name.map_or_else(|| keys((sound, asked)), |key| (key, key));
        for key in low..=high {
            block.warm_note(key);
        }
    }
    block.pin_articulation(None);
}

impl Wanted {
    fn of(part: &Part, layer: &Layer) -> Wanted {
        let source = &layer.source;
        let sound = |hit: &Hit| {
            let own = source.on_hits.iter().find(|on| on.hit == hit.name);
            let (key, articulation) = own.map_or((source.key, &source.articulation), |own| (own.key, &own.articulation));
            Asked {
                key,
                articulation: articulation.clone(),
                keys: (hit.low_key, hit.high_key),
            }
        };
        Wanted {
            pack: source.pack.clone(),
            sounds: part.hits.iter().map(sound).collect(),
        }
    }
}
