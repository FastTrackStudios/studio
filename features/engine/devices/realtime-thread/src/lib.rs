//! **A thread made real-time for audio**: the audio callback's, the graph's
//! workers', the render ahead's. Scheduled like any other thread, it is
//! pre-empted whenever the machine is busy, and a few milliseconds off the
//! CPU mid-block is a dropout however fast the render is (old Studio's
//! `daw/audio/src/io/realtime.rs` at `6985ad98f`, which did Linux only).
//!
//! - **macOS**: the thread gets the time-constraint policy for the device's
//!   block (`thread_policy_set`: its period, 90% of it to compute, the
//!   block as its constraint), then joins the audio device's IO workgroup
//!   when there is one ([`Workgroup::of_default_output`]), so the system
//!   schedules it with the device's own thread, on the performance cores.
//!   The time-constraint policy is always permitted to a user process.
//! - **Linux**: `SCHED_FIFO` at the role's priority (reset on fork), else
//!   `SCHED_RR` at it; both need `RLIMIT_RTPRIO` (the `audio` group,
//!   rtkit's limits). Refused, the thread stays as it was.
//! - Elsewhere: left as it was.
//!
//! Never silent: [`promote_current`] says what the thread got
//! ([`Granted`]), and a refusal says why ([`Granted::Normal`]); the engine
//! shows it in its health readings.

pub mod resident;

use std::{fmt, sync::Arc, time::Duration};

/// What a thread is for: its place among the real-time threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The audio callback's thread.
    Audio,
    /// A worker of the graph, running a block's steps beside the audio
    /// thread: as urgent as it (the block waits for it), a step below it.
    Worker,
    /// The render ahead: a thread of throughput, not of a deadline, below
    /// the audio threads, which it must never hold up. On macOS it gets the
    /// user-interactive QoS class (the performance cores), never the
    /// time-constraint policy, which throttles a thread that computes longer
    /// than it said, as one rendering ahead flat out does (measured: 10x then
    /// 28x slower than real time, against 3.8x as user-interactive). On
    /// Linux, normal scheduling niced to -10, never real-time (a busy
    /// real-time thread starves the desktop).
    Ahead,
}

impl Role {
    /// Its `SCHED_FIFO`/`SCHED_RR` priority on Linux: above every ordinary
    /// thread, below PipeWire's data loop and a PTP daemon (80 and up),
    /// which must never wait on us.
    #[must_use]
    pub const fn priority(self) -> i32 {
        match self {
            Role::Audio => 60,
            Role::Worker => 59,
            Role::Ahead => 50,
        }
    }
}

/// What a thread was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Granted {
    /// The time-constraint policy, and a member of the audio device's IO
    /// workgroup (macOS).
    Workgroup,
    /// The time-constraint policy (macOS), with no workgroup to join.
    TimeConstraint,
    /// `SCHED_FIFO` at this priority (Linux).
    Fifo(i32),
    /// `SCHED_RR` at this priority (Linux), `SCHED_FIFO` refused.
    RoundRobin(i32),
    /// Left at normal priority, and why.
    Normal(String),
}

impl Granted {
    /// Whether the system schedules it as real-time.
    #[must_use]
    pub const fn is_realtime(&self) -> bool {
        !matches!(self, Granted::Normal(_))
    }
}

impl fmt::Display for Granted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Granted::Workgroup => f.write_str("audio workgroup"),
            Granted::TimeConstraint => f.write_str("time-constraint"),
            Granted::Fifo(priority) => write!(f, "SCHED_FIFO {priority}"),
            Granted::RoundRobin(priority) => write!(f, "SCHED_RR {priority}"),
            Granted::Normal(why) => write!(f, "normal ({why})"),
        }
    }
}

/// The audio device's IO workgroup (macOS 11 and later): the threads that
/// work for the device's IO thread join it. Released when dropped.
pub struct Workgroup {
    #[cfg(target_os = "macos")]
    raw: *mut std::ffi::c_void,
}

// SAFETY: an os_workgroup_t is an OS object, safe to use from any thread
// (joining and leaving are each the calling thread's own).
unsafe impl Send for Workgroup {}
// SAFETY: as above.
unsafe impl Sync for Workgroup {}

impl fmt::Debug for Workgroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Workgroup")
    }
}

impl Workgroup {
    /// The default output device's IO workgroup: the device the engine
    /// plays through. `None` where there is none (another platform, no
    /// device, an older macOS).
    #[must_use]
    pub fn of_default_output() -> Option<Workgroup> {
        #[cfg(target_os = "macos")]
        {
            mac::default_output_workgroup().map(|raw| Workgroup { raw })
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

impl Drop for Workgroup {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        // SAFETY: `raw` was returned retained by CoreAudio, released once.
        unsafe {
            mac::os_release(self.raw);
        }
    }
}

/// A thread's promotion: while it lives, the thread is in the workgroup it
/// joined; dropped (on the same thread), it leaves it. The scheduling policy
/// stays.
pub struct Promoted {
    pub granted: Granted,
    #[cfg(target_os = "macos")]
    joined: Option<(Arc<Workgroup>, Box<mac::Token>)>,
}

impl fmt::Debug for Promoted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Promoted").field("granted", &self.granted).finish()
    }
}

impl Drop for Promoted {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some((workgroup, mut token)) = self.joined.take() {
            // SAFETY: joined on this thread with this token (a `Promoted` is
            // not `Send`: it is dropped on the thread that made it).
            unsafe { mac::os_workgroup_leave(workgroup.raw, &raw mut *token) };
        }
    }
}

/// Make the calling thread real-time for `role`, for blocks of `period`
/// (macOS: the time-constraint policy's period), joining `workgroup` where
/// one is given (macOS). Says what it got. Call it from the thread itself.
#[must_use]
#[allow(unused_variables)]
pub fn promote_current(role: Role, period: Duration, workgroup: Option<&Arc<Workgroup>>) -> Promoted {
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    if role != Role::Ahead {
        resident::stack();
    }
    #[cfg(target_os = "macos")]
    {
        if role == Role::Ahead {
            return mac::interactive();
        }
        mac::promote(period, workgroup)
    }
    #[cfg(target_os = "linux")]
    {
        if role == Role::Ahead {
            return Promoted { granted: linux::niced() };
        }
        Promoted {
            granted: linux::promote(role.priority()),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Promoted {
            granted: Granted::Normal("no real-time scheduling on this platform".into()),
        }
    }
}

/// A thread of this process that another one watches: what takes real-time
/// scheduling from it once it holds a core for longer than it should.
#[derive(Clone, Copy, Debug)]
pub struct Watched {
    #[cfg(target_os = "macos")]
    port: libc::thread_act_t,
}

impl Watched {
    /// The calling thread.
    #[must_use]
    pub fn current() -> Watched {
        Watched {
            // SAFETY: the calling thread's own port, borrowed from it.
            #[cfg(target_os = "macos")]
            port: unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) },
        }
    }

    /// Schedule it like any other thread from now on, whatever it's doing.
    /// True when the system did (macOS only). The thread must not have ended.
    pub fn calm(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            let mut policy = libc::thread_extended_policy { timeshare: 1 };
            // SAFETY: a thread of this process; `policy` is the flavour's
            // struct and outlives the call, which only reads it.
            unsafe {
                libc::thread_policy_set(
                    self.port,
                    libc::THREAD_EXTENDED_POLICY as u32,
                    (&raw mut policy).cast(),
                    libc::THREAD_EXTENDED_POLICY_COUNT,
                ) == 0
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// Whether the system schedules it as real-time now (macOS; `false`
    /// elsewhere, and when the system won't say).
    #[must_use]
    pub fn is_realtime(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            let mut policy = libc::thread_time_constraint_policy {
                period: 0,
                computation: 0,
                constraint: 0,
                preemptible: 0,
            };
            let mut count = libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT;
            // Asked for its own; set by the kernel when it has none.
            let mut has_none = 0;
            // SAFETY: a thread of this process; the kernel writes at most
            // `count` words of `policy`.
            let status = unsafe {
                libc::thread_policy_get(
                    self.port,
                    libc::THREAD_TIME_CONSTRAINT_POLICY as u32,
                    (&raw mut policy).cast(),
                    &raw mut count,
                    &raw mut has_none,
                )
            };
            status == 0 && has_none == 0
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

/// The processor time the calling thread has used: what it was off its
/// core for, pre-empted or asleep, isn't in it. `None` where the system
/// doesn't say. Real-time safe.
#[must_use]
pub fn cpu_time() -> Option<Duration> {
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    {
        let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: the calling thread's own clock, written to `now`.
        let said = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut now) } == 0;
        let (seconds, nanos) = (u64::try_from(now.tv_sec).ok()?, u32::try_from(now.tv_nsec).ok()?);
        said.then(|| Duration::new(seconds, nanos))
    }
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    {
        None
    }
}

/// The other way: the calling thread made a background worker's, so work
/// that can wait (pictures made for a view) never takes the cores the
/// window, the GPU's driver and the audio run on. macOS: the background
/// QoS class (the efficiency cores, slowly: at the utility class, three
/// picture workers still cost Out of the Black's frames 1.4 ms on an M4
/// while they ran); Linux: nice 10. True when the system took it. Call it
/// from the thread itself.
#[must_use]
pub fn lower_current() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the calling thread's own class.
        unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0) == 0 }
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the calling thread's own id and priority.
        unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            libc::setpriority(libc::PRIO_PROCESS, tid, 10) == 0
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

thread_local! {
    /// What [`give_way`] made of this thread: none, it's as any other; else
    /// whether it gives way now (none yet: not asked).
    static GIVING: std::cell::Cell<Option<Option<bool>>> = const { std::cell::Cell::new(None) };
}

/// The calling thread made one that works beside the sound: a render or a
/// listen, for as long as the thread lasts. Its [`give_way_while`] is heard
/// from here on. Linux: nice 10 from now on, which costs it nothing while
/// the cores are free.
pub fn give_way() {
    GIVING.set(Some(None));
    #[cfg(target_os = "linux")]
    {
        // Refused: it works as any other thread does, as before.
        let _ = lower_current();
    }
}

/// Whether something plays now that a thread made by [`give_way`] is to let
/// through; of any other thread, nothing. macOS: the utility QoS class
/// while it does and the default one while it doesn't, since a class there
/// costs a thread its speed even with the cores free, and can be taken back.
/// The system is asked only when `busy` changes.
pub fn give_way_while(busy: bool) {
    if GIVING.get().is_none_or(|now| now == Some(busy)) {
        return;
    }
    GIVING.set(Some(Some(busy)));
    #[cfg(target_os = "macos")]
    {
        let class = if busy {
            libc::qos_class_t::QOS_CLASS_UTILITY
        } else {
            libc::qos_class_t::QOS_CLASS_DEFAULT
        };
        // Refused: it stays as it was.
        // SAFETY: the calling thread's own class.
        let _ = unsafe { libc::pthread_set_qos_class_self_np(class, 0) };
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Granted;

    /// How far up the render ahead's thread is niced: ahead of ordinary
    /// threads, never real-time.
    pub(super) const NICE: i32 = -10;

    /// The render ahead's thread on Linux: normal scheduling, niced up
    /// where the system allows it. Never `SCHED_FIFO`: it computes flat out
    /// whenever it is behind, and a real-time thread doing that holds every
    /// ordinary thread (the window, the desktop) off its core until the
    /// kernel's real-time throttling (95% by default) lets them in.
    pub(super) fn niced() -> Granted {
        // SAFETY: the calling thread's own id and priority.
        let ok = unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as libc::id_t;
            libc::setpriority(libc::PRIO_PROCESS, tid, NICE) == 0
        };
        if ok {
            Granted::Normal(format!("nice {NICE}: a thread of throughput"))
        } else {
            Granted::Normal(format!(
                "nice {NICE} refused ({}): a thread of throughput",
                std::io::Error::last_os_error()
            ))
        }
    }

    pub(super) fn promote(priority: i32) -> Granted {
        let param = libc::sched_param { sched_priority: priority };
        // SAFETY: pid 0 is the calling thread; `param` outlives the call,
        // which only reads it.
        if unsafe { libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &raw const param) } == 0 {
            return Granted::Fifo(priority);
        }
        let fifo = std::io::Error::last_os_error();
        // SAFETY: as above.
        if unsafe { libc::sched_setscheduler(0, libc::SCHED_RR | libc::SCHED_RESET_ON_FORK, &raw const param) } == 0 {
            return Granted::RoundRobin(priority);
        }
        Granted::Normal(format!("SCHED_FIFO and SCHED_RR refused: {fifo}"))
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::{ffi::c_void, sync::Arc, time::Duration};

    use super::{Granted, Promoted, Workgroup};

    /// `os_workgroup_join_token_opaque_s` (`os/workgroup_base.h`, 64-bit).
    #[repr(C)]
    pub(super) struct Token {
        sig: u32,
        opaque: [u8; 36],
    }

    #[repr(C)]
    struct PropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    const fn code(name: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*name)
    }

    const SYSTEM_OBJECT: u32 = 1;
    const DEFAULT_OUTPUT_DEVICE: u32 = code(b"dOut");
    const IO_THREAD_WORKGROUP: u32 = code(b"oswg");
    const SCOPE_GLOBAL: u32 = code(b"glob");
    const ELEMENT_MAIN: u32 = 0;

    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyData(
            object: u32,
            address: *const PropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> i32;
    }

    /// `mach_timebase_info_data_t` (`mach/mach_time.h`).
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
        fn os_workgroup_join(workgroup: *mut c_void, token: *mut Token) -> i32;
        pub(super) fn os_workgroup_leave(workgroup: *mut c_void, token: *mut Token);
        pub(super) fn os_release(object: *mut c_void);
    }

    /// Property `selector` of `object`, a `T`.
    fn property<T: Copy>(object: u32, selector: u32) -> Option<T> {
        let address = PropertyAddress {
            selector,
            scope: SCOPE_GLOBAL,
            element: ELEMENT_MAIN,
        };
        let mut value = std::mem::MaybeUninit::<T>::uninit();
        let mut size = u32::try_from(size_of::<T>()).ok()?;
        // SAFETY: `value` has room for `size` bytes; the call writes at most
        // that and says how many it wrote.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                &raw const address,
                0,
                std::ptr::null(),
                &raw mut size,
                value.as_mut_ptr().cast(),
            )
        };
        // SAFETY: on success it wrote a whole `T`.
        (status == 0 && size as usize == size_of::<T>()).then(|| unsafe { value.assume_init() })
    }

    pub(super) fn default_output_workgroup() -> Option<*mut c_void> {
        let device: u32 = property(SYSTEM_OBJECT, DEFAULT_OUTPUT_DEVICE)?;
        if device == 0 {
            return None;
        }
        let workgroup: *mut c_void = property(device, IO_THREAD_WORKGROUP)?;
        (!workgroup.is_null()).then_some(workgroup)
    }

    /// `duration` in mach absolute time units.
    fn ticks(duration: Duration) -> u32 {
        let mut timebase = Timebase { numer: 0, denom: 0 };
        // SAFETY: writes the struct it's handed.
        unsafe { mach_timebase_info(&raw mut timebase) };
        if timebase.numer == 0 {
            return 0;
        }
        let ticks = duration.as_nanos() * u128::from(timebase.denom) / u128::from(timebase.numer);
        u32::try_from(ticks).unwrap_or(u32::MAX)
    }

    /// The user-interactive QoS class: first on the performance cores, as
    /// long as it runs.
    pub(super) fn interactive() -> Promoted {
        // SAFETY: the calling thread's own class.
        let status = unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
        let why = if status == 0 {
            "user-interactive QoS: a thread of throughput".to_string()
        } else {
            format!("the user-interactive QoS class refused: {status}")
        };
        Promoted {
            granted: Granted::Normal(why),
            joined: None,
        }
    }

    pub(super) fn promote(period: Duration, workgroup: Option<&Arc<Workgroup>>) -> Promoted {
        let period = period.max(Duration::from_micros(500));
        let mut policy = libc::thread_time_constraint_policy {
            period: ticks(period),
            // 90% of the block, not half: a mix needing more than half its
            // block on one thread trips the kernel's real-time fail-safe,
            // which demotes the thread, and a demoted worker holds the
            // device thread up until it too is demoted: measured (the mix
            // bench's bad bus, Buffer Guard off, 64 frames, load 10): 51 to
            // 132 blocks in 6 s at half, about 1,210 at 90%, 4,450 at
            // normal priority. A mix that fits sees no difference (608
            // blocks of 3,004 late at 90%, 654 to 685 at half).
            computation: ticks(period * 9 / 10),
            constraint: ticks(period),
            preemptible: 1,
        };
        // SAFETY: the calling thread's own port; `policy` is the flavour's
        // struct and outlives the call, which only reads it.
        let status = unsafe {
            libc::thread_policy_set(
                libc::pthread_mach_thread_np(libc::pthread_self()),
                libc::THREAD_TIME_CONSTRAINT_POLICY as u32,
                (&raw mut policy).cast(),
                libc::THREAD_TIME_CONSTRAINT_POLICY_COUNT,
            )
        };
        if status != 0 {
            return Promoted {
                granted: Granted::Normal(format!(
                    "thread_policy_set refused the time-constraint policy: kern_return {status}"
                )),
                joined: None,
            };
        }
        let Some(workgroup) = workgroup else {
            return Promoted {
                granted: Granted::TimeConstraint,
                joined: None,
            };
        };
        let mut token = Box::new(Token { sig: 0, opaque: [0; 36] });
        // SAFETY: the workgroup lives while `Promoted` holds it; the token
        // is boxed, so it stays where the join wrote it until the leave.
        if unsafe { os_workgroup_join(workgroup.raw, &raw mut *token) } == 0 {
            Promoted {
                granted: Granted::Workgroup,
                joined: Some((Arc::clone(workgroup), token)),
            }
        } else {
            Promoted {
                granted: Granted::TimeConstraint,
                joined: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread asks and is told what it got: on macOS the time-constraint
    /// policy is always given; elsewhere it's real-time or says why not.
    #[test]
    fn a_thread_is_told_what_it_got() {
        let got = std::thread::spawn(|| promote_current(Role::Worker, Duration::from_micros(2_667), None).granted.clone())
            .join()
            .unwrap();
        #[cfg(target_os = "macos")]
        assert_eq!(got, Granted::TimeConstraint);
        #[cfg(not(target_os = "macos"))]
        assert!(
            got.is_realtime() || matches!(&got, Granted::Normal(why) if !why.is_empty()),
            "{got}"
        );
    }

    /// With the device's workgroup, a thread joins it and leaves when its
    /// promotion is dropped (on a machine with an output device).
    #[test]
    fn a_thread_joins_the_devices_workgroup_where_there_is_one() {
        let Some(workgroup) = Workgroup::of_default_output().map(Arc::new) else {
            return;
        };
        let got = std::thread::spawn(move || {
            let promoted = promote_current(Role::Worker, Duration::from_micros(2_667), Some(&workgroup));
            let granted = promoted.granted.clone();
            drop(promoted);
            granted
        })
        .join()
        .unwrap();
        assert_eq!(got, Granted::Workgroup);
    }

    /// Another thread takes real-time scheduling from one that's busy.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_time_thread_is_calmed_by_another() {
        let (say, said) = std::sync::mpsc::channel();
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let busy = std::thread::spawn(move || {
            let promoted = promote_current(Role::Worker, Duration::from_micros(5_333), None);
            say.send(Watched::current()).unwrap();
            ended.recv().unwrap_err();
            drop(promoted);
        });
        let thread = said.recv().unwrap();
        assert!(thread.is_realtime());
        assert!(thread.calm());
        assert!(!thread.is_realtime());
        drop(end);
        busy.join().unwrap();
    }

    #[test]
    fn the_roles_sit_below_the_audio_thread() {
        assert!(Role::Audio.priority() > Role::Worker.priority());
        assert!(Role::Worker.priority() > Role::Ahead.priority());
        assert_eq!(Granted::Fifo(59).to_string(), "SCHED_FIFO 59");
    }

    /// A render's thread took the cores from the sound's helpers as any
    /// other did.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_that_gives_way_is_niced_and_its_neighbour_is_not() {
        fn nice() -> i32 {
            // SAFETY: the calling thread's own id and priority.
            unsafe { libc::getpriority(libc::PRIO_PROCESS, libc::syscall(libc::SYS_gettid) as libc::id_t) }
        }
        let before = nice();
        let gave = std::thread::spawn(|| {
            give_way();
            give_way_while(true);
            nice()
        });
        // Run nicer than that already, it stays as nice.
        assert_eq!(gave.join().unwrap(), before.max(10));
        let other = std::thread::spawn(|| {
            give_way_while(true);
            nice()
        });
        assert_eq!((other.join().unwrap(), nice()), (before, before));
    }
}
