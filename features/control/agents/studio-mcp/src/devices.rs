//! Which device the server runs on (docs/mcp/devices.md): the apps on this
//! machine and, through a relay, the owner's apps elsewhere (a desktop, a
//! browser tab, a phone in the foreground). [`Targeted`] is the surface the
//! server is made over: `studio.devices` lists them, `studio.use_device`
//! picks one, and every other call goes to the one picked, else to the
//! local app this server attached to.
//!
//! What a device *is* and how it's reached is the app's ([`Directory`]):
//! this module only lists, picks and forwards, over `architect-surface`.

use std::sync::{Arc, Mutex, PoisonError};

use architect_surface::{Class, Effect, Fault, Op, Retry, Surface};
use serde_json::{Value, json};

/// The op that lists the devices.
pub const DEVICES: &str = "studio.devices";
/// The op that points every later call at one device.
pub const USE_DEVICE: &str = "studio.use_device";

/// A device as the directory lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// How `studio.use_device` names it: `local:<pid>`, or the relay's id.
    pub id: String,
    pub name: String,
    /// `desktop`, `web`, `ios`, `android`.
    pub platform: String,
    /// `Ignition`, `Session`, `Signal`, `Studio`.
    pub app: String,
    /// What it shows (its setlist, song, whether it plays).
    pub open: Value,
    pub online: bool,
    /// What its owner lets an agent do there: `read` or `control`.
    pub access: String,
    /// On this machine (its control socket), not through a relay.
    pub local: bool,
    /// Seconds since 1970 it was last heard from (0: now).
    pub seen: u64,
    /// The relay it's reached through.
    pub via: Option<String>,
}

impl Device {
    pub fn to_json(&self, current: Option<&str>) -> Value {
        json!({
            "device": self.id,
            "name": self.name,
            "platform": self.platform,
            "app": self.app,
            "open": self.open,
            "online": self.online,
            "access": self.access,
            "local": self.local,
            "seen": self.seen,
            "via": self.via,
            "current": current == Some(self.id.as_str()),
        })
    }
}

/// Where devices are found and how one is reached: the app's.
pub trait Directory: Send + Sync {
    /// Every device it can find, and what it couldn't reach (a relay down).
    fn devices(&self) -> (Vec<Device>, Vec<String>);
    /// `device` as a surface to run on.
    fn open(&self, device: &Device) -> Result<Arc<dyn Surface>, Fault>;
}

/// No devices but the local app: what a server made without a directory has.
pub struct LocalOnly;

impl Directory for LocalOnly {
    fn devices(&self) -> (Vec<Device>, Vec<String>) {
        (Vec::new(), Vec::new())
    }
    fn open(&self, device: &Device) -> Result<Arc<dyn Surface>, Fault> {
        Err(Fault::new(Class::NotFound, format!("no device {}", device.id)))
    }
}

struct Chosen {
    device: Device,
    surface: Arc<dyn Surface>,
}

/// The surface the server runs on: its own two ops, and every other op of
/// `ops` sent to the device chosen, else to `local`.
pub struct Targeted {
    ops: Vec<Op>,
    local: Option<Arc<dyn Surface>>,
    directory: Arc<dyn Directory>,
    chosen: Mutex<Option<Chosen>>,
}

fn device_ops() -> Vec<Op> {
    vec![
        Op::new(
            DEVICES,
            Effect::Reads,
            "Every device an agent can reach: the apps running on this machine (local:<pid>) and, through the relays this server was given, the owner's apps elsewhere (another desktop, a browser tab, a phone in the foreground). Each with its name, platform, app, what it shows (`open`), whether it's online, what its owner lets an agent do there (`access`: read or control), and which one calls go to now (`current`). studio.use_device picks one.",
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        ),
        Op::new(
            USE_DEVICE,
            Effect::Reads,
            "Point every later call at one device (studio.devices lists them): by its id, or a word only one device matches (its name, app or platform: \"web\", \"Chrome\", \"ios\"). `device: null` points back at the app this server attached to on this machine. A device that goes offline keeps being chosen: its calls say so until it's back.",
            json!({ "type": "object", "properties": { "device": { "type": ["string", "null"] } }, "required": ["device"], "additionalProperties": false }),
        ),
    ]
}

impl Targeted {
    /// Over `local` (the app attached to, if any), with every op `base`
    /// has (the action table this server knows), devices from `directory`.
    pub fn new(base: &dyn Surface, local: Option<Arc<dyn Surface>>, directory: Arc<dyn Directory>) -> Targeted {
        let mut ops = device_ops();
        ops.extend(base.ops().iter().filter(|op| op.name != DEVICES && op.name != USE_DEVICE).cloned());
        Targeted {
            ops,
            local,
            directory,
            chosen: Mutex::new(None),
        }
    }

    fn current(&self) -> Option<String> {
        self.chosen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|chosen| chosen.device.id.clone())
    }

    fn target(&self) -> Result<Arc<dyn Surface>, Fault> {
        if let Some(chosen) = self.chosen.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            return Ok(chosen.surface.clone());
        }
        self.local.clone().ok_or_else(|| {
            Fault::new(
                Class::NotFound,
                "no app is attached on this machine and no device is chosen: pick one with studio.use_device",
            )
            .with_see([DEVICES, USE_DEVICE])
            .with_retry(Retry::AfterReading)
        })
    }

    fn list(&self) -> Value {
        let (devices, problems) = self.directory.devices();
        let current = self.current();
        json!({
            "devices": devices.iter().map(|device| device.to_json(current.as_deref())).collect::<Vec<_>>(),
            "current": current.unwrap_or_else(|| if self.local.is_some() { "local".into() } else { "none".into() }),
            "unreachable": problems,
        })
    }

    fn choose(&self, args: &Value) -> Result<Value, Fault> {
        let Some(wanted) = args.get("device").filter(|wanted| !wanted.is_null()) else {
            self.chosen.lock().unwrap_or_else(PoisonError::into_inner).take();
            return Ok(json!({ "device": "local", "attached": self.local.is_some() }));
        };
        let wanted = wanted
            .as_str()
            .ok_or_else(|| Fault::bad_arguments(USE_DEVICE, "device is a string or null"))?;
        let (devices, problems) = self.directory.devices();
        let device = pick(&devices, wanted).map_err(|fault| {
            if problems.is_empty() {
                fault
            } else {
                fault.with_detail(json!({ "unreachable": problems }))
            }
        })?;
        let surface = self.directory.open(&device)?;
        let answer = device.to_json(Some(&device.id));
        *self.chosen.lock().unwrap_or_else(PoisonError::into_inner) = Some(Chosen { device, surface });
        Ok(answer)
    }
}

/// The one device `wanted` names: its id, else the one device (online
/// first) whose name, app or platform it matches.
pub fn pick(devices: &[Device], wanted: &str) -> Result<Device, Fault> {
    if let Some(device) = devices.iter().find(|device| device.id == wanted) {
        return Ok(device.clone());
    }
    let word = wanted.to_lowercase();
    let matches: Vec<&Device> = devices
        .iter()
        .filter(|device| device.name.to_lowercase().contains(&word) || device.app.to_lowercase() == word || device.platform == word)
        .collect();
    let online: Vec<&Device> = matches.iter().copied().filter(|device| device.online).collect();
    match (matches.as_slice(), online.as_slice()) {
        ([one], _) | (_, [one]) => Ok((*one).clone()),
        ([], _) => Err(Fault::new(Class::NotFound, format!("no device is {wanted}"))
            .with_see([DEVICES])
            .with_retry(Retry::AfterReading)),
        (many, _) => Err(Fault::new(
            Class::BadCall,
            format!(
                "{} devices match {wanted}: name one by its id ({})",
                many.len(),
                many.iter().map(|device| device.id.as_str()).collect::<Vec<_>>().join(", ")
            ),
        )
        .with_see([DEVICES])
        .with_retry(Retry::AfterReading)),
    }
}

impl Surface for Targeted {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = match self.op(op) {
            Ok(found) => found.name.clone(),
            // An op only the chosen device serves (Signal's own on an
            // iPad): the device knows it, and says so when it doesn't.
            Err(_) if self.current().is_some() && op.contains('.') => return self.target()?.call(op, args),
            Err(fault) => return Err(fault),
        };
        match name.as_str() {
            DEVICES => Ok(self.list()),
            USE_DEVICE => self.choose(&args),
            _ => self.target()?.call(&name, args),
        }
    }

    fn begin_group(&self, label: &str) -> Result<(), Fault> {
        self.target()?.begin_group(label)
    }

    fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
        self.target()?.end_group(label, keep)
    }

    fn subscribe(&self, op: &str, args: Value) -> Result<architect_surface::Subscription, Fault> {
        let name = self.op(op)?.name.clone();
        self.target()?.subscribe(&name, args)
    }
}

/// The two ops in every set a session starts with, when the surface has them.
pub fn offer(sets: &mut [architect_mcp::ToolSet], starting: &[&str], surface: &dyn Surface) {
    if surface.op(DEVICES).is_err() {
        return;
    }
    for set in sets.iter_mut().filter(|set| starting.contains(&set.name.as_str())) {
        for op in [DEVICES, USE_DEVICE] {
            if !set.ops.iter().any(|named| named == op) {
                set.ops.push(op.to_owned());
            }
        }
    }
}
