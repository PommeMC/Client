//! Vanilla `TheEndPortalRenderer` and `TheEndGatewayRenderer`: the faces of
//! a portal's cube, which `AbstractEndPortalRenderer.submitCube` draws as
//! custom geometry in the portal shader.
// TODO: the gateway's beam while spawning or cooling down
// (`TheEndGatewayRenderer.submit`, `BeaconRenderer.submitBeaconBeam`).

use glam::{Vec3, vec3};
use pomme_registry::builtin::BlockEntityKind;

use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::world::block::model::Direction;

/// `BlockEntityRenderer.getViewDistance` for the portals: the gateway's 256,
/// the default 64 for the end portal. `None` for any other kind.
pub fn view_distance(kind: BlockEntityKind) -> Option<f64> {
    match kind {
        BlockEntityKind::EndPortal => Some(64.0),
        BlockEntityKind::EndGateway => Some(256.0),
        _ => None,
    }
}

/// `FaceInfo`'s corners of `direction`'s face on the unit cube, in its
/// vertex order.
fn face_corners(direction: Direction) -> [Vec3; 4] {
    match direction {
        Direction::Down => [
            vec3(0.0, 0.0, 1.0),
            vec3(0.0, 0.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            vec3(1.0, 0.0, 1.0),
        ],
        Direction::Up => [
            vec3(0.0, 1.0, 0.0),
            vec3(0.0, 1.0, 1.0),
            vec3(1.0, 1.0, 1.0),
            vec3(1.0, 1.0, 0.0),
        ],
        Direction::North => [
            vec3(1.0, 1.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            vec3(0.0, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
        ],
        Direction::South => [
            vec3(0.0, 1.0, 1.0),
            vec3(0.0, 0.0, 1.0),
            vec3(1.0, 0.0, 1.0),
            vec3(1.0, 1.0, 1.0),
        ],
        Direction::West => [
            vec3(0.0, 1.0, 0.0),
            vec3(0.0, 0.0, 0.0),
            vec3(0.0, 0.0, 1.0),
            vec3(0.0, 1.0, 1.0),
        ],
        Direction::East => [
            vec3(1.0, 1.0, 1.0),
            vec3(1.0, 0.0, 1.0),
            vec3(1.0, 0.0, 0.0),
            vec3(1.0, 1.0, 0.0),
        ],
    }
}

/// Pushes the shown faces of a portal block whose corner sits at `origin`
/// (anchor-relative). The end portal shows its top and bottom
/// (`TheEndPortalBlockEntity.shouldRenderFace`) squashed into its slab
/// (`TheEndPortalRenderer.TRANSFORMATION`); the gateway every face
/// `Block.shouldRenderFace` lets through, which `gateway_face` answers.
pub fn push_quads(
    quads: &mut Vec<CustomQuad>,
    kind: BlockEntityKind,
    origin: Vec3,
    gateway_face: impl Fn(Direction) -> bool,
) {
    let (render, translation, scale) = match kind {
        BlockEntityKind::EndPortal => (
            CustomRender::EndPortal,
            Vec3::new(0.0, 0.375, 0.0),
            Vec3::new(1.0, 0.375, 1.0),
        ),
        BlockEntityKind::EndGateway => (CustomRender::EndGateway, Vec3::ZERO, Vec3::ONE),
        _ => return,
    };
    for direction in Direction::VALUES {
        let shown = match kind {
            BlockEntityKind::EndPortal => matches!(direction, Direction::Up | Direction::Down),
            _ => gateway_face(direction),
        };
        if !shown {
            continue;
        }
        let corners = face_corners(direction).map(|corner| CustomVertex {
            position: (origin + translation + corner * scale).to_array(),
            uv: [0.0, 0.0],
            color: [255; 4],
            normal: [0; 4],
            light: 0.0,
        });
        quads.push(CustomQuad {
            texture: CustomTexture::EndSky,
            render,
            corners,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end portal's top and bottom sit at 0.375 and 0.75 of the block;
    /// the gateway asks about every face.
    #[test]
    fn portal_faces_sit_in_its_slab() {
        let mut quads = Vec::new();
        push_quads(&mut quads, BlockEntityKind::EndPortal, Vec3::ZERO, |_| true);
        let heights: Vec<f32> = quads.iter().map(|q| q.corners[0].position[1]).collect();
        assert_eq!(heights, [0.375, 0.75]);
        assert!(quads.iter().all(|q| q.render == CustomRender::EndPortal));

        quads.clear();
        push_quads(&mut quads, BlockEntityKind::EndGateway, Vec3::ZERO, |d| {
            d != Direction::Down
        });
        assert_eq!(quads.len(), 5);
        assert!(quads.iter().all(|q| q.render == CustomRender::EndGateway));
    }
}
