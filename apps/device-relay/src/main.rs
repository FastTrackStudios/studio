//! The device relay (docs/mcp/devices.md): the owner's running apps dial
//! in as devices, an MCP server elsewhere dials in as an agent, and each
//! request goes only to a device of the same fts-auth user.
//!
//! ```text
//! device-relay --listen 127.0.0.1:4719 --issuer https://auth.fasttrackstudio.app \
//!              [--origins https://ignition.fasttrackstudio.app,…] [--audit audit.jsonl]
//! device-relay --listen 100.64.0.7:4719 --tokens tokens.txt     (a tailnet relay: `<user> <token>` lines, 0600)
//! ```
//!
//! It prints `listening on <address>` once it is.

use std::collections::HashMap;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use device_link::relay::{self, Config, Tokens, Verifier};

/// Who a bearer is, as the issuer's OIDC user info says (its `sub`),
/// remembered for a minute.
struct Issuer {
    userinfo: String,
    http: reqwest::blocking::Client,
    known: Mutex<HashMap<String, (String, Instant)>>,
}

impl Verifier for Issuer {
    fn user_of(&self, token: &str) -> Result<String, String> {
        if let Some((user, when)) = self.known.lock().unwrap_or_else(PoisonError::into_inner).get(token)
            && when.elapsed() < Duration::from_secs(60)
        {
            return Ok(user.clone());
        }
        let answer = self
            .http
            .get(&self.userinfo)
            .bearer_auth(token)
            .send()
            .map_err(|why| format!("the issuer didn't answer: {why}"))?;
        if !answer.status().is_success() {
            return Err(format!("the issuer said {}", answer.status()));
        }
        let text = answer.text().map_err(|why| format!("the issuer didn't answer: {why}"))?;
        let info: serde_json::Value = serde_json::from_str(&text).map_err(|why| format!("the issuer's answer doesn't read: {why}"))?;
        let user = info["sub"]
            .as_str()
            .filter(|sub| !sub.is_empty())
            .ok_or("the issuer named no subject")?
            .to_owned();
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(token.to_owned(), (user.clone(), Instant::now()));
        Ok(user)
    }
}

const HELP: &str = "device-relay --listen <address> (--issuer <url> | --tokens <file>) [--origins a,b] [--audit <file>]";

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].clone())
}

fn config(args: &[String]) -> Result<Config, String> {
    let verifier: Arc<dyn Verifier> = match (flag(args, "--issuer"), flag(args, "--tokens")) {
        (Some(issuer), None) => Arc::new(Issuer {
            userinfo: format!("{}/oauth2/userinfo", issuer.trim_end_matches('/')),
            http: reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(|why| why.to_string())?,
            known: Mutex::new(HashMap::new()),
        }),
        (None, Some(tokens)) => Arc::new(Tokens::read(std::path::Path::new(&tokens))?),
        _ => return Err(format!("one of --issuer or --tokens\n{HELP}")),
    };
    let mut config = Config::new(verifier);
    config.origins = flag(args, "--origins").map(|origins| origins.split(',').map(|origin| origin.trim().to_owned()).collect());
    config.audit = flag(args, "--audit").map(Into::into);
    Ok(config)
}

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let listen = flag(&args, "--listen").unwrap_or_else(|| "127.0.0.1:4719".to_owned());
    let config = match config(&args) {
        Ok(config) => config,
        Err(why) => {
            eprintln!("device-relay: {why}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(why) => {
            eprintln!("device-relay: {why}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async move {
        let listener = match tokio::net::TcpListener::bind(&listen).await {
            Ok(listener) => listener,
            Err(why) => {
                eprintln!("device-relay: {listen}: {why}");
                return ExitCode::FAILURE;
            }
        };
        match listener.local_addr() {
            Ok(addr) => println!("listening on {addr}"),
            Err(why) => eprintln!("device-relay: {why}"),
        }
        relay::serve(listener, config).await;
        ExitCode::SUCCESS
    })
}
