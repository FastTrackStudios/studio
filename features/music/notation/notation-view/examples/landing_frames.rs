//! The charts Keyflow's landing page types (`web/site`), engraved at every
//! letter by the app's own engraver, as the JSON the page plays back: the
//! page itself loads no engraver. Run again when the charts or the engraving
//! change: `just keyflow-landing-frames`.
//!
//! Each element drawn is in the file once (`pieces`); a frame lists which are
//! on its page, as the change from the frame before. A text that doesn't read
//! (half a chord symbol) has no frame: the page holds the one before.

use std::collections::HashMap;
use std::io::Write as _;

use chord_chart::syntax::highlighting::{Highlighter, Renderer};
use notation_view::engraving::{Room, engrave};

/// The charts, in the old page's order: a plain pop chart reads as obvious,
/// and by the fourth there are pushes, hits and slashes.
const CHARTS: [&str; 4] = [
    "Midnight Dreams\n72bpm 4/4 #A\n\nVS\nA D F#m E\n\nCH\nD E A F#m\nD E C#m F#m\n\nBR\nF#m E D A/C#\n\nOUT\nA\n",
    "Autumn Leaves\n140bpm 4/4 #Bb\n\nVS\nCm7 F7 Bbmaj7 Ebmaj7\nAm7b5 D7 Gm //\n\nCH\nAm7b5 D7 Gm //\nCm7 F7 Bbmaj7 //\n\nOUT\nGm\n",
    "City Lights\n95bpm 4/4 #Cm\n\nVS\nCm9 Fm9 Bb13 Ebmaj7\nAbmaj7 G7#9 Cm9 //\n\nCH\nFm9 G7 Cm9 //\nAbmaj7 Bb9 Cm9 //\n\nBR\nAbmaj7 G7 Cm //\n\nOUT\nCm9\n",
    "Thriller\n120bpm 4/4 #Eb\n/push = triplet\n\nHITS\nr8t >Ab9_8t r8t r8t r8t >F9_8t r2\ns1\n\nIN\n>'Cm . . .\n\nVS\n>'F/C . Cm .\n\nCH\n>Cm/Eb / 'Eb /// | 'Eb / 'F/C / 'Cm // |\n'F/A //// | 'Fm9  ////\n\nINST\nCm . F6 // Abdim7 'Csus2\n",
];

/// The pieces in the file, and where each is.
#[derive(Default)]
struct Pieces {
    all: Vec<String>,
    at: HashMap<String, usize>,
}

impl Pieces {
    fn place(&mut self, svg: &str) -> usize {
        if let Some(at) = self.at.get(svg) {
            return *at;
        }
        self.all.push(svg.to_owned());
        self.at.insert(svg.to_owned(), self.all.len() - 1);
        self.all.len() - 1
    }
}

/// `now` as what of `was` stays at its start and at its end, and what is between.
fn change(was: &[usize], now: &[usize]) -> Vec<usize> {
    let start = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let end = was[start..]
        .iter()
        .rev()
        .zip(now[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut change = vec![start, end];
    change.extend(&now[start..now.len() - end]);
    change
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args().nth(1).ok_or("landing_frames <out.json>")?;
    let mut pieces = Pieces::default();
    let mut area = None;
    let mut charts = Vec::new();
    for text in CHARTS {
        let whole = engrave(text, 0, Room::FULL)?;
        if whole.pages.len() != 1 {
            return Err(format!("{} pages for the one the window holds: {text}", whole.pages.len()).into());
        }
        let (mut was, mut frames, mut lines) = (Vec::new(), Vec::new(), Vec::new());
        for typed in text.char_indices().map(|(at, _)| at).chain([text.len()]) {
            let prefix = &text[..typed];
            let line = prefix.rsplit('\n').next().unwrap_or_default();
            lines.push(Renderer::to_html_classes(line, &Highlighter::highlight_line(line)));
            // The layout may not take half a chart; the page holds the last one then too.
            let page = (!prefix.trim().is_empty())
                .then(|| {
                    std::panic::catch_unwind(|| engrave(prefix, 0, Room::FULL))
                        .ok()?
                        .ok()?
                        .pages
                        .first()
                        .cloned()
                })
                .flatten();
            frames.push(page.map(|page| {
                area = Some(page.area);
                let now: Vec<usize> = page.pieces.iter().map(|piece| pieces.place(&piece.svg)).collect();
                let change = change(&was, &now);
                was = now;
                change
            }));
        }
        println!(
            "{}: {} letters, {} frames",
            text.lines().next().unwrap_or_default(),
            frames.len(),
            frames.iter().flatten().count()
        );
        charts.push(serde_json::json!({ "text": text, "lines": lines, "frames": frames }));
    }
    let made = serde_json::json!({ "area": area, "pieces": pieces.all, "charts": charts });
    writeln!(std::fs::File::create(&out)?, "{made}")?;
    println!("{out}: {} pieces, {} bytes", pieces.all.len(), std::fs::metadata(&out)?.len());
    Ok(())
}
