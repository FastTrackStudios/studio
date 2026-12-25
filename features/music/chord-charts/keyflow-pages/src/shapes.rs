//! A chord key held: its shapes (7, maj7, sus4…), a sign on its root and a
//! bass, over the finger. Slid to one and lifted, or lifted and one
//! pressed. On the chord in hand the shape changes it, on another key that
//! chord is entered with it.

use app_frame::look::RIM;
use chart::{ChartAction, ChartViewAction as V, ChordShape};
use dioxus::prelude::*;
use keyflow_lang::edit::{Names, chords};
use notation_view::gesture::Selected;

use crate::chord_pad::{in_key, root_of};
use crate::degree_tints::{BREATH, PRESSED};
use crate::state::Keyflow;
use crate::theory;
use crate::touch_bar::GROUND;
use crate::touch_edit::signed;

/// What one of the keys over a held one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Shape(ChordShape),
    Flat,
    Sharp,
    Bass,
}

/// The shapes open: whose, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shaping {
    pub degree: u8,
    /// Its key: left, top, and how wide and high.
    pub key: [i32; 4],
    pub over: Option<usize>,
    /// The finger has been off the key.
    pub slid: bool,
    /// Let go on the key: one is pressed now.
    pub waits: bool,
    /// From the desktop's palette: written on the beat selected.
    pub desk: bool,
}

/// What a held key tells: the finger or pointer, in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slide {
    Open([i32; 4]),
    To(f64, f64),
    Lift(f64, f64),
    Lost,
}

pub const ACROSS: usize = 5;
const ROWS: usize = 3;
const HIGH: f64 = 52.0;
const GAP: f64 = 8.0;

/// The keys as they stand, row by row from the top, for a chord of quality
/// `own` in column `column`: what suits it is right over the finger.
#[must_use]
pub fn picks(own: &str, degree: u8, column: usize) -> [Pick; ACROSS * ROWS] {
    use ChordShape as S;
    let minor = own == "m";
    let either = |a: S, b: S| Pick::Shape(if minor { a } else { b });
    let turned = either(S::Major, S::Minor);
    let (best, second) = match own {
        "m" => (S::MinorSeventh, S::Seventh),
        "dim" => (S::HalfDiminished, S::MinorSeventh),
        _ if degree == 5 => (S::Seventh, S::MajorSeventh),
        _ => (S::MajorSeventh, S::Seventh),
    };
    let third = match own {
        "m" => S::MajorSeventh,
        "dim" => S::Seventh,
        _ => S::MinorSeventh,
    };
    let near = [
        Pick::Shape(second),
        turned,
        Pick::Shape(S::Sus4),
        either(S::MinorAddNine, S::AddNine),
    ];
    let mut near = near.into_iter();
    let column = column.min(ACROSS - 1);
    let last: [Pick; ACROSS] = std::array::from_fn(|at| {
        if at == column {
            Pick::Shape(best)
        } else {
            near.next().unwrap_or(turned)
        }
    });
    let dim = if own == "dim" { S::MajorSeventh } else { S::Diminished };
    let [a, b, c, d, e] = last;
    [
        Pick::Flat,
        Pick::Sharp,
        Pick::Bass,
        Pick::Shape(S::Augmented),
        Pick::Shape(dim),
        Pick::Shape(third),
        either(S::MinorNinth, S::Ninth),
        either(S::MinorSixth, S::Sixth),
        Pick::Shape(S::Sus2),
        Pick::Shape(if own == "dim" { S::Major } else { S::HalfDiminished }),
        a,
        b,
        c,
        d,
        e,
    ]
}

/// Where they are, in a window `across` wide: left, top, one's width.
#[must_use]
pub fn placed(key: [i32; 4], across: f64) -> (f64, f64, f64) {
    let [x, y, wide, high] = key.map(f64::from);
    let one = ((across - 2.0 * GAP) / ACROSS as f64).min(76.0);
    let all = one * ACROSS as f64;
    let left = (x + wide / 2.0 - all / 2.0).clamp(GAP, (across - all - GAP).max(GAP));
    let top = y - HIGH * ROWS as f64 - GAP;
    (left, if top >= 0.0 { top } else { y + high + GAP }, one)
}

/// The column over the middle of `key`.
#[must_use]
pub fn column(key: [i32; 4], across: f64) -> usize {
    let (left, _, one) = placed(key, across);
    let middle = f64::from(key[0]) + f64::from(key[2]) / 2.0;
    (((middle - left) / one).max(0.0) as usize).min(ACROSS - 1)
}

/// The one at a point; none: outside them.
#[must_use]
pub fn under(key: [i32; 4], across: f64, (x, y): (f64, f64)) -> Option<usize> {
    let (left, top, one) = placed(key, across);
    let (column, row) = ((x - left) / one, (y - top) / HIGH);
    let inside = (0.0..ACROSS as f64).contains(&column) && (0.0..ROWS as f64).contains(&row);
    inside.then(|| row as usize * ACROSS + column as usize)
}

/// What letting go does with the shapes open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Let {
    Pick(usize),
    /// Still on the key: they stay, to be pressed.
    Stay,
    Close,
}

#[must_use]
pub fn let_go(shaping: Shaping, across: f64, at: (f64, f64)) -> Let {
    match under(shaping.key, across, at) {
        Some(n) => Let::Pick(n),
        None if shaping.slid => Let::Close,
        None => Let::Stay,
    }
}

/// Whether `at` is on the held key.
fn on_key([x, y, wide, high]: [i32; 4], at: (f64, f64)) -> bool {
    (f64::from(x)..=f64::from(x + wide)).contains(&at.0) && (f64::from(y)..=f64::from(y + high)).contains(&at.1)
}

/// What a pick's key says, for the key's own chord `name` (`Am`, `6m`) on
/// `degree`.
#[must_use]
pub fn says(pick: Pick, name: &str, degree: u8, names: Names) -> String {
    let Some((_, root, own, _)) = chords::parts(name) else {
        return String::new();
    };
    let shape = |quality: &str, sign: &str| {
        let minor = (quality.starts_with('m') && !quality.starts_with("maj")) || quality.starts_with("dim");
        let short = |quality: &str| match quality {
            "dim" => "°".to_owned(),
            "m7b5" => "ø".to_owned(),
            "aug" => "+".to_owned(),
            other => other.to_owned(),
        };
        match names {
            Names::Letters => {
                let root = theory::shown(root);
                // A chart in numbers says its sign first: ♭5.
                let (before, after) = if root.contains(|c: char| c.is_ascii_digit()) {
                    (sign, "")
                } else {
                    ("", sign)
                };
                format!("{before}{root}{after}{}", short(quality))
            }
            Names::Numbers => format!("{sign}{degree}{}", short(quality)),
            Names::Roman => {
                const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
                let numeral = ROMAN[usize::from(degree.clamp(1, 7)) - 1];
                let numeral = if minor { numeral.to_lowercase() } else { numeral.to_owned() };
                let rest = if minor && quality != "m7b5" {
                    quality.trim_start_matches('m')
                } else {
                    quality
                };
                format!("{sign}{numeral}{}", short(rest))
            }
        }
    };
    match pick {
        Pick::Shape(to) => shape(to.quality(), ""),
        Pick::Flat => shape(own, "♭"),
        Pick::Sharp => shape(own, "♯"),
        Pick::Bass => "/".to_owned(),
    }
}

/// A number with a figure after it (`5` and `7`), to be told apart: what
/// stands on the line, and what is raised.
fn raised(says: &str) -> (&str, &str) {
    let mut figures = says.match_indices(|c: char| c.is_ascii_digit());
    match (figures.next(), figures.next()) {
        (Some((one, _)), Some((two, _))) if two == one + 1 => says.split_at(two),
        _ => (says, ""),
    }
}

impl Keyflow {
    /// The key's own chord on `degree` where the editing is, as the chart
    /// writes it.
    pub(crate) fn own_chord(&self, degree: u8) -> String {
        let page = self.page.read();
        let bar = match page.input.by_degree {
            Some(_) => page.input.cursor.bar as u32 + 1,
            None => page.selected.bar().unwrap_or(1),
        };
        in_key(&self.last_page.read(), bar)[usize::from(degree.clamp(1, 7)) - 1].0.clone()
    }

    /// Whether the chord in hand is on `degree`, whatever its shape.
    pub(crate) fn hand_is_on(&self, degree: u8) -> bool {
        let hand = self.page.read().hand.clone();
        hand.is_some_and(|hand| root_of(&hand) == root_of(&self.own_chord(degree)))
    }

    /// A chord's key held on `degree`: opened, slid along, let go.
    pub(crate) fn slides(mut self, degree: u8, slide: Slide, desk: bool) {
        let across = self.viewport.peek().map_or(375.0, |(across, _)| across);
        let open = self.touch.peek().shaping;
        let now = match (slide, open) {
            (Slide::Open(key), _) => Some(Shaping {
                degree,
                key,
                over: None,
                slid: false,
                waits: false,
                desk,
            }),
            (Slide::To(x, y), Some(shaping)) if !shaping.waits => Some(Shaping {
                over: under(shaping.key, across, (x, y)),
                slid: shaping.slid || !on_key(shaping.key, (x, y)),
                ..shaping
            }),
            (Slide::Lift(x, y), Some(shaping)) if !shaping.waits => match let_go(shaping, across, (x, y)) {
                Let::Pick(n) => {
                    self.pick_shape(shaping, n);
                    None
                }
                Let::Stay => Some(Shaping { waits: true, ..shaping }),
                Let::Close => None,
            },
            (Slide::Lost, _) => None,
            (_, open) => open,
        };
        if now != open {
            self.touch.write().shaping = now;
        }
    }

    fn picks_of(&self, shaping: Shaping) -> [Pick; ACROSS * ROWS] {
        let across = self.viewport.peek().map_or(375.0, |(across, _)| across);
        let name = self.own_chord(shaping.degree);
        let own = chords::parts(&name).map(|(_, _, own, _)| own.to_owned()).unwrap_or_default();
        picks(&own, shaping.degree, column(shaping.key, across))
    }

    fn pick_shape(mut self, shaping: Shaping, n: usize) {
        self.touch.write().shaping = None;
        let Some(pick) = self.picks_of(shaping).get(n).copied() else {
            return;
        };
        let degree = shaping.degree;
        let own = self.own_chord(degree);
        // The chord made of the key's own, or of the one in hand.
        let made = |from: &str| match pick {
            Pick::Shape(to) => chords::with_quality(from, to.quality()),
            Pick::Flat => signed(from, 'b', false),
            Pick::Sharp => signed(from, '#', false),
            Pick::Bass => Some(from.to_owned()),
        };
        if shaping.desk {
            let at = match self.page.peek().selected {
                Selected::Beat { bar, beat } => Some((bar, beat)),
                other => other.bar().map(|bar| (bar, 1)),
            };
            if let (Some((bar, beat)), Some(chord)) = (at, made(&own)) {
                let _ = self.chart_done(vec![ChartAction::SetChord { bar, beat, chord }]);
                if pick == Pick::Bass {
                    self.touch_does(V::TypeChord);
                }
            }
            return;
        }
        if self.hand_is_on(degree) {
            if pick != Pick::Bass {
                let hand = self.page.peek().hand.clone();
                self.set_hand(hand.as_deref().and_then(made));
            }
        } else {
            let sign = match pick {
                Pick::Flat => -1,
                Pick::Sharp => 1,
                Pick::Shape(_) | Pick::Bass => 0,
            };
            let shape = match pick {
                Pick::Shape(shape) => Some(shape),
                Pick::Flat | Pick::Sharp | Pick::Bass => None,
            };
            self.enter_shaped(V::EnterShape { degree, shape, sign });
        }
        self.touch.with_mut(|touch| (touch.bass, touch.under) = (pick == Pick::Bass, false));
    }
}

/// The mark of a key that can be held: its corner.
#[component]
pub(crate) fn HoldMark() -> Element {
    rsx! {
        svg { width: "7", height: "7", view_box: "0 0 7 7", style: "position:absolute; right:4px; top:4px; width:7px; height:7px; opacity:0.7; pointer-events:none;",
            path { d: "M0 0H7V7Z", fill: "currentColor" }
        }
    }
}

/// The shapes over the key held.
#[component]
pub fn ShapeKeys() -> Element {
    let keyflow: Keyflow = use_context();
    let Some(shaping) = (keyflow.touch)().shaping else {
        return rsx! {};
    };
    let across = (keyflow.viewport)().map_or(375.0, |(across, _)| across);
    let Some(tint) = crate::degree_tints::of(shaping.degree) else {
        return rsx! {};
    };
    let (left, top, one) = placed(shaping.key, across);
    let name = keyflow.own_chord(shaping.degree);
    // The desktop's palette says its chords as the chart does.
    let names = if shaping.desk {
        Names::Letters
    } else {
        (keyflow.touch)().lengths.names
    };
    let cells: Vec<(usize, String, String)> = keyflow
        .picks_of(shaping)
        .into_iter()
        .map(|pick| says(pick, &name, shaping.degree, names))
        .enumerate()
        .map(|(n, says)| {
            let over = shaping.over == Some(n);
            let (ground, ink) = (
                tint.ground(if over { PRESSED * 2 } else { BREATH }),
                if over { "#ffffff" } else { tint.ink },
            );
            let size = if says.chars().count() > 5 { 15 } else { 18 };
            (n, says, format!("background:{ground}; color:{ink}; font-size:{size}px;"))
        })
        .collect();
    let degree = shaping.degree;
    let desk = shaping.desk;
    rsx! {
        div {
            "data-shapes": "{degree}",
            style: "position:absolute; inset:0; z-index:49; touch-action:none; -webkit-user-select:none; user-select:none; -webkit-touch-callout:none;",
            // A mouse's button is held over this; a finger's events are its key's.
            onpointermove: move |event| {
                let at = event.client_coordinates();
                keyflow.slides(degree, Slide::To(at.x, at.y), desk);
            },
            onpointerup: move |event| {
                let at = event.client_coordinates();
                keyflow.slides(degree, Slide::Lift(at.x, at.y), desk);
            },
            // Pressed outside them: away, nothing entered.
            onpointerdown: move |event| {
                let at = event.client_coordinates();
                if shaping.waits && under(shaping.key, across, (at.x, at.y)).is_none() {
                    keyflow.slides(degree, Slide::Lost, desk);
                }
            },
            oncontextmenu: move |event| event.prevent_default(),
            div {
                role: "menu",
                "aria-label": "{theory::shown(&name)}",
                style: "position:absolute; left:{left - 1.0}px; top:{top - 1.0}px; width:{one * ACROSS as f64}px; display:flex; flex-wrap:wrap; border:1px solid {RIM}; border-radius:12px; overflow:hidden; background:{GROUND}; box-shadow:0 12px 32px rgba(0,0,0,0.55);",
                for (n, says, look) in cells {
                    div {
                        key: "{n}",
                        "data-shape": "{says}",
                        "data-over": "{shaping.over == Some(n)}",
                        role: "menuitem",
                        style: "box-sizing:border-box; width:{one}px; height:{HIGH}px; display:flex; align-items:center; justify-content:center; border-right:1px solid rgba(255,255,255,0.09); border-bottom:1px solid rgba(255,255,255,0.09); {look} font-weight:600; white-space:nowrap; cursor:pointer;",
                        onclick: move |_| {
                            if shaping.waits {
                                keyflow.pick_shape(shaping, n);
                            }
                        },
                        "aria-label": "{says}",
                        "{raised(&says).0}"
                        if !raised(&says).1.is_empty() {
                            span { style: "font-size:0.72em; margin:0 0 0.6em 1px;", "{raised(&says).1}" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [i32; 4] = [224, 500, 56, 56];
    const HELD: Shaping = Shaping {
        degree: 5,
        key: KEY,
        over: None,
        slid: false,
        waits: false,
        desk: false,
    };

    #[test]
    fn what_suits_a_chord_is_right_over_the_finger() {
        for degree in 1..=7_i32 {
            let key = [(degree - 1) * 56, 500, 56, 56];
            let own = ["", "m", "m", "", "", "m", "dim"][degree as usize - 1];
            let at = under(key, 393.0, (f64::from(key[0]) + 28.0, 480.0)).expect("just over the key");
            let shape = picks(own, degree as u8, column(key, 393.0))[at];
            let suits = [
                ChordShape::MajorSeventh,
                ChordShape::MinorSeventh,
                ChordShape::MinorSeventh,
                ChordShape::MajorSeventh,
                ChordShape::Seventh,
                ChordShape::MinorSeventh,
                ChordShape::HalfDiminished,
            ][degree as usize - 1];
            assert_eq!(shape, Pick::Shape(suits), "degree {degree}");
        }
    }

    #[test]
    fn every_pick_is_there_once() {
        for own in ["", "m", "dim"] {
            for column in 0..ACROSS {
                let all = picks(own, 1, column);
                for (n, pick) in all.iter().enumerate() {
                    assert!(!all[..n].contains(pick), "{own:?} {column}: {pick:?} twice");
                }
            }
        }
    }

    #[test]
    fn let_go_on_the_key_they_stay_outside_they_go_on_one_it_is_it() {
        assert_eq!(let_go(HELD, 393.0, (250.0, 520.0)), Let::Stay);
        let slid = Shaping { slid: true, ..HELD };
        assert_eq!(let_go(slid, 393.0, (250.0, 520.0)), Let::Close, "back on the key: nothing");
        assert_eq!(let_go(slid, 393.0, (20.0, 40.0)), Let::Close);
        assert!(matches!(let_go(slid, 393.0, (250.0, 480.0)), Let::Pick(n) if n >= 10));
    }

    #[test]
    fn they_stay_in_the_window_and_are_a_finger_wide() {
        for across in [375.0, 393.0, 667.0, 852.0, 1180.0] {
            for x in [0, 160, across as i32 - 53] {
                let (left, top, one) = placed([x, 480, 53, 56], across);
                assert!(
                    left >= 0.0 && left + one * 5.0 <= across && one >= 44.0 && top >= 0.0,
                    "{across} {x}"
                );
            }
        }
    }

    #[test]
    fn a_shape_is_called_as_the_degrees_are() {
        let seventh = Pick::Shape(ChordShape::MinorSeventh);
        assert_eq!(says(seventh, "Dm", 2, Names::Letters), "Dm7");
        assert_eq!(says(seventh, "Dm", 2, Names::Numbers), "2m7");
        assert_eq!(says(seventh, "Dm", 2, Names::Roman), "ii7");
        assert_eq!(says(Pick::Shape(ChordShape::MajorSeventh), "F", 4, Names::Roman), "IVmaj7");
        assert_eq!(says(Pick::Shape(ChordShape::HalfDiminished), "Bdim", 7, Names::Roman), "viiø");
        assert_eq!(says(Pick::Flat, "Am", 6, Names::Letters), "A♭m");
        assert_eq!(says(Pick::Flat, "Am", 6, Names::Numbers), "♭6m");
        assert_eq!(says(Pick::Flat, "6m", 6, Names::Letters), "♭6m", "a chart in numbers");
        assert_eq!(raised("57"), ("5", "7"), "not fifty-seven");
        assert_eq!(["5maj7", "2m7", "G7", "♭5"].map(|says| raised(says).1), [""; 4]);
    }
}
