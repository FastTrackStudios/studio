//! A lit picture's family drawn in plain vectors: a tag naming the family
//! and a mark of its own along the lane's foot (tape's wow, an analog
//! machine's hiss, a plate's ringing, a spring's coils, a gate's cliff),
//! each shown only while one of the family's machines is chosen.
//!
//! Frame's echo and space pictures colour and mark the family only in
//! their GPU shaders; a window without them (Blitz on the CPU, a
//! screenshot) draws the vector fallback, which is the same for every
//! machine. These marks sit in that fallback, so a CPU-drawn picture says
//! which machine it is too.

use frame::document::proto::NodeId;
use frame::surface::kit::draw;
use frame::surface::widgets::Builder;

use crate::kit;

/// A family's own mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Crisp, even ticks (a digital delay).
    Ticks,
    /// A slow wave (tape's wow).
    Wow,
    /// Scattered grain (an analog machine's hiss).
    Hiss,
    /// Rising steps (a pitch ladder).
    Ladder,
    /// Beats, every fourth one bigger (a rhythmic delay).
    Beats,
    /// Small stars (anything else).
    Sparks,
    /// Short bars close together, falling (a room's flutter).
    Flutter,
    /// One long swell (a hall).
    Swell,
    /// A fast zigzag dying away (a plate's ringing).
    Ring,
    /// Loops along the lane (a spring's coils).
    Coil,
    /// A soft band (an ambient wash).
    Haze,
    /// Dots at any height (a random space).
    Scatter,
    /// A plateau and a drop (a gated space).
    Cliff,
    /// Spikes dying away (an impulse response).
    Spikes,
}

/// One family as the picture marks it: its name, its mark, its colour.
pub struct Family {
    pub name: &'static str,
    pub mark: Mark,
    pub color: &'static str,
}

/// Each profile's family, by its place in `families`: its category's, else
/// the last family ("special").
#[must_use]
pub fn family_of<'a>(profiles: impl Iterator<Item = &'a str>, categories: &[(&str, &[&str])], families: &[&str]) -> Vec<usize> {
    profiles
        .map(|profile| {
            let category = categories
                .iter()
                .find(|(_, members)| members.contains(&profile))
                .map_or("special", |(id, _)| *id);
            families
                .iter()
                .position(|f| *f == category)
                .unwrap_or(families.len().saturating_sub(1))
        })
        .collect()
}

/// The marks of `families` in the vector fallback of the lit picture placed
/// at `picture` (`w × h`), each shown while choice `address` (the machine)
/// is one of its profiles: `of[i]` is profile `i`'s family.
pub fn family_marks(b: &mut Builder<'_>, picture: NodeId, (w, h): (f64, f64), address: &str, families: &[Family], of: &[usize]) {
    let light = fallback(b, picture);
    for (at, family) in families.iter().enumerate() {
        let members: Vec<f64> = of.iter().enumerate().filter(|(_, f)| **f == at).map(|(i, _)| i as f64).collect();
        if members.is_empty() {
            continue;
        }
        let shown = kit::shown_when(b, light, &format!("{} marks", family.name), (0.0, 0.0, w, h), address, &members);
        tag(b, shown, family);
        mark(b, shown, family, (w, h));
    }
}

/// The frame a lit picture draws its vector fallback in (frame's `light`),
/// else the picture itself.
fn fallback(b: &Builder<'_>, picture: NodeId) -> NodeId {
    b.scene
        .node(picture)
        .and_then(|n| {
            n.children
                .iter()
                .copied()
                .find(|c| b.scene.node(*c).is_some_and(|n| n.name == "light"))
        })
        .unwrap_or(picture)
}

/// The family's name in a pill at the lane's top left.
fn tag(b: &mut Builder<'_>, parent: NodeId, family: &Family) {
    let text = family.name.to_uppercase();
    let width = draw::text_width(&text, 9.0) + 16.0;
    let pill = draw::stroked(
        draw::rounded(draw::rect("tag", 10.0, 10.0, width, 18.0, draw::solid("#0b0d12cc")), 9.0),
        family.color,
        1.0,
    );
    let pill = b.add(parent, pill);
    b.add(
        pill,
        draw::text(
            "name",
            &text,
            8.0,
            4.5,
            width - 16.0,
            9.0,
            family.color,
            frame::document::proto::TextAlign::Left,
        ),
    );
}

/// The family's mark along the lane's foot.
fn mark(b: &mut Builder<'_>, parent: NodeId, family: &Family, (w, h): (f64, f64)) {
    let (x0, x1) = (w * 0.04, w * 0.96);
    let span = x1 - x0;
    let mid = h * 0.86;
    let amp = (h * 0.05).max(3.0);
    let color = family.color;
    let solid = || draw::solid(color);
    let bar = |b: &mut Builder<'_>, x: f64, top: f64, bottom: f64, width: f64| {
        b.add(
            parent,
            draw::rect("bar", x - width / 2.0, top, width, (bottom - top).max(1.0), draw::solid(color)),
        );
    };
    let dot = |b: &mut Builder<'_>, x: f64, y: f64, r: f64| {
        b.add(parent, draw::circle("dot", x, y, r, draw::solid(color)));
    };
    // A line through `points`, as a thin ribbon (a filled path draws the
    // same on every canvas).
    let line = |b: &mut Builder<'_>, points: &[(f64, f64)], weight: f64| {
        let mut outline: Vec<(f64, f64)> = points.iter().map(|(x, y)| (*x, y - weight / 2.0)).collect();
        outline.extend(points.iter().rev().map(|(x, y)| (*x, y + weight / 2.0)));
        b.add(parent, draw::path("line", 0.0, 0.0, w, h, draw::polygon(&outline), solid()));
    };
    let steps = |n: usize| (0..=n).map(move |i| i as f64 / n as f64);
    match family.mark {
        Mark::Ticks => {
            for t in steps(32) {
                bar(b, x0 + t * span, mid - amp * 0.6, mid + amp * 0.6, 1.2);
            }
        }
        Mark::Wow => {
            let points: Vec<_> = steps(160)
                .map(|t| (x0 + t * span, mid + amp * 0.8 * (t * std::f64::consts::TAU * 6.0).sin()))
                .collect();
            line(b, &points, 1.6);
        }
        Mark::Hiss => {
            for i in 0..90 {
                let (u, v) = (grain(i, 1), grain(i, 2));
                dot(b, x0 + u * span, mid + (v - 0.5) * amp * 2.0, 0.6 + grain(i, 3) * 0.9);
            }
        }
        Mark::Ladder => {
            let rungs = 8;
            for i in 0..rungs {
                let t = f64::from(i) / f64::from(rungs);
                let y = mid + amp - (f64::from(i) / f64::from(rungs - 1)) * amp * 2.0;
                line(b, &[(x0 + t * span, y), (x0 + (t + 0.8 / f64::from(rungs)) * span, y)], 1.6);
            }
        }
        Mark::Beats => {
            for i in 0..=24 {
                let big = i % 4 == 0;
                dot(b, x0 + f64::from(i) / 24.0 * span, mid, if big { 3.2 } else { 1.8 });
            }
        }
        Mark::Sparks => {
            for i in 0..14 {
                let (cx, cy, r) = (
                    x0 + (f64::from(i) + 0.5) / 14.0 * span,
                    mid + (grain(i, 5) - 0.5) * amp * 1.6,
                    3.0 + grain(i, 6) * 2.0,
                );
                let star = draw::polygon(&[
                    (cx, cy - r),
                    (cx + r * 0.25, cy - r * 0.25),
                    (cx + r, cy),
                    (cx + r * 0.25, cy + r * 0.25),
                    (cx, cy + r),
                    (cx - r * 0.25, cy + r * 0.25),
                    (cx - r, cy),
                    (cx - r * 0.25, cy - r * 0.25),
                ]);
                b.add(parent, draw::path("spark", 0.0, 0.0, w, h, star, solid()));
            }
        }
        Mark::Flutter => {
            for t in steps(60) {
                let tall = amp * 1.2 * (1.0 - t).powf(1.5) + 1.0;
                bar(b, x0 + t * span, mid - tall, mid + tall, 1.0);
            }
        }
        Mark::Swell => {
            let points: Vec<_> = steps(120)
                .map(|t| (x0 + t * span, mid + amp - amp * 2.0 * (t * std::f64::consts::PI).sin().powf(0.6)))
                .collect();
            line(b, &points, 2.0);
        }
        Mark::Ring => {
            let points: Vec<_> = steps(140)
                .map(|t| {
                    (
                        x0 + t * span,
                        mid + amp * (1.0 - t).powi(2) * if (t * 140.0).round() as i64 % 2 == 0 { 1.0 } else { -1.0 },
                    )
                })
                .collect();
            line(b, &points, 1.2);
        }
        Mark::Coil => {
            let loops = 18;
            for i in 0..loops {
                let cx = x0 + (f64::from(i) + 0.5) / f64::from(loops) * span;
                let r = span / f64::from(loops) * 0.55;
                let ring = (0..=24).map(|k| {
                    let a = f64::from(k) / 24.0 * std::f64::consts::TAU;
                    (cx + r * a.cos(), mid + amp * 0.9 * a.sin())
                });
                line(b, &ring.collect::<Vec<_>>(), 1.1);
            }
        }
        Mark::Haze => {
            let band = draw::rect(
                "haze",
                x0,
                mid - amp,
                span,
                amp * 2.0,
                draw::linear(0.0, &[(0.0, color), (1.0, "#00000000")]),
            );
            b.add(parent, draw::with_opacity(band, 0.45));
        }
        Mark::Scatter => {
            for i in 0..40 {
                dot(
                    b,
                    x0 + grain(i, 7) * span,
                    mid + (grain(i, 8) - 0.5) * amp * 2.2,
                    1.5 + grain(i, 9) * 1.5,
                );
            }
        }
        Mark::Cliff => {
            let edge = x0 + span * 0.55;
            line(
                b,
                &[(x0, mid - amp), (edge, mid - amp), (edge + 2.0, mid + amp), (x1, mid + amp)],
                2.0,
            );
        }
        Mark::Spikes => {
            for t in steps(36) {
                let tall = amp * 1.4 * (-4.0 * t).exp() * (0.5 + grain((t * 36.0) as i32, 4)) + 0.8;
                bar(b, x0 + t * span, mid - tall, mid + 0.5, 1.4);
            }
        }
    }
}

/// A fixed pseudo-random number in 0…1 for `i` (the same every build, so
/// the factory's documents don't change when they're written again).
fn grain(i: i32, salt: u32) -> f64 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    f64::from(x % 10_000) / 10_000.0
}
