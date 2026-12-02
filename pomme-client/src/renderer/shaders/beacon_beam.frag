#version 450

#include "fog.glsl"

layout(set = 1, binding = 0) uniform texture2D beam_tex;
layout(set = 1, binding = 1) uniform sampler beam_sampler;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in vec4 v_color;
layout(location = 2) in float v_distance;
layout(location = 3) flat in vec4 v_fog_bands;
layout(location = 4) flat in vec3 v_fog_color;

layout(location = 0) out vec4 out_color;

// `rendertype_beacon_beam.fsh`: both fog bands measured at the fragment's
// view depth.
void main() {
    vec4 color = texture(sampler2D(beam_tex, beam_sampler), v_uv) * v_color;
    float fog = max(
        linear_fog_value(v_distance, v_fog_bands.x, v_fog_bands.y),
        linear_fog_value(v_distance, v_fog_bands.z, v_fog_bands.w)
    );
    out_color = vec4(apply_fog(color.rgb, fog, v_fog_color), color.a);
}
