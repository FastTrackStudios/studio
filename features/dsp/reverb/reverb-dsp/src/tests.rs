// The one global allocator of the test program: the allocation tests of
// `golden` and `in_place` count through it.
dsp_core::install_counting_allocator!();

mod cloud_character;
mod conv_mod;
mod engine_params;
mod generator_params;
mod controls;
mod golden;
mod impulse_feedback;
mod impulse_params;
mod in_place;
mod ir_metrics;
mod ir_samples;
mod pattern_lanes;
mod reverb;
mod reverb_block;
mod reverb_keyed;
mod reverb_reset;
mod spectra;
mod tail;
mod stability;
mod true_stereo;
mod velvet;
mod voice_params;
