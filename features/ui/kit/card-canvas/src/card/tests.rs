use anyrender::ImageRenderer as _;
use frame::render::canvas::{Canvas, Recording};
use kurbo::{Affine, BezPath, Rect, Shape as _, Size, Stroke};
use peniko::{Brush, Color, ColorStop, Fill, Gradient};
use theme::pages::{Pages, Values};
use theme::spec::Moving;

use super::Card;
use crate::instance::{FILLED, Instance, OUTLINED, SHAPE};
use crate::shapes::SIDE;

const SOURCE: &str = include_str!("../card.wgsl");

#[test]
fn the_shader_is_valid_and_reads_an_instance_as_it_is_laid_out() {
    let module = naga::front::wgsl::parse_str(SOURCE).unwrap_or_else(|why| panic!("{}", why.emit_to_string(SOURCE)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .expect("valid");
    assert_eq!(std::mem::size_of::<Instance>(), 8 * 16);
}

/// What the shader makes of what is placed: `card.wgsl`'s fragment, line by
/// line, over a clear texture.
fn drawn(card: &Card, (w, h): (u32, u32)) -> Vec<[f32; 4]> {
    let covered = |p: [f32; 2], r: [f32; 4]| {
        let along = |n: usize| ((p[n] + 0.5).min(r[n + 2]) - (p[n] - 0.5).max(r[n])).clamp(0.0, 1.0);
        along(0) * along(1)
    };
    let filled = |p: [f32; 2], r: [f32; 4], radii: [f32; 4]| {
        let square = covered(p, r);
        if square <= 0.0 || radii.iter().all(|radius| *radius <= 0.0) {
            return square;
        }
        let most = (r[2] - r[0]).min(r[3] - r[1]) * 0.5;
        let (low, high) = ((p[1] - 0.5).max(r[1]), (p[1] + 0.5).min(r[3]));
        let wide = [0.125, 0.375, 0.625, 0.875].map(|row| {
            let y = low + (high - low) * row;
            let (up, down) = (y - r[1], r[3] - y);
            let ends = if up < down { [radii[0], radii[1]] } else { [radii[3], radii[2]] };
            let inset = ends.map(|radius| {
                let radius = radius.min(most);
                let short = (radius - up.min(down)).max(0.0);
                radius - (radius * radius - short * short).max(0.0).sqrt()
            });
            ((p[0] + 0.5).min(r[2] - inset[1]) - (p[0] - 0.5).max(r[0] + inset[0])).clamp(0.0, 1.0)
        });
        wide.iter().sum::<f32>() * 0.25 * (high - low)
    };
    let mut pixels = vec![[0.0f32; 4]; (w * h) as usize];
    for i in &card.placed {
        for (n, pixel) in pixels.iter_mut().enumerate() {
            let p = [(n as u32 % w) as f32 + 0.5, (n as u32 / w) as f32 + 0.5];
            let half = i.line[0] / 2.0;
            let mut cover = match i.kind {
                FILLED => filled(p, i.at, i.detail),
                OUTLINED => {
                    let around = |by: f32| [i.at[0] - by, i.at[1] - by, i.at[2] + by, i.at[3] + by];
                    let outer = i
                        .detail
                        .map(|radius| if i.line[1] > 0.0 && radius <= 0.0 { 0.0 } else { radius + half });
                    let inner = i.detail.map(|radius| (radius - half).max(0.0));
                    (filled(p, around(half), outer) - filled(p, around(-half), inner)).max(0.0)
                }
                _ => {
                    let inside = p[0] >= i.at[0] && p[1] >= i.at[1] && p[0] < i.at[2] && p[1] < i.at[3];
                    let texel = |n: usize| ((p[n] - i.at[n]).floor() + i.detail[n]) as u32;
                    if inside {
                        f32::from(card.shapes.texels[(texel(1) * SIDE + texel(0)) as usize]) / 255.0
                    } else {
                        0.0
                    }
                }
            };
            cover *= covered(p, i.clip);
            let along = [i.run[2] - i.run[0], i.run[3] - i.run[1]];
            let long = (along[0] * along[0] + along[1] * along[1]).max(1e-6);
            let t = (((p[0] - i.run[0]) * along[0] + (p[1] - i.run[1]) * along[1]) / long).clamp(0.0, 1.0);
            for (n, under) in pixel.iter_mut().enumerate() {
                let color = if i.gradient == 0 {
                    i.color[n]
                } else {
                    i.color[n] + (i.color2[n] - i.color[n]) * t
                };
                let alpha = if i.gradient == 0 {
                    i.color[3]
                } else {
                    i.color[3] + (i.color2[3] - i.color[3]) * t
                };
                *under = color * cover + *under * (1.0 - alpha * cover);
            }
        }
    }
    pixels
}

/// Vello's canvas, given every curve as short lines: by itself it follows a
/// small one only roughly.
struct Fine<'a>(frame::theme::runtime::AnyRender<'a, anyrender::Scene>);

impl Fine<'_> {
    fn lines(path: &BezPath) -> BezPath {
        let mut lines = BezPath::new();
        kurbo::flatten(path, 0.005, |element| lines.push(element));
        lines
    }
}

impl Canvas for Fine<'_> {
    fn fill(&mut self, transform: Affine, rule: Fill, brush: &Brush, brush_transform: Option<Affine>, shape: &BezPath) {
        self.0.fill(transform, rule, brush, brush_transform, &Fine::lines(shape));
    }
    fn stroke(&mut self, transform: Affine, style: &Stroke, brush: &Brush, shape: &BezPath) {
        let outline = kurbo::stroke(shape.iter(), style, &kurbo::StrokeOpts::default(), 0.005);
        self.fill(transform, Fill::NonZero, brush, None, &outline);
    }
    fn push_clip(&mut self, transform: Affine, shape: &BezPath) {
        self.0.push_clip(transform, shape);
    }
    fn push_opacity(&mut self, transform: Affine, alpha: f32, shape: &BezPath) {
        self.0.push_opacity(transform, alpha, shape);
    }
    fn pop(&mut self) {
        self.0.pop();
    }
}

/// How far from vello's the card draws `paint`, at the worst pixel and on
/// average, in 255ths.
fn apart((w, h): (u32, u32), paint: impl Fn(&mut dyn Canvas)) -> (f32, f32) {
    let mut card = Card::default();
    let picture = card.picture(|canvas| paint(canvas));
    assert!(picture.whole(), "all of it is the card's");
    card.place(&picture, 0, Size::new(w.into(), h.into()));
    let mut painted = anyrender::Scene::new();
    paint(&mut Fine(frame::theme::runtime::AnyRender(&mut painted)));
    let mut theirs = Vec::new();
    anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h).render_to_vec(
        |scene| anyrender::PaintScene::append_scene(scene, painted, Affine::IDENTITY),
        &mut theirs,
    );
    let off: Vec<f32> = drawn(&card, (w, h))
        .into_iter()
        .zip(theirs.chunks_exact(4))
        .map(|(ours, theirs)| (0..4).map(|n| (ours[n] * 255.0 - f32::from(theirs[n])).abs()).fold(0.0, f32::max))
        .collect();
    (off.iter().copied().fold(0.0, f32::max), off.iter().sum::<f32>() / off.len() as f32)
}

#[test]
fn boxes_outlines_and_shapes_are_vellos() {
    let ink = Brush::Solid(Color::from_rgba8(240, 160, 40, 200));
    let stops = [(0.0, "#22c55e"), (0.4, "#22c55e"), (0.6, "#f59e0b"), (1.0, "#ef4444")];
    let stops: Vec<ColorStop> = stops
        .iter()
        .map(|(at, color)| ColorStop::from((*at, color.parse::<Color>().expect("a colour"))))
        .collect();
    let lit = Brush::Gradient(Gradient::new_linear((0.0, 40.0), (0.0, 0.0)).with_stops(&stops[..]));
    let (worst, all) = apart((64, 64), |canvas| {
        canvas.fill_rounded(Affine::IDENTITY, &ink, None, &Rect::new(3.3, 4.6, 20.1, 5.2).to_rounded_rect(0.0));
        canvas.fill_rounded(
            Affine::translate((0.0, 10.0)),
            &ink,
            None,
            &Rect::new(3.0, 0.0, 20.0, 12.0).to_rounded_rect(4.0),
        );
        canvas.push_clip(Affine::IDENTITY, &Rect::new(0.0, 10.5, 60.0, 64.0).to_path(0.1));
        canvas.fill_rounded(
            Affine::translate((30.0, 0.0)),
            &lit,
            Some(Affine::translate((0.0, 5.0))),
            &Rect::new(0.0, 0.0, 6.0, 50.0).to_rounded_rect(0.0),
        );
        canvas.stroke_rounded(
            Affine::IDENTITY,
            &Stroke::new(1.5),
            &ink,
            &Rect::new(44.0, 12.0, 58.0, 30.0).to_rounded_rect(3.0),
        );
        canvas.pop();
        let arc = BezPath::from_svg("M5,60 C5,40 25,40 25,60").expect("an arc");
        canvas.stroke(Affine::IDENTITY, &Stroke::new(2.0), &lit, &arc);
    });
    assert!(worst <= 12.0 && all < 0.15, "worst {worst}, all {all}");
}

/// What moves on a strip `height` high at this level, as our look draws it.
fn strip(moving: Moving, height: f64, level: f64) -> Recording {
    let values = Values::new()
        .text("track.name", "Track")
        .num("track.fader", 0.7)
        .num("track.pan", 0.3)
        .text("track.volume_label", "-3.0")
        .num("meter.left", level)
        .num("meter.right", level * 0.9)
        .num("meter.hold_left", level)
        .num("meter.hold_right", level)
        .num("meter.peak", level)
        .flag("meter.clip", level > 0.9);
    let mut strip = Recording::new();
    let pages = Pages::fts().moving(moving);
    pages.live("mcp.strip", (86.0, height), &values, &mut strip, Affine::IDENTITY);
    strip
}

/// A strip's meters, and the fader and the pan an envelope rides, as our look
/// draws them, on screens of several scales.
#[test]
fn a_strips_moving_parts_are_all_the_cards_and_look_the_same() {
    let sizes = [
        (Moving::Meters, 371.0, 1.0),
        (Moving::Meters, 371.0, 1.25),
        (Moving::Ridden, 371.0, 1.5),
        (Moving::Ridden, 220.0, 2.0),
    ];
    for (moving, height, scale) in sizes {
        for level in [0.0, 0.13, 0.62, 0.97] {
            let strip = strip(moving, height, level);
            let size = ((86.0 * scale) as u32, (height * scale) as u32);
            let (worst, all) = apart(size, |canvas| strip.replay(canvas, Affine::scale(scale)));
            assert!(
                worst <= 12.0 && all < 0.1,
                "{moving:?} {height} x{scale} at {level}: worst {worst}, all {all}"
            );
        }
    }
}

#[test]
fn what_the_card_cannot_draw_is_said() {
    let mut card = Card::default();
    let ink = Brush::Solid(Color::WHITE);
    let rect = Rect::new(0.0, 0.0, 9.0, 9.0);
    let mut whole = |paint: &dyn Fn(&mut dyn Canvas)| card.picture(|canvas| paint(canvas)).whole();
    assert!(whole(&|canvas| canvas.fill_rounded(
        Affine::IDENTITY,
        &ink,
        None,
        &rect.to_rounded_rect(2.0)
    )));
    assert!(!whole(&|canvas| canvas.fill_rounded(
        Affine::rotate(0.3),
        &ink,
        None,
        &rect.to_rounded_rect(2.0)
    )));
    assert!(!whole(
        &|canvas| canvas.push_clip_rounded(Affine::IDENTITY, &rect.to_rounded_rect(2.0))
    ));
    let sweep = Brush::Gradient(Gradient::new_sweep((0.0, 0.0), 0.0, 1.0).with_stops([Color::WHITE, Color::BLACK]));
    assert!(!whole(&|canvas| canvas.fill_rounded(
        Affine::IDENTITY,
        &sweep,
        None,
        &rect.to_rounded_rect(0.0)
    )));
    let faded = |apart: f64| {
        let ink = ink.clone();
        move |canvas: &mut dyn Canvas| {
            canvas.push_opacity(Affine::IDENTITY, 0.5, &Rect::new(0.0, 0.0, 90.0, 90.0).to_path(0.1));
            canvas.fill_rounded(Affine::IDENTITY, &ink, None, &rect.to_rounded_rect(0.0));
            canvas.fill_rounded(Affine::translate((apart, 0.0)), &ink, None, &rect.to_rounded_rect(0.0));
            canvas.pop();
        }
    };
    assert!(whole(&faded(20.0)), "side by side");
    assert!(!whole(&faded(4.0)), "one shows through the other");
    assert!(whole(&faded(9.0)), "they meet between two pixels");
    let half = Rect::new(0.0, 0.0, 9.5, 9.0).to_rounded_rect(0.0);
    assert!(
        !whole(&|canvas| {
            canvas.push_opacity(Affine::IDENTITY, 0.5, &Rect::new(0.0, 0.0, 90.0, 90.0).to_path(0.1));
            canvas.fill_rounded(Affine::IDENTITY, &ink, None, &half);
            canvas.fill_rounded(Affine::translate((9.5, 0.0)), &ink, None, &half);
            canvas.pop();
        }),
        "they meet within one"
    );
    let line = Stroke::new(2.0).with_join(kurbo::Join::Miter);
    let outlined = |apart: f64| {
        let (ink, line) = (ink.clone(), line.clone());
        move |canvas: &mut dyn Canvas| {
            canvas.push_opacity(Affine::IDENTITY, 0.5, &Rect::new(0.0, 0.0, 90.0, 90.0).to_path(0.1));
            canvas.fill_rounded(Affine::IDENTITY, &ink, None, &rect.to_rounded_rect(0.0));
            canvas.stroke_rounded(Affine::translate((apart, 0.0)), &line, &ink, &rect.to_rounded_rect(0.0));
            canvas.pop();
        }
    };
    assert!(whole(&outlined(10.0)) && !whole(&outlined(9.0)), "half its line is on the other");
    // Two in a clip that ends in the middle of a pixel show through there.
    let clipped = |clips: &[f64], boxes: &[f64]| {
        let (ink, clips, boxes) = (ink.clone(), clips.to_vec(), boxes.to_vec());
        move |canvas: &mut dyn Canvas| {
            for bottom in &clips {
                canvas.push_clip(Affine::IDENTITY, &Rect::new(0.0, 0.0, 90.0, *bottom).to_path(0.1));
            }
            for down in &boxes {
                canvas.fill_rounded(Affine::translate((0.0, *down)), &ink, None, &rect.to_rounded_rect(0.0));
            }
            clips.iter().for_each(|_| canvas.pop());
        }
    };
    assert!(whole(&clipped(&[5.0], &[0.0, 1.0])) && whole(&clipped(&[5.5], &[0.0])));
    assert!(!whole(&clipped(&[5.5], &[0.0, 1.0])), "at its last row");
    assert!(whole(&clipped(&[12.5], &[0.0, 1.0])), "none of them is there");
    assert!(whole(&clipped(&[5.5, 5.0], &[0.0])) && !whole(&clipped(&[5.5, 5.25], &[0.0])));
    assert!(whole(&clipped(&[5.000_01], &[0.0, 1.0])), "as good as a whole pixel");
}

/// A box is told from what only has its corners.
#[test]
fn only_a_box_is_taken_for_one() {
    let mut card = Card::default();
    let ink = Brush::Solid(Color::WHITE);
    let mut kinds = |path: &str| {
        let path = BezPath::from_svg(path).expect("a path");
        let picture = card.picture(|canvas| canvas.fill(Affine::IDENTITY, Fill::NonZero, &ink, None, &path));
        assert!(picture.whole());
        picture.instances.iter().map(|instance| instance.kind).collect::<Vec<_>>()
    };
    assert_eq!(kinds("M0,0 H10 V4 H0 Z"), [FILLED]);
    assert_eq!(kinds("M0,0 H10 V4 H0 L0,0"), [FILLED]);
    assert_eq!(kinds("M0,0 H10 V4 Z M0,4"), [SHAPE], "a triangle");
    assert_ne!(kinds("M0,0 L10,0 M10,4 L0,4"), [FILLED], "two lines");
}

/// Corners cut off, and gradients the shader would mix or end another way.
#[test]
fn a_corner_cut_off_is_a_shape_and_an_odd_gradient_is_refused() {
    let mut card = Card::default();
    let ink = Brush::Solid(Color::WHITE);
    let rect = Rect::new(2.0, 2.0, 20.0, 20.0).to_rounded_rect(0.0);
    let mut kind = |line: Stroke| {
        let picture = card.picture(|canvas| canvas.stroke_rounded(Affine::IDENTITY, &line, &ink, &rect));
        assert!(picture.whole());
        picture.instances[0].kind
    };
    let line = Stroke::new(4.0);
    assert_eq!(kind(line.clone().with_join(kurbo::Join::Miter)), OUTLINED);
    assert_eq!(kind(line.clone().with_join(kurbo::Join::Bevel)), SHAPE);
    assert_eq!(kind(line.with_join(kurbo::Join::Miter).with_miter_limit(1.0)), SHAPE);
    let mut whole = |gradient: Gradient| {
        let brush = Brush::Gradient(gradient);
        card.picture(|canvas| canvas.fill_rounded(Affine::IDENTITY, &brush, None, &rect))
            .whole()
    };
    let up = |stops: &[(f32, Color)]| Gradient::new_linear((0.0, 20.0), (0.0, 0.0)).with_stops(stops);
    let (low, high) = (Color::BLACK, Color::WHITE);
    assert!(
        whole(up(&[(0.0, low), (0.75, low), (0.75, high), (1.0, high)])),
        "a hard edge on the way"
    );
    assert!(!whole(up(&[(0.0, low), (0.75, low), (0.75, high)])), "a hard edge at its end");
    assert!(!whole(up(&[(0.5, low), (1.0, high)])), "vello begins it at 0");
    let mut unmixed = up(&[(0.0, low), (1.0, high)]);
    unmixed.interpolation_alpha_space = peniko::InterpolationAlphaSpace::Unpremultiplied;
    assert!(!whole(unmixed));
}

#[test]
fn a_picture_is_placed_where_it_is_seen_and_not_after_the_atlas_was_emptied() {
    let mut card = Card::default();
    let ink = Brush::Solid(Color::WHITE);
    let circle = |radius: f64| kurbo::Circle::new((200.0, 200.0), radius).to_path(0.1);
    let shape = card.picture(|canvas| canvas.fill(Affine::IDENTITY, Fill::NonZero, &ink, None, &circle(5.0)));
    let square = card.picture(|canvas| {
        canvas.fill(
            Affine::IDENTITY,
            Fill::NonZero,
            &ink,
            None,
            &Rect::new(0.0, 0.0, 8.0, 8.0).to_path(0.1),
        )
    });
    let window = Size::new(100.0, 300.0);
    card.place(&square, 95, window);
    assert_eq!(card.placed[0].at, [95.0, 0.0, 103.0, 8.0]);
    assert_eq!(card.placed[0].clip, [0.0, 0.0, 100.0, 300.0]);
    card.place(&square, 100, window);
    card.place(&square, -8, window);
    assert_eq!(card.len(), 1, "past either side");
    card.clear();
    assert!(card.is_empty());
    assert!(card.holds(&shape) && card.holds(&square));
    for n in 0..12 {
        card.picture(|canvas| canvas.fill(Affine::IDENTITY, Fill::NonZero, &ink, None, &circle(150.0 + f64::from(n))));
    }
    assert!(card.holds(&shape), "while the frame lasts");
    card.clear();
    assert!(!card.holds(&shape), "its shape is gone");
    assert!(card.holds(&square), "it has none");
}

/// A graphics card, where there is one.
fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    Some(pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a device of it"))
}

/// What is in a new texture `card` drew into.
fn texture(card: &mut Card, (device, queue): &(wgpu::Device, wgpu::Queue), (w, h): (u32, u32)) -> Vec<u8> {
    let (format, size) = (
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    card.draw(device, queue, &view, format, (w, h));
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |read| read.expect("read"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("drawn");
    let bytes = read.slice(..).get_mapped_range().expect("read");
    let rows = bytes.chunks_exact(row as usize).flat_map(|row| &row[..w as usize * 4]);
    rows.copied().collect()
}

/// The compositor of a window takes a colour as it is and how much there is
/// of it, so that is what a layer's texture has to hold: with the two
/// multiplied, letters and all that is seen through came out too dark.
#[test]
fn a_graphics_card_leaves_colours_as_they_are_beside_how_much_there_is() {
    let Some(device) = device() else {
        eprintln!("no graphics card here: nothing drawn, nothing compared");
        return;
    };
    let size = (129, 556);
    let window = Size::new(size.0.into(), size.1.into());
    let mut card = Card::default();
    card.enter_device();
    let alike = |card: &mut Card| {
        let mut some = 0;
        let held = texture(card, &device, size);
        for (n, (held, meant)) in held.chunks_exact(4).zip(drawn(card, size)).enumerate() {
            let much = f32::from(held[3]) / 255.0;
            some += u32::from(held[3] > 0 && held[3] < 255);
            for part in 0..4 {
                let held = f32::from(held[part]) * if part < 3 { much } else { 1.0 };
                let off = (held - meant[part] * 255.0).abs();
                assert!(off <= 3.0, "pixel {n}, part {part}: {held}, meant {}", meant[part] * 255.0);
            }
        }
        assert!(some > 1000, "{some} pixels are seen through");
    };
    let seen_through = Brush::Solid(Color::from_rgba8(240, 120, 60, 77));
    let first = card.picture(|canvas| {
        strip(Moving::Ridden, 371.0, 0.62).replay(canvas, Affine::scale(1.5));
        let corner = Rect::new(4.0, 4.0, 40.0, 40.0).to_path(0.1);
        canvas.fill(Affine::IDENTITY, Fill::NonZero, &seen_through, None, &corner);
    });
    assert!(first.whole());
    card.place(&first, 0, window);
    alike(&mut card);
    // The next frame: a new shape beside those the card has, and more of them
    // than it had room for.
    card.clear();
    let second = card.picture(|canvas| {
        let round = kurbo::Circle::new((3.0, 3.0), 2.6).to_path(0.01);
        for n in 0..600 {
            let at = Affine::translate((f64::from(n % 20) * 6.0, f64::from(n / 20) * 9.0));
            canvas.fill(at, Fill::NonZero, &seen_through, None, &round);
        }
    });
    card.place(&first, 0, window);
    card.place(&second, 0, window);
    assert!(second.whole() && card.len() > 600);
    alike(&mut card);
}
