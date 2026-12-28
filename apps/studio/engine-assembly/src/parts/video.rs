//! Video: the capture device, what it records into the session, the edit list, the frames heard.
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
    /// [`run`](Self::run)'s video actions (its arms, as they were).
    pub(crate) fn run_video(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        match action {
            // The work going on: listed, and stopped where it can stop.
            // Songs streamed in, the quality heard, stems, and songs
            // prepared to share: this device's streaming store.
            // Video recorded into the session from the capture device.
            Action::VideoCapture(asked) => self.capture_video(asked).map_err(Refusal::VideoCapture),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Give the engine the app's video (`studio_assembly::video` for
    /// Studio): the video kind played from now on (the graph is followed
    /// again, so the items already there play) and capture into the session.
    /// Rendering offline, a block waits for the frame it shows, as it waits
    /// for its sound. The copies a render plays the song through have none:
    /// only their sound is kept, so nothing is decoded for them. Until then a
    /// video item plays nothing and `video_capture.*` is refused by name.
    ///
    /// # Errors
    /// Its reader or writer thread didn't start.
    pub fn register_video(&self, making: video_making::VideoMakingRef) -> std::io::Result<()> {
        let video = making.start(matches!(self.config.output, Output::Offline))?;
        video.set_folder(&self.media_folder.lock().unwrap_or_else(PoisonError::into_inner));
        *self.video.write().unwrap_or_else(PoisonError::into_inner) = Some(video.clone());
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.kinds = crate::parts::media::kinds_keeping(
            &self.media,
            mix.rate,
            &mix.lighting,
            Some(video.as_ref()),
            &mix.keep_pitch,
            &self.tuner,
        )
        .into();
        mix.follow(&self.project.state());
        Ok(())
    }

    /// The app's video, when registered.
    pub fn video(&self) -> Option<Arc<dyn video_making::Video>> {
        self.video.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Record video from `device` from now on (a camera, a capture card, a
    /// screen; a test's fake). Whatever was open closes, and a recording
    /// running is stopped without its items. With no video registered the
    /// device is closed: there's nothing to record into.
    pub fn set_video_device(&self, mut device: Box<dyn video_device::VideoDevice>) {
        match self.video() {
            Some(video) => video.set_device(device),
            None => device.close(),
        }
    }

    /// The project's picture edit at `rate` frames a second, as a list to
    /// hand to an editor (`video_edit_list::cmx3600` writes it as an EDL):
    /// what's on top frame by frame, a picture with its linked sound on
    /// channel B. A video item whose media hasn't been looked at is probed
    /// here (the document isn't changed); one the decoder can't read (no
    /// decoder on this platform or in this app, a file that's gone) is left
    /// out, and said.
    pub fn edit_list(&self, title: &str, rate: video::FrameRate) -> video_edit_list::EditList {
        let state = self.project.state();
        let video = self.video();
        let items: Vec<item::Item> = state
            .items
            .all()
            .iter()
            .map(|item| {
                let Some(mut found) = video_item::VideoItem::of(item).filter(|video| video.info.is_none()) else {
                    return item.clone();
                };
                found.info = video.as_ref().and_then(|video| video.probe(&found.source));
                item::Item {
                    data: found.to_data(),
                    ..item.clone()
                }
            })
            .collect();
        let tracks: Vec<TrackId> = state.tracks.all().iter().map(|track| track.id).collect();
        video_edit_list::edit_list(title, &items, &tracks, rate)
    }

    /// Where video recording is (idle with no video registered).
    pub fn video_capture_state(&self) -> video_item::recording::RecordState {
        self.video()
            .map_or(video_item::recording::RecordState::Idle, |video| video.capture_state())
    }

    /// A video capture action: arming opens the source, disarming closes it;
    /// starting opens the file (the system's writer); stopping finishes it
    /// and puts its video item on its track, one step, and says which.
    pub(crate) fn capture_video(
        &self,
        action: &video_item::RecordAction,
    ) -> Result<Option<serde_json::Value>, video_decoder::writer::CaptureError> {
        use video_decoder::writer::CaptureError;
        let Some(video) = self.video() else { return Ok(None) };
        let Some(ran) = video.capture(action)? else { return Ok(None) };
        if !matches!(action, video_item::RecordAction::StopVideoCapture) {
            return Ok(None);
        }
        let id = item::ItemId(self.project.state().items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1);
        let actions: Vec<ProjectAction> = ran.finish(id, None).into_iter().map(ProjectAction::from).collect();
        if actions.is_empty() {
            return Ok(Some(serde_json::json!({ "written": 0 })));
        }
        self.project.execute_all(actions).map_err(|why| CaptureError::Encode {
            error: video_decoder::writer::EncodeError::Failed {
                file: ran.file.clone(),
                why: why.to_string(),
            },
        })?;
        Ok(Some(serde_json::json!({
            "item": id.0,
            "file": ran.file.0,
            "written": ran.written,
            "dropped": ran.dropped,
            "repeated": ran.repeated,
        })))
    }

    /// The clock frame being heard now: what the device has played, less
    /// its output latency (offline, what has been rendered). What a
    /// display shows the picture of (`video_outlet`'s rule).
    pub fn heard_frame(&self) -> u64 {
        let status = self.device_status();
        status.frames.saturating_sub(u64::from(status.latency.output_frames))
    }

    /// The picture showing at clock frame `heard`: the top track (in the
    /// project's order) whose video outlet has a frame in effect then that
    /// isn't black. Read its pixels from [`Engine::video_pool`].
    pub fn picture_at(&self, heard: u64) -> Option<video::FrameHandle> {
        let pictures = self.pictures.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let black = self.video().and_then(|video| video.black());
        self.project
            .state()
            .tracks
            .all()
            .iter()
            .find_map(|track| pictures.get(&track.id)?.at(heard).filter(|frame| Some(*frame) != black))
    }

    /// The frames pictures are decoded into (one black frame with no video).
    pub fn video_pool(&self) -> Arc<video::FramePool> {
        self.video().map_or_else(|| self.no_video.clone(), |video| video.pool().clone())
    }
}

/// Each track's video outlet, as a display reads it.
pub(crate) type Pictures = Arc<Mutex<BTreeMap<TrackId, video_outlet::Showing>>>;
