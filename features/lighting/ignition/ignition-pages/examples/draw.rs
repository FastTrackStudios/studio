//! Draws the pages of a made-up show as PNGs, with no window and no rig:
//!
//! ```text
//! cargo run -p ignition-pages --example draw -- <folder> [WxH] [name:state[>selector…]…]
//! ```
//!
//! `state` is words with commas ([`made_up::State`]); each `>` presses the
//! element a selector names before the picture is taken.

#[path = "../tests/made_up/mod.rs"]
mod made_up;

use std::path::PathBuf;

use dioxus::prelude::*;
use headless_window::{Headless, Picture, write_png};
use made_up::{Asked, MadeUp, MadeUpProps, State};

const PAGES: [&str; 14] = [
    "live:",
    "live-auto:auto",
    "live-queued:queued",
    "live-blind:blind",
    "live-lead:lead",
    "live-black:black",
    "live-show:show",
    "live-fault:fault",
    "live-more:>[data-strip-press=master]",
    "live-build:>[data-console-sel=BUILD]",
    "live-hits:>[data-console-sel=HIT]",
    "home:home",
    "looks:tab=looks",
    "groups:tab=groups",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words: Vec<String> = std::env::args().skip(1).collect();
    if words.is_empty() {
        return Err("a folder to draw into".into());
    }
    let folder = PathBuf::from(words.remove(0));
    let size = words
        .first()
        .and_then(|word| word.split_once('x'))
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    if size.is_some() {
        words.remove(0);
    }
    let size = size.unwrap_or((402, 874));
    std::fs::create_dir_all(&folder)?;
    let pages = if words.is_empty() {
        PAGES.iter().map(|page| (*page).to_owned()).collect()
    } else {
        words
    };
    let mut sheet: Vec<Picture> = Vec::new();
    for page in pages {
        let (name, rest) = page.split_once(':').unwrap_or((page.as_str(), ""));
        let mut steps = rest.split('>');
        let state = State {
            size,
            words: steps.next().unwrap_or_default().to_owned(),
        };
        let vdom = VirtualDom::new_with_props(MadeUp, MadeUpProps { state });
        let asked = Asked::default();
        vdom.provide_root_context(asked.clone());
        let mut window = Headless::scaled(vdom, size, 2.0, 0.0);
        window.settle(100.0);
        // A selector splits at spaces: a `~` stands for one inside a name.
        for selector in steps {
            let selector = &selector.replace('~', "\u{a0}");
            // `@x,y`: a press there (the bottom bar's buttons have no marker).
            let spot = selector
                .strip_prefix('@')
                .and_then(|at| at.split_once(','))
                .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)));
            match spot.or_else(|| window.middle(selector)) {
                Some(at) => {
                    window.down(at, 200.0);
                    window.up(at, 260.0);
                    window.settle(400.0);
                }
                None => eprintln!("{name}: nothing is {selector}"),
            }
        }
        window.settle(1000.0);
        if std::env::var_os("DRAW_TREE").is_some() {
            println!("{}", window.tree().snapshot());
        }
        let picture = window.pixels();
        write_png(&folder.join(format!("{name}.png")), &picture)?;
        sheet.push(picture);
        println!("{name}: {:?}", asked.borrow());
    }
    write_png(&folder.join("sheet.png"), &side_by_side(&sheet))?;
    Ok(())
}

/// The pictures at half size in one row, to look over together.
fn side_by_side(pictures: &[Picture]) -> Picture {
    const GAP: usize = 12;
    let halves: Vec<(usize, usize)> = pictures
        .iter()
        .map(|picture| (picture.width as usize / 2, picture.height as usize / 2))
        .collect();
    let width = halves.iter().map(|(w, _)| w + GAP).sum::<usize>();
    let height = halves.iter().map(|(_, h)| *h).max().unwrap_or(0);
    let mut out = vec![0x60_u8; width * height * 4];
    let mut left = 0;
    for (picture, (half, high)) in pictures.iter().zip(&halves) {
        let (w, from) = (picture.width as usize, &picture.rgba);
        for y in 0..*high {
            for x in 0..*half {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| u32::from(from[((y * 2 + dy) * w + x * 2 + dx) * 4 + c]);
                    out[(y * width + left + x) * 4 + c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8;
                }
            }
        }
        left += half + GAP;
    }
    Picture {
        width: width as u32,
        height: height as u32,
        rgba: out,
    }
}
