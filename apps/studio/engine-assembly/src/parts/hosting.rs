//! Effects, their signal chains and presets, and hosting plug-ins: the host, its queries, the instances' state, what slept.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
use effect_chains::{EffectsAnswer, EffectsQuery, Owner};
use eq_regions::{Bands, Profiles};
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;
use std::sync::LazyLock;

/// Normal editor captures stay short. A save shares the full sandbox
/// deadline across all the editors it asks.
const SAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const WINDOW_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

type EffectFeeds = Vec<(String, Vec<f64>)>;

/// An effect the engine isn't running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectOff {
    pub effect: Effect,
    pub why: String,
    /// The scan may still find it: silent until then.
    pub loading: bool,
}

impl EffectOff {
    /// Its block's number; none for a chain that runs whole.
    #[must_use]
    pub fn slot(&self) -> Option<u64> {
        match self.effect {
            Effect::Block(slot) => Some(slot),
            Effect::Chain(_) => None,
        }
    }

    /// Whose chain it's on and what it's called, as `project` has it. None
    /// when it's gone from there, or bypassed: as silent running.
    #[must_use]
    pub fn missed_on(&self, project: &project::ProjectState) -> Option<(effect_chains::Owner, String)> {
        let run = project_graph::effects::find(&project.effects, self.effect).filter(|run| run.on)?;
        let name = match self.effect {
            Effect::Block(_) => run.block.shown_name(),
            Effect::Chain(_) => "Whole chain",
        };
        Some((run.owner, name.to_owned()))
    }
}

/// The blocks among `off`, each with why.
fn slots(off: impl IntoIterator<Item = EffectOff>) -> Vec<(u64, String)> {
    off.into_iter().filter_map(|one| Some((one.slot()?, one.why))).collect()
}

/// What the bands of `block`, an equaliser on `owner`, are called and do;
/// nothing for any other block. (A person's own instruments are on their
/// screen: here a track is one of those that come with the equaliser.)
fn bands_in_words(song: &project::ProjectState, owner: Owner, block: &signal::Block) -> Vec<String> {
    static PROFILES: LazyLock<Profiles> = LazyLock::new(Profiles::factory);
    if !matches!(&block.kind, signal::BlockKind::Signal(kind) if kind == "eq") {
        return Vec::new();
    }
    let tracks = match owner {
        Owner::Track(track) | Owner::Input(track) => song.tracks.names(track),
        Owner::Item(item) => song.items.get(item).map(|item| song.tracks.names(item.track)).unwrap_or_default(),
        Owner::Master | Owner::Monitoring => Vec::new(),
    };
    let chosen = block.texts.get(eq_regions::PROFILE).map(String::as_str);
    let bands = Bands {
        values: &block.params,
        texts: &block.texts,
        profile: PROFILES.choose(chosen, tracks),
    };
    bands.in_words()
}

impl Engine {
    /// Phase runs by last block, with input and output RMS in dBFS.
    pub fn phase_levels(&self) -> Vec<(u64, signal::Phase, [f64; 2])> {
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .phases
            .iter()
            .map(|(run, c)| (run.last, run.phase, c.levels()))
            .collect()
    }

    /// [`run`](Self::run)'s hosting actions (its arms, as they were).
    pub(crate) fn run_hosting(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, ActionError, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        let not_served = || {
            Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })
        };
        match action {
            // The project's effects, its signal chains as they are.
            Action::EffectsRead(query) => {
                let state = self.project.state();
                let mut answered = query.answer(&state.effects).map_err(Refusal::Effects)?;
                if let (EffectsQuery::GetBlock { owner, .. }, EffectsAnswer::Block { block, bands }) = (query, &mut answered) {
                    *bands = bands_in_words(&state, *owner, block);
                }
                Ok(answer(serde_json::to_value(answered)))
            }
            // A hosted plug-in's lifecycle, through the host (refused as not
            // served when none runs).
            Action::PluginHost(step) => {
                let host = self.plugin_host().ok_or_else(not_served)?;
                host.execute(step.clone()).map(|()| None).map_err(Refusal::PluginHost)
            }
            // A track's effects and an effect's parameters listed, and a
            // rebuilt bundle reloaded under its instances.
            Action::PluginQuery(query) => self
                .plugin_query(query, request.by)
                .map(|listed| listed.map(Some))
                .unwrap_or_else(|| Err(not_served())),
            // Presets: a save keeps the owner's chain in the library; a load
            // changes that chain as one step of the project.
            Action::Presets(preset) if preset.loads() => {
                let loaded = self.preset_loaded(&self.project.state(), preset)?;
                if !loaded.actions.is_empty() {
                    self.project.execute_all(loaded.actions).map_err(Refusal::from)?;
                    self.record(request.by, vec![action.name().to_string()], None);
                }
                Ok(Some(loaded.answer))
            }
            Action::Presets(preset) => {
                use signal::PresetLibrary as _;
                let library = self.presets.lock().unwrap_or_else(PoisonError::into_inner).clone();
                let chain = match preset.owner().map(chain_owner) {
                    // What each plug-in holds now: its own window's changes
                    // are in no block until then.
                    Some(owner) => self.with_live_states(chain_of(&self.project.state().effects, owner)),
                    None => signal::Chain::serial("", Vec::new()),
                };
                library.apply(chain, preset.clone()).map_err(Refusal::Presets)?;
                Ok(answer(serde_json::to_value(library.presets())))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Host CLAP plug-ins (`clap-host`) found in `folders` (the app's
    /// `plugin_folders`), scanned out of process by the `clap-scan` beside
    /// this program (a scan without it fails, saying so: a plug-in is never
    /// scanned inside the engine). Plug-ins' own editor windows stay shut:
    /// they need the app's main thread. A host already set (a test's) is
    /// kept. Every slot that was unavailable is made again, now that a host
    /// may have its plug-in. The instruments' own plug-in loading
    /// (`plugin_instance::HostedPlugin::load`) goes through the same host
    /// (the first engine to host plug-ins installs it, for the process).
    pub fn host_plugins(&self, mut folders: Vec<PathBuf>) {
        *self.plugin_roots.lock().unwrap_or_else(PoisonError::into_inner) = folders.clone();
        folders.extend(self.device_settings().plugin_folders.into_iter().map(PathBuf::from));
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.hosting.is_some() {
            return;
        }
        // An app whose built-ins host no plug-ins (Ignition) has no host.
        let Some(hosting) = mix.built_ins.host(folders, self.rendering) else {
            return;
        };
        mix.hosting = Some(Arc::new(hosting));
        for node in mix.effects.values_mut() {
            if matches!(node.status, EffectStatus::Unavailable { .. }) {
                node.made.kind = signal::BlockKind::Signal(String::new());
            }
        }
        mix.follow(&self.project.state());
        drop(mix);
        self.watch_catalog();
    }

    /// Run only on a worker. Scan helpers can take seconds per bundle.
    pub fn rescan_plugins(&self) -> Result<plugin_host::ScanReport, String> {
        self.refresh_plugins(None)
    }

    /// None while the startup scan is still collecting its answers.
    pub fn plugin_timeouts(&self) -> Option<Vec<String>> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(catalog) = mix.hosting.as_ref().and_then(|hosting| hosting.catalog.as_ref()) else {
            return Some(Vec::new());
        };
        (!catalog.scanning()).then(|| catalog.timeouts())
    }

    /// Try one timed-out bundle again, keeping the rest of the catalog.
    pub fn retry_plugin(&self, path: String) -> Result<plugin_host::ScanReport, String> {
        self.refresh_plugins(Some(PathBuf::from(path)))
    }

    fn refresh_plugins(&self, retry: Option<PathBuf>) -> Result<plugin_host::ScanReport, String> {
        let hosting = self
            .mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosting
            .clone()
            .ok_or("Plug-in hosting unavailable")?;
        if hosting.catalog.as_ref().is_some_and(|c| c.scanning()) {
            return Err("Startup scan in progress".into());
        }
        let scan = hosting.rescan.as_ref().ok_or("Plug-in scan unavailable")?;
        let mut folders = self.plugin_roots.lock().unwrap_or_else(PoisonError::into_inner).clone();
        folders.extend(self.device_settings().plugin_folders.into_iter().map(PathBuf::from));
        let result = scan(folders, retry);
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        for node in mix.effects.values_mut() {
            if matches!(node.status, EffectStatus::Unavailable { .. }) {
                node.made.kind = signal::BlockKind::Signal(String::new());
            }
        }
        mix.follow(&self.project.state());
        Ok(result)
    }

    /// While the host's plug-ins are still being found: each slot waiting
    /// on one made as soon as the scan has it, on a thread of its own that
    /// ends with the scan. Nothing when they're all known.
    pub(crate) fn watch_catalog(&self) {
        let catalog = self
            .mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosting
            .as_ref()
            .and_then(|hosting| hosting.catalog.clone());
        let Some(catalog) = catalog.filter(|catalog| catalog.scanning()) else {
            return;
        };
        let (mix, project) = (Arc::clone(&self.mix), self.project.clone());
        let jobs = self.jobs.clone();
        let watching = std::thread::Builder::new().name("plug-in catalog".into()).spawn(move || {
            let _job = crate::Activity::start(&jobs, "Scanning plug-ins");
            remake_as_found(catalog.as_ref(), &mix, &project);
        });
        if let Err(why) = watching {
            tracing::warn!(%why, "no thread to watch the plug-in scan: slots waiting on it are made at the next render");
        }
    }

    /// Before a render: wait (at most `timeout`) for the plug-ins still
    /// being found, then make every slot that waited on one. A render
    /// never goes out with a plug-in passed through only because it
    /// wasn't found yet: still scanning at `timeout`, it's refused, naming
    /// the slots.
    ///
    /// # Errors
    ///
    /// [`RenderError::PluginsLoading`] with the slots still waiting.
    pub fn wait_for_plugins(&self, timeout: std::time::Duration) -> Result<(), RenderError> {
        let catalog = self
            .mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hosting
            .as_ref()
            .and_then(|hosting| hosting.catalog.clone());
        let began = std::time::Instant::now();
        if let Some(catalog) = &catalog {
            while catalog.scanning() && began.elapsed() < timeout {
                catalog.wait(catalog.generation(), timeout.saturating_sub(began.elapsed()));
            }
        }
        remake_scanning(&self.mix, &self.project);
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(changed) = mix.preparing.as_ref().map(|loader| loader.changed.clone()) {
            (mix, _) = changed
                .wait_timeout_while(mix, timeout.saturating_sub(began.elapsed()), |mix| {
                    mix.effects.values().any(|node| node.ticket.is_some())
                })
                .unwrap_or_else(PoisonError::into_inner);
        }
        let waiting = waiting_slots(&mix);
        match waiting.is_empty() {
            true => Ok(()),
            false => Err(RenderError::PluginsLoading { slots: waiting }),
        }
    }

    /// Whether `action` sets an effect's parameter to a value within its
    /// range: one outside would be changed to something else, and said done.
    /// An effect that isn't one of ours, or that this copy hasn't been told
    /// of yet, isn't judged; a name the effect hasn't is
    /// [`check_from_outside`](Self::check_from_outside)'s to refuse.
    ///
    /// # Errors
    /// The range it has.
    pub fn within_its_range(&self, action: &actions::Action) -> Result<(), actions::Refusal> {
        let actions::Action::Effects(effect_chains::EffectsAction { owner, action: set }) = action else {
            return Ok(());
        };
        let signal::ChainAction::SetBlockParameter {
            block, parameter, value, ..
        } = set
        else {
            return Ok(());
        };
        let state = self.project.state();
        let known = block.parse().ok().and_then(|id| state.effects.block(id));
        let Some((_, _, block)) = known.filter(|(of, _, _)| of == owner) else {
            return Ok(());
        };
        let Some(listed) = effects::parameters_of(block, &self.built_ins()) else {
            return Ok(());
        };
        // By its name, or its number: its place in the list.
        let numbered = parameter.parse::<usize>().ok().and_then(|number| listed.get(number));
        let Some(has) = listed
            .iter()
            .find(|has| has.id == parameters::ParameterId::name(parameter))
            .or(numbered)
        else {
            return Ok(());
        };
        if *value >= has.min.min(has.max) && *value <= has.min.max(has.max) {
            return Ok(());
        }
        let why = format!("{parameter} of {} goes from {} to {}, not {value}", block.name, has.min, has.max);
        Err(actions::ActionError::BadArguments {
            name: action.name().to_string(),
            why,
        }
        .into())
    }

    /// Register the app's built-in effects (`fts:reverb`, `fts:sampler`, …)
    /// and its way to host plug-ins: what the app's assembly gives
    /// (`built-in-effects`). Until it's called the engine has none: a slot
    /// of one is put in the graph passing its sound through. Every slot
    /// unavailable is made again.
    pub fn register_effects(&self, built_ins: effects::BuiltInsRef) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.built_ins = built_ins;
        for node in mix.effects.values_mut() {
            if matches!(node.status, EffectStatus::Unavailable { .. }) {
                node.made.kind = signal::BlockKind::Signal(String::new());
            }
        }
        mix.follow(&self.project.state());
    }

    /// The built-in effects the app registered.
    pub fn built_ins(&self) -> effects::BuiltInsRef {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).built_ins.clone()
    }

    pub(crate) fn plugin_host(&self) -> Option<plugin_host::PluginHostRef> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.hosting.as_ref().map(|hosting| Arc::clone(&hosting.host))
    }

    /// The plug-ins the host has found (every format it scans), by name;
    /// none with no host running.
    #[must_use]
    pub fn installed_plugins(&self) -> Vec<plugin_host::Descriptor> {
        let mut found = self.plugin_host().map(|host| host.plugins()).unwrap_or_default();
        found.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.to_string().cmp(&b.id.to_string()))
        });
        found
    }

    /// `chain` with each hosted block's state as its instance holds it now
    /// (base64, as [`signal::Block::state`] keeps it).
    pub(crate) fn with_live_states(&self, mut chain: signal::Chain) -> signal::Chain {
        use base64::Engine as _;
        let states = self.mix.lock().unwrap_or_else(PoisonError::into_inner).plugin_states();
        for block in chain.lanes.iter_mut().flat_map(|lane| lane.blocks.iter_mut()) {
            let Ok(id) = block.id.parse::<u64>() else { continue };
            if let Some((_, state)) = states.iter().find(|(effect, _)| *effect == Effect::Block(id)) {
                block.state = Some(base64::engine::general_purpose::STANDARD.encode(&state.0));
            }
        }
        chain
    }

    /// FX_LIST, FX_PARAMS and FX_RELOAD (`plugin_host::PluginQuery`), or
    /// `None` with no host running.
    pub(crate) fn plugin_query(
        &self,
        query: &plugin_host::PluginQuery,
        by: session::Author,
    ) -> Option<Result<serde_json::Value, actions::Refusal>> {
        use plugin_host::{EffectListing, ParameterListing, PluginError, PluginQuery, keeps};
        let (host, reloading, instances) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let hosting = mix.hosting.as_ref()?;
            let instances: BTreeMap<u64, InstanceId> = mix
                .effects
                .iter()
                .filter_map(|(id, node)| match id {
                    Effect::Block(block) => Some((*block, node.instance?)),
                    Effect::Chain(_) => None,
                })
                .collect();
            (Arc::clone(&hosting.host), hosting.reloading.clone(), instances)
        };
        let built_ins = self.built_ins();
        let json = |value: Result<serde_json::Value, serde_json::Error>| value.expect("our own values serialize");
        let state = self.project.state();
        let refused = actions::Refusal::PluginHost;
        Some(match query {
            // A plain chain's blocks, each by its number; a chain run whole
            // has no slots to list.
            PluginQuery::ListEffects { track } => {
                let chain = state.effects.chain(effect_chains::Owner::Track(TrackId(*track)));
                let plain = chain.and_then(|chain| Some((chain, effect_chains::plain(chain)?)));
                let blocks = plain
                    .iter()
                    .flat_map(|(chain, layer)| layer.blocks.iter().map(move |block| (chain, layer, block)));
                let listed: Vec<EffectListing> = blocks
                    .enumerate()
                    .filter_map(|(place, (chain, layer, block))| {
                        let id = block.id.parse::<u64>().ok()?;
                        let instance = instances.get(&id).copied();
                        let described = host.find(block.kind.processor());
                        let name = match (block.name.is_empty(), described) {
                            (false, _) => block.name.clone(),
                            (true, Some(described)) => described.name,
                            (true, None) => block.kind.processor().to_string(),
                        };
                        let parameters = match instance {
                            Some(instance) => host.parameters(instance).map_or(block.params.len(), |listed| listed.len()),
                            None => effects::parameters_of(block, &built_ins).map_or(block.params.len(), |listed| listed.len()),
                        };
                        Some(EffectListing {
                            slot: id,
                            place: place as u32 + 1,
                            name,
                            on: !chain.is_block_off(layer, block),
                            parameters: parameters as u32,
                            instance,
                        })
                    })
                    .collect();
                Ok(json(serde_json::to_value(listed)))
            }
            PluginQuery::ListEffectParameters { slot, filter, choices } => {
                let numbered = |block: &signal::Block| -> Vec<(u32, f64)> {
                    block
                        .params
                        .iter()
                        .filter_map(|(key, value)| Some((project_graph::effects::numbered(key)?, *value)))
                        .collect()
                };
                match (state.effects.block(*slot), instances.get(slot)) {
                    (None, _) => Err(refused(PluginError::NoSuchPlugin {
                        id: format!("slot {slot}"),
                    })),
                    // A hosted plug-in: its own parameters, values and text.
                    (Some(_), Some(instance)) => host.parameters(*instance).map_err(refused).and_then(|parameters| {
                        let listed = parameters
                            .iter()
                            .enumerate()
                            .filter(|(_, parameter)| keeps(filter.as_deref(), &parameter.name))
                            .map(|(index, parameter)| {
                                let value = host.value(*instance, parameter.id.clone())?;
                                let text = host.value_text(*instance, parameter.id.clone(), value)?;
                                Ok(ParameterListing::of(index as u32, parameter, value, text, *choices))
                            });
                        listed
                            .collect::<Result<Vec<_>, PluginError>>()
                            .map_err(refused)
                            .map(|listed| json(serde_json::to_value(listed)))
                    }),
                    // A built-in effect: its contract's parameters, by name, each
                    // holding the slot's value (or the contract's default).
                    (Some((_, _, block)), None) if effects::parameters_of(block, &built_ins).is_some() => {
                        let contract = effects::parameters_of(block, &built_ins).unwrap_or_default();
                        let listed: Vec<ParameterListing> = contract
                            .iter()
                            .enumerate()
                            .filter(|(_, parameter)| keeps(filter.as_deref(), &parameter.name))
                            .map(|(index, parameter)| {
                                let value = parameter.normalize(block.held(&contract, index).unwrap_or(parameter.default));
                                let text = parameter.text(parameter.plain(value));
                                ParameterListing::of(index as u32, parameter, value, text, *choices)
                            })
                            .collect();
                        Ok(json(serde_json::to_value(listed)))
                    }
                    // A signal chain: the values its slot holds, by number.
                    (Some((_, _, block)), None) => {
                        let listed: Vec<ParameterListing> = numbered(block)
                            .into_iter()
                            .map(|(index, value)| ParameterListing {
                                index,
                                id: parameters::ParameterId::Number(index),
                                name: format!("Parameter {index}"),
                                value: format!("{value:.3}"),
                                normalized: parameters::Normalized::new(value),
                                choices: Vec::new(),
                            })
                            .filter(|listed| keeps(filter.as_deref(), &listed.name))
                            .collect();
                        Ok(json(serde_json::to_value(listed)))
                    }
                }
            }
            // A hosted plug-in's editor window, opened or closed by its slot.
            PluginQuery::OpenEditor { slot } | PluginQuery::CloseEditor { slot } => {
                let open = matches!(query, PluginQuery::OpenEditor { .. });
                let done = match instances.get(slot) {
                    None => Err(PluginError::NoSuchPlugin {
                        id: format!("slot {slot}"),
                    }),
                    Some(instance) if open => {
                        // Open already, or closed by hand since: what was
                        // done in it is kept before it's looked at anew.
                        if self
                            .mix
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .effects
                            .get(&Effect::Block(*slot))
                            .is_some_and(|node| node.instance == Some(*instance) && node.opened.is_some())
                        {
                            self.keep_window_edits(&[*slot]);
                        }
                        // Showing the editor can itself deliver its first gesture.
                        self.note_opened_window(*slot, &host, *instance);
                        host.open_editor(*instance).map(|token| json(serde_json::to_value(token)))
                    }
                    Some(instance) => host.close_editor(*instance).map(|()| serde_json::Value::Null),
                };
                // Its changes are asked for while it's shown (`writing_tick`).
                if let Some(instance) = instances.get(slot) {
                    self.writing.editor_shown(*instance, open && done.is_ok());
                    if open && done.is_ok() {
                        self.writing.opened_by(*slot, by);
                    }
                }
                // Closed: what was done in it is kept in the document.
                if !open {
                    self.keep_window_edits(&[*slot]);
                }
                done.map_err(refused)
            }
            PluginQuery::ReloadPlugin { path } => match reloading {
                Some(reloading) => reloading
                    .reload(path.clone())
                    .map(|report| json(serde_json::to_value(report)))
                    .map_err(actions::Refusal::PluginQuery),
                None => Err(actions::Refusal::PluginQuery(plugin_host::ReloadError::NotABundle {
                    path: path.clone(),
                })),
            },
        })
    }

    /// What was done in the windows of `blocks`' plug-ins, kept
    /// ([`Writing::keep_changes`](super::writing::Writing::keep_changes)),
    /// each a step of the person's whose window it was done in, while they
    /// have one here.
    pub(crate) fn keep_window_edits(&self, blocks: &[u64]) {
        if !blocks.is_empty() {
            self.keep_window_edits_in(self.session.document(), blocks);
        }
    }

    pub(crate) fn keep_window_edits_in(&self, document: u64, blocks: &[u64]) {
        if blocks.is_empty() || self.session.document() != document {
            return;
        }
        // One on its way to the document is waited for: two of them there at
        // once, the first would come back into the plug-in under the hand.
        let state = self.project.state();
        let (waited, blocks): (Vec<u64>, Vec<u64>) = blocks
            .iter()
            .copied()
            .partition(|block| self.writing.handed_state(*block, written(&state, *block).flatten()).is_some());
        waited.into_iter().for_each(|block| self.writing.ask_again(block));
        let (states, _) = self.writing.plugin_states(document, &self.project, &self.mix, &blocks, WINDOW_WAIT);
        self.deliver_window_edits(document, states);
    }

    pub(crate) fn deliver_window_edits(&self, document: u64, states: Vec<HeldState>) {
        for held in states {
            if self.session.document() != document {
                return;
            }
            if let Err(step) = self.writing.left_for_opener(held.block, held.state, vec![held.step])
                && let Err(why) = self.session.execute_in(document, &step)
            {
                tracing::warn!(?why, "a plug-in's state not kept");
            }
        }
    }

    /// What `block`'s plug-in holds as its window opens: closed with nothing
    /// done in it, that's no edit, though its state reads differently from
    /// the document's (one never saved, a plug-in that writes it anew).
    fn note_opened_window(&self, block: u64, host: &plugin_host::PluginHostRef, instance: InstanceId) {
        use base64::Engine as _;
        // A baseline taken before opening the editor can never be an
        // answer to a subsequent request for what a person changed.
        use plugin_host::PluginHost as _;
        let host = Arc::clone(host);
        let Some(saved) = WindowRead::start(move || host.save_state(instance).ok()).until(std::time::Instant::now() + WINDOW_WAIT) else {
            return;
        };
        let holds = base64::engine::general_purpose::STANDARD.encode(saved.0);
        let state = self.project.state();
        if let Some(written) = written(&state, block) {
            // One on its way counts as written, or it's taken for what the
            // window opened with, and lost with a save before it's there.
            let written = self.writing.state_on_its_way(block, written).or_else(|| written.map(str::to_owned));
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(node) = mix.effects.get_mut(&Effect::Block(block))
                && node.instance == Some(instance)
            {
                node.opened = Some((written, holds));
            }
        }
    }

    /// Load each hosted effect's `state` (by node) into this engine's own
    /// instance of it: a copy of the song starting where the live one is.
    /// A state an instance refuses leaves it as it was made (its block's).
    pub(crate) fn load_plugin_states(&self, states: Vec<(Effect, plugin_host::State)>) {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(hosting) = &mix.hosting else { return };
        for (id, state) in states {
            if let Some(instance) = mix.effects.get(&id).and_then(|node| node.instance) {
                let _ = hosting.host.load_state(instance, state);
            }
        }
    }

    /// Let every hosted instance of this engine's go: it renders no more.
    /// Its host outlives it (a render's copy shares the live engine's), so
    /// nothing else would: each render left its plug-ins loaded, one more
    /// set of them every time.
    pub(crate) fn release_plugins(&self) {
        let (host, instances) = {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(host) = mix.hosting.as_ref().map(|hosting| Arc::clone(&hosting.host)) else {
                return;
            };
            let mut instances = std::mem::take(&mut mix.released);
            instances.extend(mix.effects.values_mut().filter_map(|node| node.instance.take()));
            (host, instances)
        };
        for instance in instances {
            // A host that lost it has nothing to free.
            let _ = host.release(instance);
        }
    }

    /// How many blocks this engine's effects have slept through, all told
    /// (`effect_slot`'s sleep).
    pub fn effects_slept(&self) -> u64 {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects
            .values()
            .filter_map(|node| node.controller.as_ref())
            .map(EffectSlotController::slept)
            .sum()
    }

    /// How many blocks effects slept through in this engine's renders and
    /// listens, all told (old Studio's `offline_stats.slept`).
    pub fn rendered_asleep(&self) -> u64 {
        self.mixdown.slept.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The selected slot's own measurements, if it is an active compressor.
    ///
    /// # Errors
    ///
    /// [`Settling`]: ask again at the next frame.
    pub fn compressor_meters(&self, slot: u64) -> Result<Option<comp::MeterReadings>, Settling> {
        let mix = self.settled_mix()?;
        let node = mix.effects.get(&Effect::Block(slot)).filter(|node| node.on);
        Ok(node.and_then(|node| node.compressor_meters.as_ref()).map(|read| read()))
    }

    /// The mix, unless it's being changed: for what a window reads at every
    /// frame, which must not wait for that.
    pub(super) fn settled_mix(&self) -> Result<std::sync::MutexGuard<'_, Mix>, Settling> {
        match self.mix.try_lock() {
            Ok(mix) => Ok(mix),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => Err(Settling),
        }
    }

    /// What the slot's effect shows of itself while it plays, by its
    /// schema's feed names: its own feeds while it's on, and the levels
    /// into and out of it (`input`, `output`, dB) where it hasn't its own.
    /// Whoever's effect it is: a track's, a bus's, the master's, one in a
    /// parallel lane. Reading is what keeps it measuring: ask only for a
    /// panel that's drawn. `None`: the engine plays no such slot. While the
    /// song is on another machine it's that one's, as it's heard here.
    ///
    /// # Errors
    ///
    /// [`Settling`]: ask again at the next frame.
    pub fn effect_feeds(&self, slot: u64) -> Result<Option<EffectFeeds>, Settling> {
        if let Some(there) = self.elsewhere.effect_feeds(slot) {
            return Ok(there);
        }
        let mix = self.settled_mix()?;
        let id = slot.to_string();
        let own = effect_making::block_feed(&id, "");
        if let Some(node) = mix.effects.get(&Effect::Block(slot)) {
            let (read, controller) = (node.feeds.clone().filter(|_| node.on), node.controller.clone());
            drop(mix);
            let Some(controller) = controller else { return Ok(None) };
            let mut feeds = read.map(|read| read()).unwrap_or_default();
            // One run as a chain of itself alone (a block with a file, or an
            // algorithm) has them under its name.
            for (name, _) in &mut feeds {
                if let Some(plain) = name.strip_prefix(&own) {
                    *name = plain.to_owned();
                }
            }
            for (name, db) in ["input", "output"].into_iter().zip(controller.levels()) {
                if !feeds.iter().any(|(fed, _)| fed == name) {
                    feeds.push((name.into(), db.map(f64::from).to_vec()));
                }
            }
            return Ok(Some(feeds));
        }
        // In a chain the engine runs whole: its feeds, by the block's name.
        let read = mix.effects.values().find_map(|node| {
            let runs = node.blocks.contains(&id);
            runs.then(|| node.feeds.clone()).flatten()
        });
        drop(mix);
        Ok(read.map(|read| {
            let feeds = read().into_iter();
            feeds
                .filter_map(|(name, values)| Some((name.strip_prefix(&own)?.to_owned(), values)))
                .collect()
        }))
    }

    pub fn effects(&self) -> Vec<EffectReport> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects
            .iter()
            .map(|(id, node)| EffectReport {
                node: *id,
                slot: match id {
                    Effect::Block(block) => Some(*block),
                    Effect::Chain(_) => None,
                },
                effect: node.made.kind.processor().to_string(),
                status: node.status.clone(),
                plays_from_timeline: mix.claimed_by.contains(id),
            })
            .collect()
    }

    /// Blocks a sandboxed plug-in's process answered too late for, so they
    /// passed dry (a dropout), all told; `None` when nothing is sandboxed.
    pub fn late_answers(&self) -> Option<u64> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.hosting.as_ref()?.late_answers.as_ref().map(|count| count())
    }

    /// Every effect that isn't running, its sound passing through: blocks,
    /// and chains that run whole and couldn't be made. `None` while the
    /// engine is making effects: a window asks again rather than wait.
    pub fn effects_off(&self) -> Option<Vec<EffectOff>> {
        use plugin_host::PluginError;
        let mix = self.settled_mix().ok()?;
        let off = mix.effects.iter().filter_map(|(effect, node)| {
            let EffectStatus::Unavailable { why } = &node.status else {
                return None;
            };
            Some(EffectOff {
                effect: *effect,
                loading: why.is_scanning(),
                why: match why {
                    pending if pending.is_scanning() => "loading · silent until ready".to_owned(),
                    effects::Unmade::Host {
                        error: PluginError::NoSuchPlugin { .. },
                    } => "not on this computer".to_owned(),
                    // Its name is beside it wherever this is said.
                    effects::Unmade::Failed { why, .. } => why.clone(),
                    why => why.to_string(),
                },
            })
        });
        let mut off: Vec<EffectOff> = off.collect();
        off.sort_unstable_by_key(|one| one.effect);
        Some(off)
    }

    /// The blocks whose effect isn't running, their sound passing through,
    /// each with why: neither those waiting on the scan (it may still find
    /// them) nor whole chains. `None` while the engine is making effects: a
    /// window asks again rather than wait on them.
    pub fn not_running(&self) -> Option<Vec<(u64, String)>> {
        Some(slots(self.effects_off()?.into_iter().filter(|one| !one.loading)))
    }

    /// What each of `slots`' plug-ins shows for its parameters, in the
    /// plug-in's own order. One that isn't running, or doesn't answer,
    /// isn't in it; nothing is while the engine is making effects.
    pub fn shown_values(&self, slots: &[u64]) -> BTreeMap<u64, Vec<String>> {
        let (host, instances) = {
            let Ok(mix) = self.settled_mix() else { return BTreeMap::new() };
            let Some(hosting) = mix.hosting.as_ref() else {
                return BTreeMap::new();
            };
            let instances: Vec<(u64, InstanceId)> = slots
                .iter()
                .filter_map(|slot| Some((*slot, mix.effects.get(&Effect::Block(*slot))?.instance?)))
                .collect();
            (Arc::clone(&hosting.host), instances)
        };
        let texts = |instance: InstanceId| {
            let parameters = host.parameters(instance)?;
            let text = |p: &parameters::Parameter| host.value_text(instance, p.id.clone(), host.value(instance, p.id.clone())?);
            parameters.iter().map(text).collect::<Result<Vec<_>, _>>()
        };
        instances
            .into_iter()
            .filter_map(|(slot, instance)| Some((slot, texts(instance).ok()?)))
            .collect()
    }

    /// Include pending inserts for the window only. Replacement tools
    /// should never propose replacing a plug-in still on its way.
    pub fn pending_or_missing(&self) -> Option<Vec<(u64, String)>> {
        self.effects_off().map(slots)
    }

    /// What loading `preset` comes to for `project`, answering with the
    /// chain it leaves: for whoever holds that copy to make as their step.
    pub(crate) fn preset_loaded(
        &self,
        project: &project::ProjectState,
        preset: &signal::PresetAction,
    ) -> Result<crate::WorkedOut, actions::Refusal> {
        use actions::Refusal;
        use signal::PresetLibrary as _;
        let owner = preset.owner().map(chain_owner).expect("a load is into someone's chain");
        let library = self.presets.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let now = chain_of(&project.effects, owner);
        let changed = library.apply(now.clone(), preset.clone()).map_err(Refusal::Presets)?;
        let after = project
            .effects
            .loaded(owner, changed, project.next_block())
            .map_err(Refusal::Effects)?;
        let chain = chain_of(&after, owner);
        let answer = serde_json::to_value(&chain).expect("our own values serialize");
        // The chain put in whole: what goes with an effect that goes, its
        // envelopes, is the project's own rule, as is an owner that isn't
        // there.
        let actions = if chain == now {
            Vec::new()
        } else {
            vec![ProjectAction::Effects(effect_chains::EffectsAction {
                owner,
                action: signal::ChainAction::ReplaceChain { chain },
            })]
        };
        Ok(crate::WorkedOut { actions, answer })
    }

    /// How many effects the engine has made, ever: what a change that
    /// should move a value live (and not make its effect again) is held to.
    pub fn effects_made(&self) -> u64 {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).made_effects
    }

    /// The signal presets the engine keeps (the user's and the factory's),
    /// for a front end's list: what a save added is there at once.
    pub fn presets(&self) -> signal::Presets {
        use signal::PresetLibrary as _;
        self.presets.lock().unwrap_or_else(PoisonError::into_inner).presets()
    }
}

/// `owner`'s chain, or the one it starts with.
fn chain_of(effects: &effect_chains::EffectChains, owner: effect_chains::Owner) -> signal::Chain {
    let there = effects.chain(owner).cloned();
    there.unwrap_or_else(|| effect_chains::new_chain(owner))
}

/// The project's owner of a chain that a preset action names by number.
pub(crate) fn chain_owner(owner: signal::Owner) -> effect_chains::Owner {
    use effect_chains::Owner;
    match owner {
        signal::Owner::Track(id) => Owner::Track(TrackId(id)),
        signal::Owner::Input(id) => Owner::Input(TrackId(id)),
        signal::Owner::Item(id) => Owner::Item(item::ItemId(id)),
        signal::Owner::Master => Owner::Master,
        signal::Owner::Monitoring => Owner::Monitoring,
    }
}

/// The engine is changing its mix, so what a window asked can't be read
/// this moment (it never waits for it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settling;

/// What one effect node is, as reported.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectReport {
    /// Which: a block (its id), or a whole chain (its owner).
    #[serde(skip)]
    pub node: Effect,
    /// The block's id when it's one block (an `fx-chain` slot's number).
    pub slot: Option<u64>,
    /// Its processor (`fts:reverb`, `clap:…`; `fts:signal` for a chain).
    pub effect: String,
    #[serde(flatten)]
    pub status: EffectStatus,
    /// Its plug-in plays its track's notes from the track's timeline (it
    /// claimed their playback, `host-timeline/1`): they aren't sent to it.
    #[serde(default)]
    pub plays_from_timeline: bool,
}

/// Control surfaces, and what each has said (stamped) not yet handled.
pub(crate) struct Hosted {
    pub(crate) host: surface_host::SurfaceHost,
    pub(crate) heard: BTreeMap<String, std::sync::mpsc::Receiver<(u64, Vec<u8>)>>,
    /// The plugging-in of each one's output it was last sent to.
    pub(crate) plugged: BTreeMap<String, String>,
    /// Where each one on the network is heard, and sent from.
    pub(crate) sockets: BTreeMap<String, std::net::UdpSocket>,
    /// What each fader held is riding, by its strip (8 the master).
    pub(crate) rides: BTreeMap<(String, u8), surface_host::Ride>,
    /// The inputs that are no surface's, heard while a control is waited
    /// for: each one's name and what it says.
    pub(crate) ears: BTreeMap<String, (String, std::sync::mpsc::Receiver<(u64, Vec<u8>)>)>,
    /// What their buttons asked of the window, and when.
    pub(crate) for_window: Vec<(std::time::Instant, actions::Action)>,
    /// Where this device's surfaces are kept.
    pub(crate) file: Option<std::path::PathBuf>,
}

impl Hosted {
    pub(crate) fn new() -> Hosted {
        Hosted {
            host: surface_host::SurfaceHost::new(actions::is_action),
            heard: BTreeMap::new(),
            plugged: BTreeMap::new(),
            sockets: BTreeMap::new(),
            rides: BTreeMap::new(),
            ears: BTreeMap::new(),
            for_window: Vec::new(),
            file: None,
        }
    }
}

/// How long a render waits for the plug-ins still being found: a scan of
/// every bundle on a machine with hundreds, read the first time.
pub(crate) const PLUGINS_WAIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Between two remakes of the slots waiting on the scan, at least this:
/// the scan reads several bundles a second, a remake goes through every slot.
const REMAKE_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// Until the scan ends: each time it has found more, the slots waiting on
/// it made again (those it has now play; the rest keep waiting).
fn remake_as_found(catalog: &dyn plugin_host::PluginCatalog, mix: &Mutex<Mix>, project: &ProjectRef) {
    let mut seen = 0;
    loop {
        let now = catalog.wait(seen, std::time::Duration::from_secs(1));
        let scanning = catalog.scanning();
        if now > seen || !scanning {
            seen = now;
            remake_scanning(mix, project);
        }
        if !scanning {
            return;
        }
        std::thread::sleep(REMAKE_EVERY);
    }
}

/// A catalogue generation counts bundles, including unrelated ones. While
/// scanning, only rebuild slots we can now make. At the end resolve every
/// remaining miss once so that it no longer blocks rendering.
fn remake_scanning(mix: &Mutex<Mix>, project: &ProjectRef) {
    let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(hosting) = mix.hosting.clone() else { return };
    let scanning = hosting.catalog.as_ref().is_some_and(|catalog| catalog.scanning());
    let host = &hosting.host;
    let mut shelf = None;
    let mut found = false;
    let mut missing = Vec::new();
    for (slot, node) in &mut mix.effects {
        if let EffectStatus::Unavailable { why } = &node.status
            && why.is_scanning()
            && node.ticket.is_none()
        {
            let id = node.made.kind.processor();
            if host.find(id.clone()).is_none()
                && (id.format != plugin_host::Format::Vst
                    || plugin_host::stand_in(&id, None, shelf.get_or_insert_with(|| host.plugins())).is_none())
            {
                if !scanning {
                    missing.push(*slot);
                }
                continue;
            }
            node.made.kind = signal::BlockKind::Signal(String::new());
            found = true;
        }
    }
    if !found && missing.is_empty() {
        return;
    }
    let state = project.state();
    if !missing.is_empty() {
        mix.finish_missing(&state, &missing, found);
    }
    if found {
        mix.discovered = true;
        mix.follow(&state);
        mix.discovered = false;
    }
}

/// The slots still waiting on the scan, by the name each shows.
fn waiting_slots(mix: &Mix) -> Vec<String> {
    mix.effects
        .values()
        .filter(|node| matches!(&node.status, EffectStatus::Unavailable { why } if why.is_scanning()))
        .map(|node| {
            if node.made.name.is_empty() {
                node.made.kind.processor().to_string()
            } else {
                node.made.name.clone()
            }
        })
        .collect()
}

/// A plug-in's own state, which the document hasn't got.
pub(crate) struct HeldState {
    block: u64,
    state: String,
    step: ProjectAction,
}

/// The state `block` has in the document, if it's there at all.
fn written(state: &project::ProjectState, block: u64) -> Option<Option<&str>> {
    let (.., block) = state.effects.block(block)?;
    Some(block.state.as_deref())
}

/// One result for every waiter, including a save that arrives after a
/// control tick gave up. The worker never holds the graph or document.
#[derive(Default)]
pub(crate) struct WindowRead {
    answer: Mutex<Option<Option<plugin_host::State>>>,
    arrived: std::sync::Condvar,
}

impl WindowRead {
    fn start(read: impl FnOnce() -> Option<plugin_host::State> + Send + 'static) -> Arc<Self> {
        let reply = Arc::new(Self::default());
        let worker = Arc::clone(&reply);
        if std::thread::Builder::new()
            .name("editor state".into())
            .spawn(move || {
                let state = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok().flatten();
                *worker.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(state);
                worker.arrived.notify_all();
            })
            .is_err()
        {
            *reply.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(None);
        }
        reply
    }

    pub(crate) fn until(&self, deadline: std::time::Instant) -> Option<plugin_host::State> {
        let answer = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let (answer, _) = self
            .arrived
            .wait_timeout_while(answer, deadline.saturating_duration_since(std::time::Instant::now()), |a| {
                a.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        answer.clone().flatten()
    }
}

impl super::writing::Writing {
    /// The blocks whose hosted plug-ins' windows are open.
    pub(crate) fn blocks_with_open_editors(&self, mix: &Mutex<Mix>) -> Vec<u64> {
        let open = self.open_editors();
        let mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.effects
            .iter()
            .filter_map(|(effect, node)| match (effect, node.instance) {
                (Effect::Block(block), Some(instance)) if open.contains(&instance) => Some(*block),
                _ => None,
            })
            .collect()
    }

    /// What was done in the windows of `blocks`' plug-ins, and in any other's
    /// that isn't kept yet, kept in the document here.
    pub(crate) fn keep_changes(
        &self,
        session: &SessionHistory,
        project: &ProjectRef,
        mix: &Mutex<Mix>,
        mut blocks: Vec<u64>,
    ) -> Result<(), String> {
        let document = session.document();
        blocks.extend(self.take_unkept());
        blocks.extend(self.take_window_edits(None));
        blocks.sort_unstable();
        blocks.dedup();
        let (states, missing) = self.plugin_states(document, project, mix, &blocks, SAVE_WAIT);
        let steps: Vec<_> = states.into_iter().map(|held| held.step).collect();
        if !steps.is_empty()
            && let Err(why) = session.execute_in(document, &steps)
        {
            for block in blocks {
                self.ask_again(block);
            }
            return Err(format!("Could not keep plug-in changes ({why:?})."));
        }
        missing.map_or(Ok(()), Err)
    }

    pub(crate) fn ask_window(
        &self,
        document: u64,
        instance: InstanceId,
        read: impl FnOnce() -> Option<plugin_host::State> + Send + 'static,
    ) -> Arc<WindowRead> {
        let mut pending = self.reading_states.lock().unwrap_or_else(PoisonError::into_inner);
        pending.retain(|(song, _), _| *song == document);
        Arc::clone(pending.entry((document, instance)).or_insert_with(|| WindowRead::start(read)))
    }

    /// What keeps each of `blocks`' states that differs from its plug-in's,
    /// each plug-in's node told that it's its own.
    pub(crate) fn plugin_states(
        &self,
        document: u64,
        project: &ProjectRef,
        mix: &Mutex<Mix>,
        blocks: &[u64],
        wait: std::time::Duration,
    ) -> (Vec<HeldState>, Option<String>) {
        use base64::Engine as _;
        use plugin_host::PluginHost as _;
        let until = std::time::Instant::now() + wait;
        let mut missing = None;
        if blocks.is_empty() {
            return (Vec::new(), None);
        }
        let read: Vec<_> = {
            let mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(hosting) = mix.hosting.as_deref() else {
                return (Vec::new(), None);
            };
            let host = Arc::clone(&hosting.host);
            let instances: Vec<(u64, InstanceId)> = blocks
                .iter()
                .filter_map(|block| Some((*block, mix.effects.get(&Effect::Block(*block))?.instance?)))
                .collect();
            drop(mix);
            // Ask them all before waiting. A stalled sandbox must not
            // prevent the other editors' answers from reaching the song.
            let replies: Vec<_> = instances
                .into_iter()
                .map(|(block, instance)| {
                    let host = Arc::clone(&host);
                    (
                        block,
                        instance,
                        self.ask_window(document, instance, move || host.save_state(instance).ok()),
                    )
                })
                .collect();
            replies
                .into_iter()
                .map(|(block, instance, reply)| {
                    let saved = reply.until(until);
                    if saved.is_some()
                        || reply
                            .answer
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .as_ref()
                            .is_some_and(Option::is_none)
                    {
                        let mut pending = self.reading_states.lock().unwrap_or_else(PoisonError::into_inner);
                        if pending
                            .get(&(document, instance))
                            .is_some_and(|current| Arc::ptr_eq(current, &reply))
                        {
                            pending.remove(&(document, instance));
                        }
                    }
                    (
                        block,
                        instance,
                        saved.map(|state| base64::engine::general_purpose::STANDARD.encode(state.0)),
                    )
                })
                .collect()
        };
        let state = project.state();
        let mut held = Vec::new();
        let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
        for (block, instance, text) in read {
            let Some(node) = mix
                .effects
                .get_mut(&Effect::Block(block))
                .filter(|node| node.instance == Some(instance))
            else {
                continue;
            };
            let Some((owner, layer, current)) = state.effects.block(block) else {
                continue;
            };
            let Some(text) = text else {
                let name = if current.name.is_empty() {
                    current.kind.processor().to_string()
                } else {
                    current.name.clone()
                };
                let message = format!("{name} did not return its state. Its last change is still waiting to be saved.");
                missing.get_or_insert_with(|| message.clone());
                self.ask_again(block);
                tracing::warn!("{message}");
                self.missing_states
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(block, message);
                self.moved.lock().unwrap_or_else(PoisonError::into_inner).insert(block);
                continue;
            };
            self.missing_states.lock().unwrap_or_else(PoisonError::into_inner).remove(&block);
            let was = &current.state;
            if was.as_deref() == Some(text.as_str())
                || node
                    .opened
                    .as_ref()
                    .is_some_and(|(written, holds)| written == was && *holds == text)
            {
                // Turned back since: what was left of it is no more.
                self.take_window_edits(Some(&[block]));
                continue;
            }

            let keep = effect_chains::EffectsAction {
                owner,
                action: signal::ChainAction::SetBlockState {
                    layer: layer.to_owned(),
                    block: current.id.clone(),
                    state: Some(text.clone()),
                },
            };
            node.kept = Some(text.clone());
            held.push(HeldState {
                block,
                state: text,
                step: ProjectAction::Effects(keep),
            });
        }
        (held, missing)
    }
}
