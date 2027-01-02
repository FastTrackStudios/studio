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
    /// The device has inputs: a render's copy has none, and nobody plays it.
    inputs: bool,
    mode: LowLatency,
    pending: Option<(LowLatency, u32)>,
    room: Option<u32>,
    decisions: BTreeMap<TrackId, bool>,
    paths: BTreeMap<TrackId, Path>,
    reasons: BTreeMap<TrackId, String>,
}

impl Engine {
    pub fn set_low_latency(&self, mode: LowLatency) -> bool {
        let device = self.device_status().latency;
        let frames = (u64::from(self.config.rate.hz()) * u64::from(self.device_settings().recording.monitor_ms) / 1000) as u32;
        let room = frames.saturating_sub(device.input_frames).saturating_sub(device.output_frames);
        if self.transport.sent().playing {
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).monitoring.pending = Some((mode, room));
            return false;
        }
        let project = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.monitoring.pending = None;
        if mix.monitoring.mode != mode || mix.monitoring.room != Some(room) {
            mix.monitoring.room = Some(room);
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

    /// How late somebody playing into `track` is heard, frames, beside the
    /// device: the way they're heard, and the patch of a live rig there.
    pub fn monitored_late(&self, track: TrackId) -> u32 {
        let patch = self.rig_on(track).map_or(0, |rig| rig.latency());
        self.monitor_route(track).frames.saturating_add(patch)
    }

    /// The parts that play late for somebody playing live through the same
    /// rig, in the order of their rigs.
    ///
    /// # Errors
    ///
    /// [`Settling`](crate::Settling): ask again in a moment.
    pub fn parts_late(&self) -> Result<Vec<PartLate>, crate::Settling> {
        let project = self.project.state();
        Ok(self.settled_mix()?.parts_late(&project))
    }
}

/// What's recorded in front of a rig plays late, as somebody plays live
/// through that rig and can't be given a way past the mix: waiting with the
/// mix would hold them up, so the part gives way.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartLate {
    /// Whose effects the rig is in.
    pub on: effect_chains::Owner,
    /// How late, frames: the patch's look-ahead.
    pub frames: u32,
    /// What keeps the player from a way past the mix.
    pub why: String,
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
    routes: Vec<effect_slot::Routed>,
    control: effect_slot::EffectSlotController,
    parameters: effect_making::Parameters,
    collect: effect_making::Collect,
    block: signal::Block,
    /// The rig this is a live copy of: as late as its patch, and no later.
    rig: Option<Arc<crate::rig::RigPatches>>,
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
        for rig in self.inserts.iter().filter_map(|insert| insert.rig.as_ref()) {
            rig.let_live_go();
        }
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
        let making = effects::Making {
            rate: mix.rate,
            max_frames: mix.max_frames,
            channels: 2,
            rendering: mix.rendering,
        };
        let rig = mix.effects.get(&id).and_then(|node| node.patches.clone());
        let made = match &rig {
            Some(rig) => rig.play_live(&block, &mix.built_ins, making),
            None => effects::make_caught(&block, &mix.built_ins, None, making),
        };
        let made = made.map_err(|why| format!("{}: {why}", block.name))?;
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
            routes: Vec::new(),
            control,
            parameters: made.parameters,
            collect: made.collect,
            block,
            rig,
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

/// Whether the input of `track` can be given a way of its own: asked before
/// anything is made for it (a rig's captures take a while to read).
fn passable(mix: &Mix, project: &ProjectState, track: TrackId) -> Result<(), String> {
    let mut work = vec![(Role::Input(track), true)];
    let mut seen = std::collections::BTreeSet::new();
    while let Some((from, own)) = work.pop() {
        for edge in mix.applied.connections().iter().filter(|c| c.from == from && c.output == "out") {
            let own = match edge.to {
                Role::Meter(_) | Role::LiveTap(_) | Role::MasterMeter => continue,
                Role::Phase(_) => return Err("Mix phases need the ordinary route".into()),
                Role::Mastered => return Err("The mastering section needs the ordinary route".into()),
                _ if edge.input != "in" => return Err("Coupled or wide routing".into()),
                Role::Effect(id) if own => {
                    let node = mix.effects.get(&id);
                    if node.is_none_or(|n| n.instance.is_some() || n.laid.wide() || n.controller.is_none()) {
                        let run = project_graph::effects::find(&project.effects, id).ok_or("Missing insert")?;
                        return Err(format!("{} needs the ordinary route", run.block.name));
                    }
                    true
                }
                Role::Effect(_) => false,
                Role::Send(_) => true,
                Role::Fader(_) => false,
                Role::Master => continue,
                Role::PreFx(_) | Role::Trim(_) => own,
                _ => return Err("Dedicated hardware routing".into()),
            };
            if seen.insert((edge.to, own)) {
                work.push((edge.to, own));
            }
        }
    }
    Ok(())
}

impl Path {
    fn build(&mut self, mix: &mut Mix, project: &ProjectState, track: TrackId) -> Result<(), String> {
        passable(mix, project, track)?;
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
                    Role::Phase(_) => return Err("Mix phases need the ordinary route".into()),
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
                let latency = if insert.rig.is_some() { 0 } else { source.compensated() };
                if self.graph.latency_of(insert.node) != Some(latency) && self.graph.set_latency(insert.node, latency).is_ok() {
                    self.uncommitted = true;
                }
                if insert.dry {
                    path.frames = path.frames.saturating_add(latency);
                }
                if insert.lanes != source.lanes || insert.routes != source.routes {
                    insert.lanes.clone_from(&source.lanes);
                    insert.routes.clone_from(&source.routes);
                    insert
                        .control
                        .play(effect_slot::Lanes::new(insert.lanes.clone()).swung(insert.routes.clone()));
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
        let enabled = self.passes_the_mix()
            && !self.inputs.is_empty()
            && match self.monitoring.mode {
                LowLatency::Off => false,
                LowLatency::Always => true,
                LowLatency::Automatic => {
                    let delay = if self.uncommitted {
                        self.graph.planned_latency()
                    } else {
                        self.graph.latency()
                    };
                    // Keep the existing 3 ms ceiling, switching earlier if
                    // the buffers leave less of the musician's budget.
                    delay > self.monitoring.room.unwrap_or(u32::MAX) || u64::from(delay) * 1000 > u64::from(self.rate.hz()) * 3
                }
            };
        // An unrelated latency edit must not change an already armed
        // musician's route mid-pass. Newly armed tracks use today's delay.
        let rolling = self.transport_clock.sent().playing;
        self.monitoring.decisions.retain(|id, _| rolling && self.inputs.contains_key(id));
        // Nor may somebody playing over a part recorded through the same
        // rig wait as long as that part is made to.
        let to_pass = self.rigs_to_pass();
        if !enabled
            && to_pass.is_empty()
            && self.monitoring.decisions.is_empty()
            && let Err(e) = self.clear_monitors()
        {
            self.fault(&e);
        }
        for track in self.inputs.keys().copied().collect::<Vec<_>>() {
            let wanted = enabled || to_pass.contains(&track);
            if !*self.monitoring.decisions.entry(track).or_insert(wanted) {
                if let Some(path) = self.monitoring.paths.remove(&track) {
                    self.uncommitted = true;
                    if let Err(e) = path.remove(&mut self.graph) {
                        self.fault(&e);
                    }
                }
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
                        let compensated = match insert.rig {
                            Some(_) => 0,
                            None => self.effects.get(&insert.id).map_or(0, EffectNode::compensated),
                        };
                        insert.control.follow_compensated(run.on, run.wet, compensated);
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

/// What a rig hears.
#[derive(Default)]
struct Hears {
    /// The tracks somebody plays into live, by their inputs…
    inputs: Vec<TrackId>,
    /// …or by their keys, which have no way past the mix.
    keys: bool,
    /// What's on the tracks: recordings, and instruments their notes play.
    recorded: bool,
}

impl Mix {
    /// Whether an input can be given a way past the mix at all.
    fn passes_the_mix(&self) -> bool {
        self.rendering == effect_making::Rendering::Live || self.monitoring.loopback
    }

    /// Whose sound goes into the rig `id`, through whatever is before it.
    fn heard_by(&self, id: Effect) -> Hears {
        let live = self.monitoring.inputs || self.passes_the_mix();
        let mut hears = Hears::default();
        let mut seen = std::collections::BTreeSet::from([Role::Effect(id)]);
        let mut work = vec![Role::Effect(id)];
        while let Some(to) = work.pop() {
            let sound = |input| input != "timeline" && (to != Role::Effect(id) || input != "midi");
            for edge in self.applied.connections().iter().filter(|edge| edge.to == to && sound(edge.input)) {
                match edge.from {
                    Role::Input(track) if live => hears.inputs.push(track),
                    Role::MidiInput(_) => hears.keys |= live,
                    Role::Player { .. } => hears.recorded = true,
                    _ => {}
                }
                if seen.insert(edge.from) {
                    work.push(edge.from);
                }
            }
        }
        hears
    }

    /// Whether the rig `id` is to be in time with the other tracks, going by
    /// what it hears: somebody's playing alone waits for nothing. Decided
    /// while stopped, or the whole song would move as it plays.
    fn in_time(&self, id: Effect, hears: &Hears) -> bool {
        let before = self.effects.get(&id).and_then(|node| node.lined_up);
        let rolling = self.transport_clock.sent().playing;
        before
            .filter(|_| rolling)
            .unwrap_or(hears.recorded || (hears.inputs.is_empty() && !hears.keys))
    }

    fn rigs(&self) -> Vec<Effect> {
        let holds = |(id, node): (&Effect, &EffectNode)| node.patches.is_some().then_some(*id);
        self.effects.iter().filter_map(holds).collect()
    }

    /// Whether a rig came to wait with the mix since its inputs were last
    /// given a way past it (one that can't be given one has a reason).
    pub(super) fn a_rig_holds_somebody_up(&self) -> bool {
        let Monitoring { paths, reasons, .. } = &self.monitoring;
        let to_pass = self.rigs_to_pass();
        to_pass
            .iter()
            .any(|track| !paths.contains_key(track) && !reasons.contains_key(track))
    }

    /// [`Engine::parts_late`].
    fn parts_late(&self, project: &ProjectState) -> Vec<PartLate> {
        let late = |id: Effect| {
            let node = self.effects.get(&id).filter(|node| node.on && node.lined_up == Some(false))?;
            let frames = node.patches.as_ref()?.latency();
            let hears = self.heard_by(id);
            (frames > 0 && hears.recorded).then_some(())?;
            let reason = hears.inputs.iter().find_map(|track| self.monitoring.reasons.get(track));
            let why = match reason {
                Some(reason) => reason.clone(),
                None if hears.keys => "Keys are played through the mix".into(),
                // Lined up once the song stops ([`Mix::in_time`]).
                None => "Until playback stops".into(),
            };
            let on = project_graph::effects::find(&project.effects, id)?.owner;
            Some(PartLate { on, frames, why })
        };
        self.rigs().into_iter().filter_map(late).collect()
    }

    /// The tracks whose inputs go into a rig that is to wait with the mix:
    /// they are to be heard past it.
    pub(super) fn rigs_to_pass(&self) -> std::collections::BTreeSet<TrackId> {
        if self.monitoring.mode == LowLatency::Off || !self.passes_the_mix() {
            return Default::default();
        }
        let waits = |id: &Effect| {
            let node = self.effects.get(id);
            node.and_then(|node| node.patches.as_ref()).is_some_and(|rig| rig.holds_back() > 0)
        };
        let hears = self.rigs().into_iter().filter(waits).map(|id| (id, self.heard_by(id)));
        hears
            .filter(|(id, hears)| !hears.keys && self.in_time(*id, hears))
            .flat_map(|(_, hears)| hears.inputs)
            .collect()
    }

    /// Each rig in time with the other tracks, the graph waiting for its
    /// slowest patch; one somebody is heard through live waits for nothing
    /// (but with low-latency monitoring off: then they asked to be heard
    /// through the mix).
    pub(super) fn follow_rigs(&mut self) {
        for id in self.rigs() {
            let hears = self.heard_by(id);
            let passed = self.monitoring.mode == LowLatency::Off
                || (!hears.keys && hears.inputs.iter().all(|track| self.monitoring.paths.contains_key(track)));
            let lined_up = passed && self.in_time(id, &hears);
            let Some(node) = self.effects.get_mut(&id) else { continue };
            let Some(rig) = &node.patches else { continue };
            rig.line_up(lined_up);
            node.lined_up = Some(lined_up);
            node.latency = if lined_up { rig.holds_back() } else { 0 };
            let compensated = node.compensated();
            if let Some(at) = self.nodes.get(&Role::Effect(id))
                && self.graph.latency_of(*at) != Some(compensated)
                && self.graph.set_latency(*at, compensated).is_ok()
            {
                self.uncommitted = true;
            }
        }
    }
}

impl Monitoring {
    pub(crate) fn new(loopback: bool, inputs: bool) -> Self {
        Self {
            loopback,
            inputs,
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
        if let Some((mode, room)) = self.pending.take() {
            self.room = Some(room);
            self.mode = mode;
            true
        } else {
            reassess
        }
    }
}
impl Engine {
    /// Report the dominant insert on the live copy, or in the compensated
    /// mix. A delay on a different track can hold the whole mix back.
    pub fn monitor_warning(&self, track: TrackId) -> Option<String> {
        let budget = self.device_settings().recording.monitor_ms;
        let device = self.device_status().latency;
        let hardware = device.input_frames.saturating_add(device.output_frames);
        let processing = self.monitored_late(track);
        let ms = |frames: u32| f64::from(frames) * 1000. / f64::from(self.config.rate.hz());
        let total = ms(hardware.saturating_add(processing));
        if total <= f64::from(budget) {
            return None;
        }
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let largest = match mix.monitoring.paths.get(&track) {
            Some(path) => path
                .inserts
                .iter()
                .map(|i| (mix.graph.latency_of(i.node).unwrap_or(0), i.block.shown_name()))
                .max_by_key(|p| p.0),
            None => mix
                .effects
                .values()
                .map(|node| (node.compensated(), node.made.shown_name()))
                .max_by_key(|p| p.0),
        };
        let cause = match largest {
            Some((frames, name)) if frames > 0 && !name.is_empty() => format!("largest insert {name} · {:.2} ms", ms(frames)),
            _ if hardware >= processing => format!("device {:.2} ms", ms(hardware)),
            _ => format!("mix {:.2} ms", ms(processing)),
        };
        Some(format!("{total:.2} ms exceeds {budget} ms · {cause}"))
    }

    pub fn monitor_description(&self, track: TrackId) -> Option<String> {
        let route = self.monitor_route(track);
        if !self.mix.lock().unwrap_or_else(PoisonError::into_inner).inputs.contains_key(&track) {
            return None;
        }
        let name = if route.direct { "Direct" } else { "Through mix" };
        let ms = f64::from(self.monitored_late(track)) * 1000.0 / f64::from(self.config.rate.hz());
        let reason = route.reason.map(|why| format!(" · {why}")).unwrap_or_default();
        let device = self.device_status().latency;
        let buffers = f64::from(device.input_frames.saturating_add(device.output_frames)) * 1000. / f64::from(self.config.rate.hz());
        let warning = self.monitor_warning(track).map(|w| format!(" · {w}")).unwrap_or_default();
        Some(format!(
            "{name} · {:.2} ms (device {buffers:.2} + mix {ms:.2}){reason}{warning}",
            ms + buffers
        ))
    }
}
