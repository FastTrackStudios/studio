//! Read-only opening display. Its only reply is the viewport, in timeline units.
use super::*;
use crate::keys::zoom::Framed;
use project::Project as _;
use std::fs;
use transport::Transport as _;

#[derive(Serialize, Deserialize)]
struct Clip {
    start: f64,
    length: f64,
    color: u32,
    wave: Vec<u8>,
}
#[derive(Serialize, Deserialize)]
struct Row {
    name: String,
    height: f64,
    color: u32,
    clips: Vec<Clip>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Picture {
    width: f64,
    label: f64,
    view: Framed,
    stamp: String,
    end: f64,
    sections: Vec<(f64, f64, String, u32)>,
    #[serde(rename = "shown")]
    rows: Vec<Row>,
}

fn wave(peaks: &media::MediaPeaks, offset: f64, length: f64, reversed: bool) -> Vec<u8> {
    let Some(level) = peaks.levels.get(1).or(peaks.levels.first()) else {
        return vec![];
    };
    let hz = peaks.rate as f64 / level.samples_per_peak.max(1) as f64;
    let channels = usize::from(level.channels.max(1));
    let start = (offset * hz) as usize;
    let count = (length * hz).ceil().clamp(1., 1000000.) as usize;
    let width = count.min(4096);
    let mut out = Vec::with_capacity(width);
    for x in 0..width {
        let index = |n| {
            start
                .saturating_add(n * count / width)
                .saturating_mul(channels)
                .min(level.pairs.len())
        };
        let peak = (index(x)..index(x + 1))
            .filter_map(|i| level.pairs.get(i))
            .fold(0f32, |v, (a, b)| v.max(a.abs()).max(b.abs()));
        out.push((peak * 255.) as u8);
    }
    if reversed {
        out.reverse();
    }
    out
}

impl Row {
    /// A collapsed folder can contain tens of thousands of overlapping
    /// pieces. Keep one peak per display column, with gaps between runs.
    fn collapse(&mut self, end: f64) {
        let columns = (end * 20.).ceil().clamp(1., 16384.) as usize;
        let scale = columns as f64 / end;
        let mut peaks = vec![None; columns];
        for clip in self.clips.drain(..) {
            let start = ((clip.start * scale) as usize).min(columns);
            let stop = (((clip.start + clip.length) * scale).ceil() as usize).min(columns);
            if stop <= start {
                continue;
            }
            for (i, level) in peaks[start..stop].iter_mut().enumerate() {
                let n = clip.wave.len();
                let from = i * n / (stop - start);
                let to = ((i + 1) * n).div_ceil(stop - start);
                let peak = clip.wave[from..to].iter().copied().max().unwrap_or(0);
                *level = Some(peak.max(level.unwrap_or(0)));
            }
        }
        let mut x = 0;
        while x < columns {
            if peaks[x].is_none() {
                x += 1;
                continue;
            }
            let start = x;
            let mut wave = Vec::new();
            while let Some(Some(value)) = peaks.get(x) {
                wave.push(*value);
                x += 1;
            }
            self.clips.push(Clip {
                start: start as f64 / scale,
                length: (x - start) as f64 / scale,
                color: self.color,
                wave,
            });
        }
    }
}

impl Picture {
    fn of(engine: &Engine, stamp: String, layout: Layout) -> Self {
        let state = engine.project.state();
        let (view, label, geometry) = layout;
        let frame = Framed::of(&view);
        let heights: std::collections::BTreeMap<_, _> = geometry
            .anchors
            .iter()
            .filter(|a| a.kind == "lane")
            .map(|a| (track::TrackId(a.num("track") as u64), a.rect.h))
            .collect();
        let folded: Vec<_> = state.tracks.all().iter().filter(|t| view.is_folded(t.id)).map(|t| t.id).collect();
        let parents: Vec<_> = state
            .tracks
            .all()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                folded
                    .iter()
                    .find(|id| state.tracks.is_within(t.id, **id))
                    .and_then(|id| state.tracks.index_of(*id))
                    .unwrap_or(i)
            })
            .collect();
        let mut rows: Vec<_> = state
            .tracks
            .all()
            .iter()
            .map(|t| Row {
                name: t.name.clone(),
                height: heights
                    .get(&t.id)
                    .copied()
                    .unwrap_or(view.height(t.id).or(t.height).unwrap_or(72).max(16) as f64 * view.rows),
                color: state.mixer.look(t.id).color.unwrap_or(0x367fc6),
                clips: vec![],
            })
            .collect();
        for item in state.items.all() {
            let Some(i) = state.tracks.index_of(item.track) else { continue };
            let audio = audio_item::AudioItem::from_data(&item.data);
            let wave = audio
                .and_then(|a| media::PeakStore::peaks(&*engine.peaks, a.source))
                .map(|p| wave(&p, item.offset, item.length * item.rate, item.reversed))
                .unwrap_or_default();
            let row = &mut rows[parents[i]];
            row.clips.push(Clip {
                start: item.position,
                length: item.length,
                color: if parents[i] == i {
                    item.color.unwrap_or(row.color)
                } else {
                    row.color
                },
                wave,
            });
        }
        let end = timeline_view_model::commands::song_end(&state).max(1.);
        for id in folded {
            if let Some(index) = state.tracks.index_of(id) {
                rows[index].collapse(end);
            }
        }
        let rows = rows
            .into_iter()
            .enumerate()
            .filter_map(|(i, row)| (parents[i] == i && !state.mixer.look(state.tracks.all()[i].id).hidden_in_arrangement).then_some(row))
            .collect();
        let sections = state
            .marks
            .regions()
            .iter()
            .map(|r| (r.start, r.end, r.name.clone(), r.color.unwrap_or(0x367fc6)))
            .collect();
        Self {
            width: geometry.visible.w + label,
            label,
            view: frame,
            stamp,
            end,
            rows,
            sections,
        }
    }
    pub(super) fn read(path: &Path, stamp: &str) -> Option<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        fs::File::open(path).ok()?.take(32 << 20).read_to_end(&mut bytes).ok()?;
        let picture: Self = serde_json::from_slice(&bytes).ok()?;
        (picture.stamp == stamp
            && !picture.rows.is_empty()
            && (timeline::MIN_ZOOM..=timeline::MAX_ZOOM).contains(&picture.view.zoom)
            && (timeline::MIN_ROWS..=timeline::MAX_ROWS).contains(&picture.view.rows)
            && picture.end >= 0.
            && (1.0..=32768.0).contains(&picture.width))
        .then_some(picture)
    }
}

type Layout = (timeline::View, f64, Arc<tool::Geometry>);
struct Recent {
    latest: Mutex<Option<Layout>>,
    changed: std::sync::mpsc::SyncSender<()>,
}
thread_local! {
    // layout:allow(static) only the launching window publishes its arrangement geometry
    static LAYOUT:RefCell<Option<Arc<Recent>>>=const {RefCell::new(None)};
}
pub(crate) fn drawn(view: &timeline::View, label: f64, geometry: &Arc<tool::Geometry>) {
    LAYOUT.with(|slot| {
        if let Some(recent) = slot.borrow().as_ref() {
            *recent.latest.lock().unwrap_or_else(PoisonError::into_inner) = Some((view.clone(), label, geometry.clone()));
            let _ = recent.changed.try_send(());
        }
    });
}
pub(crate) fn keep(engine: &Arc<Engine>) {
    let (changed, changes) = std::sync::mpsc::sync_channel(1);
    let recent = Arc::new(Recent {
        latest: Mutex::new(None),
        changed,
    });
    let latest = Arc::downgrade(&recent);
    LAYOUT.with(|slot| *slot.borrow_mut() = Some(recent));
    let weak = Arc::downgrade(engine);
    let _ = std::thread::Builder::new().name("opening picture".into()).spawn(move || {
        // Let the layout settle before taking a picture. A busy view
        // keeps one latest geometry and one wake, never a queue of frames.
        while changes.recv().is_ok() {
            while changes.recv_timeout(Duration::from_secs(2)).is_ok() {}
            let Some(engine) = weak.upgrade() else { break };
            let Some(recent) = latest.upgrade() else { break };
            let layout = recent.latest.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(layout) = layout {
                save(&engine, layout);
            }
        }
    });
}
fn save(engine: &Engine, layout: Layout) {
    let Some((path, stamp)) = engine.picture_cache() else { return };
    if engine.transport.state().playing {
        return;
    }

    let picture = Picture::of(engine, stamp.clone(), layout);
    if engine.picture_cache() != Some((path.clone(), stamp)) || engine.transport.state().playing {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(&picture) else { return };
    if bytes.len() > 32 << 20 {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    if let Ok(mut out) = options.create_new(true).write(true).open(&tmp) {
        let written = out.write_all(&bytes).is_ok();
        drop(out);
        if !written || fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(tmp);
        }
    }
}

thread_local! {
    // layout:allow(static) the splash's reply belongs to the launching window thread
    static POSITION: RefCell<Option<Arc<Mutex<Option<Framed>>>>> = const {RefCell::new(None)};
}
pub(super) fn listen(child: &mut Child) {
    let Some(stdout) = child.stdout.take() else { return };
    let last = Arc::new(Mutex::new(None));
    POSITION.with(|p| *p.borrow_mut() = Some(last.clone()));
    let _ = std::thread::Builder::new().name("opening view".into()).spawn(move || {
        for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok([zoom, scroll, top, rows]) = serde_json::from_str::<[f64; 4]>(&line)
                && (timeline::MIN_ZOOM..=timeline::MAX_ZOOM).contains(&zoom)
                && (timeline::MIN_ROWS..=timeline::MAX_ROWS).contains(&rows)
                && top >= 0.
                && scroll >= 0.
            {
                *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(Framed { zoom, scroll, top, rows });
            }
        }
    });
}
pub(crate) fn take_view() -> Option<Framed> {
    let view = POSITION.with(|p| p.take())?;
    view.lock().unwrap_or_else(PoisonError::into_inner).take()
}

fn move_view(mut view: Framed, dx: f64, dy: f64, zoom: bool, x: f64, end: f64, height: f64) -> Framed {
    if zoom {
        let before = x / view.zoom;
        view.zoom = (view.zoom * (-dy * 0.006).exp()).clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
        view.scroll += before - x / view.zoom;
    } else {
        view.scroll += dx / view.zoom;
        view.top = (view.top + dy).clamp(0., height.max(0.));
    }
    view.scroll = view.scroll.clamp(0., end);
    view
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn image(p: &Picture, view: Framed, w: f64, h: f64) -> String {
    use base64::Engine as _;
    use std::fmt::Write as _;
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="100%" height="100%" fill="rgb(23,26,31)"/>"#
    );
    let x = |at: f64| p.label + (at - view.scroll) * view.zoom;
    let mut y = 144. - view.top;
    for row in &p.rows {
        let height = row.height;
        let bottom = y + height;
        if y > h {
            break;
        }
        if bottom > 144. {
            let _ = write!(
                svg,
                r##"<rect x="0" y="{y}" width="{w}" height="{height}" fill="#23272d" stroke="#121419"/>"##
            );
            for c in &row.clips {
                let left = x(c.start);
                let width = c.length * view.zoom;
                let right = left + width;
                if right < p.label || left > w || width <= 0. {
                    continue;
                }
                let _ = write!(
                    svg,
                    r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#{:06x}" fill-opacity=".48" stroke="#{:06x}"/>"##,
                    left.max(p.label),
                    y + 3.,
                    (right.min(w) - left.max(p.label)).max(1.),
                    height - 6.,
                    c.color & 0xffffff,
                    c.color & 0xffffff
                );
                if !c.wave.is_empty() {
                    let mid = y + height * 0.5;
                    let _ = write!(svg, r##"<path stroke="#dae4ef" d=""##);
                    for px in left.max(p.label) as usize..right.min(w).ceil() as usize {
                        let i = (((px as f64 - left) / width) * c.wave.len() as f64) as usize;
                        let a = c.wave[i.min(c.wave.len() - 1)] as f64 / 255. * (height * 0.5 - 4.);
                        let _ = write!(svg, "M{px} {:.1}V{:.1}", mid - a, mid + a);
                    }
                    svg.push_str("\"/>");
                }
            }
            let _ = write!(
                svg,
                r##"<rect x="0" y="{y}" width="5" height="{height}" fill="#{:06x}"/><text x="14" y="{}" fill="white" font-size="13">{}</text>"##,
                row.color & 0xffffff,
                y + height.min(26.) - 3.,
                escape(&row.name.chars().take(26).collect::<String>())
            );
        }
        y = bottom + 1.;
    }
    svg.push_str(r##"<rect width="100%" height="144" fill="#191d22"/>"##);
    for (start, end, name, color) in &p.sections {
        let left = x(*start).max(p.label);
        let width = x(*end).min(w) - left;
        if width > 0. {
            let label = escape(&name.chars().take((width / 8.) as usize).collect::<String>());
            let _ = write!(
                svg,
                r##"<rect x="{left}" y="118" width="{width}" height="26" fill="#{:06x}"/><text x="{}" y="135" fill="white" font-size="12">{label}</text>"##,
                color & 0xffffff,
                left + 3.
            );
        }
    }
    svg.push_str("</svg>");
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    )
}

pub(super) fn window(p: Arc<Picture>) -> dioxus::prelude::Element {
    use dioxus::prelude::*;
    let mut size = use_signal(|| (p.width, super::super::native::window_size().1));
    let (w, h) = size();
    let mut view = use_signal(|| {
        let v = p.view;
        println!("[{},{},{},{}]", v.zoom, v.scroll, v.top, v.rows);
        v
    });
    let label = p.label;
    let src = image(&p, view(), w, h);
    let end = p.end;
    let height = p.rows.iter().map(|row| row.height + 1.).sum::<f64>() - h + 144.;
    rsx! {div{style:"position:fixed;inset:0;background:#171a1f;color:#cbd6e3;", tabindex:"0",
        onresize:move|e|if let Ok(s)=e.get_content_box_size() && s.width>0. && s.height>0. && size()!=(s.width,s.height) {size.set((s.width,s.height));},
        onkeydown:move |event| event.prevent_default(),
        onwheel:move |event:WheelEvent|{
            event.prevent_default();
            use dioxus::html::geometry::WheelDelta;
            let step=timeline_view_model::gesture::WHEEL_NOTCH_PX;
            let (dx,dy)=match event.delta(){
                WheelDelta::Lines(d)=>(d.x*step,d.y*step),
                WheelDelta::Pixels(d)=>(d.x,d.y),
                WheelDelta::Pages(d)=>(d.x*w,d.y*h),
            };
            let (dx,dy)=if event.modifiers().shift(){(dy,0.)}else{(dx,dy)};
            let next=move_view(view(),dx,dy,event.modifiers().ctrl()||event.modifiers().meta(),(event.client_coordinates().x-label).max(0.),end,height);
            view.set(next);
            println!("[{},{},{},{}]",next.zoom,next.scroll,next.top,next.rows);
        },
        img{style:"width:100%;height:100%;pointer-events:none;",src}
        div{style:"position:absolute;left:14px;top:5px;font-size:13px;", "Opening song…  Edits and undo unavailable"}
    }}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_picture_folds_overlaps_and_keeps_silent_gaps() {
        let mut row = Row {
            name: String::new(),
            height: 70.,
            color: 42,
            clips: vec![],
        };
        for (start, peak) in [(0., 9), (0., 22), (1., 14)] {
            row.clips.push(Clip {
                start,
                length: 0.5,
                color: 0,
                wave: vec![peak; 100],
            });
        }
        row.collapse(2.);
        assert_eq!(row.clips.len(), 2);
        assert_eq!(row.clips[0].wave, vec![22; 10]);
        assert_eq!(row.clips[1].start, 1.);
        assert_eq!(row.clips[1].color, 42);
    }
    #[test]
    fn opening_picture_preserves_position_under_mouse_and_limits_pan() {
        let start = Framed {
            zoom: 2.,
            scroll: 20.,
            top: 0.,
            rows: 1.,
        };
        let after = move_view(start, 0., -100., true, 100., 300., 500.);
        assert!((after.scroll + 100. / after.zoom - 70.).abs() < 1e-8);
        let pan = move_view(after, -10000., 700., false, 0., 300., 500.);
        assert_eq!((pan.scroll, pan.top), (0., 500.));
    }
    #[test]
    fn opening_picture_uses_the_visible_media_level_and_offset() {
        let level = media::PeakLevel {
            samples_per_peak: 2,
            channels: 2,
            pairs: vec![(0., 0.), (0., 0.), (0.5, 0.), (0., -1.), (0.25, 0.), (0., 0.)].into(),
        };
        let peaks = media::MediaPeaks {
            rate: 2,
            levels: vec![level],
        };
        assert_eq!(wave(&peaks, 1., 2., false), vec![255, 63]);
        assert_eq!(wave(&peaks, 1., 2., true), vec![63, 255]);
    }
    #[test]
    fn opening_picture_rejects_another_version_and_damage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("picture");
        let p = Picture {
            width: 1200.,
            label: 320.,
            view: Framed::of(&timeline::View::default()),
            stamp: "now".into(),
            end: 20.,
            sections: vec![],
            rows: vec![Row {
                name: "<A&B>".into(),
                height: 40.,
                color: 0,
                clips: vec![],
            }],
        };
        assert!(Picture::read(&path, "now").is_none());
        fs::write(&path, serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(Picture::read(&path, "now").is_some());
        assert!(Picture::read(&path, "then").is_none());
        fs::write(&path, "{").unwrap();
        assert!(Picture::read(&path, "now").is_none());
        assert_eq!(escape("<A&B>"), "&lt;A&amp;B&gt;");
    }
}
