#version 450

layout(push_constant) uniform FirePush {
    mat4 mvp;
    vec4 sprite_uv;
};

layout(location = 0) out vec2 v_uv;

const vec2 CORNERS[6] = vec2[](
    vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0),
    vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0)
);

// `ScreenEffectRenderer.buildFireQuad`, which mirrors the sprite's U.
void main() {
    vec2 corner = CORNERS[gl_VertexIndex];
    gl_Position = mvp * vec4(corner - 0.5, -0.5, 1.0);
    v_uv = mix(sprite_uv.zw, sprite_uv.xy, corner);
}
