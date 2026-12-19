// One instanced quad per rectangle or glyph. Positions are in physical pixels with
// the origin at the top left; texture coordinates are in atlas texels.

struct Globals {
    screen: vec2<f32>,
    // 1.0 when the surface format is sRGB and colors must be linearized on output.
    srgb: f32,
    _pad: f32,
}

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var mask_atlas: texture_2d<f32>;
@group(0) @binding(2) var color_atlas: texture_2d<f32>;

const KIND_MASK: u32 = 1u;
const KIND_COLOR: u32 = 2u;
// A rectangle with rounded corners. The bits above the low byte of `kind` hold the
// corner radius in quarter pixels.
const KIND_ROUND: u32 = 3u;
// An × from corner to corner of the quad, its bars ending round inside it. The
// bits above the low byte of `kind` hold the bars' thickness in quarter pixels.
const KIND_CROSS: u32 = 4u;

struct Instance {
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) kind: u32,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) @interpolate(flat) size: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) index: u32, instance: Instance) -> VertexOutput {
    // Triangle strip: (0,0) (1,0) (0,1) (1,1).
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    let pixel = instance.pos + corner * instance.size;

    var out: VertexOutput;
    out.position = vec4<f32>(
        pixel.x / globals.screen.x * 2.0 - 1.0,
        1.0 - pixel.y / globals.screen.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = instance.uv + corner * instance.size;
    out.color = instance.color;
    out.kind = instance.kind;
    out.size = instance.size;
    return out;
}

// Distance from `p` to the segment from `a` to `b`.
fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let along = b - a;
    let t = clamp(dot(p - a, along) / dot(along, along), 0.0, 1.0);
    return length(p - a - along * t);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

// How much the partly covered pixels of light text gain (0.0 leaves them alone).
const THICKEN: f32 = 2.0;

// Coverage of a glyph pixel drawn in `color`. Blended in gamma space, the thin
// strokes of light text on a dark background come out gray and dim, so their
// partly covered pixels are raised toward full coverage, the way the font
// smoothing of the OS thickens them. Dark text looks heavy enough already and
// is left alone, and so is everything on an sRGB surface, where blending is
// linear and light text is not thinned.
fn thicken(coverage: f32, color: vec3<f32>) -> f32 {
    let luma = dot(color, vec3<f32>(0.2126, 0.7152, 0.0722));
    let gain = THICKEN * smoothstep(0.35, 0.6, luma) * (1.0 - step(0.5, globals.srgb));
    return coverage * (gain + 1.0) / (coverage * gain + 1.0);
}

@fragment
fn fs(in: VertexOutput) -> @location(0) vec4<f32> {
    var color = in.color;
    // Quads are pixel aligned, so each fragment maps to exactly one texel.
    let texel = vec2<i32>(in.uv);
    let kind = in.kind & 0xffu;
    if kind == KIND_MASK {
        color.a *= thicken(textureLoad(mask_atlas, texel, 0).r, color.rgb);
    } else if kind == KIND_COLOR {
        let glyph = textureLoad(color_atlas, texel, 0);
        color = vec4<f32>(glyph.rgb, glyph.a * in.color.a);
    } else if kind == KIND_ROUND {
        // Distance to the rounded outline; `uv` is the position inside the quad.
        let radius = f32(in.kind >> 8u) * 0.25;
        let half = in.size * 0.5;
        let corner = abs(in.uv - half) - (half - vec2<f32>(radius));
        let distance = length(max(corner, vec2<f32>(0.0))) + min(max(corner.x, corner.y), 0.0)
            - radius;
        color.a *= clamp(0.5 - distance, 0.0, 1.0);
    } else if kind == KIND_CROSS {
        // The ends are half a bar in from the edges, so the round caps fit.
        let half = f32(in.kind >> 8u) * 0.125;
        let low = vec2<f32>(half);
        let high = in.size - low;
        let distance = min(
            segment_distance(in.uv, low, high),
            segment_distance(in.uv, vec2<f32>(high.x, low.y), vec2<f32>(low.x, high.y)),
        );
        color.a *= clamp(half + 0.5 - distance, 0.0, 1.0);
    }
    if globals.srgb > 0.5 {
        color = vec4<f32>(to_linear(color.rgb), color.a);
    }
    // Premultiplied alpha.
    return vec4<f32>(color.rgb * color.a, color.a);
}
