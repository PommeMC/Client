//! The phantom's client tick from `Phantom.tick`: the wing flap it plays
//! locally.

use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, SoundRef};
use crate::physics::movement::mth_cos;

/// `Phantom.getUniqueFlapTickOffset` plus `tick_count`: where in its wing
/// beat phantom `id` is.
pub fn flap_time(id: i32, tick_count: f32) -> f32 {
    (id * 3) as f32 + tick_count
}

/// Runs after the living entities tick.
// TODO: the two `MYCELIUM` particles off its wings (no mycelium particle
// yet).
pub(super) fn tick(audio: &AudioEngine, game: &GameState) {
    let wing = |time: f32| {
        mth_cos(time * 7.448451 * (std::f32::consts::PI / 180.0) + std::f32::consts::PI)
    };
    for (&id, e) in &game.entity_store.living {
        if e.entity_type != EntityKind::Phantom {
            continue;
        }
        let time = flap_time(id, e.age_in_ticks as f32);
        if wing(time) > 0.0 && wing(time + 1.0) <= 0.0 {
            audio.play_world_sound(
                &SoundRef::event("entity.phantom.flap"),
                CATEGORY_HOSTILE,
                e.position,
                0.95 + fastrand::f32() * 0.05,
                0.95 + fastrand::f32() * 0.05,
                fastrand::u64(..),
            );
        }
    }
}
