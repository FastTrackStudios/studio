//! Two-phase IIR interpolator and decimator. The two branches have
//! approximately half a sample of relative delay in the passband.
#[derive(Default)]
pub struct Resampler {
    up: [f64; 5],
    down: [[f64; 5]; 2],
    align: [f64; 2],
}

fn section(x: f64, memory: &mut f64, k: f64) -> f64 {
    let y = k * x + *memory;
    *memory = x - k * y;
    y
}

fn pair(mut x: [f64; 2], memory: &mut [f64; 5], coefficients: [f64; 5]) -> [f64; 2] {
    for (i, (m, k)) in memory.iter_mut().zip(coefficients).enumerate() {
        x[i % 2] = section(x[i % 2], m, k);
    }
    x
}

impl Resampler {
    pub fn up(&mut self, x: f64) -> [f64; 2] {
        pair(
            [x, x],
            &mut self.up,
            [0.07463154, 0.261868365, 0.487986434, 0.702379153, 0.899166458],
        )
    }

    pub fn down(&mut self, early: [f64; 2], late: [f64; 2]) -> [f64; 2] {
        core::array::from_fn(|i| {
            let [a, b] = pair(
                [late[i], early[i]],
                &mut self.down[i],
                [0.000006346, 0.095798424, 0.327046408, 0.595653831, 0.859627142],
            );
            section((a + b) * 0.5, &mut self.align[i], 0.204532253)
        })
    }
}
