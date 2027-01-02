//! Browser inserts share the desktop processors, dry delay and bypass fade.
use super::MAX_FRAMES;
use effect_slot::{EffectSlot, EffectSlotController, Lanes, Routed};
use note_effects::NoteEffect;
use parameters::{Holder, Normalized, Parameter, ParameterId};
use processor::Processor;
use project::ProjectState;
use project_graph::{
    Effect, Takes,
    effects::{Run, find, numbered},
};
use sampler_engine::SamplerController;
use signal::{Block, BlockKind};
use std::collections::BTreeMap;
use std::sync::Arc;
use time::SampleRate;

/// The built-in that plays a sampled instrument.
const SAMPLER: &str = "sampler";
/// The built-in effects made here: the desktop's, less those that read
/// files (a capture, a microphone's model) or follow notes (pitch
/// correction, the drum trigger).
const EFFECTS: [&str; 15] = [
    "saturation",
    "eq",
    "gate",
    "comp",
    "de-esser",
    "bass-channel",
    "limiter",
    "master-limiter",
    "transient",
    "bass-enhancer",
    "pitch",
    "unison",
    "delay",
    "reverb",
    "modulation",
];

pub fn takes(block: &Block) -> Option<Takes> {
    let BlockKind::Signal(name) = &block.kind else { return None };
    // The guide's own voices are synthesized; a folder of them isn't here.
    if name == SAMPLER || name == "synth" || (name == "guide" && block.state.is_none()) {
        return Some(Takes::Midi);
    }
    if name == "bass-enhancer" {
        return Some(Takes::AudioWithMidiTap);
    }
    if NoteEffect::named(name).is_some() {
        return Some(Takes::Notes);
    }
    EFFECTS.contains(&name.as_str()).then_some(Takes::Audio)
}

/// Whether one of its modulation routes follows its sidechain.
fn follows_its_key(block: &Block) -> bool {
    let listens = |route: &parameter_modulation::Route| route.enabled && route.source.listens_to_the_key();
    block.modulation.iter().any(listens)
}

pub fn takes_key(block: &Block) -> bool {
    follows_its_key(block)
        || matches!(&block.kind,BlockKind::Signal(n) if matches!(n.as_str(), "gate" | "eq" | "comp" | "de-esser" | "saturation"))
}

type Apply = Box<dyn Fn(&[(u32, Normalized)]) -> u32>;
pub struct Insert {
    pub kind: BlockKind,
    /// The instrument it plays, when it's a sampler, and what gives it one.
    pub sampler: Option<(String, Arc<SamplerController>)>,
    contract: Vec<Parameter>,
    last: Option<BTreeMap<String, f64>>,
    slot: EffectSlotController,
    apply: Apply,
    lanes: Vec<(u32, Vec<curve::Point>)>,
    routes: Vec<Routed>,
    /// It was made with a sidechain for its followers.
    follows_its_key: bool,
}

impl Insert {
    /// Whether `run` is a sampler with another instrument than the one made:
    /// it is made again.
    pub fn plays_another(&self, run: &Run<'_>) -> bool {
        let named = run.block.state.as_deref().unwrap_or_default();
        self.sampler.as_ref().is_some_and(|(playing, _)| playing != named)
    }

    /// The lane the parameter a block's `key` names plays on, or a
    /// modulation route's depth.
    fn lane_of(&self, key: &str) -> Option<u32> {
        effect_slot::depth_lane(key).or_else(|| {
            let place = self.contract.iter().position(|p| signal::parameter_key(&p.id) == key)?;
            u32::try_from(place).ok()
        })
    }

    /// Whether `run` needs another slot than the one made: its followers
    /// listen to a sidechain it has no input for, or no longer do.
    pub fn listens_elsewhere(&self, run: &Run<'_>) -> bool {
        self.follows_its_key != follows_its_key(&run.block)
    }

    pub fn follow(&mut self, project: &ProjectState, id: Effect) -> Option<u32> {
        let Effect::Block(number) = id else { return None };
        let run = find(&project.effects, id)?;
        self.slot.follow(run.on, run.wet);
        self.slot.collect();
        let mut lanes: Vec<_> = project
            .automation
            .envelopes()
            .iter()
            .filter(|e| e.target.holder == Holder::Slot(number) && project.plays(e))
            .filter_map(|e| {
                let index = match &e.target.parameter {
                    ParameterId::Number(n) => *n,
                    ParameterId::Name(key) => self.lane_of(key)?,
                };
                Some((index, strip_fader::strips::played(project, e)))
            })
            .collect();
        // What swings them, each around its envelope or what it's set to.
        let on = run.block.modulation.iter().filter(|route| route.enabled);
        let routes: Vec<Routed> = on
            .filter_map(|route| {
                Some(Routed {
                    lane: self.lane_of(&route.parameter)?,
                    route: route.clone(),
                })
            })
            .collect();
        for place in routes.iter().map(|routed| routed.lane) {
            if !lanes.iter().any(|(each, _)| *each == place)
                && let Some(parameter) = self.contract.get(place as usize)
            {
                let plain = run.block.held(&self.contract, place as usize).unwrap_or(parameter.default);
                lanes.push((place, vec![curve::Point::new(0.0, parameter.normalize(plain).get())]));
            }
        }
        if lanes != self.lanes || routes != self.routes {
            self.slot.play(Lanes::new(lanes.clone()).swung(routes.clone()));
            self.lanes = lanes;
            self.routes = routes;
        }
        if self.last.as_ref() == Some(&run.block.params) {
            return None;
        }
        let values: Vec<_> = run
            .block
            .params
            .iter()
            .filter_map(|(key, value)| {
                if let Some(n) = numbered(key) {
                    return Some((n, Normalized::new(*value)));
                }
                let (i, p) = self
                    .contract
                    .iter()
                    .enumerate()
                    .find(|(_, p)| signal::parameter_key(&p.id) == *key)?;
                Some((i as u32, p.normalize(*value)))
            })
            .collect();
        self.last = Some(run.block.params.clone());
        self.slot.touch();
        Some((self.apply)(&values))
    }
}

pub fn new(rate: SampleRate, run: &Run<'_>) -> (Insert, EffectSlot) {
    let BlockKind::Signal(name) = &run.block.kind else {
        unreachable!("native insert")
    };
    macro_rules! variable {
        ($pair:expr,$params:expr) => {{
            let (ctrl, processor) = $pair;
            let max = ctrl.most_latency();
            let apply: Apply = Box::new(move |v| {
                ctrl.set_all(v.iter().copied());
                ctrl.latency()
            });
            (Box::new(processor) as Box<dyn Processor>, max, apply, $params)
        }};
    }
    macro_rules! fixed{
        ($pair:expr,$params:expr $(,$collect:ident)?)=>{{
            let (ctrl,processor)=$pair;
            let latency=processor.latency();
            let apply:Apply=Box::new(move|v|{let _=ctrl.set_all(v.iter().copied());$(ctrl.$collect();)? latency});
            (Box::new(processor) as Box<dyn Processor>,latency,apply,$params)
        }};
    }
    let mut playing = None;
    let (processor, max, apply, contract) = match name.as_str() {
        SAMPLER => {
            let (controller, processor) = sampler_engine::Sampler::new(MAX_FRAMES);
            let controller = Arc::new(controller);
            playing = Some((run.block.state.clone().unwrap_or_default(), controller.clone()));
            let latency = processor.latency();
            let apply: Apply = Box::new(move |values| {
                controller.set_all(values.iter().copied());
                controller.collect();
                latency
            });
            (Box::new(processor) as Box<dyn Processor>, latency, apply, sampler::parameters())
        }
        "saturation" => variable!(saturation_engine::Saturation::new(rate, MAX_FRAMES), saturation::parameters()),
        "eq" => {
            let (controller, processor) = eq_engine::Eq::from_slot(&run.block.params, rate, MAX_FRAMES);
            variable!((controller, processor.with_sidechain()), eq::parameters())
        }
        "de-esser" => variable!(deesser_engine::Deesser::new(rate), deesser::parameters()),
        "unison" => variable!(unison_engine::Unison::new(rate, MAX_FRAMES), unison::parameters()),
        "pitch" => {
            let (controller, processor) = pitch_engine::Pitch::new(rate, MAX_FRAMES);
            let max = controller.most_latency();
            let apply: Apply = Box::new(move |values| {
                let _ = controller.set_all(values.iter().copied());
                controller.collect();
                controller.latency()
            });
            (Box::new(processor) as Box<dyn Processor>, max, apply, pitch::parameters())
        }
        "transient" => fixed!(transient_engine::Transient::new(rate), transient::parameters()),
        "bass-enhancer" => variable!(bass_enhancer_engine::BassEnhancer::new(rate), bass_enhancer::parameters()),
        "synth" => {
            let (controller, processor) = synth_engine::Synth::new(MAX_FRAMES, rate.hz() as f32);
            // Its first generator: the queue is empty, so it's always taken.
            let _ = controller.play(Box::new(synth_dsp::NativeOscillator::new(rate.hz())));
            fixed!((controller, processor), synth::parameters(), collect)
        }
        "guide" => {
            let processor = guide_instrument::GuideInstrument::new(guide_instrument::Kit::synthesized(rate.hz()));
            let apply: Apply = Box::new(|_| 0);
            (Box::new(processor) as Box<dyn Processor>, 0, apply, Vec::new())
        }
        "comp" => variable!(comp_engine::Comp::new(rate, MAX_FRAMES), comp::parameters()),
        "gate" => variable!(gate_engine::Gate::new(rate), gate::parameters()),
        "bass-channel" => variable!(
            bass_channel_engine::BassChannel::with_state(rate, [None, None], run.block.state.as_deref())
                .expect("valid engine rate and built-in microphones"),
            bass_channel::parameters()
        ),
        "limiter" => variable!(limiter_engine::Limiter::new(rate, MAX_FRAMES), limiter::parameters()),
        "master-limiter" => fixed!(limiter_engine::MasterLimiter::new(rate, MAX_FRAMES), limiter::master_parameters()),
        "delay" => fixed!(delay_engine::Delay::new(rate, MAX_FRAMES), delay::parameters(), collect),
        "reverb" => fixed!(reverb_engine::Reverb::new(rate, MAX_FRAMES), reverb::parameters(), collect),
        "modulation" => fixed!(
            modulation_engine::Modulation::new(rate, MAX_FRAMES),
            modulation::parameters(),
            collect
        ),
        name => {
            let effect = NoteEffect::named(name).expect("supported insert");
            fixed!(note_effects_engine::NoteEffects::new(effect, rate), effect.parameters())
        }
    };
    let (slot, processor) = EffectSlot::with_most_latency(processor, rate, 2, run.on, run.wet, max);
    let processor = if follows_its_key(&run.block) {
        processor.with_a_key()
    } else {
        processor
    };
    (
        Insert {
            kind: run.block.kind.clone(),
            sampler: playing,
            contract,
            slot,
            apply,
            last: None,
            lanes: Vec::new(),
            routes: Vec::new(),
            follows_its_key: follows_its_key(&run.block),
        },
        processor,
    )
}
