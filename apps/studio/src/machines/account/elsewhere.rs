//! Finish the same fresh sign-in as the account button, with the browser on
//! another device. Only the authorize URL goes out. The answer comes in on
//! a pipe or redirected file, never in the command line or terminal history.
use super::{Page, Remote, known_to};
use std::{
    io::{self, BufRead, IsTerminal, Write},
    sync::mpsc,
    time::Duration,
};

const CALLBACK: &str = "http://127.0.0.1/auth/callback";
const LIFETIME: Duration = Duration::from_secs(600);
const HELP: &str = "session sign-in --elsewhere
Open the printed address on your other device and sign in. When the browser
cannot reach 127.0.0.1, copy the entire final address. Send it privately to
this command on standard input (a pipe or redirected file) within ten minutes.
Keep both addresses private. Use this only on a computer you trust.";

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "--help" | "-h")) {
        println!("{HELP}");
        return Ok(());
    }
    if args != ["--elsewhere"] || io::stdin().is_terminal() {
        return Err(HELP.into());
    }
    let data = crate::library::platform().data_dir.ok_or("no data folder for Session")?;
    let remote = Remote::new(data.join("studio"), crate::this_device::name());
    // A running Session or its doorkeeper still answers on this computer.
    remote.waits(true);
    known_to(&remote)?;
    let status = remote.status();
    if status.problem.is_some() || status.account.is_none() {
        return Err("check Devices & Sharing on this computer before signing in".into());
    }
    if status.account.is_some_and(|a| a.signed_in && !a.lapsed) {
        return Err("already signed in on this computer".into());
    }
    // The sheet path generates the verifier, checks state, exchanges the
    // code and introduces this computer's key. Never echo server errors.
    remote
        .sign_in(Page::Sheet { back: CALLBACK, show: ask }, status.on)
        .map_err(|_| "sign-in failed or expired. Start again with a new address.".into())
}

fn ask(page: &str) -> Result<String, String> {
    let (tx, rx) = mpsc::sync_channel(1);
    writeln!(io::stdout(), "{page}")
        .and_then(|_| io::stdout().flush())
        .map_err(|_| "cannot show sign-in")?;
    std::thread::spawn(move || {
        let _ = tx.send(answer(io::stdin().lock()));
    });
    rx.recv_timeout(LIFETIME)
        .ok()
        .flatten()
        .ok_or_else(|| "missing or invalid reply".into())
}

fn answer(input: impl BufRead) -> Option<String> {
    const LIMIT: u64 = 8192;
    let mut line = String::new();
    let n = input.take(LIMIT).read_line(&mut line).ok()?;
    let url = line.trim_end_matches(['\r', '\n']);
    // Safari can omit the scheme when copying the address bar.
    let address = url.strip_prefix("http://").unwrap_or(url);
    let query = address.strip_prefix(CALLBACK.strip_prefix("http://")?)?.strip_prefix('?')?;
    if n as u64 >= LIMIT || url.contains('#') || url.chars().any(char::is_whitespace) {
        return None;
    }
    let mut code = false;
    let mut state = false;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "code" if !code && !value.is_empty() => code = true,
            "state" if !state && !value.is_empty() => state = true,
            _ => return None,
        }
    }
    (code && state).then(|| format!("{CALLBACK}?{query}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elsewhere_help_never_starts_sign_in() {
        assert!(run(&["--elsewhere".into(), "--help".into()]).is_ok());
        assert!(run(&["--help".into()]).is_ok());
        assert!(run(&["--elsewhere".into(), "unexpected".into()]).is_err());
    }

    #[test]
    fn elsewhere_accepts_safaris_address_without_the_scheme() {
        let copied = "127.0.0.1/auth/callback?code=a%2Bb&state=one";
        assert_eq!(answer(copied.as_bytes()), Some(format!("http://{copied}")));
        for wrong in [
            format!("//{copied}"),
            format!("https://{copied}"),
            copied.replace("127.0.0.1", "127.0.0.1:8080"),
            copied.replace("127.0.0.1", "127.0.0.1.example.org"),
            format!("{copied}&state=two"),
        ] {
            assert!(answer(wrong.as_bytes()).is_none());
        }
    }

    #[test]
    fn elsewhere_only_accepts_one_code_and_state_at_our_redirect() {
        let good = format!("{CALLBACK}?state=one&code=two");
        assert_eq!(answer(format!("{good}\r\n").as_bytes()).as_deref(), Some(good.as_str()));
        for wrong in [
            good.replace("127.0.0.1", "localhost"),
            good.replace("127.0.0.1", "127.0.0.1@other.invalid"),
            good.replace("/callback", "/callback/other"),
            format!("{good}&state=two"),
            format!("{good}&code=two"),
            format!("{good}#other"),
            format!("{CALLBACK}?code=two"),
            format!("{CALLBACK}?state=one&code="),
            format!("{good}{}", "a".repeat(8192)),
        ] {
            assert!(answer(wrong.as_bytes()).is_none());
        }
    }
}
