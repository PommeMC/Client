//! Vanilla `MinecartSoundInstance`, the rumble of a minecart on its rails,
//! and `RidingMinecartSoundInstance`, what its rider hears inside it.

use super::{Attenuation, AudioEngine, CATEGORY_NEUTRAL, PlayingSound, SoundRef};
use crate::entity::components::Position;

/// `MinecartSoundInstance.VOLUME_MAX`.
const VOLUME_MAX: f32 = 0.7;
/// The speed under which a cart is still.
const MIN_SPEED: f32 = 0.01;
/// `MinecartSoundInstance.tick`'s clamp on the speed it lerps the volume by.
const LOUDEST_SPEED: f32 = 0.5;
/// `LocalPlayer.startRiding`'s inside volume.
const INSIDE_VOLUME_MAX: f32 = 0.75;

/// A cart's rumble, which `ClientPacketListener.postAddEntitySoundInstance`
/// starts silent when it is added. Its pitch stays 1: the instance's own
/// `pitch` field, which climbs as the cart rolls, hides the
/// `AbstractSoundInstance.pitch` that `getPitch` reads.
pub struct MinecartSound {
    sound: PlayingSound,
}

impl MinecartSound {
    pub fn start(audio: &AudioEngine, pos: Position) -> Option<Self> {
        let sound = audio.play_looping_sound(
            &SoundRef::event("entity.minecart.riding"),
            CATEGORY_NEUTRAL,
            pos,
            0.0,
            1.0,
            Attenuation::Linear,
        )?;
        Some(Self { sound })
    }

    /// `tick`: follows the cart, louder the faster it rolls.
    pub fn tick(&self, audio: &AudioEngine, pos: Position, speed: f32, runs_normally: bool) {
        audio.update_sound(&self.sound, pos, rumble_volume(speed, runs_normally), 1.0);
    }

    pub fn stop(&self, audio: &AudioEngine) {
        audio.stop(self.sound.id);
    }
}

/// The volume of a cart at `speed`; a frozen game
/// (`TickRateManager.runsNormally`) is silent.
fn rumble_volume(speed: f32, runs_normally: bool) -> f32 {
    if speed >= MIN_SPEED && runs_normally {
        speed.clamp(0.0, LOUDEST_SPEED) * VOLUME_MAX
    } else {
        0.0
    }
}

/// What the local player hears while riding: the inside rumble, and the
/// muffled one for under water, of which one is silent at a time.
pub struct RidingMinecartSound {
    sound: PlayingSound,
    underwater: bool,
    pub vehicle: i32,
}

impl RidingMinecartSound {
    pub fn start(
        audio: &AudioEngine,
        pos: Position,
        vehicle: i32,
        underwater: bool,
    ) -> Option<Self> {
        let event = if underwater {
            "entity.minecart.inside.underwater"
        } else {
            "entity.minecart.inside"
        };
        let sound = audio.play_looping_sound(
            &SoundRef::event(event),
            CATEGORY_NEUTRAL,
            pos,
            0.0,
            1.0,
            Attenuation::None,
        )?;
        Some(Self {
            sound,
            underwater,
            vehicle,
        })
    }

    /// `RidingEntitySoundInstance.tick` for a cart on rails.
    pub fn tick(&self, audio: &AudioEngine, pos: Position, speed: f32, player_underwater: bool) {
        let volume = if self.underwater != player_underwater || speed < MIN_SPEED {
            0.0
        } else {
            speed.clamp(0.0, 1.0) * INSIDE_VOLUME_MAX
        };
        audio.update_sound(&self.sound, pos, volume, 1.0);
    }

    pub fn stop(&self, audio: &AudioEngine) {
        audio.stop(self.sound.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioCommand, SoundsIndex};

    #[test]
    fn a_still_cart_is_silent_and_a_rolling_one_rumbles_with_its_speed() {
        assert_eq!(rumble_volume(0.005, true), 0.0);
        assert_eq!(rumble_volume(0.25, false), 0.0);
        assert!((rumble_volume(0.25, true) - 0.175).abs() < 1e-6);
        assert!((rumble_volume(2.0, true) - 0.35).abs() < 1e-6);
    }

    #[test]
    fn the_rider_hears_only_the_sound_matching_the_water() {
        let (mut audio, _events, commands) = AudioEngine::for_test();
        audio.sounds = SoundsIndex::for_test_event("entity.minecart.inside");
        let pos = Position::new(0.0, 0.0, 0.0);
        let inside = RidingMinecartSound::start(&audio, pos, 3, false).unwrap();
        commands.try_iter().for_each(drop);
        inside.tick(&audio, pos, 0.4, false);
        assert!(matches!(
            commands.try_recv(),
            Ok(AudioCommand::Update { volume, .. }) if (volume - 0.3).abs() < 1e-6
        ));
        inside.tick(&audio, pos, 0.4, true);
        assert!(matches!(
            commands.try_recv(),
            Ok(AudioCommand::Update { volume, .. }) if volume == 0.0
        ));
    }
}
