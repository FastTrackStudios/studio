//! The compressor on a phone: what was just played with its reduction over
//! it, the threshold a line to drag; with several bands, the bands. Under it
//! its controls, and those of the picked band.

use effect_face::phone::{Bands, Cell, Page, Phone, Tint, When};

use super::*;
use crate::eclipse_phone::{Deck, cells, picture, timed};

impl Room {
    /// The picture's: no window around the levels.
    fn phone() -> Self {
        let on = Screen::PHONE;
        // 0 dB stands under the bar of light that is the gain.
        let zero = 16.0;
        Self {
            right: on.w,
            zero,
            tall: on.h - zero,
            pane: 0.0,
            ..Self::new(on)
        }
    }
}

pub(super) fn drawn(sheet: &mut Sheet) -> Drawn {
    // The controls of the face's own that the picture reads.
    let g = Room::phone();
    picture("Compressor on a phone", "fts.comp.pro phone", |b, root| {
        let several = bands::several(sheet);
        let one = shown_while(b, g, root, "one band", several.clone().negated());
        for i in 1..=5 {
            let y = g.zero + f64::from(i) * g.tall / 6.0;
            b.add(one, draw::rect("line", 0.0, y - 0.5, g.right, 1.0, hair(0.06)));
        }
        let plot = b.add(one, draw::frame("plot", 0.0, g.zero - g.tall, g.right + 2.0, g.tall * 2.0));
        history(b, g, plot);
        for i in 1..6 {
            let y = g.zero + f64::from(i) * g.tall / 6.0;
            level(b, one, i, (8.0, y - 8.0), set(10.0, 450.0, eclipse::DIM, TextAlign::Left));
        }
        // A model that was measured has no threshold to drag.
        let own = shown_while(b, g, one, "threshold", la2a(sheet).negated());
        threshold(
            b,
            Room {
                right: g.right - 14.0,
                ..g
            },
            own,
            0.0,
        );
        eclipse::peak(b, one, &format!("{NS}/gr"), (g.right - 28.0, g.zero + 14.0), LOOK.light, true);
        let many = shown_while(b, g, root, "bands", several);
        bands::graph(b, g, bands::Field::phone(g), sheet, many);
    })
}

/// The controls under it.
pub(super) fn controls() -> Phone {
    let at = |id: &str| format!("{NS}/{id}");
    let own = |id: &str| format!("{NS}/mb_{id}_{{n}}");
    let measured = comp::profiles::profile_index(comp::profiles::LA2A).map_or(2.0, |at| at as f64);
    let one = || When::is(at("bands"), &[0.0]);
    let several = || When::isnt(at("bands"), &[0.0]);
    let of = |list: &[(&str, &str)]| cells(NS, list);

    let mut main = of(&[(id::THRESHOLD, "Threshold"), (id::RATIO, "Ratio")]);
    main.extend(timed(NS, "Attack", (id::ATTACK, id::ATTACK_SYNC, id::ATTACK_NOTE)));
    main.extend(timed(NS, "Release", (id::RELEASE, id::RELEASE_SYNC, id::RELEASE_NOTE)));
    main.extend(of(&[
        (id::STYLE, "Style"),
        (id::KNEE, "Knee"),
        (id::MAKEUP, "Gain"),
        (id::MIX, "Mix"),
    ]));
    let model = of(&[
        (id::LA2A_PEAK_REDUCTION, "Reduction"),
        (id::LA2A_GAIN, "Gain"),
        (id::MIX, "Mix"),
        (id::OUTPUT_LEVEL, "Output"),
    ]);
    let band = [
        ("threshold", "Threshold"),
        ("ratio", "Ratio"),
        ("attack", "Attack"),
        ("release", "Release"),
        ("style", "Style"),
        ("knee", "Knee"),
        ("range", "Range"),
        ("mix", "Band mix"),
        ("mode", "Works"),
        ("solo", "Solo"),
        ("mute", "Mute"),
        ("bypass", "Bypass"),
        ("scsrc", "Listens to"),
        ("schp", "Key from"),
        ("sclp", "Key to"),
    ];
    let splits = (0..comp::CROSSOVERS.len()).map(|i| {
        let fewer: Vec<f64> = (0..=i).map(|n| n as f64).collect();
        let name = format!("Split {}", i + 1);
        Cell::new(at(&comp::band_id("split", i)), &name).while_(When::isnt(at("bands"), &fewer))
    });
    let whole = of(&[
        (id::MAKEUP, "Gain"),
        (id::MIX, "Mix"),
        (id::OUTPUT_LEVEL, "Output"),
        ("bands", "Bands"),
        ("phase", "Parted by"),
        (id::LOOKAHEAD, "Lookahead"),
    ]);

    let mut shape = of(&[
        (id::RANGE, "Range"),
        (id::DRIVE, "Drive"),
        (id::CHARACTER, "Character"),
        ("charplace", "Drive is"),
    ]);
    shape.push(Cell::new(at("bands"), "Bands"));
    shape.extend(of(&[
        (id::MODE, "Works"),
        (id::AUTO_MAKEUP, "Auto gain"),
        (id::OUTPUT_LEVEL, "Output"),
    ]));
    let mut time = of(&[(id::LOOKAHEAD, "Lookahead")]);
    time.extend(timed(NS, "Hold", (id::HOLD, id::HOLD_SYNC, id::HOLD_NOTE)));
    time.extend(of(&[
        (id::AUTO_RELEASE, "Auto release"),
        ("inertia", "Inertia"),
        (id::ATTACK_SYNC, "Attack note"),
        (id::RELEASE_SYNC, "Release note"),
        (id::HOLD_SYNC, "Hold note"),
        ("inertiadecay", "Inertia fall"),
    ]));
    let side = of(&[
        ("scsrc", "Listens to"),
        ("schp", "Key from"),
        ("sclp", "Key to"),
        ("sclevel", "Key level"),
        ("scaudit", "Hear key"),
        ("ducking", "Ducking"),
        ("link", "Link"),
        ("linkmode", "Link is"),
    ]);
    let key = [
        ("scon", "On"),
        ("scfreq", "Frequency"),
        ("scgain", "Gain"),
        ("scq", "Q"),
        ("scshape", "Shape"),
        ("scslope", "Slope"),
    ];
    let engine = of(&[
        ("profile", "Model"),
        ("oversample", "Oversampling"),
        ("rmsmix", "Peak / RMS"),
        ("feedback", "Feedback"),
        ("expthresh", "Expand at"),
        ("expratio", "Expand by"),
        ("upthresh", "Lift at"),
        ("upratio", "Lift by"),
        ("ceiling", "Ceiling"),
        ("autothr", "Auto thresh."),
        ("macro1", "Macro 1"),
        ("macro2", "Macro 2"),
        ("scale", "Scale"),
    ]);
    let levels = of(&[
        ("ingain", "Input"),
        ("inpan", "Input pan"),
        ("drygain", "Dry"),
        ("drypan", "Dry pan"),
        ("wetpan", "Wet pan"),
        ("mixover", "Mix over"),
        ("outpan", "Output pan"),
        ("panmode", "Pans are"),
        ("msmode", "Mid / side"),
    ]);

    let is_measured = || When::is(at(id::PROFILE), &[measured]);
    let isnt_measured = || When::isnt(at(id::PROFILE), &[measured]);
    let mut all = whole;
    all.extend(splits);
    let pages = vec![
        Page::new("Main", main).while_(one()).while_(isnt_measured()),
        Page::new("Main", model).while_(one()).while_(is_measured()),
        Page::new("Band", band.map(|(id, name)| Cell::new(own(id), name)))
            .of("Band")
            .while_(several()),
        Page::new("All bands", all).while_(several()),
        Page::new("Shape", shape).while_(one()).while_(isnt_measured()),
        Page::new("Time", time).while_(one()).while_(isnt_measured()),
        Page::new("Side chain", side),
        Page::new("Key EQ", key.map(|(id, name)| Cell::new(format!("{NS}/{id}_{{n}}"), name))).each("Point", 6),
        Page::new("Levels", levels),
        Page::new("Engine", engine),
    ];
    Deck {
        look: LOOK,
        bands: vec![Bands {
            name: "Band".into(),
            when: vec![several()],
            most: 6,
            used: None,
            count: Some(at("bands")),
            picked: Some(BAND.into()),
            spread: None,
            tint: Tint {
                of: BAND.into(),
                range: vec![0.0, 5.0],
                log: false,
                shades: bands::COLOURS.map(str::to_owned).to_vec(),
            },
        }],
        pages,
    }
    .phone()
}
