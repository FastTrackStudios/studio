//! What the limiter's panel draws while it is open: the sound as it was
//! driven into the ceiling, what came out, the gain between, and how high a
//! converter draws what came out.

use std::sync::Arc;

use dsp_core::audio::spectrum::Ring;
use dynamics_dsp::history::Point;
use dynamics_dsp::limiter::true_peak::Meter;
use dynamics_dsp::panel::{self, Tap};

/// How much of what came out a look measures, seconds: more than a slow
/// panel leaves between two looks.
const HEARD_SECONDS: f64 = 0.045;

/// The audio thread's end.
pub(crate) struct Watch {
    tap: Tap,
    heard: Arc<[Ring; 2]>,
}

/// The panel's end.
#[derive(Clone)]
pub struct Reader {
    trace: panel::Reader,
    heard: Arc<[Ring; 2]>,
    meter: Arc<Meter>,
}

pub(crate) fn watch(rate: f64) -> (Watch, Reader) {
    let (tap, trace) = panel::tap(rate);
    let heard = Arc::new([(); 2].map(|()| Ring::new((HEARD_SECONDS * rate) as usize)));
    let reader = Reader {
        trace,
        heard: Arc::clone(&heard),
        meter: Arc::new(Meter::default()),
    };
    (Watch { tap, heard }, reader)
}

impl Watch {
    /// How loud `input` is before a gain of `drive_db`, if a panel looks:
    /// asked before the block is played in place.
    pub fn before(&mut self, input: [&[f64]; 2], drive_db: f64) -> Option<f32> {
        self.tap.is_watched().then(|| peak_db(input) + drive_db as f32)
    }

    /// The block `came_out`, turned down by `reduction_db`.
    pub fn after(&mut self, input_db: f32, came_out: [&[f64]; 2], reduction_db: f32) {
        for (ring, samples) in self.heard.iter().zip(came_out) {
            ring.keep(samples.iter().map(|s| *s as f32));
        }
        let point = Point {
            input_db,
            output_db: peak_db(came_out),
            reduction_db,
        };
        self.tap.play(came_out[0].len(), point);
    }
}

fn peak_db(channels: [&[f64]; 2]) -> f32 {
    let peak = channels.iter().flat_map(|c| c.iter()).fold(0.0_f64, |peak, s| peak.max(s.abs()));
    panel::db(peak as f32)
}

impl Reader {
    /// Look: what the panel's meters bind, by their feeds' names.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let mut feeds = self.trace.feeds();
        let highest = self.heard.iter().map(|ring| panel::db(self.meter.read(&ring.read())));
        feeds.push(("output_true_peak".into(), highest.map(f64::from).collect()));
        feeds
    }
}
