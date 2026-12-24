//! `studio gallery`: every page of a list shot, for looking at the app
//! whole (its cohesion, each page's variations) and showing it to
//! someone. The gallery starts a Studio of its own, headless and offline
//! (no window, no sound card, no lights, nobody's running Studio touched),
//! goes to each page through the file Home follows (`STUDIO_LAUNCHER_FOLLOW`,
//! the words of `STUDIO_LAUNCHER_AT`), draws it at a phone's size
//! (`studio.look`, drawn from its state), and lays the shots out on one
//! contact sheet and a page, then stops that Studio.
//!
//! `--windowed` does the same in a real window (its presented frame), to
//! check the headless shots are the window's: `--compare <folder>` says,
//! page by page, how many pixels differ from another run's. `--running`
//! shoots a Studio already running instead (started with
//! `STUDIO_LAUNCHER_FOLLOW` set to `--follow`'s file).
//!
//! A list (`apps/studio/gallery/*.txt`) is one page a line, `name | where`,
//! or `name | where | press` (an element pressed before the shot: a sheet
//! put up), `## heading` starting a group, `#` a comment:
//!
//! ```text
//! ## Ignition
//! Ignition · Synced | setlist=<id>,tab=ignition,song=2,ignition=synced
//! Realtime · Manual | realtime,ignition=manual
//! ```
//!
//! `--desktop` shoots a desktop window instead (1440x900, 2 pixels a
//! point), with `--app session` starting Session rather than this program
//! and `--open <session>` opening a copy of a session in it: the window's
//! own states (the ruler open, a title-bar menu, a status panel, Settings)
//! are words of the same line ([`states`]), as `apps/studio/gallery/session.txt`
//! has them.

pub mod states;

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

use crate::agent::{Windows, connect, which};

/// The file Home follows when none is named: Studio started with
/// `STUDIO_LAUNCHER_FOLLOW` set to it.
pub fn default_follow() -> PathBuf {
    std::env::temp_dir().join("studio-home-at")
}

/// One page of a list.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub group: String,
    pub name: String,
    pub at: String,
    /// Pressed before the shot (`studio look --press`'s selector): none.
    pub press: Option<String>,
}

/// The pages `text` lists.
#[must_use]
pub fn pages(text: &str) -> Vec<Page> {
    let mut group = String::new();
    let mut out = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix("##") {
            group = heading.trim().to_owned();
        } else if line.is_empty() || line.starts_with('#') {
        } else if let Some((name, rest)) = line.split_once('|') {
            let (at, press) = rest.split_once('|').map_or((rest, None), |(at, press)| {
                (at, Some(press.trim().to_owned()).filter(|press| !press.is_empty()))
            });
            out.push(Page {
                group: group.clone(),
                name: name.trim().to_owned(),
                at: at.trim().to_owned(),
                press,
            });
        }
    }
    out
}

/// A file's name for `name`: lowercase words joined by dashes.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned()
}

/// What `studio gallery --help` says.
pub const HELP: &str = "studio gallery: every page of a list shot in the running Studio, laid out on a contact sheet

  studio gallery [<list.txt>] [--out <folder>] [--size WxH | --sizes Name:WxH,…] [--density N] [--readme <title>]
                 [--windowed | --running] [--compare <folder>] [--wait <ms>] [--follow <file>] [--columns N] [--only <word>]
                 [--desktop] [--app <program>] [--open <session>]

  <list.txt>   the pages, `name | where` a line, `## heading` a group (default apps/studio/gallery/phone.txt)
  --out        where the shots, sheet.png and index.html go (default target/gallery/<list>,
               <list>-windowed with --windowed)
  --size       the window's size, logical px (default 402x874, a phone's)
  --sizes      several, each named (`Desktop:1440x900,iPhone:390x844`), headless: each size's shots
               in a folder of its own (`<out>/<WxH>/`), no sheet
  --density    pixels a point in the shots (2: a retina display's), headless; default 1
  --readme     a README.md beside the shots, titled so, every page at every size (a repo's gallery)
  (default)    a Studio of its own, headless and offline, drawn at --size, stopped at the end
  --windowed   a Studio of its own in a real window of --size (its presented frame): to check
               the headless shots are what the window shows
  --running    the Studio already running (newest, or --socket <path>), started with
               STUDIO_LAUNCHER_FOLLOW=<--follow's file>
  --compare    another run's folder: each page's differing pixels, and the pages that differ
  --wait       how long a page has to settle before its shot, ms (default 2500)
  --follow     with --running, the file Home follows (default $TMPDIR/studio-home-at)
  --columns    the sheet's columns (default 6)
  --only       just the pages whose name or group has this word
  --desktop    a desktop window: --size 1440x900 and --density 2 unless given, the sheet's shots wider
               (default list apps/studio/gallery/session.txt)
  --app        the program started for the gallery, beside this one (`session`: Session's window, its
               own place rail); default this program
  --open       a session (its folder, or its .session file) copied into <out>/session/ and opened in
               the gallery's own app, its recent projects kept in <out>/recent.json, not yours
";

/// `studio gallery …`.
pub fn gallery(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{HELP}");
        return 0;
    }
    match run(args) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("studio gallery: {why}");
            1
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let desktop = args.iter().any(|arg| arg == "--desktop");
    let fallback = if desktop {
        "apps/studio/gallery/session.txt"
    } else {
        "apps/studio/gallery/phone.txt"
    };
    let list = args
        .first()
        .filter(|arg| !arg.starts_with("--"))
        .map_or_else(|| PathBuf::from(fallback), PathBuf::from);
    let text = std::fs::read_to_string(&list).map_err(|why| format!("{}: {why}", list.display()))?;
    let only = flag(args, "--only").map(|word| word.to_lowercase());
    let pages: Vec<Page> = pages(&text)
        .into_iter()
        .filter(|page| {
            only.as_ref()
                .is_none_or(|word| page.name.to_lowercase().contains(word) || page.group.to_lowercase().contains(word))
        })
        .collect();
    if pages.is_empty() {
        return Err(format!("{} lists no pages", list.display()));
    }
    let stem = list
        .file_stem()
        .map_or_else(|| "gallery".to_owned(), |stem| stem.to_string_lossy().into_owned());
    let suffix = if args.iter().any(|arg| arg == "--windowed") {
        "-windowed"
    } else {
        ""
    };
    let out = flag(args, "--out").map_or_else(|| PathBuf::from("target/gallery").join(format!("{stem}{suffix}")), PathBuf::from);
    std::fs::create_dir_all(&out).map_err(|why| format!("{}: {why}", out.display()))?;
    let wait = flag(args, "--wait").and_then(|ms| ms.parse().ok()).unwrap_or(2500);
    let columns = flag(args, "--columns")
        .and_then(|n| n.parse().ok())
        .unwrap_or(if desktop { 3usize } else { 6 })
        .max(1);
    let sizes = match flag(args, "--sizes") {
        Some(listed) => sizes_of(&listed)?,
        None => vec![Sized {
            name: String::new(),
            size: flag(args, "--size")
                .as_deref()
                .map_or(Ok(if desktop { DESKTOP } else { PHONE }), size_of)?,
        }],
    };
    let size = sizes[0].size;
    let density = flag(args, "--density")
        .and_then(|density| density.parse::<f64>().ok())
        .unwrap_or(if desktop { 2.0 } else { 1.0 });
    let mode = if args.iter().any(|arg| arg == "--running") {
        Mode::Running
    } else if args.iter().any(|arg| arg == "--windowed") {
        Mode::Windowed
    } else {
        Mode::Headless
    };
    if sizes.len() > 1 && mode != Mode::Headless {
        return Err("--sizes draws each size from its state: headless only".into());
    }
    // A Studio of its own follows a file of its own: never the one a
    // running Studio may follow.
    let (follow, mut own) = match mode {
        Mode::Running => (flag(args, "--follow").map_or_else(default_follow, PathBuf::from), None),
        Mode::Headless | Mode::Windowed => {
            let follow = std::env::temp_dir().join(format!("studio-gallery-at-{}", std::process::id()));
            std::fs::write(&follow, &pages[0].at).map_err(|why| format!("{}: {why}", follow.display()))?;
            let starting = std::time::Instant::now();
            let program = program_of(flag(args, "--app").as_deref())?;
            let opened = flag(args, "--open")
                .map(|session| copy_session(Path::new(&session), &out.join("session")))
                .transpose()?;
            let starting_as = Starting {
                program,
                opened,
                recent: out.join("recent.json"),
            };
            let own = Own::start(mode, &follow, size, &starting_as, &out.join("studio.log"))?;
            eprintln!("studio gallery: started in {:.1} s", starting.elapsed().as_secs_f64());
            (follow, Some((own, starting_as)))
        }
    };
    let mut shot = Vec::new();
    let mut every = Vec::new();
    for (n, sized) in sizes.iter().enumerate() {
        // Each size on a Studio that has just started: what the last size's
        // pages loaded and pressed isn't in its first page.
        if n > 0
            && let Some((before, starting_as)) = own.take()
        {
            before.stop();
            std::fs::write(&follow, &pages[0].at).map_err(|why| format!("{}: {why}", follow.display()))?;
            own = Some((
                Own::start(mode, &follow, sized.size, &starting_as, &out.join("studio.log"))?,
                starting_as,
            ));
        }
        let client = match &own {
            Some((own, _)) => own.client.clone(),
            None => connect(&which(args))?,
        };
        let windows = Windows::new(client);
        // Headless, the window's drawn at the size asked; windowed, it's its own.
        let asked = match mode {
            Mode::Headless => json!({ "picture": true, "width": sized.size.0, "height": sized.size.1, "density": density }),
            Mode::Windowed | Mode::Running => json!({ "picture": true }),
        };
        let folder = if sizes.len() > 1 {
            out.join(format!("{}x{}", sized.size.0, sized.size.1))
        } else {
            out.clone()
        };
        std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let taken = shoot(&windows, &follow, &pages, &asked, &folder, wait)?;
        every.push((sized.clone(), taken.clone()));
        shot = taken;
    }
    if let Some((own, _)) = own {
        own.stop();
        let _ = std::fs::remove_file(&follow);
    }
    if let Some(title) = flag(args, "--readme") {
        let readme = out.join("README.md");
        std::fs::write(&readme, readme_of(&title, &out, &every)).map_err(|why| format!("{}: {why}", readme.display()))?;
        println!("readme: {}", readme.display());
    }
    if sizes.len() == 1 {
        let sheet = out.join("sheet.png");
        let cell = if size.0 > size.1 { WIDE_CELL } else { CELL };
        contact_sheet(&shot, columns, cell, &sheet)?;
        std::fs::write(out.join("index.html"), index(&stem, &shot, cell)).map_err(|why| why.to_string())?;
        println!("sheet: {}\npage: {}", sheet.display(), out.join("index.html").display());
    }
    if let Some(other) = flag(args, "--compare") {
        return compare(&out, Path::new(&other), &shot);
    }
    Ok(())
}

/// Every page of `pages` shot at what `asked` asks (its size, its density),
/// each gone to through `follow` and given `wait` ms to settle, its press
/// (if any) made, into `folder` as `NN-name.png`: the pages shot, in order.
/// A page that can't be shot is said, and left out.
fn shoot(
    windows: &Windows,
    follow: &Path,
    pages: &[Page],
    asked: &Value,
    folder: &Path,
    wait: u64,
) -> Result<Vec<(Page, PathBuf)>, String> {
    let mut shot = Vec::new();
    for (n, page) in pages.iter().enumerate() {
        std::fs::write(follow, &page.at).map_err(|why| format!("{}: {why}", follow.display()))?;
        std::thread::sleep(Duration::from_millis(wait));
        let file = folder.join(format!("{:02}-{}.png", n + 1, slug(&page.name)));
        let mut asked = asked.clone();
        if let Some(press) = &page.press {
            asked["press"] = json!([press]);
        }
        let looking = std::time::Instant::now();
        match look(windows, &asked, &file) {
            Ok(()) => {
                println!(
                    "{:>2}/{} {} → {} (looked at in {:.1} s)",
                    n + 1,
                    pages.len(),
                    page.name,
                    file.display(),
                    looking.elapsed().as_secs_f64()
                );
                shot.push((page.clone(), file));
            }
            Err(why) => eprintln!("{:>2}/{} {}: {why}", n + 1, pages.len(), page.name),
        }
    }
    Ok(shot)
}

/// A size the gallery shoots at, with its name (`Desktop`).
#[derive(Debug, Clone, PartialEq)]
struct Sized {
    name: String,
    size: (u32, u32),
}

/// `--sizes`'s list: `Name:WxH`, comma-separated (a name is optional).
fn sizes_of(text: &str) -> Result<Vec<Sized>, String> {
    let sizes: Vec<Sized> = text
        .split(',')
        .map(str::trim)
        .filter(|one| !one.is_empty())
        .map(|one| {
            let (name, size) = one.rsplit_once(':').unwrap_or(("", one));
            Ok(Sized {
                name: name.trim().to_owned(),
                size: size_of(size)?,
            })
        })
        .collect::<Result<_, String>>()?;
    if sizes.is_empty() {
        return Err(format!("--sizes {text}: Name:WxH, as Desktop:1440x900"));
    }
    Ok(sizes)
}

/// A repo's gallery page in Markdown, titled `title`: each group, each
/// page in it, and its shot at every size, linked relative to `out`.
fn readme_of(title: &str, out: &Path, every: &[(Sized, Vec<(Page, PathBuf)>)]) -> String {
    let mut text = format!("# {title}\n\nMade by `just ignition-pages-gallery`; do not edit by hand.\n\n");
    let sizes = every
        .iter()
        .map(|(sized, _)| format!("{} {}×{}", sized.name, sized.size.0, sized.size.1).trim().to_owned())
        .collect::<Vec<_>>()
        .join(" · ");
    text.push_str(&format!("Sizes: {sizes}.\n"));
    let Some((_, first)) = every.first() else { return text };
    let mut group = None::<&str>;
    for (page, _) in first {
        if group != Some(page.group.as_str()) {
            text.push_str(&format!("\n## {}\n", page.group));
            group = Some(&page.group);
        }
        text.push_str(&format!("\n### {}\n\n", page.name));
        for (sized, shots) in every {
            let Some((_, file)) = shots.iter().find(|(shot, _)| shot == page) else {
                continue;
            };
            let link = file.strip_prefix(out).unwrap_or(file).display().to_string();
            let label = format!("{} {}×{}", sized.name, sized.size.0, sized.size.1).trim().to_owned();
            text.push_str(&format!("**{label}**\n\n![{}, {label}]({link})\n\n", page.name));
        }
    }
    text
}

/// A phone's size, logical px: the gallery's own.
const PHONE: (u32, u32) = (402, 874);

/// A laptop's window, logical px: `--desktop`'s.
const DESKTOP: (u32, u32) = (1440, 900);

/// What the gallery's own app is started as: which program, the session
/// it opens (none: Home), and its recent projects' file.
struct Starting {
    program: PathBuf,
    opened: Option<PathBuf>,
    recent: PathBuf,
}

/// The program `--app` names, beside this one (`session`), else this one.
fn program_of(app: Option<&str>) -> Result<PathBuf, String> {
    let me = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|why| why.to_string())?;
    let Some(app) = app else { return Ok(me) };
    let beside = me.with_file_name(format!("{app}{}", std::env::consts::EXE_SUFFIX));
    if beside.is_file() {
        Ok(beside)
    } else {
        Err(format!("--app {app}: no {} (build it: cargo build -p {app}-app)", beside.display()))
    }
}

/// `session` (a session's folder, or its `.session` file) copied fresh into
/// `into`: its files, not its history (`.session-history*`, `.session-host`),
/// so every run opens the same song and the original is never written.
/// The folder the copy is in: what's opened.
fn copy_session(session: &Path, into: &Path) -> Result<PathBuf, String> {
    let folder = if session.is_dir() {
        session.to_path_buf()
    } else {
        session.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    let name = folder.file_name().map_or_else(|| "Session".into(), std::ffi::OsStr::to_os_string);
    let copy = into.join(name);
    let _ = std::fs::remove_dir_all(&copy); // A run before's copy: gone or never there.
    std::fs::create_dir_all(&copy).map_err(|why| format!("{}: {why}", copy.display()))?;
    let files = std::fs::read_dir(&folder).map_err(|why| format!("--open {}: {why}", session.display()))?;
    for file in files.flatten().filter(|file| file.path().is_file()) {
        let name = file.file_name();
        if name.to_string_lossy().starts_with(".session-") {
            continue;
        }
        std::fs::copy(file.path(), copy.join(&name)).map_err(|why| format!("{}: {why}", file.path().display()))?;
    }
    Ok(copy)
}

/// `402x874`.
fn size_of(text: &str) -> Result<(u32, u32), String> {
    text.split_once('x')
        .and_then(|(width, height)| Some((width.trim().parse().ok()?, height.trim().parse().ok()?)))
        .ok_or_else(|| format!("--size {text}: WIDTHxHEIGHT, as 402x874"))
}

/// Which Studio is shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Its own, headless: each page drawn from its state.
    Headless,
    /// Its own, in a window: each page's presented frame.
    Windowed,
    /// One already running.
    Running,
}

/// A Studio the gallery started, and its control connection.
struct Own {
    child: std::process::Child,
    client: std::sync::Arc<agent_socket::Client>,
}

impl Own {
    /// This program, on Home (no session, no setlist), offline (no sound
    /// card), with no lights sent anywhere and no crowd, following `follow`;
    /// headless, or in a window of `size`; `starting`'s program, on the
    /// session it opens if any. Attached to once its control socket answers.
    fn start(mode: Mode, follow: &Path, size: (u32, u32), starting: &Starting, log: &Path) -> Result<Own, String> {
        // Its last set its own as well, none as it starts.
        let last_set = log.with_file_name("last-setlist.json");
        let _ = std::fs::remove_file(&last_set);
        let log = std::fs::File::create(log).map_err(|why| format!("{}: {why}", log.display()))?;
        let mut command = std::process::Command::new(&starting.program);
        if let Some(session) = &starting.opened {
            command.arg(session);
        }
        if mode == Mode::Headless {
            command.args(["--headless", "--keep"]);
        }
        command
            .arg("--offline")
            // Its recent projects its own: the next Session you start
            // opens your latest song, not the gallery's copy.
            .env("STUDIO_RECENT", &starting.recent)
            .env(crate::launch::last_set::FILE_ENV, &last_set)
            .env("STUDIO_LAUNCHER_FOLLOW", follow)
            .env("STUDIO_WINDOW_SIZE", format!("{}x{}", size.0, size.1))
            .env("STUDIO_CONTROL", format!("studio-gallery-{}", std::process::id()))
            .env_remove("STUDIO_LAUNCHER_AT")
            .env_remove("STUDIO_CROWD")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            // What it says, kept beside the shots (studio.log).
            .stderr(log);
        let mut child = command.spawn().map_err(|why| format!("starting a Studio for the gallery: {why}"))?;
        let socket = agent_socket::runtime_path().join(format!("control-{}.sock", child.id()));
        let until = std::time::Instant::now() + Duration::from_secs(90);
        while std::time::Instant::now() < until {
            if let Ok(client) = connect(&agent_socket::Which::Socket(socket.clone())) {
                eprintln!(
                    "studio gallery: a {} Studio of its own, process {}",
                    if mode == Mode::Headless { "headless" } else { "windowed" },
                    child.id()
                );
                return Ok(Own { child, client });
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("the gallery's Studio ended before it answered ({status})"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(format!(
            "the gallery's Studio (process {}) didn't open its control socket within 90 s",
            child.id()
        ))
    }

    /// Stopped as Ctrl-C stops it (its sockets and lock taken away), killed
    /// if it hasn't ended within ten seconds.
    fn stop(mut self) {
        drop(self.client);
        if let Ok(pid) = i32::try_from(self.child.id()) {
            // SAFETY: a signal to the process this gallery started and still holds.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < until {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How `a` and `b` differ: pixels whose colour is off by more than a
/// shade (anti-aliasing aside), or a size that isn't the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difference {
    Same,
    Pixels(usize),
    Size((usize, usize), (usize, usize)),
}

fn difference(a: &Rgba, b: &Rgba) -> Difference {
    if (a.width, a.height) != (b.width, b.height) {
        return Difference::Size((a.width, a.height), (b.width, b.height));
    }
    let off = a
        .pixels
        .chunks(4)
        .zip(b.pixels.chunks(4))
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count();
    if off == 0 { Difference::Same } else { Difference::Pixels(off) }
}

/// Each page shot here against the same file in `other`, said; an error
/// when any differs.
fn compare(here: &Path, other: &Path, shot: &[(Page, PathBuf)]) -> Result<(), String> {
    let mut differ = 0;
    for (page, file) in shot {
        let Some(name) = file.file_name() else { continue };
        let theirs = other.join(name);
        let said = match (read_png(file), read_png(&theirs)) {
            (Ok(mine), Ok(theirs)) => match difference(&mine, &theirs) {
                Difference::Same => "the same".to_owned(),
                Difference::Pixels(n) => {
                    differ += 1;
                    format!("{n} pixels differ ({:.2}%)", n as f64 * 100.0 / (mine.width * mine.height) as f64)
                }
                Difference::Size(mine, theirs) => {
                    differ += 1;
                    format!("{}x{} here, {}x{} there", mine.0, mine.1, theirs.0, theirs.1)
                }
            },
            (_, Err(why)) => {
                differ += 1;
                format!("not in {}: {why}", other.display())
            }
            (Err(why), _) => format!("unread: {why}"),
        };
        println!("{}: {said}", page.name);
    }
    if differ == 0 {
        println!("every page the same as {}", other.display());
        Ok(())
    } else {
        Err(format!(
            "{differ} of {} pages differ from {} (here: {})",
            shot.len(),
            other.display(),
            here.display()
        ))
    }
}

/// The window as it is now, written to `file`.
fn look(windows: &Windows, asked: &Value, file: &Path) -> Result<(), String> {
    use architect_surface::Surface as _;
    let seen = windows.call("studio.look", asked.clone()).map_err(|fault| fault.to_string())?;
    let data = seen
        .get("_images")
        .and_then(|images| images[0]["data"].as_str())
        .ok_or("the look came back without a picture")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|why| why.to_string())?;
    std::fs::write(file, bytes).map_err(|why| format!("{}: {why}", file.display()))
}

/// An RGBA picture.
struct Rgba {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

fn read_png(file: &Path) -> Result<Rgba, String> {
    let decoder = png::Decoder::new(std::fs::File::open(file).map_err(|why| why.to_string())?);
    let mut reader = decoder.read_info().map_err(|why| why.to_string())?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).map_err(|why| why.to_string())?;
    let (width, height) = (info.width as usize, info.height as usize);
    let pixels = match info.color_type {
        png::ColorType::Rgba => buffer[..width * height * 4].to_vec(),
        png::ColorType::Rgb => buffer[..width * height * 3]
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        other => return Err(format!("{}: {other:?} pictures aren't read", file.display())),
    };
    Ok(Rgba { width, height, pixels })
}

/// `picture` shrunk to `width` wide, its pixels averaged.
fn shrink(picture: &Rgba, width: usize) -> Rgba {
    let scale = picture.width as f64 / width as f64;
    let height = (picture.height as f64 / scale).round() as usize;
    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let (x0, y0) = ((x as f64 * scale) as usize, (y as f64 * scale) as usize);
            let (x1, y1) = (
                (((x + 1) as f64 * scale) as usize).min(picture.width).max(x0 + 1),
                (((y + 1) as f64 * scale) as usize).min(picture.height).max(y0 + 1),
            );
            let mut sum = [0u32; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = (sy * picture.width + sx) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(picture.pixels[at + channel]);
                    }
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            let at = (y * width + x) * 4;
            for channel in 0..4 {
                pixels[at + channel] = (sum[channel] / count) as u8;
            }
        }
    }
    Rgba { width, height, pixels }
}

/// A phone shot's width on the sheet, px.
const CELL: usize = 240;

/// A desktop shot's width on the sheet, px.
const WIDE_CELL: usize = 560;

/// The shots side by side, `columns` a row, each `cell` px wide, on the
/// app's dark ground.
fn contact_sheet(shots: &[(Page, PathBuf)], columns: usize, cell: usize, file: &Path) -> Result<(), String> {
    const GAP: usize = 24;
    let pictures: Vec<Rgba> = shots
        .iter()
        .filter_map(|(_, file)| read_png(file).ok())
        .map(|picture| shrink(&picture, cell))
        .collect();
    if pictures.is_empty() {
        return Err("no shots to lay out".into());
    }
    let cell_height = pictures.iter().map(|picture| picture.height).max().unwrap_or(0);
    let rows = pictures.len().div_ceil(columns);
    let width = columns.min(pictures.len()) * (cell + GAP) + GAP;
    let height = rows * (cell_height + GAP) + GAP;
    let mut sheet: Vec<u8> = [0x16, 0x16, 0x1a, 0xff].repeat(width * height);
    for (n, picture) in pictures.iter().enumerate() {
        let (left, top) = (GAP + (n % columns) * (cell + GAP), GAP + (n / columns) * (cell_height + GAP));
        for y in 0..picture.height {
            let from = y * picture.width * 4;
            let to = ((top + y) * width + left) * 4;
            sheet[to..to + picture.width * 4].copy_from_slice(&picture.pixels[from..from + picture.width * 4]);
        }
    }
    let mut encoder = png::Encoder::new(
        std::fs::File::create(file).map_err(|why| why.to_string())?,
        width as u32,
        height as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|why| why.to_string())?;
    writer.write_image_data(&sheet).map_err(|why| why.to_string())
}

/// The gallery's page: each group's shots with their names, `cell` px wide
/// (a phone's 240, a desktop's wider).
fn index(title: &str, shots: &[(Page, PathBuf)], cell: usize) -> String {
    let shown = cell * 201 / CELL;
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let mut body = String::new();
    let mut group = None::<&str>;
    for (page, file) in shots {
        if group != Some(page.group.as_str()) {
            if group.is_some() {
                body.push_str("</div>");
            }
            body.push_str(&format!("<h2>{}</h2><div class=row>", escape(&page.group)));
            group = Some(&page.group);
        }
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        body.push_str(&format!(
            "<figure><img src=\"{}\" loading=lazy><figcaption>{}<small>{}</small></figcaption></figure>",
            escape(&name),
            escape(&page.name),
            escape(&page.at)
        ));
    }
    body.push_str("</div>");
    let value: Value = json!(title);
    format!(
        "<!doctype html><meta charset=utf-8><title>{}</title><style>body{{margin:0;padding:24px;background:#111114;color:#ededf0;font:14px system-ui}}h1{{font-size:20px}}h2{{font-size:15px;color:#9a9aa3;margin:28px 0 12px}}.row{{display:flex;flex-wrap:wrap;gap:20px}}figure{{margin:0;width:{shown}px}}img{{width:{shown}px;border-radius:14px;display:block;background:#000}}figcaption{{margin-top:8px;font-weight:650}}small{{display:block;color:#6d6d76;font-weight:400;word-break:break-all}}</style><h1>{}</h1>{body}",
        escape(value.as_str().unwrap_or_default()),
        escape(value.as_str().unwrap_or_default())
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_list_is_pages_in_groups() {
        let pages = super::pages("# a comment\n## Ignition\nSynced | setlist=a,tab=ignition,ignition=synced\n\nRealtime | realtime\n");
        assert_eq!(pages.len(), 2);
        assert_eq!(
            (pages[0].group.as_str(), pages[0].name.as_str(), pages[0].at.as_str()),
            ("Ignition", "Synced", "setlist=a,tab=ignition,ignition=synced")
        );
        assert_eq!(super::slug("Ignition · Synced"), "ignition-synced");
    }

    #[test]
    fn a_page_may_name_a_press_and_sizes_their_names() {
        let pages = super::pages("## Live\nSets | realtime | [data-home-press=sets]\n");
        assert_eq!(pages[0].press.as_deref(), Some("[data-home-press=sets]"));
        let sizes = super::sizes_of("Desktop:1440x900, iPhone:390x844").expect("sizes");
        assert_eq!(
            sizes.iter().map(|sized| (sized.name.as_str(), sized.size)).collect::<Vec<_>>(),
            [("Desktop", (1440, 900)), ("iPhone", (390, 844))]
        );
        assert!(super::sizes_of("Desktop:wide").is_err());
    }

    #[test]
    fn the_readme_has_every_page_at_every_size() {
        use std::path::{Path, PathBuf};
        let page = super::pages("## Live\nThe live page | setlist=a,tab=ignition\n").remove(0);
        let at = |w: u32, h: u32| {
            (
                super::Sized {
                    name: "Desktop".into(),
                    size: (w, h),
                },
                vec![(page.clone(), PathBuf::from(format!("out/{w}x{h}/01-the-live-page.png")))],
            )
        };
        let text = super::readme_of("Ignition's pages", Path::new("out"), &[at(1440, 900), at(1920, 1080)]);
        assert!(text.starts_with("# Ignition's pages"));
        assert!(text.contains("## Live") && text.contains("### The live page"));
        assert!(text.contains("](1440x900/01-the-live-page.png)") && text.contains("](1920x1080/01-the-live-page.png)"));
    }

    #[test]
    fn a_size_is_width_by_height_and_a_phone_by_default() {
        assert_eq!(super::size_of("402x874"), Ok((402, 874)));
        assert!(super::size_of("402").is_err());
    }

    #[test]
    fn two_shots_differ_by_their_pixels_past_a_shade_or_their_size() {
        use super::{Difference, Rgba, difference};
        let picture = |shade: u8| Rgba {
            width: 2,
            height: 1,
            pixels: vec![shade, 0, 0, 255, 10, 10, 10, 255],
        };
        assert_eq!(difference(&picture(100), &picture(104)), Difference::Same, "anti-aliasing aside");
        assert_eq!(difference(&picture(100), &picture(200)), Difference::Pixels(1));
        let wide = Rgba {
            width: 1,
            height: 2,
            pixels: vec![0; 8],
        };
        assert_eq!(difference(&picture(0), &wide), Difference::Size((2, 1), (1, 2)));
    }
}
