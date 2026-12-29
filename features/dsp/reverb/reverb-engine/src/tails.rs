//! The tail a panel draws, worked out beside the thread that draws it: a
//! chain is set up and measured for it, 10 to 100 ms of work, and a drag
//! asks for a new one at every step.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dsp_core::audio::Processor as _;
use reverb_dsp::{ReverbChain, Tail};
use time::SampleRate;

use crate::{
    DECAY_EQ, DECAY_EQ_MORE, DECAY_MODE, DECAY_NOTE, DECAY_TIME, DUCK, GATE, GATE_HOLD, GATE_NOTE, GATE_SYNC, MIX, POST_EQ, POST_EQ_MORE,
    PREDELAY, PREDELAY_NOTE, PREDELAY_SYNC, Values, WET_GAIN, WIDTH, chain, rebuilds, sync_at,
};
use reverb::{AlgorithmType, DECAY_BANDS, POST_EQ_BANDS};

/// What a tail is worked out for: only what shapes it, so a control that
/// doesn't (Mix, the post EQ, mostly the pre-delay) asks for nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Asked {
    values: Values,
    /// The tempo, where the tail follows it.
    tempo: Option<f64>,
    format: (SampleRate, u32),
}

impl Asked {
    pub(crate) fn new(values: &Values, tempo: Option<f64>, format: (SampleRate, u32)) -> Asked {
        let (mut values, unheard) = (*values, Values::default());
        let post = (POST_EQ..POST_EQ + 4 * POST_EQ_BANDS).chain(POST_EQ_MORE..POST_EQ_MORE + 3 * POST_EQ_BANDS);
        let after = [MIX, WIDTH, DUCK, GATE, GATE_HOLD, GATE_SYNC, GATE_NOTE, WET_GAIN];
        // The decay's time and note, where it isn't set by them; the
        // pre-delay, but on the tape echo, whose feedback it is.
        let mode = values.0[DECAY_MODE].round();
        let fed_back = values.profile().algorithm == AlgorithmType::Magneto;
        let synced = fed_back && values.0[PREDELAY_SYNC] >= 0.5;
        let unused = [
            (DECAY_TIME, mode == 0.0),
            (DECAY_NOTE, mode != 2.0),
            (PREDELAY, !fed_back),
            (PREDELAY_SYNC, !fed_back),
            (PREDELAY_NOTE, !synced),
        ];
        for at in post
            .chain(after)
            .chain(unused.into_iter().filter(|(_, unused)| *unused).map(|(at, _)| at))
        {
            values.0[at] = unheard.0[at];
        }
        Asked {
            values,
            tempo: tempo.filter(|_| mode == 2.0 || synced),
            format,
        }
    }

    /// The same without its decay bands: what they are heard against.
    pub(crate) fn without_bands(mut self) -> Asked {
        let still = Values::default();
        for at in (DECAY_EQ..DECAY_EQ + 4 * DECAY_BANDS).chain(DECAY_EQ_MORE..DECAY_EQ_MORE + 2 * DECAY_BANDS) {
            self.values.0[at] = still.0[at];
        }
        self
    }

    /// Work it out, on `spare` if it can be set to this in place.
    fn work_out(&self, spare: Option<Spare>) -> (Spare, Tail) {
        let mut chain = match spare {
            Some((chain, before)) if !rebuilds(&before, &self.values) => chain,
            _ => Box::new(chain(&self.values, self.format.0, self.format.1)),
        };
        sync_at(&mut chain, &self.values, self.tempo);
        // Its smoothers land.
        chain.reset();
        let tail = chain.tail();
        ((chain, self.values), tail)
    }
}

/// A chain that never plays, and what it is set to.
type Spare = (Box<ReverbChain>, Values);

/// The tail last worked out and the one being, shared with the thread at it.
#[derive(Clone, Default)]
pub(crate) struct Tails(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    told: Option<(Asked, Tail)>,
    spare: Option<Spare>,
    /// The newest asked for and not yet begun: one asked for meanwhile
    /// takes its place.
    wanted: Option<Asked>,
    /// Whether a thread is at work; it ends when nothing is wanted.
    working: bool,
}

impl Tails {
    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing is left half-changed under it: plain fields, set whole.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The tail for `asked`, worked out here if it isn't the one last told.
    pub(crate) fn now(&self, asked: Asked) -> Tail {
        let spare = {
            let mut state = self.state();
            if let Some((of, tail)) = &state.told
                && *of == asked
            {
                return *tail;
            }
            state.spare.take()
        };
        let (spare, tail) = asked.work_out(spare);
        let mut state = self.state();
        state.spare = Some(spare);
        state.told = Some((asked, tail));
        tail
    }

    /// The tail last worked out (`None` before the first), and `asked`'s
    /// set going on a thread of its own if that isn't it.
    pub(crate) fn latest(&self, asked: Asked) -> Option<Tail> {
        let (told, start) = {
            let mut state = self.state();
            let known = state.told.as_ref().is_some_and(|(of, _)| *of == asked);
            state.wanted = (!known).then_some(asked);
            let start = !known && !state.working;
            state.working |= start;
            (state.told.as_ref().map(|(_, tail)| *tail), start)
        };
        if start {
            let shared = Arc::downgrade(&self.0);
            let work = move || {
                // The reverb gone, there's nobody to tell.
                while let Some(tails) = shared.upgrade().map(Tails)
                    && tails.work_next()
                {}
            };
            if std::thread::Builder::new().name("reverb tail".into()).spawn(work.clone()).is_err() {
                // No threads here (the web): it is worked out in place.
                work();
            }
        }
        told
    }

    /// Work out the newest wanted. Returns whether there was one; if not,
    /// the thread that asks is done.
    fn work_next(&self) -> bool {
        let (asked, spare) = {
            let mut state = self.state();
            let Some(asked) = state.wanted.take() else {
                state.working = false;
                return false;
            };
            (asked, state.spare.take())
        };
        let (spare, tail) = asked.work_out(spare);
        let mut state = self.state();
        state.spare = Some(spare);
        state.told = Some((asked, tail));
        true
    }

    /// Until no thread is at work.
    #[cfg(test)]
    pub(crate) fn wait(&self) {
        while self.state().working {
            std::thread::yield_now();
        }
    }

    /// Whether a thread is at work.
    #[cfg(test)]
    pub(crate) fn is_working(&self) -> bool {
        self.state().working
    }
}
