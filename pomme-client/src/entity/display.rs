//! The client half of vanilla `Display`: its synced data, the render state
//! its `tick` builds (interpolated from the last one while a transformation
//! interpolation runs), and `calculateInterpolationProgress`.

use std::cell::Cell;

use glam::{Mat4, Quat, Vec3};
use pomme_registry::builtin::EntityKind;

use super::MetaValue;
use crate::ui::text::TextSpan;

/// `Display.TextDisplay.FLAG_*`.
pub const FLAG_SHADOW: u8 = 1;
pub const FLAG_SEE_THROUGH: u8 = 2;
pub const FLAG_USE_DEFAULT_BACKGROUND: u8 = 4;
const FLAG_ALIGN_LEFT: u8 = 8;
const FLAG_ALIGN_RIGHT: u8 = 16;

/// `BlockDisplay`, `ItemDisplay` and `TextDisplay`.
pub fn is_display(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::BlockDisplay | EntityKind::ItemDisplay | EntityKind::TextDisplay
    )
}

/// `com.mojang.math.Transformation`, as its four parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transformation {
    pub translation: Vec3,
    pub left_rotation: Quat,
    pub scale: Vec3,
    pub right_rotation: Quat,
}

impl Transformation {
    /// `Transformation.slerp`.
    fn slerp(&self, that: &Self, progress: f32) -> Self {
        Self {
            translation: self.translation.lerp(that.translation, progress),
            left_rotation: joml_slerp(self.left_rotation, that.left_rotation, progress),
            scale: self.scale.lerp(that.scale, progress),
            right_rotation: joml_slerp(self.right_rotation, that.right_rotation, progress),
        }
    }

    /// `Transformation.compose`: translation, left rotation, scale, right
    /// rotation.
    pub fn matrix(&self) -> Mat4 {
        use crate::renderer::entity_model::quat_matrix;
        Mat4::from_translation(self.translation)
            * quat_matrix(self.left_rotation)
            * Mat4::from_scale(self.scale)
            * quat_matrix(self.right_rotation)
    }
}

/// JOML `Quaternionf.slerp`, which, unlike glam's, takes unnormalized
/// quaternions as they are.
fn joml_slerp(from: Quat, to: Quat, alpha: f32) -> Quat {
    let cosom = from.dot(to);
    let abs_cosom = cosom.abs();
    let (scale0, mut scale1) = if 1.0 - abs_cosom > 1.0e-6 {
        let sin_sqr = 1.0 - abs_cosom * abs_cosom;
        let sinom = 1.0 / sin_sqr.sqrt();
        let omega = (sin_sqr * sinom).atan2(abs_cosom);
        (
            ((1.0 - alpha) * omega).sin() * sinom,
            (alpha * omega).sin() * sinom,
        )
    } else {
        (1.0 - alpha, alpha)
    };
    if cosom < 0.0 {
        scale1 = -scale1;
    }
    Quat::from_xyzw(
        scale0 * from.x + scale1 * to.x,
        scale0 * from.y + scale1 * to.y,
        scale0 * from.z + scale1 * to.z,
        scale0 * from.w + scale1 * to.w,
    )
}

/// `Display.BillboardConstraints`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Billboard {
    Fixed,
    Vertical,
    Horizontal,
    Center,
}

impl Billboard {
    /// `BY_ID`, out-of-range ids falling back to `FIXED`.
    fn by_id(id: u8) -> Self {
        match id {
            1 => Self::Vertical,
            2 => Self::Horizontal,
            3 => Self::Center,
            _ => Self::Fixed,
        }
    }
}

/// `Display.TextDisplay.Align`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Center,
    Left,
    Right,
}

/// A value its render state holds: constant, or eased from the previous
/// state's value at the update by the interpolation's progress.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lerped<T> {
    previous: T,
    current: T,
    interpolates: bool,
}

impl<T: Copy> Lerped<T> {
    fn constant(value: T) -> Self {
        Self {
            previous: value,
            current: value,
            interpolates: false,
        }
    }

    fn between(previous: T, current: T) -> Self {
        Self {
            previous,
            current,
            interpolates: true,
        }
    }

    fn get(&self, progress: f32, lerp: impl Fn(T, T, f32) -> T) -> T {
        if self.interpolates {
            lerp(self.previous, self.current, progress)
        } else {
            self.current
        }
    }
}

/// `Display.RenderState` and, for a text display,
/// `TextDisplay.TextRenderState`'s interpolated values.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RenderState {
    transformation: Lerped<Transformation>,
    billboard: Billboard,
    brightness: i32,
    shadow_radius: Lerped<f32>,
    shadow_strength: Lerped<f32>,
    text_opacity: Lerped<i32>,
    background: Lerped<i32>,
}

/// `LinearFloatInterpolator`.
fn lerp(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

/// `Mth.lerpInt`.
fn lerp_int(alpha: f32, from: i32, to: i32) -> i32 {
    from + (alpha * (to - from) as f32).floor() as i32
}

/// `ARGB.srgbLerp`: each channel with `lerpInt`.
pub(crate) fn argb_lerp(alpha: f32, from: i32, to: i32) -> i32 {
    let channel = |shift: u32| {
        let c = |argb: i32| (argb >> shift) & 0xFF;
        lerp_int(alpha, c(from), c(to)) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// A display entity's synced data (`Display` from index 8, then its
/// subclass's from 23) and the client state its `tick` keeps.
#[derive(Clone, Debug)]
pub struct DisplayState {
    kind: EntityKind,
    start_delta: i32,
    duration: i32,
    /// `DATA_POS_ROT_INTERPOLATION_DURATION_ID`: the steps a move eases over.
    pub pos_rot_duration: i32,
    translation: Vec3,
    scale: Vec3,
    left_rotation: Quat,
    right_rotation: Quat,
    billboard: u8,
    brightness: i32,
    view_range: f32,
    shadow_radius: f32,
    shadow_strength: f32,
    /// `DATA_WIDTH_ID` and `DATA_HEIGHT_ID`: the culling box, none if either
    /// is 0.
    pub width: f32,
    pub height: f32,
    glow_color: i32,
    /// `TextDisplay.DATA_TEXT_ID`, styled.
    pub text: Vec<TextSpan>,
    pub line_width: i32,
    background: i32,
    text_opacity: u8,
    flags: u8,
    /// `ItemDisplay.DATA_ITEM_DISPLAY_ID`: an `ItemDisplayContext` id.
    pub item_context: u8,
    update_start_tick: bool,
    update_duration: bool,
    update_render_state: bool,
    interpolation_start: i64,
    interpolation_duration: i32,
    /// `lastProgress`, which `calculateInterpolationProgress` sets as it
    /// draws.
    last_progress: Cell<f32>,
    render: Option<RenderState>,
}

impl DisplayState {
    /// `defineSynchedData`'s defaults.
    pub fn new(kind: EntityKind) -> Self {
        Self {
            kind,
            start_delta: 0,
            duration: 0,
            pos_rot_duration: 0,
            translation: Vec3::ZERO,
            scale: Vec3::ONE,
            left_rotation: Quat::IDENTITY,
            right_rotation: Quat::IDENTITY,
            billboard: 0,
            brightness: -1,
            view_range: 1.0,
            shadow_radius: 0.0,
            shadow_strength: 1.0,
            width: 0.0,
            height: 0.0,
            glow_color: -1,
            text: Vec::new(),
            line_width: 200,
            background: 0x40000000,
            text_opacity: 0xFF,
            flags: 0,
            item_context: 0,
            update_start_tick: false,
            update_duration: false,
            update_render_state: false,
            interpolation_start: i64::from(i32::MIN),
            interpolation_duration: 0,
            last_progress: Cell::new(0.0),
            render: None,
        }
    }

    /// `onSyncedDataUpdated` for data `index`.
    pub fn apply(&mut self, index: u8, value: MetaValue) {
        use MetaValue::{Byte, Float, Int, Quaternion, Vector3};
        let text = self.kind == EntityKind::TextDisplay;
        match (index, value) {
            (8, Int(v)) => {
                self.start_delta = v;
                self.update_start_tick = true;
            }
            (9, Int(v)) => {
                self.duration = v;
                self.update_duration = true;
            }
            (10, Int(v)) => self.pos_rot_duration = v,
            (11, Vector3(v)) => self.translation = Vec3::from(v),
            (12, Vector3(v)) => self.scale = Vec3::from(v),
            (13, Quaternion(q)) => self.left_rotation = Quat::from_array(q),
            (14, Quaternion(q)) => self.right_rotation = Quat::from_array(q),
            (15, Byte(v)) => self.billboard = v,
            (16, Int(v)) => self.brightness = v,
            (17, Float(v)) => self.view_range = v,
            (18, Float(v)) => self.shadow_radius = v,
            (19, Float(v)) => self.shadow_strength = v,
            (20, Float(v)) => self.width = v,
            (21, Float(v)) => self.height = v,
            (22, Int(v)) => self.glow_color = v,
            (24, Int(v)) if text => self.line_width = v,
            (25, Int(v)) if text => self.background = v,
            (26, Byte(v)) if text => self.text_opacity = v,
            (27, Byte(v)) if text => self.flags = v,
            (24, Byte(v)) if self.kind == EntityKind::ItemDisplay => {
                self.item_context = v;
                self.update_render_state = true;
                return;
            }
            _ => return,
        }
        // `RENDER_STATE_IDS` and `TEXT_RENDER_STATE_IDS`.
        if (11..=16).contains(&index) || (18..=19).contains(&index) || (text && index >= 24) {
            self.update_render_state = true;
        }
    }

    /// `TextDisplay.DATA_TEXT_ID`.
    pub fn set_text(&mut self, text: Vec<TextSpan>) {
        self.text = text;
        self.update_render_state = true;
    }

    /// `BlockDisplay.DATA_BLOCK_STATE_ID` and `ItemDisplay.DATA_ITEM_STACK_ID`
    /// changing.
    pub fn content_changed(&mut self) {
        self.update_render_state = true;
    }

    fn transformation(&self) -> Transformation {
        Transformation {
            translation: self.translation,
            left_rotation: self.left_rotation,
            scale: self.scale,
            right_rotation: self.right_rotation,
        }
    }

    /// The client side of `Display.tick` at the entity's `tick_count`.
    pub fn tick(&mut self, tick_count: u32) {
        if std::mem::take(&mut self.update_start_tick) {
            self.interpolation_start = i64::from(tick_count) + i64::from(self.start_delta);
        }
        if std::mem::take(&mut self.update_duration) {
            self.interpolation_duration = self.duration;
        }
        if std::mem::take(&mut self.update_render_state) {
            let fresh = self.fresh_render_state();
            // `createInterpolatedRenderState`: each value eases from where
            // the last state stood at `lastProgress`.
            let progress = self.last_progress.get();
            let render = match self.render.filter(|_| self.interpolation_duration != 0) {
                Some(last) => RenderState {
                    transformation: Lerped::between(
                        last.transformation(progress),
                        fresh.transformation.current,
                    ),
                    shadow_radius: Lerped::between(
                        last.shadow_radius(progress),
                        self.shadow_radius,
                    ),
                    shadow_strength: Lerped::between(
                        last.shadow_strength(progress),
                        self.shadow_strength,
                    ),
                    text_opacity: Lerped::between(
                        last.text_opacity(progress),
                        fresh.text_opacity.current,
                    ),
                    background: Lerped::between(last.background(progress), self.background),
                    ..fresh
                },
                None => fresh,
            };
            self.render = Some(render);
        }
    }

    /// `createFreshRenderState` and `createFreshTextRenderState`.
    fn fresh_render_state(&self) -> RenderState {
        RenderState {
            transformation: Lerped::constant(self.transformation()),
            billboard: Billboard::by_id(self.billboard),
            brightness: self.brightness,
            shadow_radius: Lerped::constant(self.shadow_radius),
            shadow_strength: Lerped::constant(self.shadow_strength),
            text_opacity: Lerped::constant(i32::from(self.text_opacity as i8)),
            background: Lerped::constant(self.background),
        }
    }

    /// `calculateInterpolationProgress` at `tick_count` plus `partial`,
    /// which it also keeps as `lastProgress`.
    pub fn interpolation_progress(&self, tick_count: u32, partial: f32) -> f32 {
        let duration = self.interpolation_duration;
        if duration <= 0 {
            return 1.0;
        }
        let since = (i64::from(tick_count) - self.interpolation_start) as f32 + partial;
        let progress = (since / duration as f32).clamp(0.0, 1.0);
        self.last_progress.set(progress);
        progress
    }

    /// The render state its `tick` last built, as drawn at `progress`; `None`
    /// before its first tick.
    pub fn render(&self, progress: f32) -> Option<DisplayRender> {
        let state = self.render?;
        Some(DisplayRender {
            transformation: state.transformation(progress),
            billboard: state.billboard,
            brightness: (state.brightness != -1).then_some(state.brightness),
            shadow_radius: state.shadow_radius(progress),
            shadow_strength: state.shadow_strength(progress),
            text_opacity: state.text_opacity(progress) as u8,
            background: state.background(progress),
        })
    }

    /// `getAlign`.
    pub fn align(&self) -> Align {
        if self.flags & FLAG_ALIGN_LEFT != 0 {
            Align::Left
        } else if self.flags & FLAG_ALIGN_RIGHT != 0 {
            Align::Right
        } else {
            Align::Center
        }
    }

    /// `getTeamColor`'s override, read live: the glow colour isn't one of
    /// `RENDER_STATE_IDS`.
    pub fn glow_color(&self) -> Option<u32> {
        (self.glow_color != -1).then_some(self.glow_color as u32)
    }

    pub fn has_flag(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// `Display.shouldRenderAtSqrDistance` at the client's entity view scale.
    pub fn in_view_range(&self, distance_sqr: f64, view_scale: f64) -> bool {
        distance_sqr < (f64::from(self.view_range) * 64.0 * view_scale).powi(2)
    }
}

impl RenderState {
    fn transformation(&self, progress: f32) -> Transformation {
        self.transformation.get(progress, |from, to, progress| {
            if progress >= 1.0 {
                to
            } else {
                from.slerp(&to, progress)
            }
        })
    }

    fn shadow_radius(&self, progress: f32) -> f32 {
        self.shadow_radius.get(progress, lerp)
    }

    fn shadow_strength(&self, progress: f32) -> f32 {
        self.shadow_strength.get(progress, lerp)
    }

    fn text_opacity(&self, progress: f32) -> i32 {
        self.text_opacity
            .get(progress, |from, to, p| lerp_int(p, from, to))
    }

    fn background(&self, progress: f32) -> i32 {
        self.background
            .get(progress, |from, to, p| argb_lerp(p, from, to))
    }
}

/// A display's render state at one frame's progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayRender {
    pub transformation: Transformation,
    pub billboard: Billboard,
    /// `brightnessOverride`, packed as `LightCoordsUtil` packs it.
    pub brightness: Option<i32>,
    pub shadow_radius: f32,
    pub shadow_strength: f32,
    /// `textOpacity`, a byte.
    pub text_opacity: u8,
    /// `backgroundColor`, ARGB.
    pub background: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticked(kind: EntityKind, data: &[(u8, MetaValue)], tick_count: u32) -> DisplayState {
        let mut d = DisplayState::new(kind);
        for &(index, value) in data {
            d.apply(index, value);
        }
        d.tick(tick_count);
        d
    }

    #[test]
    fn display_range_uses_both_the_server_range_and_client_view_scale() {
        let d = ticked(EntityKind::TextDisplay, &[(17, MetaValue::Float(0.5))], 1);
        assert!(!d.in_view_range(40.0_f64.powi(2), 1.0));
        assert!(d.in_view_range(40.0_f64.powi(2), 2.0));
        assert!(!d.in_view_range(64.0_f64.powi(2), 2.0));
    }

    /// With no interpolation the state is the synced data as is.
    #[test]
    fn a_fresh_state_is_the_synced_data() {
        let d = ticked(
            EntityKind::BlockDisplay,
            &[
                (11, MetaValue::Vector3([1.0, 2.0, 3.0])),
                (15, MetaValue::Byte(3)),
                (16, MetaValue::Int(0xF00F0)),
            ],
            1,
        );
        let r = d.render(d.interpolation_progress(1, 0.0)).unwrap();
        assert_eq!(r.transformation.translation, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(r.billboard, Billboard::Center);
        assert_eq!(r.brightness, Some(0xF00F0));
        assert_eq!(d.glow_color(), None);
    }

    /// The glow colour changes at once, without a render-state rebuild.
    #[test]
    fn the_glow_colour_is_read_live() {
        let mut d = ticked(EntityKind::BlockDisplay, &[], 1);
        d.apply(22, MetaValue::Int(0xFF0000));
        assert_eq!(d.glow_color(), Some(0xFF0000));
    }

    /// A change while a 10-tick interpolation runs eases from where the last
    /// state was drawn, starting `start_delta` ticks after the update.
    #[test]
    fn a_change_eases_over_the_duration() {
        let mut d = ticked(
            EntityKind::BlockDisplay,
            &[(9, MetaValue::Int(10)), (11, MetaValue::Vector3([0.0; 3]))],
            1,
        );
        d.apply(8, MetaValue::Int(0));
        d.apply(11, MetaValue::Vector3([10.0, 0.0, 0.0]));
        d.tick(2);
        let at = |tick, partial| {
            let progress = d.interpolation_progress(tick, partial);
            d.render(progress).unwrap().transformation.translation.x
        };
        assert_eq!(at(2, 0.0), 0.0);
        assert!((at(7, 0.0) - 5.0).abs() < 1e-4);
        assert_eq!(at(12, 0.0), 10.0);
    }

    /// The text display's style flags, opacity and background.
    #[test]
    fn text_flags_and_colours() {
        let d = ticked(
            EntityKind::TextDisplay,
            &[
                (26, MetaValue::Byte(0x80)),
                (27, MetaValue::Byte(FLAG_SHADOW | FLAG_ALIGN_RIGHT)),
            ],
            1,
        );
        let r = d.render(1.0).unwrap();
        assert_eq!(r.text_opacity, 0x80);
        assert_eq!(r.background, 0x40000000);
        assert!(d.has_flag(FLAG_SHADOW) && !d.has_flag(FLAG_SEE_THROUGH));
        assert_eq!(d.align(), Align::Right);
    }

    /// `ARGB.srgbLerp` steps each channel on its own.
    #[test]
    fn colours_ease_per_channel() {
        assert_eq!(
            argb_lerp(0.5, 0xFF000000_u32 as i32, 0x00FF0000),
            0x7F7F0000
        );
    }

    /// The matrix is translation, left rotation, scale, right rotation.
    #[test]
    fn the_matrix_composes_in_order() {
        let t = Transformation {
            translation: Vec3::X,
            scale: Vec3::splat(2.0),
            left_rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            right_rotation: Quat::IDENTITY,
        };
        let p = t.matrix().transform_point3(Vec3::X);
        assert!((p - Vec3::new(1.0, 0.0, -2.0)).length() < 1e-5);
    }
}
