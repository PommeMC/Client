//! Connection lifecycle packets (join, respawn, keep-alive, teleports, time),
//! decoded by pomme for every session: translated frames already carry the
//! native layout, and their registry ids index the session's own synced
//! registries.

use crossbeam_channel::Sender;
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::lifecycle::{self, LifecyclePacket, Login, SpawnInfo};
use pomme_protocol::serverbound::GamePacket;
use pomme_protocol::{Direction, PacketTable, Phase};
use pomme_registry::identifier::Identifier;
use simdnbt::owned::NbtCompound;

use super::chat_security::ProfileKeyServices;
use super::handler::send_ordered;
use super::sender::PacketSender;
use super::{DimensionInfo, NetworkEvent};
use crate::chat_component::ComponentText;
use crate::net::registry_holder::RegistryHolder;
use crate::world::block::model::CardinalLightType;

pub(super) const CLOCK_REGISTRY: &str = "minecraft:world_clock";

/// Decodes a lifecycle packet other than `login`, which the game loop reads
/// itself; `None` for any other packet.
pub(super) fn handle_raw_lifecycle_packet(
    packet_id: u32,
    payload: &[u8],
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    event_tx: &Sender<NetworkEvent>,
) -> Option<DecodeResult<()>> {
    let read: super::RawRead<LifecyclePacket> = |name, r| match name {
        "login" => None,
        _ => lifecycle::read(name, r),
    };
    Some(
        super::read_raw_packet(packet_id, payload, read)?
            .map(|packet| handle(packet, registry_holder, sender, event_tx)),
    )
}

/// A native `login` frame, for the game loop; `None` for any other packet.
pub(super) fn read_login(raw: &[u8]) -> Option<DecodeResult<Login>> {
    Some(read_native(raw, "login")?.map(|packet| match packet {
        LifecyclePacket::Login(login) => login,
        _ => unreachable!("a login frame decodes as Login"),
    }))
}

/// The reason of a native `disconnect` frame; `None` for any other packet.
pub(super) fn read_disconnect(raw: &[u8]) -> Option<String> {
    match read_native(raw, "disconnect")? {
        Ok(LifecyclePacket::Disconnect(reason)) => Some(disconnect_reason(&reason)),
        _ => None,
    }
}

/// A native game frame of packet `name`; `None` for any other packet.
fn read_native(raw: &[u8], name: &str) -> Option<DecodeResult<LifecyclePacket>> {
    let mut r = Reader::new(raw);
    let id = r.varint().ok()?;
    if PacketTable::native().name_of(Phase::Game, Direction::Clientbound, id)? != name {
        return None;
    }
    super::read_raw_packet(id, &raw[r.pos()..], lifecycle::read)
}

/// A disconnect reason, a text component as NBT, as plain text.
pub(super) fn disconnect_reason(nbt: &[u8]) -> String {
    super::chat::read_component(nbt, &mut 0)
        .map(|reason| reason.plain_text())
        .unwrap_or_default()
}

/// The events a join sends, `online_mode` already settled by the game loop.
pub(super) fn login_events(
    login: &Login,
    registry_holder: &RegistryHolder,
    event_tx: &Sender<NetworkEvent>,
) {
    spawn_events(&login.spawn, true, registry_holder, event_tx);
    send_ordered(
        event_tx,
        NetworkEvent::ServerViewDistance {
            distance: login.chunk_radius,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::ServerSimulationDistance {
            distance: login.simulation_distance,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::PlayerLogin {
            entity_id: login.player_id,
            hardcore: login.hardcore,
            show_death_screen: login.show_death_screen,
            online_mode: login.online_mode,
        },
    );
    send_secure_chat(login.enforces_secure_chat, event_tx);
}

/// Vanilla `ClientPacketListener.enforcesSecureChat`: the server's flag
/// counts only while profile keys can be validated.
pub(super) fn send_secure_chat(server_enforces: bool, event_tx: &Sender<NetworkEvent>) {
    send_ordered(
        event_tx,
        NetworkEvent::SecureChatEnforced {
            enforced: ProfileKeyServices::get().is_some() && server_enforces,
        },
    );
}

fn handle(
    packet: LifecyclePacket,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    event_tx: &Sender<NetworkEvent>,
) {
    match packet {
        LifecyclePacket::Login(_) => unreachable!("the game loop reads login"),
        LifecyclePacket::Respawn {
            spawn,
            data_to_keep,
        } => {
            send_ordered(
                event_tx,
                NetworkEvent::PlayerRespawned {
                    keep_entity_data: data_to_keep & 2 != 0,
                    keep_attribute_modifiers: data_to_keep & 1 != 0,
                },
            );
            spawn_events(&spawn, false, registry_holder, event_tx);
            // Vanilla recreates the player on respawn; the server re-sends any
            // effects kept across it.
            send_ordered(event_tx, NetworkEvent::ClearMobEffects);
        }
        LifecyclePacket::KeepAlive(id) => {
            sender.send(GamePacket::KeepAlive { id });
        }
        // Vanilla `handlePing` pongs from the main thread, in order with the
        // other main-thread packets.
        LifecyclePacket::Ping(id) => send_ordered(event_tx, NetworkEvent::Ping { id: id as u32 }),
        LifecyclePacket::Disconnect(reason) => {
            let reason = disconnect_reason(&reason);
            tracing::warn!("Disconnected: {reason}");
            send_ordered(event_tx, NetworkEvent::Disconnected { reason });
        }
        // Acknowledged on the game thread once the correction is applied.
        LifecyclePacket::PlayerPosition {
            id,
            change,
            relative,
        } => send_ordered(
            event_tx,
            NetworkEvent::PlayerPosition {
                id,
                change,
                relative,
            },
        ),
        LifecyclePacket::PlayerRotation {
            y_rot,
            relative_y,
            x_rot,
            relative_x,
        } => send_ordered(
            event_tx,
            NetworkEvent::PlayerRotation {
                y_rot,
                relative_y,
                x_rot,
                relative_x,
            },
        ),
        LifecyclePacket::SetTime { game_time, clocks } => {
            let names = registry_holder.get(&Identifier::new(CLOCK_REGISTRY));
            let clocks = clocks
                .into_iter()
                .filter_map(|(id, state)| {
                    let (name, _) = names?.map.get_index(id as usize)?;
                    Some((name.to_string(), state))
                })
                .collect();
            send_ordered(
                event_tx,
                NetworkEvent::TimeUpdate {
                    game_time: game_time as u64,
                    clocks,
                },
            );
        }
        LifecyclePacket::TickingState { tick_rate, frozen } => {
            send_ordered(event_tx, NetworkEvent::TickingState { tick_rate, frozen });
        }
        LifecyclePacket::TickingStep(ticks) => {
            send_ordered(event_tx, NetworkEvent::TickingStep { ticks });
        }
        LifecyclePacket::SimulationDistance(distance) => {
            send_ordered(
                event_tx,
                NetworkEvent::ServerSimulationDistance { distance },
            );
        }
    }
}

/// What login and respawn share: the dimension and the game modes.
fn spawn_events(
    spawn: &SpawnInfo,
    login: bool,
    registry_holder: &RegistryHolder,
    event_tx: &Sender<NetworkEvent>,
) {
    match registry_holder.entry(
        &super::environment_wire::DIMENSION_TYPE_REGISTRY.into(),
        spawn.dimension_type,
    ) {
        Some((_, dim)) => {
            send_ordered(
                event_tx,
                dimension_info(dim, &spawn.dimension, spawn.is_flat, registry_holder),
            );
        }
        None => tracing::error!("Unknown dimension_type {}", spawn.dimension_type),
    }
    send_ordered(
        event_tx,
        NetworkEvent::DimensionName {
            name: spawn.dimension.clone(),
            login,
        },
    );
    send_ordered(
        event_tx,
        NetworkEvent::GameModeChanged {
            game_mode: super::game_type(spawn.game_type.into()),
            previous: Some(
                spawn
                    .previous_game_type
                    .map(|id| super::game_type(id.into())),
            ),
        },
    );
}

/// Dimension info from a login/respawn registry entry. Missing `has_skylight`
/// defaults to true; missing `cardinal_light` defaults to vanilla's `default`.
fn dimension_info(
    dim: &NbtCompound,
    dimension: &str,
    flat: bool,
    registries: &RegistryHolder,
) -> NetworkEvent {
    let string = |key: &str| {
        dim.get(key)
            .and_then(|tag| tag.string())
            .map(|value| value.to_str().into_owned())
    };
    let flag = |key: &str| dim.get(key).and_then(|tag| tag.byte()).map(|b| b != 0);
    let has_skylight = flag("has_skylight").unwrap_or(true);
    // Vanilla `Level.canHaveWeather`, which names the end.
    let has_weather =
        has_skylight && !flag("has_ceiling").unwrap_or(false) && dimension != "minecraft:the_end";
    NetworkEvent::DimensionInfo(DimensionInfo {
        height: dim.int("height").unwrap_or_default() as u32,
        min_y: dim.int("min_y").unwrap_or_default(),
        has_skylight,
        cardinal_light: match string("cardinal_light").as_deref() {
            Some("nether") => CardinalLightType::Nether,
            _ => CardinalLightType::Default,
        },
        ambient_light: dim
            .get("ambient_light")
            .and_then(|tag| tag.float())
            .unwrap_or(0.0),
        default_clock: string("default_clock"),
        fixed_time: dim
            .get("fixed_time")
            .and_then(super::environment_wire::number)
            .map(|ticks| ticks as i64 as u64),
        flat,
        environment: Box::new(super::environment_wire::environment(
            dim,
            registries,
            has_weather,
        )),
    })
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtTag;

    use super::*;

    fn dimension(extra: &[(&str, NbtTag)]) -> NbtCompound {
        let mut dimension = NbtCompound::new();
        dimension.insert("height", 384);
        dimension.insert("min_y", -64);
        for (key, tag) in extra {
            dimension.insert(*key, tag.clone());
        }
        dimension
    }

    #[test]
    fn set_time_names_clocks_by_the_synced_registry() {
        use pomme_protocol::lifecycle::ClockState;
        use simdnbt::owned::NbtCompound;

        let mut registries = RegistryHolder::default();
        registries.append(
            Identifier::new(CLOCK_REGISTRY),
            ["minecraft:overworld", "minecraft:the_end"]
                .map(|name| (Identifier::new(name), Some(NbtCompound::new())))
                .into(),
        );
        let state = |total_ticks| ClockState {
            total_ticks,
            partial_tick: 0.0,
            rate: 1.0,
        };
        let (event_tx, event_rx) = crossbeam_channel::unbounded();
        let (out_tx, _out_rx) = tokio::sync::mpsc::unbounded_channel();
        handle(
            LifecyclePacket::SetTime {
                game_time: 10,
                clocks: vec![(1, state(300)), (0, state(6000)), (7, state(1))],
            },
            &registries,
            &PacketSender::new(out_tx),
            &event_tx,
        );
        let Ok(NetworkEvent::TimeUpdate { game_time, clocks }) = event_rx.try_recv() else {
            panic!("expected TimeUpdate");
        };
        assert_eq!(game_time, 10);
        assert_eq!(
            clocks,
            [
                ("minecraft:the_end".to_owned(), state(300)),
                ("minecraft:overworld".to_owned(), state(6000)),
            ]
        );
    }

    fn info(extra: &[(&str, NbtTag)]) -> DimensionInfo {
        let event = dimension_info(
            &dimension(extra),
            "minecraft:overworld",
            false,
            &RegistryHolder::default(),
        );
        let NetworkEvent::DimensionInfo(info) = event else {
            panic!("dimension_info returned the wrong event variant");
        };
        info
    }

    #[test]
    fn dimension_info_reads_vanilla_extras() {
        let DimensionInfo {
            height,
            min_y,
            has_skylight,
            cardinal_light,
            ambient_light,
            default_clock,
            ..
        } = info(&[
            ("has_skylight", NbtTag::Byte(1)),
            ("cardinal_light", NbtTag::String("nether".into())),
            ("ambient_light", NbtTag::Float(0.1)),
            (
                "timelines",
                NbtTag::String("#minecraft:in_overworld".into()),
            ),
            (
                "default_clock",
                NbtTag::String("minecraft:overworld".into()),
            ),
        ]);
        assert_eq!((height, min_y, has_skylight), (384, -64, true));
        assert_eq!(cardinal_light, CardinalLightType::Nether);
        assert_eq!(ambient_light, 0.1);
        assert_eq!(default_clock.as_deref(), Some("minecraft:overworld"));
    }

    #[test]
    fn a_fixed_time_reads_any_number() {
        for tag in [NbtTag::Long(18000), NbtTag::Int(18000)] {
            assert_eq!(info(&[("fixed_time", tag)]).fixed_time, Some(18000));
        }
    }

    #[test]
    fn dimension_info_defaults_like_vanilla() {
        let DimensionInfo {
            has_skylight,
            cardinal_light,
            ambient_light,
            default_clock,
            ..
        } = info(&[]);
        assert!(has_skylight);
        assert_eq!(cardinal_light, CardinalLightType::Default);
        assert_eq!(ambient_light, 0.0);
        assert_eq!(default_clock, None);
    }
}
