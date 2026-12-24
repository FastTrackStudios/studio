//! The chart view alone, fast to build: the engraved page and its input
//! modes on one made-up chart (or any `.kf` file) in memory, no engine,
//! every edit applied with the chart's own rules, undo included.
//!
//! ```text
//! chart-bench [--fixture <name>]     a chart of keyflow-lang/fixtures/charts (harbor-lights unless given)
//!             [--file <song.kf>]     any chart, read where it is (never copied)
//!             [--check]              no window: one edit in each input mode, the .kf out and in, undo; print it
//!             [--first-frame]        print the time from start to the window's first frame, then quit
//! ```
//! `just bench chart` builds and opens it.

mod desk;

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use desk::Desk;

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

/// Where the fixture charts are (read at run time: editing one rebuilds nothing).
const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../features/music/keyflow/keyflow-lang/fixtures/charts"
);

const USAGE: &str = "chart-bench [--fixture <name>] [--file <song.kf>] [--check] [--first-frame]";

fn main() -> ExitCode {
    STARTED.get_or_init(Instant::now);
    // First, so everything after it is traced.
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
            eprintln!("chart-bench: {why}");
            ExitCode::FAILURE
        }
    }
}

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq)]
struct Options {
    chart: Chart,
    check: bool,
    first_frame: bool,
}

/// Which chart.
#[derive(Debug, Clone, PartialEq)]
enum Chart {
    Fixture(String),
    File(std::path::PathBuf),
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut chart = Chart::Fixture("harbor-lights".into());
        let (mut check, mut first_frame) = (false, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--fixture" => chart = Chart::Fixture(args.next().ok_or("--fixture takes a name")?.clone()),
                "--file" => chart = Chart::File(args.next().ok_or("--file takes a .kf")?.into()),
                "--check" => check = true,
                "--first-frame" => first_frame = true,
                "-h" | "--help" => return Err(USAGE.into()),
                flag if flag.starts_with("--") => return Err(format!("{flag}? {USAGE}")),
                other => return Err(format!("{other}? {USAGE}")),
            }
        }
        Ok(Options { chart, check, first_frame })
    }
}

/// The chart's text: a fixture by name, or a file.
fn text_of(chart: &Chart, read: &dyn Fn(&std::path::Path) -> std::io::Result<String>) -> Result<(String, String), String> {
    let path = match chart {
        Chart::Fixture(name) => std::path::Path::new(FIXTURES).join(format!("{name}.kf")),
        Chart::File(path) => path.clone(),
    };
    let text = read(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let label = path
        .file_stem()
        .map_or_else(|| path.display().to_string(), |stem| stem.to_string_lossy().into_owned());
    Ok((label, text))
}

fn run(args: &[String]) -> Result<(), String> {
    let options = Options::parse(args)?;
    let (label, text) = text_of(&options.chart, &|path| std::fs::read_to_string(path))?;
    let desk = Desk::open(&text)?;
    if options.check {
        println!("{}", desk::check(desk)?);
        return Ok(());
    }
    let title = format!("chart · {label}");
    window(Rc::new(RefCell::new(desk)), &title, options.first_frame)
}

#[cfg(feature = "window")]
fn window(desk: Rc<RefCell<Desk>>, title: &str, first_frame: bool) -> Result<(), String> {
    desk::window::open(desk, title, first_frame.then(|| *STARTED.get_or_init(Instant::now)));
    Ok(())
}

#[cfg(not(feature = "window"))]
fn window(_: Rc<RefCell<Desk>>, _: &str, _: bool) -> Result<(), String> {
    Err("built without the window: --check, or build with the `window` feature".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_chart_by_fixture_or_file() {
        assert_eq!(
            Options::parse(&args("--fixture paper-boats")).expect("parses").chart,
            Chart::Fixture("paper-boats".into())
        );
        assert_eq!(Options::parse(&[]).expect("parses").chart, Chart::Fixture("harbor-lights".into()));
        assert_eq!(
            Options::parse(&args("--file a.kf --check")).expect("parses"),
            Options {
                chart: Chart::File("a.kf".into()),
                check: true,
                first_frame: false
            }
        );
        assert!(Options::parse(&args("all")).is_err());
        assert!(Options::parse(&args("--zoom")).is_err());
    }

    #[test]
    fn every_fixture_opens() {
        let names: Vec<String> = std::fs::read_dir(FIXTURES)
            .expect("the fixtures")
            .flatten()
            .filter_map(|f| f.path().file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        assert!(names.len() >= 4);
        for name in names {
            let (_, text) = text_of(&Chart::Fixture(name.clone()), &|path| std::fs::read_to_string(path)).expect("reads");
            Desk::open(&text).unwrap_or_else(|why| panic!("{name}: {why}"));
        }
        assert!(text_of(&Chart::Fixture("nope".into()), &|path| std::fs::read_to_string(path)).is_err());
    }

    #[test]
    fn the_check_edits_in_each_mode() {
        let (_, text) = text_of(&Chart::Fixture("harbor-lights".into()), &|path| std::fs::read_to_string(path)).unwrap();
        let said = desk::check(Desk::open(&text).unwrap()).expect("the check runs");
        for line in [
            "normal: ",
            "by note name: ",
            "by duration: ",
            "via syntax: ",
            ".kf out and in: the same chart: true",
            "back to the chart as opened: true",
        ] {
            assert!(said.contains(line), "{line}\n{said}");
        }
    }
}
