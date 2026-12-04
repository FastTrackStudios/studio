//! A REAPER project made a session: the tree's importer (`rpp` read,
//! `rpp-to-project` carried), with every relative media path made the
//! absolute path beside the `.rpp`, so the session plays the media where
//! it is (nothing copied) from a folder anywhere else.

use std::path::Path;

use project::ProjectState;
use rpp_to_project::NotCarried;

/// What a `.rpp` came to as a session.
#[derive(Debug, Clone)]
pub struct Imported {
    pub project: ProjectState,
    /// What the file holds that the project can't yet, as the importer said it.
    pub not_carried: Vec<NotCarried>,
    /// What the file has, counted.
    pub file: Counts,
    /// What the session has, counted the same way.
    pub session: Counts,
}

/// The things a song is made of, counted: what the import report compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub tracks: usize,
    pub items: usize,
    /// Tempo points, the opening one with them (REAPER writes it as a
    /// point when the map has any; the session always has it).
    pub tempo_points: usize,
    pub markers: usize,
    pub regions: usize,
    /// Effects on tracks and the master.
    pub effects: usize,
}

/// Why a `.rpp` didn't import.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotImported {
    #[error("not a REAPER project: {0}")]
    NotAReaperProject(String),
    #[error("the importer's project doesn't build: {0}")]
    DoesNotBuild(String),
}

/// The project in `text` (a `.rpp`'s), its media found from `folder` (the
/// `.rpp`'s own folder): relative paths are made absolute against it.
///
/// # Errors
///
/// [`NotImported`]: the text isn't a REAPER project, or what the importer
/// made of it doesn't build.
pub fn from_rpp(text: &str, folder: &Path) -> Result<Imported, NotImported> {
    let mut file = rpp::parse_project_text(text).map_err(|why| NotImported::NotAReaperProject(why.to_string()))?;
    media_in_place(&mut file, folder);
    let opened = rpp_to_project::open(&file);
    let project = ProjectState::default()
        .apply_all(&opened.actions)
        .map_err(|why| NotImported::DoesNotBuild(why.to_string()))?;
    Ok(Imported {
        file: file_counts(&file),
        session: counts(&project),
        project,
        not_carried: opened.not_carried,
    })
}

/// Every take's media file named by its absolute path, `folder` before a relative one.
fn media_in_place(file: &mut rpp::ReaperProject, folder: &Path) {
    let items = file.tracks.iter_mut().flat_map(|track| track.items.iter_mut()).chain(file.items.iter_mut());
    for source in items.flat_map(|item| item.takes.iter_mut()).filter_map(|take| take.source.as_mut()) {
        if !source.file_path.is_empty() && Path::new(&source.file_path).is_relative() {
            source.file_path = folder.join(&source.file_path).to_string_lossy().into_owned();
        }
    }
}

fn file_counts(file: &rpp::ReaperProject) -> Counts {
    let chain = |chain: &Option<rpp::FxChain>| chain.as_ref().map_or(0, |chain| chain.nodes.len());
    Counts {
        tracks: file.tracks.len(),
        items: file.tracks.iter().map(|track| track.items.len()).sum::<usize>() + file.items.len(),
        tempo_points: file.tempo_envelope.as_ref().map_or(1, |tempo| tempo.points.len().max(1)),
        markers: file.markers_regions.markers.len(),
        regions: file.markers_regions.regions.len(),
        effects: file.tracks.iter().map(|track| chain(&track.fx_chain)).sum::<usize>() + file.fx_chains.iter().map(|chain| chain.nodes.len()).sum::<usize>(),
    }
}

/// The same things counted in a session.
pub fn counts(project: &ProjectState) -> Counts {
    Counts {
        tracks: project.tracks.all().len(),
        items: project.items.all().len(),
        tempo_points: project.tempo.points().len(),
        markers: project.marks.markers().len(),
        regions: project.marks.regions().len(),
        effects: project.effects.chains().iter().map(|chain| chain.chain.lanes.iter().map(|layer| layer.blocks.len()).sum::<usize>()).sum(),
    }
}
