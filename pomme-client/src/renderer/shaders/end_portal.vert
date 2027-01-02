#version 450

#include "fog.glsl"

#include "camera_ubo.glsl"

layout(location = 0) in vec3 position;

layout(location = 0) out vec4 v_tex_proj;
layout(location = 1) out float v_fog;
layout(location = 2) out vec3 v_fog_color;

// `rendertype_end_portal.vsh`. Positions are anchor-relative; the projection
// flips y for Vulkan, so it's flipped back before `projection_from_position`
// to sample the screen as vanilla's does.
void main() {
    vec3 rel = position - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);
    vec4 clip = gl_Position;
    clip.y = -clip.y;
    v_tex_proj = vec4(clip.xy * 0.5 + clip.w * 0.5, clip.zw);
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    v_fog_color = fog_color.rgb;
}
