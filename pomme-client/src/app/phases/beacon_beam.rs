//! Vanilla `BeaconRenderer`, whose `submitBeaconBeam` the end gateway draws
//! its beam with too.

use glam::{DVec3, Quat, Vec3, Vec3Swizzles};

use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::world::beacon::BeamSection;

const SOLID_RADIUS: f32 = 0.2;
const GLOW_RADIUS: f32 = 0.25;
/// How far the camera gets before the beam starts to widen.
const WIDENING_DISTANCE: f32 = 96.0;
const LAST_SECTION_HEIGHT: i32 = 2048;

/// A beacon's beam, seen from `camera`: each section on top of the last, the
/// last one into the sky.
pub fn push_beacon(
    quads: &mut Vec<CustomQuad>,
    sections: &[BeamSection],
    origin: Vec3,
    centre: DVec3,
    camera: DVec3,
    animation_time: f32,
    scoping: bool,
) {
    // A spyglass sees the beam at its own size, however far.
    let distance = (camera - centre).xz().length() as f32;
    let widening = if scoping {
        1.0
    } else {
        (distance / WIDENING_DISTANCE).max(1.0)
    };
    let mut start = 0;
    for (i, section) in sections.iter().enumerate() {
        BeaconBeam {
            texture: CustomTexture::BeaconBeam,
            scale: 1.0,
            animation_time,
            start,
            height: if i + 1 == sections.len() {
                LAST_SECTION_HEIGHT
            } else {
                section.height
            },
            color: section.color,
            solid_radius: SOLID_RADIUS * widening,
            glow_radius: GLOW_RADIUS * widening,
        }
        .push(quads, origin);
        start += section.height;
    }
}

/// `submitBeaconBeam`'s arguments.
pub struct BeaconBeam {
    pub texture: CustomTexture,
    pub scale: f32,
    pub animation_time: f32,
    pub start: i32,
    pub height: i32,
    /// The core draws it opaque, the glow at alpha 32.
    pub color: [u8; 3],
    pub solid_radius: f32,
    pub glow_radius: f32,
}

impl BeaconBeam {
    /// Pushes the beam of the block whose corner sits at `origin`: the solid
    /// core turning with the animation, then the glow around it, both their
    /// textures scrolling along it.
    pub fn push(&self, quads: &mut Vec<CustomQuad>, origin: Vec3) {
        let centre = origin + Vec3::new(0.5, 0.0, 0.5);
        let time = self.animation_time;
        let scroll = if self.height < 0 { time } else { -time };
        let shifted = scroll * 0.2 - (scroll * 0.1).floor();
        let v2 = -1.0 + (shifted - shifted.floor());
        let length = self.height as f32 * self.scale;
        let [red, green, blue] = self.color;

        let r = self.solid_radius;
        let turn = Quat::from_rotation_y((time * 2.25 - 45.0).to_radians());
        self.push_part(
            quads,
            CustomRender::BeamOpaque,
            [red, green, blue, 255],
            |point| centre + turn * point,
            [(0.0, r), (r, 0.0), (-r, 0.0), (0.0, -r)],
            [length * (0.5 / r) + v2, v2],
        );
        let g = self.glow_radius;
        self.push_part(
            quads,
            CustomRender::BeamTranslucent,
            [red, green, blue, 32],
            |point| centre + point,
            [(-g, -g), (g, -g), (-g, g), (g, g)],
            [length + v2, v2],
        );
    }

    /// `renderPart`: the four sides between the `[wn, en, ws, es]` corners,
    /// `v` running from the beam's end to its start.
    fn push_part(
        &self,
        quads: &mut Vec<CustomQuad>,
        render: CustomRender,
        color: [u8; 4],
        place: impl Fn(Vec3) -> Vec3,
        [wn, en, ws, es]: [(f32, f32); 4],
        [v1, v2]: [f32; 2],
    ) {
        let (start, end) = (self.start as f32, (self.start + self.height) as f32);
        let vertex = |y, (x, z): (f32, f32), u, v| CustomVertex {
            position: place(Vec3::new(x, y, z)).to_array(),
            uv: [u, v],
            color,
            normal: [0; 4],
            light: 0.0,
        };
        for (a, b) in [(wn, en), (es, ws), (en, es), (ws, wn)] {
            quads.push(CustomQuad {
                texture: self.texture.clone(),
                render,
                corners: [
                    vertex(end, a, 1.0, v1),
                    vertex(start, a, 1.0, v2),
                    vertex(start, b, 0.0, v2),
                    vertex(end, b, 0.0, v1),
                ],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The core's four sides and the glow's four, spanning the beam's
    /// height, the glow at alpha 32 and its texture repeating once a block.
    #[test]
    fn beam_spans_its_height() {
        let mut quads = Vec::new();
        BeaconBeam {
            texture: CustomTexture::EndGatewayBeam,
            scale: 1.0,
            animation_time: 0.0,
            start: -10,
            height: 20,
            color: [1, 2, 3],
            solid_radius: 0.15,
            glow_radius: 0.175,
        }
        .push(&mut quads, Vec3::ZERO);
        assert_eq!(quads.len(), 8);
        let glow = &quads[4];
        assert_eq!(glow.render, CustomRender::BeamTranslucent);
        assert_eq!(glow.corners[0].color, [1, 2, 3, 32]);
        assert_eq!(glow.corners[0].position[1], 10.0);
        assert_eq!(glow.corners[1].position[1], -10.0);
        assert_eq!(glow.corners[0].uv[1] - glow.corners[1].uv[1], 20.0);
    }

    /// Sections stack, the last one reaching into the sky, and the beam widens
    /// past 96 blocks.
    #[test]
    fn beacon_sections_stack_and_widen_with_distance() {
        let sections = [3, 1].map(|height| BeamSection {
            color: [255; 3],
            height,
        });
        let mut quads = Vec::new();
        push_beacon(
            &mut quads,
            &sections,
            Vec3::ZERO,
            DVec3::ZERO,
            DVec3::new(192.0, 50.0, 0.0),
            0.0,
            false,
        );
        assert_eq!(quads.len(), 16);
        assert_eq!(quads[0].corners[0].position[1], 3.0);
        assert_eq!(quads[8].corners[0].position[1], 3.0 + 2048.0);
        assert_eq!(quads[4].corners[0].position[0], 0.5 - 0.5);

        quads.clear();
        push_beacon(
            &mut quads,
            &sections,
            Vec3::ZERO,
            DVec3::ZERO,
            DVec3::new(192.0, 50.0, 0.0),
            0.0,
            true,
        );
        assert_eq!(quads[4].corners[0].position[0], 0.5 - GLOW_RADIUS);
    }
}
