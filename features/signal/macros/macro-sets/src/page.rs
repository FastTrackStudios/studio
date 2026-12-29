//! A track's macros, all of them: the ones it has, and beside them what its
//! set offers for the effects that are on it.

use std::collections::BTreeSet;

use effect_chains::{BlockId, EffectsAction, Owner, new_chain};
use eq_regions::{Profile, Region};
use parameters::{Normalized, Unit, strip};
use project::{ProjectAction, ProjectState};
use signal::{BYPASS, Block, Chain, ChainAction, Macro, MacroTarget, Phase, family, reading};

use crate::Sets;
use crate::aim::{Aim, Control, fader, own_strip};
use crate::bands::{EQ, Read, Reserved, band_of, whole_region};
use crate::find::{Effects, Found, Wanted};
use crate::library::{Move, Recipe, SET_LOW_CUT, SET_REGIONS, STRIP, Set};
use crate::place::Place;

/// [`Macro::origin`] of an EQ's low cut.
pub const LOW_CUT: &str = SET_LOW_CUT;
const LOW_CUT_NAME: &str = "Low cut";
/// What [`Macro::origin`] of an EQ's region starts with, before its name.
pub const REGION: &str = "region:";
/// Under this a region is the low end.
const LOW_END_HZ: f64 = 400.0;
/// What a target names while its effect isn't there yet.
const NEW: &str = "new";

/// The effect a macro puts in with its first turn.
#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    pub layer: String,
    pub block: Block,
    pub at: u32,
}

/// The effect whose picture shows what a macro does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub block: BlockId,
    /// Of an EQ: the band, from 0.
    pub band: Option<usize>,
}

/// One macro of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// As the track has it, or as it is from its first turn on.
    pub knob: Macro,
    /// Its group: the phase of what it moves, so that switching a phase off
    /// is what its group says.
    pub phase: Option<Phase>,
    /// The track has it. One that is only offered is written when it's
    /// turned.
    pub is_stored: bool,
    /// Its effect isn't there yet.
    pub adds: Option<Added>,
    pub shown: Option<Shown>,
    /// About which place in the sound it is, where it is about one.
    pub hz: Option<f64>,
    /// What it reads, where that isn't how far it is turned.
    pub says: Option<String>,
    /// Every effect it moves is off.
    pub is_off: bool,
}

/// A track's macros.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// The set they are of, by its id.
    pub set: String,
    /// The instrument its EQ is read as, by its id.
    pub profile: String,
    pub cells: Vec<Cell>,
}

impl Page {
    /// The cells by phase, in the order of the mix; those of no phase last.
    /// A phase with none isn't there.
    pub fn groups(&self) -> impl Iterator<Item = (Option<Phase>, Vec<&Cell>)> {
        let phases = Phase::ALL.map(Some).into_iter().chain([None]);
        let groups = phases.map(|phase| (phase, self.cells.iter().filter(|cell| cell.phase == phase).collect()));
        groups.filter(|(_, cells): &(_, Vec<&Cell>)| !cells.is_empty())
    }

    #[must_use]
    pub fn cell(&self, name: &str) -> Option<&Cell> {
        self.cells.iter().find(|cell| cell.knob.name == name)
    }
}

impl Cell {
    /// Whether what it does isn't there yet, or not on: its first turn brings
    /// it in.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.adds.is_some() || self.knob.targets.iter().any(|target| target.is_waiting(self.knob.value))
    }

    /// What turning it to `to` writes on `owner`: the first time the macro
    /// too, and the effect it needs.
    #[must_use]
    pub fn turned(&self, project: &ProjectState, owner: Owner, to: Normalized) -> Vec<ProjectAction> {
        let mut actions = Vec::new();
        let mut knob = self.knob.clone();
        // What it does to its effect may read as another phase: it stays
        // where it was offered, under the finger.
        knob.phase = self.phase;
        if let Some(Added { layer, block, at }) = &self.adds {
            let number = project.next_block().to_string();
            for target in knob.targets.iter_mut().filter(|target| target.block == NEW) {
                target.block.clone_from(&number);
            }
            actions.push(ChainAction::AddBlock {
                layer: layer.clone(),
                block: Block {
                    id: number,
                    ..block.clone()
                },
                at: Some(*at),
            });
        }
        let name = knob.name.clone();
        if !self.is_stored {
            actions.push(ChainAction::PutMacro { knob, at: None });
        }
        actions.push(ChainAction::SetMacro { name, value: to });
        actions.into_iter().map(|action| EffectsAction { owner, action }.into()).collect()
    }
}

impl Sets {
    /// The macros of the track at `place`.
    #[must_use]
    pub fn page(&self, place: &Place<'_>) -> Page {
        let kept = place.chain.map(|chain| &chain.macro_set);
        let chosen = kept.and_then(|kept| kept.id.as_deref());
        let set = self.choose(chosen, place.is_master(), place.names.iter().copied());
        let mut offers = Offers::new(self, place, set);
        let stored = place.chain.map(|chain| offers.stored(chain)).unwrap_or_default();
        let named = set.macros.iter().filter_map(|id| self.recipe(id));
        let missing = named.filter(|recipe| !stored.iter().any(|cell| cell.knob.origin == recipe.id));
        // The ones that are about certain effects choose theirs first.
        let (certain, any): (Vec<&Recipe>, Vec<&Recipe>) = missing.partition(|recipe| !recipe.when.is_empty());
        let made: Vec<Cell> = certain.into_iter().chain(any).filter_map(|recipe| offers.made(recipe)).collect();
        // Each in its place on the page, with the name it goes by.
        let mut places: Vec<(String, String)> = Vec::new();
        let mut offered = made;
        for id in &set.macros {
            match id.as_str() {
                SET_LOW_CUT => {
                    places.push((LOW_CUT.to_owned(), LOW_CUT_NAME.to_owned()));
                    offered.extend(offers.low_cut());
                }
                SET_REGIONS => {
                    places.extend(
                        offers
                            .shown_regions()
                            .map(|region| (region_origin(&region.name), region.name.clone())),
                    );
                    offered.extend(offers.regions());
                }
                id => places.extend(self.recipe(id).map(|recipe| (recipe.id.clone(), recipe.name.clone()))),
            }
        }
        offered.retain(|cell| !kept.is_some_and(|kept| kept.without.contains(&cell.knob.origin)));
        Page {
            set: set.id.clone(),
            profile: offers.profile.id.clone(),
            cells: together(places, stored, offered),
        }
    }
}

/// At each of `places` (where a macro is from, and its name) the macro the
/// track has from there, else what is offered; and after them the others it
/// has.
fn together(places: Vec<(String, String)>, mut stored: Vec<Cell>, mut offered: Vec<Cell>) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for (origin, name) in places {
        // One made by hand is the one of its name.
        let is_it = |cell: &Cell| {
            let by_name = cell.knob.origin.is_empty() && cell.knob.name.eq_ignore_ascii_case(&name);
            cell.knob.origin == origin || by_name
        };
        if let Some(at) = stored.iter().position(is_it) {
            cells.push(stored.remove(at));
            continue;
        }
        let Some(at) = offered.iter().position(|cell| cell.knob.origin == origin) else {
            continue;
        };
        let mut offer = offered.swap_remove(at);
        let taken: BTreeSet<String> = cells.iter().chain(&stored).map(|cell| cell.knob.name.to_lowercase()).collect();
        let is_taken = |name: &str| taken.contains(&name.to_lowercase());
        if is_taken(&offer.knob.name) {
            let name = std::mem::take(&mut offer.knob.name);
            let numbered = (2..).map(|n| format!("{name} {n}")).find(|name| !is_taken(name));
            offer.knob.name = numbered.expect("there are more numbers than macros");
        }
        cells.push(offer);
    }
    cells.extend(stored);
    cells
}

fn region_origin(region: &str) -> String {
    format!("{REGION}{region}")
}

/// What a set comes to on one track.
struct Offers<'a> {
    sets: &'a Sets,
    place: &'a Place<'a>,
    set: &'a Set,
    effects: Effects<'a>,
    /// The track's own EQs that have bands.
    eqs: Vec<Read<'a>>,
    profile: &'a Profile,
    reserved: Reserved,
}

impl<'a> Offers<'a> {
    fn new(sets: &'a Sets, place: &'a Place<'a>, set: &'a Set) -> Self {
        let mut effects = Effects::of(sets, place);
        let eqs: Vec<Read<'a>> = effects.own(EQ).filter_map(|eq| sets.read(eq)).collect();
        let profile = Sets::chosen_profile(&eqs).or(set.profile.as_deref());
        let profile = sets.profiles.choose(profile, place.names.iter().copied());
        // A band a macro is about is that macro's, also while it is off; and
        // so is an effect, whatever it has been turned into.
        let mut reserved = Reserved::default();
        let inside = place.inside.iter().filter_map(|track| track.chain);
        for knob in place.chain.into_iter().chain(inside).flat_map(|chain| &chain.macros) {
            let recipe = sets.recipe(&knob.origin).filter(|recipe| !recipe.shares);
            for target in &knob.targets {
                if let Some(recipe) = recipe {
                    // A parallel return at full wet is controlled by its
                    // fader. The fader target has no block id, but its
                    // processor still belongs to this recipe after storing.
                    if target.is_strip() && recipe.moves.iter().any(|m| m.param == crate::library::LEVEL) {
                        if let Some(block) = target.on.and_then(|on| effects.on(on, &recipe.effect)) {
                            effects.keep(&block.id, &recipe.effect);
                        }
                    } else {
                        effects.keep(&target.block, &recipe.effect);
                    }
                }
            }
        }
        let own = place.chain.into_iter().flat_map(|chain| &chain.macros);
        for target in own.chain(place.others.iter().copied()).flat_map(|knob| &knob.targets) {
            reserved.keep(&target.block, &target.param);
        }
        Self {
            sets,
            place,
            set,
            effects,
            eqs,
            profile,
            reserved,
        }
    }

    /// `recipe` on what is here, or with the effect it adds.
    fn made(&mut self, recipe: &Recipe) -> Option<Cell> {
        let own = Wanted {
            effect: &recipe.effect,
            phase: (!recipe.shares).then(|| recipe.phase.into()),
            when: &recipe.when,
            tracks: &[],
            shares: recipe.shares,
            wakes: recipe.wakes,
        };
        let found = self.effects.find(own, !self.set.own_only);
        let aims = self.all_aimed(recipe, &found);
        // It is this one's too where there is nothing left of it to turn.
        if !recipe.shares {
            self.effects.take(&found);
        }
        let Some(aims) = aims else {
            // A second one is no help where the first is at its end, but for
            // an EQ with no band left.
            let adds = found.is_empty() || recipe.effect == EQ;
            return if adds { self.added(recipe) } else { None };
        };
        let mut knob = knob_of(recipe, aims, found.iter().all(|found| found.is_asleep) && !found.is_empty());
        if knob.targets.iter().all(MacroTarget::is_strip) && recipe.shows.is_none() {
            knob.shows = found.first().map(|effect| effect.block.id.clone());
        }
        Some(self.cell(knob, Some(recipe.phase.into()), recipe.shows.as_deref(), false))
    }

    /// Everything `recipe` moves, `found` being its own effects. `None`
    /// without its first, which says where the knob stands.
    fn all_aimed<'b>(&mut self, recipe: &Recipe, found: &[Found<'b>]) -> Option<Vec<Aim>>
    where
        'a: 'b,
    {
        let mut aims: Vec<Aim> = Vec::new();
        for (n, moved) in recipe.moves.iter().enumerate() {
            let more = self.aimed(recipe, moved, found);
            if n == 0 && more.is_empty() {
                return None;
            }
            for aim in more {
                if !aims.iter().any(|other| other.is_same(&aim)) {
                    aims.push(aim);
                }
            }
        }
        Some(aims)
    }

    /// What `moved` of `recipe` moves; `found` are the recipe's own effects.
    fn aimed<'b>(&mut self, recipe: &Recipe, moved: &Move, found: &[Found<'b>]) -> Vec<Aim>
    where
        'a: 'b,
    {
        let effect = recipe.effect_of(moved);
        if effect == STRIP {
            return self.strips(moved);
        }
        // One that only says when is about the recipe's own effects.
        let is_its_own = moved.effect.is_none() && moved.tracks.is_empty();
        let elsewhere = || {
            let wanted = Wanted {
                effect,
                phase: None,
                when: &moved.when,
                tracks: &moved.tracks,
                shares: true,
                wakes: recipe.wakes,
            };
            self.effects.find(wanted, !self.set.own_only)
        };
        let found: Vec<Found<'b>> = if is_its_own {
            let fits = |found: &&Found<'b>| self.sets.is_any(&moved.when, found.block);
            found.iter().filter(fits).copied().collect()
        } else {
            elsewhere()
        };
        if moved.is_of_a_band() {
            // Of each track its own; and of the track itself, for a macro
            // that is about a place in its sound and not about one EQ,
            // whichever of its EQs has that band.
            // (One whose bands can't be read, a model of an old desk, is an EQ
            // of its own all the same.)
            let is_here = |eq: &Found<'b>| eq.on.is_none() && eq.block.id != NEW;
            let is_a_place = recipe.shares && is_its_own && moved.when.is_empty() && !self.eqs.is_empty();
            let groups: Vec<Vec<Read<'b>>> = if is_a_place && found.iter().any(is_here) {
                vec![self.eqs_for(recipe.phase.into())]
            } else {
                found.iter().filter_map(|eq| Some(vec![self.sets.read(*eq)?])).collect()
            };
            let mut reserved = std::mem::take(&mut self.reserved);
            let aims = groups.iter().flat_map(|eqs| self.band(moved, eqs, &mut reserved)).collect();
            self.reserved = reserved;
            return aims;
        }
        let aims = found.iter().filter_map(|found| {
            let aim = self.sets.control(found, &moved.param)?.moved(moved)?;
            // What it is set to isn't heard: nothing to start from.
            Some(if found.is_asleep { aim.apart() } else { aim })
        });
        aims.collect()
    }

    /// The track's own EQs, those of `phase` first.
    fn eqs_for(&self, phase: Phase) -> Vec<Read<'a>> {
        let mut eqs = self.eqs.clone();
        eqs.sort_by_key(|eq| eq.found.phase != Some(phase));
        eqs
    }

    /// The band `moved` is about, of `eqs`.
    fn band(&self, moved: &Move, eqs: &[Read<'_>], reserved: &mut Reserved) -> Vec<Aim> {
        if let Some(name) = moved.region.as_deref() {
            return self
                .region(name)
                .map(|(profile, region)| self.sets.region_moved(eqs, profile, region, moved, reserved))
                .unwrap_or_default();
        }
        moved
            .hz
            .map(|hz| self.sets.place_moved(eqs, hz, moved, reserved))
            .unwrap_or_default()
    }

    /// The region called `name`: a set for several kinds of an instrument
    /// names one as the first of them has it.
    fn region(&self, name: &str) -> Option<(&'a Profile, &'a Region)> {
        let usual = self.set.usual_profile.as_deref().and_then(|id| self.sets.profiles.find(id));
        let mut profiles = std::iter::once(self.profile).chain(usual);
        profiles.find_map(|profile| Some((profile, profile.region(name)?)))
    }

    /// The place in the sound a macro from `origin` is about.
    fn place_in_the_sound(&self, origin: &str) -> Option<f64> {
        let middle = |name: &str| Some(self.region(name)?.1.middle());
        if let Some(name) = origin.strip_prefix(REGION) {
            return middle(name);
        }
        let recipe = self.sets.recipe(origin)?;
        let first = recipe.moves.first().filter(|first| recipe.effect_of(first) == EQ)?;
        first.region.as_deref().map_or(first.hz, middle)
    }

    /// The track's own strip, or those inside it that `moved` names.
    fn strips(&self, moved: &Move) -> Vec<Aim> {
        let control = |on: Option<signal::Owner>, held: &mixer::Strip| -> Option<Control> {
            let now = match moved.param.as_str() {
                strip::VOLUME => held.gain,
                strip::PAN => held.pan,
                strip::WIDTH if self.place.has_width => held.width,
                _ => return None,
            };
            on.map_or_else(|| own_strip(&moved.param, now), |owner| fader(owner, &moved.param, now))
        };
        let controls: Vec<Control> = if moved.tracks.is_empty() {
            control(None, &self.place.strip).into_iter().collect()
        } else {
            let tracks = self.effects.tracks(&moved.tracks);
            tracks.filter_map(|(track, _)| control(Some(track.owner), &track.strip)).collect()
        };
        controls.into_iter().filter_map(|control| control.moved(moved)).collect()
    }

    /// `recipe` with its effect put in, which does nothing until it's turned.
    fn added(&mut self, recipe: &Recipe) -> Option<Cell> {
        // A new EQ is flat as it is.
        let is_flat = recipe.effect == EQ && recipe.moves.first().is_some_and(Move::is_of_a_band);
        if recipe.adds.is_empty() && !is_flat {
            return None;
        }
        let phase: Phase = recipe.phase.into();
        let mut block = Block::signal(NEW, recipe.effect.as_str());
        // It is chosen by its name too: called so, it is found again.
        if !recipe.when.is_empty() {
            block.name.clone_from(&recipe.name);
        }
        let (switch, values): (Vec<_>, Vec<_>) = recipe.adds.iter().partition(|start| start.param == BYPASS);
        block.bypass = switch.iter().any(|start| start.value >= 0.5);
        block.params = values.into_iter().map(|start| (start.param.clone(), start.value)).collect();
        // Said only where its effect alone doesn't say it.
        block.phase = Some(phase).filter(|phase| self.sets.phase_of(&block) != Some(*phase));
        let (layer, at) = self.place_of(phase);
        let found = Found {
            on: None,
            layer: &layer,
            block: &block,
            phase: Some(phase),
            fader: None,
            is_asleep: false,
        };
        let aims = self.all_aimed(recipe, &[found])?;
        let knob = knob_of(recipe, aims, false);
        Some(self.with_added(
            knob,
            phase,
            Added {
                layer: layer.clone(),
                block,
                at,
            },
        ))
    }

    fn with_added(&self, knob: Macro, phase: Phase, adds: Added) -> Cell {
        let knob = Macro {
            phase: Some(phase),
            ..knob
        };
        let says = self.says(&knob, Some(&adds.block));
        Cell {
            says,
            phase: Some(phase),
            is_stored: false,
            adds: Some(adds),
            shown: None,
            hz: self.place_in_the_sound(&knob.origin),
            is_off: false,
            knob,
        }
    }

    /// Where an effect of `phase` goes: after the last that comes no later.
    fn place_of(&self, phase: Phase) -> (String, u32) {
        let none = || new_chain(self.place.owner);
        let made;
        let chain = match self.place.chain {
            Some(chain) if !chain.lanes.is_empty() => chain,
            _ => {
                made = none();
                &made
            }
        };
        let layer = &chain.lanes[0];
        let of = |block: &Block| self.sets.phase_of(block);
        let before = layer.blocks.iter().rposition(|block| of(block).is_some_and(|other| other <= phase));
        // An instrument, and what nobody knows, stays in front.
        let front = || layer.blocks.iter().take_while(|block| of(block).is_none()).count();
        let at = before.map_or_else(front, |last| last + 1);
        (layer.name.clone(), u32::try_from(at).unwrap_or(u32::MAX))
    }

    /// The EQ of the track, or one to put in.
    fn low_cut(&mut self) -> Option<Cell> {
        self.of_an_eq(Phase::Rescue, |sets, eqs, profile, reserved| {
            let aims = sets.low_cut_moved(eqs, profile, reserved);
            let knob = Macro {
                name: LOW_CUT_NAME.to_owned(),
                reads: reading::VALUE.to_owned(),
                family: family::LOW.to_owned(),
                origin: LOW_CUT.to_owned(),
                ..Macro::default()
            };
            (knob, aims)
        })
    }

    /// The regions the set shows.
    fn shown_regions(&self) -> impl Iterator<Item = &'a Region> + use<'a> {
        let only: &'a [String] = &self.set.regions;
        let is_shown = move |name: &str| only.is_empty() || only.iter().any(|shown| shown.eq_ignore_ascii_case(name));
        self.profile.regions.iter().filter(move |region| is_shown(&region.name))
    }

    /// Every one of them, a macro each.
    fn regions(&mut self) -> Vec<Cell> {
        let db = self.set.regions_db;
        let shown: Vec<_> = self.shown_regions().collect();
        let cells = shown.into_iter().map(|region| {
            let family = if region.middle() < LOW_END_HZ { family::LOW } else { family::HIGH };
            self.of_an_eq(Phase::Tone, |sets, eqs, profile, reserved| {
                let aims = sets.region_moved(eqs, profile, region, &whole_region(db), reserved);
                let knob = Macro {
                    name: region.name.clone(),
                    reads: reading::VALUE.to_owned(),
                    family: family.to_owned(),
                    origin: region_origin(&region.name),
                    ..Macro::default()
                };
                (knob, aims)
            })
        });
        cells.flatten().collect()
    }

    /// The macro `made` comes to on the track's EQs, those of `phase` first;
    /// or on a new one.
    fn of_an_eq(&mut self, phase: Phase, made: impl Fn(&Sets, &[Read<'_>], &Profile, &mut Reserved) -> (Macro, Vec<Aim>)) -> Option<Cell> {
        if !self.eqs.is_empty() {
            let eqs = self.eqs_for(phase);
            let (knob, aims) = made(self.sets, &eqs, self.profile, &mut self.reserved);
            let knob = standing(knob, aims, None)?;
            return Some(self.cell(knob, Some(phase), None, false));
        }
        let mut block = Block::signal(NEW, EQ);
        block.phase = Some(phase).filter(|phase| self.sets.phase_of(&block) != Some(*phase));
        let (layer, at) = self.place_of(phase);
        let found = Found {
            on: None,
            layer: &layer,
            block: &block,
            phase: Some(phase),
            fader: None,
            is_asleep: false,
        };
        let (knob, aims) = made(self.sets, &[self.sets.read(found)?], self.profile, &mut Reserved::default());
        let knob = standing(knob, aims, None)?;
        Some(self.with_added(
            knob,
            phase,
            Added {
                layer: layer.clone(),
                block,
                at,
            },
        ))
    }

    /// The macros `chain` has.
    fn stored(&self, chain: &Chain) -> Vec<Cell> {
        let cells = chain.macros.iter().map(|knob| self.cell(knob.clone(), knob.phase, None, true));
        cells.collect()
    }

    /// A macro of what is here. `phase` is its group when what it moves has
    /// none; `shows` the effect whose picture it has, when it says so.
    fn cell(&self, mut knob: Macro, phase: Option<Phase>, shows: Option<&str>, is_stored: bool) -> Cell {
        let blocks: Vec<&Block> = {
            let ids = knob.targets.iter().filter(|target| !target.is_strip());
            ids.filter_map(|target| self.effects.with_id(&target.block)).collect()
        };
        if let Some(shows) = shows {
            let moved = blocks.iter().copied().find(|block| crate::library::effect_of(block) == Some(shows));
            // A fader's: the effect on its track.
            let tracks = || knob.targets.iter().filter_map(|target| target.on);
            let shown = moved.or_else(|| tracks().find_map(|on| self.effects.on(on, shows)));
            knob.shows = shown.map(|block| block.id.clone());
        }
        let first = blocks.first();
        // Of an effect that does several things, and of an EQ, each stands
        // where it says. The others where their effect is; but turning one
        // makes something else of its effect (a gentle compressor levels), so
        // then it stays where it was.
        let is_of_an_eq = knob.origin == LOW_CUT || knob.origin.starts_with(REGION);
        let says_itself = is_of_an_eq || self.sets.recipe(&knob.origin).is_some_and(|recipe| recipe.shares);
        let phase = if says_itself {
            phase.or_else(|| self.sets.phase_of(first?))
        } else {
            let kept = phase.filter(|_| is_stored);
            let said = first.and_then(|block| block.phase);
            said.or(kept).or_else(|| self.sets.phase_of(first?)).or(phase)
        };
        knob.phase = phase;
        let is_off = !blocks.is_empty() && blocks.iter().all(|block| self.effects.is_off(&block.id));
        Cell {
            phase,
            is_stored,
            adds: None,
            shown: shown(&knob),
            hz: self.place_in_the_sound(&knob.origin),
            says: self.says(&knob, blocks.first().copied()),
            is_off,
            knob,
        }
    }

    /// The first parameter of a `knob` that reads as that, in its own unit.
    fn says(&self, knob: &Macro, block: Option<&Block>) -> Option<String> {
        if knob.reads != reading::VALUE {
            return None;
        }
        let first = knob.targets.first()?;
        let is_waiting = first.apart && first.middle.is_some_and(|middle| middle.knob == knob.value);
        if is_waiting {
            return Some("off".to_owned());
        }
        // What it is on: someone may have moved it since the knob was.
        let is_on = block.filter(|_| !first.is_strip());
        let is_on = is_on.and_then(|block| self.sets.value(block, &first.param));
        let value = is_on.unwrap_or_else(|| first.value_at(knob.value));
        let parameter = if first.is_strip() {
            own_strip(&first.param, value)?.parameter
        } else {
            let (_, parameter) = self.sets.parameter(crate::library::effect_of(block?)?, &first.param)?;
            parameter.clone()
        };
        let text = parameter.text(value);
        Some(match parameter.unit {
            Unit::Decibels if value > 0.0 && !text.starts_with("0.0") => format!("+{text}"),
            _ => text,
        })
    }
}

/// Which effect's picture shows what `knob` does: the one it says, else the
/// first it moves.
fn shown(knob: &Macro) -> Option<Shown> {
    let moved = || knob.targets.iter().filter(|target| !target.is_strip());
    let first = || moved().next().map(|target| target.block.clone());
    let block = knob.shows.clone().or_else(first)?;
    let band = moved()
        .filter(|target| target.block == block)
        .find_map(|target| band_of(&target.param));
    Some(Shown {
        block: BlockId(block.parse().ok()?),
        band,
    })
}

/// `recipe`'s macro; at 0 if it `is_asleep` till it's turned.
fn knob_of(recipe: &Recipe, aims: Vec<Aim>, is_asleep: bool) -> Macro {
    let knob = Macro {
        name: recipe.name.clone(),
        reads: recipe.reads.clone(),
        family: recipe.family.clone(),
        origin: recipe.id.clone(),
        phase: Some(recipe.phase.into()),
        ..Macro::default()
    };
    let rest = if is_asleep { Some(0.0) } else { recipe.rest };
    standing(knob, aims, rest).expect("asked with something to move")
}

/// `knob` where the first of `aims` is now, or at `rest`, with all of them:
/// nothing changes until it leaves that place. `None` with none.
fn standing(knob: Macro, aims: Vec<Aim>, rest: Option<f64>) -> Option<Macro> {
    let value = Normalized::new(rest.unwrap_or(aims.first()?.place));
    Some(Macro {
        value,
        rest: Some(value),
        targets: aims.into_iter().map(|aim| aim.at(value)).collect(),
        ..knob
    })
}
