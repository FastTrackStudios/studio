//! Synchronous Clean groups between control changes.
use super::{CompressionStyle, CompressorProcessor, MeterSnapshot, Model, OversampleFactor, Peaks, ProCControls, SidechainSource};

/// A borrowed span between control changes. The detector, envelope, key
/// tap, delay and feedback live in the processor, including across regrouping.
pub struct CleanLane<'a> {
    processor: &'a mut CompressorProcessor,
    left: &'a mut [f64],
    right: &'a mut [f64],
    key: Option<(&'a [f64], &'a [f64])>,
    controls: ProCControls,
    external: bool,
    peaks: Peaks,
    block_meter: Option<&'a mut MeterSnapshot>,
}

impl<'a> CleanLane<'a> {
    pub(in crate::comp) fn controls_for(processor: &CompressorProcessor) -> Option<ProCControls> {
        let Model::ProC(controls) = processor.config.model else {
            return None;
        };
        (controls.style == CompressionStyle::Clean && processor.oversampler.factor() == OversampleFactor::Off).then_some(controls)
    }

    pub(in crate::comp) fn new(
        processor: &'a mut CompressorProcessor,
        left: &'a mut [f64],
        right: &'a mut [f64],
        key: Option<(&'a [f64], &'a [f64])>,
    ) -> Option<Self> {
        let controls = Self::controls_for(processor)?;
        let n = left.len();
        if n == 0 || right.len() != n || n > processor.spec.max_block_size || key.is_some_and(|(l, r)| l.len() != n || r.len() != n) {
            return None;
        }
        let external = controls.ducking || controls.sc_source == SidechainSource::External;
        Some(Self {
            processor,
            left,
            right,
            key,
            controls,
            external,
            peaks: Peaks::default(),
            block_meter: None,
        })
    }

    /// Accumulate the peaks of this span into its enclosing block, e.g.
    /// when a tempo edit divides one call to the processor into two spans.
    #[must_use]
    pub fn with_meter(mut self, meter: &'a mut MeterSnapshot) -> Self {
        self.block_meter = Some(meter);
        self
    }

    /// Process equal spans in frame order. Refuse unequal lengths before
    /// touching any audio, meter or history so the caller can fall back.
    #[must_use]
    pub fn process(lanes: &mut [Self]) -> bool {
        let Some(first) = lanes.first() else { return false };
        let n = first.left.len();
        if lanes.iter().any(|lane| lane.left.len() != n) {
            return false;
        }
        for i in 0..n {
            for lane in &mut *lanes {
                lane.processor.one_x::<true>(
                    &mut lane.left[i],
                    &mut lane.right[i],
                    lane.key.map(|(l, r)| [l[i], r[i]]),
                    &lane.controls,
                    lane.external,
                    &mut lane.peaks,
                );
            }
        }
        for lane in lanes {
            lane.processor.finish_one_x(&lane.controls, core::mem::take(&mut lane.peaks));
            if let Some(meter) = &mut lane.block_meter {
                meter.raise(&lane.processor.meter());
            }
        }
        true
    }
}

#[cfg(test)]
mod clean_batch_tests {
    use super::CleanLane;
    use crate::comp::CompChain;
    use crate::comp::{CompressorConfig, Model, ProCControls, ProcessSpec, SidechainSource};

    #[test]
    fn clean_batch_hands_back_audio_meter_and_key() {
        let make = || {
            let mut chain = CompChain::with_spec(ProcessSpec::new(48000., 512).unwrap());
            chain.reserve_lookahead(5.);
            chain
        };
        let mut a = [make(), make()];
        let mut b = [make(), make()];
        for (pass, n) in [512, 373, 139, 512, 441, 512, 512, 31].into_iter().enumerate() {
            let key: Vec<_> = (0..n).map(|i| (i as f64 * 0.023).cos()).collect();
            let stereo = |scale: f64| {
                (
                    key.iter().map(|v| v * scale).collect::<Vec<_>>(),
                    key.iter().rev().copied().collect::<Vec<_>>(),
                )
            };
            let mut buffers = [stereo(0.5), stereo(0.9)];
            let mut expected = buffers.clone();
            for lane in 0..2 {
                let mut c = ProCControls {
                    threshold_db: -14.0 - 6.0 * lane as f64,
                    ratio: 3.0 + lane as f64,
                    lookahead_ms: lane as f64,
                    ..Default::default()
                };
                if lane == 1 {
                    c.sc_source = SidechainSource::External;
                }
                if pass >= 2 {
                    c.threshold_db -= 9.;
                }
                for chain in [&mut a[lane], &mut b[lane]] {
                    if matches!(pass, 0 | 2 | 4 | 6) {
                        let mut config = CompressorConfig::new(Model::ProC(c));
                        if pass == 4 {
                            config.stereo_link = 0.1;
                        }
                        chain.apply_pro_c(config);
                    }
                    if pass == 5 && lane == 0 {
                        chain.reset();
                    }
                    chain.listen_to_key(true);
                }
                let (l, r) = &mut expected[lane];
                a[lane].process_block(l, r, Some((&key, &key)));
            }
            if pass == 0 || pass == 3 || pass == 7 {
                for (chain, (l, r)) in b.iter_mut().zip(&mut buffers) {
                    chain.process_block(l, r, Some((&key, &key)));
                }
            } else {
                let [first, second] = &mut b;
                let [(l, r), (u, v)] = &mut buffers;
                let mut lanes = [
                    first.clean_lane(l, r, Some((&key, &key))).unwrap(),
                    second.clean_lane(u, v, Some((&key, &key))).unwrap(),
                ];
                if pass % 2 == 0 {
                    lanes.reverse();
                }
                assert!(CleanLane::process(&mut lanes));
            }
            for lane in 0..2 {
                assert_eq!(a[lane].meter(), b[lane].meter());
                assert_eq!(a[lane].key_heard(), b[lane].key_heard());
                let (l, r) = &expected[lane];
                let (u, v) = &buffers[lane];
                assert!(l.iter().chain(r).zip(u.iter().chain(v)).all(|(x, y)| x.to_bits() == y.to_bits()));
            }
        }
    }

    #[test]
    fn clean_batch_refuses_mismatches_before_touching_any_lane() {
        let mut a = CompChain::new();
        let mut b = CompChain::new();
        let mut l = [0.8; 128];
        let mut r = [0.4; 128];
        let mut u = [0.7; 64];
        let mut v = [0.6; 64];
        let before = [a.meter(), b.meter()];
        assert!(a.clean_lane(&mut l, &mut v, None).is_none());
        assert!(a.clean_lane(&mut l, &mut r, Some((&u, &v))).is_none());
        let mut lanes = [
            a.clean_lane(&mut l, &mut r, None).unwrap(),
            b.clean_lane(&mut u, &mut v, None).unwrap(),
        ];
        assert!(!CleanLane::process(&mut lanes));
        assert_eq!([a.meter(), b.meter()], before);
        assert_eq!((l, r, u, v), ([0.8; 128], [0.4; 128], [0.7; 64], [0.6; 64]));
    }
}
