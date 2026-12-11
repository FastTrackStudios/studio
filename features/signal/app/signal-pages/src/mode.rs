//! Signal's three modes (`docs/apps.md`, Signal and DSP): where the rig
//! plays, and who drives it. In every mode a rig loads only when the user
//! chooses one (Load); the app opens with none.

/// Where the rig plays and who drives it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Mode {
    /// A rig on this machine, driven from this screen alone.
    #[default]
    Standalone,
    /// This machine runs the rig as Signal's device of the show: following
    /// Session's transport at `session` (`host[:port]`, when given), and
    /// served to controllers on the link.
    Device { session: Option<String> },
    /// This screen drives the rig on the Signal device at `device`
    /// (`host[:port]`); nothing plays here.
    Controller { device: String },
}

impl Mode {
    /// Its name, as the mode bar says it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Standalone => "Standalone",
            Mode::Device { .. } => "Remote device",
            Mode::Controller { .. } => "Controller",
        }
    }

    /// Its kind in a word, for a script: standalone, device, controller.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Mode::Standalone => "standalone",
            Mode::Device { .. } => "device",
            Mode::Controller { .. } => "controller",
        }
    }

    /// What it does, in a line.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Mode::Standalone => "The rig plays on this computer".to_owned(),
            Mode::Device { session: Some(session) } => format!("The rig plays here, following Session at {session}"),
            Mode::Device { session: None } => "The rig plays here, for controllers on the network".to_owned(),
            Mode::Controller { device } => format!("Driving the rig on {device}"),
        }
    }

    /// Whether Load plays the rig on this machine (else on the device).
    #[must_use]
    pub fn plays_here(&self) -> bool {
        !matches!(self, Mode::Controller { .. })
    }

    /// The mode the flags ask for, and the flags that aren't its:
    /// `--follow-session <host[:port]>` (a remote device following
    /// Session), `--remote-device` (a remote device on its own),
    /// `--control <host[:port]>` (a controller). None of them: standalone.
    ///
    /// # Errors
    ///
    /// A flag missing its value, or two modes asked for.
    pub fn parse(args: &[String]) -> Result<(Mode, Vec<String>), String> {
        let mut mode = None;
        let mut rest = Vec::new();
        let mut args = args.iter();
        let set = |next: Mode, mode: &mut Option<Mode>| match mode {
            Some(before) => Err(format!(
                "one mode at a time: {} and {} were both asked for",
                before.name(),
                next.name()
            )),
            None => {
                *mode = Some(next);
                Ok(())
            }
        };
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs a host"));
            match arg.as_str() {
                "--follow-session" => set(Mode::Device { session: Some(value()?) }, &mut mode)?,
                "--remote-device" => set(Mode::Device { session: None }, &mut mode)?,
                "--control" => set(Mode::Controller { device: value()? }, &mut mode)?,
                _ => rest.push(arg.clone()),
            }
        }
        Ok((mode.unwrap_or_default(), rest))
    }
}

/// How a link this mode keeps stands (Session's, or the device's).
#[derive(Debug, Clone, PartialEq)]
pub enum Link {
    /// No link: standalone, or a device no one follows.
    None,
    /// Dialled, nothing heard yet (or why it isn't joined).
    Waiting { why: Option<String> },
    /// Heard, the last round trip.
    Up { rtt_ms: f64 },
    /// Heard before, quiet now.
    Lost,
}

impl Link {
    /// Its kind in a word: none, waiting, up, lost.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Link::None => "none",
            Link::Waiting { .. } => "waiting",
            Link::Up { .. } => "up",
            Link::Lost => "lost",
        }
    }

    /// What the mode bar says of it.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Link::None => String::new(),
            Link::Waiting { why: Some(why) } => format!("Waiting: {why}"),
            Link::Waiting { why: None } => "Waiting".to_owned(),
            Link::Up { rtt_ms } => format!("Linked · {rtt_ms:.0} ms"),
            Link::Lost => "Link lost: playing on".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn no_flag_is_standalone_and_other_flags_go_back() {
        assert_eq!(Mode::parse(&args("--headless")).unwrap(), (Mode::Standalone, args("--headless")));
    }

    #[test]
    fn each_mode_by_its_flag() {
        assert_eq!(
            Mode::parse(&args("--follow-session stage:47711")).unwrap().0,
            Mode::Device {
                session: Some("stage:47711".into())
            }
        );
        assert_eq!(Mode::parse(&args("--remote-device")).unwrap().0, Mode::Device { session: None });
        assert_eq!(
            Mode::parse(&args("--control rig.local")).unwrap().0,
            Mode::Controller {
                device: "rig.local".into()
            }
        );
    }

    #[test]
    fn a_mode_missing_its_host_or_two_modes_are_refused() {
        assert!(Mode::parse(&args("--control")).is_err());
        assert!(Mode::parse(&args("--remote-device --control x")).is_err());
    }

    #[test]
    fn only_a_controller_plays_elsewhere() {
        assert!(Mode::Standalone.plays_here());
        assert!(Mode::Device { session: None }.plays_here());
        assert!(!Mode::Controller { device: "x".into() }.plays_here());
    }
}
