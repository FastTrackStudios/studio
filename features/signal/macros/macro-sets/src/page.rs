//! A track's macros, all of them: the ones it has, and beside them what its
//! set offers for the effects that are on it.

use std::collections::BTreeSet;

use effect_chains::{BlockId, EffectsAction, Owner, new_chain};
use eq_regions::Profile;
use parameters::{Normalized, Unit, strip};
use project::{ProjectAction, ProjectState};
use signal::{BYPASS, Block, Chain, ChainAction, Macro, Phase, family, reading};

use crate::Sets;
use crate::aim::{Aim, Control, fader, own_strip};
use crate::bands::{EQ, Read, Reserved, band_of, whole_region};
use crate::find::{Effects, Found, Wanted};
use crate::library::{Move, Recipe, SET_LOW_CUT, SET_REGIONS, STRIP, Set};
use crate::place::Place;

/// [`Macro::origin`] of an EQ's low cut.
pub const LOW_CUT: &str = SET_LOW_CUT;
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
    /// What turning it to `to` writes on `owner`: the first time the macro
    /// too, and the effect it needs.
    #[must_use]
    pub fn turned(&self, project: &ProjectState, owner: Owner, to: Normalized) -> Vec<ProjectAction> {
        let mut actions = Vec::new();
        let mut knob = self.knob.clone();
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
        let named: Vec<&Recipe> = set.macros.iter().filter_map(|id| self.recipe(id)).collect();
        // The ones that are about certain effects choose theirs first.
        let (certain, any): (Vec<&Recipe>, Vec<&Recipe>) = named.into_iter().partition(|recipe| !recipe.when.is_empty());
        let made: Vec<Cell> = certain.into_iter().chain(any).filter_map(|recipe| offers.made(recipe)).collect();
        let mut offered = Vec::new();
        for id in &set.macros {
            match id.as_str() {
                SET_LOW_CUT => offered.extend(offers.low_cut()),
                SET_REGIONS => offered.extend(offers.regions()),
                id => offered.extend(made.iter().filter(|cell| cell.knob.origin == id).cloned()),
            }
        }
        let without = |cell: &Cell| kept.is_some_and(|kept| kept.without.contains(&cell.knob.origin));
        offered.retain(|cell| !without(cell));
        let stored = place.chain.map(|chain| offers.stored(chain)).unwrap_or_default();
        Page {
            set: set.id.clone(),
            profile: offers.profile.id.clone(),
            cells: together(stored, offered),
        }
    }
}

/// The macros a track has, each in the place of the offer it was, the others
/// after them; and the offers it hasn't taken.
fn together(mut stored: Vec<Cell>, offered: Vec<Cell>) -> Vec<Cell> {
    let is_same = |stored: &Cell, offer: &Cell| {
        let same_name = stored.knob.name.eq_ignore_ascii_case(&offer.knob.name);
        stored.knob.origin == offer.knob.origin || (stored.knob.origin.is_empty() && same_name)
    };
    let mut cells: Vec<Cell> = Vec::new();
    for mut offer in offered {
        if let Some(at) = stored.iter().position(|stored| is_same(stored, &offer)) {
            cells.push(stored.remove(at));
            continue;
        }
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
        let effects = Effects::of(sets, place);
        let eqs: Vec<Read<'a>> = effects.own(EQ).filter_map(|eq| sets.read(eq)).collect();
        let profile = Sets::chosen_profile(&eqs).or(set.profile.as_deref());
        let profile = sets.profiles.choose(profile, place.names.iter().copied());
        // A band a macro is about is that macro's, also while it is off.
        let mut reserved = Reserved::default();
        for target in place.chain.iter().flat_map(|chain| &chain.macros).flat_map(|knob| &knob.targets) {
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
        let Some(aims) = self.all_aimed(recipe, &found) else {
            // A second one is no help where the first is at its end, but for
            // an EQ with no band left.
            return if found.is_empty() || recipe.effect == EQ {
                self.added(recipe)
            } else {
                None
            };
        };
        if !recipe.shares {
            self.effects.take(&found);
        }
        let knob = knob_of(recipe, aims, found.iter().all(|found| found.is_asleep) && !found.is_empty());
        Some(self.cell(knob, Some(recipe.phase.into()), recipe.shows.as_deref()))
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
            // (Of each track its own.)
            let mut reserved = std::mem::take(&mut self.reserved);
            let aims = found.iter().flat_map(|eq| self.band(moved, *eq, &mut reserved)).collect();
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

    /// The band `moved` is about, of `eq`.
    fn band(&self, moved: &Move, eq: Found<'_>, reserved: &mut Reserved) -> Vec<Aim> {
        let Some(eq) = self.sets.read(eq) else { return Vec::new() };
        let region = moved.region.as_deref().and_then(|name| self.profile.region(name));
        match (region, moved.hz) {
            (Some(region), _) => self.sets.region_moved(&[eq], self.profile, region, moved, reserved),
            (None, Some(hz)) => self.sets.place_moved(&[eq], hz, moved, reserved),
            (None, None) => Vec::new(),
        }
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
        let says = self.says(&knob, Some(&adds.block));
        Cell {
            says,
            phase: Some(phase),
            is_stored: false,
            adds: Some(adds),
            shown: None,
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
                name: "Low cut".to_owned(),
                reads: reading::VALUE.to_owned(),
                family: family::LOW.to_owned(),
                origin: LOW_CUT.to_owned(),
                ..Macro::default()
            };
            (knob, aims)
        })
    }

    /// Every region the set shows, a macro each.
    fn regions(&mut self) -> Vec<Cell> {
        let (only, db) = (&self.set.regions, self.set.regions_db);
        let is_shown = |name: &str| only.is_empty() || only.iter().any(|shown| shown.eq_ignore_ascii_case(name));
        let shown: Vec<_> = self.profile.regions.iter().filter(|region| is_shown(&region.name)).collect();
        let cells = shown.into_iter().map(|region| {
            let family = if region.middle() < LOW_END_HZ { family::LOW } else { family::HIGH };
            self.of_an_eq(Phase::Tone, |sets, eqs, profile, reserved| {
                let aims = sets.region_moved(eqs, profile, region, &whole_region(db), reserved);
                let knob = Macro {
                    name: region.name.clone(),
                    reads: reading::VALUE.to_owned(),
                    family: family.to_owned(),
                    origin: format!("{REGION}{}", region.name),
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
            let mut eqs = self.eqs.clone();
            eqs.sort_by_key(|eq| eq.found.phase != Some(phase));
            let (knob, aims) = made(self.sets, &eqs, self.profile, &mut self.reserved);
            let knob = standing(knob, aims, None)?;
            return Some(self.cell(knob, Some(phase), None));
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
        let cells = chain.macros.iter().map(|knob| Cell {
            is_stored: true,
            ..self.cell(knob.clone(), knob.phase, None)
        });
        cells.collect()
    }

    /// A macro of what is here. `phase` is its group when what it moves has
    /// none; `shows` the effect whose picture it has, when it says so.
    fn cell(&self, mut knob: Macro, phase: Option<Phase>, shows: Option<&str>) -> Cell {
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
        let of_first = blocks.first().and_then(|block| self.sets.phase_of(block));
        // Of an effect that does several things, each stands where it says.
        let shares = self.sets.recipe(&knob.origin).is_some_and(|recipe| recipe.shares);
        let is_off = !blocks.is_empty() && blocks.iter().all(|block| self.effects.is_off(&block.id));
        Cell {
            phase: if shares { phase.or(of_first) } else { of_first.or(phase) },
            is_stored: false,
            adds: None,
            shown: shown(&knob),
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
        let value = first.value_at(knob.value);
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
