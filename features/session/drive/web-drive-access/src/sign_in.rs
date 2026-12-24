//! Signing in from the page: fts-auth's OIDC authorization code with PKCE
//! (S256), Drive's `drive` client, ported from Drive's own web app
//! (`drive-dioxus` `auth`). The tokens are kept under the same
//! `localStorage` key and `drive_token` cookie Drive's app uses, so one
//! sign-in on an origin serves every app it serves.
//!
//! [`begin`] goes to the issuer; it comes back to the callback page, where
//! [`finish`] trades the code for tokens and goes back where it began.
//! [`fresh_token`] is the access token, refreshed before it runs out.

#![cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "natively only the tests use the flow: a page signs in")
)]

use drive_access::SignIn;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const TOKENS: &str = "drive:auth";
const PENDING: &str = "drive:auth-pending";
const SCOPE: &str = "openid email profile offline_access";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Tokens {
    issuer: String,
    client_id: String,
    access_token: String,
    refresh_token: Option<String>,
    /// When the access token runs out (ms since the epoch).
    expires_at: f64,
}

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

/// The issuer's page that signs in and comes back to `redirect_uri`.
fn authorize_url(issuer: &SignIn, redirect_uri: &str, attempt: &Attempt) -> String {
    format!(
        "{}/oauth2/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}",
        issuer.issuer.trim_end_matches('/'),
        enc(&issuer.client_id),
        enc(redirect_uri),
        enc(SCOPE),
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

/// The tokens in the issuer's answer, `now` ms since the epoch.
fn tokens_from(issuer: &str, client_id: &str, answer: &serde_json::Value, old_refresh: Option<&str>, now: f64) -> Option<Tokens> {
    Some(Tokens {
        issuer: issuer.to_owned(),
        client_id: client_id.to_owned(),
        access_token: answer["access_token"].as_str()?.to_owned(),
        // A refresh that doesn't rotate keeps the old refresh token.
        refresh_token: answer["refresh_token"].as_str().or(old_refresh).map(str::to_owned),
        expires_at: now + answer["expires_in"].as_f64().unwrap_or(3600.0) * 1000.0,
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

pub use page::{begin, finish, fresh_token, has_signed_in, is_callback, sign_out};

#[cfg(target_arch = "wasm32")]
mod page {
    //! The page's storage, location, cookie, randomness and `fetch`.

    use drive_access::SignIn;
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen_futures::JsFuture;

    use super::{Attempt, PENDING, Pending, TOKENS, Tokens};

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
        let Some(attempt) = Attempt::new(random) else { return };
        let Some(window) = window() else { return };
        let return_to = window
            .location()
            .href()
            .ok()
            .filter(|href| !href.is_empty())
            .unwrap_or_else(|| home.to_owned());
        let url = super::authorize_url(issuer, &format!("{}{callback}", origin()), &attempt);
        let pending = Pending {
            state: attempt.state,
            verifier: attempt.verifier,
            return_to,
            issuer: issuer.issuer.clone(),
            client_id: issuer.client_id.clone(),
        };
        if let Ok(json) = serde_json::to_string(&pending) {
            set(PENDING, &json);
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
        let init = web_sys::RequestInit::new();
        init.set_method("POST");
        init.set_body(&wasm_bindgen::JsValue::from_str(body));
        let request = web_sys::Request::new_with_str_and_init(&format!("{}/oauth2/token", issuer.trim_end_matches('/')), &init).ok()?;
        request.headers().set("Content-Type", "application/x-www-form-urlencoded").ok()?;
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
        let pending: Option<Pending> = get(PENDING).and_then(|json| serde_json::from_str(&json).ok());
        let search = window().and_then(|window| window.location().search().ok()).unwrap_or_default();
        let code = super::parse_callback(&search, pending.as_ref().map(|pending| pending.state.as_str()))?;
        let pending = pending.ok_or("this browser didn't start that sign-in")?;
        let body = format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
            super::enc(&code),
            super::enc(&format!("{}{callback}", origin())),
            super::enc(&pending.client_id),
            super::enc(&pending.verifier)
        );
        let (status, answer) = token_request(&pending.issuer, &body).await.ok_or("the issuer can't be reached")?;
        if status != 200 {
            return Err(format!(
                "the issuer refused ({status}): {}",
                answer["error_description"].as_str().or(answer["error"].as_str()).unwrap_or("")
            ));
        }
        let tokens =
            super::tokens_from(&pending.issuer, &pending.client_id, &answer, None, now()).ok_or("the issuer sent no access token")?;
        save(&tokens);
        remove(PENDING);
        let back = if pending.return_to.contains(callback) {
            home.to_owned()
        } else {
            pending.return_to
        };
        if let Some(window) = window() {
            let _ = window.location().replace(&back);
        }
        Ok(())
    }

    /// Whether a sign-in is kept here: one that may only need renewing. None
    /// once signed out.
    pub fn has_signed_in() -> bool {
        get(TOKENS).is_some()
    }

    /// The access token, refreshed when within `margin_ms` of running out;
    /// none when signed out (or the refresh was refused: then signed out).
    pub async fn fresh_token(margin_ms: f64) -> Option<String> {
        let tokens = load()?;
        if tokens.expires_at - now() > margin_ms {
            return Some(tokens.access_token);
        }
        let Some(refresh) = tokens.refresh_token.clone() else {
            return (tokens.expires_at > now()).then_some(tokens.access_token);
        };
        let body = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            super::enc(&refresh),
            super::enc(&tokens.client_id)
        );
        match token_request(&tokens.issuer, &body).await {
            Some((200, answer)) => {
                let new = super::tokens_from(&tokens.issuer, &tokens.client_id, &answer, Some(&refresh), now())?;
                save(&new);
                Some(new.access_token)
            }
            Some((400 | 401, answer)) if answer["error"].as_str() == Some("invalid_grant") => {
                sign_out();
                None
            }
            _ => (tokens.expires_at > now()).then_some(tokens.access_token),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod page {
    //! Not a page: nobody to sign in.

    use drive_access::SignIn;

    pub fn is_callback(_callback: &str) -> bool {
        false
    }

    pub fn begin(_issuer: &SignIn, _callback: &str, _home: &str) {}

    pub fn sign_out() {}

    /// # Errors
    ///
    /// Always: only a page signs in this way.
    pub async fn finish(_callback: &str, _home: &str) -> Result<(), String> {
        Err("only a page signs in this way".into())
    }

    pub fn has_signed_in() -> bool {
        false
    }

    pub async fn fresh_token(_margin_ms: f64) -> Option<String> {
        None
    }
}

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
        let url = authorize_url(&issuer, "https://next.fasttrackstudio.app/studio/auth/callback", &attempt());
        assert!(url.starts_with("https://auth.fasttrackstudio.app/oauth2/authorize?response_type=code&client_id=drive&redirect_uri=https%3A%2F%2Fnext.fasttrackstudio.app%2Fstudio%2Fauth%2Fcallback"));
        assert!(url.contains("code_challenge_method=S256") && url.contains(&format!("state={}", "b".repeat(64))));
        assert!(Attempt::new(|| None).is_none(), "no randomness, no sign-in");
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
    fn a_refresh_that_doesnt_rotate_keeps_the_old_refresh_token() {
        let answer = serde_json::json!({ "access_token": "new", "expires_in": 60 });
        let tokens = tokens_from("i", "drive", &answer, Some("old"), 1000.0).unwrap();
        assert_eq!((tokens.refresh_token.as_deref(), tokens.expires_at), (Some("old"), 61_000.0));
        assert!(tokens_from("i", "drive", &serde_json::json!({}), None, 0.0).is_none());
    }
}
