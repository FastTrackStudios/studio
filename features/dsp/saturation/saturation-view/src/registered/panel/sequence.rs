use super::*;
use saturation_dsp::multiband::modulation::step_value;
use std::fmt::Write;

fn height(y: f64) -> f64 {
    (1. - y / 48.).clamp(-1., 1.)
}

fn path(current: f64, next: f64, glide: f64, curve: u8) -> String {
    let mut points = String::new();
    for x in 0..=32 {
        let sample = step_value(current, next, x as f64 / 32., glide, curve);
        write!(points, "{x},{:.2} ", 48. * (1. - sample)).expect("string write");
    }
    write!(points, "32,{:.2}", 48. * (1. - next)).expect("string write");
    points
}

pub(super) fn draw(face: &FaceProps, source: usize, count: usize, mut selected: Signal<usize>) -> Element {
    let o = SOURCE_OPTIONS + source * SOURCE_STRIDE;
    rsx! {
        div{class:"sat-sequence",title:"Drag across the steps to draw. Select a step to edit its glide and curve.",
            for i in 0..count{
                {let at=STEP_OPTIONS+source*48+i*3;
                let current=plain(face,o+i);
                let next=plain(face,o+(i+1)%count);
                let points=path(current,next,plain(face,at),plain(face,at+1) as u8);
                let id=face.parameters[BASE+o+i].id.clone();
                let change=face.on_change;
                let draw=move |y|{selected.set(i);change.call((id.clone(),height(y)));};
                let mut down=draw.clone();
                let mut drag=draw;
                rsx!{
                    DragSurface{key:"{i}",released:move |_|{},class:if selected().min(count-1)==i{"selected"}else{""},
                        pressed:move|e:MouseEvent|{e.prevent_default();down(e.element_coordinates().y);},
                        moved:move|e:MouseEvent|if !e.held_buttons().is_empty(){drag(e.element_coordinates().y);},
                        svg{view_box:"0 0 32 96",preserve_aspect_ratio:"none",
                            polyline{points,fill:"none",stroke:"var(--heat)",stroke_width:"2","vector-effect":"non-scaling-stroke"}
                        }
                    }
                }}
            }
        }
    }
}

#[cfg(test)]
#[test]
fn drawn_steps_cover_both_polarities() {
    assert_eq!([height(-2.), height(48.), height(97.)], [1., 0., -1.]);
    assert!(path(1., -1., 1., 0).contains("16,48.00"));
}
