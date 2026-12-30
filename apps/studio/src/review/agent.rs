//! Only the configured Drive identity may register or read the review folder.
//! The agent's session stays here. Never accept a server or path from the desk.
use super::drive::{Home, Result, id};
use reqwest::{Method, blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};

pub(crate) const SIGN_IN: &str = "Sign in to Drive and Session with the same account on the home computer, then try again.";
pub(crate) const CONNECT: &str = "Connect the home computer’s Drive agent to drive.fasttrackstudio.app and try again.";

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

impl Home {
    pub fn configured() -> Result<Self> {
        #[cfg(not(test))]
        let (dir, base) = {
            let home = dirs::home_dir().ok_or(SIGN_IN)?;
            let data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(".local/share"));
            (data.join("drive-agent"), home)
        };
        #[cfg(test)]
        let (dir, base) = {
            let pair = PathBuf::from(std::env::var_os("SESSION_REVIEW_PAIR").ok_or(SIGN_IN)?);
            (pair.join("agent"), pair)
        };
        let token = dir.join("config.json");
        let config: Agent = serde_json::from_slice(&fs::read(&token).map_err(|_| SIGN_IN)?).map_err(|_| SIGN_IN)?;
        let space = id(&config.space)?.to_owned();
        let device = id(&config.device_id)?.to_owned();
        let identity = config.signed_in_as.as_deref().unwrap_or_default().to_ascii_lowercase();
        let scope = blake3::hash(format!("{device}/{space}/{identity}").as_bytes()).to_hex().to_string();
        #[cfg(not(test))]
        let (root, inputs) = (
            base.join("Session Reviews").join(&scope),
            base.join(".local/share/session/reviews").join(&scope),
        );
        #[cfg(test)]
        let (root, inputs) = (base.join("home/Renders"), base.join("private"));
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
        let identity = cfg.signed_in_as.as_deref().unwrap_or_default().to_ascii_lowercase();
        if self.space != cfg.space
            || self.album
                != blake3::hash(format!("{}/{}/{identity}", cfg.device_id, cfg.space).as_bytes())
                    .to_hex()
                    .as_str()
        {
            return Err(SIGN_IN.into());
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
            if identity.is_empty() || !crate::machines::review_identity().is_some_and(|a| a.eq_ignore_ascii_case(&identity)) {
                return Err(SIGN_IN.into());
            }
        }
        #[cfg(test)]
        {
            if cfg.node != "ws://127.0.0.1:4798/sync" || cfg.space != "fixture" {
                return Err(CONNECT.into());
            }
            cfg.token = Some(fs::read_to_string(self.token.parent().unwrap().parent().unwrap().join("token"))?);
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
        let response = self.request(Method::GET, path)?.send().map_err(|_| CONNECT)?;
        if matches!(response.status().as_u16(), 401 | 403) {
            return Err(SIGN_IN.into());
        }
        Ok(response.error_for_status().map_err(|_| CONNECT)?.json()?)
    }

    // The node can lose its reply after the agent has already committed
    // the registration. Read only that agent's registry, never write it.
    fn registered(&self, agent: &Agent, name: &str) -> Result<Option<String>> {
        let docs = self.token.parent().ok_or(CONNECT)?.join("state/docs");
        let copy = drive_native::copy_path(&docs, &drive_files::space_doc(&self.space));
        // The agent acknowledges a live write before its journal reaches disk.
        // Reopen a fresh copy on this worker, never on the UI or audio thread.
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(key) = self.read_registration(&copy, agent, name)? {
                return Ok(Some(key));
            }
            if std::time::Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::park_timeout(Duration::from_millis(500));
        }
    }

    fn read_registration(&self, copy: &std::path::Path, agent: &Agent, name: &str) -> Result<Option<String>> {
        let doc = loro::LoroDoc::new();
        if !drive_native::copies::import(&doc, copy) {
            return Err(CONNECT.into());
        }
        let mut matching = drive_files::space::locations(&doc).into_iter().filter(|l| {
            l.device == agent.device_id
                && l.storage.is_empty()
                && l.mirror_of.is_empty()
                && (if self.location.is_empty() {
                    l.name == name
                } else {
                    l.id == self.location
                })
                && std::path::Path::new(&l.path) == self.root
        });
        let Some(first) = matching.next() else { return Ok(None) };
        if matching.next().is_some() {
            return Err(MISSING.into());
        }
        Ok(Some(id(&first.id)?.into()))
    }

    pub fn prepare(&mut self, consent: Option<&str>) -> Result<()> {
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
        let status = self.get(&format!("/status?space={}", self.space))?;
        if !status["agents"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x["device"] == agent.device_id))
        {
            return Err(CONNECT.into());
        }
        let _lock = self.lock()?;
        let record = self.inputs.join("location");
        let name = format!("Session Reviews {}", &self.album[..8]);
        if record.exists() {
            self.location = id(&fs::read_to_string(record)?)?.to_string();
            if !self.root.is_dir() {
                return Err(MISSING.into());
            }
            if self.root.canonicalize()? != self.root {
                return Err(SYMLINK.into());
            }
            if self.registered(&agent, &name)?.as_deref() != Some(&self.location) {
                return Err(MISSING.into());
            }
            return Ok(());
        }
        if consent != Some(&self.space) {
            return Err("Allow the review folder first.".into());
        }
        let browse = format!("/browse/{}/{}", self.space, id(&agent.device_id)?);
        let roots = self.get(&format!("{browse}/roots"))?;
        if roots["online"] != true {
            return Err(CONNECT.into());
        }
        let mount = roots["roots"]
            .as_array()
            .ok_or(CONNECT)?
            .iter()
            .filter_map(|r| r["mount"].as_str())
            .filter(|m| !m.is_empty() && self.root.starts_with(m))
            .max_by_key(|m| m.len())
            .ok_or(CONNECT)?;
        fs::create_dir_all(&self.root)?;
        if self.root.canonicalize()? != self.root {
            return Err(SYMLINK.into());
        }
        if self.root.read_dir()?.next().is_some() {
            return Err("Choose an empty Session Reviews folder on the home computer.".into());
        }
        let path = self.root.strip_prefix(mount)?.to_str().ok_or(CONNECT)?;
        let body = json!({"root":mount,"path":path,"name":name});
        let response = self.request(Method::POST, &format!("{browse}/index"))?.json(&body).send()?;
        self.location = if response.status() == 409 {
            self.registered(&agent, &name)?.ok_or(MISSING)?
        } else {
            let answer: Value = response.error_for_status()?.json()?;
            id(answer["location"].as_str().ok_or(CONNECT)?)?.into()
        };
        let pending = self.inputs.join("location.new");
        fs::write(&pending, &self.location)?;
        fs::rename(pending, record)?;
        Ok(())
    }
}
