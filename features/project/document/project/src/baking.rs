//! Modulation written as automation: what a parameter's routes make of it
//! over a stretch of the song, as its envelope's points, and the routes
//! switched off in the same step.

use alloc::vec::Vec;

use automation::{Author, Automation, AutomationAction, AutomationError, EnvelopeId, EnvelopeTime, neutral};
use curve::{Point, value_at};
use effect_chains::{EffectChains, EffectsAction};
use parameter_modulation::{Place, Route, Source, depth_from, depth_key, depth_of, depth_to, heard};
use parameters::{Address, Holder};
use signal::ChainAction;
use time::Seconds;

use crate::{ProjectError, ProjectState};

/// How many points of a cycle are worked out before thinning.
const A_CYCLE: f64 = 64.0;
/// The nearest and the furthest those are, in seconds.
const STEPS: (f64, f64) = (0.0005, 0.01);
/// How far the points left may be from the curve, of the parameter's range.
const NEAR: f64 = 0.002;

/// The routes of one block, with the envelopes on their depths.
struct Swung<'a> {
    routes: &'a [Route],
    depths: Vec<(u32, Vec<Point>)>,
}

impl Swung<'_> {
    /// Those that are on and move `key`.
    fn on<'b>(&'b self, key: &str) -> Vec<&'b Route> {
        self.routes.iter().filter(|route| route.enabled && route.parameter == key).collect()
    }

    /// What everything on `key` adds at `place`, as the slot sums it.
    fn offset(&self, key: &str, place: Place) -> Result<f64, AutomationError> {
        let mut sum = 0.0;
        for route in self.on(key) {
            let source = route.source.at(place).ok_or(AutomationError::FollowsASound)?;
            let depth = self.depths.iter().find(|(id, _)| *id == route.id);
            let set = depth.and_then(|(_, points)| value_at(points, place.seconds));
            let moved = self.offset(&depth_key(route.id), place)?;
            sum += route.offset(source, depth_from(heard(set.unwrap_or_else(|| depth_to(route.depth)), moved)));
        }
        Ok(sum)
    }

    /// Every route that has a hand in `key`, those on its routes' depths too.
    fn all_on(&self, key: &str) -> Vec<&Route> {
        let mut all = self.on(key);
        let mut n = 0;
        while let Some(route) = all.get(n) {
            all.extend(self.on(&depth_key(route.id)));
            n += 1;
        }
        all
    }
}

impl ProjectState {
    /// What envelope on `address` plays, in seconds; none with none that does.
    fn plays_on(&self, address: &Address) -> Option<Vec<Point>> {
        let envelope = self.automation.on(address).filter(|envelope| self.plays(envelope))?;
        Some(automation::flatten_in_seconds(envelope, &self.automation_items, &self.tempo))
    }

    /// [`AutomationAction::BakeModulation`].
    pub(crate) fn bake_modulation(
        &self,
        address: &Address,
        (from, to): (f64, f64),
        around: Option<f64>,
    ) -> Result<(Automation, EffectChains), ProjectError> {
        automation::Span { from, to }.check()?;
        let Holder::Slot(number) = address.holder else {
            return Err(AutomationError::NotModulated.into());
        };
        let (owner, layer, block) = self.effects.block(number).ok_or(AutomationError::NotModulated)?;
        let key = signal::parameter_key(&address.parameter);
        let depth_on = |route: &Route| {
            let on = Address::new(address.holder, parameters::ParameterId::Name(depth_key(route.id)));
            Some((route.id, self.plays_on(&on)?))
        };
        let swung = Swung {
            routes: &block.modulation,
            depths: block.modulation.iter().filter_map(depth_on).collect(),
        };
        let baked = swung.all_on(&key);
        if baked.is_empty() {
            return Err(AutomationError::NotModulated.into());
        }
        let ridden = self.plays_on(address);
        if ridden.is_none() && around.is_none() {
            return Err(AutomationError::NeedsItsValue.into());
        }
        let base = |at: f64| {
            let ride = ridden.as_ref().and_then(|points| value_at(points, at));
            ride.or(around).unwrap_or_else(|| neutral(address))
        };

        // Points near enough together for the quickest of them.
        let cycle = |route: &&Route| match &route.source {
            Source::Wave { rate, .. } | Source::Pattern { rate, .. } => Some(self.cycle_at(*rate, from)),
            Source::Follower { .. } => None,
        };
        let quickest = baked.iter().filter_map(cycle).fold(f64::INFINITY, f64::min);
        let step = (quickest / A_CYCLE).clamp(STEPS.0, STEPS.1);
        let mut drawn = Vec::new();
        let mut n = 0_u32;
        loop {
            let at = (from + f64::from(n) * step).min(to);
            let place = Place {
                seconds: at,
                quarters: self.tempo.beats_at(Seconds(at)).0,
            };
            drawn.push(Point::new(at, heard(base(at), swung.offset(&key, place)?)));
            if at >= to {
                break;
            }
            n += 1;
        }
        let keep = curve::thin(&drawn, NEAR);
        let kept = drawn.into_iter().zip(keep).filter(|(_, keep)| *keep).map(|(point, _)| point);
        // As it was up to there, and from there on.
        let points = core::iter::once(Point::new(from, base(from)))
            .chain(kept)
            .chain([Point::new(to, base(to))]);

        let mut automation = self.automation.clone();
        let id = match automation.on(address) {
            Some(envelope) => envelope.id,
            None => {
                let last = automation.envelopes().iter().map(|envelope| envelope.id.0).max().unwrap_or(0);
                let new_id = EnvelopeId(last + 1);
                let address = address.clone();
                automation = automation.apply(&AutomationAction::Automate { address, new_id })?;
                new_id
            }
        };
        let on_beats = automation.get(id).is_some_and(|envelope| envelope.time != EnvelopeTime::Seconds);
        let points = points.map(|point| Point {
            at: if on_beats {
                self.tempo.beats_at(Seconds(point.at)).0
            } else {
                point.at
            },
            ..point
        });
        automation = automation.apply(&AutomationAction::WriteAuthored {
            id,
            author: Author::User,
            points: points.collect(),
            keep_user_edits: false,
        })?;

        let mut effects = self.effects.clone();
        for route in baked.iter().filter(|route| depth_of(&route.parameter).is_none()) {
            let action = ChainAction::SetModulation {
                layer: layer.into(),
                block: block.id.clone(),
                route: Route {
                    enabled: false,
                    ..(*route).clone()
                },
            };
            effects = effects.apply(&EffectsAction { owner, action }, |_| true)?;
        }
        Ok((automation, effects))
    }

    /// How long a cycle at `rate` lasts at `at`, in seconds.
    fn cycle_at(&self, rate: parameter_modulation::Rate, at: f64) -> f64 {
        match rate {
            parameter_modulation::Rate::Hertz(rate) => 1.0 / rate,
            parameter_modulation::Rate::Quarters(length) => {
                let from = self.tempo.beats_at(Seconds(at)).0;
                self.tempo.seconds_at(time::Beats(from + length)).0 - at
            }
        }
    }
}
