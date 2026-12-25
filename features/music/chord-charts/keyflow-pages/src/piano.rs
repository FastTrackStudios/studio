//! The piano in the note input's keys: a key enters its note where the
//! input is, slid along to other octaves.

use dioxus::prelude::*;

use crate::state::Keyflow;
use crate::touch_bar::SIDE;

/// The lowest key and the octaves over it: a cello's C to a soprano's.
const LOWEST: i32 = 36;
const OCTAVES: i32 = 5;
const WHITE: f64 = 46.0;
const TALL: f64 = 128.0;
const LOW: f64 = 96.0;
const BLACK: f64 = 32.0;
/// The white keys of an octave, in semitones, and the black ones with the
/// white they stand after.
const WHITES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
const BLACKS: [(i32, i32); 5] = [(1, 0), (3, 1), (6, 3), (8, 4), (10, 5)];

/// How far across the key `midi`'s octave starts.
fn octave_at(midi: i32) -> f64 {
    f64::from((midi - LOWEST).div_euclid(12).clamp(0, OCTAVES - 1)) * 7.0 * WHITE
}

/// The piano, in the place of `rows` rows of keys; none: under them.
#[component]
pub fn Piano(#[props(default)] rows: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let joins = (keyflow.touch)().joins;
    // The last key pressed, lit: where the hand is.
    let mut last = use_signal(|| None::<i32>);
    let mut press = move |midi: i32| {
        last.set(Some(midi));
        let why = keyflow.keys().play_key(midi, joins).err();
        let mut said = keyflow.said;
        said.set(why);
    };
    let ground = move |midi: i32, black: bool| match (last() == Some(midi), black) {
        (true, true) => crate::parts::ACCENT,
        (true, false) => "#c9b8ff",
        (false, true) => "#26262b",
        (false, false) => "#f4f4f6",
    };
    // On its side a phone is low: shorter keys, and the staff still in sight.
    let tall = match rows {
        _ if keyflow.sideways() => LOW,
        0.0 => TALL,
        rows => rows * SIDE,
    };
    rsx! {
        div {
            "data-touch-bar": "piano",
            style: "flex:none; height:{tall}px; overflow-x:auto; overflow-y:hidden; touch-action:pan-x; -webkit-user-select:none; user-select:none; background:#17181b;",
            onmounted: move |event: MountedEvent| {
                // Opened where the music is.
                let at = octave_at(keyflow.page.peek().input.pitch.midi());
                spawn(async move {
                    let _ = event.scroll(dioxus::html::geometry::PixelsVector2D::new(at, 0.0), ScrollBehavior::Instant).await;
                });
            },
            div { style: "position:relative; width:{f64::from(OCTAVES * 7) * WHITE}px; height:{tall}px;",
                for (n, midi) in (0..OCTAVES).flat_map(|octave| WHITES.map(|key| LOWEST + octave * 12 + key)).enumerate() {
                    div {
                        key: "{midi}",
                        "data-key": "{midi}",
                        class: "kf-touch",
                        role: "button",
                        "aria-label": "{named(midi)}",
                        style: "position:absolute; box-sizing:border-box; left:{n as f64 * WHITE}px; top:0; width:{WHITE - 2.0}px; height:{tall - 4.0}px; border-radius:0 0 7px 7px; display:flex; align-items:flex-end; justify-content:center; padding-bottom:6px; font-size:12px; font-weight:600; color:#6b6b74; background:{ground(midi, false)};",
                        onclick: move |_| press(midi),
                        if midi % 12 == 0 {
                            "{named(midi)}"
                        }
                    }
                }
                for (midi, after) in (0..OCTAVES).flat_map(|octave| BLACKS.map(|(key, after)| (LOWEST + octave * 12 + key, octave * 7 + after))) {
                    div {
                        key: "{midi}",
                        "data-key": "{midi}",
                        class: "kf-touch",
                        role: "button",
                        "aria-label": "{named(midi)}",
                        style: "position:absolute; left:{f64::from(after + 1) * WHITE - BLACK / 2.0 - 1.0}px; top:0; width:{BLACK}px; height:{tall - 52.0}px; border-radius:0 0 6px 6px; background:{ground(midi, true)};",
                        onclick: move |_| press(midi),
                    }
                }
            }
        }
    }
}

/// A key's name (`C4`, `F♯4`).
pub(crate) fn named(midi: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
    format!("{}{}", NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_are_a_piano_s_and_it_opens_at_the_octave() {
        assert_eq!([named(60), named(66), named(36)], ["C4", "F♯4", "C2"].map(str::to_owned));
        assert!((octave_at(71) - 14.0 * WHITE).abs() < 0.01, "B4's octave starts at C4, two up");
        assert!((octave_at(20)).abs() < 0.01);
    }
}
