//! The host against the plug-ins built in this workspace (`test-plugins`),
//! through the crate's `clap-scan` helper: `env!("CARGO_BIN_EXE_clap-scan")`
//! is set only for a crate's integration tests, so these are its one test
//! program rather than modules of the library.

// One allocator counted for the whole program (`host` and `no_alloc` read it).
architect::rt::count_allocations!();

// The program's modules sit in tests/integration/ (a file directly in tests/
// would be a test program of its own).
#[path = "integration/host.rs"]
mod host;
#[path = "integration/layout.rs"]
mod layout;
#[path = "integration/no_alloc.rs"]
mod no_alloc;
#[path = "integration/restart.rs"]
mod restart;
#[path = "integration/sidechain.rs"]
mod sidechain;
#[path = "integration/timeline.rs"]
mod timeline;
