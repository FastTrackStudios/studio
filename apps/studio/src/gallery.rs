//! `studio gallery`: every page of a list shot in the running Studio, for
//! looking at the app whole (its cohesion, each page's variations) and
//! showing it to someone. Home goes to each page through the file it
//! follows (`STUDIO_LAUNCHER_FOLLOW`, the words of `STUDIO_LAUNCHER_AT`),
//! the window is looked at (`studio.look`, the window's own presented
//! frame), and the shots are laid out on one contact sheet and a page.
//!
//! A list (`apps/studio/gallery/*.txt`) is one page a line, `name | where`,
//! `## heading` starting a group, `#` a comment:
//!
//! ```text
//! ## Ignition
//! Ignition · Synced | setlist=<id>,tab=ignition,song=2,ignition=synced
//! Realtime · Manual | realtime,ignition=manual
//! ```

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

use crate::agent::{Windows, connect, which};

/// The file Home follows when none is named: Studio started with
/// `STUDIO_LAUNCHER_FOLLOW` set to it.
pub fn default_follow() -> PathBuf {
    std::env::temp_dir().join("studio-home-at")
}

/// One page of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub group: String,
    pub name: String,
    pub at: String,
}

/// The pages `text` lists.
#[must_use]
pub fn pages(text: &str) -> Vec<Page> {
    let mut group = String::new();
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix("##") {
            group = heading.trim().to_owned();
        } else if line.is_empty() || line.starts_with('#') {
        } else if let Some((name, at)) = line.split_once('|') {
            out.push(Page { group: group.clone(), name: name.trim().to_owned(), at: at.trim().to_owned() });
        }
    }
    out
}

/// A file's name for `name`: lowercase words joined by dashes.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned()
}

/// What `studio gallery --help` says.
pub const HELP: &str = "studio gallery: every page of a list shot in the running Studio, laid out on a contact sheet

  studio gallery [<list.txt>] [--out <folder>] [--wait <ms>] [--follow <file>] [--columns N] [--only <word>]

  <list.txt>   the pages, `name | where` a line, `## heading` a group (default apps/studio/gallery/phone.txt)
  --out        where the shots, sheet.png and index.html go (default target/gallery/<list>)
  --wait       how long a page has to settle before its shot, ms (default 2500)
  --follow     the file Home follows (default $TMPDIR/studio-home-at); start Studio with
               STUDIO_LAUNCHER_FOLLOW=<that file>
  --columns    the sheet's columns (default 6)
  --only       just the pages whose name or group has this word
";

/// `studio gallery …`.
pub fn gallery(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{HELP}");
        return 0;
    }
    match run(args) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("studio gallery: {why}");
            1
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let list = args.first().filter(|arg| !arg.starts_with("--")).map_or_else(|| PathBuf::from("apps/studio/gallery/phone.txt"), PathBuf::from);
    let text = std::fs::read_to_string(&list).map_err(|why| format!("{}: {why}", list.display()))?;
    let only = flag(args, "--only").map(|word| word.to_lowercase());
    let pages: Vec<Page> = pages(&text)
        .into_iter()
        .filter(|page| only.as_ref().is_none_or(|word| page.name.to_lowercase().contains(word) || page.group.to_lowercase().contains(word)))
        .collect();
    if pages.is_empty() {
        return Err(format!("{} lists no pages", list.display()));
    }
    let stem = list.file_stem().map_or_else(|| "gallery".to_owned(), |stem| stem.to_string_lossy().into_owned());
    let out = flag(args, "--out").map_or_else(|| PathBuf::from("target/gallery").join(&stem), PathBuf::from);
    std::fs::create_dir_all(&out).map_err(|why| format!("{}: {why}", out.display()))?;
    let wait = flag(args, "--wait").and_then(|ms| ms.parse().ok()).unwrap_or(2500);
    let follow = flag(args, "--follow").map_or_else(default_follow, PathBuf::from);
    let columns = flag(args, "--columns").and_then(|n| n.parse().ok()).unwrap_or(6usize).max(1);
    let windows = Windows::new(connect(&which(args))?);
    let mut shot = Vec::new();
    for (n, page) in pages.iter().enumerate() {
        std::fs::write(&follow, &page.at).map_err(|why| format!("{}: {why}", follow.display()))?;
        std::thread::sleep(Duration::from_millis(wait));
        let file = out.join(format!("{:02}-{}.png", n + 1, slug(&page.name)));
        match look(&windows, &file) {
            Ok(()) => {
                println!("{:>2}/{} {} → {}", n + 1, pages.len(), page.name, file.display());
                shot.push((page.clone(), file));
            }
            Err(why) => eprintln!("{:>2}/{} {}: {why}", n + 1, pages.len(), page.name),
        }
    }
    let sheet = out.join("sheet.png");
    contact_sheet(&shot, columns, &sheet)?;
    std::fs::write(out.join("index.html"), index(&stem, &shot)).map_err(|why| why.to_string())?;
    println!("sheet: {}\npage: {}", sheet.display(), out.join("index.html").display());
    Ok(())
}

/// The window as it is now, written to `file`.
fn look(windows: &Windows, file: &Path) -> Result<(), String> {
    use architect_surface::Surface as _;
    let seen = windows.call("studio.look", json!({ "picture": true })).map_err(|fault| fault.to_string())?;
    let data = seen.get("_images").and_then(|images| images[0]["data"].as_str()).ok_or("the look came back without a picture")?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|why| why.to_string())?;
    std::fs::write(file, bytes).map_err(|why| format!("{}: {why}", file.display()))
}

/// An RGBA picture.
struct Rgba {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

fn read_png(file: &Path) -> Result<Rgba, String> {
    let decoder = png::Decoder::new(std::fs::File::open(file).map_err(|why| why.to_string())?);
    let mut reader = decoder.read_info().map_err(|why| why.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).map_err(|why| why.to_string())?;
    let (width, height) = (info.width as usize, info.height as usize);
    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer[..width * height * 4].to_vec(),
        png::ColorType::Rgb => buffer[..width * height * 3].chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        other => return Err(format!("{}: {other:?} pictures aren't read", file.display())),
    };
    Ok(Rgba { width, height, pixels })
}

/// `picture` shrunk to `width` wide, its pixels averaged.
fn shrink(picture: &Rgba, width: usize) -> Rgba {
    let scale = picture.width as f64 / width as f64;
    let height = (picture.height as f64 / scale).round() as usize;
    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let (x0, y0) = ((x as f64 * scale) as usize, (y as f64 * scale) as usize);
            let (x1, y1) = ((((x + 1) as f64 * scale) as usize).min(picture.width).max(x0 + 1), (((y + 1) as f64 * scale) as usize).min(picture.height).max(y0 + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy * picture.width + sx) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(picture.pixels[at + channel]);
                    }
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            let at = (y * width + x) * 4;
            for channel in 0..4 {
                pixels[at + channel] = (sum[channel] / count) as u8;
            }
        }
    }
    Rgba { width, height, pixels }
}

/// The shots side by side, `columns` a row, on the app's dark ground.
fn contact_sheet(shots: &[(Page, PathBuf)], columns: usize, file: &Path) -> Result<(), String> {
    const CELL: usize = 240;
    const GAP: usize = 24;
    let pictures: Vec<Rgba> = shots.iter().filter_map(|(_, file)| read_png(file).ok()).map(|picture| shrink(&picture, CELL)).collect();
    if pictures.is_empty() {
        return Err("no shots to lay out".into());
    }
    let cell_height = pictures.iter().map(|picture| picture.height).max().unwrap_or(0);
    let rows = pictures.len().div_ceil(columns);
    let width = columns.min(pictures.len()) * (CELL + GAP) + GAP;
    let height = rows * (cell_height + GAP) + GAP;
    let mut sheet: Vec<u8> = [0x16, 0x16, 0x1a, 0xff].repeat(width * height);
    for (n, picture) in pictures.iter().enumerate() {
        let (left, top) = (GAP + (n % columns) * (CELL + GAP), GAP + (n / columns) * (cell_height + GAP));
        for y in 0..picture.height {
            let from = y * picture.width * 4;
            let to = ((top + y) * width + left) * 4;
            sheet[to..to + picture.width * 4].copy_from_slice(&picture.pixels[from..from + picture.width * 4]);
        }
    }
    let mut encoder = png::Encoder::new(std::fs::File::create(file).map_err(|why| why.to_string())?, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|why| why.to_string())?;
    writer.write_image_data(&sheet).map_err(|why| why.to_string())
}

/// The gallery's page: each group's shots with their names.
fn index(title: &str, shots: &[(Page, PathBuf)]) -> String {
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut body = String::new();
    let mut group = None::<&str>;
    for (page, file) in shots {
        if group != Some(page.group.as_str()) {
            if group.is_some() {
                body.push_str("</div>");
            }
            body.push_str(&format!("<h2>{}</h2><div class=row>", escape(&page.group)));
            group = Some(&page.group);
        }
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        body.push_str(&format!("<figure><img src=\"{}\" loading=lazy><figcaption>{}<small>{}</small></figcaption></figure>", escape(&name), escape(&page.name), escape(&page.at)));
    }
    body.push_str("</div>");
    let value: Value = json!(title);
    format!(
        "<!doctype html><meta charset=utf-8><title>{}</title><style>body{{margin:0;padding:24px;background:#111114;color:#ededf0;font:14px system-ui}}h1{{font-size:20px}}h2{{font-size:15px;color:#9a9aa3;margin:28px 0 12px}}.row{{display:flex;flex-wrap:wrap;gap:20px}}figure{{margin:0;width:201px}}img{{width:201px;border-radius:14px;display:block;background:#000}}figcaption{{margin-top:8px;font-weight:650}}small{{display:block;color:#6d6d76;font-weight:400;word-break:break-all}}</style><h1>{}</h1>{body}",
        escape(value.as_str().unwrap_or_default()),
        escape(value.as_str().unwrap_or_default())
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_list_is_pages_in_groups() {
        let pages = super::pages("# a comment\n## Ignition\nSynced | setlist=a,tab=ignition,ignition=synced\n\nRealtime | realtime\n");
        assert_eq!(pages.len(), 2);
        assert_eq!((pages[0].group.as_str(), pages[0].name.as_str(), pages[0].at.as_str()), ("Ignition", "Synced", "setlist=a,tab=ignition,ignition=synced"));
        assert_eq!(super::slug("Ignition · Synced"), "ignition-synced");
    }
}
