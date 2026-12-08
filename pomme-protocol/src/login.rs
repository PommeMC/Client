//! The login phase, as vanilla 26.2 lays it out
//! (`net/minecraft/network/protocol/login`, and the cookie packets it shares
//! with later phases in `protocol/cookie`), and 26.4's key exchange, whose
//! handshake no older layout can express.

use crate::codec::{DecodeResult, Reader};
use crate::packets::{Direction, PacketTable, Phase};
use crate::player_info::{Property, property};
use crate::wire::{write_byte_array, write_utf, write_varint};

/// `ClientboundLoginDisconnectPacket`'s `lenientJson(262144)`.
const MAX_REASON_LENGTH: usize = 262_144;
/// `ByteBufCodecs.PLAYER_NAME`.
const MAX_NAME_LENGTH: usize = 16;
/// `ByteBufCodecs.GAME_PROFILE_PROPERTIES`' `readCount`.
const MAX_PROPERTIES: usize = 16;

/// What the client sends while logging in.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerboundLogin {
    /// `ServerboundHelloPacket`.
    Hello { name: String, profile_id: u128 },
    /// `ServerboundKeyPacket`: the shared secret and the server's challenge,
    /// each encrypted with its public key.
    Key {
        key: Vec<u8>,
        encrypted_challenge: Vec<u8>,
    },
    /// 26.4's `ServerboundKeyPacket`: the client's X.509-encoded X25519 key
    /// and the integrity digest both ends derive.
    ExchangeKey {
        public_key: Vec<u8>,
        signature: [u8; 32],
    },
    /// 26.4's `ServerboundOptionsAppliedPacket`.
    OptionsApplied,
    /// `ServerboundCustomQueryAnswerPacket` with no payload, the answer
    /// vanilla gives every query.
    CustomQueryAnswer { transaction_id: i32 },
    /// `ServerboundLoginAcknowledgedPacket`.
    LoginAcknowledged,
    /// `ServerboundCookieResponsePacket`.
    CookieResponse {
        key: String,
        payload: Option<Vec<u8>>,
    },
}

impl ServerboundLogin {
    /// The packet's name in the packet table.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "hello",
            Self::Key { .. } | Self::ExchangeKey { .. } => "key",
            Self::OptionsApplied => "options_applied",
            Self::CustomQueryAnswer { .. } => "custom_query_answer",
            Self::LoginAcknowledged => "login_acknowledged",
            Self::CookieResponse { .. } => "cookie_response",
        }
    }

    /// The native frame: the packet id, then the body.
    pub fn encode(&self) -> Vec<u8> {
        self.encode_in(PacketTable::native())
    }

    /// The frame with `table`'s id for the packet, then the body.
    pub fn encode_in(&self, table: &PacketTable) -> Vec<u8> {
        let mut buf = table
            .serverbound_frame(Phase::Login, self.name())
            .unwrap_or_else(|| panic!("{} missing from packet table", self.name()));
        match self {
            Self::Hello { name, profile_id } => {
                write_utf(&mut buf, name);
                buf.extend(profile_id.to_be_bytes());
            }
            Self::Key {
                key,
                encrypted_challenge,
            } => {
                write_byte_array(&mut buf, key);
                write_byte_array(&mut buf, encrypted_challenge);
            }
            Self::ExchangeKey {
                public_key,
                signature,
            } => {
                write_byte_array(&mut buf, public_key);
                buf.extend_from_slice(signature);
            }
            Self::OptionsApplied => {}
            Self::CustomQueryAnswer { transaction_id } => {
                write_varint(&mut buf, *transaction_id as u32);
                buf.push(0);
            }
            Self::LoginAcknowledged => {}
            Self::CookieResponse { key, payload } => {
                cookie_response(&mut buf, key, payload.as_deref());
            }
        }
        buf
    }
}

/// `ServerboundCookieResponsePacket`'s body, the same in every phase.
pub(crate) fn cookie_response(buf: &mut Vec<u8>, key: &str, payload: Option<&[u8]>) {
    write_utf(buf, key);
    buf.push(u8::from(payload.is_some()));
    if let Some(payload) = payload {
        write_byte_array(buf, payload);
    }
}

/// What the server sends while the client logs in.
#[derive(Clone, Debug, PartialEq)]
pub enum LoginPacket {
    /// The reason, a text component as JSON.
    // TODO: vanilla parses it with `LenientJsonParser`, which also takes JSON
    // that `serde_json` rejects.
    Disconnect(serde_json::Value),
    Hello(Hello),
    /// 26.4's `ClientboundKeyPacket`, which replaced the hello.
    Key(KeyRequest),
    Finished(Finished),
    /// The size from which frames are compressed; negative for never.
    Compression(i32),
    /// 26.4's `ClientboundSetupCompressionPacket`: the same size, kept until
    /// the options that turn compression on.
    SetupCompression(i32),
    /// 26.4's `ClientboundApplyOptionsPacket`.
    ApplyOptions(ConnectionOptions),
    /// `ClientboundCustomQueryPacket`; vanilla discards the payload too.
    CustomQuery {
        transaction_id: i32,
    },
    /// The key of the cookie asked for.
    CookieRequest(String),
}

/// `ClientboundHelloPacket`, the encryption request.
#[derive(Clone, Debug, PartialEq)]
pub struct Hello {
    pub server_id: String,
    pub public_key: Vec<u8>,
    pub challenge: Vec<u8>,
    pub should_authenticate: bool,
}

/// 26.4's `ClientboundKeyPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRequest {
    pub salt: i64,
    pub server_id: String,
    /// X.509-encoded X25519.
    pub server_key: Vec<u8>,
    pub should_authenticate: bool,
}

/// `ConnectionOptionsPacket`'s flags: what 26.4's login turns on once both
/// ends are ready for it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ConnectionOptions(pub u8);

impl ConnectionOptions {
    pub const ENCRYPTION: Self = Self(1);
    pub const COMPRESSION: Self = Self(2);

    pub fn encryption(self) -> bool {
        self.0 & Self::ENCRYPTION.0 != 0
    }

    pub fn compression(self) -> bool {
        self.0 & Self::COMPRESSION.0 != 0
    }
}

/// `ClientboundLoginFinishedPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub profile: GameProfile,
    pub session_id: u128,
    /// Empty before 26.4, which added them.
    pub options: ConnectionOptions,
}

/// `ByteBufCodecs.GAME_PROFILE`.
#[derive(Clone, Debug, PartialEq)]
pub struct GameProfile {
    pub id: u128,
    pub name: String,
    pub properties: Vec<Property>,
}

/// Decodes login packet `name`; `None` if it isn't one.
pub fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<LoginPacket>> {
    Some(match name {
        "login_disconnect" => r.utf(MAX_REASON_LENGTH).and_then(|reason| {
            serde_json::from_str(reason)
                .map(LoginPacket::Disconnect)
                .map_err(|_| r.error("reason isn't JSON"))
        }),
        "hello" => hello(r).map(LoginPacket::Hello),
        "key" => key_request(r).map(LoginPacket::Key),
        "login_finished" => finished(r).map(LoginPacket::Finished),
        "login_compression" => r.var_i32().map(LoginPacket::Compression),
        "setup_compression" => r.var_i32().map(LoginPacket::SetupCompression),
        "apply_options" => r
            .u8()
            .map(|o| LoginPacket::ApplyOptions(ConnectionOptions(o))),
        "custom_query" => custom_query(r),
        "cookie_request" => r
            .identifier()
            .map(|key| LoginPacket::CookieRequest(key.to_owned())),
        _ => return None,
    })
}

/// [`read`] for 26.4 on, whose `login_finished` ends in the options to apply.
fn read_with_options(name: &str, r: &mut Reader) -> Option<DecodeResult<LoginPacket>> {
    if name != "login_finished" {
        return read(name, r);
    }
    Some(finished(r).and_then(|finished| {
        Ok(LoginPacket::Finished(Finished {
            options: ConnectionOptions(r.u8()?),
            ..finished
        }))
    }))
}

/// Decodes a whole clientbound login frame, its id first, as [`table_for`]'s
/// table lays it out.
pub fn read_frame(table: &PacketTable, frame: &[u8]) -> DecodeResult<LoginPacket> {
    let read = if has_connection_options(table) {
        read_with_options
    } else {
        read
    };
    table.read_clientbound(Phase::Login, frame, read)
}

/// The table login frames are read and written with on `protocol`'s wire:
/// its own from 26.4, whose key exchange nothing older can express, and the
/// native one before, whose layout the translation rewrites them to.
pub fn table_for(protocol: i32) -> &'static PacketTable {
    PacketTable::for_protocol(protocol)
        .filter(|table| has_connection_options(table))
        .unwrap_or_else(PacketTable::native)
}

/// Whether `table`'s login applies [`ConnectionOptions`] (26.4 on).
fn has_connection_options(table: &PacketTable) -> bool {
    table
        .id(Phase::Login, Direction::Clientbound, "apply_options")
        .is_some()
}

fn hello(r: &mut Reader) -> DecodeResult<Hello> {
    Ok(Hello {
        server_id: r.utf(20)?.to_owned(),
        public_key: whole_byte_array(r)?,
        challenge: whole_byte_array(r)?,
        should_authenticate: r.bool()?,
    })
}

fn key_request(r: &mut Reader) -> DecodeResult<KeyRequest> {
    /// `ByteBufCodecs.X509_XDH_PUBLIC_KEY`'s `byteArray(256 + 128)`.
    const MAX_KEY_LENGTH: usize = 384;

    Ok(KeyRequest {
        salt: r.i64()?,
        server_id: r.utf(20)?.to_owned(),
        server_key: r.byte_array(MAX_KEY_LENGTH)?.to_vec(),
        should_authenticate: r.bool()?,
    })
}

/// `FriendlyByteBuf.readByteArray()`, bounded only by what is left.
fn whole_byte_array(r: &mut Reader) -> DecodeResult<Vec<u8>> {
    Ok(r.byte_array(r.remaining())?.to_vec())
}

fn finished(r: &mut Reader) -> DecodeResult<Finished> {
    Ok(Finished {
        profile: GameProfile {
            id: r.uuid()?,
            name: r.utf(MAX_NAME_LENGTH)?.to_owned(),
            properties: r.list(MAX_PROPERTIES, property)?,
        },
        session_id: r.uuid()?,
        options: ConnectionOptions::default(),
    })
}

/// `ClientboundCustomQueryPacket.readUnknownPayload`: the channel, then
/// whatever is left, skipped.
fn custom_query(r: &mut Reader) -> DecodeResult<LoginPacket> {
    /// `ClientboundCustomQueryPacket.MAX_PAYLOAD_SIZE`.
    const MAX_PAYLOAD: usize = 0x10_0000;

    let transaction_id = r.var_i32()?;
    r.identifier()?;
    if r.remaining() > MAX_PAYLOAD {
        return Err(r.error("payload over its maximum"));
    }
    r.bytes(r.remaining())?;
    Ok(LoginPacket::CustomQuery { transaction_id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla_fixtures::{case, case_26_4};

    const UUID: u128 = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;

    /// One of every serverbound packet, carrying what `CodecOracle`'s `login`
    /// encoded.
    fn packets() -> Vec<ServerboundLogin> {
        vec![
            ServerboundLogin::Hello {
                name: "Player".into(),
                profile_id: UUID,
            },
            ServerboundLogin::Key {
                key: vec![1, 2, 3],
                encrypted_challenge: vec![4, 5],
            },
            ServerboundLogin::CustomQueryAnswer {
                transaction_id: 300,
            },
            ServerboundLogin::LoginAcknowledged,
            ServerboundLogin::CookieResponse {
                key: "minecraft:session".into(),
                payload: Some(vec![1, 2, 3]),
            },
        ]
    }

    #[test]
    fn serverbound_packets_encode_as_vanilla_does() {
        for packet in packets() {
            let frame = packet.encode();
            assert_eq!(
                frame[1..],
                case(&format!("login/serverbound/{}", packet.name())),
                "{}",
                packet.name()
            );
        }
    }

    #[test]
    fn an_absent_cookie_payload_is_one_flag() {
        let absent = ServerboundLogin::CookieResponse {
            key: "a".into(),
            payload: None,
        };
        assert_eq!(absent.encode(), [4, 1, b'a', 0]);
    }

    /// The clientbound frame of fixture `name`.
    fn frame(name: &str) -> Vec<u8> {
        frame_in(
            PacketTable::native(),
            &case(&format!("login/clientbound/{name}")),
            name,
        )
    }

    /// `payload` behind `table`'s id for clientbound packet `name`.
    fn frame_in(table: &PacketTable, payload: &[u8], name: &str) -> Vec<u8> {
        let id = table
            .id(Phase::Login, Direction::Clientbound, name)
            .unwrap();
        let mut frame = vec![id as u8];
        frame.extend(payload);
        frame
    }

    fn native(frame: &[u8]) -> DecodeResult<LoginPacket> {
        read_frame(PacketTable::native(), frame)
    }

    #[test]
    fn clientbound_packets_match_vanilla_encoder() {
        assert_eq!(
            native(&frame("login_disconnect")),
            Ok(LoginPacket::Disconnect("Kicked".into()))
        );
        assert_eq!(
            native(&frame("hello")),
            Ok(LoginPacket::Hello(Hello {
                server_id: "server".into(),
                public_key: vec![1, 2, 3],
                challenge: vec![4, 5, 6, 7],
                should_authenticate: true,
            }))
        );
        assert_eq!(
            native(&frame("login_finished")),
            Ok(LoginPacket::Finished(Finished {
                profile: GameProfile {
                    id: UUID,
                    name: "Player".into(),
                    properties: vec![Property {
                        name: "textures".into(),
                        value: "value".into(),
                        signature: Some("signature".into()),
                    }],
                },
                session_id: UUID.swap_bytes(),
                options: ConnectionOptions::default(),
            }))
        );
        assert_eq!(
            native(&frame("login_compression")),
            Ok(LoginPacket::Compression(256))
        );
        assert_eq!(
            native(&frame("custom_query")),
            Ok(LoginPacket::CustomQuery {
                transaction_id: 300
            })
        );
        assert_eq!(
            native(&frame("cookie_request")),
            Ok(LoginPacket::CookieRequest("minecraft:session".into()))
        );
    }

    #[test]
    fn a_frame_that_isnt_a_login_packet_is_an_error() {
        assert!(native(&[9]).is_err());
        // Compression with a byte left over.
        assert!(native(&[3, 0, 0]).is_err());
        assert!(native(&[0, 1, b'{']).is_err());
    }

    fn table_26_4() -> &'static PacketTable {
        PacketTable::for_protocol(778).unwrap()
    }

    /// 26.4's clientbound frame of fixture `name`.
    fn frame_26_4(name: &str) -> Vec<u8> {
        frame_in(
            table_26_4(),
            &case_26_4(&format!("login/clientbound/{name}")),
            name,
        )
    }

    #[test]
    fn the_key_exchange_reads_as_26_4_encodes_it() {
        let read = |name| read_frame(table_26_4(), &frame_26_4(name));
        let Ok(LoginPacket::Key(key)) = read("key") else {
            panic!("not a key request");
        };
        assert_eq!(key.salt, 0xfedc_ba98_7654_3210_u64 as i64);
        assert_eq!(key.server_id, "server");
        assert_eq!(key.server_key.len(), 44, "X.509 around 32 key bytes");
        assert!(key.should_authenticate);
        assert_eq!(
            read("setup_compression"),
            Ok(LoginPacket::SetupCompression(256))
        );
        assert_eq!(
            read("apply_options"),
            Ok(LoginPacket::ApplyOptions(ConnectionOptions::ENCRYPTION))
        );
        let Ok(LoginPacket::Finished(finished)) = read("login_finished") else {
            panic!("not login_finished");
        };
        assert_eq!(finished.profile.name, "Player");
        assert_eq!(finished.options, ConnectionOptions::COMPRESSION);
    }

    #[test]
    fn the_key_exchange_answers_encode_as_26_4_does() {
        let key = case_26_4("login/serverbound/key");
        let (public_key, signature) = key[1..].split_at(44);
        let packets = [
            ServerboundLogin::ExchangeKey {
                public_key: public_key.to_vec(),
                signature: signature.try_into().unwrap(),
            },
            ServerboundLogin::OptionsApplied,
        ];
        for packet in packets {
            assert_eq!(
                packet.encode_in(table_26_4())[1..],
                case_26_4(&format!("login/serverbound/{}", packet.name())),
                "{}",
                packet.name()
            );
        }
    }

    #[test]
    fn only_26_4_reads_and_writes_login_with_its_own_table() {
        assert!(std::ptr::eq(table_for(778), table_26_4()));
        assert!(std::ptr::eq(table_for(777), PacketTable::native()));
        assert!(std::ptr::eq(table_for(763), PacketTable::native()));
    }
}
