//! The small pieces every page shares: the page's bar and its tools, the
//! generated covers, the date leaf, the readiness ring, key chips. Old
//! Studio's `apps/studio/src/pieces.rs` (6985ad98f), moved as it was: the
//! way back is a handler here, not the router's history, and whether it's
//! a phone is said, not asked of the shell.

use dioxus::prelude::*;

use crate::icons::{I, Icon};

/// The month's short names, for the date leaf.
pub const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A page: its bar, then its body. A tint behind both when it is led by a cover.
#[component]
pub fn Page(#[props(default)] tint: Option<u32>, children: Element) -> Element {
    rsx! {
        section { class: "page",
            if let Some(h) = tint {
                div { class: "tintbg", style: "--h:{h}" }
            }
            {children}
        }
    }
}

/// The page's bar: a root page's title big, or the way back and the title
/// small; the tools on the right. On a phone a root page leads with the
/// drawer's button (`menu`).
#[component]
pub fn Bar(
    #[props(default)] back: Option<EventHandler<()>>,
    #[props(default)] menu: Option<EventHandler<()>>,
    #[props(default)] title: Option<String>,
    #[props(default = VNode::empty())] tools: Element,
) -> Element {
    rsx! {
        div { class: "bar",
            div { class: "lead",
                if let (Some(menu), None) = (menu, back) {
                    button {
                        class: "menubtn rb",
                        aria_label: "Menu",
                        "data-home-press": "drawer",
                        onclick: move |_| menu.call(()),
                        Icon { name: I::PanelLeft, size: 22 }
                    }
                }
                if let Some(back) = back {
                    button {
                        class: "back rb",
                        aria_label: "Back",
                        "data-home-press": "back",
                        onclick: move |_| back.call(()),
                        Icon { name: I::ChevLeft, size: 24, w: 2.2 }
                    }
                    if let Some(t) = &title {
                        span { class: "small", "{t}" }
                    }
                } else if let Some(t) = &title {
                    span { class: "title", "{t}" }
                }
            }
            div { class: "tools", {tools} }
        }
    }
}

/// A round tool button in the bar.
#[component]
pub fn Tool(
    label: String,
    icon: I,
    #[props(default)] badge: Option<String>,
    /// What it does, by name (`data-home-press`).
    #[props(default)]
    press: Option<&'static str>,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        button {
            class: "tool",
            "data-home-press": press,
            aria_label: "{label}",
            title: "{label}",
            onclick: move |e| onclick.call(e),
            Icon { name: icon, size: 20 }
            if let Some(b) = badge {
                span { class: "count", "{b}" }
            }
        }
    }
}

/// Tools joined in one pill, a hairline between each.
#[component]
pub fn Joined(children: Element) -> Element {
    rsx! {
        div { class: "joined", {children} }
    }
}

#[component]
pub fn Hair() -> Element {
    rsx! {
        span { class: "hair" }
    }
}

/// Generated art: a light in the cover's colour, placed and turned by its
/// title, so no two look alike. `size` 0 fills its box.
#[component]
pub fn Cover(title: String, #[props(default)] size: u32, hue: u32) -> Element {
    let seed = title.chars().fold(5u32, |n, c| (n * 33 + c as u32) % 9973);
    let (x, y, r, s) = (10 + seed % 55, 5 + (seed >> 3) % 50, seed % 360, 55 + seed % 35);
    let wh = if size == 0 {
        "width:0px;height:0px;".to_string()
    } else {
        format!("width:{size}px;height:{size}px;")
    };
    rsx! {
        span {
            class: "cover",
            style: "{wh}--h:{hue};--x:{x}%;--y:{y}%;--r:{r}deg;--s:{s}%",
            i {}
            u {}
        }
    }
}

/// A date as a calendar leaf: a small label over a big value.
#[component]
pub fn Cal(top: String, big: String) -> Element {
    rsx! {
        span { class: "cal",
            span { class: "cm", "{top}" }
            span { class: "cd", "{big}" }
        }
    }
}

/// A page led by its cover: the art, then the facts, the title and its line.
#[component]
pub fn Hero(
    #[props(default)] img: Option<String>,
    hue: u32,
    title: String,
    #[props(default)] kicker: Option<String>,
    facts: Element,
    sub: Element,
) -> Element {
    rsx! {
        div { class: "hero2",
            div { class: "art",
                if let Some(src) = img {
                    Picture { src }
                } else {
                    Cover { title: title.clone(), hue }
                }
            }
            div { class: "htxt",
                div { class: "hfacts", {facts} }
                div { class: "hbottom",
                    if let Some(k) = kicker {
                        div { class: "hk", "{k}" }
                    }
                    div { class: "ht", "{title}" }
                    div { class: "hs", {sub} }
                }
            }
        }
    }
}

/// An image by its URL (a `data:` URL: art read from a file), filling its
/// box and cut to it as a cover is. Drawn as an SVG image, which Blitz
/// shows as it's laid out (an `img` waits on a loader the window may not
/// have).
#[component]
pub fn Picture(src: String) -> Element {
    rsx! {
        svg {
            class: "picture",
            style: "width:100%; height:100%; display:block;",
            view_box: "0 0 100 100",
            preserve_aspect_ratio: "xMidYMid slice",
            xmlns: "http://www.w3.org/2000/svg",
            image { href: "{src}", x: "0", y: "0", width: "100", height: "100", preserve_aspect_ratio: "xMidYMid slice" }
        }
    }
}
