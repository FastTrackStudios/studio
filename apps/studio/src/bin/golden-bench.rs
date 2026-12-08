//! `golden-bench`: the golden session at the owner's display size (5120x1440),
//! driven through a fixed script (scroll, zoom, the rows' zoom, a mixer
//! scroll) while it plays, printed as one table (`studio::bench`).
//!
//! ```text
//! golden-bench [--size 5120x1440] [--hz 120] [--screensets Session,Mix] [--rounds 1] [--frames frames.tsv] [--probe <dir>] [--trace trace.json] [--session <fixture folder>] [--setlist]
//! ```

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // With `--trace <file.json>`, every span kept and written for Perfetto
    // (warnings still printed); else the telemetry every app starts with.
    let traced = value(&args, "--trace").map(|to| {
        use tracing_subscriber::Layer as _;
        use tracing_subscriber::layer::SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;
        let (layer, written) = studio::trace::trace(std::path::PathBuf::from(to));
        let printed = tracing_subscriber::fmt::layer()
            .with_writer(std::io::stderr)
            .with_filter(tracing_subscriber::filter::LevelFilter::WARN);
        tracing_subscriber::registry().with(layer).with(printed).init();
        written
    });
    let _telemetry = if traced.is_none() {
        Some(telemetry::setup::init("golden-bench"))
    } else {
        None
    };
    if let Err(why) = run(&args) {
        eprintln!("golden-bench: {why}");
        drop(traced);
        std::process::exit(1);
    }
    drop(traced);
}

fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn run(args: &[String]) -> Result<(), String> {
    let mut options = studio::bench::Options::default();
    if let Some(size) = value(args, "--size") {
        let (w, h) = size.split_once('x').ok_or("--size takes WIDTHxHEIGHT")?;
        options.size = (w.parse().map_err(|_| "--size width")?, h.parse().map_err(|_| "--size height")?);
    }
    if let Some(hz) = value(args, "--hz") {
        options.hz = hz.parse().map_err(|_| "--hz takes a number")?;
    }
    if let Some(sets) = value(args, "--screensets") {
        options.screensets = sets.split(',').map(str::to_owned).collect();
    }
    if let Some(rounds) = value(args, "--rounds") {
        options.rounds = rounds.parse().map_err(|_| "--rounds takes a number")?;
    }
    options.probe = value(args, "--probe").map(std::path::PathBuf::from);
    // `--setlist`: the session opened as a setlist's song, its bar drawn.
    options.setlist = args.iter().any(|arg| arg == "--setlist");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // `--session <fixture folder>`: another fixture (the orchestra), else the golden session.
    let fixture = value(args, "--session").map_or_else(|| root.join("features/ui/bench/golden-session/fixture"), std::path::PathBuf::from);
    let folder = studio::bench::stage(&fixture, &root.join("target/golden-bench"))?;
    let run = studio::bench::run(&folder, &options)?;
    if let Some(path) = value(args, "--frames") {
        let lines: Vec<String> = run
            .frames
            .iter()
            .map(|(set, step, f)| {
                format!(
                    "{set}\t{step}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}",
                    f.total, f.tick, f.input, f.work, f.resolve, f.encode, f.gpu
                )
            })
            .collect();
        std::fs::write(path, lines.join("\n")).map_err(|why| format!("{path}: {why}"))?;
    }
    println!("{}", run.table(options.hz));
    Ok(())
}
