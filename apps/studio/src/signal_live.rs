//! Signal Live in Studio: the bass rig on Studio's own engine (one audio
//! device, one engine), shown as the "Signal Live" screenset
//! ([`crate::studio::SIGNAL_LIVE`]).
//!
//! Signal starts as a controller (`docs/devices-and-modes.md`, section 3,
//! Products): the screenset shows the profile unplugged, and no rig is
//! put on the engine until Load is pressed there ([`Rig::load`]), which
//! Unload undoes ([`Rig::unload`]). `studio signal` is that press at
//! launch, on the rig's interface (the machine's setup, as `signal-live`
//! chose it); Load in any other Studio plays on the engine's device as it
//! is. Either way the profile is the one `signal-live` kept
//! (`~/Library/Application Support/Signal/Studio/profiles/<name>.json`),
//! saved where it was, and the rig is a track of its own (named after the
//! profile) whose Signal fx holds the profile's patches: a session's tracks
//! are left as they are.

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use actions::Request;
use signal_live_view::Live;
use signal_performance::{FootController, LiveRig, Profile, ProfileDocument, RigError, RigFiles};
use studio_engine::Engine;
use track::TrackId;

use crate::studio::Studio;

/// The profile Signal Live opens when none is named.
pub const PROFILE: &str = "Worship Guitar";

/// How the rig starts: which profile, which of the engine's inputs it
/// hears (none: the setup's interface's instrument input), where Signal's
/// home is (none: the user's, `~/Library/Application Support/Signal/Studio`),
/// and whether the foot controller is listened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub profile: String,
    pub channel: Option<u32>,
    pub home: Option<PathBuf>,
    pub foot_controller: bool,
    /// Every edit saved to the library too (Signal Live with no session:
    /// his profile file kept current, as `signal-live` kept it).
    pub autosaves: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            profile: PROFILE.into(),
            channel: None,
            home: None,
            foot_controller: true,
            autosaves: false,
        }
    }
}

/// What `studio signal` was asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The device's name (part of it, any case), over the setup's.
    pub device: Option<String>,
    /// The instrument's input, 1-based as the interface labels it.
    pub input: Option<u16>,
    /// The block, frames.
    pub block: Option<u32>,
    pub profile: Option<String>,
}

impl Options {
    /// The flags after `studio signal`, until one that isn't its own:
    /// `--device <name>`, `--input <n>`, `--block <frames>`, `--profile <name>`.
    /// The rest go back to Studio's own parsing.
    ///
    /// # Errors
    ///
    /// A flag missing its value, or a value that isn't a number.
    pub fn parse(args: &[String]) -> Result<(Options, Vec<String>), String> {
        let mut options = Options::default();
        let mut rest = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--device" => options.device = Some(value()?),
                "--input" => options.input = Some(value()?.parse().map_err(|_| "--input takes a channel number, from 1")?),
                "--block" => options.block = Some(value()?.parse().map_err(|_| "--block takes a frame count")?),
                "--profile" => options.profile = Some(value()?),
                _ => rest.push(arg.clone()),
            }
        }
        Ok((options, rest))
    }

    /// The machine's rig setup with these over it: the interface to open.
    #[must_use]
    pub fn interface(&self, setup: &signal_performance::setup::Setup) -> signal_performance::setup::RigSetup {
        let mut chosen = studio_engine::rig::choose_interface(setup);
        if let Some(device) = &self.device {
            chosen.device.clone_from(device);
        }
        if let Some(input) = self.input {
            chosen.input_channel = input.saturating_sub(1);
        }
        if let Some(block) = self.block {
            chosen.buffer = block;
        }
        chosen
    }
}

/// Signal Live started on an engine: the rig's track and handle, the
/// library its profile came from, the foot controller, the device. The
/// same for every window; each window makes its own screen from it
/// ([`Started::live`]), editing through its own copy of the session.
#[derive(Clone)]
pub struct Started {
    pub track: TrackId,
    rig: Arc<dyn LiveRig>,
    files: Arc<dyn RigFiles>,
    footswitch: Option<Arc<dyn FootController>>,
    device: String,
    block: u32,
    /// The profile as it was loaded: the screen's until the session's is read.
    loaded: Profile,
    starter: Profile,
    autosaves: bool,
    /// Whether loading it added its track (Unload takes it out again), or
    /// put it on a track the session had.
    added: bool,
    /// The session it was put in.
    folder: Option<PathBuf>,
}

impl Started {
    /// Whether its track is still the one Load added: another song's track
    /// may have its number, and a rig of its own on it.
    fn is_on(&self, engine: &Engine) -> bool {
        let folder = engine.session_folder();
        // Saved since for the first time, or another song: told by the rig.
        let saved_since = self.folder.is_none() && folder.is_some();
        (saved_since || folder == self.folder)
            && engine
                .profile_on(self.track)
                .is_some_and(|now| !saved_since || now.name == self.loaded.name)
    }

    /// The screen for the window whose person is `studio`: its edits go
    /// into the session through that window (each undone by them).
    #[must_use]
    pub fn live(&self, studio: Rc<RefCell<Studio>>, now_ms: fn() -> f64) -> Live {
        let document = SessionProfile {
            track: self.track,
            studio,
            now_ms,
            library: self.autosaves.then(|| self.files.clone()),
        };
        let profile = document.profile().unwrap_or_else(|| self.loaded.clone());
        let mut live = Live::new(
            self.rig.clone(),
            Rc::new(document),
            self.files.clone(),
            self.footswitch.clone(),
            self.device.clone(),
            self.block,
            profile,
            self.starter.clone(),
        );
        live.autosaves = self.autosaves;
        live
    }
}

/// The profile on the rig's track as one window's copy of the session has
/// it, edited through that window: one action per edit, undone by the
/// person who made it. With `library`, each edit is saved there too (Signal
/// Live on its own keeps his profile file current, as `signal-live` did).
struct SessionProfile {
    track: TrackId,
    studio: Rc<RefCell<Studio>>,
    now_ms: fn() -> f64,
    library: Option<Arc<dyn RigFiles>>,
}

impl ProfileDocument for SessionProfile {
    fn profile(&self) -> Option<Profile> {
        studio_engine::rig::profile_on(&self.studio.borrow().project(), self.track)
    }

    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        let refused = |why: String| RigError::Refused { why };
        let edit = studio_engine::rig::profile_edit(&self.studio.borrow().project(), self.track, profile)
            .ok_or_else(|| refused("the track holds no rig".into()))?;
        let by = self.studio.borrow().who().author;
        let now = (self.now_ms)();
        self.studio
            .borrow_mut()
            .execute(
                Request {
                    by,
                    action: actions::Action::Effects(edit),
                },
                now,
            )
            .map_err(|why| refused(format!("{why:?}")))?;
        if let Some(library) = &self.library {
            library.save_profile(profile);
        }
        Ok(())
    }
}

/// The rig started on `engine` as `plan` says: the profile loaded from the
/// library onto a track (copied whole into its Signal fx), hearing its
/// input, the foot controller listened for.
///
/// # Errors
///
/// The rig didn't build (a block that couldn't be made, say).
pub fn start(engine: &Arc<Engine>, plan: &Plan) -> Result<Started, String> {
    let home = plan.home.clone().unwrap_or_else(studio_assembly::rig::home);
    let setup = studio_assembly::rig::open_setup(&home);
    let channel = plan
        .channel
        .unwrap_or_else(|| u32::from(studio_engine::rig::choose_interface(&setup).input_channel));
    let (path, profile) = studio_assembly::rig::open_profile(&home, &plan.profile);
    let before: Vec<TrackId> = project::Project::state(&*engine.project)
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .collect();
    let (track, rig) = engine
        .load_profile(&profile, None, channel)
        .map_err(|why| format!("the rig didn't build: {why}"))?;
    let footswitch = setup
        .controller
        .clone()
        .filter(|_| plan.foot_controller)
        .and_then(|controller| engine.listen_footswitch(controller));
    tracing::info!(
        device = %engine.device_name(),
        input = channel + 1,
        profile = %profile.name,
        playing = %rig.playing(),
        "signal live is playing"
    );
    Ok(Started {
        track,
        rig,
        files: studio_assembly::rig::files(&home, path),
        footswitch,
        device: engine.device_name(),
        block: engine.device_status().config.map_or(0, |config| config.block_frames),
        starter: studio_assembly::rig::starter_named(&home, &profile.name),
        loaded: profile,
        autosaves: plan.autosaves,
        added: !before.contains(&track),
        folder: engine.session_folder(),
    })
}

/// Signal Live on one engine: a controller until Load is pressed (or
/// `studio signal` asked at launch), then the rig until Unload; and any
/// track whose Signal fx holds a profile opened on.
#[derive(Default)]
pub struct Rig {
    plan: Plan,
    started: Option<Result<Started, String>>,
    /// How many pages of a rig are up, each hearing the pedal itself.
    pages: Arc<AtomicU32>,
}

/// A page of a rig, while it's up.
pub struct PageUp(Arc<AtomicU32>);

impl Drop for PageUp {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Rig {
    /// The rig to start as `plan` says, when it's first asked for.
    #[must_use]
    pub fn planned(plan: Plan) -> Rig {
        Rig { plan, ..Rig::default() }
    }

    /// A rig's page put up, till what's given back is dropped.
    #[must_use]
    pub fn page_up(&self) -> PageUp {
        self.pages.fetch_add(1, Ordering::AcqRel);
        PageUp(self.pages.clone())
    }

    /// The rig playing with no page of it up: the pedal is heard all the same.
    #[must_use]
    pub fn unseen(&self, engine: &Engine) -> Option<Started> {
        (self.pages.load(Ordering::Acquire) == 0).then(|| self.playing(engine)).flatten()
    }

    /// Load pressed: the rig on `engine`, started now if it isn't playing
    /// (a failure is kept to be said, and tried again on the next press).
    ///
    /// # Errors
    ///
    /// Why it didn't start.
    pub fn load(&mut self, engine: &Arc<Engine>) -> Result<Started, String> {
        // Another song opened since took its track away: started again there.
        if let Some(started) = self.playing(engine) {
            return Ok(started);
        }
        let started = start(engine, &self.plan);
        self.started = Some(started.clone());
        started
    }

    /// Unload pressed: the rig off `engine`, its track taken out when Load
    /// added it (a session's own rig track stays, only let go of). Back to
    /// a controller.
    ///
    /// # Errors
    ///
    /// The project refused the track's removal (the words).
    pub fn unload(&mut self, engine: &Arc<Engine>) -> Result<(), String> {
        match self.started.take() {
            Some(Ok(started)) if started.added && started.is_on(engine) => {
                project::Project::execute(&*engine.project, track::TrackAction::RemoveTrack { id: started.track }.into())
                    .map(drop)
                    .map_err(|why| format!("the rig's track stayed: {why:?}"))
            }
            Some(Ok(started)) if started.added && engine.rig_on(started.track).is_some() => {
                Err("the rig's track stayed: this is another session than it was loaded in".to_owned())
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The profile Load would play, read from the library without writing
    /// to it (the starter when it has none): what the controller shows.
    #[must_use]
    pub fn unplugged_profile(&self) -> Profile {
        let home = self.plan.home.clone().unwrap_or_else(studio_assembly::rig::home);
        std::fs::read(studio_assembly::rig::profile_path(&home, &self.plan.profile))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| studio_assembly::rig::starter_named(&home, &self.plan.profile))
    }

    /// Why the last Load failed, while nothing plays.
    #[must_use]
    pub fn failed(&self) -> Option<String> {
        match &self.started {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }

    /// Signal Live on `track`, whose Signal fx holds a profile already (a
    /// session that has one, opened from the mixer or the arrangement): the
    /// started rig's foot controller and library, that track's rig. None
    /// when the track holds no rig the engine has made.
    pub fn on_track(&mut self, engine: &Arc<Engine>, track: TrackId) -> Option<Started> {
        if let Some(Ok(started)) = &self.started
            && started.track == track
        {
            return Some(started.clone());
        }
        let rig = engine.rig_handle(track)?;
        let loaded = engine.profile_on(track)?;
        let home = self.plan.home.clone().unwrap_or_else(studio_assembly::rig::home);
        let footswitch = match &self.started {
            Some(Ok(started)) => started.footswitch.clone(),
            _ => None,
        };
        Some(Started {
            track,
            rig,
            files: studio_assembly::rig::files(&home, studio_assembly::rig::profile_path(&home, &loaded.name)),
            footswitch,
            device: engine.device_name(),
            block: engine.device_status().config.map_or(0, |config| config.block_frames),
            starter: studio_assembly::rig::starter_named(&home, &loaded.name),
            loaded,
            autosaves: false,
            added: false,
            folder: engine.session_folder(),
        })
    }

    /// The rig when it's playing already; never starts it. None once another
    /// song is open that doesn't have its track.
    #[must_use]
    pub fn playing(&self, engine: &Engine) -> Option<Started> {
        match &self.started {
            Some(Ok(started)) if engine.rig_on(started.track).is_some() => Some(started.clone()),
            _ => None,
        }
    }

    /// Whether it has started.
    #[must_use]
    pub fn is_started(&self) -> bool {
        matches!(self.started, Some(Ok(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn a_rigs_pages_are_counted_while_they_are_up() {
        let rig = super::Rig::default();
        let up = || rig.pages.load(super::Ordering::Acquire);
        let (one, two) = (rig.page_up(), rig.page_up());
        assert_eq!(up(), 2);
        drop(one);
        assert_eq!(up(), 1);
        drop(two);
        assert_eq!(up(), 0);
    }

    #[test]
    fn the_flags_parse_and_the_rest_go_back() {
        let args: Vec<String> = ["--device", "Galaxy", "--input", "5", "--block", "64", "--null", "--profile", "Gig"]
            .map(String::from)
            .to_vec();
        let (options, rest) = Options::parse(&args).unwrap();
        assert_eq!(options.device.as_deref(), Some("Galaxy"));
        assert_eq!(options.input, Some(5));
        assert_eq!(options.block, Some(64));
        assert_eq!(options.profile.as_deref(), Some("Gig"));
        assert_eq!(rest, ["--null"]);
        assert!(Options::parse(&["--input".to_string(), "five".to_string()]).is_err());
        assert!(Options::parse(&["--block".to_string()]).is_err());
    }

    #[test]
    fn the_command_line_is_over_the_setup() {
        let setup = signal_performance::setup::owners_default();
        let options = Options {
            device: Some("Made Up Interface".into()),
            input: Some(3),
            block: Some(64),
            profile: None,
        };
        let chosen = options.interface(&setup);
        assert_eq!(chosen.device, "Made Up Interface");
        assert_eq!(chosen.input_channel, 2);
        assert_eq!(chosen.buffer, 64);
    }
}
