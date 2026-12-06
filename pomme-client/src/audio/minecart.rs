//! Vanilla `MinecartSoundInstance`, the rumble of a minecart on its rails,
//! and `RidingMinecartSoundInstance`, what its rider hears inside it.

use super::{AudioEngine, CATEGORY_NEUTRAL, PlayingSound, SoundRef};
use crate::entity::components::Position;

/// `MinecartSoundInstance.VOLUME_MAX`.
const VOLUME_MAX: f32 = 0.7;
/// `MinecartSoundInstance.PITCH_DELTA`.
const PITCH_DELTA: f32 = 0.0025;
/// The speed under which a cart is still.
const MIN_SPEED: f32 = 0.01;
/// `MinecartSoundInstance.tick`'s speed that is as loud as it gets.
const LOUDEST_SPEED: f32 = 0.5;
/// `LocalPlayer.startRiding`'s inside volume.
const INSIDE_VOLUME_MAX: f32 = 0.75;

/// A cart's rumble, which `ClientPacketListener.postAddEntitySoundInstance`
/// starts silent when it is added.
pub struct MinecartSound {
    sound: PlayingSound,
    pitch: f32,
}

impl MinecartSound {
    pub fn start(audio: &AudioEngine, pos: Position) -> Option<Self> {
        let sound = audio.play_looping_sound(
            &SoundRef::event("entity.minecart.riding"),
            CATEGORY_NEUTRAL,
            pos,
            0.0,
            0.0,
        )?;
        Some(Self { sound, pitch: 0.0 })
    }

    /// `tick`: follows the cart, louder and higher the faster it rolls; a
    /// silent cart (`canPlaySound`) makes none.
    pub fn tick(
        &mut self,
        audio: &AudioEngine,
        pos: Position,
        speed: f32,
        silent: bool,
        runs_normally: bool,
    ) {
        let (pitch, volume) = pitch_and_volume(self.pitch, speed, runs_normally);
        self.pitch = pitch;
        let volume = if silent { 0.0 } else { volume };
        audio.update_sound(&self.sound, pos, volume, pitch);
    }

    pub fn stop(&self, audio: &AudioEngine) {
        audio.stop(self.sound.id);
    }
}

/// The pitch and volume a cart at `speed` has after a tick, from its
/// `pitch` before it; a frozen game (`TickRateManager.runsNormally`) is
/// silent.
fn pitch_and_volume(pitch: f32, speed: f32, runs_normally: bool) -> (f32, f32) {
    if speed >= MIN_SPEED && runs_normally {
        (
            (pitch + PITCH_DELTA).clamp(0.0, 1.0),
            speed.clamp(0.0, LOUDEST_SPEED) * VOLUME_MAX / LOUDEST_SPEED,
        )
    } else {
        (0.0, 0.0)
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
        let sound =
            audio.play_looping_sound(&SoundRef::event(event), CATEGORY_NEUTRAL, pos, 0.0, 1.0)?;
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
    fn a_still_cart_is_silent_and_a_rolling_one_climbs_in_pitch() {
        assert_eq!(pitch_and_volume(0.4, 0.005, true), (0.0, 0.0));
        assert_eq!(pitch_and_volume(0.4, 0.25, false), (0.0, 0.0));
        let (pitch, volume) = pitch_and_volume(0.4, 0.25, true);
        assert!((pitch - 0.4025).abs() < 1e-6 && (volume - 0.35).abs() < 1e-6);
        assert_eq!(pitch_and_volume(1.0, 2.0, true), (1.0, VOLUME_MAX));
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
