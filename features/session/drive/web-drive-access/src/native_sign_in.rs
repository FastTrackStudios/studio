//! The sign-in of an app with no page: what it keeps is in its
//! [`Safe`](crate::native::Safe), and the issuer's own page is the
//! system's browser's.
//!
//! - [`by_browser`]: a computer's (RFC 8252 §7.3), back on a port of its own
//!   on `127.0.0.1`, which the issuer takes whatever its number is.
//! - [`by_sheet`]: a phone's, whose system shows the issuer's page over the
//!   app and hands it the address it ends at (`<the app's scheme>://auth/callback`).

use std::net::Ipv4Addr;
use std::time::Duration;

use drive_access::SignIn;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::{After, Attempt, Fresh, Login, Tokens};
use crate::native;

/// The path of the address the browser comes back to.
const CALLBACK: &str = "/auth/callback";
/// How long the browser has to come back.
const BACK: Duration = Duration::from_secs(5 * 60);
/// How long one connection has to send its request, and the most of it that's read.
const REQUEST: Duration = Duration::from_secs(10);
const MAX_REQUEST: usize = 16 * 1024;
/// How long another program's renewing is waited for, in steps.
const TURN_STEP_MS: u32 = 100;
const TURN_STEPS: usize = 100;

fn load() -> Option<Tokens> {
    serde_json::from_str(&native::safe()?.get()?).ok()
}

fn save(tokens: &Tokens) -> bool {
    let json = serde_json::to_string(tokens).ok();
    native::safe().zip(json).is_some_and(|(safe, json)| safe.put(&json))
}

fn random() -> Option<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Never: an app has no address the issuer could come back to.
pub fn is_callback(_callback: &str) -> bool {
    false
}

/// Nothing: an app signs in with [`by_browser`] or [`by_sheet`].
pub fn begin(_issuer: &SignIn, _callback: &str, _home: &str) {}

/// Nothing, as [`begin`].
pub fn begin_with(_issuer: &SignIn, _callback: &str, _home: &str, _login: Login) {}

pub(super) use native::post_json;

/// # Errors
///
/// Always: only a page is come back to.
pub async fn finish(_callback: &str, _home: &str) -> Result<(), String> {
    Err("only a page signs in this way".into())
}

/// Forget the sign-in, and ask the issuer to end it too, not waited for.
pub fn sign_out() {
    let left = load();
    if let Some(safe) = native::safe() {
        safe.clear();
    }
    if let Some(tokens) = left {
        native::spawn(async move {
            let token = tokens.refresh_token.as_ref().unwrap_or(&tokens.access_token);
            let body = format!("token={}&client_id={}", super::enc(token), super::enc(&tokens.client_id));
            let _ = native::post_form(format!("{}/oauth2/revoke", tokens.issuer.trim_end_matches('/')), body).await;
        });
    }
}

/// Whether a sign-in is kept here: one that may only need renewing.
pub fn has_signed_in() -> bool {
    load().is_some()
}

/// Which sign-in is kept here; none once signed out.
pub fn signed_in() -> Option<String> {
    load().map(|tokens| tokens.sign_in())
}

/// [`super::fresh_token`], with the sign-in it is from.
pub async fn fresh(margin_ms: f64) -> Option<Fresh> {
    let in_date = |tokens: &Tokens| tokens.expires_at - native::now_ms() > margin_ms;
    let tokens = load()?;
    if in_date(&tokens) {
        return Some(tokens.fresh());
    }
    // One renewing at a time, here and in every program that shares the
    // sign-in: a refresh token is good once, and a second use of it ends it.
    // layout:allow(static) the app's one sign-in, renewed by one asker at a time
    static HERE: futures_util::lock::Mutex<()> = futures_util::lock::Mutex::new(());
    let _here = HERE.lock().await;
    let mut turn = None;
    for _ in 0..TURN_STEPS {
        turn = native::safe()?.turn();
        if turn.is_some() {
            break;
        }
        drive_client::sleep(TURN_STEP_MS).await;
    }
    let tokens = load()?;
    if in_date(&tokens) {
        return Some(tokens.fresh());
    }
    let good_for_now = |tokens: &Tokens| (tokens.expires_at > native::now_ms()).then(|| tokens.fresh());
    let (Some(refresh), Some(_)) = (&tokens.refresh_token, &turn) else {
        return good_for_now(&tokens);
    };
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        super::enc(refresh),
        super::enc(&tokens.client_id)
    );
    let answer = native::post_form(token_url(&tokens.issuer), body).await;
    match super::after_refresh(&tokens, load(), answer, native::now_ms()) {
        After::Renewed(new) => {
            save(&new);
            Some(new.fresh())
        }
        After::AsKept(kept) => Some(kept.fresh()),
        After::Ended => {
            if let Some(safe) = native::safe() {
                safe.clear();
            }
            None
        }
        After::None => None,
    }
}

fn token_url(issuer: &str) -> String {
    format!("{}/oauth2/token", issuer.trim_end_matches('/'))
}

/// Sign in on the system's browser: `open` is given the issuer's page to
/// show there, and the browser comes back to this program. Kept once done.
///
/// # Errors
///
/// Declined, not done in five minutes, or refused by the issuer; the
/// browser couldn't be opened.
pub async fn by_browser(issuer: &SignIn, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    by_browser_with(issuer, Login::Kept, open).await
}

/// [`by_browser`], and the person logs in there as `login` says.
///
/// # Errors
///
/// As [`by_browser`]'s.
pub async fn by_browser_with(issuer: &SignIn, login: Login, open: impl FnOnce(&str) -> Result<(), String>) -> Result<(), String> {
    keep(browser(issuer, BACK, login, open).await?)
}

/// Sign in on the page the phone's system shows over the app: `show` is given
/// the issuer's page and answers the address it ended at, one that begins with
/// `redirect` (registered for the client). Kept once done.
///
/// # Errors
///
/// Declined or closed (`show`'s own words), or refused by the issuer.
pub async fn by_sheet<F>(issuer: &SignIn, redirect: &str, show: impl FnOnce(String) -> F) -> Result<(), String>
where
    F: Future<Output = Result<String, String>>,
{
    by_sheet_with(issuer, redirect, Login::Kept, show).await
}

/// [`by_sheet`], and the person logs in there as `login` says.
///
/// # Errors
///
/// As [`by_sheet`]'s.
pub async fn by_sheet_with<F>(issuer: &SignIn, redirect: &str, login: Login, show: impl FnOnce(String) -> F) -> Result<(), String>
where
    F: Future<Output = Result<String, String>>,
{
    keep(sheet(issuer, redirect, login, show).await?)
}

async fn sheet<F>(issuer: &SignIn, redirect: &str, login: Login, show: impl FnOnce(String) -> F) -> Result<Tokens, String>
where
    F: Future<Output = Result<String, String>>,
{
    let attempt = Attempt::new(random).ok_or("this device gave no randomness to sign in with")?;
    let ended = show(super::authorize_url(issuer, redirect, &attempt, login, super::SCOPE)).await?;
    let query = ended.split_once('?').map_or("", |(_, query)| query);
    let query = query.split('#').next().unwrap_or_default();
    let code = super::parse_callback(query, Some(&attempt.state))?;
    trade(issuer, &attempt, redirect, &code).await
}

async fn browser(issuer: &SignIn, back: Duration, login: Login, open: impl FnOnce(&str) -> Result<(), String>) -> Result<Tokens, String> {
    let attempt = Attempt::new(random).ok_or("this computer gave no randomness to sign in with")?;
    let waiting = |why: std::io::Error| format!("this program couldn't wait for the browser: {why}");
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(waiting)?;
    listener.set_nonblocking(true).map_err(waiting)?;
    let port = listener.local_addr().map_err(waiting)?.port();
    let redirect = format!("http://{}:{port}{CALLBACK}", Ipv4Addr::LOCALHOST);
    open(&super::authorize_url(issuer, &redirect, &attempt, login, super::SCOPE))?;
    let state = attempt.state.clone();
    let caught = drive_client::on_runtime(async move {
        let listener = TcpListener::from_std(listener).map_err(waiting)?;
        tokio::time::timeout(back, caught(listener, &state))
            .await
            .map_err(|_| "the browser didn't come back in time: try again".to_owned())?
    });
    let code = caught.await.unwrap_or_else(|| Err("waiting for the browser stopped".to_owned()))?;
    trade(issuer, &attempt, &redirect, &code).await
}

/// The code the issuer sends the browser back with. Another address, another
/// sign-in's answer, or a forged refusal is answered and waited on past.
async fn caught(listener: TcpListener, state: &str) -> Result<String, String> {
    loop {
        let Ok((mut stream, _)) = listener.accept().await else { continue };
        let target = tokio::time::timeout(REQUEST, target_of(&mut stream)).await.ok().flatten();
        let query = target.as_deref().and_then(query_at_callback);
        let ours = query.filter(|query| super::query_param(query, "state").as_deref() == Some(state));
        let Some(query) = ours else {
            respond(
                &mut stream,
                "404 Not Found",
                "Not this sign-in",
                "Close this tab, and sign in from the app again.",
            )
            .await;
            continue;
        };
        let code = super::parse_callback(query, Some(state));
        match &code {
            Ok(_) => respond(&mut stream, "200 OK", "Signed in", "You can close this tab and go back to the app.").await,
            Err(_) => {
                respond(
                    &mut stream,
                    "200 OK",
                    "Not signed in",
                    "You can close this tab. The app says why, and you can try again there.",
                )
                .await;
            }
        }
        return code;
    }
}

/// A GET request's target (`/auth/callback?code=…`).
async fn target_of(stream: &mut TcpStream) -> Option<String> {
    let (mut head, mut chunk) = (Vec::new(), [0_u8; 1024]);
    while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < MAX_REQUEST {
        match stream.read(&mut chunk).await.ok()? {
            0 => break,
            read => head.extend_from_slice(&chunk[..read]),
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut words = head.lines().next()?.split(' ');
    (words.next() == Some("GET")).then(|| words.next().map(str::to_owned)).flatten()
}

fn query_at_callback(target: &str) -> Option<&str> {
    let (path, query) = target.split_once('?')?;
    (path == CALLBACK).then_some(query)
}

/// A small page, and the connection closed. `title` and `text` are this file's own.
async fn respond(stream: &mut TcpStream, status: &str, title: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width\"><title>{title}</title>\
         <body style=\"font:16px/1.5 system-ui,sans-serif;background:#0D0E10;color:#f4f4f5;display:grid;place-items:center;min-height:90vh;text-align:center\">\
         <div><h1 style=\"font-size:22px\">{title}</h1><p style=\"color:#9aa0aa\">{text}</p></div>"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\n\
         referrer-policy: no-referrer\r\ncontent-security-policy: default-src 'none'; style-src 'unsafe-inline'\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(format!("{head}{body}").as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// `code` traded for tokens.
async fn trade(issuer: &SignIn, attempt: &Attempt, redirect: &str, code: &str) -> Result<Tokens, String> {
    let body = super::code_body(code, redirect, &issuer.client_id, &attempt.verifier);
    let (status, answer) = native::post_form(token_url(&issuer.issuer), body)
        .await
        .ok_or("the account server can't be reached")?;
    if status != 200 {
        return Err(super::refusal(status, &answer));
    }
    let tokens = super::tokens_from(&issuer.issuer, &issuer.client_id, &answer, None, native::now_ms());
    let mut tokens = tokens.ok_or("the account server sent no access token")?;
    tokens.sign_in = random().unwrap_or_default();
    Ok(tokens)
}

fn keep(tokens: Tokens) -> Result<(), String> {
    match save(&tokens) {
        true => Ok(()),
        false => Err("this device couldn't keep the sign-in".to_owned()),
    }
}

#[cfg(test)]
#[path = "native_sign_in_tests.rs"]
mod tests;
