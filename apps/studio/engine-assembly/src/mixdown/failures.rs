//! The offline thread checks the sandbox's clock after a render chunk.
//! No UI, allocation or locking on the processor's thread.
use super::*;
use device_settings::PluginFailure;
use std::{
    sync::{
        Condvar,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub(crate) struct Alerts {
    pub policy: Mutex<PluginFailure>,
    queue: Mutex<Queue>,
    changed: Condvar,
}

#[derive(Default)]
struct Queue {
    next: u64,
    pending: Vec<(u64, String, bool)>,
}

impl Engine {
    /// Pending export warnings, shared by the UI and agent.
    pub fn export_warnings(&self) -> Vec<(u64, String)> {
        self.mixdown
            .alerts
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .iter()
            .filter(|(_, _, cancel)| !cancel)
            .map(|(id, message, _)| (*id, message.clone()))
            .collect()
    }

    pub fn cancel_export_warning(&self, id: u64) -> bool {
        let alerts = &self.mixdown.alerts;
        let mut queue = alerts.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = queue.pending.iter_mut().find(|entry| entry.0 == id) {
            entry.2 = true;
            alerts.changed.notify_all();
            return true;
        }
        false
    }
}

impl Alerts {
    fn failed(&self, message: String) -> Result<(), String> {
        let policy = *self.policy.lock().unwrap_or_else(PoisonError::into_inner);
        match policy {
            PluginFailure::Stop => Err(message),
            PluginFailure::Report => Ok(()),
            PluginFailure::Warn => {
                let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
                queue.next += 1;
                let id = queue.next;
                queue.pending.push((id, message.clone(), false));
                let (mut queue, _) = self
                    .changed
                    .wait_timeout_while(queue, Duration::from_secs(6), |q| q.pending.iter().any(|row| row.0 == id && !row.2))
                    .unwrap_or_else(PoisonError::into_inner);
                let index = queue
                    .pending
                    .iter()
                    .position(|row| row.0 == id)
                    .expect("only the waiting export removes its warning");
                if queue.pending.remove(index).2 {
                    Err(format!("Export cancelled. {message}"))
                } else {
                    Ok(())
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Watch {
    instances: Vec<(String, Arc<AtomicU64>)>,
    pub losses: Vec<String>,
    latency: u64,
}

impl Watch {
    pub fn begin(&mut self, engine: &Engine, latency: u32) {
        self.latency = u64::from(latency);
        let mix = engine.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(watch) = mix.hosting.as_ref().and_then(|h| h.offline_failure.as_ref()) else {
            return;
        };
        if !mix.effects.values().any(|node| node.instance.is_some()) {
            return;
        }
        let state = engine.project.state();
        let track = |id: TrackId| {
            state
                .tracks
                .get(id)
                .map(|t| t.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Track {}", id.0))
        };
        for (slot, node) in &mix.effects {
            let Some(first) = node.instance.and_then(&**watch) else { continue };
            let owner = match slot {
                crate::Effect::Block(id) => state.effects.block(*id).map(|(owner, _, _)| owner),
                crate::Effect::Chain(owner) => Some(*owner),
            };
            let name = match owner {
                Some(Chain::Track(id) | Chain::Input(id)) => track(id),
                Some(Chain::Item(id)) => state
                    .items
                    .get(id)
                    .map(|item| track(item.track))
                    .unwrap_or_else(|| format!("Item {}", id.0)),
                Some(Chain::Master) => "Master".into(),
                Some(Chain::Monitoring) => "Monitor".into(),
                None => format!("{slot:?}"),
            };
            self.instances.push((format!("{} on {name}", node.made.shown_name()), first));
        }
    }

    pub fn check(&mut self, alerts: &Alerts, rate: u32, from: f64) -> Result<(), String> {
        let start = self.losses.len();
        self.instances.retain(|(label, first)| {
            let Some(frame) = first.load(Ordering::Acquire).checked_sub(1) else {
                return true;
            };
            let seconds = from + frame.saturating_sub(self.latency) as f64 / f64::from(rate);
            self.losses.push(format!("{label} stopped at {seconds:.3} s. Bypassed from there."));
            false
        });
        if self.losses.len() > start {
            alerts.failed(self.losses[start..].join("\n"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_print_records_one_loss_and_stops_only_when_requested() {
        for policy in [PluginFailure::Stop, PluginFailure::Report] {
            let alerts = Alerts::default();
            *alerts.policy.lock().unwrap() = policy;
            let mut watch = Watch::default();
            watch.instances.push(("Gain on Vocal".into(), Arc::new(AtomicU64::new(48001))));
            let result = watch.check(&alerts, 48000, 3.);
            assert_eq!(result.is_err(), policy == PluginFailure::Stop);
            watch.check(&alerts, 48000, 3.).unwrap();
            assert_eq!(watch.losses, ["Gain on Vocal stopped at 4.000 s. Bypassed from there."]);
        }
    }
}
