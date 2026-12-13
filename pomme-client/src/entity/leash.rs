//! Vanilla `Leashable`: where a lead ties to the entity it leads and to the
//! entity that holds it (`getLeashOffset`, `getQuadLeashOffsets`,
//! `Entity.getRopeHoldPosition`).

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

use super::is_boat;

/// The size of an entity at the moment its lead is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeashBody {
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub is_baby: bool,
}

/// `Vec3.yRot`.
pub fn y_rot(v: DVec3, angle: f32) -> DVec3 {
    let (sin, cos) = f64::from(angle).sin_cos();
    DVec3::new(v.x * cos + v.z * sin, v.y, v.z * cos - v.x * sin)
}

/// `Vec3.xRot`.
pub fn x_rot(v: DVec3, angle: f32) -> DVec3 {
    let (sin, cos) = f64::from(angle).sin_cos();
    DVec3::new(v.x, v.y * cos + v.z * sin, v.z * cos - v.y * sin)
}

/// `Vec3.zRot`.
pub fn z_rot(v: DVec3, angle: f32) -> DVec3 {
    let (sin, cos) = f64::from(angle).sin_cos();
    DVec3::new(v.x * cos + v.y * sin, v.y * cos - v.x * sin, v.z)
}

fn offset(y: f32, z: f32) -> DVec3 {
    DVec3::new(0.0, f64::from(y), f64::from(z))
}

/// `Leashable.getLeashOffset` of each override, the default being the eye
/// height out front by 0.4 of the width. A camel's offset follows its pose
/// (`CamelSim::leash_offset`), which the lead extractor uses; this case is the
/// standing one it falls back to elsewhere.
pub fn leash_offset(kind: EntityKind, body: LeashBody) -> DVec3 {
    let LeashBody {
        width,
        height,
        eye_height: eye,
        is_baby,
    } = body;
    match kind {
        EntityKind::Allay => DVec3::new(0.0, f64::from(eye) * 0.6, f64::from(width) * 0.1),
        EntityKind::Bee => offset(0.5 * eye, width * 0.2),
        EntityKind::Camel | EntityKind::CamelHusk => {
            let (scale, sit_offset) = if is_baby {
                (0.6, 0.09375)
            } else {
                (1.0, 0.375)
            };
            DVec3::new(
                0.0,
                f64::from(height) - sit_offset - (0.2 * scale),
                f64::from(width * 0.56),
            )
        }
        EntityKind::Llama | EntityKind::TraderLlama => {
            DVec3::new(0.0, 0.75 * f64::from(eye), f64::from(width) * 0.5)
        }
        EntityKind::Ocelot | EntityKind::Parrot => offset(0.5 * eye, width * 0.4),
        EntityKind::Fox => offset(0.55 * eye, width * 0.4),
        EntityKind::CopperGolem => offset(0.75 * eye, 0.0),
        EntityKind::IronGolem => offset(0.875 * eye, width * 0.4),
        EntityKind::SnowGolem => offset(0.75 * eye, width * 0.4),
        EntityKind::Pig | EntityKind::Rabbit | EntityKind::Wolf | EntityKind::Strider => {
            offset(0.6 * eye, width * 0.4)
        }
        EntityKind::HappyGhast => DVec3::ZERO,
        EntityKind::SulfurCube => offset(height / 2.0, 0.0),
        kind if is_boat(kind) => offset(0.88 * height, 0.64 * width),
        _ => offset(eye, width * 0.4),
    }
}

/// `Leashable.createQuadLeashOffsets`: the four corners, the left pair
/// first.
fn quad_offsets(
    body: LeashBody,
    front_offset: f64,
    front_back: f64,
    left_right: f64,
    height: f64,
) -> [DVec3; 4] {
    let width = f64::from(body.width);
    let front_offset = front_offset * width;
    let front_back = front_back * width;
    let left_right = left_right * width;
    let height = height * f64::from(body.height);
    [
        DVec3::new(-left_right, height, front_back + front_offset),
        DVec3::new(-left_right, height, -front_back + front_offset),
        DVec3::new(left_right, height, -front_back + front_offset),
        DVec3::new(left_right, height, front_back + front_offset),
    ]
}

/// `Leashable.supportQuadLeash`: horses, camels, sniffers and boats, but
/// not llamas.
pub fn supports_quad_leash(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Horse
            | EntityKind::Donkey
            | EntityKind::Mule
            | EntityKind::SkeletonHorse
            | EntityKind::ZombieHorse
            | EntityKind::Camel
            | EntityKind::CamelHusk
            | EntityKind::Sniffer
    ) || is_boat(kind)
}

/// `Leashable.getQuadLeashOffsets` of each override.
pub fn quad_leash_offsets(kind: EntityKind, body: LeashBody) -> [DVec3; 4] {
    match kind {
        EntityKind::Horse | EntityKind::SkeletonHorse => quad_offsets(body, 0.04, 0.52, 0.23, 0.87),
        EntityKind::Donkey | EntityKind::Mule | EntityKind::ZombieHorse => {
            quad_offsets(body, 0.04, 0.41, 0.18, 0.73)
        }
        EntityKind::Camel | EntityKind::CamelHusk => quad_offsets(body, 0.02, 0.48, 0.25, 0.82),
        EntityKind::Sniffer => quad_offsets(body, -0.01, 0.63, 0.38, 1.15),
        kind if is_boat(kind) => quad_offsets(body, 0.0, 0.64, 0.382, 0.88),
        _ => quad_offsets(body, 0.0, 0.5, 0.5, 0.5),
    }
}

/// `Entity.supportQuadLeashAsHolder`: a ghast ties its leads at four points.
pub fn supports_quad_leash_as_holder(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::Ghast | EntityKind::HappyGhast)
}

/// `Entity.getQuadLeashHolderOffsets`.
pub fn quad_leash_holder_offsets(kind: EntityKind, body: LeashBody) -> [DVec3; 4] {
    if kind == EntityKind::HappyGhast {
        quad_offsets(body, -0.03125, 0.4375, 0.46875, 0.03125)
    } else {
        quad_offsets(body, 0.0, 0.5, 0.5, 0.0)
    }
}

/// Whether a leashed `kind` is tied at four points to a holder of
/// `holder`.
pub fn is_quad_connection(kind: EntityKind, holder: EntityKind) -> bool {
    supports_quad_leash_as_holder(holder) && supports_quad_leash(kind)
}

/// What an entity holding a lead ties it to, as `getRopeHoldPosition` reads
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RopeHolder {
    Player(PlayerHold),
    /// `AbstractVillager.getRopeHoldPosition`.
    Villager {
        position: DVec3,
        body_y_rot_deg: f32,
        height: f32,
    },
    /// `LeashFenceKnotEntity.getRopeHoldPosition`.
    Knot {
        position: DVec3,
    },
    /// `Entity.getRopeHoldPosition`.
    Other {
        position: DVec3,
        eye_height: f32,
    },
}

/// A player's pose as `Player.getRopeHoldPosition` reads it.
// TODO: `isAutoSpinAttack` and `isVisuallySwimming` for another player:
// pomme tracks neither pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerHold {
    pub position: DVec3,
    pub right_handed: bool,
    pub partial: f32,
    pub x_rot_deg: f32,
    pub prev_x_rot_deg: f32,
    pub body_y_rot_deg: f32,
    pub height: f32,
    pub crouching: bool,
    pub visually_swimming: bool,
    /// The look direction and motion of a gliding player.
    pub gliding: Option<(DVec3, DVec3)>,
    /// `LocalPlayer.getRopeHoldPosition` in first person: the eye, and the
    /// view's yaw now and a tick ago.
    pub first_person: Option<(DVec3, f32, f32)>,
}

fn lerp(t: f32, a: f32, b: f32) -> f32 {
    a + t * (b - a)
}

impl PlayerHold {
    fn rope_hold_position(&self) -> DVec3 {
        let hand = if self.right_handed { -1.0 } else { 1.0 };
        let pitch = lerp(self.partial * 0.5, self.x_rot_deg, self.prev_x_rot_deg).to_radians();
        if let Some((eye, y_rot_deg, prev_y_rot_deg)) = self.first_person {
            let yaw = lerp(self.partial * 0.5, y_rot_deg, prev_y_rot_deg).to_radians();
            let held = DVec3::new(0.39 * hand, -0.6, 0.3);
            return y_rot(x_rot(held, -pitch), -yaw) + eye;
        }
        let x_off = 0.22 * hand;
        let yaw = self.body_y_rot_deg.to_radians();
        let held = if let Some((look, movement)) = self.gliding {
            let speed = movement.x * movement.x + movement.z * movement.z;
            let facing = look.x * look.x + look.z * look.z;
            let roll = if speed > 0.0 && facing > 0.0 {
                let dot = (movement.x * look.x + movement.z * look.z) / (speed * facing).sqrt();
                let sign = movement.x * look.z - movement.z * look.x;
                (sign.signum() * dot.acos()) as f32
            } else {
                0.0
            };
            let held = DVec3::new(x_off, -0.11, 0.85);
            y_rot(x_rot(z_rot(held, -roll), -pitch), -yaw)
        } else if self.visually_swimming {
            y_rot(x_rot(DVec3::new(x_off, 0.2, -0.15), -pitch), -yaw)
        } else {
            let y_off = f64::from(self.height) - 1.0;
            let z_off = if self.crouching { -0.2 } else { 0.07 };
            y_rot(DVec3::new(x_off, y_off, z_off), -yaw)
        };
        self.position + held
    }
}

impl RopeHolder {
    pub fn rope_hold_position(&self) -> DVec3 {
        match *self {
            Self::Player(hold) => hold.rope_hold_position(),
            Self::Villager {
                position,
                body_y_rot_deg,
                height,
            } => {
                position
                    + y_rot(
                        DVec3::new(0.0, f64::from(height) - 1.0, 0.2),
                        -body_y_rot_deg.to_radians(),
                    )
            }
            Self::Knot { position } => position + DVec3::new(0.0, 0.2, 0.0),
            Self::Other {
                position,
                eye_height,
            } => position + DVec3::new(0.0, f64::from(eye_height) * 0.7, 0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: LeashBody = LeashBody {
        width: 0.9,
        height: 0.9,
        eye_height: 0.8,
        is_baby: false,
    };

    #[test]
    fn a_pig_ties_its_lead_ahead_of_its_back() {
        let offset = leash_offset(EntityKind::Pig, BODY);
        assert_eq!(
            offset,
            DVec3::new(0.0, f64::from(0.6_f32 * 0.8), f64::from(0.9_f32 * 0.4))
        );
        assert_eq!(
            leash_offset(EntityKind::Cow, BODY),
            DVec3::new(0.0, 0.8_f32.into(), f64::from(0.9_f32 * 0.4))
        );
    }

    #[test]
    fn a_horse_ties_four_leads_and_a_llama_one() {
        assert!(supports_quad_leash(EntityKind::Horse));
        assert!(!supports_quad_leash(EntityKind::Llama));
        assert!(is_quad_connection(
            EntityKind::Horse,
            EntityKind::HappyGhast
        ));
        assert!(!is_quad_connection(EntityKind::Horse, EntityKind::Player));
        let [front_left, back_left, back_right, front_right] =
            quad_leash_offsets(EntityKind::Horse, BODY);
        let (width, body_height) = (f64::from(BODY.width), f64::from(BODY.height));
        let (front_back, left_right, height) = (0.52 * width, 0.23 * width, 0.87 * body_height);
        let front = 0.04 * width;
        assert_eq!(
            front_left,
            DVec3::new(-left_right, height, front_back + front)
        );
        assert_eq!(
            back_left,
            DVec3::new(-left_right, height, -front_back + front)
        );
        assert_eq!(
            back_right,
            DVec3::new(left_right, height, -front_back + front)
        );
        assert_eq!(
            front_right,
            DVec3::new(left_right, height, front_back + front)
        );
    }

    #[test]
    fn a_ghast_holds_its_leads_at_its_underside() {
        let offsets = quad_leash_holder_offsets(EntityKind::Ghast, BODY);
        assert!(offsets.iter().all(|corner| corner.y == 0.0));
        let reach = 0.5 * f64::from(BODY.width);
        assert_eq!(offsets[0], DVec3::new(-reach, 0.0, reach));
    }

    #[test]
    fn y_rot_turns_the_front_to_the_side() {
        let turned = y_rot(DVec3::Z, std::f32::consts::FRAC_PI_2);
        assert!((turned - DVec3::X).length() < 1e-6);
    }

    #[test]
    fn a_knot_holds_its_lead_a_fifth_above_its_position() {
        let knot = RopeHolder::Knot {
            position: DVec3::new(1.0, 2.0, 3.0),
        };
        assert_eq!(knot.rope_hold_position(), DVec3::new(1.0, 2.2, 3.0));
    }

    #[test]
    fn a_standing_player_holds_it_by_the_main_hand() {
        let hold = |right_handed, crouching| {
            RopeHolder::Player(PlayerHold {
                position: DVec3::ZERO,
                right_handed,
                partial: 0.0,
                x_rot_deg: 0.0,
                prev_x_rot_deg: 0.0,
                body_y_rot_deg: 0.0,
                height: 1.8,
                crouching,
                visually_swimming: false,
                gliding: None,
                first_person: None,
            })
            .rope_hold_position()
        };
        let right = hold(true, false);
        assert!((right - DVec3::new(-0.22, 0.8, 0.07)).length() < 1e-6);
        assert_eq!(hold(false, false).x, 0.22);
        assert!((hold(true, true).z - -0.2).abs() < 1e-6);
    }

    #[test]
    fn a_villager_holds_it_at_its_chest() {
        let villager = RopeHolder::Villager {
            position: DVec3::ZERO,
            body_y_rot_deg: 0.0,
            height: 1.95,
        };
        assert!((villager.rope_hold_position() - DVec3::new(0.0, 0.95, 0.2)).length() < 1e-6);
    }

    #[test]
    fn any_other_holder_ties_it_at_seven_tenths_of_its_eyes() {
        let holder = RopeHolder::Other {
            position: DVec3::new(0.0, 1.0, 0.0),
            eye_height: 2.0,
        };
        assert!((holder.rope_hold_position().y - 2.4).abs() < 1e-6);
    }
}
