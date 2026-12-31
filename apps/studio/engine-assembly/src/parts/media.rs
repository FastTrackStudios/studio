//! Media: where the song's files are found, the item kinds that play them, and streaming.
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
    /// The local window is starting. Offline graphs and setlists always
    /// receive the complete song.
    pub fn open_at_playhead(&self) {
        self.opens_at(self.playhead());
    }

    /// The window has its initial state. Feed the remaining clips on a
    /// control thread. A render or early transport request can get here first.
    pub fn load_remaining(self: &Arc<Self>) {
        if self.peak_builder.paused.load(std::sync::atomic::Ordering::Acquire) {
            let opening = self.mix.lock().unwrap_or_else(PoisonError::into_inner).opening;
            let engine = Arc::downgrade(self);
            if std::thread::Builder::new()
                .name("remaining media".into())
                .spawn(move || {
                    if let Some(engine) = engine.upgrade() {
                        engine.give_remaining(opening);
                    }
                })
                .is_err()
            {
                self.finish_opening();
            }
        }
    }

    pub(crate) fn finish_opening(&self) {
        let opening = self.mix.lock().unwrap_or_else(PoisonError::into_inner).opening;
        self.give_remaining(opening);
    }

    /// The players given what's left of the song opened as the `opening`th,
    /// a track at a time. Another opened since has its own to wait for.
    pub(crate) fn give_remaining(&self, opening: u64) {
        let was_paused = loop {
            {
                let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
                if mix.opening != opening {
                    return;
                }
                if !mix.next_audio() {
                    // Under the lock: another song's opening pauses them again.
                    break self.peak_builder.paused.swap(false, std::sync::atomic::Ordering::AcqRel);
                }
            }
            std::thread::yield_now();
        };
        if was_paused {
            self.peak_builder.want(&self.project.state());
            // Asked for by now: a load held for it is over with the last file.
            self.loading.media_arrived();
        }
    }

    /// [`run`](Self::run)'s media actions (its arms, as they were).
    pub(crate) fn run_media(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            Action::Streaming(asked) => {
                use media_streaming::{Streaming as _, StreamingAction as Asked};
                let streaming = &self.streaming;
                match asked {
                    Asked::ReadStreams { song, top } => Ok(answer(serde_json::to_value(streaming.streams(song.clone(), *top)))),
                    Asked::ReadStreamQuality => Ok(answer(serde_json::to_value(streaming.quality()))),
                    Asked::SetStreamQuality { quality } => Ok(answer(serde_json::to_value(streaming.set_quality(*quality)))),
                    Asked::LoadMultitracks => Ok(answer(serde_json::to_value(streaming.load_multitracks()))),
                    Asked::PrepareForSharing(prepare) => streaming
                        .prepare(prepare.clone())
                        .map(|prepared| answer(serde_json::to_value(prepared)))
                        .map_err(Refusal::Streaming),
                }
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Blocks a streamed clip couldn't play since the engine started (the
    /// reader hadn't reached where it plays yet): each heard as that
    /// clip's silence for a block. Always 0 offline, where nothing streams.
    pub fn media_underruns(&self) -> u64 {
        self.media.underruns()
    }

    /// The windows streaming media now, and the memory they hold, bytes
    /// (a window per file a track plays, and the looped or reversed clips').
    pub fn media_streamed(&self) -> (usize, usize) {
        self.streamed.0.streamed()
    }

    /// Find media in `folder`: a session's whose host is another process
    /// on this machine (a joined window's engine opens no folder of its
    /// own). Items name media relative to their session's folder, so
    /// without this a joined engine looks in its working folder and finds
    /// nothing. It reads what's there and builds peaks the host hasn't.
    pub fn use_media_of(&self, folder: &Path) {
        self.media_in(folder);
    }

    pub(crate) fn media_in(&self, folder: &Path) {
        self.media_moves(folder);
        let state = self.project.state();
        self.peak_builder.want(&state);
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).follow(&state);
    }

    /// A song about to open in `folder`: the last one's items leave the mix,
    /// then its media is found there. In that order: a recording of the same
    /// name in the next song's folder is another one, opened again. The
    /// project itself is left as it is. Gives the folder it was in, for
    /// [`media_in`](Self::media_in) should the song not open.
    pub(crate) fn song_opens_in(&self, folder: &Path) -> std::path::PathBuf {
        let was = self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let state = self.project.state();
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .leave_song(&crate::parts::setlists::Cooking::key(folder), &state);
        self.media_moves(folder);
        was.into()
    }

    /// Media is found in `folder` from now on; what plays follows next.
    pub(crate) fn media_moves(&self, folder: &Path) {
        let folder = folder.to_string_lossy().into_owned();
        let folder = if folder.is_empty() { ".".into() } else { folder };
        let song_folder = std::path::PathBuf::from(&folder);
        self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&folder);
        self.media.set_folder(folder.clone());
        self.tuner.set_folder(folder.clone());
        if let Some(video) = self.video() {
            video.set_folder(&folder);
        }
        media::PeakStore::set_folder(&*self.peaks, folder);
        self.peak_builder.forget();
        // What per-frame effects hear: the analysis kept beside this song.
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.open_song = Some(crate::parts::setlists::Cooking::key(&song_folder));
        mix.song_folder = Some(song_folder);
        // Another song's clips aren't launched in this one.
        let clips = self.with_launcher(|launcher| launcher.clone());
        if mix.clips != clips {
            (mix.clips, mix.heard) = (clips, None);
        }
    }
}

/// Every kind of item the engine plays, each with its parts. A kind with a
/// document part and no player fails the assembly's test. Video plays
/// through `video`, the app's (`video-making`), when it has one.
pub fn kinds(media: &MediaStoreRef, rate: SampleRate, video: Option<&dyn video_making::Video>) -> ItemKinds {
    kinds_with(media, rate, &LightingSource::default(), video)
}

/// [`kinds`], the lighting players finding what they play against in
/// `lighting` (the engine sets it from the project before they follow).
pub fn kinds_with(
    media: &MediaStoreRef,
    rate: SampleRate,
    lighting: &LightingSource,
    video: Option<&dyn video_making::Video>,
) -> ItemKinds {
    kinds_keeping(
        media,
        rate,
        lighting,
        video,
        &audio_item_player::KeepPitch::default(),
        &(Arc::new(vocal_tuning_engine::TakeTuner::new(media.clone())) as TunerRef),
    )
}

/// [`kinds_with`], the audio players keeping pitch at a play rate other
/// than 1 while `keep_pitch` is on (the engine's: on while following), and
/// playing tuned takes through `tuner`.
pub(crate) fn kinds_keeping(
    media: &MediaStoreRef,
    rate: SampleRate,
    lighting: &LightingSource,
    video: Option<&dyn video_making::Video>,
    keep_pitch: &audio_item_player::KeepPitch,
    tuner: &TunerRef,
) -> ItemKinds {
    let kinds = ItemKinds::default()
        .with_document(AudioItemDocument)
        .with_player(AudioItems {
            media: media.clone(),
            rate,
            keep_pitch: keep_pitch.clone(),
            tuner: tuner.clone(),
        })
        .with_document(MidiItemDocument)
        .with_player(MidiItems { rate })
        .with_document(LightingItemDocument)
        .with_player(LightingItems {
            rate,
            hz: show_player::DEFAULT_RATE_HZ,
            source: lighting.clone(),
        });
    match video {
        Some(video) => video.kinds(kinds),
        None => kinds,
    }
}

/// How long an offline render waits for media still loading before it
/// renders without it (a file that slow is said in the log).
pub(crate) const MEDIA_WAIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// How many times over: what a follow asks for only once something else is
/// here is waited for in the next.
const MEDIA_ROUNDS: usize = 4;

impl Engine {
    /// Follow the mix again each time media asked for in the background
    /// ends loading (`media::MediaStore::load_later`): an item left silent
    /// while its file loaded plays from then, and a load waiting on its
    /// media finishes. Run on the loading thread that finished, coalesced:
    /// loads that end while one follows are taken by a follow straight
    /// after. Holds the mix only weakly.
    pub(crate) fn follow_media_as_it_loads(&self, project: &ProjectRef) {
        // Weakly: the store holds the wake below, which holds the feed.
        let (pending_of, counted) = (Arc::downgrade(&self.media), self.media_followed.clone());
        let peaks = Arc::downgrade(&self.peak_builder);
        self.loading.wait_on_media(Arc::new(move || {
            let Some(media) = pending_of.upgrade() else { return 0 };
            // What an opening song's players haven't been given isn't asked
            // for yet: still to come all the same.
            let is_held = |peaks: Arc<crate::peaks::Builder>| peaks.paused.load(std::sync::atomic::Ordering::Acquire);
            let held = usize::from(peaks.upgrade().is_some_and(is_held));
            // A load that ended and wasn't followed yet is still on its way:
            // following it is what counts it in the load. Asked in this
            // order: a load that isn't pending any more has been counted as ended.
            let pending = media.loads_pending();
            let ended = media
                .loads_ended()
                .saturating_sub(counted.load(std::sync::atomic::Ordering::Acquire));
            held + pending + usize::try_from(ended).unwrap_or(usize::MAX - held - pending)
        }));
        // Weakly, the mix and the project: the store holds this wake, and
        // the project's followers hold the mix, whose players hold the store.
        let (mix, project, loading) = (Arc::downgrade(&self.mix), Arc::downgrade(project), self.loading.clone());
        let (media, followed) = (Arc::downgrade(&self.media), self.media_followed.clone());
        let (tuner, takes_followed) = (Arc::downgrade(&self.tuner), self.takes_followed.clone());
        let again = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = Arc::new(Mutex::new(()));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            again.store(true, std::sync::atomic::Ordering::Release);
            // Whoever holds `busy` follows for everyone; looked at again
            // once let go, so an arrival while it was let go isn't lost.
            while again.load(std::sync::atomic::Ordering::Acquire) {
                let Ok(_following) = busy.try_lock() else { return };
                while again.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    let (Some(mix), Some(project), Some(media), Some(tuner)) =
                        (mix.upgrade(), project.upgrade(), media.upgrade(), tuner.upgrade())
                    else {
                        return;
                    };
                    // Taken before the follow: a load ending during it is followed next time.
                    let (ended, heard) = (media.loads_ended(), tuner.ended());
                    // The state read under the mix's lock: an edit's own follow
                    // then comes before it or after it, never an older state
                    // followed over a newer one.
                    let mut mix = mix.lock().unwrap_or_else(PoisonError::into_inner);
                    let state = project.state();
                    mix.follow(&state);
                    drop(mix);
                    followed.fetch_max(ended, std::sync::atomic::Ordering::AcqRel);
                    takes_followed.fetch_max(heard, std::sync::atomic::Ordering::AcqRel);
                    loading.media_arrived();
                }
            }
        });
        // A take heard in the background plays tuned from then, the same way.
        self.tuner.on_heard(wake.clone());
        self.media.on_loaded(wake);
    }

    /// Before an offline block: media still loading is waited for (an
    /// offline render can't be late, as it waits for its plug-ins), and the
    /// mix followed again so what arrived plays in it, as must a load that
    /// ended since the last follow (its wake may not have followed yet).
    /// A few reads when nothing is loading or new. What a follow finds is
    /// needed too (an item's guide, once the item's own sound is here) is
    /// waited for in its turn.
    pub(crate) fn wait_for_media(&self) {
        if self.peak_builder.paused.load(std::sync::atomic::Ordering::Acquire) {
            self.finish_opening();
        }
        for _ in 0..MEDIA_ROUNDS {
            if !self.media_waited() {
                return;
            }
        }
    }

    /// Media loading waited for once and the mix followed again; `false`
    /// when there was nothing to wait for or follow.
    fn media_waited(&self) -> bool {
        // Nothing loading, and nothing ended since the last look: as it was.
        let ordering = std::sync::atomic::Ordering::Acquire;
        let loaded = self.media.loads_pending() == 0 && self.media.loads_ended() == self.media_followed.load(ordering);
        if loaded && self.tuner.pending() == 0 && self.tuner.ended() == self.takes_followed.load(ordering) {
            return false;
        }
        if !self.media.wait_loaded(MEDIA_WAIT) {
            tracing::warn!(
                pending = self.media.loads_pending(),
                "media still loading after the render's wait: rendered without it"
            );
        }
        if !self.tuner.wait_heard(MEDIA_WAIT) {
            tracing::warn!(
                pending = self.tuner.pending(),
                "takes still being heard after the render's wait: rendered as recorded"
            );
        }
        // Taken before the follow: a load ending during it is followed next time.
        let (ended, heard) = (self.media.loads_ended(), self.tuner.ended());
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let state = self.project.state();
        mix.follow(&state);
        drop(mix);
        self.media_followed.fetch_max(ended, std::sync::atomic::Ordering::AcqRel);
        self.takes_followed.fetch_max(heard, std::sync::atomic::Ordering::AcqRel);
        self.loading.media_arrived();
        true
    }
}
