//! What a hand would do, done by the app itself for measuring frames where
//! nothing can touch the screen (the simulator on a build machine):
//! `STUDIO_IOS_BENCH=energy` moves the busk's Energy as a finger drags the
//! fader (120 changes a second), `STUDIO_IOS_BENCH=tabs` swaps the
//! setlist's tab sets every 400 ms. Off unless set; `frames` says the result.

use dioxus::prelude::*;
use launcher_model::busk::Busk;
use launcher_model::navigation::Where;

/// What `STUDIO_IOS_BENCH` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bench {
    Energy,
    Tabs,
}

impl Bench {
    /// From the environment, if asked.
    pub fn asked() -> Option<Bench> {
        match std::env::var("STUDIO_IOS_BENCH").ok()?.as_str() {
            "energy" => Some(Bench::Energy),
            "tabs" => Some(Bench::Tabs),
            _ => None,
        }
    }
}

/// The busk shown, its Energy swept up and down, 120 changes a second.
pub fn use_energy_sweep(mut busk: Signal<Busk>) {
    use_future(move || async move {
        if Bench::asked() != Some(Bench::Energy) {
            return;
        }
        let mut step: u32 = 0;
        loop {
            futures_timer::Delay::new(std::time::Duration::from_micros(8_333)).await;
            step = step.wrapping_add(1);
            // A triangle, two seconds up and two down.
            let phase = f32::from(u16::try_from(step % 480).unwrap_or(0)) / 240.0;
            let energy = if phase <= 1.0 { phase } else { 2.0 - phase };
            busk.write().energy = energy;
        }
    });
}

/// The tab sets swapped every 400 ms, through `go` as a swipe on the pill.
pub fn use_tab_swaps(at: Signal<Where>, go: impl FnMut(Where) + 'static) {
    let mut go = Some(go);
    use_future(move || {
        let mut go = go.take();
        async move {
            if Bench::asked() != Some(Bench::Tabs) {
                return;
            }
            let Some(go) = go.as_mut() else { return };
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(400)).await;
                let next = at.peek().swipe_set(1);
                go(next);
            }
        }
    });
}
