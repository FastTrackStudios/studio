//! The generated fake, told to tick, keeps the promises; told to go back,
//! the suite says which promise it broke.

use time::{FakeClock, Seconds};

fn ticking() -> FakeClock {
    let fake = FakeClock::new();
    let mut ticks = 0_u32;
    fake.on_elapsed(move || {
        ticks += 1;
        Seconds(f64::from(ticks) / 1_000.0)
    });
    fake
}

time_conformance::suite!(ticking);

#[test]
#[should_panic(expected = "never goes backwards")]
fn a_clock_that_goes_backwards_fails_the_suite() {
    time_conformance::a_clock_never_goes_backwards(|| {
        let fake = FakeClock::new();
        let mut ticks = 0_u32;
        fake.on_elapsed(move || {
            ticks += 1;
            Seconds(if ticks == 3 { 0.0 } else { f64::from(ticks) })
        });
        fake
    });
}
