//! Signing in from the page: fts-auth's OIDC authorization code with PKCE
//! (S256), Drive's `drive` client, ported from Drive's own web app
//! (`drive-dioxus` `auth`). The tokens are kept under the same
//! `localStorage` key and `drive_token` cookie Drive's app uses, so one
//! sign-in on an origin serves every app it serves.
//!
//! [`begin`] goes to the issuer; it comes back to the callback page, where
//! [`finish`] trades the code for tokens and goes back where it began.
//! [`fresh_token`] is the access token, refreshed before it runs out.

use drive_access::SignIn;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[cfg(target_arch = "wasm32")]
const TOKENS: &str = "drive:auth";
#[cfg(target_arch = "wasm32")]
const PENDING: &str = "drive:auth-pending";
/// The login [`begin_once`] went for: apart, for the page's own may be
/// under way in another tab.
#[cfg(target_arch = "wasm32")]
const PENDING_ONCE: &str = "device:auth-pending";
const SCOPE: &str = "openid email profile offline_access";
/// Of a login used at once: nothing to renew it by.
#[cfg(target_arch = "wasm32")]
const SCOPE_ONCE: &str = "openid email profile";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Tokens {
    issuer: String,
    client_id: String,
    access_token: String,
    refresh_token: Option<String>,
    /// When the access token runs out (ms since the epoch).
    expires_at: f64,
    /// Which sign-in these are from: another one may be another person's.
    /// (None in those Drive's own app kept.)
    #[serde(default)]
    sign_in: String,
}

/// An access token, and which sign-in it is from.
#[derive(Clone, Debug, PartialEq)]
pub struct Fresh {
    pub token: String,
    pub sign_in: String,
}

impl Tokens {
    fn fresh(&self) -> Fresh {
        Fresh {
            token: self.access_token.clone(),
            sign_in: self.sign_in(),
        }
    }

    /// Which sign-in these are from: the person's own id where the token says
    /// it, the same however often they sign in.
    fn sign_in(&self) -> String {
        subject(&self.access_token).unwrap_or_else(|| self.sign_in.clone())
    }
}

/// Whom `token` (a JWT) is about, if it says.
fn subject(token: &str) -> Option<String> {
    claim(token, "sub")
}

/// What `token` (a JWT) says as `name`.
fn claim(token: &str, name: &str) -> Option<String> {
    let claims: serde_json::Value = serde_json::from_slice(&from_base64_url(token.split('.').nth(1)?)?).ok()?;
    claims.get(name)?.as_str().map(str::to_owned)
}

/// [`base64_url`]'s text as the bytes it is of.
fn from_base64_url(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        held = (held << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((held >> bits) & 0xff).ok()?);
            held &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// What a refresh leaves of the page's sign-in.
#[derive(Debug, PartialEq)]
enum After {
    /// These, kept from now on.
    Renewed(Tokens),
    /// What is kept already, as it is.
    AsKept(Tokens),
    /// The issuer ended this sign-in: forgotten.
    Ended,
    /// No token now; what is kept, if anything, stays for the next try.
    None,
}

/// The issuer's `answer` (its status and JSON; none: it wasn't reached) to a
/// refresh of `sent`, where `kept` are the page's tokens by now: another tab
/// may have renewed them, signed out, or signed somebody else in, and that stands.
fn after_refresh(sent: &Tokens, kept: Option<Tokens>, answer: Option<(u16, serde_json::Value)>, now: f64) -> After {
    let Some(kept) = kept else { return After::None };
    if kept != *sent {
        return if kept.expires_at > now { After::AsKept(kept) } else { After::None };
    }
    match answer {
        Some((200, answer)) => {
            let refresh = sent.refresh_token.as_deref();
            match tokens_from(&sent.issuer, &sent.client_id, &answer, refresh, now) {
                Some(new) => After::Renewed(Tokens {
                    sign_in: sent.sign_in.clone(),
                    ..new
                }),
                None => After::None,
            }
        }
        Some((400 | 401, answer)) if answer["error"].as_str() == Some("invalid_grant") => After::Ended,
        _ if sent.expires_at > now => After::AsKept(kept),
        _ => After::None,
    }
}

#[cfg(target_arch = "wasm32")]
#[derive(Serialize, Deserialize)]
struct Pending {
    state: String,
    verifier: String,
    return_to: String,
    issuer: String,
    client_id: String,
}

/// One sign-in's secrets: the PKCE verifier and the `state` the issuer hands back.
#[derive(Clone, Debug, PartialEq)]
struct Attempt {
    verifier: String,
    state: String,
}

impl Attempt {
    /// From two draws of 32 random bytes, hex; none without randomness.
    fn new(mut random: impl FnMut() -> Option<String>) -> Option<Attempt> {
        let (verifier, state) = (random()?, random()?);
        (verifier.len() >= 43 && state.len() >= 16).then_some(Attempt { verifier, state })
    }

    /// The S256 challenge (RFC 7636 §4.2).
    fn challenge(&self) -> String {
        base64_url(&Sha256::digest(self.verifier.as_bytes()))
    }
}

/// `text` percent-encoded for a query or form value.
fn enc(text: &str) -> String {
    super::encode(text)
}

/// Whether the issuer's page asks who it is of someone signed in there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Login {
    /// It goes straight back: they're known.
    #[default]
    Kept,
    /// They log in again. What an account takes a new device by
    /// (`account-devices`): a sign-in alone may be an old one, or copied.
    Afresh,
}

/// The issuer's page that signs in and comes back to `redirect_uri`.
fn authorize_url(issuer: &SignIn, redirect_uri: &str, attempt: &Attempt, login: Login, scope: &str) -> String {
    let prompt = match login {
        Login::Kept => "",
        Login::Afresh => "&prompt=login",
    };
    format!(
        "{}/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}{prompt}",
        issuer.issuer.trim_end_matches('/'),
        enc(&issuer.client_id),
        enc(redirect_uri),
        enc(scope),
        enc(&attempt.challenge()),
        enc(&attempt.state)
    )
}

/// A query's value for `name`, decoded.
fn query_param(search: &str, name: &str) -> Option<String> {
    search.trim_start_matches('?').split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then(|| decode(value))
    })
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' if at + 2 < bytes.len() => match u8::from_str_radix(text.get(at + 1..at + 3).unwrap_or(""), 16) {
                Ok(byte) => {
                    out.push(byte);
                    at += 3;
                }
                Err(_) => {
                    out.push(b'%');
                    at += 1;
                }
            },
            b'+' => {
                out.push(b' ');
                at += 1;
            }
            other => {
                out.push(other);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The code in the issuer's answer (`search`), checked against the
/// `state` this browser sent (`None`: it started none). The state first,
/// so an answer that isn't this sign-in's, even a refusal, never ends it.
fn parse_callback(search: &str, expected_state: Option<&str>) -> Result<String, String> {
    let expected = expected_state.ok_or("this browser didn't start that sign-in")?;
    if query_param(search, "state").as_deref() != Some(expected) {
        return Err("the sign-in doesn't match the one this browser started".into());
    }
    match query_param(search, "error") {
        Some(error) if error == "access_denied" => return Err("the sign-in was declined".into()),
        Some(error) => return Err(format!("the sign-in wasn't completed ({error})")),
        None => {}
    }
    query_param(search, "code")
        .filter(|code| !code.is_empty())
        .ok_or_else(|| "the issuer sent no code".into())
}

/// The form that trades `code`, sent back to `redirect_uri`, for tokens.
fn code_body(code: &str, redirect_uri: &str, client_id: &str, verifier: &str) -> String {
    format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
        enc(code),
        enc(redirect_uri),
        enc(client_id),
        enc(verifier)
    )
}

/// Why the issuer gave no tokens, in its words.
fn refusal(status: u16, answer: &serde_json::Value) -> String {
    let said = answer["error_description"].as_str().or(answer["error"].as_str()).unwrap_or("");
    format!("the issuer refused ({status}): {said}")
}

/// The tokens in the issuer's answer, `now` ms since the epoch.
fn tokens_from(issuer: &str, client_id: &str, answer: &serde_json::Value, old_refresh: Option<&str>, now: f64) -> Option<Tokens> {
    Some(Tokens {
        issuer: issuer.to_owned(),
        client_id: client_id.to_owned(),
        access_token: answer["access_token"].as_str()?.to_owned(),
        // A refresh that doesn't rotate keeps the old refresh token.
        refresh_token: answer["refresh_token"].as_str().or(old_refresh).map(str::to_owned),
        expires_at: now + answer["expires_in"].as_f64().unwrap_or(3600.0) * 1000.0,
        sign_in: String::new(),
    })
}

fn base64_url(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..=chunk.len() {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
pub use page::{Once, begin_once, finish_once, go_back};
pub use page::{begin, begin_with, finish, fresh, has_signed_in, is_callback, sign_out, signed_in};

/// The address the kept sign-in is of, if its token says it.
pub async fn email() -> Option<String> {
    claim(&fresh_token(0.0).await?, "email")
}

/// The name of the person whose the kept sign-in is, if its token says it.
pub async fn name() -> Option<String> {
    claim(&fresh_token(0.0).await?, "name")
}

/// Ask the account server `issuer` for `path` with `body`, as JSON, for
/// whoever `token` is about: its status and JSON; none: it wasn't reached.
pub async fn ask_server(issuer: &str, path: &str, token: Option<String>, body: &serde_json::Value) -> Option<(u16, serde_json::Value)> {
    let url = format!("{}{path}", issuer.trim_end_matches('/'));
    page::post_json(url, token, body.to_string()).await
}

/// The access token, refreshed when within `margin_ms` of running out;
/// none when signed out (or the refresh was refused: then signed out).
pub async fn fresh_token(margin_ms: f64) -> Option<String> {
    Some(fresh(margin_ms).await?.token)
}

#[cfg(target_arch = "wasm32")]
mod page {
    //! The page's storage, location, cookie, randomness and `fetch`.

    use std::cell::RefCell;
    use std::rc::Rc;

    use drive_access::SignIn;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast as _, JsValue};
    use wasm_bindgen_futures::JsFuture;

    use super::{After, Attempt, Fresh, Login, PENDING, PENDING_ONCE, Pending, TOKENS, Tokens};

    fn window() -> Option<web_sys::Window> {
        web_sys::window()
    }

    fn now() -> f64 {
        js_sys::Date::now()
    }

    fn storage() -> Option<web_sys::Storage> {
        window()?.local_storage().ok()?
    }

    fn get(key: &str) -> Option<String> {
        storage()?.get_item(key).ok()?
    }

    fn set(key: &str, value: &str) {
        if let Some(storage) = storage() {
            let _ = storage.set_item(key, value);
        }
    }

    fn remove(key: &str) {
        if let Some(storage) = storage() {
            let _ = storage.remove_item(key);
        }
    }

    fn origin() -> String {
        window().and_then(|window| window.location().origin().ok()).unwrap_or_default()
    }

    fn random() -> Option<String> {
        let mut bytes = [0_u8; 32];
        window()?.crypto().ok()?.get_random_values_with_u8_array(&mut bytes).ok()?;
        Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    fn load() -> Option<Tokens> {
        serde_json::from_str(&get(TOKENS)?).ok()
    }

    fn save(tokens: &Tokens) {
        if let Ok(json) = serde_json::to_string(tokens) {
            set(TOKENS, &json);
        }
        set_cookie(&tokens.access_token, ((tokens.expires_at - now()) / 1000.0).max(0.0) as u64);
    }

    /// The token as a same-site cookie too, so plain links (an `<audio>`,
    /// a download) carry it; `max_age` 0 removes it.
    fn set_cookie(token: &str, max_age: u64) {
        let secure = if origin().starts_with("https:") { "; Secure" } else { "" };
        let cookie = format!(
            "drive_token={}; Path=/; Max-Age={max_age}; SameSite=Strict{secure}",
            super::enc(token)
        );
        if let Some(document) = window()
            .and_then(|window| window.document())
            .and_then(|document| document.dyn_into::<web_sys::HtmlDocument>().ok())
        {
            let _ = document.set_cookie(&cookie);
        }
    }

    /// Whether this page is the issuer coming back to `callback` (a path).
    pub fn is_callback(callback: &str) -> bool {
        window()
            .and_then(|window| window.location().pathname().ok())
            .is_some_and(|path| path == callback)
    }

    /// Go to the issuer to sign in, back to `callback` (a path on this origin);
    /// `home` (a path) is where to return if this page's own address can't be read.
    pub fn begin(issuer: &SignIn, callback: &str, home: &str) {
        begin_with(issuer, callback, home, Login::Kept);
    }

    /// [`begin`], and the person logs in there as `login` says.
    pub fn begin_with(issuer: &SignIn, callback: &str, home: &str, login: Login) {
        go(issuer, callback, home, login, super::SCOPE, PENDING);
    }

    /// Go to the issuer for one login made now, back to `callback`, where
    /// [`finish_once`] has it. The page's own sign-in stays what it was.
    pub fn begin_once(issuer: &SignIn, callback: &str, home: &str) {
        go(issuer, callback, home, Login::Afresh, super::SCOPE_ONCE, PENDING_ONCE);
    }

    fn go(issuer: &SignIn, callback: &str, home: &str, login: Login, scope: &str, kept_as: &str) {
        let Some(attempt) = Attempt::new(random) else { return };
        let Some(window) = window() else { return };
        let return_to = window
            .location()
            .href()
            .ok()
            .filter(|href| !href.is_empty())
            .unwrap_or_else(|| home.to_owned());
        let url = super::authorize_url(issuer, &format!("{}{callback}", origin()), &attempt, login, scope);
        let pending = Pending {
            state: attempt.state,
            verifier: attempt.verifier,
            return_to,
            issuer: issuer.issuer.clone(),
            client_id: issuer.client_id.clone(),
        };
        if let Ok(json) = serde_json::to_string(&pending) {
            set(kept_as, &json);
        }
        let _ = window.location().assign(&url);
    }

    /// Forget the tokens (signing out of every app on this origin).
    pub fn sign_out() {
        remove(TOKENS);
        set_cookie("", 0);
    }

    /// POST a form to the issuer's token endpoint: its status and JSON.
    async fn token_request(issuer: &str, body: &str) -> Option<(u16, serde_json::Value)> {
        let url = format!("{}/oauth2/token", issuer.trim_end_matches('/'));
        post(&url, "application/x-www-form-urlencoded", None, body).await
    }

    /// POST JSON to `url`: its status and JSON (null when it isn't any).
    pub(super) async fn post_json(url: String, token: Option<String>, body: String) -> Option<(u16, serde_json::Value)> {
        post(&url, "application/json", token, &body).await
    }

    async fn post(url: &str, kind: &str, token: Option<String>, body: &str) -> Option<(u16, serde_json::Value)> {
        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_body(&wasm_bindgen::JsValue::from_str(body));
        let request = web_sys::Request::new_with_str_and_init(url, &init).ok()?;
        request.headers().set("Content-Type", kind).ok()?;
        if let Some(token) = token {
            request.headers().set("Authorization", &format!("Bearer {token}")).ok()?;
        }
        let response: web_sys::Response = JsFuture::from(window()?.fetch_with_request(&request)).await.ok()?.dyn_into().ok()?;
        let text = JsFuture::from(response.text().ok()?).await.ok()?.as_string()?;
        Some((response.status(), serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)))
    }

    /// On the callback page (`callback`, its path): trade the code for
    /// tokens and go back where the sign-in began (`home`, the app's own home
    /// route, when that was the callback itself: never the site's `/`, which
    /// on a domain of its own is its landing page). `Err`: why not.
    ///
    /// # Errors
    ///
    /// Declined, not this browser's sign-in, or the issuer refused.
    pub async fn finish(callback: &str, home: &str) -> Result<(), String> {
        let pending = pending(PENDING);
        let code = super::parse_callback(&search(), pending.as_ref().map(|pending| pending.state.as_str()))?;
        let pending = pending.ok_or("this browser didn't start that sign-in")?;
        let mut tokens = trade(&pending, &code, callback).await?;
        tokens.sign_in = random().unwrap_or_default();
        save(&tokens);
        remove(PENDING);
        go_back(&pending.back(callback, home));
        Ok(())
    }

    /// A login made for one thing: kept nowhere.
    pub struct Once {
        pub token: String,
        /// The account's address, if the login says it.
        pub email: Option<String>,
        /// The person's name, if the login says it.
        pub name: Option<String>,
    }

    /// On the callback page: the login [`begin_once`] went for, or why
    /// there's none, and the address it began at. None: the issuer came
    /// back with something else.
    pub async fn finish_once(callback: &str, home: &str) -> Option<(Result<Once, String>, String)> {
        let search = search();
        let pending = pending(PENDING_ONCE)?;
        if super::query_param(&search, "state").as_deref() != Some(pending.state.as_str()) {
            return None;
        }
        remove(PENDING_ONCE);
        let login = match super::parse_callback(&search, Some(&pending.state)) {
            Ok(code) => trade(&pending, &code, callback).await.map(|tokens| Once {
                email: super::claim(&tokens.access_token, "email"),
                name: super::claim(&tokens.access_token, "name"),
                token: tokens.access_token,
            }),
            Err(why) => Err(why),
        };
        Some((login, pending.back(callback, home)))
    }

    /// The page at `to` in this one's place, which isn't gone back to.
    pub fn go_back(to: &str) {
        if let Some(window) = window() {
            let _ = window.location().replace(to);
        }
    }

    fn search() -> String {
        window().and_then(|window| window.location().search().ok()).unwrap_or_default()
    }

    fn pending(kept_as: &str) -> Option<Pending> {
        serde_json::from_str(&get(kept_as)?).ok()
    }

    impl Pending {
        /// Where it began; `home` when that was the callback page itself.
        fn back(self, callback: &str, home: &str) -> String {
            if self.return_to.contains(callback) {
                home.to_owned()
            } else {
                self.return_to
            }
        }
    }

    /// The tokens the issuer gives for `code`.
    async fn trade(pending: &Pending, code: &str, callback: &str) -> Result<Tokens, String> {
        let body = super::code_body(code, &format!("{}{callback}", origin()), &pending.client_id, &pending.verifier);
        let (status, answer) = token_request(&pending.issuer, &body).await.ok_or("the issuer can't be reached")?;
        if status != 200 {
            return Err(super::refusal(status, &answer));
        }
        super::tokens_from(&pending.issuer, &pending.client_id, &answer, None, now())
            .ok_or_else(|| "the issuer sent no access token".into())
    }

    /// Whether a sign-in is kept here: one that may only need renewing. None
    /// once signed out.
    pub fn has_signed_in() -> bool {
        get(TOKENS).is_some()
    }

    /// Which sign-in is kept here; none once signed out.
    pub fn signed_in() -> Option<String> {
        has_signed_in().then(|| load().map(|tokens| tokens.sign_in()).unwrap_or_default())
    }

    /// [`super::fresh_token`], with the sign-in it is from.
    pub async fn fresh(margin_ms: f64) -> Option<Fresh> {
        let in_date = |tokens: &Tokens| tokens.expires_at - now() > margin_ms;
        let tokens = load()?;
        if in_date(&tokens) {
            return Some(tokens.fresh());
        }
        // One refresh at a time, in this page and every other tab: a refresh
        // token is good once, and a second use of it ends the sign-in.
        let _turn = Turn::wait().await;
        let tokens = load()?;
        if in_date(&tokens) {
            return Some(tokens.fresh());
        }
        let Some(refresh) = &tokens.refresh_token else {
            return (tokens.expires_at > now()).then(|| tokens.fresh());
        };
        let body = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            super::enc(refresh),
            super::enc(&tokens.client_id)
        );
        let answer = token_request(&tokens.issuer, &body).await;
        match super::after_refresh(&tokens, load(), answer, now()) {
            After::Renewed(new) => {
                save(&new);
                Some(new.fresh())
            }
            After::AsKept(kept) => Some(kept.fresh()),
            After::Ended => {
                sign_out();
                None
            }
            After::None => None,
        }
    }

    /// This page's turn to refresh, over when dropped. A Web Lock (typed by
    /// web-sys only behind a flag, so asked by name).
    struct Turn(Option<js_sys::Function>);

    /// How long another tab's refresh is waited for, ms: a tab put to sleep in
    /// the middle of one would hold the rest for good.
    const TURN_MS: f64 = 10_000.0;

    impl Turn {
        async fn wait() -> Turn {
            let of = |object: &JsValue, name: &str| js_sys::Reflect::get(object, &name.into()).ok();
            let call = |object: &JsValue, name: &str| of(object, name)?.dyn_into::<js_sys::Function>().ok();
            let locks = window()
                .and_then(|window| of(&of(&window, "navigator")?, "locks"))
                .filter(JsValue::is_object);
            let Some((request, locks)) = locks.and_then(|locks| Some((call(&locks, "request")?, locks))) else {
                return Turn(None);
            };
            let options = js_sys::Object::new();
            let signal =
                of(&js_sys::global(), "AbortSignal").and_then(|signals| call(&signals, "timeout")?.call1(&signals, &TURN_MS.into()).ok());
            if let Some(signal) = signal {
                let _ = js_sys::Reflect::set(&options, &"signal".into(), &signal);
            }
            // Held until this is called.
            let let_go: Rc<RefCell<Option<js_sys::Function>>> = Rc::default();
            let answer = js_sys::Promise::new(&mut |tell, _| {
                let (let_go, told) = (let_go.clone(), tell.clone());
                let held = Closure::once_into_js(move |_: JsValue| -> JsValue {
                    let until = js_sys::Promise::new(&mut |done, _| *let_go.borrow_mut() = Some(done));
                    let _ = told.call0(&JsValue::NULL);
                    until.into()
                });
                let asked = request
                    .call3(&locks, &"drive:auth-refresh".into(), &options, &held)
                    .and_then(|asked| asked.dyn_into::<js_sys::Promise>());
                wasm_bindgen_futures::spawn_local(async move {
                    // Settled only once let go, or when the wait was given up.
                    if let Ok(asked) = asked {
                        let _ = JsFuture::from(asked).await;
                    }
                    let _ = tell.call0(&JsValue::NULL);
                });
            });
            let _ = JsFuture::from(answer).await;
            let let_go = let_go.borrow_mut().take();
            Turn(let_go)
        }
    }

    impl Drop for Turn {
        fn drop(&mut self) {
            if let Some(let_go) = self.0.take() {
                let _ = let_go.call0(&JsValue::NULL);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "native_sign_in.rs"]
mod page;
#[cfg(not(target_arch = "wasm32"))]
pub use page::{by_browser, by_browser_with, by_sheet, by_sheet_with};

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt() -> Attempt {
        let mut draws = ["a".repeat(64), "b".repeat(64)].into_iter();
        Attempt::new(|| draws.next()).unwrap()
    }

    #[test]
    fn the_issuer_is_asked_for_a_code_with_a_s256_challenge() {
        let issuer = SignIn {
            issuer: "https://auth.fasttrackstudio.app/".into(),
            client_id: "drive".into(),
        };
        let url = authorize_url(
            &issuer,
            "https://next.fasttrackstudio.app/studio/auth/callback",
            &attempt(),
            Login::Kept,
            SCOPE,
        );
        assert!(url.starts_with("https://auth.fasttrackstudio.app/oauth2/authorize?response_type=code&client_id=drive&redirect_uri=https%3A%2F%2Fnext.fasttrackstudio.app%2Fstudio%2Fauth%2Fcallback"));
        assert!(url.contains("code_challenge_method=S256") && url.contains(&format!("state={}", "b".repeat(64))));
        assert!(Attempt::new(|| None).is_none(), "no randomness, no sign-in");
    }

    #[test]
    fn a_token_says_whose_it_is() {
        let token = |claims: &str| format!("e30.{}.sig", base64_url(claims.as_bytes()));
        assert_eq!(subject(&token(r#"{"sub":"ann-1","name":"Ann"}"#)).as_deref(), Some("ann-1"));
        assert_eq!(subject("not a jwt"), None);
        for bytes in [&b""[..], b"a", b"ab", b"abc", &[0xfb, 0xff, 0]] {
            assert_eq!(from_base64_url(&base64_url(bytes)).as_deref(), Some(bytes));
        }
    }

    #[test]
    fn pkce_challenge_is_sha256_base64url() {
        // RFC 7636 appendix B.
        let attempt = Attempt {
            verifier: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into(),
            state: String::new(),
        };
        assert_eq!(attempt.challenge(), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(
            (base64_url(b"f"), base64_url(b"foob"), base64_url(&[0xfb, 0xff])),
            ("Zg".into(), "Zm9vYg".into(), "-_8".into())
        );
    }

    #[test]
    fn a_callback_gives_its_code_only_for_this_browsers_state() {
        assert_eq!(parse_callback("?code=abc&state=mine", Some("mine")), Ok("abc".into()));
        assert!(parse_callback("?code=abc&state=other", Some("mine")).is_err());
        assert!(
            parse_callback("?error=access_denied&state=other", Some("mine"))
                .unwrap_err()
                .contains("match"),
            "someone else's refusal doesn't end this one"
        );
        assert!(
            parse_callback("?error=access_denied&state=mine", Some("mine"))
                .unwrap_err()
                .contains("declined")
        );
        assert!(parse_callback("?code=abc", None).is_err());
        assert_eq!(query_param("?a=x%2Fy+z", "a").as_deref(), Some("x/y z"));
    }

    #[test]
    fn a_refresh_never_undoes_what_another_tab_did_meanwhile() {
        let tokens = |access: &str, refresh: &str, expires_at| Tokens {
            issuer: "i".into(),
            client_id: "drive".into(),
            access_token: access.into(),
            refresh_token: Some(refresh.into()),
            expires_at,
            sign_in: "ann".into(),
        };
        let (sent, now) = (tokens("old", "r1", 500.0), 1000.0);
        let refused = || Some((400, serde_json::json!({ "error": "invalid_grant" })));
        let renewed = || {
            Some((
                200,
                serde_json::json!({ "access_token": "new", "refresh_token": "r2", "expires_in": 60 }),
            ))
        };
        let new = tokens("new", "r2", 61_000.0);
        assert_eq!(
            after_refresh(&sent, Some(sent.clone()), renewed(), now),
            After::Renewed(new.clone())
        );
        assert_eq!(after_refresh(&sent, Some(sent.clone()), refused(), now), After::Ended);
        assert_eq!(
            after_refresh(&sent, Some(new.clone()), refused(), now),
            After::AsKept(new.clone()),
            "the other tab was first: this one is signed in by it, not out"
        );
        let bob = Tokens {
            sign_in: "bob".into(),
            ..new
        };
        assert_eq!(
            after_refresh(&sent, Some(bob.clone()), renewed(), now),
            After::AsKept(bob),
            "Ann's late answer doesn't take Bob's place"
        );
        assert_eq!(
            after_refresh(&sent, None, renewed(), now),
            After::None,
            "signed out meanwhile stays so"
        );
        assert_eq!(
            after_refresh(&sent, Some(sent.clone()), None, now),
            After::None,
            "the issuer is down: tried again"
        );
        assert_eq!(
            after_refresh(&sent, Some(sent.clone()), None, 0.0),
            After::AsKept(sent.clone()),
            "still good"
        );
    }

    #[test]
    fn a_refresh_that_doesnt_rotate_keeps_the_old_refresh_token() {
        let answer = serde_json::json!({ "access_token": "new", "expires_in": 60 });
        let tokens = tokens_from("i", "drive", &answer, Some("old"), 1000.0).unwrap();
        assert_eq!((tokens.refresh_token.as_deref(), tokens.expires_at), (Some("old"), 61_000.0));
        assert!(tokens_from("i", "drive", &serde_json::json!({}), None, 0.0).is_none());
    }
}
