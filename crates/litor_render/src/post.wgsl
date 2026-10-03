// Real Photo post-processing: what a camera and a lens do to a picture.
//
// Every effect here is meant to stay low (PRD §32: "photographic, not a
// filter app"). The frame arrives already tone-mapped; this pass works on it
// as a photograph would be worked on.

struct Post {
    // x bloom, y vignette, z grain, w contrast
    params: vec4<f32>,
    // xy frame size in pixels, z grain seed
    frame: vec4<f32>,
    // x on, y focus distance (LDU), z focal length (mm), w f-number
    dof: vec4<f32>,
    flags: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
};

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> post: Post;
@group(0) @binding(3) var depth_map: texture_depth_2d;

/// How far from the camera the surface at a pixel is, in LDU.
fn distance_at(px: vec2<i32>, size: vec2<f32>) -> f32 {
    let p = clamp(px, vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
    let z = textureLoad(depth_map, p, 0);
    if z >= 1.0 {
        // Nothing drawn there: the backdrop, as good as infinitely far.
        return 1.0e6;
    }
    let ndc = vec2<f32>((f32(p.x) + 0.5) / size.x * 2.0 - 1.0, 1.0 - (f32(p.y) + 0.5) / size.y * 2.0);
    let world = post.inv_view_proj * vec4<f32>(ndc, z, 1.0);
    return length(world.xyz / world.w - post.eye.xyz);
}

/// The blur at a distance, in pixels: a full-frame lens at the model's real
/// size (an LDU is 0.4 mm).
fn blur_px(distance: f32, height: f32) -> f32 {
    let f = post.dof.z;
    let s = max(distance * 0.4, 1.0);
    let focus = max(post.dof.y * 0.4, f + 1.0);
    let aperture = f / max(post.dof.w, 0.7);
    let coc = aperture * abs(s - focus) / s * f / (focus - f);
    return min(coc / 24.0 * height, 24.0);
}

struct PostOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) index: u32) -> PostOut {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: PostOut;
    out.clip = vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2<f32>(corner.x, 1.0 - corner.y);
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

@fragment
fn fs_post(in: PostOut) -> @location(0) vec4<f32> {
    let src = textureSample(source, source_sampler, in.uv);
    var c = src.rgb;
    let size = max(post.frame.xy, vec2<f32>(1.0));
    let aspect = size.x / size.y;

    // Depth of field: gather from a disc as wide as this pixel's blur. A
    // neighbour only counts if its own blur reaches this far, which keeps a
    // sharp subject from smearing over a soft background.
    if post.dof.x > 0.5 {
        let px = vec2<i32>(in.uv * size);
        let here = blur_px(distance_at(px, size), size.y);
        if here > 0.75 {
            var sum = c;
            var weight = 1.0;
            for (var ring = 1; ring <= 3; ring = ring + 1) {
                let r = here * f32(ring) / 3.0;
                let taps = ring * 8;
                for (var k = 0; k < taps; k = k + 1) {
                    let a = f32(k) / f32(taps) * 6.2831853 + f32(ring) * 0.7;
                    let offset = vec2<f32>(cos(a), sin(a)) * r;
                    let q = px + vec2<i32>(offset);
                    let theirs = blur_px(distance_at(q, size), size.y);
                    let w = clamp(theirs - r + 1.0, 0.0, 1.0);
                    // Explicit level: this runs only where a pixel is blurred, which is
                    // not uniform control flow, and implicit derivatives need it to be.
                    sum += textureSampleLevel(source, source_sampler, in.uv + offset / size, 0.0).rgb * w;
                    weight += w;
                }
            }
            c = sum / weight;
        }
    }

    // Bloom: only what is all but white spills, and only a little — a white
    // backdrop must not haze over the subject in front of it. Two rings of
    // taps around the pixel, the bright part of each added back softly.
    let bloom = post.params.x;
    if bloom > 0.0 {
        var glow = vec3<f32>(0.0);
        var weight = 0.0;
        for (var ring = 1; ring <= 2; ring = ring + 1) {
            let radius = f32(ring) * 0.006;
            for (var k = 0; k < 8; k = k + 1) {
                let a = f32(k) * 0.785398 + f32(ring) * 0.39;
                let offset = vec2<f32>(cos(a) / aspect, sin(a)) * radius;
                let s = textureSample(source, source_sampler, in.uv + offset).rgb;
                let w = 1.0 / f32(ring);
                glow += max(s - vec3<f32>(0.9), vec3<f32>(0.0)) * w;
                weight += w;
            }
        }
        c += glow / weight * bloom * 4.0;
    }

    // Contrast about mid grey, in a perceptual space, so it bends the
    // midtones and leaves the ends alone.
    let contrast = post.params.w;
    if contrast != 0.0 {
        var p = pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
        p = clamp((p - 0.5) * (1.0 + contrast) + 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
        c = pow(p, vec3<f32>(2.2));
    }

    // A lens is darker at its corners.
    let vignette = post.params.y;
    if vignette > 0.0 {
        let d = length((in.uv - 0.5) * vec2<f32>(aspect, 1.0)) / length(vec2<f32>(aspect, 1.0) * 0.5);
        c *= 1.0 - vignette * smoothstep(0.45, 1.05, d);
    }

    // Grain: strongest in the midtones, as on film.
    let grain = post.params.z;
    if grain > 0.0 {
        let px = floor(in.uv * size);
        let n = fract(sin(dot(px + post.frame.z, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5;
        let mid = 1.0 - abs(luma(c) * 2.0 - 1.0);
        c += vec3<f32>(n * grain * 0.035 * (0.4 + mid));
    }

    // The highlights roll off rather than clip.
    c = c / (1.0 + max(c - vec3<f32>(0.9), vec3<f32>(0.0)) * 0.6);
    return vec4<f32>(max(c, vec3<f32>(0.0)), src.a);
}
