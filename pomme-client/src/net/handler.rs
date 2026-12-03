use crossbeam_channel::{Sender, TrySendError};
use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_registry::builtin::EntityKind;

use super::NetworkEvent;
use super::commands::SharedCommandTree;
use super::sender::PacketSender;
use crate::net::chunk_batch::ChunkBatchSizeCalculator;
use crate::net::registry_holder::RegistryHolder;
use crate::renderer::pipelines::entity_renderer::{
    CAT_VARIANT_ORDER, CHICKEN_VARIANT_ORDER, COW_VARIANT_ORDER, WOLF_VARIANT_ORDER,
};
use crate::world::block::BlockStateTable;

/// Queues an event the game thread must not lose, blocking while the queue is
/// full. Blocking stalls this connection's reads and writes until the game
/// thread drains, so on a multi-thread runtime the worker's other tasks are
/// handed off first.
// TODO: a stall past the server's keep-alive timeout (a long window drag on
// Windows) leaves keep-alives unanswered; vanilla answers them off its main
// thread even while it is frozen.
pub(super) fn send_ordered(event_tx: &Sender<NetworkEvent>, event: NetworkEvent) {
    if let Err(TrySendError::Full(event)) = event_tx.try_send(event) {
        let block = || {
            let _ = event_tx.send(event);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(rt) if rt.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(block)
            }
            _ => block(),
        }
    }
}

/// Resolves a variant registry holder id to the mob's renderer pool slot.
/// Matches vanilla, which reads the entry's synced NBT and never the registry
/// id: a known `asset_id` picks the exact slot, else the `model` field picks
/// the mesh (its values name slots; absent means "normal" = slot 0), else the
/// registry path as a last resort for entries synced without NBT.
pub(super) fn variant_index(
    registry_holder: &RegistryHolder,
    kind: EntityKind,
    protocol_id: u32,
) -> u32 {
    // (registry, pool order, asset prefix, vanilla's default texture variant).
    let (registry, order, asset_prefix, default) = match kind {
        EntityKind::Cow => (
            "minecraft:cow_variant",
            COW_VARIANT_ORDER,
            "entity/cow/cow_",
            "temperate",
        ),
        EntityKind::Chicken => (
            "minecraft:chicken_variant",
            CHICKEN_VARIANT_ORDER,
            "entity/chicken/chicken_",
            "temperate",
        ),
        EntityKind::Cat => (
            "minecraft:cat_variant",
            CAT_VARIANT_ORDER,
            "entity/cat/cat_",
            "tabby",
        ),
        // TODO: wolf NBT nests its textures (assets.wild, no flat
        // asset_id/model), so datapack wolves only resolve by registry path.
        EntityKind::Wolf => (
            "minecraft:wolf_variant",
            WOLF_VARIANT_ORDER,
            "entity/wolf/wolf_",
            "pale",
        ),
        _ => return 0,
    };
    let order_pos = |name: &str| order.iter().position(|p| *p == name).map(|i| i as u32);
    let fallback = order_pos(default).unwrap_or(0);
    // Position == protocol id only holds while every entry carries NBT
    // (the holder takes NBT-less ones out). Entries the server skips for a
    // pack pomme claimed are filled in first (`net::known_packs`).
    let Some((ident, nbt)) = registry_holder.entry(
        &pomme_registry::identifier::Identifier::new(registry),
        protocol_id,
    ) else {
        return fallback;
    };
    if let Some(asset) = nbt.string("asset_id").map(|s| s.to_str())
        && let Some(suffix) = asset
            .strip_prefix("minecraft:")
            .unwrap_or(&asset)
            .strip_prefix(asset_prefix)
        && let Some(i) = order_pos(suffix)
    {
        return i;
    }
    if let Some(model) = nbt.string("model").map(|s| s.to_str())
        && let Some(i) = order_pos(&model)
    {
        return i;
    }
    order_pos(ident.path()).unwrap_or(fallback)
}

/// Hands a native-layout game frame to the reader that owns its packet.
/// Returns whether one took it.
pub fn handle_raw_game_packet(
    raw: &[u8],
    block_state_table: BlockStateTable,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    shared_tree: &SharedCommandTree,
    batch_size_calculator: &mut ChunkBatchSizeCalculator,
    event_tx: &Sender<NetworkEvent>,
) -> bool {
    let decoded = decode_raw_game_packet(
        raw,
        block_state_table,
        registry_holder,
        sender,
        shared_tree,
        batch_size_calculator,
        event_tx,
    );
    if let Some((packet, Err(e))) = &decoded {
        tracing::warn!("Skipping malformed {packet} packet: {e}");
    }
    decoded.is_some()
}

/// The raw decoder that took `raw`, if any, and how its read went.
pub(crate) type RawDecode = Option<(&'static str, Result<(), String>)>;

/// Runs `raw` through the first raw decoder that claims it.
pub(crate) fn decode_raw_game_packet(
    raw: &[u8],
    block_state_table: BlockStateTable,
    registry_holder: &RegistryHolder,
    sender: &PacketSender,
    shared_tree: &SharedCommandTree,
    batch_size_calculator: &mut ChunkBatchSizeCalculator,
    event_tx: &Sender<NetworkEvent>,
) -> RawDecode {
    fn claimed<E: std::fmt::Display>(
        packet: &'static str,
        result: Option<Result<(), E>>,
    ) -> RawDecode {
        result.map(|r| (packet, r.map_err(|e| e.to_string())))
    }

    let mut cur = std::io::Cursor::new(raw);
    let packet_id = Reader::on_cursor(&mut cur, Reader::varint).ok()?;
    if let Some(decoded) = claimed(
        "recipe",
        super::recipe_wire::handle_raw_recipe_packet(packet_id, &mut cur, event_tx),
    ) {
        return Some(decoded);
    }

    let payload = &raw[cur.position() as usize..];
    claimed(
        "container",
        super::container_wire::handle_raw_container_packet(packet_id, payload, event_tx),
    )
    .or_else(|| {
        claimed(
            "hud",
            super::hud_wire::handle_raw_hud_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "scoreboard",
            super::scoreboard_wire::handle_raw_scoreboard_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "player_info",
            super::player_info_wire::handle_raw_player_info_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "sound",
            super::sound_wire::handle_raw_sound_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "lifecycle",
            super::lifecycle_wire::handle_raw_lifecycle_packet(
                packet_id,
                payload,
                registry_holder,
                sender,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "set_entity_data",
            super::entity_data::handle_raw_entity_data(
                packet_id,
                payload,
                registry_holder,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "update_advancements",
            super::advancement_wire::handle_raw_advancements(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "entity",
            super::entity_wire::handle_raw_entity_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "player",
            super::player_wire::handle_raw_player_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "resource_pack",
            super::resource_pack_wire::handle_raw_resource_pack_packet(
                packet_id, payload, event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "waypoint",
            super::waypoint_wire::handle_raw_waypoint_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| {
        claimed(
            "commands",
            super::commands_wire::handle_raw_commands_packet(
                packet_id,
                payload,
                shared_tree,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "border",
            super::border_wire::handle_raw_border_packet(packet_id, payload, event_tx),
        )
    })
    .or_else(|| ignored(packet_id).then_some(("ignored", Ok(()))))
    .or_else(|| {
        claimed(
            "block",
            super::block_wire::handle_raw_block_packet(
                packet_id,
                payload,
                block_state_table,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        claimed(
            "chunk",
            super::chunk_wire::handle_raw_chunk_packet(
                packet_id,
                payload,
                sender,
                batch_size_calculator,
                event_tx,
            ),
        )
    })
    .or_else(|| {
        (packet_id == explode_packet_id())
            .then(|| {
                claimed(
                    "explode",
                    Some(handle_raw_explode(&mut Reader::new(payload), event_tx)),
                )
            })
            .flatten()
    })
    .or_else(|| {
        (packet_id == level_particles_packet_id())
            .then(|| {
                let parsed = parse_level_particles(&mut Reader::new(payload)).map(|event| {
                    if let Some(event) = event {
                        send_ordered(event_tx, event);
                    }
                });
                claimed("level_particles", Some(parsed))
            })
            .flatten()
    })
}

/// Packets the client doesn't act on yet, skipped by id without decoding.
// TODO: `cookie_request` expects a `cookie_response`, which pomme never
// sends; the rest are features pomme lacks (world border, maps, trading,
// ticking state, transfers, debug renderers and more). Trading on a
// pre-1.20.5 server also needs its offers' item ids remapped to native.
const IGNORED_PACKETS: &[&str] = &[
    "award_stats",
    "block_destruction",
    "bundle_delimiter",
    "change_difficulty",
    "cookie_request",
    "custom_chat_completions",
    "custom_payload",
    "custom_report_details",
    "debug/block_value",
    "debug/chunk_value",
    "debug/entity_value",
    "debug/event",
    "debug_sample",
    "game_rule_values",
    "game_test_highlight_pos",
    "low_disk_space_warning",
    "map_item_data",
    "merchant_offers",
    "mount_screen_open",
    "move_minecart_along_track",
    "open_book",
    "player_combat_end",
    "player_combat_enter",
    "player_look_at",
    "pong_response",
    "projectile_power",
    "select_advancements_tab",
    "server_data",
    "set_default_spawn_position",
    "set_entity_link",
    "store_cookie",
    "tag_query",
    "test_instance_block_status",
    "ticking_state",
    "ticking_step",
    "transfer",
];

fn ignored(packet_id: u32) -> bool {
    use pomme_protocol::{Direction, PacketTable, Phase};

    PacketTable::native()
        .name_of(Phase::Game, Direction::Clientbound, packet_id)
        .is_some_and(|name| IGNORED_PACKETS.contains(&name))
}

/// Runs `raw` through [`handle_raw_game_packet`] with fresh connection
/// state: whether a raw handler took it, and what it sent back.
#[cfg(test)]
pub(crate) fn handle_raw_for_test(
    raw: &[u8],
    block_state_table: BlockStateTable,
    event_tx: &Sender<NetworkEvent>,
) -> (
    bool,
    tokio::sync::mpsc::UnboundedReceiver<crate::net::sender::Outbound>,
) {
    let (out_tx, out_rx) = tokio::sync::mpsc::unbounded_channel();
    let took = handle_raw_game_packet(
        raw,
        block_state_table,
        &RegistryHolder::default(),
        &PacketSender::new(out_tx),
        &SharedCommandTree::default(),
        &mut ChunkBatchSizeCalculator::default(),
        event_tx,
    );
    (took, out_rx)
}

/// The tail of a `ClientboundExplodePacket`: what `handleExplosion` plays
/// and spawns at the center.
struct ExplosionEffects {
    /// A `particle_type` registry id.
    particle: u32,
    sound: pomme_protocol::sound::SoundEvent,
    block_particles: Vec<crate::particle::ExplosionBlockParticle>,
    play_sound: bool,
}

/// `ClientboundExplodePacket.STREAM_CODEC` after the knockback: the
/// explosion particle, the sound, the weighted block particles and whether
/// to play the sound.
fn parse_explosion_effects(r: &mut Reader) -> DecodeResult<ExplosionEffects> {
    let codec = pomme_protocol::item::ItemCodec::native();
    let particle_at = r.pos();
    codec.skip(r, &pomme_protocol::item::PARTICLE)?;
    let particle = Reader::new(r.since(particle_at)).varint()?;
    let sound = pomme_protocol::sound::sound_event(r)?;
    // `WeightedList.streamCodec` over `ExplosionParticleInfo`: the particle,
    // its scaling and speed, then the weight.
    let mut block_particles = Vec::new();
    for _ in 0..r.varint()? {
        let at = r.pos();
        codec.skip(r, &pomme_protocol::item::PARTICLE)?;
        let id = Reader::new(r.since(at)).varint()?;
        block_particles.push(crate::particle::ExplosionBlockParticle {
            kind: crate::particle::ServerParticleKind::from_id(id),
            scaling: r.f32()?,
            speed: r.f32()?,
            weight: r.varint()? as i32,
        });
    }
    Ok(ExplosionEffects {
        particle,
        sound,
        block_particles,
        play_sound: r.bool()?,
    })
}

/// Vanilla 26.3 `ClientPacketListener.handleExplosion`: the sound (volume 4,
/// pitch `(1 + (r - r) * 0.2) * 0.7`, as blocks), the particle with a speed of
/// `(1, 0, 0)`, the block particles to track, then the player's knockback.
fn handle_raw_explode(r: &mut Reader, event_tx: &Sender<NetworkEvent>) -> DecodeResult<()> {
    let center = r.vec3()?;
    let radius = r.f32()?;
    let block_count = r.i32()?;
    let knockback = if r.bool()? { Some(r.vec3()?) } else { None };

    // A tail that doesn't decode must not cost the knockback.
    if let Ok(effects) = parse_explosion_effects(r) {
        if effects.play_sound
            && let Some(sound) = super::sound_wire::sound_ref(effects.sound)
        {
            send_ordered(
                event_tx,
                NetworkEvent::PlaySound {
                    sound,
                    category: crate::audio::CATEGORY_BLOCKS,
                    pos: crate::entity::components::Position::new(center.x, center.y, center.z),
                    volume: 4.0,
                    pitch: (1.0 + (fastrand::f32() - fastrand::f32()) * 0.2) * 0.7,
                    seed: fastrand::u64(..),
                },
            );
        }
        if let Some(kind) = crate::particle::ServerParticleKind::from_id(effects.particle) {
            send_ordered(
                event_tx,
                NetworkEvent::LevelParticles {
                    kind,
                    override_limiter: true,
                    pos: center,
                    x_dist: 1.0,
                    y_dist: 0.0,
                    z_dist: 0.0,
                    max_speed: 1.0,
                    count: 0,
                },
            );
        }
        send_ordered(
            event_tx,
            NetworkEvent::TrackExplosion(crate::particle::TrackedExplosion {
                center,
                radius,
                block_count,
                particles: effects.block_particles,
            }),
        );
    }
    if let Some(delta) = knockback {
        send_ordered(event_tx, NetworkEvent::PlayerKnockback { delta });
    }
    Ok(())
}

/// The native version whose explode layout [`handle_raw_explode`] reads.
#[cfg(test)]
const RAW_EXPLODE_LAYOUT: (&str, i32) = ("26.3", 777);

fn explode_packet_id() -> u32 {
    use pomme_protocol::{Direction, PacketTable, Phase};

    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "explode")
            .expect("explode in packet table")
    })
}

/// `ClientboundLevelParticlesPacket.STREAM_CODEC` (:24): the particle with
/// its options, the two flags, the position, the spread, a speed per axis,
/// the count and how the client randomizes them.
// TODO: only the x speed is used and the randomization type is read past;
// 26.3 gives each axis its own speed and has two other randomizations.
fn parse_level_particles(r: &mut Reader) -> DecodeResult<Option<NetworkEvent>> {
    let particle_at = r.pos();
    pomme_protocol::item::ItemCodec::native().skip(r, &pomme_protocol::item::PARTICLE)?;
    let type_id = Reader::new(r.since(particle_at)).varint()?;
    let override_limiter = r.bool()?;
    let _always_show = r.bool()?;
    let pos = r.vec3()?;
    let x_dist = r.f32()?;
    let y_dist = r.f32()?;
    let z_dist = r.f32()?;
    let max_speed = r.f32()?;
    let _y_max_speed = r.f32()?;
    let _z_max_speed = r.f32()?;
    let count = r.varint()?;
    let _randomization = r.varint()?;
    let Some(kind) = crate::particle::ServerParticleKind::from_id(type_id) else {
        return Ok(None);
    };
    Ok(Some(NetworkEvent::LevelParticles {
        kind,
        override_limiter,
        pos,
        x_dist,
        y_dist,
        z_dist,
        max_speed,
        count,
    }))
}

/// `ClientboundLevelParticles`' packet id from the vanilla-derived table.
fn level_particles_packet_id() -> u32 {
    use pomme_protocol::{Direction, PacketTable, Phase};

    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| {
        PacketTable::native()
            .id(Phase::Game, Direction::Clientbound, "level_particles")
            .expect("level_particles in packet table")
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier, mpsc as std_mpsc};
    use std::time::Duration;

    use pomme_protocol::serverbound::GamePacket;
    use pomme_protocol::wire;

    use super::*;

    fn handle_raw(raw: &[u8], event_tx: &Sender<NetworkEvent>) -> bool {
        handle_raw_for_test(raw, BlockStateTable::native(), event_tx).0
    }

    /// A frame holding just the native id of clientbound packet `name`.
    fn native_frame(name: &str) -> Vec<u8> {
        use pomme_protocol::{Direction, PacketTable, Phase};

        let mut raw = Vec::new();
        let id = PacketTable::native().id(Phase::Game, Direction::Clientbound, name);
        wire::write_varint(&mut raw, id.unwrap());
        raw
    }

    fn assert_event_backpressures(
        queue: impl FnOnce(Sender<NetworkEvent>) + Send,
        assert_event: impl FnOnce(NetworkEvent),
    ) {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        event_tx.send(NetworkEvent::Connected).unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let (done_tx, done_rx) = std_mpsc::channel();

        std::thread::scope(|scope| {
            let worker_barrier = Arc::clone(&barrier);
            scope.spawn(move || {
                worker_barrier.wait();
                queue(event_tx);
                done_tx.send(()).unwrap();
            });

            barrier.wait();
            assert!(
                done_rx.recv_timeout(Duration::from_millis(20)).is_err(),
                "authoritative event must wait for queue capacity instead of being dropped"
            );
            assert!(matches!(event_rx.recv().unwrap(), NetworkEvent::Connected));
            done_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert_event(event_rx.recv().unwrap());
        });
    }

    #[test]
    fn forced_player_rotation_backpressures_instead_of_being_dropped() {
        assert_event_backpressures(
            |event_tx| {
                let mut raw = native_frame("player_rotation");
                raw.extend(45f32.to_be_bytes());
                raw.push(0);
                raw.extend(20f32.to_be_bytes());
                raw.push(0);
                assert!(handle_raw(&raw, &event_tx));
            },
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::PlayerRotation {
                        y_rot: 45.0,
                        x_rot: 20.0,
                        relative_y: false,
                        relative_x: false,
                    }
                ));
            },
        );
    }

    #[test]
    fn authoritative_entity_motion_backpressures_instead_of_being_dropped() {
        let expected = glam::DVec3::new(0.125, 0.75, -0.25);
        assert_event_backpressures(
            move |event_tx| {
                send_ordered(
                    &event_tx,
                    NetworkEvent::EntityMotion {
                        id: 42,
                        velocity: expected,
                    },
                )
            },
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::EntityMotion { id: 42, velocity } if velocity == expected
                ));
            },
        );
    }

    #[test]
    fn send_ordered_blocks_in_place_on_a_multi_thread_runtime() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        assert_event_backpressures(
            move |event_tx| {
                rt.block_on(async {
                    tokio::spawn(async move {
                        send_ordered(&event_tx, NetworkEvent::BlockChangedAck { seq: 3 })
                    })
                    .await
                    .unwrap()
                })
            },
            |event| assert!(matches!(event, NetworkEvent::BlockChangedAck { seq: 3 })),
        );
    }

    #[test]
    fn raw_explode_layout_matches_native() {
        let native = pomme_protocol::version::NATIVE;
        assert_eq!(
            (native.name, native.protocol),
            RAW_EXPLODE_LAYOUT,
            "re-check handle_raw_explode against the new native ClientboundExplodePacket"
        );
    }

    #[test]
    fn explosion_knockback_backpressures_instead_of_being_dropped() {
        let expected = glam::DVec3::new(0.25, 0.5, -0.125);
        assert_event_backpressures(
            move |event_tx| assert!(handle_raw(&explosion_prefix(Some(expected)), &event_tx)),
            |event| {
                assert!(matches!(
                    event,
                    NetworkEvent::PlayerKnockback { delta } if delta == expected
                ));
            },
        );
    }

    #[test]
    fn block_change_ack_backpressures_instead_of_being_dropped() {
        assert_event_backpressures(
            |event_tx| {
                let mut raw = native_frame("block_changed_ack");
                wire::write_varint(&mut raw, 17);
                assert!(handle_raw(&raw, &event_tx));
            },
            |event| assert!(matches!(event, NetworkEvent::BlockChangedAck { seq: 17 })),
        );
    }

    #[test]
    fn play_ping_is_queued_for_ordered_app_thread_handling() {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        let mut raw = native_frame("ping");
        raw.extend(0x1234_5678i32.to_be_bytes());
        let (took, mut out_rx) = handle_raw_for_test(&raw, BlockStateTable::native(), &event_tx);
        assert!(took);

        assert!(matches!(
            event_rx.recv().unwrap(),
            NetworkEvent::Ping { id: 0x1234_5678 }
        ));
        assert!(
            out_rx.try_recv().is_err(),
            "network task must not pong immediately"
        );
    }

    #[test]
    fn chunk_batch_finished_acks_on_the_network_thread() {
        let (event_tx, _event_rx) = crossbeam_channel::bounded(1);
        let mut raw = native_frame("chunk_batch_finished");
        wire::write_varint(&mut raw, 16);
        let (took, mut out_rx) = handle_raw_for_test(&raw, BlockStateTable::native(), &event_tx);
        assert!(took);
        assert!(matches!(
            out_rx.try_recv(),
            Ok(crate::net::sender::Outbound::Packet(packet))
                if matches!(*packet, GamePacket::ChunkBatchReceived { .. })
        ));
    }

    #[test]
    fn set_held_slot_emits_authoritative_hotbar_selection() {
        let (event_tx, event_rx) = crossbeam_channel::bounded(1);
        let receive = |slot| {
            let mut raw = native_frame("set_held_slot");
            wire::write_varint(&mut raw, slot);
            assert!(handle_raw(&raw, &event_tx));
        };

        receive(5);
        assert!(matches!(
            event_rx.recv().unwrap(),
            NetworkEvent::HeldSlot { slot: 5 }
        ));

        for invalid in [9, u32::MAX] {
            receive(invalid);
            assert!(matches!(
                event_rx.try_recv(),
                Err(crossbeam_channel::TryRecvError::Empty)
            ));
        }
    }

    fn explosion_prefix(knockback: Option<glam::DVec3>) -> Vec<u8> {
        let mut raw = Vec::new();
        wire::write_varint(&mut raw, explode_packet_id());
        for value in [12.5_f64, 64.0, -3.25] {
            raw.extend_from_slice(&value.to_be_bytes());
        }
        raw.extend_from_slice(&4.0_f32.to_be_bytes());
        raw.extend_from_slice(&7_i32.to_be_bytes());
        raw.push(knockback.is_some() as u8);
        if let Some(delta) = knockback {
            for value in [delta.x, delta.y, delta.z] {
                raw.extend_from_slice(&value.to_be_bytes());
            }
        }
        raw
    }

    #[test]
    fn raw_native_explosion_recovers_knockback_without_decoding_trailing_payload() {
        let expected = glam::DVec3::new(-0.3125, 0.4375, 0.0625);
        let mut raw = explosion_prefix(Some(expected));
        // A tail that can't be decoded must not cost the knockback.
        raw.extend_from_slice(&[0xff, 0x80]);

        let (tx, rx) = crossbeam_channel::bounded(1);
        assert!(handle_raw(&raw, &tx));
        assert!(matches!(
            rx.recv().unwrap(),
            NetworkEvent::PlayerKnockback { delta } if delta == expected
        ));
    }

    /// The tail after the knockback: particle id, sound holder (registry id
    /// 5), no block particles and `play_sound`.
    fn explosion_tail(particle: u32, play_sound: bool) -> Vec<u8> {
        let mut tail = Vec::new();
        wire::write_varint(&mut tail, particle);
        wire::write_varint(&mut tail, 5 + 1);
        wire::write_varint(&mut tail, 0);
        tail.push(play_sound as u8);
        tail
    }

    #[test]
    fn raw_native_explosion_plays_its_sound_and_spawns_its_particle_then_knocks_back() {
        let expected = glam::DVec3::new(0.25, 0.5, -0.125);
        let mut raw = explosion_prefix(Some(expected));
        raw.extend(explosion_tail(29, true));

        let (tx, rx) = crossbeam_channel::bounded(8);
        assert!(handle_raw(&raw, &tx));
        match rx.try_recv().unwrap() {
            NetworkEvent::PlaySound {
                category,
                pos,
                volume,
                pitch,
                ..
            } => {
                assert_eq!(category, crate::audio::CATEGORY_BLOCKS);
                assert_eq!((pos.x, pos.y, pos.z), (12.5, 64.0, -3.25));
                assert_eq!(volume, 4.0);
                // (1 + (-1..1) * 0.2) * 0.7
                assert!((0.56..=0.84).contains(&pitch), "{pitch}");
            }
            _ => panic!("expected the sound first"),
        }
        match rx.try_recv().unwrap() {
            NetworkEvent::LevelParticles {
                kind: crate::particle::ServerParticleKind::ExplosionEmitter,
                override_limiter: true,
                pos,
                x_dist,
                max_speed,
                count: 0,
                ..
            } => {
                assert_eq!(pos, glam::DVec3::new(12.5, 64.0, -3.25));
                assert_eq!((x_dist, max_speed), (1.0, 1.0));
            }
            _ => panic!("expected the particle second"),
        }
        // The block particles are tracked once the sound and particle went.
        match rx.try_recv().unwrap() {
            NetworkEvent::TrackExplosion(explosion) => {
                assert_eq!(explosion.center, glam::DVec3::new(12.5, 64.0, -3.25));
                assert_eq!((explosion.radius, explosion.block_count), (4.0, 7));
                assert!(explosion.particles.is_empty());
            }
            _ => panic!("expected the block particles third"),
        }
        assert!(matches!(
            rx.try_recv().unwrap(),
            NetworkEvent::PlayerKnockback { delta } if delta == expected
        ));
    }

    #[test]
    fn raw_native_explosion_tracks_its_block_particles_and_honors_play_sound() {
        let mut raw = explosion_prefix(None);
        let mut tail = Vec::new();
        wire::write_varint(&mut tail, 30);
        wire::write_varint(&mut tail, 5 + 1);
        // Two block particles: the particle (a bare `smoke`, 72), its
        // scaling and speed, then the weight.
        wire::write_varint(&mut tail, 2);
        for weight in [1, 3] {
            wire::write_varint(&mut tail, 72);
            tail.extend_from_slice(&1.0_f32.to_be_bytes());
            tail.extend_from_slice(&0.5_f32.to_be_bytes());
            wire::write_varint(&mut tail, weight);
        }
        tail.push(0);
        raw.extend(tail);

        let (tx, rx) = crossbeam_channel::bounded(8);
        assert!(handle_raw(&raw, &tx));
        // No sound, since the packet says not to play it.
        assert!(matches!(
            rx.try_recv().unwrap(),
            NetworkEvent::LevelParticles {
                kind: crate::particle::ServerParticleKind::Explosion,
                ..
            }
        ));
        let NetworkEvent::TrackExplosion(explosion) = rx.try_recv().unwrap() else {
            panic!("expected the block particles");
        };
        let [first, second] = &explosion.particles[..] else {
            panic!("two block particles");
        };
        assert!(matches!(
            first.kind,
            Some(crate::particle::ServerParticleKind::Smoke)
        ));
        assert_eq!((first.scaling, first.speed, first.weight), (1.0, 0.5, 1));
        assert_eq!(second.weight, 3);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn raw_native_explosion_without_knockback_is_consumed_without_event() {
        let mut raw = explosion_prefix(None);
        raw.push(0xff);

        let (tx, rx) = crossbeam_channel::bounded(1);
        assert!(handle_raw(&raw, &tx));
        assert!(matches!(
            rx.try_recv(),
            Err(crossbeam_channel::TryRecvError::Empty)
        ));
    }
}
