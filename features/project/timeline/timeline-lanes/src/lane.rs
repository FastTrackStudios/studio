//! The shared timeline's own small model: a song's bands and bars, and its
//! lanes, each a row of items, built into what the canvas paints
//! ([`arrangement_canvas::Lanes`]). It knows no tracks, charts or editing:
//! an app makes its lanes (Ignition's reference audio and lighting, or
//! Session's tracks) and hands them here.

use std::sync::Arc;

use ::theme::look::Look;
use ::theme::pages::Values;
use arrangement_canvas::{Fill, Head, Lanes, Row, Shown, Wave};
use song_base::SongBase;
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

use crate::bands::{Chip, Marker, Region, Tempo};
use crate::key_of;
use crate::painted::rgb;

/// What the bands over the lanes show, and the bars the grid and ruler
/// are drawn at.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Song {
    pub regions: Vec<Region>,
    pub markers: Vec<Marker>,
    pub tempo: Vec<Tempo>,
    /// Where each bar starts, seconds.
    pub bars: Vec<f64>,
    pub beats_per_bar: u32,
    /// Where it ends, seconds: how far the view scrolls.
    pub end: f64,
}

impl Song {
    /// A song's shared base as its bands: its sections on the regions band,
    /// its tempo map's points on the tempo band, and its bars (as far as
    /// the song and a minute on).
    #[must_use]
    pub fn of(base: &SongBase) -> Song {
        let regions = base
            .sections
            .iter()
            .map(|section| Region {
                name: section.name.clone(),
                start: section.start,
                end: section.end,
                colour: section.colour,
            })
            .collect();
        let until = base.end.max(base.sections.last().map_or(0.0, |section| section.end)) + 60.0;
        Song {
            regions,
            markers: Vec::new(),
            tempo: tempo_chips(&base.tempo),
            bars: bars(&base.tempo, until),
            beats_per_bar: base.tempo.signature_at(Seconds(0.0)).numerator.max(1),
            end: base.end,
        }
    }
}

/// The tempo band's chips: the song's own tempo and meter, then each point.
#[must_use]
pub fn tempo_chips(map: &TempoMap) -> Vec<Tempo> {
    let chip = |at: f64, bpm: f64, (numerator, denominator): (u32, u32)| Tempo {
        at,
        tempo: Chip::says(format!("{bpm:.0}")),
        meter: Chip::says(format!("{numerator}/{denominator}")),
    };
    let first = map.signature_at(Seconds(0.0));
    std::iter::once(chip(0.0, map.bpm, (first.numerator, first.denominator)))
        .chain(map.points().iter().map(|point| {
            let meter = map.signature_at(Seconds(point.at));
            chip(point.at, point.bpm, (meter.numerator, meter.denominator))
        }))
        .collect()
}

/// Where each bar of `map` starts, seconds, from the first to `until`.
#[must_use]
pub fn bars(map: &TempoMap, until: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for bar in 1.. {
        let at = map
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0;
        // A map that can't move on (no tempo) stops here.
        if at > until || out.last().is_some_and(|last: &f64| at <= *last) {
            break;
        }
        out.push(at);
    }
    out
}

/// A lane: a row of items under the bands, its name in the panel.
#[derive(Clone)]
pub struct Lane {
    pub name: String,
    pub height: f64,
    /// `0xRRGGBB`: its ground's tint, when it has one.
    pub colour: Option<u32>,
    /// In time order.
    pub items: Vec<Item>,
}

/// Something on a lane: a span drawn by a page of the look.
#[derive(Clone)]
pub struct Item {
    pub start: f64,
    pub length: f64,
    pub name: String,
    pub colour: Option<u32>,
    /// The page that draws it (`item.audio`, `item.lighting`).
    pub page: &'static str,
    pub muted: bool,
    /// What fills its page's slots, and what that depends on, as a number.
    pub fill: Option<(Fill, u64)>,
    /// Its audio, drawn in its page's `%peaks` slot.
    pub wave: Option<Arc<dyn Wave>>,
}

/// How tall the shared timeline's ruler and each band are, and how wide its
/// panel is, pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub ruler: f64,
    pub band: f64,
    pub panel: f64,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            ruler: 26.0,
            band: 18.0,
            panel: 160.0,
        }
    }
}

/// What the canvas paints for `song` and `lanes`, laid out by `layout`.
#[must_use]
pub fn lanes(look: &Look, song: &Song, lanes: &[Lane], layout: Layout) -> Lanes {
    let mut out = Lanes::empty(look.pages.clone());
    out.ink = ::theme::pages::paint_of(look.chrome.text);
    let shown = crate::bands::Shown {
        regions: &song.regions,
        markers: &song.markers,
        tempo: &song.tempo,
        more: &[],
        compact: false,
    };
    (out.bands, out.marks, out.drops) = crate::bands::bands(look, &shown, layout.ruler, layout.band);
    out.ruler = layout.ruler;
    out.top = layout.ruler + crate::bands::count(&shown) * layout.band;
    out.panel = layout.panel;
    (out.bars, out.bar_beats) = (song.bars.clone(), vec![song.beats_per_bar.max(1)]);
    let mut items = Vec::new();
    let mut top = 0.0;
    for (n, lane) in lanes.iter().enumerate() {
        let own = lane.colour.map(rgb);
        let values = Values::new()
            .color("track.color", look.track(own))
            .flag("track.has_color", own.is_some())
            .flag("track.selected", false)
            .color("track.tint", look.track(own))
            .flag("track.mute", false)
            .flag("lane.alt", n % 2 == 1);
        let head_values = Values::new().text("band.label", &lane.name);
        let head = Some(Head {
            strip: None,
            page: "band.head",
            key: key_of(head_values.key()),
            values: head_values,
            meter: None,
            at_height: None,
        });
        out.rows.push(Row {
            top,
            height: lane.height,
            page: "lane.track",
            key: key_of(values.key()),
            values,
            fill: None,
            head,
            layers: Vec::new(),
            follow: None,
            scales: true,
        });
        for item in &lane.items {
            let colour = item.colour.or(lane.colour).map(rgb);
            let values = Values::new()
                .text("item.name", &item.name)
                .flag("item.labelled", !item.name.is_empty())
                .color("item.color", colour.map_or(look.tracks.none, |c| look.track(Some(c))))
                .flag("item.selected", false)
                .flag("item.muted", item.muted)
                .flag("item.folder", false)
                .flag("item.in_lane", false)
                .flag("item.locked", false)
                .flag("item.offline", false)
                .num("item.fade_in", 0.0)
                .num("item.fade_out", 0.0)
                .flag("item.handles", false)
                .flag("item.loops", false)
                .num("item.loop_x", 0.0)
                .num("item.takes", 1.0)
                .num("item.take", 0.0);
            let key = key_of((values.key(), item.fill.as_ref().map(|(_, key)| *key)));
            items.push(Shown {
                row: n,
                start: item.start,
                length: item.length,
                page: item.page,
                values,
                fades: (0.0, 0.0),
                key,
                fill: item.fill.as_ref().map(|(fill, _)| fill.clone()),
                band: None,
                wave: item.wave.clone(),
                detail: None,
                run: None,
                plays: true,
                look: None,
                name: Arc::from(item.name.as_str()),
                // No selection here: nothing for the canvas to say of it.
                id: Arc::from(""),
            });
        }
        top += lane.height;
    }
    items.sort_by(|a, b| a.row.cmp(&b.row).then(a.start.total_cmp(&b.start)));
    out.items = Arc::new(items);
    out.join_runs();
    let colour = |c: ::theme::look::Color| ::theme::pages::paint_of(c);
    out.colours = arrangement_canvas::Colours {
        play: colour(look.arrange.playhead),
        edit: colour(look.arrange.edit_cursor),
        selection: colour(look.arrange.selection),
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempo_map::{TempoPoint, TimeSignature};

    fn base() -> SongBase {
        let section = |name: &str, start: f64, end: f64| song_base::Section {
            name: name.into(),
            colour: Some(0x3366ff),
            start,
            end,
        };
        SongBase {
            start: 0.0,
            end: 16.0,
            sections: vec![section("Verse", 0.0, 8.0), section("Chorus", 8.0, 16.0)],
            tempo: TempoMap::from_points(120.0, TimeSignature::new(4, 4), [TempoPoint::new(8.0, 60.0)]),
            reference: Vec::new(),
        }
    }

    #[test]
    fn a_songs_base_is_its_sections_tempo_and_bars() {
        let song = Song::of(&base());
        assert_eq!(
            song.regions.iter().map(|r| (r.name.as_str(), r.start, r.end)).collect::<Vec<_>>(),
            [("Verse", 0.0, 8.0), ("Chorus", 8.0, 16.0)]
        );
        let tempo: Vec<(f64, &str)> = song.tempo.iter().map(|t| (t.at, t.tempo.text.as_str())).collect();
        assert_eq!(tempo, [(0.0, "120"), (8.0, "60")]);
        // Two-second bars at 120, then four-second bars at 60 from 8 s.
        assert_eq!(song.bars[..6], [0.0, 2.0, 4.0, 6.0, 8.0, 12.0]);
        assert!(song.bars.last().is_some_and(|last| *last <= 76.0));
        assert_eq!(song.beats_per_bar, 4);
    }

    #[test]
    fn each_lane_is_a_row_under_the_bands_with_its_items_on_it_in_order() {
        let item = |start: f64, name: &str| Item {
            start,
            length: 1.0,
            name: name.into(),
            colour: None,
            page: "item.lighting",
            muted: false,
            fill: None,
            wave: None,
        };
        let made = [
            Lane {
                name: "Reference".into(),
                height: 60.0,
                colour: None,
                items: vec![item(0.0, "song.wav")],
            },
            Lane {
                name: "Looks".into(),
                height: 40.0,
                colour: Some(0xff8800),
                items: vec![item(4.0, "Wash"), item(1.0, "Blue")],
            },
        ];
        let layout = Layout::default();
        let painted = lanes(&Look::fts(), &Song::of(&base()), &made, layout);
        assert_eq!((painted.ruler, painted.top, painted.panel), (26.0, 26.0 + 3.0 * 18.0, 160.0));
        assert_eq!(
            painted.rows.iter().map(|row| (row.top, row.height)).collect::<Vec<_>>(),
            [(0.0, 60.0), (60.0, 40.0)]
        );
        assert_eq!(
            painted.items.iter().map(|item| (item.row, &*item.name)).collect::<Vec<_>>(),
            [(0, "song.wav"), (1, "Blue"), (1, "Wash")]
        );
        assert_eq!(painted.runs.len(), 3, "every item drawn");
        assert_eq!(painted.bands.len(), 3, "regions, markers, tempo");
    }
}
