#version 450

layout(location = 0) out vec4 v_tex_proj;
layout(location = 1) out float v_fog;
layout(location = 2) out vec3 v_fog_color;

// `rendertype_end_portal.vsh` for `WinScreen.extractBackground`'s fill of
// the whole screen: one triangle covering it, unfogged as the GUI is. The
// screen's top is Vulkan's -1, so y flips to sample it as vanilla does.
void main() {
    vec2 corner = vec2((gl_VertexIndex << 1) & 2, gl_VertexIndex & 2);
    vec4 clip = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
    gl_Position = clip;
    clip.y = -clip.y;
    v_tex_proj = vec4(clip.xy * 0.5 + clip.w * 0.5, clip.zw);
    v_fog = 0.0;
    v_fog_color = vec3(0.0);
}
