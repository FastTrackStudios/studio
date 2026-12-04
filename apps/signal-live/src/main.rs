//! Signal Live: the bass rig on stage. One window: the profile's stacks,
//! the playing patch's blocks and the selected block's face, and the
//! footswitches; the engine plays the rig from the interface's input.

mod adapter;
mod logic;
mod rig;
mod tablet;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use signal_performance::{Profile, setup::Setup};
use transport::Transport as _;

/// What the command line asked for.
#[derive(Debug, Default)]
struct Options {
    null: bool,
    device: Option<String>,
    /// 1-based, as the interface labels it.
    input: Option<u16>,
    block: Option<u32>,
    profile: Option<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Options::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--null" => options.null = true,
                "--device" => options.device = Some(value()?),
                "--input" => options.input = Some(value()?.parse().map_err(|_| "--input takes a channel number, from 1")?),
                "--block" => options.block = Some(value()?.parse().map_err(|_| "--block takes a frame count")?),
                "--profile" => options.profile = Some(value()?),
                other => return Err(format!("unknown argument {other:?}; signal-live [--null] [--device <name>] [--input <n>] [--block <frames>] [--profile <name>]")),
            }
        }
        Ok(options)
    }
}

fn main() -> ExitCode {
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            tracing::error!(%why, "signal-live could not start");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let options = Options::parse(args)?;
    let setup = load_setup();
    // The saved rig when its interface is plugged in, else the first saved
    // rig whose interface is (a missing device would refuse to open).
    let (outputs, _) = sound_card::device_names();
    let present = |rig: &&signal_performance::setup::RigSetup| {
        let part = rig.device.to_lowercase();
        outputs.iter().any(|name| name.to_lowercase().contains(&part))
    };
    let mut chosen = setup
        .rigs
        .get(setup.rig_index)
        .filter(present)
        .or_else(|| setup.rigs.iter().find(present))
        .or_else(|| setup.rigs.get(setup.rig_index))
        .cloned()
        .unwrap_or_default();
    tracing::info!(rig = %chosen.name, device = %chosen.device, input = chosen.input_channel + 1, "signal-live: the rig's interface");
    if let Some(device) = &options.device {
        chosen.device.clone_from(device);
    }
    if let Some(input) = options.input {
        chosen.input_channel = input.saturating_sub(1);
    }
    let block = options.block.unwrap_or(if chosen.buffer == 0 { 128 } else { chosen.buffer });
    let rate = if chosen.rate == 0 { 48_000 } else { chosen.rate };

    let name = options.profile.clone().unwrap_or_else(|| "Worship Bass".into());
    let profile_path = signal_performance::profile_path(&name);
    let profile = load_profile(&profile_path);

    let choice: &'static sound_card::Choice = Box::leak(Box::new(sound_card::Choice {
        output: chosen.device.clone(),
        input: String::new(),
        input_from: chosen.input_channel,
        output_at: chosen.output_channels.0,
    }));
    let engine = studio_engine::start(studio_engine::Config {
        output: if options.null { studio_engine::Output::Null } else { studio_engine::Output::SoundCard },
        block_frames: block,
        rate: time::SampleRate::constant(rate),
        inputs: 2,
        sound_card: Some(choice),
        ..studio_engine::Config::default()
    })
    .map_err(|why| format!("the engine didn't start on {:?}: {why}", chosen.device))?;
    let engine: &'static studio_engine::Engine = Box::leak(Box::new(engine));
    open_session(engine)?;
    if let Err(why) = engine.transport.execute(transport::TransportAction::SetMetronome { on: false }) {
        tracing::warn!(?why, "the metronome stayed on");
    }
    let control = engine.start_rig(&rig::patches(&profile), 0).map_err(|why| format!("the rig didn't build: {why}"))?;
    tracing::info!(
        device = %engine.device_name(),
        block,
        rate,
        input = chosen.input_channel + 1,
        profile = %profile.name,
        playing = %control.playing(),
        "signal-live is playing"
    );

    let footswitch = setup.controller.clone().and_then(signal_performance::footswitch::listen);
    let saves = saver(profile_path);
    let tuner = adapter::Tuner::start(control.clone(), rate);
    tablet::run(adapter::Live {
        engine,
        control,
        saves,
        device: if options.null { "null".into() } else { engine.device_name() },
        block,
        rate,
        profile,
        tuner,
        footswitch,
    });
    Ok(())
}

/// The machine's setup, saved once when there was none. A setup that
/// can't be read is left alone and the owner's default used.
fn load_setup() -> Setup {
    let path = signal_performance::setup::setup_path();
    match Setup::load(&path) {
        Ok(setup) => setup,
        Err(why) => {
            let setup = signal_performance::setup::owners_default();
            if path.exists() {
                tracing::warn!(%why, path = %path.display(), "the setup didn't read; using the owner's default");
            } else if let Err(why) = make_parent(&path).and_then(|()| setup.save(&path).map_err(|why| why.to_string())) {
                tracing::warn!(%why, "the default setup wasn't saved");
            }
            setup
        }
    }
}

/// Profile `path`, or the starter one saved there. A file that doesn't
/// read is kept beside it (`.bad-<seconds>`), never overwritten.
fn load_profile(path: &Path) -> Profile {
    let starter = signal_performance::worship_bass();
    match Profile::load(path).and_then(|profile| profile.validate().map(|()| profile).map_err(Into::into)) {
        Ok(profile) if is_stale_starter(&profile, &starter) => {
            let kept = path.with_extension(format!("json.bak-{}", now_seconds()));
            tracing::warn!(kept = %kept.display(), "the saved starter profile is an older one; kept aside, the new starter saved");
            if let Err(why) = std::fs::rename(path, &kept) {
                tracing::error!(%why, "the old starter profile wasn't moved aside; playing it");
                return profile;
            }
        }
        Ok(mut profile) => {
            // A profile from an earlier build: what it lacks filled in
            // (the bass's gate, the macros), nothing it has changed; the
            // file as it was kept beside it first.
            if profile.fill_in() {
                let kept = path.with_extension(format!("json.bak-{}", now_seconds()));
                match std::fs::copy(path, &kept).map_err(|why| why.to_string()).and_then(|_| profile.save(path).map_err(|why| why.to_string())) {
                    Ok(()) => tracing::info!(kept = %kept.display(), "the profile filled in: the gate's threshold, the macros"),
                    Err(why) => tracing::warn!(%why, "the filled-in profile wasn't saved; playing it"),
                }
            }
            return profile;
        }
        Err(why) if path.exists() => {
            let kept = path.with_extension(format!("json.bad-{}", now_seconds()));
            tracing::error!(%why, kept = %kept.display(), "the profile didn't read; starting from the starter profile");
            if let Err(why) = std::fs::rename(path, &kept) {
                tracing::error!(%why, "the unreadable profile wasn't moved aside");
            }
        }
        Err(_) => {}
    }
    let profile = starter;
    if let Err(why) = make_parent(path).and_then(|()| profile.save(path).map_err(|why| why.to_string())) {
        tracing::warn!(%why, "the starter profile wasn't saved");
    }
    profile
}

/// A saved starter profile (its name) whose stacks aren't today's
/// starter's: written by an older build, so stale.
fn is_stale_starter(saved: &Profile, starter: &Profile) -> bool {
    let ids = |profile: &Profile| profile.stacks.iter().map(|stack| stack.id.clone()).collect::<Vec<_>>();
    saved.name == starter.name && ids(saved) != ids(starter)
}

/// A new session in `home/session`, or, when one is there already, in a
/// fresh folder under it named by the time.
fn open_session(engine: &studio_engine::Engine) -> Result<(), String> {
    let folder = signal_performance::home().join("session");
    std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
    if engine.new_session(&folder).is_ok() {
        return Ok(());
    }
    let fresh = folder.join(now_seconds().to_string());
    std::fs::create_dir_all(&fresh).map_err(|why| why.to_string())?;
    engine.new_session(&fresh).map(|_| ()).map_err(|why| format!("no session in {}: {why:?}", fresh.display()))
}

fn make_parent(path: &Path) -> Result<(), String> {
    path.parent().map_or(Ok(()), |parent| std::fs::create_dir_all(parent).map_err(|why| why.to_string()))
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Saves each profile sent, once a second has passed with no newer one.
fn saver(path: PathBuf) -> mpsc::Sender<Profile> {
    let (send, receive) = mpsc::channel::<Profile>();
    std::thread::Builder::new()
        .name("profile-saver".into())
        .spawn(move || {
            while let Ok(mut latest) = receive.recv() {
                loop {
                    match receive.recv_timeout(Duration::from_secs(1)) {
                        Ok(newer) => latest = newer,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            save(&path, &latest);
                            return;
                        }
                    }
                }
                save(&path, &latest);
            }
        })
        .expect("a thread to save the profile on");
    send
}

fn save(path: &Path, profile: &Profile) {
    match profile.save(path) {
        Ok(()) => tracing::debug!(path = %path.display(), "profile saved"),
        Err(why) => tracing::error!(%why, path = %path.display(), "the profile wasn't saved"),
    }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn the_flags_parse() {
        let args: Vec<String> = ["--null", "--device", "Galaxy", "--input", "5", "--block", "64"].map(String::from).to_vec();
        let options = Options::parse(&args).unwrap();
        assert!(options.null);
        assert_eq!(options.device.as_deref(), Some("Galaxy"));
        assert_eq!(options.input, Some(5));
        assert_eq!(options.block, Some(64));
        assert!(Options::parse(&["--bogus".to_string()]).is_err());
    }

    #[test]
    fn an_older_starter_is_stale_and_todays_is_not() {
        let starter = signal_performance::worship_bass();
        assert!(!super::is_stale_starter(&starter, &starter));
        let mut older = starter.clone();
        older.stacks.pop();
        assert!(super::is_stale_starter(&older, &starter));
        older.name = "Another".into();
        assert!(!super::is_stale_starter(&older, &starter));
    }
}
