//! Another kit for a sampler that is playing: loaded beside the engine,
//! while the one before plays on.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use effect_making::{SamplerPlacement, TakeState};
use sampler_engine::SamplerController;

use crate::effects::{Loading, TellLoading, follow_input, instrument};

/// How often a full queue is tried again, and for how long: it empties with
/// the next block, unless nothing is playing.
const AGAIN: Duration = Duration::from_millis(20);
const TRIES: usize = 250;

/// What takes another `.signalpreset` for the sampler behind `controller`.
/// Asked for several in a row, only the last one is heard. One that doesn't
/// load leaves the one before playing, and says so.
pub(crate) fn another(
    controller: &Arc<SamplerController>,
    rate: u32,
    placement: Option<Arc<SamplerPlacement>>,
    tell: Option<TellLoading>,
) -> TakeState {
    let into = Arc::downgrade(controller);
    let latest = Arc::new(AtomicU64::new(0));
    let one_at_a_time = Arc::new(Mutex::new(()));
    Box::new(move |state| {
        let Some(spec) = state.map(PathBuf::from).filter(|spec| is_kit(spec)) else {
            return false;
        };
        let turn = latest.fetch_add(1, Ordering::AcqRel) + 1;
        let (into, latest, one_at_a_time) = (Weak::clone(&into), Arc::clone(&latest), Arc::clone(&one_at_a_time));
        let (placement, tell) = (placement.clone(), tell.clone());
        let load = move || {
            let follow = {
                let _mine = one_at_a_time.lock().unwrap_or_else(PoisonError::into_inner);
                let wanted = || latest.load(Ordering::Acquire) == turn;
                if !wanted() {
                    return;
                }
                let say = |how| {
                    if let Some(tell) = &tell {
                        tell(&spec, how);
                    }
                };
                say(Loading::Started);
                match load(&spec, rate, &into, placement.as_ref(), &wanted) {
                    Ok(follow) => {
                        say(Loading::Done);
                        follow
                    }
                    Err(why) => {
                        tracing::warn!(sampler.instrument = %spec.display(), %why, "sampler: the kit didn't load, the one before plays on");
                        say(Loading::Failed(why));
                        None
                    }
                }
            };
            drop((into, placement, tell));
            if let Some(follow) = follow {
                follow();
            }
        };
        std::thread::Builder::new().name("sampler-kit".into()).spawn(load).is_ok()
    })
}

fn is_kit(spec: &Path) -> bool {
    spec.extension().is_some_and(|kind| kind == "signalpreset") && spec.is_file()
}

/// Load `spec` and hand it to the sampler, unless another is `wanted` by
/// then. What follows its track's arm switch comes back, to be run.
fn load(
    spec: &Path,
    rate: u32,
    into: &Weak<SamplerController>,
    placement: Option<&Arc<SamplerPlacement>>,
    wanted: &dyn Fn() -> bool,
) -> Result<Option<impl FnOnce() + Send + use<>>, String> {
    let bank = instrument(spec, rate, placement.is_none_or(|placement| placement.live()))?;
    let follow = follow_input(&bank, placement);
    let mut bank = Some(bank);
    for _ in 0..TRIES {
        // The slot went, or a later kit is on its way.
        let Some(sampler) = into.upgrade().filter(|_| wanted()) else {
            return Ok(None);
        };
        if sampler.offer(&mut bank).is_ok() {
            return Ok(follow);
        }
        drop(sampler);
        std::thread::sleep(AGAIN);
    }
    Err("the sampler isn't running".into())
}
