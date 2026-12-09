//! `AbstractInterpolationHandler` and its two kinds: how a living entity walks
//! through the poses the server sends, either a step at a time over the ticks
//! each asks for (`SteppedInterpolationHandler`) or by a fraction of the way
//! left (`LinearInterpolationHandler`).

use std::collections::VecDeque;

use glam::DVec3;

use super::lerp_angle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub position: DVec3,
    pub y_rot: f32,
    pub x_rot: f32,
}

impl Pose {
    fn lerp(self, to: Pose, alpha: f32) -> Pose {
        Pose {
            position: self.position.lerp(to.position, f64::from(alpha)),
            y_rot: lerp_angle(self.y_rot, to.y_rot, alpha),
            x_rot: self.x_rot + (to.x_rot - self.x_rot) * alpha,
        }
    }
}

/// `PositionPath`: one position, or positions each so many ticks after the
/// last.
#[derive(Clone, Debug, PartialEq)]
pub enum PositionPath {
    Linear(DVec3),
    Stepped(Vec<(DVec3, u32)>),
}

impl PositionPath {
    /// `PositionPath.endPosition`; an empty path stays where `base` is.
    pub fn end(&self, base: DVec3) -> DVec3 {
        match self {
            Self::Linear(position) => *position,
            Self::Stepped(steps) => steps.last().map_or(base, |(position, _)| *position),
        }
    }
}

/// `adjustInterpolationTargetFromDeltas`: what moved the entity since the last
/// interpolation, if the entity fits at the target moved by as much, and what
/// turned it.
fn deltas_since_last(
    entity: Pose,
    last: Pose,
    target: DVec3,
    fits: impl Fn(DVec3) -> bool,
) -> (Option<DVec3>, f32, f32) {
    let moved = entity.position - last.position;
    let moved =
        (moved.length_squared() > f64::from(1.0E-5_f32) && fits(target + moved)).then_some(moved);
    (moved, entity.y_rot - last.y_rot, entity.x_rot - last.x_rot)
}

/// `AbstractInterpolationHandler.interpolateTo` up to starting: the pose to
/// walk to, or `None` when the handler is already walking to it.
fn pose_to_walk_to(
    target: Option<Pose>,
    current: Pose,
    path: Option<&PositionPath>,
    rotation: Option<(f32, f32)>,
) -> Option<(PositionPath, Pose)> {
    let from = target.unwrap_or(current);
    let path = path.cloned().unwrap_or(PositionPath::Linear(from.position));
    let (y_rot, x_rot) = rotation.unwrap_or((from.y_rot, from.x_rot));
    let pose = Pose {
        position: path.end(from.position),
        y_rot,
        x_rot,
    };
    (target != Some(pose)).then_some((path, pose))
}

#[derive(Clone, Copy, Debug)]
struct Step {
    pose: Pose,
    tick_offset: u32,
}

#[derive(Clone, Debug)]
pub struct SteppedInterpolation {
    interpolation_steps: u32,
    target: Pose,
    remaining_steps: VecDeque<Step>,
    last_step: Pose,
    /// `lastPositionAndRotation`: the entity as the last interpolation left it.
    last: Pose,
    current_step_ticks: f32,
    remaining_ticks: f32,
    interpolation_speed: f32,
}

impl SteppedInterpolation {
    pub fn new(interpolation_steps: u32, pose: Pose) -> Self {
        Self {
            interpolation_steps,
            target: pose,
            remaining_steps: VecDeque::new(),
            last_step: pose,
            last: pose,
            current_step_ticks: 0.0,
            remaining_ticks: 0.0,
            interpolation_speed: 1.0,
        }
    }

    /// `hasActiveInterpolation`.
    pub fn is_active(&self) -> bool {
        !self.remaining_steps.is_empty()
    }

    /// `InterpolationHandler.target`.
    pub fn target(&self) -> Option<Pose> {
        self.is_active().then_some(self.target)
    }

    /// `cancel`.
    pub fn cancel(&mut self) {
        self.remaining_steps.clear();
        self.remaining_ticks = 0.0;
        self.interpolation_speed = 1.0;
    }

    /// `AbstractInterpolationHandler.interpolateTo` and `startInterpolating`:
    /// `current` is the entity's pose, `path` and `rotation` what the
    /// server sent, if any.
    pub fn interpolate_to(
        &mut self,
        current: Pose,
        path: Option<&PositionPath>,
        rotation: Option<(f32, f32)>,
    ) {
        let Some((path, pose)) = pose_to_walk_to(self.target(), current, path, rotation) else {
            return;
        };
        let (end, y_rot, x_rot) = (pose.position, pose.y_rot, pose.x_rot);
        if !self.is_active() {
            self.last_step = current;
            self.current_step_ticks = 1.0;
        }
        match &path {
            PositionPath::Stepped(steps) if end != self.target.position => {
                self.add_steps(steps, y_rot, x_rot);
            }
            _ => self.add_step(pose, self.interpolation_steps),
        }
        self.target = pose;
        self.last = current;
    }

    fn add_step(&mut self, pose: Pose, tick_offset: u32) {
        self.remaining_steps.push_back(Step { pose, tick_offset });
        self.remaining_ticks += tick_offset as f32;
    }

    fn add_steps(&mut self, steps: &[(DVec3, u32)], y_rot: f32, x_rot: f32) {
        if y_rot == self.target.y_rot && x_rot == self.target.x_rot {
            for &(position, ticks) in steps {
                self.add_step(
                    Pose {
                        position,
                        y_rot,
                        x_rot,
                    },
                    ticks,
                );
            }
            return;
        }
        let total: u32 = steps.iter().map(|&(_, ticks)| ticks).sum();
        let from = self.target;
        let mut offset = 0;
        for &(position, ticks) in steps {
            offset += ticks;
            let alpha = offset as f32 / total as f32;
            let pose = Pose {
                position,
                y_rot: lerp_angle(from.y_rot, y_rot, alpha),
                x_rot: from.x_rot + (x_rot - from.x_rot) * alpha,
            };
            self.add_step(pose, ticks);
        }
    }

    /// `AbstractInterpolationHandler.interpolate`: the entity's next pose, or
    /// `None` with nothing to interpolate. `entity` is where the entity is now,
    /// `relative_tick_speed` is `Level.getRelativeTickSpeed`, and `fits`
    /// whether the entity has room at a position (`Level.noCollision`).
    pub fn interpolate(
        &mut self,
        entity: Pose,
        relative_tick_speed: f32,
        fits: impl Fn(DVec3) -> bool,
    ) -> Option<Pose> {
        if !self.is_active() {
            self.cancel();
            return None;
        }
        self.adjust_target_from_deltas(entity, fits);
        let pose = self.new_pose();
        self.advance(relative_tick_speed);
        self.last = pose;
        Some(pose)
    }

    /// `adjustInterpolationTargetFromDeltas`: whatever moved or turned the
    /// entity since the last interpolation moves the target with it, if
    /// there is room there.
    fn adjust_target_from_deltas(&mut self, entity: Pose, fits: impl Fn(DVec3) -> bool) {
        let (moved, turned_y, turned_x) =
            deltas_since_last(entity, self.last, self.target.position, fits);
        if let Some(moved) = moved {
            self.target.position += moved;
            for step in &mut self.remaining_steps {
                step.pose.position += moved;
            }
            self.last_step.position += moved;
        }
        for pose in self
            .remaining_steps
            .iter_mut()
            .map(|step| &mut step.pose)
            .chain([&mut self.target, &mut self.last_step])
        {
            pose.y_rot += turned_y;
            pose.x_rot += turned_x;
        }
    }

    fn new_pose(&mut self) -> Pose {
        while let Some(step) = self.remaining_steps.front().copied() {
            let offset = step.tick_offset as f32;
            if self.current_step_ticks < offset {
                return self
                    .last_step
                    .lerp(step.pose, self.current_step_ticks / offset);
            }
            self.current_step_ticks -= offset;
            self.last_step = step.pose;
            self.remaining_steps.pop_front();
        }
        self.target
    }

    fn advance(&mut self, mut ticks: f32) {
        let steps = self.interpolation_steps as f32;
        let target_speed = (self.remaining_ticks / steps).max(1.0);
        self.interpolation_speed += (target_speed - self.interpolation_speed) / steps;
        if ticks * self.interpolation_speed < self.remaining_ticks {
            ticks *= self.interpolation_speed;
        } else {
            ticks = self.remaining_ticks;
            self.interpolation_speed = 1.0;
        }
        self.current_step_ticks += ticks;
        self.remaining_ticks -= ticks;
    }
}

/// `LinearInterpolationHandler`: each tick closes a fraction of what is left,
/// over its steps.
#[derive(Clone, Debug)]
pub struct LinearInterpolation {
    interpolation_steps: u32,
    target: Pose,
    remaining_steps: u32,
    last: Pose,
}

impl LinearInterpolation {
    pub fn new(interpolation_steps: u32, pose: Pose) -> Self {
        Self {
            interpolation_steps,
            target: pose,
            remaining_steps: 0,
            last: pose,
        }
    }

    fn is_active(&self) -> bool {
        self.remaining_steps > 0
    }

    fn target(&self) -> Option<Pose> {
        self.is_active().then_some(self.target)
    }

    fn cancel(&mut self) {
        self.remaining_steps = 0;
    }

    fn interpolate_to(
        &mut self,
        current: Pose,
        path: Option<&PositionPath>,
        rotation: Option<(f32, f32)>,
    ) {
        if let Some((_, pose)) = pose_to_walk_to(self.target(), current, path, rotation) {
            self.target = pose;
            self.remaining_steps = self.interpolation_steps;
            self.last = current;
        }
    }

    fn interpolate(&mut self, entity: Pose, fits: impl Fn(DVec3) -> bool) -> Option<Pose> {
        if !self.is_active() {
            self.cancel();
            return None;
        }
        let (moved, turned_y, turned_x) =
            deltas_since_last(entity, self.last, self.target.position, fits);
        if let Some(moved) = moved {
            self.target.position += moved;
        }
        self.target.y_rot += turned_y;
        self.target.x_rot += turned_x;
        let alpha = 1.0 / self.remaining_steps as f32;
        let pose = entity.lerp(self.target, alpha);
        self.remaining_steps -= 1;
        self.last = pose;
        Some(pose)
    }
}

/// An entity type's `InterpolationHandler`.
#[derive(Clone, Debug)]
pub enum Interpolation {
    Linear(LinearInterpolation),
    Stepped(SteppedInterpolation),
}

impl Interpolation {
    /// `InterpolationHandler.target`.
    pub fn target(&self) -> Option<Pose> {
        match self {
            Self::Linear(handler) => handler.target(),
            Self::Stepped(handler) => handler.target(),
        }
    }

    pub fn cancel(&mut self) {
        match self {
            Self::Linear(handler) => handler.cancel(),
            Self::Stepped(handler) => handler.cancel(),
        }
    }

    pub fn interpolate_to(
        &mut self,
        current: Pose,
        path: Option<&PositionPath>,
        rotation: Option<(f32, f32)>,
    ) {
        match self {
            Self::Linear(handler) => handler.interpolate_to(current, path, rotation),
            Self::Stepped(handler) => handler.interpolate_to(current, path, rotation),
        }
    }

    /// `InterpolationHandler.interpolate`; see
    /// [`SteppedInterpolation::interpolate`].
    pub fn interpolate(
        &mut self,
        entity: Pose,
        relative_tick_speed: f32,
        fits: impl Fn(DVec3) -> bool,
    ) -> Option<Pose> {
        match self {
            Self::Linear(handler) => handler.interpolate(entity, fits),
            Self::Stepped(handler) => handler.interpolate(entity, relative_tick_speed, fits),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f64) -> Pose {
        Pose {
            position: DVec3::new(x, 0.0, 0.0),
            y_rot: 0.0,
            x_rot: 0.0,
        }
    }

    fn run(handler: &mut SteppedInterpolation, from: Pose, ticks: usize, speed: f32) -> Vec<f64> {
        let mut at = from;
        (0..ticks)
            .map(|_| {
                if let Some(next) = handler.interpolate(at, speed, |_| true) {
                    at = next;
                }
                at.position.x
            })
            .collect()
    }

    fn assert_close(actual: &[f64], expected: &[f64]) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-6, "{actual:?} != {expected:?}");
        }
    }

    /// One update over its interval walks the entity there evenly.
    #[test]
    fn an_update_is_walked_over_its_interval() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        handler.interpolate_to(
            pose(0.0),
            Some(&PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0))),
            None,
        );
        let xs = run(&mut handler, pose(0.0), 4, 1.0);
        assert_close(&xs, &[1.0, 2.0, 3.0, 3.0]);
        assert!(!handler.is_active());
    }

    /// A stepped path takes its own tick offsets.
    #[test]
    fn a_stepped_path_follows_its_offsets() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        let path = PositionPath::Stepped(vec![
            (DVec3::new(1.0, 0.0, 0.0), 1),
            (DVec3::new(3.0, 0.0, 0.0), 2),
        ]);
        handler.interpolate_to(pose(0.0), Some(&path), None);
        assert_close(&run(&mut handler, pose(0.0), 3, 1.0), &[1.0, 2.0, 3.0]);
    }

    /// A rate above 20 plays the steps faster.
    #[test]
    fn a_fast_rate_plays_the_steps_faster() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        handler.interpolate_to(
            pose(0.0),
            Some(&PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0))),
            None,
        );
        let xs = run(&mut handler, pose(0.0), 2, 2.0);
        assert_eq!(xs.last(), Some(&3.0));
    }

    /// Whatever moves the entity mid-interpolation moves the target with it,
    /// when there is room.
    #[test]
    fn the_target_follows_an_entity_moved_meanwhile() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        let path = PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0));
        handler.interpolate_to(pose(0.0), Some(&path), None);
        handler.interpolate(pose(0.0), 1.0, |_| true);
        handler.interpolate(pose(11.0), 1.0, |_| true);
        assert_close(&[handler.target.position.x], &[13.0]);
    }

    /// A target the entity would not fit at stays where it was.
    #[test]
    fn the_target_ignores_a_move_into_a_wall() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        let path = PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0));
        handler.interpolate_to(pose(0.0), Some(&path), None);
        handler.interpolate(pose(0.0), 1.0, |_| true);
        handler.interpolate(pose(11.0), 1.0, |_| false);
        assert_eq!(handler.target, pose(3.0));
    }

    /// A linear handler closes a third, then half, then all of what is left.
    #[test]
    fn a_linear_update_closes_the_rest_over_its_steps() {
        let mut handler = LinearInterpolation::new(3, pose(0.0));
        let path = PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0));
        handler.interpolate_to(pose(0.0), Some(&path), None);
        let mut at = pose(0.0);
        let xs: Vec<f64> = (0..4)
            .map(|_| {
                at = handler.interpolate(at, |_| true).unwrap_or(at);
                at.position.x
            })
            .collect();
        assert_close(&xs, &[1.0, 2.0, 3.0, 3.0]);
    }

    /// A linear handler's target follows an entity moved meanwhile too.
    #[test]
    fn a_linear_target_follows_an_entity_moved_meanwhile() {
        let mut handler = LinearInterpolation::new(3, pose(0.0));
        let path = PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0));
        handler.interpolate_to(pose(0.0), Some(&path), None);
        handler.interpolate(pose(0.0), |_| true);
        handler.interpolate(pose(11.0), |_| true);
        assert_close(&[handler.target.position.x], &[13.0]);
    }

    /// An update to the pose it is already walking to adds nothing.
    #[test]
    fn the_same_target_is_not_walked_twice() {
        let mut handler = SteppedInterpolation::new(3, pose(0.0));
        let path = PositionPath::Linear(DVec3::new(3.0, 0.0, 0.0));
        handler.interpolate_to(pose(0.0), Some(&path), None);
        handler.interpolate_to(pose(0.0), Some(&path), None);
        assert_eq!(handler.remaining_ticks, 3.0);
    }
}
