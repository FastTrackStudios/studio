// Boxes filled or outlined, and small shapes from an atlas: an instance
// each (`instance.rs`), smoothed here (no MSAA) and cut to its clip.
// Instance-rate vertex attributes and textureLoad only, as WebGL2 has them.

struct Frame {
    // The target's size, pixels.
    size: vec2<f32>,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shapes: texture_2d<f32>;

struct Instance {
    // Its kind, and whether its paint is a gradient.
    @location(0) head: vec4<u32>,
    // Where it is: left, top, right, bottom.
    @location(1) at: vec4<f32>,
    // A box's radii (top left, top right, bottom right, bottom left); a
    // shape's top left texel.
    @location(2) detail: vec4<f32>,
    // Premultiplied, as the other one.
    @location(3) color: vec4<f32>,
    @location(4) clip: vec4<f32>,
    // A gradient's other colour, and the line it runs along.
    @location(5) color2: vec4<f32>,
    @location(6) run: vec4<f32>,
    // An outline's width, and whether its sharp corners stay sharp (1).
    @location(7) line: vec4<f32>,
}

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) head: vec4<u32>,
    @location(1) @interpolate(flat) at: vec4<f32>,
    @location(2) @interpolate(flat) detail: vec4<f32>,
    @location(3) @interpolate(flat) color: vec4<f32>,
    @location(4) @interpolate(flat) clip: vec4<f32>,
    @location(5) @interpolate(flat) color2: vec4<f32>,
    @location(6) @interpolate(flat) run: vec4<f32>,
    @location(7) @interpolate(flat) line: vec4<f32>,
}

const FILLED: u32 = 0u;
const OUTLINED: u32 = 1u;
const SHAPE: u32 = 2u;

@vertex
fn vertex(@builtin(vertex_index) corner: u32, i: Instance) -> Varying {
    // Every pixel it touches, cut to its clip.
    let reach = i.line.x * 0.5;
    let low = max(floor(i.at.xy - reach), floor(i.clip.xy));
    let high = max(min(ceil(i.at.zw + reach), ceil(i.clip.zw)), low);
    let pos = mix(low, high, vec2<f32>(f32(corner & 1u), f32((corner >> 1u) & 1u)));
    var out: Varying;
    out.position = vec4<f32>(pos / frame.size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.head = i.head;
    out.at = i.at;
    out.detail = i.detail;
    out.color = i.color;
    out.clip = i.clip;
    out.color2 = i.color2;
    out.run = i.run;
    out.line = i.line;
    return out;
}

// How much of the pixel at `p` the box `r` covers.
fn covered(p: vec2<f32>, r: vec4<f32>) -> f32 {
    let w = clamp(min(p + 0.5, r.zw) - max(p - 0.5, r.xy), vec2<f32>(0.0), vec2<f32>(1.0));
    return w.x * w.y;
}

// How much of the pixel at `p` a filled box covers: exact with square
// corners; with round ones, in four rows as wide as the box is there.
fn filled(p: vec2<f32>, r: vec4<f32>, radii: vec4<f32>) -> f32 {
    let square = covered(p, r);
    if square <= 0.0 || all(radii <= vec4<f32>(0.0)) {
        return square;
    }
    let most = min(r.z - r.x, r.w - r.y) * 0.5;
    let low = max(p.y - 0.5, r.y);
    let high = min(p.y + 0.5, r.w);
    var wide = 0.0;
    for (var row = 0u; row < 4u; row++) {
        let y = mix(low, high, (f32(row) + 0.5) * 0.25);
        let up = y - r.y;
        let down = r.w - y;
        // The left and the right corner of the end it's nearer to.
        let radius = min(select(radii.wz, radii.xy, up < down), vec2<f32>(most));
        let short = max(radius - min(up, down), vec2<f32>(0.0));
        let inset = radius - sqrt(max(radius * radius - short * short, vec2<f32>(0.0)));
        wide += clamp(min(p.x + 0.5, r.z - inset.y) - max(p.x - 0.5, r.x + inset.x), 0.0, 1.0);
    }
    return wide * 0.25 * (high - low);
}

@fragment
fn fragment(v: Varying) -> @location(0) vec4<f32> {
    let p = v.position.xy;
    var cover: f32;
    if v.head.x == SHAPE {
        cover = textureLoad(shapes, vec2<i32>(floor(p - v.at.xy) + v.detail.xy), 0).r;
    } else if v.head.x == OUTLINED {
        let half = v.line.x * 0.5;
        let out = vec4<f32>(-half, -half, half, half);
        let sharp = vec4<bool>(v.line.y > 0.0) & (v.detail <= vec4<f32>(0.0));
        let outer = select(v.detail + half, vec4<f32>(0.0), sharp);
        let inner = max(v.detail - half, vec4<f32>(0.0));
        cover = max(filled(p, v.at + out, outer) - filled(p, v.at - out, inner), 0.0);
    } else {
        cover = filled(p, v.at, v.detail);
    }
    cover *= covered(p, v.clip);
    if cover <= 0.0 {
        discard;
    }
    var color = v.color;
    if v.head.y != 0u {
        let along = v.run.zw - v.run.xy;
        color = mix(v.color, v.color2, clamp(dot(p - v.run.xy, along) / max(dot(along, along), 1e-6), 0.0, 1.0));
    }
    return color * cover;
}

// The sheet the instances were drawn on, given to a layer's texture. That one
// holds a colour as it is and how much there is of it, as vello leaves it;
// blending needs the two multiplied, so they are parted here.
@group(0) @binding(2) var sheet: texture_2d<f32>;

@vertex
fn everywhere(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(corner & 1u) * 4.0 - 1.0, f32(corner >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn parted(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let color = textureLoad(sheet, vec2<i32>(at.xy), 0);
    if color.a <= 0.0 {
        discard;
    }
    return vec4<f32>(color.rgb / color.a, color.a);
}
