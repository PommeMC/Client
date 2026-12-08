//! Vanilla `TickRateManager`, as the client keeps it from the server's
//! ticking packets.
// TODO: `Level.tickBlockEntities` runs only block entities pomme already ticks
// per client tick, and the local player's own world-bound ticks (portal,
// vignette) never read the rate.

use crate::app::TICK_RATE;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickRateManager {
    tick_rate: f32,
    frozen_ticks_to_run: i32,
    run_game_elements: bool,
    frozen: bool,
}

impl Default for TickRateManager {
    fn default() -> Self {
        Self {
            tick_rate: DEFAULT_TICK_RATE,
            frozen_ticks_to_run: 0,
            run_game_elements: true,
            frozen: false,
        }
    }
}

/// `SharedConstants.TICKS_PER_SECOND`.
const DEFAULT_TICK_RATE: f32 = 20.0;
/// `TickRateManager.MIN_TICKRATE`.
const MIN_TICK_RATE: f32 = 1.0;

impl TickRateManager {
    /// `handleTickingState`.
    pub fn set_state(&mut self, tick_rate: f32, frozen: bool) {
        self.tick_rate = tick_rate.max(MIN_TICK_RATE);
        self.frozen = frozen;
    }

    pub fn tick_rate(&self) -> f32 {
        self.tick_rate
    }

    /// `handleTickingStep`.
    pub fn set_frozen_ticks_to_run(&mut self, ticks: i32) {
        self.frozen_ticks_to_run = ticks;
    }

    pub fn runs_normally(&self) -> bool {
        self.run_game_elements
    }

    /// `Minecraft.getTickTargetMillis`: a slow server stretches the client's
    /// tick, a fast one does not shorten it.
    pub fn client_tick_seconds(&self) -> f32 {
        if self.run_game_elements {
            TICK_RATE.max(1.0 / self.tick_rate)
        } else {
            TICK_RATE
        }
    }

    /// `Level.getRelativeTickSpeed`.
    pub fn relative_tick_speed(&self) -> f32 {
        if self.tick_rate > DEFAULT_TICK_RATE {
            self.tick_rate / DEFAULT_TICK_RATE
        } else {
            1.0
        }
    }

    /// `TickRateManager.isEntityFrozen`.
    pub fn is_entity_frozen(&self, is_player: bool, has_player_passenger: bool) -> bool {
        !self.run_game_elements && !is_player && !has_player_passenger
    }

    /// `DeltaTracker.getGameTimeDeltaPartialTick`: a frozen game holds the end
    /// of the tick unless `ignore_frozen_game`.
    pub fn partial_tick(&self, partial_tick: f32, ignore_frozen_game: bool) -> f32 {
        if self.run_game_elements || ignore_frozen_game {
            partial_tick
        } else {
            1.0
        }
    }

    pub fn tick(&mut self) {
        self.run_game_elements = !self.frozen || self.frozen_ticks_to_run > 0;
        if self.frozen_ticks_to_run > 0 {
            self.frozen_ticks_to_run -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frozen_game_runs_only_the_ticks_it_is_stepped() {
        let mut manager = TickRateManager::default();
        manager.tick();
        assert!(manager.runs_normally());
        manager.set_state(20.0, true);
        manager.set_frozen_ticks_to_run(2);
        let runs: Vec<bool> = (0..4)
            .map(|_| {
                manager.tick();
                manager.runs_normally()
            })
            .collect();
        assert_eq!(runs, [true, true, false, false]);
        manager.set_state(20.0, false);
        manager.tick();
        assert!(manager.runs_normally());
    }

    #[test]
    fn a_slow_server_stretches_the_client_tick_but_a_fast_one_does_not() {
        let mut manager = TickRateManager::default();
        manager.set_state(10.0, false);
        assert_eq!(manager.client_tick_seconds(), 0.1);
        manager.set_state(100.0, false);
        assert_eq!(manager.client_tick_seconds(), TICK_RATE);
        assert_eq!(manager.relative_tick_speed(), 5.0);
        manager.set_state(10.0, true);
        manager.tick();
        assert_eq!(manager.client_tick_seconds(), TICK_RATE);
    }

    #[test]
    fn a_frozen_game_freezes_everything_but_players_and_their_rides() {
        let mut manager = TickRateManager::default();
        manager.set_state(20.0, true);
        assert!(!manager.is_entity_frozen(false, false));
        manager.tick();
        assert!(manager.is_entity_frozen(false, false));
        assert!(!manager.is_entity_frozen(true, false));
        assert!(!manager.is_entity_frozen(false, true));
        assert_eq!(manager.partial_tick(0.3, false), 1.0);
        assert_eq!(manager.partial_tick(0.3, true), 0.3);
    }

    /// `setTickRate` keeps the rate at one tick a second or more.
    #[test]
    fn the_tick_rate_stays_at_one_or_more() {
        let mut manager = TickRateManager::default();
        assert_eq!(manager.tick_rate(), 20.0);
        manager.set_state(0.5, false);
        assert_eq!(manager.tick_rate(), 1.0);
    }
}
