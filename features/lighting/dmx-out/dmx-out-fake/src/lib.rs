//! A DMX sender for tests that behaves like the real one and touches no
//! network.
//!
//! The generated `dmx_out::FakeDmxOut` answers what a test tells it to.
//! This one has behaviour: actions are checked with the contract's rule
//! ([`dmx_out::Outputs::apply`]), frames pass the contract's rate rule
//! ([`dmx_out::Limiter`]), and what would have gone out is remembered. It
//! keeps the same promises as `dmx-artnet` (`dmx-out-conformance`), so a
//! player or a stage tested against it is tested against something true.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use dmx_out::{DmxOut, Frame, Levels, Limiter, OutputAction, OutputError, OutputKind, OutputStatus, Outputs, UniverseStatus, UsbStatus};

#[derive(Default)]
struct State {
    outputs: Outputs,
    limiters: BTreeMap<u16, Limiter>,
    last: BTreeMap<u16, Levels>,
    sent: BTreeMap<u16, u64>,
}

/// The fake sender.
#[derive(Default)]
pub struct InstantDmxOut {
    state: Mutex<State>,
}

impl InstantDmxOut {
    #[must_use]
    pub fn new() -> InstantDmxOut {
        InstantDmxOut::default()
    }

    /// Nothing that holds the lock can panic midway, so a poisoned lock
    /// still holds good state.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DmxOut for InstantDmxOut {
    fn execute(&self, action: OutputAction) -> Result<(), OutputError> {
        let mut state = self.state();
        let next = state.outputs.apply(&action)?;
        if matches!(action, OutputAction::SetBlind { .. }) {
            return Ok(());
        }
        let came_back = next.enabled && !state.outputs.enabled;
        // An output that's gone takes its limiter and history with it; one
        // that's new or changed starts afresh.
        let kept: BTreeMap<u16, Limiter> = next
            .all()
            .map(|output| {
                let unchanged = state.outputs.get(output.universe) == Some(output);
                let limiter = state
                    .limiters
                    .get(&output.universe)
                    .filter(|_| unchanged)
                    .cloned()
                    .unwrap_or_else(|| Limiter::new(output.max_hz, output.keepalive_hz));
                (output.universe, limiter)
            })
            .collect();
        state.limiters = kept;
        if came_back {
            state.limiters.values_mut().for_each(Limiter::reset);
        }
        state.last.retain(|universe, _| next.get(*universe).is_some());
        state.sent.retain(|universe, _| next.get(*universe).is_some());
        state.outputs = next;
        Ok(())
    }

    fn outputs(&self) -> Outputs {
        self.state().outputs.clone()
    }

    fn send(&self, frame: Frame) {
        let mut state = self.state();
        if !state.outputs.enabled {
            return;
        }
        for (universe, levels) in &frame.universes {
            if !state.outputs.get(*universe).is_some_and(|o| o.enabled) {
                continue;
            }
            let goes = state.limiters.get_mut(universe).is_some_and(|l| l.should_send(levels, frame.at));
            if goes {
                state.last.insert(*universe, *levels);
                *state.sent.entry(*universe).or_default() += 1;
            }
        }
    }

    fn last_sent(&self, universe: u16) -> Option<Levels> {
        self.state().last.get(&universe).copied()
    }

    fn status(&self) -> OutputStatus {
        let state = self.state();
        OutputStatus {
            enabled: state.outputs.enabled,
            blind: false,
            universes: state
                .outputs
                .all()
                .filter(|o| o.enabled)
                .map(|o| {
                    let sent = state.sent.get(&o.universe).copied().unwrap_or(0);
                    UniverseStatus {
                        universe: o.universe,
                        protocols: o.kinds.iter().map(OutputKind::protocol).collect(),
                        sent,
                        // A USB port that's always there and never stalls:
                        // every frame that passed the rule is written.
                        usb: o.kinds.iter().any(|kind| kind.usb().is_some()).then(|| UsbStatus {
                            connected: true,
                            written: sent,
                            ..UsbStatus::default()
                        }),
                    }
                })
                .collect(),
            errors: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests;
