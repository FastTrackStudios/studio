//! A pack's README gallery, arranged from the pictures the showcase made
//! (`showcase stills --theme <t> --out <pack>/gallery`, and its
//! interaction clips under `gallery/clips`). This module draws nothing: it
//! lays out what's there, between `<!-- gallery -->` and
//! `<!-- /gallery -->`: a hero image, then the TCP, the arrangement, the
//! mixer, the MIDI editor and the transport, each with its themes side by
//! side, a "not yet" line where a shot isn't there, and the gestures.

use std::fmt::Write as _;
use std::path::Path;

/// The README's sections: a title and the shots (by file stem) it holds.
pub const SECTIONS: &[(&str, &[&str])] = &[
    ("Track panel (TCP)", &["tcp"]),
    (
        "Arrangement",
        &[
            "arrangement",
            "arrangement-with-automation",
            "arrangement-with-comping-lanes",
            "arrangement-with-tempo-and-time-signature-changes",
        ],
    ),
    ("Mixer", &["mixer"]),
    ("MIDI editor", &["midi-editor"]),
    ("Transport and progress bar", &["transport-and-progress"]),
];

/// Why a section's shot isn't there, when none of its themes has it.
pub const NOT_YET: &[(&str, &str)] = &[(
    "midi-editor",
    "Studio has the MIDI editor's view model (its hues are this pack's `editor.*` tokens, set and audited) and no editor view to draw yet",
)];

/// One theme's column: its folder under `gallery/` and its heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub folder: String,
    pub label: String,
}

impl Column {
    /// `folder=Label`, or a bare folder (its own label).
    #[must_use]
    pub fn parse(text: &str) -> Column {
        match text.split_once('=') {
            Some((folder, label)) => Column {
                folder: folder.into(),
                label: label.into(),
            },
            None => Column {
                folder: text.into(),
                label: text.into(),
            },
        }
    }
}

fn title(stem: &str) -> String {
    if stem == "tcp" {
        return "Track panel".into();
    }
    let words = stem.replace('-', " ");
    let mut chars = words.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn kib(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len().div_ceil(1024))
}

fn png_size(path: &Path) -> Option<(u32, u32)> {
    let bytes = std::fs::read(path).ok()?;
    let at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    Some((at(16)?, at(20)?))
}

/// The gallery section for the pack in `pack`, its themes `columns`.
#[must_use]
pub fn section(pack: &Path, columns: &[Column]) -> String {
    let gallery = pack.join("gallery");
    let shot = |column: &Column, stem: &str| gallery.join(&column.folder).join(format!("{stem}.png"));
    let has = |column: &Column, stem: &str| shot(column, stem).is_file();
    let width = if columns.len() > 1 { 480 } else { 960 };
    let mut out = String::from("## Gallery\n\n");
    let _ = writeln!(
        out,
        "Every picture is drawn by Studio's own views (the showcase: `just theme-gallery <this folder>` in a Studio checkout); regenerate rather than edit.\n"
    );
    // The hero: the whole arrangement in the first theme.
    if let Some(first) = columns.iter().find(|c| has(c, "arrangement")) {
        let _ = writeln!(
            out,
            "<p align=\"center\"><img src=\"gallery/{}/arrangement.png\" width=\"960\" alt=\"The arrangement, {}\"></p>\n",
            first.folder, first.label
        );
    }
    let mut sizes: Vec<(String, (u32, u32), u64)> = Vec::new();
    for (heading, stems) in SECTIONS {
        let _ = writeln!(out, "### {heading}\n");
        let present: Vec<&str> = stems.iter().copied().filter(|stem| columns.iter().any(|c| has(c, stem))).collect();
        let missing: Vec<&str> = stems.iter().copied().filter(|stem| !present.contains(stem)).collect();
        if present.is_empty() {
            let why = stems
                .iter()
                .find_map(|stem| NOT_YET.iter().find(|(s, _)| s == stem).map(|(_, why)| *why))
                .unwrap_or("no shot of it yet");
            let _ = writeln!(out, "*Not yet:* {why}.\n");
            continue;
        }
        for stem in &missing {
            let _ = writeln!(out, "*Not yet:* {} (the showcase has no shot of it yet).\n", title(stem));
        }
        for stem in present {
            if stems.len() > 1 {
                let _ = writeln!(out, "**{}**\n", title(stem));
            }
            let _ = writeln!(
                out,
                "| {} |\n|{}",
                columns.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" | "),
                "---|".repeat(columns.len())
            );
            let cells: Vec<String> = columns
                .iter()
                .map(|c| {
                    if has(c, stem) {
                        format!(
                            "<a href=\"gallery/{0}/{1}.png\"><img src=\"gallery/{0}/{1}.png\" width=\"{width}\" alt=\"{2}, {3}\"></a>",
                            c.folder,
                            stem,
                            title(stem),
                            c.label
                        )
                    } else {
                        "*not taken*".into()
                    }
                })
                .collect();
            let _ = writeln!(out, "| {} |\n", cells.join(" | "));
            if let Some(c) = columns.iter().find(|c| has(c, stem)) {
                let largest = columns.iter().filter_map(|c| kib(&shot(c, stem))).max().unwrap_or(0);
                sizes.push((format!("{stem}.png"), png_size(&shot(c, stem)).unwrap_or((0, 0)), largest));
            }
        }
    }
    // The gestures: one small clip each, the themes side by side.
    let clips = gallery.join("clips");
    let mut gestures: Vec<String> = columns
        .first()
        .and_then(|c| std::fs::read_dir(clips.join(&c.folder)).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".gif")).map(str::to_owned))
        .collect();
    gestures.sort();
    if gestures.is_empty() {
        let _ = writeln!(
            out,
            "### Arrangement, gesture by gesture\n\n*Not yet:* the showcase's clip of each gesture, in this pack's themes.\n"
        );
    } else {
        let _ = writeln!(out, "### Arrangement, gesture by gesture\n");
        let _ = writeln!(
            out,
            "<details><summary>{} clips, one per pointer gesture (the showcase's interactions)</summary>\n",
            gestures.len()
        );
        let _ = writeln!(
            out,
            "| gesture | {} |\n|---|{}",
            columns.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" | "),
            "---|".repeat(columns.len())
        );
        for gesture in &gestures {
            let cells: Vec<String> = columns
                .iter()
                .map(|c| {
                    if clips.join(&c.folder).join(format!("{gesture}.gif")).is_file() {
                        format!(
                            "<img src=\"gallery/clips/{}/{gesture}.gif\" width=\"320\" alt=\"{}, {}\">",
                            c.folder,
                            title(gesture),
                            c.label
                        )
                    } else {
                        "*not taken*".into()
                    }
                })
                .collect();
            let _ = writeln!(out, "| {} | {} |", title(gesture), cells.join(" | "));
        }
        let _ = writeln!(out, "\n</details>\n");
    }
    let _ = writeln!(
        out,
        "**Sizes.** Each still is drawn at the size below and shown at {width} px wide (click for full size):\n"
    );
    for (file, (w, h), size) in &sizes {
        let _ = writeln!(out, "- `{file}`: {w}×{h}, at most {size} KiB");
    }
    if !gestures.is_empty() {
        let largest = columns
            .iter()
            .flat_map(|c| {
                gestures
                    .iter()
                    .filter_map(|g| kib(&clips.join(&c.folder).join(format!("{g}.gif"))))
                    .collect::<Vec<_>>()
            })
            .max()
            .unwrap_or(0);
        let _ = writeln!(out, "- each gesture clip: a GIF at most {largest} KiB, shown at 320 px");
    }
    out.push('\n');
    out
}

/// `text` (a README) with its gallery section replaced by `section`, or
/// put after the title's paragraph when it has none.
#[must_use]
pub fn place(text: &str, section: &str) -> String {
    let (start, end) = ("<!-- gallery -->", "<!-- /gallery -->");
    match (text.find(start), text.find(end)) {
        (Some(a), Some(b)) if a < b => format!("{}{start}\n{section}{}", &text[..a], &text[b..]),
        _ => {
            let at = text.find("\n## ").map_or(text.len(), |i| i + 1);
            format!("{}{start}\n{section}{end}\n\n{}", &text[..at], &text[at..])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_is_laid_out_by_section_with_a_not_yet_line_and_replaced_in_place() {
        let pack = std::env::temp_dir().join(format!("readme-{}", std::process::id()));
        for folder in ["dark", "light"] {
            std::fs::create_dir_all(pack.join("gallery").join(folder)).unwrap();
            for stem in ["tcp", "arrangement", "mixer"] {
                std::fs::write(pack.join("gallery").join(folder).join(format!("{stem}.png")), b"not a png").unwrap();
            }
        }
        let columns = [Column::parse("dark=Dark"), Column::parse("light=Light")];
        let made = section(&pack, &columns);
        std::fs::remove_dir_all(&pack).unwrap();
        assert!(made.contains("gallery/dark/arrangement.png\" width=\"960\""), "the hero: {made}");
        assert!(made.contains("| Dark | Light |"), "side by side: {made}");
        assert!(
            made.contains("### MIDI editor\n\n*Not yet:* Studio has the MIDI editor's view model"),
            "{made}"
        );
        assert!(
            made.contains("### Transport and progress bar\n\n*Not yet:* no shot of it yet"),
            "{made}"
        );
        let readme = place("# Pack\n\nWhat it is.\n\n## Use\n", &made);
        assert!(
            readme.starts_with("# Pack\n\nWhat it is.\n\n<!-- gallery -->\n## Gallery"),
            "{readme}"
        );
        assert_eq!(
            place(&readme, "again\n"),
            "# Pack\n\nWhat it is.\n\n<!-- gallery -->\nagain\n<!-- /gallery -->\n\n## Use\n"
        );
    }
}
