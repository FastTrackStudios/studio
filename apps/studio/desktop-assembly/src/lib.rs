//! Names what the app is made of: a person's copy of the project (the Loro
//! document, `project-document`) and the carriers the copies talk over: the
//! app's own between its processes, a Unix socket behind a per-session pass
//! (`socket-carrier`: [`local_network`], and who hosts a session folder,
//! [`claim_folder`]); and the loopback relay on 127.0.0.1 the in-process
//! tests and the showcase use. Each carrier is wrapped in `Traced` once,
//! here. The lights' link between machines (`lan-carrier`,
//! [`lights_link`]): a relay on the local network a phone joins with the
//! pass shown on this machine. And what draws lighting items' pictures in the arrangement
//! ([`item_pictures`]).

pub mod drums;
pub mod effects;
pub mod import;
pub mod remote;
pub mod rig;
mod sampler;
pub mod signal;
pub mod video;

use std::{
    io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use architect::Traced;
use carrier::{CarrierRef, PeerId};
use project::ProjectRef;
use project_document::ProjectDocument;
use sync::SharedDocumentRef;

/// One copy of the project, as the project and as a shared document: one object.
pub struct ProjectCopy {
    pub project: ProjectRef,
    pub shared: SharedDocumentRef,
}

/// A local window already at the engine's version.
pub fn local_copy(copy: loro_project::LoroProject, peer: u64, apart: bool) -> ProjectCopy {
    let document = Arc::new(Traced(ProjectDocument::local(copy, peer, apart)));
    ProjectCopy {
        project: document.clone(),
        shared: document,
    }
}

/// A new, empty copy of the project. `peer` is its author's
/// ([`session::Author::peer`]): undo takes back that author's steps only.
pub fn copy(peer: u64) -> ProjectCopy {
    let document = Arc::new(Traced(ProjectDocument::new(peer)));
    ProjectCopy {
        project: document.clone(),
        shared: document,
    }
}

/// A window's copy: [`copy`], reading what arrives from elsewhere on a
/// thread of its own, so the window's frames never wait for a read
/// (`ProjectDocument::read_apart`; `Project::latest` answers at once).
pub fn copy_reading_apart(peer: u64) -> ProjectCopy {
    let document = ProjectDocument::new(peer);
    document.read_apart(peer);
    let document = Arc::new(Traced(document));
    ProjectCopy {
        project: document.clone(),
        shared: document,
    }
}

/// Where a session's copies meet: a relay on 127.0.0.1, at a free port.
pub type Relay = loopback_carrier::Relay;

/// What's in flight between a relay and its peers in one process (tests).
pub type Traffic = loopback_carrier::Traffic;

/// Host a session: a relay on a free port of 127.0.0.1.
pub fn host() -> io::Result<Relay> {
    Relay::start()
}

/// The same, counting what's in flight in `traffic`.
pub fn host_counted(traffic: Traffic) -> io::Result<Relay> {
    Relay::start_counted(traffic)
}

/// `peer`'s carrier to the session at `addr` (127.0.0.1 only). Dropping it is leaving.
pub fn join(addr: SocketAddr, peer: u64) -> io::Result<CarrierRef> {
    Ok(Arc::new(Traced(loopback_carrier::join(addr, PeerId(peer))?)))
}

/// The same, counting what's in flight in `traffic`.
pub fn join_counted(addr: SocketAddr, peer: u64, traffic: Traffic) -> io::Result<CarrierRef> {
    Ok(Arc::new(Traced(loopback_carrier::join_counted(addr, PeerId(peer), traffic)?)))
}

/// Sessions on this machine: sharing starts a relay on 127.0.0.1, connecting
/// joins one at an invite's address (127.0.0.1 only). What a session host
/// (the engine's, a window's) shares and connects over.
pub fn network() -> Arc<dyn carrier::Network> {
    Arc::new(loopback_carrier::LoopbackNetwork::new(|carrier| -> CarrierRef {
        Arc::new(Traced(carrier))
    }))
}

// ── between the app's processes ─────────────────────────────────────────

fn traced(carrier: socket_carrier::SocketCarrier) -> CarrierRef {
    Arc::new(Traced(carrier))
}

/// Sessions between this user's processes on this machine: sharing starts
/// a relay on a Unix socket in the user's private runtime folder, behind a
/// pass minted for the session; connecting goes through that door with the
/// pass (this process's own, else the host's ticket's). Binds no port.
#[derive(Clone)]
pub struct LocalNetwork(Arc<socket_carrier::SocketNetwork>);

impl LocalNetwork {
    /// The network, for a session host.
    pub fn network(&self) -> Arc<dyn carrier::Network> {
        self.0.clone()
    }

    /// A session this process joined being stopped by its host.
    pub fn host_gone(&self) -> HostGone {
        HostGone(self.0.host_gone())
    }

    /// Start the relay the next share uses, before anything is shared: its
    /// socket answers from now on, so a session folder's lock can name it
    /// before the folder is opened.
    ///
    /// # Errors
    /// The relay couldn't start.
    pub fn ready_to_share(&self) -> Result<PathBuf, carrier::CarrierError> {
        self.0.ready_to_share()
    }

    /// The readied relay won't be shared: it stops.
    pub fn not_sharing(&self) {
        self.0.not_sharing();
    }

    /// Where this process's engine plays, for the apps that join its
    /// session: a relay of its own, `me` in it (`SocketNetwork::share_clock`).
    ///
    /// # Errors
    /// The process has one already, or it couldn't start.
    pub fn share_clock(&self, me: PeerId) -> Result<carrier::Shared, carrier::CarrierError> {
        self.0.share_clock(me)
    }

    /// The clock of the process whose session `invite` is to.
    ///
    /// # Errors
    /// It has none, or not yet.
    pub fn connect_clock(&self, invite: &carrier::Invite, me: PeerId) -> Result<CarrierRef, carrier::CarrierError> {
        self.0.connect_clock(invite, me)
    }
}

/// The app's network, in the user's runtime folder.
///
/// # Errors
/// The runtime folder can't be made, or isn't private to this user.
pub fn local_network() -> Result<LocalNetwork, String> {
    socket_carrier::SocketNetwork::new(traced)
        .map(|network| LocalNetwork(Arc::new(network)))
        .map_err(|why| format!("the session's door: {why}"))
}

/// The same, in `folder` (private already): a test's own runtime folder.
pub fn local_network_in(folder: &Path) -> LocalNetwork {
    LocalNetwork(Arc::new(socket_carrier::SocketNetwork::in_folder(
        folder.to_path_buf(),
        socket_carrier::Traffic::default(),
        traced,
    )))
}

/// What a window shares and connects over: [`local_network`]; or, when the
/// runtime folder can't be had, the same network on that folder, whose
/// sharing is refused with the reason. A window never falls back to a port.
pub fn window_network() -> Arc<dyn carrier::Network> {
    match local_network() {
        Ok(network) => network.network(),
        Err(_) => Arc::new(socket_carrier::SocketNetwork::in_folder(
            socket_carrier::door::runtime_path(),
            socket_carrier::Traffic::default(),
            traced,
        )),
    }
}

/// Raised once, when a host stops a session under a joined window.
#[derive(Clone)]
pub struct HostGone(socket_carrier::HostGone);

impl HostGone {
    pub fn is_raised(&self) -> bool {
        self.0.is_raised()
    }

    /// Wait for it, for at most `bound` (none: as long as it takes). False
    /// when the bound passed first.
    pub fn wait(&self, bound: Option<Duration>) -> bool {
        self.0.wait(bound)
    }
}

/// Whoever hosts a session folder: their process and their relay's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderHost {
    pub pid: u32,
    pub socket: PathBuf,
}

impl From<socket_carrier::lock::Holder> for FolderHost {
    fn from(holder: socket_carrier::lock::Holder) -> FolderHost {
        FolderHost {
            pid: holder.pid,
            socket: holder.socket,
        }
    }
}

/// Who hosts `folder` now, if a live host does (its socket answers).
pub fn folder_host(folder: &Path) -> Option<FolderHost> {
    socket_carrier::lock::hosted(folder).map(FolderHost::from)
}

/// Who had `folder` open and is closing it, if someone is: not to be joined
/// any more, and the folder isn't free yet.
pub fn folder_closing(folder: &Path) -> Option<FolderHost> {
    socket_carrier::lock::closing(folder).map(FolderHost::from)
}

/// Wait until whoever is closing `folder` has let go of it and its process
/// is gone, for at most `within`: `waiting` hears who, once, if it takes
/// longer than a moment. False when it's still closing after that.
pub fn until_folder_closed(folder: &Path, within: Duration, waiting: impl FnOnce(&FolderHost)) -> bool {
    socket_carrier::lock::until_closed(folder, within, |holder| waiting(&holder.clone().into()))
}

/// This process's hold on a session folder: dropping it lets the folder go.
pub struct FolderLock {
    lock: socket_carrier::lock::HostLock,
    /// Taken over from a host whose process had stopped.
    pub took_over: Option<FolderHost>,
}

impl FolderLock {
    /// This process begins to close: nobody joins it any more, and who
    /// starts on the folder waits until it's let go of.
    pub fn closing(&self) {
        self.lock.closing();
    }
}

/// What starting to host a session folder came to.
pub enum FolderClaim {
    /// This process hosts it.
    Host(FolderLock),
    /// Another does: join them.
    Join(FolderHost),
}

/// Host `folder` with the relay at `socket` (listening already), unless a
/// live host has it. A lock left by a host that stopped is taken over.
///
/// # Errors
/// The folder can't be written.
pub fn claim_folder(folder: &Path, socket: &Path) -> io::Result<FolderClaim> {
    Ok(match socket_carrier::lock::claim(folder, socket)? {
        socket_carrier::lock::Claim::Host(lock) => {
            let took_over = lock.took_over.clone().map(FolderHost::from);
            FolderClaim::Host(FolderLock { lock, took_over })
        }
        socket_carrier::lock::Claim::Join(holder) => FolderClaim::Join(holder.into()),
    })
}

/// Item `item`'s picture in the arrangement, from the show it's drawn from
/// and (the show's key, the item's key); none for an item that has none.
pub type PictureMaker = dyn Fn(Arc<project::ProjectState>, item::ItemId, (u64, u64)) -> Option<arrangement_canvas::Picture> + Send + Sync;

/// What draws lighting, video and image items in the arrangement as what
/// they show (#1144). A lighting item: its colour strip and each of its
/// lanes' own, worked out by the engine's evaluator on `lighting-pictures`'
/// workers (threads of their own) and handed to the canvas in tiles. A
/// video: its frames, read by the system's decoder and kept beside its
/// peaks; an image: itself (`media-pictures`). Their files are found in
/// `folder`, the open song's. One for a window.
#[must_use]
pub fn item_pictures(folder: impl Fn() -> Option<PathBuf> + Send + Sync + 'static) -> Arc<PictureMaker> {
    // layout:allow(static) one reader of files for every window: two would write a video's stills over each other's
    static FILES: std::sync::OnceLock<Option<media_pictures::Pictures>> = std::sync::OnceLock::new();
    let pictures = lighting_pictures::Pictures::new();
    let files = FILES
        .get_or_init(|| media_pictures::Pictures::new(Arc::new(system_video_decoder::SystemDecoder::new())).ok())
        .clone();
    Arc::new(move |show, item, keys| {
        let found = show.items.get(item)?;
        if found.kind != lighting_item::KIND {
            let picture = files.as_ref()?.picture(found, &folder()?)?;
            return Some(arrangement_canvas::Picture::Film(Arc::new(Stills(picture))));
        }
        let lanes = lighting_item::LightingItem::from_data(&found.data)
            .map(|lights| lights.lanes)
            .unwrap_or_default();
        let picture = pictures.picture(show, item, keys)?;
        // One lane is the whole.
        let apart = lanes.iter().filter(|_| lanes.len() > 1);
        let apart = apart.map(|lane| Arc::new(Strip(picture.layer(lane.id))) as Arc<dyn arrangement_canvas::Tiles>);
        let apart = apart.collect();
        Some(arrangement_canvas::Picture::Strip(Arc::new(Strip(picture)), apart))
    })
}

/// What the image at `path` is, for an item of it.
///
/// # Errors
/// Why it can't be read.
pub fn image_info(path: &Path) -> Result<image_item::ImageInfo, String> {
    media_pictures::info(path)
}

/// A video's or an image's stills, as the canvas asks for them.
struct Stills(media_pictures::Picture);

impl arrangement_canvas::Film for Stills {
    fn key(&self) -> u64 {
        self.0.key()
    }

    fn aspect(&self) -> Result<f64, bool> {
        self.0.aspect().ok_or_else(|| !self.0.never())
    }

    fn still(&self, into: f64, every: f64, tall: f64) -> arrangement_canvas::Still {
        match self.0.still(into, every, tall) {
            media_pictures::Still::Made(image) => arrangement_canvas::Still::Made(image),
            media_pictures::Still::Meanwhile(image) => arrangement_canvas::Still::Meanwhile(image),
            media_pictures::Still::Waiting => arrangement_canvas::Still::Waiting,
            media_pictures::Still::Never => arrangement_canvas::Still::Never,
        }
    }

    fn moving_fps(&self) -> f64 {
        self.0.moving_fps()
    }
}

/// A lighting item's colour strip, as the canvas asks for its tiles.
struct Strip(lighting_pictures::Picture);

impl arrangement_canvas::Tiles for Strip {
    fn key(&self) -> u64 {
        self.0.key() ^ self.0.version().rotate_left(17)
    }

    fn columns(&self) -> usize {
        lighting_pictures::TILE
    }

    fn tile(&self, level: i32, n: usize) -> Option<(lighting_pictures::ImageData, bool)> {
        self.0.tile(level, n)
    }

    fn moving_fps(&self) -> f64 {
        lighting_pictures::MOVING_FPS
    }

    fn frame(&self, frame: u64) -> Option<(lighting_pictures::ImageData, bool)> {
        self.0.frame(frame)
    }
}

// ── the songs and setlists in two folders ───────────────────────────────

/// The setlist store over `songs` and `setlists` (`setlist-files`).
#[must_use]
pub fn setlist_store(songs: PathBuf, setlists: PathBuf) -> impl setlist::SetlistStore {
    setlist_files::FolderStore::new(setlist_files::Folders { songs, setlists })
}

// ── the platform ────────────────────────────────────────────────────────

/// This platform's audio session: AVAudioSession on iOS; none to set on a
/// desktop.
#[must_use]
pub fn audio_session() -> audio_session::AudioSessionRef {
    #[cfg(target_os = "ios")]
    return Arc::new(audio_session_ios::IosAudioSession);
    #[cfg(not(target_os = "ios"))]
    Arc::new(audio_session_none::NoAudioSession)
}

/// Whether the person at this machine asked it for less motion: what this
/// returns answers now, each time it's called.
#[must_use]
pub fn less_motion() -> impl Fn() -> bool + Clone + 'static {
    let motion = system_motion::Motion::of_this_system();
    move || motion.less()
}

// ── between machines: the lights' link ──────────────────────────────────

/// The port the lights' link listens on unless told another.
pub const LIGHTS_PORT: u16 = lan_carrier::PORT;

/// This machine's lights, open to a controller on the local network: the
/// relay (dropping it closes the link), this machine's own carrier into it
/// as `me`, and the pass a controller types, as a screen shows it.
pub struct LightsLink {
    pub relay: lan_carrier::Relay,
    pub carrier: CarrierRef,
    pub pass: String,
    pub port: u16,
}

/// Replace the show pass without exposing it or losing the old one on write failure.
pub fn renew_pass(path: &Path) -> io::Result<()> {
    let part = path.with_extension(format!("{}.part", std::process::id()));
    lan_carrier::Pass::mint()?.keep(&part)?;
    std::fs::rename(part, path)
}

/// Open the lights' link on `port` of every address of this machine (the
/// local network's only), behind the pass kept at `pass_file` (minted
/// there, `0600`, the first time).
///
/// # Errors
/// The pass can't be kept, the port can't be had, or this machine's own
/// peer isn't let in.
pub fn lights_link(pass_file: &Path, port: u16, me: PeerId) -> io::Result<LightsLink> {
    let pass = lan_carrier::Pass::load_or_mint(pass_file)?;
    let relay = lan_carrier::Relay::start(SocketAddr::from(([0, 0, 0, 0], port)), pass.clone())?;
    let port = relay.addr().port();
    let own = lan_carrier::Link::open_joined(&format!("127.0.0.1:{port}"), me, pass.clone(), std::time::Duration::from_secs(5))
        .map_err(|why| io::Error::other(why.to_string()))?;
    Ok(LightsLink {
        relay,
        carrier: Arc::new(Traced(own)),
        pass: pass.reveal(),
        port,
    })
}

/// A phone's link to the lights machine (it drives that machine's
/// Ignition): its carrier, and how it stands.
#[derive(Clone)]
pub struct LightsDial {
    link: lan_carrier::Link,
}

impl LightsDial {
    /// The carrier the Ignition link runs over.
    #[must_use]
    pub fn carrier(&self) -> CarrierRef {
        Arc::new(Traced(self.link.clone()))
    }

    /// Why it isn't joined, in a few words; none while it is.
    #[must_use]
    pub fn trouble(&self) -> Option<String> {
        match self.link.state() {
            lan_carrier::LinkState::Up => None,
            lan_carrier::LinkState::Connecting { failed: 0, .. } => Some("connecting".to_owned()),
            lan_carrier::LinkState::Connecting { why, .. } => Some(why.unwrap_or_else(|| "connecting".to_owned())),
            lan_carrier::LinkState::Refused(_) => Some("the pass isn't this machine's".to_owned()),
        }
    }

    /// Whether the lights machine turned the pass away (no more tries).
    #[must_use]
    pub fn refused(&self) -> bool {
        matches!(self.link.state(), lan_carrier::LinkState::Refused(_))
    }

    /// Dial again now.
    pub fn retry(&self) {
        self.link.retry();
    }
}

/// The lights machine at `address` (`voyager.local`, or with `:port`),
/// joined as `me` with `pass` as typed, rejoined whenever the network
/// drops.
///
/// # Errors
/// The pass isn't one (the words), or no thread to dial from.
pub fn dial_lights(address: &str, me: u64, pass: &str) -> Result<LightsDial, String> {
    let pass = lan_carrier::Pass::parse(pass).map_err(|why| why.to_string())?;
    let address = if address.contains(':') {
        address.trim().to_owned()
    } else {
        format!("{}:{}", address.trim(), lan_carrier::PORT)
    };
    let link = lan_carrier::Link::open(&address, PeerId(me), pass).map_err(|why| why.to_string())?;
    Ok(LightsDial { link })
}

/// The pass kept at `pass_file` (minted there, `0600`, the first time):
/// what a link on this machine is dialled with.
///
/// # Errors
/// It can't be read or kept.
pub fn link_pass(pass_file: &Path) -> io::Result<String> {
    lan_carrier::Pass::load_or_mint(pass_file).map(|pass| pass.reveal())
}

/// Whether `typed` is a lights pass (the words why not).
///
/// # Errors
/// It isn't.
pub fn check_lights_pass(typed: &str) -> Result<(), String> {
    lan_carrier::Pass::parse(typed).map(drop).map_err(|why| why.to_string())
}

/// `typed`, another machine's pass, kept at `pass_file` (`0600`).
///
/// # Errors
/// It isn't a pass, or can't be kept (the words).
pub fn keep_lights_pass(typed: &str, pass_file: &Path) -> Result<(), String> {
    let pass = lan_carrier::Pass::parse(typed).map_err(|why| why.to_string())?;
    pass.keep(pass_file).map_err(|why| format!("the pass isn't kept: {why}"))
}

/// A new pass kept at `pass_file`: every controller that had the old one
/// is turned away from the next start on.
///
/// # Errors
/// It can't be written.
pub fn new_lights_pass(pass_file: &Path) -> io::Result<String> {
    let pass = lan_carrier::Pass::mint()?;
    pass.keep(pass_file)?;
    Ok(pass.reveal())
}

/// Songs prepared by the golden template, over `project` (hearing its
/// audio from `media`): what Studio prepares, recolours and writes guides
/// with. An engine has none of it (`song-template`).
#[must_use]
pub fn song_template(project: ProjectRef, media: media::MediaStoreRef) -> song_template::SongTemplateRef {
    Arc::new(Traced(golden_prepare::GoldenTemplate::new(project, media)))
}

/// Studio's built-in effects and instruments, and CLAP hosting: what
/// every engine Studio makes is given (`studio_engine::start_with_effects`).
#[must_use]
pub fn built_in_effects() -> effect_making::BuiltInsRef {
    effects::all()
}

/// [`built_in_effects`], `loading` told how each sampled instrument's
/// loading goes: for an app that says so.
#[must_use]
pub fn built_in_effects_telling(loading: effects::TellLoading) -> effect_making::BuiltInsRef {
    effects::telling(loading)
}

/// Studio's video: the system's decoder and writer, the video kind's
/// player, capture into the session (`Engine::register_video`).
#[must_use]
pub fn video() -> video_making::VideoMakingRef {
    Arc::new(video::SystemVideo)
}

/// REAPER projects and old Studio's songs, read and written: what every
/// engine Studio makes is given (`Engine::register_import`).
#[must_use]
pub fn import() -> Arc<dyn project_import::Importing> {
    Arc::new(import::ReaperImport)
}

/// The engine's features Studio has ([`engine_part::Part`]): each app
/// registers them on every engine it makes.
#[must_use]
pub fn engine_parts() -> Vec<Arc<dyn engine_part::Part>> {
    vec![Arc::new(chart_part::ChartPart)]
}

#[cfg(test)]
mod tests;
