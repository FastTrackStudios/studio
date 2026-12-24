//! An effect of REAPER's played as one of Studio's own, with what REAPER
//! wrote for it: the text a converted block keeps as its state, so an
//! export gives REAPER its own effect back.
//!
//! The import writes one ([`Original::of`], with the values it converted
//! to); the export reads it ([`Original::parse`]) and gives REAPER the block
//! ([`Original::block`]) while the values are still those
//! ([`Original::untouched`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::types::fx_chain::FxPlugin;

const FIRST_LINE: &str = "REAPER effect 1";
const VALUES: &str = "values";

/// A converted effect as REAPER had it, and the values it became.
#[derive(Debug, Clone, PartialEq)]
pub struct Original {
    /// The name its block is shown by when the user gave it none.
    pub shown: String,
    /// The header's plug-in name, file and flags.
    name: String,
    file: String,
    flags: String,
    /// The header after the user's name.
    tail: String,
    /// The state's lines, as REAPER wrote them.
    lines: Vec<String>,
    values: BTreeMap<String, f64>,
}

impl Original {
    /// `plugin` as it was read, converted to `values` and shown as `shown`.
    #[must_use]
    pub fn of(plugin: &FxPlugin, shown: &str, values: &[(String, f64)]) -> Self {
        let header = plugin.header_extra.as_ref();
        Self {
            shown: shown.to_owned(),
            name: plugin.name.clone(),
            file: plugin.file.clone(),
            flags: header.map_or_else(|| "0".to_owned(), |header| header.flags.trim().to_owned()),
            tail: header.map_or_else(String::new, |header| header.tail.trim().to_owned()),
            lines: plugin.block_lines().into_iter().map(str::to_owned).collect(),
            values: values.iter().cloned().collect(),
        }
    }

    /// The text a block keeps as its state.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = [FIRST_LINE, &self.shown, &self.name, &self.file, &self.flags, &self.tail].join("\n");
        for line in &self.lines {
            let _ = write!(text, "\n{line}");
        }
        let _ = write!(text, "\n{VALUES}");
        for (key, value) in &self.values {
            // `{:?}` reads back as the same number.
            let _ = write!(text, "\n{key} {value:?}");
        }
        text
    }

    /// What [`text`](Self::text) wrote; `None` for any other state.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        (lines.next()? == FIRST_LINE).then_some(())?;
        let mut next = || lines.next().map(str::to_owned);
        let (shown, name, file, flags, tail) = (next()?, next()?, next()?, next()?, next()?);
        let state: Vec<String> = lines.by_ref().take_while(|line| *line != VALUES).map(str::to_owned).collect();
        let values = lines
            .map(|line| {
                let (key, value) = line.split_once(' ')?;
                Some((key.to_owned(), value.parse().ok()?))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            shown,
            name,
            file,
            flags,
            tail,
            lines: state,
            values,
        })
    }

    /// Whether `values` are still what the effect was converted to.
    #[must_use]
    pub fn untouched(&self, values: &BTreeMap<String, f64>) -> bool {
        let same = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(1.0);
        self.values.len() == values.len()
            && self
                .values
                .iter()
                .all(|(key, value)| values.get(key).is_some_and(|now| same(*value, *now)))
    }

    /// The `<VST` block REAPER reads, a line each, with the user's name for
    /// it (`""` for none). `None` for a name no header can hold.
    #[must_use]
    pub fn block(&self, custom: &str) -> Option<Vec<String>> {
        if [custom, &self.name, &self.file].iter().any(|name| name.contains(['"', '\n'])) {
            return None;
        }
        // REAPER quotes a name only when it's empty or has a space.
        let word = |name: &str| {
            if name.is_empty() || name.contains(char::is_whitespace) {
                format!("\"{name}\"")
            } else {
                name.to_owned()
            }
        };
        let header = format!(
            "<VST {} {} {} {} {}",
            word(&self.name),
            word(&self.file),
            self.flags,
            word(custom),
            self.tail
        );
        let state = self.lines.iter().map(|line| format!("  {line}"));
        Some(
            std::iter::once(header.trim_end().to_owned())
                .chain(state)
                .chain([">".to_owned()])
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_original_reads_back_as_written_until_a_value_moves() {
        let plugin = crate::stock_fx::StockFx::into_fx_plugin(crate::stock_fx::ReaComp::new().threshold_db(-18.0));
        let values = vec![("ratio".to_owned(), 4.0), ("threshold".to_owned(), 0.1 + 0.2)];
        let original = Original::of(&plugin, "Studio Compressor", &values);
        assert_eq!(Original::parse(&original.text()).as_ref(), Some(&original));
        let mut now: BTreeMap<_, _> = values.into_iter().collect();
        assert!(original.untouched(&now));
        now.insert("ratio".to_owned(), 4.1);
        assert!(!original.untouched(&now));
        assert_eq!(Original::parse("AAEC"), None);
        let block = original.block("Glue").unwrap();
        assert_eq!(
            block[0],
            "<VST \"VST: ReaComp (Cockos)\" reacomp.vst.dylib 0 Glue 1919247213<5653547265636D726561636F6D700000> \"\""
        );
        assert_eq!(block[1].trim(), plugin.state_data[0]);
        assert!(original.block("a \" quote").is_none());
    }
}
