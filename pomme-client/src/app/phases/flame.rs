//! Vanilla `FlameFeatureRenderer`: the flames over a burning entity, layer
//! on layer up its height, turned with the camera.

use glam::{Mat3, Mat4, Quat, Vec3};
use pomme_registry::builtin::EntityKind;

use crate::entity::dimensions::EntityDimensions;
use crate::renderer::chunk::atlas::{AtlasRegion, AtlasUVMap};
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::pack_normal;
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};

/// `Entity.displayFireAnimation`: burning, as `isOnFire` reads the shared
/// flag, and not a falling block, which never shows it.
pub fn displays_fire(kind: EntityKind, on_fire_flag: bool) -> bool {
    kind != EntityKind::FallingBlock && crate::entity::light::is_on_fire(kind, on_fire_flag)
}

/// `Mth.rotationAroundAxis(Y_AXIS, orientation)`: the camera's turn about the
/// vertical, which the flames take.
fn camera_yaw(orientation: Mat3) -> Quat {
    let rotation = Quat::from_mat3(&orientation);
    Quat::from_xyzw(0.0, rotation.y, 0.0, rotation.w).normalize()
}

/// What a frame's flames share: `ModelBakery.FIRE_0` and `FIRE_1` on the
/// blocks atlas, and the camera's turn about the vertical.
#[derive(Clone, Copy)]
pub struct Flames {
    sprites: [AtlasRegion; 2],
    yaw: Quat,
}

impl Flames {
    pub fn new(atlas: &AtlasUVMap, camera_orientation: Mat3) -> Self {
        Self {
            sprites: [atlas.get_region("fire_0"), atlas.get_region("fire_1")],
            yaw: camera_yaw(camera_orientation),
        }
    }

    /// `FlameFeatureRenderer.prepare` for an entity of `size` at `relative`
    /// (anchor-relative), lit by its `light` with the block light full.
    pub fn push(
        &self,
        quads: &mut Vec<CustomQuad>,
        relative: Vec3,
        size: EntityDimensions,
        light: LightLevels,
    ) {
        let scale = size.width * 1.4;
        let mut h = size.height / scale;
        let pose = Mat4::from_translation(relative)
            * Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_quat(self.yaw)
            * Mat4::from_translation(Vec3::new(0.0, 0.0, 0.3 - (h as i32) as f32 * 0.02));
        let normal = pack_normal(Vec3::Y);
        let light = LightLevels::new(light.sky(), 15).lane();
        let (mut r, mut yo, mut zo) = (0.5_f32, 0.0_f32, 0.0_f32);
        let mut layer = 0;
        while h > 0.0 {
            let sprite = self.sprites[layer % 2];
            let (mut u0, v0, mut u1, v1) = (sprite.u_min, sprite.v_min, sprite.u_max, sprite.v_max);
            if layer / 2 % 2 == 0 {
                std::mem::swap(&mut u0, &mut u1);
            }
            let vertex = |x: f32, y: f32, u: f32, v: f32| CustomVertex {
                position: pose.transform_point3(Vec3::new(x, y, zo)).into(),
                uv: [u, v],
                color: [255; 4],
                normal,
                light,
            };
            quads.push(CustomQuad {
                texture: CustomTexture::BlockAtlas,
                render: CustomRender::Cutout,
                corners: [
                    vertex(-r, -yo, u1, v1),
                    vertex(r, -yo, u0, v1),
                    vertex(r, 1.4 - yo, u0, v0),
                    vertex(-r, 1.4 - yo, u1, v0),
                ],
            });
            h -= 0.45;
            yo -= 0.45;
            r *= 0.9;
            zo -= 0.03;
            layer += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flames(width: f32, height: f32) -> Vec<CustomQuad> {
        let mut quads = Vec::new();
        let flames = Flames {
            sprites: [AtlasRegion::UNIT; 2],
            yaw: Quat::IDENTITY,
        };
        flames.push(
            &mut quads,
            Vec3::ZERO,
            EntityDimensions::scalable(width, height),
            LightLevels::new(7, 0),
        );
        quads
    }

    #[test]
    fn the_flames_stack_up_the_entity_shrinking_as_they_go() {
        // A zombie: 0.6 wide, so 0.84 a layer, 1.95 tall: 2.32 high, 6 layers.
        let quads = flames(0.6, 1.95);
        assert_eq!(quads.len(), 6);
        let width = |q: &CustomQuad| q.corners[1].position[0] - q.corners[0].position[0];
        assert!((width(&quads[0]) - 0.84).abs() < 1e-5);
        assert!((width(&quads[1]) - 0.84 * 0.9).abs() < 1e-5);
        // Each layer rises 0.45 of the scaled height and steps 0.03 back.
        let base = |q: &CustomQuad| q.corners[0].position;
        assert!((base(&quads[1])[1] - base(&quads[0])[1] - 0.45 * 0.84).abs() < 1e-5);
        assert!((base(&quads[0])[2] - base(&quads[1])[2] - 0.03 * 0.84).abs() < 1e-5);
        assert!(
            quads
                .iter()
                .all(|q| q.corners[0].light == LightLevels::new(7, 15).lane())
        );
    }

    #[test]
    fn a_falling_block_and_the_fire_immune_never_show_fire() {
        assert!(displays_fire(EntityKind::Zombie, true));
        assert!(!displays_fire(EntityKind::Zombie, false));
        assert!(!displays_fire(EntityKind::FallingBlock, true));
        assert!(!displays_fire(EntityKind::Blaze, true));
    }

    #[test]
    fn the_flames_turn_with_the_camera_yaw_alone() {
        let orientation = Mat3::from_rotation_y(0.7) * Mat3::from_rotation_x(-0.4);
        let yaw = camera_yaw(orientation);
        assert!(yaw.angle_between(Quat::from_rotation_y(0.7)) < 1e-5);
    }
}
