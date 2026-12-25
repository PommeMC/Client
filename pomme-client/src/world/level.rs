//! Conceptual equivalent to Vanilla ClientLevel/Level.  Provides access to
//! resources other game systems need, without exposing internals of GameState
//! generally.
use glam::DVec3;
use pomme_block::BlockState;

use super::block::block_registry::BlockRegistry;
use super::block::{BlockStateData, BlockStateTable};
use super::chunk::ChunkStore;
use crate::particle::ParticleStore;
use crate::position::BlockPos;

/// World services for a block callback; never retains a chunk snapshot.
pub struct LevelContext<'a> {
    chunks: &'a ChunkStore,
    block_state_table: BlockStateTable,
    particle_store: &'a mut ParticleStore,
    camera_pos: DVec3,
    level_random: &'a mut fastrand::Rng,
}

impl<'a> LevelContext<'a> {
    pub(crate) fn new(
        chunks: &'a ChunkStore,
        block_state_table: BlockStateTable,
        particle_store: &'a mut ParticleStore,
        camera_pos: DVec3,
        level_random: &'a mut fastrand::Rng,
    ) -> Self {
        Self {
            chunks,
            block_state_table,
            particle_store,
            camera_pos,
            level_random,
        }
    }

    /// Missing chunks and positions outside the dimension height read as air.
    pub fn get_block_state(&self, pos: BlockPos) -> BlockState {
        self.chunks.get_block_state(pos.x, pos.y, pos.z)
    }

    /// Vanilla `Level.getRandom()`.
    pub(crate) fn get_random(&mut self) -> &mut fastrand::Rng {
        self.level_random
    }

    /// State metadata for a state read from this level.
    pub(crate) fn get_block_state_data(&self, state: BlockState) -> &'static BlockStateData {
        self.block_state_table.block_state_data(state)
    }

    /// Vanilla `Level.addParticle` of a `minecraft:dust` particle.
    pub(crate) fn add_dust_particle(&mut self, pos: DVec3, color_rgb: u32, scale: f32) {
        self.particle_store
            .add_dust_particle(pos, color_rgb, scale, self.camera_pos);
    }
}

/// Owns persistent level randomness for world animation.
/// Block rules, session protocol bindings and chunks remain externally owned.
pub struct LevelRuntime {
    // Preserve vanilla's distribution and draw order, not its seeded sequence.
    animation_rng: fastrand::Rng,
}

impl LevelRuntime {
    pub(crate) fn new() -> Self {
        Self {
            animation_rng: fastrand::Rng::new(),
        }
    }

    /// Vanilla `ClientLevel.animateTick`, called once per simulation tick.
    // TODO: vanilla gates this on `!pause && isLevelRunningNormally()`, as it
    // does the particle tick.
    pub(crate) fn animate_tick(
        &mut self,
        block_registry: &BlockRegistry,
        chunks: &ChunkStore,
        particle_store: &mut ParticleStore,
        player_pos: DVec3,
        camera_pos: DVec3,
    ) {
        let mut level = LevelContext::new(
            chunks,
            block_registry.block_state_table(),
            particle_store,
            camera_pos,
            &mut self.animation_rng,
        );
        animate_tick_with_draw(block_registry, player_pos, &mut level, fastrand::Rng::new());
    }
}

/// Own the effect stream for this pass; all sampled callbacks borrow it.
// TODO: the rest of `doAnimateTick`: the fluid's `animateTick` and drip
// particles, the creative marker particle and the ambient particles.
fn animate_tick_with_draw(
    block_registry: &BlockRegistry,
    player_pos: DVec3,
    level: &mut LevelContext<'_>,
    mut random: fastrand::Rng,
) {
    sample_animation_blocks(
        player_pos,
        level,
        |level, radius| level.get_random().i32(0..radius),
        |level, pos| block_registry.animate_tick(pos, level, &mut random),
    );
}

/// Each bounded draw is in `0..radius`; preserve vanilla's radius and XYZ
/// order.
fn sample_animation_blocks<C>(
    player_pos: DVec3,
    context: &mut C,
    mut next: impl FnMut(&mut C, i32) -> i32,
    mut sample: impl FnMut(&mut C, BlockPos),
) {
    let center = BlockPos::new(
        player_pos.x.floor() as i32,
        player_pos.y.floor() as i32,
        player_pos.z.floor() as i32,
    );
    for _ in 0..667 {
        for radius in [16, 32] {
            let x1 = next(context, radius);
            let x2 = next(context, radius);
            let y1 = next(context, radius);
            let y2 = next(context, radius);
            let z1 = next(context, radius);
            let z2 = next(context, radius);
            let x = center.x + x1 - x2;
            let y = center.y + y1 - y2;
            let z = center.z + z1 - z2;
            sample(context, BlockPos::new(x, y, z));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_follow_vanilla_draw_order() {
        let mut radii = Vec::new();
        let mut samples = Vec::new();
        sample_animation_blocks(
            DVec3::new(10.5, 64.0, -3.5),
            &mut (),
            |_, radius| {
                radii.push(radius);
                radii.len() as i32 % radius
            },
            |_, pos| samples.push(pos),
        );
        assert_eq!(samples.len(), 667 * 2);
        // Each sample draws x, y, then z, two draws apiece, at radius 16 then
        // 32.
        assert_eq!(radii.len(), samples.len() * 6);
        for (i, sample) in radii.chunks(6).enumerate() {
            let radius = if i % 2 == 0 { 16 } else { 32 };
            assert!(
                sample.iter().all(|&r| r == radius),
                "sample {i}: {sample:?}"
            );
        }
        assert_eq!(
            samples[0],
            BlockPos::new(10 + 1 - 2, 64 + 3 - 4, -4 + 5 - 6)
        );
    }
}
