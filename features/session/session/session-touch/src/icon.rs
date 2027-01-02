//! The pages' few pictures, as lines.

use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I {
    Power,
    Play,
    Pause,
    Back,
    Forward,
    NextSong,
    Loop,
    Into,
    Down,
    Out,
    Undo,
    Redo,
    Dot,
    Follow,
    Whole,
    Less,
    More,
    Flag,
    Buses,
    Pen,
    Close,
    Leave,
    Tracks,
    Arrange,
    Inspector,
    Mix,
    Fx,
    Review,
    Takes,
    Songs,
    Chart,
    Lyrics,
    Quiet,
    Listening,
}

impl I {
    fn path(self) -> &'static str {
        match self {
            I::Power => "M12 3v9M6 6a9 9 0 1012 0",
            I::Play => "M7 4.5v15l12.5-7.5z",
            I::Pause => "M6 4h4.2v16H6zM13.8 4H18v16h-4.2z",
            I::Back => "M12.2 12L22 5.6v12.8zM2 12l9.8-6.4v12.8z",
            I::Forward => "M11.8 12L2 5.6v12.8zM22 12l-9.8-6.4v12.8z",
            I::NextSong => "M4 6l7 6-7 6zM12 6l7 6-7 6z",
            I::Loop => "M4 11V9a3 3 0 0 1 3-3h12M16 3l3 3-3 3M20 13v2a3 3 0 0 1-3 3H5M8 21l-3-3 3-3",
            I::Into => "M9 6l6 6-6 6",
            I::Down => "M6 9l6 6 6-6",
            I::Out => "M15 6l-6 6 6 6",
            I::Undo => "M9 7L4 12l5 5M4 12h10a5 5 0 0 1 0 10",
            I::Redo => "M15 7l5 5-5 5M20 12H10a5 5 0 0 0 0 10",
            I::Dot => "M12 5a7 7 0 100 14 7 7 0 000-14z",
            I::Follow => "M12 3v18M7 8l-4 4 4 4M17 8l4 4-4 4",
            I::Whole => "M3 5v14M21 5v14M7 12h10M10 9l-3 3 3 3M14 9l3 3-3 3",
            I::Less => "M5 12h14",
            I::More => "M5 12h14M12 5v14",
            I::Flag => "M6 21V4h12l-3 4.5 3 4.5H6",
            I::Buses => "M4 6h10M18 6h2M4 12h2M10 12h10M4 18h10M18 18h2M14 4v4M6 10v4M14 16v4",
            I::Pen => "M4 20h4L19 9l-4-4L4 16z",
            I::Close => "M6 6l12 12M18 6L6 18",
            I::Leave => "M15 5l-7 7 7 7",
            I::Tracks => "M4 6h16M4 12h16M4 18h16M8 4v4M14 10v4M10 16v4",
            I::Inspector => "M3 4h18v16H3z M9 4v16 M12 9h6 M12 14h6",
            I::Arrange => "M4 6h9M9 12h11M4 18h7",
            I::Mix => "M6 4v16M12 4v16M18 4v16M3.5 14h5M9.5 8h5M15.5 16h5",
            I::Fx => "M12 6a7 7 0 1 0 0 14a7 7 0 0 0 0-14zM12 13l3.5-4.5",
            I::Review => "M4 5h16v11H11l-4 4v-4H4z",
            I::Takes => "M12 4a8 8 0 100 16 8 8 0 000-16zM12 9a3 3 0 100 6 3 3 0 000-6z",
            I::Songs => "M5 5h14M5 10h14M5 15h9M5 20h6",
            I::Chart => "M9 18V6l10-2v11M6.5 15.5a2.5 2.5 0 100 5 2.5 2.5 0 000-5zM16.5 12.5a2.5 2.5 0 100 5 2.5 2.5 0 000-5z",
            I::Lyrics => "M4 7h16M4 12h11M4 17h14",
            I::Quiet => "M4 9v6h4l5 4V5L8 9zM17 9.5l4 5M21 9.5l-4 5",
            I::Listening => "M4 14v-2a8 8 0 0 1 16 0v2M4 14h3v6H5a1 1 0 0 1-1-1zM20 14h-3v6h2a1 1 0 0 0 1-1z",
        }
    }
}

#[component]
pub fn Icon(name: I, size: u32) -> Element {
    let solid = matches!(name, I::Play | I::Pause | I::Back | I::Forward | I::Dot);
    rsx! {
        svg {
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: if solid { "currentColor" } else { "none" },
            stroke: "currentColor",
            stroke_width: if solid { "0" } else { "2" },
            stroke_linecap: "round",
            stroke_linejoin: "round",
            path { d: name.path() }
        }
    }
}
