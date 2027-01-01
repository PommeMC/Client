// The item pipelines' per-instance data (binding 1), as item_entity.rs's
// `ItemInstance` lays it out.
layout(location = 5) in mat4 model;
layout(location = 9) in mat3 normal_matrix;
// x = the light lane, yz = the glint (item_glint.glsl).
layout(location = 12) in vec3 instance_light_glint;
// The copy's slice of the tint palette: base, count.
layout(location = 13) in uvec2 item_tint_slice;
layout(location = 14) in uint outline_color;
layout(location = 15) in vec4 instance_overlay;
