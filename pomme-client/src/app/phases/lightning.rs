//! Vanilla `LightningBoltRenderer.submit`: the bolt's trunk and two branches,
//! four layers of widening quads, drawn from the entity's seed.

use glam::Vec3;

use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::util::JavaRandom;

const SEGMENT_COUNT: usize = 8;
const LAYER_COUNT: i32 = 4;
const BRANCH_COUNT: i32 = 3;
const BRANCH_SEGMENT_COUNT: i32 = 3;
const TRUNK_STEP: i32 = 5;
const BRANCH_STEP: i32 = 15;
/// `BOLT_RED`, `BOLT_GREEN`, `BOLT_BLUE` and the 0.3 alpha, cut to bytes as
/// `VertexConsumer.setColor` does.
const BOLT_COLOR: [u8; 4] = [114, 114, 127, 76];
/// The side corners of a segment's four quads: the right then the left
/// corner's x and z signs (`quad`'s `rightXPositive` to `leftZPositive`).
const QUAD_SIGNS: [[bool; 4]; 4] = [
    [false, false, true, false],
    [true, false, true, true],
    [true, true, false, true],
    [false, true, false, false],
];

/// `start` and `end` are in x and z.
struct Segment {
    start: (f32, f32),
    end: (f32, f32),
    index: i32,
    top_radius: f32,
    bottom_radius: f32,
}

impl Segment {
    fn quad(&self, origin: Vec3, [right_x, right_z, left_x, left_z]: [bool; 4]) -> CustomQuad {
        let vertex =
            |(x, z): (f32, f32), y: i32, radius: f32, x_positive: bool, z_positive: bool| {
                let offset = |positive: bool| if positive { radius } else { -radius };
                CustomVertex {
                    position: (origin
                        + Vec3::new(x + offset(x_positive), y as f32, z + offset(z_positive)))
                    .to_array(),
                    uv: [0.0, 0.0],
                    color: BOLT_COLOR,
                    normal: [0; 4],
                    light: 0.0,
                }
            };
        let (bottom, top) = (self.index * 16, (self.index + 1) * 16);
        CustomQuad {
            texture: CustomTexture::White,
            render: CustomRender::Lightning,
            corners: [
                vertex(self.start, bottom, self.bottom_radius, right_x, right_z),
                vertex(self.end, top, self.top_radius, right_x, right_z),
                vertex(self.end, top, self.top_radius, left_x, left_z),
                vertex(self.start, bottom, self.bottom_radius, left_x, left_z),
            ],
        }
    }
}

/// A sideways step of up to `reach` whole blocks either way.
fn step(random: &mut JavaRandom, reach: i32) -> f32 {
    (random.next_int(reach * 2 + 1) - reach) as f32
}

pub fn push(quads: &mut Vec<CustomQuad>, origin: Vec3, seed: i64) {
    let mut x_offsets = [0.0f32; SEGMENT_COUNT];
    let mut z_offsets = [0.0f32; SEGMENT_COUNT];
    let (mut x_offset, mut z_offset) = (0.0f32, 0.0f32);
    let mut random = JavaRandom::new(seed);
    for segment in (0..SEGMENT_COUNT).rev() {
        x_offsets[segment] = x_offset;
        z_offsets[segment] = z_offset;
        x_offset += step(&mut random, TRUNK_STEP);
        z_offset += step(&mut random, TRUNK_STEP);
    }
    for layer in 0..LAYER_COUNT {
        let mut random = JavaRandom::new(seed);
        for branch in 0..BRANCH_COUNT {
            let is_trunk = branch == 0;
            let branch_start = SEGMENT_COUNT as i32 - 1 - branch;
            let branch_end = if is_trunk {
                0
            } else {
                branch_start - BRANCH_SEGMENT_COUNT + 1
            };
            let mut start = (
                x_offsets[branch_start as usize] - x_offset,
                z_offsets[branch_start as usize] - z_offset,
            );
            for index in (branch_end..=branch_start).rev() {
                let end = start;
                let reach = if is_trunk { TRUNK_STEP } else { BRANCH_STEP };
                start.0 += step(&mut random, reach);
                start.1 += step(&mut random, reach);
                let mut top_radius = 0.1 + layer as f32 * 0.2;
                let mut bottom_radius = top_radius;
                if is_trunk {
                    top_radius *= index as f32 * 0.1 + 1.0;
                    bottom_radius *= (index - 1) as f32 * 0.1 + 1.0;
                }
                let segment = Segment {
                    start,
                    end,
                    index,
                    top_radius,
                    bottom_radius,
                };
                quads.extend(QUAD_SIGNS.map(|signs| segment.quad(origin, signs)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bolt(seed: i64) -> Vec<CustomQuad> {
        let mut quads = Vec::new();
        push(&mut quads, Vec3::ZERO, seed);
        quads
    }

    #[test]
    fn a_bolt_is_four_layers_of_fourteen_segments() {
        assert_eq!(bolt(1).len(), 4 * (8 + 3 + 3) * 4);
    }

    #[test]
    fn a_bolt_stands_one_hundred_and_twenty_eight_blocks_tall() {
        let ys: Vec<f32> = bolt(7)
            .iter()
            .flat_map(|q| q.corners.map(|v| v.position[1]))
            .collect();
        assert_eq!(ys.iter().copied().fold(f32::MAX, f32::min), 0.0);
        assert_eq!(ys.iter().copied().fold(f32::MIN, f32::max), 128.0);
    }

    #[test]
    fn the_seed_shapes_the_bolt() {
        assert_eq!(bolt(42), bolt(42));
        assert_ne!(bolt(42), bolt(43));
    }
}
