//! The sign-in against an issuer of this file's own, on this computer alone.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

use drive_access::SignIn;

use super::super::{Login, SCOPE, authorize_url, query_param};
use super::{browser, fresh, sheet};
use crate::native::{FileSafe, Native, Safe, start};

/// One request read whole: its first line, and its body.
fn request(stream: &mut TcpStream) -> (String, String) {
    let (mut all, mut chunk) = (Vec::new(), [0_u8; 4096]);
    loop {
        let read = stream.read(&mut chunk).expect("a request");
        all.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&all).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length = head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .map_or(0, |(_, length)| length.trim().parse().expect("a length"));
        if body.len() >= length || read == 0 {
            return (head.lines().next().unwrap_or_default().to_owned(), body.to_owned());
        }
    }
}

/// An issuer that answers each request with the next of `answers`, telling
/// what it was asked.
fn issuer(answers: Vec<(u16, &'static str)>) -> (SignIn, mpsc::Receiver<(String, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let issuer = SignIn {
        issuer: format!("http://{}", listener.local_addr().expect("its address")),
        client_id: "drive".into(),
    };
    let (tell, asked) = mpsc::channel();
    std::thread::spawn(move || {
        for (status, json) in answers {
            let (mut stream, _) = listener.accept().expect("a request");
            let _ = tell.send(request(&mut stream));
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{json}",
                json.len()
            );
            stream.write_all(answer.as_bytes()).expect("answered");
        }
    });
    (issuer, asked)
}

/// What a browser does with an address: the page it's given.
fn browse(url: &str) -> String {
    let (host, target) = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('/'))
        .expect("an address");
    let mut stream = TcpStream::connect(host).expect("somebody listens");
    write!(stream, "GET /{target} HTTP/1.1\r\nHost: {host}\r\n\r\n").expect("asked");
    let mut page = String::new();
    let _ = stream.read_to_string(&mut page);
    page
}

fn of(url: &str, name: &str) -> String {
    query_param(url.split_once('?').expect("a query").1, name).unwrap_or_default()
}

const TOKENS: &str = r#"{"access_token":"a1","refresh_token":"r1","expires_in":900}"#;

#[test]
fn the_browser_comes_back_to_the_program_that_sent_it_and_no_other_answer_counts() {
    let (issuer, asked) = issuer(vec![(200, TOKENS)]);
    let (tell, pages) = mpsc::channel();
    let open = |url: &str| {
        let url = url.to_owned();
        std::thread::spawn(move || {
            let (redirect, state) = (of(&url, "redirect_uri"), of(&url, "state"));
            let stray = browse(&redirect.replace("/auth/callback", "/favicon.ico"));
            let other = browse(&format!("{redirect}?code=theirs&state=another"));
            let forged = browse(&format!("{redirect}?error=access_denied&state=another"));
            let ours = browse(&format!("{redirect}?code=c-1&state={state}"));
            let _ = tell.send((url, redirect, [stray, other, forged], ours));
        });
        Ok(())
    };
    let tokens = pollster::block_on(browser(&issuer, Duration::from_secs(20), Login::Afresh, open)).expect("signed in");
    assert_eq!((tokens.access_token.as_str(), tokens.refresh_token.as_deref()), ("a1", Some("r1")));
    assert!(!tokens.sign_in.is_empty(), "a sign-in of its own");
    let (url, redirect, not_ours, ours) = pages.recv().expect("the pages");
    assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}: an address, never a name");
    assert!(not_ours.iter().all(|page| page.starts_with("HTTP/1.1 404")), "{not_ours:?}");
    assert!(ours.contains("You can close this tab"), "{ours}");
    let (line, body) = asked.recv().expect("the trade");
    assert!(line.starts_with("POST /oauth2/token "), "{line}");
    let attempt = super::super::Attempt {
        verifier: query_param(&body, "code_verifier").expect("the verifier"),
        state: of(&url, "state"),
    };
    assert_eq!(
        authorize_url(&issuer, &redirect, &attempt, Login::Afresh, SCOPE),
        url,
        "the verifier is the challenge's"
    );
    assert_eq!(query_param(&body, "redirect_uri"), Some(redirect));
}

#[test]
fn a_sign_in_declined_or_left_says_so() {
    let nobody = SignIn {
        issuer: "http://127.0.0.1:9".into(),
        client_id: "drive".into(),
    };
    let declines = |url: &str| {
        let url = url.to_owned();
        std::thread::spawn(move || {
            browse(&format!(
                "{}?error=access_denied&state={}",
                of(&url, "redirect_uri"),
                of(&url, "state")
            ))
        });
        Ok(())
    };
    let declined = pollster::block_on(browser(&nobody, Duration::from_secs(20), Login::Kept, declines)).expect_err("declined");
    assert!(declined.contains("declined"), "{declined}");
    let left = pollster::block_on(browser(&nobody, Duration::from_millis(100), Login::Kept, |_| Ok(()))).expect_err("nobody came back");
    assert!(left.contains("in time"), "{left}");
    let no_browser = pollster::block_on(browser(&nobody, Duration::from_secs(20), Login::Kept, |_| Err("no browser".into())));
    assert_eq!(no_browser.expect_err("none opened"), "no browser");
}

#[test]
fn a_phones_sheet_ends_at_the_apps_own_address() {
    let (issuer, asked) = issuer(vec![(200, TOKENS)]);
    let redirect = "app.example://auth/callback";
    let show = |url: String| async move { Ok(format!("{redirect}?code=c%2F2&state={}#", of(&url, "state"))) };
    let tokens = pollster::block_on(sheet(&issuer, redirect, Login::Kept, show)).expect("signed in");
    assert_eq!(tokens.access_token, "a1");
    let (_, body) = asked.recv().expect("the trade");
    assert_eq!(query_param(&body, "code").as_deref(), Some("c/2"));
    assert_eq!(query_param(&body, "redirect_uri").as_deref(), Some(redirect));
    let other = |_| async { Ok(format!("{redirect}?code=c&state=another")) };
    assert!(
        pollster::block_on(sheet(&issuer, redirect, Login::Kept, other)).is_err(),
        "not this sign-in's"
    );
    let closed = |_| async { Err("closed".to_owned()) };
    assert_eq!(
        pollster::block_on(sheet(&issuer, redirect, Login::Kept, closed)).expect_err("closed"),
        "closed"
    );
}

/// The app's one sign-in from being kept to being left. One test: an app has
/// one safe.
#[test]
fn a_sign_in_is_renewed_once_for_everyone_who_asks_and_leaves_nothing() {
    let folder = tempfile::tempdir().expect("a folder");
    let safe = FileSafe(folder.path().join("account/sign-in.json"));
    assert!(pollster::block_on(fresh(0.0)).is_none(), "nobody has said where a sign-in is kept");
    start(Native {
        safe: Box::new(safe.clone()),
        spawn: |work| pollster::block_on(work),
        copies: None,
    });
    let (issuer, asked) = issuer(vec![
        (200, r#"{"access_token":"a2","refresh_token":"r2","expires_in":900}"#),
        (400, r#"{"error":"invalid_grant"}"#),
    ]);
    let ran_out = |refresh: &str| {
        serde_json::json!({ "issuer": issuer.issuer, "client_id": "drive", "access_token": "a1", "refresh_token": refresh, "expires_at": 1.0, "sign_in": "ann" })
            .to_string()
    };
    assert!(safe.put(&ran_out("r1")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&safe.0).expect("the file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "its owner's alone");
    }
    // Asked for by many at once: the refresh token is used once.
    let askers: Vec<_> = (0..4).map(|_| std::thread::spawn(|| pollster::block_on(fresh(60_000.0)))).collect();
    for asker in askers {
        let fresh = asker.join().expect("asked").expect("signed in");
        assert_eq!((fresh.token.as_str(), fresh.sign_in.as_str()), ("a2", "ann"));
    }
    let (_, body) = asked.recv().expect("one renewing");
    assert_eq!(query_param(&body, "refresh_token").as_deref(), Some("r1"));
    assert!(asked.try_recv().is_err(), "and one only");
    assert_eq!(super::signed_in().as_deref(), Some("ann"));
    // Ended at the issuer: forgotten here.
    assert!(safe.put(&ran_out("r2")));
    assert!(pollster::block_on(fresh(60_000.0)).is_none());
    assert!(!super::has_signed_in() && !safe.0.exists());
    // Left, with nobody to tell: gone all the same.
    assert!(safe.put(&ran_out("r3")));
    super::sign_out();
    assert!(!super::has_signed_in() && !safe.0.exists());
}
