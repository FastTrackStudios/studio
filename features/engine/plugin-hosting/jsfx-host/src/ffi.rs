//! ysfx's C interface (`ysfx/include/ysfx.h`), the part this crate uses.

#![allow(non_camel_case_types, dead_code)]

use core::ffi::c_char;

pub type ysfx_real = f64;

#[repr(C)]
pub struct ysfx_config_t {
    _opaque: [u8; 0],
}

#[repr(C)]
pub struct ysfx_t {
    _opaque: [u8; 0],
}

pub const YSFX_MAX_SLIDERS: u32 = 256;
pub const YSFX_MAX_CHANNELS: u32 = 64;

pub const YSFX_LOG_INFO: u32 = 0;
pub const YSFX_LOG_WARNING: u32 = 1;
pub const YSFX_LOG_ERROR: u32 = 2;

pub type ysfx_log_reporter_t = unsafe extern "C" fn(userdata: isize, level: u32, message: *const c_char);

pub const YSFX_SECTION_SERIALIZE: u32 = 6;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ysfx_slider_range_t {
    pub def: ysfx_real,
    pub min: ysfx_real,
    pub max: ysfx_real,
    pub inc: ysfx_real,
}

pub const YSFX_PLAYBACK_STOPPED: u32 = 0;
pub const YSFX_PLAYBACK_PLAYING: u32 = 1;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ysfx_time_info_t {
    pub tempo: ysfx_real,
    pub playback_state: u32,
    pub time_position: ysfx_real,
    pub beat_position: ysfx_real,
    pub time_signature: [u32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ysfx_midi_event_t {
    pub bus: u32,
    pub offset: u32,
    pub size: u32,
    pub data: *const u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ysfx_state_slider_t {
    pub index: u32,
    pub value: ysfx_real,
}

#[repr(C)]
pub struct ysfx_state_t {
    pub sliders: *mut ysfx_state_slider_t,
    pub slider_count: u32,
    pub data: *mut u8,
    pub data_size: usize,
}

unsafe extern "C" {
    pub fn ysfx_config_new() -> *mut ysfx_config_t;
    pub fn ysfx_config_free(config: *mut ysfx_config_t);
    pub fn ysfx_set_import_root(config: *mut ysfx_config_t, root: *const c_char);
    pub fn ysfx_set_data_root(config: *mut ysfx_config_t, root: *const c_char);
    pub fn ysfx_register_builtin_audio_formats(config: *mut ysfx_config_t);
    pub fn ysfx_set_log_reporter(config: *mut ysfx_config_t, reporter: ysfx_log_reporter_t);
    pub fn ysfx_set_user_data(config: *mut ysfx_config_t, userdata: isize);

    pub fn ysfx_new(config: *mut ysfx_config_t) -> *mut ysfx_t;
    pub fn ysfx_free(fx: *mut ysfx_t);
    pub fn ysfx_load_file(fx: *mut ysfx_t, filepath: *const c_char, loadopts: u32) -> bool;
    pub fn ysfx_get_name(fx: *mut ysfx_t) -> *const c_char;
    pub fn ysfx_get_author(fx: *mut ysfx_t) -> *const c_char;
    pub fn ysfx_get_num_inputs(fx: *mut ysfx_t) -> u32;
    pub fn ysfx_get_num_outputs(fx: *mut ysfx_t) -> u32;
    pub fn ysfx_has_section(fx: *mut ysfx_t, kind: u32) -> bool;

    pub fn ysfx_slider_exists(fx: *mut ysfx_t, index: u32) -> bool;
    pub fn ysfx_slider_get_name(fx: *mut ysfx_t, index: u32) -> *const c_char;
    pub fn ysfx_slider_get_range(fx: *mut ysfx_t, index: u32, range: *mut ysfx_slider_range_t) -> bool;
    pub fn ysfx_slider_is_enum(fx: *mut ysfx_t, index: u32) -> bool;
    pub fn ysfx_slider_get_value(fx: *mut ysfx_t, index: u32) -> ysfx_real;
    pub fn ysfx_slider_set_value(fx: *mut ysfx_t, index: u32, value: ysfx_real, notify: bool);

    pub fn ysfx_compile(fx: *mut ysfx_t, compileopts: u32) -> bool;
    pub fn ysfx_is_compiled(fx: *mut ysfx_t) -> bool;
    pub fn ysfx_set_block_size(fx: *mut ysfx_t, blocksize: u32);
    pub fn ysfx_set_sample_rate(fx: *mut ysfx_t, samplerate: ysfx_real);
    pub fn ysfx_set_midi_capacity(fx: *mut ysfx_t, capacity: u32, extensible: bool);
    pub fn ysfx_init(fx: *mut ysfx_t);
    pub fn ysfx_get_pdc_delay(fx: *mut ysfx_t) -> ysfx_real;

    pub fn ysfx_set_time_info(fx: *mut ysfx_t, info: *const ysfx_time_info_t);
    pub fn ysfx_send_midi(fx: *mut ysfx_t, event: *const ysfx_midi_event_t) -> bool;
    pub fn ysfx_receive_midi(fx: *mut ysfx_t, event: *mut ysfx_midi_event_t) -> bool;
    pub fn ysfx_process_double(
        fx: *mut ysfx_t,
        ins: *const *const f64,
        outs: *const *mut f64,
        num_ins: u32,
        num_outs: u32,
        num_frames: u32,
    );

    pub fn ysfx_load_state(fx: *mut ysfx_t, state: *mut ysfx_state_t) -> bool;
    pub fn ysfx_save_state(fx: *mut ysfx_t) -> *mut ysfx_state_t;
    pub fn ysfx_state_free(state: *mut ysfx_state_t);
}
