//! Ignition's arrangement of a song (the `arrangement` of `ignition-pages` on a
//! laptop, the desktop's and the web's): the reference's waveform, the
//! sections and markers, then the song's lighting lanes (`lighting-lane`),
//! as the shared arrangement (`song-arrangement`) draws them. What plays it
//! is each app's own: the desktop's engine, the web page's song.

#![forbid(unsafe_code)]

use std::sync::Arc;

use project::ProjectState;
use song_arrangement::Arrangement;
use song_base::{Reference, Section, SongBase};
use timeline_lanes::bands::Marker;

/// The song base of `project`: its sections, tempo map and every audio
/// clip on its reference tracks.
#[must_use]
pub fn base_of(project: &ProjectState) -> SongBase {
    let sections: Vec<Section> = song_base::sections(&project.marks)
        .into_iter()
        .map(|region| Section {
            name: region.name.clone(),
            colour: region.color,
            start: region.start,
            end: region.end,
        })
        .collect();
    let tracks = song_base::reference_tracks(&project.tracks);
    let mut reference: Vec<Reference> = project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.kind == audio_item::KIND && !item.muted)
        .filter_map(|item| {
            audio_item::AudioItem::from_data(&item.data).map(|audio| Reference {
                source: audio.source.0,
                at: item.position,
                length: item.length,
                offset: item.offset,
            })
        })
        .collect();
    reference.sort_by(|a, b| a.at.total_cmp(&b.at));
    let start = sections.first().map_or(0.0, |section| section.start.min(0.0));
    SongBase {
        start,
        end: project.end(),
        sections,
        tempo: project.tempo.clone(),
        reference,
    }
}

/// The markers of `project` as the markers band draws them.
#[must_use]
pub fn markers_of(project: &ProjectState) -> Vec<Marker> {
    project
        .marks
        .markers()
        .iter()
        .map(|marker| Marker {
            name: marker.name.clone(),
            at: marker.at,
            colour: marker.color,
        })
        .collect()
}

/// What the arrangement draws for `project`, its reference's peaks from
/// `peaks` (asked by source; none: the lane without its waveform).
#[must_use]
pub fn arrangement_of(project: &ProjectState, peaks: &dyn Fn(&str) -> Option<Arc<media::MediaPeaks>>) -> Arrangement {
    let base = base_of(project);
    let lighting = lighting_lane::lanes(lighting_lane::Show {
        items: project.items.all(),
        tracks: project.tracks.all(),
        show: &project.show,
        tempo: &project.tempo,
    });
    Arrangement::of(&base, markers_of(project), peaks, lighting)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_project_has_the_reference_lane_and_no_lighting() {
        let made = arrangement_of(&ProjectState::default(), &|_| None);
        assert_eq!(made.lanes.iter().map(|lane| lane.name.as_str()).collect::<Vec<_>>(), ["Reference"]);
    }
}
