// Litor viewport shader.
//
// One geometry buffer per part, one instance buffer per part — see v0.2 §11.
// Draw calls therefore scale with distinct (part, colour) batches, not with
// part count.

struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

// Photographic parameters. Three directional lights plus a hemisphere ambient,
// which is the vocabulary of v0.2 §22 rather than of a renderer: key, fill,
// rim. `litor_photo` produces these; this shader only consumes them.
struct Photo {
    key_dir: vec4<f32>,
    key_color: vec4<f32>,
    fill_dir: vec4<f32>,
    fill_color: vec4<f32>,
    rim_dir: vec4<f32>,
    rim_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    sky_top: vec4<f32>,
    sky_bottom: vec4<f32>,
    sweep: vec4<f32>,
    // x exposure, y shadow strength, z sweep radius, w shadow texel size
    params: vec4<f32>,
    // xy viewport size in pixels, zw the subject's position on the sweep
    viewport: vec4<f32>,
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(1) var<uniform> photo: Photo;

// Only the key light casts. A fill that cast its own shadow would fight the
// key, which is exactly what a photographer sets it up to avoid.
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;

/// Fraction of the key light reaching a point: 1 lit, 0 fully shadowed.
fn shadow_factor(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let strength = photo.params.y;
    if strength <= 0.001 {
        return 1.0;
    }

    let light_clip = photo.light_view_proj * vec4<f32>(world, 1.0);
    let ndc = light_clip.xyz / light_clip.w;
    // Outside the shadow map is unshadowed, not black.
    if ndc.z > 1.0 || ndc.z < 0.0 || abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 {
        return 1.0;
    }

    // Clip space is Y-up, texture space Y-down.
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);

    // Slope-scaled bias: a surface edge-on to the light needs far more offset
    // than one facing it, and a constant bias big enough for the former
    // detaches the shadow of the latter.
    let facing = clamp(dot(n, normalize(photo.key_dir.xyz)), 0.0, 1.0);
    let bias = mix(0.0025, 0.0004, facing);

    // 3x3 PCF. Cheap, and enough to take the staircase off the edge.
    let texel = photo.params.w;
    var lit = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            lit += textureSampleCompare(shadow_map, shadow_sampler, uv + offset, ndc.z - bias);
        }
    }
    lit = lit / 9.0;

    return mix(1.0, lit, strength);
}

/// How far toward the camera an outline is pushed, in LDU. A stud is 12 LDU
/// across and a plate 8 tall, so this is invisible.
const EDGE_OFFSET_LDU: f32 = 0.35;

const FLAG_SELECTED: u32 = 1u;
const FLAG_HOVERED: u32 = 2u;
const FLAG_INVALID: u32 = 4u;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // Instance data.
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) flags: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let world = model * vec4<f32>(in.position, 1.0);

    var out: VsOut;
    out.clip = camera.view_proj * world;
    out.world = world.xyz;
    // Rotation-only model matrices, so the upper 3x3 transforms normals directly.
    out.normal = (model * vec4<f32>(in.normal, 0.0)).xyz;
    out.color = in.color;
    out.flags = in.flags;
    return out;
}

// ACES filmic curve (Narkowicz's fit). Without it, a key light bright enough to
// model a shape clips every highlight to flat white — which is the difference
// between a render and a photograph.
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

/// One directional light's diffuse and specular contribution.
fn contribution(
    n: vec3<f32>,
    view: vec3<f32>,
    dir: vec3<f32>,
    radiance: vec3<f32>,
    gloss: f32,
) -> vec3<f32> {
    let l = normalize(dir);
    let lambert = max(dot(n, l), 0.0);
    return radiance * lambert;
}

/// One light's specular highlight. Kept apart from the diffuse term because
/// it is *not* tinted by the part's colour: ABS is a dielectric, and its
/// highlight is the colour of the light. Multiplying it by the albedo left
/// black parts with no highlight at all — flat black with white edges, which
/// reads as a part that failed to load.
fn highlight(n: vec3<f32>, view: vec3<f32>, dir: vec3<f32>, radiance: vec3<f32>, gloss: f32) -> vec3<f32> {
    let h = normalize(normalize(dir) + view);
    // ABS is a smooth plastic: a tight, weak highlight, not a metal one.
    return radiance * pow(max(dot(n, h), 0.0), gloss) * 0.35;
}

fn shade(base: vec3<f32>, alpha: f32, n: vec3<f32>, view: vec3<f32>, shadow: f32) -> vec3<f32> {
    // Hemisphere ambient: sky above, bounce off the sweep below.
    let ambient = mix(photo.ambient_ground.rgb, photo.ambient_sky.rgb, n.y * 0.5 + 0.5);

    // Only the key casts. A fill that cast its own shadow would fight the key,
    // which is exactly what a photographer sets it up to avoid.
    var light = contribution(n, view, photo.key_dir.xyz, photo.key_color.rgb, 48.0) * shadow;
    light += contribution(n, view, photo.fill_dir.xyz, photo.fill_color.rgb, 24.0);
    light += contribution(n, view, photo.rim_dir.xyz, photo.rim_color.rgb, 64.0);

    var gloss = highlight(n, view, photo.key_dir.xyz, photo.key_color.rgb, 48.0) * shadow;
    gloss += highlight(n, view, photo.fill_dir.xyz, photo.fill_color.rgb, 24.0);
    gloss += highlight(n, view, photo.rim_dir.xyz, photo.rim_color.rgb, 64.0);

    // A grazing-angle lift, which is what actually separates a dark part from a
    // dark backdrop. Untinted, for the same reason as the highlight.
    let fresnel = pow(1.0 - max(dot(n, view), 0.0), 4.0);
    gloss += photo.rim_color.rgb * fresnel * 0.35;

    // A transparent part's surface is only part of what the eye sees through
    // it, so its highlight is scaled by its opacity: untinted at full
    // strength it put a bright speck on every stud edge under a trans brick.
    return base * (ambient + light) + gloss * alpha;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let view = normalize(camera.eye.xyz - in.world);

    var base = in.color.rgb;
    if (in.flags & FLAG_INVALID) != 0u {
        base = mix(base, vec3<f32>(0.85, 0.12, 0.10), 0.75);
    }

    var lit = shade(base, in.color.a, n, view, shadow_factor(in.world, n));

    if (in.flags & FLAG_SELECTED) != 0u {
        // Fresnel-weighted highlight reads as an outline without a second pass.
        let edge = pow(1.0 - max(dot(n, view), 0.0), 2.0);
        lit = mix(lit, vec3<f32>(0.20, 0.65, 1.0), edge * 0.85 + 0.12);
    } else if (in.flags & FLAG_HOVERED) != 0u {
        lit = lit * 1.18;
    }

    return vec4<f32>(tonemap(lit * photo.params.x), in.color.a);
}

// --- backdrop: a seamless sweep --------------------------------------------
//
// A product photograph is taken against a sheet curving from floor to wall with
// no visible seam. With an orbiting camera the cheapest faithful version is a
// lit ground plane that fades into a sky gradient with distance: the horizon
// dissolves rather than cutting across the frame, from any angle.

/// The backdrop colour at a point on screen, `t` running 0 at the bottom of
/// the frame to 1 at the top.
///
/// The sweep fades to *this*, evaluated at its own pixel, rather than to some
/// fixed blend. Converging on the exact colour already behind it is what makes
/// the far edge vanish: there is nothing left to see a seam in.
fn backdrop_at(t: f32) -> vec3<f32> {
    return mix(photo.sky_bottom.rgb, photo.sky_top.rgb, clamp(t, 0.0, 1.0));
}

/// Interleaved-gradient noise, ±half a code value.
fn dither_noise(pixel: vec2<f32>) -> f32 {
    let magic = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
    return (fract(magic.z * fract(dot(pixel, magic.xy))) - 0.5) / 255.0;
}

/// Dither a linear colour so that it quantises cleanly once the target encodes
/// it to sRGB.
///
/// A backdrop is a very shallow gradient over a very wide area, which is
/// exactly where 8-bit quantisation shows as banding — and banding in concentric
/// arcs reads as a *floor disc*, which is the one thing a seamless sweep must
/// not look like.
///
/// The subtlety is the colour space. The render target is sRGB-encoded, so the
/// shader writes linear values and the hardware applies the transfer curve.
/// That curve is nearly vertical near black: a flat ±0.5/255 added in linear
/// space becomes ±6 code values out of a dark backdrop, which looks like
/// television static rather than dither. Scaling by the curve's slope —
/// dL/dS = L^(1-1/2.4) * 2.4/1.055 — keeps the perturbation half a code value
/// *where it lands*, at every brightness.
fn apply_dither(linear: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
    let slope = 2.275 * pow(max(linear, vec3<f32>(1e-5)), vec3<f32>(0.5833));
    return max(linear + dither_noise(pixel) * slope, vec3<f32>(0.0));
}

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOut {
    // One oversized triangle covering the frame, wound counter-clockwise so it
    // survives back-face culling. (It also has culling switched off, because a
    // full-screen triangle that is sometimes invisible is a miserable bug to
    // find: it leaves a wedge of clear colour in one corner.)
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    let position = corner * 2.0 - 1.0;

    var out: SkyOut;
    out.clip = vec4<f32>(position, 1.0, 1.0);
    out.uv = position;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let color = backdrop_at(in.uv.y * 0.5 + 0.5);
    let mapped = apply_dither(tonemap(color * photo.params.x), in.clip.xy);
    return vec4<f32>(mapped, photo.sky_top.a);
}

struct SweepOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_sweep(@location(0) position: vec3<f32>) -> SweepOut {
    // A unit quad, scaled here rather than rebuilt whenever the subject
    // changes size. Three times the fade distance, so the quad's own edge is
    // always well past the point where it has become indistinguishable from
    // the backdrop.
    let radius = photo.params.z * 3.0;
    let world = vec3<f32>(
        photo.viewport.z + position.x * radius,
        0.0,
        photo.viewport.w + position.z * radius,
    );

    var out: SweepOut;
    out.world = world;
    out.clip = camera.view_proj * vec4<f32>(world, 1.0);
    return out;
}

@fragment
fn fs_sweep(in: SweepOut) -> @location(0) vec4<f32> {
    let view = normalize(camera.eye.xyz - in.world);
    let n = vec3<f32>(0.0, 1.0, 0.0);

    // The sweep is where the cast shadow actually lands, and that contact
    // shadow is what stops the subject looking as if it is floating.
    let lit = shade(photo.sweep.rgb, 1.0, n, view, shadow_factor(in.world, n));

    // Dissolve into the backdrop with distance from the subject, so the floor
    // is floor where it matters — under the model, holding the shadow — and
    // backdrop everywhere else.
    //
    // The colour it fades *to* is the backdrop at this very pixel, not a fixed
    // blend. That is what makes the join disappear: the floor ends on exactly
    // what is already behind it, so there is no line to see. Fading to a
    // constant leaves an edge wherever the gradient is not that constant.
    //
    // (The concentric rings this used to show were not the radial fade's
    // fault. They were 8-bit banding in a very shallow gradient; `apply_dither`
    // is what removes them. Keying the fade to camera distance instead did
    // hide the rings, but it also washed the ground out from under the
    // subject, taking the contact shadow with it.)
    let ndc_y = 1.0 - 2.0 * in.clip.y / max(photo.viewport.y, 1.0);
    let sky = backdrop_at(ndc_y * 0.5 + 0.5);

    let from_subject = length(in.world.xz - photo.viewport.zw);
    let fade = smoothstep(0.35, 1.0, clamp(from_subject / max(photo.params.z, 1.0), 0.0, 1.0));
    let color = mix(lit, sky, fade);

    let mapped = apply_dither(tonemap(color * photo.params.x), in.clip.xy);
    return vec4<f32>(mapped, photo.sky_top.a);
}

// --- shadow pass: depth from the key light's point of view ------------------

@vertex
fn vs_shadow(in: VsIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    return photo.light_view_proj * (model * vec4<f32>(in.position, 1.0));
}

// --- edges: the hard outline of a part -------------------------------------
//
// Real parts meet with no gap, so without these two adjacent bricks read as one
// solid block. LDraw ships them as line type 2; the colour follows LDraw's
// "complement" convention — dark on a light part, light on a dark one — so the
// outline stays visible whatever the part is painted.

struct EdgeIn {
    @location(0) position: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) flags: u32,
};

struct EdgeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_edge(in: EdgeIn) -> EdgeOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);

    let world = (model * vec4<f32>(in.position, 1.0)).xyz;

    // An edge lies exactly on the surface it outlines, and WebGPU forbids depth
    // bias on line topology. Offsetting in *clip* space does not work either:
    // perspective depth is so nonlinear that a constant NDC nudge is worth a
    // fraction of an LDU up close and tens of LDU further out, which lets far
    // edges punch through near surfaces. Move the vertex toward the eye by a
    // fixed world distance instead — well under the smallest feature, and the
    // same everywhere.
    let to_eye = normalize(camera.eye.xyz - world);

    var out: EdgeOut;
    out.clip = camera.view_proj * vec4<f32>(world + to_eye * EDGE_OFFSET_LDU, 1.0);

    let luma = dot(in.color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    var edge = select(vec3<f32>(0.72), vec3<f32>(0.04), luma > 0.06);
    if (in.flags & FLAG_SELECTED) != 0u {
        edge = vec3<f32>(0.20, 0.65, 1.0);
    }
    out.color = vec4<f32>(edge, in.color.a);
    return out;
}

@fragment
fn fs_edge(in: EdgeOut) -> @location(0) vec4<f32> {
    return in.color;
}

// --- lines: ground grid and analysis overlays ------------------------------

struct LineIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.clip = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return in.color;
}
