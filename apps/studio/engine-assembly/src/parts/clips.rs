//! Clips launched from the song's grid ([`clip_grid`]). Which clip each
//! track plays and from which beat is [`clip_launch::Launcher`]'s to work
//! out; here it's told where the song is, from the loop
//! [`Engine::link_tick`] runs on, and the mix follows the song as it's heard
//! with them ([`Mix::launch`]). Never in the project, so nothing of it is
//! saved and a render of the song is the arrangement.
//!
//! Recording into a slot is an ordinary recording: when it stops, the same
//! step that puts its take on the track puts it in the slot.

use crate::*;

use clip_grid::{ClipGridAction, ClipLaunchAction, ClipLaunchError, ClipsNow, SceneId};
use clip_launch::{Here, Launcher};
use session::SessionHost as _;

/// The last moment before a beat a launch is still heard on it, seconds: the
/// players need a block or two, and a recording to be read.
const LEAD: f64 = 0.06;

/// The launcher, of the song it's for.
#[derive(Default)]
pub(crate) struct ClipsHere {
    song: Option<(u64, Option<u64>)>,
    launcher: Launcher,
    /// The slot the recording going on is for.
    recording: Option<(TrackId, SceneId)>,
}

impl Engine {
    pub(crate) fn run_clips(&self, action: &actions::Action, by: session::Author) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        match action {
            Action::ClipLaunch(action) => self.launch_clips(std::slice::from_ref(action), by)?,
            Action::Read(ReadAction::GetClips) => {}
            _ => unreachable!("routed here by `run`"),
        }
        let now = serde_json::to_value(self.clips_now());
        Ok(Some(now.expect("our own values serialize")))
    }

    fn clips_here(&self) -> std::sync::MutexGuard<'_, ClipsHere> {
        self.clips.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Where the song is, for the launcher.
    fn here_in(&self, project: &ProjectState) -> Here {
        use transport::Transport as _;
        let (state, now) = (self.transport.sent(), self.transport.now());
        let beat = |samples: time::Samples| project.tempo.beats_at(state.rate.seconds(samples)).0;
        let at = state.position_at(now);
        let lead = LEAD * state.play_rate * project.tempo.tempo_at(state.rate.seconds(at)) / 60.0;
        Here {
            at: beat(at),
            playing: state.playing,
            round: state
                .loop_range
                .filter(|_| state.looping)
                .map(|range| (beat(range.start), beat(range.end))),
            lead,
        }
    }

    /// `actions`, all of them or none, on the grid's next beat; the song
    /// starts when it's stopped. Where the song is is asked once for them
    /// all: asked for each, the beat could go by between two, and the first
    /// starting a stopped song had the others wait a bar. A recording into a
    /// slot is one on its own.
    ///
    /// # Errors
    /// Nothing is launched: why.
    pub fn launch_clips(&self, actions: &[ClipLaunchAction], by: session::Author) -> Result<(), ClipLaunchError> {
        if self.is_elsewhere() || self.config.heard_beside {
            return Err(ClipLaunchError::Elsewhere);
        }
        if let [ClipLaunchAction::RecordClip { track, scene }] = *actions {
            return self.record_clip(track, scene, by);
        }
        let project = self.project.state();
        let here = self.here_in(&project);
        self.with_launcher(|launcher| {
            let mut all = launcher.clone();
            actions.iter().try_for_each(|action| all.launch(action, &project, &here))?;
            *launcher = all;
            Ok::<_, ClipLaunchError>(())
        })?;
        self.hear_clips(&project);
        let launches =
            |action: &ClipLaunchAction| matches!(action, ClipLaunchAction::LaunchClip { .. } | ClipLaunchAction::LaunchScene { .. });
        if actions.iter().any(launches) && !here.playing {
            // Refused only while something else has the transport (a leader
            // followed): its play starts the clips.
            let _ = self.move_transport(transport::TransportAction::Play);
        }
        Ok(())
    }

    /// The launcher of the song open: another's is let go.
    pub(crate) fn with_launcher<T>(&self, then: impl FnOnce(&mut Launcher) -> T) -> T {
        let mut here = self.clips_here();
        let song = Some(self.session.which());
        if here.song != song {
            *here = ClipsHere {
                song,
                ..ClipsHere::default()
            };
        }
        then(&mut here.launcher)
    }

    /// The mix told what's launched now. The mix first, then the launcher as
    /// it is by then: of two who tell it, the later is right.
    fn hear_clips(&self, project: &ProjectState) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let launcher = self.with_launcher(|launcher| launcher.clone());
        mix.launch(launcher, project);
    }

    /// The song looked at, a few times in a block's length.
    pub(crate) fn follow_clips(&self) {
        let changed = {
            // Nearly always: no clip was ever launched.
            if self.clips_here().launcher.is_idle() {
                return;
            }
            let project = self.project.latest().project;
            let here = self.here_in(&project);
            self.with_launcher(|launcher| launcher.is_idle() || launcher.advance(&project, &here))
                .then_some(project)
        };
        if let Some(project) = changed {
            self.hear_clips(&project);
        }
    }

    /// What plays from the grid now, for a window's frame.
    pub fn clips_now(&self) -> ClipsNow {
        let project = self.project.latest().project;
        let here = self.here_in(&project);
        let clips = self.clips_here();
        ClipsNow {
            recording: clips.recording.filter(|_| self.recorder.state().recording()),
            ..clips.launcher.now(&project, &here)
        }
    }

    fn record_clip(&self, track: TrackId, scene: SceneId, by: session::Author) -> Result<(), ClipLaunchError> {
        let project = self.project.state();
        Launcher::slot_is_free(&project, track, scene)?;
        if !project.mixer.strip(track).records() {
            return Err(ClipLaunchError::NotArmed { track });
        }
        let refused = |why: String| ClipLaunchError::NotRecorded { why };
        if self.recorder.state().recording() {
            return Err(refused("it's recording already".into()));
        }
        self.run_recorder(recording::RecorderAction::StartRecording, by)
            .map_err(|why| refused(why.to_string()))?;
        self.with_launcher(|_| ());
        self.clips_here().recording = Some((track, scene));
        Ok(())
    }

    /// What fills the slot the recording just ended was for, if it was for
    /// one: `actions` put its takes in `into`. The last of several passes.
    pub(crate) fn into_slot(&self, actions: &[ProjectAction], into: &ProjectState) -> Option<ProjectAction> {
        let (track, scene) = self.clips_here().recording.take()?;
        let taken = actions.iter().rev().find_map(|action| match action {
            ProjectAction::Item(item::ItemAction::AddItem { item }) if item.track == track => Some(item.id),
            _ => None,
        })?;
        // Filled by somebody else meanwhile: theirs stays.
        Launcher::slot_is_free(into, track, scene).ok()?;
        let clip = clip_launch::clip_of_take(&into.apply_all(actions).ok()?, scene, taken)?;
        Some(ClipGridAction::SetClip { clip }.into())
    }
}
