// The item pipelines' per-instance data (binding 1), as item_entity.rs's
// `ItemInstance` lays it out.
layout(location = 5) in mat4 model;
layout(location = 9) in mat3 normal_matrix;
layout(location = 12) in float instance_light;
// The copy's slice of the tint palette: base, count.
layout(location = 13) in uvec2 item_tint_slice;
layout(location = 14) in uint outline_color;
layout(location = 15) in vec4 instance_overlay;
