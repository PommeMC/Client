use glam::{DVec3, dvec3};
use pomme_block::BlockState;

use super::model::Direction;
use super::{BlockStateTable, BlockTags, Fluid, FluidKind};

/// `Direction.Plane.HORIZONTAL` order.
const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// Vanilla `FlowingFluid.getFlow`: the direction `fluid` at `pos` runs in,
/// normalized, or zero for still fluid. `state_at` reads the world around it.
pub(crate) fn fluid_flow(
    state_at: impl Fn(i32, i32, i32) -> BlockState,
    table: BlockStateTable,
    tags: &BlockTags,
    fluid: Fluid,
    [x, y, z]: [i32; 3],
) -> DVec3 {
    let affects_flow = |f: Fluid| f.kind == FluidKind::Empty || f.kind == fluid.kind;
    let own_height = fluid.height();
    let (mut flow_x, mut flow_z) = (0.0_f64, 0.0_f64);
    for direction in HORIZONTAL {
        let [dx, _, dz] = direction.offset();
        let (nx, nz) = (x + dx, z + dz);
        let neighbor = table.block_state_data(state_at(nx, y, nz));
        let neighbor_fluid = neighbor.fluid();
        if !affects_flow(neighbor_fluid) {
            continue;
        }
        let mut neighbor_height = neighbor_fluid.height();
        let mut distance = 0.0_f32;
        if neighbor_height == 0.0 {
            let below_fluid = table.block_state_data(state_at(nx, y - 1, nz)).fluid();
            if !tags.contains("minecraft:blocks_fluid_flow", neighbor.id())
                && affects_flow(below_fluid)
                && {
                    neighbor_height = below_fluid.height();
                    neighbor_height > 0.0
                }
            {
                distance = own_height - (neighbor_height - 0.888_888_9_f32);
            }
        } else if neighbor_height > 0.0 {
            distance = own_height - neighbor_height;
        }
        if distance != 0.0 {
            flow_x += f64::from(dx as f32 * distance);
            flow_z += f64::from(dz as f32 * distance);
        }
    }
    let mut flow = dvec3(flow_x, 0.0, flow_z);
    if fluid.falling {
        for direction in HORIZONTAL {
            let [dx, _, dz] = direction.offset();
            // `isSolidFace`, which tests the neighbour's face on `direction`.
            let solid_face = |by| {
                let data = table.block_state_data(state_at(x + dx, by, z + dz));
                data.fluid().kind != fluid.kind
                    && !matches!(data.id(), "ice" | "frosted_ice")
                    && data.is_full_face_sturdy(direction) == Some(true)
            };
            if solid_face(y) || solid_face(y + 1) {
                flow = crate::util::java_normalize(flow) + dvec3(0.0, -6.0, 0.0);
                break;
            }
        }
    }
    crate::util::java_normalize(flow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk::ChunkStore;

    fn flow_at(chunks: &ChunkStore, tags: &BlockTags, pos: [i32; 3]) -> DVec3 {
        let table = BlockStateTable::native();
        let fluid = table
            .block_state_data(chunks.get_block_state(pos[0], pos[1], pos[2]))
            .fluid();
        fluid_flow(
            |x, y, z| chunks.get_block_state(x, y, z),
            table,
            tags,
            fluid,
            pos,
        )
    }

    fn water(level: &str) -> BlockState {
        BlockStateTable::native().find_state("water", &[("level", level)])
    }

    #[test]
    fn water_flow_is_zero_across_equal_source_levels() {
        let chunks = ChunkStore::with_origin_chunk();
        for (x, z) in [(8, 8), (8, 7), (9, 8), (8, 9), (7, 8)] {
            chunks.set_block_state(x, 64, z, water("0"), BlockStateTable::native());
        }
        assert_eq!(
            flow_at(&chunks, BlockTags::empty(), [8, 64, 8]),
            DVec3::ZERO
        );
    }

    #[test]
    fn water_flow_points_toward_lower_neighbor() {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        for (x, z) in [(8, 8), (8, 7), (8, 9), (7, 8)] {
            chunks.set_block_state(x, 64, z, water("0"), table);
        }
        chunks.set_block_state(9, 64, 8, water("1"), table);
        assert_eq!(flow_at(&chunks, BlockTags::empty(), [8, 64, 8]), DVec3::X);
    }

    #[test]
    fn falling_water_next_to_sturdy_wall_pulls_downward() {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        chunks.set_block_state(8, 64, 8, water("8"), table);
        chunks.set_block_state(9, 64, 8, table.find_state("stone", &[]), table);
        assert_eq!(
            flow_at(&chunks, BlockTags::empty(), [8, 64, 8]),
            DVec3::NEG_Y
        );
    }

    /// A drop beside the water pulls the flow toward it, unless the block
    /// over the drop is in `blocks_fluid_flow`, as a sign is without having
    /// any collision.
    #[test]
    fn a_drop_pulls_the_flow_unless_its_block_stops_fluid() {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        chunks.set_block_state(8, 64, 8, water("0"), table);
        chunks.set_block_state(9, 63, 8, water("0"), table);
        assert_eq!(flow_at(&chunks, BlockTags::empty(), [8, 64, 8]), DVec3::X);

        let sign = table.find_state(
            "oak_wall_sign",
            &[("facing", "east"), ("waterlogged", "false")],
        );
        chunks.set_block_state(9, 64, 8, sign, table);
        assert_eq!(flow_at(&chunks, BlockTags::empty(), [8, 64, 8]), DVec3::X);
        let tags =
            super::super::block_tags_for_test(table, &[("blocks_fluid_flow", &["oak_wall_sign"])]);
        assert_eq!(flow_at(&chunks, &tags, [8, 64, 8]), DVec3::ZERO);
    }
}
