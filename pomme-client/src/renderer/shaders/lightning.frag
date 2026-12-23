#version 450

layout(location = 1) in vec4 v_color;
layout(location = 2) in float v_fog;

layout(location = 0) out vec4 out_color;

// `rendertype_lightning.fsh`: added over the scene, so fog fades it out.
void main() {
    out_color = v_color * (1.0 - v_fog);
}
