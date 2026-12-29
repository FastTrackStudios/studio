//! Songs and setlists, the set player, the library, accounts and rooms.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s setlists actions (its arms, as they were).
    pub(crate) fn run_setlists(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, ActionError, Refusal, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        let not_served = || {
            Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            })
        };
        match action {
            // Songs, setlists and playing one: once the app said where they are.
            Action::Setlist(change) => self
                .setlist_store()
                .ok_or_else(not_served)
                .and_then(|store| {
                    let album = setlist::SetlistId(self.album.read().setlist);
                    let before = (!album.0.is_empty()).then(|| store.setlists());
                    store.execute(change.clone()).map_err(Refusal::Setlist)?;
                    if let Some(before) = before
                        && before.get(&album) != store.setlists().get(&album)
                    {
                        let after = store.setlists();
                        let changed = before
                            .get(&album)
                            .into_iter()
                            .flat_map(|set| &set.entries)
                            .filter(|e| after.get(&album).and_then(|s| s.entry(e.id)) != Some(*e))
                            .map(|e| e.id.0);
                        let live = if let setlist::SetlistAction::SetEntryMaster {
                            entry, part, album: plan, ..
                        } = change
                            && let Some(setlist::Piece::Song {
                                part: old, plan: previous, ..
                            }) = before.get(&album).and_then(|s| s.entry(*entry)).map(|e| &e.piece)
                            && old == part
                            && previous.album.gap_ms == plan.gap_ms
                            && previous.album.crossfade_ms == plan.crossfade_ms
                            && previous.album.fade_in_ms == plan.fade_in_ms
                            && previous.album.fade_out_ms == plan.fade_out_ms
                            && previous.album.isrc == plan.isrc
                        {
                            self.album.revise(&album.0, entry.0, crate::mixdown::album::settings(plan))
                        } else {
                            false
                        };
                        if !live {
                            self.album.invalidate(&album.0, changed);
                        }
                    }
                    Ok(())
                })
                .map(|()| {
                    self.set_edited();
                    None
                }),
            // A set lit as one: the open song's lighting into the others'.
            Action::SetlistLighting(setlist::SetlistLighting::CopyToSet { setlist }) => {
                let store = self.setlist_store().ok_or_else(not_served)?;
                let resolved = store.resolve(setlist.clone()).map_err(Refusal::Setlist)?;
                let open = self.session.folder().ok_or(Refusal::Setlist(setlist::SetlistError::NoSongOpen))?;
                Ok(answer(Ok(copy_lighting(&self.session, &self.project.state(), &open, &resolved))))
            }
            Action::Library(change) => self
                .setlist_store()
                .ok_or_else(not_served)
                .and_then(|store| store.change_library(change.clone()).map(|()| None).map_err(Refusal::Setlist)),
            // Set playback: the performer's, which loads and plays the set's songs.
            Action::SetPlayback(act) => self.set_playback().ok_or_else(not_served).and_then(|set| {
                if let set_playback::SetAction::PlaySong { song, .. } = *act {
                    self.leave_for_set().map_err(|unkept| {
                        self.tell(unkept.to_string());
                        Refusal::SetPlayback(set_playback::SetError::NotHere { song })
                    })?;
                }
                // It may go to another song.
                let _step = self.recording_step();
                set.execute(*act).map(|()| None).map_err(Refusal::SetPlayback)
            }),
            // Reference mode, with a setlist open or not.
            Action::Perform(setlist::PerformAction::Hear { by }) => self.hear(*by).map(|()| None).map_err(Refusal::Perform),
            // Studio a remote: the outside player moves, the setlist as it's heard to.
            Action::Perform(act) if let Some(sent) = self.remote_perform(act) => sent.map(|()| None),
            Action::Perform(act) => match self.performer() {
                Some(_) => self.perform(act.clone()).map(|()| None).map_err(Refusal::Perform),
                None => Err(not_served()),
            },
            Action::Read(ReadAction::GetSetlists) => self
                .setlist_store()
                .ok_or_else(not_served)
                .map(|store| answer(serde_json::to_value(store.setlists()))),
            // An event's show order, tech sheet, teams or one person's
            // schedule: the data a screen draws, and the text `studio do` prints.
            Action::Read(ReadAction::GetEventReport { event, report }) => {
                let store = self.setlist_store().ok_or_else(not_served)?;
                let made = event_report::report(&store.setlists(), event, report).map_err(Refusal::Setlist)?;
                let text = made.text();
                Ok(answer(
                    serde_json::to_value(&made).map(|report| serde_json::json!({ "report": report, "text": text })),
                ))
            }
            // What a band is told when a setlist is published again.
            Action::Read(ReadAction::GetSetlistChanges { setlist, from, to }) => {
                let store = self.setlist_store().ok_or_else(not_served)?;
                let made = event_report::changes(&store.setlists(), setlist, *from, *to).map_err(Refusal::Setlist)?;
                let text = made.text();
                Ok(answer(
                    serde_json::to_value(&made).map(|changes| serde_json::json!({ "changes": changes, "text": text })),
                ))
            }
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
            Action::Read(ReadAction::GetSetlistProblems) => self
                .setlist_store()
                .ok_or_else(not_served)
                .map(|store| answer(serde_json::to_value(store.problems()))),
            Action::Read(ReadAction::GetSetPerformance) => self
                .performer()
                .ok_or_else(not_served)
                .map(|performer| answer(serde_json::to_value(performer.performance()))),
            Action::Read(ReadAction::GetFollowedSong) => self
                .performer()
                .ok_or_else(not_served)
                .map(|performer| answer(serde_json::to_value(performer.followed()))),
            // Who one is: the app's accounts, handed over.
            Action::Account(act) => self
                .accounts()
                .ok_or_else(not_served)
                .and_then(|accounts| accounts.execute(act.clone()).map(|()| None).map_err(Refusal::Account)),
            Action::Read(ReadAction::GetAccount) => self
                .accounts()
                .ok_or_else(not_served)
                .map(|accounts| answer(serde_json::to_value(accounts.state()))),
            // The rooms: plain files in the configured folder, once the app
            // said where (`open_library`).
            Action::Room(act) => self
                .rooms()
                .ok_or_else(not_served)
                .and_then(|rooms| rooms.execute(act.clone()).map(|()| None).map_err(Refusal::Room)),
            Action::Read(ReadAction::GetRooms) => self
                .rooms()
                .ok_or_else(not_served)
                .map(|rooms| answer(serde_json::to_value(rooms.rooms()))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Keep songs and setlists in `folders` (the app's configuration,
    /// handed down) and play setlists from them. Replaces any before.
    pub fn open_setlists(&self, folders: Folders) {
        let store: SetlistStoreRef = Arc::new(Traced(FolderStore::new(folders)));
        let ready = Arc::new(Ready {
            state: Mutex::default(),
            opening: Default::default(),
            folders: Mutex::default(),
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            pages: FreePages {
                device_busy: self.mixdown.device_busy.clone(),
                transport: Arc::downgrade(&self.transport),
                pending: Default::default(),
            },
        });
        let (lighting, lighting_plays) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let plays = mix
                .kinds
                .players()
                .find(|part| part.kind() == lighting_item::KIND)
                .map(|part| project_graph::Plays {
                    kind: part.kind(),
                    outputs: part.outputs(),
                });
            (mix.lighting.clone(), plays)
        };
        let cooking = Cooking {
            source: lighting,
            plays: lighting_plays,
            rate: self.config.rate,
            cooked: Arc::default(),
            mix: Arc::downgrade(&self.mix),
        };
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).cooked_ahead = Some(cooking.clone());
        let stage = SetStage {
            media_folder: self.media_folder.clone(),
            lighting: cooking.clone(),
            mix: self.mix.clone(),
            hearing_now: self.hearing_now.clone(),
            switch_to: self.switch_to.clone(),
            land_on: self.land_on.clone(),
            play_started: self.play_started.clone(),
            preroll: self.preroll.clone(),
            lead: if matches!(self.config.output, Output::Offline) {
                0
            } else {
                2 * u64::from(self.config.block_frames)
            },
            session: self.session.clone(),
            project: self.project.clone(),
            transport: self.transport.clone(),
            recorder: self.recorder.clone(),
            song_transport: self.song_transport.clone(),
            writing: self.writing.clone(),
            media: self.media.clone(),
            tuner: self.tuner.clone(),
            streamed: self.streamed.clone(),
            ready: ready.clone(),
            rate: self.config.rate.hz(),
            loading: self.loading.clone(),
            prepare_set: self.config.prepare_set,
        };
        let performer = Arc::new(Performer::new(stage, store.clone()));
        *self.setlists.lock().unwrap_or_else(PoisonError::into_inner) = Some(Setlists { store, performer, ready });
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
            *self.mixdown.alerts.policy.lock().unwrap_or_else(PoisonError::into_inner) = self.device_settings().plugin_failure;
            if let Err(why) = self.restore_midi(&self.device_settings().midi) {
                tracing::warn!(%why,"MIDI settings could not be restored");
            }
            // The output this device chose last time, opened again.
            self.monitor_pair.set(self.device_settings().output.monitor);
            self.take_up_saved_output();
            // The reference monitor as this device left it.
            self.monitor_reference(self.device_settings().output.reference_monitor);
        }
        // Honour a saved off. Block and window were set at startup.
        self.set_buffer_guard(self.device_settings().render_ahead.on);
        self.set_low_latency(LowLatency::from_setting(self.device_settings().recording.low_latency));
        let accounts: account::AccountsRef = Arc::new(Traced(account_local::LocalAccount::new(config.person.as_deref())));
        self.open_accounts(accounts.clone());
        self.open_rooms(&config.rooms);
        self.open_effect_library(&config.lighting_effects);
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

    /// The setlist being played, and playing one. A setlist opened is
    /// made ready, every song of it, on a thread of its own
    /// ([`setlist_ready`](Self::setlist_ready)).
    pub fn performer(&self) -> Option<SetPerformerRef> {
        self.set().map(|set| -> SetPerformerRef { Arc::new(Traced(set.performer)) })
    }

    /// Play the setlist: `action` performed, and the song it switched to
    /// (if it did) opened as every open makes it
    /// ([`song_opened_if_new`](Self::song_opened_if_new)). The way a window
    /// performs: [`performer`](Self::performer)'s own `perform` switches
    /// songs without their on-open steps, until the engine next runs.
    pub fn perform(&self, action: setlist::PerformAction) -> Result<(), setlist::PerformError> {
        // Pressed as this song's last moment plays, the set already rolling
        // on: the next song is the one coming in, not the one after it.
        if action == setlist::PerformAction::NextSong && self.rolling_on() {
            return Ok(());
        }
        self.go_on(action)
    }

    /// The setlists were edited: the song open takes what its set now says
    /// of it (its key), unless it plays.
    pub fn set_edited(&self) {
        let taken = self.set().map_or(Ok(()), |set| set.performer.take_edits());
        if let Err(why) = taken {
            tracing::warn!(error = %why, "the song open didn't take its setlist's change");
        }
    }

    /// [`perform`](Self::perform), also when it's the set going on by itself.
    pub(crate) fn go_on(&self, action: setlist::PerformAction) -> Result<(), setlist::PerformError> {
        use setlist::PerformAction as Act;
        use setlist::SetPerformer as _;
        let performer = self.performer().ok_or(setlist::PerformError::NothingOpen)?;
        // The song open may be left for another: what its plug-ins' windows
        // did is kept first, while their instances are still its.
        if matches!(
            action,
            Act::OpenSetlist { .. } | Act::NextSong | Act::PreviousSong | Act::GoToSong { .. }
        ) {
            self.leave_for_set().map_err(|unkept| setlist::PerformError::Stage {
                folder: unkept.folder,
                why: unkept.why,
            })?;
        }
        // As the transport's Stop does: the recording ends with it, its takes
        // in the song.
        if matches!(action, Act::StopSetlist | Act::CloseSetlist)
            && let Some(Err(why)) = self.stop_if_recording()
        {
            tracing::warn!(%why, "recording stopped with the set, not as it should");
            self.tell(format!("Recording stopped with the set: {why}"));
        }
        let done = {
            // Never while a recording's takes are being put in the song open.
            let _step = self.recording_step();
            performer.perform(action)
        };
        if done.is_err() {
            // Refused once its song was open: what plays of that isn't left
            // waiting for a landing that won't come.
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.release_at(0);
        }
        self.song_opened_if_new();
        // The song Studio shows is the one its positions are in: a click
        // sent to an outside player is placed in it before that player has
        // said where it is.
        if let Some(performance) = performer.performance() {
            self.link.lock().unwrap_or_else(PoisonError::into_inner).entry = Some(performance.current.0);
        }
        done
    }

    /// Whether the set has gone to its next song by itself and the song
    /// before it still plays out ([`roll_on`](Self::roll_on)).
    fn rolling_on(&self) -> bool {
        use transport::Transport as _;
        self.rolls_at(&self.transport.sent(), self.transport.now())
    }

    /// Whether the next song is open and about to land.
    pub(crate) fn comes_in(&self, state: &transport::TransportState) -> bool {
        use transport::Transport as _;
        state.locating.is_some()
            && self.rolls_at(state, self.transport.now())
            && self.rolls_in_at.load(std::sync::atomic::Ordering::Acquire) != u64::MAX
    }

    fn rolls_at(&self, state: &transport::TransportState, now: u64) -> bool {
        let lands = self.rolls_in_at.load(std::sync::atomic::Ordering::Acquire);
        let coming = state.locating.is_some_and(|locate| locate.on_block && locate.at == lands);
        state.playing && (lands == u64::MAX || coming && now < lands)
    }

    /// The song of the set the playhead is in, and where: the one before
    /// while the set has gone on to its next and that one still plays out.
    pub fn heard_now(&self) -> HeardNow {
        use setlist::SetPerformer as _;
        use transport::Transport as _;
        let performance = self.performer().and_then(|performer| performer.performance());
        let (state, now) = (self.transport.sent(), self.transport.now());
        let before = self
            .rolls_at(&state, now)
            .then(|| self.rolled.lock().unwrap_or_else(PoisonError::into_inner).clone())
            .flatten();
        HeardNow {
            plays_out: before.is_some(),
            performance: before.map(|rolled| rolled.from).or(performance),
            seconds: state.rate.seconds(state.position_at(now)).0,
            playing: state.playing,
        }
    }

    /// The last time the set went on by itself: from before the new song
    /// came in until three seconds after (longer than a leader is quiet
    /// before its link reads lost).
    pub fn rolled(&self) -> Option<RolledOn> {
        use setlist::SetPerformer as _;
        use transport::Transport as _;
        let rolled = self.rolled.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        let to = self.performer()?.performance()?.current;
        let now = self.transport.now();
        (now < rolled.lands + 3 * u64::from(self.config.rate.hz())).then_some(RolledOn {
            from: rolled.from.current,
            end: rolled.end,
            to,
            landed: now >= rolled.lands,
        })
    }

    /// Hear every song `by` from now: reference mode (each song's
    /// references alone, nothing else loaded, the click silent) or as each
    /// session says. With a setlist open it's the setlist's (`perform.hear`:
    /// its songs made ready again, saved with it); without one, the
    /// engine's, kept for the setlist opened next. Changes no session.
    pub fn hear(&self, by: setlist::Hearing) -> Result<(), setlist::PerformError> {
        if self.performer().and_then(|performer| performer.performance()).is_some() {
            return self.perform(setlist::PerformAction::Hear { by });
        }
        self.hear_next(by);
        Ok(())
    }

    /// Hear the setlist opened next `by`: the one open doesn't keep it.
    pub fn hear_next(&self, by: setlist::Hearing) {
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hear(by, &self.project.state());
    }

    /// How songs are heard now ([`hear`](Self::hear)).
    pub fn hearing(&self) -> setlist::Hearing {
        *self.hearing_now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The song in `folder` as it is in the engine: the one open (as it
    /// is now), or one of the setlist made ready (as it was made ready, or
    /// left). For a window to build its view of each song ahead. `None` for
    /// a song not open and not made ready.
    pub fn prepared_song(&self, folder: &std::path::Path) -> Option<ProjectState> {
        let same = |a: &std::path::Path, b: &std::path::Path| {
            a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b) || a == b
        };
        if self.session.folder().is_some_and(|open| same(&open, folder)) {
            return Some(self.project.state());
        }
        self.session.prepared_state(folder)
    }

    /// How far the setlist open is made ready: songs and files.
    pub fn setlist_ready(&self) -> Option<Readiness> {
        self.set()
            .map(|set| *set.ready.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Set playback, the setlist's songs one after another: the same
    /// performer, once [`open_setlists`](Self::open_setlists) said where.
    pub fn set_playback(&self) -> Option<set_playback::SetPlaybackRef> {
        self.set()
            .map(|set| -> set_playback::SetPlaybackRef { Arc::new(Traced(set.performer)) })
    }
}

/// The set gone on by itself: from where, and the frame the next song
/// comes in on.
#[derive(Debug, Clone)]
pub(crate) struct Rolled {
    pub(crate) from: setlist::Performance,
    /// Where that song ends, seconds.
    pub(crate) end: f64,
    pub(crate) lands: u64,
}

/// The set gone on by itself ([`Engine::rolled`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RolledOn {
    pub from: setlist::EntryId,
    /// Where that song ends, seconds.
    pub end: f64,
    /// The song it went to; `from` while that's being opened.
    pub to: setlist::EntryId,
    /// Whether it has come in.
    pub landed: bool,
}

/// What's heard of the set at one moment ([`Engine::heard_now`]).
#[derive(Debug, Clone, PartialEq)]
pub struct HeardNow {
    pub performance: Option<setlist::Performance>,
    /// Where in that song, seconds.
    pub seconds: f64,
    pub playing: bool,
    /// Its last moment: the next song is the project already.
    pub plays_out: bool,
}

/// The setlist store and the performer, as made by [`Engine::open_setlists`].
#[derive(Clone)]
pub(crate) struct Setlists {
    pub(crate) store: SetlistStoreRef,
    pub(crate) performer: Arc<Performer<SetStage>>,
    pub(crate) ready: Arc<Ready>,
}

/// How far the setlist open is made ready (every song's media that's
/// loaded whole loaded, so going to a song reads nothing from disk but
/// where it's streamed from).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Readiness {
    /// The setlist's songs that are here, and those made ready so far.
    pub songs: usize,
    pub ready: usize,
    /// Files loaded whole, and files left to stream while they play.
    pub loaded: usize,
    pub streamed: usize,
    /// Every song is ready.
    pub done: bool,
}

/// The readiness, and which opening it's for (a later one stops it).
pub(crate) struct Ready {
    pub(crate) state: Mutex<Readiness>,
    pub(crate) opening: std::sync::atomic::AtomicU64,
    /// Its songs, as it was opened.
    folders: Mutex<Vec<std::path::PathBuf>>,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pages: FreePages,
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
struct FreePages {
    device_busy: Arc<dyn Fn() -> bool + Send + Sync>,
    transport: std::sync::Weak<dyn transport::DynTransport>,
    pending: std::sync::atomic::AtomicBool,
}

impl Ready {
    /// glibc keeps the departed song's free pages in worker arenas. Trimming
    /// locks those arenas, including ones a live plug-in might allocate from.
    /// Coalesce changes until the device is idle, outside the engine locks.
    fn release_free_pages(self: &Arc<Self>) {
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            use std::sync::atomic::Ordering;
            if self.pages.pending.swap(true, Ordering::AcqRel) {
                return;
            }
            let ready = Arc::downgrade(self);
            let spawned = std::thread::Builder::new().name("setlist memory".into()).spawn(move || {
                loop {
                    // Let a queued start reach the device before testing for rest.
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let Some(ready) = ready.upgrade() else { return };
                    let Some(transport) = ready.pages.transport.upgrade() else { return };
                    if (ready.pages.device_busy)() || transport.sent().playing || transport.state().playing {
                        continue;
                    }
                    ready.pages.pending.store(false, Ordering::Release);
                    // SAFETY: malloc_trim is thread-safe and takes only a padding size.
                    unsafe {
                        libc::malloc_trim(0);
                    }
                    return;
                }
            });
            if let Err(why) = spawned {
                self.pages.pending.store(false, Ordering::Release);
                tracing::warn!(%why, "unable to return free setlist memory");
            }
        }
    }
}

/// Every song in `folders` made ready, on a thread of its own: its session
/// opened ahead (`SessionHistory::prepare`: going to it swaps it in), and
/// each audio item's media loaded whole when playing would load it
/// (streamed media is left to stream), its tuned takes listened to. A setlist opened after stops it and
/// drops what the one before made ready.
fn prepare(
    session: &SessionHistory,
    media: &Arc<Traced<media_store::FileStore>>,
    tuner: &vocal_tuning::TunerRef,
    lighting: &Cooking,
    mix: &Arc<Mutex<Mix>>,
    ready: &Arc<Ready>,
    folders: &[std::path::PathBuf],
) {
    use std::sync::atomic::Ordering;
    let folders = folders.to_vec();
    let opening = ready.opening.fetch_add(1, Ordering::AcqRel) + 1;
    *ready.state.lock().unwrap_or_else(PoisonError::into_inner) = Readiness {
        songs: folders.len(),
        ..Readiness::default()
    };
    session.forget_prepared();
    media.0.forget_prepared();
    // The same songs heard another way keep their files: they're heard the
    // first way again at once.
    let before = std::mem::replace(&mut *ready.folders.lock().unwrap_or_else(PoisonError::into_inner), folders.clone());
    if before != folders {
        media.0.another_setlist();
    }
    lighting.forget();
    mix.lock().unwrap_or_else(PoisonError::into_inner).forget_players();
    make_ready(session, media, tuner, lighting, mix, ready, folders, opening);
}

/// `folders` made ready on a thread, while `opening` is the setlist open.
#[expect(
    clippy::too_many_arguments,
    reason = "The worker takes only the services it needs to prepare this opening."
)]
fn make_ready(
    session: &SessionHistory,
    media: &Arc<Traced<media_store::FileStore>>,
    tuner: &vocal_tuning::TunerRef,
    lighting: &Cooking,
    mix: &Arc<Mutex<Mix>>,
    ready: &Arc<Ready>,
    folders: Vec<std::path::PathBuf>,
    opening: u64,
) {
    use std::sync::atomic::Ordering;
    let (session, media, tuner) = (session.clone(), media.clone(), tuner.clone());
    let (lighting, mix, ready) = (lighting.clone(), mix.clone(), ready.clone());
    let spawned = std::thread::Builder::new().name("setlist ready".into()).spawn(move || {
        // Another setlist's by now: nothing more of this one goes anywhere.
        // Asked under the lock of what's changed next.
        let over = || ready.opening.load(Ordering::Acquire) != opening;
        let mut to_hear = Vec::new();
        for folder in folders {
            if over() {
                return;
            }
            if let Err(why) = session.prepare(&folder) {
                tracing::warn!(folder = %folder.display(), %why, "a song couldn't be made ready: it opens when it's gone to");
            }
            // Its media before its players: they're told what to play once,
            // here, and not again as the song comes in, so a file still
            // loading then would leave its item silent.
            let reference = mix.lock().unwrap_or_else(PoisonError::into_inner).hearing;
            let (loaded, streamed) = prepare_song(&media.0, &folder, reference);
            if let Some(project) = session.prepared_state(&folder) {
                lighting.cook(&folder, &project);
                let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
                if over() {
                    return;
                }
                mix.check_items(&project);
                mix.prepare_players(Cooking::key(&folder), &folder, &project);
                if !reference.is_reference() && !tuned_takes(&project).is_empty() {
                    to_hear.push(folder);
                }
            }
            let mut state = ready.state.lock().unwrap_or_else(PoisonError::into_inner);
            if over() {
                return;
            }
            state.ready += 1;
            state.loaded += loaded;
            state.streamed += streamed;
        }
        if !over() {
            media.0.forget_before();
        }
        // Their tuned takes last: one never listened to before takes seconds,
        // and every song plays without waiting for it.
        for folder in to_hear {
            let Some(project) = session.prepared_state(&folder) else { continue };
            let named = folder.to_string_lossy().into_owned();
            let mut held = Vec::new();
            for (source, tuning) in tuned_takes(&project) {
                if over() {
                    return;
                }
                held.extend(tuner.take_ahead(named.clone(), source, tuning, lighting.rate.hz()));
            }
            // Held till its players, told again what to play, have them.
            let Some(project) = session.prepared_state(&folder) else { continue };
            let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
            if over() {
                return;
            }
            mix.follow_prepared(&Cooking::key(&folder), &folder, &project);
        }
        if !over() && opening > 1 {
            ready.release_free_pages();
        }
        let mut state = ready.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !over() {
            state.done = state.ready >= state.songs;
        }
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "no thread to make the setlist ready: each song loads when it's gone to");
    }
}

/// Lit songs' lights built ahead, by folder, offered to the lighting
/// source as each comes in (`LightingSource::cook`, `offer`).
#[derive(Clone)]
pub(crate) struct Cooking {
    pub(crate) source: LightingSource,
    /// The lighting kind's player part, as the graph describes it.
    pub(crate) plays: Option<project_graph::Plays>,
    pub(crate) rate: time::SampleRate,
    /// Each song's lights, taken whole when it comes in (a switch copies
    /// nothing) and built again after, off the switch.
    pub(crate) cooked: Arc<Mutex<Kept>>,
    /// The engine's mix, for the effect library its stage lays in (weak:
    /// the mix keeps this, to build songs again when the library changes).
    pub(crate) mix: std::sync::Weak<Mutex<Mix>>,
}

/// Each song's lights by folder, and what they were built from.
type Kept = std::collections::HashMap<std::path::PathBuf, Song>;

/// A song's lights built ahead.
pub(crate) struct Song {
    /// `None` from its coming in until they're built again.
    cooked: Option<lighting_item_player::Cooked>,
    /// Its project, to build it again from.
    project: Arc<ProjectState>,
    /// The library's files it plays, as they were ([`library_stamp`]).
    stamp: u64,
}

impl Cooking {
    pub(crate) fn key(folder: &Path) -> std::path::PathBuf {
        folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf())
    }

    /// `project`'s lights (the song in `folder`) built now, kept for when
    /// it comes in. Nothing for a song with no lighting items.
    fn cook(&self, folder: &Path, project: &ProjectState) {
        let (key, project) = (Self::key(folder), Arc::new(project.clone()));
        if let Some(song) = self.cooked_from(&key, project) {
            self.cooked.lock().unwrap_or_else(PoisonError::into_inner).insert(key, song);
        }
    }

    /// The song at `key` built again from `project`, the one it was built
    /// from: nothing if it was built from a newer one, or let go, meanwhile.
    fn cook_shared(&self, key: &Path, project: Arc<ProjectState>) {
        let Some(song) = self.cooked_from(key, project) else { return };
        let mut songs = self.cooked.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kept) = songs.get_mut(key).filter(|kept| Arc::ptr_eq(&kept.project, &song.project)) {
            *kept = song;
        }
    }

    fn cooked_from(&self, key: &Path, project: Arc<ProjectState>) -> Option<Song> {
        let plays = self.plays.as_ref()?;
        let timeline = lighting_timeline(&project, plays);
        if timeline.is_empty() {
            return None;
        }
        let rig = show_import::pairing::rig(&project);
        let mut stage = show_cook::Stage::from_project(&rig.patch, &rig.fixtures, &rig.show);
        let stamp = match self.library() {
            Some(folder) => folder.0.with(|library| {
                super::mix::lay_library(&mut stage, library, folder.0.last_good());
                library_stamp(library, &timeline, &project)
            }),
            None => 0,
        };
        // What its per-frame effects hear, worked out now (as the song open's is).
        if stage.per_frame.is_some() {
            let analysed = crate::song_analysis::kept_analysis(key, &project, &mut Default::default());
            stage.music = Some(Arc::new(crate::song_analysis::music(&project, analysed.as_deref())));
        }
        let song = lighting_item_player::Cook {
            stage,
            show: &project.show.lists,
            timeline,
            tempo: &project.tempo,
            safety: &rig.safety,
            desk: &project.show.desk,
            palettes: &project.show.palettes,
        };
        let cooked = Some(self.source.cook(song, self.rate, show_player::DEFAULT_RATE_HZ));
        Some(Song { cooked, project, stamp })
    }

    fn library(&self) -> Option<Arc<Traced<effect_library_folder::FolderLibrary>>> {
        self.mix
            .upgrade()?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .effect_library
            .clone()
    }

    /// Every song built ahead whose library files changed since (an
    /// effect, a MAtricks preset or a module it plays) built again, now.
    pub(crate) fn cook_again(&self) {
        let Some(plays) = &self.plays else { return };
        let Some(library) = self.library() else { return };
        let songs: Vec<(std::path::PathBuf, Arc<ProjectState>, u64)> = self
            .cooked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(key, song)| (key.clone(), song.project.clone(), song.stamp))
            .collect();
        for (key, project, stamp) in songs {
            let now = library
                .0
                .with(|library| library_stamp(library, &lighting_timeline(&project, plays), &project));
            if now != stamp {
                self.cook_shared(&key, project);
            }
        }
    }

    /// The song's lights built ahead, taken whole: those for its next
    /// coming in are built again on a thread of their own (off the switch),
    /// so a set holds each song's lights once.
    fn take(&self, folder: &Path) -> Option<lighting_item_player::Cooked> {
        let key = Self::key(folder);
        let mut songs = self.cooked.lock().unwrap_or_else(PoisonError::into_inner);
        let song = songs.get_mut(&key)?;
        let taken = song.cooked.take()?;
        let project = song.project.clone();
        drop(songs);
        let again = self.clone();
        let spawned = std::thread::Builder::new()
            .name("setlist lights again".into())
            .spawn(move || again.cook_shared(&key, project));
        if let Err(why) = spawned {
            tracing::warn!(%why, "no thread to build the song's lights again: its next coming in builds them");
        }
        Some(taken)
    }

    fn forget(&self) {
        self.cooked.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

/// A stamp of the library's files `timeline` and `project`'s show name (as
/// a quoted string anywhere in them): each one's source, and the modules
/// when it names any. The same stamp, the same lights.
fn library_stamp(library: &light_effect_library::Library, timeline: &[item::Item], project: &ProjectState) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let text = serde_json::to_string(&(timeline, &project.show)).unwrap_or_default();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut named = false;
    for entry in library.entries() {
        let quoted = serde_json::to_string(&entry.name).unwrap_or_default();
        if text.contains(&quoted) {
            named = true;
            entry.name.hash(&mut hasher);
            library.source(&entry.name).hash(&mut hasher);
        }
    }
    if named {
        for module in library.modules() {
            module.hash(&mut hasher);
            library.module(module).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Every lighting track's items, in track order, as the players follow
/// them (a track muted with its fader plays nothing).
fn lighting_timeline(project: &ProjectState, plays: &project_graph::Plays) -> Vec<item::Item> {
    let mut tracks: Vec<TrackId> = project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == lighting_item::KIND)
        .map(|item| item.track)
        .collect();
    tracks.sort();
    tracks.dedup();
    tracks
        .into_iter()
        .filter(|id| !project_graph::muted_with_its_fader(project, *id, plays))
        .flat_map(|id| {
            project
                .items
                .on(id)
                .filter(|item| item.kind == lighting_item::KIND)
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The song in `folder` made ready: each audio item's media (a relative
/// name found from the folder) prepared as playing it would. Files loaded
/// whole, files left to stream. In reference mode, its references' files
/// alone: nothing else is ever read.
fn prepare_song(media: &media_store::FileStore, folder: &Path, reference: setlist::Hearing) -> (usize, usize) {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let file = folder.join(format!("{name}.{}", session_history::EXTENSION));
    let Some(song) = session_text::light_show::read_whole(&file)
        .ok()
        .and_then(|text| session_text::from_text(&text).ok())
    else {
        return (0, 0);
    };
    let song = match reference
        .is_reference()
        .then(|| reference_playback::heard_by_reference(&song, |kind| kind == audio_item::KIND, reference.guide()))
        .flatten()
    {
        Some(heard) => heard,
        None => song,
    };
    // Its items' and their takes', and the guides its stretched ones keep
    // their phase with.
    let mut sources: Vec<String> = audio_item::sources(song.items.all())
        .map(|source| {
            let path = Path::new(source);
            if path.is_absolute() {
                source.to_owned()
            } else {
                folder.join(path).to_string_lossy().into_owned()
            }
        })
        .collect();
    sources.sort();
    sources.dedup();
    let (mut loaded, mut streamed) = (0, 0);
    for source in sources {
        match media.prepare(media::MediaId(source)) {
            Ok(true) => loaded += 1,
            Ok(false) => streamed += 1,
            // Not here or unreadable: its item is silent when it plays, as now.
            Err(_) => {}
        }
    }
    (loaded, streamed)
}

/// The recordings `project` plays tuned, and how: its items' and their
/// takes', each once.
fn tuned_takes(project: &ProjectState) -> Vec<(media::MediaId, vocal_tuning::Tuning)> {
    let mut found: Vec<(media::MediaId, vocal_tuning::Tuning)> = Vec::new();
    for item in project.items.all().iter().filter(|item| item.kind == audio_item::KIND) {
        for data in std::iter::once(&item.data).chain(item.takes.iter().map(|take| &take.data)) {
            let tuning = vocal_tuning::Tuning::from_data(data).filter(vocal_tuning::Tuning::is_heard);
            let source = audio_item::AudioItem::from_data(data).map(|audio| audio.source);
            if let Some(take) = source.zip(tuning)
                && !found.contains(&take)
            {
                found.push(take);
            }
        }
    }
    found
}

/// `source`'s lighting (the song open in `open`) put in every other song of
/// `set` that's here, each through its own history (`SessionHistory::song`)
/// and saved: what was done in one since its last save stays. What happened
/// to each. A song folder with nothing of a session in it is left, and said.
fn copy_lighting(session: &SessionHistory, source: &ProjectState, open: &Path, set: &setlist::Resolved) -> serde_json::Value {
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
                if !file.exists() && !folder.join(session_history::HISTORY).exists() {
                    return Err(format!("{}: no song there (open the song once and save it)", file.display()));
                }
                let Some(song) = session.song(&folder).map_err(|why| why.to_string())? else {
                    return Ok("same"); // Opened meanwhile: it's the song copied from.
                };
                if let Some((Some(show), _)) = song.light_shows() {
                    return Err(format!(
                        "it plays the light show \"{show}\" from its own file: choose a show for it instead"
                    ));
                }
                let actions = song.state().lighting_actions_from(source);
                if actions.is_empty() {
                    return Ok("same");
                }
                song.execute_all(&actions).map_err(|why| why.to_string())?;
                song.save().map_err(|why| why.to_string())?;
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
    /// The same base for relative recordings in offline renders as in playback.
    media_folder: Arc<Mutex<String>>,
    pub(crate) session: SessionHistory,
    pub(crate) project: ProjectRef,
    pub(crate) transport: TransportRef,
    pub(crate) recorder: Arc<recorder::Recorder>,
    /// The rides still going as a song is left.
    pub(crate) writing: Arc<crate::parts::writing::Writing>,
    pub(crate) media: MediaStoreRef,
    /// Who tunes its vocals: another song's recording of one name is another.
    pub(crate) tuner: vocal_tuning::TunerRef,
    /// The media store itself, to make songs ready in.
    pub(crate) streamed: Arc<Traced<media_store::FileStore>>,
    /// The song's tempo and meter, told to the transport.
    pub(crate) song_transport: Arc<crate::song_transport::SongTransport>,
    /// Each lit song's lights, built ahead.
    pub(crate) lighting: Cooking,
    /// The mix, to check each song's items in ahead.
    pub(crate) mix: Arc<Mutex<Mix>>,
    /// How songs are heard now, read without the mix's lock.
    pub(crate) hearing_now: Arc<Mutex<setlist::Hearing>>,
    /// Where to land a song gone to by an outside player (the place it
    /// says), in place of the song's start.
    pub(crate) switch_to: Arc<Mutex<Option<f64>>>,
    /// The frame a song rolled into on a real-time output starts on (the
    /// one after the last of the song before), in place of a couple of
    /// blocks on.
    pub(crate) land_on: Arc<Mutex<Option<u64>>>,
    /// Where play started ([`Engine::play_started`]): in the song come to,
    /// its landing place, so a stop never goes to a place of the one before.
    pub(crate) play_started: Arc<Mutex<Option<f64>>>,
    /// A seek's pre-roll under way: the set's own moves take it back.
    pub(crate) preroll: Arc<Mutex<super::transport::Preroll>>,
    /// How far ahead of the clock a song's landing is put, frames: two
    /// blocks on a real-time output (the audio thread may start a block
    /// while the landing is being sent), none offline (nothing renders
    /// meanwhile, and a set's hand-over lands on its exact frame).
    pub(crate) lead: u64,
    pub(crate) ready: Arc<Ready>,
    pub(crate) rate: u32,
    /// The load a song's opening reports into (`read.get_load`).
    pub(crate) loading: crate::load_feed::Feed,
    /// Whether every song is made ready ahead ([`crate::Config::prepare_set`]).
    pub(crate) prepare_set: bool,
}

impl SetStage {
    /// Recordings are found, and heard, in `folder` from now on.
    fn media_moves(&self, folder: &Path) {
        let folder = folder.to_string_lossy().into_owned();
        self.media.set_folder(folder.clone());
        self.tuner.set_folder(folder);
    }
}

impl set_performance::Engine for SetStage {
    fn load(&self, folder: &Path) -> Result<(), String> {
        let at = super::transport::playhead_of(&*self.transport);
        // What a plug-in's window did and nobody has kept yet is the song's
        // before. A preset may have changed without a notification.
        self.writing.hear_editors(&self.project, &self.mix, at, std::time::Instant::now());
        let open = self.writing.blocks_with_open_editors(&self.mix);
        self.writing.keep_changes(&self.session, &self.project, &self.mix, open);
        self.media_moves(folder);
        // Its lights built ahead, offered to the build its coming in makes.
        if let Some(cooked) = self.lighting.take(folder) {
            self.lighting.source.offer(cooked);
        }
        // What's recording is the song's before, till this one lands:
        // nothing of this one goes in it (`Engine::recording_over` puts the
        // takes where they belong).
        self.recorder.cut(*self.land_on.lock().unwrap_or_else(PoisonError::into_inner));
        let outgoing = self.session.folder();
        self.song_transport.opens_in_a_set();
        self.writing.end_rides(&self.project, &self.mix, at);
        // Its players made ready swapped in by the follow its opening makes.
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).coming = Some(Cooking::key(folder));
        self.loading
            .session(folder, loading::Opening::SetlistSong, || self.session.open_in_a_set(folder))
            .map_err(|why| {
                // The song open stays, its recordings where they were.
                self.song_transport.stays();
                self.mix.lock().unwrap_or_else(PoisonError::into_inner).coming = None;
                if let Some(open) = &outgoing {
                    self.media_moves(open);
                }
                why.to_string()
            })?;
        *self.media_folder.lock().unwrap_or_else(PoisonError::into_inner) = folder.display().to_string();
        if !self.prepare_set {
            // Only the songs in play kept: the files of those left behind
            // (the one before, once its players are gone) let go, and the
            // song left isn't built again to keep.
            self.streamed.0.forget_unplayed();
            return Ok(());
        }
        // What still played of a setlist before as this one was made ready.
        if self.ready.state.lock().unwrap_or_else(PoisonError::into_inner).done {
            self.streamed.0.forget_before();
        }
        // The song left: its lights built again from it as it was left (an
        // edit while it played), replacing those kept.
        if let Some(outgoing) = outgoing.filter(|outgoing| outgoing.as_path() != folder) {
            let (session, lighting, ready) = (self.session.clone(), self.lighting.clone(), self.ready.clone());
            let spawned = std::thread::Builder::new().name("setlist lights".into()).spawn(move || {
                if let Some(project) = session.prepared_state(&outgoing) {
                    lighting.cook(&outgoing, &project);
                }
                ready.release_free_pages();
            });
            if let Err(why) = spawned {
                tracing::warn!(%why, "no thread to build the song's lights again: they're built when it comes back");
            }
        }
        Ok(())
    }

    /// Compared as the disk names them: a folder is reached by several paths.
    fn is_open(&self, folder: &Path) -> bool {
        self.session
            .folder()
            .is_some_and(|open| open == folder || Cooking::key(&open) == Cooking::key(folder))
    }

    fn project(&self) -> ProjectState {
        self.project.state()
    }

    fn change(&self, actions: Vec<ProjectAction>) -> Result<(), String> {
        self.project.execute_all(actions).map_err(|why| why.to_string())
    }

    fn locate(&self, seconds: f64, play: bool) -> Result<(), String> {
        use transport::Transport as _;
        // Where an outside player says, when it's what went to the song.
        let outside = self.switch_to.lock().unwrap_or_else(PoisonError::into_inner).take();
        let land_on = self.land_on.lock().unwrap_or_else(PoisonError::into_inner).take();
        // A seek's pre-roll under way was playing: the song goes on doing so.
        let play = self.preroll.lock().unwrap_or_else(PoisonError::into_inner).cancel() || play;
        *self.play_started.lock().unwrap_or_else(PoisonError::into_inner) = Some(outside.unwrap_or(seconds));
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        // Read ahead there first, as a person's own seek is: a song further
        // on in one long recording starts at once, not when the disk has
        // caught up.
        if play || self.transport.sent().playing {
            mix.land(outside.unwrap_or(seconds));
        }
        // Rolled into while playing: the song starts on the frame after the
        // last of the one before (or as soon after as it can).
        if let (Some(frame), true) = (land_on, self.transport.sent().playing) {
            let soonest = self.transport.now() + self.lead;
            if frame <= soonest && mix.levels_wait {
                // Opened with no time left: its levels come with it.
                mix.levels_land(&self.project.state());
            }
            let from = frame.max(soonest);
            self.transport
                .execute(TransportAction::LocateOnBlock { seconds, from })
                .map_err(|why| why.to_string())?;
            let at = if mix.graph.is_holding() { from } else { 0 };
            mix.graph.release_at(at);
            return Ok(());
        }
        // A song came in while playing: the playhead lands on the block its
        // graph is taken on, a couple of blocks on, both at once, no fade.
        if mix.graph.is_holding() && self.transport.sent().playing {
            let now = self.transport.now();
            let from = now + self.lead;
            // An outside player's place is where it is now: landed where it
            // will be by then.
            let seconds = outside.map_or(seconds, |at| at + (from - now) as f64 / f64::from(self.rate));
            self.transport
                .execute(TransportAction::LocateOnBlock { seconds, from })
                .map_err(|why| why.to_string())?;
            mix.graph.release_at(from);
            return Ok(());
        }
        // Stopped (or nothing held): there now, the graph from the next block.
        let seconds = outside.unwrap_or(seconds);
        mix.graph.release_at(0);
        drop(mix);
        // A hand-over starts the next song on its sample: no declick (its
        // old place is the song before).
        self.transport
            .execute(TransportAction::SeekNow { seconds })
            .map_err(|why| why.to_string())?;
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
        self.preroll.lock().unwrap_or_else(PoisonError::into_inner).cancel();
        // Not playing is stopped.
        let _ = self.transport.execute(TransportAction::Stop);
    }

    fn playing(&self) -> bool {
        use transport::Transport as _;
        // During a seek's pre-roll it's as good as playing.
        self.transport.sent().playing || self.preroll.lock().unwrap_or_else(PoisonError::into_inner).under_way()
    }

    fn leave_song(&self) {
        use transport::Transport as _;
        // Its loop is a stretch of its own timeline. The players are told
        // here: another part of the same session is no change of project.
        if self.transport.sent().looping && self.transport.execute(TransportAction::SetLooping { on: false }).is_ok() {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if mix.set_looping(None) {
                mix.follow(&self.project.state());
            }
        }
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn prepare(&self, folders: &[std::path::PathBuf]) {
        // Not ahead: what the set before made ready dropped all the same.
        let folders = if self.prepare_set { folders } else { &[] };
        prepare(
            &self.session,
            &self.streamed,
            &self.tuner,
            &self.lighting,
            &self.mix,
            &self.ready,
            folders,
        );
    }

    fn prepare_more(&self, folders: &[std::path::PathBuf]) {
        if !self.prepare_set {
            return;
        }
        {
            let mut state = self.ready.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.songs += folders.len();
            state.done = false;
        }
        let opening = self.ready.opening.load(std::sync::atomic::Ordering::Acquire);
        let folders = folders.to_vec();
        make_ready(
            &self.session,
            &self.streamed,
            &self.tuner,
            &self.lighting,
            &self.mix,
            &self.ready,
            folders,
            opening,
        );
    }

    fn hear(&self, by: setlist::Hearing) {
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hear(by, &self.project.state());
    }

    fn hearing(&self) -> setlist::Hearing {
        *self.hearing_now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
