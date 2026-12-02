#version 450

#include "camera_ubo.glsl"

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_color;
layout(location = 2) out float v_distance;
layout(location = 3) flat out vec4 v_fog_bands;
layout(location = 4) flat out vec3 v_fog_color;

// `rendertype_beacon_beam.vsh`. The fragment shader fogs by
// `1 / gl_FragCoord.w`, the clip w, which is passed down for it with the
// fog bands the camera UBO holds for the vertex stage only.
void main() {
    vec3 rel = position - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);
    v_uv = uv;
    v_color = color;
    v_distance = gl_Position.w;
    v_fog_bands = vec4(fog_env.xy, camera_pos.w, fog_color.w);
    v_fog_color = fog_color.rgb;
}
