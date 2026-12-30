//! The two controls below a mixer's live picture. The face owns the
//! travel, units, parameter mapping and reset value, as in its window.
use super::{Change, Held, Knob, STYLE, Shared};
use dioxus::prelude::*;
use effect_face::Face;

type Pair = [(&'static str, &'static str); 2];

fn pair(face: &Face, held: &Held) -> Option<(&'static str, Pair)> {
    let (light, knobs) = match face.manifest().effect.as_str() {
        "eq" => ("#bcbcbc", [("eq/b1_freq", "Freq"), ("eq/b1_gain", "Gain")]),
        "comp" => ("#ffc928", [("comp/threshold", "Thresh"), ("comp/ratio", "Ratio")]),
        "saturation" => ("#ff4b3e", [("sat/drive", "Drive"), ("sat/mix", "Mix")]),
        "delay" => {
            let time = if face.value("delay/time_sync", held) == Some(1.0) {
                "delay/div_l"
            } else {
                "delay/time_l"
            };
            ("#4aa8ff", [(time, "Time"), ("delay/mix", "Mix")])
        }
        "reverb" => {
            let decay = match face.value("reverb/decay_mode", held) {
                Some(1.0) => "reverb/decay_time",
                Some(2.0) => "reverb/decay_div",
                _ => "reverb/decay",
            };
            ("#a678ff", [(decay, "Decay"), ("reverb/mix", "Mix")])
        }
        _ => return None,
    };
    knobs.iter().all(|(id, _)| face.control(id).is_some()).then_some((light, knobs))
}

#[component]
pub(crate) fn StripKnobs(
    package: Shared,
    held: Held,
    on_change: EventHandler<Vec<Change>>,
    on_hold: Option<EventHandler<bool>>,
) -> Element {
    let holds = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0_usize)));
    let hold = use_callback(move |down: bool| {
        let old = holds.get();
        let now = if down { old + 1 } else { old.saturating_sub(1) };
        holds.set(now);
        if (old == 0) != (now == 0)
            && let Some(on_hold) = on_hold
        {
            on_hold.call(down);
        }
    });
    let Some((light, knobs)) = pair(&package.0.face, &held) else {
        return rsx! {};
    };
    rsx! {
        style { {STYLE} }
        div { class: "strip-knobs", style: "display:flex; flex-wrap:wrap; flex:none; justify-content:space-evenly; background:#101010;",
            for (address,name) in knobs {
                {
                    let face = &package.0.face;
                    let at = face.value(address,&held).and_then(|v|face.along(address,v)).unwrap_or_default();
                    let text = face.text(address,&held).unwrap_or_default();
                    let turn = package.0.clone();
                    let reset = package.0.clone();
                    rsx! {
                        Knob { key:"{address}", id:address, name:name.to_owned(), text, at, size:38.0, light:light.to_owned(), from: if address=="eq/b1_gain"{0.5}else{0.0},
                            on_hold:hold,
                            on_turn: move |along| {
                                if let Some(to) = turn.face.at_travel(address,along)
                                    && let Ok(edits) = turn.face.edit(address,to) {on_change.call(crate::view::changes(edits));}
                            },
                            on_reset: move |()| {
                                if let Ok(edits) = reset.face.reset(address) {on_change.call(crate::view::changes(edits));}
                            }
                        }
                    }
                }
            }
        }
    }
}
