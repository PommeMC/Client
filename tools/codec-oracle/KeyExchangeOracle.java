import com.google.gson.GsonBuilder;
import com.google.gson.JsonObject;
import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.ByteBufUtil;
import io.netty.buffer.Unpooled;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.Key;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.SecureRandom;
import java.security.interfaces.XECPrivateKey;
import java.security.spec.NamedParameterSpec;
import java.util.Arrays;
import java.util.UUID;
import javax.crypto.Cipher;
import javax.crypto.spec.IvParameterSpec;
import net.minecraft.SharedConstants;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.login.ClientboundApplyOptionsPacket;
import net.minecraft.network.protocol.login.ClientboundKeyPacket;
import net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket;
import net.minecraft.network.protocol.login.ClientboundSetupCompressionPacket;
import net.minecraft.network.protocol.login.ServerboundKeyPacket;
import net.minecraft.network.protocol.login.ServerboundOptionsAppliedPacket;
import net.minecraft.util.crypto.PublicPeerInfo;
import net.minecraft.util.crypto.SessionCommonInfo;
import net.minecraft.util.crypto.SessionKeyExchange;
import net.minecraft.util.crypto.SessionKeys;
import net.minecraft.util.crypto.StreamCryptoUtils;

/// The login key exchange 26.4 introduced, run by the game's own classes on
/// fixed key pairs: its packets, the keys and digests both ends derive, and the
/// first bytes of each direction's stream. Written to
/// `pomme-protocol/src/data/codec-fixtures-26.4.json` by `just key-exchange-fixtures`.
public class KeyExchangeOracle {
    private static final JsonObject CASES = new JsonObject();

    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            System.err.println("usage: KeyExchangeOracle <out.json>");
            System.exit(2);
        }
        SharedConstants.tryDetectVersion();
        int protocol = SharedConstants.getProtocolVersion();
        long salt = 0xfedcba9876543210L;

        KeyPair clientPair = keyPair((byte) 0x11);
        KeyPair serverPair = keyPair((byte) 0x77);
        SessionCommonInfo info = new SessionCommonInfo(protocol, salt, true);
        SessionKeyExchange client = new SessionKeyExchange(info, SessionKeyExchange.DEFAULT_CLIENT_SIDE, "Player", clientPair);
        SessionKeyExchange server = new SessionKeyExchange(info, SessionKeyExchange.DEFAULT_SERVER_SIDE, "server", serverPair);
        SessionKeys clientKeys = client.createSessionKeys(new PublicPeerInfo(serverPair.getPublic(), "server"));
        SessionKeys serverKeys = server.createSessionKeys(new PublicPeerInfo(clientPair.getPublic(), "Player"));

        byte[] signature = clientKeys.computeIntegrityDigest();
        if (!Arrays.equals(signature, serverKeys.computeIntegrityDigest())) {
            throw new IllegalStateException("the two ends disagree");
        }
        StreamCryptoUtils.IVPair ivs = new StreamCryptoUtils.IVGenerator(signature).generatePair();

        put("key_exchange/client_scalar", ((XECPrivateKey) clientPair.getPrivate()).getScalar().orElseThrow());
        put("key_exchange/server_scalar", ((XECPrivateKey) serverPair.getPrivate()).getScalar().orElseThrow());
        put("key_exchange/integrity_digest", signature);
        put("key_exchange/authentication_digest",
                clientKeys.computeKeysAuthenticationDigest().getBytes(StandardCharsets.UTF_8));
        put("key_exchange/server_to_client", stream(
                serverKeys.outboundStreamKey(SessionKeyExchange.DEFAULT_SERVER_SIDE), ivs.serverToClient()));
        put("key_exchange/client_to_server", stream(
                clientKeys.outboundStreamKey(SessionKeyExchange.DEFAULT_CLIENT_SIDE), ivs.clientToServer()));

        UUID uuid = new UUID(0x0123456789abcdefL, 0xfedcba9876543210L);
        encode("login/clientbound/key", ClientboundKeyPacket.STREAM_CODEC,
                new ClientboundKeyPacket(salt, "server", serverPair.getPublic(), true));
        encode("login/clientbound/setup_compression", ClientboundSetupCompressionPacket.STREAM_CODEC,
                new ClientboundSetupCompressionPacket(256));
        encode("login/clientbound/apply_options", ClientboundApplyOptionsPacket.STREAM_CODEC,
                new ClientboundApplyOptionsPacket((byte) 1));
        encode("login/clientbound/login_finished", ClientboundLoginFinishedPacket.STREAM_CODEC,
                new ClientboundLoginFinishedPacket(new GameProfile(uuid, "Player"), uuid, (byte) 2));
        encode("login/serverbound/key", ServerboundKeyPacket.STREAM_CODEC,
                new ServerboundKeyPacket(clientPair.getPublic(), signature));
        encode("login/serverbound/options_applied", ServerboundOptionsAppliedPacket.STREAM_CODEC,
                ServerboundOptionsAppliedPacket.INSTANCE);

        JsonObject out = new JsonObject();
        out.addProperty("version", SharedConstants.getCurrentVersion().name());
        out.addProperty("protocol", protocol);
        out.add("cases", CASES);
        Files.writeString(Path.of(args[0]), new GsonBuilder().setPrettyPrinting().create().toJson(out) + "\n");
    }

    /// An X25519 pair whose private scalar is `fill` repeated.
    private static KeyPair keyPair(byte fill) throws Exception {
        SecureRandom fixed = new SecureRandom() {
            @Override
            public void nextBytes(byte[] bytes) {
                Arrays.fill(bytes, fill);
            }
        };
        KeyPairGenerator generator = KeyPairGenerator.getInstance("XDH");
        generator.initialize(NamedParameterSpec.X25519, fixed);
        return generator.generateKeyPair();
    }

    /// Bytes 0 to 39 through a fresh `StreamCryptoUtils` encryptor.
    private static byte[] stream(Key key, IvParameterSpec iv) throws Exception {
        byte[] plain = new byte[40];
        for (int i = 0; i < plain.length; i++) {
            plain[i] = (byte) i;
        }
        return StreamCryptoUtils.getCipher(Cipher.ENCRYPT_MODE, key, iv).update(plain);
    }

    private static <T> void encode(String name, StreamCodec<? super ByteBuf, T> codec, T value) {
        ByteBuf buf = Unpooled.buffer();
        codec.encode(buf, value);
        CASES.addProperty(name, ByteBufUtil.hexDump(buf));
    }

    private static void put(String name, byte[] bytes) {
        CASES.addProperty(name, ByteBufUtil.hexDump(bytes));
    }
}
