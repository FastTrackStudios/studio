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

use crate::mixdown::SongAsItWas;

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
        let versions = request.each_version();
        let are_several = songs.len() > 1;
        let mut each = Vec::new();
        for (n, found) in songs.into_iter().enumerate() {
            let place = are_several.then_some(n + 1);
            each.extend(self.versions_to_bounce(found, place, &versions, &request)?);
        }
        self.bounces.start(each, request, folder).map_err(Refusal::Listen)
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
                    let title = crate::song_name(&folder);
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

    /// One song in each of its versions: read when its turn comes; the open
    /// one, one being edited beside it, and any that trial changes are made
    /// to, as it is now: what's done next, or going on to another song (a
    /// set playing on), doesn't change it.
    fn versions_to_bounce(
        &self,
        (title, found, part): Found,
        place: Option<usize>,
        versions: &[render::BounceVersion],
        request: &BounceRequest,
    ) -> Result<Vec<SongToBounce>, Refusal> {
        let mut now = self.as_it_is_now(&found);
        let is_tried = versions.iter().any(|version| !version.change.is_empty());
        if now.is_none()
            && is_tried
            && let Ok(folder) = &found
        {
            now = Some(self.mixdown.song_in(folder).map_err(|why| not_made(&title, why))?);
        }
        let each = versions.iter().map(|version| {
            let mut now = now.clone();
            if let Some(song) = &mut now {
                song.state = self.tried_on(&song.state, version.change.clone()).map_err(|why| {
                    let of = if version.name.is_empty() { &title } else { &version.name };
                    not_made(of, why)
                })?;
            }
            let load = self.loader(now, found.clone(), part);
            Ok(SongToBounce {
                title: title.clone(),
                place,
                version: version.clone(),
                load: to_load(load, part, request, version.mastering.unwrap_or(request.mastering)),
            })
        });
        each.collect()
    }

    fn album_loader(
        &self,
        found: Result<PathBuf, String>,
        part: Option<setlist::Part>,
    ) -> impl FnOnce() -> Result<SongAsItWas, String> + Send + use<> {
        self.loader(self.as_it_is_now(&found), found, part)
    }

    /// The song found, when it's held in memory: open, or edited while
    /// another is (a call's `song`).
    fn as_it_is_now(&self, found: &Result<PathBuf, String>) -> Option<SongAsItWas> {
        let folder = found.as_ref().ok()?;
        // A song with no session yet is its media's folder.
        let is_open = || match self.session.folder() {
            Some(open) => crate::parts::songs::same(&open, folder),
            None => Path::new(&self.mixdown.song().folder) == folder,
        };
        if is_open() {
            let open = self.mixdown.as_it_is();
            // Still the one open once it's read, not one opened meanwhile.
            if is_open() {
                return Some(open);
            }
        }
        // Not read now: asked again, and why said, when its turn comes.
        let is_edited = self
            .session
            .songs_edited()
            .iter()
            .any(|edited| crate::parts::songs::same(edited, folder));
        is_edited.then(|| self.mixdown.song_in(folder).ok()).flatten()
    }

    fn loader(
        &self,
        now: Option<SongAsItWas>,
        found: Result<PathBuf, String>,
        part: Option<setlist::Part>,
    ) -> impl FnOnce() -> Result<SongAsItWas, String> + Send + use<> {
        let mixdown = Arc::clone(&self.mixdown);
        move || {
            let song = match now {
                Some(now) => now,
                None => mixdown.song_in(&found?)?,
            };
            Ok(song.whole_mix(part.map(|p| p.end)))
        }
    }

    fn album_readings(&self, set: &setlist::Resolved, recalling: bool) -> Option<render_engine::album::measurements::Lookup> {
        let folder = self.reads_folder()?;
        let plan = serde_json::to_vec(&set.setlist).ok()?;
        // A new plan cannot have saved meters. Do not read all media
        // simply because the Album page was opened.
        if recalling && !render_engine::album::measurements::directory(&folder, &plan).is_dir() {
            return None;
        }
        let mut songs = Vec::new();
        for (entry, availability) in set.setlist.entries.iter().zip(&set.availability) {
            if entry.song().is_none() {
                continue;
            }
            let setlist::Availability::Here { folder, .. } = availability else {
                return None;
            };
            songs.push(PathBuf::from(folder));
        }
        let reader = self.mixdown.clone();
        let levels = self.levels.clone();
        Some(Box::new(move || {
            render_engine::album::measurements::location(
                &folder,
                &plan,
                songs.iter().map(|path| {
                    use render::Mixdown as _;
                    levels.album_key(&reader.song_in(path).ok()?.song())
                }),
            )
        }))
    }

    /// Called off the window thread. No prepared samples are read from disk.
    pub fn previous_album(&self, id: &str) -> Option<render::AlbumReport> {
        let set = self.resolved_setlist(Some(id), "listen.album").ok()?;
        let path = self.album_readings(&set, true)?()?;
        render_engine::album::measurements::read(&path)
    }

    pub(crate) fn album_command(&self, command: &render::AlbumCommand) -> Result<render::AlbumReport, Refusal> {
        use render::AlbumCommand;
        let failed = |why| Refusal::Listen(render::ListenError::Failed { why });
        match command {
            AlbumCommand::Read => {}
            AlbumCommand::Stop => self.album.stop().map_err(failed)?,
            AlbumCommand::Play { entry, offset_s, matched } => self.album.play(*entry, *offset_s, *matched).map_err(failed)?,
            AlbumCommand::Prepare { setlist, reference } => {
                self.wait_for_plugins(crate::parts::hosting::PLUGINS_WAIT)
                    .map_err(|why| failed(why.to_string()))?;
                let resolved = self.resolved_setlist(Some(setlist), "listen.album")?;
                let remember = if reference.is_none() {
                    self.album_readings(&resolved, false)
                } else {
                    None
                };
                let mut sources = Vec::new();
                for (entry, availability) in resolved.setlist.entries.into_iter().zip(resolved.availability) {
                    let setlist::Piece::Song {
                        title, artist, part, plan, ..
                    } = entry.piece
                    else {
                        continue;
                    };
                    let setlist::Availability::Here { folder, .. } = availability else {
                        return Err(failed(format!("{title}: session unavailable")));
                    };
                    use sync::SharedDocument as _;
                    let folder = PathBuf::from(folder);
                    let load = self.album_loader(Ok(folder.clone()), part);
                    let session = self.session.clone();
                    let current = move |path: &Path| {
                        if session.folder().is_some_and(|open| crate::parts::songs::same(&open, path)) {
                            return Some((session.document(), session.version()));
                        }
                        // Named edits can also be unsaved in a different song.
                        if session.songs_edited().iter().any(|other| crate::parts::songs::same(other, path)) {
                            let doc = session.song(path).ok().flatten()?;
                            return Some((doc.document(), doc.version()));
                        }
                        None
                    };
                    let fingerprint = Arc::new(std::sync::OnceLock::new());
                    let dry = fingerprint.clone();
                    let stamp = std::sync::Mutex::new((current(&folder), album_files(&folder)));
                    let reader = self.mixdown.clone();
                    let master = plan.album;
                    sources.push(render_engine::album::Source {
                        key: format!("{folder:?}"),
                        settings: crate::mixdown::album::settings(&master),
                        inspect: Arc::new(move || {
                            use render_engine::album::MixChange;
                            let mut seen = stamp.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            let now = (current(&folder), album_files(&folder));
                            if *seen == now {
                                return MixChange::Current;
                            }
                            // Only on a document change: compare what fed the rack.
                            let Ok(song) = reader.song_in(&folder) else { return MixChange::Mix };
                            let mut song = song.whole_mix(part.map(|p| p.end));
                            if let Ok((make, None)) = song.split_album()
                                && dry.get() == Some(&song.song().key)
                            {
                                *seen = now;
                                return MixChange::Master(make);
                            }
                            MixChange::Mix
                        }),
                        crossfade_ms: master.crossfade_ms,
                        entry: entry.id.0,
                        title: setlist::song_name(&title),
                        artist: artist.unwrap_or_default(),
                        isrc: master.isrc.clone(),
                        gap_ms: master.gap_ms,
                        fade_in_ms: master.fade_in_ms,
                        fade_out_ms: master.fade_out_ms,
                        span: part.map(|p| render::Span::new(p.start, p.end)),
                        load: Box::new(move || {
                            let mut song = load()?;
                            let (make, printed) = song.split_album()?;
                            if printed.is_none() {
                                let _ = fingerprint.set(song.song().key);
                            }
                            Ok((Arc::new(song), make, printed))
                        }),
                    });
                }
                self.album
                    .prepare_remembering(resolved.setlist.id.0, sources, reference.clone(), remember)
                    .map_err(failed)?;
            }
        }
        Ok(self.album.read())
    }
}

fn not_made(what: &str, why: String) -> Refusal {
    Refusal::Listen(render::ListenError::Failed {
        why: format!("{what}: {why}"),
    })
}

/// The song `read` gives, its buses found, as a bounce plays it.
fn to_load(
    read: impl FnOnce() -> Result<SongAsItWas, String> + Send + 'static,
    part: Option<setlist::Part>,
    request: &BounceRequest,
    is_mastered: bool,
) -> render_engine::bounce::Load {
    let named = request.stems.then(|| request.buses.clone());
    Box::new(move || {
        let mut song = read()?;
        song.master_for_album(&setlist::AlbumTrack::default())?;
        if is_mastered {
            song = song.mastered()?;
        }
        let state = &song.state;
        let heard = |track| !state.mixer.strip(track).muted && !state.mixer.in_a_muted_folder(&state.tracks, track);
        let buses = named.map(|named| render::buses(&state.tracks, &named, heard)).unwrap_or_default();
        Ok(Loaded {
            revision: Some(song.at.revision),
            edited_since: song.at.edited_since,
            mix: Arc::new(song),
            span: part.map(|part| render::Span::new(part.start, part.end)),
            buses: buses.tracks,
            missing: buses.missing,
            shared: buses.shared,
        })
    })
}

/// Reading a session can create a history database, WAL and host lock.
/// Only the saved text is source material here. Live edits use the document version.
fn album_files(folder: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut stamps = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            if !entry.path().extension().is_some_and(|ext| ext == "session") {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            metadata
                .is_file()
                .then_some((entry.path(), metadata.len(), metadata.modified().ok()?))
        })
        .collect::<Vec<_>>();
    stamps.sort();
    stamps
}
