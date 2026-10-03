// Reference images: a picture on a plane in the scene, drawn over the model's
// surroundings and under the model itself, so a photograph or a blueprint
// can be built against.

struct Camera {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
    inv_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct Decal {
    // The quad's four corners in world LDU: the image's top-left, top-right,
    // bottom-right, bottom-left.
    corners: array<vec4<f32>, 4>,
    // x opacity
    params: vec4<f32>,
};

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
@group(1) @binding(2) var<uniform> decal: Decal;

struct DecalOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_decal(@builtin(vertex_index) index: u32) -> DecalOut {
    // Two triangles: 0 1 2, 0 2 3.
    var order = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    var uvs = array<vec2<f32>, 4>(vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0));
    let corner = order[index];
    var out: DecalOut;
    out.clip = camera.view_proj * vec4<f32>(decal.corners[corner].xyz, 1.0);
    out.uv = uvs[corner];
    return out;
}

@fragment
fn fs_decal(in: DecalOut) -> @location(0) vec4<f32> {
    let c = textureSample(image, image_sampler, in.uv);
    return vec4<f32>(c.rgb, c.a * decal.params.x);
}
