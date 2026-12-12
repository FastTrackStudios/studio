//! Media: where the song's files are found, the item kinds that play them, and streaming.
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
                    Asked::PrepareForSharing(prepare) => streaming.prepare(prepare.clone()).map(|prepared| answer(serde_json::to_value(prepared))).map_err(Refusal::Streaming),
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
        let folder = folder.to_string_lossy().into_owned();
        let folder = if folder.is_empty() { ".".into() } else { folder };
        let song_folder = std::path::PathBuf::from(&folder);
        self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&folder);
        self.media.set_folder(folder.clone());
        if let Some(video) = self.video() {
            video.set_folder(&folder);
        }
        media::PeakStore::set_folder(&*self.peaks, folder);
        self.peak_builder.forget();
        let state = self.project.state();
        self.peak_builder.want(&state);
        // What per-frame effects hear: the analysis kept beside this song.
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.song_folder = Some(song_folder);
        mix.follow(&state);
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
pub fn kinds_with(media: &MediaStoreRef, rate: SampleRate, lighting: &LightingSource, video: Option<&dyn video_making::Video>) -> ItemKinds {
    kinds_keeping(media, rate, lighting, video, &audio_item_player::KeepPitch::default())
}

/// [`kinds_with`], the audio players keeping pitch at a play rate other
/// than 1 while `keep_pitch` is on (the engine's: on while following).
pub(crate) fn kinds_keeping(media: &MediaStoreRef, rate: SampleRate, lighting: &LightingSource, video: Option<&dyn video_making::Video>, keep_pitch: &audio_item_player::KeepPitch) -> ItemKinds {
    let kinds = ItemKinds::default()
        .with_document(AudioItemDocument)
        .with_player(AudioItems {
            media: media.clone(),
            rate,
            keep_pitch: keep_pitch.clone(),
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
