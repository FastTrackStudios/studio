//! What a panel draws of the delay while it plays, by its feeds' names.

use delay::live::{REPEATS, ROW, SILENT_DB};

use crate::meters::{BINS, bin_hz};
use crate::{DelayController, filter_curve, repeats};

/// How far ahead the repeats are told: four bars of a slow song, ms.
const AHEAD_MS: f64 = 24_000.0;
/// The quietest repeat told, of the sound it repeats: under it nothing shows.
const QUIETEST_DB: f64 = -48.0;

impl DelayController {
    /// Its feeds now: the repeats' level and spectrum, dB; the sound and
    /// each of its repeats as rows ([`delay::live`]); and what one trip
    /// round the loop's filters does on either side, dB at the spectrum's
    /// frequencies.
    ///
    /// Reading is what keeps them measured. Ask only for a panel that's
    /// drawn, never on the audio thread.
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let (meters, values) = (self.meters(), self.values());
        meters.look();
        let hz: [f64; BINS] = core::array::from_fn(bin_hz);
        let filter = |side| {
            let mut out = vec![0.0; BINS];
            filter_curve(&values, side, meters.rate(), &hz, &mut out);
            out
        };
        let lit = |ago_ms: f64| meters.input_ago(ago_ms).map(|level| db(f64::from(level)));
        let mut rows = Vec::with_capacity(REPEATS * ROW);
        let [left, right] = lit(0.0);
        rows.extend([0.0, 0.0, 0.0, 0.0, left, right, 0.0, 0.0]);
        let heard = |level: [f64; 2]| level.iter().any(|l| db(l.abs()) > QUIETEST_DB);
        for repeat in repeats(&values, meters.tempo(), AHEAD_MS, REPEATS * 4)
            .into_iter()
            .filter(|r| heard(r.level))
            .take(REPEATS - 1)
        {
            let [ago_left, ago_right] = repeat.time_ms;
            let level = repeat.level.map(|l| db(l.abs()));
            let (left, right) = (lit(ago_left)[0], lit(ago_right)[1]);
            let (trip, tap) = (f64::from(repeat.trip), f64::from(repeat.tap));
            rows.extend([ago_left, ago_right, level[0], level[1], left, right, trip, tap]);
        }
        // Always as long: a row that isn't there is at no time.
        while rows.len() < REPEATS * ROW {
            rows.extend([-1.0, -1.0, SILENT_DB, SILENT_DB, SILENT_DB, SILENT_DB, 0.0, 0.0]);
        }
        vec![
            ("wet".into(), meters.wet().map(|level| db(f64::from(level))).into()),
            ("spectrum_wet".into(), meters.spectrum().map(f64::from).into()),
            ("repeats".into(), rows),
            ("loop_left".into(), filter(0)),
            ("loop_right".into(), filter(1)),
        ]
    }
}

/// `level` (1 is full scale) in dB, no lower than [`SILENT_DB`].
fn db(level: f64) -> f64 {
    (20.0 * level.max(1e-9).log10()).max(SILENT_DB)
}
