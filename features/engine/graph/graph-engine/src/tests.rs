// The one global allocator of the test program (a program has one): the
// allocation tests of `latency_change`, `workers` count through it.
architect::rt::count_allocations!();

mod conformance;
mod controller;
mod latency_change;
mod pump;
mod workers;
