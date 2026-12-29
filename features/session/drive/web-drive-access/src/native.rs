//! Drive from an app with no page (a desktop or a phone build): what the
//! browser gives the rest of this crate, given here instead. The app says
//! once, before its first [`crate::WebDrive`], where its sign-in is kept
//! and how work is run on its window's thread ([`start`]); until it has,
//! Drive can't be reached.
//!
//! HTTP and timers run on `drive-client`'s own runtime, so they work under
//! any executor (a Blitz window has none of its own).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::OnceLock;
use std::time::Duration;

use drive_access::{ByteRange, DriveError, Subscription};

/// Work for the window's own thread.
pub type Work = Pin<Box<dyn Future<Output = ()>>>;

/// Where an app keeps its sign-in, as one text.
pub trait Safe: Send + Sync {
    /// None: nothing is kept, or it can't be read now.
    fn get(&self) -> Option<String>;
    /// Whether it is kept.
    fn put(&self, text: &str) -> bool;
    /// Whether nothing is kept any more.
    fn clear(&self) -> bool;
    /// This program's turn to renew what's kept, until dropped; none while
    /// another program that shares it has the turn.
    fn turn(&self) -> Option<Turn>;
}

/// A turn at a [`Safe`], over when dropped.
pub struct Turn(#[allow(dead_code, reason = "held, for what dropping it does")] Option<std::fs::File>);

impl Turn {
    /// Nobody else shares the safe.
    #[must_use]
    pub fn alone() -> Turn {
        Turn(None)
    }
}

/// A file only its owner reads (Drive's own agent and the account server's
/// client keep theirs so).
#[derive(Debug, Clone)]
pub struct FileSafe(pub PathBuf);

impl FileSafe {
    fn beside(&self, ending: &str) -> PathBuf {
        let mut path = self.0.clone().into_os_string();
        path.push(ending);
        path.into()
    }

    fn write(&self, text: &str) -> std::io::Result<()> {
        use std::io::Write as _;
        if let Some(folder) = self.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Whole or not at all, and never readable by others, not even for a moment.
        let new = self.beside(&format!(".{}.new", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&new, &self.0)
    }
}

impl Safe for FileSafe {
    fn get(&self) -> Option<String> {
        std::fs::read_to_string(&self.0).ok()
    }

    fn put(&self, text: &str) -> bool {
        self.write(text).is_ok()
    }

    fn clear(&self) -> bool {
        match std::fs::remove_file(&self.0) {
            Ok(()) => true,
            Err(why) => why.kind() == std::io::ErrorKind::NotFound,
        }
    }

    fn turn(&self) -> Option<Turn> {
        let lock = std::fs::File::create(self.beside(".lock")).ok();
        match lock.as_ref().map(std::fs::File::try_lock) {
            Some(Err(std::fs::TryLockError::WouldBlock)) => None,
            // A folder that takes no lock has no other program in it that would.
            _ => Some(Turn(lock)),
        }
    }
}

/// An iPhone's keychain: never in a backup's plain files, gone with
/// [`Safe::clear`]. It outlasts the app: deleting the app leaves it, which
/// is what [`fresh_install_forgets`] is for.
#[cfg(target_os = "ios")]
#[derive(Debug, Clone, Copy)]
pub struct Keychain {
    /// The app's own name for it.
    pub service: &'static str,
}

#[cfg(target_os = "ios")]
impl Keychain {
    const ACCOUNT: &str = "sign-in";
    /// `errSecItemNotFound`.
    const NOTHING_THERE: i32 = -25300;
}

#[cfg(target_os = "ios")]
impl Safe for Keychain {
    fn get(&self) -> Option<String> {
        let bytes = security_framework::passwords::get_generic_password(self.service, Self::ACCOUNT).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn put(&self, text: &str) -> bool {
        security_framework::passwords::set_generic_password(self.service, Self::ACCOUNT, text.as_bytes()).is_ok()
    }

    fn clear(&self) -> bool {
        match security_framework::passwords::delete_generic_password(self.service, Self::ACCOUNT) {
            Ok(()) => true,
            Err(why) => why.code() == Self::NOTHING_THERE,
        }
    }

    fn turn(&self) -> Option<Turn> {
        Some(Turn::alone())
    }
}

/// In the account's folder of an app that has run here.
const INSTALLED: &str = "installed";

/// Drops the sign-in an app deleted from this device left in `safe`, so
/// whoever installs it next isn't in the last person's account. Called at
/// each start, before anything is written in `folder`, the account's own
/// and deleted with the app: with no folder this is a fresh install. A
/// folder with no marker is from a version that wrote none, and its person
/// stays signed in.
///
/// # Errors
///
/// `safe` may still hold someone else's sign-in: it isn't to be used, and
/// the next start tries again.
pub fn fresh_install_forgets(safe: &dyn Safe, folder: &Path) -> Result<(), String> {
    let marker = folder.join(INSTALLED);
    // One that can't be looked at (a phone still locked) isn't known to be fresh.
    let missing = |path: &Path| matches!(path.try_exists(), Ok(false));
    if !missing(&marker) {
        return Ok(());
    }
    if missing(folder) && !safe.clear() {
        return Err("the sign-in an earlier install left couldn't be dropped".to_owned());
    }
    // Not written: the next start does the same again.
    let _ = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&marker, b""));
    Ok(())
}

/// What the app gives.
pub struct Native {
    pub safe: Box<dyn Safe>,
    /// Runs work on the window's thread, for as long as it takes.
    pub spawn: fn(Work),
    /// The folder Drive's client keeps its copies of an org's documents in;
    /// none: where it keeps every app's.
    pub copies: Option<PathBuf>,
}

// layout:allow(static) what a browser has of its own, once for the app: its storage and its executor
static NATIVE: OnceLock<Native> = OnceLock::new();

/// The app says how it keeps its sign-in and runs its work. Once: later
/// calls change nothing.
pub fn start(native: Native) {
    if let Some(copies) = &native.copies {
        drive_client::set_data_dir(copies.clone());
    }
    let _ = NATIVE.set(native);
}

pub(crate) fn safe() -> Option<&'static dyn Safe> {
    NATIVE.get().map(|native| &*native.safe)
}

/// Whether the app has said ([`start`]).
pub(crate) fn started() -> bool {
    NATIVE.get().is_some()
}

pub(crate) fn spawn(work: impl Future<Output = ()> + 'static) {
    if let Some(native) = NATIVE.get() {
        (native.spawn)(Box::pin(work));
    }
}

/// An app has no address of its own: it is given Drive's whole one.
pub(crate) fn origin() -> String {
    String::new()
}

/// Now, ms since the epoch.
pub(crate) fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// How long Drive has to start answering a read, to take an upload, and to
/// finish sending what it answered: a browser's page gives it the same.
const ANSWER: Duration = Duration::from_secs(30);
const UPLOAD: Duration = Duration::from_secs(300);
const BODY: Duration = Duration::from_secs(180);

fn client() -> Result<reqwest::Client, String> {
    // layout:allow(static) one HTTP client for the app: its connections are kept open between requests
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(|why| why.to_string())
        })
        .clone()
}

/// A request's status and body.
struct Answer {
    status: u16,
    body: Vec<u8>,
}

/// `request` made on the client's runtime; `Err`: nothing answered, in words
/// without the address (a share link's token is in it).
async fn ask(request: impl FnOnce(reqwest::Client) -> reqwest::RequestBuilder + Send + 'static, first: Duration) -> Result<Answer, String> {
    let asked = drive_client::on_runtime(async move {
        let said = |why: reqwest::Error| match why.is_connect() {
            true => "no connection".to_owned(),
            false => why.without_url().to_string(),
        };
        let slow = |wait: Duration| format!("no answer in {} s", wait.as_secs());
        let response = tokio::time::timeout(first, request(client()?).send())
            .await
            .map_err(|_| slow(first))?
            .map_err(said)?;
        let status = response.status().as_u16();
        let body = tokio::time::timeout(BODY, response.bytes())
            .await
            .map_err(|_| slow(BODY))?
            .map_err(said)?;
        Ok(Answer {
            status,
            body: body.to_vec(),
        })
    });
    asked.await.unwrap_or_else(|| Err("the request stopped".to_owned()))
}

/// `method` `url` (a `range` of it, a `body`), its body's bytes, or the refusal.
pub(crate) async fn fetch(
    method: &str,
    url: String,
    body: Option<(Vec<u8>, &'static str)>,
    range: Option<ByteRange>,
    bearer: Option<String>,
    what: String,
) -> Result<Vec<u8>, DriveError> {
    if !started() {
        return Err(DriveError::Unreachable {
            why: "this app hasn't said how it reaches Drive".into(),
        });
    }
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|why| DriveError::Unexpected { why: why.to_string() })?;
    let first = if body.is_some() { UPLOAD } else { ANSWER };
    let request = move |client: reqwest::Client| {
        let mut request = client.request(method, url);
        if let Some(range) = range {
            request = request.header("Range", format!("bytes={}-{}", range.start, range.end - 1));
        }
        if let Some((bytes, kind)) = body {
            request = request.header("Content-Type", kind).body(bytes);
        }
        match bearer {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    };
    let answer = ask(request, first).await.map_err(|why| DriveError::Unreachable { why })?;
    match answer.status {
        200..=299 => Ok(answer.body),
        // Asked past the end: nothing there.
        416 => Ok(Vec::new()),
        status => Err(crate::refused(status, &what)),
    }
}

/// POST a form to `url`: its status and JSON (null when it isn't any); none:
/// nothing answered.
pub(crate) async fn post_form(url: String, body: String) -> Option<(u16, serde_json::Value)> {
    post(url, "application/x-www-form-urlencoded", None, body).await
}

/// The same with JSON, for whoever `token` is about.
pub(crate) async fn post_json(url: String, token: Option<String>, body: String) -> Option<(u16, serde_json::Value)> {
    post(url, "application/json", token, body).await
}

async fn post(url: String, kind: &'static str, token: Option<String>, body: String) -> Option<(u16, serde_json::Value)> {
    let request = move |client: reqwest::Client| {
        let request = client.post(url).header("Content-Type", kind).body(body);
        match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    };
    let answer = ask(request, ANSWER).await.ok()?;
    Some((
        answer.status,
        serde_json::from_slice(&answer.body).unwrap_or(serde_json::Value::Null),
    ))
}

/// `ask` now and every `ms` after, each answer to `told`, until dropped.
pub(crate) fn every<T: 'static, F: Future<Output = T> + 'static>(
    ms: u32,
    ask: impl Fn() -> F + 'static,
    mut told: impl FnMut(T) + 'static,
) -> Subscription {
    let stopped = std::rc::Rc::new(std::cell::Cell::new(false));
    let running = stopped.clone();
    spawn(async move {
        while !running.get() {
            let answer = ask().await;
            if running.get() {
                break;
            }
            told(answer);
            drive_client::sleep(ms).await;
        }
    });
    Subscription::new(move || stopped.set(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone: its keychain, and the app's folder, which goes with the app.
    fn phone(signed_in: bool) -> (tempfile::TempDir, FileSafe, PathBuf) {
        let phone = tempfile::tempdir().unwrap();
        let keychain = FileSafe(phone.path().join("keychain"));
        if signed_in {
            assert!(keychain.put("ann"));
        }
        let folder = phone.path().join("app/keyflow-account");
        (phone, keychain, folder)
    }

    #[test]
    fn an_app_deleted_and_installed_again_starts_signed_out_and_then_stays_signed_in() {
        let (phone, keychain, folder) = phone(true);
        assert_eq!(fresh_install_forgets(&keychain, &folder), Ok(()));
        assert_eq!(keychain.get(), None);

        // Someone signs in, and opens it again.
        assert!(keychain.put("ben"));
        assert_eq!(fresh_install_forgets(&keychain, &folder), Ok(()));
        assert_eq!(keychain.get().as_deref(), Some("ben"));

        // Deleted: the app's files go, the keychain's item doesn't.
        std::fs::remove_dir_all(phone.path().join("app")).unwrap();
        assert_eq!(fresh_install_forgets(&keychain, &folder), Ok(()));
        assert_eq!(keychain.get(), None);
    }

    #[test]
    fn an_update_of_an_app_that_wrote_no_marker_stays_signed_in() {
        let (_phone, keychain, folder) = phone(true);
        std::fs::create_dir_all(folder.join("kept")).unwrap();
        for _ in 0..2 {
            assert_eq!(fresh_install_forgets(&keychain, &folder), Ok(()));
            assert_eq!(keychain.get().as_deref(), Some("ann"));
            assert!(folder.join(INSTALLED).exists());
        }
    }

    #[test]
    fn a_sign_in_that_cant_be_dropped_is_not_used_and_is_dropped_at_the_next_start() {
        /// A keychain that deletes nothing now.
        struct Stuck(FileSafe);
        impl Safe for Stuck {
            fn get(&self) -> Option<String> {
                self.0.get()
            }
            fn put(&self, text: &str) -> bool {
                self.0.put(text)
            }
            fn clear(&self) -> bool {
                false
            }
            fn turn(&self) -> Option<Turn> {
                self.0.turn()
            }
        }
        let (_phone, keychain, folder) = phone(true);
        assert!(fresh_install_forgets(&Stuck(keychain.clone()), &folder).is_err());
        assert!(!folder.exists());
        assert_eq!(fresh_install_forgets(&keychain, &folder), Ok(()));
        assert_eq!(keychain.get(), None);
    }
}
