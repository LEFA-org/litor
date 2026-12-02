// Litor viewport shader.
//
// One geometry buffer per part, one instance buffer per part — see v0.2 §11.
// Draw calls therefore scale with distinct (part, colour) batches, not with
// part count.

struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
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
    // x Real Photo on, y wear, z shadow softness, w the floor's reflection
    real: vec4<f32>,
    // Four extra lights, three vec4 each — see `extra_light`.
    extra: array<vec4<f32>, 12>,
    // x on, y rotation, z intensity, w reflection
    env: vec4<f32>,
    // x shown as background, y mip count
    env2: vec4<f32>,
    light_view_proj: mat4x4<f32>,
};

/// One extra light at a point: the direction toward it, what arrives, and
/// how soft it is. Radiance is zero for a light that is off or does not
/// reach this surface.
struct Lit {
    dir: vec3<f32>,
    radiance: vec3<f32>,
    softness: f32,
};

fn extra_light(i: u32, world: vec3<f32>, backdrop: bool) -> Lit {
    let a = photo.extra[i * 3u];
    let b = photo.extra[i * 3u + 1u];
    let c = photo.extra[i * 3u + 2u];
    let kind = u32(a.w + 0.5);
    var out = Lit(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0), b.w);
    // A background light lights the backdrop and nothing in front of it.
    if kind == 0u || (c.y > 0.5 && !backdrop) {
        return out;
    }
    if kind == 1u {
        out.dir = normalize(a.xyz);
        out.radiance = b.rgb;
    } else {
        let d = a.xyz - world;
        let dist = max(length(d), 1.0);
        out.dir = d / dist;
        // As bright as it says at its own distance from the subject, falling
        // off with the square of it — held to four times that up close.
        out.radiance = b.rgb * min((c.x * c.x) / (dist * dist), 4.0);
    }
    return out;
}

@group(0) @binding(1) var<uniform> photo: Photo;

// Only the key light casts. A fill that cast its own shadow would fight the
// key, which is exactly what a photographer sets it up to avoid.
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
@group(1) @binding(2) var env_map: texture_2d<f32>;
@group(1) @binding(3) var env_sampler: sampler;

fn env_on() -> bool {
    return photo.env.x > 0.5;
}

/// The environment in a direction, blurred to `blur` (0 sharp, 1 as blurry
/// as the mips go).
fn env_at(dir: vec3<f32>, blur: f32) -> vec3<f32> {
    let d = normalize(dir);
    let u = atan2(d.x, -d.z) / (2.0 * 3.14159265) + 0.5 + photo.env.y / (2.0 * 3.14159265);
    let v = acos(clamp(d.y, -1.0, 1.0)) / 3.14159265;
    let level = clamp(blur, 0.0, 1.0) * max(photo.env2.y - 1.0, 0.0);
    return textureSampleLevel(env_map, env_sampler, vec2<f32>(u, v), level).rgb * photo.env.z;
}

/// The light falling on a surface facing `n` from the environment: its
/// blurriest mips, which stand in for a convolved irradiance map.
fn env_ambient(n: vec3<f32>) -> vec3<f32> {
    return env_at(n, 0.92);
}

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
    let texel = photo.params.w * max(photo.real.z, 0.25);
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
const FLAG_NEW: u32 = 8u;
const FLAG_PLAIN: u32 = 16u;
const FLAG_DIMMED: u32 = 32u;
const FLAG_GHOST: u32 = 64u;

// Whose colour a face is, from the normal's fourth component (`paint` in
// lib.rs): the instance's, its edge colour, or a fixed colour of the print
// with that colour's material class added.
const PAINT_EDGE: u32 = 1u;
const PAINT_FIXED: u32 = 2u;

struct VsIn {
    @location(0) position: vec3<f32>,
    // xyz the normal, w whose colour the face is.
    @location(1) normal: vec4<f32>,
    // A printed face's own colour, sRGB and alpha.
    @location(9) paint: vec4<f32>,
    // Instance data.
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) flags: u32,
    @location(8) material: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) @interpolate(flat) material: u32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    return vertex(in);
}

fn vertex(in: VsIn) -> VsOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let world = model * vec4<f32>(in.position, 1.0);

    var out: VsOut;
    out.clip = camera.view_proj * world;
    out.world = world.xyz;
    // Rotation-only model matrices, so the upper 3x3 transforms normals directly.
    out.normal = (model * vec4<f32>(in.normal.xyz, 0.0)).xyz;
    out.color = in.color;
    out.flags = in.flags;
    out.material = in.material;

    // A printed face: the print's own colour and material, unless the
    // instance's colour stands for something else and paints it all.
    let tag = u32(round(in.normal.w * 32767.0));
    if tag != 0u && (in.flags & FLAG_PLAIN) == 0u {
        if tag == PAINT_EDGE {
            let edge = edge_colour(in.color.rgb);
            // An outline is the edge colour whole. A mark on a stud says in
            // `paint.r` how far toward it, so that it is the part's own
            // colour, a little deeper or lighter.
            if in.paint.r > 0.0 {
                out.color = vec4<f32>(mix(in.color.rgb, edge, in.paint.r), in.color.a);
            } else {
                out.color = vec4<f32>(edge, in.color.a);
            }
        } else {
            var rgb = srgb_to_linear(in.paint.rgb);
            if (in.flags & FLAG_DIMMED) != 0u {
                rgb = mix(rgb, vec3<f32>(0.32), 0.55);
            }
            // An opaque print on a transparent part stays opaque; on a
            // ghost it fades with the rest of it.
            var a = in.paint.a;
            if (in.flags & FLAG_GHOST) != 0u {
                a = a * in.color.a;
            }
            out.color = vec4<f32>(rgb, a);
            out.material = tag - PAINT_FIXED;
        }
    }
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let low = c / 12.92;
    let high = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, c <= vec3<f32>(0.04045));
}

/// LDraw's "complement" edge colour: dark on a light part, light on a dark
/// one. The outlines use it, and so does a face painted in code 24.
///
/// The light one is a mid grey (0.30 linear, 149 of 255), not white: LDraw's
/// own edge colour for black is #595959, and a viewport's dark ground wants
/// a little more than that, but a near-white (it was 0.72, 220 of 255)
/// outline on a black part with a few thousand segments in it — a wheel's
/// tessellated barrel, its spokes' inset panels — reads as a wireframe laid
/// over the part rather than as its outline.
fn edge_colour(base: vec3<f32>) -> vec3<f32> {
    let luma = dot(base, vec3<f32>(0.2126, 0.7152, 0.0722));
    return select(vec3<f32>(0.30), vec3<f32>(0.04), luma > 0.06);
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

fn shade(base: vec3<f32>, alpha: f32, n: vec3<f32>, view: vec3<f32>, shadow: f32, world: vec3<f32>, backdrop: bool) -> vec3<f32> {
    // Hemisphere ambient: sky above, bounce off the sweep below — or the
    // environment, when there is one.
    var ambient = mix(photo.ambient_ground.rgb, photo.ambient_sky.rgb, n.y * 0.5 + 0.5);
    if env_on() {
        ambient = env_ambient(n);
    }

    // Only the key casts. A fill that cast its own shadow would fight the key,
    // which is exactly what a photographer sets it up to avoid.
    var light = contribution(n, view, photo.key_dir.xyz, photo.key_color.rgb, 48.0) * shadow;
    light += contribution(n, view, photo.fill_dir.xyz, photo.fill_color.rgb, 24.0);
    light += contribution(n, view, photo.rim_dir.xyz, photo.rim_color.rgb, 64.0);

    var gloss = highlight(n, view, photo.key_dir.xyz, photo.key_color.rgb, 48.0) * shadow;
    gloss += highlight(n, view, photo.fill_dir.xyz, photo.fill_color.rgb, 24.0);
    gloss += highlight(n, view, photo.rim_dir.xyz, photo.rim_color.rgb, 64.0);

    for (var i = 0u; i < 4u; i = i + 1u) {
        let e = extra_light(i, world, backdrop);
        // Softness wraps the light round the edge, as a softbox does.
        let wrap = max((dot(n, e.dir) + e.softness) / (1.0 + e.softness), 0.0);
        light += e.radiance * wrap;
        gloss += highlight(n, view, e.dir, e.radiance, mix(48.0, 12.0, e.softness));
    }

    // A grazing-angle lift, which is what actually separates a dark part from a
    // dark backdrop. Untinted, for the same reason as the highlight.
    let fresnel = pow(1.0 - max(dot(n, view), 0.0), 4.0);
    gloss += photo.rim_color.rgb * fresnel * 0.35;
    if env_on() && !backdrop {
        gloss += env_at(reflect(-view, n), 0.35) * (0.04 + fresnel * 0.5) * photo.env.w;
    }

    // A transparent part's surface is only part of what the eye sees through
    // it, so its highlight is scaled by its opacity: untinted at full
    // strength it put a bright speck on every stud edge under a trans brick.
    return base * (ambient + light) + gloss * alpha;
}

// --- Real Photo: moulded plastic under studio light ------------------------
//
// The viewport's shading is a drawing: Lambert and one tight highlight. A
// photograph of a real brick is a dielectric with a polished skin — GGX
// specular on a fairly rough body, a sharp clear-coat reflection over it, the
// studio reflected in that coat, and a surface that is never quite uniform.
// Chrome and metallic colours reflect in their own colour; rubber barely
// reflects at all. PRD §30–31.

const PI: f32 = 3.14159265;

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
}

/// GGX distribution times Smith visibility, already divided by 4·n·v·n·l.
fn ggx(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32) -> f32 {
    let h = normalize(l + v);
    let a = max(rough * rough, 0.002);
    let a2 = a * a;
    let nh = max(dot(n, h), 0.0);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-3);
    let denom = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let g = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    return d * g / max(4.0 * nv * nl, 1e-3);
}

fn schlick(f0: vec3<f32>, cos_theta: f32) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - clamp(cos_theta, 0.0, 1.0), 5.0);
}

struct Surface {
    rough: f32,
    metal: f32,
    coat: f32,
};

fn surface_of(material: u32, world: vec3<f32>) -> Surface {
    var s = Surface(0.36, 0.0, 1.0);
    switch material {
        case 1u: { s = Surface(0.08, 0.0, 0.6); }   // transparent
        case 2u: { s = Surface(0.06, 1.0, 0.0); }   // chrome
        case 3u: { s = Surface(0.32, 1.0, 0.2); }   // metallic paint
        case 4u: { s = Surface(0.28, 0.55, 0.5); }  // pearl
        case 5u: { s = Surface(0.78, 0.0, 0.0); }   // rubber
        case 6u: { s = Surface(0.35, 0.15, 0.8); }  // glitter
        case 7u: { s = Surface(0.45, 0.0, 0.5); }   // luminous
        case 8u: { s = Surface(0.40, 0.0, 0.9); }   // speckle
        case 9u: { s = Surface(0.92, 0.0, 0.0); }   // fabric
        case 10u: { s = Surface(0.42, 0.0, 0.7); }  // milky
        case 11u: { s = Surface(0.30, 0.08, 0.7); } // opal
        case 12u: { s = Surface(0.38, 0.0, 1.0); }  // fluorescent
        case 13u: { s = Surface(0.55, 0.0, 0.25); } // satin
        default: {}
    }
    // A moulded surface is never uniform: a faint variation always, and
    // more of it — scuffs, the polish worn off — the more it has been
    // handled. Coarse cells, so it reads as surface, not as noise.
    let cell = floor(world * 0.6);
    let wear = photo.real.y;
    s.rough = clamp(s.rough + (hash3(cell) - 0.5) * (0.04 + wear * 0.22), 0.04, 1.0);
    s.coat = s.coat * (1.0 - wear * 0.45 * hash3(cell + vec3<f32>(7.0)));
    return s;
}

fn light_real(n: vec3<f32>, v: vec3<f32>, dir: vec3<f32>, radiance: vec3<f32>, diffuse: vec3<f32>, f0: vec3<f32>, s: Surface) -> vec3<f32> {
    let l = normalize(dir);
    let nl = max(dot(n, l), 0.0);
    if nl <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = normalize(l + v);
    let f = schlick(f0, max(dot(v, h), 0.0));
    let spec = f * ggx(n, v, l, s.rough) * PI;
    // The clear coat: a thin polished skin with its own sharp reflection,
    // untinted, over whatever is under it.
    let coat_f = schlick(vec3<f32>(0.04), max(dot(v, h), 0.0)).x * s.coat;
    let coat = coat_f * ggx(n, v, l, 0.07) * PI;
    let body = diffuse * (vec3<f32>(1.0) - f) * (1.0 - coat_f);
    return (body + spec + vec3<f32>(coat)) * radiance * nl;
}

/// A colour that shifts with the angle it is seen at, as an opal's does.
fn iridescence(nv: f32) -> vec3<f32> {
    let t = (1.0 - nv) * 6.0;
    return 0.5 + 0.5 * cos(vec3<f32>(t, t + 2.1, t + 4.2));
}

fn shade_real(base_in: vec3<f32>, alpha: f32, n: vec3<f32>, v: vec3<f32>, shadow_in: f32, material: u32, world: vec3<f32>) -> vec3<f32> {
    var s = surface_of(material, world);
    var base = base_in;
    var shadow = shadow_in;
    let nv = max(dot(n, v), 0.0);
    // Speckle: a second shade in small irregular spots.
    if material == 8u {
        let spot = step(0.72, hash3(floor(world * 1.6)));
        base = mix(base, base * 0.35 + vec3<f32>(0.04), spot);
    }
    // Milky: light gets into it, so its shadow side is never quite dark.
    if material == 10u {
        shadow = mix(shadow, 1.0, 0.4);
    }
    var f0 = mix(vec3<f32>(0.045), base, s.metal);
    if material == 11u {
        f0 = f0 + iridescence(nv) * 0.12;
    }
    let diffuse = base * (1.0 - s.metal);

    var color = light_real(n, v, photo.key_dir.xyz, photo.key_color.rgb, diffuse, f0, s) * shadow;
    color += light_real(n, v, photo.fill_dir.xyz, photo.fill_color.rgb, diffuse, f0, s);
    color += light_real(n, v, photo.rim_dir.xyz, photo.rim_color.rgb, diffuse, f0, s);
    for (var i = 0u; i < 4u; i = i + 1u) {
        let e = extra_light(i, world, false);
        // A big source makes a broad highlight: it reads as rougher.
        var soft = s;
        soft.rough = max(s.rough, e.softness * 0.55);
        color += light_real(n, v, e.dir, e.radiance, diffuse, f0, soft);
    }

    // The studio, reflected: the sky and the sweep stand in for an
    // environment map. A rough surface sees a blur of it, a polished one the
    // gradient itself.
    var ambient = mix(photo.ambient_ground.rgb, photo.ambient_sky.rgb, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    var env = mix(photo.ambient_ground.rgb, photo.ambient_sky.rgb, clamp(r.y * 0.5 + 0.5, 0.0, 1.0));
    if env_on() {
        ambient = env_ambient(n);
        env = env_at(r, s.rough) * photo.env.w;
    }
    let env_f = schlick(f0, nv) * (1.0 - s.rough * 0.75);
    let coat_env = schlick(vec3<f32>(0.04), nv).x * s.coat;
    color += diffuse * ambient + env * env_f + env * coat_env;

    // Glitter: flecks catching the key light.
    if material == 6u {
        let fleck = step(0.985, hash3(floor(world * 3.0)));
        color += photo.key_color.rgb * fleck * shadow * 0.8;
    }
    // Milky: and its body lit from within, a little, by the light around.
    if material == 10u {
        color += base * ambient * 0.35;
    }
    // Fabric: a soft sheen where the weave is seen edge-on.
    if material == 9u {
        color += (photo.key_color.rgb * shadow + ambient) * base * pow(1.0 - nv, 3.0) * 0.6;
    }
    // Light of its own: glow-in-the-dark glows, fluorescent paint outshines
    // the light falling on it.
    if material == 7u {
        color += base * 0.55;
    }
    if material == 12u {
        color += base * 0.22;
    }
    // A transparent part's surface is part of what is seen through it.
    if alpha < 0.999 {
        return diffuse * (ambient + 0.35) * alpha + (color - diffuse * ambient) * mix(alpha, 1.0, 0.6);
    }
    return color;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return surface(in, in.color.rgb, in.color.a);
}

/// The floor's reflection of a part: the face as it is lit, drawn through a
/// camera turned over the floor — `world` is still where the face is, so the
/// light, the shadow and the view of it are all right — and faded with
/// height above the floor and with distance from the subject, as a polished
/// floor's reflection is. `photo.real.w` is how strong it is at its best.
@fragment
fn fs_mirror(in: VsOut) -> @location(0) vec4<f32> {
    // A part below the floor has no mirror image above it.
    if in.world.y < -0.5 {
        discard;
    }
    let lit = surface(in, in.color.rgb, in.color.a);
    // The sweep reaches six subject radii (at least 400 LDU).
    let subject = max(photo.params.z / 6.0, 1.0);
    let height = 1.0 - smoothstep(0.0, subject * 1.6, in.world.y);
    let away = length(in.world.xz - photo.viewport.zw);
    let reach = 1.0 - smoothstep(0.35, 1.0, clamp(away / max(photo.params.z, 1.0), 0.0, 1.0));
    return vec4<f32>(lit.rgb, photo.real.w * height * reach);
}

/// A part's face lit, in its colour `base_in` and opacity `alpha`, with the
/// highlights its flags ask for.
fn surface(in: VsOut, base_in: vec3<f32>, alpha: f32) -> vec4<f32> {
    let n = normalize(in.normal);
    let view = normalize(camera.eye.xyz - in.world);

    var base = base_in;
    if (in.flags & FLAG_INVALID) != 0u {
        base = mix(base, vec3<f32>(0.85, 0.12, 0.10), 0.75);
    }

    let shadow = shadow_factor(in.world, n);
    var lit = shade(base, alpha, n, view, shadow, in.world, false);
    if photo.real.x > 0.5 {
        lit = shade_real(base, alpha, n, view, shadow, in.material, in.world);
    }

    if (in.flags & FLAG_SELECTED) != 0u {
        // Fresnel-weighted highlight reads as an outline without a second pass.
        let edge = pow(1.0 - max(dot(n, view), 0.0), 2.0);
        lit = mix(lit, vec3<f32>(0.20, 0.65, 1.0), edge * 0.85 + 0.12);
    } else if (in.flags & FLAG_HOVERED) != 0u {
        lit = lit * 1.18;
    } else if (in.flags & FLAG_NEW) != 0u {
        // What this step adds: a warm edge, so it reads as new without
        // losing its own colour.
        let edge = pow(1.0 - max(dot(n, view), 0.0), 2.0);
        lit = mix(lit, vec3<f32>(1.0, 0.72, 0.18), edge * 0.7 + 0.08);
    }

    return vec4<f32>(tonemap(lit * photo.params.x), alpha);
}

// --- textures: an image laid over a part's faces (LDraw's `!TEXMAP`) -------
//
// The faces an image covers are drawn by these two in place of `vs_main` and
// `fs_main`: the same vertex and the same lighting, the image's colour taking
// the place of the face's where the image is, as much as its alpha says —
// so where it is clear, or off its edge, the face's own colour shows. Every
// flag a printed face answers to, a textured one answers to the same way.

@group(2) @binding(0) var part_texture: texture_2d<f32>;
@group(2) @binding(1) var part_sampler: sampler;

struct VsTexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(9) paint: vec4<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) flags: u32,
    @location(8) material: u32,
    // Where on the image the vertex falls: (0, 0) its top left.
    @location(10) uv: vec2<f32>,
};

struct VsTexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) @interpolate(flat) material: u32,
    @location(5) uv: vec2<f32>,
};

@vertex
fn vs_tex(in: VsTexIn) -> VsTexOut {
    let o = vertex(VsIn(in.position, in.normal, in.paint, in.m0, in.m1, in.m2, in.m3, in.color, in.flags, in.material));
    return VsTexOut(o.clip, o.world, o.normal, o.color, o.flags, o.material, in.uv);
}

@fragment
fn fs_tex(in: VsTexOut) -> @location(0) vec4<f32> {
    // Sampled before anything branches: a texture is read in uniform flow.
    let texel = textureSample(part_texture, part_sampler, in.uv);
    let inside = all(in.uv >= vec2<f32>(0.0)) && all(in.uv <= vec2<f32>(1.0));
    // A colour that stands for something else paints the whole part, its
    // texture with its print.
    let cover = select(0.0, texel.a, inside && (in.flags & FLAG_PLAIN) == 0u);
    var rgb = texel.rgb;
    if (in.flags & FLAG_DIMMED) != 0u {
        rgb = mix(rgb, vec3<f32>(0.32), 0.55);
    }
    let base = mix(in.color.rgb, rgb, cover);
    // The image is printed on, opaque where it is, as a printed face is —
    // unless the part is a ghost, which fades print and all.
    var alpha = in.color.a;
    if (in.flags & FLAG_GHOST) == 0u {
        alpha = mix(alpha, 1.0, cover);
    }
    let o = VsOut(in.clip, in.world, in.normal, in.color, in.flags, in.material);
    return surface(o, base, alpha);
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

/// Which way a pixel looks, from its place on screen.
fn view_dir(ndc: vec2<f32>) -> vec3<f32> {
    let far = camera.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    return normalize(far.xyz / far.w - camera.eye.xyz);
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    var color = backdrop_at(in.uv.y * 0.5 + 0.5);
    if photo.env2.x > 0.5 {
        color = env_at(view_dir(in.uv), 0.0);
    }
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
    let lit = shade(photo.sweep.rgb, 1.0, n, view, shadow_factor(in.world, n), in.world, true);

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
    var sky = backdrop_at(ndc_y * 0.5 + 0.5);
    if photo.env2.x > 0.5 {
        sky = env_at(in.world - camera.eye.xyz, 0.0);
    }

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

    var edge = edge_colour(in.color.rgb);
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

// --- display modes: wireframe and x-ray ------------------------------------
//
// Outlines with no solid surface behind them to read against. The dark
// "complement" colour of `vs_edge` is for lines on a face; on the bare
// background these are drawn light, in a tint of the part, so which part a
// line belongs to can still be told, and the highlights a surface would have
// had are carried by the line instead.
@vertex
fn vs_edge_wire(in: EdgeIn) -> EdgeOut {
    let model = mat4x4<f32>(in.m0, in.m1, in.m2, in.m3);
    let world = (model * vec4<f32>(in.position, 1.0)).xyz;
    let to_eye = normalize(camera.eye.xyz - world);

    var out: EdgeOut;
    out.clip = camera.view_proj * vec4<f32>(world + to_eye * EDGE_OFFSET_LDU, 1.0);

    let luma = dot(in.color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    // A dark part's own colour would vanish on the dark background; lift it.
    var edge = select(mix(in.color.rgb, vec3<f32>(0.80), 0.65), mix(in.color.rgb, vec3<f32>(1.0), 0.20), luma > 0.10);
    if (in.flags & FLAG_INVALID) != 0u {
        edge = vec3<f32>(0.95, 0.25, 0.20);
    } else if (in.flags & FLAG_SELECTED) != 0u {
        edge = vec3<f32>(0.20, 0.65, 1.0);
    } else if (in.flags & FLAG_HOVERED) != 0u {
        edge = vec3<f32>(1.0);
    } else if (in.flags & FLAG_NEW) != 0u {
        edge = vec3<f32>(1.0, 0.72, 0.18);
    }
    out.color = vec4<f32>(edge, in.color.a);
    return out;
}

/// How much of a part is left in X-ray: enough to see its shape and tell its
/// colour, little enough to read what is behind it.
const XRAY_ALPHA: f32 = 0.20;

/// What X-ray does not fade: the part being looked at.
fn xray_kept(flags: u32) -> bool {
    return (flags & (FLAG_SELECTED | FLAG_HOVERED | FLAG_INVALID | FLAG_NEW)) != 0u;
}

@fragment
fn fs_xray(in: VsOut) -> @location(0) vec4<f32> {
    if xray_kept(in.flags) {
        discard;
    }
    return surface(in, in.color.rgb, XRAY_ALPHA);
}

@fragment
fn fs_xray_kept(in: VsOut) -> @location(0) vec4<f32> {
    if !xray_kept(in.flags) {
        discard;
    }
    return surface(in, in.color.rgb, 1.0);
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
