//! The bands under the ruler as the canvas paints them (old Studio's ruler
//! lanes, `views/arrangement/view/src/ruler/lanes.rs` on `main`): each
//! band's ground and name, the regions, markers, tempos, meters, keys and
//! chords on them, by the pack's pages, and the lines regions' edges and
//! markers drop through the lanes.

use std::hash::{Hash as _, Hasher as _};

use ::theme::look::Look;
use ::theme::pages::Values;
use arrangement_canvas::{Band, BandMark, Drop};
use timeline_view_model::{MarkerRow, RegionRow, song_lanes};

use crate::painted::rgb;

/// A number that differs when any of `parts` does.
fn key_of(parts: impl std::hash::Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// What the bands show.
pub(crate) struct Shown<'a> {
    pub regions: &'a [RegionRow],
    pub markers: &'a [MarkerRow],
    pub tempo: &'a [song_lanes::TempoMark],
    pub keys: &'a [song_lanes::KeyMark],
    pub chords: &'a [song_lanes::ChordMark],
    /// A meter, tempo, key or chord being typed, and what's typed so far.
    pub retyping: Option<&'a song_lanes::Retyping>,
    pub key_and_chords: bool,
}

/// How wide a chip is for its text: about 6 px a character at the pages'
/// 9 px semibold, and its padding (a chip being typed has room for its
/// caret).
pub(crate) fn chip_width(text: &str, typing: bool) -> f64 {
    text.chars().count() as f64 * 6.0 + 10.0 + if typing { 6.0 } else { 0.0 }
}

/// How far a marker's page reaches, for its flag and name.
const MARKER_W: f64 = 160.0;
/// How far after its tempo a meter's chip is drawn.
const METER_AFTER: f64 = 30.0;

/// The bands, `top` the first one's and each `height` tall, and what's on
/// them.
pub(crate) fn bands(look: &Look, shown: &Shown<'_>, top: f64, height: f64) -> (Vec<Band>, Vec<BandMark>, Vec<Drop>) {
    let names: &[&str] = if shown.key_and_chords {
        &["Regions", "Markers", "Tempo", "Key", "Chords"]
    } else {
        &["Regions", "Markers", "Tempo"]
    };
    let bands = names
        .iter()
        .enumerate()
        .map(|(n, name)| Band {
            top: top + n as f64 * height,
            height,
            values: Values::new().text("band.label", name),
            key: key_of(("band", name)),
        })
        .collect();
    let mut marks = Vec::new();
    let mut drops = Vec::new();
    let accent = ::theme::pages::paint_of(look.chrome.accent);
    let ink = ::theme::pages::paint_of(look.ruler.ink);
    let mark_values = |label: &str, colour: Option<u32>| {
        Values::new()
            .text("marker.label", label)
            .flag("marker.has_color", colour.is_some())
            .color("marker.color", colour.map_or(look.ruler.marker, rgb))
    };
    for region in shown.regions {
        let (start, end) = (
            region.time_range.start.seconds().unwrap_or(0.0),
            region.time_range.end.seconds().unwrap_or(0.0),
        );
        marks.push(BandMark {
            band: 0,
            start,
            nudge: 0.0,
            end: Some(end),
            width: 0.0,
            page: "band.region",
            key: key_of(("region", &region.name, region.color)),
            values: mark_values(&region.name, region.color),
        });
        let tint = region.color.map_or(accent, |c| ::theme::pages::paint_of(rgb(c)));
        // A section's edges: its start clearer than its end (old Studio's).
        drops.push((0usize, true, start, tint.multiply_alpha(0.45)));
        drops.push((0, false, end, tint.multiply_alpha(0.3)));
    }
    // Markers at one place (a project's =START over its COUNT-IN): one
    // mark, their names joined, the first one's colour, instead of labels
    // drawn over one another.
    let mut together: Vec<(f64, Vec<&str>, Option<u32>)> = Vec::new();
    for marker in shown.markers {
        let at = marker.position.seconds().unwrap_or(0.0);
        match together.iter_mut().find(|(there, _, _)| (there - at).abs() < 1e-6) {
            Some((_, names, _)) => names.push(&marker.name),
            None => together.push((at, vec![&marker.name], marker.color)),
        }
    }
    for (at, names, color) in together {
        let label = names.join(" · ");
        marks.push(BandMark {
            band: 1,
            start: at,
            nudge: 0.0,
            end: None,
            width: MARKER_W,
            page: "band.marker",
            key: key_of(("marker", &label, color)),
            values: mark_values(&label, color),
        });
        let tint = color.map_or(ink, |c| ::theme::pages::paint_of(rgb(c)));
        drops.push((1, true, at, tint.multiply_alpha(0.7)));
    }
    let typed = |what: &song_lanes::Retype| shown.retyping.filter(|r| &r.what == what).map(|r| r.typed.clone());
    let mut chip = |band: usize, page: &'static str, at: f64, nudge: f64, text: String, typing: bool| {
        let values = Values::new().text("mark.text", &text).flag("mark.typing", typing);
        marks.push(BandMark {
            band,
            start: at,
            nudge,
            end: None,
            width: chip_width(&text, typing),
            page,
            key: key_of((page, &text, typing)),
            values,
        });
    };
    for mark in shown.tempo {
        let (bpm, bpm_typing) =
            typed(&song_lanes::Retype::Tempo { index: mark.index }).map_or_else(|| (format!("{:.0}", mark.bpm), false), |t| (t, true));
        let (meter, meter_typing) = typed(&song_lanes::Retype::Signature { index: mark.index }).map_or_else(
            || (format!("{}/{}", mark.signature.numerator, mark.signature.denominator), false),
            |t| (t, true),
        );
        chip(2, "band.tempo", mark.at, 0.0, bpm, bpm_typing);
        chip(2, "band.signature", mark.at, METER_AFTER, meter, meter_typing);
    }
    if shown.key_and_chords {
        for mark in shown.keys {
            chip(3, "band.key", mark.at, 0.0, mark.name.clone(), false);
        }
        for chord in shown.chords {
            chip(4, "band.chord", chord.start, 0.0, chord.name.clone(), false);
        }
        if let Some(retyping) = shown.retyping {
            match &retyping.what {
                song_lanes::Retype::Key { at } => chip(3, "band.key", *at, 0.0, retyping.typed.clone(), true),
                song_lanes::Retype::Chords => chip(4, "band.chord", 0.0, 0.0, retyping.typed.clone(), true),
                song_lanes::Retype::Chord { at, .. } => chip(4, "band.chord", *at, 0.0, retyping.typed.clone(), true),
                _ => {}
            }
        }
    }
    // Where two lines fall on one pixel the lower band's wins, and a start
    // beats an end: drawn in that order, the winner last.
    drops.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
    let drops = drops.into_iter().map(|(band, _, at, colour)| Drop { at, band, colour }).collect();
    (bands, marks, drops)
}

/// Which chip on a band is at `seconds` (`zoom` pixels a second): the last
/// drawn there, by its index in `marks`.
pub(crate) fn chip_at(marks: &[BandMark], band: usize, seconds: f64, zoom: f64) -> Option<usize> {
    marks.iter().enumerate().rev().find_map(|(n, mark)| {
        let left = mark.start + mark.nudge / zoom.max(f64::EPSILON);
        (mark.band == band && mark.end.is_none() && seconds >= left && seconds <= left + mark.width / zoom.max(f64::EPSILON)).then_some(n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use timeline_view_model::{MarkerRow, RegionRow, Seconds, TimeRange};

    fn region(name: &str, start: f64, end: f64) -> RegionRow {
        RegionRow {
            id: marker::MarkId(1),
            time_range: TimeRange {
                start: Seconds(start),
                end: Seconds(end),
            },
            name: name.into(),
            color: None,
            selected: false,
        }
    }

    #[test]
    fn markers_at_one_place_are_one_mark_with_their_names_joined() {
        let marker = |id: u64, at: f64, name: &str| MarkerRow {
            id: marker::MarkId(id),
            position: Seconds(at),
            name: name.into(),
            color: None,
            selected: false,
        };
        let markers = [marker(1, 0.0, "COUNT-IN"), marker(2, 0.0, "=START"), marker(3, 5.6, "SONGSTART")];
        let shown = Shown {
            regions: &[],
            markers: &markers,
            tempo: &[],
            keys: &[],
            chords: &[],
            retyping: None,
            key_and_chords: false,
        };
        let (_, marks, drops) = bands(&Look::fts(), &shown, 0.0, 16.0);
        let placed: Vec<(f64, String)> = marks
            .iter()
            .filter(|m| m.page == "band.marker")
            .map(|m| (m.start, m.values.static_key()))
            .collect();
        assert_eq!(placed.len(), 2, "one mark a place: {placed:?}");
        assert!(placed[0].0 == 0.0 && placed[0].1.contains("COUNT-IN · =START"), "{placed:?}");
        assert!(placed[1].0 == 5.6 && placed[1].1.contains("SONGSTART"), "{placed:?}");
        assert_eq!(drops.iter().filter(|d| d.band == 1).count(), 2, "one drop line a place");
    }

    #[test]
    fn regions_and_markers_are_on_their_bands_with_their_names_and_drop_lines() {
        let look = Look::fts();
        let regions = [region("Verse 1", 4.0, 12.0)];
        let markers = [MarkerRow {
            id: marker::MarkId(2),
            position: Seconds(6.0),
            name: "Chorus hit".into(),
            color: Some(0xff0000),
            selected: false,
        }];
        let shown = Shown {
            regions: &regions,
            markers: &markers,
            tempo: &[],
            keys: &[],
            chords: &[],
            retyping: None,
            key_and_chords: false,
        };
        let (bands, marks, drops) = bands(&look, &shown, 26.0, 20.0);
        assert_eq!(bands.len(), 3, "regions, markers, tempo");
        let named: Vec<(usize, &str, Option<f64>)> = marks.iter().map(|m| (m.band, m.page, m.end)).collect();
        assert_eq!(named, [(0, "band.region", Some(12.0)), (1, "band.marker", None)]);
        assert!(marks[0].values.named().contains(&"marker.label"));
        // The region's two edges on band 0, then the marker on band 1 (drawn last: it wins its pixel).
        let lines: Vec<(f64, usize)> = drops.iter().map(|d| (d.at, d.band)).collect();
        assert_eq!(lines, [(12.0, 0), (4.0, 0), (6.0, 1)]);
    }

    #[test]
    fn a_double_click_finds_the_chip_under_it_by_time() {
        let marks = vec![BandMark {
            band: 2,
            start: 1.0,
            nudge: 0.0,
            end: None,
            width: 40.0,
            page: "band.tempo",
            values: Values::new(),
            key: 0,
        }];
        assert_eq!(chip_at(&marks, 2, 1.2, 100.0), Some(0), "20 px into a 40 px chip");
        assert_eq!(chip_at(&marks, 2, 1.5, 100.0), None, "past it");
        assert_eq!(chip_at(&marks, 1, 1.2, 100.0), None, "another band");
    }
}
