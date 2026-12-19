//! Local editor history. Replaying an edit still goes through the host.
use super::*;

#[derive(Default)]
struct History {
    undo: Vec<Vec<f64>>,
    redo: Vec<Vec<f64>>,
    alternate: Option<Vec<f64>>,
    current: Vec<f64>,
    comparing: bool,
}

impl History {
    fn observe(&mut self, values: &[f64]) {
        if self.current == values {
            return;
        }
        if !self.current.is_empty() && self.current.len() == values.len() {
            if self.undo.len() >= 64 {
                self.undo.remove(0);
            }
            self.undo.push(std::mem::take(&mut self.current));
            self.redo.clear();
        }
        self.current = values.to_vec();
    }

    fn step(&mut self, forward: bool) {
        let (from, to) = if forward {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(values) = from.pop() {
            to.push(std::mem::replace(&mut self.current, values));
        }
    }

    fn compare(&mut self) {
        let next = self.alternate.take().unwrap_or_else(|| self.current.clone());
        self.alternate = Some(std::mem::replace(&mut self.current, next));
        self.comparing = !self.comparing;
        self.undo.clear();
        self.redo.clear();
    }
}

fn restore(face: &FaceProps, values: &[f64]) {
    for (i, (p, &value)) in face.parameters.iter().zip(values).enumerate() {
        if face.values.get(i).copied().unwrap_or(p.default) != value {
            face.on_change.call((p.id.clone(), value));
        }
    }
}

fn decode(text: &str, count: usize) -> Option<Vec<f64>> {
    let values = text
        .strip_prefix("EQ1 ")?
        .split_whitespace()
        .map(|s| s.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Option<Vec<_>>>()?;
    (values.len() == count).then_some(values)
}

#[component]
pub(super) fn HistoryBar(face: FaceProps, band: usize) -> Element {
    let values = face
        .parameters
        .iter()
        .enumerate()
        .map(|(i, p)| face.values.get(i).copied().unwrap_or(p.default))
        .collect::<Vec<_>>();
    let mut history = use_signal(History::default);
    if history.peek().current != values {
        history.write().observe(&values);
    }
    let mut transfer = use_signal(|| None::<String>);
    let mut whole = use_signal(|| false);
    let mut invalid = use_signal(|| false);
    let mut edit = {
        let face = face.clone();
        move |action: fn(&mut History)| {
            action(&mut history.write());
            restore(&face, &history.peek().current);
        }
    };
    let mut undo = edit.clone();
    let mut redo = edit.clone();
    let start = eq::STAGE_PARAMETERS + band * eq::BAND_PARAMETERS;
    let range = move |all: bool| {
        if all {
            0..eq::PARAMETER_COUNT
        } else {
            start..start + eq::BAND_PARAMETERS
        }
    };
    rsx! {
        button { disabled: history.read().undo.is_empty(), onclick: move |_| undo(|h| h.step(false)), "Undo" }
        button { disabled: history.read().redo.is_empty(), onclick: move |_| redo(|h| h.step(true)), "Redo" }
        button { title: "Switch between two settings. The first switch copies A to B.", onclick: move |_| edit(History::compare),
            if history.read().comparing { "B → A" } else { "A → B" }
        }
        for all in [false, true] {
            button { onclick: move |_| {
                if let Some(slice) = history.peek().current.get(range(all)) {
                    whole.set(all);
                    invalid.set(false);
                    transfer.set(Some(format!("EQ1 {}", slice.iter().map(f64::to_string).collect::<Vec<_>>().join(" "))));
                }
            }, if all { "Transfer preset" } else { "Transfer band" } }
        }
        if let Some(encoded) = transfer() {
            div { style: "width:100%;display:flex;gap:8px",
                input { aria_label: "Copy or paste EQ settings", style: "flex:1", value: "{encoded}", oninput: move |e| transfer.set(Some(e.value())) }
                button { onclick: move |_| {
                    let span = range(whole());
                    let Some(decoded) = decode(&encoded, span.len()) else { invalid.set(true); return };
                    let mut next = history.peek().current.clone();
                    for (i, v) in span.zip(decoded) {
                        next[i] = face.parameters[i].clamp(v);
                    }
                    restore(&face, &next);
                    transfer.set(None);
                }, "Apply" }
                button { onclick: move |_| transfer.set(None), "Close" }
                if invalid() { "Invalid EQ values" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_keeps_both_settings_and_edits_discard_redo() {
        let mut h = History::default();
        h.observe(&[1.]);
        h.observe(&[2.]);
        h.step(false);
        assert_eq!(h.current, [1.]);
        h.step(true);
        h.compare();
        h.observe(&[3.]);
        h.compare();
        assert_eq!(h.current, [2.]);
        h.compare();
        assert_eq!(h.current, [3.]);
        assert!(decode("EQ1 NaN", 1).is_none());
        assert!(decode("EQ1 1", 2).is_none());
        assert_eq!(decode("EQ1 440 -3", 2).unwrap(), [440., -3.]);
    }
}
