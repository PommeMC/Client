//! The entity lifecycle, movement and event packets, as vanilla 26.3 lays
//! them out (`net/minecraft/network/protocol/game/Clientbound*Packet`).

use glam::DVec3;

use crate::codec::{DecodeResult, Reader};

/// `PositionMoveRotation.STREAM_CODEC`: absolute position and motion, then
/// the rotation in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionMoveRotation {
    pub position: DVec3,
    pub delta: DVec3,
    pub y_rot: f32,
    pub x_rot: f32,
}

/// `VecDelta`: how far a move packet takes its entity, in one piece or in
/// steps of so many ticks each.
#[derive(Clone, Debug, PartialEq)]
pub enum MoveDelta {
    Linear(DVec3),
    Stepped(Vec<(DVec3, u32)>),
}

impl MoveDelta {
    /// The whole displacement.
    pub fn total(&self) -> DVec3 {
        match self {
            Self::Linear(delta) => *delta,
            Self::Stepped(steps) => steps.iter().map(|(delta, _)| *delta).sum(),
        }
    }

    /// `VecDelta.decode`: the positions of the move of an entity at `base`.
    pub fn decode(&self, base: DVec3) -> PositionPath {
        match self {
            Self::Linear(delta) => PositionPath::Linear(moved(base, *delta)),
            Self::Stepped(steps) if steps.is_empty() => PositionPath::Linear(base),
            Self::Stepped(steps) => {
                let mut position = base;
                let walk = |&(delta, ticks): &(DVec3, u32)| {
                    position = moved(position, delta);
                    (position, ticks)
                };
                PositionPath::Stepped(steps.iter().map(walk).collect())
            }
        }
    }
}

/// `VecDeltaCodec.decode`: an axis that moves starts from `base` rounded to
/// the 4096ths of a block that deltas are sent in.
fn moved(base: DVec3, delta: DVec3) -> DVec3 {
    // Java Math.round resolves negative half steps toward positive infinity.
    let scaled = base * DELTA_STEPS;
    let floor = scaled.floor();
    let rounded = DVec3::select(
        (scaled - floor).cmplt(DVec3::splat(0.5)),
        floor,
        floor + 1.0,
    ) / DELTA_STEPS;
    DVec3::select(delta.cmpeq(DVec3::ZERO), base, rounded + delta)
}

/// `PositionPath`: where a position sync puts its entity, at once or through
/// positions each a tick offset apart.
#[derive(Clone, Debug, PartialEq)]
pub enum PositionPath {
    Linear(DVec3),
    Stepped(Vec<(DVec3, u32)>),
}

impl PositionPath {
    /// `PositionPath.endPosition`. A stepped path with no steps cannot be
    /// built by the game, so it has none.
    pub fn end(&self) -> Option<DVec3> {
        match self {
            Self::Linear(position) => Some(*position),
            Self::Stepped(steps) => steps.last().map(|(position, _)| *position),
        }
    }
}

/// `Relative.SET_STREAM_CODEC`: which parts of a teleport are relative to
/// the current pose, packed as `Relative` ordinal bits (X = 0 .. ROTATE_DELTA
/// = 8) in an int.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Relative {
    pub x: bool,
    pub y: bool,
    pub z: bool,
    pub y_rot: bool,
    pub x_rot: bool,
    pub delta_x: bool,
    pub delta_y: bool,
    pub delta_z: bool,
    pub rotate_delta: bool,
}

impl Relative {
    /// `Relative.unpack`.
    pub fn from_bits(bits: i32) -> Self {
        let bit = |n: u8| bits & (1 << n) != 0;
        Self {
            x: bit(0),
            y: bit(1),
            z: bit(2),
            y_rot: bit(3),
            x_rot: bit(4),
            delta_x: bit(5),
            delta_y: bit(6),
            delta_z: bit(7),
            rotate_delta: bit(8),
        }
    }
}

/// `NewMinecartBehavior.MinecartStep`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinecartStep {
    pub position: DVec3,
    pub movement: DVec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntityPacket {
    /// `ClientboundMoveMinecartPacket`.
    MoveMinecart {
        id: i32,
        steps: Vec<MinecartStep>,
    },
    Add {
        id: i32,
        uuid: u128,
        entity_type: u32,
        position: DVec3,
        movement: DVec3,
        x_rot: f32,
        y_rot: f32,
        y_head_rot: f32,
        data: i32,
    },
    Remove {
        ids: Vec<i32>,
    },
    /// The move packets; a `move_entity_rot` has no `delta` and a
    /// `move_entity_pos` no rotation (`(y_rot, x_rot)`).
    Move {
        id: i32,
        delta: Option<MoveDelta>,
        rotation: Option<(f32, f32)>,
        on_ground: bool,
    },
    PositionSync {
        id: i32,
        path: PositionPath,
        y_rot: f32,
        x_rot: f32,
        on_ground: bool,
    },
    Teleport {
        id: i32,
        change: PositionMoveRotation,
        relative: Relative,
        on_ground: bool,
    },
    Motion {
        id: i32,
        velocity: DVec3,
    },
    RotateHead {
        id: i32,
        y_head_rot: f32,
    },
    Animate {
        id: i32,
        action: u8,
    },
    /// A swing of `hand` (an `InteractionHand` ordinal) with the swinging
    /// item's animation: a `SwingAnimationType` id and its length in ticks.
    Swing {
        id: i32,
        hand: u32,
        kind: u32,
        duration: i32,
    },
    Event {
        id: i32,
        event: i8,
    },
    HurtAnimation {
        id: i32,
        yaw: f32,
    },
    Damage {
        id: i32,
        damage_type: u32,
        cause: Option<i32>,
        direct: Option<i32>,
        position: Option<DVec3>,
    },
    TakeItem {
        item: i32,
        collector: i32,
        amount: i32,
    },
    Passengers {
        vehicle: i32,
        passengers: Vec<i32>,
    },
    /// `ClientboundSetEntityLinkPacket`: `holder` is 0 when `source` is let
    /// go.
    Link {
        source: i32,
        holder: i32,
    },
}

/// Decodes packet `name`, or `None` if it isn't an entity packet.
pub fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<EntityPacket>> {
    let read: fn(&mut Reader) -> DecodeResult<EntityPacket> = match name {
        // ClientboundAddEntityPacket.java:63-75: rotations as x, y, then head.
        "add_entity" => |r| {
            Ok(EntityPacket::Add {
                id: r.var_i32()?,
                uuid: r.uuid()?,
                entity_type: r.varint()?,
                position: r.vec3()?,
                movement: r.lp_vec3()?,
                x_rot: angle(r)?,
                y_rot: angle(r)?,
                y_head_rot: angle(r)?,
                data: r.var_i32()?,
            })
        },
        // ClientboundRemoveEntitiesPacket.java:32-33
        "remove_entities" => |r| Ok(EntityPacket::Remove { ids: ids(r)? }),
        "move_entity_pos" => |r| read_move(r, true, false),
        "move_entity_pos_rot" => |r| read_move(r, true, true),
        "move_entity_rot" => |r| read_move(r, false, true),
        // ClientboundEntityPositionSyncPacket.java:17
        "entity_position_sync" => |r| {
            Ok(EntityPacket::PositionSync {
                id: r.var_i32()?,
                path: position_path(r)?,
                y_rot: r.f32()?,
                x_rot: r.f32()?,
                on_ground: r.bool()?,
            })
        },
        // ClientboundTeleportEntityPacket.java:19
        "teleport_entity" => |r| {
            Ok(EntityPacket::Teleport {
                id: r.var_i32()?,
                change: position_move_rotation(r)?,
                relative: Relative::from_bits(r.i32()?),
                on_ground: r.bool()?,
            })
        },
        // ClientboundMoveMinecartPacket.java:24, NewMinecartBehavior.java:504
        "move_minecart_along_track" => |r| {
            Ok(EntityPacket::MoveMinecart {
                id: r.var_i32()?,
                steps: r.list(usize::MAX, |r| {
                    Ok(MinecartStep {
                        position: r.vec3()?,
                        movement: r.vec3()?,
                        y_rot: angle(r)?,
                        x_rot: angle(r)?,
                        weight: r.f32()?,
                    })
                })?,
            })
        },
        // ClientboundSetEntityMotionPacket.java:21
        "set_entity_motion" => |r| {
            Ok(EntityPacket::Motion {
                id: r.var_i32()?,
                velocity: r.lp_vec3()?,
            })
        },
        // ClientboundRotateHeadPacket.java:31-33
        "rotate_head" => |r| {
            Ok(EntityPacket::RotateHead {
                id: r.var_i32()?,
                y_head_rot: angle(r)?,
            })
        },
        // ClientboundAnimatePacket.java:30-32
        "animate" => |r| {
            Ok(EntityPacket::Animate {
                id: r.var_i32()?,
                action: r.u8()?,
            })
        },
        // ClientboundSwingAnimationPacket.java:22
        "swing_animation" => |r| {
            Ok(EntityPacket::Swing {
                id: r.var_i32()?,
                hand: r.varint()?,
                kind: r.varint()?,
                duration: r.var_i32()?,
            })
        },
        // ClientboundEntityEventPacket.java:30-32: a plain int id.
        "entity_event" => |r| {
            Ok(EntityPacket::Event {
                id: r.i32()?,
                event: r.i8()?,
            })
        },
        // ClientboundHurtAnimationPacket.java:22-23
        "hurt_animation" => |r| {
            Ok(EntityPacket::HurtAnimation {
                id: r.var_i32()?,
                yaw: r.f32()?,
            })
        },
        // ClientboundDamageEventPacket.java:29-30
        "damage_event" => |r| {
            Ok(EntityPacket::Damage {
                id: r.var_i32()?,
                damage_type: r.varint()?,
                cause: optional_entity_id(r)?,
                direct: optional_entity_id(r)?,
                position: r.optional(Reader::vec3)?,
            })
        },
        // ClientboundTakeItemEntityPacket.java:26-29
        "take_item_entity" => |r| {
            Ok(EntityPacket::TakeItem {
                item: r.var_i32()?,
                collector: r.var_i32()?,
                amount: r.var_i32()?,
            })
        },
        // ClientboundSetPassengersPacket.java:30-32
        "set_passengers" => |r| {
            Ok(EntityPacket::Passengers {
                vehicle: r.var_i32()?,
                passengers: ids(r)?,
            })
        },
        // ClientboundSetEntityLinkPacket.java:20-21: plain ints.
        "set_entity_link" => |r| {
            Ok(EntityPacket::Link {
                source: r.i32()?,
                holder: r.i32()?,
            })
        },
        _ => return None,
    };
    Some(read(r))
}

/// `ClientboundMoveEntityPacket.Pos/PosRot/Rot`: shorts of 1/4096 block
/// (`VecDeltaCodec`), then y and x rotation.
/// `ClientboundMoveEntityPacket.Pos`, `PosRot` and `Rot` (:101-177): the two
/// with a position lead with `properties`, on ground in bit 0 and the step
/// count above it; `Rot` sends on ground as a bool ahead of its angles.
fn read_move(r: &mut Reader, pos: bool, rot: bool) -> DecodeResult<EntityPacket> {
    let id = r.var_i32()?;
    let (delta, on_ground) = if pos {
        let properties = r.varint()?;
        (
            Some(move_delta(r, (properties >> 1) as usize)?),
            properties & 1 != 0,
        )
    } else {
        (None, r.bool()?)
    };
    let rotation = if rot {
        Some((angle(r)?, angle(r)?))
    } else {
        None
    };
    Ok(EntityPacket::Move {
        id,
        delta,
        rotation,
        on_ground,
    })
}

/// `VecDelta.read` (:33-58).
fn move_delta(r: &mut Reader, steps: usize) -> DecodeResult<MoveDelta> {
    if steps == 0 {
        return Ok(MoveDelta::Linear(delta(r)?));
    }
    r.len_of(steps.saturating_mul(MIN_BYTES_PER_STEP))?;
    let steps = (0..steps).map(|_| {
        let ticks = r.varint()?;
        Ok((delta(r)?, ticks))
    });
    Ok(MoveDelta::Stepped(steps.collect::<DecodeResult<_>>()?))
}

/// `VecDelta.Stepped.MIN_BYTES_PER_STEP`: a one-byte tick count and three
/// shorts.
const MIN_BYTES_PER_STEP: usize = 7;
/// `VecDeltaCodec.TRUNCATION_STEPS`.
const DELTA_STEPS: f64 = 4096.0;

fn delta(r: &mut Reader) -> DecodeResult<DVec3> {
    let mut axis = || Ok(f64::from(r.i16()?) / DELTA_STEPS);
    Ok(DVec3::new(axis()?, axis()?, axis()?))
}

/// `PositionPath.STREAM_CODEC`: a type id, then one position or a list of
/// steps.
fn position_path(r: &mut Reader) -> DecodeResult<PositionPath> {
    Ok(match r.varint()? {
        1 => PositionPath::Stepped(r.list(usize::MAX, |r| Ok((r.vec3()?, r.varint()?)))?),
        // `ByIdMap` maps an id out of range to the first type.
        _ => PositionPath::Linear(r.vec3()?),
    })
}

/// `ClientboundDamageEventPacket.readOptionalEntityId`: id + 1, 0 for none.
fn optional_entity_id(r: &mut Reader) -> DecodeResult<Option<i32>> {
    Ok(r.var_i32()?.checked_sub(1).filter(|id| *id >= 0))
}

pub(crate) fn position_move_rotation(r: &mut Reader) -> DecodeResult<PositionMoveRotation> {
    Ok(PositionMoveRotation {
        position: r.vec3()?,
        delta: r.vec3()?,
        y_rot: r.f32()?,
        x_rot: r.f32()?,
    })
}

/// `FriendlyByteBuf.readIntIdList`: a count, then varint ids.
fn ids(r: &mut Reader) -> DecodeResult<Vec<i32>> {
    r.list(usize::MAX, Reader::var_i32)
}

fn angle(r: &mut Reader) -> DecodeResult<f32> {
    Ok(unpack_degrees(r.i8()?))
}

/// Vanilla `Mth.unpackDegrees`: a signed byte of 1/256 turns, in degrees.
pub fn unpack_degrees(b: i8) -> f32 {
    f32::from(b) * 360.0 / 256.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{write_lp_vec3, write_varint};

    fn decode(name: &str, bytes: &[u8]) -> EntityPacket {
        let mut r = Reader::new(bytes);
        let packet = read(name, &mut r).expect("an entity packet").unwrap();
        r.ensure_eof().unwrap();
        packet
    }

    fn var(v: i32) -> Vec<u8> {
        let mut out = Vec::new();
        write_varint(&mut out, v as u32);
        out
    }

    fn vec3(v: DVec3) -> Vec<u8> {
        [v.x, v.y, v.z]
            .iter()
            .flat_map(|c| c.to_be_bytes())
            .collect()
    }

    #[test]
    fn add_entity_reads_x_then_y_rotation() {
        let position = DVec3::new(1.5, -60.0, 3.25);
        let mut bytes = var(7);
        bytes.extend(42u128.to_be_bytes());
        bytes.extend(var(140));
        bytes.extend(vec3(position));
        write_lp_vec3(&mut bytes, DVec3::ZERO);
        // xRot -64 (-90°), yRot 64 (90°), head yRot -128 (-180°).
        bytes.extend([0xC0, 0x40, 0x80]);
        bytes.extend(var(5));
        assert_eq!(
            decode("add_entity", &bytes),
            EntityPacket::Add {
                id: 7,
                uuid: 42,
                entity_type: 140,
                position,
                movement: DVec3::ZERO,
                x_rot: -90.0,
                y_rot: 90.0,
                y_head_rot: -180.0,
                data: 5,
            }
        );
    }

    #[test]
    fn relative_steps_round_only_the_axes_that_move() {
        let unit = 1.0 / DELTA_STEPS;
        let base = DVec3::new(-1.5 * unit, 64.123, 1.5 * unit);
        let delta = MoveDelta::Stepped(vec![(DVec3::X * unit, 1), (DVec3::Z * unit, 2)]);
        assert_eq!(
            delta.decode(base),
            PositionPath::Stepped(vec![
                (DVec3::new(0.0, base.y, base.z), 1),
                (DVec3::new(0.0, base.y, 3.0 * unit), 2),
            ])
        );
    }

    #[test]
    fn moves_carry_their_parts() {
        let shorts = [4096i16, -2048, 1].iter().flat_map(|s| s.to_be_bytes());
        // On ground and no steps, then airborne and no steps.
        let mut pos = [var(3), vec![1]].concat();
        pos.extend(shorts.clone());
        let mut pos_rot = [var(3), vec![0]].concat();
        pos_rot.extend(shorts);
        pos_rot.extend([0x40, 0xC0]);
        let rot = [var(3), vec![1, 0x40, 0xC0]].concat();
        let delta = Some(MoveDelta::Linear(DVec3::new(1.0, -0.5, 1.0 / 4096.0)));
        assert_eq!(
            decode("move_entity_pos", &pos),
            EntityPacket::Move {
                id: 3,
                delta: delta.clone(),
                rotation: None,
                on_ground: true
            }
        );
        assert_eq!(
            decode("move_entity_pos_rot", &pos_rot),
            EntityPacket::Move {
                id: 3,
                delta,
                rotation: Some((90.0, -90.0)),
                on_ground: false
            }
        );
        assert_eq!(
            decode("move_entity_rot", &rot),
            EntityPacket::Move {
                id: 3,
                delta: None,
                rotation: Some((90.0, -90.0)),
                on_ground: true
            }
        );
    }

    #[test]
    fn teleport_and_position_sync() {
        let values = PositionMoveRotation {
            position: DVec3::new(10.0, 64.0, -5.0),
            delta: DVec3::new(0.0, 0.25, 0.0),
            y_rot: 45.0,
            x_rot: -10.0,
        };
        let rotation = [45.0f32.to_be_bytes(), (-10.0f32).to_be_bytes()].concat();
        // A linear path, type 0.
        let sync = [
            var(9),
            vec![0],
            vec3(values.position),
            rotation.clone(),
            vec![1],
        ]
        .concat();
        let pmr = [vec3(values.position), vec3(values.delta), rotation].concat();
        // Relative X and Y_ROT, as a plain int.
        let teleport = [var(9), pmr, 0b1001i32.to_be_bytes().to_vec(), vec![0]].concat();
        assert_eq!(
            decode("entity_position_sync", &sync),
            EntityPacket::PositionSync {
                id: 9,
                path: PositionPath::Linear(values.position),
                y_rot: 45.0,
                x_rot: -10.0,
                on_ground: true
            }
        );
        assert_eq!(
            decode("teleport_entity", &teleport),
            EntityPacket::Teleport {
                id: 9,
                change: values,
                relative: Relative {
                    x: true,
                    y_rot: true,
                    ..Default::default()
                },
                on_ground: false
            }
        );
    }

    #[test]
    fn motion_reads_an_lp_vec3_with_its_scale_extension() {
        let velocity = DVec3::new(6.0, -1.0, 0.0);
        let mut bytes = var(2);
        write_lp_vec3(&mut bytes, velocity);
        let EntityPacket::Motion {
            id: 2,
            velocity: read,
        } = decode("set_entity_motion", &bytes)
        else {
            panic!("a motion packet");
        };
        assert!((read - velocity).abs().max_element() < 1e-3, "{read}");
    }

    #[test]
    fn damage_sources_are_offset_by_one() {
        let mut none = var(4);
        none.extend(var(12));
        none.extend([0, 0, 0]);
        let mut sourced = var(4);
        sourced.extend(var(12));
        sourced.extend(var(8));
        sourced.extend(var(1));
        sourced.push(1);
        sourced.extend(vec3(DVec3::ONE));
        assert_eq!(
            decode("damage_event", &none),
            EntityPacket::Damage {
                id: 4,
                damage_type: 12,
                cause: None,
                direct: None,
                position: None
            }
        );
        assert_eq!(
            decode("damage_event", &sourced),
            EntityPacket::Damage {
                id: 4,
                damage_type: 12,
                cause: Some(7),
                direct: Some(0),
                position: Some(DVec3::ONE)
            }
        );
    }

    #[test]
    fn small_packets() {
        // Entity events use a plain int id.
        assert_eq!(
            decode("entity_event", &[0, 0, 1, 0, 3]),
            EntityPacket::Event { id: 256, event: 3 }
        );
        assert_eq!(
            decode("remove_entities", &[2, 5, 6]),
            EntityPacket::Remove { ids: vec![5, 6] }
        );
        assert_eq!(
            decode("set_passengers", &[1, 1, 2]),
            EntityPacket::Passengers {
                vehicle: 1,
                passengers: vec![2]
            }
        );
        assert_eq!(
            decode("set_entity_link", &[0, 0, 1, 0, 0, 0, 0, 0]),
            EntityPacket::Link {
                source: 256,
                holder: 0
            }
        );
        assert_eq!(
            decode("take_item_entity", &[9, 1, 3]),
            EntityPacket::TakeItem {
                item: 9,
                collector: 1,
                amount: 3
            }
        );
        assert_eq!(
            decode("animate", &[1, 2]),
            EntityPacket::Animate { id: 1, action: 2 }
        );
        assert_eq!(
            decode("rotate_head", &[1, 0x20]),
            EntityPacket::RotateHead {
                id: 1,
                y_head_rot: 45.0
            }
        );
        let mut hurt = vec![1];
        hurt.extend(90.0f32.to_be_bytes());
        assert_eq!(
            decode("hurt_animation", &hurt),
            EntityPacket::HurtAnimation { id: 1, yaw: 90.0 }
        );
    }

    #[test]
    fn other_packets_and_truncation() {
        assert!(read("set_entity_data", &mut Reader::new(&[])).is_none());
        let err = read("entity_event", &mut Reader::new(&[0, 0])).unwrap();
        assert_eq!(err.map_err(|e| e.what), Err("truncated"));
    }

    /// Vanilla's own encoding (`CodecOracle.lifecycle`), whose relative set
    /// is a big-endian int.
    #[test]
    fn teleport_matches_vanilla_encoder() {
        use crate::vanilla_fixtures::{case, teleport};

        let (change, relative) = teleport();
        assert_eq!(
            decode("teleport_entity", &case("teleport_entity/mixed_relative")),
            EntityPacket::Teleport {
                id: 9,
                change,
                relative,
                on_ground: true,
            }
        );
    }

    /// Vanilla's own encoding of every other entity packet
    /// (`CodecOracle.entities`).
    #[test]
    fn matches_vanilla_encoder() {
        use crate::vanilla_fixtures::{assert_decoded, decoded, registry_id};

        let vanilla = |name| decoded(name, read);
        let position = DVec3::new(1.5, -60.0, 3.25);
        let movement = DVec3::new(0.5, 0.25, -0.75);
        // An `LpVec3` keeps 15 bits a component.
        let close = |a: DVec3, b: DVec3| (a - b).abs().max_element() < 1e-3;

        let EntityPacket::Add {
            id: 7,
            uuid: 42,
            entity_type,
            position: at,
            movement: moving,
            x_rot,
            y_rot,
            y_head_rot,
            data: 5,
        } = vanilla("add_entity/zombie")
        else {
            panic!("add_entity");
        };
        assert_eq!(entity_type, registry_id("entity_type", "minecraft:zombie"));
        assert_eq!(at, position);
        assert!(close(moving, movement), "{moving}");
        assert_eq!((x_rot, y_rot, y_head_rot), (-90.0, 45.0, 22.5));

        let EntityPacket::Motion { id: 7, velocity } = vanilla("set_entity_motion/fast") else {
            panic!("set_entity_motion");
        };
        assert!(close(velocity, DVec3::new(6.0, -1.0, 0.0)), "{velocity}");

        let step = |x: f64, x_rot: f32| MinecartStep {
            position: DVec3::new(x, 64.0625, -2.5),
            movement: DVec3::new(0.25, 0.0, 0.0),
            y_rot: 90.0,
            x_rot,
            weight: 0.25,
        };
        assert_eq!(
            vanilla("move_minecart_along_track/two_steps"),
            EntityPacket::MoveMinecart {
                id: 7,
                steps: vec![step(1.5, -45.0), step(1.75, 0.0)],
            }
        );

        let delta = Some(MoveDelta::Linear(DVec3::new(1.0, -0.5, 1.0 / 4096.0)));
        let rotation = Some((90.0, -45.0));
        let cases = [
            (
                "move_entity_pos/on_ground",
                EntityPacket::Move {
                    id: 7,
                    delta: delta.clone(),
                    rotation: None,
                    on_ground: true,
                },
            ),
            (
                "move_entity_pos/stepped",
                EntityPacket::Move {
                    id: 7,
                    delta: Some(MoveDelta::Stepped(vec![
                        (DVec3::X, 1),
                        (DVec3::new(0.0, -0.5, 1.0 / 4096.0), 3),
                    ])),
                    rotation: None,
                    on_ground: false,
                },
            ),
            (
                "move_entity_pos_rot/airborne",
                EntityPacket::Move {
                    id: 7,
                    delta,
                    rotation,
                    on_ground: false,
                },
            ),
            (
                "move_entity_rot/on_ground",
                EntityPacket::Move {
                    id: 7,
                    delta: None,
                    rotation,
                    on_ground: true,
                },
            ),
            (
                "entity_position_sync/on_ground",
                EntityPacket::PositionSync {
                    id: 7,
                    path: PositionPath::Linear(position),
                    y_rot: 45.0,
                    x_rot: -10.0,
                    on_ground: true,
                },
            ),
            (
                "entity_position_sync/stepped",
                EntityPacket::PositionSync {
                    id: 7,
                    path: PositionPath::Stepped(vec![(movement, 1), (position, 3)]),
                    y_rot: 45.0,
                    x_rot: -10.0,
                    on_ground: false,
                },
            ),
            (
                "rotate_head/left",
                EntityPacket::RotateHead {
                    id: 7,
                    y_head_rot: -135.0,
                },
            ),
            (
                "animate/wake_up",
                EntityPacket::Animate { id: 7, action: 0 },
            ),
            (
                // An off-hand stab of ten ticks.
                "swing_animation/off_hand_stab",
                EntityPacket::Swing {
                    id: 7,
                    hand: 1,
                    kind: 2,
                    duration: 10,
                },
            ),
            (
                "entity_event/death",
                EntityPacket::Event { id: 300, event: 34 },
            ),
            (
                "hurt_animation/behind",
                EntityPacket::HurtAnimation { id: 7, yaw: 135.0 },
            ),
            (
                "damage_event/mob_attack",
                EntityPacket::Damage {
                    id: 7,
                    damage_type: registry_id("damage_type", "minecraft:mob_attack"),
                    cause: Some(3),
                    direct: None,
                    position: Some(position),
                },
            ),
            (
                "take_item_entity/three",
                EntityPacket::TakeItem {
                    item: 9,
                    collector: 1,
                    amount: 3,
                },
            ),
            (
                "set_passengers/two",
                EntityPacket::Passengers {
                    vehicle: 7,
                    passengers: vec![8, 9],
                },
            ),
            (
                "set_entity_link/leashed",
                EntityPacket::Link {
                    source: 7,
                    holder: 9,
                },
            ),
            (
                "remove_entities/two",
                EntityPacket::Remove { ids: vec![5, 7] },
            ),
        ];
        assert_decoded(read, cases);
    }
}
