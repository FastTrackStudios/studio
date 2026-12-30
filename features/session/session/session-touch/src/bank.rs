//! The same console bank with the chains above its short strips.
use crate::Touch;
use crate::mix::Folded;
use crate::stack::{Group, Header, Rack, Visible, groups};
use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{FxRow, strips, visible_in_mixer};
use project::ProjectState;

/// One folder per phase across the bank, in first-occurrence order.
/// A chain may revisit a phase. Its inserts retain their order within it.
fn align(columns: Vec<Vec<Group>>) -> Vec<(String, Vec<Vec<FxRow>>)> {
    let n = columns.len();
    let mut phases: Vec<(String, Vec<Vec<FxRow>>)> = Vec::new();
    for (i, column) in columns.into_iter().enumerate() {
        for group in column {
            let next = phases.iter().position(|(name, _)| *name == group.name).unwrap_or_else(|| {
                phases.push((group.name, vec![Vec::new(); n]));
                phases.len() - 1
            });
            phases[next].1[i].extend(group.rows);
        }
    }
    phases
}

#[component]
pub(crate) fn Bank(
    master_visible: bool,
    timeline: Option<timeline::Timeline>,
    project: ProjectState,
    fingers: mixer_view::Fingers,
    execute: Callback<mixer_view_model::Edit, Result<(), mixer_view_model::Refusal>>,
) -> Element {
    let touch = use_context::<Touch>();
    let Folded(folded) = use_context();
    let rack = use_context::<Rack>();
    let sets = macro_page::use_sets();
    let mut bounds = use_signal(|| (0., 0.));
    let mut across = use_signal(|| (0., 0.));
    let selected = use_signal(|| None);
    let bank = use_signal(|| 0.);
    let width = f64::from(mixer_view::components::fingers::compact_width(92.));
    let time = use_context::<Option<ReadSignal<timeline::Timeline>>>();
    let matrix = use_memo(use_reactive!(|master_visible| {
        let project = touch.project.read();
        let timeline = time.map(|time| time());
        let (list, _) = visible_in_mixer(
            &strips(&project, timeline.as_ref()),
            &timeline.as_ref().map_or_else(|| folded.read().clone(), |t| t.view.folded.clone()),
        );
        let ids = list
            .iter()
            .map(|row| row.id)
            .chain(master_visible.then_some(StripId::MASTER))
            .collect::<Vec<_>>();
        let phases = align(ids.iter().map(|id| groups(&project, &sets, *id)).collect());
        (list.len(), ids.len(), phases)
    }));
    let (tracks, columns, phases) = matrix();
    let folds = phases.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    let total = columns as f64 * width;
    let mut y = 0.;
    let mut layout = Vec::new();
    for (name, cols) in phases {
        let closed = rack.shut.read().contains(&name);
        let count = cols.iter().map(Vec::len).max().unwrap_or_default();
        y += if closed { 40. } else { 22. };
        let rows = cols.iter().flatten().cloned().collect::<Vec<_>>();
        layout.push((name, cols, closed, count, y, rows));
        if !closed {
            y += 42. * count as f64;
        }
    }
    let (left, room) = across();
    let length = total.max(room);

    let master = (left + room - if master_visible { width } else { 0. }).max(0.);
    // Keep the next effects ready beyond each edge while scroll events catch up.
    let nearby = (left - crate::stack::MARGIN, master + crate::stack::MARGIN);
    let column_left = |idx: usize| {
        if master_visible && idx == columns - 1 {
            master
        } else {
            idx as f64 * width
        }
    };
    let fingers = mixer_view::Fingers { bank, ..fingers };
    rsx! {
        div { class:"rack-bank","data-rack-bank":"",
            onresize:move |e| if let Ok(size)=e.get_content_box_size(){across.write().1=size.width;},
            onscroll:move |e| across.write().0=e.scroll_left(),
            div {style:"width:{length}px;height:100%;display:flex;flex-direction:column;",
                div {class:"rack-scroll st-scroll",
                    onresize:move |e| if let Ok(size)=e.get_content_box_size(){bounds.write().1=size.height;},
                    onscroll:move |e| bounds.write().0=e.scroll_top(),
                    if layout.is_empty(){div {class:"rack-empty","No effects on these tracks"}}
                    for (i,(name,cols,closed,count,top,rows)) in layout.into_iter().enumerate() {
                        div { key:"{i}-{name}",class:"rack-group",
                            div {class:"rack-band-head",style:"left:{left}px;width:{room}px;",
                                Header { name, count, folds:folds.clone(), rows, bank:true,bounds,top:top-40. }
                            }
                            if !closed {
                                for n in 0..count {
                                    div {key:"{n}",class:"rack-lane",
                                        for (idx,col,x,pinned) in cols.iter().enumerate().map(|(i,c)| (i,c,column_left(i),master_visible && i==columns-1)) {
                                            if pinned || (x+width>nearby.0 && x<nearby.1) {
                                                div {key:"{idx}",style:"position:absolute;left:{x}px;width:{width}px;background:#0a0a0c;height:42px;",
                                                    if let Some(row)=col.get(n) {
                                                        Visible {row:row.clone(),top:top+n as f64*42.,height:42.,width,bounds,selected,outside:!pinned && (x+width<=left || x>=master)}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { style:"height:92px;flex:none;position:relative;",
                    div {style:"width:{tracks as f64*width}px;height:92px;",
                        mixer_view::MixerPanel {project:project.clone(),timeline:timeline.clone(),execute,levels:Some(touch.levels),fingers,compact:true,height:92.}
                    }
                    if master_visible {div {"data-touch-master":"",style:"position:absolute;left:{master}px;top:0;width:{width}px;height:92px;",
                        mixer_view::MixerPanel {project,timeline,execute,levels:Some(touch.levels),fingers,compact:true,height:92.,master:true}
                    }}
                }
            }
        }
    }
}
