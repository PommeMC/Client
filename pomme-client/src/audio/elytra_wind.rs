//! Vanilla `ElytraOnPlayerSoundInstance`: the wind of the local player's
//! glide, silent for its first second, then as loud and high as the player
//! is fast.

use glam::DVec3;

use super::{Attenuation, AudioEngine, CATEGORY_PLAYERS, PlayingSound, SoundRef};
use crate::entity::components::Position;

/// `ElytraOnPlayerSoundInstance.DELAY`.
const DELAY: u32 = 20;

pub struct ElytraWind {
    sound: PlayingSound,
    time: u32,
}

impl ElytraWind {
    /// Starts the looping wind at `pos`, at the instance's starting volume.
    pub fn start(audio: &AudioEngine, pos: Position) -> Option<Self> {
        let sound = audio.play_looping_sound(
            &SoundRef::event("item.elytra.flying"),
            CATEGORY_PLAYERS,
            pos,
            0.1,
            1.0,
            Attenuation::Linear,
        )?;
        Some(Self { sound, time: 0 })
    }

    /// `tick`: follows the player, or stops once the glide has ended past
    /// the delay. False once stopped.
    pub fn tick(
        &mut self,
        audio: &AudioEngine,
        pos: Position,
        fall_flying: bool,
        velocity: DVec3,
    ) -> bool {
        self.time += 1;
        if self.time > DELAY && !fall_flying {
            self.stop(audio);
            return false;
        }
        let (volume, pitch) = volume_and_pitch(self.time, velocity);
        audio.update_sound(&self.sound, pos, volume, pitch);
        true
    }

    pub fn stop(&self, audio: &AudioEngine) {
        audio.stop(self.sound.id);
    }
}

/// The volume and pitch `time` ticks into the glide at `velocity`.
fn volume_and_pitch(time: u32, velocity: DVec3) -> (f32, f32) {
    let speed = velocity.length_squared() as f32;
    let mut volume = if f64::from(speed) >= 1.0e-7 {
        (speed / 4.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if time < DELAY {
        volume = 0.0;
    } else if time < DELAY * 2 {
        volume *= (time - DELAY) as f32 / 20.0;
    }
    let pitch = if volume > 0.8 {
        1.0 + (volume - 0.8)
    } else {
        1.0
    };
    (volume, pitch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{AudioCommand, SoundsIndex};

    #[test]
    fn the_wind_loops_until_the_glide_has_ended_past_the_delay() {
        let (mut audio, _events, commands) = AudioEngine::for_test();
        audio.sounds = SoundsIndex::for_test_event("item.elytra.flying");
        let pos = Position::new(0.0, 0.0, 0.0);
        let mut wind = ElytraWind::start(&audio, pos).unwrap();
        assert!(matches!(commands.try_recv(), Ok(AudioCommand::Play(play)) if play.looping));
        // An ended glide keeps its wind through the delay.
        for _ in 0..DELAY {
            assert!(wind.tick(&audio, pos, false, DVec3::ZERO));
        }
        assert!(!wind.tick(&audio, pos, false, DVec3::ZERO));
        let id = wind.sound.id;
        assert!(
            matches!(commands.try_iter().last(), Some(AudioCommand::Stop(stopped)) if stopped == id)
        );
    }

    #[test]
    fn a_long_glide_keeps_its_subtitle_up() {
        let (mut audio, _events, _commands) = AudioEngine::for_test();
        audio.sounds = SoundsIndex::for_test_event("item.elytra.flying")
            .with_test_subtitle("item.elytra.flying", "subtitles.item.elytra.flying");
        audio.set_subtitles_enabled(true);
        let pos = Position::new(0.0, 0.0, 0.0);
        let mut wind = ElytraWind::start(&audio, pos).unwrap();
        assert_eq!(audio.take_subtitle_events().len(), 1);
        let mut later = Vec::new();
        for tick in 1..=60 {
            audio.tick_in_game();
            wind.tick(&audio, pos, true, DVec3::new(0.0, 0.0, 2.0));
            if !audio.take_subtitle_events().is_empty() {
                later.push(tick);
            }
        }
        // Every 10th tick once the wind can be heard.
        assert_eq!(later, [30, 40, 50, 60]);
    }

    #[test]
    fn the_wind_waits_a_second_then_fades_in_with_speed() {
        let fast = DVec3::new(0.0, -1.0, 2.0);
        assert_eq!(volume_and_pitch(19, fast), (0.0, 1.0));
        // Speed squared over 4, a quarter of the way through the fade.
        assert_eq!(volume_and_pitch(25, fast).0, 1.0 * 0.25);
        assert_eq!(volume_and_pitch(40, DVec3::new(0.0, 0.0, 1.0)), (0.25, 1.0));
        // Past 0.8 the pitch rises with it.
        let (volume, pitch) = volume_and_pitch(40, DVec3::new(0.0, 0.0, 1.9));
        assert!((volume - 0.9025).abs() < 1e-6);
        assert!((pitch - 1.1025).abs() < 1e-6);
        assert_eq!(volume_and_pitch(40, DVec3::ZERO), (0.0, 1.0));
    }
}
