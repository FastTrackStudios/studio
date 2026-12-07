//! The frames' shared memory: one POSIX shared-memory object holding a few
//! slots of RGBA pixels, made by the viewer and mapped by Studio.
//!
//! Who may touch a slot is said on the socket, not in the memory: the
//! viewer writes a slot only while it's its own (never sent, or released),
//! then sends `Frame`; Studio reads it only between that `Frame` and its
//! `Release`. A write before a send on one side and a read after the
//! receive on the other is ordered by the socket's system calls.
//!
//! `shm_open` rather than a file: on macOS a mapped file under `/tmp` is
//! written back to disk while it's mapped, 30 frames a second of it; a
//! shared-memory object never is (on Linux it's a file in `/dev/shm`, a
//! tmpfs). Studio unlinks the name once it has mapped it, so nothing is left
//! behind when either side stops, and the viewer unlinks it too if Studio
//! never got that far.

use std::{
    ffi::CString,
    fs::File,
    io,
    os::fd::FromRawFd as _,
    sync::atomic::{AtomicU32, Ordering},
};

/// How the pixels sit in each slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    /// Bytes from one row to the next.
    pub stride: u32,
    pub slots: u8,
}

impl Layout {
    /// Rows of `width` RGBA pixels, packed.
    #[must_use]
    pub fn packed(width: u32, height: u32, slots: u8) -> Layout {
        Layout { width, height, stride: width.saturating_mul(4), slots }
    }

    /// Bytes in one slot.
    #[must_use]
    pub fn slot_len(&self) -> usize {
        self.stride as usize * self.height as usize
    }

    /// Bytes in the whole object.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slot_len() * usize::from(self.slots)
    }

    /// Whether there's nothing to map.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the slots hold `width` pixels a row in `stride` bytes.
    fn holds_its_rows(&self) -> bool {
        self.stride as usize >= self.width as usize * 4
    }
}

/// The mapping, the viewer's to write or Studio's to read.
enum Mapping {
    Write(memmap2::MmapMut),
    Read(memmap2::Mmap),
}

/// One set of frame slots in shared memory.
pub struct Ring {
    name: String,
    layout: Layout,
    map: Mapping,
    /// The viewer made it, and unlinks the name when it goes.
    made: bool,
}

/// A name no other ring has: this process and a count. Short, because
/// macOS takes 31 bytes at most.
fn fresh_name() -> String {
    // layout:allow(static) a count of the rings this process has made, for their names
    static MADE: AtomicU32 = AtomicU32::new(0);
    format!("/svz{:x}.{:x}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed))
}

fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a shared-memory name with a NUL in it"))
}

/// `shm_open(name, flags, 0600)` as a file.
fn shm_file(name: &str, flags: libc::c_int) -> io::Result<File> {
    let c = c_name(name)?;
    // SAFETY: `c` is a NUL-terminated string that outlives the call.
    let fd = unsafe { libc::shm_open(c.as_ptr(), flags, 0o600 as libc::c_uint) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `shm_open` just returned this descriptor, and nothing else owns it.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Take `name` off the system's list (the memory lives on while mapped).
/// Whether it was there.
pub fn unlink(name: &str) -> bool {
    let Ok(c) = c_name(name) else { return false };
    // SAFETY: `c` is a NUL-terminated string that outlives the call.
    unsafe { libc::shm_unlink(c.as_ptr()) == 0 }
}

impl Ring {
    /// A new ring of `layout`, the viewer's to write.
    ///
    /// # Errors
    /// The system wouldn't make or size the object, or map it.
    pub fn create(layout: Layout) -> io::Result<Ring> {
        if layout.is_empty() || !layout.holds_its_rows() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("no frames fit {layout:?}")));
        }
        let name = fresh_name();
        let file = shm_file(&name, libc::O_CREAT | libc::O_EXCL | libc::O_RDWR)?;
        let made = (|| {
            file.set_len(layout.len() as u64)?;
            // SAFETY: the object is ours alone until its name is sent;
            // Studio only reads it, and only slots handed to it.
            unsafe { memmap2::MmapMut::map_mut(&file) }
        })();
        match made {
            Ok(map) => Ok(Ring { name, layout, map: Mapping::Write(map), made: true }),
            Err(why) => {
                unlink(&name);
                Err(why)
            }
        }
    }

    /// The ring the viewer named, Studio's to read. The name is unlinked
    /// once it's mapped: nothing else needs to find it.
    ///
    /// # Errors
    /// There's no such object, or it's smaller than `layout` says.
    pub fn open(name: &str, layout: Layout) -> io::Result<Ring> {
        if layout.is_empty() || !layout.holds_its_rows() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("no frames fit {layout:?}")));
        }
        let file = shm_file(name, libc::O_RDONLY)?;
        let len = file.metadata()?.len();
        if len < layout.len() as u64 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name} holds {len} bytes, not {}", layout.len())));
        }
        // SAFETY: read-only; the viewer writes a slot only while Studio
        // isn't reading it (the socket says whose each slot is).
        let map = unsafe { memmap2::Mmap::map(&file)? };
        unlink(name);
        Ok(Ring { name: name.to_owned(), layout, map: Mapping::Read(map), made: false })
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The pixels of `slot`, `stride` bytes a row.
    #[must_use]
    pub fn slot(&self, slot: u8) -> Option<&[u8]> {
        let bytes: &[u8] = match &self.map {
            Mapping::Write(map) => map,
            Mapping::Read(map) => map,
        };
        let len = self.layout.slot_len();
        (slot < self.layout.slots).then(|| bytes.get(usize::from(slot) * len..(usize::from(slot) + 1) * len)).flatten()
    }

    /// The pixels of `slot` to write: the viewer's ring only.
    pub fn slot_mut(&mut self, slot: u8) -> Option<&mut [u8]> {
        let len = self.layout.slot_len();
        let count = self.layout.slots;
        match &mut self.map {
            Mapping::Write(map) => (slot < count).then(|| map.get_mut(usize::from(slot) * len..(usize::from(slot) + 1) * len)).flatten(),
            Mapping::Read(_) => None,
        }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        if self.made {
            // Studio unlinked it already, unless it never mapped it.
            unlink(&self.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_viewer_writes_in_a_slot_studio_reads_there() {
        let layout = Layout::packed(3, 2, 3);
        let mut ring = Ring::create(layout).unwrap();
        assert!(ring.name().len() <= 31, "macOS's limit: {}", ring.name());
        ring.slot_mut(1).unwrap().copy_from_slice(&[7; 24]);
        let studio = Ring::open(ring.name(), layout).unwrap();
        assert_eq!(studio.slot(1).unwrap(), &[7; 24]);
        assert_eq!(studio.slot(0).unwrap(), &[0; 24], "the other slots untouched");
        // Written after Studio mapped it: the same memory, not a copy.
        ring.slot_mut(2).unwrap()[0] = 200;
        assert_eq!(studio.slot(2).unwrap()[0], 200);
        assert!(studio.slot(3).is_none(), "three slots");
    }

    #[test]
    fn opening_unlinks_the_name_and_studio_never_writes() {
        let layout = Layout::packed(2, 2, 2);
        let ring = Ring::create(layout).unwrap();
        let mut studio = Ring::open(ring.name(), layout).unwrap();
        assert!(studio.slot_mut(0).is_none(), "Studio's mapping is read-only");
        assert!(Ring::open(ring.name(), layout).is_err(), "nothing else finds it once Studio has it");
        assert!(!unlink(ring.name()), "gone already");
    }

    #[test]
    fn a_ring_studio_never_mapped_is_unlinked_when_the_viewer_drops_it() {
        let layout = Layout::packed(2, 2, 2);
        let name = Ring::create(layout).unwrap().name().to_owned();
        assert!(Ring::open(&name, layout).is_err(), "dropped with its name");
    }

    #[test]
    fn a_ring_smaller_than_its_layout_or_empty_is_refused() {
        let ring = Ring::create(Layout::packed(2, 2, 1)).unwrap();
        // Past a page: macOS rounds the object's size up to one.
        assert!(Ring::open(ring.name(), Layout::packed(1024, 1024, 1)).is_err());
        assert!(Ring::create(Layout::packed(0, 2, 1)).is_err());
        assert!(Ring::create(Layout { width: 4, height: 1, stride: 8, slots: 1 }).is_err(), "a row doesn't fit its stride");
    }
}
