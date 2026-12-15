//! The delay machines' faces, in the block's `style` order.

pub(crate) mod analog;
pub(crate) mod digital;
mod drum;
mod filter;
mod ice;
mod lo_fi;
mod machine;
mod multitap;
mod oil_can;
mod reverse;
mod rhythm;
mod shell;
mod shimmer;
mod spectral;
pub(crate) mod tape;

use crate::face::Face;

/// Every delay face, in `kit::DELAY_ALGOS` order.
#[must_use]
/// The phone layouts there are, by machine (its index in `DELAY_ALGOS`'s
/// order, as [`faces`] lists them).
pub fn phone_faces(dark: bool) -> Vec<(usize, Face)> {
    small_faces(dark, super::kit::Tier::Phone)
}

/// The small-room layouts at `t` (a phone's lane, a desktop pane's), by
/// machine: every machine has its own now.
pub fn small_faces(dark: bool, t: super::kit::Tier) -> Vec<(usize, Face)> {
    vec![
        (0, tape::face_at(dark, t)),
        (1, digital::face_at(dark, t)),
        (2, analog::face_at(dark, t)),
        (3, lo_fi::face_at(dark, t)),
        (4, shimmer::face_at(dark, t)),
        (5, reverse::face_at(dark, t)),
        (6, ice::face_at(dark, t)),
        (7, rhythm::face_at(dark, t)),
        (8, drum::face_at(dark, t)),
        (9, oil_can::face_at(dark, t)),
        (10, multitap::face_at(dark, t)),
        (11, spectral::face_at(dark, t)),
        (12, filter::face_at(dark, t)),
    ]
}

/// The backs there are (the advanced controls), by algorithm, at `t`.
pub fn back_faces(dark: bool, t: super::kit::Tier) -> Vec<(usize, Face)> {
    vec![
        (0, tape::back_at(dark, t)),
        (1, digital::back_at(dark, t)),
        (2, analog::back_at(dark, t)),
        (3, lo_fi::back_at(dark, t)),
        (4, shimmer::back_at(dark, t)),
        (5, reverse::back_at(dark, t)),
        (6, ice::back_at(dark, t)),
        (7, rhythm::back_at(dark, t)),
        (8, drum::back_at(dark, t)),
        (9, oil_can::back_at(dark, t)),
        (10, multitap::back_at(dark, t)),
        (11, spectral::back_at(dark, t)),
        (12, filter::back_at(dark, t)),
    ]
}

/// Every delay's tall face (see `kit::tall_chrome`), in `DELAY_ALGOS`
/// order: its own where it has one, else the placeholder's.
#[must_use]
pub fn tall_faces(dark: bool) -> Vec<Face> {
    faces(false)
        .into_iter()
        .zip(super::kit::DELAY_ALGOS)
        .map(|(f, name)| match name {
            "Tape" => tape::tall(dark),
            "Analog" => analog::tall(dark),
            "Lo-Fi" => lo_fi::tall(dark),
            "Shimmer" => shimmer::tall(dark),
            "Reverse" => reverse::tall(dark),
            "Ice" => ice::tall(dark),
            "Rhythm" => rhythm::tall(dark),
            "Drum" => drum::tall(dark),
            "Oil Can" => oil_can::tall(dark),
            "MultiTap" => multitap::tall(dark),
            "Spectral" => spectral::tall(dark),
            "Filter" => filter::tall(dark),
            _ => super::kit::stub_tall(super::kit::DLY, name, f.file, dark),
        })
        .collect()
}

/// Every one's portrait face, in the same order.
#[must_use]
pub fn portrait_faces(dark: bool, phone: bool) -> Vec<Face> {
    faces(false)
        .into_iter()
        .zip(super::kit::DELAY_ALGOS)
        .map(|(f, name)| match name {
            "Tape" => if phone { tape::portrait_phone(dark) } else { tape::portrait(dark) },
            "Analog" => if phone { analog::portrait_phone(dark) } else { analog::portrait(dark) },
            "Lo-Fi" => if phone { lo_fi::portrait_phone(dark) } else { lo_fi::portrait(dark) },
            "Shimmer" => if phone { shimmer::portrait_phone(dark) } else { shimmer::portrait(dark) },
            "Reverse" => if phone { reverse::portrait_phone(dark) } else { reverse::portrait(dark) },
            "Ice" => if phone { ice::portrait_phone(dark) } else { ice::portrait(dark) },
            "Rhythm" => if phone { rhythm::portrait_phone(dark) } else { rhythm::portrait(dark) },
            "Drum" => if phone { drum::portrait_phone(dark) } else { drum::portrait(dark) },
            "Oil Can" => if phone { oil_can::portrait_phone(dark) } else { oil_can::portrait(dark) },
            "MultiTap" => if phone { multitap::portrait_phone(dark) } else { multitap::portrait(dark) },
            "Spectral" => if phone { spectral::portrait_phone(dark) } else { spectral::portrait(dark) },
            "Filter" => if phone { filter::portrait_phone(dark) } else { filter::portrait(dark) },
            _ => super::kit::stub_portrait(super::kit::DLY, name, f.file, dark, if phone { &super::kit::PHONE_UPRIGHT } else { &super::kit::UPRIGHT }),
        })
        .collect()
}

pub fn faces(dark: bool) -> Vec<Face> {
    vec![
        tape::face(dark),
        digital::face(dark),
        analog::face(dark),
        lo_fi::face(dark),
        shimmer::face(dark),
        reverse::face(dark),
        ice::face(dark),
        rhythm::face(dark),
        drum::face(dark),
        oil_can::face(dark),
        multitap::face(dark),
        spectral::face(dark),
        filter::face(dark),
    ]
}
