//! A mastering chain in one plug-in (Ozone 12): its EQ and its limiter come
//! over as two of ours. What each of its other modules did to one master was
//! an octave moved by about 1 dB at most; they stay on the original and are
//! named. Which modules its chain holds isn't among what it shows.
use super::{Match, Ours, number, switch};

pub(crate) const CHAIN: &str = "5653545A424F5A4F7A6F6E6500000000";

/// How many parameters it shows: another count is another version, in
/// another order.
const SHOWN: usize = 873;
const EQ_BANDS: usize = 8;
/// Its limiter lets go by the sound. Ours at this release came closest, at
/// the character it was set to.
const RELEASE_MS: f64 = 30.;

/// Where things are among its texts.
mod at {
    pub const EQ_OFF: usize = 0;
    pub const EQ_AMOUNT: usize = 1;
    pub const EQ_FREQUENCY: usize = 2;
    pub const EQ_GAIN: usize = 10;
    pub const EQ_Q: usize = 18;
    pub const EQ_ON: usize = 34;
    pub const EQ_SHAPE: usize = 42;
    pub const EQ_MAIN_OFF: usize = 50;
    /// The second set of bands: the sides, the right or the transients.
    pub const EQ_SECOND_ON: usize = 83;
    pub const ALL_OFF: usize = 100;
    pub const WIDTH_OFF: usize = 101;
    pub const WIDTH: std::ops::Range<usize> = 105..109;
    pub const LIMITER_OFF: usize = 119;
    pub const LIMITER_INPUT: usize = 120;
    pub const LIMITER_CEILING: usize = 121;
    pub const LIMITER_UPWARD: usize = 124;
    pub const LIMITER_SOFT_CLIP: usize = 125;
    pub const GAINS: std::ops::Range<usize> = 132..138;
    pub const DYNAMIC_EQ_OFF: usize = 349;
    pub const DYNAMIC_EQ_GAIN: usize = 351;
    pub const DYNAMIC_EQ_ON: usize = 355;
    pub const DYNAMIC_EQ_STEP: usize = 13;
    pub const IMPACT_OFF: usize = 639;
    pub const IMPACT: std::ops::Range<usize> = 642..646;
    pub const STABILIZER_OFF: usize = 656;
    pub const STABILIZER: std::ops::Range<usize> = 658..659;
    pub const CLARITY_OFF: usize = 676;
    pub const CLARITY: std::ops::Range<usize> = 677..678;
}

pub(super) fn read(texts: &[String]) -> Option<Match> {
    if texts.len() != SHOWN {
        return None;
    }
    let mut left = left_out(texts)?;
    let (mut ours, mut carried) = (Vec::new(), Vec::new());
    if !switch(texts, at::EQ_OFF)? && !switch(texts, at::EQ_MAIN_OFF)? {
        let (bands, unknown) = eq_bands(texts)?;
        if unknown {
            left.push("EQ bands of other shapes");
        }
        if !bands.is_empty() {
            carried.push(format!("{} EQ bands", bands.len()));
            ours.push(eq(&bands));
        }
    }
    if !switch(texts, at::LIMITER_OFF)? {
        let (input, ceiling) = (
            number(texts, at::LIMITER_INPUT, -12., 24.)?,
            number(texts, at::LIMITER_CEILING, -20., 0.)?,
        );
        carried.push(format!("limiter {input:+.1} dB to a ceiling of {ceiling:.2} dB"));
        ours.push(Ours::new(
            "limiter",
            [
                ("in_gain", input),
                ("ceiling", ceiling),
                ("release", RELEASE_MS),
                ("character", 0.5),
                ("true_peak", 1.),
            ],
        ));
    }
    if ours.is_empty() {
        return None;
    }
    let mut details = format!("{} carried, read while it runs", carried.join(" and "));
    if !left.is_empty() {
        details.push_str(&format!(" · original only, where its chain has them: {}", left.join(", ")));
    }
    details.push_str(" · its other modules aren't read");
    Some(Match {
        ours,
        off: switch(texts, at::ALL_OFF)?,
        finding: "Close in two passages of one master (0.5 dB, octaves within 1.5 dB) · listen to the loud parts",
        details,
    })
}

/// One EQ band that does something: our shape, Hz, dB and Q.
type Band = [f64; 4];

/// The bands that do something, and whether one has a shape ours hasn't
/// been compared with.
fn eq_bands(texts: &[String]) -> Option<(Vec<Band>, bool)> {
    let amount = number(texts, at::EQ_AMOUNT, 0., 200.)? / 100.;
    let (mut bands, mut unknown) = (Vec::new(), false);
    for n in 0..EQ_BANDS {
        let gain = amount * number(texts, at::EQ_GAIN + n, -30., 30.)?;
        if !switch(texts, at::EQ_ON + n)? || gain == 0. {
            continue;
        }
        let q = number(texts, at::EQ_Q + n, 0.01, 100.)?;
        let (shape, q) = match texts[at::EQ_SHAPE + n].as_str() {
            // Ours carries √2 times the Q it shows.
            "Bell" => (0., q * std::f64::consts::SQRT_2),
            // A shelf's Q is on another scale there: ours at its plainest.
            "Low Shelf" => (1., 1.),
            "High Shelf" => (2., 1.),
            _ => {
                unknown = true;
                continue;
            }
        };
        bands.push([shape, number(texts, at::EQ_FREQUENCY + n, 20., 24_000.)?, gain, q]);
    }
    Some((bands, unknown))
}

fn eq(bands: &[Band]) -> Ours {
    // Two of ours start switched on: every one is said.
    let on = (1..=EQ_BANDS).map(|n| (format!("on_{n}"), f64::from(n <= bands.len())));
    let set = bands.iter().zip(1..).flat_map(|(band, n)| {
        ["type", "freq", "gain", "q"]
            .into_iter()
            .zip(*band)
            .map(move |(key, value)| (format!("{key}_{n}"), value))
    });
    Ours::new("eq", on.chain(set))
}

/// What it's set to do that ours doesn't.
fn left_out(texts: &[String]) -> Option<Vec<&'static str>> {
    let moves = |off: usize, places: std::ops::Range<usize>| -> Option<bool> {
        let set = places.map(|n| number(texts, n, -1000., 1000.)).collect::<Option<Vec<_>>>()?;
        Some(!switch(texts, off)? && set.iter().any(|value| *value != 0.))
    };
    let mut dynamic = false;
    for n in (0..6).map(|n| n * at::DYNAMIC_EQ_STEP) {
        dynamic |=
            switch(texts, at::DYNAMIC_EQ_ON + n)? && moves(at::DYNAMIC_EQ_OFF, at::DYNAMIC_EQ_GAIN + n..at::DYNAMIC_EQ_GAIN + n + 1)?;
    }
    let mut second = false;
    for n in 0..EQ_BANDS {
        second |= switch(texts, at::EQ_SECOND_ON + n)?;
    }
    let limiting = !switch(texts, at::LIMITER_OFF)?;
    let gains = at::GAINS.map(|n| number(texts, n, -1000., 1000.)).collect::<Option<Vec<_>>>()?;
    let all = [
        (dynamic, "dynamic EQ"),
        (moves(at::IMPACT_OFF, at::IMPACT)?, "impact"),
        (moves(at::STABILIZER_OFF, at::STABILIZER)?, "stabilizer"),
        (moves(at::CLARITY_OFF, at::CLARITY)?, "clarity"),
        (moves(at::WIDTH_OFF, at::WIDTH)?, "width"),
        (second && !switch(texts, at::EQ_OFF)?, "the EQ's second set of bands"),
        (
            limiting && number(texts, at::LIMITER_UPWARD, -1000., 1000.)? != 0.,
            "the limiter's upward compression",
        ),
        (limiting && switch(texts, at::LIMITER_SOFT_CLIP)?, "the limiter's soft clip"),
        (gains.iter().any(|gain| *gain != 0.), "input and output gain"),
    ];
    Some(all.into_iter().filter_map(|(set, name)| set.then_some(name)).collect())
}

#[cfg(test)]
pub(crate) fn shown_with_an_eq_band_and_the_limiter() -> Vec<String> {
    tests::with(&[(at::EQ_ON, "On"), (at::EQ_GAIN, "1.00"), (at::LIMITER_INPUT, "8.00")])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything at rest: every gain and amount at nothing.
    fn rest() -> Vec<String> {
        let mut texts = vec!["0.00".to_owned(); SHOWN];
        let switches = [
            at::EQ_OFF,
            at::EQ_MAIN_OFF,
            at::ALL_OFF,
            at::WIDTH_OFF,
            at::LIMITER_OFF,
            at::LIMITER_SOFT_CLIP,
            at::DYNAMIC_EQ_OFF,
            at::IMPACT_OFF,
            at::STABILIZER_OFF,
            at::CLARITY_OFF,
        ];
        let bands = (0..EQ_BANDS).flat_map(|n| [at::EQ_ON + n, at::EQ_SECOND_ON + n]);
        let dynamic = (0..6).map(|n| at::DYNAMIC_EQ_ON + n * at::DYNAMIC_EQ_STEP);
        for n in switches.into_iter().chain(bands).chain(dynamic) {
            texts[n] = "Off".into();
        }
        for n in 0..EQ_BANDS {
            texts[at::EQ_FREQUENCY + n] = "1000.00".into();
            texts[at::EQ_Q + n] = "0.71".into();
            texts[at::EQ_SHAPE + n] = "Bell".into();
        }
        texts[at::EQ_AMOUNT] = "100.00".into();
        texts
    }

    pub(super) fn with(sets: &[(usize, &str)]) -> Vec<String> {
        let mut texts = rest();
        for (n, text) in sets {
            texts[*n] = (*text).to_owned();
        }
        texts
    }

    fn set(ours: &Ours, key: &str) -> f64 {
        ours.params
            .iter()
            .find(|(name, _)| name == key)
            .unwrap_or_else(|| panic!("{key}"))
            .1
    }

    #[test]
    fn its_eq_and_limiter_come_over_as_two_and_the_rest_is_named() {
        let found = read(&with(&[
            (at::EQ_ON, "On"),
            (at::EQ_SHAPE, "Low Shelf"),
            (at::EQ_FREQUENCY, "50.00"),
            (at::EQ_GAIN, "-0.80"),
            (at::EQ_Q, "8.70"),
            // On, and at nothing: not a band.
            (at::EQ_ON + 1, "On"),
            (at::EQ_ON + 2, "On"),
            (at::EQ_GAIN + 2, "1.00"),
            (at::EQ_Q + 2, "0.35"),
            (at::LIMITER_INPUT, "8.00"),
            (at::LIMITER_CEILING, "-0.30"),
            (at::LIMITER_SOFT_CLIP, "On"),
            (at::DYNAMIC_EQ_ON + 2 * at::DYNAMIC_EQ_STEP, "On"),
            (at::DYNAMIC_EQ_GAIN + 2 * at::DYNAMIC_EQ_STEP, "-4.00"),
            (at::WIDTH.start + 3, "-14.00"),
            (at::STABILIZER.start, "25.00"),
        ]))
        .unwrap();
        let [eq, limiter] = found.ours.as_slice() else {
            panic!("an EQ, then a limiter")
        };
        assert_eq!((eq.native, limiter.native, found.off), ("eq", "limiter", false));
        let first = ["on_1", "type_1", "freq_1", "gain_1", "q_1"].map(|key| set(eq, key));
        assert_eq!(first, [1., 1., 50., -0.8, 1.]);
        assert_eq!(["on_2", "type_2", "gain_2", "on_3"].map(|key| set(eq, key)), [1., 0., 1., 0.]);
        assert!((set(eq, "q_2") - 0.495).abs() < 1e-3);
        assert_eq!(["in_gain", "ceiling", "release"].map(|key| set(limiter, key)), [8., -0.3, 30.]);
        assert_eq!(
            found.details,
            "2 EQ bands and limiter +8.0 dB to a ceiling of -0.30 dB carried, read while it runs · original only, where its chain has them: \
             dynamic EQ, stabilizer, width, the limiter's soft clip · its other modules aren't read"
        );
    }

    #[test]
    fn a_module_switched_off_isnt_carried_nor_named() {
        let sets = [
            (at::EQ_ON, "On"),
            (at::EQ_GAIN, "2.00"),
            (at::EQ_AMOUNT, "50.00"),
            (at::STABILIZER.start, "25.00"),
            (at::STABILIZER_OFF, "On"),
            (at::LIMITER_OFF, "On"),
            (at::ALL_OFF, "On"),
        ];
        let found = read(&with(&sets)).unwrap();
        assert_eq!((found.ours.len(), set(&found.ours[0], "gain_1"), found.off), (1, 1., true));
        assert!(!found.details.contains("stabilizer"), "{}", found.details);
        assert!(read(&with(&[(at::EQ_OFF, "On"), (at::LIMITER_OFF, "On")])).is_none());
    }

    #[test]
    fn another_version_or_unknown_words_carry_nothing() {
        assert!(read(&rest()[1..]).is_none());
        assert!(read(&with(&[(at::LIMITER_INPUT, "loud")])).is_none());
        assert!(read(&with(&[(at::LIMITER_INPUT, "30.00")])).is_none());
        let shaped = read(&with(&[(at::EQ_ON, "On"), (at::EQ_GAIN, "2.00"), (at::EQ_SHAPE, "Baxandall Bass")])).unwrap();
        assert_eq!(shaped.ours.len(), 1);
        assert!(shaped.details.contains("EQ bands of other shapes"), "{}", shaped.details);
    }
}
