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
};

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> post: Post;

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
