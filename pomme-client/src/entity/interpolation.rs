//! Vanilla's `InterpolationHandler`s: how an entity gets from one pose the
//! server sent to the next.
//!
//! Where an entity is between two packets decides what the crosshair hits, so
//! servers that check hits expect these exact positions.

use std::collections::VecDeque;

use glam::DVec3;
use pomme_protocol::entity::PositionPath;
use pomme_registry::builtin::EntityKind;

use super::{is_boat, lerp_angle};
use crate::entity::components::LookDirection;

/// `LinearInterpolationHandler.DEFAULT_INTERPOLATION_STEPS`.
const LINEAR_TICKS: u32 = 3;
/// `EntityType.Builder.updateInterval`'s default.
const DEFAULT_UPDATE_INTERVAL: u32 = 3;

/// `EntityType.updateInterval` of a living entity.
fn update_interval(kind: EntityKind) -> u32 {
    match kind {
        EntityKind::Player | EntityKind::Mannequin | EntityKind::Allay => 2,
        _ => DEFAULT_UPDATE_INTERVAL,
    }
}

/// `PositionAndRotation`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: DVec3,
    pub look: LookDirection,
}

impl Pose {
    fn lerp(self, to: Self, alpha: f32) -> Self {
        Self {
            position: self.position.lerp(to.position, f64::from(alpha)),
            look: lerp_look(self.look, to.look, alpha),
        }
    }
}

fn lerp_look(from: LookDirection, to: LookDirection, alpha: f32) -> LookDirection {
    LookDirection::new(
        lerp_angle(from.y_rot_deg(), to.y_rot_deg(), alpha),
        from.x_rot_deg() + (to.x_rot_deg() - from.x_rot_deg()) * alpha,
    )
}

/// `SteppedInterpolationHandler.Step`: a pose to reach in a number of ticks.
#[derive(Clone, Copy, Debug)]
struct Step {
    pose: Pose,
    ticks: u32,
}

/// `SteppedInterpolationHandler`: walks through every pose the server sent,
/// faster while more than one update is waiting.
#[derive(Clone, Debug)]
struct Stepped {
    /// Ticks one update of the server covers.
    interval: u32,
    steps: VecDeque<Step>,
    /// The pose the first step starts from.
    from: Pose,
    /// How far into the first step the next tick is.
    step_ticks: f32,
    /// Ticks until the last step ends.
    remaining_ticks: f32,
    speed: f32,
}

impl Stepped {
    fn push(&mut self, pose: Pose, ticks: u32) {
        self.steps.push_back(Step { pose, ticks });
        self.remaining_ticks += ticks as f32;
    }

    /// `startInterpolating`, with the rotation of a path of several positions
    /// spread over its steps.
    fn start(&mut self, now: Pose, target: Pose, path: &PositionPath, to: Pose) {
        if self.steps.is_empty() {
            self.from = now;
            self.step_ticks = 1.0;
        }
        match path {
            PositionPath::Stepped(steps) if to.position != target.position => {
                let total: u64 = steps.iter().map(|&(_, ticks)| u64::from(ticks)).sum();
                let mut offset = 0;
                for &(position, ticks) in steps {
                    offset += u64::from(ticks);
                    let look = lerp_look(target.look, to.look, offset as f32 / total.max(1) as f32);
                    self.push(Pose { position, look }, ticks);
                }
            }
            _ => self.push(to, self.interval),
        }
    }

    /// `getNewPositionAndRotation`: the pose of this tick.
    fn sample(&mut self, target: Pose) -> Pose {
        while let Some(step) = self.steps.front() {
            let ticks = step.ticks as f32;
            if self.step_ticks < ticks {
                return self.from.lerp(step.pose, self.step_ticks / ticks);
            }
            self.step_ticks -= ticks;
            self.from = step.pose;
            self.steps.pop_front();
        }
        target
    }

    /// `InterpolationData.advance` by one tick.
    // TODO: scale by Level.getRelativeTickSpeed above 20 TPS.
    fn advance(&mut self) {
        let interval = self.interval as f32;
        let wanted = (self.remaining_ticks / interval).max(1.0);
        self.speed += (wanted - self.speed) / interval;
        let ticks = if self.speed < self.remaining_ticks {
            self.speed
        } else {
            self.speed = 1.0;
            self.remaining_ticks
        };
        self.step_ticks += ticks;
        self.remaining_ticks -= ticks;
    }

    fn cancel(&mut self) {
        self.steps.clear();
        self.remaining_ticks = 0.0;
        self.speed = 1.0;
    }
}

#[derive(Clone, Debug)]
enum Handler {
    /// `InterpolationHandler.NO_OP`: every update applies at once.
    None,
    /// `LinearInterpolationHandler`, with the ticks left.
    Linear(u32),
    Stepped(Stepped),
}

/// The handler of one living entity or boat and the pose it heads for.
// TODO: handle displacements other than seating and check collisions
// (`adjustInterpolationTargetFromDeltas`).
#[derive(Clone, Debug)]
pub struct Interpolation {
    handler: Handler,
    target: Pose,
}

impl Interpolation {
    /// `Entity.createInterpolationHandler`.
    pub fn new(kind: EntityKind, pose: Pose) -> Self {
        Self::for_protocol(kind, pose, crate::version::session_protocol())
    }

    fn for_protocol(kind: EntityKind, pose: Pose, protocol: i32) -> Self {
        let handler = match kind {
            EntityKind::Shulker => Handler::None,
            _ if protocol < 777 || is_boat(kind) => Handler::Linear(0),
            _ => Handler::Stepped(Stepped {
                interval: update_interval(kind),
                steps: VecDeque::new(),
                from: pose,
                step_ticks: 0.0,
                remaining_ticks: 0.0,
                speed: 1.0,
            }),
        };
        Self {
            handler,
            target: pose,
        }
    }

    /// `hasActiveInterpolation`.
    pub fn is_active(&self) -> bool {
        match &self.handler {
            Handler::None => false,
            Handler::Linear(left) => *left > 0,
            Handler::Stepped(stepped) => !stepped.steps.is_empty(),
        }
    }

    /// Where the entity at `now` is heading, or `now` if it has arrived.
    pub fn target(&self, now: Pose) -> Pose {
        if self.is_active() { self.target } else { now }
    }

    /// `moveOrInterpolateTo` for an entity at `now`. What the packet leaves
    /// out stays as it was. Returns the pose the entity has from here on,
    /// which only an entity without interpolation changes at once.
    pub fn interpolate_to(
        &mut self,
        now: Pose,
        path: Option<&PositionPath>,
        look: Option<LookDirection>,
    ) -> Pose {
        let target = self.target(now);
        let to = Pose {
            position: path.and_then(PositionPath::end).unwrap_or(target.position),
            look: look.unwrap_or(target.look),
        };
        if self.is_active() && to == self.target {
            return now;
        }
        match &mut self.handler {
            Handler::None => return to,
            Handler::Linear(left) => *left = LINEAR_TICKS,
            Handler::Stepped(stepped) => {
                // The last target counts even after the entity has arrived.
                let whole = PositionPath::Linear(to.position);
                stepped.start(now, self.target, path.unwrap_or(&whole), to);
            }
        }
        self.target = to;
        now
    }

    /// `interpolate`: the pose of an entity at `now` one tick later, or none
    /// if it has arrived.
    pub fn tick(&mut self, now: Pose) -> Option<Pose> {
        if !self.is_active() {
            self.cancel();
            return None;
        }
        match &mut self.handler {
            Handler::None => None,
            Handler::Linear(left) => {
                let pose = now.lerp(self.target, 1.0 / *left as f32);
                *left -= 1;
                Some(pose)
            }
            Handler::Stepped(stepped) => {
                let pose = stepped.sample(self.target);
                stepped.advance();
                Some(pose)
            }
        }
    }

    /// Keep a rider's pending turns and movement relative to its moving seat
    /// (`SteppedInterpolationHandler.InterpolationData.addDelta`).
    pub(super) fn shift_for_seat(&mut self, delta: DVec3) {
        if !self.is_active() {
            return;
        }
        self.target.position += delta;
        if let Handler::Stepped(stepped) = &mut self.handler {
            stepped.from.position += delta;
            for step in &mut stepped.steps {
                step.pose.position += delta;
            }
        }
    }

    /// Leaves the entity where it is.
    pub fn cancel(&mut self) {
        match &mut self.handler {
            Handler::None => {}
            Handler::Linear(left) => *left = 0,
            Handler::Stepped(stepped) => stepped.cancel(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64) -> Pose {
        Pose {
            position: DVec3::new(x, 64.0, 0.0),
            look: LookDirection::default(),
        }
    }

    fn path(steps: &[(f64, u32)]) -> PositionPath {
        PositionPath::Stepped(
            steps
                .iter()
                .map(|&(x, ticks)| (at(x).position, ticks))
                .collect(),
        )
    }

    /// Every x position until the entity arrives.
    fn walk(interpolation: &mut Interpolation, mut now: Pose) -> Vec<f64> {
        std::iter::from_fn(|| {
            now = interpolation.tick(now)?;
            Some(now.position.x)
        })
        .collect()
    }

    /// The server sends a player's two last ticks as two steps, and the
    /// client passes through both.
    #[test]
    fn a_player_visits_every_step() {
        let mut player = Interpolation::new(EntityKind::Player, at(0.0));
        player.interpolate_to(at(0.0), Some(&path(&[(1.0, 1), (5.0, 1)])), None);
        assert_eq!(walk(&mut player, at(0.0)), [1.0, 5.0]);
    }

    #[test]
    fn translated_player_moves_keep_three_tick_interpolation() {
        let mut player = Interpolation::for_protocol(EntityKind::Player, at(0.0), 776);
        player.interpolate_to(at(0.0), Some(&PositionPath::Linear(at(6.0).position)), None);
        let steps = walk(&mut player, at(0.0));
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[2], 6.0);
    }

    #[test]
    fn a_single_position_takes_one_update_interval() {
        let to = PositionPath::Linear(at(6.0).position);
        let mut player = Interpolation::new(EntityKind::Player, at(0.0));
        player.interpolate_to(at(0.0), Some(&to), None);
        assert_eq!(walk(&mut player, at(0.0)), [3.0, 6.0]);
        let mut boat = Interpolation::new(EntityKind::OakBoat, at(0.0));
        boat.interpolate_to(at(0.0), Some(&to), None);
        let steps = walk(&mut boat, at(0.0));
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[2], 6.0);
    }

    /// Updates that pile up after a lag spike all play, but faster.
    #[test]
    fn a_backlog_plays_faster_and_ends_at_the_last_pose() {
        let mut player = Interpolation::new(EntityKind::Player, at(0.0));
        for n in 0..5 {
            let x = f64::from(2 * n);
            player.interpolate_to(at(0.0), Some(&path(&[(x + 1.0, 1), (x + 2.0, 1)])), None);
        }
        let steps = walk(&mut player, at(0.0));
        assert!(steps.len() < 10, "{steps:?}");
        assert!(steps.is_sorted(), "{steps:?}");
        assert_eq!(steps.last(), Some(&10.0));
    }

    #[test]
    fn repeating_the_target_does_not_start_over() {
        let to = PositionPath::Linear(at(6.0).position);
        let mut pig = Interpolation::new(EntityKind::Pig, at(0.0));
        pig.interpolate_to(at(0.0), Some(&to), None);
        let now = pig.tick(at(0.0)).unwrap();
        pig.interpolate_to(now, Some(&to), None);
        assert_eq!(walk(&mut pig, now).len(), 2);
    }

    #[test]
    fn a_shulker_moves_at_once() {
        let to = PositionPath::Linear(at(1.0).position);
        let mut shulker = Interpolation::new(EntityKind::Shulker, at(0.0));
        assert_eq!(shulker.interpolate_to(at(0.0), Some(&to), None), at(1.0));
        assert_eq!(shulker.tick(at(1.0)), None);
    }
}
