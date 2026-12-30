//! A row gives the plot its own logical box. Frame builds the curves and
//! hit regions in that box, with the face's original pens and bindings.
use frame::document::proto::{NodeId, NodeKind, Scene, Size};
use frame::embed::{BuildCtx, Built, DocumentView, EmbedView};
use frame::surface::proto::{Catalog, ControlKind, InputSource};

pub(super) struct View(pub DocumentView, pub (f64, f64));

impl EmbedView for View {
    fn catalog(&self) -> Catalog {
        self.0.catalog()
    }

    fn build(&self, ctx: &BuildCtx) -> Built {
        let mut built = self.0.build(ctx);
        if ctx.size == (self.1.0.round(), self.1.1.round()) {
            return built;
        }
        let scene = &mut built.surface.scene;
        let Some(root) = scene.node(built.page).and_then(|page| page.children.first().copied()) else {
            return built;
        };
        arrange(scene, root, ctx.size);
        for (id, control) in &mut built.surface.controls {
            if let ControlKind::Curve { inputs, .. } = &mut control.kind {
                for input in inputs {
                    if input.name == "width"
                        && let InputSource::Const { value } = &mut input.source
                    {
                        *value = scene.nodes[id].size.width;
                    }
                }
            }
        }
        grips(&mut built, &self.0.catalog);
        built.scale = 1.;
        built
    }
}

fn arrange(scene: &mut Scene, root: NodeId, (width, height): (f64, f64)) {
    let size = Size { width, height };
    // Console drawings put their plot in "picture" and the numeric
    // readout alongside. The host already supplies the row's name/value.
    let children = scene.nodes[&root].children.clone();
    let plot = children
        .iter()
        .copied()
        .find(|id| scene.nodes[id].name == "picture")
        .unwrap_or(root);
    if plot != root {
        for id in children {
            if id != plot {
                scene.node_mut(id).unwrap().visible = false;
            }
        }
        scene.node_mut(root).unwrap().size = size;
    }
    let node = scene.node_mut(plot).unwrap();
    let sx = width / node.size.width.max(1.);
    let sy = height / node.size.height.max(1.);
    node.transform.tx = 0.;
    node.transform.ty = 0.;
    node.corner_radii = Default::default();
    node.clips_content = true;
    node.size = size;
    for id in node.children.clone() {
        place(scene, id, sx, sy);
    }
}

fn place(scene: &mut Scene, id: NodeId, sx: f64, sy: f64) {
    let node = scene.node_mut(id).unwrap();
    let Size { width, height } = node.size;
    let (w, h) = (width * sx, height * sy);
    node.transform.tx *= sx;
    node.transform.ty *= sy;
    // Keep a grip's ring, inner disc and glow together at one scale. The
    // surrounding handle remains in the plot's coordinates for hit testing.
    if matches!(node.name.as_str(), "at rest" | "picked") && width == height && width > 0. {
        let k = (28. / width).min(1.);
        node.transform.tx += (w - width * k) * 0.5;
        node.transform.ty += (h - height * k) * 0.5;
        node.transform.a *= k;
        node.transform.d *= k;
        return;
    }
    if node.name == "line" && !node.stroke.dash_pattern.is_empty() && width > height {
        node.fill_geometry = vec![format!("M 0 {} H {}", h * 0.5, (w - 24.).max(0.))];
    }
    match node.kind {
        NodeKind::Text(_) => {
            node.visible = false;
            return;
        }
        NodeKind::Ellipse => {
            let d = width.min(height) * 0.7;
            node.transform.tx += (w - d) * 0.5;
            node.transform.ty += (h - d) * 0.5;
            node.size = Size { width: d, height: d };
        }
        NodeKind::Rectangle if width <= 2. || height <= 2. => {
            node.size = Size {
                width: if width <= 2. { width } else { w },
                height: if height <= 2. { height } else { h },
            };
        }
        _ => node.size = Size { width: w, height: h },
    }
    for child in node.children.clone() {
        place(scene, child, sx, sy);
    }
}

/// Promote the strip's bound threshold or active EQ bands to movable points
/// when the plot has enough room. A 42 px bank cell remains a tap target.
fn grips(built: &mut Built, catalog: &Catalog) {
    use frame::surface::kit::draw;
    use frame::surface::proto::{Axis, Binding, Chord, Condition, Control, DragMode, DragRule, HandleAxis, Interact};
    use frame::surface::widgets::Builder;
    let scene = &mut built.surface.scene;
    let Some(root) = scene.node(built.page).and_then(|page| page.children.first().copied()) else {
        return;
    };
    let Some(plot) = scene.nodes[&root]
        .children
        .iter()
        .copied()
        .find(|id| scene.nodes[id].name == "picture")
    else {
        return;
    };
    let Size { width: w, height: h } = scene.nodes[&plot].size;
    if h < 60. || w < 115. {
        return;
    }
    let has = |addr: &str| catalog.params.iter().any(|param| param.addr.0 == addr);
    let mut b = Builder {
        scene,
        controls: &mut built.surface.controls,
        theme: &Default::default(),
    };
    let mut point = |axis: Option<String>, y: &str, (min, max): (f64, f64), color: &str, used: Option<String>| {
        let band = axis.is_some();
        let holder = if band {
            plot
        } else {
            b.add(plot, draw::frame("range", 0., 26., w, h - 36.))
        };
        let (left, width, cx, r) = if band { (-12., 24., 12., 5.5) } else { (0., w, w - 21., 9.) };
        let grip = b.add(holder, draw::frame("row control", left, -12., width, 24.));
        if !band {
            b.add(grip, draw::rect("level", 0., 11.5, cx, 1., draw::solid(color)));
        }
        b.add(grip, draw::circle("ring", cx, 12., r, draw::solid(color)));
        b.add(grip, draw::circle("disc", cx, 12., r - 2., draw::solid("#211d20")));
        let mut control = Control::new(ControlKind::Handle {
            x: axis.map(Binding::param),
            y: Some(Binding::param(y)),
            wheel: None,
            x_map: HandleAxis::new(Axis::Log { f_min: 20., f_max: 20000. }),
            y_map: HandleAxis::new(Axis::Linear { min, max }),
        })
        .interacting(Interact {
            drag: vec![DragRule {
                chord: Chord::NONE,
                mode: if band { DragMode::Free } else { DragMode::YOnly },
                when: None,
            }],
            ..Interact::default()
        });
        if let Some(used) = used {
            control = control.shown_if(Condition::on(used));
        }
        b.controls.insert(grip, control);
    };
    if has("gate/threshold") {
        point(None, "gate/threshold", (-70., 0.), "#ffca45", None);
    }
    if has("limiter/ceiling") {
        point(None, "limiter/ceiling", (-20., 0.), "#ff755e", None);
    }
    for param in &catalog.params {
        let Some(band) = param.addr.0.strip_prefix("eq/b").and_then(|s| s.strip_suffix("_freq")) else {
            continue;
        };
        let gain = format!("eq/b{band}_gain");
        if has(&gain) {
            point(
                Some(param.addr.0.clone()),
                &gain,
                (-11.88, 10.12),
                "#85ceff",
                Some(format!("eq/b{band}_used")),
            );
        }
    }
}
