//! Only the configured Drive identity may use the review folder.
//! The agent's session stays here. Never accept a server or path from the desk.
use super::drive::{Home, Result, id};
use reqwest::{Method, blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::Value;
use std::{fs, path::PathBuf, time::Duration};

pub(crate) const SIGN_IN: &str = "Sign in to Drive and Session with the same account on the home computer, then try again.";
pub(crate) const OFFLINE: &str = "Start the Drive review agent on the home computer to bring its review folder online.";
pub(crate) const PROTECTION: &str =
    "In Drive on the home computer, turn on “Stays on this computer” for the review folder before sending a mix.";
pub(crate) const CONNECT: &str = "To send a mix, set up the home computer’s Drive review agent in Devices & Sharing.";

#[derive(Deserialize)]
struct Agent {
    space: String,
    device_id: String,
    node: String,
    signed_in_as: Option<String>,
    token: Option<String>,
}

#[cfg(not(test))]
pub(super) const SITE: &str = "https://fasttrackstudio.app";
#[cfg(test)]
pub(super) const SITE: &str = "https://localhost:4799";

pub(super) const MISSING: &str = "Restore the Session Reviews folder in Drive on the home computer, then try again.";
pub(super) const SYMLINK: &str = "Use a real Session Reviews folder on the home computer, not a symbolic link.";

#[derive(Deserialize)]
struct Provider {
    node: String,
    device_id: String,
    space: String,
    location: String,
    root: PathBuf,
}

fn settings() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(dirs::home_dir().ok_or(CONNECT)?.join(".config")))
}

pub(crate) fn descriptor() -> Result<PathBuf> {
    let folder = settings()?;
    match fs::read_to_string(folder.join("session/review-agent")) {
        Ok(value) => Ok(PathBuf::from(value.trim())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(folder.join("drive/reviews/agent.json")),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn choose(value: &str) -> Result<()> {
    let path = PathBuf::from(value.trim());
    if !path.is_absolute() || path.file_name().and_then(|v| v.to_str()) != Some("agent.json") {
        return Err(CONNECT.into());
    }
    let _: Provider = serde_json::from_slice(&fs::read(&path)?)?;
    let folder = settings()?.join("session");
    fs::create_dir_all(&folder)?;
    let temporary = folder.join(uuid::Uuid::new_v4().to_string());
    fs::write(&temporary, value.trim())?;
    fs::rename(temporary, folder.join("review-agent"))?;
    Ok(())
}

fn verified(status: &Value, device: &str, location: &str) -> Result<()> {
    let agents = status["agents"].as_array().ok_or(OFFLINE)?;
    let agent = agents.iter().find(|a| a["device"] == device).ok_or(OFFLINE)?;
    let has = |entry: &Value, cap: &str| {
        entry["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|value| value == cap))
    };
    let protected = &status["protected_location"];
    if !has(status, "stay-home")
        || !status["iroh_endpoint"].as_str().is_some_and(|v| !v.trim().is_empty())
        || protected["device"] != device
        || protected["id"] != location
        || !["provide", "stay-home", "stay-home-only"].iter().all(|cap| has(agent, cap))
    {
        return Err(PROTECTION.into());
    }
    Ok(())
}

impl Home {
    pub fn configured() -> Result<Self> {
        #[cfg(not(test))]
        let (dir, base) = (descriptor()?.parent().ok_or(CONNECT)?.to_owned(), dirs::home_dir().ok_or(CONNECT)?);
        #[cfg(test)]
        let (dir, base) = {
            let pair = PathBuf::from(std::env::var_os("SESSION_REVIEW_PAIR").ok_or(SIGN_IN)?);
            (pair.join("agent"), pair)
        };
        let token = dir.join("config.json");
        let provider = provider(&token)?;
        let config: Agent = serde_json::from_slice(&fs::read(&token).map_err(|_| SIGN_IN)?).map_err(|_| SIGN_IN)?;
        let space = id(&provider.space)?.to_owned();
        let scope = scope(&config, &provider)?;
        let root = provider.root;
        #[cfg(not(test))]
        let inputs = base.join(".local/share/session/reviews").join(&scope);
        #[cfg(test)]
        let inputs = base.join("private");
        if inputs.starts_with(&root) || token.starts_with(&root) {
            return Err(CONNECT.into());
        }
        let catalog = inputs.join("catalog.json");
        let location = fs::read_to_string(inputs.join("location")).unwrap_or_default();
        let home = Self {
            root,
            inputs,
            location,
            space,
            album: scope,
            title: "Mix review".into(),
            artist: None,
            artwork: None,
            token,
            catalog,
            cache: Default::default(),
        };
        home.credentials()?;
        fs::create_dir_all(&home.inputs)?;
        Ok(home)
    }

    fn credentials(&self) -> Result<(Agent, String)> {
        let mut cfg: Agent = serde_json::from_slice(&fs::read(&self.token).map_err(|_| SIGN_IN)?).map_err(|_| SIGN_IN)?;
        let source = provider(&self.token)?;
        if self.space != cfg.space
            || self.album != scope(&cfg, &source)?
            || self.root != source.root
            || (!self.location.is_empty() && self.location != source.location)
        {
            return Err(CONNECT.into());
        }
        #[cfg(not(test))]
        {
            if !matches!(
                cfg.node.as_str(),
                "wss://drive.fasttrackstudio.app/sync"
                    | "wss://drive.fasttrackstudio.app/studio/api/sync"
                    | "wss://fasttrackstudio.app/studio/api/sync"
            ) {
                return Err(CONNECT.into());
            }
            let identity = cfg.signed_in_as.as_deref().unwrap_or_default();
            if identity.is_empty() || !crate::machines::review_identity().is_some_and(|a| a.eq_ignore_ascii_case(identity)) {
                return Err(SIGN_IN.into());
            }
        }
        #[cfg(test)]
        {
            if cfg.node != "ws://127.0.0.1:4798/sync" || cfg.space != "fixture" {
                return Err(CONNECT.into());
            }
        }
        let token = cfg.token.take().filter(|s| !s.trim().is_empty()).ok_or(SIGN_IN)?;
        Ok((cfg, token))
    }

    pub(super) fn request(&self, method: Method, path: &str) -> Result<reqwest::blocking::RequestBuilder> {
        let (_, token) = self.credentials()?;
        #[cfg(not(test))]
        let base = "https://drive.fasttrackstudio.app/studio/api";
        #[cfg(test)]
        let base = "https://localhost:4799/studio/api";
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(35));
        #[cfg(test)]
        let client = client.add_root_certificate(reqwest::Certificate::from_pem(&fs::read(self.inputs.join("ca.pem"))?)?);
        Ok(client.build()?.request(method, format!("{base}{path}")).bearer_auth(token.trim()))
    }

    fn get(&self, path: &str) -> Result<Value> {
        let response = self.request(Method::GET, path)?.send().map_err(|_| OFFLINE)?;
        if matches!(response.status().as_u16(), 401 | 403) {
            return Err(SIGN_IN.into());
        }
        if response.status() != 200 {
            return Err(OFFLINE.into());
        }
        Ok(response.json()?)
    }

    pub(super) fn online(&self) -> Result<()> {
        let (agent, _) = self.credentials()?;
        let orgs = self.get("/orgs")?;
        if orgs["signed_in"] != true || !orgs["orgs"].as_array().is_some_and(|a| a.iter().any(|x| *x == self.space)) {
            return Err(SIGN_IN.into());
        }
        #[cfg(not(test))]
        if !orgs["who"]
            .as_str()
            .is_some_and(|who| !who.is_empty() && agent.signed_in_as.as_ref().is_some_and(|a| a.eq_ignore_ascii_case(who)))
        {
            return Err(SIGN_IN.into());
        }
        let location = provider(&self.token)?.location;
        let status = self.get(&format!("/status?space={}&location={}", id(&agent.space)?, id(&location)?))?;
        verified(&status, &agent.device_id, &location)
    }

    pub fn prepare(&mut self, consent: Option<&str>) -> Result<()> {
        self.online()?;
        let _lock = self.lock()?;
        let location = provider(&self.token)?.location;
        if self.location.is_empty() {
            if consent != Some(&self.space) {
                return Err("Allow the review folder first.".into());
            }
            let pending = self.inputs.join("location.new");
            fs::write(&pending, &location)?;
            fs::rename(pending, self.inputs.join("location"))?;
            self.location = location;
        }
        Ok(())
    }
}

fn provider(config: &std::path::Path) -> Result<Provider> {
    let file = config.with_file_name("agent.json");
    let p: Provider = serde_json::from_slice(&fs::read(file).map_err(|_| CONNECT)?).map_err(|_| CONNECT)?;
    if !p.root.is_absolute() || !p.root.is_dir() {
        return Err(MISSING.into());
    }
    if p.root.canonicalize()? != p.root {
        return Err(SYMLINK.into());
    }
    Ok(p)
}

fn scope(a: &Agent, p: &Provider) -> Result<String> {
    if a.device_id != p.device_id || a.space != p.space || a.node != p.node {
        return Err(CONNECT.into());
    }
    let identity = a
        .signed_in_as
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or(SIGN_IN)?
        .to_ascii_lowercase();
    let key = (id(&p.device_id)?, id(&p.space)?, id(&p.location)?, &p.root, identity);
    Ok(blake3::hash(&serde_json::to_vec(&key)?).to_hex().to_string())
}

#[test]
fn only_the_selected_provider_can_serve_the_mix() {
    use serde_json::json;
    let ok = json!({"capabilities":["stay-home"],"iroh_endpoint":"online",
        "protected_location":{"id":"folder","device":"home"},
        "agents":[{"device":"home","capabilities":["provide","stay-home","stay-home-only"]}]});
    assert!(verified(&ok, "home", "folder").is_ok());
    assert_eq!(verified(&ok, "other", "folder").unwrap_err().to_string(), OFFLINE);
    assert!(verified(&ok, "home", "other").is_err());
    for key in [
        "/capabilities",
        "/iroh_endpoint",
        "/protected_location",
        "/protected_location/device",
        "/protected_location/id",
        "/agents/0/capabilities/0",
        "/agents/0/capabilities/1",
        "/agents/0/capabilities/2",
    ] {
        let mut status = ok.clone();
        *status.pointer_mut(key).unwrap() = Value::Null;
        assert_eq!(verified(&status, "home", "folder").unwrap_err().to_string(), PROTECTION, "{key}");
    }
    let mut status = ok;
    status["iroh_endpoint"] = json!(" ");
    assert!(verified(&status, "home", "folder").is_err());
}

pub(crate) fn problem(reason: &str) -> &'static str {
    [CONNECT, SIGN_IN, MISSING, SYMLINK, OFFLINE, PROTECTION]
        .into_iter()
        .find(|msg| *msg == reason)
        .unwrap_or("Check Drive and reopen the review panel.")
}

#[test]
fn a_missing_provider_gives_the_phone_and_home_the_same_setup_step() {
    let dir = tempfile::tempdir().unwrap();
    let Err(error) = provider(&dir.path().join("config.json")) else {
        panic!("unexpected provider")
    };
    assert_eq!(problem(&error.to_string()), CONNECT);
    assert_eq!(problem(PROTECTION), PROTECTION);
    assert_eq!(problem(OFFLINE), OFFLINE);
}
