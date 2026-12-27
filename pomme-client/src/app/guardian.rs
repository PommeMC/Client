//! The guardian's client tick from `Guardian.aiStep`: its tail and spikes,
//! the beam's charge, and the flop it plays on land.

use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, SoundRef};
use crate::position::BlockPos;
use crate::world::block::model::Direction;

/// Runs after the living entities tick.
pub(super) fn tick(audio: &AudioEngine, game: &mut GameState) {
    for (id, e) in &mut game.entity_store.living {
        let flop = match e.entity_type {
            EntityKind::Guardian => "entity.guardian.flop",
            EntityKind::ElderGuardian => "entity.elder_guardian.flop",
            _ => continue,
        };
        if e.health <= 0.0 {
            continue;
        }
        let below = BlockPos::containing(*e.position).relative(Direction::Down);
        let can_stand_below = game
            .block_registry
            .block_state_data(game.chunk_store.get_block_state(below.x, below.y, below.z))
            .is_full_face_sturdy(Direction::Up)
            == Some(true);
        let flops = e.guardian.tick(
            e.entity_type,
            e.is_in_water,
            e.velocity,
            game.silent_entities.contains(id),
            can_stand_below,
        );
        if flops {
            audio.play_world_sound(
                &SoundRef::event(flop),
                CATEGORY_HOSTILE,
                e.position,
                1.0,
                1.0,
                fastrand::u64(..),
            );
        }
    }
}
