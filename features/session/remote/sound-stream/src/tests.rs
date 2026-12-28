mod code;
mod message;
mod playout;
mod sorter;
mod speaker;

architect::rt::count_allocations!();

/// Numbers that look random and are the same every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From -1 to 1.
    pub fn sample(&mut self) -> f32 {
        (self.roll() as i64 as f64 / i64::MAX as f64) as f32
    }
}

/// Something like a mix: three partials, a little noise, the sides alike.
pub fn mix(frames: usize) -> Vec<f32> {
    let mut dice = Dice(7);
    (0..frames)
        .flat_map(|n| {
            let t = n as f32 / 48_000.0;
            let tone = |hz: f32| (t * hz * std::f32::consts::TAU).sin();
            let middle = 0.3 * tone(110.0) + 0.1 * tone(1_730.0) + 0.02 * tone(6_100.0);
            [middle + 0.003 * dice.sample(), 0.9 * middle + 0.003 * dice.sample()]
        })
        .collect()
}
