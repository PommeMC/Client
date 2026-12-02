//! The warden's client tick from `Warden.tick`: the heartbeat it plays
//! locally, and its tendril and heart glow.

use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, SoundRef};

/// Runs after the living entities tick.
pub(super) fn tick(audio: &AudioEngine, game: &mut GameState) {
    for (id, e) in &mut game.entity_store.living {
        if e.entity_type != EntityKind::Warden {
            continue;
        }
        if e.warden.tick(e.age_in_ticks) && !game.silent_entities.contains(id) {
            audio.play_world_sound(
                &SoundRef::event("entity.warden.heartbeat"),
                CATEGORY_HOSTILE,
                e.position,
                5.0,
                crate::entity::voice_pitch(false),
                fastrand::u64(..),
            );
        }
    }
}
