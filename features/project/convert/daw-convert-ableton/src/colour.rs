use daw_convert_rpp::reaper_color;

/// Map Ableton color index (0-69) to a REAPER colour ([`reaper_color`]).
///
/// Ableton uses a fixed 70-color palette. For now, we use a simplified
/// 7-hue mapping. A full palette can be added later.
pub(crate) fn ableton_color_to_rgb(color_index: i32) -> u32 {
    let (r, g, b): (u32, u32, u32) = match color_index % 7 {
        0 => (0xFF, 0x00, 0x00), // Red
        1 => (0xFF, 0xA5, 0x00), // Orange
        2 => (0xFF, 0xFF, 0x00), // Yellow
        3 => (0x00, 0xFF, 0x00), // Green
        4 => (0x00, 0xBF, 0xFF), // Blue
        5 => (0x80, 0x00, 0xFF), // Purple
        6 => (0xFF, 0x69, 0xB4), // Pink
        _ => (0x80, 0x80, 0x80), // Gray (unreachable)
    };
    reaper_color(r, g, b)
}
