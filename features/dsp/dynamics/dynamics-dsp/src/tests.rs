// The one global allocator of the test program: the allocation tests of
// `golden`, `model`, and `pro_c_parity` count through it.
dsp_core::install_counting_allocator!();

mod capture_release;
mod classic_gate;
mod gain_law;
mod gate_engine;
mod golden;
mod history;
mod model;
mod pro_c_parity;
mod true_peak;
