//! A JSFX's state, and the bytes it's kept as: REAPER's own preset blob
//! (`ysfx_preset.cpp` reads the same), so a project's state is the plug-in's
//! state with no translation.
//!
//! The blob is a line of text, the first 64 sliders' values (`-` for one it
//! doesn't have), then a name (here always `""`), then sliders 65 to 256 when
//! any is set; a NUL; then the bytes its `@serialize` wrote, as they are.

/// Every slider's value (zero-based index) and its `@serialize` bytes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JsfxState {
    pub sliders: Vec<(u32, f64)>,
    pub data: Vec<u8>,
}

/// A value as REAPER writes one: the shortest text that reads back the same.
fn written(value: f64) -> String {
    let text = format!("{value}");
    if text.contains('e') || text.contains("inf") || text.contains("NaN") {
        format!("{value:.17}")
    } else {
        text
    }
}

impl JsfxState {
    /// The slider line: the values only (`-` for a slider it lacks), as a
    /// project's `<JS` block holds it.
    pub fn slider_line(&self) -> String {
        let value = |index: u32| self.sliders.iter().find(|(at, _)| *at == index).map(|(_, value)| *value);
        let token = |index: u32| value(index).map_or_else(|| "-".to_string(), written);
        let mut tokens: Vec<String> = (0..64).map(token).collect();
        if self.sliders.iter().any(|(index, _)| *index >= 64) {
            tokens.push("\"\"".into());
            tokens.extend((64..crate::MAX_SLIDERS).map(token));
        }
        tokens.join(" ")
    }

    /// As bytes: the slider line, a NUL, the `@serialize` bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.slider_line().into_bytes();
        bytes.push(0);
        bytes.extend_from_slice(&self.data);
        bytes
    }

    /// From [`to_bytes`](Self::to_bytes)'s bytes, or a slider line alone.
    pub fn from_bytes(bytes: &[u8]) -> JsfxState {
        let line_end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
        let line = String::from_utf8_lossy(&bytes[..line_end]);
        let data = bytes.get(line_end + 1..).unwrap_or(&[]).to_vec();
        JsfxState {
            sliders: parse_line(&line),
            data,
        }
    }

    /// From a project's slider line alone (no `@serialize` bytes).
    pub fn from_slider_line(line: &str) -> JsfxState {
        JsfxState {
            sliders: parse_line(line),
            data: Vec::new(),
        }
    }
}

/// The values of a slider line: the first 64 tokens, then (after the name
/// token) up to 192 more; `-` or anything unreadable is a slider left out.
fn parse_line(line: &str) -> Vec<(u32, f64)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let value = |token: &str| (token != "-").then(|| token.parse::<f64>().ok()).flatten();
    let mut sliders: Vec<(u32, f64)> = tokens
        .iter()
        .take(64)
        .enumerate()
        .filter_map(|(index, token)| Some((index as u32, value(token)?)))
        .collect();
    sliders.extend(
        tokens
            .iter()
            .skip(65)
            .take((crate::MAX_SLIDERS - 64) as usize)
            .enumerate()
            .filter_map(|(k, token)| Some((64 + k as u32, value(token)?))),
    );
    sliders
}
