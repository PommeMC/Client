//! The breeze's client tick from `Breeze.tick`: its ground and jump-trail
//! block particles and the whirl it plays locally.

use glam::DVec3;
use pomme_block::BlockState;
use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, SoundRef};
use crate::entity::breeze::JUMP_TRAIL_PARTICLES_AMOUNT;
use crate::physics::collision::CollisionWorld;
use crate::physics::movement::on_pos_of;
use crate::position::BlockPos;

/// `getOnPos`' nudge below the feet.
const ON_POS_OFFSET: f32 = 1.0e-5;
/// `emitJumpTrailParticles`' lift above the feet.
const JUMP_TRAIL_LIFT: f64 = 0.1f32 as f64;

/// `getInBlockState`, or `getBlockStateOn` while that is air.
// TODO: a remote mob's `mainSupportingBlockPos`, which `getOnPos` prefers.
fn ground_state(game: &GameState, feet: DVec3) -> BlockState {
    let state = |pos: BlockPos| game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
    let in_block = state(BlockPos::containing(feet));
    if !game.block_registry.block_state_data(in_block).is_air() {
        return in_block;
    }
    let world = CollisionWorld::new(&game.chunk_store, game.block_registry.block_state_table());
    state(on_pos_of(
        feet,
        None,
        world,
        game.block_registry.tags(),
        ON_POS_OFFSET,
    ))
}

fn add_block_particles(
    game: &mut GameState,
    pos: DVec3,
    state: BlockState,
    amount: u32,
    camera_pos: DVec3,
) {
    for _ in 0..amount {
        game.particle_store.add_block_particle(
            pos,
            DVec3::ZERO,
            state,
            game.block_registry.render_view(),
            &game.chunk_store,
            &game.biome_climate,
            camera_pos,
        );
    }
}

/// Runs after the living entities tick: an age is the `tickCount`
/// `Breeze.tick` sees, which `commonTick` has already counted up.
pub(super) fn tick(audio: &mut AudioEngine, game: &mut GameState, camera_pos: DVec3) {
    let breezes: Vec<i32> = game
        .entity_store
        .living
        .iter()
        .filter(|(_, e)| e.entity_type == EntityKind::Breeze)
        .map(|(&id, _)| id)
        .collect();
    for id in breezes {
        let is_passenger = game.vehicle_passengers.values().any(|p| p.contains(&id));
        let Some(e) = game.entity_store.living.get_mut(&id) else {
            continue;
        };
        let tick_count = e.age_in_ticks;
        let (feet, velocity) = (DVec3::from(e.position), e.velocity);
        let out = e.breeze.tick(tick_count);
        let ambient = e.breeze.ambient(e.health > 0.0).then_some(e.on_ground);
        let state = ground_state(game, feet);
        if out.ground_particles > 0
            && !is_passenger
            && !game.block_registry.block_state_data(state).is_invisible()
        {
            add_block_particles(game, feet, state, out.ground_particles, camera_pos);
        }
        if out.jump_trail {
            let centered = feet + velocity + DVec3::new(0.0, JUMP_TRAIL_LIFT, 0.0);
            add_block_particles(
                game,
                centered,
                state,
                JUMP_TRAIL_PARTICLES_AMOUNT,
                camera_pos,
            );
        }
        if let Some(on_ground) = ambient {
            let event = if on_ground {
                "entity.breeze.idle_ground"
            } else {
                "entity.breeze.idle_air"
            };
            super::core::play_entity_sound(
                audio,
                game,
                id,
                &SoundRef::event(event),
                CATEGORY_HOSTILE,
                1.0,
                1.0,
                fastrand::u64(..),
            );
        }
        if out.whirl {
            super::core::play_entity_sound(
                audio,
                game,
                id,
                &SoundRef::event("entity.breeze.whirl"),
                CATEGORY_HOSTILE,
                0.8 + 0.2 * fastrand::f32(),
                0.7 + 0.4 * fastrand::f32(),
                fastrand::u64(..),
            );
        }
    }
}
