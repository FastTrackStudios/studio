//! The MIDI effects': each has its own window and no other, drawn alike.

macro_rules! windows {
    ($($effect:literal),* $(,)?) => {
        &[
            $(
                (concat!($effect, "/pro/face.frame"), include_bytes!(concat!("../../factory/", $effect, "/pro/face.frame")) as &[u8]),
                (concat!($effect, "/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"), include_bytes!(concat!("../../factory/", $effect, "/pro/face.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf")) as &[u8]),
                (concat!($effect, "/pro/face.frame.assets/manifest.json"), include_bytes!(concat!("../../factory/", $effect, "/pro/face.frame.assets/manifest.json")) as &[u8]),
                (concat!($effect, "/pro/face.styx"), include_bytes!(concat!("../../factory/", $effect, "/pro/face.styx")) as &[u8]),
                (concat!($effect, "/pro/phone.frame"), include_bytes!(concat!("../../factory/", $effect, "/pro/phone.frame")) as &[u8]),
                (concat!($effect, "/pro/phone.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"), include_bytes!(concat!("../../factory/", $effect, "/pro/phone.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf")) as &[u8]),
                (concat!($effect, "/pro/phone.frame.assets/manifest.json"), include_bytes!(concat!("../../factory/", $effect, "/pro/phone.frame.assets/manifest.json")) as &[u8]),
                (concat!($effect, "/pro/strip.frame"), include_bytes!(concat!("../../factory/", $effect, "/pro/strip.frame")) as &[u8]),
                (concat!($effect, "/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"), include_bytes!(concat!("../../factory/", $effect, "/pro/strip.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf")) as &[u8]),
                (concat!($effect, "/pro/strip.frame.assets/manifest.json"), include_bytes!(concat!("../../factory/", $effect, "/pro/strip.frame.assets/manifest.json")) as &[u8]),
                (concat!($effect, "/pro/tablet.frame"), include_bytes!(concat!("../../factory/", $effect, "/pro/tablet.frame")) as &[u8]),
                (concat!($effect, "/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf"), include_bytes!(concat!("../../factory/", $effect, "/pro/tablet.frame.assets/f23dc224928ed16f52176960723e3ef6bd9f32f62c4f1499776a8993b0976ee0.ttf")) as &[u8]),
                (concat!($effect, "/pro/tablet.frame.assets/manifest.json"), include_bytes!(concat!("../../factory/", $effect, "/pro/tablet.frame.assets/manifest.json")) as &[u8]),
            )*
        ]
    };
}

pub const FILES: super::Files = windows![
    "arpeggiator",
    "note-chord",
    "note-echo",
    "note-filter",
    "note-length",
    "note-random",
    "note-repeat",
    "note-scale",
    "note-transpose",
    "note-velocity",
];
