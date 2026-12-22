//! Vanilla `ConduitBlockEntity.clientTick`.

use glam::{DVec3, dvec3};
use pomme_registry::builtin::BlockKind;
use pomme_registry::tags::blocks::CONDUIT_EFFECT_BLOCK;
use simdnbt::owned::NbtCompound;
use uuid::Uuid;

use crate::entity::{EntityStore, living_entity_dimensions};
use crate::particle::{ParticleStore, ServerParticleKind};
use crate::physics::movement::mth_sin;
use crate::player::is_water_block;
use crate::position::BlockPos;
use crate::world::block::BlockStateTable;
use crate::world::chunk::ChunkStore;

/// `BlockEntityTypes.CONDUIT`'s `tickCount`, rotation and shape, which the
/// client works out for itself.
#[derive(Clone, Debug, Default)]
pub struct ConduitState {
    pub tick_count: i32,
    active_rotation: f32,
    pub is_active: bool,
    pub is_hunting: bool,
    effect_blocks: Vec<BlockPos>,
    /// The entity it hunts (`Target`), which the server sends.
    target: Option<Uuid>,
}

impl ConduitState {
    const MIN_ACTIVE_SIZE: usize = 16;
    const MIN_KILL_SIZE: usize = 42;
    const ROTATION_SPEED: f32 = -0.0375;
    const SHAPE_PERIOD: i64 = 40;

    /// `ConduitBlockEntity.loadAdditional`.
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let target = nbt.int_array("Target").and_then(|ints| {
            let [a, b, c, d] = <[i32; 4]>::try_from(ints).ok()?;
            let high = (u64::from(a as u32) << 32) | u64::from(b as u32);
            let low = (u64::from(c as u32) << 32) | u64::from(d as u32);
            Some(Uuid::from_u64_pair(high, low))
        });
        Self {
            target,
            ..Self::default()
        }
    }

    /// New data over the entity already there: it keeps what its ticks made.
    pub fn keep_ticks(&mut self, old: &Self) {
        *self = Self {
            target: self.target,
            ..old.clone()
        };
    }

    /// `getActiveRotation`.
    pub fn active_rotation(&self, partial_tick: f32) -> f32 {
        (self.active_rotation + partial_tick) * Self::ROTATION_SPEED
    }

    /// `updateShape` around `center`: whether it is active, and its prismarine
    /// blocks.
    fn shape(
        center: BlockPos,
        is_water: impl Fn(BlockPos) -> bool,
        is_effect_block: impl Fn(BlockPos) -> bool,
    ) -> (bool, Vec<BlockPos>) {
        let at = |dx, dy, dz| BlockPos::new(center.x + dx, center.y + dy, center.z + dz);
        let all_water =
            (-1..=1).all(|dx| (-1..=1).all(|dy| (-1..=1).all(|dz| is_water(at(dx, dy, dz)))));
        if !all_water {
            return (false, Vec::new());
        }
        let mut blocks = Vec::new();
        for dx in -2i32..=2 {
            for dy in -2i32..=2 {
                for dz in -2i32..=2 {
                    let (ax, ay, az) = (dx.abs(), dy.abs(), dz.abs());
                    let in_frame = (dx == 0 && (ay == 2 || az == 2))
                        || (dy == 0 && (ax == 2 || az == 2))
                        || (dz == 0 && (ax == 2 || ay == 2));
                    if in_frame && is_effect_block(at(dx, dy, dz)) {
                        blocks.push(at(dx, dy, dz));
                    }
                }
            }
        }
        (blocks.len() >= Self::MIN_ACTIVE_SIZE, blocks)
    }

    /// `clientTick`, with the shape found on the ticks that look for it.
    fn tick(
        &mut self,
        pos: BlockPos,
        shape: Option<(bool, Vec<BlockPos>)>,
        target: Option<ConduitTarget>,
        mut add_particle: impl FnMut(DVec3, DVec3),
    ) {
        self.tick_count += 1;
        if let Some((active, blocks)) = shape {
            self.is_active = active;
            self.effect_blocks = blocks;
            self.is_hunting = self.effect_blocks.len() >= Self::MIN_KILL_SIZE;
        }
        self.animation_tick(pos, target, &mut add_particle);
        if self.is_active {
            self.active_rotation += 1.0;
        }
    }

    /// `animationTick`: the nautilus particles flying into the conduit from
    /// its frame, and from its target.
    fn animation_tick(
        &self,
        pos: BlockPos,
        target: Option<ConduitTarget>,
        add_particle: &mut impl FnMut(DVec3, DVec3),
    ) {
        let mut hh = f64::from(mth_sin((self.tick_count + 35) as f32 * 0.1) / 2.0 + 0.5);
        hh = (hh * hh + hh) * f64::from(0.3f32);
        let end = pos.corner() + dvec3(0.5, 1.5 + hh, 0.5);
        for block in &self.effect_blocks {
            if fastrand::i32(0..50) == 0 {
                let dx = -0.5 + fastrand::f32() + (block.x - pos.x) as f32;
                let dy = -2.0 + fastrand::f32() + (block.y - pos.y) as f32;
                let dz = -0.5 + fastrand::f32() + (block.z - pos.z) as f32;
                add_particle(end, dvec3(dx.into(), dy.into(), dz.into()));
            }
        }
        if let Some(target) = target {
            let x = (-0.5 + fastrand::f32()) * (3.0 + target.width);
            let y = -1.0 + fastrand::f32() * target.height;
            let z = (-0.5 + fastrand::f32()) * (3.0 + target.width);
            add_particle(target.eye, dvec3(x.into(), y.into(), z.into()));
        }
    }
}

/// What `animationTick` reads of the entity a conduit hunts.
#[derive(Clone, Copy)]
struct ConduitTarget {
    eye: DVec3,
    width: f32,
    height: f32,
}

impl ConduitTarget {
    fn of(entities: &EntityStore, uuid: Uuid) -> Option<Self> {
        let entity = entities
            .living
            .values()
            .find(|entity| entity.uuid == uuid)?;
        let dimensions = living_entity_dimensions(entity);
        Some(Self {
            eye: *entity.eye_position(1.0),
            width: dimensions.width,
            height: dimensions.height,
        })
    }
}

/// `Level.tickBlockEntities` for the conduits the client has.
pub fn tick_conduits(
    chunks: &mut ChunkStore,
    block_state_table: BlockStateTable,
    entities: &EntityStore,
    particles: &mut ParticleStore,
    game_time: i64,
    camera: DVec3,
) {
    for pos in chunks.block_entities.conduit_positions() {
        let shape = (game_time % ConduitState::SHAPE_PERIOD == 0).then(|| {
            let block_state = |at: BlockPos| chunks.get_block_state(at.x, at.y, at.z);
            ConduitState::shape(
                pos,
                |at| is_water_block(block_state(at), block_state_table),
                |at| {
                    block_state_table
                        .block_state_data(block_state(at))
                        .id()
                        .parse::<BlockKind>()
                        .is_ok_and(|kind| CONDUIT_EFFECT_BLOCK.contains(&kind))
                },
            )
        });
        let Some(conduit) = chunks
            .block_entities
            .get_mut(&pos)
            .and_then(|entity| entity.conduit.as_mut())
        else {
            continue;
        };
        let target = conduit
            .target
            .and_then(|uuid| ConduitTarget::of(entities, uuid));
        conduit.tick(pos, shape, target, |at, velocity| {
            particles.add_server_particle(
                ServerParticleKind::Nautilus,
                false,
                at,
                velocity,
                camera,
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::EntityKind;

    use super::*;
    use crate::entity::components::{LookDirection, Position};

    const CENTER: BlockPos = BlockPos::new(10, 64, 10);

    fn frame_blocks() -> Vec<BlockPos> {
        ConduitState::shape(CENTER, |_| true, |_| true).1
    }

    #[test]
    fn the_frame_is_the_edges_and_faces_of_the_5_cube_beyond_the_water() {
        assert_eq!(frame_blocks().len(), 42);
    }

    #[test]
    fn a_conduit_is_active_from_16_blocks_and_hunts_from_42() {
        let frame = frame_blocks();
        for (blocks, active) in [(15, false), (16, true), (42, true)] {
            let wanted = &frame[..blocks];
            let (is_active, found) =
                ConduitState::shape(CENTER, |_| true, |at| wanted.contains(&at));
            assert_eq!((is_active, found.len()), (active, blocks));
        }
    }

    #[test]
    fn one_dry_block_in_the_3_cube_leaves_it_inactive_and_empty() {
        let dry = BlockPos::new(11, 65, 9);
        assert_eq!(
            ConduitState::shape(CENTER, |at| at != dry, |_| true),
            (false, Vec::new())
        );
    }

    #[test]
    fn it_turns_only_while_active_and_hunts_with_the_full_frame() {
        let mut conduit = ConduitState::default();
        conduit.tick(CENTER, None, None, |_, _| {});
        assert_eq!(conduit.active_rotation(0.0), 0.0);
        conduit.tick(CENTER, Some((true, frame_blocks())), None, |_, _| {});
        assert!(conduit.is_hunting);
        assert_eq!(conduit.tick_count, 2);
        assert_eq!(conduit.active_rotation(0.0), -0.0375);
        conduit.tick(CENTER, Some((false, Vec::new())), None, |_, _| {});
        assert!(!conduit.is_hunting);
        assert_eq!(conduit.active_rotation(0.0), -0.0375);
    }

    #[test]
    fn its_target_is_the_uuid_in_its_data() {
        let mut nbt = NbtCompound::new();
        nbt.insert("Target", simdnbt::owned::NbtTag::IntArray(vec![1, 2, 3, 4]));
        let target = ConduitState::from_nbt(&nbt).target;
        assert_eq!(target, Some(Uuid::from_u64_pair(1 << 32 | 2, 3 << 32 | 4)));
    }

    #[test]
    fn a_big_slime_is_hunted_at_its_size() {
        let mut entities = EntityStore::new();
        let uuid = Uuid::from_u128(7);
        entities.spawn_living(
            1,
            EntityKind::Slime,
            Position::default(),
            LookDirection::default(),
            uuid,
        );
        let base = ConduitTarget::of(&entities, uuid).unwrap();
        entities.living.get_mut(&1).unwrap().slime_size = 4;
        let big = ConduitTarget::of(&entities, uuid).unwrap();
        assert_eq!(
            (big.width, big.height, big.eye.y),
            (base.width * 4.0, base.height * 4.0, base.eye.y * 4.0)
        );
        assert!(ConduitTarget::of(&entities, Uuid::nil()).is_none());
    }
}
