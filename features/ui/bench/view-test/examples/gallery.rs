//! `just gallery`: a theme pack's gallery, drawn headless by the views
//! themselves on the bench's fixtures, every theme of the pack.
//!
//! ```sh
//! cargo run -p view-test --example gallery -- <pack folder>
//! ```
//!
//! For each theme it writes `gallery/<theme>/<shot>.png` (the sizes are
//! [`SHOTS`]'), and `gallery/<theme>/playing.png`, an animated PNG of the
//! song playing; then it rewrites the README's gallery, between
//! `<!-- gallery -->` and `<!-- /gallery -->`: the clip at the top, then a
//! grid of the stills with captions, each theme a column, and what can't be
//! drawn yet. The FTS pack (`fts-theme`) is read from its built-in copy;
//! any other from its folder over the default.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use automation::{AutomationAction, Envelope, EnvelopeId, Point, Target};
use project::ProjectAction;
use theme::Look;
use timeline::TimelineAction;
use timeline_view_model::Edit;
use transport::TransportAction;
use view_fixtures::{Fixture, song};
use view_shell::View;
use view_test::Mounted;

/// A still: its file, caption, what it shows, the view, the window it's
/// drawn in and the part of it kept (x, y, width, height).
struct Shot {
    file: &'static str,
    caption: &'static str,
    about: &'static str,
    draw: fn(&Arc<Look>) -> Picture,
}

/// RGBA, row by row.
struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Picture {
    fn of(mounted: &mut Mounted) -> Picture {
        let (width, height, rgba) = mounted.pixels();
        Picture { width, height, rgba }
    }

    fn crop(self, x: u32, y: u32, width: u32, height: u32) -> Picture {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let from = ((row * self.width + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[from..from + (width * 4) as usize]);
        }
        Picture { width, height, rgba }
    }

    /// `self` over `below`, both as wide.
    fn above(mut self, below: Picture) -> Picture {
        assert_eq!(self.width, below.width, "stacked pictures are as wide");
        self.rgba.extend(below.rgba);
        self.height += below.height;
        self
    }
}

fn mounted(view: View, fixture: Fixture, size: (u32, u32), look: &Arc<Look>) -> Mounted {
    let mut mounted = Mounted::sized(view, fixture, size);
    mounted.set_look(look.clone());
    mounted
}

/// `fixture` zoomed to `zoom` pixels a second, its tracks scrolled down
/// `top` pixels.
fn framed(mut fixture: Fixture, zoom: f64, top: f64) -> Fixture {
    for action in [TimelineAction::SetZoom { zoom }, TimelineAction::ScrollTracks { top }] {
        fixture.timeline = fixture.timeline.apply(&action).expect("a zoom and a scroll the timeline takes");
    }
    fixture
}

/// The whole song across the lanes.
fn whole_song() -> Fixture {
    framed(view_fixtures::song(), 7.5, 0.0)
}

/// The song with its bass's volume and pan written, each in its lane.
fn automated() -> Fixture {
    let mut fixture = view_fixtures::song();
    let mut volume = Envelope::new(EnvelopeId(1), Target::Volume(song::BASS));
    volume.visible = true;
    let mut pan = Envelope::new(EnvelopeId(2), Target::Pan(song::BASS));
    pan.visible = true;
    let mut actions: Vec<ProjectAction> = vec![AutomationAction::AddEnvelope { envelope: volume }.into(), AutomationAction::AddEnvelope { envelope: pan }.into()];
    for (at, value) in [(0.0, 0.5), (4.0, 0.9), (8.0, 0.3), (12.0, 0.7), (16.0, 0.7), (20.0, 0.2)] {
        actions.push(AutomationAction::AddPoint { id: EnvelopeId(1), point: Point::new(at, value) }.into());
    }
    for (at, value) in [(0.0, 0.5), (6.0, 0.1), (10.0, 0.9), (18.0, 0.5)] {
        actions.push(AutomationAction::AddPoint { id: EnvelopeId(2), point: Point::new(at, value) }.into());
    }
    fixture.project = fixture.project.apply_all(&actions).expect("the envelopes are plain values the project takes");
    fixture
}

const WIDE: (u32, u32) = (960, 540);

const SHOTS: &[Shot] = &[
    Shot {
        file: "tcp",
        caption: "Track panel",
        about: "Folders, track numbers and names, mute, solo, arm, the input and FX fields, a selected track",
        draw: |look| Picture::of(&mut mounted(View::Arrangement, view_fixtures::song(), WIDE, look)).crop(0, 36, 344, 480),
    },
    Shot {
        file: "arrangement",
        caption: "Arrangement",
        about: "The whole song: ruler, regions and markers, items, the edit cursor, a selected item",
        draw: |look| Picture::of(&mut mounted(View::Arrangement, whole_song(), WIDE, look)),
    },
    Shot {
        file: "arrangement-automation",
        caption: "Arrangement, automation",
        about: "The bass's volume and pan envelopes, each in its own lane under the track",
        draw: |look| Picture::of(&mut mounted(View::Arrangement, framed(automated(), 24.0, 0.0), WIDE, look)),
    },
    Shot {
        file: "arrangement-comping",
        caption: "Arrangement, comping lanes",
        about: "The vocal's two takes on its lanes and the comp's areas outlined across them (the view draws the lanes in the track's row for now)",
        // The vocal is the tenth track; its takes run 8 s to 24 s.
        // (The arrangement doesn't follow the timeline's track scroll yet: a
        // tall window, kept from the guitars down.)
        draw: |look| Picture::of(&mut mounted(View::Arrangement, framed(view_fixtures::song(), 20.0, 0.0), (960, 1100), look)).crop(0, 520, 960, 440),
    },
    Shot {
        file: "mixer",
        caption: "Mixer",
        about: "Every strip: folders, faders, pans, meters, the FX slots, names and numbers",
        draw: |look| Picture::of(&mut mounted(View::Mixer, view_fixtures::song(), WIDE, look)),
    },
    Shot {
        file: "transport",
        caption: "Transport and progress",
        about: "The transport bar over the song's progress bar: sections, what has played, tempo and meter",
        draw: |look| {
            let transport = Picture::of(&mut mounted(View::Transport, view_fixtures::song(), (960, 160), look));
            let mut progress = mounted(View::Progress, view_fixtures::song(), (960, 220), look);
            progress.run(Edit::Transport(TransportAction::Seek { seconds: 30.0 })).ok();
            progress.tick(16.0);
            transport.above(Picture::of(&mut progress))
        },
    },
    Shot {
        file: "arrangement-phone",
        caption: "Arrangement, phone",
        about: "The arrangement at a phone's width",
        draw: |look| Picture::of(&mut mounted(View::Arrangement, framed(view_fixtures::song(), 7.5, 0.0), (390, 844), look)),
    },
];

/// What the old galleries showed that the views can't draw yet, and why.
const NOT_YET: &[(&str, &str)] = &[
    ("The MIDI editor (drum lanes, piano roll, controller lanes, a sung take, stacked lanes, its menu)", "the rewrite has its view model (whose hues are this pack's tokens) and no editor view yet"),
    ("The FX view's mix phases and macros", "no FX view yet"),
    ("The mixer's inserts and Signal rack units, live (performance) strips, meters frozen at chosen levels", "the mixer draws its own strip; a pack's Frame pages (`mcp.strip`, `rack.unit`) aren't drawn by the views yet, nor a meter held at a level"),
    ("Track states one by one (solo-safe, polarity, FX bypassed or missing, several selected)", "the bench's song has no such tracks yet"),
    ("The ruler across tempo and meter changes", "the ruler is spaced by the first tempo"),
];

/// The clip: the arrangement while the song plays, a frame every 250 ms.
fn playing(look: &Arc<Look>) -> Vec<Picture> {
    let mut view = mounted(View::Arrangement, framed(view_fixtures::song(), 24.0, 0.0), (480, 270), look);
    view.run(Edit::Transport(TransportAction::Seek { seconds: 0.0 })).ok();
    view.run(Edit::Transport(TransportAction::Play)).ok();
    (0..16)
        .map(|_| {
            view.tick(250.0);
            Picture::of(&mut view)
        })
        .collect()
}

fn write_png(path: &Path, picture: &Picture) {
    let file = std::fs::File::create(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Best);
    let mut writer = encoder.write_header().expect("a header");
    writer.write_image_data(&picture.rgba).expect("the picture");
}

fn write_apng(path: &Path, frames: &[Picture]) {
    let file = std::fs::File::create(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    let (width, height) = (frames[0].width, frames[0].height);
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Best);
    encoder.set_animated(frames.len() as u32, 0).expect("animated");
    encoder.set_frame_delay(1, 4).expect("a delay");
    let mut writer = encoder.write_header().expect("a header");
    for frame in frames {
        writer.write_image_data(&frame.rgba).expect("a frame");
    }
}

/// The themes of the pack in `folder`, each read over the default.
fn looks(folder: &Path) -> Vec<Arc<Look>> {
    let fts = Look::fts();
    if folder.join("Cargo.toml").is_file() && std::fs::read_to_string(folder.join("Cargo.toml")).is_ok_and(|text| text.contains("name = \"fts-theme\"")) {
        return vec![fts];
    }
    let pack = theme::Pack::open(folder).unwrap_or_else(|why| panic!("{}: {why}", folder.display()));
    pack.themes
        .iter()
        .map(|def| Arc::new(Look::open(folder, Some(&def.name), Some(&fts)).unwrap_or_else(|why| panic!("{}: {why}", def.name))))
        .collect()
}

fn kib(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len().div_ceil(1024))
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("usage: gallery <pack folder>"));
    let looks = looks(&folder);
    let gallery = folder.join("gallery");
    let mut sizes: Vec<(&str, u32, u32)> = Vec::new();
    for look in &looks {
        let dir = gallery.join(&look.name);
        std::fs::create_dir_all(&dir).expect("the gallery's folder");
        for shot in SHOTS {
            let picture = (shot.draw)(look);
            if !sizes.iter().any(|(file, ..)| *file == shot.file) {
                sizes.push((shot.file, picture.width, picture.height));
            }
            write_png(&dir.join(format!("{}.png", shot.file)), &picture);
        }
        write_apng(&dir.join("playing.png"), &playing(look));
        eprintln!("gallery: {} drawn into {}", look.name, dir.display());
    }
    let section = readme_section(&looks, &sizes, &gallery);
    let readme = folder.join("README.md");
    let text = std::fs::read_to_string(&readme).unwrap_or_default();
    let (start, end) = ("<!-- gallery -->", "<!-- /gallery -->");
    let text = match (text.find(start), text.find(end)) {
        (Some(a), Some(b)) if a < b => format!("{}{start}\n{section}{}", &text[..a], &text[b..]),
        // None yet: after the title's paragraph, so the clip is at the top.
        _ => {
            let at = text.find("\n## ").unwrap_or(text.len());
            format!("{}{start}\n{section}{end}\n{}", &text[..at + 1], &text[at + 1..])
        }
    };
    std::fs::write(&readme, text).expect("the README");
}

fn readme_section(looks: &[Arc<Look>], sizes: &[(&str, u32, u32)], gallery: &Path) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "## Gallery\n");
    let _ = writeln!(out, "Drawn by the views themselves on the view bench's song (`just gallery`); regenerate it rather than editing it.\n");
    // The clip(s): each theme's, side by side.
    let _ = writeln!(out, "{}", looks.iter().map(|l| format!("<img src=\"gallery/{}/playing.png\" width=\"{}\" alt=\"{}: the song playing\">", l.name, 480, l.title)).collect::<Vec<_>>().join(" "));
    let _ = writeln!(out);
    let header: Vec<String> = looks.iter().map(|l| format!("{} (`{}`)", if l.title.is_empty() { &l.name } else { &l.title }, l.name)).collect();
    let _ = writeln!(out, "| | {} |", header.join(" | "));
    let _ = writeln!(out, "|---|{}", "---|".repeat(looks.len()));
    for shot in SHOTS {
        let (_, width, _) = sizes.iter().find(|(file, ..)| *file == shot.file).copied().unwrap_or((shot.file, 0, 0));
        // Shown at half size side by side, whole when alone (and phones narrower).
        let shown = if looks.len() > 1 { (width / 2).min(480) } else { width.min(640) };
        let cells: Vec<String> = looks
            .iter()
            .map(|l| format!("<a href=\"gallery/{0}/{1}.png\"><img src=\"gallery/{0}/{1}.png\" width=\"{shown}\" alt=\"{2}, {3}\"></a>", l.name, shot.file, shot.caption, l.name))
            .collect();
        let _ = writeln!(out, "| **{}**<br>{} | {} |", shot.caption, shot.about, cells.join(" | "));
    }
    let _ = writeln!(out, "\n**Sizes.** Each still is drawn at its window's size and shown at half that side by side (whole when a pack has one theme); click one for full size:\n");
    for (file, width, height) in sizes {
        let size: u64 = looks.iter().map(|l| kib(&gallery.join(&l.name).join(format!("{file}.png")))).max().unwrap_or(0);
        let _ = writeln!(out, "- `{file}.png`: {width}×{height}, at most {size} KiB");
    }
    let clip: u64 = looks.iter().map(|l| kib(&gallery.join(&l.name).join("playing.png"))).max().unwrap_or(0);
    let _ = writeln!(out, "- `playing.png`: 480×270, 16 frames at 4 a second (an animated PNG), at most {clip} KiB\n");
    let _ = writeln!(out, "**Not drawn yet** (the old gallery had them):\n");
    for (what, why) in NOT_YET {
        let _ = writeln!(out, "- {what}: {why}.");
    }
    out.push('\n');
    out
}
