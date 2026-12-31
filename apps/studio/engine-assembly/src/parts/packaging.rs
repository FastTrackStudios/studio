//! A song or a set collected with all it plays, to be opened where nothing
//! of it is ([`package`]): what a song needs and where that is, a package
//! made, checked, and brought in. The songs themselves are only read.

use crate::*;

use ::package::{
    BroughtIn, Checked, Collected, Found, Manifest, Need, NeedKind, PackageAction, PackageError, PackedSong, Place, SETLISTS, SONGS,
    needs_of,
};
use package_files::Package;
use project_graph::Effect;

/// A song to be copied.
struct ToPack {
    title: String,
    /// Its session's folder.
    folder: PathBuf,
    /// The same in the package's songs, its parts apart by `/`.
    own: String,
    /// What's kept above its session: the song's own file and its charts,
    /// each with its place in the package's songs.
    beside: Vec<(PathBuf, String)>,
}

fn disk(path: &Path) -> impl Fn(std::io::Error) -> PackageError + '_ {
    |why| PackageError::Disk {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

fn not_copied(folder: &Path, why: &project_file::ProjectFileError) -> PackageError {
    PackageError::Disk {
        path: folder.display().to_string(),
        why: why.to_string(),
    }
}

/// `folder` as a library in `songs` has it; one from elsewhere by its name.
fn own_place(folder: &Path, songs: Option<&Path>) -> String {
    let inside = songs.and_then(|songs| folder.strip_prefix(songs).ok());
    let inside = inside.filter(|inside| !inside.as_os_str().is_empty());
    let named = || Path::new(folder.file_name().unwrap_or(std::ffi::OsStr::new("Song")));
    let parts = inside.unwrap_or_else(named).components();
    parts.map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// The files of `placed` that aren't in its session's folder, when that is
/// one inside the song's.
fn beside_session(placed: &song::Placed, songs: &Path, session: &Path) -> Vec<(PathBuf, String)> {
    let folder = songs.join(placed.folder.as_str());
    if folder == session {
        return Vec::new();
    }
    let loose = std::fs::read_dir(&folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let charts = placed.song.chart.iter().chain(placed.song.parts.iter().map(|part| &part.chart));
    let mut files: Vec<PathBuf> = loose.chain(charts.map(|chart| folder.join(chart.as_str()))).collect();
    files.sort();
    files.dedup();
    let is_shown = |path: &Path| path.file_name().is_some_and(|name| !name.to_string_lossy().starts_with('.'));
    files.retain(|path| path.is_file() && is_shown(path));
    files
        .into_iter()
        .map(|path| (path.clone(), own_place(&path, Some(songs))))
        .collect()
}

/// Where `need` of a song packed in `folder` is.
fn packed(need: Need, folder: &Path, missing: &[String]) -> Found {
    let place = match need.kind {
        NeedKind::Recording if missing.contains(&need.written) => Place::Missing {
            why: "not on the computer it was collected on".into(),
        },
        NeedKind::Recording => Place::Here,
        // One kept with the song went with it.
        NeedKind::Instrument | NeedKind::Model if Path::new(&need.written).is_relative() && folder.join(&need.written).exists() => {
            Place::Here
        }
        NeedKind::PlugIn | NeedKind::Instrument | NeedKind::Model => Place::Named,
    };
    Found { need, place }
}

impl Engine {
    pub(crate) fn run_packaging(&self, action: &actions::Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal, read::ReadAction};
        let answer = match action {
            Action::Package(PackageAction::Collect { setlist, to, zip }) => {
                serde_json::to_value(self.collect(setlist.as_deref(), Path::new(to), *zip)?)
            }
            Action::Package(PackageAction::CheckPackage { at }) => {
                serde_json::to_value(self.check_package(Path::new(at)).map_err(Refusal::Package)?)
            }
            Action::Package(PackageAction::BringIn { at }) => serde_json::to_value(self.bring_in(Path::new(at)).map_err(Refusal::Package)?),
            Action::Read(ReadAction::GetNeeds) => serde_json::to_value(self.needs()),
            _ => unreachable!("routed here by `run`"),
        };
        Ok(Some(answer.expect("our own values serialize")))
    }

    /// Everything the song open names and doesn't hold, and whether it's on
    /// this computer. A plug-in still being made counts as here.
    pub fn needs(&self) -> Vec<Found> {
        let song = self.session.folder().unwrap_or_default();
        let missing = self.missing_media();
        let off: std::collections::BTreeMap<String, String> = self
            .effects_off()
            .into_iter()
            .flatten()
            .filter(|off| !off.loading)
            .filter_map(|off| match off.effect {
                Effect::Block(block) => Some((block.to_string(), off.why)),
                Effect::Chain(_) => None,
            })
            .collect();
        let place = |need: &Need| {
            if let Some(why) = need.blocks.iter().find_map(|block| off.get(block)) {
                return Place::Missing { why: why.clone() };
            }
            let gone = match need.kind {
                NeedKind::Recording => missing.contains(&need.written),
                NeedKind::Instrument => !song.join(&need.written).exists(),
                NeedKind::PlugIn | NeedKind::Model => false,
            };
            if gone {
                Place::Missing {
                    why: "not on this computer".into(),
                }
            } else {
                Place::Here
            }
        };
        let needs = needs_of(&self.project.state()).into_iter();
        needs.map(|need| Found { place: place(&need), need }).collect()
    }

    /// The song open, or `setlist`'s that are on this computer, copied with
    /// what they play into a new folder of `to`, or a `.zip` there.
    ///
    /// # Errors
    /// Nothing to collect, no place for it, or the disk's. Nothing is left
    /// of one that wasn't finished.
    pub fn collect(&self, setlist: Option<&str>, to: &Path, zip: bool) -> Result<Collected, actions::Refusal> {
        let resolved = setlist
            .map(|setlist| self.resolved_setlist(Some(setlist), "package.collect"))
            .transpose()?;
        self.collected(resolved.as_ref(), to, zip).map_err(actions::Refusal::Package)
    }

    fn collected(&self, set: Option<&setlist::Resolved>, to: &Path, zip: bool) -> Result<Collected, PackageError> {
        let (songs, not_here) = self.to_pack(set)?;
        let name = render::safe_name(set.map_or(songs[0].title.as_str(), |set| set.setlist.name.as_str()));
        let library = self.set().map(|set| set.folders.songs);
        let whole = |path: &Path| {
            path.canonicalize()
                .or_else(|_| std::path::absolute(path))
                .unwrap_or(path.to_owned())
        };
        let place = whole(to);
        let mut kept = songs.iter().map(|song| &song.folder).chain(&library);
        if kept.any(|folder| place.starts_with(whole(folder))) {
            return Err(PackageError::AmongTheSongs {
                path: to.display().to_string(),
            });
        }
        let path = to.join(if zip { format!("{name}.zip") } else { name.clone() });
        if path.exists() {
            return Err(PackageError::AlreadyThere {
                path: path.display().to_string(),
            });
        }
        let shown = Activity::start(&self.jobs, "Collecting songs and their recordings");
        // Made beside its place, and put there whole.
        let making = to.join(format!(".{name}.collecting"));
        if making.exists() {
            std::fs::remove_dir_all(&making).map_err(disk(&making))?;
        }
        std::fs::create_dir_all(&making).map_err(disk(&making))?;
        let made = self
            .pack_into(&making, name, &songs, set.map(|set| &set.setlist), &shown)
            .and_then(|manifest| {
                if zip {
                    package_files::zipped(&making, &path)?;
                } else {
                    std::fs::rename(&making, &path).map_err(disk(&path))?;
                }
                Ok(manifest)
            });
        if making.exists() {
            // The zip has it all, or it failed and the error says why.
            let _ = std::fs::remove_dir_all(&making);
        }
        let manifest = made?;
        Ok(Collected {
            path: path.display().to_string(),
            songs: manifest.songs.len(),
            bytes: manifest.bytes(),
            left_out: manifest.left_out().into_iter().cloned().collect(),
            not_here,
        })
    }

    /// The songs asked for, each once, and the names of those that aren't
    /// on this computer.
    fn to_pack(&self, set: Option<&setlist::Resolved>) -> Result<(Vec<ToPack>, Vec<String>), PackageError> {
        let kept = self.set();
        let library = kept.as_ref().map(|set| set.folders.songs.as_path());
        let Some(set) = set else {
            let folder = self.session.folder().ok_or(PackageError::Untitled)?;
            let song = ToPack {
                title: crate::song_name(&folder),
                own: own_place(&folder, library),
                beside: Vec::new(),
                folder,
            };
            return Ok((vec![song], Vec::new()));
        };
        let known = kept.as_ref().map(|set| set.store.library()).unwrap_or_default();
        let (mut songs, mut not_here) = (Vec::<ToPack>::new(), Vec::new());
        for (entry, availability) in set.setlist.entries.iter().zip(&set.availability) {
            let setlist::Piece::Song { song, title, .. } = &entry.piece else {
                continue;
            };
            let placed = known.get_or_titled(song, title);
            let title = placed.map_or(title, |placed| &placed.song.title);
            let setlist::Availability::Here { folder, .. } = availability else {
                let name = if title.is_empty() { &song.0 } else { title };
                not_here.push(name.clone());
                continue;
            };
            let folder = PathBuf::from(folder);
            if songs.iter().any(|song| song.folder == folder) {
                continue;
            }
            let beside = library.zip(placed).map(|(songs, placed)| beside_session(placed, songs, &folder));
            songs.push(ToPack {
                title: title.clone(),
                own: own_place(&folder, library),
                beside: beside.unwrap_or_default(),
                folder,
            });
        }
        if songs.is_empty() {
            return Err(PackageError::NothingHere);
        }
        // One inside another comes after it.
        songs.sort_by_key(|song| song.own.len());
        Ok((songs, not_here))
    }

    fn pack_into(
        &self,
        making: &Path,
        name: String,
        songs: &[ToPack],
        setlist: Option<&setlist::Setlist>,
        shown: &Activity,
    ) -> Result<Manifest, PackageError> {
        let inside = making.join(SONGS);
        let mut packed_songs = Vec::new();
        for (done, song) in songs.iter().enumerate() {
            shown.at(done, songs.len());
            let target = inside.join(&song.own);
            if target.exists() {
                // It came as it was with the song around it: copied again,
                // with what it plays from elsewhere.
                std::fs::remove_dir_all(&target).map_err(disk(&target))?;
            }
            let copied = self
                .session
                .copy_of_song(&song.folder, &target)
                .map_err(|why| not_copied(&song.folder, &why))?;
            if !copied.check.song_loaded {
                return Err(PackageError::Disk {
                    path: song.folder.display().to_string(),
                    why: copied.check.why.unwrap_or_else(|| "the copy doesn't read back".into()),
                });
            }
            for (from, own) in &song.beside {
                let to = inside.join(own);
                if !to.exists() {
                    let folder = to.parent().unwrap_or(&inside);
                    std::fs::create_dir_all(folder).map_err(disk(folder))?;
                    std::fs::copy(from, &to).map_err(disk(from))?;
                }
            }
            let needs = needs_of(&copied.state).into_iter();
            packed_songs.push(PackedSong {
                title: song.title.clone(),
                folder: format!("{SONGS}/{}", song.own),
                needs: needs.map(|need| packed(need, &target, &copied.missing)).collect(),
            });
        }
        let setlist = setlist
            .map(|setlist| {
                let own = format!("{SETLISTS}/{}.setlist", setlist.id.0);
                let to = making.join(&own);
                std::fs::create_dir_all(making.join(SETLISTS)).map_err(disk(&to))?;
                std::fs::write(&to, setlist_files::text::setlist_to_text(setlist)).map_err(disk(&to))?;
                Ok(own)
            })
            .transpose()?;
        package_files::finish(
            making,
            Manifest {
                name,
                made_with: format!("{} on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS),
                setlist,
                songs: packed_songs,
                ..Manifest::default()
            },
        )
    }

    /// Every file of the package at `at` against its own list.
    ///
    /// # Errors
    /// It isn't one that can be read here.
    pub fn check_package(&self, at: &Path) -> Result<Checked, PackageError> {
        let _shown = Activity::start(&self.jobs, "Checking a package");
        Ok(Package::at(at)?.check())
    }

    /// The songs and the set of the package at `at` copied to this
    /// computer's own. A set known here by its id stays as it is.
    ///
    /// # Errors
    /// It isn't one, isn't whole, or there's no library to bring it to.
    pub fn bring_in(&self, at: &Path) -> Result<BroughtIn, PackageError> {
        let set = self.set().ok_or(PackageError::NoLibrary)?;
        let package = Package::at(at)?;
        let _shown = Activity::start(&self.jobs, "Bringing in songs");
        let own = package.manifest.setlist.as_deref().map(Path::new);
        let id = own.and_then(Path::file_stem).map(|stem| stem.to_string_lossy().into_owned());
        let is_known = set.store.setlists().setlists().any(|setlist| Some(&setlist.id.0) == id.as_ref());
        package.bring_in(&set.folders.songs, (!is_known).then_some(set.folders.setlists.as_path()))
    }
}
