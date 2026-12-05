//! Songs and setlists, the set player, the library, accounts and rooms.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s setlists actions (its arms, as they were).
    pub(crate) fn run_setlists(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal, ActionError, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        let not_served = || {
            Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })
        };
        match action {
            // Songs, setlists and playing one: once the app said where they are.
            Action::Setlist(change) => self.setlist_store().ok_or_else(not_served).and_then(|store| store.execute(change.clone()).map(|()| None).map_err(Refusal::Setlist)),
            // A set lit as one: the open song's lighting into the others'.
            Action::SetlistLighting(setlist::SetlistLighting::CopyToSet { setlist }) => {
                let store = self.setlist_store().ok_or_else(not_served)?;
                let resolved = store.resolve(setlist.clone()).map_err(Refusal::Setlist)?;
                let open = self.session.folder().ok_or(Refusal::Setlist(setlist::SetlistError::NoSongOpen))?;
                Ok(answer(Ok(copy_lighting(&self.project.state(), &open, &resolved))))
            }
            Action::Library(change) => {
                self.setlist_store().ok_or_else(not_served).and_then(|store| store.change_library(change.clone()).map(|()| None).map_err(Refusal::Setlist))
            }
            // Set playback: the performer's, which loads and plays the set's songs.
            Action::SetPlayback(act) => self.set_playback().ok_or_else(not_served).and_then(|set| set.execute(*act).map(|()| None).map_err(Refusal::SetPlayback)),
            Action::Perform(act) => self.performer().ok_or_else(not_served).and_then(|performer| performer.perform(act.clone()).map(|()| None).map_err(Refusal::Perform)),
            Action::Read(ReadAction::GetSetlists) => self.setlist_store().ok_or_else(not_served).map(|store| answer(serde_json::to_value(store.setlists()))),
            Action::Read(ReadAction::GetSetlist { setlist }) => self
                .setlist_store()
                .ok_or_else(not_served)
                .and_then(|store| store.resolve(setlist.clone()).map_err(Refusal::Setlist))
                .map(|resolved| answer(serde_json::to_value(resolved))),
            Action::Read(ReadAction::GetLibrary { query }) => self.setlist_store().ok_or_else(not_served).map(|store| {
                let library = store.library();
                match query {
                    Some(query) => answer(serde_json::to_value(library.search(query).collect::<Vec<_>>())),
                    None => answer(serde_json::to_value(&library)),
                }
            }),
            Action::Read(ReadAction::GetSetlistProblems) => self.setlist_store().ok_or_else(not_served).map(|store| answer(serde_json::to_value(store.problems()))),
            Action::Read(ReadAction::GetSetPerformance) => self.performer().ok_or_else(not_served).map(|performer| answer(serde_json::to_value(performer.performance()))),
            Action::Read(ReadAction::GetFollowedSong) => self.performer().ok_or_else(not_served).map(|performer| answer(serde_json::to_value(performer.followed()))),
            // Who one is: the app's accounts, handed over.
            Action::Account(act) => self.accounts().ok_or_else(not_served).and_then(|accounts| accounts.execute(act.clone()).map(|()| None).map_err(Refusal::Account)),
            Action::Read(ReadAction::GetAccount) => self.accounts().ok_or_else(not_served).map(|accounts| answer(serde_json::to_value(accounts.state()))),
            // The rooms: plain files in the configured folder, once the app
            // said where (`open_library`).
            Action::Room(act) => self.rooms().ok_or_else(not_served).and_then(|rooms| rooms.execute(act.clone()).map(|()| None).map_err(Refusal::Room)),
            Action::Read(ReadAction::GetRooms) => self.rooms().ok_or_else(not_served).map(|rooms| answer(serde_json::to_value(rooms.rooms()))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Keep songs and setlists in `folders` (the app's configuration,
    /// handed down) and play setlists from them. Replaces any before.
    pub fn open_setlists(&self, folders: Folders) {
        let store: SetlistStoreRef = Arc::new(Traced(FolderStore::new(folders)));
        let stage = SetStage {
            session: self.session.clone(),
            project: self.project.clone(),
            transport: self.transport.clone(),
            media: self.media.clone(),
            rate: self.config.rate.hz(),
        };
        let performer = Arc::new(Performer::new(stage, store.clone()));
        *self.setlists.lock().unwrap_or_else(PoisonError::into_inner) = Some(Setlists { store, performer });
    }

    pub(crate) fn set(&self) -> Option<Setlists> {
        self.setlists.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The app's configuration handed over: songs and setlists kept in its
    /// folders, who one is from its local person (`account-local`: no
    /// account server, no network). The accounts, for the app. To sign in
    /// at the auth server, `account_auth::AuthAccounts` goes here instead
    /// (features/setlists/WIRING.md, section 3).
    pub fn open_library(&self, config: &studio_config::Config) -> account::AccountsRef {
        self.open_setlists(Folders {
            songs: config.songs.clone(),
            setlists: config.setlists.clone(),
        });
        *self.presets.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(Traced(preset_library::PresetFiles::open(
            Some(&config.presets),
            config.factory_presets.as_deref(),
        )));
        if let Some(path) = &config.device_settings {
            *self.settings.lock().unwrap_or_else(PoisonError::into_inner) =
                Arc::new(Traced(device_settings_file::SettingsFile::open(Some(path), actions::is_action)));
            // Buffer Guard as this device's settings say (off unless they
            // say on); its block and window are the engine's from its start.
            self.set_buffer_guard(self.device_settings().render_ahead.on);
        }
        let accounts: account::AccountsRef = Arc::new(Traced(account_local::LocalAccount::new(config.person.as_deref())));
        self.open_accounts(accounts.clone());
        self.open_rooms(&config.rooms);
        self.host_plugins(config.plugin_folders.clone());
        accounts
    }

    /// Keep the rooms as files in `folder` (`room-files`). Replaces any before.
    pub fn open_rooms(&self, folder: &std::path::Path) {
        *self.rooms.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(Traced(room_files::RoomFiles::new(folder))));
    }

    pub(crate) fn rooms(&self) -> Option<room::RoomStoreRef> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Answer account actions and `get_account` from `accounts`: who one
    /// is, the app's (a local person, or an account server's). Replaces
    /// any before.
    pub fn open_accounts(&self, accounts: account::AccountsRef) {
        *self.accounts.lock().unwrap_or_else(PoisonError::into_inner) = Some(accounts);
    }

    pub(crate) fn accounts(&self) -> Option<account::AccountsRef> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The songs and setlists, once [`open_setlists`](Self::open_setlists) said where.
    pub fn setlist_store(&self) -> Option<SetlistStoreRef> {
        self.set().map(|set| set.store)
    }

    /// The setlist being played, and playing one.
    pub fn performer(&self) -> Option<SetPerformerRef> {
        self.set().map(|set| -> SetPerformerRef { Arc::new(Traced(set.performer)) })
    }

    /// Set playback, the setlist's songs one after another: the same
    /// performer, once [`open_setlists`](Self::open_setlists) said where.
    pub fn set_playback(&self) -> Option<set_playback::SetPlaybackRef> {
        self.set().map(|set| -> set_playback::SetPlaybackRef { Arc::new(Traced(set.performer)) })
    }
}

/// The setlist store and the performer, as made by [`Engine::open_setlists`].
#[derive(Clone)]
pub(crate) struct Setlists {
    pub(crate) store: SetlistStoreRef,
    pub(crate) performer: Arc<Performer<SetStage>>,
}

/// `source`'s lighting (the song open in `open`) written into the session
/// text of every other song of `set` that's here; what happened to each.
/// A song folder whose text isn't there (never saved) is left, and said.
fn copy_lighting(source: &ProjectState, open: &Path, set: &setlist::Resolved) -> serde_json::Value {
    let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b);
    let songs: Vec<serde_json::Value> = set
        .availability
        .iter()
        .filter_map(|found| match found {
            setlist::Availability::Here { folder, .. } => Some(std::path::PathBuf::from(folder)),
            _ => None,
        })
        .filter(|folder| !same(folder, open))
        .map(|folder| {
            let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let file = folder.join(format!("{name}.{}", session_history::EXTENSION));
            let done = (|| -> Result<&'static str, String> {
                let text = std::fs::read_to_string(&file).map_err(|why| format!("{}: {why} (open the song once and save it)", file.display()))?;
                let song = session_text::from_text(&text).map_err(|why| why.to_string())?;
                let actions = song.lighting_actions_from(source);
                if actions.is_empty() {
                    return Ok("same");
                }
                let lit = song.apply_all(&actions).map_err(|why| why.to_string())?;
                std::fs::write(&file, session_text::to_text(&lit)).map_err(|why| format!("{}: {why}", file.display()))?;
                Ok("changed")
            })();
            match done {
                Ok(what) => serde_json::json!({ "song": name, "folder": folder, "lighting": what }),
                Err(why) => serde_json::json!({ "song": name, "folder": folder, "refused": why }),
            }
        })
        .collect();
    serde_json::json!({ "from": open, "songs": songs })
}

/// The engine as playing a setlist needs it: handles on its own parts.
pub(crate) struct SetStage {
    pub(crate) session: SessionHistory,
    pub(crate) project: ProjectRef,
    pub(crate) transport: TransportRef,
    pub(crate) media: MediaStoreRef,
    pub(crate) rate: u32,
}

impl set_performance::Engine for SetStage {
    fn load(&self, folder: &Path) -> Result<(), String> {
        self.media.set_folder(folder.to_string_lossy().into_owned());
        self.session.open(folder).map(drop).map_err(|why| why.to_string())
    }

    fn project(&self) -> ProjectState {
        self.project.state()
    }

    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String> {
        self.project.execute_all(actions).map_err(|why| why.to_string())
    }

    fn locate(&self, seconds: f64, play: bool) -> Result<(), String> {
        // A hand-over starts the next song on its sample: no declick (its
        // old place is the song before).
        self.transport.execute(TransportAction::SeekNow { seconds }).map_err(|why| why.to_string())?;
        match play {
            // Already playing is playing: the state read back can lag on the offline output.
            true => match self.transport.execute(TransportAction::Play) {
                Ok(()) | Err(TransportError::AlreadyPlaying) => Ok(()),
                Err(why) => Err(why.to_string()),
            },
            false => Ok(()),
        }
    }

    fn stop(&self) {
        // Not playing is stopped.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    fn rate(&self) -> u32 {
        self.rate
    }
}
