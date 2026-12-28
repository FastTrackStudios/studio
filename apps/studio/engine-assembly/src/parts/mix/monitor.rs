//! Each armed input has its own insert state. The ordinary graph still
//! plays that track's items and supplies the recording clock.
use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LowLatency {
    #[default]
    Automatic,
    Always,
    Off,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MonitorRoute {
    pub direct: bool,
    pub frames: u32,
    pub reason: Option<String>,
}

#[derive(Default)]
pub(crate) struct Monitoring {
    loopback: bool,
    mode: LowLatency,
    pending: Option<LowLatency>,
    decisions: BTreeMap<TrackId, bool>,
    paths: BTreeMap<TrackId, Path>,
    reasons: BTreeMap<TrackId, String>,
}

impl Engine {
    pub fn set_low_latency(&self, mode: LowLatency) -> bool {
        if self.transport.sent().playing {
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).monitoring.pending = Some(mode);
            return false;
        }
        let project = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.monitoring.pending = None;
        if mix.monitoring.mode != mode {
            mix.monitoring.mode = mode;
            mix.follow(&project);
        }
        true
    }

    pub fn monitor_route(&self, track: TrackId) -> MonitorRoute {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let path = mix.monitoring.paths.get(&track);
        MonitorRoute {
            direct: path.is_some(),
            frames: path.map_or_else(|| mix.graph.latency(), |path| path.frames),
            reason: mix.monitoring.reasons.get(&track).cloned(),
        }
    }
}

#[derive(Default)]
struct Path {
    nodes: Vec<NodeId>,
    faders: Vec<(Role, Fader)>,
    inserts: Vec<Insert>,
    frames: u32,
    roles: std::collections::BTreeSet<Role>,
    sources: Vec<(NodeId, NodeId)>,
}

struct Insert {
    id: Effect,
    node: NodeId,
    dry: bool,
    lanes: Vec<(u32, Vec<curve::Point>)>,
    control: effect_slot::EffectSlotController,
    parameters: effect_making::Parameters,
    collect: effect_making::Collect,
    block: signal::Block,
}

fn level(project: &ProjectState, role: Role) -> (strip_fader::Settings, strip_fader::Lanes) {
    match role {
        Role::Master => (strips::master_settings(project), strips::master_lanes(project)),
        Role::Fader(id) => (strips::track_settings(project, id), strips::track_lanes(project, id)),
        Role::Send(id) => (strips::send_settings(project, id), strips::send_lanes(project, id)),
        Role::Trim(id) => (strips::trim_settings(project, id), Default::default()),
        Role::PreFx(id) => (strips::PRE_FX, strips::pre_fx_lanes(project, id)),
        _ => unreachable!("only strip controls have levels"),
    }
}

impl Monitoring {
    pub(super) fn levels(&mut self, project: &ProjectState) {
        for path in self.paths.values_mut() {
            for (role, fader) in &mut path.faders {
                let (settings, lanes) = level(project, *role);
                fader.follow(settings, lanes);
            }
        }
    }
}

impl Path {
    fn remove(self, graph: &mut GraphController) -> Result<(), GraphError> {
        for node in self.nodes {
            graph.remove(node)?;
        }
        for (input, to) in self.sources {
            graph.connect(input, "out", to, "in")?;
        }
        Ok(())
    }

    fn insert(&mut self, mix: &mut Mix, project: &ProjectState, id: Effect, dry: bool) -> Result<NodeId, String> {
        let run = project_graph::effects::find(&project.effects, id).ok_or("Missing insert")?;
        let block = run.block.into_owned();
        if mix
            .effects
            .get(&id)
            .is_none_or(|n| n.instance.is_some() || n.laid.wide() || n.controller.is_none())
        {
            return Err(format!("{} needs the ordinary route", block.name));
        }
        let making = effects::Making {
            rate: mix.rate,
            max_frames: mix.max_frames,
            channels: 2,
            rendering: mix.rendering,
        };
        let made = effects::make_caught(&block, &mix.built_ins, None, making).map_err(|why| format!("{}: {why}", block.name))?;
        let latency = (made.parameters)(&block.params).unwrap_or_else(|| made.processor.latency());
        let latency = if run.on { latency } else { 0 };
        let (control, slot) = EffectSlot::with_most_latency(made.processor, mix.rate, mix.channels, run.on, run.wet, made.most_latency);

        let node = mix.graph.add(slot).map_err(problem)?;
        self.nodes.push(node);
        self.inserts.push(Insert {
            id,
            node,
            dry,
            lanes: Vec::new(),
            control,
            parameters: made.parameters,
            collect: made.collect,
            block,
        });
        mix.graph.set_latency(node, latency).map_err(problem)?;
        Ok(node)
    }

    fn fader(&mut self, mix: &mut Mix, project: &ProjectState, role: Role) -> Result<NodeId, String> {
        let (settings, lanes) = level(project, role);
        let (controller, processor) = StripFader::new(settings, mix.rate);
        let mut fader = Fader::new(controller);
        fader.follow(settings, lanes);
        self.faders.push((role, fader));
        let node = mix.graph.add(processor).map_err(problem)?;
        self.nodes.push(node);
        Ok(node)
    }
}

fn problem(why: GraphError) -> String {
    why.to_string()
}

impl Path {
    fn build(&mut self, mix: &mut Mix, project: &ProjectState, track: TrackId) -> Result<(), String> {
        let source = Role::Input(track);
        let input = mix.nodes[&source];
        let clock = mix.nodes[&Role::Transport];
        let mut work = vec![(source, input, 0u32, true, false)];
        let mut dry = false;
        // Follow the same taps and parent routing as playback. Each send
        // branches from the processor it actually taps, before or after pan.
        while let Some((from, previous, delay, own, sent)) = work.pop() {
            self.roles.insert(from);
            let targets: Vec<_> = mix
                .applied
                .connections()
                .iter()
                .filter(|c| c.from == from && c.output == "out")
                .map(|c| (c.to, c.input))
                .collect();
            for (role, port) in targets {
                // A meter is a sink. Tapping it here never returns the
                // microphone to the compensated master or the recording.
                if let Role::Meter(_) = role {
                    let meter = *mix.nodes.get(&role).ok_or("Missing meter")?;
                    mix.graph.connect(previous, "out", meter, "in").map_err(problem)?;
                    self.roles.insert(role);
                    continue;
                }
                if matches!(role, Role::LiveTap(_) | Role::MasterMeter) {
                    continue;
                }
                if port != "in" || self.nodes.len() > 256 {
                    return Err("Coupled or wide routing".into());
                }
                let mut own = own;
                let mut sent = sent;
                let node = match role {
                    Role::Effect(_) if !own => {
                        work.push((role, previous, delay, false, sent));
                        continue;
                    }
                    Role::Effect(id) => self.insert(mix, project, id, !sent)?,
                    Role::Send(_) => {
                        own = true;
                        sent = true;
                        self.fader(mix, project, role)?
                    }
                    Role::Fader(_) => {
                        own = false;
                        self.fader(mix, project, role)?
                    }
                    Role::Master | Role::PreFx(_) | Role::Trim(_) => self.fader(mix, project, role)?,
                    _ => return Err("Dedicated hardware routing".into()),
                };
                mix.graph.connect(previous, "out", node, "in").map_err(problem)?;
                mix.graph.connect(clock, "timeline", node, "timeline").map_err(problem)?;
                let delay = delay.saturating_add(mix.graph.latency_of(node).unwrap_or(0));
                if role != Role::Master {
                    work.push((role, node, delay, own, sent));
                    continue;
                }
                if !sent {
                    self.frames = delay;
                    dry = true;
                }
                for output in project.mixer.master_outputs.iter().filter(|o| !o.muted) {
                    let out = mix
                        .graph
                        .add_monitor_output(output.outputs.start, output.outputs.count, output.gain as f32)
                        .map_err(problem)?;
                    self.nodes.push(out);
                    mix.graph.connect(node, "out", out, "in").map_err(problem)?;
                }
            }
        }
        if !dry {
            return Err("No direct master route".into());
        }
        for edge in mix
            .applied
            .connections()
            .iter()
            .filter(|c| c.from == source && c.input == "in" && !matches!(c.to, Role::LiveTap(_)))
        {
            let to = *mix.nodes.get(&edge.to).ok_or("Missing input destination")?;
            mix.graph.disconnect(input, "out", to, "in").map_err(problem)?;
            self.sources.push((input, to));
        }
        Ok(())
    }
}

impl Mix {
    // An edit on another track must not restart this input's amp or its tails.
    pub(super) fn release_changed_monitors(&mut self, changes: &Changes<Role>) -> Result<(), GraphError> {
        if self.monitoring.paths.is_empty() {
            return Ok(());
        }
        let changed = |role: Role| matches!(role, Role::Hardware { .. });
        let outputs = changes.remove.iter().chain(&changes.add).any(|role| changed(*role));
        for (_, path) in self.monitoring.paths.extract_if(.., |_, path| {
            outputs
                || changes.remove.iter().any(|role| path.roles.contains(role))
                || changes
                    .connect
                    .iter()
                    .chain(&changes.disconnect)
                    .any(|edge| path.roles.contains(&edge.from) && edge.output == "out")
        }) {
            path.remove(&mut self.graph)?;
            self.uncommitted = true;
        }
        Ok(())
    }

    pub(super) fn follow_monitor_delays(&mut self) {
        for path in self.monitoring.paths.values_mut() {
            path.frames = 0;
            for insert in &mut path.inserts {
                let Some(source) = self.effects.get(&insert.id) else {
                    continue;
                };
                let latency = source.compensated();
                if self.graph.latency_of(insert.node) != Some(latency) && self.graph.set_latency(insert.node, latency).is_ok() {
                    self.uncommitted = true;
                }
                if insert.dry {
                    path.frames = path.frames.saturating_add(latency);
                }
                if insert.lanes != source.lanes {
                    insert.lanes.clone_from(&source.lanes);
                    insert.control.play(effect_slot::Lanes::new(insert.lanes.clone()));
                }
            }
        }
    }

    fn clear_monitors(&mut self) -> Result<(), GraphError> {
        for (_, path) in std::mem::take(&mut self.monitoring.paths) {
            path.remove(&mut self.graph)?;
            self.uncommitted = true;
        }
        Ok(())
    }

    pub(super) fn follow_monitors(&mut self, project: &ProjectState) {
        self.monitoring.reasons.clear();
        let enabled = (self.rendering == effect_making::Rendering::Live || self.monitoring.loopback)
            && !self.inputs.is_empty()
            && match self.monitoring.mode {
                LowLatency::Off => false,
                LowLatency::Always => true,
                LowLatency::Automatic => {
                    u64::from(if self.uncommitted {
                        self.graph.planned_latency()
                    } else {
                        self.graph.latency()
                    }) * 1000
                        > u64::from(self.rate.hz()) * 3
                }
            };
        // An unrelated latency edit must not change an already armed
        // musician's route mid-pass. Newly armed tracks use today's delay.
        let rolling = self.transport_clock.sent().playing;
        self.monitoring.decisions.retain(|id, _| rolling && self.inputs.contains_key(id));
        if !enabled && self.monitoring.decisions.is_empty() {
            if let Err(e) = self.clear_monitors() {
                self.fault(&e);
            }
        }
        for track in self.inputs.keys().copied().collect::<Vec<_>>() {
            if !*self.monitoring.decisions.entry(track).or_insert(enabled) {
                continue;
            }
            if let Some(path) = self.monitoring.paths.get_mut(&track) {
                for insert in &mut path.inserts {
                    if let Some(run) = project_graph::effects::find(&project.effects, insert.id) {
                        (insert.collect)();
                        insert.control.collect();
                        if insert.block.params != run.block.params {
                            (insert.parameters)(&run.block.params);
                            insert.block.params.clone_from(&run.block.params);
                            insert.control.touch();
                        }
                        insert
                            .control
                            .follow_compensated(run.on, run.wet, self.effects.get(&insert.id).map_or(0, EffectNode::compensated));
                    }
                }
                continue;
            }
            let mut path = Path::default();
            match path.build(self, project, track) {
                Ok(()) => {
                    self.monitoring.paths.insert(track, path);
                    self.uncommitted = true;
                }
                Err(reason) => {
                    if let Err(e) = path.remove(&mut self.graph) {
                        self.fault(&e);
                    }
                    self.monitoring.reasons.insert(track, reason);
                }
            }
        }
        self.monitoring.levels(project);
    }
}

impl Monitoring {
    pub(crate) fn new(loopback: bool) -> Self {
        Self {
            loopback,
            ..Default::default()
        }
    }
}

impl LowLatency {
    pub(crate) fn from_setting(value: u32) -> Self {
        match value {
            0 => Self::Automatic,
            1 => Self::Always,
            _ => Self::Off,
        }
    }
}
impl Monitoring {
    pub(crate) fn take_pending(&mut self) -> bool {
        let reassess = self.mode == LowLatency::Automatic && !self.decisions.is_empty();
        if let Some(mode) = self.pending.take() {
            self.mode = mode;
            true
        } else {
            reassess
        }
    }
}
impl Engine {
    pub fn monitor_description(&self, track: TrackId) -> Option<String> {
        let route = self.monitor_route(track);
        if !self.mix.lock().unwrap_or_else(PoisonError::into_inner).inputs.contains_key(&track) {
            return None;
        }
        let name = if route.direct { "Direct" } else { "Through mix" };
        let ms = f64::from(route.frames) * 1000.0 / f64::from(self.config.rate.hz());
        let reason = route.reason.map(|why| format!(" · {why}")).unwrap_or_default();
        Some(format!("{name} · {ms:.2} ms + buffers{reason}"))
    }
}
