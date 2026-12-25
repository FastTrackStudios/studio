//! What a stranger's install may send, and whether it sends anything.
//!
//! - [`scrub`] takes personal data out of text that leaves the machine (a
//!   panic message, a backtrace): the home folder, any user's folder, e-mail
//!   addresses and the value after a token, key or password.
//! - [`install_id`] is a random id made once per install and kept in the
//!   config folder. It is never derived from the machine or the account, so it
//!   says "the same install" and nothing about who or where.
//! - [`Consent`] is the person's choice, a file in the same folder: `off`
//!   (nothing leaves the machine), `on`, or no file yet (the first-run notice
//!   hasn't been answered: telemetry runs, and the app shows the notice).
//!
//! - [`InForce`] is what decides for the next start: that choice, or a variable
//!   of the environment that turns telemetry off whatever was chosen. The
//!   first-run notice and the settings switch show it.
//!
//! Everything here takes the folder as a parameter, so the tests use a
//! scratch one; [`config_dir`] is the real one, from the environment.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};

/// The folder an install keeps its telemetry files in (the install id, the
/// choice, crash files): `FTS_CONFIG_DIR` if set, else the platform's own.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(|name| std::env::var(name).ok(), std::env::consts::OS)
}

fn config_dir_from(var: impl Fn(&str) -> Option<String>, os: &str) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|value| !value.trim().is_empty());
    if let Some(dir) = set("FTS_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    match os {
        "macos" | "ios" => set("HOME").map(|home| PathBuf::from(home).join("Library/Application Support/FastTrackStudio")),
        "windows" => set("APPDATA").map(|appdata| PathBuf::from(appdata).join("FastTrackStudio")),
        _ => set("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")))
            .map(|dir| dir.join("fasttrackstudio")),
    }
}

/// The person's choice about telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Not asked yet: telemetry runs, and the app shows the first-run notice.
    Unasked,
    On,
    /// Nothing leaves the machine: no spans, no metrics, no crash events.
    Off,
}

const CONSENT_FILE: &str = "telemetry";

impl Consent {
    /// The choice kept in `dir` (no file: unasked). One that is there and
    /// doesn't read, as a full disk leaves it, may have been a no: off.
    pub fn read(dir: &Path) -> Consent {
        match std::fs::read_to_string(dir.join(CONSENT_FILE)).map(|text| text.trim().to_ascii_lowercase()) {
            Ok(text) if text == "on" => Consent::On,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Consent::Unasked,
            _ => Consent::Off,
        }
    }

    /// Keep the choice in `dir`. Saying yes is also answering the notice.
    pub fn write(dir: &Path, on: bool) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(CONSENT_FILE), if on { "on\n" } else { "off\n" })
    }

    /// Whether the app should show the first-run notice.
    pub fn needs_notice(self) -> bool {
        self == Consent::Unasked
    }

    /// Whether anything may be sent.
    pub fn allows_export(self) -> bool {
        self != Consent::Off
    }
}

/// Where an install's telemetry goes unless the environment names a collector.
/// Public by design: it is in every build, so nothing here is a secret.
pub const DEFAULT_ENDPOINT: &str = "https://otel.fasttrackstudio.app";

/// The variable of the environment (`var`) that turns telemetry off, if one
/// does: `OTEL_SDK_DISABLED=true`, `DO_NOT_TRACK=1` or `FTS_TELEMETRY=off`.
/// None of them turns it on.
pub fn switched_off_by(var: impl Fn(&str) -> Option<String>) -> Option<&'static str> {
    let is = |name: &str, words: &[&str]| var(name).is_some_and(|value| words.iter().any(|word| value.trim().eq_ignore_ascii_case(word)));
    if is("OTEL_SDK_DISABLED", &["true"]) {
        Some("OTEL_SDK_DISABLED")
    } else if is("DO_NOT_TRACK", &["1", "true"]) {
        Some("DO_NOT_TRACK")
    } else if is("FTS_TELEMETRY", &["off", "0", "false", "no"]) {
        Some("FTS_TELEMETRY")
    } else {
        None
    }
}

/// What decides whether an app sends anything when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InForce {
    /// The person's choice (or that there is none yet).
    Choice(Consent),
    /// Off, whatever was chosen: this variable of the environment says so.
    Environment(&'static str),
}

impl InForce {
    /// What is in force on this machine now, read from the environment and
    /// the choice's file.
    pub fn here() -> InForce {
        InForce::from(|name| std::env::var(name).ok(), config_dir().as_deref())
    }

    /// The same, from the environment `var` and the folder `dir`.
    pub fn from(var: impl Fn(&str) -> Option<String>, dir: Option<&Path>) -> InForce {
        match switched_off_by(var) {
            Some(name) => InForce::Environment(name),
            None => InForce::Choice(dir.map_or(Consent::Unasked, Consent::read)),
        }
    }

    /// Whether the app should show the first-run notice: nobody has answered
    /// it, and nothing else has turned telemetry off.
    pub fn needs_notice(self) -> bool {
        matches!(self, InForce::Choice(consent) if consent.needs_notice())
    }
}

/// Keep the choice in this install's folder. Refused: why, in words for the
/// person (the choice in force is then what it was).
pub fn keep_here(on: bool) -> Result<(), String> {
    let dir = config_dir().ok_or("this computer names no folder for settings")?;
    Consent::write(&dir, on).map_err(|why| format!("{}: {why}", dir.display()))
}

/// This install's random id (32 hex digits): the one in `dir`, else a new one,
/// kept there. When `dir` can't be written, a new one for this run only: an id
/// that changes every run is better than none, and better than one made from
/// the machine.
pub fn install_id(dir: &Path) -> String {
    let file = dir.join("install-id");
    if let Ok(text) = std::fs::read_to_string(&file) {
        let id = text.trim();
        if id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return id.to_ascii_lowercase();
        }
    }
    let id = random_id();
    // A failed write is not an error to report: the id is just not kept.
    if std::fs::create_dir_all(dir).is_ok() {
        let _ = std::fs::write(&file, format!("{id}\n"));
    }
    id
}

/// 128 random bits as hex, from the OS-seeded hasher keys std makes for each
/// `RandomState` (no dependency, and nothing from the machine's identity).
fn random_id() -> String {
    let mut id = String::with_capacity(32);
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u8(0);
        id.push_str(&format!("{:016x}", hasher.finish()));
    }
    id
}

/// `text` without personal data: `home` (the home folder, if known) and any
/// user's folder (`/Users/x`, `/home/x`, `C:\Users\x`) become `~`; an e-mail
/// address becomes `<email>`; the value after `token=`, `key=`, `password=`,
/// `secret=`, `Bearer ` or `X-Ingest-Key:` becomes `<redacted>`.
pub fn scrub(text: &str, home: Option<&str>) -> String {
    let mut out = match home.filter(|home| home.len() > 1) {
        Some(home) => text.replace(home, "~"),
        None => text.to_string(),
    };
    // Doubled: a Windows path as `Debug` prints it.
    for prefix in [
        "/Users/",
        "/home/",
        "C:\\\\Users\\\\",
        "c:\\\\users\\\\",
        "C:\\Users\\",
        "c:\\users\\",
    ] {
        out = replace_user_dirs(&out, prefix);
    }
    out = redact_values(&out);
    redact_emails(&out)
}

/// A crash's words, for sending: [`scrub`]bed, and with no quoted text (a
/// song's name in an error's `Debug` is always in quotes) and no path, which
/// names a song, a disk or a person. A path to the code stays (`…/lib.rs:42`).
pub fn scrub_message(text: &str, home: Option<&str>) -> String {
    let unquoted = withhold_quoted(text);
    let lines: Vec<String> = unquoted.split('\n').map(withhold_paths).collect();
    scrub(&lines.join("\n"), home)
}

/// `"anything"` → `"…"`, over lines too; an unfinished one to the end.
fn withhold_quoted(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c != '"' {
            continue;
        }
        let mut held = false;
        loop {
            match chars.next() {
                Some('\\') => held = chars.next().is_some() || held,
                Some('"') | None => break,
                Some(_) => held = true,
            }
        }
        out.push_str(if held { "…\"" } else { "\"" });
    }
    out
}

/// A path → `<path>`. A path may have spaces in it, so it runs to the next
/// `": "` (what went wrong with it) or the end of the line; one to a source
/// file runs to the next space, and stays.
fn withhold_paths(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = path_start(rest) {
        out.push_str(&rest[..at]);
        let path = &rest[at..];
        let word = &path[..path.find(char::is_whitespace).unwrap_or(path.len())];
        if [".rs", ".c:", ".cpp:", ".h:", ".m:", ".mm:", ".S:"]
            .iter()
            .any(|code| word.contains(code))
        {
            out.push_str(word);
            rest = &path[word.len()..];
        } else {
            out.push_str("<path>");
            rest = &path[path.find(": ").unwrap_or(path.len())..];
        }
    }
    out.push_str(rest);
    out
}

/// Where the first path of `line` starts: `/x`, `~/x`, `C:\x` or `file://`
/// at the start of a word. (`a / b` and `and/or` are not paths.)
fn path_start(line: &str) -> Option<usize> {
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        let starts_word = before.is_whitespace() || matches!(before, '(' | '[' | '<' | '\'' | '`' | '=' | ':' | ',');
        before = c;
        if !starts_word {
            continue;
        }
        let rest = &line[at..];
        let rooted = rest
            .strip_prefix('/')
            .is_some_and(|after| after.starts_with(|c: char| !c.is_whitespace()));
        let drive = rest.starts_with(|c: char| c.is_ascii_alphabetic()) && rest[1..].starts_with(":\\");
        if rooted || drive || rest.starts_with("~/") || rest.starts_with("file://") {
            return Some(at);
        }
    }
    None
}

/// `<prefix><name>` → `~`, for every one (the name runs to the next separator).
fn replace_user_dirs(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        out.push_str(&rest[..at]);
        let after = &rest[at + prefix.len()..];
        let name = after.find(['/', '\\', ' ', '"', '\'', ':', ')', ',']).unwrap_or(after.len());
        out.push('~');
        rest = &after[name..];
    }
    out.push_str(rest);
    out
}

/// What follows these markers is a credential, to the next space, quote, `&` or `;`.
/// (`Authorization: Bearer x` is caught by `bearer `: a marker of its own for
/// the header would take the word "Bearer" as the value and leave `x`.)
const MARKERS: [&str; 8] = [
    "token=",
    "token:",
    "token\":",
    "key=",
    "password=",
    "secret=",
    "bearer ",
    "x-ingest-key:",
];

fn redact_values(text: &str) -> String {
    let lower = text.to_ascii_lowercase(); // ASCII only: the byte offsets match `text`
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let hit = MARKERS
            .iter()
            .filter_map(|marker| lower[at..].find(marker).map(|found| (found, marker.len())))
            .min();
        let Some((found, length)) = hit else { break };
        let value_start = at + found + length;
        out.push_str(&text[at..value_start]);
        let skip = text[value_start..].len() - text[value_start..].trim_start_matches([' ', '"']).len();
        let value = &text[value_start + skip..];
        let end = value.find([' ', '"', '\'', '&', ';', '\n', ',']).unwrap_or(value.len());
        out.push_str(&text[value_start..value_start + skip]);
        if end > 0 {
            out.push_str("<redacted>");
        }
        at = value_start + skip + end;
    }
    out.push_str(&text[at.min(text.len())..]);
    out
}

fn redact_emails(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let core = word.trim_matches(|c: char| matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';' | '.'));
        let looks_like_email = core
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.') && !domain.contains('@') && !domain.ends_with('.'));
        if looks_like_email {
            out.push_str(&word.replace(core, "<email>"));
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_whitespace() {
            flush(&mut word, &mut out);
            out.push(c);
        } else {
            word.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telemetry-privacy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn it_takes_personal_data_out_of_text() {
        let home = Some("/home/ada");
        assert_eq!(scrub("panicked at /home/ada/work/x.rs:3", home), "panicked at ~/work/x.rs:3");
        assert_eq!(
            scrub("at /Users/grace/.cargo/registry/src/y.rs:9", None),
            "at ~/.cargo/registry/src/y.rs:9",
            "any user's folder, home known or not"
        );
        assert_eq!(scrub(r"C:\Users\Linus\AppData\x.rs", None), r"~\AppData\x.rs");
        assert_eq!(
            scrub("/nix/store/abc-rust/lib.rs and /run/media/Development/x", None),
            "/nix/store/abc-rust/lib.rs and /run/media/Development/x",
            "no user, nothing changed"
        );
        assert_eq!(
            scrub("mail ada@example.com, or (grace@mail.example.org).", None),
            "mail <email>, or (<email>)."
        );
        assert_eq!(
            scrub("a @ b and user@localhost stay", None),
            "a @ b and user@localhost stay",
            "not addresses"
        );
        assert_eq!(scrub("GET /x?token=abc123&y=1 failed", None), "GET /x?token=<redacted>&y=1 failed");
        assert_eq!(
            scrub("Authorization: Bearer s3cr3t-value end", None),
            "Authorization: Bearer <redacted> end"
        );
        assert_eq!(scrub("X-Ingest-Key: abc123def", None), "X-Ingest-Key: <redacted>");
        assert_eq!(scrub("password=hunter2", None), "password=<redacted>");
        assert_eq!(scrub("key= ", None), "key= ", "nothing after the marker, nothing to hide");
        assert_eq!(scrub("", None), "");
        assert_eq!(scrub("/", Some("/")), "/", "a root 'home' is not replaced everywhere");
    }

    #[test]
    fn json_and_debugged_windows_paths_are_scrubbed_too() {
        assert_eq!(scrub(r#"{"token":"abc","n":1}"#, None), r#"{"token":"<redacted>","n":1}"#);
        assert_eq!(scrub(r#"open("C:\\Users\\Ada\\x.rs")"#, None), r#"open("~\\x.rs")"#);
    }

    #[test]
    fn a_crash_names_no_song_disk_or_person() {
        let home = Some("/home/ada");
        for (said, sent) in [
            (
                "called `Result::unwrap()` on an `Err` value: NoSuchSong { name: \"Amazing \\\"Grace\\\"\", at: 3 }",
                "called `Result::unwrap()` on an `Err` value: NoSuchSong { name: \"…\", at: 3 }",
            ),
            (
                "couldn't open /home/ada/My Songs/Amazing Grace.session: no such file",
                "couldn't open <path>: no such file",
            ),
            ("couldn't open /Volumes/Ada Disk/Amazing Grace.session", "couldn't open <path>"),
            ("read ~/Music/x.session", "read <path>"),
            (r"read D:\Songs\Amazing Grace.kf", "read <path>"),
            ("cut short: \"Amazing Gr", "cut short: \"…\""),
            ("a line \"Amazing\nGrace, how\" was", "a line \"…\" was"),
            ("index 3 / 4 is out, and/or \"\" is", "index 3 / 4 is out, and/or \"\" is"),
            (
                "at /home/ada/dev/studio/src/lib.rs:42 it stopped",
                "at ~/dev/studio/src/lib.rs:42 it stopped",
            ),
        ] {
            assert_eq!(scrub_message(said, home), sent);
        }
    }

    #[test]
    fn the_choice_is_kept_and_unasked_runs_the_notice() {
        let dir = scratch("consent");
        assert_eq!(Consent::read(&dir), Consent::Unasked, "no file yet");
        assert!(
            Consent::Unasked.needs_notice() && Consent::Unasked.allows_export(),
            "unasked: runs, and shows the notice"
        );
        Consent::write(&dir, false).unwrap();
        assert_eq!(Consent::read(&dir), Consent::Off);
        assert!(!Consent::Off.allows_export() && !Consent::Off.needs_notice());
        Consent::write(&dir, true).unwrap();
        assert_eq!(Consent::read(&dir), Consent::On);
        assert!(
            Consent::On.allows_export() && !Consent::On.needs_notice(),
            "saying yes answers the notice"
        );
        std::fs::write(dir.join("telemetry"), "garbage").unwrap();
        assert_eq!(Consent::read(&dir), Consent::Off, "one that doesn't read may have been a no");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_is_in_force_is_the_choice_unless_the_environment_turns_it_off() {
        let dir = scratch("in-force");
        let none = |_: &str| None;
        assert_eq!(InForce::from(none, Some(&dir)), InForce::Choice(Consent::Unasked));
        assert_eq!(
            InForce::from(none, None),
            InForce::Choice(Consent::Unasked),
            "no folder: never answered"
        );
        Consent::write(&dir, true).unwrap();
        for (name, value) in [
            ("OTEL_SDK_DISABLED", " TRUE "),
            ("DO_NOT_TRACK", "1"),
            ("DO_NOT_TRACK", "true"),
            ("FTS_TELEMETRY", "off"),
            ("FTS_TELEMETRY", "No"),
        ] {
            let var = |asked: &str| (asked == name).then(|| value.to_owned());
            assert_eq!(
                InForce::from(var, Some(&dir)),
                InForce::Environment(name),
                "{name}={value} over a yes"
            );
        }
        for (name, value) in [
            ("OTEL_SDK_DISABLED", "false"),
            ("DO_NOT_TRACK", "0"),
            ("FTS_TELEMETRY", "on"),
            ("FTS_TELEMETRY", ""),
        ] {
            let var = |asked: &str| (asked == name).then(|| value.to_owned());
            assert_eq!(
                InForce::from(var, Some(&dir)),
                InForce::Choice(Consent::On),
                "{name}={value} decides nothing"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_notice_is_for_someone_not_asked_and_an_answer_ends_it() {
        let dir = scratch("notice");
        let now = || InForce::from(|_| None, Some(&dir));
        assert!(now().needs_notice(), "a first run");
        for answer in [true, false] {
            Consent::write(&dir, answer).unwrap();
            assert!(!now().needs_notice(), "answered {answer}: not asked again");
        }
        assert!(!InForce::Environment("DO_NOT_TRACK").needs_notice(), "off already: nothing to ask");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_that_cant_be_written_is_an_error() {
        let dir = scratch("blocked");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file"), "in the way").unwrap();
        assert!(Consent::write(&dir.join("file"), false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_install_id_is_random_and_kept() {
        let dir = scratch("id");
        let first = install_id(&dir);
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(install_id(&dir), first, "kept across runs");
        assert_ne!(random_id(), random_id(), "a new one each time");
        std::fs::write(dir.join("install-id"), "not an id\n").unwrap();
        assert_ne!(install_id(&dir), "not an id", "a damaged file is replaced");
        // A folder that can't be made (a file is in the way): an id for this run, no panic.
        let blocked = dir.join("install-id").join("inside");
        assert_eq!(install_id(&blocked).len(), 32);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_config_folder_is_the_platforms_unless_told() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        };
        assert_eq!(
            config_dir_from(env(&[("FTS_CONFIG_DIR", "/x")]), "linux"),
            Some(PathBuf::from("/x"))
        );
        assert_eq!(
            config_dir_from(env(&[("HOME", "/h")]), "linux"),
            Some(PathBuf::from("/h/.config/fasttrackstudio"))
        );
        assert_eq!(
            config_dir_from(env(&[("XDG_CONFIG_HOME", "/c"), ("HOME", "/h")]), "linux"),
            Some(PathBuf::from("/c/fasttrackstudio"))
        );
        assert_eq!(
            config_dir_from(env(&[("HOME", "/Users/h")]), "macos"),
            Some(PathBuf::from("/Users/h/Library/Application Support/FastTrackStudio"))
        );
        assert_eq!(
            config_dir_from(env(&[("HOME", "/var/c")]), "ios"),
            Some(PathBuf::from("/var/c/Library/Application Support/FastTrackStudio"))
        );
        assert_eq!(
            config_dir_from(env(&[("APPDATA", r"C:\a")]), "windows"),
            Some(PathBuf::from(r"C:\a").join("FastTrackStudio"))
        );
        assert_eq!(config_dir_from(env(&[]), "linux"), None);
    }
}
