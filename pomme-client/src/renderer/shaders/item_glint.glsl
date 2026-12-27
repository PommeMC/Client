// The item vertex shaders' glint, for item_entity.frag; include after the
// camera, the vertex attributes and item_instance.glsl.
#include "glint.glsl"

// xy = the glint per atlas texel, negative for a special foil; zw = scroll.
layout(location = 7) flat out vec4 v_glint;
layout(location = 8) flat out float v_glint_alpha;
layout(location = 9) out vec2 v_decal_uv;

// `SheetedDecalTextureGenerator.setSheetedDecalUv` under the item's own pose,
// which leaves the model's position and face.
vec2 decal_uv(vec3 p, vec3 face) {
    vec3 a = abs(face);
    vec2 uv;
    if (a.y >= a.x && a.y >= a.z) {
        uv = face.y < 0.0 ? vec2(-p.x, p.z) : vec2(-p.x, -p.z);
    } else if (a.z >= a.x) {
        uv = face.z < 0.0 ? vec2(p.x, p.y) : vec2(-p.x, p.y);
    } else {
        uv = face.x < 0.0 ? vec2(p.z, p.y) : vec2(-p.z, p.y);
    }
    return -uv / 16.0;
}

void set_glint(vec3 centered, vec3 face) {
    vec2 per_texel = instance_light_glint.yz;
    v_glint = vec4(per_texel, glint.xy);
    v_glint_alpha = per_texel.x == 0.0 ? 0.0 : glint.z;
    // A special foil carries minus one over `computeFoilDecalPose`'s scale.
    v_decal_uv = decal_uv((centered + 0.5) * -per_texel.x, face);
}
