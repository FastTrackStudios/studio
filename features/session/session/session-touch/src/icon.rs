//! The pages' few pictures, as lines.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I {
    Play,
    Pause,
    Back,
    Forward,
    NextSong,
    Loop,
    Into,
    Out,
    Undo,
    Redo,
    Dot,
    Follow,
    Less,
    More,
}

impl I {
    fn path(self) -> &'static str {
        match self {
            I::Play => "M7 4l13 8-13 8z",
            I::Pause => "M8 5v14M16 5v14",
            I::Back => "M18 6l-8 6 8 6zM6 6v12",
            I::Forward => "M6 6l8 6-8 6zM18 6v12",
            I::NextSong => "M4 6l7 6-7 6zM12 6l7 6-7 6z",
            I::Loop => "M17 2l4 4-4 4M3 11V9a3 3 0 013-3h15M7 22l-4-4 4-4M21 13v2a3 3 0 01-3 3H3",
            I::Into => "M9 6l6 6-6 6",
            I::Out => "M15 6l-6 6 6 6",
            I::Undo => "M9 14L4 9l5-5M4 9h10a6 6 0 010 12h-3",
            I::Redo => "M15 14l5-5-5-5M20 9H10a6 6 0 000 12h3",
            I::Dot => "M12 5a7 7 0 100 14 7 7 0 000-14z",
            I::Follow => "M12 3v18M7 8l-4 4 4 4M17 8l4 4-4 4",
            I::Less => "M5 12h14",
            I::More => "M5 12h14M12 5v14",
        }
    }
}

#[component]
pub fn Icon(name: I, size: u32) -> Element {
    let solid = matches!(name, I::Play | I::Dot);
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: if solid { "currentColor" } else { "none" },
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            path { d: name.path() }
        }
    }
}
