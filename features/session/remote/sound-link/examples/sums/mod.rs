//! A sum for every whole second of home's device clock, so two machines
//! can say whether they had the same sound without sending it.

#[derive(Default)]
pub struct Sums {
    /// The frame expected next, and the sum since its second began.
    next: u64,
    sum: u64,
    /// Whether that second has been whole so far.
    whole: bool,
}

const SECOND: u64 = 48_000;

impl Sums {
    /// `samples` (interleaved stereo) from home's frame `clock` on.
    pub fn add(&mut self, clock: u64, samples: &[f32]) {
        if clock != self.next {
            self.whole = false;
        }
        self.next = clock;
        for frame in samples.chunks(2) {
            if self.next.is_multiple_of(SECOND) {
                (self.sum, self.whole) = (0xcbf2_9ce4_8422_2325, true);
            }
            for sample in frame {
                for byte in sample.to_bits().to_le_bytes() {
                    self.sum = (self.sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
                }
            }
            self.next += 1;
            if self.whole && self.next.is_multiple_of(SECOND) {
                println!("second {} {:016x}", self.next / SECOND - 1, self.sum);
            }
        }
    }
}
