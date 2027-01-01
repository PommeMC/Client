#version 450

layout(set = 0, binding = 0) uniform texture2D atlas_tex;
layout(set = 0, binding = 1) uniform sampler atlas_tex_sampler;

layout(location = 0) in vec2 v_uv;

layout(location = 0) out vec4 out_color;

void main() {
    vec4 color = texture(sampler2D(atlas_tex, atlas_tex_sampler), v_uv);
    // `ScreenEffectRenderer.buildFireQuad`'s -436207617.
    out_color = vec4(color.rgb, color.a * (229.0 / 255.0));
}
