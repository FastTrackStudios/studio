//! Mixer Panel — a channel strip for every track, each drawn by the look's
//! pack (`mcp.strip`, `super::strip`).

use crate::controls::{Execute, MeterFeed, run, use_strips, use_track_store};
use crate::prelude::*;
use mixer::{Levels, StripId};
use mixer_view_model::{Edit, Refusal, Strip as Track};
use project::ProjectState;
use timeline::Timeline;

/// The mixer: a strip for every track of `project`, drawn from the view
/// model's rows, every edit handed to `execute`.
///
/// (Old Studio's panel polled a live `daw_control::Daw` for its tracks
/// and subscribed to its meters; this one is handed the project, the
/// arrangement's timeline and the meter readings, and holds no engine.)
#[component]
pub fn MixerPanel(
    /// The project, as it is now.
    project: ProjectState,
    /// This person's presence and this window's view, when the mixer sits
    /// with an arrangement: what's selected, which folders are shut.
    /// Without one the mixer keeps its own folds.
    #[props(default)]
    timeline: Option<Timeline>,
    /// The engine's meter readings, by strip (a Measurement: read at the
    /// reader's pace). Without them every meter is at rest.
    #[props(default)]
    levels: Option<ReadSignal<Vec<(StripId, Levels)>>>,
    /// Where every edit goes: the project's actions and the timeline's.
    execute: Callback<Edit, Result<(), Refusal>>,
    /// The height the strips are drawn at.
    ///
    /// One number, not two: the strip is drawn at this height *and*
    /// collapses by it. `h-full` plus a separate collapse prop let the two
    /// disagree silently — the strip resolved its bands for one height and
    /// was stretched to another, so every measured offset landed in the
    /// wrong band.
    ///
    /// The default is a *seed*, not the answer: the panel measures its own
    /// strip row on mount and draws at what it finds, so a short dock does
    /// not clip the name plate and a tall one actually reaches the
    /// [`Collapse`] thresholds. The prop remains for a caller that knows
    /// its box better than a measurement would.
    #[props(default = 371.0)]
    height: f32,
) -> Element {
    let mut folders = mixer_store::use_folder_state();
    let mut measured_h = use_signal(|| Option::<f32>::None);
    let execute = use_context_provider(|| Execute(execute));

    // The vector controls read their track from here, reseeded from the
    // view model's rows whenever the project changes.
    let strips = mixer_view_model::strips(&project, timeline.as_ref());
    use_strips(use_track_store(), strips.clone());

    // Shut folders: the timeline's when there is one, the panel's own when not.
    let folded = timeline.as_ref().map_or_else(|| folders.read().clone(), |timeline| timeline.view.folded.clone());
    let (track_list, depths) = mixer_view_model::visible(&strips, &folded);
    // Measured beats seeded: the strips draw at the row the dock actually
    // gave them, or the prop until the measurement lands.
    let strip_h = measured_h.read().unwrap_or(height);

    // A fader held follows the pointer anywhere over the panel, not only
    // over its own strip (a strip taller than the panel is cut off at its
    // foot, and a drag soon leaves it); let go anywhere, one edit.
    let held = use_context_provider(|| super::strip::FaderHeld(Signal::new(None)));
    let store = use_track_store();
    let drafts = store.drafts();
    let feel = crate::core::sensitivity::DragSensitivity::DEFAULT;
    let feel = mixer_view_model::gesture::Feel { normal_pixels: feel.normal_pixels, fine_multiplier: feel.fine_multiplier };
    // The held fader at the pointer's height `y`.
    let follow = move |y: f32, fine: bool| {
        let mut drafts = drafts;
        if let Some((guid, grab_y, grab_gain)) = held.0.peek().clone() {
            drafts.set_volume(&guid, mixer_view_model::gesture::drag_gain(grab_gain, grab_y, y, fine, feel));
        }
    };
    // Let go (or gone off the panel, where nothing can follow it): set where
    // the pointer is, then one edit.
    let release = move |y: f32, fine: bool| {
        follow(y, fine);
        let mut held = held.0;
        if let Some((guid, ..)) = held.take() {
            crate::controls::commit(execute, drafts, &guid, crate::controls::Held::Volume);
        }
    };

    rsx! {
        div { "data-mixer": "", class: "h-full w-full flex flex-col bg-zinc-900 overflow-hidden",
            onmousemove: move |evt: MouseEvent| follow(evt.client_coordinates().y as f32, evt.modifiers().shift()),
            onmouseup: move |evt: MouseEvent| release(evt.client_coordinates().y as f32, evt.modifiers().shift()),
            onmouseleave: move |evt: MouseEvent| release(evt.client_coordinates().y as f32, evt.modifiers().shift()),
            // One meter feed for the whole mixer. Mounted here rather than
            // per strip: the reading carries every track.
            if let Some(levels) = levels {
                MeterFeed { levels }
            }

            // Header
            div { class: "px-3 py-1.5 border-b border-zinc-700 flex items-center justify-between flex-shrink-0",
                h2 { class: "text-xs font-semibold text-zinc-300", "Mixer" }
                span { class: "text-[10px] text-zinc-500", "{track_list.len()} tracks" }
            }

            // Channel strips — horizontal scroll
            div {
                class: "flex-1 overflow-x-auto overflow-y-hidden",
                // The strips' height: the panel's, less its header (each
                // strip is laid out to it, so no measuring).
                style: "flex:1 1 0; min-height:0;",
                // The same measurement arrange_view takes: the strips are
                // drawn — and collapsed — at the row's real height, not at
                // a number chosen before the dock existed.
                // `onmounted` gives the initial height; `onresize` (a real
                // ResizeObserver) keeps it current as the window/dock
                // resizes afterwards — matching the arrangement view's fix
                // for the same staleness.
                onresize: move |evt| {
                    if let Ok(size_box) = evt.get_content_box_size()
                        && size_box.height > 0.0
                    {
                        measured_h.set(Some(size_box.height as f32));
                    }
                },
                // Mounted before it's laid out: ask again after each of the
                // next few layouts until the row has a height (a window that
                // sends no resize events, headless, has only this).
                onmounted: move |evt| {
                    spawn(async move {
                        for _ in 0..8 {
                            if let Ok(rect) = evt.get_client_rect().await
                                && rect.size.height > 0.0
                            {
                                measured_h.set(Some(rect.size.height as f32));
                                return;
                            }
                            Yield(false).await;
                        }
                    });
                },
                div { class: "flex h-full", style: "display:flex; height:100%;",
                    for (i, track) in track_list.iter().enumerate() {
                        div { key: "{track.guid}", style: "display:flex; flex-direction:column; flex:0 0 auto; height:100%;",
                        // The track's effects above its strip, REAPER's MCP FX
                        // list: a slot opens its embedded face where the app
                        // registered one (the chain editor's strip form).
                        if let StripId::Track(id) = track.id {
                            if !mixer_view_model::fx_rows(&project, effect_chains::Owner::Track(id)).is_empty() {
                                crate::controls::FxSlotStack { fx: mixer_view_model::fx_rows(&project, effect_chains::Owner::Track(id)), width: super::strip::strip_width(&::theme::current::use_look()) }
                            }
                        }
                        ChannelStripPreview {
                            track: track.clone(),
                            index: track.index,
                            height: strip_h,
                            depth: depths[i],
                            collapsed: folded.iter().any(|folder| StripId::Track(*folder) == track.id),
                            onfoldertoggle: {
                                let (track, timeline) = (track.clone(), timeline.clone());
                                move |_| match (&timeline, track.id) {
                                    // Shared with the arrangement: the timeline's fold.
                                    (Some(timeline), _) => run(execute, "fold", mixer_view_model::fold(&track, timeline).map(Edit::from)),
                                    (None, StripId::Track(id)) => {
                                        let mut folds = folders.write();
                                        match folds.iter().position(|folder| *folder == id) {
                                            Some(at) => { folds.remove(at); }
                                            None => folds.push(id),
                                        }
                                    }
                                    (None, StripId::Master(_)) => {}
                                }
                            },
                        }
                        }
                    }
                }
            }
        }
    }
}

/// One strip, for a caller that already has its track: drawn by the pack
/// (`super::strip::PackStrip`), under a folder step (`mcp.step`) when it's
/// in a folder or is one. Public so a test, a playground or a design review
/// can photograph a strip with no backend behind it.
#[component]
pub fn ChannelStripPreview(
    track: Track,
    #[props(default)] index: u32,
    /// The strip's height in px, its folder step's included.
    #[props(default = 371.0)]
    height: f32,
    #[props(default)] depth: u32,
    #[props(default)] collapsed: bool,
    #[props(default)] onfoldertoggle: Option<EventHandler<()>>,
) -> Element {
    let look = ::theme::current::use_look();
    let guid = track.guid.clone();
    let stepped = onfoldertoggle.is_some() || depth > 0;
    let width = super::strip::strip_width(&look);
    let own = track.color.map(|c| ::theme::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let step = stepped.then(|| {
        let values = ::theme::pages::Values::new().color("folder.tint", look.track(own)).num("folder.level", f64::from(depth.max(1)));
        look.pages
            .draw("mcp.step", (f64::from(width), f64::from(STEP_H)), &values, &format!("step{guid}"), look.chrome.text, &mut |_, _| {})
            .map(|drawn| drawn.svg)
            .unwrap_or_default()
    });
    rsx! {
        div { "data-testid": "mcp-{guid}", style: "display:flex; flex-direction:column; flex:0 0 auto; height:100%;",
            if let Some(step) = step {
                div {
                    style: "position:relative; width:{width}px; height:{STEP_H}px; line-height:0;",
                    div { style: "position:absolute; left:0; top:0; pointer-events:none;", dangerous_inner_html: "{step}" }
                    if track.is_folder {
                        if let Some(ontoggle) = onfoldertoggle {
                            div {
                                "data-testid": "folder-{track.name}",
                                title: if collapsed { "Expand {track.name}" } else { "Collapse {track.name}" },
                                style: "position:absolute; left:0; top:0; width:{width}px; height:{STEP_H}px; cursor:pointer;",
                                onclick: move |event| {
                                    event.stop_propagation();
                                    ontoggle.call(());
                                },
                            }
                        }
                    }
                }
            }
            super::strip::PackStrip { track, height: (height - if stepped { STEP_H } else { 0.0 }).max(1.0), onfoldertoggle }
        }
    }
}

/// A folder step's height over a nested strip.
const STEP_H: f32 = 22.0;

/// Pending once, then ready: lets the host lay out (and poll again) before
/// what follows runs.
struct Yield(bool);

impl std::future::Future for Yield {
    type Output = ();

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}
