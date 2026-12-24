//! Go to a bar or a section by typing it: `12` (or `bar 12`) is bar 12,
//! `ch` the next section whose name starts so, `ch 2` the second of them.
//! What is found is selected, so Space plays from there.

use app_frame::look::{INK, RIM};
use chart::ChartPage;
use dioxus::prelude::*;
use notation_view::gesture::Selected;

use crate::state::Keyflow;

/// What `typed` names in `page`, looked for from bar `from` on and then from
/// the top.
#[must_use]
pub fn find(page: &ChartPage, typed: &str, from: u32) -> Option<Selected> {
    let typed = typed.trim().to_lowercase();
    let number = typed.strip_prefix("bar").unwrap_or(&typed).trim();
    if let Ok(bar) = number.parse::<u32>() {
        // As the page numbers them, a pickup not counted. Past the end: the
        // last bar.
        let nth = (bar as usize).checked_sub(1)?;
        let last = page.bars().last()?;
        let found = page.bars().filter(|bar| !bar.pickup).nth(nth).unwrap_or(last);
        return Some(Selected::Bar(found.number));
    }
    if typed.is_empty() {
        return None;
    }
    // `chorus 2`: a section called that, else the second that starts so.
    let first_bar = |n: usize| {
        page.sections
            .get(n)
            .and_then(|section| section.bars.first())
            .map(|bar| Selected::Bar(bar.number))
    };
    let starting = |with: &str| -> Vec<usize> {
        let with = with.to_owned();
        (0..page.sections.len())
            .filter(|n| page.sections[*n].name.to_lowercase().starts_with(&with))
            .collect()
    };
    let named = starting(&typed);
    let after = named
        .iter()
        .copied()
        .find(|n| page.sections[*n].bars.first().is_some_and(|bar| bar.number > from));
    if let Some(n) = after.or(named.first().copied()) {
        return first_bar(n);
    }
    let (name, nth) = typed.rsplit_once(' ').or_else(|| {
        let digits = typed.len() - typed.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        (digits > 0).then(|| typed.split_at(typed.len() - digits))
    })?;
    let nth = nth.parse::<usize>().ok()?.checked_sub(1)?;
    first_bar(*starting(name.trim()).get(nth)?)
}

/// The field, over the chart while it's open.
#[component]
pub fn GoTo() -> Element {
    let mut keyflow: Keyflow = use_context();
    let mut open = keyflow.going_to;
    let mut typed = use_signal(String::new);
    let page = keyflow.last_page;
    if !open() {
        return rsx! {};
    }
    let found = find(&page.read(), &typed(), 0).is_some();
    let mut shut = move || {
        typed.set(String::new());
        open.set(false);
        keyflow.page_takes_keys();
    };
    let edge = if found || typed.read().trim().is_empty() { RIM } else { "#B4545A" };
    rsx! {
        div { "data-go-to": "", style: "position:absolute; inset:0; z-index:50;", onclick: move |_| shut(),
            input {
                "data-go-to-field": "",
                r#type: "text",
                placeholder: "Bar or section",
                autocomplete: "off",
                enterkeyhint: "go",
                value: "{typed}",
                style: "position:absolute; top:64px; left:50%; transform:translateX(-50%); width:min(280px, 80%); height:44px; box-sizing:border-box; \
                        padding:0 14px; border-radius:12px; border:1px solid {edge}; background:#1D1E22; color:{INK}; font-size:17px;",
                onmounted: move |event| async move { let _ = event.set_focus(true).await; },
                onclick: move |event| event.stop_propagation(),
                oninput: move |event| typed.set(event.value()),
                // The field's keys are its own.
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => {
                            let from = keyflow.page.peek().selected.bar().unwrap_or(0);
                            let to = find(&page.peek(), &typed.peek(), from);
                            if let Some(to) = to {
                                keyflow.go(crate::actions::SpaceId::Chart);
                                shut();
                                let _ = keyflow.keys().select(to);
                            }
                        }
                        "Escape" => shut(),
                        _ => {}
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chart::{PageBar, PageSection};

    use super::*;

    fn song() -> ChartPage {
        let mut number = 0;
        let sections = ["Intro", "Verse 1", "Chorus", "Verse 2", "Chorus", "Outro"]
            .map(|name| PageSection {
                name: name.into(),
                bars: (0..4)
                    .map(|_| {
                        number += 1;
                        PageBar {
                            number,
                            meter: (4, 4),
                            ..PageBar::default()
                        }
                    })
                    .collect(),
            })
            .to_vec();
        ChartPage {
            sections,
            ..ChartPage::default()
        }
    }

    #[test]
    fn a_bar_is_found_by_its_number_and_a_section_by_how_its_name_starts() {
        let page = song();
        for (typed, from, bar) in [
            ("12", 0, 12),
            (" bar 3 ", 0, 3),
            ("99", 0, 24),
            ("ch", 0, 9),
            // The next one, then round to the first.
            ("Ch", 9, 17),
            ("ch", 17, 9),
            ("ch 2", 0, 17),
            ("ch2", 0, 17),
            ("verse 2", 0, 13),
            ("v2", 0, 13),
            ("o", 0, 21),
        ] {
            assert_eq!(find(&page, typed, from), Some(Selected::Bar(bar)), "{typed} from {from}");
        }
        let mut led_in = song();
        led_in.sections[0].bars[0].pickup = true;
        assert_eq!(find(&led_in, "1", 0), Some(Selected::Bar(2)), "bar 1 is after the pickup");
        assert_eq!(led_in.called_from_to(1, 3, "–"), "Pickup to bar 2");
        assert_eq!(led_in.called_from_to(2, 3, "–"), "Bars 1–2");
        for nothing in ["", "0", "bridge", "ch 3", "é"] {
            assert_eq!(find(&page, nothing, 0), None, "{nothing}");
        }
        assert_eq!(find(&ChartPage::default(), "4", 0), None);
    }
}
