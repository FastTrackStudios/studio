//! The keyboard to play from: [`Keyboard`] draws a [`Surface`] as piano
//! keys, chord pads or a kit's pads, under a row of what they're played
//! with. The same at a phone's width as in a desktop's panel: what doesn't
//! fit a row goes on the next, and the chords show one row's kind at a time.
//!
//! What's played comes out of `onplay` as it's pressed; the computer's keys
//! are the window's to give the surface ([`Surface::key_down`]).

mod bar;
mod hands;
#[cfg(test)]
mod tests;

use dioxus::prelude::*;
use play_surface::chords::{self, Chord, Colour, Row};
use play_surface::keys::{self, BLACK_HEIGHT};
use play_surface::pads::Pad;
use play_surface::{Message, Shown, Surface, typed};
use window_parts::{Button, Choices, Tone};

use bar::{Bar, Turned};
use hands::{Hands, Held};

/// Narrower than this it's a phone's: no letters on the keys, one kind of
/// chord at a time.
const NARROW: f64 = 560.0;
const SHOWN: [(Shown, &str); 4] = [
    (Shown::Auto, "Auto"),
    (Shown::Keys, "Keys"),
    (Shown::Chords, "Chords"),
    (Shown::Pads, "Pads"),
];

/// The track that's played.
#[derive(Debug, Clone, PartialEq)]
pub struct Played {
    pub name: String,
    /// Its input takes the keyboard, and it's heard.
    pub hears: bool,
}

/// `surface` to play from: `song` the chords the song's own chart has. A
/// track that doesn't hear the keyboard is made to by `onlisten`.
#[component]
pub fn Keyboard(
    surface: Signal<Surface>,
    #[props(!optional)] on: Option<Played>,
    song: ReadSignal<Vec<Chord>>,
    onplay: EventHandler<Vec<Message>>,
    onlisten: EventHandler<()>,
    onclose: Option<EventHandler<()>>,
    /// How large it is until its box is measured.
    #[props(default = (820.0, 220.0))]
    room: (f64, f64),
) -> Element {
    let mut room = use_signal(|| room);
    let hands = Hands::new(surface, onplay);
    let narrow = room().0 < NARROW;
    let shows = surface.read().shows();
    rsx! {
        style { {include_str!("keyboard.css")} }
        div {
            class: if narrow { "fts-ps narrow" } else { "fts-ps" },
            "data-keyboard": "",
            onresize: move |event| {
                if let Ok(now) = event.get_content_box_size()
                    && now.width > 0.0
                    && now.height > 0.0
                    && *room.peek() != (now.width, now.height)
                {
                    room.set((now.width, now.height));
                }
            },
            onpointermove: move |event: PointerEvent| {
                let at = event.client_coordinates();
                hands.moved(event.pointer_id(), (at.x, at.y));
            },
            onpointerup: move |event: PointerEvent| hands.done(event.pointer_id()),
            onpointercancel: move |event: PointerEvent| hands.done(event.pointer_id()),
            onpointerleave: move |event: PointerEvent| hands.done(event.pointer_id()),
            Controls { surface, on, narrow, hands, onplay, onlisten, onclose }
            match shows {
                Shown::Chords => rsx! { Chords { surface, song, narrow, hands } },
                Shown::Pads => rsx! { Pads { surface, narrow, hands } },
                Shown::Auto | Shown::Keys => rsx! { Keys { surface, narrow, hands } },
            }
        }
    }
}

/// What it's played with.
#[component]
fn Controls(
    surface: Signal<Surface>,
    #[props(!optional)] on: Option<Played>,
    narrow: bool,
    hands: Hands,
    onplay: EventHandler<Vec<Message>>,
    onlisten: EventHandler<()>,
    #[props(!optional)] onclose: Option<EventHandler<()>>,
) -> Element {
    let mut surface = surface;
    let now = surface.read();
    let shows = now.shows();
    let lit: Vec<usize> = SHOWN.iter().position(|(shown, _)| *shown == now.shown).into_iter().collect();
    let octave = keys::c_name(now.low).unwrap_or_default();
    let (sustain, typing, passes) = (now.sustain, now.typing, now.passes);
    let (banks, bank) = (now.banks(), now.bank);
    let velocity = f64::from(now.velocity) / 127.0;
    let modulation = f64::from(now.modulation) / 127.0;
    let bend = 0.5 + f64::from(now.bend) / f64::from(play_surface::BEND) / 2.0;
    let says = format!("{}", now.velocity);
    drop(now);
    rsx! {
        div { class: "fts-ps-row",
            Choices {
                names: SHOWN.iter().map(|(_, name)| (*name).to_owned()).collect(), lit, mark: "keyboard-shows",
                onpick: move |n: usize| {
                    // What's held of the other ends with it.
                    let ended = surface.write().let_go();
                    onplay.call(ended);
                    surface.write().shown = SHOWN[n].0;
                },
            }
            if shows == Shown::Keys {
                div { class: "fts-ps-step", role: "group", aria_label: "Octave",
                    Button { bar: true, "data-octave": "down", aria_label: "An octave down", onpress: move |()| surface.write().move_octave(-1), "−" }
                    span { "data-octave": "{octave}", ondoubleclick: move |_| surface.write().low = play_surface::LOW, "{octave}" }
                    Button { bar: true, "data-octave": "up", aria_label: "An octave up", onpress: move |()| surface.write().move_octave(1), "+" }
                }
            }
            if shows == Shown::Pads && banks > 1 {
                Choices {
                    names: (1..=banks).map(|n| n.to_string()).collect(), lit: vec![bank], mark: "pad-bank",
                    onpick: move |n| surface.write().show_bank(n),
                }
            }
            Button { bar: true, tone: if sustain { Tone::Main } else { Tone::Plain }, "data-sustain": "{sustain}", aria_pressed: "{sustain}",
                onpress: move |()| {
                    let sent = surface.write().set_sustain(!sustain);
                    onplay.call(sent.into_iter().collect());
                },
                "Sustain"
            }
            Bar { name: "Velocity", says, at: velocity, turns: Turned::Velocity, hands }
            Bar { name: "Mod", at: modulation, turns: Turned::Modulation, hands }
            Bar { name: "Bend", at: bend, turns: Turned::Bend, hands }
            if !narrow {
                Button { bar: true, tone: if typing { Tone::Main } else { Tone::Plain }, "data-typing": "{typing}", aria_pressed: "{typing}",
                    title: "The computer's keys play: A to ' the keys, Z X the octave, C V the velocity, Tab sustain",
                    onpress: move |()| {
                        let ended = surface.write().set_typing(!typing);
                        onplay.call(ended);
                    },
                    "Typing"
                }
                if typing {
                    Button { bar: true, tone: if passes { Tone::Main } else { Tone::Plain }, "data-passes": "{passes}", aria_pressed: "{passes}",
                        title: "The next key does what it does with the keyboard closed",
                        onpress: move |()| surface.write().passes = !passes,
                        "Next key to window"
                    }
                }
            }
            div { class: "fts-ps-on",
                match on {
                    None => rsx! { span { class: "none", "data-keyboard-on": "", "Select a track to play" } },
                    Some(Played { name, hears: true }) => rsx! { span { "data-keyboard-on": "{name}", "{name}" } },
                    Some(Played { name, hears: false }) => rsx! {
                        Button { bar: true, tone: Tone::Main, "data-keyboard-listen": "{name}",
                            title: "Arms the track, its input this keyboard, monitored",
                            onpress: move |()| onlisten.call(()),
                            "Play {name}"
                        }
                    },
                }
                if let Some(onclose) = onclose {
                    window_parts::Close { bar: true, title: "Close the keyboard", onpress: move |()| onclose.call(()) }
                }
            }
        }
    }
}

/// The piano's keys, and over them where they are on a whole one.
#[component]
fn Keys(surface: Signal<Surface>, narrow: bool, hands: Hands) -> Element {
    let mut surface = surface;
    let mut size = use_signal(|| (0.0, 0.0));
    let (width, height) = size();
    let whites = keys::whites_in(width);
    let now = surface.read();
    let (low, typing) = (now.low, now.typing && !narrow);
    let (left, across) = keys::overview(low, whites);
    let keys = keys::keys(low, whites).into_iter().map(|key| {
        let letter = typing.then(|| typed::letter(key.note.saturating_sub(low))).flatten();
        (key, now.sounds(key.note), letter)
    });
    let keys: Vec<_> = keys.collect();
    drop(now);
    rsx! {
        div { class: "fts-ps-overview", "data-keyboard-overview": "{low}", "data-pointer-capture": "", role: "slider", aria_label: "Which octaves",
            aria_valuemin: 0, aria_valuemax: 108, aria_valuenow: "{low}",
            onpointerdown: move |event: PointerEvent| {
                let (at, on) = (event.element_coordinates(), event.client_coordinates());
                hands.hold(event.pointer_id(), Held::Overview { left: on.x - at.x, width: size.peek().0, whites }, (on.x, on.y));
            },
            ondoubleclick: move |_| surface.write().low = play_surface::LOW,
            div { style: "left:{left * 100.0}%; width:{across * 100.0}%;" }
        }
        div { class: "fts-ps-keys", "data-keys": "{low}", "data-pointer-capture": "",
            onresize: move |event| {
                if let Ok(now) = event.get_content_box_size()
                    && *size.peek() != (now.width, now.height)
                {
                    size.set((now.width, now.height));
                }
            },
            onpointerdown: move |event: PointerEvent| {
                event.prevent_default();
                let (at, on) = (event.element_coordinates(), event.client_coordinates());
                let held = Held::Keys { origin: (on.x - at.x, on.y - at.y), size: (width, height), whites };
                hands.hold(event.pointer_id(), held, (on.x, on.y));
            },
            for (key, down, letter) in keys {
                div {
                    key: "{key.note}",
                    class: if key.black { "black" } else { "white" },
                    class: if down { "down" },
                    "data-key": "{key.note}", "data-down": "{down}",
                    style: if key.black {
                        format!("left:{}%; width:{}%; height:{}%;", key.left * 100.0, key.width * 100.0, BLACK_HEIGHT * 100.0)
                    } else {
                        format!("left:{}%; width:{}%;", key.left * 100.0, key.width * 100.0)
                    },
                    if let Some(letter) = letter { b { "{letter}" } }
                    if let Some(name) = keys::c_name(key.note) { span { "{name}" } }
                }
            }
        }
    }
}

/// The song's chords, then a fifth, a minor and a major on every note.
#[component]
fn Chords(surface: Signal<Surface>, song: ReadSignal<Vec<Chord>>, narrow: bool, hands: Hands) -> Element {
    let mut surface = surface;
    let mut row = use_signal(Row::default);
    let added = surface.read().added;
    let rows: Vec<Row> = if narrow { vec![row()] } else { Row::ALL.to_vec() };
    let pads: Vec<Chord> = rows
        .iter()
        .flat_map(|row| (0..12).map(|root| chords::pad(*row, root, added)))
        .collect();
    let lit: Vec<usize> = Row::ALL.iter().position(|one| *one == row()).into_iter().collect();
    let mut on: Vec<usize> = added.seventh.then_some(0).into_iter().collect();
    on.extend(
        added
            .colour
            .and_then(|colour| Colour::ALL.iter().position(|one| *one == colour))
            .map(|n| n + 1),
    );
    rsx! {
        div { class: "fts-ps-row",
            if narrow {
                Choices {
                    names: Row::ALL.iter().map(|row| row.name().to_owned()).collect(), lit, mark: "chord-row",
                    onpick: move |n: usize| row.set(Row::ALL[n]),
                }
            }
            Choices {
                names: std::iter::once("7th").chain(Colour::ALL.map(Colour::name)).map(str::to_owned).collect(), lit: on, mark: "chord-added",
                onpick: move |n: usize| {
                    let added = &mut surface.write().added;
                    match n.checked_sub(1) {
                        None => added.seventh = !added.seventh,
                        Some(n) => added.toggle(Colour::ALL[n]),
                    }
                },
            }
        }
        if !song.read().is_empty() {
            div { class: "fts-ps-song", "data-song-chords": "",
                for (n, chord) in song.read().iter().cloned().enumerate() { ChordPad { key: "{n}", chord, surface, hands } }
            }
        }
        div { class: "fts-ps-chords", "data-chords": "",
            for (n, chord) in pads.into_iter().enumerate() { ChordPad { key: "{n}", chord, surface, hands } }
        }
    }
}

#[component]
fn ChordPad(chord: Chord, surface: Signal<Surface>, hands: Hands) -> Element {
    let down = surface.read().plays(&chord.notes);
    let name = chord.name.clone();
    rsx! {
        div { class: "fts-ps-pad", class: if down { "down" }, "data-chord": "{name}", "data-down": "{down}", "data-pointer-capture": "", role: "button",
            onpointerdown: move |event: PointerEvent| {
                event.prevent_default();
                hands.press(event.pointer_id(), &chord);
            },
            span { "{name}" }
        }
    }
}

/// The kit's pads: the first at the bottom left.
#[component]
fn Pads(surface: Signal<Surface>, narrow: bool, hands: Hands) -> Element {
    let now = surface.read();
    let typing = now.typing && !narrow;
    let pads: Vec<(usize, Pad)> = now.bank_pads().iter().cloned().enumerate().collect();
    drop(now);
    // Two rows of eight where it's wide and low, else four of four.
    let across = if narrow { 4 } else { 8 };
    let rows: Vec<Vec<(usize, Pad)>> = pads.chunks(across).rev().map(<[_]>::to_vec).collect();
    rsx! {
        div { class: "fts-ps-pads", "data-pads": "", style: "grid-template-columns:repeat({across},minmax(0,1fr));",
            for (at, pad) in rows.into_iter().flatten() {
                DrumPad { key: "{at}-{pad.name}", column: at % across + 1, letter: typing.then(|| typed::pad_letter(at)).flatten(), pad, surface, hands }
            }
        }
    }
}

#[component]
fn DrumPad(pad: Pad, column: usize, #[props(!optional)] letter: Option<String>, surface: Signal<Surface>, hands: Hands) -> Element {
    let down = surface.read().sounds(pad.note);
    let [r, g, b] = pad.colour.unwrap_or([0x8a, 0x8f, 0x98]);
    let (name, note) = (pad.name.clone(), pad.note);
    rsx! {
        div { class: "fts-ps-pad drum", class: if down { "down" }, "data-pad": "{name}", "data-pad-note": "{note}", "data-down": "{down}", "data-pointer-capture": "", role: "button",
            style: "--pad:rgb({r},{g},{b}); grid-column:{column};",
            onpointerdown: move |event: PointerEvent| {
                event.prevent_default();
                hands.strike(event.pointer_id(), &pad);
            },
            span { "{name}" }
            if let Some(letter) = letter { b { "{letter}" } }
        }
    }
}
