//! When a panel is at rest: what tells a picture still moving from one that
//! will come out the same however often it is drawn.

use frame::document::proto::Scene;
use frame::motion::proto::{Dynamics, Expr, Motion, Num, Target, expr};
use frame::surface::proto::FeedKind;

/// How long a picture comes out the same before it counts as at rest: more
/// than a spring's turning point, less than anyone waits for.
const QUIET_MS: f64 = 100.0;

/// The same for a picture with something in it that runs on time, which can
/// hold still between two moves (a lamp blinking): more than its slowest
/// pause.
const QUIET_ON_TIME_MS: f64 = 10_000.0;

/// Where a level meter rests, and how it falls: frame's own ballistics
/// (`surface::runtime::meter::Ballistics::for_sense`): a peak holds, then
/// both fall.
const FLOOR_DB: f64 = -120.0;
const HOLD_MS: f64 = 1500.0;
const RELEASE_DB_PER_S: f64 = 24.0;

/// How long a meter showing `values` of a `kind` feed moves by itself after
/// they came: its peak held, then fallen to rest. A feed drawn as it comes
/// (a trace, a spectrum) moves only when another does.
pub(crate) fn falls_for(kind: &FeedKind, values: &[f64]) -> f64 {
    let above = |db: f64| match kind {
        FeedKind::Level { .. } => (db - FLOOR_DB).max(0.0),
        FeedKind::GainReduction => db.abs(),
        _ => 0.0,
    };
    let furthest = values.iter().copied().filter(|v| v.is_finite()).map(above).fold(0.0, f64::max);
    if furthest > 0.0 {
        HOLD_MS + furthest / RELEASE_DB_PER_S * 1000.0
    } else {
        0.0
    }
}

/// Whether anything in `scene` is moved by time itself (a flicker, a
/// turning reel, an expression reading `time`): it can hold still for a
/// moment and go on.
fn runs_on_time(scene: &Scene) -> bool {
    scene.nodes.values().flat_map(|n| &n.motion).any(timed)
}

fn timed(motion: &Motion) -> bool {
    let reads = |text: &str| expr::parse(text).is_ok_and(|e: Expr| e.uses_time());
    let num = |n: &Num| match n {
        Num::Value(_) => false,
        Num::Expr(text) => reads(text),
    };
    let by_itself = match &motion.dynamics {
        Dynamics::Lfo { .. } | Dynamics::Noise { .. } | Dynamics::Spin => true,
        // Keyframes with no input run on time.
        Dynamics::Keyframes { .. } => motion.input.is_empty(),
        _ => false,
    };
    let shape = match &motion.target {
        Target::Shape { inputs, .. } => inputs.values().any(num),
        _ => false,
    };
    by_itself
        || shape
        || reads(&motion.input)
        || motion.dynamics.nums().iter().any(|(_, n)| num(n))
        || motion.dynamics.excite().is_some_and(reads)
}

/// The pictures drawn, watched until they stop changing.
pub(crate) struct Watch {
    /// When (ms) the picture last changed, as far as it was watched.
    since: Option<f64>,
    quiet_ms: f64,
}

impl Watch {
    /// A watch on `scene`'s drawings.
    pub(crate) fn on(scene: &Scene) -> Watch {
        Watch {
            since: None,
            quiet_ms: if runs_on_time(scene) { QUIET_ON_TIME_MS } else { QUIET_MS },
        }
    }

    /// Something moved for a known reason: the watching starts again.
    pub(crate) fn restart(&mut self) {
        self.since = None;
    }

    /// Whether the picture at `t` ms is still changing: it `changed` from
    /// the one before, or hasn't been the same for long enough yet.
    pub(crate) fn changing(&mut self, changed: bool, t: f64) -> bool {
        match self.since {
            Some(since) if !changed => t - since < self.quiet_ms,
            _ => {
                self.since = Some(t);
                true
            }
        }
    }
}
