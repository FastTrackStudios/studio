//! A setlist note made the library's and the setlists' own actions: a
//! song for each line (in the folder named for its title, its session
//! there when it has one), and a setlist with a section for each set and an
//! entry for each song. A song that is a stretch of a show kept as one
//! session is an entry of the show's own song with its title and its part
//! (`from`, `to`), the show put in the library once. The app runs them
//! through the setlist store, which writes the files.

use setlist::{Details, Kind, Part, Piece, SetlistAction, SetlistId};
use song::{LibraryAction, RelativePath, Song, SongId};
use song_key::Key;

use crate::vault::{Line, Note};

/// What a song's line became.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub song: Song,
    /// Its folder under the songs' root (its title).
    pub folder: String,
    /// Whether its session is made from a `.rpp` (else it has none yet).
    pub has_session: bool,
}

/// What a line's song is made of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A session of its own, in its folder.
    Own,
    /// A stretch of the show's session.
    PartOf(Part),
    /// No session here.
    Nothing,
}

impl Shape {
    /// A song's shape: a part of the show when the show marks it (a
    /// session of its own besides, a light show, is laid into the show
    /// there: [`crate::show::lay_in`]), else its own session when it has
    /// one, else none. The show first: a song of the show is never a
    /// session apart from it.
    #[must_use]
    pub fn of(part: Option<Part>, own: bool) -> Shape {
        match (part, own) {
            (Some(part), _) => Shape::PartOf(part),
            (None, true) => Shape::Own,
            (None, false) => Shape::Nothing,
        }
    }
}

/// The library's and the setlist's actions for `note`, its setlist `id`.
/// `has_session(line)` says whether a line's song has a session to import.
pub fn plan(note: &Note, id: &SetlistId, has_session: &dyn Fn(&Line) -> bool) -> (Vec<Planned>, Vec<LibraryAction>, Vec<SetlistAction>) {
    plan_shaped(note, id, None, &|line| if has_session(line) { Shape::Own } else { Shape::Nothing })
}

/// [`plan`], each line's song shaped as `shape` says; the show (its song
/// and its folder under the songs' root) for the lines that are parts of it.
pub fn plan_shaped(
    note: &Note,
    id: &SetlistId,
    show: Option<&Planned>,
    shape: &dyn Fn(&Line) -> Shape,
) -> (Vec<Planned>, Vec<LibraryAction>, Vec<SetlistAction>) {
    let shapes: Vec<Shape> = note.songs().map(shape).collect();
    let songs: Vec<Planned> = note
        .songs()
        .zip(&shapes)
        .map(|(line, shape)| {
            let has = *shape == Shape::Own;
            let mut song = Song::titled(&line.title);
            song.id = SongId::from_title(&line.title).unwrap_or(song.id);
            song.artist.clone_from(&line.artist);
            song.key = line.key.as_deref().and_then(key);
            song.tempo = line.tempo;
            song.length = line.length;
            song.colour = Some(song::title_colour(&line.title));
            if !has {
                song.session = None;
            }
            Planned {
                song,
                folder: folder_name(&line.title),
                has_session: has,
            }
        })
        .collect();
    let show = show.filter(|_| shapes.iter().any(|shape| matches!(shape, Shape::PartOf(_))));
    let library = songs
        .iter()
        .zip(&shapes)
        .filter(|(_, shape)| !matches!(shape, Shape::PartOf(_)))
        .map(|(planned, _)| planned)
        .chain(show)
        .map(|planned| LibraryAction::PutSong {
            song: planned.song.clone(),
            folder: RelativePath::new(&planned.folder).ok(),
        })
        .collect();
    let mut setlist = vec![SetlistAction::CreateSetlist {
        id: id.clone(),
        name: note.title.clone(),
        details: Details {
            kind: Kind::Show,
            ..Details::default()
        },
    }];
    let mut planned = songs.iter().zip(&shapes);
    for set in &note.sets {
        if !set.name.is_empty() && note.sets.len() > 1 {
            setlist.push(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::Section { name: set.name.clone() },
                at: None,
            });
        }
        for _ in &set.songs {
            let (planned, shape) = planned.next().expect("one planned song a line");
            let song = &planned.song;
            let piece = match (shape, show) {
                (Shape::PartOf(part), Some(show)) => Piece::Song {
                    song: show.song.id.clone(),
                    title: song.title.clone(),
                    artist: song.artist.clone(),
                    arrangement: None,
                    key: song.key,
                    tempo: None,
                    part: Some(*part),
                    plan: setlist::SongPlan::default(),
                },
                _ => Piece::song(song.id.clone(), &song.title),
            };
            setlist.push(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece,
                at: None,
            });
        }
    }
    (songs, library, setlist)
}

/// `B`, `F#m`, `Bbm` as a key.
pub fn key(name: &str) -> Option<Key> {
    let (root, minor) = Key::parse_root(name)?;
    Some(if minor { Key::minor(root) } else { Key::major(root) })
}

/// A title as a folder's name: what a file system takes everywhere.
pub fn folder_name(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}
