//! The library as Keyflow shows it, read from the folders Studio keeps:
//! every setlist, each song's master rhythm chart (its `.kf` when the
//! song has one, else the chart in its session) and its part charts.

use std::path::Path;

use chart::ChartPage;
use keyflow_pages::model::{Chart, Library, Set, Song};
use project::ProjectState;
use setlist::{Availability, Resolved, SetlistStore};
use tempo_map::TempoMap;

/// The master rhythm chart's label.
const MASTER: &str = part_charts::MASTER_RHYTHM;

/// Every setlist in `store`, soonest first, with its songs' charts read
/// from under `songs` (the songs' root).
pub fn read(store: &dyn SetlistStore, songs: &Path) -> Library {
    let library = store.library();
    let mut sets: Vec<_> = store.setlists().setlists().cloned().collect();
    sets.sort_by(|a, b| (a.details.date, &a.name).cmp(&(b.details.date, &b.name)));
    let sets = sets
        .into_iter()
        .filter_map(|set| {
            store
                .resolve(set.id)
                .inspect_err(|why| tracing::warn!(%why, "keyflow: a setlist didn't resolve"))
                .ok()
        })
        .map(|resolved| set_of(&resolved, &library, songs))
        .collect();
    Library { sets }
}

/// One resolved set, its songs that are here.
fn set_of(resolved: &Resolved, library: &song::Library, songs: &Path) -> Set {
    let setlist = &resolved.setlist;
    let songs = setlist
        .entries
        .iter()
        .zip(&resolved.availability)
        .filter_map(|(entry, available)| {
            let Availability::Here { folder, chart, .. } = available else {
                return None;
            };
            let placed = entry.song().and_then(|id| library.get(id));
            let title = placed.map_or_else(|| title_of(entry), |placed| placed.song.title.clone());
            let parts = placed.map(|placed| (songs.join(placed.folder.as_str()), placed.song.parts.clone()));
            Some(Song {
                entry: entry.id.0,
                charts: charts_of(Path::new(folder), chart.as_deref(), &title, parts),
                title,
            })
        })
        .collect();
    Set {
        id: setlist.id.0.clone(),
        name: setlist.name.clone(),
        when: setlist
            .details
            .date
            .map(|date| format!("{}-{:02}-{:02}", date.year, date.month, date.day)),
        songs,
    }
}

/// What an entry calls its song when the library hasn't it.
fn title_of(entry: &setlist::Entry) -> String {
    match &entry.piece {
        setlist::Piece::Song { title, .. } => title.clone(),
        setlist::Piece::Section { .. } | setlist::Piece::Item { .. } => String::new(),
    }
}

/// A song's charts: the master rhythm chart, then each part's. `folder`
/// is its session folder, `chart` its `.kf` when it names one, `parts`
/// its own folder and part charts.
fn charts_of(folder: &Path, chart: Option<&str>, title: &str, parts: Option<(std::path::PathBuf, Vec<song::PartChart>)>) -> Vec<Chart> {
    let project = session_of(folder);
    let tempo = project.as_ref().map(|project| project.tempo.clone()).unwrap_or_default();
    let written = chart.and_then(|file| std::fs::read_to_string(folder.join(file)).ok());
    let master = match (written, &project) {
        (Some(text), _) => chart_from(MASTER, text, &tempo, title),
        (None, Some(project)) => chart_editing::chart_source(project, title).map(|text| Chart {
            label: MASTER.to_owned(),
            text,
            page: chart_editing::page(project, title),
            tempo: tempo.clone(),
        }),
        (None, None) => None,
    };
    let parts = parts.into_iter().flat_map(|(home, parts)| {
        parts.into_iter().filter_map(move |part| {
            let text = std::fs::read_to_string(home.join(part.chart.as_str())).ok()?;
            Some((part_charts::seat_label(&part.seat), text))
        })
    });
    master
        .into_iter()
        .chain(parts.filter_map(|(label, text)| chart_from(&label, text, &tempo, title)))
        .collect()
}

/// A chart from its text, its page drawn against the song's tempo map.
fn chart_from(label: &str, text: String, tempo: &TempoMap, title: &str) -> Option<Chart> {
    let page: ChartPage = chart_editing::page_of(&text, tempo, title)
        .inspect_err(|why| tracing::warn!(%why, title, label, "keyflow: a chart doesn't read"))
        .ok()?;
    Some(Chart {
        label: label.to_owned(),
        text,
        page,
        tempo: tempo.clone(),
    })
}

/// The session in a song's folder, read, when there is one that reads.
fn session_of(folder: &Path) -> Option<ProjectState> {
    let file = library_bundle::session_file(folder)?;
    let text = std::fs::read_to_string(&file).ok()?;
    session_text::from_text(&text)
        .inspect_err(|why| tracing::warn!(%why, file = %file.display(), "keyflow: a session doesn't read"))
        .ok()
}
