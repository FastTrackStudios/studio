//! The bands under the ruler as the canvas paints them (old Studio's ruler
//! lanes, `views/arrangement/view/src/ruler/lanes.rs` on `main`): each
//! band's ground and name, the regions, markers and tempos on them, and any
//! further bands of chips an app adds (Session's key and chords), by the
//! pack's pages, and the lines regions' edges and markers drop through the
//! lanes.

use ::theme::look::Look;
use ::theme::pages::Values;
use arrangement_canvas::{Band, BandMark, Drop};

use crate::key_of;
use crate::painted::rgb;

/// A span on the regions band: a song's section.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// `0xRRGGBB`, when it has one.
    pub colour: Option<u32>,
}

/// A point on the markers band.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub name: String,
    pub at: f64,
    pub colour: Option<u32>,
}

/// What a chip says, and whether it's being typed (it has room for its
/// caret).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chip {
    pub text: String,
    pub typing: bool,
}

impl Chip {
    #[must_use]
    pub fn says(text: impl Into<String>) -> Chip {
        Chip { text: text.into(), typing: false }
    }
}

/// A tempo point on the tempo band: its tempo, and its meter beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tempo {
    pub at: f64,
    pub tempo: Chip,
    pub meter: Chip,
}

/// A band of chips under the tempo band (Session's key and chords): its
/// name, the page each chip is drawn by, and its chips in the order drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Chips {
    pub name: &'static str,
    pub page: &'static str,
    pub chips: Vec<(f64, Chip)>,
}

/// What the bands show.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub regions: &'a [Region],
    pub markers: &'a [Marker],
    pub tempo: &'a [Tempo],
    /// Bands after the tempo band, in order.
    pub more: &'a [Chips],
}

/// How many bands `shown` draws: regions, markers, tempo and the rest.
#[must_use]
pub fn count(shown: &Shown<'_>) -> usize {
    3 + shown.more.len()
}

/// How wide a chip is for its text: about 6 px a character at the pages'
/// 9 px semibold, and its padding (a chip being typed has room for its
/// caret).
#[must_use]
pub fn chip_width(text: &str, typing: bool) -> f64 {
    text.chars().count() as f64 * 6.0 + 10.0 + if typing { 6.0 } else { 0.0 }
}

/// How far a marker's page reaches, for its flag and name.
const MARKER_W: f64 = 160.0;
/// How far after its tempo a meter's chip is drawn.
pub const METER_AFTER: f64 = 30.0;

/// The bands, `top` the first one's and each `height` tall, and what's on
/// them.
#[must_use]
pub fn bands(look: &Look, shown: &Shown<'_>, top: f64, height: f64) -> (Vec<Band>, Vec<BandMark>, Vec<Drop>) {
    let names = ["Regions", "Markers", "Tempo"].into_iter().chain(shown.more.iter().map(|band| band.name));
    let bands = names
        .enumerate()
        .map(|(n, name)| Band { top: top + n as f64 * height, height, values: Values::new().text("band.label", name), key: key_of(("band", name)) })
        .collect();
    let mut marks = Vec::new();
    let mut drops = Vec::new();
    let accent = ::theme::pages::paint_of(look.chrome.accent);
    let ink = ::theme::pages::paint_of(look.ruler.ink);
    let mark_values = |label: &str, colour: Option<u32>| {
        Values::new().text("marker.label", label).flag("marker.has_color", colour.is_some()).color("marker.color", colour.map_or(look.ruler.marker, rgb))
    };
    for region in shown.regions {
        let (start, end) = (region.start, region.end);
        marks.push(BandMark { band: 0, start, nudge: 0.0, end: Some(end), width: 0.0, page: "band.region", key: key_of(("region", &region.name, region.colour)), values: mark_values(&region.name, region.colour) });
        let tint = region.colour.map_or(accent, |c| ::theme::pages::paint_of(rgb(c)));
        // A section's edges: its start clearer than its end (old Studio's).
        drops.push((0usize, true, start, tint.multiply_alpha(0.45)));
        drops.push((0, false, end, tint.multiply_alpha(0.3)));
    }
    // Markers at one place (a project's =START over its COUNT-IN): one
    // mark, their names joined, the first one's colour, instead of labels
    // drawn over one another.
    let mut together: Vec<(f64, Vec<&str>, Option<u32>)> = Vec::new();
    for marker in shown.markers {
        let at = marker.at;
        match together.iter_mut().find(|(there, _, _)| (there - at).abs() < 1e-6) {
            Some((_, names, _)) => names.push(&marker.name),
            None => together.push((at, vec![&marker.name], marker.colour)),
        }
    }
    for (at, names, color) in together {
        let label = names.join(" · ");
        marks.push(BandMark { band: 1, start: at, nudge: 0.0, end: None, width: MARKER_W, page: "band.marker", key: key_of(("marker", &label, color)), values: mark_values(&label, color) });
        let tint = color.map_or(ink, |c| ::theme::pages::paint_of(rgb(c)));
        drops.push((1, true, at, tint.multiply_alpha(0.7)));
    }
    let mut chip = |band: usize, page: &'static str, at: f64, nudge: f64, chip: &Chip| {
        let values = Values::new().text("mark.text", &chip.text).flag("mark.typing", chip.typing);
        marks.push(BandMark { band, start: at, nudge, end: None, width: chip_width(&chip.text, chip.typing), page, key: key_of((page, &chip.text, chip.typing)), values });
    };
    for mark in shown.tempo {
        chip(2, "band.tempo", mark.at, 0.0, &mark.tempo);
        chip(2, "band.signature", mark.at, METER_AFTER, &mark.meter);
    }
    for (n, band) in shown.more.iter().enumerate() {
        for (at, one) in &band.chips {
            chip(3 + n, band.page, *at, 0.0, one);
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
#[must_use]
pub fn chip_at(marks: &[BandMark], band: usize, seconds: f64, zoom: f64) -> Option<usize> {
    marks.iter().enumerate().rev().find_map(|(n, mark)| {
        let left = mark.start + mark.nudge / zoom.max(f64::EPSILON);
        (mark.band == band && mark.end.is_none() && seconds >= left && seconds <= left + mark.width / zoom.max(f64::EPSILON)).then_some(n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(name: &str, start: f64, end: f64) -> Region {
        Region { name: name.into(), start, end, colour: None }
    }

    fn marker(at: f64, name: &str, colour: Option<u32>) -> Marker {
        Marker { name: name.into(), at, colour }
    }

    #[test]
    fn markers_at_one_place_are_one_mark_with_their_names_joined() {
        let markers = [marker(0.0, "COUNT-IN", None), marker(0.0, "=START", None), marker(5.6, "SONGSTART", None)];
        let shown = Shown { regions: &[], markers: &markers, tempo: &[], more: &[] };
        let (_, marks, drops) = bands(&Look::fts(), &shown, 0.0, 16.0);
        let placed: Vec<(f64, String)> = marks.iter().filter(|m| m.page == "band.marker").map(|m| (m.start, m.values.static_key())).collect();
        assert_eq!(placed.len(), 2, "one mark a place: {placed:?}");
        assert!(placed[0].0 == 0.0 && placed[0].1.contains("COUNT-IN · =START"), "{placed:?}");
        assert!(placed[1].0 == 5.6 && placed[1].1.contains("SONGSTART"), "{placed:?}");
        assert_eq!(drops.iter().filter(|d| d.band == 1).count(), 2, "one drop line a place");
    }

    #[test]
    fn regions_and_markers_are_on_their_bands_with_their_names_and_drop_lines() {
        let look = Look::fts();
        let regions = [region("Verse 1", 4.0, 12.0)];
        let markers = [marker(6.0, "Chorus hit", Some(0xff0000))];
        let shown = Shown { regions: &regions, markers: &markers, tempo: &[], more: &[] };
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
    fn a_tempo_draws_its_meter_beside_it_and_more_bands_follow_the_tempo_band() {
        let tempo = [Tempo { at: 2.0, tempo: Chip::says("120"), meter: Chip { text: "7/".into(), typing: true } }];
        let more = [Chips { name: "Key", page: "band.key", chips: vec![(0.0, Chip::says("Eb"))] }];
        let shown = Shown { regions: &[], markers: &[], tempo: &tempo, more: &more };
        let (bands, marks, _) = bands(&Look::fts(), &shown, 0.0, 16.0);
        assert_eq!((bands.len(), count(&shown)), (4, 4));
        let placed: Vec<(usize, &str, f64, f64)> = marks.iter().map(|m| (m.band, m.page, m.nudge, m.width)).collect();
        assert_eq!(placed, [(2, "band.tempo", 0.0, chip_width("120", false)), (2, "band.signature", METER_AFTER, chip_width("7/", true)), (3, "band.key", 0.0, chip_width("Eb", false))]);
    }

    #[test]
    fn a_double_click_finds_the_chip_under_it_by_time() {
        let marks = vec![BandMark { band: 2, start: 1.0, nudge: 0.0, end: None, width: 40.0, page: "band.tempo", values: Values::new(), key: 0 }];
        assert_eq!(chip_at(&marks, 2, 1.2, 100.0), Some(0), "20 px into a 40 px chip");
        assert_eq!(chip_at(&marks, 2, 1.5, 100.0), None, "past it");
        assert_eq!(chip_at(&marks, 1, 1.2, 100.0), None, "another band");
    }
}
