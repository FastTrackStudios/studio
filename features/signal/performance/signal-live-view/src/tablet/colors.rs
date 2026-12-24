//! From old Studio `perform-ui/src/colors.rs`, verbatim: the name colours and the stack tapes.

/// The hues a song can be: none of them the live green or the danger red.
pub const SONG_PALETTE: [&str; 14] = [
    "#38bdf8", "#60a5fa", "#818cf8", "#a78bfa", "#c084fc", "#e879f9", "#f472b6", "#fb7185", "#fb923c", "#fbbf24", "#facc15", "#a3e635",
    "#2dd4bf", "#22d3ee",
];

/// FNV-1a, 32-bit, over UTF-16 code units (JavaScript's `charCodeAt`).
#[must_use]
pub fn fnv1a(text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for unit in text.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// A colour from a name alone.
#[must_use]
pub fn name_colour(name: &str) -> &'static str {
    SONG_PALETTE[fnv1a(&name.trim().to_lowercase()) as usize % SONG_PALETTE.len()]
}

/// The special stack's tape (the prototype's `--tape-special`).
pub const TAPE_SPECIAL: &str = "#3f3f46";
/// Gaffer tape: a stack with no colour of its own (`--tape-gaffer`).
pub const TAPE_GAFFER: &str = "#1d1d22";

/// A stack's tape colour (the prototype's `tapeFor`): the five stack
/// colours, Special's grey, and gaffer black for anything else.
pub fn tape_for(stack: &str) -> &'static str {
    match stack.trim().to_ascii_lowercase().as_str() {
        "clean" => "#38bdf8",
        "crunch" => "#2563eb",
        "drive" | "rhythm" => "#f97316",
        // A bass's top-gain stack is its lead.
        "lead" | "fuzz" => "#ef4444",
        "ambient" => "#06b6d4",
        // A bass's synth stack (an octave, a sweep).
        "synth" => "#a78bfa",
        "special" => TAPE_SPECIAL,
        _ => TAPE_GAFFER,
    }
}

/// A tape as a mark or a label: gaffer reads as quiet ink.
pub fn tape_mark(stack: &str) -> &'static str {
    match tape_for(stack) {
        TAPE_GAFFER => super::tokens::INK_3,
        t => t,
    }
}
