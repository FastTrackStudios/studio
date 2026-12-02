//! What the lanes' canvas (`arrangement-canvas`) paints: each track's lane
//! and each item, by the same pages and fields the view drew them with as
//! DOM, built only when what's drawn changes (never on a scroll or a
//! zoom: the canvas places what it recorded).

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;

use ::theme::look::Look;
use ::theme::pages::Values;
use arrangement_canvas::{Fill, Lanes, Row, Shown};
use mixer_view_model::Strip as Track;
use timeline_view_model::{ItemPreview, ItemRow as Item};

use crate::arrangement_view::{ArrangeRowKind, Renders, Waves, item_page, item_values};
use crate::painted::rgb;

/// A number that differs when any of `parts` does.
fn key_of(parts: impl std::hash::Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The lanes for `tracks` laid out as `plan` says, with `items` on them.
/// `bars` is each bar's start and length, seconds, with its beats.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lanes(
    look: &Look,
    tracks: &[Track],
    heads: &Heads<'_>,
    plan: &[(ArrangeRowKind, f32, f32)],
    items: &[Item],
    previews: &HashMap<String, ItemPreview>,
    waves: Option<(&Waves, u64)>,
    renders: Option<Rc<Renders>>,
) -> Lanes {
    let mut lanes = Lanes::empty(look.pages.clone());
    lanes.ink = ::theme::pages::paint_of(look.chrome.text);
    // Each track's row, by its index among the tracks.
    let mut row_of = vec![None; tracks.len()];
    for (kind, top, height) in plan {
        let ArrangeRowKind::Track(i) = *kind else { continue };
        let track = &tracks[i];
        let own = track.color.map(rgb);
        let values = Values::new()
            .color("track.color", look.track(own))
            .flag("track.has_color", own.is_some())
            .flag("track.selected", track.selected)
            .color("track.tint", look.track(own))
            .flag("track.mute", track.muted)
            .flag("lane.alt", i % 2 == 1);
        row_of[i] = Some(lanes.rows.len());
        // Its head in the track panel: the pack's `tcp.row`, as the panel
        // drew it (its folder depth indents it).
        let collapsed = matches!(track.id, mixer::StripId::Track(id) if heads.folded.contains(&id));
        let renaming = heads.renaming.filter(|(id, _)| matches!(track.id, mixer::StripId::Track(own) if own == *id)).map(|(_, typed)| typed);
        let at = crate::tcp::RowAt { index: i as u32, height: *height, depth: heads.depths.get(i).copied().unwrap_or(0), selected: track.selected, collapsed, renaming, hover: None };
        let head_values = crate::tcp::row_values(look, track, at);
        let head = Some(arrangement_canvas::Head { page: "tcp.row", key: key_of(head_values.key()), values: head_values });
        lanes.rows.push(Row { top: f64::from(*top), height: f64::from(*height) + 1.0, page: "lane.track", key: key_of(values.key()), values, fill: None, head });
    }
    let index: HashMap<&str, usize> = tracks.iter().enumerate().map(|(i, track)| (track.guid.as_str(), i)).collect();
    let version = waves.map_or(0, |(_, version)| version);
    let waves = waves.map(|(waves, _)| waves);
    for item in items {
        let Some(row) = index.get(item.track_guid.as_str()).and_then(|i| row_of[*i]) else { continue };
        let colour = index.get(item.track_guid.as_str()).and_then(|i| tracks[*i].color);
        let offline = waves
            .and_then(|waves| Some(media::MediaStore::availability(&**waves.media.as_ref()?, item.media.clone()?) == media::Availability::Offline))
            .unwrap_or(false);
        let values = item_values(look, item, colour, offline, 1.0);
        let preview = previews.get(&item.guid).cloned();
        let (fill, content): (Option<Fill>, u64) = match (preview, waves.zip(item.media.clone())) {
            (Some(preview), _) => {
                let length = item.length.as_seconds();
                let content = key_of(format!("{preview:?}"));
                (Some(Rc::new(move |canvas: &mut dyn ::theme::pages::Canvas, slot: &::theme::pages::SlotAt<'_>| match (slot.name, &preview) {
                    ("notes", ItemPreview::Notes(notes)) => crate::slots::notes(canvas, slot, notes, length as f32),
                    ("swatches", ItemPreview::Lights(lights)) => crate::slots::lights(canvas, slot, lights, (slot.rect.width() / length.max(f64::EPSILON)) as f32),
                    ("peaks", ItemPreview::Waveform(amps)) => crate::slots::waveform(canvas, slot, amps),
                    _ => {}
                })), content)
            }
            (None, Some((waves, media))) => match media::PeakStore::peaks(&*waves.store, media) {
                Some(peaks) => {
                    let (offset, length, rate) = (item.offset.as_seconds(), item.length.as_seconds(), item.rate);
                    // Its waveform is drawn again (counted for whoever watches).
                    if let Some(renders) = &renders {
                        renders.waveforms.set(renders.waveforms.get() + 1);
                    }
                    // The waveform at the width the item is recorded at.
                    (Some(Rc::new(move |canvas: &mut dyn ::theme::pages::Canvas, slot: &::theme::pages::SlotAt<'_>| {
                        if slot.name == "peaks" {
                            let points = timeline_view_model::waveform::points_for(slot.rect.width() as f32);
                            crate::slots::waveform(canvas, slot, &timeline_view_model::waveform::waveform(&peaks, offset, length, rate, points));
                        }
                    })), version)
                }
                None => (None, 0),
            },
            (None, None) => (None, 0),
        };
        lanes.items.push(Shown {
            row,
            start: item.position.as_seconds(),
            length: item.length.as_seconds(),
            page: item_page(&item.kind, item.media.is_some()),
            key: key_of((&item.guid, values.key(), content)),
            fades: (item.fade_in, item.fade_out),
            values,
            fill,
        });
    }
    lanes.items.sort_by(|a, b| a.row.cmp(&b.row).then(a.start.total_cmp(&b.start)));
    lanes
}

/// What the rows' heads in the track panel show besides their tracks.
pub(crate) struct Heads<'a> {
    /// How deep in folders each track is, by its index.
    pub depths: &'a [u32],
    /// The folders shut.
    pub folded: &'a [track::TrackId],
    /// A track's name being typed, and what's typed so far.
    pub renaming: Option<(track::TrackId, &'a str)>,
}
