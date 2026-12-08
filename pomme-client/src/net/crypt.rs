//! Vanilla `Crypt` as the client uses it: the login key exchange, and the
//! AES/CFB8 stream every packet goes through once the server asks for
//! encryption. From 26.4 the exchange is `SessionKeyExchange`'s X25519 in
//! place of RSA, and each direction has its own key and IV.

use aes::Aes128;
use aes::cipher::inout::InOutBuf;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use rand::Rng;
use rand::rand_core::UnwrapErr;
use rand::rngs::SysRng;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha2::Sha256;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::util::JavaRandom;

pub type Encryptor = cfb8::Encryptor<Aes128>;
pub type Decryptor = cfb8::Decryptor<Aes128>;

/// What `ClientHandshakePacketListenerImpl.handleHello` makes of the server's
/// hello: a fresh shared secret, and it and the server's challenge encrypted
/// to the server's public key.
pub struct KeyExchange {
    pub secret_key: [u8; 16],
    pub encrypted_secret_key: Vec<u8>,
    pub encrypted_challenge: Vec<u8>,
}

/// `Crypt.generateSecretKey` and `Crypt.encryptUsingKey`: a 128-bit AES key,
/// with RSA and PKCS#1 v1.5 padding to the DER-encoded `public_key`.
pub fn key_exchange(public_key: &[u8], challenge: &[u8]) -> Result<KeyExchange, String> {
    let mut random = UnwrapErr(SysRng);
    let mut secret_key = [0u8; 16];
    random.fill_bytes(&mut secret_key);
    let public_key = RsaPublicKey::from_public_key_der(public_key).map_err(|e| e.to_string())?;
    let mut encrypt = |bytes: &[u8]| {
        public_key
            .encrypt(&mut random, Pkcs1v15Encrypt, bytes)
            .map_err(|e| e.to_string())
    };
    Ok(KeyExchange {
        secret_key,
        encrypted_secret_key: encrypt(&secret_key)?,
        encrypted_challenge: encrypt(challenge)?,
    })
}

/// `Crypt.getCipher("AES/CFB8/NoPadding")` for each direction: the secret is
/// both the key and the initial vector.
pub fn ciphers(secret_key: &[u8; 16]) -> (Encryptor, Decryptor) {
    (
        encryptor(secret_key, secret_key),
        decryptor(secret_key, secret_key),
    )
}

/// `StreamCryptoUtils.getCipher(ENCRYPT_MODE, key, iv)`.
pub fn encryptor(key: &[u8; 16], iv: &[u8; 16]) -> Encryptor {
    Encryptor::new(key.into(), iv.into())
}

/// `StreamCryptoUtils.getCipher(DECRYPT_MODE, key, iv)`.
pub fn decryptor(key: &[u8; 16], iv: &[u8; 16]) -> Decryptor {
    Decryptor::new(key.into(), iv.into())
}

type HmacSha256 = Hmac<Sha256>;

/// `SessionKeys.DIGEST_SEPARATOR`, `'+'`, between the parts of each digest.
const DIGEST_SEPARATOR: u8 = 43;

/// `SessionKeyExchange.SALT`, after the session's own salt in the HKDF salt.
const SALT: [i64; 3] = [
    3195254534265565831,
    8302438179253405948,
    6794457759077931664,
];

/// The DER `SubjectPublicKeyInfo` header `PublicKey.getEncoded` puts before an
/// X25519 key's 32 bytes.
const X25519_X509_HEADER: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x03, 0x21, 0x00,
];

fn x509(key: &PublicKey) -> Vec<u8> {
    [&X25519_X509_HEADER[..], key.as_bytes()].concat()
}

/// `ByteBufCodecs.X509_XDH_PUBLIC_KEY`'s decode, narrowed to X25519 as
/// `createSessionKeys` narrows it.
fn parse_x509(bytes: &[u8]) -> Result<PublicKey, String> {
    let key: [u8; 32] = bytes
        .strip_prefix(&X25519_X509_HEADER)
        .and_then(|key| key.try_into().ok())
        .ok_or("Malformed public XDH key bytes")?;
    Ok(PublicKey::from(key))
}

fn hmac(key: &[u8]) -> HmacSha256 {
    <HmacSha256 as KeyInit>::new_from_slice(key).expect("HMAC takes any key length")
}

/// `SessionCommonInfo`: what the server's key packet fixes for both ends.
#[derive(Clone, Copy)]
pub struct SessionCommonInfo {
    pub protocol: i32,
    pub salt: i64,
    pub authentication_requested: bool,
}

impl SessionCommonInfo {
    fn add_to_digest(&self, mac: &mut HmacSha256) {
        mac.update(&self.protocol.to_be_bytes());
        mac.update(&[DIGEST_SEPARATOR]);
        mac.update(&self.salt.to_be_bytes());
        mac.update(&[DIGEST_SEPARATOR]);
        mac.update(&[if self.authentication_requested { 1 } else { 2 }]);
    }
}

/// `SessionKeyExchange.Side`: the server is A, the client B.
#[derive(Clone, Copy)]
pub enum Side {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the server's end; tests play it")
    )]
    A,
    B,
}

/// `PublicPeerInfo`: one end's X.509-encoded key and its name.
struct PeerInfo {
    key: Vec<u8>,
    name: String,
}

impl PeerInfo {
    fn add_to_digest(&self, mac: &mut HmacSha256) {
        mac.update(self.name.as_bytes());
        mac.update(&[DIGEST_SEPARATOR]);
        mac.update(&self.key);
    }
}

/// `SessionKeyExchange`: one end of 26.4's login key exchange.
pub struct SessionKeyExchange {
    common: SessionCommonInfo,
    own_side: Side,
    own_name: String,
    secret: StaticSecret,
}

impl SessionKeyExchange {
    /// `createClientSide`: a fresh X25519 pair for the client named `name`.
    pub fn client_side(name: &str, common: SessionCommonInfo) -> Self {
        let mut secret = [0; 32];
        UnwrapErr(SysRng).fill_bytes(&mut secret);
        Self::new(common, Side::B, name, secret)
    }

    pub fn new(
        common: SessionCommonInfo,
        own_side: Side,
        own_name: &str,
        secret: [u8; 32],
    ) -> Self {
        Self {
            common,
            own_side,
            own_name: own_name.to_owned(),
            secret: StaticSecret::from(secret),
        }
    }

    /// The X.509-encoded public key, as the key packets carry it.
    pub fn public_key(&self) -> Vec<u8> {
        x509(&PublicKey::from(&self.secret))
    }

    /// `createSessionKeys`: X25519 with the peer's key, then one HKDF-SHA256
    /// expansion per key, salted with the session's salt and [`SALT`].
    pub fn session_keys(&self, peer_key: &[u8], peer_name: &str) -> Result<SessionKeys, String> {
        let shared = self.secret.diffie_hellman(&parse_x509(peer_key)?);
        // `XDHKeyAgreement` refuses the all-zero secret of a small-order point.
        if !shared.was_contributory() {
            return Err("Point has small order".into());
        }
        let own = PeerInfo {
            key: self.public_key(),
            name: self.own_name.clone(),
        };
        let peer = PeerInfo {
            key: peer_key.to_vec(),
            name: peer_name.to_owned(),
        };
        let (a, b) = match self.own_side {
            Side::A => (own, peer),
            Side::B => (peer, own),
        };
        let auth_params = format!("a={};b={}", a.name, b.name);
        let connection_params = format!("{auth_params};protocol={}", self.common.protocol);

        let salt: Vec<u8> = std::iter::once(self.common.salt)
            .chain(SALT)
            .flat_map(i64::to_be_bytes)
            .collect();
        let kdf = Hkdf::<Sha256>::new(Some(&salt), shared.as_bytes());
        fn expand<const N: usize>(kdf: &Hkdf<Sha256>, label: &str, params: &str) -> [u8; N] {
            let mut key = [0; N];
            kdf.expand(format!("{label};{params}").as_bytes(), &mut key)
                .expect("HKDF-SHA256 expands to 32 bytes and more");
            key
        }
        Ok(SessionKeys {
            common: self.common,
            a_to_b: expand(&kdf, "a_to_b", &connection_params),
            b_to_a: expand(&kdf, "b_to_a", &connection_params),
            authentication: expand(&kdf, "authenticate", &auth_params),
            integrity: expand(&kdf, "verify", &auth_params),
            a,
            b,
        })
    }
}

/// `SessionKeys`: a stream key per direction, and the keys of the two digests.
pub struct SessionKeys {
    common: SessionCommonInfo,
    a: PeerInfo,
    b: PeerInfo,
    a_to_b: [u8; 16],
    b_to_a: [u8; 16],
    authentication: [u8; 32],
    integrity: [u8; 32],
}

impl SessionKeys {
    pub fn inbound_key(&self, own_side: Side) -> &[u8; 16] {
        match own_side {
            Side::A => &self.b_to_a,
            Side::B => &self.a_to_b,
        }
    }

    pub fn outbound_key(&self, own_side: Side) -> &[u8; 16] {
        match own_side {
            Side::A => &self.a_to_b,
            Side::B => &self.b_to_a,
        }
    }

    /// `computeKeysAuthenticationDigest`: the server id the session server is
    /// told, the first 25 bytes of a MAC over both keys in base32hex.
    pub fn authentication_digest(&self) -> String {
        let mut mac = hmac(&self.authentication);
        mac.update(&self.a.key);
        mac.update(&[DIGEST_SEPARATOR]);
        mac.update(&self.b.key);
        data_encoding::BASE32HEX.encode(&mac.finalize().into_bytes()[..25])
    }

    /// `computeIntegrityDigest`: the client's signature in its key packet, and
    /// the seed of the stream IVs.
    pub fn integrity_digest(&self) -> [u8; 32] {
        let mut mac = hmac(&self.integrity);
        self.common.add_to_digest(&mut mac);
        mac.update(&[DIGEST_SEPARATOR]);
        self.a.add_to_digest(&mut mac);
        mac.update(&[DIGEST_SEPARATOR]);
        self.b.add_to_digest(&mut mac);
        mac.finalize().into_bytes().into()
    }
}

/// `StreamCryptoUtils.IVPair`.
pub struct IvPair {
    pub server_to_client: [u8; 16],
    pub client_to_server: [u8; 16],
}

/// `new IVGenerator(signature).generatePair()`: `java.util.Random` seeded
/// with `Arrays.hashCode(signature)`, the server-to-client IV drawn first.
pub fn iv_pair(signature: &[u8]) -> IvPair {
    let seed = signature.iter().fold(1i32, |hash, &b| {
        hash.wrapping_mul(31).wrapping_add(i32::from(b as i8))
    });
    let mut random = JavaRandom::new(i64::from(seed));
    let mut iv = || {
        let mut iv = [0; 16];
        random.next_bytes(&mut iv);
        iv
    };
    IvPair {
        server_to_client: iv(),
        client_to_server: iv(),
    }
}

/// CFB8 works a byte at a time, so any length is a whole number of blocks.
pub fn encrypt(cipher: &mut Encryptor, bytes: &mut [u8]) {
    let (blocks, _) = InOutBuf::from(bytes).into_chunks();
    cipher.encrypt_blocks_inout(blocks);
}

pub fn decrypt(cipher: &mut Decryptor, bytes: &mut [u8]) {
    let (blocks, _) = InOutBuf::from(bytes).into_chunks();
    cipher.decrypt_blocks_inout(blocks);
}

/// The server's end of the key exchange, for tests.
#[cfg(test)]
pub(super) struct ServerKey {
    private_key: rsa::RsaPrivateKey,
    /// DER-encoded, as the hello carries it.
    pub public_key: Vec<u8>,
}

#[cfg(test)]
impl ServerKey {
    pub fn new() -> Self {
        use rsa::pkcs8::EncodePublicKey;

        let private_key = rsa::RsaPrivateKey::new(&mut rand::rng(), 1024).unwrap();
        let public_key = private_key.to_public_key().to_public_key_der().unwrap();
        Self {
            public_key: public_key.into_vec(),
            private_key,
        }
    }

    pub fn decrypt(&self, bytes: &[u8]) -> Vec<u8> {
        self.private_key.decrypt(Pkcs1v15Encrypt, bytes).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes `javax.crypto`'s AES/CFB8/NoPadding gives for the same key
    /// and input, the stream carrying on from one packet to the next.
    #[test]
    fn the_stream_matches_javas_cipher_across_packets() {
        let (mut encryptor, mut decryptor) = ciphers(b"1234567890123456");
        let mut first: Vec<u8> = (0..10).collect();
        let mut second: Vec<u8> = (10..20).collect();
        encrypt(&mut encryptor, &mut first);
        encrypt(&mut encryptor, &mut second);
        assert_eq!(first, FIRST);
        assert_eq!(second, SECOND);

        decrypt(&mut decryptor, &mut first);
        decrypt(&mut decryptor, &mut second);
        assert_eq!(first, (0..10).collect::<Vec<u8>>());
        assert_eq!(second, (10..20).collect::<Vec<u8>>());
    }

    #[test]
    fn the_server_can_decrypt_the_secret_and_the_challenge() {
        let server = ServerKey::new();
        let challenge = [7, 3, 9, 1];
        let exchange = key_exchange(&server.public_key, &challenge).unwrap();

        assert_eq!(
            server.decrypt(&exchange.encrypted_secret_key),
            exchange.secret_key
        );
        assert_eq!(server.decrypt(&exchange.encrypted_challenge), challenge);
    }

    const FIRST: [u8; 10] = [117, 151, 183, 45, 229, 232, 43, 181, 121, 16];
    const SECOND: [u8; 10] = [185, 223, 129, 153, 173, 140, 133, 239, 59, 168];

    /// The session `KeyExchangeOracle` ran.
    const COMMON: SessionCommonInfo = SessionCommonInfo {
        protocol: 778,
        salt: 0xfedc_ba98_7654_3210_u64 as i64,
        authentication_requested: true,
    };

    fn key_exchange_case(name: &str) -> Vec<u8> {
        pomme_protocol::vanilla_fixtures::case_26_4(&format!("key_exchange/{name}"))
    }

    /// The oracle's end on `side`, from its private scalar.
    fn oracle_end(side: Side, name: &str) -> SessionKeyExchange {
        let scalar = match side {
            Side::A => "server_scalar",
            Side::B => "client_scalar",
        };
        let secret = key_exchange_case(scalar).try_into().unwrap();
        SessionKeyExchange::new(COMMON, side, name, secret)
    }

    #[test]
    fn the_session_keys_match_26_4s() {
        let client = oracle_end(Side::B, "Player");
        let server = oracle_end(Side::A, "server");
        let key = |packet| pomme_protocol::vanilla_fixtures::case_26_4(packet);
        assert_eq!(client.public_key(), key("login/serverbound/key")[1..45]);
        assert!(
            key("login/clientbound/key")
                .windows(44)
                .any(|k| k == server.public_key())
        );

        let keys = client.session_keys(&server.public_key(), "server").unwrap();
        let server_keys = server.session_keys(&client.public_key(), "Player").unwrap();
        let signature = keys.integrity_digest();
        assert_eq!(signature[..], key_exchange_case("integrity_digest"));
        assert_eq!(server_keys.integrity_digest(), signature);
        assert_eq!(
            keys.authentication_digest().as_bytes(),
            key_exchange_case("authentication_digest")
        );

        let ivs = iv_pair(&signature);
        let stream = |key, iv| {
            let mut bytes: Vec<u8> = (0..40).collect();
            encrypt(&mut encryptor(key, iv), &mut bytes);
            bytes
        };
        let server_to_client = stream(server_keys.outbound_key(Side::A), &ivs.server_to_client);
        assert_eq!(server_to_client, key_exchange_case("server_to_client"));
        assert_eq!(
            stream(keys.outbound_key(Side::B), &ivs.client_to_server),
            key_exchange_case("client_to_server")
        );

        let mut received = server_to_client;
        decrypt(
            &mut decryptor(keys.inbound_key(Side::B), &ivs.server_to_client),
            &mut received,
        );
        assert_eq!(received, (0..40).collect::<Vec<u8>>());
    }

    #[test]
    fn a_key_that_isnt_x25519_or_has_small_order_is_refused() {
        let client = oracle_end(Side::B, "Player");
        assert!(client.session_keys(&[1, 2, 3], "server").is_err());
        let zero = [&X25519_X509_HEADER[..], &[0; 32]].concat();
        assert!(client.session_keys(&zero, "server").is_err());
    }
}
