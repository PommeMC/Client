use glam::camera::rh::{proj, view};
use glam::{DVec3, FloatExt, Mat3, Mat4, Quat, Vec2, Vec3};

use crate::app::input::InputState;
use crate::entity::HURT_DURATION;
use crate::entity::components::{LookDirection, Position};
use crate::renderer::pipelines::sky::SkyState;
use crate::world::block::model::CardinalLightType;

pub const DEFAULT_FOV_DEGREES: f32 = 70.0;
#[allow(dead_code)]
pub const MIN_FOV_DEGREES: f32 = 30.0;
#[allow(dead_code)]
pub const MAX_FOV_DEGREES: f32 = 110.0;
const NEAR: f32 = 0.1;
/// Near plane of distant terrain's projection. Its nearest column is past
/// the loaded chunks, so a near plane this far out keeps depth precise
/// across thousands of blocks.
const DISTANT_NEAR: f32 = 16.0;
/// Floor of the dynamic far plane (vanilla floors at `cloudRange * 16`
/// instead; pomme's fixed-reach clouds derive their fade from this).
pub(crate) const MIN_FAR: f32 = 1000.0;
/// Controller look speed in degrees per second, scaled by frame delta.
const CONTROLLER_SENSITIVITY: f32 = 150.0;
/// Vanilla `Attributes.CAMERA_DISTANCE`'s default.
pub const THIRD_PERSON_DISTANCE: f32 = 4.0;

fn death_duration(death_time: f32) -> f32 {
    death_time.clamp(0.0, 20.0)
}

fn death_roll_degrees(death_time: f32) -> f32 {
    let duration = death_duration(death_time);
    40.0 - 8000.0 / (duration + 200.0)
}

fn death_fov_divisor(death_time: f32) -> f32 {
    let duration = death_duration(death_time);
    (1.0 - 500.0 / (duration + 500.0)) * 2.0 + 1.0
}

/// Vanilla mouse sensitivity curve from `MouseHandler.turnPlayer`, including
/// the 0.15 turn scale applied by `Entity.turn`.
///
/// TODO: `turnPlayer`'s other branches are unmodelled — `smoothCamera` and
/// scoping (`sensitivityMod` without the `* 8.0`).
fn mouse_sensitivity_multiplier(sensitivity: f32) -> f32 {
    let scaled = sensitivity * 0.6 + 0.2;
    scaled * scaled * scaled * 8.0 * 0.15
}

/// `turnPlayer`'s `invertMouseX`/`Y` negation.
fn invert_sign(invert: bool) -> f32 {
    if invert { -1.0 } else { 1.0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    FirstPerson,
    ThirdPersonBack,
    ThirdPersonFront,
}

impl CameraMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::FirstPerson => Self::ThirdPersonBack,
            Self::ThirdPersonBack => Self::ThirdPersonFront,
            Self::ThirdPersonFront => Self::FirstPerson,
        }
    }
}

/// Cloud graphics setting, mirroring vanilla's `CloudStatus` plus an off state.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CloudMode {
    Off,
    Fast,
    #[default]
    Fancy,
}

impl CloudMode {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::Fast,
            Self::Fast => Self::Fancy,
            Self::Fancy => Self::Off,
        }
    }

    /// Short label for the video-options row (the menu prefixes "Clouds: ").
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Fast => "Fast",
            Self::Fancy => "Fancy",
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Fast => 1,
            Self::Fancy => 2,
        }
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::Fast,
            _ => Self::Fancy,
        }
    }
}

/// Coefficients [a, b, c, d] for the six planes bounding the camera frustum.
pub type FrustumPlanes = [[f32; 4]; 6];

/// World-space render origin and origin-relative culling planes.
pub(crate) struct CameraFrustum {
    origin: DVec3,
    planes: FrustumPlanes,
}

impl CameraFrustum {
    pub(crate) fn origin(&self) -> DVec3 {
        self.origin
    }

    pub(super) fn planes(&self) -> &FrustumPlanes {
        &self.planes
    }

    pub fn contains(&self, position: DVec3) -> bool {
        let relative = (position - self.origin).as_vec3();
        self.planes
            .iter()
            .all(|[a, b, c, d]| a * relative.x + b * relative.y + c * relative.z + d >= 0.0)
    }
}

pub struct Camera {
    pub position: Position,
    pub look_dir: LookDirection,
    /// The first-person view along the bed while asleep; render-only.
    sleeping_look_dir: Option<LookDirection>,
    /// How much of this tick's turn by the player's vehicle the view hasn't
    /// reached yet (vanilla lerps `yRotO` to `yRot`); render-only.
    yaw_ease: f32,
    /// A spectated entity's view rotation, which the view takes in every mode
    /// (vanilla `Camera.setup` reads the camera entity's); render-only.
    entity_look_dir: Option<LookDirection>,
    pub mode: CameraMode,
    pub third_person_dist: f32,
    /// When set, render straight down from this many blocks above the pivot,
    /// ignoring `mode`/`look_dir`. Used by the chunk-load benchmark.
    top_down: Option<f32>,
    aspect_ratio: f32,
    pub base_fov_degrees: f32,
    fov_modifier: f32,
    old_fov_modifier: f32,
    /// Unsmoothed fluid multiplier from vanilla `modifyFovBasedOnDeathOrFluid`.
    fluid_fov_factor: f32,
    death_time: f32,
    /// Render-frame partial tick used to interpolate `fov_modifier` per frame.
    render_partial_tick: f32,
    bob_walk_dist: f32,
    bob_amount: f32,
    bob_enabled: bool,
    hurt_time: u8,
    hurt_dir: f32,
    damage_tilt_strength: f32,
    /// Projection far plane, scaled with render distance (vanilla
    /// `Camera.depthFar` = render distance in blocks * 4).
    depth_far: f32,
}

impl Camera {
    pub fn new(aspect_ratio: f32) -> Self {
        Self {
            position: Position::default(),
            look_dir: LookDirection::default(),
            sleeping_look_dir: None,
            yaw_ease: 0.0,
            entity_look_dir: None,
            mode: CameraMode::FirstPerson,
            third_person_dist: THIRD_PERSON_DISTANCE,
            top_down: None,
            aspect_ratio,
            base_fov_degrees: DEFAULT_FOV_DEGREES,
            fov_modifier: 1.0,
            old_fov_modifier: 1.0,
            fluid_fov_factor: 1.0,
            death_time: 0.0,
            render_partial_tick: 1.0,
            bob_walk_dist: 0.0,
            bob_amount: 0.0,
            bob_enabled: false,
            hurt_time: 0,
            hurt_dir: 0.0,
            damage_tilt_strength: 1.0,
            depth_far: MIN_FAR,
        }
    }

    pub fn set_render_distance(&mut self, chunks: u32) {
        self.depth_far = ((chunks * 16 * 4) as f32).max(MIN_FAR);
    }

    pub fn set_view_bob(&mut self, walk_dist: f32, bob: f32, enabled: bool) {
        self.bob_walk_dist = walk_dist;
        self.bob_amount = bob;
        self.bob_enabled = enabled;
    }

    pub fn set_hurt(&mut self, hurt_time: u8, hurt_dir: f32, damage_tilt_strength: f32) {
        self.hurt_time = hurt_time;
        self.hurt_dir = hurt_dir;
        self.damage_tilt_strength = damage_tilt_strength;
    }

    /// Vanilla applies `bobHurt` (death roll, then hurt tilt) before `bobView`.
    /// The same composed transform is also applied to the first-person
    /// arm/item.
    pub fn view_effect_matrix(&self) -> Mat4 {
        self.death_matrix() * self.hurt_matrix() * self.bob_matrix()
    }

    fn death_matrix(&self) -> Mat4 {
        if self.death_time <= 0.0 || self.top_down.is_some() {
            return Mat4::IDENTITY;
        }
        Mat4::from_rotation_z(death_roll_degrees(self.death_time).to_radians())
    }

    /// Replicates the damage portion of vanilla `GameRenderer.bobHurt`.
    fn hurt_matrix(&self) -> Mat4 {
        if self.top_down.is_some() {
            return Mat4::IDENTITY;
        }
        let hurt = self.hurt_time as f32 - self.render_partial_tick;
        if hurt < 0.0 {
            return Mat4::IDENTITY;
        }
        use std::f32::consts::PI;
        let hurt = (hurt / HURT_DURATION as f32).powi(4);
        let tilt_deg = -(hurt * PI).sin() * 14.0 * self.damage_tilt_strength;
        let dir = self.hurt_dir.to_radians();
        Mat4::from_rotation_y(-dir)
            * Mat4::from_rotation_z(tilt_deg.to_radians())
            * Mat4::from_rotation_y(dir)
    }

    /// Replicates vanilla `GameRenderer.bobView`. Identity when disabled, not
    /// in first person, or at rest.
    fn bob_matrix(&self) -> Mat4 {
        if !self.bob_enabled
            || self.mode != CameraMode::FirstPerson
            || self.bob_amount == 0.0
            || self.top_down.is_some()
        {
            return Mat4::IDENTITY;
        }
        use std::f32::consts::PI;
        // Vanilla's `backwardsInterpolatedWalkDistance` is the negated walk
        // distance.
        let f = -self.bob_walk_dist;
        let bob = self.bob_amount;
        let tx = (f * PI).sin() * bob * 0.5;
        let ty = -((f * PI).cos() * bob).abs();
        let roll_deg = (f * PI).sin() * bob * 3.0;
        let pitch_deg = ((f * PI - 0.2).cos() * bob).abs() * 5.0;
        Mat4::from_translation(Vec3::new(tx, ty, 0.0))
            * Mat4::from_rotation_z(roll_deg.to_radians())
            * Mat4::from_rotation_x(pitch_deg.to_radians())
    }

    pub fn update_look(
        &mut self,
        input: &mut InputState,
        dt: f32,
        sensitivity: f32,
        invert_x: bool,
        invert_y: bool,
    ) {
        if let Some(look_vec) = input.get_gamepad_right_analog() {
            self.update_gamepad_look(look_vec, dt, invert_x, invert_y);
        }

        if input.is_cursor_captured() {
            let (dx, dy) = input.consume_mouse_delta();
            let mouse_sensitivity = mouse_sensitivity_multiplier(sensitivity);
            self.turn(
                dx as f32 * mouse_sensitivity * invert_sign(invert_x),
                dy as f32 * mouse_sensitivity * invert_sign(invert_y),
            );
        }
    }

    /// gilrs reports stick-up as `+y` and `x_rot` is positive downwards, so
    /// the un-inverted case negates pitch.
    fn update_gamepad_look(&mut self, look_vec: Vec2, dt: f32, invert_x: bool, invert_y: bool) {
        let step = CONTROLLER_SENSITIVITY * dt;
        self.turn(
            look_vec.x * invert_sign(invert_x) * step,
            -look_vec.y * invert_sign(invert_y) * step,
        );
    }

    /// Vanilla `Entity.turn`: add the already-scaled deltas, clamping pitch
    /// (in `LookDirection::new`). Yaw accumulates unwrapped; wrapping it would
    /// send a fake ~360° rotation delta.
    fn turn(&mut self, y_rot_delta: f32, x_rot_delta: f32) {
        let y_rot_deg = self.look_dir.y_rot_deg() + y_rot_delta;
        let x_rot_deg = self.look_dir.x_rot_deg() + x_rot_delta;
        self.look_dir = LookDirection::new(y_rot_deg, x_rot_deg);
    }

    pub fn set_aspect_ratio(&mut self, aspect: f32) {
        self.aspect_ratio = aspect;
    }

    pub fn reset(&mut self, position: Position, look_dir: LookDirection) {
        self.position = position;
        self.look_dir = look_dir;
    }

    pub fn set_look_dir(&mut self, look_dir: LookDirection) {
        self.look_dir = look_dir;
    }

    pub fn sync_pos(&mut self, position: Position) {
        self.position = position
    }

    pub fn set_sleeping_look(&mut self, yaw_deg: Option<f32>) {
        self.sleeping_look_dir = yaw_deg.map(|yaw| {
            // `LivingEntity.tick` zeroes xRot while sleeping; yaw stays the
            // entity's.
            self.look_dir = LookDirection::new(self.look_dir.y_rot_deg(), 0.0);
            LookDirection::new(yaw, 0.0)
        });
    }

    pub fn set_entity_look(&mut self, look_dir: Option<LookDirection>) {
        self.entity_look_dir = look_dir;
    }

    pub fn set_yaw_ease(&mut self, yaw_ease: f32) {
        self.yaw_ease = yaw_ease;
    }

    pub fn render_look_dir(&self) -> LookDirection {
        if let Some(look_dir) = self.entity_look_dir {
            return look_dir;
        }
        let look_dir = LookDirection::new(
            self.look_dir.y_rot_deg() - self.yaw_ease,
            self.look_dir.x_rot_deg(),
        );
        if self.mode == CameraMode::FirstPerson {
            self.sleeping_look_dir.unwrap_or(look_dir)
        } else {
            look_dir
        }
    }

    /// Render-space anchor: the camera's block position (vanilla
    /// `CameraBlockPos`). World positions are rebased against it in f64
    /// before narrowing to f32, keeping full precision near the camera even
    /// at extreme coordinates (no stripe lands at 2^24). Never narrow the
    /// anchor itself to f32 — its components are integers, exact in i32 and
    /// f64 but not in f32 past 2^24.
    pub fn anchor(&self) -> DVec3 {
        self.position.floor()
    }

    pub fn update_fov_modifier(&mut self, target: f32) {
        self.old_fov_modifier = self.fov_modifier;
        self.fov_modifier += (target - self.fov_modifier) * 0.5;
        self.fov_modifier = self.fov_modifier.clamp(0.1, 1.5);
    }

    pub fn set_fluid_fov_factor(&mut self, factor: f32) {
        self.fluid_fov_factor = factor;
    }

    pub fn set_death_time(&mut self, death_time: f32) {
        self.death_time = death_time.max(0.0);
    }

    pub fn set_render_partial_tick(&mut self, partial_tick: f32) {
        self.render_partial_tick = partial_tick;
    }

    pub fn fov_radians(&self, partial_tick: f32) -> f32 {
        let modifier = self.old_fov_modifier.lerp(self.fov_modifier, partial_tick);
        let mut fov = self.base_fov_degrees * modifier;
        if self.death_time > 0.0 {
            fov /= death_fov_divisor(self.death_time);
        }
        (fov * self.fluid_fov_factor).to_radians()
    }

    /// Vanilla `calculateHudFov`: the hand/item projection starts at 70° and
    /// receives death/fluid FOV effects, but not the dynamic player FOV
    /// modifier.
    pub fn hud_fov_radians(&self) -> f32 {
        let mut fov = DEFAULT_FOV_DEGREES;
        if self.death_time > 0.0 {
            fov /= death_fov_divisor(self.death_time);
        }
        (fov * self.fluid_fov_factor).to_radians()
    }

    pub(super) fn frustum(&self, origin: DVec3) -> CameraFrustum {
        CameraFrustum {
            origin,
            planes: self.frustum_planes(),
        }
    }

    pub fn frustum_planes(&self) -> FrustumPlanes {
        Self::planes_from_view_projection(self.culling_view_projection(self.culling_fov()))
    }

    /// Frustum planes for a FOV widened by `extra_radians` (clamped below
    /// 180°), giving an "about to be seen" margin for occlusion-gated mesh
    /// scheduling.
    pub fn frustum_planes_dilated(&self, extra_radians: f32) -> FrustumPlanes {
        let fov = (self.culling_fov() + extra_radians).min(2.96);
        Self::planes_from_view_projection(self.culling_view_projection(fov))
    }

    fn culling_fov(&self) -> f32 {
        // Vanilla createProjectionMatrixForCulling never culls narrower than
        // the configured base FOV, even when death/fluid effects narrow render
        // FOV.
        self.fov_radians(self.render_partial_tick)
            .max(self.base_fov_degrees.to_radians())
    }

    fn culling_view_projection(&self, fov: f32) -> Mat4 {
        let (forward, up) = self.view_basis();
        // Vanilla prepares the cull frustum before bobHurt/bobView are applied.
        let view = view::look_to_mat4(Vec3::ZERO, forward, up);
        let mut proj = proj::directx::perspective(fov, self.aspect_ratio, NEAR, self.depth_far);
        proj.y_axis.y *= -1.0;
        proj * view
    }

    pub fn planes_from_view_projection(m: Mat4) -> FrustumPlanes {
        let mt = m.transpose();
        let r0 = mt.x_axis;
        let r1 = mt.y_axis;
        let r2 = mt.z_axis;
        let r3 = mt.w_axis;

        let raw = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 + r2, r3 - r2];

        let mut planes = FrustumPlanes::default();
        for (i, v) in raw.iter().enumerate() {
            let len = (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
            if len > 0.0 {
                planes[i] = [v.x / len, v.y / len, v.z / len, v.w / len];
            }
        }
        planes
    }

    pub fn third_person_offset(&self) -> Vec3 {
        if let Some(height) = self.top_down {
            return Vec3::new(0.0, height, 0.0);
        }
        let fwd = self.render_look_dir().as_vec();
        match self.mode {
            CameraMode::FirstPerson => Vec3::ZERO,
            CameraMode::ThirdPersonBack => -fwd * self.third_person_dist,
            CameraMode::ThirdPersonFront => fwd * self.third_person_dist,
        }
    }

    /// Screen-space right/up axes for camera-facing particle billboards.
    /// Equivalent to rotating quad corners by vanilla's roll-free camera
    /// quaternion; derived from yaw/pitch analytically so there's no
    /// degeneracy looking straight up or down.
    pub fn billboard_axes(&self) -> (Vec3, Vec3) {
        if self.top_down.is_some() {
            // Looking straight down with north up.
            return (Vec3::X, Vec3::NEG_Z);
        }
        let look_dir = self.render_look_dir();
        let (sin_yaw, cos_yaw) = look_dir.y_rot_rad().sin_cos();
        let (sin_pitch, cos_pitch) = look_dir.x_rot_rad().sin_cos();
        let right = Vec3::new(-cos_yaw, 0.0, -sin_yaw);
        let up = Vec3::new(-sin_yaw * sin_pitch, cos_pitch, cos_yaw * sin_pitch);
        if self.mode == CameraMode::ThirdPersonFront {
            // The camera faces the opposite way: right flips, up stays.
            (-right, up)
        } else {
            (right, up)
        }
    }

    /// Vanilla `Camera.rotation`, which billboards face the camera with:
    /// local +X to the camera's right, +Y up and +Z back toward it.
    pub fn orientation(&self) -> Mat3 {
        let (right, up) = self.billboard_axes();
        Mat3::from_cols(right, up, right.cross(up))
    }

    pub fn billboard_rotation(&self) -> Quat {
        Quat::from_mat3(&self.orientation()).normalize()
    }

    /// Vanilla `Camera.yRot` and `xRot` in degrees: in front of the player
    /// it turns around and its pitch flips.
    pub fn rotation_deg(&self) -> (f32, f32) {
        let look = self.render_look_dir();
        if self.mode == CameraMode::ThirdPersonFront {
            (look.y_rot_deg() + 180.0, -look.x_rot_deg())
        } else {
            (look.y_rot_deg(), look.x_rot_deg())
        }
    }

    /// The way the camera looks (vanilla `Camera.forwardVector`).
    pub fn forward(&self) -> Vec3 {
        self.view_basis().0
    }

    /// Forward and up vectors for the view matrix, accounting for the top-down
    /// override and front-facing third person.
    fn view_basis(&self) -> (Vec3, Vec3) {
        if self.top_down.is_some() {
            // Looking straight down Y; Y can't be the up hint, so use -Z (north
            // up).
            return (Vec3::NEG_Y, Vec3::NEG_Z);
        }
        let look_dir = self.render_look_dir().as_vec();
        let forward = if self.mode == CameraMode::ThirdPersonFront {
            -look_dir
        } else {
            look_dir
        };
        // World up is collinear with `forward` at ±90° pitch; the billboard
        // up axis stays defined there.
        let (_, up) = self.billboard_axes();
        (forward, up)
    }

    pub fn top_down(&self) -> Option<f32> {
        self.top_down
    }

    /// Frame a straight-down view roughly fitting `radius_blocks` vertically
    /// under the current FOV, sitting just inside the far plane. The factor
    /// pulls in a bit closer than an exact fit so the load area fills more
    /// of the screen.
    pub fn frame_top_down(&mut self, radius_blocks: f32) {
        let half_fov = self.fov_radians(1.0) / 2.0;
        let height = (radius_blocks / half_fov.tan() * 0.8).min(self.depth_far - 64.0);
        self.top_down = Some(height);
    }

    pub fn clear_top_down(&mut self) {
        self.top_down = None;
    }

    pub fn view_projection(&self) -> Mat4 {
        self.view_projection_with_fov(self.fov_radians(self.render_partial_tick))
    }

    pub fn sky_view_projection(&self) -> Mat4 {
        let (forward, up) = self.view_basis();
        // Vanilla renders the sky under the same level projection that already
        // contains bobHurt (death roll + hurt tilt) followed by bobView. Keep
        // the full view effect while omitting only camera translation.
        let view = self.view_effect_matrix() * view::look_to_mat4(Vec3::ZERO, forward, up);
        let mut proj = proj::directx::perspective(
            self.fov_radians(self.render_partial_tick),
            self.aspect_ratio,
            NEAR,
            self.depth_far,
        );
        proj.y_axis.y *= -1.0; // Vulkan NDC has +Y down
        proj * view
    }

    /// Vanilla `GameRenderer.renderItemInHand`'s pose base: the inverse view
    /// rotation, then the view bob, which carries first-person normals into
    /// world space for `Lighting.Entry.LEVEL`.
    pub fn hand_pose(&self) -> Mat4 {
        let (forward, up) = self.view_basis();
        view::look_to_mat4(Vec3::ZERO, forward, up).inverse() * self.view_effect_matrix()
    }

    /// What a shader pack sees as `gbufferModelView` and `gbufferProjection`:
    /// the eye-relative view with its bob, and an OpenGL projection.
    pub fn pack_matrices(&self) -> (Mat4, Mat4) {
        let (forward, up) = self.view_basis();
        let view = self.view_effect_matrix() * view::look_to_mat4(Vec3::ZERO, forward, up);
        let projection = proj::opengl::perspective(
            self.fov_radians(self.render_partial_tick),
            self.aspect_ratio,
            NEAR,
            self.depth_far,
        );
        (view, projection)
    }

    /// The near and far planes, in blocks.
    pub fn planes(&self) -> (f32, f32) {
        (NEAR, self.depth_far)
    }

    /// The eye relative to [`Self::anchor`], as the world shaders place it.
    pub fn eye_from_anchor(&self) -> Vec3 {
        (*self.position - self.anchor()).as_vec3() + self.third_person_offset()
    }

    /// Vanilla `Camera.getViewRotationProjectionMatrix`: rotation-only view
    /// times the GL-convention projection — no view bob, no third-person
    /// translation, no Vulkan Y flip. Used by the locator bar's waypoint
    /// pitch test.
    pub fn view_rotation_projection(&self) -> Mat4 {
        let (forward, up) = self.view_basis();
        let view = view::look_to_mat4(Vec3::ZERO, forward, up);
        let proj = proj::opengl::perspective(
            self.fov_radians(self.render_partial_tick),
            self.aspect_ratio,
            NEAR,
            self.depth_far,
        );
        proj * view
    }

    /// Camera yaw/pitch in degrees as vanilla `Camera.setRotation` sees them:
    /// the mirrored third-person view turns around (yaw + 180, pitch negated).
    pub fn effective_look_deg(&self) -> (f32, f32) {
        let look_dir = self.render_look_dir();
        let yaw = look_dir.y_rot_deg();
        let pitch = look_dir.x_rot_deg();
        if self.mode == CameraMode::ThirdPersonFront {
            (yaw + 180.0, -pitch)
        } else {
            (yaw, pitch)
        }
    }

    pub fn fov_degrees(&self) -> f32 {
        self.fov_radians(self.render_partial_tick).to_degrees()
    }

    pub fn view_projection_with_fov(&self, fov: f32) -> Mat4 {
        self.view_projection_with_planes(fov, NEAR, self.depth_far)
    }

    /// The view projection distant terrain draws with, out to `far` blocks.
    pub fn distant_view_projection(&self, far: f32) -> Mat4 {
        self.view_projection_with_planes(
            self.fov_radians(self.render_partial_tick),
            DISTANT_NEAR,
            far,
        )
    }

    /// [`Self::distant_view_projection`] with the field of view widened by
    /// `extra_radians` (clamped below 180°): what is about to come into view.
    pub fn distant_view_projection_dilated(&self, far: f32, extra_radians: f32) -> Mat4 {
        let fov = (self.fov_radians(self.render_partial_tick) + extra_radians).min(2.96);
        self.view_projection_with_planes(fov, DISTANT_NEAR, far)
    }

    fn view_projection_with_planes(&self, fov: f32, near: f32, far: f32) -> Mat4 {
        let (forward, up) = self.view_basis();
        let view = self.view_effect_matrix() * view::look_to_mat4(Vec3::ZERO, forward, up);
        let mut proj = proj::directx::perspective(fov, self.aspect_ratio, near, far);
        proj.y_axis.y *= -1.0; // Vulkan NDC has +Y down
        proj * view
    }
}

#[repr(C)]
#[derive(Debug, Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    /// xyz: eye position relative to the render anchor (small, full f32
    /// precision; see `Camera::anchor`), w: fog start. All world-space data
    /// is uploaded anchor-relative, so shaders never see large floats.
    camera_pos: [f32; 4],
    fog_color: [f32; 4],
    /// xyz: the anchor as integers (vanilla `CameraBlockPos`); chunk.vert
    /// subtracts it from the absolute integer section origins. w: 1 under
    /// the nether's directional light, 2 under the GUI entity light
    /// (`light.glsl`).
    camera_block: [i32; 4],
    /// xy: the environmental fog band (vanilla `environmentalStart/End`,
    /// spherical), layered by max() over the render-distance band in the .w
    /// lanes above. Appended last so shaders that don't fog can keep their
    /// shorter prefix declarations.
    fog_env: [f32; 4],
}

// Vanilla FogType.WATER defaults (EnvironmentAttributes): color 0xFF050533,
// start -8, end 96. Vanilla scales end by getWaterVision() (min 0.25); we use
// vision = 1.0. TODO: water-vision ramp (fog brightens as the eyes adjust) and
// lava fog.
pub const WATER_FOG_COLOR: [f32; 3] = [5.0 / 255.0, 5.0 / 255.0, 51.0 / 255.0];
const WATER_FOG_START: f32 = -8.0;
const WATER_FOG_END: f32 = 96.0;

impl CameraUniform {
    /// The camera with its fog: `sky`'s fog colour, and the environmental band
    /// from its fog distances, scaled by `haze_scale` out of water (distant
    /// terrain stretches the haze over its distance).
    /// TODO: the rain offsets `AtmosphericFogEnvironment` applies to them.
    pub fn new(
        camera: &Camera,
        sky: &SkyState,
        render_distance_chunks: u32,
        eyes_in_water: bool,
        haze_scale: f32,
    ) -> Self {
        let fog_color = sky.fog_color.to_array();
        let anchor = camera.anchor();
        let offset = camera.third_person_offset();
        let pos = (*camera.position - anchor).as_vec3() + offset;
        // Vanilla render-distance fog band: the last clamp(blocks / 10, 4, 64)
        // blocks, cylindrical. The environmental band (spherical ambient haze)
        // layers over it in the shader by max(). The top-down benchmark view
        // sits hundreds of blocks up, so both bands push past the far plane to
        // keep the whole loaded area visible.
        let blocks = (render_distance_chunks * 16) as f32;
        let span = (blocks / 10.0).clamp(4.0, 64.0);
        let (fog_start, fog_end, env_start, env_end, fog_rgb) = if camera.top_down().is_some() {
            let far = camera.depth_far;
            (far, far, far, far, fog_color)
        } else if eyes_in_water {
            // Vanilla's water fog is the environmental pair; the
            // render-distance band still applies on top (FogRenderer always
            // overwrites renderDistanceStart/End after the environment runs).
            (
                blocks - span,
                blocks,
                WATER_FOG_START,
                WATER_FOG_END,
                WATER_FOG_COLOR,
            )
        } else {
            let attributes = &sky.attributes;
            (
                blocks - span,
                blocks,
                attributes.fog_start_distance * haze_scale,
                attributes.fog_end_distance * haze_scale,
                fog_color,
            )
        };
        Self {
            view_proj: camera.view_projection().to_cols_array_2d(),
            camera_pos: [pos.x, pos.y, pos.z, fog_start],
            fog_color: [fog_rgb[0], fog_rgb[1], fog_rgb[2], fog_end],
            camera_block: anchor.as_ivec3().extend(0).to_array(),
            fog_env: [env_start, env_end, 0.0, 0.0],
        }
        .with_cardinal_light(sky.cardinal_light)
    }

    /// Lights directional shading (`light.glsl`) as `cardinal_light` does.
    pub fn with_cardinal_light(mut self, cardinal_light: CardinalLightType) -> Self {
        self.camera_block[3] = i32::from(cardinal_light == CardinalLightType::Nether);
        self
    }

    /// Lights directional shading (`light.glsl`) as an entity in a GUI box;
    /// only the world-lit item shader reads it.
    pub fn with_entity_in_ui_light(mut self) -> Self {
        self.camera_block[3] = 2;
        self
    }

    /// Unfogged camera: both bands at `f32::MAX` like vanilla's empty fog
    /// buffer (a zero band reads as "everything past 0 is fogged").
    pub fn with_view_proj(view_proj: Mat4) -> Self {
        Self {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: [0.0, 0.0, 0.0, f32::MAX],
            fog_color: [0.0, 0.0, 0.0, f32::MAX],
            camera_block: [0; 4],
            fog_env: [f32::MAX, f32::MAX, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_mat4_close(actual: Mat4, expected: Mat4, context: &str) {
        let actual = actual.to_cols_array();
        let expected = expected.to_cols_array();
        for (index, (actual, expected)) in actual.into_iter().zip(expected).enumerate() {
            assert!(
                (actual - expected).abs() < 1e-6,
                "{context}: matrix element {index} was {actual}, expected {expected}"
            );
        }
    }

    /// In front of the player the camera turns around and its pitch flips.
    #[test]
    fn the_front_camera_faces_back() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.set_look_dir(LookDirection::new(30.0, 20.0));
        assert_eq!(camera.rotation_deg(), (30.0, 20.0));
        camera.mode = CameraMode::ThirdPersonFront;
        assert_eq!(camera.rotation_deg(), (210.0, -20.0));
    }

    #[test]
    fn hurt_matrix_matches_vanilla_timing_direction_and_damage_tilt() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.set_render_partial_tick(0.5);
        camera.set_hurt(6, 90.0, 0.5);

        let hurt = ((6.0_f32 - 0.5) / HURT_DURATION as f32).powi(4);
        let tilt = -(hurt * std::f32::consts::PI).sin() * 14.0 * 0.5;
        let dir = 90.0_f32.to_radians();
        let expected = Mat4::from_rotation_y(-dir)
            * Mat4::from_rotation_z(tilt.to_radians())
            * Mat4::from_rotation_y(dir);
        assert_mat4_close(
            camera.hurt_matrix(),
            expected,
            "directional half-strength hurt transform",
        );

        camera.set_hurt(6, 90.0, 0.0);
        assert_mat4_close(
            camera.hurt_matrix(),
            Mat4::IDENTITY,
            "zero Damage Tilt must disable hurt-camera rotation",
        );

        camera.set_hurt(0, 90.0, 1.0);
        assert_mat4_close(
            camera.hurt_matrix(),
            Mat4::IDENTITY,
            "expired hurt timing must not rotate the camera",
        );
    }

    #[test]
    fn view_basis_stays_finite_and_upright_at_pitch_limits() {
        let mut camera = Camera::new(16.0 / 9.0);
        for pitch in [-90.0, 90.0] {
            camera.look_dir = LookDirection::new(37.0, pitch);
            let (forward, up) = camera.view_basis();
            assert!(forward.is_finite() && up.is_finite());
            assert!((forward.length() - 1.0).abs() < 1e-6);
            assert!((up.length() - 1.0).abs() < 1e-6);
            assert!(forward.dot(up).abs() < 1e-6);
            assert!(camera.view_projection().is_finite());
        }
    }

    #[test]
    fn death_effects_do_not_rotate_or_narrow_culling_frustum() {
        let mut camera = Camera::new(16.0 / 9.0);
        let alive = camera.frustum_planes();
        camera.death_time = 20.0;
        let dead = camera.frustum_planes();

        for (alive_plane, dead_plane) in alive.iter().zip(dead.iter()) {
            for (alive_value, dead_value) in alive_plane.iter().zip(dead_plane.iter()) {
                assert!(
                    (alive_value - dead_value).abs() < 1e-6,
                    "death render effects must not alter Vanilla's culling frustum"
                );
            }
        }
    }

    #[test]
    fn fov_modifier_tick_keeps_render_boundary_continuous() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.old_fov_modifier = 1.0;
        camera.fov_modifier = 1.2;
        let previous_tick_end = camera.fov_radians(1.0);

        camera.update_fov_modifier(1.0);

        assert!(
            (camera.fov_radians(0.0) - previous_tick_end).abs() < 1e-6,
            "advancing old_fov_modifier each tick must keep FOV continuous when partial_tick resets"
        );
    }

    #[test]
    fn hud_fov_uses_death_effect_without_dynamic_modifier() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.base_fov_degrees = 110.0;
        camera.old_fov_modifier = 1.5;
        camera.fov_modifier = 1.5;
        camera.death_time = 20.0;
        camera.fluid_fov_factor = 0.9;

        let expected = (DEFAULT_FOV_DEGREES / death_fov_divisor(20.0) * 0.9).to_radians();
        assert!(
            (camera.hud_fov_radians() - expected).abs() < 1e-6,
            "hand FOV must use vanilla's fixed 70-degree HUD base with death/fluid effects"
        );
    }

    #[test]
    fn sky_projection_uses_full_level_view_effect_without_translation() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.death_time = 20.0;
        camera.set_render_partial_tick(0.5);
        camera.set_hurt(6, 35.0, 0.75);
        camera.set_view_bob(1.25, 0.08, true);

        let (forward, up) = camera.view_basis();
        let view = camera.view_effect_matrix() * view::look_to_mat4(Vec3::ZERO, forward, up);
        let mut projection = proj::directx::perspective(
            camera.fov_radians(camera.render_partial_tick),
            camera.aspect_ratio,
            NEAR,
            camera.depth_far,
        );
        projection.y_axis.y *= -1.0;

        assert_mat4_close(
            camera.sky_view_projection(),
            projection * view,
            "sky must share death, hurt, and view-bob effects with the level projection",
        );
    }

    #[test]
    fn death_camera_effects_match_vanilla_boundaries() {
        assert_eq!(death_roll_degrees(0.0), 0.0);
        assert!((death_roll_degrees(20.0) - (40.0 - 8000.0 / 220.0)).abs() < 1e-6);
        assert_eq!(
            death_roll_degrees(200.0),
            death_roll_degrees(20.0),
            "death roll clamps at 20 ticks"
        );

        assert_eq!(death_fov_divisor(0.0), 1.0);
        assert!((death_fov_divisor(20.0) - ((1.0 - 500.0 / 520.0) * 2.0 + 1.0)).abs() < 1e-6);
        assert_eq!(
            death_fov_divisor(200.0),
            death_fov_divisor(20.0),
            "death FOV clamps at 20 ticks"
        );
    }

    #[test]
    fn sleeping_bed_yaw_is_render_only_but_pitch_is_authoritative() {
        let mut camera = Camera::new(16.0 / 9.0);
        camera.look_dir = LookDirection::new(37.0, -12.0);
        camera.set_sleeping_look(Some(90.0));
        assert_eq!(camera.look_dir.y_rot_deg(), 37.0);
        assert_eq!(camera.look_dir.x_rot_deg(), 0.0);
        assert_eq!(camera.effective_look_deg(), (90.0, 0.0));
        camera.mode = CameraMode::ThirdPersonBack;
        assert_eq!(camera.effective_look_deg(), (37.0, 0.0));
        camera.mode = CameraMode::FirstPerson;
        camera.set_sleeping_look(None);
        assert_eq!(camera.effective_look_deg(), (37.0, 0.0));
    }

    /// The midpoint is the multiplier pomme hardcoded before the slider
    /// existed.
    #[test]
    fn mouse_sensitivity_curve_matches_vanilla() {
        for (sensitivity, expected) in [(0.0, 0.0096), (0.5, 0.15), (1.0, 0.6144)] {
            assert!((mouse_sensitivity_multiplier(sensitivity) - expected).abs() < 1e-6);
        }
    }

    /// Vanilla `MouseHandler.turnPlayer` applies the invert option as a sign
    /// flip on the look delta, and only on the axis it names.
    #[test]
    fn gamepad_invert_y_flips_pitch_without_touching_yaw() {
        for (invert_y, expected_pitch) in [(false, -15.0), (true, 15.0)] {
            let mut camera = Camera::new(16.0 / 9.0);
            camera.update_gamepad_look(Vec2::new(0.2, 0.1), 1.0, false, invert_y);
            assert!(
                (camera.look_dir.x_rot_deg() - expected_pitch).abs() < 1e-5,
                "invert_y={invert_y} gave pitch {}, expected {expected_pitch}",
                camera.look_dir.x_rot_deg()
            );
            assert!(
                (camera.look_dir.y_rot_deg() - 30.0).abs() < 1e-5,
                "invert_y={invert_y} changed yaw to {}",
                camera.look_dir.y_rot_deg()
            );
        }
    }

    #[test]
    fn gamepad_invert_x_flips_yaw_without_touching_pitch() {
        for (invert_x, expected_yaw) in [(false, 30.0), (true, -30.0)] {
            let mut camera = Camera::new(16.0 / 9.0);
            camera.update_gamepad_look(Vec2::new(0.2, 0.1), 1.0, invert_x, false);
            assert!(
                (camera.look_dir.y_rot_deg() - expected_yaw).abs() < 1e-5,
                "invert_x={invert_x} gave yaw {}, expected {expected_yaw}",
                camera.look_dir.y_rot_deg()
            );
            assert!(
                (camera.look_dir.x_rot_deg() - (-15.0)).abs() < 1e-5,
                "invert_x={invert_x} changed pitch to {}",
                camera.look_dir.x_rot_deg()
            );
        }
    }
}
