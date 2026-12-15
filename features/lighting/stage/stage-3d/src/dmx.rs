//! Live DMX input — sACN (E1.31) and Art-Net, both listened for
//! concurrently since supporting both is cheap once one exists.
//!
//! See `docs/research/lighting-console-landscape.md`'s DMX-architecture
//! research. Each protocol runs on its own OS thread and writes into a
//! shared per-universe buffer; the render loop only ever reads that buffer,
//! never touches a socket directly.
//!
//! This is Ignition's "actually emulate a live rig" layer: `fixtures.json`
//! stays the fixture's fixed *mount* pose (see `venue.rs`/
//! `docs/domain/norco-venue-reference.md`), and this module supplies the
//! *live* values — dimmer, colour, pan/tilt — that get composed on top of
//! that mount pose each frame. A fixture with no `ChannelMap`
//! (`channel_map.rs`) or no live packets yet simply renders at its static
//! default, exactly as before this module existed.

use fixture::{Attribute, ChannelMap, ColorChannel};
use patch::DmxAddress;
use std::collections::HashMap;
// The listeners at the bottom of this file, and nothing else here, need
// these. They are not compiled for the browser — see the `cfg` there.
#[cfg(not(target_arch = "wasm32"))]
use sacn::receive::SacnReceiver;
#[cfg(not(target_arch = "wasm32"))]
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, RwLock};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// The bytes in a universe's frame.
pub const UNIVERSE_LEN: usize = 512;
/// The standard E1.31 port, where an sACN listener binds by default.
pub const SACN_PORT: u16 = 5568;
/// The standard Art-Net port, where an Art-Net listener binds by default.
pub const ARTNET_PORT: u16 = 6454;

/// One frame's universes from JSON, as Studio answers them: the engine's
/// `lights_read.frame` (with `bytes`), the lighting lens's `lighting.frame`,
/// or either wrapped as an MCP tool's `{"result": …}`. Each universe is
/// `{"universe": n, "bytes": [512 levels]}`.
///
/// # Errors
/// What's missing or isn't a byte, in words.
pub fn frame_from_json(value: &serde_json::Value) -> Result<Vec<(u16, Vec<u8>)>, String> {
    let body = value.get("result").unwrap_or(value);
    let universes = body
        .get("universes")
        .and_then(serde_json::Value::as_array)
        .ok_or("a frame has `universes`: [{\"universe\": n, \"bytes\": [...]}] (ask lights_read.frame with bytes, or lighting.frame)")?;
    if universes.is_empty() {
        return Err("the frame has no universes: nothing is patched".into());
    }
    universes
        .iter()
        .map(|universe| {
            let number = universe
                .get("universe")
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u16::try_from(n).ok())
                .ok_or("each universe has a `universe` number")?;
            let bytes = universe
                .get("bytes")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| format!("universe {number} has no `bytes`"))?
                .iter()
                .map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                .collect::<Option<Vec<u8>>>()
                .ok_or_else(|| format!("universe {number}'s bytes are 0 to 255"))?;
            Ok((number, bytes))
        })
        .collect()
}

/// Shared live state: one 512-byte frame per universe, last-write-wins
/// across whichever protocol delivered it. Cheap to clone (`Arc`) — hand a
/// copy to the render loop and to each listener thread.
#[derive(Clone, Default)]
pub struct DmxUniverses {
    inner: Arc<RwLock<HashMap<u16, [u8; UNIVERSE_LEN]>>>,
}

impl DmxUniverses {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces a universe's frame — what a received packet does, and
    /// what the loopback sink does with the frame that left the socket.
    // The guard is already dropped at the end of this small body — there
    // is nothing after it to hold the lock away from, and clippy's own
    // suggested rewrite here drops the `entry()` call it is rewriting.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the write guard is held for exactly the body that needs it; nothing follows"
    )]
    pub fn write_universe(&self, universe: u16, values: &[u8]) {
        let n = values.len().min(UNIVERSE_LEN);
        let mut map = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let frame = map.entry(universe).or_insert([0u8; UNIVERSE_LEN]);
        // `n` is capped to both slices' lengths above, so this can never
        // come up short — `get`/`get_mut` over indexing anyway, because a
        // packet's payload is data off the wire, not a place to panic.
        if let (Some(dst), Some(src)) = (frame.get_mut(..n), values.get(..n)) {
            dst.copy_from_slice(src);
        }
    }

    /// Stores an sACN packet's property values as `universe`'s frame.
    ///
    /// E1.31 carries the DMX start code as its first property value and
    /// the 512 slots after it, and the `sacn` crate hands all of them
    /// over (`DMXData::values`). Written as is, the start code landed on
    /// channel 1 and every fixture read the channel before its own: a
    /// tree par's dimmer, red, green and blue came off its neighbour's
    /// last byte, its dimmer, red and green, and the amber the engine
    /// sent drew teal. A packet with any start code but zero (null, the
    /// levels) carries no levels and is not a frame.
    pub fn write_sacn(&self, universe: u16, values: &[u8]) {
        if let Some((&0, slots)) = values.split_first() {
            self.write_universe(universe, slots);
        }
    }

    /// Sets one byte directly — used by `show.rs`'s cue-playback bridge to
    /// inject its own computed output into the same shared state real
    /// sACN/Art-Net packets land in, so a programmed show renders through
    /// exactly the same `resolve()` path as a real console's output, no
    /// separate code path in `scene.rs`. 0-based channel, matching
    /// `write_universe`'s convention. Marking a universe as "seen" this way
    /// (even a single byte) means `resolve()` no longer treats it as
    /// never-received — correct for a cue engine actually driving that
    /// universe, same as a real packet arriving would.
    // r[impl playback.no-merge-at-dmx] - a plain byte write; no priority or HTP lives here
    pub fn set_channel(&self, universe: u16, channel0: u16, value: u8) {
        self.set_channels([(universe, channel0, value)]);
    }

    /// Writes many `(universe, channel0, value)` bytes under one lock.
    /// A cue frame is a few hundred bytes, and a lock per byte was a
    /// few hundred lock round-trips per frame for no reason.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the write guard is held for exactly the loop that needs it; nothing follows"
    )]
    pub fn set_channels(&self, values: impl IntoIterator<Item = (u16, u16, u8)>) {
        let mut map = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (universe, channel0, value) in values {
            let frame = map.entry(universe).or_insert([0u8; UNIVERSE_LEN]);
            if let Some(slot) = frame.get_mut(usize::from(channel0)) {
                *slot = value;
            }
        }
    }

    /// Every universe as it is right now — the frame the transmitter
    /// sends. One read lock, one copy; the sender reorders and wraps
    /// these bytes and decides nothing.
    // r[impl dmx.one-frame] - the transmitter's frame is this snapshot, nothing else
    #[must_use]
    pub fn snapshot(&self) -> HashMap<u16, [u8; UNIVERSE_LEN]> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Resolve one fixture's live attributes given where it's patched and
    /// its channel layout. Returns `None` only if `dmx`/`map` themselves are
    /// absent (the caller already has both by the time it calls this) —
    /// present-but-zero (e.g. blackout, or nothing has ever been sent) still
    /// resolves, just to zero/default values, matching real desk behaviour.
    #[must_use]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "already as tight as it gets: the guard below lives only for the block that \
                  looks up and copies the frame, and the lint attaches to the function, not \
                  the inner `let`"
    )]
    pub fn resolve(&self, dmx: &DmxAddress, map: &ChannelMap) -> ResolvedAttributes {
        // A universe no packet has EVER arrived for is a different state
        // from "a packet arrived and every byte in it happens to be zero" —
        // the latter is a real, meaningful DMX state (e.g. an intentional
        // blackout, or a console that genuinely means pan-hard-left at
        // byte 0); the former just means nothing is connected yet. Without
        // this check, a fixture with a Pan/Tilt channel would resolve a
        // byte-0 "no signal" state through the same degrees-per-byte
        // formula real data uses, landing on -270°/-135° (nowhere near
        // neutral) purely because nothing had ever been received — the
        // same class of bug the dimmer default-to-off fix addressed, one
        // level up: universe-level rather than per-attribute.
        // One read lock for the whole fixture, not one per byte — and
        // held only long enough to copy this fixture's 512-byte frame
        // out, so the rest of the resolve (which runs the same per-byte
        // work every fixture, every frame) never contends with a writer.
        let frame: [u8; UNIVERSE_LEN] = {
            let universes = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(frame) = universes.get(&dmx.universe) else {
                return ResolvedAttributes::default();
            };
            *frame
        };

        let read = |offset: u16| -> u8 {
            let chan0 = dmx.start_channel.saturating_sub(1).saturating_add(offset);
            frame.get(usize::from(chan0)).copied().unwrap_or(0)
        };
        // Coarse byte high, fine byte low when the fixture has a fine
        // channel; the plain 8-bit value otherwise. Either way the
        // result is a fraction of the full 16-bit range, so the
        // degrees formula is the same for both.
        let read_wide = |coarse: u16, fine: Option<u16>| -> f32 {
            fine.map_or_else(
                || f32::from(read(coarse)) / 255.0,
                |fine| f32::from(u16::from_be_bytes([read(coarse), read(fine)])) / 65535.0,
            )
        };
        let pan_fine = map.offset_of(&Attribute::PanFine);
        let tilt_fine = map.offset_of(&Attribute::TiltFine);

        let mut resolved = ResolvedAttributes::default();
        let mut white = 0.0_f32;
        for (offset, attr) in &map.channels {
            let v = read(*offset);
            match attr {
                Attribute::Dimmer => resolved.dimmer = f32::from(v) / 255.0,
                Attribute::Pan => resolved.pan_deg = (read_wide(*offset, pan_fine) - 0.5) * 540.0,
                Attribute::Tilt => {
                    resolved.tilt_deg = (read_wide(*offset, tilt_fine) - 0.5) * 270.0;
                }
                Attribute::ColorAdd { channel } => {
                    let f = f32::from(v) / 255.0;
                    match channel {
                        ColorChannel::Red => resolved.color[0] = f,
                        ColorChannel::Green => resolved.color[1] = f,
                        ColorChannel::Blue => resolved.color[2] = f,
                        // White and amber are their own emitter: kept
                        // apart (`warm`) so a lamp whose warm blinder and
                        // colour ring are separate LEDs draws them apart,
                        // and added to the colour once the loop is done,
                        // as the warm amber the real lamps show (the
                        // tower test video: a warm lamp is a saturated
                        // amber disc, not a grey one). Summed, not set:
                        // set in place, a white charted before the red,
                        // green and blue was overwritten by them, and a
                        // tower's warm lamps drew dark.
                        ColorChannel::White | ColorChannel::Amber => white += f,
                        _ => {}
                    }
                    resolved.has_color = true;
                }
                Attribute::Zoom => resolved.zoom = Some(f32::from(v) / 255.0),
                Attribute::Strobe => {
                    resolved.strobe = Some(f32::from(v) / 255.0);
                    resolved.shutter = light_fixture::Shutter::unknown_chart(v);
                }
                Attribute::GoboWheel { .. } => resolved.gobo = Some(v),
                Attribute::ColorWheel { .. } => resolved.color_wheel = Some(v),
                // GDTF names the rest of a wheel mover's beam channels
                // as custom attributes; the two the renderer draws.
                Attribute::Custom(name) if name.starts_with("Prism") => resolved.prism = Some(v),
                Attribute::Custom(name)
                    if name.starts_with("Gobo")
                        && (name.contains("Pos") || name.contains("Rotate")) =>
                {
                    resolved.gobo_rotation = Some(f32::from(v) / 255.0);
                }
                // Everything else, including PanFine/TiltFine (consumed
                // alongside the coarse byte above), is either not drawn
                // or already covered elsewhere.
                _ => {}
            }
        }
        resolved.rgb = resolved.color;
        resolved.warm = white.min(1.0);
        if white > 0.0 {
            for (c, tint) in resolved.color.iter_mut().zip(WARM_TINT) {
                *c = tint.mul_add(resolved.warm, *c).min(1.0);
            }
        }
        // A fixture whose personality has no Dimmer channel at all (a bare
        // 3ch RGB par — see `channel_map.rs`) has no byte to read for
        // brightness; its colour bytes ARE its brightness (all-zero RGB is
        // off, anything else is on). Only fixtures with a real Dimmer
        // channel get `resolved.dimmer` from that channel above.
        let color_is_lit = resolved.color.iter().any(|c| *c > 0.001);
        if resolved.has_color
            && color_is_lit
            && !map
                .channels
                .iter()
                .any(|(_, a)| matches!(a, Attribute::Dimmer))
        {
            resolved.dimmer = 1.0;
        }
        resolved
    }

    /// One patched fixture's state this frame: its channels read off
    /// its primary address, then its colour wheel's byte turned into the
    /// slot's colour by the fixture's own wheel table. What
    /// `spawn::resolve_live_dmx` draws.
    ///
    /// A wheel filters the beam, so its colour multiplies whatever the
    /// fixture mixes, and colours a fixture that mixes nothing. A byte
    /// in no slot (the wheel spinning) leaves the beam as it is.
    #[must_use]
    pub fn resolve_patch(&self, patch: &crate::venue::Patch) -> ResolvedAttributes {
        let mut resolved = self.resolve(&patch.address, &patch.map);
        if let Some(strobe) = resolved.strobe {
            resolved.shutter = patch
                .profile
                .shutter_at(crate::num::u8_of_u16(crate::num::u16_of_f32((strobe * 255.0).round())));
        }
        // A lamp also shows its fixture's own colour (a tower's bar
        // colour lights all six lamps): the higher of the two.
        if let Some(wide) = &patch.wide {
            let whole = self.resolve(&patch.address, wide);
            if whole.has_color {
                for (c, w) in resolved.color.iter_mut().zip(whole.color) {
                    *c = c.max(w);
                }
                // The ring (the colour LEDs) the same way; the blinder too.
                for (c, w) in resolved.rgb.iter_mut().zip(whole.rgb) {
                    *c = c.max(w);
                }
                resolved.warm = resolved.warm.max(whole.warm);
                resolved.has_color = true;
            }
        }
        if let Some(gel) = resolved
            .color_wheel
            .and_then(|byte| patch.profile.wheel_colour(byte))
        {
            if resolved.has_color {
                for (c, g) in resolved.color.iter_mut().zip(gel) {
                    *c *= g;
                }
            } else {
                resolved.color = gel;
                resolved.has_color = true;
            }
        }
        resolved
    }
}

/// The colour a warm white or amber LED shows, as the phone saw the
/// Room 138 towers' blinders (`IMG_5836`): a deep amber-gold, not white.
pub const WARM_TINT: [f32; 3] = [1.0, 0.62, 0.18];

/// A fixture's live-resolved state for one frame, in the visualizer's own
/// units (0-1 for dimmer/colour, degrees for pan/tilt).
///
/// Already converted out of raw DMX bytes so `scene.rs` never touches a
/// byte value.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedAttributes {
    pub dimmer: f32,
    pub pan_deg: f32,
    pub tilt_deg: f32,
    pub color: [f32; 3],
    /// The red, green and blue emitters alone (`color` less the warm).
    pub rgb: [f32; 3],
    /// The warm white / amber emitter's level, 0-1: a blinder lamp's own
    /// LED, drawn apart from its colour ring.
    pub warm: f32,
    pub has_color: bool,
    /// The zoom byte as a fraction, when the personality has one.
    /// Decoded from the wire like everything else, so a zoom the
    /// encoder wrote is the zoom the beam draws.
    pub zoom: Option<f32>,
    /// The strobe byte as a fraction. What it *does* depends on the
    /// fixture: read `shutter`, not this.
    pub strobe: Option<f32>,
    /// What the shutter is doing: from the fixture's own chart in
    /// `resolve_patch` (a Mini Gobo is closed at 0 and open at 255), zero
    /// open and strobing above in a bare `resolve`. Open with no
    /// strobe channel.
    pub shutter: light_fixture::Shutter,
    /// The raw gobo-wheel byte; `gobo.rs` turns it into a slot.
    pub gobo: Option<u8>,
    /// The raw colour-wheel byte; the fixture's wheel table
    /// (`DmxUniverses::resolve_patch`) turns it into a colour.
    pub color_wheel: Option<u8>,
    /// The gobo rotation / position byte as a fraction of a turn, when
    /// the personality has one (`Gobo1Pos`, `Gobo1PosRotate`).
    pub gobo_rotation: Option<f32>,
    /// The raw prism byte (`Prism1`), when the personality has one.
    pub prism: Option<u8>,
}

impl Default for ResolvedAttributes {
    fn default() -> Self {
        // Defaults to *off*, not full — a fixture with no live data yet
        // (nothing sent, or no channel map) must not read as lit. The one
        // exception (a fixture whose real personality has no separate
        // Dimmer channel at all, e.g. a bare 3ch RGB par) is handled
        // explicitly in `resolve()` below, not by defaulting every fixture
        // to "on."
        Self {
            dimmer: 0.0,
            pan_deg: 0.0,
            tilt_deg: 0.0,
            color: [0.0, 0.0, 0.0],
            rgb: [0.0, 0.0, 0.0],
            warm: 0.0,
            has_color: false,
            zoom: None,
            strobe: None,
            shutter: light_fixture::Shutter::Open,
            gobo: None,
            color_wheel: None,
            gobo_rotation: None,
            prism: None,
        }
    }
}

// ── Live DMX in ──────────────────────────────────────────────────────
//
// Everything above is pure: universes are bytes in shared memory and
// `ResolvedAttributes` is arithmetic over them. Everything below owns a
// SOCKET and a THREAD, which is the whole reason for the split.
//
// A browser has neither, and `sacn` does not build for wasm32 at all —
// it reaches `socket2`, which fails to compile long before any of our
// code is reached. The visualizer itself is perfectly happy in a
// browser; a DMX *receiver* is the part that cannot follow it there, so
// that part is what is gated rather than the module.
//
// Nothing else in the crate calls these two. The types above are what
// the rest of the visualizer uses, and they compile anywhere.
#[cfg(not(target_arch = "wasm32"))]
/// Spawn the sACN receiver thread.
///
/// On the standard port ([`SACN_PORT`]) the `sacn` crate's receiver:
/// multicast for every universe 1..=`max_universe` — sACN's own
/// multicast-per-universe model means we have to subscribe up front
/// rather than just opening one socket, unlike Art-Net's single
/// broadcast port — and the port shared, so two viewers can watch one
/// rig.
///
/// On any other port, a socket of its own that takes unicast: that
/// receiver binds the standard port whatever address it is given (and
/// shares it), so a second viewer meant to stay off a running one's
/// port took that one's frames instead.
pub fn spawn_sacn_listener(universes: DmxUniverses, max_universe: u16, port: u16) {
    if port == SACN_PORT {
        std::thread::spawn(move || listen_sacn_standard(&universes, max_universe));
    } else {
        std::thread::spawn(move || listen_sacn_on(&universes, max_universe, port));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn listen_sacn_standard(universes: &DmxUniverses, max_universe: u16) {
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), SACN_PORT);
    let mut receiver = match SacnReceiver::with_ip(addr, None) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(error = ?e, "visualizer-3d: the sACN receiver did not start; no live sACN input");
            return;
        }
    };
    let wanted: Vec<u16> = (1..=max_universe.max(1)).collect();
    if let Err(e) = receiver.listen_universes(&wanted) {
        tracing::warn!(error = ?e, "visualizer-3d: sACN could not join its universes");
        return;
    }
    tracing::info!(max_universe, port = SACN_PORT, "visualizer-3d: sACN listening");
    loop {
        match receiver.recv(Some(Duration::from_secs(2))) {
            Ok(packets) => {
                for p in packets {
                    universes.write_sacn(p.universe, &p.values);
                }
            }
            Err(sacn::error::errors::SacnError::Io(e))
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                // No data this tick — expected between cues/blackouts.
            }
            Err(e) => tracing::debug!(error = ?e, "visualizer-3d: sACN receive"),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn listen_sacn_on(universes: &DmxUniverses, max_universe: u16, port: u16) {
    let socket = match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, port, "visualizer-3d: the sACN port did not bind; no live sACN input");
            return;
        }
    };
    tracing::info!(max_universe, port, "visualizer-3d: sACN listening (unicast)");
    listen_sacn_socket(universes, max_universe, &socket);
}

#[cfg(not(target_arch = "wasm32"))]
/// Spawn the sACN receiver thread on a socket bound already: Studio's
/// pane binds `127.0.0.1:<the port Studio picked free>`
/// (`crate::process_view`).
pub fn spawn_sacn_on_socket(universes: DmxUniverses, max_universe: u16, socket: UdpSocket) {
    std::thread::spawn(move || listen_sacn_socket(&universes, max_universe, &socket));
}

#[cfg(not(target_arch = "wasm32"))]
fn listen_sacn_socket(universes: &DmxUniverses, max_universe: u16, socket: &UdpSocket) {
    let mut buf = [0u8; 1144];
    loop {
        let len = match socket.recv_from(&mut buf) {
            Ok((len, _from)) => len,
            Err(e) => {
                tracing::debug!(error = %e, "visualizer-3d: sACN receive");
                continue;
            }
        };
        let Some(received) = buf.get(..len) else {
            continue;
        };
        if let Some((universe, values)) = sacn_levels(received)
            && (1..=max_universe.max(1)).contains(&universe)
        {
            universes.write_sacn(universe, &values);
        }
    }
}

/// An E1.31 data packet's universe and property values (start code
/// first), unless it is preview data, a stream's end, or not a data
/// packet at all.
#[cfg(not(target_arch = "wasm32"))]
fn sacn_levels(packet: &[u8]) -> Option<(u16, Vec<u8>)> {
    use sacn::packet::{AcnRootLayerProtocol, E131RootLayerData};
    let parsed = AcnRootLayerProtocol::parse(packet).ok()?;
    match parsed.pdu.data {
        E131RootLayerData::DataPacket(data) if !data.preview_data && !data.stream_terminated => {
            Some((data.universe, data.data.property_values.into_owned()))
        }
        _ => None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// Spawn the Art-Net receiver thread.
///
/// Art-Net is a single UDP port carrying `ArtDmx` packets tagged with a
/// 15-bit port-address (net/sub-net/universe folded into one number) —
/// unlike sACN there's no per-universe subscription, every packet that
/// arrives gets decoded and filed.
pub fn spawn_artnet_listener(universes: DmxUniverses, by_port: HashMap<u16, u16>, port: u16) {
    std::thread::spawn(move || {
        let socket = match UdpSocket::bind(("0.0.0.0", port)) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(error = %e, "visualizer-3d: the Art-Net port did not bind; no live Art-Net input");
                return;
            }
        };
        tracing::info!(port, "visualizer-3d: Art-Net listening");
        let mut buf = [0u8; 1024];
        loop {
            let (len, _from) = match socket.recv_from(&mut buf) {
                Ok(v) => v,
                Err(e) => {
                    tracing::debug!(error = %e, "visualizer-3d: Art-Net receive");
                    continue;
                }
            };
            // `recv_from` never returns a `len` past the buffer it filled,
            // but the packet is still bytes off the wire, not a place to
            // panic if some future refactor changes that.
            let Some(received) = buf.get(..len) else {
                continue;
            };
            // Poll/PollReply/other control traffic, or non-Art-Net traffic
            // on the port, is silently ignored — only an `Output` moves a
            // frame into shared state.
            if let Ok(artnet_protocol::ArtCommand::Output(output)) =
                artnet_protocol::ArtCommand::from_buffer(received)
            {
                let port: u16 = output.port_address.into();
                // The venue's universe on this port address; a port the
                // venue does not name is taken as the universe itself, as
                // old Studio's viewer did.
                let universe = by_port.get(&port).copied().unwrap_or(port);
                let data: &Vec<u8> = output.data.as_ref();
                universes.write_universe(universe, data);
            }
        }
    });
}


/// Art-Net port address → the venue's universe, from the manifest's `dmx`
/// block (`universes.<n>.artnet.{net, subnet, universe}`), the way the
/// engine's outlet addresses them.
#[must_use]
pub fn artnet_universes(venue: &crate::Venue) -> HashMap<u16, u16> {
    let Some(universes) = venue
        .dmx
        .as_ref()
        .and_then(|d| d.get("universes"))
        .and_then(serde_json::Value::as_object)
    else {
        return HashMap::new();
    };
    universes
        .iter()
        .filter_map(|(name, entry)| {
            let universe: u16 = name.parse().ok()?;
            let artnet = entry.get("artnet")?;
            let field = |key: &str| artnet.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
            let port = ((field("net") & 0x7f) << 8) | ((field("subnet") & 0x0f) << 4) | (field("universe") & 0x0f);
            Some((u16::try_from(port).ok()?, universe))
        })
        .collect()
}
