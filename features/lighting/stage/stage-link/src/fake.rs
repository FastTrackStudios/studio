//! A stand-in viewer for tests: the link exactly as `stage-viz --embed`
//! speaks it, with no GPU. Every pixel of each frame is universe 1's first
//! three levels (red, green, blue) as the sACN on its loopback port last
//! said them, so a test can see the show's DMX in the picture.
//!
//! Run from a test binary started again by [`crate::viewer`] with
//! [`Details::Env`](crate::viewer::Details::Env): [`serve_from_env`] does
//! nothing when the variables aren't set. `STAGE_LINK_FAKE_DIE` names a file:
//! the first stand-in to find it missing makes it and exits (3) after its
//! third frame, so a test sees one viewer die and the next one live.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::UdpSocket;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::ring::{Layout, Ring};
use crate::viewer::{SOCKET_ENV, UNIVERSES_ENV};
use crate::wire::{self, ToStudio, ToViewer};

/// The file whose absence makes the first stand-in die.
pub const DIE_ENV: &str = "STAGE_LINK_FAKE_DIE";

/// Serve as a stand-in viewer if this process was started as one; `false`
/// if it wasn't.
#[must_use]
pub fn serve_from_env() -> bool {
    let Some(socket) = std::env::var_os(SOCKET_ENV).map(PathBuf::from) else { return false };
    let universe = std::env::var(UNIVERSES_ENV).ok().and_then(|list| list.split(',').next().and_then(|n| n.parse::<u16>().ok())).unwrap_or(1);
    let die = std::env::var_os(DIE_ENV).map(PathBuf::from).filter(|file| !file.exists() && std::fs::write(file, b"died").is_ok());
    if let Err(why) = serve(&socket, universe, die.is_some()) {
        let _ = writeln!(std::io::stderr(), "stand-in viewer: {why}");
        std::process::exit(2);
    }
    true
}

/// The levels of `universe` from an E1.31 data packet, if it is one.
fn levels(packet: &[u8], universe: u16) -> Option<[u8; 3]> {
    let said = u16::from_be_bytes([*packet.get(113)?, *packet.get(114)?]);
    (said == universe && *packet.get(125)? == 0).then(|| Some([*packet.get(126)?, *packet.get(127)?, *packet.get(128)?])).flatten()
}

fn serve(socket: &std::path::Path, universe: u16, die: bool) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    let udp = UdpSocket::bind(("127.0.0.1", 0))?;
    let sacn_port = udp.local_addr()?.port();
    let colour: Arc<Mutex<[u8; 3]>> = Arc::default();
    let into = colour.clone();
    std::thread::spawn(move || {
        let mut packet = [0_u8; 638];
        while let Ok((len, _)) = udp.recv_from(&mut packet) {
            if let Some(rgb) = packet.get(..len).and_then(|p| levels(p, universe)) {
                *into.lock().unwrap_or_else(PoisonError::into_inner) = rgb;
            }
        }
    });
    let (tx, said) = mpsc::channel();
    let reader = stream.try_clone()?;
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            if let Ok(message) = wire::read::<ToViewer>(&line)
                && tx.send(message).is_err()
            {
                return;
            }
        }
    });
    stream.write_all(wire::line(&ToStudio::Ready { version: wire::VERSION, sacn_port }).as_bytes())?;
    let (mut size, mut buffers) = ((64, 48), 1_u64);
    let mut ring = Ring::create(Layout::packed(size.0, size.1, 3))?;
    let announce = |stream: &mut UnixStream, ring: &Ring, id: u64| {
        let layout = ring.layout();
        stream.write_all(wire::line(&ToStudio::Buffers { id, name: ring.name().into(), width: layout.width, height: layout.height, stride: layout.stride, slots: layout.slots }).as_bytes())
    };
    announce(&mut stream, &ring, buffers)?;
    let mut free = [true; 3];
    let mut seq = 0_u64;
    loop {
        match said.recv_timeout(Duration::from_millis(10)) {
            Ok(ToViewer::Size { width, height }) if (width, height) != size => {
                size = (width, height);
                buffers += 1;
                ring = Ring::create(Layout::packed(width, height, 3))?;
                free = [true; 3];
                announce(&mut stream, &ring, buffers)?;
            }
            Ok(ToViewer::Release { buffers: id, slot }) if id == buffers => {
                if let Some(free) = free.get_mut(usize::from(slot)) {
                    *free = true;
                }
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        let Some(slot) = free.iter().position(|f| *f) else { continue };
        let [r, g, b] = *colour.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(pixels) = ring.slot_mut(u8::try_from(slot).unwrap_or(0)) else { continue };
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[r, g, b, 255]);
        }
        free[slot] = false;
        seq += 1;
        stream.write_all(wire::line(&ToStudio::Frame { buffers, slot: u8::try_from(slot).unwrap_or(0), seq, render_us: 0 }).as_bytes())?;
        if die && seq == 3 {
            let _ = writeln!(std::io::stderr(), "stand-in viewer: dying on purpose after frame 3");
            std::process::exit(3);
        }
    }
}
