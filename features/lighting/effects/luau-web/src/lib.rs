//! What Luau (mlua's, built from C++ source) needs to run in a browser's
//! wasm32-unknown-unknown, and nothing else. Native builds get an empty
//! crate.
//!
//! - C++ exceptions: Luau's parser and compiler throw. The build script
//!   compiles libc++abi's exception runtime with wasm exception handling
//!   (every browser since 2022) and links libc++ and wasi-libc from the
//!   dev shell.
//! - The C library's calls out (WASI: writes, seeks, the clock) are
//!   answered here, so the module imports nothing a page can't give.
//! - C++'s static constructors run once, from [`ready`] (unless something
//!   ran them already: Bevy's reflection does, on wasm). Defining
//!   `_initialize` makes the linker build a library module (a WASI
//!   "reactor") instead of wrapping every export in constructor and
//!   destructor calls; the destructors would flush C's stdio on every call.
//!
//! Call [`ready`] before the first `mlua::Lua` is made.

/// Runs C++'s static constructors, the first time only.
pub fn ready() {
    #[cfg(target_arch = "wasm32")]
    wasm::_initialize();
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::sync::Once;

    unsafe extern "C" {
        fn __wasm_call_ctors();
        /// Set by a constructor of cxx/unwind_wasm.c's: the constructors ran.
        static luau_web_constructed: i32;
    }

    static CONSTRUCTED: Once = Once::new();

    /// The reactor's entry: the module's static constructors, unless they
    /// have run (Bevy's reflection runs them itself, once, when an app is
    /// made: bevy_reflect's auto-register on wasm). Run twice, Luau's loop.
    #[unsafe(no_mangle)]
    pub extern "C" fn _initialize() {
        CONSTRUCTED.call_once(|| {
            // SAFETY: a plain int, written only by a constructor.
            let ran = unsafe { core::ptr::read_volatile(&raw const luau_web_constructed) } != 0;
            if !ran {
                // SAFETY: the linker's constructor list, not yet run.
                unsafe { __wasm_call_ctors() }
            }
        });
    }

    /// C's `clock()` (Luau's `os.clock`): a browser's wasm has no process
    /// clock, so it reads zero. Effects take their time from the frame.
    #[unsafe(no_mangle)]
    pub extern "C" fn clock() -> i64 {
        0
    }

    /// WASI errno: bad file descriptor.
    const BADF: i32 = 8;

    /// Writes to stdout and stderr (Luau's `print`) are swallowed whole.
    ///
    /// # Safety
    /// wasi-libc's arguments: `len` iovecs at `iovs`, `written` writable.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_fd_write(
        _fd: i32,
        iovs: *const [u32; 2],
        len: i32,
        written: *mut u32,
    ) -> i32 {
        let mut total = 0u32;
        for i in 0..usize::try_from(len).unwrap_or(0) {
            // SAFETY: the caller's iovec array, `len` long.
            total = total.saturating_add(unsafe { (*iovs.add(i))[1] });
        }
        // SAFETY: the caller's out-parameter.
        unsafe { *written = total };
        0
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn __imported_wasi_snapshot_preview1_fd_seek(_fd: i32, _offset: i64, _whence: i32, _to: *mut u64) -> i32 {
        BADF
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn __imported_wasi_snapshot_preview1_fd_close(_fd: i32) -> i32 {
        BADF
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn __imported_wasi_snapshot_preview1_fd_fdstat_get(_fd: i32, _stat: *mut u8) -> i32 {
        BADF
    }

    /// The wall clock reads zero, like [`clock`].
    ///
    /// # Safety
    /// `time` writable.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn __imported_wasi_snapshot_preview1_clock_time_get(_id: i32, _precision: i64, time: *mut u64) -> i32 {
        // SAFETY: the caller's out-parameter.
        unsafe { *time = 0 };
        0
    }
}
