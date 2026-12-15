//! Seeds, the random numbers they give, and running a test once per seed.

use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

/// The number a run's every random choice comes from. The same seed makes
/// the same choices, so a failing run is re-run exactly with `SEED=<n>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Seed(pub u64);

impl Seed {
    /// The random numbers this seed gives, from the start.
    #[must_use]
    pub fn rng(self) -> Rng {
        Rng::new(self)
    }

    /// Another seed made from this one, for a second, independent stream
    /// (a second link, a second peer) that still follows the run's seed.
    #[must_use]
    pub fn fork(self, stream: u64) -> Seed {
        Seed(mix(self.0 ^ mix(stream.wrapping_add(0x5EED))))
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A small, fast, seeded random number generator (SplitMix64). Not for
/// cryptography: for choosing orders, delays and losses in tests.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    /// The numbers `seed` gives.
    #[must_use]
    pub fn new(seed: Seed) -> Rng {
        Rng { state: seed.0 }
    }

    /// The next number.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.state)
    }

    /// A number in `0..n`. `n` must not be zero.
    ///
    /// # Panics
    /// When `n` is zero: there is no number to give.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "Rng::below(0): no number is below zero");
        // Lemire's multiply-shift: no division, and bias under 2^-64 per draw.
        ((u128::from(self.next_u64()) * u128::from(n)) >> 64) as u64
    }

    /// An index into a list of `len` things.
    ///
    /// # Panics
    /// When `len` is zero.
    pub fn index(&mut self, len: usize) -> usize {
        self.below(len as u64) as usize
    }

    /// True with probability `p` (0 never, 1 always).
    pub fn chance(&mut self, p: f64) -> bool {
        // 53 random bits make an f64 in [0, 1).
        let unit = (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64;
        unit < p
    }
}

/// SplitMix64's finaliser: every bit of the input moves every bit out.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The seeds a run tries: `0..iterations`, or what the environment asks.
/// `SEED=<n>` alone runs that seed once; `ITERATIONS=<k>` runs `k` seeds
/// (from `SEED`, or 0). Pure, so the environment is read by [`check`].
///
/// # Panics
/// When `SEED` or `ITERATIONS` is set but isn't a whole number: a typo
/// must not quietly run the default seeds instead.
#[must_use]
pub fn seeds(iterations: u64, seed_var: Option<&str>, iterations_var: Option<&str>) -> std::ops::Range<u64> {
    let parse = |name: &str, value: &str| -> u64 {
        value
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{name}={value:?} is not a whole number"))
    };
    let first = seed_var.map_or(0, |v| parse("SEED", v));
    let count = match (seed_var, iterations_var) {
        (_, Some(v)) => parse("ITERATIONS", v),
        (Some(_), None) => 1,
        (None, None) => iterations,
    };
    first..first.saturating_add(count)
}

/// Run `test` once per seed: `0..iterations` by default, or as `SEED` and
/// `ITERATIONS` say (see [`seeds`]). A failure is re-raised with its seed in
/// the message, so the run that failed is one `SEED=<n>` away.
///
/// # Panics
/// When `test` panics for a seed (with that seed named), or when `SEED` or
/// `ITERATIONS` isn't a number.
pub fn check(iterations: u64, test: impl Fn(Seed)) {
    let seed_var = std::env::var("SEED").ok();
    let iterations_var = std::env::var("ITERATIONS").ok();
    run_seeds(seeds(iterations, seed_var.as_deref(), iterations_var.as_deref()), test);
}

/// Run `test` once for each seed in `range`, re-raising a failure with its
/// seed named. [`check`] without the environment.
///
/// # Panics
/// When `test` panics for a seed.
pub fn run_seeds(range: std::ops::Range<u64>, test: impl Fn(Seed)) {
    for n in range {
        let seed = Seed(n);
        if let Err(failure) = catch_unwind(AssertUnwindSafe(|| test(seed))) {
            let why = failure
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| failure.downcast_ref::<&str>().copied());
            match why {
                Some(why) => panic!("{why}\n  (failed at SEED={seed}: re-run that case alone with SEED={seed})"),
                None => resume_unwind(failure),
            }
        }
    }
}

/// A `#[test]` run once per seed through [`check`]: 1 seed by default, or
/// `iterations = <n>;` of them.
///
/// ```ignore
/// deterministic::test! {
///     iterations = 32;
///     fn two_peers_converge(seed) {
///         let executor = deterministic::Executor::new(seed);
///         // …
///     }
/// }
/// ```
#[macro_export]
macro_rules! test {
    ($(iterations = $n:expr;)? $(#[$meta:meta])* fn $name:ident($seed:ident) $body:block) => {
        $(#[$meta])*
        #[test]
        fn $name() {
            #[allow(unused_variables)]
            let iterations: u64 = 1;
            $(let iterations: u64 = $n;)?
            $crate::check(iterations, |$seed: $crate::Seed| $body);
        }
    };
}
