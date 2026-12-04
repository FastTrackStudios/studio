//! Signal Live: the bass rig on stage. One window: the profile's stacks,
//! the playing patch's blocks and the selected block's face, and the
//! footswitches; the engine plays the rig from the interface's input.

use std::{cell::RefCell, process::ExitCode, rc::Rc, sync::Arc, time::{SystemTime, UNIX_EPOCH}};

use dioxus::prelude::*;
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
    let setup = studio_engine::rig::open_setup();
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
    let (profile_path, profile) = studio_engine::rig::open_profile(&name);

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
    let engine = Arc::new(engine);
    open_session(&engine)?;
    if let Err(why) = engine.transport.execute(transport::TransportAction::SetMetronome { on: false }) {
        tracing::warn!(?why, "the metronome stayed on");
    }
    let control = engine.start_rig(&profile.rig_patches(), 0).map_err(|why| format!("the rig didn't build: {why}"))?;
    tracing::info!(
        device = %engine.device_name(),
        block,
        rate,
        input = chosen.input_channel + 1,
        profile = %profile.name,
        playing = %control.playing(),
        "signal-live is playing"
    );

    let footswitch = setup.controller.clone().and_then(|controller| engine.listen_footswitch(controller));
    let live = signal_live_view::Live::new(
        control,
        studio_engine::rig::files(profile_path),
        footswitch,
        if options.null { "null".into() } else { engine.device_name() },
        block,
        profile,
        studio_engine::rig::starter(),
    );
    run_window(live);
    Ok(())
}

/// A new session in `home/session`, or, when one is there already, in a
/// fresh folder under it named by the time.
fn open_session(engine: &studio_engine::Engine) -> Result<(), String> {
    let folder = studio_engine::rig::home().join("session");
    std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
    if engine.new_session(&folder).is_ok() {
        return Ok(());
    }
    let fresh = folder.join(now_seconds().to_string());
    std::fs::create_dir_all(&fresh).map_err(|why| why.to_string())?;
    engine.new_session(&fresh).map(|_| ()).map_err(|why| format!("no session in {}: {why:?}", fresh.display()))
}

fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

thread_local! {
    // layout:allow(static) the rig, handed from `main` to the root app-shell builds (fn pointers take no arguments)
    static LIVE: RefCell<Option<Rc<signal_live_view::Live>>> = const { RefCell::new(None) };
}

/// Open the window, and run until it's closed.
fn run_window(live: signal_live_view::Live) {
    LIVE.with(|slot| *slot.borrow_mut() = Some(Rc::new(live)));
    let config = app_shell_native::Config {
        title: "Signal Live".into(),
        size: (1440.0, 900.0),
        app_id: Some("signal-live".into()),
        // SIGNAL_LIVE_CONTROL=<name>: answer `shot <path.png>` on a local socket.
        control: std::env::var("SIGNAL_LIVE_CONTROL").ok(),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(main_window, popout, config);
}

fn popout(_: app_shell::WindowId) -> Element {
    rsx! {}
}

fn main_window() -> Element {
    let Some(live) = LIVE.with(|slot| slot.borrow().clone()) else {
        return rsx! { "No rig." };
    };
    rsx! {
        div { style: "position:absolute; inset:0; display:flex;",
            app_shell::ui::AppShell { title: "Signal Live".to_string(), window: app_shell::WindowId::main(),
                signal_live_view::SignalLive { live: signal_live_view::LiveRef(live) }
            }
        }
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

}
