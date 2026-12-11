const PI: f32 = 3.14159265359;

struct Camera {
    view_proj: mat4x4<f32>,
    camera_pos: vec3<f32>,
    _padding: f32,
};

@group(0) @binding(0)
var<uniform> camera: Camera;

// Group 0 (Baru): Environment Map
@group(0) @binding(1) var t_env: texture_2d<f32>;
@group(0) @binding(2) var s_env: sampler;

// Group 1: Material Textures
@group(1) @binding(0) var t_base: texture_2d<f32>;
@group(1) @binding(1) var t_normal: texture_2d<f32>;
@group(1) @binding(2) var t_roughness: texture_2d<f32>;
@group(1) @binding(3) var t_ao: texture_2d<f32>;
@group(1) @binding(4) var s_sampler: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) world_pos: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.normal = in.normal;
    out.uv = in.uv;
    out.world_pos = in.position;
    return out;
}

fn get_tbn(N: vec3<f32>, p: vec3<f32>, uv: vec2<f32>) -> mat3x3<f32> {
    let dp1 = dpdx(p);
    let dp2 = dpdy(p);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, N);
    let dp1perp = cross(N, dp1);
    let T = dp2perp * duv1.x + dp1perp * duv2.x;
    let B = dp2perp * duv1.y + dp1perp * duv2.y;
    let invmax = inverseSqrt(max(dot(T, T), dot(B, B)));
    return mat3x3<f32>(T * invmax, B * invmax, N);
}

// Fungsi untuk memetakan arah 3D ke gambar panorama (Equirectangular)
fn dir_to_uv(dir: vec3<f32>) -> vec2<f32> {
    let u = atan2(dir.z, dir.x) / (2.0 * PI) + 0.5;
    let v = acos(clamp(dir.y, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let N_geom = normalize(in.normal);
    let TBN = get_tbn(N_geom, in.world_pos, in.uv);
    
    let normal_sample = textureSample(t_normal, s_sampler, in.uv).rgb;
    let N = normalize(TBN * (normal_sample * 2.0 - 1.0));

    let roughness = textureSample(t_roughness, s_sampler, in.uv).r;
    let ao = textureSample(t_ao, s_sampler, in.uv).r;
    
    let V = normalize(camera.camera_pos - in.world_pos);
    
    // 1. AMBIENT LIGHT DARI ENVIRONMENT
    // Kita ambil warna langit berdasarkan arah normal permukaan
    let ambient_uv = dir_to_uv(N);
    let env_ambient = textureSample(t_env, s_env, ambient_uv).rgb;
    
    // Kalau gambar langit terang, ambient-nya terang. AO tetap menggelapkan sudut.
    let ambient = env_ambient * 0.3 * ao;

    // Arah Matahari tetap kita pertahankan buat bayangan utama (Directional)
    let L = normalize(vec3<f32>(0.5, 1.0, 0.3));
    let H = normalize(L + V);
    let NdotL = max(dot(N, L), 0.0) * ao;

    let albedo = textureSample(t_base, s_sampler, in.uv).rgb;

    // 2. REFLECTION (PANTULAN) DARI ENVIRONMENT
    let R = reflect(-V, N);
    let refl_uv = dir_to_uv(R);
    let env_refl = textureSample(t_env, s_env, refl_uv).rgb;

    // Kekuatan pantulan tergantung Roughness (kasar = buram, halus = cermin)
    let shininess = mix(128.0, 2.0, roughness);
    let specular_strength = (1.0 - roughness) * 1.5; // Naikkan dikit biar nendang
    let NdotH = max(dot(N, H), 0.0);
    
    // Campur warna pantulan dengan specular highlight
    let specular = env_refl * specular_strength * pow(NdotH, shininess) + env_refl * specular_strength * 0.2;

    let final_color = (albedo * (ambient + NdotL)) + specular;
    return vec4<f32>(final_color, 1.0);
}

// --- GRID SHADER ---
struct GridIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct GridOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_grid(in: GridIn) -> GridOut {
    var out: GridOut;
    out.clip = camera.view_proj * vec4<f32>(in.pos, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_grid(in: GridOut) -> @location(0) vec4<f32> {
    return in.color;
}