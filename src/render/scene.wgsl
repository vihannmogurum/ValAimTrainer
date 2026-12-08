struct SceneUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    highlight_color: vec4<f32>,
    sun_dir_and_shadows: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> uniforms: SceneUniforms;

struct VertexInput {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct InstanceInput {
    @location(2) model_c0: vec4<f32>,
    @location(3) model_c1: vec4<f32>,
    @location(4) model_c2: vec4<f32>,
    @location(5) model_c3: vec4<f32>,
    @location(6) color_and_flags: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) base_color: vec3<f32>,
    @location(3) flags: f32,
};

@vertex
fn vs_main(vert: VertexInput, inst: InstanceInput) -> VertexOutput {
    let model = mat4x4<f32>(
        inst.model_c0,
        inst.model_c1,
        inst.model_c2,
        inst.model_c3,
    );
    let world_pos = (model * vec4<f32>(vert.pos, 1.0)).xyz;
    let normal_mat = mat3x3<f32>(
        inst.model_c0.xyz,
        inst.model_c1.xyz,
        inst.model_c2.xyz,
    );
    let world_normal = normalize(normal_mat * vert.normal);

    var out: VertexOutput;
    out.clip_pos = uniforms.view_proj * vec4<f32>(world_pos, 1.0);
    out.world_pos = world_pos;
    out.world_normal = world_normal;
    out.base_color = inst.color_and_flags.rgb;
    out.flags = inst.color_and_flags.a;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let flag_bits = u32(in.flags + 0.5);
    let is_floor = (flag_bits & 1u) != 0u;
    let has_head_trim = (flag_bits & 2u) != 0u;
    let is_enemy = (flag_bits & 4u) != 0u;
    let is_enemy_head = (flag_bits & 8u) != 0u;
    let is_unlit = (flag_bits & 16u) != 0u;
    let is_viewmodel = (flag_bits & 32u) != 0u;

    if (is_unlit) {
        return vec4<f32>(in.base_color, 1.0);
    }

    let n = normalize(in.world_normal);
    let l = normalize(uniforms.sun_dir_and_shadows.xyz);
    let v = normalize(uniforms.camera_pos.xyz - in.world_pos);

    var albedo = in.base_color;

    if (is_floor) {
        // 1.0m metric grid + crisp 12m / 18m / 25m / 30m engagement markers
        let gx = abs(fract(in.world_pos.x + 0.5) - 0.5);
        let gz = abs(fract(in.world_pos.z + 0.5) - 0.5);
        let line = step(min(gx, gz), 0.018);
        albedo = mix(albedo, albedo * 1.24 + vec3<f32>(0.02), line * 0.65);

        let d12 = abs(in.world_pos.z + 12.0);
        let d18 = abs(in.world_pos.z + 18.0);
        let d25 = abs(in.world_pos.z + 25.0);
        let d30 = abs(in.world_pos.z + 30.0);
        let marker = step(min(min(d12, d18), min(d25, d30)), 0.045);
        albedo = mix(albedo, vec3<f32>(0.36, 0.54, 0.64), marker * 0.75);
    }

    if (has_head_trim && abs(n.y) < 0.4) {
        // Subtle 1.64m standing eye/head reference trim line + 1.10m crouch trim line
        let stand_dist = abs(in.world_pos.y - 1.64);
        let crouch_dist = abs(in.world_pos.y - 1.10);
        let stand_band = 1.0 - smoothstep(0.010, 0.024, stand_dist);
        let crouch_band = 1.0 - smoothstep(0.008, 0.020, crouch_dist);
        albedo = mix(albedo, vec3<f32>(0.58, 0.72, 0.80), stand_band * 0.60);
        albedo = mix(albedo, vec3<f32>(0.42, 0.48, 0.54), crouch_band * 0.35);
    }

    // Matte tactical directional + hemisphere lighting
    let ndotl = max(dot(n, l), 0.0);
    let hemi = n.y * 0.5 + 0.5;
    let ambient = mix(vec3<f32>(0.18, 0.21, 0.26), vec3<f32>(0.38, 0.42, 0.48), hemi);
    let diffuse = vec3<f32>(0.76, 0.74, 0.70) * ndotl;

    var lit = albedo * (ambient + diffuse);

    // Optional soft ground shadow check under simple directional mode
    if (uniforms.sun_dir_and_shadows.w > 0.5 && is_floor) {
        let shadow_grid = smoothstep(0.0, 1.0, abs(sin(in.world_pos.x * 0.1) * cos(in.world_pos.z * 0.1)));
        lit *= mix(0.92, 1.0, shadow_grid);
    }

    if (is_enemy) {
        // VALORANT-style Fresnel edge rim outline highlight (Red / Purple / Yellow)
        let fresnel = pow(clamp(1.0 - abs(dot(n, v)), 0.0, 1.0), 2.15);
        let edge_rim = smoothstep(0.24, 0.78, fresnel);
        let head_boost = select(0.95, 1.25, is_enemy_head);
        lit = mix(lit, uniforms.highlight_color.rgb * head_boost, edge_rim * 0.92);
        // Keep slight internal clarity tint so enemies never disappear against dark cubbies
        lit += uniforms.highlight_color.rgb * 0.06;
    } else if (is_viewmodel) {
        // Subtle metallic rim + top sheen for FPP tactical weapon silhouette separation
        let h = normalize(l + v);
        let spec = pow(max(dot(n, h), 0.0), 28.0);
        let rim = pow(clamp(1.0 - abs(dot(n, v)), 0.0, 1.0), 3.0);
        lit += vec3<f32>(0.24, 0.27, 0.32) * spec + vec3<f32>(0.08, 0.10, 0.13) * rim;
    }

    return vec4<f32>(lit, 1.0);
}
