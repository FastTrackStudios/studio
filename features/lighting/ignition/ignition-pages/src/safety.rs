//! The way out, from any page: black out, and panic (every effect stopped,
//! every master up, the show back or the stage lit). A tap on the strip's
//! BLACK OUT opens it; each key is held, so nothing brushing it fires.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, Change, Crossfade, Focus, Hold, Master};
use launcher_model::console::HOLD_MS;
use launcher_model::desk::{DeskPress, PhoneDesk};
use launcher_view::{I, Icon, use_busk};

use crate::parts::Guarded;
use crate::picture::is_hold;

/// How bright the stage is lit with no show to go back to.
const LIT: f32 = 0.75;

/// What panic asks: the desk's columns given back, then the busk's presses.
/// `show`: a show is loaded to go back to; `look`: what's lit without one.
#[must_use]
pub fn panic(busk: &Busk, show: bool, look: Option<String>) -> Vec<BuskPress> {
    let mut out = vec![BuskPress::ClearPending];
    if busk.build.is_some() {
        out.push(BuskPress::BuildEnd);
    }
    out.extend([
        BuskPress::Fill(None),
        BuskPress::Master(Master::Intensity, 1.0),
        BuskPress::Master(Master::FxSize, 1.0),
        BuskPress::Master(Master::FxSpeed, 1.0),
        BuskPress::Crossfade(Crossfade::Snap),
    ]);
    if show {
        out.push(BuskPress::BackToSong);
        return out;
    }
    // The same press lets a hold go.
    out.extend(busk.hold.map(BuskPress::Hold));
    out.push(BuskPress::Land(vec![
        Change::Look(look),
        Change::Focus(Focus::All.at()),
        Change::Energy(LIT),
    ]));
    out
}

/// The look panic lights: the one playing, else the desk's plain one.
fn lit_look(busk: &Busk, desk: &PhoneDesk) -> Option<String> {
    let plain = || {
        desk.look_named("Default")
            .or_else(|| desk.looks.iter().find(|look| !is_hold(&look.name)))
            .map(|look| look.name.clone())
    };
    busk.look.clone().filter(|name| !is_hold(name)).or_else(plain)
}

/// The sheet, over the page.
#[component]
pub fn Safety(
    show: bool,
    desk: ReadSignal<PhoneDesk>,
    send: Callback<BuskPress>,
    press: Callback<DeskPress>,
    on_show: Callback<()>,
    on_close: EventHandler<()>,
) -> Element {
    let busk = use_busk();
    let black = use_memo(move || busk.read().hold == Some(Hold::BlackOut));
    let fire = use_callback(move |()| {
        let presses = panic(&busk.peek(), show, lit_look(&busk.peek(), &desk.peek()));
        press.call(DeskPress::ReleaseAll);
        for one in presses {
            send.call(one);
        }
        if show {
            on_show.call(());
        }
        on_close.call(());
    });
    rsx! {
        div { class: "gn-safety", "data-safety": "",
            Guarded { class: if black() { "gn-safe black on" } else { "gn-safe black" }, ms: HOLD_MS, title: "Hold to black out", "data-safety-press": "black", "data-on": "{black()}",
                on_fire: move |()| { send.call(BuskPress::Hold(Hold::BlackOut)); on_close.call(()); },
                Icon { name: I::Moon, size: 34 }
                b { if black() { "Lights back" } else { "Black out" } }
                i { "Hold" }
            }
            Guarded { class: "gn-safe panic", ms: HOLD_MS, title: "Hold to panic", "data-safety-press": "panic", on_fire: fire,
                Icon { name: I::Bulb, size: 34 }
                b { "Panic" }
                i { if show { "Hold · back to the show" } else { "Hold · everyone lit" } }
            }
            button { class: "gn-key gn-safe-close", "data-safety-press": "close", onclick: move |_| on_close.call(()), "Close" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_leaves_the_stage_lit_and_nothing_held_or_waiting() {
        let mut busk = Busk::default();
        busk.press(BuskPress::Master(Master::Intensity, 0.0));
        busk.press(BuskPress::Hold(Hold::BlackOut));
        busk.pending.energy = Some(0.1);
        for press in panic(&busk.clone(), false, None) {
            busk.press(press);
        }
        assert_eq!((busk.hold, busk.pending.count()), (None, 0));
        assert!((busk.masters.intensity - 1.0).abs() < 1e-6 && (busk.energy - LIT).abs() < 1e-6);
        assert_eq!(Focus::nearest(busk.focus), Focus::All);
    }

    #[test]
    fn panic_with_a_show_goes_back_to_it() {
        let mut busk = Busk::default();
        busk.press(BuskPress::Hold(Hold::BlackOut));
        for press in panic(&busk.clone(), true, None) {
            busk.press(press);
        }
        assert_eq!(busk.hold, None);
        assert_eq!(panic(&busk, true, None).last(), Some(&BuskPress::BackToSong));
    }
}
