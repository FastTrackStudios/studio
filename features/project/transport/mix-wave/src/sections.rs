//! The visible part of the section bar, in the wave's coordinates.
use progress_view_model::{Song, current, label, short};

use crate::glide::{EDGE, View};

pub(crate) struct Span<'a> {
    pub left: f64,
    pub right: f64,
    pub colour: &'a str,
    pub title: String,
    pub current: bool,
    pub start: f64,
}

/// Clip to the window first, so the name of a long section stays in sight.
pub(crate) fn visible<'a>(song: &'a Song, view: &View, fallback: &'a str) -> Vec<Span<'a>> {
    let now = current(song, view.at());
    song.sections
        .iter()
        .enumerate()
        .filter_map(|(n, section)| {
            let left = view.x(section.start).max(0.);
            let right = view.x(section.end).min(view.width());
            if right <= left {
                return None;
            }
            let width = right - left;
            let name = &section.name;
            let title = label(name, 1., width).map(str::to_owned).unwrap_or_else(|| {
                let brief = short(name);
                label(&brief, 1., width).unwrap_or("").to_owned()
            });
            let colour = if section.colour == progress_view_model::NO_COLOUR {
                fallback
            } else {
                &section.colour
            };
            Some(Span {
                left,
                right,
                colour,
                title,
                current: now == Some(n),
                start: section.start,
            })
        })
        .collect()
}

/// Each boundary has two stops at the same pixel. Colours change sharply,
/// even inside the fade at either edge and directly under the playhead.
pub(crate) fn stops<'a>(spans: &[Span<'a>], view: &View) -> Vec<(f64, &'a str, f64)> {
    let mut stops = Vec::new();
    let width = view.width().max(1.);
    let mut run = |left: f64, right: f64, colour| {
        if left >= right {
            return;
        }
        for (start, end, alpha) in [(0., EDGE, 1.), (EDGE, 0.5, 1.), (0.5, 1. - EDGE, 0.43), (1. - EDGE, 1., 0.43)] {
            let a = (left / width).max(start);
            let b = (right / width).min(end);
            if a < b {
                for at in [a, b] {
                    stops.push((at, colour, alpha * view.fade(at * width)));
                }
            }
        }
    };
    let mut end: f64 = 0.;
    for span in spans {
        run(end, span.left, "#fff");
        run(end.max(span.left), span.right, span.colour);
        end = end.max(span.right);
    }
    run(end, width, "#fff");
    stops
}

#[cfg(test)]
mod tests {
    use super::*;
    use progress_view_model::Section;

    #[test]
    fn both_sides_of_a_boundary_keep_their_colour() {
        let view = View::new((0., 90.), 30., 400., 10.);
        let section = |start, end, colour: &str| Section {
            name: "Chorus".into(),
            colour: colour.into(),
            start,
            end,
            from: start / 90.,
            to: end / 90.,
            bars: vec![],
        };
        let song = Song {
            sections: vec![
                section(0., 30., "#123456"),
                section(30., 33., progress_view_model::NO_COLOUR),
                section(60., 90., "#fff"),
            ],
            ..Default::default()
        };
        let spans = visible(&song, &view, "#abcdef");
        assert_eq!(spans.len(), 2);
        assert!(spans[1].current);
        assert_eq!(spans[0].title, "Chorus");
        assert_eq!(spans[1].title, short("Chorus"));
        let stops = stops(&spans, &view);
        assert!(stops.contains(&(0.5, "#123456", 1.)));
        assert!(stops.contains(&(0.5, "#abcdef", 0.43)));
        assert_eq!(stops.last().unwrap().2, 0.);
    }
}
