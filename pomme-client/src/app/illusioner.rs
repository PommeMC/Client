//! The illusioner's client side from `Illusioner.aiStep` and
//! `IllusionerRenderer.submit`: the mirror images an invisible one shows,
//! and the sound they make moving.

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

use crate::app::phases::in_game::GameState;
use crate::audio::{AudioEngine, CATEGORY_HOSTILE, SoundRef};
use crate::physics::movement::mth_cos;
use crate::renderer::pipelines::entity_renderer::EntityRenderInfo;

/// Runs after the living entities tick.
// TODO: the 16 `CLOUD` particles the images scatter with (no cloud particle
// yet).
pub(super) fn tick(audio: &AudioEngine, game: &mut GameState) {
    for e in game.entity_store.living.values_mut() {
        if e.entity_type != EntityKind::Illusioner || !e.is_invisible {
            continue;
        }
        if e.illusioner.tick(e.age_in_ticks, e.hurt_time) {
            audio.play_world_sound(
                &SoundRef::event("entity.illusioner.mirror_move"),
                CATEGORY_HOSTILE,
                e.position,
                1.0,
                1.0,
                fastrand::u64(..),
            );
        }
    }
}

/// An invisible illusioner's body drawn at each of its images, each
/// bobbing on its own.
pub(super) fn images(info: &EntityRenderInfo, offsets: [DVec3; 4]) -> [EntityRenderInfo; 4] {
    let age = info.age_in_ticks;
    std::array::from_fn(|i| {
        let wobble = |speed: f32, amount: f64| f64::from(mth_cos(i as f32 + age * speed)) * amount;
        EntityRenderInfo {
            position: info.position
                + offsets[i]
                + DVec3::new(wobble(0.5, 0.025), wobble(0.75, 0.0125), wobble(0.7, 0.025)),
            ..info.clone()
        }
    })
}
