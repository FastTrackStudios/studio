//! Keep live buffers in RAM. A graph and its media store share a ceiling.
//! Construct and release on the control side. The last user of a page
//! releases it, even if several small ports share the same allocator page.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// At 48 kHz, 322 streamed channels with 5.5 seconds each occupy
/// 325 MiB. Leave room for graph ports on Linux, which locks on fault.
/// Platforms that fault every page in immediately keep a smaller cap.
pub const LIVE_BYTES: usize = if cfg!(target_os = "linux") { 384 << 20 } else { 160 << 20 };

#[derive(Clone)]
pub struct Budget(Arc<Mutex<Pages>>);

struct Pages {
    size: usize,
    limit: usize,
    users: BTreeMap<usize, usize>,
    refused: bool,
}

/// Store before the allocations it covers so Rust drops it first.
pub struct Resident {
    budget: Budget,
    ranges: Vec<std::ops::Range<usize>>,
}

thread_local! {
    static PREPARING: std::cell::RefCell<Option<Budget>> = const { std::cell::RefCell::new(None) };
}

/// Run a live effect factory under the device's page budget. Offline work
/// and unrelated threads never inherit it. Restore an outer factory even
/// when loading a model panics.
pub fn preparing<T>(budget: Option<Budget>, make: impl FnOnce() -> T) -> T {
    struct Restore(Option<Budget>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PREPARING.replace(self.0.take());
        }
    }
    let _restore = Restore(PREPARING.replace(budget));
    make()
}

/// Called during construction, after the last resize of the buffers.
pub fn prepared(keep: impl FnOnce(&mut Resident)) -> Option<Resident> {
    let mut guard = PREPARING.with_borrow(|budget| budget.as_ref().map(Budget::resident))?;
    keep(&mut guard);
    Some(guard)
}

impl Budget {
    pub fn new(bytes: usize) -> Self {
        #[cfg(unix)]
        // SAFETY: sysconf takes only the selector.
        let size = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096).max(1);
        #[cfg(not(unix))]
        let size = 4096;
        let limit = bytes.min(allowed()) / size;
        if limit < bytes / size {
            eprintln!(
                "Session audio: requested {bytes} bytes for live buffers, memory lock limit allows {} bytes",
                limit * size
            );
        }
        Self(Arc::new(Mutex::new(Pages {
            size,
            limit,
            users: BTreeMap::new(),
            refused: false,
        })))
    }

    pub fn resident(&self) -> Resident {
        Resident {
            budget: self.clone(),
            ranges: Vec::new(),
        }
    }

    pub fn bytes(&self) -> usize {
        let pages = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pages.users.len() * pages.size
    }
}

impl std::fmt::Debug for Resident {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resident").field("ranges", &self.ranges.len()).finish()
    }
}

impl Resident {
    /// The allocation must stay put until this guard is dropped. The kernel
    /// only sees the address range, never a Rust reference or its contents.
    pub fn keep<T>(&mut self, samples: &[T]) {
        let bytes = std::mem::size_of_val(samples);
        if bytes == 0 {
            return;
        }
        let mut pages = self.budget.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let size = pages.size;
        let at = samples.as_ptr().addr();
        let first = at / size;
        let end = (at + bytes).div_ceil(size);
        let extra = end - first - pages.users.range(first..end).count();
        let result = if extra > pages.limit - pages.users.len() {
            Err(std::io::Error::from(std::io::ErrorKind::OutOfMemory))
        } else if extra > 0 {
            lock(first * size, (end - first) * size)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            if !pages.refused {
                pages.refused = true;
                eprintln!(
                    "Session audio: some live buffers can be swapped out ({error}), locked {} of {} bytes",
                    pages.users.len() * size,
                    pages.limit * size
                );
            }
            return;
        }
        for page in first..end {
            *pages.users.entry(page).or_default() += 1;
        }
        self.ranges.push(first..end);
    }
}

impl Drop for Resident {
    fn drop(&mut self) {
        let mut pages = self.budget.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let size = pages.size;
        for range in self.ranges.drain(..) {
            let mut start = None;
            let end = range.end;
            for page in range {
                let Some(count) = pages.users.get_mut(&page) else { continue };
                *count -= 1;
                if *count == 0 {
                    pages.users.remove(&page);
                    start.get_or_insert(page);
                } else if let Some(begin) = start.take() {
                    unlock(begin * size, (page - begin) * size);
                }
            }
            if let Some(begin) = start {
                unlock(begin * size, (end - begin) * size);
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn allowed() -> usize {
    let mut limit = std::mem::MaybeUninit::uninit();
    // SAFETY: getrlimit fills one rlimit on success.
    if unsafe { libc::getrlimit(libc::RLIMIT_MEMLOCK, limit.as_mut_ptr()) } == 0 {
        // SAFETY: success above.
        usize::try_from(unsafe { limit.assume_init() }.rlim_cur).unwrap_or(usize::MAX)
    } else {
        0
    }
}
#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn allowed() -> usize {
    0
}

#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn lock(address: usize, len: usize) -> std::io::Result<()> {
    let ptr = address as *const libc::c_void;
    #[cfg(target_os = "linux")]
    // SAFETY: kernel validates this page range. No userspace dereference.
    let result = unsafe { libc::syscall(libc::SYS_mlock2, ptr, len, libc::MLOCK_ONFAULT) };
    #[cfg(target_vendor = "apple")]
    // SAFETY: same page range, on the loader before handing off the buffer.
    let result = unsafe { libc::mlock(ptr, len) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn lock(_: usize, _: usize) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

fn unlock(_address: usize, _len: usize) {
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    // SAFETY: release our last reference. An unmapped range is already unlocked.
    unsafe {
        libc::munlock(_address as *const libc::c_void, _len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resident_factory_scope_restores_the_device_after_a_panic() {
        let budget = Budget::new(4096);
        preparing(Some(budget), || {
            assert!(std::panic::catch_unwind(|| preparing(None, || panic!("bad model"))).is_err());
            assert!(prepared(|_| ()).is_some());
            assert!(std::thread::spawn(|| prepared(|_| ()).is_none()).join().unwrap());
        });
        assert!(prepared(|_| ()).is_none());
    }

    #[test]
    fn resident_budget_refuses_a_buffer_larger_than_its_limit() {
        let budget = Budget::new(0);
        let mut held = budget.resident();
        held.keep(&[1u32]);
        assert_eq!(budget.bytes(), 0);
    }

    #[test]
    fn resident_budget_frees_shared_pages_only_after_the_last_port() {
        let data = vec![0u8; 32768];
        let budget = Budget::new(65536);
        let mut first = budget.resident();
        first.keep(&data);
        let n = budget.bytes();
        if n == 0 {
            return;
        } // Some builders grant no locking rights.
        let mut second = budget.resident();
        second.keep(&data);
        assert_eq!(budget.bytes(), n);
        drop(first);
        assert_eq!(budget.bytes(), n);
        drop(second);
        assert_eq!(budget.bytes(), 0);
    }
}

/// The main executable also contains the linked processors. Do not fault
/// in its cold sections. Only reserve the mapping containing this function.
#[cfg(target_os = "linux")]
pub struct Code(usize, usize);

#[cfg(target_os = "linux")]
impl Code {
    pub fn current() -> Option<Self> {
        let address = Self::current as *const () as usize;
        for line in std::fs::read_to_string("/proc/self/maps").ok()?.lines() {
            let (from, to) = line.split_whitespace().next()?.split_once('-')?;
            let start = usize::from_str_radix(from, 16).ok()?;
            let end = usize::from_str_radix(to, 16).ok()?;
            if !(start..end).contains(&address) {
                continue;
            }
            let len = end - start;
            if len > 256 << 20 || allowed() < len + LIVE_BYTES {
                eprintln!("Session audio: skipping code lock for {len} bytes to preserve the buffer allowance");
                return None;
            }
            if let Err(error) = lock(start, len) {
                eprintln!("Session audio: could not keep code resident ({error})");
                return None;
            }
            return Some(Self(start, len));
        }
        None
    }
}
#[cfg(target_os = "linux")]
impl Drop for Code {
    fn drop(&mut self) {
        unlock(self.0, self.1)
    }
}

/// Keep the hot end of a downward-growing audio stack. The thread may
/// be promoted more than once or outlive its initial workgroup token.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
pub(super) fn stack() {
    struct Stack(usize, usize);
    impl Drop for Stack {
        fn drop(&mut self) {
            unlock(self.0, self.1);
        }
    }
    fn acquire() -> Option<Stack> {
        // SAFETY: these operations query the calling thread only. On Linux
        // the attribute object is destroyed on both paths after acquisition.
        let (top, bytes) = unsafe {
            let thread = libc::pthread_self();
            #[cfg(target_os = "linux")]
            {
                let mut attr = std::mem::MaybeUninit::uninit();
                if libc::pthread_getattr_np(thread, attr.as_mut_ptr()) != 0 {
                    return None;
                }
                let mut size = 0;
                let mut base = std::ptr::null_mut();
                let result = libc::pthread_attr_getstack(attr.as_ptr(), &mut base, &mut size);
                libc::pthread_attr_destroy(attr.as_mut_ptr());
                if result != 0 {
                    return None;
                }
                (base.addr().checked_add(size)?, size)
            }
            #[cfg(target_vendor = "apple")]
            {
                (
                    libc::pthread_get_stackaddr_np(thread).addr(),
                    libc::pthread_get_stacksize_np(thread),
                )
            }
        };
        let len = bytes.min(128 << 10);
        let from = top.checked_sub(len)?;
        lock(from, len).ok()?;
        Some(Stack(from, len))
    }
    thread_local! {static STACK:Option<Stack>=acquire();}
    STACK.with(|_| ());
}
