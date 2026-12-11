//! The machine's serial ports: found by USB serial number or path, opened
//! at DMX512's 250 kbaud 8N2, with a break the line holds on request.
//!
//! 250 kbaud is not one of termios's fixed rates, so it's set the way each
//! system allows: `termios2` with `BOTHER` on Linux, `IOSSIOSPEED` on
//! macOS. The port is opened exclusively (`TIOCEXCL`), so two senders, or
//! a sender and another program, never write one line at once.
//!
//! No vendor library: the converter is an FTDI FT232R behind the system's
//! own driver (`ftdi_sio`, macOS's FTDI driver), so it's a plain serial port.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use dmx_out::{BAUD, UsbDevice};

use super::link::{Port, Ports};

/// The machine's ports.
pub struct SystemPorts;

impl Ports for SystemPorts {
    fn open(&self, device: &UsbDevice) -> io::Result<(Box<dyn Port>, String)> {
        let path = match device {
            UsbDevice::Path(path) => PathBuf::from(path),
            UsbDevice::Serial(serial) => find_by_serial(serial)?,
        };
        let port = SerialPort::open(&path)?;
        Ok((Box::new(port), path.display().to_string()))
    }
}

/// The port of the USB converter whose serial number is `serial`.
fn find_by_serial(serial: &str) -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let found = by_serial_in_sysfs(Path::new("/sys/class/tty"), Path::new("/dev"), serial);
    #[cfg(target_os = "macos")]
    let found = by_serial_in_dev(Path::new("/dev"), serial);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let found: Option<PathBuf> = None;
    found.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no USB serial port with serial number {serial}")))
}

/// Linux: each `ttyUSB*` / `ttyACM*` under `class` whose USB device (up
/// its `device` link) has a `serial` file holding `serial`. Reads sysfs
/// only; opens nothing.
#[must_use]
pub fn by_serial_in_sysfs(class: &Path, dev: &Path, serial: &str) -> Option<PathBuf> {
    let mut names: Vec<String> = fs::read_dir(class)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("ttyUSB") || name.starts_with("ttyACM"))
        .collect();
    names.sort();
    names.into_iter().find_map(|name| {
        let device = fs::canonicalize(class.join(&name).join("device")).ok()?;
        // The tty's device is the USB interface; its serial number is on the
        // USB device a level or two up.
        let found = device
            .ancestors()
            .take(4)
            .filter_map(|dir| fs::read_to_string(dir.join("serial")).ok())
            .any(|text| text.trim() == serial);
        found.then(|| dev.join(&name))
    })
}

/// macOS: the system's FTDI driver names the port `cu.usbserial-<serial>`
/// (some drivers add a letter for the interface after it).
#[must_use]
pub fn by_serial_in_dev(dev: &Path, serial: &str) -> Option<PathBuf> {
    let prefix = format!("cu.usbserial-{serial}");
    let mut names: Vec<String> = fs::read_dir(dev)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with(&prefix) && name.len() <= prefix.len() + 1)
        .collect();
    names.sort();
    names.first().map(|name| dev.join(name))
}

/// FTDI's USB id for the FT232R: what an "Open DMX" converter (DSD TECH's
/// SH-RS09B, Enttec's Open DMX) reports.
pub const OPEN_DMX_USB_ID: (u16, u16) = (0x0403, 0x6001);

/// A serial port on the machine, as found without opening it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub path: PathBuf,
    /// The USB vendor and product id, when the system says.
    pub usb_id: Option<(u16, u16)>,
    pub serial: Option<String>,
    pub product: Option<String>,
}

impl PortInfo {
    /// It reports FTDI's FT232R id: the kind of converter DMX goes out of.
    #[must_use]
    pub fn looks_like_open_dmx(&self) -> bool {
        self.usb_id == Some(OPEN_DMX_USB_ID)
    }

    /// One line for a person: the path, the USB id, serial number and name.
    #[must_use]
    pub fn line(&self) -> String {
        let id = self.usb_id.map_or_else(
            || "????:????".to_string(),
            |(vendor, product)| format!("{vendor:04x}:{product:04x}"),
        );
        let serial = self.serial.as_deref().unwrap_or("no serial number");
        let product = self.product.as_deref().unwrap_or("");
        let mark = if self.looks_like_open_dmx() {
            "  <- looks like the DMX adapter (FTDI FT232R)"
        } else {
            ""
        };
        format!("{}  {id}  {serial}  {product}{mark}", self.path.display())
    }
}

/// The machine's USB serial ports, found without opening any: sysfs on
/// Linux, `/dev` and `ioreg` on macOS.
#[must_use]
pub fn ports() -> Vec<PortInfo> {
    #[cfg(target_os = "linux")]
    let found = ports_in_sysfs(Path::new("/sys/class/tty"), Path::new("/dev"));
    #[cfg(target_os = "macos")]
    let found = {
        let names = fs::read_dir("/dev")
            .map(|dir| {
                dir.filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let ioreg = std::process::Command::new("ioreg")
            .args(["-r", "-c", "IOUSBHostDevice", "-l", "-w0"])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default();
        ports_on_mac(Path::new("/dev"), &names, &ioreg)
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let found = Vec::new();
    found
}

/// Linux: each `ttyUSB*` / `ttyACM*` under `class`, with the USB id, serial
/// number and product name of the USB device up its `device` link. Reads
/// sysfs only.
#[must_use]
pub fn ports_in_sysfs(class: &Path, dev: &Path) -> Vec<PortInfo> {
    let mut names: Vec<String> = fs::read_dir(class)
        .map(|dir| dir.filter_map(|entry| entry.ok()?.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    names.retain(|name| name.starts_with("ttyUSB") || name.starts_with("ttyACM"));
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let read = |dir: &Path, file: &str| fs::read_to_string(dir.join(file)).ok().map(|text| text.trim().to_string());
            // The tty's device is the USB interface; the ids and the serial
            // number are on the USB device a level or two up.
            let usb = fs::canonicalize(class.join(&name).join("device")).ok().and_then(|device| {
                device
                    .ancestors()
                    .take(4)
                    .find(|dir| dir.join("idVendor").exists())
                    .map(Path::to_path_buf)
            });
            let hex = |dir: &Path, file: &str| read(dir, file).and_then(|text| u16::from_str_radix(&text, 16).ok());
            PortInfo {
                path: dev.join(&name),
                usb_id: usb.as_deref().and_then(|dir| Some((hex(dir, "idVendor")?, hex(dir, "idProduct")?))),
                serial: usb.as_deref().and_then(|dir| read(dir, "serial")),
                product: usb.as_deref().and_then(|dir| read(dir, "product")),
            }
        })
        .collect()
}

/// macOS: each `cu.usbserial-*` / `cu.usbmodem*` in `names` (of `dev`), with
/// the USB id, serial number and name of the `ioreg` device whose serial
/// number its name carries (the FTDI driver names a port
/// `cu.usbserial-<serial>`).
#[must_use]
pub fn ports_on_mac(dev: &Path, names: &[String], ioreg: &str) -> Vec<PortInfo> {
    let devices = ioreg_devices(ioreg);
    let mut ports: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with("cu.usbserial") || n.starts_with("cu.usbmodem"))
        .cloned()
        .collect();
    ports.sort();
    ports
        .into_iter()
        .map(|name| {
            let tail = name.trim_start_matches("cu.usbserial-").trim_start_matches("cu.usbmodem");
            let device = devices.iter().find(|d| {
                d.serial
                    .as_deref()
                    .is_some_and(|serial| !serial.is_empty() && tail.starts_with(serial))
            });
            PortInfo {
                path: dev.join(&name),
                usb_id: device.and_then(|d| d.usb_id),
                serial: device.and_then(|d| d.serial.clone()),
                product: device.and_then(|d| d.product.clone()),
            }
        })
        .collect()
}

/// The USB devices in `ioreg -r -c IOUSBHostDevice -l` output.
fn ioreg_devices(text: &str) -> Vec<PortInfo> {
    let quoted = |line: &str| line.split_once(" = ").map(|(_, value)| value.trim().trim_matches('"').to_string());
    let mut devices: Vec<PortInfo> = Vec::new();
    let (mut vendor, mut product_id) = (None, None);
    for line in text.lines() {
        let line = line.trim_start_matches([' ', '|']);
        if line.starts_with("+-o ") {
            devices.push(PortInfo {
                path: PathBuf::new(),
                usb_id: None,
                serial: None,
                product: None,
            });
            (vendor, product_id) = (None, None);
        }
        let Some(device) = devices.last_mut() else { continue };
        if line.starts_with("\"idVendor\" = ") {
            vendor = quoted(line).and_then(|v| v.parse::<u16>().ok());
        } else if line.starts_with("\"idProduct\" = ") {
            product_id = quoted(line).and_then(|v| v.parse::<u16>().ok());
        } else if line.starts_with("\"USB Serial Number\" = ") {
            device.serial = quoted(line);
        } else if line.starts_with("\"USB Product Name\" = ") {
            device.product = quoted(line);
        }
        if let (Some(v), Some(p)) = (vendor, product_id) {
            device.usb_id = Some((v, p));
        }
    }
    devices
}

/// The DMX adapter among `ports`: the one that looks like it, or why there
/// isn't exactly one.
///
/// # Errors
/// None looks like it, or more than one does (then a person names it).
pub fn the_adapter(ports: &[PortInfo]) -> Result<&PortInfo, String> {
    let mut adapters = ports.iter().filter(|port| port.looks_like_open_dmx());
    match (adapters.next(), adapters.next()) {
        (Some(adapter), None) => Ok(adapter),
        (None, _) => Err(format!(
            "no serial port reports FTDI's {:04x}:{:04x}: is the adapter plugged in? (name one with DMX_USB=<path>)",
            OPEN_DMX_USB_ID.0, OPEN_DMX_USB_ID.1
        )),
        (Some(_), Some(_)) => {
            Err("more than one port looks like the adapter: name one with DMX_USB=<path> or DMX_USB=serial:<number>".to_string())
        }
    }
}

/// An open serial port, configured for DMX512.
pub struct SerialPort {
    file: File,
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

impl SerialPort {
    /// Open `path` exclusively at 250 kbaud 8N2, raw.
    ///
    /// # Errors
    /// Not there, busy (another program has it), or not a serial port that
    /// takes 250 kbaud.
    pub fn open(path: &Path) -> io::Result<SerialPort> {
        // Non-blocking to open (a modem line would wait for carrier), then
        // blocking to write: the port's own thread waits, nobody else.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
            .open(path)?;
        let fd = file.as_raw_fd();
        // SAFETY: `fd` is an open descriptor this function owns, and each
        // ioctl/fcntl below is given the argument type it's defined with.
        unsafe {
            check(libc::ioctl(fd, TIOCEXCL as _))?;
        }
        configure(fd)?;
        // SAFETY: as above.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            check(flags)?;
            check(libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK))?;
            check(libc::tcflush(fd, libc::TCIOFLUSH))?;
        }
        Ok(SerialPort { file })
    }
}

#[cfg(target_os = "linux")]
const TIOCEXCL: libc::Ioctl = libc::TIOCEXCL;
/// Darwin's `_IO('t', 13)`: iOS's too (it builds; a phone has no serial
/// port to open, so `configure` refuses there).
#[cfg(any(target_os = "macos", target_os = "ios"))]
const TIOCEXCL: libc::c_ulong = 0x2000_740d;

/// Linux: raw, 8 data bits, no parity, 2 stop bits, and 250 000 baud by
/// `BOTHER` (the rate in `c_ospeed`, the input rate the same).
#[cfg(target_os = "linux")]
fn configure(fd: libc::c_int) -> io::Result<()> {
    // SAFETY: a zeroed termios2 is a valid value of a plain C struct.
    let mut tio: libc::termios2 = unsafe { std::mem::zeroed() };
    // SAFETY: TCGETS2 and TCSETS2 take a pointer to a termios2, given one.
    unsafe { check(libc::ioctl(fd, libc::TCGETS2, &raw mut tio))? };
    tio.c_iflag = 0;
    tio.c_oflag = 0;
    tio.c_lflag = 0;
    tio.c_cflag &= !(libc::CBAUD | libc::CSIZE | libc::PARENB | libc::CRTSCTS | (libc::CBAUD << IBSHIFT));
    tio.c_cflag |= libc::BOTHER | libc::CS8 | libc::CSTOPB | libc::CLOCAL | libc::CREAD;
    tio.c_ospeed = BAUD;
    tio.c_ispeed = BAUD;
    // SAFETY: as above.
    unsafe { check(libc::ioctl(fd, libc::TCSETS2, &raw const tio))? };
    let mut back: libc::termios2 = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    unsafe { check(libc::ioctl(fd, libc::TCGETS2, &raw mut back))? };
    if back.c_ospeed != BAUD || back.c_cflag & libc::CSTOPB == 0 || back.c_cflag & libc::CSIZE != libc::CS8 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("the port runs at {} baud, not {BAUD} 8N2", back.c_ospeed),
        ));
    }
    Ok(())
}

/// Where the input rate's bits sit in `c_cflag` (Linux's `IBSHIFT`).
#[cfg(target_os = "linux")]
const IBSHIFT: u32 = 16;

/// macOS: raw 8N2 at a standard rate, then 250 000 baud by `IOSSIOSPEED`.
#[cfg(target_os = "macos")]
fn configure(fd: libc::c_int) -> io::Result<()> {
    /// `_IOW('T', 2, speed_t)`, from IOKit's `IOSerialKeys.h`.
    const IOSSIOSPEED: libc::c_ulong = 0x8008_5402;
    // SAFETY: a zeroed termios is a valid value of a plain C struct.
    let mut tio: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: tcgetattr/tcsetattr take a pointer to a termios, given one;
    // IOSSIOSPEED takes a pointer to a speed_t, given one.
    unsafe {
        check(libc::tcgetattr(fd, &raw mut tio))?;
        libc::cfmakeraw(&raw mut tio);
        tio.c_cflag &= !(libc::CSIZE | libc::PARENB | libc::CRTSCTS);
        tio.c_cflag |= libc::CS8 | libc::CSTOPB | libc::CLOCAL | libc::CREAD;
        check(libc::cfsetspeed(&raw mut tio, libc::B9600))?;
        check(libc::tcsetattr(fd, libc::TCSANOW, &raw const tio))?;
        let speed: libc::speed_t = libc::speed_t::from(BAUD);
        check(libc::ioctl(fd, IOSSIOSPEED, &raw const speed))?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn configure(_: libc::c_int) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "DMX over a USB serial port runs on Linux and macOS",
    ))
}

impl Port for SerialPort {
    fn set_break(&mut self, on: bool) -> io::Result<()> {
        let request = if on { libc::TIOCSBRK } else { libc::TIOCCBRK };
        // SAFETY: TIOCSBRK and TIOCCBRK take no argument; the fd is ours.
        unsafe { check(libc::ioctl(self.file.as_raw_fd(), request as _)) }
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)
    }

    fn drain(&mut self) -> io::Result<()> {
        // SAFETY: the fd is ours.
        unsafe { check(libc::tcdrain(self.file.as_raw_fd())) }
    }
}
