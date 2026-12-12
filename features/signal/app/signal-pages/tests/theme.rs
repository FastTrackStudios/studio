//! The rig frame's colours are Signal's palette (`launcher_view::theme::SIGNAL`).
//!
//! `signal-live-view` draws with inline styles and Blitz drops an SVG paint that uses
//! `var()`, so its tokens are values, and the crate may not depend on `launcher-view`
//! (that would recompile it on every edit below). The palette is written in one place;
//! this holds each token to the role it names.

use launcher_view::theme::SIGNAL;
use signal_live_view::tokens::*;

#[test]
fn the_rig_frame_wears_signals_palette() {
    let roles = [
        ("DESK", DESK, SIGNAL.desk),
        ("WELL", WELL, SIGNAL.desk),
        ("SHEET", SHEET, SIGNAL.sheet),
        ("MAIN", MAIN, SIGNAL.sheet),
        ("SHEET_2", SHEET_2, SIGNAL.surface),
        ("RULE", RULE, SIGNAL.rule_soft),
        ("RULE_STRONG", RULE_STRONG, SIGNAL.rule),
        ("UP", UP, SIGNAL.rule),
        ("INK", INK, SIGNAL.ink),
        ("INK_2", INK_2, SIGNAL.ink_2),
        ("INK_3", INK_3, SIGNAL.ink_3),
        ("LIVE", LIVE, SIGNAL.accent),
        ("ON_LIVE", ON_LIVE, SIGNAL.accent_ink),
        ("FOCUS_FG", FOCUS_FG, SIGNAL.accent_hover),
        ("MODIFIED", MODIFIED, SIGNAL.warn),
        ("WARN", WARN, SIGNAL.warn),
        ("VOID", VOID, SIGNAL.err),
    ];
    for (name, token, role) in roles {
        assert_eq!(token, role, "{name} is not the palette's role any more");
    }
}

/// `LIVE_BG` is the accent at 12 %: a literal, since a const cannot format.
#[test]
fn the_live_wash_is_the_accent() {
    let hex = SIGNAL.accent.trim_start_matches('#');
    let [r, g, b] = [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
    assert_eq!(LIVE_BG, format!("rgba({r},{g},{b},0.12)"));
}

/// A tape's colour is data matched by value: the old frame's grey stays, and reads as the third ink.
#[test]
fn the_idle_grey_still_reads_as_the_third_ink() {
    assert_eq!(DIM, "#3f3f46");
    assert_eq!(tape_ink(DIM), INK_3);
}
