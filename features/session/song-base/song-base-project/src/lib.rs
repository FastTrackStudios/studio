//! A song's shared base ([`song_base`]) read out of its project, where it
//! lives today: a song's `.session` holds the base with Session's layer
//! (docs/apps.md, "On disk nothing changes yet").
//!
//! - [`base_of`]: the base of a project, as values: its span as a
//!   whole-song render takes it, its sections ([`song_base::sections`]), its
//!   tempo map, and every audio clip on its reference tracks
//!   ([`song_base::reference_tracks`]).
//! - [`ProjectBases`]: [`song_base::SongBases`] over the project open now.

use project::{Project, ProjectState};
use song_base::{Reference, Section, SongBase, SongBases};

/// The base of `project`.
#[must_use]
pub fn base_of(project: &ProjectState) -> SongBase {
    let start = render::song_start(&project.marks);
    let end = project.end().max(start);
    let sections = song_base::sections(&project.marks)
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
    SongBase {
        start,
        end,
        sections,
        tempo: project.tempo.clone(),
        reference,
    }
}

/// The base of the song open in `project`, read each time it's asked.
pub struct ProjectBases<P> {
    project: P,
}

impl<P: Project> ProjectBases<P> {
    pub fn new(project: P) -> Self {
        Self { project }
    }
}

impl<P: Project> SongBases for ProjectBases<P> {
    fn base(&self) -> SongBase {
        base_of(&self.project.state())
    }
}

#[cfg(test)]
mod tests;
