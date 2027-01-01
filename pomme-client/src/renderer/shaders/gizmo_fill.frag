#version 450

layout(location = 1) in vec4 v_color;

layout(location = 0) out vec4 out_color;

// `core/position_color`: no light, diffuse or fog.
void main() {
    out_color = v_color;
}
