//! The graph with every media kind in it, run as the engine runs it: the
//! tests that moved here from the processor-graph spike (its all-media
//! graph, latency and compensation, meters, no allocation while it's
//! reconfigured, and the overhead bound). One test binary, so one link.

architect::rt::count_allocations!();

#[allow(dead_code)] // each test module uses part of it
mod common;
#[allow(dead_code)] // the toys keep their whole surface; the tests use part of it
mod toys;

mod graph;
mod latency;
mod meters;
mod no_alloc;
mod overhead;
