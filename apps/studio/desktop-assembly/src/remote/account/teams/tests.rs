//! Signing in, the teams and signing out, against an account server of this
//! file's own on this computer: the whole way, but for the person's browser.

use std::{
    io::{Read as _, Write as _},
    net::{TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use account::{AccountAction, AccountError, Accounts as _, OrgId, person_of};
use drive_access::SignIn;
use serde_json::json;

use super::*;

/// One request read whole: its first line, its bearer, and its body.
fn request(stream: &mut TcpStream) -> (String, String, String) {
    let (mut all, mut chunk) = (Vec::new(), [0_u8; 4096]);
    loop {
        let read = stream.read(&mut chunk).unwrap_or(0);
        all.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&all).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let field = |name: &str| {
            let mut fields = head.lines().filter_map(|line| line.split_once(':'));
            fields
                .find(|(field, _)| field.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.trim().to_owned())
        };
        let length = field("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        if read == 0 || (text.contains("\r\n\r\n") && body.len() >= length) {
            let bearer = field("authorization").unwrap_or_default().replace("Bearer ", "");
            return (head.lines().next().unwrap_or_default().into(), bearer, body.into());
        }
    }
}

/// A login's token for `who`: its middle is `{"sub": who, …}`, in base64url.
fn token(who: &str) -> String {
    // {"sub":"ann","name":"Ann","email":"ann@example.test"} and {"sub":"bob"}
    let claims = match who {
        "ann" => "eyJzdWIiOiJhbm4iLCJuYW1lIjoiQW5uIiwiZW1haWwiOiJhbm5AZXhhbXBsZS50ZXN0In0",
        _ => "eyJzdWIiOiJib2IifQ",
    };
    format!("h.{claims}.s")
}

/// The server: whoever comes logs in as `ann`, or as `bob` from when
/// `another` says so, and `asked` hears each path.
fn server(another: Arc<AtomicBool>, asked: Arc<Mutex<Vec<String>>>) -> SignIn {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let issuer = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (line, bearer, body) = request(&mut stream);
            let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
            let body: Value = serde_json::from_str(&body).unwrap_or_default();
            asked.lock().unwrap().push(path.clone());
            let who = if another.load(Ordering::Relaxed) { "bob" } else { "ann" };
            let devices = json!({"account": "ann", "devices": [
                {"key": body["proof"]["key"], "name": "This one", "platform": "linux", "added_at": "2026-01-01T00:00:00Z"}
            ]});
            let is_anns = bearer == token("ann");
            let (status, answer) = match path.as_str() {
                "/oauth2/token" => (200, json!({"access_token": token(who), "refresh_token": "r", "expires_in": 3600})),
                "/auth/devices/app/introduce" if is_anns => (200, devices),
                "/auth/devices/app/list" => (200, devices),
                "/auth/devices/app/remove" => (200, json!({"account": "ann", "devices": []})),
                "/auth/organization/list" if is_anns => (
                    200,
                    json!([
                        {"organization": {"id": "0b9c", "slug": "the-band", "name": "The Band"}, "membership": {"role": "owner"}}
                    ]),
                ),
                "/auth/organization/members" if is_anns => (
                    200,
                    json!([
                        {"member": {"user_id": "ann", "role": "owner"}, "user": {"name": "Ann", "email": "ann@example.test"}}
                    ]),
                ),
                "/oauth2/revoke" => (200, Value::Null),
                _ => (401, json!({"code": "session_expired"})),
            };
            let answer = answer.to_string();
            let head = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close",
                answer.len()
            );
            _ = stream.write_all(format!("{head}\r\n\r\n{answer}").as_bytes());
        }
    });
    SignIn {
        issuer,
        client_id: "session".into(),
    }
}

/// The browser of a person who logs in at once: it goes back where the page
/// is told to, with a code.
fn browser(page: &str) -> Result<(), String> {
    let of = |name: &str| {
        let (_, rest) = page.split_once(&format!("{name}=")).unwrap();
        rest.split('&').next().unwrap().replace("%3A", ":").replace("%2F", "/")
    };
    let (back, state) = (of("redirect_uri"), of("state"));
    std::thread::spawn(move || {
        let (host, path) = back.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path}?code=c&state={state} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        _ = stream.read_to_string(&mut String::new());
    });
    Ok(())
}

const PAGE: Page = Page::Browser(browser);

#[test]
fn signed_in_their_teams_are_known_and_signed_out_nothing_of_them_is_left() {
    let (another, asked) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())));
    let folder = tempfile::tempdir().unwrap();
    let remote = Remote::new(folder.path().into(), "This one".into());
    let accounts = remote.accounts(account::Me::local(Some("Desk")), PAGE);
    assert_eq!(accounts.state().me.name, "Desk");
    assert!(accounts.execute(AccountAction::SignIn).is_err(), "there's no server to sign in at");

    remote.on_account(server(another.clone(), asked.clone())).unwrap();
    assert!(asked.lock().unwrap().is_empty(), "nothing is asked before somebody signs in");
    remote.sign_in(PAGE, false).unwrap();
    accounts.execute(AccountAction::Refresh).unwrap();
    let state = accounts.state();
    assert_eq!((state.me.person, state.me.name.as_str()), (person_of("ann"), "Ann"));
    assert_eq!(state.current, Some(OrgId("the-band".into())));
    assert_eq!(state.members.len(), 1);
    assert!(folder.path().join(TEAMS).exists());

    // The next start has no login, and knows what this one did.
    remote.0.account.get().unwrap().talk().login = None;
    let later = remote.accounts(account::Me::local(Some("Desk")), PAGE);
    assert_eq!(
        later.state(),
        account::AccountState {
            can_ask: false,
            ..state.clone()
        }
    );
    assert_eq!(later.execute(AccountAction::Refresh), Err(AccountError::LogInAgain));

    // Another person who logs in there changes nothing here.
    another.store(true, Ordering::Relaxed);
    assert!(remote.log_in(PAGE).unwrap_err().starts_with("that's another account"));
    assert_eq!(later.state().me.account.as_deref(), Some("ann"));
    assert!(!later.state().can_ask);
    another.store(false, Ordering::Relaxed);
    remote.log_in(PAGE).unwrap();
    later.execute(AccountAction::Refresh).unwrap();
    let introduced = asked.lock().unwrap().iter().filter(|path| path.ends_with("/introduce")).count();
    assert_eq!(introduced, 1, "this device's place on the account stays as it was");

    for file in std::fs::read_dir(folder.path()).unwrap() {
        let file = file.unwrap();
        let text = String::from_utf8_lossy(&std::fs::read(file.path()).unwrap()).into_owned();
        assert!(!text.contains(&token("ann")), "{:?} holds a token", file.file_name());
        #[cfg(unix)]
        if file.file_name() == TEAMS {
            let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
            assert_eq!(mode & 0o077, 0, "it's the owner's alone");
        }
    }

    later.execute(AccountAction::SignOut).unwrap();
    let out = later.state();
    assert!(!out.signed_in && out.members.is_empty() && out.organisations.is_empty());
    assert_eq!(out.me.name, "Desk");
    assert!(!folder.path().join(TEAMS).exists());
}

// ── with the server itself, run on this computer ────────────────────────

/// What comes back for a request to a server on this computer: where it
/// leads, and its body.
fn sent(url: &str, extra: &str, body: Option<&str>) -> (String, String) {
    let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let mut stream = TcpStream::connect(host).unwrap();
    let (method, body) = body.map_or(("GET", ""), |body| ("POST", body));
    write!(
        stream,
        "{method} /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let leads = answer.lines().find_map(|line| {
        line.to_ascii_lowercase()
            .starts_with("location:")
            .then(|| line[9..].trim().to_owned())
    });
    (leads.unwrap_or_default(), answer)
}

/// `who` logs in on the server's page, as its own tests do.
fn logs_in(page: &str, who: &str) -> Result<(), String> {
    let (server, _) = page.split_once("/oauth2/").unwrap();
    let login = json!({"input": {"email": format!("{who}@local.test"), "password": "development-password"}}).to_string();
    let (_, answer) = sent(&format!("{server}/auth/sign-in/email"), "", Some(&login));
    let session = answer
        .split("\"token\":\"")
        .nth(1)
        .ok_or("not logged in")?
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let page = page.replace("&prompt=login", "");
    let (back, answer) = sent(&page, &format!("Cookie: architect-auth.session={session}\r\n"), None);
    if back.is_empty() {
        return Err(answer.lines().next().unwrap_or_default().to_owned());
    }
    std::thread::spawn(move || sent(&back, "", None));
    Ok(())
}

/// Two of one person's devices and somebody else's, at the account server
/// itself: a throwaway one on this computer, never the real one. It runs with
/// `AUTH_DEV_SEED=1`, a public first-party client `session` whose
/// `device_apps` has `session`, and its people's addresses confirmed.
#[test]
#[ignore = "integration: an account server run on this computer (STUDIO_TEST_ACCOUNT_SERVER)"]
fn a_server_run_here_takes_every_step() {
    let issuer = std::env::var("STUDIO_TEST_ACCOUNT_SERVER").expect("where it is");
    assert!(
        issuer.starts_with("http://127.0.0.1:") || issuer.starts_with("http://localhost:"),
        "only one on this computer"
    );
    let folder = tempfile::tempdir().unwrap();
    let device = |name: &str, page: Page| {
        let remote = Remote::new(folder.path().join(name), name.into());
        let server = SignIn {
            issuer: issuer.clone(),
            client_id: "session".into(),
        };
        remote.on_account(server).unwrap();
        remote.sign_in(page, false).unwrap();
        let accounts = remote.accounts(account::Me::local(None), page);
        accounts.execute(AccountAction::Refresh).unwrap();
        (remote, accounts)
    };
    let ada = Page::Browser(|page| logs_in(page, "ada"));
    let (desk, on_desk) = device("Desk", ada);
    let (laptop, on_laptop) = device("Laptop", ada);
    let (_, on_guests) = device("Guest", Page::Browser(|page| logs_in(page, "grace")));
    assert_eq!(on_desk.state().me, on_laptop.state().me, "one person, on both");
    assert_ne!(on_desk.state().me.person, on_guests.state().me.person);

    // Teams: made, invited into, joined once, and taken out of.
    let make = AccountAction::CreateOrganisation {
        name: "Evening Band".into(),
    };
    on_desk.execute(make.clone()).unwrap();
    assert_eq!(on_desk.state().current, Some(OrgId("evening-band".into())));
    assert_eq!(on_desk.execute(make), Err(AccountError::NameTaken));
    on_desk
        .execute(AccountAction::Invite {
            role: account::OrgRole::Member,
        })
        .unwrap();
    let join = AccountAction::JoinOrganisation {
        link: on_desk.state().invitation.unwrap().link,
    };
    on_guests.execute(join.clone()).unwrap();
    let guest = on_guests.state();
    assert_eq!(
        guest.organisation().map(|org| (org.id.0.as_str(), org.role)),
        Some(("evening-band", account::OrgRole::Member))
    );
    assert_eq!(on_guests.execute(join), Err(AccountError::InvitationSpent));
    assert!(on_guests.state().can_ask, "the login is as good as before");
    on_desk.execute(AccountAction::Refresh).unwrap();
    assert_eq!(on_desk.state().members.len(), 2);
    let guest = guest.me.account.unwrap();
    on_desk.execute(AccountAction::RemoveFromOrganisation { account: guest }).unwrap();
    on_guests.execute(AccountAction::Refresh).unwrap();
    assert!(on_guests.state().organisations.iter().all(|org| org.id.0 != "evening-band"));

    // Devices: each knows the other by itself, until one is taken off.
    let asks = |remote: &Remote| remote.runtime().unwrap().block_on(remote.ask_again());
    asks(&desk);
    asks(&laptop);
    let key = |remote: &Remote| remote.key().unwrap().public().to_string();
    let knows = |remote: &Remote, other: &str| remote.now().machines.known.iter().any(|machine| machine.key == other);
    assert!(knows(&desk, &key(&laptop)) && knows(&laptop, &key(&desk)));
    desk.log_in(ada).unwrap();
    asks(&desk);
    assert!(knows(&desk, &key(&laptop)), "logging in again changes no device");
    desk.remove(&key(&laptop)).unwrap();
    asks(&laptop);
    assert!(!on_laptop.state().signed_in && !knows(&laptop, &key(&desk)));
    assert!(on_desk.state().signed_in && !knows(&desk, &key(&laptop)));
    assert!(!folder.path().join("Laptop").join(TEAMS).exists());
    on_desk.execute(AccountAction::SignOut).unwrap();
    assert!(!on_desk.state().signed_in);
}
