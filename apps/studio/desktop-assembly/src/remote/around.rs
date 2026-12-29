//! Which of the machines this one knows are there now, asked of each.

use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use home_link::hello;

use super::Remote;

/// How often they're asked while someone looks at the list.
const LOOKS_EVERY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Around {
    looked: Mutex<Option<Instant>>,
    there: Mutex<BTreeMap<String, bool>>,
}

impl Remote {
    /// Someone looks at the machines there are: ask each whether it's there,
    /// if that wasn't done a moment ago. [`super::Status::there`] has what
    /// they said.
    pub fn look_around(&self) {
        let homes: Vec<String> = self.now().machines.homes().map(|home| home.key.clone()).collect();
        if homes.is_empty() {
            return;
        }
        {
            let mut looked = self.0.around.looked.lock().unwrap_or_else(PoisonError::into_inner);
            if looked.is_some_and(|at| at.elapsed() < LOOKS_EVERY) {
                return;
            }
            *looked = Some(Instant::now());
        }
        let Ok(runtime) = self.runtime() else { return };
        let remote = self.clone();
        // Opening the line waits, for which a screen may not.
        runtime.spawn_blocking(move || {
            let Ok((runtime, endpoint)) = remote.device() else { return };
            for key in homes {
                let Some(home) = key.parse().ok().and_then(|key| remote.address(key).ok()) else {
                    continue;
                };
                let (remote, endpoint) = (remote.clone(), endpoint.clone());
                runtime.spawn(async move {
                    let is_there = hello::call(&endpoint, home, false).await;
                    let mut there = remote.0.around.there.lock().unwrap_or_else(PoisonError::into_inner);
                    there.insert(key, is_there);
                });
            }
        });
    }

    /// Whether each that was asked is there.
    pub(super) fn there(&self) -> BTreeMap<String, bool> {
        self.0.around.there.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
