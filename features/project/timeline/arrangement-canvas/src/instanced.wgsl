// The arrangement's items, one instance a primitive (instanced.rs): rounded
// rects filled or stroked, ramps (a play cursor's trail), triangles, glyphs from an atlas, a waveform's
// chunk of columns, pictures (RGBA tiles from their atlas, each texel its nearest). Every edge is smoothed here (no MSAA), every primitive
// cut to its clip. Runs on WebGL2: instance-rate vertex attributes and
// textures read with textureLoad, nothing else.

struct Frame {
    // The target's size, pixels.
    size: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var glyphs: texture_2d<f32>;
@group(0) @binding(2) var columns: texture_2d<f32>;
@group(0) @binding(3) var pictures: texture_2d<f32>;

struct Instance {
    // Its kind, its paint, a triangle's own edges.
    @location(0) head: vec4<u32>,
    @location(1) a: vec4<f32>,
    @location(2) b: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) c: vec4<f32>,
    @location(5) clip: vec4<f32>,
    @location(6) color2: vec4<f32>,
    @location(7) g: vec4<f32>,
}

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) head: vec4<u32>,
    @location(1) @interpolate(flat) a: vec4<f32>,
    @location(2) @interpolate(flat) b: vec4<f32>,
    @location(3) @interpolate(flat) color: vec4<f32>,
    @location(4) @interpolate(flat) c: vec4<f32>,
    @location(5) @interpolate(flat) clip: vec4<f32>,
    @location(6) @interpolate(flat) color2: vec4<f32>,
    @location(7) @interpolate(flat) g: vec4<f32>,
}

const RECT_FILL: u32 = 0u;
const RECT_STROKE: u32 = 1u;
const TRIANGLE: u32 = 2u;
const GLYPH: u32 = 3u;
const WAVE: u32 = 4u;
const RAMP: u32 = 5u;
const LINE: u32 = 6u;
const PICTURE: u32 = 7u;

const LINEAR: u32 = 1u;
const RADIAL: u32 = 2u;

// The bb an instance covers, pixels: its shape and a pixel more (for the
// smoothed edge), cut to its clip.
fn bounds(i: Instance) -> vec4<f32> {
    let kind = i.head.x;
    var bb: vec4<f32>;
    if kind == LINE {
        let reach = i.c.x * 0.5 + 1.0;
        bb = vec4<f32>(min(i.a.xy, i.a.zw) - reach, max(i.a.xy, i.a.zw) + reach);
    } else if kind == TRIANGLE {
        let lo = min(min(i.a.xy, i.a.zw), i.b.xy);
        let hi = max(max(i.a.xy, i.a.zw), i.b.xy);
        bb = vec4<f32>(lo - 1.0, hi + 1.0);
    } else if kind == RECT_STROKE {
        bb = vec4<f32>(i.a.xy - i.c.x - 1.0, i.a.zw + i.c.x + 1.0);
    } else if kind == RECT_FILL || kind == PICTURE {
        bb = vec4<f32>(i.a.xy - 1.0, i.a.zw + 1.0);
    } else {
        bb = i.a;
    }
    return vec4<f32>(max(bb.xy, i.clip.xy), min(bb.zw, i.clip.zw));
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, i: Instance) -> Varying {
    let bb = bounds(i);
    let corner_xy = vec2<f32>(f32(corner & 1u), f32((corner >> 1u) & 1u));
    let pos = mix(bb.xy, max(bb.zw, bb.xy), corner_xy);
    var out: Varying;
    out.position = vec4<f32>(pos / frame.size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.head = i.head;
    out.a = i.a;
    out.b = i.b;
    out.color = i.color;
    out.c = i.c;
    out.clip = i.clip;
    out.color2 = i.color2;
    out.g = i.g;
    return out;
}

// Signed distance from `p` to a rounded box (centre, half its size, radii
// top left, top right, bottom right, bottom left), pixels.
fn rounded(p: vec2<f32>, centre: vec2<f32>, extent: vec2<f32>, radii: vec4<f32>) -> f32 {
    let q = p - centre;
    var r: f32;
    if q.x < 0.0 {
        r = select(radii.w, radii.x, q.y < 0.0);
    } else {
        r = select(radii.z, radii.y, q.y < 0.0);
    }
    r = min(r, min(extent.x, extent.y));
    let d = abs(q) - extent + r;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - r;
}

// Distance from `p` to the line through `p_a` and `p_b`, positive on the left.
fn side(p: vec2<f32>, p_a: vec2<f32>, p_b: vec2<f32>) -> f32 {
    let edge = p_b - p_a;
    let len = max(length(edge), 1e-6);
    return (edge.x * (p.y - p_a.y) - edge.y * (p.x - p_a.x)) / len;
}

// A column's amplitude, 0 to 1, from the columns texture (2048 texels a row).
fn column(at: i32) -> f32 {
    return textureLoad(columns, vec2<i32>(at % 2048, at / 2048), 0).r;
}

@fragment
fn fragment(v: Varying) -> @location(0) vec4<f32> {
    let p = v.position.xy;
    let kind = v.head.x;
    if p.x < v.clip.x || p.y < v.clip.y || p.x > v.clip.z || p.y > v.clip.w {
        discard;
    }
    var cover = 0.0;
    if kind == RAMP {
        // c: where it's strongest (x), where it's gone (x), how strong:
        // falling off quadratically (cursor.rs's `falloff`).
        let t = clamp((p.x - v.c.x) / (v.c.y - v.c.x), 0.0, 1.0);
        cover = (1.0 - t) * (1.0 - t) * v.c.z;
    } else if kind == RECT_FILL {
        let d = rounded(p, (v.a.xy + v.a.zw) * 0.5, (v.a.zw - v.a.xy) * 0.5, v.b);
        cover = clamp(0.5 - d, 0.0, 1.0);
    } else if kind == PICTURE {
        let d = rounded(p, (v.a.xy + v.a.zw) * 0.5, (v.a.zw - v.a.xy) * 0.5, vec4<f32>(0.0));
        cover = clamp(0.5 - d, 0.0, 1.0);
    } else if kind == RECT_STROKE {
        let d = rounded(p, (v.a.xy + v.a.zw) * 0.5, (v.a.zw - v.a.xy) * 0.5, v.b);
        cover = clamp(0.5 - (abs(d) - v.c.x * 0.5), 0.0, 1.0);
    } else if kind == TRIANGLE {
        let p0 = v.a.xy;
        let p1 = v.a.zw;
        let p2 = v.b.xy;
        // Wound either way: the sides measured inward. A side that's the
        // shape's own is smoothed; one inside it (a fan's) cuts sharply, so
        // neighbours meet with no seam.
        let winding = select(-1.0, 1.0, side(p2, p0, p1) >= 0.0);
        let sides = vec3<f32>(side(p, p0, p1), side(p, p1, p2), side(p, p2, p0)) * winding;
        let own = vec3<bool>((v.head.z & 1u) != 0u, (v.head.z & 2u) != 0u, (v.head.z & 4u) != 0u);
        let eased = select(vec3<f32>(1e6), sides + 0.5, own);
        let inside = all(select(sides >= vec3<f32>(0.0), vec3<bool>(true), own));
        cover = select(0.0, clamp(min(min(eased.x, eased.y), eased.z), 0.0, 1.0), inside);
    } else if kind == GLYPH {
        let texel = vec2<i32>(floor(p - v.a.xy) + v.b.xy);
        cover = textureLoad(glyphs, texel, 0).r;
    } else if kind == WAVE {
        // b: the chunk's first texel, its column count, a column's width
        // (pixels) and where its first column starts (x, pixels); c: the
        // middle (y) and how far full scale reaches from it; and as bars, how
        // much of a column's width its bar takes (0: one shape).
        let x = (p.x - v.b.w) / max(v.b.z, 1e-6);
        let n = clamp(floor(x), 0.0, v.b.y - 1.0);
        let t = clamp(x - n, 0.0, 1.0);
        let first = i32(v.b.x) + i32(n);
        if v.c.z > 0.0 {
            let ends = v.b.z * v.c.z * 0.5;
            let across = p.x - (v.b.w + (n + 0.5) * v.b.z);
            let down = max(abs(p.y - v.c.x) - max(column(first) * v.c.y - ends, 0.0), 0.0);
            cover = clamp(ends - length(vec2<f32>(across, down)) + 0.5, 0.0, 1.0);
        } else {
            let amp = mix(column(first), column(first + 1), t);
            let reach = amp * v.c.y;
            cover = clamp(reach - abs(p.y - v.c.x) + 0.5, 0.0, 1.0);
        }
    }
    if kind == LINE {
        // A segment with round ends, `c.x` wide.
        let ab = v.a.zw - v.a.xy;
        let t = clamp(dot(p - v.a.xy, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
        let d = length(p - (v.a.xy + ab * t)) - v.c.x * 0.5;
        cover = clamp(0.5 - d, 0.0, 1.0);
    }
    if cover <= 0.0 {
        discard;
    }
    var color = v.color;
    if kind == PICTURE {
        // a: where it's drawn; b: where the image's top left lands and its
        // texels a pixel; c: its top left texel in the atlas and its size.
        let at = clamp(floor((p - v.b.xy) * v.b.zw), vec2<f32>(0.0), v.c.zw - 1.0);
        let texel = textureLoad(pictures, vec2<i32>(v.c.xy + at), 0);
        color = vec4<f32>(texel.rgb, texel.a * v.color.a);
    }
    if v.head.y == LINEAR {
        let run = v.g.zw - v.g.xy;
        let t = clamp(dot(p - v.g.xy, run) / max(dot(run, run), 1e-6), 0.0, 1.0);
        color = mix(v.color, v.color2, t);
    } else if v.head.y == RADIAL {
        let t = clamp((length(p - v.g.xy) - v.g.z) / max(v.g.w - v.g.z, 1e-6), 0.0, 1.0);
        color = mix(v.color, v.color2, t);
    }
    // Premultiplied.
    return vec4<f32>(color.rgb * color.a, color.a) * cover;
}
