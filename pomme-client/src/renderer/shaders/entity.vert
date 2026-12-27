#version 450

#include "fog.glsl"

#include "camera_ubo.glsl"

#include "lightmap.glsl"

#include "light.glsl"

#include "glint.glsl"

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 tex_coords;
layout(location = 2) in vec4 normal;

// Per-instance data (binding 1, vertexInputRate = instance): the 4 model-matrix
// columns, then tint, overlay color, and uv scroll offset (xy), alpha cutoff
// (z) and light lane (w).
layout(location = 3) in vec4 i_model_0;
layout(location = 4) in vec4 i_model_1;
layout(location = 5) in vec4 i_model_2;
layout(location = 6) in vec4 i_model_3;
layout(location = 7) in vec4 i_tint;
layout(location = 8) in vec4 i_overlay;
layout(location = 9) in vec4 i_uv;
// x = the glint's texture scale, 0 for none; y = 1 on the armor sheet.
layout(location = 10) in vec4 i_glint;

layout(location = 0) out vec2 v_tex_coords;
layout(location = 1) out vec4 v_tint;
layout(location = 2) out float v_fog;
layout(location = 3) out vec3 v_fog_color;
layout(location = 4) out vec4 v_overlay;
layout(location = 5) out float v_alpha_cutoff;
layout(location = 6) out vec4 v_light;
layout(location = 7) out float v_diffuse;
// xy = the glint's coordinates, z = its strength, w = 1 on the armor sheet.
layout(location = 8) out vec4 v_glint;

void main() {
    mat4 model = mat4(i_model_0, i_model_1, i_model_2, i_model_3);
    vec4 world_pos = model * vec4(position, 1.0);
    vec3 rel = world_pos.xyz - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_tex_coords = tex_coords + i_uv.xy;
    v_tint = i_tint;
    float glint_alpha = i_glint.x > 0.0 ? glint.z : 0.0;
    v_glint = vec4(glint_uv(v_tex_coords * i_glint.x, glint.xy), glint_alpha, i_glint.y);
    v_overlay = i_overlay;
    v_alpha_cutoff = i_uv.z;
    v_light = light_lane_color(i_uv.w);
    v_diffuse = entity_diffuse(i_uv.w, model, normal.xyz, rel, camera_block.w);
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    v_fog_color = fog_color.rgb;
}
