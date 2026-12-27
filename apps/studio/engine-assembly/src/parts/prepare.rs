//! Prepare independent sandbox processes off the mix lock. Keep one
//! request per plug-in running and at most three workers, only while busy.
use crate::{Engine, Mix, effects};
use plugin_host::PluginHost as _;
use plugin_host::PluginId;
use project::Project as _;
use project_graph::Effect;
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, PoisonError, Weak},
};

type Job = Box<dyn FnOnce() + Send>;
type ResultOfSlot = Result<effects::Made, effects::Unmade>;

#[derive(Default)]
struct Work {
    busy: Vec<PluginId>,
    jobs: VecDeque<(PluginId, Job)>,
}

impl Work {
    fn take(&mut self) -> Option<(PluginId, Job)> {
        let at = self.jobs.iter().position(|(id, _)| !self.busy.contains(id))?;
        let (id, job) = self.jobs.remove(at)?;
        self.busy.push(id.clone());
        Some((id, job))
    }

    fn run(queue: &Mutex<Self>, mut next: (PluginId, Job)) {
        loop {
            let (id, job) = next;
            job();
            let mut work = queue.lock().unwrap_or_else(PoisonError::into_inner);
            work.busy.retain(|busy| *busy != id);
            let Some(job) = work.take() else { return };
            next = job;
        }
    }
}

/// The slot retains the sole strong reference. Removing or replacing it
/// invalidates the result even if the same slot number is reused.
pub(crate) struct Ticket;

pub(crate) struct Loader {
    mix: Weak<Mutex<Mix>>,
    project: Arc<dyn Fn() -> Option<project::ProjectState> + Send + Sync>,
    work: Arc<Mutex<Work>>,
    pub(crate) changed: Arc<Condvar>,
    pub(crate) arrival: Option<(Effect, ResultOfSlot)>,
}

impl Loader {
    pub(crate) fn new(engine: &Engine) -> Self {
        let project = Arc::downgrade(&engine.project);
        Self {
            mix: Arc::downgrade(&engine.mix),
            project: Arc::new(move || Some(project.upgrade()?.state())),
            work: Arc::default(),
            changed: Arc::default(),
            arrival: None,
        }
    }

    pub(crate) fn start(
        &self,
        slot: Effect,
        block: &signal::Block,
        making: effects::Making,
        built_ins: &effects::BuiltInsRef,
        host: &Arc<effects::Hosting>,
    ) -> Option<Arc<Ticket>> {
        let id = block.kind.processor();
        if !matches!(
            id.format,
            plugin_host::Format::Clap | plugin_host::Format::Vst3 | plugin_host::Format::Au
        ) || !effects::by_its_processor(block, built_ins)
            || !host.prepare_apart.as_ref()?(&id)
        {
            return None;
        }
        let ticket = Arc::new(Ticket);
        let original = Arc::downgrade(&ticket);
        let (mix, project, changed) = (self.mix.clone(), self.project.clone(), self.changed.clone());
        let (block, built_ins, host) = (block.clone(), built_ins.clone(), host.clone());
        let job = move || {
            if original.strong_count() == 0 {
                return;
            }
            let made = effects::make_caught(&block, &built_ins, Some(&host), making);
            let unused = match mix.upgrade() {
                Some(mix) => {
                    let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(ticket) = original.upgrade()
                        && mix
                            .effects
                            .get(&slot)
                            .and_then(|node| node.ticket.as_ref())
                            .is_some_and(|now| Arc::ptr_eq(now, &ticket))
                        && let Some(state) = project()
                        && let Some(run) = project_graph::effects::find(&state.effects, slot)
                        && run.block.kind.processor() == block.kind.processor()
                        && run.block.state == block.state
                    {
                        mix.preparing.as_mut().unwrap().arrival = Some((slot, made));
                        mix.follow(&state);
                        changed.notify_all();
                        mix.preparing.as_mut().unwrap().arrival.take().map(|(_, result)| result)
                    } else {
                        Some(made)
                    }
                }
                None => Some(made),
            };
            if let Some(Ok(made)) = unused
                && let Some(instance) = made.instance
            {
                drop(made);
                let _ = host.host.release(instance);
            }
        };
        let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        if work.busy.len() < 3 && !work.busy.contains(&id) {
            let queue = self.work.clone();
            let key = id.clone();
            std::thread::Builder::new()
                .name("prepare insert".into())
                .spawn(move || Work::run(&queue, (key, Box::new(job))))
                .ok()?;
            work.busy.push(id);
        } else {
            work.jobs.push_back((id, Box::new(job)));
        }
        Some(ticket)
    }
}
