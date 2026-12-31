//! One overview for touch and mouse. Its horizontal coordinates map onto
//! the entire bank, including the strips outside the camera.
use dioxus::prelude::*;
use mixer_canvas::{Aim, Meters, Shown};

#[derive(Clone, Copy, PartialEq)]
pub struct MasterSwitch {
    pub shown: Signal<bool>,
    pub toggle: Callback<()>,
}

#[derive(Clone, Copy)]
pub(super) struct Bank {
    pub overflow: Signal<bool>,
    pub button: f64,
    pub height: f64,
    pub ground: [u8; 4],
}

#[cfg(target_arch = "wasm32")]
const MASTER_KEY: &str = "fts.mixer.master";
#[cfg(target_arch = "wasm32")]
fn mixer_storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

fn remembered() -> bool {
    #[cfg(target_arch = "wasm32")]
    return mixer_storage()
        .and_then(|store| store.get_item(MASTER_KEY).ok()?)
        .and_then(|s| s.parse().ok())
        .unwrap_or(true);
    #[cfg(not(target_arch = "wasm32"))]
    true
}

/// Share the same switch with a menu outside the bank.
pub fn use_master_switch() -> MasterSwitch {
    let mut local = use_signal(remembered);
    let toggle = use_callback(move |()| {
        local.toggle();
        #[cfg(target_arch = "wasm32")]
        if let Some(store) = mixer_storage() {
            let _ = store.set_item(MASTER_KEY, &local.peek().to_string());
        }
    });
    try_use_context::<MasterSwitch>().unwrap_or(MasterSwitch { shown: local, toggle })
}

/// Reserve the row only when scrolling is possible. Both panels share
/// its inset, so the two sets of faders stay lined up.
pub fn use_bank(fingers: bool) -> (bool, f64, f64, Element) {
    use_bank_menu(fingers, None)
}

pub fn use_bank_menu(fingers: bool, menu: Option<Element>) -> (bool, f64, f64, Element) {
    let switch = use_master_switch();
    let shown = (switch.shown)();
    let look = theme::current::use_look();
    let places = look.pages.places(
        mixer_canvas::overview::PAGE,
        (100., 44.),
        &theme::pages::Values::new().flag("ui.fingers", fingers),
    );
    let size = places.target("master").unwrap_or_default();
    let height = size.height().max(if fingers { 44. } else { 30. });
    let button = size.width().max(44.);
    let overflow = use_signal(|| false);
    let ground = places
        .slots
        .iter()
        .find(|s| s.0 == "ground")
        .and_then(|s| s.2)
        .map_or([16, 16, 19, 255], |c| c.to_rgba8());
    let layout = Bank {
        overflow,
        button: button + if menu.is_some() { 66. } else { 0. },
        height,
        ground,
    };
    let mut bank = use_context_provider(|| Signal::new(layout));
    if bank.peek().height != height || bank.peek().button != layout.button || bank.peek().ground != ground {
        bank.set(layout);
    }
    let ink = |name: &str| {
        let [r, g, b, _] = places
            .slots
            .iter()
            .find(|s| s.0 == name)
            .and_then(|s| s.2)
            .map_or([66, 66, 70, 255], |c| c.to_rgba8());
        format!("rgb({r},{g},{b})")
    };
    let face = ink(if shown { "active" } else { "ground" });
    let text = ink("focus");
    let control = rsx! {
        if let Some(menu)=menu {
            div{style:"position:absolute;right:{button}px;top:0;height:{height}px;z-index:7;",{menu}}
        }
        button{"data-mixer-master":"",aria_pressed:"{shown}",title:"Show or hide the master strip",
            style:"position:absolute;right:0;top:0;width:{button}px;height:{height}px;z-index:5;background:{face};color:{text};display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600;border:1px solid #ffffff20;border-radius:7px;padding:0;",
            onclick:move |_| switch.toggle.call(()),"Master"}
    };
    (
        shown,
        if overflow() { height } else { 0. },
        if overflow() { 0. } else { height },
        control,
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Range {
    pub length: f64,
    pub room: f64,
}

impl Range {
    fn grab(self, x: f64, at: f64) -> f64 {
        let inside = x * self.length - at;
        if (0.0..=self.room).contains(&inside) {
            inside
        } else {
            self.room / 2.
        }
    }
    fn to(self, x: f64, grab: f64) -> f64 {
        (x * self.length - grab).clamp(0., (self.length - self.room).max(0.))
    }
}

#[component]
pub(super) fn Overview(
    strips: Shown,
    aim: Aim,
    meters: Meters,
    range: Range,
    scrolled: Signal<f64>,
    go: Callback<f64>,
    names: Vec<String>,
) -> Element {
    let bank = use_context::<Signal<Bank>>()();
    let (height, right) = (bank.height, bank.button);
    let [r, g, b, _] = bank.ground;
    let mut width = use_signal(|| 1.0_f64);
    let mut held = use_signal(|| None::<(i32, f64, f64)>);
    let at = scrolled();
    let middle = ((at + range.room / 2.) / range.length * names.len() as f64) as usize;
    let mut close = move |event: PointerEvent| {
        if held.peek().is_some_and(|(id, ..)| id == event.pointer_id()) {
            held.set(None)
        }
    };
    rsx! {
        div{"data-mixer-overview":"","data-scroll":"{at}","data-pointer-capture":"",
            style:"position:absolute;left:0;top:0;right:{right}px;height:{height}px;z-index:4;background:rgb({r},{g},{b});touch-action:none;cursor:grab;user-select:none;",
            onresize:move |e|if let Ok(size)=e.get_content_box_size(){width.set(size.width.max(1.));},
            onpointerdown:move |e|{
                if !e.is_primary(){return;}
                let x=e.element_coordinates().x;
                let grab=range.grab(x/width(),at);
                held.set(Some((e.pointer_id(),e.client_coordinates().x-x,grab)));
                go.call(range.to(x/width(),grab));
            },
            onpointermove:move |e|{
                if let Some((id,left,grab))=held() && id==e.pointer_id(){
                    go.call(range.to((e.client_coordinates().x-left)/width(),grab));
                }
            },
            onpointerup:close,onpointercancel:close,
            onpointerleave:move |e|if cfg!(target_arch="wasm32") && e.pointer_type()!="touch"{close(e)},
            onwheel:move |e|{
                use dioxus::html::geometry::WheelDelta;
                e.prevent_default();
                let by=match e.delta(){
                    WheelDelta::Lines(v)=>(v.x+v.y)*super::mixer::WHEEL_PX,
                    WheelDelta::Pixels(v)=>v.x+v.y,
                    WheelDelta::Pages(v)=>(v.x+v.y)*range.room,
                };
                let to=(*scrolled.peek()+by).clamp(0.,range.length-range.room);
                go.call(to);
            },
            mixer_canvas::overview::Map{strips,aim,meters}
            if held().is_some() && let Some(name)=names.get(middle){
                div{"data-bank-name":"",style:"position:absolute;left:25%;width:50%;top:100%;pointer-events:none;text-align:center;",
                    span{style:"display:inline-block;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;padding:5px 10px;background:#16161af5;border-radius:0 0 6px 6px;color:white;font-size:13px;font-weight:600;","{name}"}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_frame_keeps_the_grab_point_and_a_jump_centres() {
        let r = Range { length: 1000., room: 200. };
        let grab = r.grab(0.35, 300.);
        assert_eq!(r.to(0.35, grab), 300.);
        assert_eq!(r.to(0.55, grab), 500.);
        assert_eq!(r.to(0.7, r.grab(0.7, 300.)), 600.);
        assert_eq!(r.to(-1., grab), 0.);
        assert_eq!(r.to(2., grab), 800.);
    }
    #[test]
    fn master_fits_a_thumb() {
        for (touch, min) in [(true, 44.), (false, 30.)] {
            let places = theme::pages::Pages::fts().places(
                mixer_canvas::overview::PAGE,
                (100., 44.),
                &theme::pages::Values::new().flag("ui.fingers", touch),
            );
            let rect = places.target("master").unwrap();
            assert!(rect.width() >= 44. && rect.height() >= min);
        }
    }
}

/// One press clears even solos inside collapsed folders.
#[component]
pub fn ClearSolo(count: usize, title: String, fingers: bool, words: bool, clear: Callback<()>) -> Element {
    let lit = count != 0;
    let (bg, ink) = if lit { ("#ffd23f", "#1b1500") } else { ("#ffffff10", "#a1a1aa") };
    let size = if fingers {
        "height:44px; min-width:46px; margin-right:6px; border-radius:14px;"
    } else {
        "height:22px; border-radius:5px;"
    };
    let label = match (words, lit) {
        (true, true) => format!("Solo {count} ×"),
        (true, false) => "Clear solo".into(),
        (false, true) => format!("S {count} ×"),
        (false, false) => "S ×".into(),
    };
    rsx! {
        button {
            "data-clear-solo": "{count}",
            "data-soloed": if lit { "{count}" },
            title, aria_label: "Clear solo ({count})", disabled: !lit,
            style: "box-sizing:border-box; flex:none; padding:0 7px; background:{bg}; color:{ink}; border:none; font-family:inherit; font-size:12px; font-weight:600; white-space:nowrap; {size}",
            onpointerdown: move |event| event.stop_propagation(),
            ondoubleclick: move |event| event.stop_propagation(),
            onclick: move |_| if lit { clear.call(()) },
            "{label}"
        }
    }
}
