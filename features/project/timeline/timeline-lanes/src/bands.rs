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
    /// Drawn faint: a key's name in the chords' lane, a chord carried on.
    pub faint: bool,
    /// Drawn only where it meets nothing else on its band (a chord's name
    /// repeated where it carries on into a bar).
    pub yields: bool,
}

impl Chip {
    #[must_use]
    pub fn says(text: impl Into<String>) -> Chip {
        Chip {
            text: text.into(),
            ..Chip::default()
        }
    }

    /// `text` drawn faint.
    #[must_use]
    pub fn faint(text: impl Into<String>) -> Chip {
        Chip {
            faint: true,
            ..Chip::says(text)
        }
    }

    /// `text` repeated faint where it carries on, drawn only where there's room.
    #[must_use]
    pub fn repeat(text: impl Into<String>) -> Chip {
        Chip {
            yields: true,
            ..Chip::faint(text)
        }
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
    /// Kept when the ruler is condensed, while it has chips: every band
    /// kept is drawn in one lane under the regions and markers (Logic's
    /// chord lane, its key and its chords).
    pub condensed: bool,
}

impl Chips {
    /// Whether it shows with the ruler condensed.
    #[must_use]
    pub fn shown_condensed(&self) -> bool {
        self.condensed && !self.chips.is_empty()
    }
}

/// What the bands show.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub regions: &'a [Region],
    pub markers: &'a [Marker],
    pub tempo: &'a [Tempo],
    /// Bands after the tempo band, in order.
    pub more: &'a [Chips],
    /// The ruler condensed: the regions and markers bands, and those of
    /// `more` kept condensed ([`Chips::condensed`]: the key and the chords)
    /// as one lane, the tempo band and the rest shut (Logic's global
    /// tracks, folded).
    pub compact: bool,
}

/// Condensed, the sections, the markers and the key changes share one lane
/// (Logic's ruler, the owner, 2026-12-15), never taller than one row as
/// tall as the bar numbers' (a band is): the condensed ruler is two small
/// lanes alike. Where a marker or a key change falls on a section's start
/// ([`hangs`]) the section keeps its name in the lane and the marker its
/// flag, its name hung just under the ruler, over the tracks (`band.tag`).
pub const ONE_ROW: f64 = 1.0;

/// Two times this close (seconds) are one place.
const SAME: f64 = 1e-3;

/// Condensed, whether any name hangs under the ruler: some marker that has
/// one or key change of `shown` falls where a section starts ([`Meets`]).
#[must_use]
pub fn hangs(shown: &Shown<'_>) -> bool {
    let meets = Meets::of(shown);
    shown
        .markers
        .iter()
        .filter(|marker| !marker.name.trim().is_empty())
        .map(|marker| marker.at)
        .chain(condensed_chips(shown).map(|(_, at, _)| at))
        .any(|at| meets.place(at))
}

/// How wide a name hung under the ruler is (`band.tag`, 9 px semibold):
/// about 5.4 px a character, a capital 7, and its inset.
#[must_use]
pub fn tag_width(text: &str) -> f64 {
    let wide = |c: char| if c.is_uppercase() { 7.0 } else { 5.4 };
    text.chars().map(wide).sum::<f64>() + 12.0
}

/// Whether `width` px of a section on screen say its whole name
/// (`band.region`, 10 px semibold, 4 px in); no name always is.
#[must_use]
pub fn says_whole(name: &str, width: f64) -> bool {
    name.is_empty() || (tag_width(name) - 12.0) * 10.0 / 9.0 + 5.0 <= width
}

/// The regions the lanes draw: condensed, the sections, not a region that
/// holds others (the song's, from its start to its end, under them: Logic's
/// ruler shows the sections); open, every one.
fn drawn_regions<'a>(shown: &'a Shown<'_>) -> impl Iterator<Item = &'a Region> {
    let holds = |outer: &Region, inner: &Region| {
        !std::ptr::eq(outer, inner)
            && inner.start >= outer.start - SAME
            && inner.end <= outer.end + SAME
            && inner.end - inner.start < outer.end - outer.start
    };
    shown
        .regions
        .iter()
        .filter(move |region| !shown.compact || !shown.regions.iter().any(|inner| holds(region, inner)))
}

/// Condensed, the sections' starts: a marker or key change on one hangs
/// its name under the ruler, and everywhere else names sit side by side in
/// the lane.
struct Meets {
    starts: Vec<f64>,
}

impl Meets {
    fn of(shown: &Shown<'_>) -> Meets {
        let starts = if shown.compact {
            drawn_regions(shown).map(|region| region.start).collect()
        } else {
            Vec::new()
        };
        Meets { starts }
    }

    /// A marker or key change at `at` is on a section's start.
    fn place(&self, at: f64) -> bool {
        self.starts.iter().any(|start| (at - start).abs() < SAME)
    }
}

/// Condensed, the chips drawn in the merged lane, with their band: each
/// condensed band's but its first (the song's opening key: only its
/// changes are drawn).
fn condensed_chips<'a>(shown: &'a Shown<'_>) -> impl Iterator<Item = (&'a Chips, f64, &'a Chip)> {
    shown
        .more
        .iter()
        .filter(|band| band.shown_condensed())
        .flat_map(|band| band.chips.iter().skip(1).map(move |(at, chip)| (band, *at, chip)))
}

/// How tall the bands `shown` draws are, in bands: regions and markers,
/// and when it isn't compact the tempo band and the rest; compact, the one
/// merged lane ([`ONE_ROW`]), whatever's in it.
#[must_use]
pub fn count(shown: &Shown<'_>) -> f64 {
    if shown.compact { ONE_ROW } else { 3.0 + shown.more.len() as f64 }
}

/// How wide a chip is for its text: about 6 px a character at the pages'
/// 9 px semibold, and its padding (a chip being typed has room for its
/// caret).
#[must_use]
pub fn chip_width(text: &str, typing: bool) -> f64 {
    // 9 px semibold: about 7 px a character at most, and its 4 px inset each side.
    text.chars().count() as f64 * 7.0 + 12.0 + if typing { 6.0 } else { 0.0 }
}

/// How far a marker's page reaches, for its flag and name.
const MARKER_W: f64 = 160.0;
/// How far after its tempo a meter's chip is drawn, at least.
pub const METER_AFTER: f64 = 30.0;

/// How far after the chip saying `tempo` its meter's is drawn: further on
/// after a tempo with decimals (127.5), whose end it would cover.
#[must_use]
pub fn meter_after(tempo: &str) -> f64 {
    METER_AFTER.max(chip_width(tempo, false) - 3.0)
}

/// The bands, `top` the first one's and each `height` tall, and what's on
/// them.
#[must_use]
pub fn bands(look: &Look, shown: &Shown<'_>, top: f64, height: f64) -> (Vec<Band>, Vec<BandMark>, Vec<Drop>) {
    let tempo: &[Tempo] = if shown.compact { &[] } else { shown.tempo };
    // Condensed: one lane of everything (sections, markers, key changes),
    // a name hung under the ruler where they meet. Open: a band each.
    let meets = Meets::of(shown);
    let marker_band = if shown.compact { 0 } else { 1 };
    let bands = if shown.compact {
        vec![Band {
            top,
            height: height * count(shown),
            values: Values::new().text("band.label", ""),
            key: key_of(("band", "merged")),
        }]
    } else {
        ["Regions", "Markers", "Tempo"]
            .into_iter()
            .chain(shown.more.iter().map(|band| band.name))
            .enumerate()
            .map(|(n, name)| Band {
                top: top + n as f64 * height,
                height,
                values: Values::new().text("band.label", name),
                key: key_of(("band", name, n)),
            })
            .collect()
    };
    let mut marks = Vec::new();
    let mut drops = Vec::new();
    let accent = ::theme::pages::paint_of(look.chrome.accent);
    let plain = ::theme::pages::paint_of(look.ruler.marker);
    let mark_values = |label: &str, colour: Option<u32>| {
        Values::new()
            .text("marker.label", label)
            .flag("marker.has_color", colour.is_some())
            .color("marker.color", colour.map_or(look.ruler.marker, rgb))
    };
    for region in drawn_regions(shown) {
        let (start, end) = (region.start, region.end);
        marks.push(BandMark {
            band: 0,
            start,
            nudge: 0.0,
            end: Some(end),
            width: 0.0,
            page: "band.region",
            key: key_of(("region", &region.name, region.colour)),
            values: mark_values(&region.name, region.colour),
            yields: false,
        });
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
        let named: Vec<&str> = names.into_iter().filter(|name| !name.trim().is_empty()).collect();
        let label = named.join(" · ");
        // On a section's start, its flag alone, its name (if it has one)
        // hung under the ruler.
        let hangs = !label.is_empty() && meets.place(at);
        let values = mark_values(&label, color)
            .flag("marker.hangs", hangs)
            .num("tag.width", tag_width(&label));
        marks.push(BandMark {
            band: marker_band,
            start: at,
            nudge: 0.0,
            end: None,
            width: MARKER_W,
            page: "band.marker",
            key: key_of(("marker", &label, color, hangs)),
            values,
            yields: false,
        });
        let tint = color.map_or(plain, |c| ::theme::pages::paint_of(rgb(c)));
        drops.push((marker_band, true, at, tint.multiply_alpha(0.7)));
    }
    let mut chip = |band: usize, page: &'static str, at: f64, nudge: f64, chip: &Chip| {
        // On a section's start, hung under the ruler as a marker's name is.
        let hangs = meets.place(at);
        let values = Values::new()
            .text("mark.text", &chip.text)
            .flag("mark.typing", chip.typing)
            .flag("mark.faint", chip.faint)
            .flag("marker.hangs", hangs)
            .text("marker.label", &chip.text)
            .num("tag.width", tag_width(&chip.text));
        marks.push(BandMark {
            band,
            start: at,
            nudge,
            end: None,
            width: chip_width(&chip.text, chip.typing),
            page,
            key: key_of((page, &chip.text, chip.typing, chip.faint, hangs)),
            values,
            yields: chip.yields,
        });
    };
    for mark in tempo {
        chip(2, "band.tempo", mark.at, 0.0, &mark.tempo);
        chip(2, "band.signature", mark.at, meter_after(&mark.tempo.text), &mark.meter);
    }
    if shown.compact {
        // Condensed, the key's changes in the merged lane, with the markers.
        for (band, at, one) in condensed_chips(shown) {
            chip(0, band.page, at, 0.0, one);
        }
    } else {
        // Chips at one time in one band are laid one after another, never
        // over each other.
        let mut laid: Vec<(usize, f64, f64)> = Vec::new();
        for (n, band) in shown.more.iter().enumerate() {
            let lane = 3 + n;
            for (at, one) in &band.chips {
                let nudge = laid
                    .iter()
                    .filter(|(on, there, _)| *on == lane && (there - at).abs() < 1e-6)
                    .map(|(.., width)| width + 2.0)
                    .sum();
                laid.push((lane, *at, chip_width(&one.text, one.typing)));
                chip(lane, band.page, *at, nudge, one);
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
        Region {
            name: name.into(),
            start,
            end,
            colour: None,
        }
    }

    fn marker(at: f64, name: &str, colour: Option<u32>) -> Marker {
        Marker {
            name: name.into(),
            at,
            colour,
        }
    }

    #[test]
    fn markers_at_one_place_are_one_mark_with_their_names_joined() {
        let markers = [
            marker(0.0, "COUNT-IN", None),
            marker(0.0, "=START", None),
            marker(5.6, "SONGSTART", None),
        ];
        let shown = Shown {
            regions: &[],
            markers: &markers,
            tempo: &[],
            more: &[],
            compact: false,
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
        let markers = [marker(6.0, "Chorus hit", Some(0xff0000))];
        let shown = Shown {
            regions: &regions,
            markers: &markers,
            tempo: &[],
            more: &[],
            compact: false,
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
    fn a_tempo_draws_its_meter_beside_it_and_more_bands_follow_the_tempo_band() {
        let tempo = [Tempo {
            at: 2.0,
            tempo: Chip::says("120"),
            meter: Chip {
                text: "7/".into(),
                typing: true,
                ..Chip::default()
            },
        }];
        let more = [Chips {
            name: "Key",
            page: "band.key",
            chips: vec![(0.0, Chip::says("Eb"))],
            condensed: false,
        }];
        let shown = Shown {
            regions: &[],
            markers: &[],
            tempo: &tempo,
            more: &more,
            compact: false,
        };
        let (bands, marks, _) = bands(&Look::fts(), &shown, 0.0, 16.0);
        assert_eq!((bands.len(), count(&shown)), (4, 4.0));
        let placed: Vec<(usize, &str, f64, f64)> = marks.iter().map(|m| (m.band, m.page, m.nudge, m.width)).collect();
        assert_eq!(
            placed,
            [
                (2, "band.tempo", 0.0, chip_width("120", false)),
                (2, "band.signature", METER_AFTER, chip_width("7/", true)),
                (3, "band.key", 0.0, chip_width("Eb", false))
            ]
        );
    }

    #[test]
    fn a_meter_stands_clear_of_a_tempo_with_decimals() {
        assert_eq!(meter_after("120"), METER_AFTER);
        let tempo = [Tempo {
            at: 0.0,
            tempo: Chip::says("127.5"),
            meter: Chip::says("4/4"),
        }];
        let shown = Shown {
            regions: &[],
            markers: &[],
            tempo: &tempo,
            more: &[],
            compact: false,
        };
        let (_, marks, _) = bands(&Look::fts(), &shown, 0.0, 16.0);
        assert_eq!(marks[1].page, "band.signature");
        assert!(
            marks[1].nudge >= marks[0].width - 3.0,
            "{} px in: as close as after 120",
            marks[1].nudge
        );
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
            yields: false,
        }];
        assert_eq!(chip_at(&marks, 2, 1.2, 100.0), Some(0), "20 px into a 40 px chip");
        assert_eq!(chip_at(&marks, 2, 1.5, 100.0), None, "past it");
        assert_eq!(chip_at(&marks, 1, 1.2, 100.0), None, "another band");
    }

    #[test]
    fn a_compact_ruler_draws_the_sections_and_markers_side_by_side_in_one_row() {
        let look = Look::fts();
        let regions = [region("Verse", 0.0, 8.0)];
        let markers = [Marker {
            name: "Hit".into(),
            at: 4.0,
            colour: None,
        }];
        let tempo = [Tempo {
            at: 0.0,
            tempo: Chip::says("120"),
            meter: Chip::says("4/4"),
        }];
        let shown = Shown {
            regions: &regions,
            markers: &markers,
            tempo: &tempo,
            more: &[],
            compact: true,
        };
        assert!(!hangs(&shown), "the marker isn't where the section starts");
        assert_eq!(count(&shown), ONE_ROW);
        let (bands, marks, _) = bands(&look, &shown, 20.0, 20.0);
        assert_eq!(bands.len(), 1, "one lane: the sections with the markers");
        assert_eq!(
            bands[0].height,
            20.0 * ONE_ROW,
            "one row, a band tall: as tall as the bar numbers' (Logic's)"
        );
        assert!(
            marks.iter().all(|mark| mark.band == 0),
            "the section and the marker both in it; no tempo chips"
        );
        assert_eq!(count(&Shown { compact: false, ..shown }), 3.0);
    }

    #[test]
    fn a_compact_ruler_hangs_a_markers_name_under_it_only_where_it_falls_on_a_sections_start() {
        let regions = [region("Intro", 0.0, 8.0), region("Verse", 8.0, 16.0)];
        let on_start = [Marker {
            name: "Count-in".into(),
            at: 8.0,
            colour: None,
        }];
        let shown = Shown {
            regions: &regions,
            markers: &on_start,
            tempo: &[],
            more: &[],
            compact: true,
        };
        assert!(hangs(&shown));
        assert_eq!(count(&shown), ONE_ROW, "the lane no taller");
        let (bands, marks, _) = bands(&Look::fts(), &shown, 20.0, 20.0);
        assert_eq!(bands[0].height, 20.0);
        let hung: Vec<(&str, f64, bool)> = marks
            .iter()
            .map(|mark| (mark.page, mark.start, mark.values.flag_of("marker.hangs")))
            .collect();
        assert_eq!(
            hung,
            [("band.region", 0.0, false), ("band.region", 8.0, false), ("band.marker", 8.0, true)],
            "the sections named in the lane, the marker's name hung"
        );
        let inside = [Marker {
            name: "Hit".into(),
            at: 9.5,
            colour: None,
        }];
        assert!(
            !hangs(&Shown { markers: &inside, ..shown }),
            "a marker inside a section: side by side in the lane"
        );
    }

    #[test]
    fn a_compact_ruler_draws_the_sections_not_the_songs_region_under_them() {
        let regions = [
            region("Demo Song", 0.0, 32.0),
            region("Intro", 0.0, 8.0),
            region("Verse", 8.0, 32.0),
        ];
        let shown = Shown {
            regions: &regions,
            markers: &[],
            tempo: &[],
            more: &[],
            compact: true,
        };
        let (_, marks, _) = bands(&Look::fts(), &shown, 20.0, 20.0);
        let names: Vec<f64> = marks.iter().filter(|m| m.page == "band.region").map(|m| m.start).collect();
        assert_eq!(
            names,
            [0.0, 8.0],
            "the intro and the verse; the song's region holding them isn't drawn"
        );
        let (_, open, _) = bands(&Look::fts(), &Shown { compact: false, ..shown }, 20.0, 20.0);
        assert_eq!(open.iter().filter(|m| m.page == "band.region").count(), 3, "open, every region");
    }

    #[test]
    fn a_compact_ruler_draws_the_keys_changes_in_its_lane_but_not_the_opening_key() {
        let key = |chips: Vec<(f64, Chip)>| Chips {
            name: "Key",
            page: "band.key",
            chips,
            condensed: true,
        };
        let regions = [region("Intro", 0.0, 16.0), region("Chorus", 16.0, 32.0)];
        let more = [key(vec![(0.0, Chip::faint("C")), (20.0, Chip::faint("G"))])];
        let shown = Shown {
            regions: &regions,
            markers: &[],
            tempo: &[],
            more: &more,
            compact: true,
        };
        assert_eq!(count(&shown), ONE_ROW, "the opening key on bar 1 doesn't stack the lane");
        let (bands, marks, _) = bands(&Look::fts(), &shown, 20.0, 16.0);
        assert_eq!(bands.len(), 1, "no lane of its own");
        let keys: Vec<(usize, f64)> = marks.iter().filter(|m| m.page == "band.key").map(|m| (m.band, m.start)).collect();
        assert_eq!(keys, [(0, 20.0)], "its change alone, in the merged lane");
        let on_chorus = [key(vec![(0.0, Chip::faint("C")), (16.0, Chip::faint("G"))])];
        assert!(
            hangs(&Shown { more: &on_chorus, ..shown }),
            "a change on a section's start hangs its name"
        );
        let open = Shown { compact: false, ..shown };
        assert_eq!(count(&open), 4.0, "open, each its own band");
    }
}
