//! What one musician sees of a set they were sent: each song in running
//! order with the charts they get (the master rhythm chart, their part
//! charts), each in the key they read it in. Pure: `part-charts` decides
//! which charts; this names them for the page. A song that names no
//! master chart file has its session's chart as its master (the chart
//! Studio keeps on the song, as Play shows it).

use part_charts::{ChartFor, ChartKind, SongCharts};
use people::PersonKey;
use setlist::{Piece, Setlist, Setlists};
use setlist_planner::model::key_name;
use song::{Library, RelativePath};

/// One song of the set, as the musician's page lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct MineSong {
    /// Its place among the set's songs, from 0 (what Play opens).
    pub n: usize,
    pub title: String,
    pub artist: Option<String>,
    /// The key the band plays it in ("D", "F#m"), when known.
    pub key: Option<String>,
    pub charts: Vec<MineChart>,
}

/// One chart a musician gets for a song.
#[derive(Debug, Clone, PartialEq)]
pub struct MineChart {
    /// "Master Rhythm", or the seat's name ("Bass", "Alto sax").
    pub label: String,
    pub master: bool,
    /// The key they read it in ("E" on a B♭ trumpet for a song in D).
    pub reads_in: Option<String>,
    /// Where the `.kf` is, relative to the songs' root. None: the
    /// session's chart (`session`), or the song isn't in the library.
    pub path: Option<RelativePath>,
    /// The master rhythm chart is the one in the song's session.
    pub session: bool,
    /// The key to engrave it in (the written key), for the chart page.
    pub written: Option<song_key::Key>,
}

/// Every song of `setlist` with `person`'s charts (None: everyone's link,
/// the master rhythm charts).
pub fn songs(setlist: &Setlist, library: &Library, person: Option<&PersonKey>) -> Vec<MineSong> {
    let charts: Vec<SongCharts> = part_charts::set_for(setlist, library, person)
        .into_iter()
        .map(|song| with_session_master(setlist, library, person, song))
        .collect();
    setlist
        .entries
        .iter()
        .filter_map(|entry| match &entry.piece {
            Piece::Song { title, artist, key, .. } => Some((entry.id, title, artist, *key)),
            Piece::Section { .. } | Piece::Item { .. } => None,
        })
        .enumerate()
        .map(|(n, (entry, title, artist, key))| {
            let theirs = charts.iter().find(|song| song.entry == entry);
            let key = key.or_else(|| theirs.and_then(|song| song.charts.first()).and_then(|chart| chart.concert_key));
            MineSong {
                n,
                title: title.clone(),
                artist: artist.clone(),
                key: key.map(key_name),
                charts: theirs.map(named).unwrap_or_default(),
            }
        })
        .collect()
}

/// The file name that stands for the session's chart while `part-charts`
/// decides (a song with no chart file of its own).
const SESSION: &str = ".session-chart";

/// `song`'s charts with its session's chart as the master when it names no
/// chart file, given wherever `part-charts` would give a master.
fn with_session_master(setlist: &Setlist, library: &Library, person: Option<&PersonKey>, song: SongCharts) -> SongCharts {
    let title = setlist
        .entries
        .iter()
        .find(|entry| entry.id == song.entry)
        .and_then(|entry| match &entry.piece {
            Piece::Song { title, .. } => Some(title.as_str()),
            Piece::Section { .. } | Piece::Item { .. } => None,
        });
    let Some(placed) = title.and_then(|title| library.get_or_titled(&song.song, title)) else {
        return song;
    };
    if placed.song.chart.is_some() {
        return song;
    }
    let key = setlist
        .entries
        .iter()
        .find(|entry| entry.id == song.entry)
        .and_then(|entry| match &entry.piece {
            Piece::Song { key, .. } => *key,
            Piece::Section { .. } | Piece::Item { .. } => None,
        });
    let seats = person
        .map(|person| part_charts::seats_of(setlist, song.entry, person))
        .unwrap_or_default();
    let stand_in = song::Song {
        chart: RelativePath::new(SESSION).ok(),
        ..placed.song.clone()
    };
    SongCharts {
        charts: part_charts::charts_for(&stand_in, key, &seats),
        ..song
    }
}

fn named(song: &SongCharts) -> Vec<MineChart> {
    song.charts.iter().map(|chart| chart_of(song.folder.as_ref(), chart)).collect()
}

fn chart_of(folder: Option<&RelativePath>, chart: &ChartFor) -> MineChart {
    let session = chart.chart.as_str() == SESSION;
    MineChart {
        label: chart.label.clone(),
        master: matches!(chart.kind, ChartKind::MasterRhythm),
        reads_in: chart.written_key.map(key_name),
        path: folder.filter(|_| !session).map(|folder| folder.join(&chart.chart)),
        session,
        written: chart.written_key,
    }
}

/// Who the page is for, and what they play on the set ("Bass", "Keys ·
/// 2 songs"). None: everyone's link.
pub fn who(setlist: &Setlist, setlists: &Setlists, person: Option<&PersonKey>) -> (String, Vec<String>) {
    let recipients = crate::model::recipients(setlist, setlists);
    let found = recipients.into_iter().find(|recipient| recipient.person.as_ref() == person);
    match (found, person) {
        (Some(recipient), _) => (recipient.name, recipient.plays),
        (None, Some(person)) => (
            setlists.person(person).map_or_else(|| person.0.clone(), |p| p.name.clone()),
            Vec::new(),
        ),
        (None, None) => ("Everyone".to_owned(), Vec::new()),
    }
}
