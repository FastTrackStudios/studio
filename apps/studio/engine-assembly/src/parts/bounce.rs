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
use mixer::StripId;
use render::{BounceRequest, BounceSongs, Mixdown};
use render_engine::bounce::SongToBounce;

/// A song found: its title, and its folder or why it has none here.
type Found = (String, Result<PathBuf, String>);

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
        let songs = songs
            .into_iter()
            .map(|(title, found)| self.song_to_bounce(title, found, &request))
            .collect();
        self.bounces.start(songs, request, folder).map_err(Refusal::Listen)
    }

    /// The songs asked for, in order, and the name of the set they're of.
    fn songs_to_bounce(&self, asked: &BounceSongs) -> Result<(Vec<Found>, Option<String>), Refusal> {
        match asked {
            BounceSongs::Open => {
                let song = self.mixdown.song();
                Ok((vec![(song.title, Ok(PathBuf::from(song.folder)))], None))
            }
            BounceSongs::Named { names } => {
                let found = names.iter().map(|name| {
                    let folder = self.find_song(name)?.folder;
                    let title = folder
                        .file_name()
                        .map_or_else(|| name.clone(), |name| name.to_string_lossy().into_owned());
                    Ok((title, Ok(folder)))
                });
                Ok((found.collect::<Result<_, Refusal>>()?, None))
            }
            BounceSongs::Setlist { setlist } => {
                let resolved = self.resolved_setlist(setlist.as_deref(), "listen.start_bounce")?;
                let songs = resolved.setlist.entries.iter().zip(&resolved.availability);
                let found = songs.filter_map(|(entry, availability)| {
                    let setlist::Piece::Song { title, .. } = &entry.piece else {
                        return None;
                    };
                    Some((
                        title.clone(),
                        match availability {
                            setlist::Availability::Here { folder, .. } => Ok(PathBuf::from(folder)),
                            _ => Err("its session isn't on this machine".into()),
                        },
                    ))
                });
                Ok((found.collect(), Some(resolved.setlist.name.clone())))
            }
        }
    }

    /// Where the files go when no folder is asked for: `Renders` beside one
    /// song, or beside several songs' folders, in a folder of the set's name.
    fn bounce_folder(&self, songs: &[Found], set: Option<&str>) -> PathBuf {
        let first = songs.iter().find_map(|(_, folder)| folder.clone().ok()).unwrap_or_default();
        match (songs, first.parent()) {
            ([_], _) | (_, None) => first.join("Renders"),
            (_, Some(beside)) => beside.join("Renders").join(render::safe_name(set.unwrap_or("Bounce"))),
        }
    }

    /// One song with what it's played through and its buses.
    fn song_to_bounce(&self, title: String, found: Result<PathBuf, String>, request: &BounceRequest) -> SongToBounce {
        let played = found.and_then(|folder| self.mixdown_of(&folder));
        let (buses, missing) = match &played {
            Ok((_, state)) if request.stems => render::buses(&state.tracks, &request.buses, |track| {
                !state.mixer.strip(StripId::Track(track)).muted && !state.mixer.in_a_muted_folder(&state.tracks, track)
            }),
            _ => (Vec::new(), Vec::new()),
        };
        SongToBounce {
            title,
            mix: played.map(|(mix, _)| mix),
            buses,
            missing,
        }
    }

    /// What the song in `folder` is played through offline, and its
    /// document: the open song as the engine plays it, any other from its
    /// document alone.
    fn mixdown_of(&self, folder: &Path) -> Result<(Arc<dyn Mixdown>, ProjectState), String> {
        let open = |engine: &Engine| -> (Arc<dyn Mixdown>, ProjectState) { (engine.mixdown.clone(), engine.project.state()) };
        if Path::new(&self.mixdown.song().folder) == folder {
            return Ok(open(self));
        }
        match self.session.song(folder).map_err(|why| why.to_string())? {
            Some(doc) => {
                let state = doc.state();
                Ok((Arc::new(self.song_mixdown(&doc, folder)), state))
            }
            None => Ok(open(self)),
        }
    }
}
