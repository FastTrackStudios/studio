//! The devices an agent reaches from this program (docs/mcp/devices.md):
//! the family's apps on this machine, by their control sockets' cards, and
//! the owner's apps elsewhere through relays (`--relay <url>`). And the
//! other way round, `studio link` / `ignition link`: the running app on
//! this machine made a device of a relay, answering with its own surface.
//!
//! ```text
//! ignition mcp --relay ws://100.64.0.7:4719 --relay-token-file ~/.config/fts/relay-token
//! ignition link --relay wss://devices.fasttrackstudio.app/devices --relay-token-file … [--access read|control]
//! ```
//!
//! The token is never on the command line: `--relay-token-file` (or
//! `FTS_DEVICE_TOKEN_FILE`), a file of its owner's alone.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use agent_socket::{Client, Which};
use architect_surface::{Class, Fault, Op, Surface};
use device_link::client::{RelayClient, RemoteSurface};
use device_link::{Access, Platform};
use serde_json::{Value, json};
use studio_mcp::devices::{Device, Directory, Targeted};

/// The relays to list devices from, and the token to bring.
#[derive(Debug, Clone, Default)]
pub struct Relays {
    pub urls: Vec<String>,
    token_file: Option<PathBuf>,
}

impl Relays {
    /// From `--relay <url>` (repeated) and `--relay-token-file`, else
    /// `FTS_DEVICE_RELAYS` (comma-separated) and `FTS_DEVICE_TOKEN_FILE`.
    pub fn from_args(args: &[String]) -> Relays {
        let mut urls: Vec<String> = args
            .windows(2)
            .filter(|pair| pair[0] == "--relay")
            .map(|pair| pair[1].clone())
            .collect();
        if urls.is_empty() {
            urls = std::env::var("FTS_DEVICE_RELAYS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .map(str::to_owned)
                .collect();
        }
        let token_file = args
            .windows(2)
            .find(|pair| pair[0] == "--relay-token-file")
            .map(|pair| PathBuf::from(&pair[1]))
            .or_else(|| std::env::var_os("FTS_DEVICE_TOKEN_FILE").map(PathBuf::from));
        Relays { urls, token_file }
    }

    pub fn is_empty(&self) -> bool {
        self.urls.is_empty()
    }

    /// The token, read from its file (refused if others can read it).
    pub fn token(&self) -> Result<String, String> {
        let file = self
            .token_file
            .as_ref()
            .ok_or("a relay needs the owner's token: --relay-token-file <file> (or FTS_DEVICE_TOKEN_FILE)")?;
        device_link::private_file(file)?;
        let token = std::fs::read_to_string(file).map_err(|why| format!("{}: {why}", file.display()))?;
        Ok(token.trim().to_owned())
    }
}

/// One relay, connected when first asked.
struct Relay {
    url: String,
    client: Mutex<Option<Arc<RelayClient>>>,
}

/// The devices: this machine's apps and each relay's.
pub struct Devices {
    relays: Vec<Relay>,
    token: Option<String>,
    agent: String,
    /// The ops a relay's device is reached with: the action table this
    /// program was built with.
    ops: Vec<Op>,
}

impl Devices {
    pub fn new(relays: &Relays, agent: &str, ops: Vec<Op>) -> Result<Devices, String> {
        let token = match relays.is_empty() {
            true => None,
            false => Some(relays.token()?),
        };
        Ok(Devices {
            relays: relays
                .urls
                .iter()
                .map(|url| Relay {
                    url: url.clone(),
                    client: Mutex::new(None),
                })
                .collect(),
            token,
            agent: agent.to_owned(),
            ops,
        })
    }

    fn client(&self, relay: &Relay) -> Result<Arc<RelayClient>, String> {
        let mut slot = relay.client.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = slot.as_ref() {
            return Ok(client.clone());
        }
        let client = Arc::new(RelayClient::connect(
            &relay.url,
            self.token.as_deref().unwrap_or_default(),
            &self.agent,
        )?);
        *slot = Some(client.clone());
        Ok(client)
    }
}

impl Directory for Devices {
    fn devices(&self) -> (Vec<Device>, Vec<String>) {
        let mut devices: Vec<Device> = agent_socket::running(&agent_socket::runtime_path())
            .into_iter()
            .map(|card| Device {
                id: format!("local:{}", card.pid),
                name: format!("{} on this machine (process {})", card.app, card.pid),
                platform: "desktop".into(),
                app: card.app.clone(),
                open: json!({ "folder": card.folder }),
                online: true,
                access: "control".into(),
                local: true,
                seen: 0,
                via: None,
            })
            .collect();
        let mut problems = Vec::new();
        for relay in &self.relays {
            match self.client(relay).and_then(|client| client.devices()) {
                Ok(listed) => devices.extend(listed.into_iter().map(|device| Device {
                    id: device.id,
                    name: device.name,
                    platform: device.platform.name().into(),
                    app: device.app,
                    open: device.open,
                    online: device.online,
                    access: device.access.name().into(),
                    local: false,
                    seen: device.seen,
                    via: Some(relay.url.clone()),
                })),
                Err(why) => {
                    // Dialled again on the next listing.
                    relay.client.lock().unwrap_or_else(PoisonError::into_inner).take();
                    problems.push(why);
                }
            }
        }
        (devices, problems)
    }

    fn open(&self, device: &Device) -> Result<Arc<dyn Surface>, Fault> {
        if device.local {
            let pid: u32 = device
                .id
                .trim_start_matches("local:")
                .parse()
                .map_err(|_| Fault::new(Class::NotFound, format!("{} isn't a local device", device.id)))?;
            let card = agent_socket::running(&agent_socket::runtime_path())
                .into_iter()
                .find(|card| card.pid == pid)
                .ok_or_else(|| {
                    Fault::new(Class::Unavailable, format!("process {pid} no longer answers")).with_see([studio_mcp::devices::DEVICES])
                })?;
            let client = crate::agent::connect(&Which::Socket(card.socket)).map_err(|why| Fault::new(Class::Unavailable, why))?;
            return Ok(crate::agent::surface(client));
        }
        let relay = self
            .relays
            .iter()
            .find(|relay| Some(&relay.url) == device.via.as_ref())
            .ok_or_else(|| Fault::new(Class::NotFound, format!("no relay for {}", device.id)))?;
        let client = self.client(relay).map_err(|why| Fault::new(Class::Unavailable, why))?;
        // The ops the device serves of its own (Signal's on an iPad) beside
        // the server's table: they can be described and run by name.
        let mut ops = self.ops.clone();
        let served = RemoteSurface::new(client.clone(), device.id.clone(), Vec::new()).served().ok();
        for op in served.as_ref().and_then(Value::as_array).into_iter().flatten() {
            if let Some(op) = served_op(op).filter(|op| !ops.iter().any(|known| known.name == op.name)) {
                ops.push(op);
            }
        }
        Ok(Arc::new(RemoteSurface::new(client, device.id.clone(), ops)))
    }
}

/// An op a device says it serves, read back from its JSON.
fn served_op(op: &Value) -> Option<Op> {
    let effect = serde_json::from_value(op["effect"].clone()).unwrap_or(architect_surface::Effect::Changes);
    let description = op["description"].as_str().or_else(|| op["summary"].as_str()).unwrap_or_default();
    Some(Op::new(
        op["name"].as_str()?,
        effect,
        description,
        op.get("input").cloned().unwrap_or_else(|| serde_json::json!({ "type": "object" })),
    ))
}

/// The surface `ignition mcp` runs on: the local app (if attached) and
/// every device the relays list, `studio.devices` and `studio.use_device`.
pub fn targeted(local: Option<Arc<dyn Surface>>, relays: &Relays, agent: &str) -> Result<Arc<dyn Surface>, String> {
    let base = match &local {
        Some(local) => local.clone(),
        None => crate::agent::without_app(),
    };
    let devices = Devices::new(relays, agent, base.ops().to_vec())?;
    Ok(Arc::new(Targeted::new(&*base, local, Arc::new(devices))))
}

/// This machine's name, for a device's.
pub(crate) fn host_name() -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: gethostname writes at most `len` bytes into our buffer.
    let done = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    match done == 0 {
        true => String::from_utf8_lossy(&buffer[..end]).into_owned(),
        false => "this machine".into(),
    }
}

/// What the app shows, for the relay's list: its session folder and the
/// song followed.
fn open_of(client: &Client, surface: &dyn Surface) -> Value {
    let followed = surface.call("read.get_followed_song", json!({})).unwrap_or(Value::Null);
    json!({ "folder": client.hello()["folder"], "setlist": followed["setlist"], "song": followed["song"], "windows": client.hello()["windows"].as_array().map_or(0, Vec::len) })
}

/// Why `access` doesn't let the action `run` be done; none: it does.
fn refused_run(access: Access, run: &Value) -> Option<Value> {
    let action = serde_json::from_value::<action_call::Value>(run.clone())
        .map_err(|why| why.to_string())
        .and_then(|value| actions::Action::from_value(value).map_err(|why| why.to_string()));
    match action {
        Ok(action) => {
            let effect = match action.effect() {
                actions::Effect::Reads => "reads",
                actions::Effect::Changes => "changes",
                actions::Effect::Destroys => "destroys",
            };
            device_link::gate(access, effect, "this action")
        }
        Err(why) => Some(device_link::fault("bad_call", why)),
    }
}

/// A request the surface doesn't answer (`run`, `windows`, `look`), sent
/// on to the app's control socket when `access` allows what an action does.
fn forwarded(client: Arc<Client>, access: Access) -> device_link::link::Answer {
    Arc::new(move |request: &Value| {
        if let Some(refused) = request.get("run").and_then(|run| refused_run(access, run)) {
            return Err(refused);
        }
        let mut request = request.clone();
        if let Some(fields) = request.as_object_mut() {
            fields.remove("id");
        }
        let reply = client
            .ask(request)
            .map_err(|why| device_link::fault("unavailable", format!("the app didn't answer: {why}")))?;
        match (reply.get("ok"), reply.get("refused"), reply.get("error")) {
            (Some(ok), _, _) => Ok(ok.clone()),
            (_, Some(refused), _) => Err(json!({ "class": "refused", "message": "the app refused it", "detail": refused })),
            (_, _, error) => Err(device_link::fault(
                "failed",
                error.and_then(Value::as_str).unwrap_or("no answer").to_owned(),
            )),
        }
    })
}

/// `studio link` / `ignition link`: the app running on this machine (or a
/// headless one, `--start` / `--library`) linked to a relay as a device of
/// the owner's, until stopped.
pub fn link(args: &[String]) -> Result<(), String> {
    let product = crate::launch::product().name();
    let me = product.to_lowercase();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{}", LINK_HELP.replace("{me}", &me));
        return Ok(());
    }
    let relays = Relays::from_args(args);
    let [url] = relays.urls.as_slice() else {
        return Err(format!("{me} link: one relay (--relay <url>)"));
    };
    let token = relays.token()?;
    let flag = |name: &str| args.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].clone());
    let access = match flag("--access") {
        Some(named) => Access::named(&named).ok_or_else(|| format!("--access {named}: read or control"))?,
        None => Access::Read,
    };
    let (client, _started) = crate::agent::attach(args)?;
    let surface = crate::agent::surface(client.clone());
    let host = host_name();
    let pid = client.hello()["pid"].as_u64().unwrap_or_default();
    let device = device_link::Device {
        id: format!("{}-{me}-{pid}", host.to_lowercase()),
        name: flag("--name").unwrap_or_else(|| format!("{product} on {host}")),
        platform: Platform::Desktop,
        app: product.to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        access,
        open: Value::Null,
        online: false,
        seen: 0,
    };
    eprintln!("{me} link: {} ({}), access {}, to {url}", device.name, device.id, access.name());
    let answer = device_link::link::surface_answer(surface.clone(), access, Some(forwarded(client.clone(), access)));
    let open = {
        let (client, surface) = (client.clone(), surface.clone());
        Arc::new(move || open_of(&client, &*surface))
    };
    let stop = stop_on_signal();
    device_link::link::run(url, &token, device, answer, open, stop, |event| match event {
        device_link::link::Event::Registered { .. } => eprintln!("{me} link: linked"),
        device_link::link::Event::Lost(why) => eprintln!("{me} link: lost the relay ({why}); dialling again"),
    });
    Ok(())
}

/// Set by SIGTERM or SIGINT, so `link` returns and a headless app it
/// started (`--library`) is stopped with it.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn signalled(_: libc::c_int) {
    SIGNALLED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// A flag raised when this process is asked to stop.
fn stop_on_signal() -> Arc<AtomicBool> {
    // SAFETY: the handler only stores to an atomic (async-signal-safe).
    unsafe {
        libc::signal(libc::SIGTERM, signalled as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, signalled as *const () as libc::sighandler_t);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let raised = stop.clone();
    std::thread::spawn(move || {
        while !SIGNALLED.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        raised.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    stop
}

const LINK_HELP: &str = "{me} link: the running app on this machine as a device an agent elsewhere can reach (docs/mcp/devices.md)

  {me} link --relay <ws(s)://…> --relay-token-file <file> [--access read|control] [--name <name>]
            [--socket <path> | --session <folder> | --start | --library <folder> [--setlist <id>]]

  --relay              the relay to link to (the VPS's, or one on the tailnet: device-relay --listen …)
  --relay-token-file   the owner's fts-auth token, in a file of the owner's alone (0600)
  --access             what an agent may do here: read (the default) or control (never what destroys)
  --name               what the device is called in an agent's list (default: <app> on <host>)

Agents reach it with: {me} mcp --relay <url> --relay-token-file <file>, then studio_devices and studio_use_device.
";

#[cfg(test)]
mod tests {
    use super::*;

    /// What an action does decides, whatever way it came: the most a linked
    /// device allows is changing, never destroying.
    #[test]
    fn a_linked_device_runs_only_the_actions_it_allows() {
        let refused = |access, action: Value| refused_run(access, &action).is_some();
        let remove = json!({ "action": "remove_track", "id": 1 });
        assert!(refused(Access::Read, remove.clone()) && refused(Access::Read, json!({ "action": "transport.play" })));
        assert!(!refused(Access::Control, json!({ "action": "transport.play" })));
        assert!(refused(Access::Control, json!({ "action": "no such action" })));
        let action = serde_json::from_value(remove.clone()).map(actions::Action::from_value);
        let effect = action.expect("json").expect("an action").effect();
        assert_eq!(refused(Access::Control, remove), effect == actions::Effect::Destroys);
    }
}
