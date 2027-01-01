//! `studio-harness`: a script run against a real session, headless
//! (`studio::harness`): the golden session, fresh from the fixture each run,
//! opened by an offline engine on a relay on 127.0.0.1; everyone the script
//! names joining it with a copy and a window of their own; every frame of
//! every window timed.
//!
//! ```text
//! studio-harness <script> [--live] [--gpu] [--size 2560x1440] [--hz 120] [--screenset Session]
//!                         [--out <dir>] [--trace trace.json] [--frames frames.tsv] [--session <fixture folder>]
//! ```
//!
//! `--live` runs as the desktop window does (threads); without it, frame
//! for frame, the same every run. What the script writes (`shot`, `state`)
//! goes in `--out` (the script's folder by default).

use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Every span counted (the script's budgets), kept and written for
    // Perfetto with `--trace <file.json>`; warnings printed.
    let traced = {
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;
        let (layer, written) = value(&args, "--trace").map(|to| studio::trace::trace(PathBuf::from(to))).unzip();
        let printed = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_filter(tracing_subscriber::filter::LevelFilter::WARN);
        tracing_subscriber::registry()
            .with(studio::counts::Counting)
            .with(layer)
            .with(printed)
            .init();
        written
    };
    let outcome = run(&args);
    drop(traced);
    if let Err(why) = outcome {
        eprintln!("studio-harness: {why}");
        std::process::exit(1);
    }
}

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn run(args: &[String]) -> Result<(), String> {
    let script = args
        .iter()
        .find(|arg| {
            !arg.starts_with("--")
                && !args
                    .iter()
                    .any(|flag| flag.starts_with("--") && value(args, flag) == Some(arg.as_str()))
        })
        .ok_or("which script? studio-harness <script>")?;
    let script = Path::new(script);
    let text = std::fs::read_to_string(script).map_err(|why| format!("{}: {why}", script.display()))?;
    let mut options = studio::harness::Options::default();
    if let Some(size) = value(args, "--size") {
        let (w, h) = size.split_once('x').ok_or("--size takes WIDTHxHEIGHT")?;
        options.size = (w.parse().map_err(|_| "--size width")?, h.parse().map_err(|_| "--size height")?);
    }
    if let Some(hz) = value(args, "--hz") {
        options.hz = hz.parse().map_err(|_| "--hz takes a number")?;
    }
    if let Some(screenset) = value(args, "--screenset") {
        options.screenset = screenset.to_owned();
    }
    options.gpu = args.iter().any(|arg| arg == "--gpu");
    options.agents = true;
    // `--shell`: each window inside app-shell's window, as the desktop mounts it.
    #[cfg(feature = "window")]
    {
        options.shell = args.iter().any(|arg| arg == "--shell");
    }
    options.mode = if args.iter().any(|arg| arg == "--live") {
        studio::harness::Mode::Live
    } else {
        studio::harness::Mode::Exact
    };
    let out = value(args, "--out").map_or_else(|| script.parent().unwrap_or(Path::new(".")).to_path_buf(), PathBuf::from);
    std::fs::create_dir_all(&out).map_err(|why| format!("{}: {why}", out.display()))?;
    // A fresh copy of the fixture each run: the run never writes the fixture.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // `--session <folder>`: another fixture (the orchestra), else the golden session.
    let fixture = value(args, "--session").map_or_else(|| root.join("features/ui/bench/golden-session/fixture"), PathBuf::from);
    let folder = studio::bench::stage(&fixture, &root.join("target/golden-open/harness"))?;
    let started = std::time::Instant::now();
    let mut harness = studio::harness::Harness::open(&folder, options)?;
    let ran = studio::harness::script(&mut harness, &text, &out);
    for line in &harness.log {
        println!("{line}");
    }
    println!();
    println!("{} frames in {:.1} s", harness.frame, started.elapsed().as_secs_f64());
    println!("{}", harness.table());
    println!("{}", harness.state());
    if let Some(path) = value(args, "--frames") {
        let lines: Vec<String> = harness
            .frames
            .iter()
            .map(|(n, who, f)| {
                format!(
                    "{n}\t{who}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
                    f.total(),
                    f.tick,
                    f.work,
                    f.resolve,
                    f.encode,
                    f.gpu
                )
            })
            .collect();
        std::fs::write(path, lines.join("\n")).map_err(|why| format!("{path}: {why}"))?;
    }
    ran
}
