//! Split only a serial, self-contained stereo master. Side chains,
//! envelopes and hosted state belong to the complete song graph.
use super::*;
use crate::effects::{self, BuiltInsRef, Made, Making};
use audio::Audio;
use processor::{Format, Inputs, Kind, Outputs, PortBuffer, Processor};
use render_engine::album::master::{BLOCK, Chain as Rack, Factory, Settings};
use time::SampleRate;

pub(crate) fn settings(plan: &setlist::AlbumTrack) -> Settings {
    Settings {
        version_b: plan.version_b,
        rack: plan.masters[usize::from(plan.version_b)].clone(),
        drive: plan.drive_tenths_db,
        ceiling: plan.ceiling_tenths_db,
        trim: plan.trim_tenths_db,
    }
}

impl SongAsItWas {
    pub(crate) fn split_album(&mut self) -> Result<(Factory, Option<String>), String> {
        // A hardware cue feed routes directly to Outlet, after Master. It
        // must never be summed into the stereo album (e.g. a drummer's click).
        for send in self.state.routing.clone().sends() {
            if matches!(send.to, routing::Destination::Hardware { .. }) {
                self.state.routing = self
                    .state
                    .routing
                    .apply(&self.state.tracks, &routing::RoutingAction::RemoveSend { id: send.id })
                    .map_err(|e| e.to_string())?;
            }
        }
        let built = self.mix.lock().unwrap_or_else(PoisonError::into_inner).built_ins.clone();
        let rate = self.config.rate;
        let empty = effect_chains::new_chain(Chain::Master);
        let chain = self.state.effects.chain(Chain::Master).cloned().unwrap_or_else(|| empty.clone());
        let automated = self
            .state
            .automation
            .envelopes()
            .iter()
            .any(|e| self.state.mode_owner(&e.target) == Some(automation::ModeOwner::Master));
        let why = if automated {
            Some("Master automation".to_string())
        } else if self.state.mixer.master != Default::default() && chain.lanes.iter().any(|l| !l.blocks.is_empty()) {
            Some("Master strip after inserts".into())
        } else {
            build(&chain, &Settings::default(), rate, &built).err()
        };
        let inherited = if why.is_some() {
            // Preserve the original graph and automation. The album rack
            // follows the exact printed session in this case.
            if !automated {
                let _ = self.master_for_album(&Default::default());
            }
            empty
        } else {
            self.state.effects = self.state.effects.with_owners(|owner| owner != Chain::Master);
            chain
        };
        Ok((Arc::new(move |settings| build(&inherited, settings, rate, &built)), why))
    }
}

fn build(inherited: &signal::Chain, settings: &Settings, rate: SampleRate, built: &BuiltInsRef) -> Result<Rack, String> {
    let mut chain: signal::Chain = if settings.rack.is_empty() {
        inherited.clone()
    } else {
        serde_json::from_str(&settings.rack).map_err(|e| e.to_string())?
    };
    let mut rack = Rack::empty();
    if chain.lanes.len() != 1 || chain.inputs != 2 || chain.outputs != 2 || !chain.macros.is_empty() {
        return Err("Parallel or mapped master".into());
    }
    let layer = &mut chain.lanes[0];
    if layer.port.is_some()
        || layer.to.is_some()
        || layer.trigger.is_some()
        || layer.output != 0
        || layer.mute
        || layer.gain_db != 0.
        || !layer.sends.is_empty()
        || !layer.trims.is_empty()
        || !layer.bypass_phases.is_empty()
    {
        return Err("Routed master".into());
    }
    let limit = |b: &signal::Block| b.kind.processor().id == "master-limiter";
    if settings.drive.is_some() || settings.ceiling.is_some() {
        if !layer.blocks.iter().any(limit) {
            let id = layer
                .blocks
                .iter()
                .filter_map(|b| b.id.parse::<u64>().ok())
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            layer.blocks.push(signal::Block::signal(id.to_string(), "master-limiter"));
        }
    }
    let mut limiter_stage = None;
    let mut stages = Vec::<Made>::new();
    let chain_len = layer.blocks.len();
    for (i, block) in layer.blocks.iter_mut().enumerate() {
        let kind = block.kind.processor();
        if block.unloaded
            || kind.format != plugin_host::Format::BuiltIn
            || !matches!(
                kind.id.as_str(),
                "eq" | "comp" | "saturation" | "master-limiter" | "limiter" | "gain" | "multiband" | "stereo"
            )
        {
            return Err(format!("{} · session graph", block.shown_name()));
        }
        if block.wet != 1. || block.key.is_some() || block.state.is_some() {
            return Err("Wet mix or saved device state".into());
        }
        if block.bypass || chain.bypass {
            continue;
        }
        if limit(block) {
            if i + 1 != chain_len {
                return Err("Place the true peak limiter last".into());
            }
            block.params.insert("match".into(), 0.);
            for (key, val) in [("ceiling", settings.ceiling), ("in_gain", settings.drive)] {
                if let Some(v) = val {
                    block.params.insert(key.into(), f64::from(v) / 10.);
                }
            }
            rack.ceiling = Some(*block.params.get("ceiling").unwrap_or(&-1.));
            let (controller, processor) = limiter_engine::MasterLimiter::new(rate, BLOCK as u32);
            let contract = limiter::master_parameters();
            let placed = block
                .params
                .iter()
                .filter_map(|(k, v)| effects::place(&contract, k, *v))
                .map(|(i, v)| (i.to_string(), v))
                .collect();
            controller.set_all(effect_making::slot_values(&placed));
            rack.latency += processor.latency() as usize;
            rack.names.push(block.shown_name().to_owned());
            limiter_stage = Some((controller, processor));
            continue;
        }
        let made = effects::make_caught(
            block,
            built,
            None,
            Making {
                rate,
                max_frames: BLOCK as u32,
                channels: 2,
                rendering: effect_making::Rendering::Offline,
            },
        )
        .map_err(|e| e.to_string())?;
        (made.parameters)(&block.params);
        rack.latency += made.processor.latency() as usize;
        rack.names.push(block.shown_name().to_owned());
        stages.push(made);
    }
    rack.rack = serde_json::to_string(&chain).map_err(|e| e.to_string())?;
    if !stages.is_empty() || limiter_stage.is_some() {
        let buffer = || {
            PortBuffer::new(
                Kind::of::<Audio>(),
                &Format {
                    max_frames: BLOCK as u32,
                    channels: 2,
                    events: 16,
                },
            )
        };
        let mut input = [buffer(), buffer()];
        let mut output = [buffer()];
        rack.process = Some(Box::new(move |samples, at| {
            let frames = samples.len() / 2;
            let block = time::Block::new(at as u64, frames as u32, rate);
            input[1].clear(frames as u32);
            for (side, channel) in input[0].get_mut::<Audio>().unwrap().channels_mut().enumerate() {
                for (x, pair) in channel.iter_mut().zip(samples.chunks_exact(2)) {
                    *x = pair[side];
                }
            }
            for made in &mut stages {
                output[0].clear(frames as u32);
                made.processor.process(&block, &Inputs::new(&input), &mut Outputs::new(&mut output));
                std::mem::swap(&mut input[0], &mut output[0]);
            }
            let peak = |port: &PortBuffer| {
                let a = port.get::<Audio>().unwrap();
                (0..2).flat_map(|i| &a.channel(i)[..frames]).fold(0f32, |p, x| p.max(x.abs()))
            };
            let before = peak(&input[0]);
            let mut reduction = 0.;
            if let Some((_, limiter)) = &mut limiter_stage {
                output[0].clear(frames as u32);
                limiter.process(&block, &Inputs::new(&input), &mut Outputs::new(&mut output));
                reduction = limiter.reduction_db();
                std::mem::swap(&mut input[0], &mut output[0]);
            }
            let result = input[0].get::<Audio>().unwrap();
            for (i, pair) in samples.chunks_exact_mut(2).enumerate() {
                pair[0] = result.channel(0)[i];
                pair[1] = result.channel(1)[i];
            }
            [before, peak(&input[0]), reduction]
        }));
    }
    Ok(rack)
}
