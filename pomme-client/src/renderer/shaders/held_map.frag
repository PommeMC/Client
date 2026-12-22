#version 450

#include "fog.glsl"

layout(set = 1, binding = 0) uniform texture2DArray font_tex;
layout(set = 1, binding = 1) uniform texture2DArray font_color_tex;
layout(set = 1, binding = 2) uniform sampler tex_sampler;
layout(set = 1, binding = 3) uniform texture2DArray map_tex;

layout(location = 0) in vec2 v_uv;
layout(location = 1) in float v_layer;
layout(location = 2) in float v_tex;
layout(location = 3) in vec4 v_color;
layout(location = 4) in float v_fog;
layout(location = 5) in vec3 v_fog_color;

layout(location = 0) out vec4 out_color;

// Vanilla `text.fsh`, as `world_text.frag`, whose `tex` 2 samples a map
// layer: a held map's paper, colours or decoration sprites.
void main() {
    vec4 color = v_color;
    if (v_tex > 1.5) {
        color *= texture(sampler2DArray(map_tex, tex_sampler), vec3(v_uv, v_layer));
    } else if (v_tex >= -0.5) {
        float gray = texture(sampler2DArray(font_tex, tex_sampler), vec3(v_uv, v_layer)).r;
        vec4 colored = texture(sampler2DArray(font_color_tex, tex_sampler), vec3(v_uv, v_layer));
        color *= mix(vec4(1.0, 1.0, 1.0, gray), colored, v_tex);
    }
    if (color.a < 0.1) discard;
    out_color = vec4(apply_fog(color.rgb, v_fog, v_fog_color), color.a);
}
