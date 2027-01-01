//! Meter the actual monitor stream. Send only 100 ms readings to the UI.
use super::*;
use dsp_core::audio::loudness::LoudnessMeter;

pub(super) struct Reading {
    peaks: [f32; 3],
    loudness: [f64; 3],
}
pub(super) struct Meter {
    loudness: LoudnessMeter,
    send: rtrb::Producer<Reading>,
    period: usize,
    count: usize,
    peaks: [f32; 3],
}
/// Block levels in processor time, before the print discards lookahead.
#[derive(Default)]
pub(super) struct Print {
    pub latency: usize,
    pub frames: usize,
    pub blocks: Vec<[f32; 3]>,
}
pub(super) type Trace = Vec<(usize, Arc<Print>)>;
impl State {
    pub(super) fn traces(&self, cue: &Cue, entry: Option<u64>) -> Trace {
        self.cache
            .iter()
            .filter_map(|song| {
                let start = if let Some((_, start)) = cue.isolated.as_ref() {
                    if song.stats.entry != entry {
                        return None;
                    }
                    *start
                } else {
                    cue.audio.tracks.iter().find(|t| t.stats.entry == song.stats.entry)?.start
                };
                Some((start, song.master.trace.clone()))
            })
            .collect()
    }
    pub(super) fn read_meters(&mut self) {
        let Some(c) = &mut self.cursor else { return };
        while let Ok(read) = c.readings.pop() {
            self.report.held_gr = self.report.held_gr.max(read.peaks[2]);
            self.report.live_lufs = Some(read.loudness);
            if self.report.history.len() >= 80 {
                self.report.history.remove(0);
            }
            self.report.history.push(read.peaks);
        }
    }
}
impl Meter {
    pub(super) fn new(rate: u32) -> (Self, rtrb::Consumer<Reading>) {
        let (send, recv) = rtrb::RingBuffer::new(256);
        (
            Self {
                loudness: LoudnessMeter::live(f64::from(rate)),
                send,
                period: (rate as usize / 10).max(1),
                count: 0,
                peaks: [0.; 3],
            },
            recv,
        )
    }
    pub(super) fn feed(&mut self, out: &audio::AudioBuffer, n: usize, at: usize, live: &[Live], trace: &Trace) {
        if out.channels() < 2 {
            return;
        }
        let l = &out.channel(0)[..n];
        let r = &out.channel(1)[..n];
        self.loudness.process_f32(l, r);
        let mut heard = false;
        for (start, print) in trace {
            if at + n <= *start || at >= start + print.frames {
                continue;
            }
            let mut add = |levels: [f32; 3]| {
                heard = true;
                for (p, v) in self.peaks.iter_mut().zip(levels) {
                    *p = p.max(v);
                }
            };
            if let Some(now) = live.iter().find(|v| v.start == *start && at < v.end) {
                add(now.peaks);
            } else {
                let first = (at.saturating_sub(*start) + print.latency) / master::BLOCK;
                let end = (at + n - start + print.latency).div_ceil(master::BLOCK).min(print.blocks.len());
                if let Some(blocks) = print.blocks.get(first..end) {
                    for &v in blocks {
                        add(v);
                    }
                }
            }
        }
        if !heard {
            let peak = l.iter().chain(r).fold(0f32, |p, s| p.max(s.abs()));
            for p in &mut self.peaks[..2] {
                *p = p.max(peak);
            }
        }
        self.count += n;
        if self.count >= self.period {
            self.count %= self.period;
            let mut peaks = std::mem::take(&mut self.peaks);
            for p in &mut peaks[..2] {
                *p = 20. * p.max(1e-6).log10();
            }
            let m = &self.loudness;
            let loudness = [m.momentary(), m.short_term(), m.integrated()].map(|v| if v.is_finite() { v } else { render::SILENCE });
            let _ = self.send.push(Reading { peaks, loudness });
        }
    }
}

#[test]
fn album_history_follows_lookahead_and_holds_the_largest_intervening_block_and_allocates_nothing() {
    let (mut meter, mut readings) = Meter::new(48000);
    let audio = audio::AudioBuffer::new(2, 4800);
    let mut blocks = vec![[0.1, 0.1, 0.]; 8];
    blocks[0][2] = 14.;
    blocks[3] = [1., 0.5, 6.];
    let trace = vec![(
        0,
        Arc::new(Print {
            latency: 1024,
            frames: 7000,
            blocks,
        }),
    )];
    architect::rt::assert_no_alloc(|| meter.feed(&audio, 4800, 0, &[], &trace));
    let peaks = readings.pop().unwrap().peaks;
    assert_eq!(peaks[0], 0.);
    assert!((peaks[1] + 6.02).abs() < 0.01);
    assert_eq!(peaks[2], 6.);
}
