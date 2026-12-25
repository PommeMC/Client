//! Client-side block `animateTick` rules for redstone dust particles.
//!
//! Each rule mirrors the vanilla block's `animateTick` draw order and
//! particle spawn positions; the level context forwards spawns to the
//! particle store and applies the 32-block camera cull.

use glam::{DVec3, dvec3};
use pomme_block::BlockState;

use super::block_registry::{Block, BlockData};
use super::model::Direction;
use crate::position::BlockPos;
use crate::world::level::LevelContext;

/// `DustParticleOptions.REDSTONE` (RGB24 `0xFF0000`).
const REDSTONE_COLOR: u32 = 0x00FF_0000;

/// `RedStoneOreBlock.spawnParticles`'s `0.5625`.
const ORE_PARTICLE_OFFSET: f64 = 0.5625;

fn bool_property(level: &LevelContext<'_>, state: BlockState, key: &str) -> bool {
    level.get_block_state_data(state).properties().get(key) == Some("true")
}

fn facing(level: &LevelContext<'_>, state: BlockState) -> Direction {
    level
        .get_block_state_data(state)
        .properties()
        .get("facing")
        .and_then(Direction::from_str)
        .unwrap_or(Direction::North)
}

fn int_property(level: &LevelContext<'_>, state: BlockState, key: &str, default: i32) -> i32 {
    level
        .get_block_state_data(state)
        .properties()
        .get(key)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

/// Vanilla `RedstoneWireBlock.spawnParticlesAlongLine`.
#[allow(clippy::too_many_arguments)]
fn spawn_particles_along_line(
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
    pos: BlockPos,
    color: u32,
    first: Direction,
    second: Direction,
    min: f32,
    max: f32,
) {
    let length = max - min;
    if random.f32() >= 0.2f32 * length {
        return;
    }
    let t = min + length * random.f32();
    let [first_x, first_y, first_z] = first.offset();
    let [second_x, second_y, second_z] = second.offset();
    let offset = |first_step: i32, second_step: i32| -> f64 {
        0.5 + f64::from(0.4375f32 * first_step as f32) + f64::from(t * second_step as f32)
    };
    let spawn = DVec3::new(
        pos.x as f64 + offset(first_x, second_x),
        pos.y as f64 + offset(first_y, second_y),
        pos.z as f64 + offset(first_z, second_z),
    );
    level.add_dust_particle(spawn, color, 1.0);
}

fn wire_color(level: &LevelContext<'_>, state: BlockState) -> u32 {
    let [red, green, blue] = level.get_block_state_data(state).redstone_wire_rgb();
    let channel = |value: f32| ((value * 255.0).floor() as u32) & 0xFF;
    (channel(red) << 16) | (channel(green) << 8) | channel(blue)
}

pub(crate) struct RedstoneWireBlock {
    block_data: BlockData,
}

impl RedstoneWireBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

impl Block for RedstoneWireBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        let power = int_property(level, state, "power", 0);
        if power == 0 {
            return;
        }
        let color = wire_color(level, state);
        for direction in [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
        ] {
            let side = level
                .get_block_state_data(state)
                .properties()
                .get(direction.name())
                .unwrap_or("none");
            match side {
                "up" => {
                    spawn_particles_along_line(
                        level,
                        random,
                        pos,
                        color,
                        direction,
                        Direction::Up,
                        -0.5,
                        0.5,
                    );
                    spawn_particles_along_line(
                        level,
                        random,
                        pos,
                        color,
                        Direction::Down,
                        direction,
                        0.0,
                        0.5,
                    );
                }
                "side" => spawn_particles_along_line(
                    level,
                    random,
                    pos,
                    color,
                    Direction::Down,
                    direction,
                    0.0,
                    0.5,
                ),
                _ => spawn_particles_along_line(
                    level,
                    random,
                    pos,
                    color,
                    Direction::Down,
                    direction,
                    0.0,
                    0.3,
                ),
            }
        }
    }
}

pub(crate) struct RedstoneTorchBlock {
    block_data: BlockData,
}

impl RedstoneTorchBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

impl Block for RedstoneTorchBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        if !bool_property(level, state, "lit") {
            return;
        }
        let x = pos.x as f64 + 0.5 + (random.f64() - 0.5) * 0.2;
        let y = pos.y as f64 + 0.7 + (random.f64() - 0.5) * 0.2;
        let z = pos.z as f64 + 0.5 + (random.f64() - 0.5) * 0.2;
        level.add_dust_particle(dvec3(x, y, z), REDSTONE_COLOR, 1.0);
    }
}

pub(crate) struct RedstoneWallTorchBlock {
    block_data: BlockData,
}

impl RedstoneWallTorchBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

impl Block for RedstoneWallTorchBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        if !bool_property(level, state, "lit") {
            return;
        }
        let direction = facing(level, state).opposite();
        let [step_x, _, step_z] = direction.offset();
        let x = pos.x as f64 + 0.5 + (random.f64() - 0.5) * 0.2 + 0.27 * f64::from(step_x);
        let y = pos.y as f64 + 0.7 + (random.f64() - 0.5) * 0.2 + 0.22;
        let z = pos.z as f64 + 0.5 + (random.f64() - 0.5) * 0.2 + 0.27 * f64::from(step_z);
        level.add_dust_particle(dvec3(x, y, z), REDSTONE_COLOR, 1.0);
    }
}

pub(crate) struct RepeaterBlock {
    block_data: BlockData,
}

impl RepeaterBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

impl Block for RepeaterBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        if !bool_property(level, state, "powered") {
            return;
        }
        let direction = facing(level, state);
        let x = pos.x as f64 + 0.5 + (random.f64() - 0.5) * 0.2;
        let y = pos.y as f64 + 0.4 + (random.f64() - 0.5) * 0.2;
        let z = pos.z as f64 + 0.5 + (random.f64() - 0.5) * 0.2;
        let mut offset = -5.0f32;
        if random.bool() {
            offset = (int_property(level, state, "delay", 1) * 2 - 1) as f32;
        }
        offset /= 16.0f32;
        let [step_x, _, step_z] = direction.offset();
        let offset_x = f64::from(offset * step_x as f32);
        let offset_z = f64::from(offset * step_z as f32);
        level.add_dust_particle(dvec3(x + offset_x, y, z + offset_z), REDSTONE_COLOR, 1.0);
    }
}

pub(crate) struct LeverBlock {
    block_data: BlockData,
}

impl LeverBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

/// Vanilla `FaceAttachedHorizontalDirectionalBlock.getConnectedDirection`.
fn lever_connected_direction(level: &LevelContext<'_>, state: BlockState) -> Direction {
    match level.get_block_state_data(state).properties().get("face") {
        Some("ceiling") => Direction::Down,
        Some("floor") => Direction::Up,
        _ => facing(level, state),
    }
}

impl Block for LeverBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        random: &mut fastrand::Rng,
    ) {
        if !bool_property(level, state, "powered") || random.f32() >= 0.25 {
            return;
        }
        let facing_direction = facing(level, state).opposite();
        let connected = lever_connected_direction(level, state).opposite();
        let [facing_x, facing_y, facing_z] = facing_direction.offset();
        let [connected_x, connected_y, connected_z] = connected.offset();
        let x = pos.x as f64 + 0.5 + 0.1 * f64::from(facing_x) + 0.2 * f64::from(connected_x);
        let y = pos.y as f64 + 0.5 + 0.1 * f64::from(facing_y) + 0.2 * f64::from(connected_y);
        let z = pos.z as f64 + 0.5 + 0.1 * f64::from(facing_z) + 0.2 * f64::from(connected_z);
        level.add_dust_particle(dvec3(x, y, z), REDSTONE_COLOR, 0.5);
    }
}

pub(crate) struct RedstoneOreBlock {
    block_data: BlockData,
}

impl RedstoneOreBlock {
    pub(crate) fn new(block_data: BlockData) -> Self {
        Self { block_data }
    }
}

impl Block for RedstoneOreBlock {
    fn block_data(&self) -> &BlockData {
        &self.block_data
    }

    fn animate_tick(
        &self,
        state: BlockState,
        pos: BlockPos,
        level: &mut LevelContext<'_>,
        _random: &mut fastrand::Rng,
    ) {
        if !bool_property(level, state, "lit") {
            return;
        }
        for direction in Direction::VALUES {
            let neighbor = pos.relative(direction);
            let neighbor_state = level.get_block_state(neighbor);
            if level.get_block_state_data(neighbor_state).is_solid_render() {
                continue;
            }
            let axis = direction.axis();
            let [step_x, step_y, step_z] = direction.offset();
            let x = if axis == 0 {
                0.5 + ORE_PARTICLE_OFFSET * f64::from(step_x)
            } else {
                f64::from(level.get_random().f32())
            };
            let y = if axis == 1 {
                0.5 + ORE_PARTICLE_OFFSET * f64::from(step_y)
            } else {
                f64::from(level.get_random().f32())
            };
            let z = if axis == 2 {
                0.5 + ORE_PARTICLE_OFFSET * f64::from(step_z)
            } else {
                f64::from(level.get_random().f32())
            };
            level.add_dust_particle(
                dvec3(pos.x as f64 + x, pos.y as f64 + y, pos.z as f64 + z),
                REDSTONE_COLOR,
                1.0,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle::ParticleStore;
    use crate::world::block::BlockStateTable;
    use crate::world::block::block_registry::BlockRegistry;
    use crate::world::chunk::ChunkStore;

    fn run_at(
        registry: &BlockRegistry,
        chunks: &ChunkStore,
        store: &mut ParticleStore,
        state: BlockState,
        pos: BlockPos,
        camera: DVec3,
        random: &mut fastrand::Rng,
    ) {
        run_at_with_level_random(
            registry,
            chunks,
            store,
            state,
            pos,
            camera,
            random,
            &mut fastrand::Rng::new(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn run_at_with_level_random(
        registry: &BlockRegistry,
        chunks: &ChunkStore,
        store: &mut ParticleStore,
        state: BlockState,
        pos: BlockPos,
        camera: DVec3,
        random: &mut fastrand::Rng,
        level_random: &mut fastrand::Rng,
    ) {
        let mut level = LevelContext::new(
            chunks,
            registry.block_state_table(),
            store,
            camera,
            level_random,
        );
        registry
            .block(state)
            .animate_tick(state, pos, &mut level, random);
    }

    fn run(
        registry: &BlockRegistry,
        chunks: &ChunkStore,
        store: &mut ParticleStore,
        state: BlockState,
        pos: BlockPos,
        random: &mut fastrand::Rng,
    ) {
        let camera = pos.center();
        run_at(registry, chunks, store, state, pos, camera, random);
    }

    fn assert_red_dust(p: &crate::particle::Particle) {
        assert!(p.is_dust_for_tests());
        let color = p.color_for_tests();
        assert!((0.48 - 1e-6..=1.0 + 1e-6).contains(&color[0]), "{color:?}");
        assert_eq!((color[1], color[2]), (0.0, 0.0));
    }

    #[test]
    fn inactive_blocks_spawn_nothing_and_do_not_draw() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(4, 64, 4);
        let mut random = fastrand::Rng::with_seed(0x5EED);
        let mut level_random = fastrand::Rng::with_seed(0x600D);
        for state in [
            table.state_with("redstone_wire", &[("power", "0")]),
            table.state_with("redstone_torch", &[("lit", "false")]),
            table.state_with(
                "redstone_wall_torch",
                &[("facing", "north"), ("lit", "false")],
            ),
            table.state_with("repeater", &[("powered", "false")]),
            table.state_with("lever", &[("powered", "false")]),
            table.state_with("redstone_ore", &[("lit", "false")]),
            table.state_with("deepslate_redstone_ore", &[("lit", "false")]),
        ] {
            let state = state.unwrap();
            let before = random.get_seed();
            let level_before = level_random.get_seed();
            let mut store = ParticleStore::for_tests();
            run_at_with_level_random(
                &registry,
                &chunks,
                &mut store,
                state,
                pos,
                pos.center(),
                &mut random,
                &mut level_random,
            );
            assert!(store.pending_for_tests().is_empty());
            assert_eq!(
                random.get_seed(),
                before,
                "inactive state drew from the animate random source"
            );
            assert_eq!(
                level_random.get_seed(),
                level_before,
                "inactive state drew from the level random source"
            );
        }
    }

    #[test]
    fn wire_line_matches_vanilla_probability_geometry_and_color() {
        let table = BlockStateTable::native();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(3, 64, 5);
        let color = 0x0011_2233;
        let mut spawned = 0;
        for seed in 0..256 {
            let mut random = fastrand::Rng::with_seed(seed);
            let mut probe = random.clone();
            let mut store = ParticleStore::for_tests();
            let mut level_random = fastrand::Rng::new();
            let mut level =
                LevelContext::new(&chunks, table, &mut store, pos.center(), &mut level_random);
            spawn_particles_along_line(
                &mut level,
                &mut random,
                pos,
                color,
                Direction::Down,
                Direction::East,
                0.0,
                0.5,
            );
            let first = probe.f32();
            if first >= 0.2f32 * 0.5 {
                assert!(store.pending_for_tests().is_empty(), "seed {seed}");
                continue;
            }
            spawned += 1;
            let t = 0.0f32 + 0.5f32 * probe.f32();
            let expected = dvec3(
                pos.x as f64 + 0.5 + f64::from(t),
                pos.y as f64 + 0.5 - 0.4375,
                pos.z as f64 + 0.5,
            );
            let particles = store.pending_for_tests();
            assert_eq!(particles.len(), 1, "seed {seed}");
            let p = &particles[0];
            assert!(p.is_dust_for_tests());
            assert!((p.pos_for_tests() - expected).abs().max_element() < 1e-12);
            let rgb = p.color_for_tests();
            let base = |shift: u32| ((color >> shift) & 0xFF) as f32 / 255.0;
            for (got, base) in rgb.iter().zip([base(16), base(8), base(0)]) {
                assert!((base * 0.48 - 1e-6..=base + 1e-6).contains(got));
            }
        }
        assert!(spawned > 0, "no seeds spawned a particle");
        assert!(spawned < 256, "line probability did not reject any seed");
    }

    #[test]
    fn powered_wire_uses_the_colors_of_its_power_level() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(4, 64, 4);
        let state = table
            .state_with(
                "redstone_wire",
                &[
                    ("power", "15"),
                    ("north", "none"),
                    ("east", "none"),
                    ("south", "none"),
                    ("west", "none"),
                ],
            )
            .unwrap();
        let quantized = |channel: f32| ((channel * 255.0).floor() as u32) & 0xFF;
        let [red, green, blue] = table.block_state_data(state).redstone_wire_rgb();
        let expected_color = (quantized(red) << 16) | (quantized(green) << 8) | quantized(blue);
        let mut lit_store = ParticleStore::for_tests();
        let mut color_random = fastrand::Rng::new();
        let level = LevelContext::new(
            &chunks,
            table,
            &mut lit_store,
            pos.center(),
            &mut color_random,
        );
        assert_eq!(wire_color(&level, state), expected_color);
        let green_base = quantized(green) as f32 / 255.0;
        let mut store = ParticleStore::for_tests();
        let mut spawned = 0;
        let mut random = fastrand::Rng::with_seed(2);
        for _ in 0..512 {
            let before = store.pending_for_tests().len();
            let mut level_random = fastrand::Rng::new();
            let mut level =
                LevelContext::new(&chunks, table, &mut store, pos.center(), &mut level_random);
            registry
                .block(state)
                .animate_tick(state, pos, &mut level, &mut random);
            let particles = store.pending_for_tests();
            for p in &particles[before..] {
                spawned += 1;
                assert!(p.is_dust_for_tests());
                let color = p.color_for_tests();
                assert!((0.48 - 1e-6..=1.0 + 1e-6).contains(&color[0]));
                assert!((green_base * 0.48 - 1e-6..=green_base + 1e-6).contains(&color[1]));
                assert_eq!(color[2], 0.0);
                let at = p.pos_for_tests();
                assert!(at.x >= pos.x as f64 + 0.5 - 0.3);
                assert!(at.x <= pos.x as f64 + 0.5 + 0.3);
                assert!(at.y >= pos.y as f64 + 0.0625);
                assert!(at.y <= pos.y as f64 + 0.5 + 1e-9);
                assert!(at.z >= pos.z as f64 + 0.5 - 0.3);
                assert!(at.z <= pos.z as f64 + 0.5 + 0.3);
            }
        }
        assert!(spawned > 0, "no powered wire particles spawned");
    }

    #[test]
    fn redstone_torches_spawn_dust_at_their_tips() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(10, 64, -3);

        let state = table
            .state_with("redstone_torch", &[("lit", "true")])
            .unwrap();
        let mut random = fastrand::Rng::with_seed(0x1234);
        let mut probe = random.clone();
        let mut store = ParticleStore::for_tests();
        run(&registry, &chunks, &mut store, state, pos, &mut random);
        let expected = dvec3(
            pos.x as f64 + 0.5 + (probe.f64() - 0.5) * 0.2,
            pos.y as f64 + 0.7 + (probe.f64() - 0.5) * 0.2,
            pos.z as f64 + 0.5 + (probe.f64() - 0.5) * 0.2,
        );
        let particles = store.pending_for_tests();
        assert_eq!(particles.len(), 1);
        assert!(particles[0].pos_for_tests().abs_diff_eq(expected, 1e-12));
        assert_red_dust(&particles[0]);

        let state = table
            .state_with(
                "redstone_wall_torch",
                &[("facing", "east"), ("lit", "true")],
            )
            .unwrap();
        let mut random = fastrand::Rng::with_seed(0x5678);
        let mut probe = random.clone();
        let mut store = ParticleStore::for_tests();
        run(&registry, &chunks, &mut store, state, pos, &mut random);
        let expected = dvec3(
            pos.x as f64 + 0.5 + (probe.f64() - 0.5) * 0.2 - 0.27,
            pos.y as f64 + 0.7 + (probe.f64() - 0.5) * 0.2 + 0.22,
            pos.z as f64 + 0.5 + (probe.f64() - 0.5) * 0.2,
        );
        let particles = store.pending_for_tests();
        assert_eq!(particles.len(), 1);
        assert!(particles[0].pos_for_tests().abs_diff_eq(expected, 1e-12));
        assert_red_dust(&particles[0]);
    }

    #[test]
    fn repeaters_offset_their_dust_by_delay_and_facing() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(6, 64, 7);
        let mut saw_left = false;
        let mut saw_right = false;
        for facing in ["east", "north"] {
            let state = table
                .state_with(
                    "repeater",
                    &[("powered", "true"), ("delay", "4"), ("facing", facing)],
                )
                .unwrap();
            for seed in 0..64 {
                let mut random = fastrand::Rng::with_seed(seed);
                let mut probe = random.clone();
                let jitter_x = (probe.f64() - 0.5) * 0.2;
                let jitter_y = (probe.f64() - 0.5) * 0.2;
                let jitter_z = (probe.f64() - 0.5) * 0.2;
                let choose_delay = probe.bool();
                let mut offset = -5.0f32;
                if choose_delay {
                    offset = (4 * 2 - 1) as f32;
                }
                offset /= 16.0f32;
                let offset = f64::from(offset);
                if choose_delay {
                    saw_right = true;
                } else {
                    saw_left = true;
                }
                let mut store = ParticleStore::for_tests();
                run(&registry, &chunks, &mut store, state, pos, &mut random);
                let particles = store.pending_for_tests();
                assert_eq!(particles.len(), 1);
                let expected = if facing == "east" {
                    dvec3(
                        pos.x as f64 + 0.5 + jitter_x + offset,
                        pos.y as f64 + 0.4 + jitter_y,
                        pos.z as f64 + 0.5 + jitter_z,
                    )
                } else {
                    // North's stepZ is -1.
                    dvec3(
                        pos.x as f64 + 0.5 + jitter_x,
                        pos.y as f64 + 0.4 + jitter_y,
                        pos.z as f64 + 0.5 + jitter_z - offset,
                    )
                };
                assert!(particles[0].pos_for_tests().abs_diff_eq(expected, 1e-12));
                assert_red_dust(&particles[0]);
            }
        }
        assert!(saw_left && saw_right);
    }

    #[test]
    fn levers_spawn_small_dust_a_quarter_of_the_time_at_the_handle() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(2, 64, 2);
        let cases = [
            ("floor", "north", dvec3(0.5, 0.3, 0.6)),
            ("ceiling", "east", dvec3(0.4, 0.7, 0.5)),
            ("wall", "north", dvec3(0.5, 0.5, 0.8)),
        ];
        for (face, facing, offset) in cases {
            let state = table
                .state_with(
                    "lever",
                    &[("powered", "true"), ("face", face), ("facing", facing)],
                )
                .unwrap();
            let mut spawned = 0;
            let mut skipped = 0;
            for seed in 0..128 {
                let mut random = fastrand::Rng::with_seed(seed);
                let mut probe = random.clone();
                let should_spawn = probe.f32() < 0.25;
                let mut store = ParticleStore::for_tests();
                run(&registry, &chunks, &mut store, state, pos, &mut random);
                let particles = store.pending_for_tests();
                if should_spawn {
                    spawned += 1;
                    assert_eq!(particles.len(), 1, "{face} {facing} seed {seed}");
                    let expected = pos.corner() + offset;
                    assert!(
                        particles[0].pos_for_tests().abs_diff_eq(expected, 1e-12),
                        "{face} {facing} seed {seed}: {} vs {expected}",
                        particles[0].pos_for_tests()
                    );
                    assert_red_dust(&particles[0]);
                    let size = particles[0].size_for_tests();
                    assert!(size >= 0.1 * 0.5 * 2.0 * 0.75 * 0.5);
                    assert!(size <= 0.1 * 2.0 * 0.75 * 0.5);
                } else {
                    skipped += 1;
                    assert!(particles.is_empty());
                }
            }
            assert!(spawned > 0 && skipped > 0);
        }
    }

    fn expected_ore_positions(
        pos: BlockPos,
        seed: u64,
        directions: impl IntoIterator<Item = Direction>,
    ) -> Vec<DVec3> {
        let mut probe = fastrand::Rng::with_seed(seed);
        directions
            .into_iter()
            .map(|direction| {
                let axis = direction.axis();
                let [step_x, step_y, step_z] = direction.offset();
                let x = if axis == 0 {
                    0.5 + 0.5625 * f64::from(step_x)
                } else {
                    f64::from(probe.f32())
                };
                let y = if axis == 1 {
                    0.5 + 0.5625 * f64::from(step_y)
                } else {
                    f64::from(probe.f32())
                };
                let z = if axis == 2 {
                    0.5 + 0.5625 * f64::from(step_z)
                } else {
                    f64::from(probe.f32())
                };
                dvec3(pos.x as f64 + x, pos.y as f64 + y, pos.z as f64 + z)
            })
            .collect()
    }

    #[test]
    fn lit_redstone_ore_faces_spawn_at_each_open_neighbor() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let pos = BlockPos::new(4, 64, 4);
        let chunks = ChunkStore::with_origin_chunk();
        let state = table
            .state_with("redstone_ore", &[("lit", "true")])
            .unwrap();

        let mut random = fastrand::Rng::with_seed(0xDEAD);
        let random_before = random.get_seed();
        let mut level_random = fastrand::Rng::with_seed(0xABCD);
        let mut store = ParticleStore::for_tests();
        run_at_with_level_random(
            &registry,
            &chunks,
            &mut store,
            state,
            pos,
            pos.center(),
            &mut random,
            &mut level_random,
        );
        assert_eq!(random.get_seed(), random_before);
        let expected = expected_ore_positions(pos, 0xABCD, Direction::VALUES);
        assert_eq!(store.pending_for_tests().len(), expected.len());
        for (p, expected) in store.pending_for_tests().iter().zip(expected) {
            assert!(p.is_dust_for_tests());
            assert!(p.pos_for_tests().abs_diff_eq(expected, 1e-12));
            assert_red_dust(p);
        }

        // Solid neighbors are skipped; non-solid shapes (a slab) are not.
        let stone = table.find_state("stone", &[]);
        let slab = table.state_with("oak_slab", &[]).unwrap();
        chunks.set_block_state(4, 63, 4, stone, table);
        chunks.set_block_state(4, 65, 4, slab, table);
        let solid: Vec<_> = Direction::VALUES
            .into_iter()
            .filter(|direction| {
                let neighbor = pos.relative(*direction);
                let state = chunks.get_block_state(neighbor.x, neighbor.y, neighbor.z);
                table.block_state_data(state).is_solid_render()
            })
            .collect();
        assert_eq!(solid, vec![Direction::Down]);

        let mut random = fastrand::Rng::with_seed(0xBEEF);
        let random_before = random.get_seed();
        let mut level_random = fastrand::Rng::with_seed(0x12345);
        let mut store = ParticleStore::for_tests();
        run_at_with_level_random(
            &registry,
            &chunks,
            &mut store,
            state,
            pos,
            pos.center(),
            &mut random,
            &mut level_random,
        );
        assert_eq!(random.get_seed(), random_before);
        assert_eq!(store.pending_for_tests().len(), 5);
        let expected = expected_ore_positions(
            pos,
            0x12345,
            Direction::VALUES
                .into_iter()
                .filter(|direction| *direction != Direction::Down),
        );
        for (p, expected) in store.pending_for_tests().iter().zip(expected) {
            assert!(p.pos_for_tests().abs_diff_eq(expected, 1e-12));
        }

        let deepslate = table
            .state_with("deepslate_redstone_ore", &[("lit", "true")])
            .unwrap();
        let chunks = ChunkStore::with_origin_chunk();
        let mut store = ParticleStore::for_tests();
        let mut random = fastrand::Rng::with_seed(0x999);
        let random_before = random.get_seed();
        let mut level_random = fastrand::Rng::with_seed(7);
        run_at_with_level_random(
            &registry,
            &chunks,
            &mut store,
            deepslate,
            pos,
            pos.center(),
            &mut random,
            &mut level_random,
        );
        assert_eq!(random.get_seed(), random_before);
        assert_eq!(store.pending_for_tests().len(), 6);
    }

    #[test]
    fn registry_animate_tick_uses_the_block_at_the_world_position() {
        let registry = BlockRegistry::native();
        let table = registry.block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let pos = BlockPos::new(2, 64, 2);
        chunks.set_block_state(
            pos.x,
            pos.y,
            pos.z,
            table
                .state_with("redstone_torch", &[("lit", "true")])
                .unwrap(),
            table,
        );
        let mut store = ParticleStore::for_tests();
        let mut level_random = fastrand::Rng::new();
        let mut level =
            LevelContext::new(&chunks, table, &mut store, pos.center(), &mut level_random);
        let mut random = fastrand::Rng::with_seed(1);
        registry.animate_tick(pos, &mut level, &mut random);
        assert_eq!(store.pending_for_tests().len(), 1);

        // An unregistered stone position is a no-op.
        let pos = BlockPos::new(2, 65, 2);
        chunks.set_block_state(pos.x, pos.y, pos.z, table.find_state("stone", &[]), table);
        let before = random.get_seed();
        let mut store = ParticleStore::for_tests();
        let mut level_random = fastrand::Rng::new();
        let mut level =
            LevelContext::new(&chunks, table, &mut store, pos.center(), &mut level_random);
        registry.animate_tick(pos, &mut level, &mut random);
        assert!(store.pending_for_tests().is_empty());
        assert_eq!(random.get_seed(), before);
    }

    #[test]
    fn is_solid_render_matches_full_occluding_states() {
        let table = BlockStateTable::native();
        let solid = |name: &str| {
            let state = table.state_with(name, &[]).unwrap();
            table.block_state_data(state).is_solid_render()
        };
        assert!(solid("stone"));
        assert!(!solid("air"));
        assert!(!solid("oak_slab"));
        assert!(!solid("redstone_torch"));
        assert!(!solid("lightning_rod"));
    }
}
