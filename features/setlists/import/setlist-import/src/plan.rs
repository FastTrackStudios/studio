//! A setlist note made the library's and the setlists' own actions: a
//! song for each line (in the folder named for its title, its session
//! there when it has one), and a setlist with a section for each set and an
//! entry for each song. The app runs them through the setlist store, which
//! writes the files.

use setlist::{Details, Kind, Piece, SetlistAction, SetlistId};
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

/// The library's and the setlist's actions for `note`, its setlist `id`.
/// `has_session(line)` says whether a line's song has a session to import.
pub fn plan(note: &Note, id: &SetlistId, has_session: &dyn Fn(&Line) -> bool) -> (Vec<Planned>, Vec<LibraryAction>, Vec<SetlistAction>) {
    let songs: Vec<Planned> = note
        .songs()
        .map(|line| {
            let has = has_session(line);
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
    let library = songs
        .iter()
        .map(|planned| LibraryAction::PutSong {
            song: planned.song.clone(),
            folder: RelativePath::new(&planned.folder).ok(),
        })
        .collect();
    let mut setlist = vec![SetlistAction::CreateSetlist {
        id: id.clone(),
        name: note.title.clone(),
        details: Details { kind: Kind::Show, ..Details::default() },
    }];
    let mut planned = songs.iter();
    for set in &note.sets {
        if !set.name.is_empty() && note.sets.len() > 1 {
            setlist.push(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::Section { name: set.name.clone() },
                at: None,
            });
        }
        for _ in &set.songs {
            let song = &planned.next().expect("one planned song a line").song;
            setlist.push(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song.id.clone(), &song.title),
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
    title.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c }).collect::<String>().trim().to_owned()
}
