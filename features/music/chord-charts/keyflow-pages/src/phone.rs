//! The phone's arrangement ([`crate::arrangement`]): the engraved chart
//! alone under two bars of touch-sized buttons, and the palette, the Text
//! and the Inspector as a sheet from the foot, one at a time. Every button
//! is an [`Action`] of the list, as the toolbar's and the palette's are.

use app_frame::look::{DIM, FAINT, Grounds, INK, PILL, RIM};
use app_frame::slots::{Part, SlotAction};
use app_frame::song::{NoteValue, typed_bpm, typed_meter};
use dioxus::prelude::*;

use crate::actions::{Action, InputMode, SpaceId};
use crate::arrangement::{self, Arrangement, Sheet, TOUCH};
use crate::parts::{self, ACCENT};
use crate::state::Keyflow;
use crate::theory::shown;

impl Keyflow {
    /// How the window is arranged now: by the width it was last measured at.
    #[must_use]
    pub fn arrangement(&self) -> Arrangement {
        Arrangement::of((*self.viewport.read()).map(|(width, _)| width))
    }

    /// The window measured at `width` by `height` (logical px): kept when
    /// it's changed by a pixel or more, so the arrangement follows it.
    pub fn measured(self, width: f64, height: f64) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let mut viewport = self.viewport;
        let changed = viewport
            .peek()
            .is_none_or(|(w, h)| (w - width).abs() >= 1.0 || (h - height).abs() >= 1.0);
        if changed {
            viewport.set(Some((width, height)));
        }
    }

    /// Whether it's a phone's.
    #[must_use]
    pub fn phone(&self) -> bool {
        self.arrangement() == Arrangement::Phone
    }

    /// The width the engraved chart has, px: the window's less the sidebars
    /// shown; none while the window isn't measured (the page at 100%).
    #[must_use]
    pub fn chart_room(&self) -> Option<f32> {
        let (width, _) = (*self.viewport.read())?;
        let layout = self.spaces.read().current().layout;
        Some(match Arrangement::of(Some(width)) {
            Arrangement::Phone => width as f32,
            Arrangement::Docked => arrangement::chart_width(&arrangement::docked(layout, width), width) as f32,
        })
    }

    /// The layout as shown: a phone's is the centre alone (its panels are
    /// sheets, its bars its own), a docked one's fits the width.
    #[must_use]
    pub fn shown_layout(&self) -> app_frame::slots::Layout {
        let layout = self.spaces.read().current().layout;
        match (*self.viewport.read(), self.arrangement()) {
            (Some((width, height)), Arrangement::Docked) => arrangement::for_height(arrangement::docked(layout, width), height),
            (_, Arrangement::Phone) => app_frame::slots::Layout::CENTRE_ONLY,
            (None, Arrangement::Docked) => layout,
        }
    }

    /// A panel's action ([`Action::Palette`], [`Action::TextPanel`],
    /// [`Action::Inspector`]): on a phone the sheet of that panel, in the
    /// others' place; docked, the sidebar, the other giving way when the two
    /// don't fit. The reason, when it couldn't be done.
    pub(crate) fn show_panel(mut self, action: Action, slots: SlotAction) -> Option<String> {
        if self.phone() {
            let open = *self.sheet.peek();
            self.sheet.set(arrangement::sheet_after(open, action));
            return None;
        }
        let registry = parts::registry();
        let width = (*self.viewport.peek()).map(|(width, _)| width);
        let Some(width) = width else {
            return self.spaces.write().apply(slots, &registry).err().map(|why| why.to_string());
        };
        let mut spaces = self.spaces.write();
        for before in arrangement::before_panel(spaces.current().layout, width) {
            if let Err(why) = spaces.apply(before, &registry) {
                return Some(why.to_string());
            }
        }
        if let Err(why) = spaces.apply(slots, &registry) {
            return Some(why.to_string());
        }
        let after = arrangement::slot_of(slots).and_then(|slot| arrangement::after_panel(spaces.current().layout, slot, width));
        after
            .and_then(|after| spaces.apply(after, &registry).err())
            .map(|why| why.to_string())
    }
}

/// A button the thumb can find: [`TOUCH`] px at least each way, lit in
/// Keyflow's magenta; what it says is the action's.
#[component]
fn Touch(mark: &'static str, action: Action, #[props(default)] lit: bool, #[props(default)] grow: bool, children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    let (bg, ink, rim) = if lit { (ACCENT, "#ffffff", ACCENT) } else { (PILL, INK, RIM) };
    let flex = if grow { "1 1 0" } else { "none" };
    let title = format!("{} ({})", action.label(), action.key());
    rsx! {
        button {
            "data-phone": "{mark}",
            "data-action": "{action.id()}",
            "data-lit": "{lit}",
            title: "{title}",
            r#type: "button",
            style: "flex:{flex}; min-width:{TOUCH}px; height:{TOUCH}px; box-sizing:border-box; padding:0 10px; display:flex; align-items:center; justify-content:center; gap:6px; \
                    border-radius:10px; border:1px solid {rim}; background:{bg}; color:{ink}; font:600 13px system-ui, sans-serif; white-space:nowrap; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| keyflow.run(action),
            {children}
        }
    }
}

/// A glyph of the bar, 20 px.
fn glyph(body: Element) -> Element {
    rsx! { svg { width: "20", height: "20", view_box: "0 0 16 16", style: "flex:none; width:20px; height:20px;", {body} } }
}

/// The phone's two bars: where to go, the transport and the panels; then
/// how notes go in and the chart's tempo, meter and key.
#[component]
pub fn PhoneBar() -> Element {
    let keyflow: Keyflow = use_context();
    let space = keyflow.space();
    let page = keyflow.last_page.read().clone();
    let sheet = (keyflow.sheet)();
    let playing = (keyflow.playhead)() >= 0.0;
    let mode = keyflow.page.read().input.mode;
    let chart_name = if page.title.is_empty() {
        "Chart".to_owned()
    } else {
        page.title.clone()
    };
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let on = |panel: Sheet| sheet == Some(panel);
    let meter = if page.meter.0 == 0 || page.meter.1 == 0 {
        (4, 4)
    } else {
        page.meter
    };
    let tempo = page.tempo.unwrap_or(120.0);
    let key = page.key.as_deref().map(shown).unwrap_or_default();
    rsx! {
        div {
            "data-phone-bar": "",
            style: "flex:none; display:flex; flex-direction:column; gap:6px; padding:max(6px, env(safe-area-inset-top)) 8px 6px; background:{Grounds::KEYFLOW.bar}; border-bottom:2px solid {Grounds::KEYFLOW.seam}; min-width:0;",
            div { style: "display:flex; align-items:center; gap:6px; min-width:0;",
                Touch { mark: "home", action: Action::Space(SpaceId::Home), lit: space == SpaceId::Home,
                    {glyph(rsx! { path { d: "M2.5 7.5 8 3l5.5 4.5M4 6.5V13h3V9.5h2V13h3V6.5", fill: "none", stroke: ink(space == SpaceId::Home), stroke_width: "1.4", stroke_linejoin: "round", stroke_linecap: "round" } })}
                }
                Touch { mark: "chart", action: Action::Space(SpaceId::Chart), lit: space == SpaceId::Chart, grow: true,
                    span { style: "min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{chart_name}" }
                }
                if space == SpaceId::Chart {
                    Touch { mark: "play", action: if playing { Action::Stop } else { Action::Play }, lit: playing,
                        {glyph(if playing {
                            rsx! { rect { x: "4", y: "4", width: "8", height: "8", rx: "1.2", fill: "#ffffff" } }
                        } else {
                            rsx! { path { d: "M5 3.2v9.6L12.8 8z", fill: INK } }
                        })}
                    }
                    Touch { mark: "palette", action: Action::Palette, lit: on(Sheet::Palette),
                        {glyph(rsx! { rect { x: "2", y: "3", width: "12", height: "10", rx: "1.5", fill: "none", stroke: ink(on(Sheet::Palette)), stroke_width: "1.4" } path { d: "M6 3v10", stroke: ink(on(Sheet::Palette)), stroke_width: "1.4" } })}
                    }
                    Touch { mark: "text", action: Action::TextPanel, lit: on(Sheet::Text),
                        {glyph(rsx! { path { d: "M3 4h10M3 7h8M3 10h10M3 13h6", fill: "none", stroke: ink(on(Sheet::Text)), stroke_width: "1.3", stroke_linecap: "round" } })}
                    }
                    Touch { mark: "inspector", action: Action::Inspector, lit: on(Sheet::Inspector),
                        {glyph(rsx! { circle { cx: "8", cy: "8", r: "5.5", fill: "none", stroke: ink(on(Sheet::Inspector)), stroke_width: "1.4" } path { d: "M8 7.2v4M8 4.8v.2", stroke: ink(on(Sheet::Inspector)), stroke_width: "1.6", stroke_linecap: "round" } })}
                    }
                }
            }
            if space == SpaceId::Chart {
                div { style: "display:flex; align-items:center; flex-wrap:wrap; gap:6px; min-width:0;",
                    for each in InputMode::ALL {
                        Touch { key: "{each.name()}", mark: "input", action: Action::Input(each), lit: mode == each.mode(), grow: true, "{each.name()}" }
                    }
                    Touch { mark: "tempo", action: Action::Inspector, lit: false,
                        span { style: "color:{DIM};", "♩" }
                        "{tempo:.0} · {meter.0}/{meter.1}"
                    }
                    Touch { mark: "key", action: Action::Inspector, lit: false,
                        span { style: "color:{DIM};", "Key" }
                        if key.is_empty() { "–" } else { "{key}" }
                    }
                }
            }
        }
    }
}

/// A part drawn in a scope of its own: swapped for another, its state goes
/// with it (the frame's own `PartHere`, for a sheet).
#[component]
fn SheetPart(part: Part) -> Element {
    (part.draw)()
}

/// The sheet over the foot of the chart: its title and a close button,
/// then the panel's part.
#[component]
pub fn SheetOver(sheet: Sheet, height: f64) -> Element {
    let registry = parts::registry();
    let Some(part) = registry.get(sheet.part()).copied() else {
        return rsx! {};
    };
    let grounds = Grounds::KEYFLOW;
    rsx! {
        div {
            "data-sheet": "{sheet.part()}",
            style: "flex:none; height:{height}px; display:flex; flex-direction:column; min-height:0; background:{grounds.panel}; border-top:1px solid {grounds.rule}; \
                    border-radius:14px 14px 0 0; box-shadow:0 -8px 24px rgba(0,0,0,0.5); padding-bottom:env(safe-area-inset-bottom);",
            div { style: "flex:none; height:{TOUCH + 4.0}px; display:flex; align-items:center; gap:8px; padding:0 6px 0 16px;",
                div { style: "flex:1 1 0; font-size:11px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT};", "{sheet.title()}" }
                Touch { mark: "close", action: Action::CloseSheet,
                    {glyph(rsx! { path { d: "M4 4l8 8M12 4l-8 8", fill: "none", stroke: INK, stroke_width: "1.6", stroke_linecap: "round" } })}
                }
            }
            div { style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column;",
                SheetPart { key: "{part.id}", part }
            }
        }
    }
}

/// The phone's chart column: the bars, the chart, and the sheet over its
/// foot. The chart gives up the sheet's height (so its selected beat stays
/// in sight above it).
#[component]
pub fn PhoneColumn(children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    let mut area = use_signal(|| 0.0_f64);
    let sheet = (keyflow.sheet)().filter(|_| keyflow.space() == SpaceId::Chart);
    // The room changed under the Text sheet (a keyboard came up): the
    // caret's line is brought into view, in a browser, where the editor's
    // text is the page's own to scroll.
    #[cfg(target_arch = "wasm32")]
    use_effect(move || {
        let (_room, open) = (area(), (keyflow.sheet)());
        if open == Some(Sheet::Text) {
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_millis(80)).await;
                let _ = document::eval(CARET_IN_VIEW).await;
            });
        }
    });
    rsx! {
        div { "data-phone": "column", style: "position:absolute; inset:0; display:flex; flex-direction:column; min-height:0; overflow:clip; background:#0A0609;",
            PhoneBar {}
            div {
                style: "position:relative; flex:1 1 0; min-height:0; display:flex; flex-direction:column; overflow:clip;",
                onresize: move |event: ResizeEvent| {
                    if let Ok(size) = event.get_content_box_size()
                        && (size.height - area.peek().to_owned()).abs() >= 1.0
                    {
                        area.set(size.height);
                    }
                },
                div { style: "position:relative; flex:1 1 0; min-height:0;", {children} }
                Said {}
                if let Some(sheet) = sheet {
                    // One sheet's scope each: Palette's hooks are not Text's.
                    SheetOver { key: "{sheet.part()}", sheet, height: arrangement::sheet_height(area()) }
                }
            }
        }
    }
}

/// What the last action refused or has to say (the status line's, which a
/// phone has none of): over the sheet's top, so a press's answer is seen.
#[component]
fn Said() -> Element {
    let keyflow: Keyflow = use_context();
    let said = keyflow.said.read().clone();
    let note = keyflow.note.read().clone();
    let (words, ink) = match (said, note) {
        (Some(said), _) => (said, "#FD7273"),
        (None, Some(note)) => (note, INK),
        (None, None) => return rsx! {},
    };
    rsx! {
        div { "data-phone-said": "", style: "flex:none; padding:8px 14px; background:{Grounds::KEYFLOW.panel}; border-top:1px solid {RIM}; color:{ink}; font-size:13px; line-height:1.3;", "{words}" }
    }
}

/// Scrolls the Text panel's editor so the caret's line is in view: run when
/// its room changes (the window made shorter by a keyboard).
#[cfg(target_arch = "wasm32")]
const CARET_IN_VIEW: &str = "
    const caret = getSelection();
    const root = document.querySelector('[data-panel=\"text\"]');
    if (caret && caret.rangeCount && root && root.contains(caret.anchorNode)) {
        const line = caret.getRangeAt(0).getClientRects()[0];
        let box = caret.anchorNode.nodeType === 1 ? caret.anchorNode : caret.anchorNode.parentElement;
        while (box && box !== root && !(box.scrollHeight > box.clientHeight + 2 && /auto|scroll|hidden/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
        if (line && box && box !== root) {
            const view = box.getBoundingClientRect();
            if (line.bottom > view.bottom - 8) box.scrollTop += line.bottom - view.bottom + 8;
            else if (line.top < view.top + 8) box.scrollTop -= view.top - line.top + 8;
        }
    }
";

/// One line of the chart's song display, typed on a phone: Enter or leaving
/// the field writes it; nothing typed changes nothing.
#[component]
fn SongInput(mark: &'static str, label: &'static str, value: String, hint: &'static str, ontake: EventHandler<String>) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or_else(|| value.clone());
    rsx! {
        div { style: "display:flex; align-items:center; gap:10px; padding:3px 0; font-size:13px;",
            span { style: "flex:none; width:70px; color:{DIM};", "{label}" }
            input {
                "data-song": "{mark}",
                r#type: "text",
                inputmode: "text",
                value: "{shown}",
                placeholder: "{hint}",
                style: "flex:1 1 0; min-width:0; height:{TOUCH}px; box-sizing:border-box; padding:0 10px; border-radius:8px; border:1px solid {RIM}; background:#171016; color:{INK}; font-size:16px;",
                oninput: move |event| typed.set(Some(event.value())),
                onblur: move |_| {
                    if let Some(text) = typed.peek().clone() {
                        ontake.call(text);
                    }
                    typed.set(None);
                },
                // Its keys are its own; Enter writes the line.
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => {
                            if let Some(text) = typed.peek().clone() {
                                ontake.call(text);
                            }
                            typed.set(None);
                        }
                        "Escape" => typed.set(None),
                        _ => {}
                    }
                },
            }
        }
    }
}

/// The song's tempo, meter and key, typed (a phone's Inspector has them: the
/// control bar's display is dragged with a pointer).
#[component]
pub fn SongFields() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.last_page.read().clone();
    let meter = if page.meter.0 == 0 || page.meter.1 == 0 {
        (4, 4)
    } else {
        page.meter
    };
    let tempo = page.tempo.unwrap_or(120.0);
    rsx! {
        div { style: "font-size:10px; font-weight:700; letter-spacing:0.1em; text-transform:uppercase; color:{FAINT}; margin:0 0 8px;", "Song" }
        SongInput {
            mark: "tempo",
            label: "Tempo",
            value: format!("{tempo:.0}"),
            hint: "beats a minute",
            ontake: move |text: String| {
                if let Some(bpm) = typed_bpm(&text, NoteValue::Quarter) {
                    keyflow.set_header(Some(bpm), None);
                }
            },
        }
        SongInput {
            mark: "meter",
            label: "Meter",
            value: format!("{}/{}", meter.0, meter.1),
            hint: "4/4",
            ontake: move |text: String| {
                if let Some(meter) = typed_meter(&text) {
                    keyflow.set_header(None, Some(meter));
                }
            },
        }
        SongInput {
            mark: "key",
            label: "Key",
            value: page.key.as_deref().map(shown).unwrap_or_default(),
            hint: "F#m",
            ontake: move |text: String| {
                if !text.trim().is_empty() {
                    keyflow.set_key(text.trim().to_owned());
                }
            },
        }
    }
}
