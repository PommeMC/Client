//! Vanilla `TickRateManager`, as the client keeps it from the server's
//! ticking packets.
// TODO: what a frozen game stops on the client: `Minecraft.runTick`
// scales its ticks by the rate (`DeltaTracker`), `ClientLevel.tickEntities`
// skips frozen non-player entities (`isEntityFrozen`), the camera and entity
// renderers hold their partial tick, and particles, weather, the day clock
// and texture animations stop (`isLevelRunningNormally`). Only the minecart
// rumble and the effect durations read it so far.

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

    /// `setTickRate` keeps the rate at one tick a second or more.
    #[test]
    fn the_tick_rate_stays_at_one_or_more() {
        let mut manager = TickRateManager::default();
        assert_eq!(manager.tick_rate(), 20.0);
        manager.set_state(0.5, false);
        assert_eq!(manager.tick_rate(), 1.0);
    }
}
