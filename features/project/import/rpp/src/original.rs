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

use crate::types::fx_chain::{FxParamEnvelope, FxPlugin};
use crate::types::serialize::RppSerialize as _;

/// The word (`signal::Block::texts`) an effect keeps its parameters' modulation
/// under: the `<PROGRAMENV>` blocks REAPER wrote, a line each. Studio plays
/// the parameters unmodulated; an export gives REAPER its modulation back.
pub const MODULATION: &str = "reaper_modulation";

const FIRST_LINE: &str = "REAPER effect 1";
const VALUES: &str = "values";
const ENVELOPES: &str = "envelopes";
const LANES: &str = "lanes";
const POOLS: &str = "pools";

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
    /// Its parameters' envelopes (`<PARMENV`), a line each, and what they
    /// became: each lane's parameter and [`digest`]. Their automation items
    /// play the project's pools: each one's number and digest.
    envelopes: Vec<String>,
    lanes: BTreeMap<u32, u64>,
    pools: BTreeMap<u64, u64>,
}

/// One number for a lane's points (time, value, shape and tension) and
/// whether it plays: the same one only while none of it is changed.
#[must_use]
pub fn digest(plays: bool, points: impl IntoIterator<Item = [f64; 4]>) -> u64 {
    // FNV-1a.
    points
        .into_iter()
        .flatten()
        // A time through another timebase and back is off by its last bit.
        .map(|number| ((number * 1e6).round() as i64).cast_unsigned())
        .chain([u64::from(plays)])
        .flat_map(u64::to_le_bytes)
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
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
            envelopes: Vec::new(),
            lanes: BTreeMap::new(),
            pools: BTreeMap::new(),
        }
    }

    /// With `plugin`'s envelopes `kept`, which became `lanes`, their items
    /// playing `pools`.
    #[must_use]
    pub fn with_envelopes<'a>(
        mut self,
        kept: impl IntoIterator<Item = &'a FxParamEnvelope>,
        lanes: BTreeMap<u32, u64>,
        pools: BTreeMap<u64, u64>,
    ) -> Self {
        let mut text = String::new();
        for envelope in kept {
            envelope.write_rpp(&mut text, "");
        }
        self.envelopes = text.lines().map(|line| line.trim().to_owned()).collect();
        (self.lanes, self.pools) = (lanes, pools);
        self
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
        if !self.envelopes.is_empty() {
            let _ = write!(text, "\n{ENVELOPES}");
            for line in &self.envelopes {
                let _ = write!(text, "\n{line}");
            }
            let _ = write!(text, "\n{LANES}");
            for (parameter, digest) in &self.lanes {
                let _ = write!(text, "\n{parameter} {digest}");
            }
            let _ = write!(text, "\n{POOLS}");
            for (pool, digest) in &self.pools {
                let _ = write!(text, "\n{pool} {digest}");
            }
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
            .by_ref()
            .take_while(|line| *line != ENVELOPES)
            .map(|line| {
                let (key, value) = line.split_once(' ')?;
                Some((key.to_owned(), value.parse().ok()?))
            })
            .collect::<Option<_>>()?;
        let envelopes = lines.by_ref().take_while(|line| *line != LANES).map(str::to_owned).collect();
        let lanes = lines
            .by_ref()
            .take_while(|line| *line != POOLS)
            .map(|line| {
                let (parameter, digest) = line.split_once(' ')?;
                Some((parameter.parse().ok()?, digest.parse().ok()?))
            })
            .collect::<Option<_>>()?;
        let pools = lines
            .map(|line| {
                let (pool, digest) = line.split_once(' ')?;
                Some((pool.parse().ok()?, digest.parse().ok()?))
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
            envelopes,
            lanes,
            pools,
        })
    }

    /// Its envelopes as REAPER reads them, a line each, while `lanes` (each
    /// parameter's [`digest`]) and the pools their items play (`pool`'s) are
    /// still what they became. Those items are numbered on from `instances`.
    #[must_use]
    pub fn envelopes(&self, lanes: &BTreeMap<u32, u64>, pool: impl Fn(u64) -> Option<u64>, instances: &mut i32) -> Option<Vec<String>> {
        let same = self.lanes == *lanes && self.pools.iter().all(|(id, was)| pool(*id) == Some(*was));
        same.then(|| {
            self.envelopes
                .iter()
                .map(|line| match line.strip_prefix("POOLEDENVINST ") {
                    None if line.starts_with('<') || line == ">" => line.clone(),
                    None => format!("  {line}"),
                    Some(item) => {
                        *instances += 1;
                        let number = instances.to_string();
                        // Its number is its twelfth.
                        let fields = item.split_whitespace().enumerate();
                        let fields: Vec<&str> = fields
                            .map(|(field, value)| if field == 11 { number.as_str() } else { value })
                            .collect();
                        format!("  POOLEDENVINST {}", fields.join(" "))
                    }
                })
                .collect()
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
        // With an envelope, given back while its lane is as it was.
        let kept = FxParamEnvelope {
            raw_block: "<PARMENV 0:_Threshold 0 2 1\nPOOLEDENVINST 1 1 2 0 1.5 1 0.4 0.8 1 0 0 9 0 0 0.012 0 1\nPT 0 1 0\n>".to_owned(),
            param: crate::types::fx_chain::FxParamRef { index: 0, name: None },
            minimum: 0.0,
            maximum: 2.0,
            default_value: 1.0,
            label: None,
            eguid: None,
            active: true,
            visible: false,
            armed: false,
            points: Vec::new(),
            automation_items: Vec::new(),
        };
        let lanes = BTreeMap::from([(4, digest(true, [[0.0, 1.0, 0.0, 0.0]]))]);
        let original = original.with_envelopes([&kept], lanes.clone(), BTreeMap::from([(1, 7)]));
        assert_eq!(Original::parse(&original.text()).as_ref(), Some(&original));
        assert_eq!(
            original.envelopes(&lanes, |pool| (pool == 1).then_some(7), &mut 2).unwrap(),
            [
                "<PARMENV 0:_Threshold 0 2 1",
                "  POOLEDENVINST 1 1 2 0 1.5 1 0.4 0.8 1 0 0 3 0 0 0.012 0 1",
                "  PT 0 1 0",
                ">"
            ]
        );
        for changed in [digest(false, [[0.0, 1.0, 0.0, 0.0]]), digest(true, [[0.0, 0.9, 0.0, 0.0]])] {
            assert_eq!(original.envelopes(&BTreeMap::from([(4, changed)]), |_| Some(7), &mut 0), None);
        }
        assert_eq!(original.envelopes(&lanes, |_| Some(8), &mut 0), None, "its pool is another");
        let block = original.block("Glue").unwrap();
        assert_eq!(
            block[0],
            "<VST \"VST: ReaComp (Cockos)\" reacomp.vst.dylib 0 Glue 1919247213<5653547265636D726561636F6D700000> \"\""
        );
        assert_eq!(block[1].trim(), plugin.state_data[0]);
        assert!(original.block("a \" quote").is_none());
    }
}
