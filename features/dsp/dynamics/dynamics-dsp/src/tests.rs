// The one global allocator of the test program: the allocation tests of
// `golden` and `model` count through it.
dsp_core::install_counting_allocator!();

mod capture_release;
mod gain_law;
mod gate_engine;
mod golden;
mod model;
