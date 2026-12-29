//! The pages' letters, with them: they look the same on every device.

use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Inter from 400 to 700, its Latin letters (`assets/fonts/OFL.txt`).
const INTER: &[u8] = include_bytes!("../assets/fonts/inter.woff2");

/// Inter, as a style sheet names it.
pub(crate) fn face() -> &'static str {
    static FACE: LazyLock<String> = LazyLock::new(|| {
        let letters = STANDARD.encode(INTER);
        format!(
            "@font-face {{ font-family: Inter; font-weight: 400 700; font-display: block; src: url(data:font/woff2;base64,{letters}) format(\"woff2\"); }}"
        )
    });
    &FACE
}
