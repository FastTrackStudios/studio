//! The sets, on songs made with plain actions: which one a name gets, what
//! its macros offer, and what turning one writes.

mod adding;
mod bands;
mod details;
mod files;
mod inside;
mod kept;
mod names;
mod phases;
mod turning;

use std::collections::{BTreeMap, BTreeSet};

use effect_chains::{EffectsAction, Owner};
use mixer::{MixerAction, StripId};
use parameters::{Normalized, strip};
use project::{ProjectAction, ProjectState};
use signal::{BYPASS, Block, Chain, ChainAction, MAIN, MacroSet, Phase};
use track::{Track, TrackAction, TrackId};

use crate::{Cell, Page, Place, Sets};

/// The app's own, with a kick that has every macro these tests are about:
/// what a kick starts with is a matter of taste, and changes.
fn sets() -> Sets {
    let mut sets = Sets::factory();
    let kick = "name Kick\nprofiles (kick)\nmacros (low-cut regions gate even punch thick snap drive duck peaks room reverb width)";
    sets.add("kick", kick).expect("it reads");
    sets
}

/// A song made in one go. An effect goes on the track named last, and what
/// is changed is the effect named last.
#[derive(Debug, Clone)]
struct Song {
    project: ProjectState,
    /// The track named last; the master before any is.
    at: Owner,
    /// The folder the next track goes in.
    folder: Option<TrackId>,
}

fn song() -> Song {
    Song {
        project: ProjectState::default(),
        at: Owner::Master,
        folder: None,
    }
}

impl Song {
    fn track(mut self, name: &str) -> Self {
        let id = TrackId(self.project.tracks.len() as u64 + 1);
        let track = Track {
            parent: self.folder,
            ..Track::new(id, name)
        };
        self.apply(&[TrackAction::AddTrack { track }.into()]);
        self.at = Owner::Track(id);
        self
    }

    /// A folder, in the one named last: the tracks after it are in it.
    fn folder(self, name: &str) -> Self {
        let mut song = self.track(name);
        song.folder = song.project.tracks.all().last().map(|track| track.id);
        song
    }

    /// The tracks after this are in no folder.
    fn outside(mut self) -> Self {
        self.folder = None;
        self
    }

    fn effect(mut self, effect: &str, values: &[(&str, f64)]) -> Self {
        let mut block = Block::signal(self.project.next_block().to_string(), effect);
        block.params = values.iter().map(|(id, value)| ((*id).to_owned(), *value)).collect();
        self.put(block);
        self
    }

    /// The effect named last, with `change`.
    fn but(mut self, change: impl FnOnce(&mut Block)) -> Self {
        let chain = self.project.effects.chain(self.at).expect("it has effects");
        let mut block = chain.lanes[0].blocks.last().expect("it has effects").clone();
        let action = ChainAction::RemoveBlock {
            layer: MAIN.to_owned(),
            block: block.id.clone(),
        };
        self.does(self.at, action);
        change(&mut block);
        self.put(block);
        self
    }

    /// The effect named last, called `name`.
    fn called(self, name: &str) -> Self {
        self.but(|block| name.clone_into(&mut block.name))
    }

    fn switched_off(self) -> Self {
        self.but(|block| block.bypass = true)
    }

    /// The strip of the track named last, set.
    fn mixed(mut self, action: impl FnOnce(StripId) -> MixerAction) -> Self {
        let Owner::Track(track) = self.at else {
            panic!("a track is named first")
        };
        self.apply(&[action(track.into()).into()]);
        self
    }

    fn muted(self) -> Self {
        self.mixed(|id| MixerAction::SetMute { id, muted: true })
    }

    /// The set of the track named last, chosen by hand.
    fn chosen(mut self, set: &str) -> Self {
        let set = MacroSet {
            id: Some(set.to_owned()),
            without: Vec::new(),
        };
        self.does(self.at, ChainAction::SetMacroSet { set });
        self
    }

    fn put(&mut self, block: Block) {
        let action = ChainAction::AddBlock {
            layer: MAIN.to_owned(),
            block,
            at: None,
        };
        self.does(self.at, action);
    }

    fn does(&mut self, owner: Owner, action: ChainAction) {
        self.apply(&[EffectsAction { owner, action }.into()]);
    }

    fn apply(&mut self, actions: &[ProjectAction]) {
        self.project = self.project.apply_all(actions).unwrap_or_else(|why| panic!("{why}: {actions:?}"));
    }

    /// This song with `cell` of `track` turned to `to`.
    fn turned(&self, track: &str, cell: &Cell, to: f64) -> Self {
        let mut song = self.clone();
        song.apply(&cell.turned(&self.project, self.owner(track), Normalized::new(to)));
        song
    }

    /// This song with the macro called `name`, which `track` has, at `to`.
    fn moved_to(&self, track: &str, name: &str, to: f64) -> Self {
        let mut song = self.clone();
        let action = ChainAction::SetMacro {
            name: name.to_owned(),
            value: Normalized::new(to),
        };
        song.does(song.owner(track), action);
        song
    }

    /// Turns the macro called `name` on the page of `track`.
    fn turn(&mut self, sets: &Sets, track: &str, name: &str, to: f64) {
        *self = self.turned(track, &self.cell(sets, track, name), to);
    }

    fn owner(&self, track: &str) -> Owner {
        let named = self.project.tracks.all().iter().find(|other| other.name == track);
        Owner::Track(named.unwrap_or_else(|| panic!("no track is called {track}")).id)
    }

    fn page(&self, sets: &Sets, track: &str) -> Page {
        sets.page(&Place::of(&self.project, self.owner(track)).expect("it is there"))
    }

    fn cell(&self, sets: &Sets, track: &str, name: &str) -> Cell {
        let page = self.page(sets, track);
        let cell = page.cell(name).cloned();
        cell.unwrap_or_else(|| panic!("{track} has no {name}: {:?}", names(&page)))
    }

    fn chain(&self, track: &str) -> &Chain {
        self.project.effects.chain(self.owner(track)).expect("it has effects")
    }

    /// The ids of a track's effects that do `effect`, in their order.
    fn blocks(&self, track: &str, effect: &str) -> Vec<String> {
        let blocks = self.chain(track).lanes.iter().flat_map(|layer| &layer.blocks);
        let does = blocks.filter(|block| crate::library::effect_of(block) == Some(effect));
        does.map(|block| block.id.clone()).collect()
    }

    /// What a track's effects are, in their order.
    fn effects(&self, track: &str) -> Vec<&str> {
        let blocks = self.chain(track).lanes.iter().flat_map(|layer| &layer.blocks);
        blocks.filter_map(crate::library::effect_of).collect()
    }

    /// What `param` of effect `block` is written as.
    fn value(&self, block: &str, param: &str) -> Option<f64> {
        let (_, _, block) = self.project.effects.block(block.parse().ok()?)?;
        block.is_on(param)
    }

    /// Everything a macro could have written, by `effect/parameter` and
    /// `track/control`.
    fn values(&self) -> BTreeMap<String, f64> {
        let mut all = BTreeMap::new();
        for owned in self.project.effects.chains() {
            for block in owned.chain.lanes.iter().flat_map(|layer| &layer.blocks) {
                all.extend(block.params.iter().map(|(id, value)| (format!("{}/{id}", block.id), *value)));
                all.extend(block.is_on(BYPASS).map(|off| (format!("{}/{BYPASS}", block.id), off)));
            }
        }
        for track in self.project.tracks.all() {
            let held = self.project.mixer.strip(track.id);
            let controls = [(strip::VOLUME, held.gain), (strip::PAN, held.pan), (strip::WIDTH, held.width)];
            all.extend(controls.map(|(id, value)| (format!("{}/{id}", track.name), value)));
        }
        all
    }
}

/// What isn't the same in both songs by more than `by`; at 0, to the last bit.
fn differences(one: &Song, other: &Song, by: f64) -> Vec<String> {
    compare(one.values(), other.values(), by)
}

fn compare(one: BTreeMap<String, f64>, other: BTreeMap<String, f64>, by: f64) -> Vec<String> {
    let is_same = |key: &String| match (one.get(key), other.get(key)) {
        (Some(a), Some(b)) => a.to_bits() == b.to_bits() || (a - b).abs() < by,
        _ => false,
    };
    let keys: BTreeSet<&String> = one.keys().chain(other.keys()).collect();
    let differ = keys.into_iter().filter(|key| !is_same(key));
    differ
        .map(|key| format!("{key}: {:?} and {:?}", one.get(key), other.get(key)))
        .collect()
}

fn names(page: &Page) -> Vec<&str> {
    page.cells.iter().map(|cell| cell.knob.name.as_str()).collect()
}

fn origins(page: &Page) -> Vec<&str> {
    page.cells.iter().map(|cell| cell.knob.origin.as_str()).collect()
}

/// The effects `cell` moves, by id, each once.
fn moved(cell: &Cell) -> BTreeSet<&str> {
    let effects = cell.knob.targets.iter().filter(|target| !target.is_strip());
    effects.map(|target| target.block.as_str()).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// A kick's folder with something of everything on it, and layers in it that
/// have only their faders.
fn busy() -> Song {
    song()
        .folder("Kick")
        .effect("gate", &[("threshold", -40.0)])
        .effect("eq", &[("on_3", 1.0), ("type_3", 3.0), ("freq_3", 60.0)])
        .effect("comp", &[("threshold", -20.0), ("ratio", 3.0), ("attack", 12.0), ("makeup", 2.5)])
        .effect(
            "eq",
            &[
                ("on_3", 1.0),
                ("freq_3", 90.0),
                ("gain_3", 3.0),
                ("on_4", 1.0),
                ("freq_4", 3000.0),
                ("gain_4", -2.0),
            ],
        )
        .effect("saturation", &[("drive", 0.3)])
        .effect("transient", &[("attack", 1.5)])
        .effect("bass-channel", &[("compression", 0.5)])
        .effect("limiter", &[("ceiling", -1.0)])
        .effect("reverb", &[("mix", 0.2), ("decay", 0.6)])
        .effect("delay", &[("mix", 0.1)])
        .track("Kick In")
        .track("Kick Sample")
        .mixed(|id| MixerAction::SetVolume { id, gain: 0.7 })
        .track("Kick Sub")
        .mixed(|id| MixerAction::SetVolume { id, gain: 0.5 })
        .track("Kick Crush")
        .mixed(|id| MixerAction::SetVolume { id, gain: 0.3 })
}

/// The busy kick once for each set there is, chosen by hand.
fn busy_with_each(sets: &Sets) -> Vec<(String, Song)> {
    let busy = busy();
    let with = |set: &crate::Set| {
        let mut song = busy.clone();
        song.at = song.owner("Kick");
        (set.id.clone(), song.chosen(&set.id))
    };
    sets.iter().map(with).collect()
}
