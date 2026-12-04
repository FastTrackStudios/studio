//! Signal Live in Studio: the bass rig on Studio's own engine (one audio
//! device, one engine), shown as the "Signal Live" screenset
//! ([`crate::studio::SIGNAL_LIVE`]).
//!
//! `studio signal` starts it at launch, on the rig's interface (the
//! machine's setup, as `signal-live` chose it); any other Studio starts it
//! the first time the screenset is shown, on the engine's device as it is.
//! Either way the profile is the one `signal-live` kept
//! (`~/Library/Application Support/Signal/Studio/profiles/<name>.json`),
//! saved where it was, and the rig is a track of its own (named after the
//! profile) whose Signal fx holds the profile's patches: a session's tracks
//! are left as they are.

use std::{path::PathBuf, rc::Rc, sync::Arc};

use signal_live_view::Live;
use studio_engine::Engine;

/// The profile Signal Live opens when none is named.
pub const PROFILE: &str = "Worship Bass";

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
}

impl Default for Plan {
    fn default() -> Self {
        Plan {
            profile: PROFILE.into(),
            channel: None,
            home: None,
            foot_controller: true,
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

/// The rig started on `engine` as `plan` says: the profile opened, the rig
/// built on a track of its own hearing its input, the foot controller
/// listened for.
///
/// # Errors
///
/// The rig didn't build (a block that couldn't be made, say).
pub fn start(engine: &Arc<Engine>, plan: &Plan) -> Result<Live, String> {
    let home = plan.home.clone().unwrap_or_else(studio_engine::rig::home);
    let setup = studio_engine::rig::open_setup(&home);
    let channel = plan.channel.unwrap_or_else(|| u32::from(studio_engine::rig::choose_interface(&setup).input_channel));
    let (path, profile) = studio_engine::rig::open_profile(&home, &plan.profile);
    let rig = engine.start_rig(&profile.name, &profile.rig_patches(), channel).map_err(|why| format!("the rig didn't build: {why}"))?;
    let footswitch = setup.controller.clone().filter(|_| plan.foot_controller).and_then(|controller| engine.listen_footswitch(controller));
    let status = engine.device_status();
    let block = status.config.map_or(0, |config| config.block_frames);
    tracing::info!(
        device = %engine.device_name(),
        block,
        input = channel + 1,
        profile = %profile.name,
        playing = %rig.playing(),
        "signal live is playing"
    );
    Ok(Live::new(rig, studio_engine::rig::files(&home, path), footswitch, engine.device_name(), block, profile, studio_engine::rig::starter_in(&home)))
}

/// Signal Live on one engine: started once (at launch, or when first
/// shown), the same for every window.
#[derive(Default)]
pub struct Rig {
    plan: Plan,
    started: Option<Result<Rc<Live>, String>>,
}

impl Rig {
    /// The rig to start as `plan` says, when it's first asked for.
    #[must_use]
    pub fn planned(plan: Plan) -> Rig {
        Rig { plan, started: None }
    }

    /// The rig on `engine`, started now if it wasn't (a failure is kept:
    /// it's said, not tried again every frame).
    ///
    /// # Errors
    ///
    /// Why it didn't start.
    pub fn live(&mut self, engine: &Arc<Engine>) -> Result<Rc<Live>, String> {
        let plan = &self.plan;
        self.started.get_or_insert_with(|| start(engine, plan).map(Rc::new)).clone()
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
    fn the_flags_parse_and_the_rest_go_back() {
        let args: Vec<String> = ["--device", "Galaxy", "--input", "5", "--block", "64", "--null", "--profile", "Gig"].map(String::from).to_vec();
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
