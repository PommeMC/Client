//! Block `animateTick` rules, selected by name in
//! [`super::block_registry::BlockFactory`].

use glam::{DVec3, dvec3};

use super::BlockStateData;
use super::model::Direction;
use crate::particle::ServerParticleKind;
use crate::position::BlockPos;
use crate::world::level::LevelContext;

pub(super) type AnimateTick =
    fn(&BlockStateData, BlockPos, &mut LevelContext<'_>, &mut fastrand::Rng);

fn is_set(data: &BlockStateData, key: &str) -> bool {
    data.properties().get(key) == Some("true")
}

/// A point within 0.1 an axis of `height` up the block's middle.
fn jittered(pos: BlockPos, height: f64, random: &mut fastrand::Rng) -> DVec3 {
    let mut jitter = || (random.f64() - 0.5) * 0.2;
    pos.corner() + dvec3(0.5 + jitter(), height + jitter(), 0.5 + jitter())
}

/// Vanilla `RedstoneWireBlock.animateTick`.
pub(super) fn redstone_wire(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    let props = data.properties();
    if props.get("power") == Some("0") {
        return;
    }
    let dust = ServerParticleKind::Dust {
        color: wire_color(data),
        scale: 1.0,
    };
    let mut spawn_along_line = |side: Direction, along: Direction, from: f32, to: f32| {
        let span = to - from;
        if random.f32() >= 0.2 * span {
            return;
        }
        let on_line = from + span * random.f32();
        let offset = side.step() * 0.4375 + along.step() * f64::from(on_line);
        level.add_particle(dust, pos.center() + offset);
    };
    for horizontal in Direction::HORIZONTAL {
        let connection = props.get(horizontal.name());
        if connection == Some("up") {
            spawn_along_line(horizontal, Direction::Up, -0.5, 0.5);
        }
        let reach = if connection == Some("none") { 0.3 } else { 0.5 };
        spawn_along_line(Direction::Down, horizontal, 0.0, reach);
    }
}

/// `ARGB.colorFromFloat`, which floors each channel.
fn wire_color(data: &BlockStateData) -> i32 {
    let [red, green, blue] = data.redstone_wire_rgb().map(|c| (c * 255.0) as i32);
    red << 16 | green << 8 | blue
}

/// Vanilla `RedstoneTorchBlock.animateTick`.
pub(super) fn redstone_torch(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    if is_set(data, "lit") {
        level.add_particle(ServerParticleKind::REDSTONE, jittered(pos, 0.7, random));
    }
}

/// Vanilla `RedstoneWallTorchBlock.animateTick`.
pub(super) fn redstone_wall_torch(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    if let Some(facing) = data.facing()
        && is_set(data, "lit")
    {
        let lean = facing.opposite().step() * 0.27 + DVec3::Y * 0.22;
        level.add_particle(
            ServerParticleKind::REDSTONE,
            jittered(pos, 0.7, random) + lean,
        );
    }
}

/// Vanilla `RepeaterBlock.animateTick`.
pub(super) fn repeater(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    let delay = data
        .properties()
        .get("delay")
        .and_then(|d| d.parse::<f64>().ok());
    if let (Some(facing), Some(delay)) = (data.facing(), delay)
        && is_set(data, "powered")
    {
        let at = jittered(pos, 0.4, random);
        let pixels = if random.bool() {
            delay * 2.0 - 1.0
        } else {
            -5.0
        };
        level.add_particle(
            ServerParticleKind::REDSTONE,
            at + facing.step() * (pixels / 16.0),
        );
    }
}

/// Vanilla `LeverBlock.animateTick`.
pub(super) fn lever(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    random: &mut fastrand::Rng,
) {
    if let Some(facing) = data.facing()
        && is_set(data, "powered")
        && random.f32() < 0.25
    {
        // `FaceAttachedHorizontalDirectionalBlock.getConnectedDirection`.
        let connected = match data.properties().get("face") {
            Some("ceiling") => Direction::Down,
            Some("floor") => Direction::Up,
            _ => facing,
        };
        let dust = ServerParticleKind::redstone_dust(0.5);
        let offset = facing.opposite().step() * 0.1 + connected.opposite().step() * 0.2;
        level.add_particle(dust, pos.center() + offset);
    }
}

/// Vanilla `RedStoneOreBlock.animateTick`, which draws from the level's
/// random instead of the one it is handed.
pub(super) fn redstone_ore(
    data: &BlockStateData,
    pos: BlockPos,
    level: &mut LevelContext<'_>,
    _random: &mut fastrand::Rng,
) {
    if !is_set(data, "lit") {
        return;
    }
    for direction in Direction::VALUES {
        let neighbor = level.get_block_state(pos.relative(direction));
        if level.get_block_state_data(neighbor).is_solid_render() {
            continue;
        }
        let mut offset = direction.step() * 0.5625 + 0.5;
        for axis in (0..3).filter(|&axis| axis != direction.axis()) {
            offset[axis] = f64::from(level.get_random().f32());
        }
        level.add_particle(ServerParticleKind::REDSTONE, pos.corner() + offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle::ParticleStore;
    use crate::world::block::BlockStateTable;
    use crate::world::block::block_registry::BlockRegistry;
    use crate::world::chunk::ChunkStore;

    const POS: BlockPos = BlockPos::new(4, 64, 4);

    struct Spawned {
        offset: DVec3,
        color: [f32; 3],
        size: f32,
    }

    fn tick(
        registry: &BlockRegistry,
        chunks: &ChunkStore,
        random: &mut fastrand::Rng,
        level_random: &mut fastrand::Rng,
    ) -> Vec<Spawned> {
        let mut store = ParticleStore::for_tests();
        let mut level = LevelContext::new(
            chunks,
            registry.block_state_table(),
            &mut store,
            POS.center(),
            level_random,
        );
        registry.animate_tick(POS, &mut level, random);
        store
            .pending_dust()
            .map(|(pos, color, size)| Spawned {
                offset: pos - POS.corner(),
                color,
                size,
            })
            .collect()
    }

    fn place(registry: &BlockRegistry, name: &str, props: &[(&str, &str)]) -> ChunkStore {
        let chunks = ChunkStore::with_origin_chunk();
        set(registry, &chunks, POS, name, props);
        chunks
    }

    fn set(
        registry: &BlockRegistry,
        chunks: &ChunkStore,
        pos: BlockPos,
        name: &str,
        props: &[(&str, &str)],
    ) {
        let table = registry.block_state_table();
        let state = table.state_with(name, props).unwrap();
        chunks.set_block_state(pos.x, pos.y, pos.z, state, table);
    }

    fn tick_seeds(
        registry: &BlockRegistry,
        name: &str,
        props: &[(&str, &str)],
        runs: u64,
    ) -> Vec<Spawned> {
        let chunks = place(registry, name, props);
        let mut level_random = fastrand::Rng::with_seed(0);
        (0..runs)
            .flat_map(|seed| {
                let mut random = fastrand::Rng::with_seed(seed);
                tick(registry, &chunks, &mut random, &mut level_random)
            })
            .collect()
    }

    fn assert_within(spawned: &[Spawned], center: DVec3, reach: DVec3) {
        for p in spawned {
            let off = (p.offset - center).abs();
            assert!(off.cmple(reach + 1e-6).all(), "{} vs {center}", p.offset);
        }
    }

    #[test]
    fn inactive_blocks_spawn_nothing_and_do_not_draw() {
        let registry = BlockRegistry::native();
        for (name, off) in [
            ("stone", None),
            ("redstone_wire", Some(("power", "0"))),
            ("redstone_torch", Some(("lit", "false"))),
            ("redstone_wall_torch", Some(("lit", "false"))),
            ("repeater", Some(("powered", "false"))),
            ("lever", Some(("powered", "false"))),
            ("redstone_ore", Some(("lit", "false"))),
            ("deepslate_redstone_ore", Some(("lit", "false"))),
        ] {
            let chunks = place(&registry, name, off.as_slice());
            let mut random = fastrand::Rng::with_seed(1);
            let mut level_random = fastrand::Rng::with_seed(2);
            let spawned = tick(&registry, &chunks, &mut random, &mut level_random);
            assert!(spawned.is_empty(), "{name}");
            assert_eq!(random, fastrand::Rng::with_seed(1), "{name}");
            assert_eq!(level_random, fastrand::Rng::with_seed(2), "{name}");
        }
    }

    /// `RedstoneWireBlock.COLORS`, worked out from the 26.3 source.
    #[test]
    fn wire_color_follows_its_power() {
        let table = BlockStateTable::native();
        let colors = [
            0x4C0000, 0x700000, 0x7A0000, 0x840000, 0x8E0000, 0x990000, 0xA30000, 0xAD0000,
            0xB70000, 0xC10000, 0xCC0000, 0xD60000, 0xE00000, 0xEA0600, 0xF41B00, 0xFF3200,
        ];
        for (power, color) in colors.into_iter().enumerate() {
            let power = power.to_string();
            let state = table
                .state_with("redstone_wire", &[("power", &power)])
                .unwrap();
            let got = wire_color(table.block_state_data(state));
            assert_eq!(got, color, "power {power}: {got:#08x}");
        }
    }

    /// Each connection's line on the floor and, for `up`, on the wall, with
    /// how many of 4000 ticks should spawn on it.
    #[test]
    fn wire_dust_lies_along_its_connections() {
        let registry = BlockRegistry::native();
        for (direction, name) in Direction::HORIZONTAL.map(|d| (d, d.name())) {
            for (connection, reach, on_wall) in [
                ("none", 0.3, false),
                ("side", 0.5, false),
                ("up", 0.5, true),
            ] {
                let mut props = vec![("power", "15")];
                for other in Direction::HORIZONTAL.map(Direction::name) {
                    props.push((other, if other == name { connection } else { "none" }));
                }
                let spawned = tick_seeds(&registry, "redstone_wire", &props, 4000);
                let (mut floor, mut wall) = (0, 0);
                for p in &spawned {
                    let offset = p.offset - 0.5;
                    let along = offset.dot(direction.step());
                    if (offset.y + 0.4375).abs() < 1e-9 {
                        assert!(along <= reach + 1e-6, "{name} {connection}: {offset}");
                        floor += i32::from(along > 0.0);
                    } else {
                        assert!(on_wall && offset.y.abs() <= 0.5, "{name}: {offset}");
                        assert!((along - 0.4375).abs() < 1e-9, "{name}: {offset}");
                        wall += 1;
                    }
                }
                let near = |got: i32, chance: f64| {
                    let want = 4000.0 * chance;
                    (f64::from(got) - want).abs() < want * 0.25
                };
                assert!(near(floor, 0.2 * reach), "{name} {connection}: {floor}");
                assert!(!on_wall || near(wall, 0.2), "{name} {connection}: {wall}");
            }
        }
    }

    #[test]
    fn torches_spawn_red_dust_at_their_tips() {
        let registry = BlockRegistry::native();
        let jitter = DVec3::splat(0.1);
        let spawned = tick_seeds(&registry, "redstone_torch", &[("lit", "true")], 64);
        assert_eq!(spawned.len(), 64);
        assert_within(&spawned, dvec3(0.5, 0.7, 0.5), jitter);
        for p in &spawned {
            assert!(p.color[0] >= 0.47 && p.color[1..] == [0.0, 0.0]);
        }
        for (facing, tip) in [
            ("north", dvec3(0.5, 0.92, 0.77)),
            ("south", dvec3(0.5, 0.92, 0.23)),
            ("west", dvec3(0.77, 0.92, 0.5)),
            ("east", dvec3(0.23, 0.92, 0.5)),
        ] {
            let props = [("facing", facing), ("lit", "true")];
            let spawned = tick_seeds(&registry, "redstone_wall_torch", &props, 64);
            assert_eq!(spawned.len(), 64);
            assert_within(&spawned, tip, jitter);
        }
    }

    /// Half the dust is at the fixed torch, 5 pixels behind the middle, and
    /// half at the sliding one, 1 to 7 pixels ahead by delay.
    #[test]
    fn repeater_dust_is_at_either_torch() {
        let registry = BlockRegistry::native();
        for facing in Direction::HORIZONTAL {
            for (delay, pixels) in [("1", 1.0), ("2", 3.0), ("3", 5.0), ("4", 7.0)] {
                let props = [
                    ("facing", facing.name()),
                    ("delay", delay),
                    ("powered", "true"),
                ];
                let spawned = tick_seeds(&registry, "repeater", &props, 200);
                assert_eq!(spawned.len(), 200);
                let (sliding, fixed): (Vec<_>, Vec<_>) = spawned
                    .into_iter()
                    .partition(|p| (p.offset - 0.5).dot(facing.step()) > -0.125);
                assert!(sliding.len() > 60 && fixed.len() > 60);
                let middle = dvec3(0.5, 0.4, 0.5);
                let torch = |pixels: f64| middle + facing.step() * (pixels / 16.0);
                assert_within(&sliding, torch(pixels), DVec3::splat(0.1));
                assert_within(&fixed, torch(-5.0), DVec3::splat(0.1));
            }
        }
    }

    #[test]
    fn levers_spawn_small_dust_a_quarter_of_the_time_at_the_handle() {
        let registry = BlockRegistry::native();
        for (face, facing, at) in [
            ("floor", "north", dvec3(0.5, 0.3, 0.6)),
            ("floor", "south", dvec3(0.5, 0.3, 0.4)),
            ("floor", "west", dvec3(0.6, 0.3, 0.5)),
            ("floor", "east", dvec3(0.4, 0.3, 0.5)),
            ("ceiling", "north", dvec3(0.5, 0.7, 0.6)),
            ("ceiling", "south", dvec3(0.5, 0.7, 0.4)),
            ("ceiling", "west", dvec3(0.6, 0.7, 0.5)),
            ("ceiling", "east", dvec3(0.4, 0.7, 0.5)),
            ("wall", "north", dvec3(0.5, 0.5, 0.8)),
            ("wall", "south", dvec3(0.5, 0.5, 0.2)),
            ("wall", "west", dvec3(0.8, 0.5, 0.5)),
            ("wall", "east", dvec3(0.2, 0.5, 0.5)),
        ] {
            let props = [("face", face), ("facing", facing), ("powered", "true")];
            let spawned = tick_seeds(&registry, "lever", &props, 1000);
            assert!((190..=310).contains(&spawned.len()), "{}", spawned.len());
            assert_within(&spawned, at, DVec3::ZERO);
            assert!(spawned.iter().all(|p| p.size <= 0.1 * 2.0 * 0.75 * 0.5));
        }
    }

    #[test]
    fn lit_ore_spawns_off_each_face_a_solid_block_does_not_cover() {
        let registry = BlockRegistry::native();
        for ore in ["redstone_ore", "deepslate_redstone_ore"] {
            let chunks = place(&registry, ore, &[("lit", "true")]);
            let mut random = fastrand::Rng::with_seed(1);
            let mut level_random = fastrand::Rng::with_seed(2);
            let mut faces = || {
                let spawned = tick(&registry, &chunks, &mut random, &mut level_random);
                assert_eq!(random, fastrand::Rng::with_seed(1));
                spawned
                    .iter()
                    .map(|p| {
                        Direction::VALUES
                            .into_iter()
                            .find(|d| ((p.offset - 0.5).dot(d.step()) - 0.5625).abs() < 1e-9)
                            .expect("dust off a face")
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(faces(), Direction::VALUES);

            for (side, name) in [
                (Direction::Up, "oak_slab"),
                (Direction::Down, "stone"),
                (Direction::West, "soul_sand"),
            ] {
                set(&registry, &chunks, POS.relative(side), name, &[]);
            }
            assert_eq!(
                faces(),
                [
                    Direction::Up,
                    Direction::North,
                    Direction::South,
                    Direction::East
                ]
            );
        }
    }
}
