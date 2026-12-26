//! Bounces (`listen.start_bounce`): the open song, some songs by name or a
//! whole setlist, each played through a copy of the engine built from its
//! document, as every render is; playback and the songs aren't touched.
//! What a bounce makes and how is `render_engine::bounce`'s; which songs,
//! their buses and where the files go is found here.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

#[allow(unused_imports)]
use crate::*;

use actions::{ActionError, Refusal};
use render::{BounceRequest, BounceSongs, Mixdown as _};
use render_engine::bounce::{Loaded, SongToBounce};

/// A song found: its title, and its folder or why it has none here.
type Found = (String, Result<PathBuf, String>, Option<setlist::Part>);

impl Engine {
    pub(crate) fn start_bounce(&self, request: BounceRequest) -> Result<render::BounceReport, Refusal> {
        request.check().map_err(|why| Refusal::Listen(render::ListenError::Render(why)))?;
        let (songs, set) = self.songs_to_bounce(&request.songs)?;
        let folder = match &request.folder {
            Some(folder) if Path::new(folder).is_absolute() => PathBuf::from(folder),
            Some(folder) => {
                return Err(Refusal::Action(ActionError::BadArguments {
                    name: "listen.start_bounce".into(),
                    why: format!("`folder` is a whole path, not {folder:?}"),
                }));
            }
            None => self.bounce_folder(&songs, set.as_deref()),
        };
        let songs = songs.into_iter().map(|found| self.song_to_bounce(found, &request)).collect();
        self.bounces.start(songs, request, folder).map_err(Refusal::Listen)
    }

    /// The songs asked for, in order, and the name of the set they're of.
    fn songs_to_bounce(&self, asked: &BounceSongs) -> Result<(Vec<Found>, Option<String>), Refusal> {
        match asked {
            BounceSongs::Open => {
                let song = self.mixdown.song();
                Ok((vec![(song.title, Ok(PathBuf::from(song.folder)), None)], None))
            }
            BounceSongs::Named(names) => {
                let found = names.iter().map(|name| {
                    let folder = self.find_song(name)?.folder;
                    let title = folder
                        .file_name()
                        .map_or_else(|| name.clone(), |name| name.to_string_lossy().into_owned());
                    Ok((title, Ok(folder), None))
                });
                Ok((found.collect::<Result<_, Refusal>>()?, None))
            }
            BounceSongs::PlayingSet | BounceSongs::Setlist(_) => {
                let named = match asked {
                    BounceSongs::Setlist(named) => Some(named.as_str()),
                    _ => None,
                };
                let resolved = self.resolved_setlist(named, "listen.start_bounce")?;
                let songs = resolved.setlist.entries.iter().zip(&resolved.availability);
                let found = songs.filter_map(|(entry, availability)| {
                    let setlist::Piece::Song { title, part, .. } = &entry.piece else {
                        return None;
                    };
                    Some((
                        title.clone(),
                        match availability {
                            setlist::Availability::Here { folder, .. } => Ok(PathBuf::from(folder)),
                            _ => Err("its session isn't on this machine".into()),
                        },
                        *part,
                    ))
                });
                Ok((found.collect(), Some(resolved.setlist.name.clone())))
            }
        }
    }

    /// Where the files go when no folder is asked for: `Renders` beside one
    /// song, or beside several songs' folders, in a folder of the set's name.
    fn bounce_folder(&self, songs: &[Found], set: Option<&str>) -> PathBuf {
        let first = songs.iter().find_map(|(_, folder, _)| folder.clone().ok()).unwrap_or_default();
        match (songs, first.parent()) {
            ([_], _) | (_, None) => first.join("Renders"),
            (_, Some(beside)) => beside.join("Renders").join(render::safe_name(set.unwrap_or("Bounce"))),
        }
    }

    /// One song, read when its turn comes; the open one as it is now, so
    /// going on to another song (a set playing on) doesn't change it.
    fn song_to_bounce(&self, (title, found, part): Found, request: &BounceRequest) -> SongToBounce {
        let mixdown = Arc::clone(&self.mixdown);
        let named = request.stems.then(|| request.buses.clone());
        // A song with no session yet is its media's folder.
        let is_open = |folder: &Path| match self.session.folder() {
            Some(open) => crate::parts::songs::same(&open, folder),
            None => Path::new(&mixdown.song().folder) == folder,
        };
        // Still the one open once it's read, not one opened meanwhile.
        let now = found
            .as_ref()
            .ok()
            .filter(|folder| is_open(folder))
            .map(|_| mixdown.as_it_is())
            .filter(|_| found.as_ref().is_ok_and(|folder| is_open(folder)));
        SongToBounce {
            title,
            load: Box::new(move || {
                let song = match now {
                    Some(open) => open,
                    None => mixdown.song_in(&found?)?,
                }
                .whole_mix(part.map(|part| part.end));
                let state = &song.state;
                let heard = |track| !state.mixer.strip(track).muted && !state.mixer.in_a_muted_folder(&state.tracks, track);
                let (buses, missing) = named.map(|named| render::buses(&state.tracks, &named, heard)).unwrap_or_default();
                Ok(Loaded {
                    mix: Arc::new(song),
                    span: part.map(|part| render::Span::new(part.start, part.end)),
                    buses,
                    missing,
                })
            }),
        }
    }
}
