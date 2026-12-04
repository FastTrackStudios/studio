//! Finding the DMX adapter among the machine's serial ports without opening
//! any: Linux's sysfs and macOS's `ioreg`, both made up here, and the
//! choice of the one that reports FTDI's FT232R id (0403:6001).

use std::fs;
use std::path::{Path, PathBuf};

use dmx_artnet::usb::serial::{PortInfo, ports_in_sysfs, ports_on_mac, the_adapter};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dmx-usb-ports-{name}-{}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A tty under `root/class/tty` whose USB device has these ids.
fn usb_tty(root: &Path, tty: &str, bus_port: &str, ids: (&str, &str), serial: Option<&str>, product: &str) {
    let usb_device = root.join("devices/usb1").join(bus_port);
    let port = usb_device.join(format!("{bus_port}:1.0")).join(tty);
    fs::create_dir_all(&port).unwrap();
    fs::write(usb_device.join("idVendor"), format!("{}\n", ids.0)).unwrap();
    fs::write(usb_device.join("idProduct"), format!("{}\n", ids.1)).unwrap();
    fs::write(usb_device.join("product"), format!("{product}\n")).unwrap();
    if let Some(serial) = serial {
        fs::write(usb_device.join("serial"), format!("{serial}\n")).unwrap();
    }
    let class = root.join("class/tty").join(tty);
    fs::create_dir_all(&class).unwrap();
    std::os::unix::fs::symlink(&port, class.join("device")).unwrap();
}

#[test]
fn linux_ports_are_listed_with_their_usb_ids_and_the_adapter_is_picked() {
    let root = scratch("sysfs");
    usb_tty(&root, "ttyACM0", "1-1", ("2341", "0043"), Some("7543"), "Arduino Uno");
    usb_tty(&root, "ttyUSB0", "1-2", ("0403", "6001"), None, "FT232R USB UART");
    fs::create_dir_all(root.join("class/tty/ttyS0")).unwrap();
    let ports = ports_in_sysfs(&root.join("class/tty"), Path::new("/dev"));
    assert_eq!(
        ports,
        [
            PortInfo {
                path: "/dev/ttyACM0".into(),
                usb_id: Some((0x2341, 0x0043)),
                serial: Some("7543".into()),
                product: Some("Arduino Uno".into()),
            },
            PortInfo {
                path: "/dev/ttyUSB0".into(),
                usb_id: Some((0x0403, 0x6001)),
                serial: None,
                product: Some("FT232R USB UART".into()),
            },
        ]
    );
    let adapter = the_adapter(&ports).unwrap();
    assert_eq!(
        adapter.path,
        Path::new("/dev/ttyUSB0"),
        "the FTDI one, though it has no serial number"
    );
    assert!(
        adapter
            .line()
            .contains("0403:6001  no serial number  FT232R USB UART  <- looks like the DMX adapter"),
        "{}",
        adapter.line()
    );
    assert!(!ports[0].line().contains("<-"), "the other device isn't marked");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn no_adapter_or_two_and_a_person_names_it() {
    let other = PortInfo {
        path: "/dev/ttyACM0".into(),
        usb_id: Some((0x2341, 0x0043)),
        serial: None,
        product: None,
    };
    assert!(
        the_adapter(std::slice::from_ref(&other))
            .unwrap_err()
            .contains("is the adapter plugged in")
    );
    assert!(the_adapter(&[]).is_err());
    let adapter = |path: &str| PortInfo {
        path: path.into(),
        usb_id: Some((0x0403, 0x6001)),
        serial: None,
        product: None,
    };
    assert!(
        the_adapter(&[adapter("/dev/ttyUSB0"), adapter("/dev/ttyUSB1")])
            .unwrap_err()
            .contains("more than one")
    );
}

/// Shortened `ioreg -r -c IOUSBHostDevice -l -w0` output: an FTDI adapter
/// and a keyboard.
const IOREG: &str = r#"+-o FT232R USB UART@01120000  <class IOUSBHostDevice, id 0x100000a2c, registered, matched, active, busy 0 (12 ms), retain 22>
  | {
  |   "sessionID" = 1234
  |   "idProduct" = 24577
  |   "USB Product Name" = "FT232R USB UART"
  |   "idVendor" = 1027
  |   "USB Serial Number" = "A10KXYZ1"
  |   "USB Vendor Name" = "FTDI"
  | }
  |
+-o Magic Keyboard@01130000  <class IOUSBHostDevice, id 0x100000b11>
  | {
  |   "idProduct" = 615
  |   "USB Product Name" = "Magic Keyboard"
  |   "idVendor" = 1452
  |   "USB Serial Number" = "F0T123"
  | }
"#;

#[test]
fn mac_ports_are_matched_to_their_usb_device_by_serial_number() {
    let names: Vec<String> = [
        "cu.usbserial-A10KXYZ1",
        "tty.usbserial-A10KXYZ1",
        "cu.Bluetooth-Incoming-Port",
        "cu.usbmodem1101",
    ]
    .map(String::from)
    .to_vec();
    let ports = ports_on_mac(Path::new("/dev"), &names, IOREG);
    assert_eq!(ports.len(), 2, "the callout ports of USB serial devices only: {ports:?}");
    assert_eq!(ports[0].path, Path::new("/dev/cu.usbmodem1101"));
    assert_eq!(ports[0].usb_id, None, "a port no USB device names");
    assert_eq!(ports[1].path, Path::new("/dev/cu.usbserial-A10KXYZ1"));
    assert_eq!(ports[1].usb_id, Some((0x0403, 0x6001)));
    assert_eq!(ports[1].serial.as_deref(), Some("A10KXYZ1"));
    assert_eq!(the_adapter(&ports).unwrap().path, Path::new("/dev/cu.usbserial-A10KXYZ1"));
}
