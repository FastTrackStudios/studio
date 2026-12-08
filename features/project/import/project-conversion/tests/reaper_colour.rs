//! Every format written to `.rpp` writes a colour as REAPER reads one,
//! `0x01BBGGRR` (red in the low byte, `0x0100_0000` when chosen), so a red
//! opened from Pro Tools, Ableton or DAWproject is red in REAPER and in
//! Studio's own import (`rpp-to-project`).

use project_conversion::reaper_color;

#[test]
fn red_green_and_blue_go_where_reaper_reads_them() {
    assert_eq!(reaper_color(0xFF, 0, 0), 0x0100_00FF, "red in the low byte");
    assert_eq!(reaper_color(0, 0, 0xFF), 0x01FF_0000, "blue in the high one");
    assert_eq!(
        reaper_color(0xCC, 0x33, 0x33),
        20_132_812,
        "REAPER's own red, as a MARKER line writes it"
    );
    // The marker colour the official converter writes for INTRO: red 0xD6, green 0x7C, blue 0xFF.
    assert_eq!(reaper_color(0xD6, 0x7C, 0xFF), 0x01FF_7CD6);
}
