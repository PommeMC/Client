// Vanilla's GLINT define (`item.fsh`, `entity.fsh`). The textures ride in the
// lightmap's group, at the set the including shader names.
layout(set = GLINT_SET, binding = 2) uniform texture2D glint_item_texture;
layout(set = GLINT_SET, binding = 3) uniform texture2D glint_armor_texture;
layout(set = GLINT_SET, binding = 4) uniform sampler glint_sampler;

vec4 add_glint(vec4 color, vec3 glint, float alpha) {
    vec3 scaled = alpha * glint;
    return vec4(color.rgb + scaled * scaled, max(color.a, alpha));
}
