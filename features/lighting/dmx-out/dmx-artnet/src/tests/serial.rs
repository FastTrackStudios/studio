//! The machine's side of a USB port, without the converter: the real
//! [`SerialPort`] opened on a pseudo-terminal this test makes (never a
//! device already on the machine), a port found by its serial number in a
//! made-up sysfs tree, and the whole service sending to a fake port on its
//! own thread, unplugged and plugged in again.
#![cfg(target_os = "linux")]

use std::ffi::CStr;
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::os::fd::FromRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::BindAddrs;
use crate::service::ArtnetOut;
use crate::usb::link::{Port, Ports};
use crate::usb::serial::{SerialPort, by_serial_in_dev, by_serial_in_sysfs};
use dmx_out::{CHANNELS, DmxOut, Frame, Output, OutputAction, OutputKind, Protocol, Usb, UsbDevice};

/// A pseudo-terminal's two ends: the master as a file, the slave's path.
fn pty() -> (File, PathBuf) {
    // SAFETY: posix_openpt returns a new descriptor or -1; grantpt,
    // unlockpt and ptsname_r are given that descriptor and a buffer of
    // the length passed.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "a pseudo-terminal: {}", io::Error::last_os_error());
        assert_eq!(libc::grantpt(master), 0);
        assert_eq!(libc::unlockpt(master), 0);
        let mut name = [0 as libc::c_char; 128];
        assert_eq!(libc::ptsname_r(master, name.as_mut_ptr(), name.len()), 0);
        let path = CStr::from_ptr(name.as_ptr()).to_str().unwrap().to_string();
        (File::from_raw_fd(master), PathBuf::from(path))
    }
}

#[test]
fn the_real_port_opens_at_250_kbaud_8n2_and_sends_the_frame_as_written() {
    let (mut master, slave) = pty();
    let mut port = SerialPort::open(&slave).expect("a pseudo-terminal takes 250 kbaud 8N2");
    let reader = std::thread::spawn(move || {
        let mut got = vec![0_u8; 2 * 513];
        master.read_exact(&mut got).unwrap();
        got
    });
    let mut frame = vec![0_u8];
    frame.extend((0..CHANNELS).map(|i| u8::try_from(i % 256).unwrap()));
    for _ in 0..2 {
        // A pseudo-terminal has no line to break; the call is still made
        // and must not fail.
        port.set_break(true).unwrap();
        port.set_break(false).unwrap();
        port.write_all(&frame).unwrap();
        port.drain().unwrap();
    }
    let got = reader.join().unwrap();
    assert_eq!(&got[..513], &frame[..], "raw: every byte as written, none translated");
    assert_eq!(&got[513..], &frame[..]);
}

#[test]
fn the_real_port_is_opened_exclusively() {
    let (_master, slave) = pty();
    let _first = SerialPort::open(&slave).unwrap();
    let second = SerialPort::open(&slave).err().expect("a second opener is refused");
    assert_eq!(second.raw_os_error(), Some(libc::EBUSY), "{second}");
}

#[test]
fn a_missing_path_is_an_error_not_a_panic() {
    let error = SerialPort::open(Path::new("/dev/dmx-out-no-such-port")).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dmx-usb-{name}-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A tty under `class` whose USB device (two levels above its port) has `serial`.
fn usb_tty(root: &Path, tty: &str, bus_port: &str, serial: Option<&str>) {
    let usb_device = root.join("devices/usb1").join(bus_port);
    let port = usb_device.join(format!("{bus_port}:1.0")).join(tty);
    fs::create_dir_all(&port).unwrap();
    if let Some(serial) = serial {
        fs::write(usb_device.join("serial"), format!("{serial}\n")).unwrap();
    }
    let class = root.join("class/tty").join(tty);
    fs::create_dir_all(&class).unwrap();
    std::os::unix::fs::symlink(&port, class.join("device")).unwrap();
}

#[test]
fn a_port_is_found_by_its_usb_serial_number() {
    let root = scratch("sysfs");
    usb_tty(&root, "ttyUSB0", "1-1", Some("B20K"));
    usb_tty(&root, "ttyUSB3", "1-2", Some("A10K"));
    usb_tty(&root, "ttyUSB4", "1-3", None);
    fs::create_dir_all(root.join("class/tty/ttyS0")).unwrap();
    let class = root.join("class/tty");
    let dev = Path::new("/dev");
    assert_eq!(by_serial_in_sysfs(&class, dev, "A10K"), Some(dev.join("ttyUSB3")));
    assert_eq!(by_serial_in_sysfs(&class, dev, "B20K"), Some(dev.join("ttyUSB0")));
    assert_eq!(by_serial_in_sysfs(&class, dev, "A10"), None, "the whole number, not a prefix");
    assert_eq!(by_serial_in_sysfs(&class, dev, ""), None);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn on_macos_a_port_is_named_for_its_serial_number() {
    let dev = scratch("dev");
    for name in [
        "cu.usbserial-A10KXYZ",
        "tty.usbserial-A10K",
        "cu.usbserial-A10KA",
        "cu.usbserial-B20K",
    ] {
        fs::write(dev.join(name), "").unwrap();
    }
    assert_eq!(by_serial_in_dev(&dev, "A10K"), Some(dev.join("cu.usbserial-A10KA")));
    assert_eq!(by_serial_in_dev(&dev, "B20K"), Some(dev.join("cu.usbserial-B20K")));
    assert_eq!(by_serial_in_dev(&dev, "C30K"), None);
    fs::remove_dir_all(dev).unwrap();
}

/// What a fake converter tells the test, as it happens.
#[derive(Debug, PartialEq)]
enum Heard {
    Opened,
    Frame(Vec<u8>),
    Failed,
    /// Looked for while unplugged: the link has let the port go by then.
    Missing,
}

struct Converter {
    plugged: Arc<AtomicBool>,
    heard: Mutex<Sender<Heard>>,
}

struct ConverterPort {
    plugged: Arc<AtomicBool>,
    heard: Sender<Heard>,
}

impl ConverterPort {
    fn there(&self) -> io::Result<()> {
        if self.plugged.load(Ordering::SeqCst) {
            Ok(())
        } else {
            let _ = self.heard.send(Heard::Failed);
            Err(io::Error::from_raw_os_error(libc::ENODEV))
        }
    }
}

impl Port for ConverterPort {
    fn set_break(&mut self, _: bool) -> io::Result<()> {
        self.there()
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.there()?;
        let _ = self.heard.send(Heard::Frame(bytes.to_vec()));
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        self.there()
    }
}

impl Ports for Converter {
    fn open(&self, _: &UsbDevice) -> io::Result<(Box<dyn Port>, String)> {
        let heard = self.heard.lock().unwrap().clone();
        if !self.plugged.load(Ordering::SeqCst) {
            let _ = heard.send(Heard::Missing);
            return Err(io::Error::from_raw_os_error(libc::ENOENT));
        }
        let _ = heard.send(Heard::Opened);
        Ok((
            Box::new(ConverterPort {
                plugged: self.plugged.clone(),
                heard,
            }),
            "/dev/fake-converter".into(),
        ))
    }
}

/// The next thing heard that `wanted` picks, within `seconds`.
fn hear(rx: &Receiver<Heard>, seconds: u64, wanted: impl Fn(&Heard) -> bool) -> Heard {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let heard = rx.recv_timeout(left).expect("heard in time");
        if wanted(&heard) {
            return heard;
        }
    }
}

fn levels(level: u8) -> [u8; CHANNELS] {
    [level; CHANNELS]
}

#[test]
fn the_service_sends_to_a_usb_port_on_its_own_thread_and_rides_out_an_unplug() {
    let plugged = Arc::new(AtomicBool::new(true));
    let (tx, rx) = mpsc::channel();
    let converter = Converter {
        plugged: plugged.clone(),
        heard: Mutex::new(tx),
    };
    let any = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    let out = ArtnetOut::with_ports("usb test", BindAddrs { sacn: any, artnet: any }, Arc::new(converter));
    let output = Output::new(1, OutputKind::Usb(Usb::new(UsbDevice::Path("/dev/fake-converter".into()))));
    out.execute(OutputAction::AddOutput { output }).unwrap();
    assert_eq!(hear(&rx, 2, |h| *h == Heard::Opened), Heard::Opened);

    out.send(Frame {
        at: 0.0,
        universes: vec![(1, levels(42))],
    });
    let Heard::Frame(bytes) = hear(&rx, 2, |h| matches!(h, Heard::Frame(_))) else {
        unreachable!()
    };
    assert_eq!(bytes[0], 0, "the start code");
    assert_eq!(&bytes[1..], &levels(42)[..]);
    let status = out.status();
    let universe = &status.universes[0];
    assert_eq!(universe.protocols, vec![Protocol::Usb]);
    assert!(universe.usb.as_ref().unwrap().connected);
    assert_eq!(universe.usb.as_ref().unwrap().path.as_deref(), Some("/dev/fake-converter"));

    plugged.store(false, Ordering::SeqCst);
    hear(&rx, 2, |h| *h == Heard::Failed);
    // The write failed; the port is let go (its status set) before it's
    // looked for again, so once it's been looked for the status says so.
    hear(&rx, 2, |h| *h == Heard::Missing);
    // The show keeps running: frames are still offered, and nothing waits.
    out.send(Frame {
        at: 1.0,
        universes: vec![(1, levels(43))],
    });
    let status = out.status();
    assert!(!status.universes[0].usb.as_ref().unwrap().connected);
    assert!(status.universes[0].protocols.is_empty(), "not going out while it's gone");
    assert!(
        status
            .errors
            .iter()
            .any(|e| e.contains("USB port /dev/fake-converter (universe 1): not connected")),
        "{:?}",
        status.errors
    );

    plugged.store(true, Ordering::SeqCst);
    hear(&rx, 3, |h| *h == Heard::Opened);
    let Heard::Frame(bytes) = hear(&rx, 2, |h| matches!(h, Heard::Frame(_))) else {
        unreachable!()
    };
    assert_eq!(&bytes[1..], &levels(43)[..], "back with the frame offered while it was gone");
    let usb = out.status().universes[0].usb.clone().unwrap();
    assert!(usb.connected);
    assert_eq!(usb.reconnects, 1);
    assert!(out.status().errors.is_empty());

    // Removed, its thread stops and the port is let go.
    out.execute(OutputAction::RemoveOutput { universe: 1 }).unwrap();
    assert!(out.status().universes.is_empty());
}
