//! Vanilla `TickRateManager`, as the client keeps it from the server's
//! ticking packets.
// TODO: `handleTickingState`' tick rate (`setTickRate`) scales
// `Minecraft.runTick`, and `ClientLevel.tickEntities` skips frozen
// non-player entities (`isEntityFrozen`); only `runs_normally` is read so far.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TickRateManager {
    frozen_ticks_to_run: i32,
    run_game_elements: bool,
    frozen: bool,
}

impl Default for TickRateManager {
    fn default() -> Self {
        Self {
            frozen_ticks_to_run: 0,
            run_game_elements: true,
            frozen: false,
        }
    }
}

impl TickRateManager {
    /// `handleTickingState`.
    pub fn set_frozen(&mut self, frozen: bool) {
        self.frozen = frozen;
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
        manager.set_frozen(true);
        manager.set_frozen_ticks_to_run(2);
        let runs: Vec<bool> = (0..4)
            .map(|_| {
                manager.tick();
                manager.runs_normally()
            })
            .collect();
        assert_eq!(runs, [true, true, false, false]);
        manager.set_frozen(false);
        manager.tick();
        assert!(manager.runs_normally());
    }
}
