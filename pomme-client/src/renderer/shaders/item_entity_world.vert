#version 450

#include "item_instance.glsl"
#include "fog.glsl"

#include "camera_ubo.glsl"

#include "item_tint.glsl"

// Sets 0-2 are the camera, atlas and tint palette.
#define LIGHTMAP_SET 3
#include "lightmap.glsl"

#include "light.glsl"

layout(location = 0) in vec3 position;
layout(location = 1) in vec2 tex_coords;
layout(location = 2) in vec4 light_tint;
layout(location = 3) in vec4 normal_packed;
layout(location = 4) in uint tint_index;

layout(location = 0) out vec2 v_tex_coords;
layout(location = 1) out float v_light;
layout(location = 2) out vec4 v_tint;
layout(location = 3) out float v_fog;
layout(location = 4) out vec3 v_fog_color;
layout(location = 5) flat out vec4 v_world_light;
layout(location = 6) flat out vec4 v_overlay;

#include "item_glint.glsl"

void main() {
    vec4 world_pos = model * vec4(position, 1.0);
    vec3 rel = world_pos.xyz - camera_pos.xyz;
    gl_Position = view_proj * vec4(rel, 1.0);

    // Vanilla's VertexConsumer transforms the baked quad direction by the
    // item's normal matrix before item.vsh applies Lighting.Entry.LEVEL.
    vec3 world_normal = normalize(normal_matrix * normal_packed.xyz);

    v_tex_coords = tex_coords;
    v_light = mix_light(camera_block.w == 2
        ? entity_in_ui_light(world_normal)
        : level_light(world_normal, camera_block.w == 1));
    v_tint = resolve_item_tint(tint_index, item_tint_slice.x, item_tint_slice.y);
    v_fog = total_fog_value(rel, fog_env, camera_pos.w, fog_color.w);
    v_fog_color = fog_color.rgb;
    v_world_light = light_lane_color(instance_light_glint.x);
    v_overlay = instance_overlay;
    set_glint(position, normal_packed.xyz);
}
