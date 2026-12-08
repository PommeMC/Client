import java.io.BufferedWriter;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import java.util.Optional;
import java.util.TreeMap;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Dumps every block's SoundType by running vanilla's own code: each block's
 * default state's getSoundType(), as [volume, pitch, break, step, place, hit,
 * fall] with the events as ids without the namespace. Reflection only, so one
 * binary covers SoundEvent.getLocation() (pre-1.21.2) and location() (later).
 * From 26.4 a block names a `block_sound_set` registry entry instead
 * (getSounds()), read from the jar's built-in data pack.
 *
 * Usage: java -cp <server-classes-jar>;<bundled-libs...>;. SoundDump <out.json>
 */
public final class SoundDump {
    public static void main(String[] args) throws Exception {
        if (args.length != 1) {
            System.err.println("usage: SoundDump <out.json>");
            System.exit(2);
        }
        Class.forName("net.minecraft.SharedConstants").getMethod("tryDetectVersion").invoke(null);
        Class.forName("net.minecraft.server.Bootstrap").getMethod("bootStrap").invoke(null);

        Object registry = Class.forName("net.minecraft.core.registries.BuiltInRegistries")
                .getField("BLOCK").get(null);
        Method getKey = null;
        for (Method method : registry.getClass().getMethods()) {
            if (method.getName().equals("getKey") && method.getParameterCount() == 1) {
                getKey = method;
                break;
            }
        }
        if (getKey == null) {
            throw new IllegalStateException("no BLOCK.getKey");
        }
        Class<?> soundType;
        try {
            soundType = Class.forName("net.minecraft.world.level.block.SoundType");
        } catch (ClassNotFoundException e) {
            soundType = null;
        }
        Class<?> soundEvent = Class.forName("net.minecraft.sounds.SoundEvent");
        Method location;
        try {
            location = soundEvent.getMethod("location");
        } catch (NoSuchMethodException e) {
            location = soundEvent.getMethod("getLocation");
        }
        String[] events = { "getBreakSound", "getStepSound", "getPlaceSound", "getHitSound", "getFallSound" };

        Map<String, String> entries = new TreeMap<>();
        for (Object block : (Iterable<?>) registry) {
            Object state = block.getClass().getMethod("defaultBlockState").invoke(block);
            String row;
            if (soundType == null) {
                row = soundSetRow((Optional<?>) state.getClass().getMethod("getSounds").invoke(state));
            } else {
                Object sound = state.getClass().getMethod("getSoundType").invoke(state);
                StringBuilder sb = new StringBuilder("[");
                sb.append(soundType.getMethod("getVolume").invoke(sound)).append(", ");
                sb.append(soundType.getMethod("getPitch").invoke(sound));
                for (String event : events) {
                    Object id = location.invoke(soundType.getMethod(event).invoke(sound));
                    String path = (String) id.getClass().getMethod("getPath").invoke(id);
                    sb.append(", \"").append(path).append('"');
                }
                row = sb.append(']').toString();
            }
            Object key = getKey.invoke(registry, block);
            entries.put((String) key.getClass().getMethod("getPath").invoke(key), row);
        }
        try (BufferedWriter w = Files.newBufferedWriter(Path.of(args[0]))) {
            w.write("{\n");
            int i = 0;
            for (Map.Entry<String, String> e : entries.entrySet()) {
                w.write("  \"" + e.getKey() + "\": " + e.getValue()
                        + (++i < entries.size() ? ",\n" : "\n"));
            }
            w.write("}\n");
        }
        System.out.println("wrote " + entries.size() + " block sound types to " + args[0]);
    }

    /** The row for a `block_sound_set` key; a block without one is silent. */
    private static String soundSetRow(Optional<?> key) throws Exception {
        if (key.isEmpty()) {
            return "[1.0, 1.0, \"intentionally_empty\", \"intentionally_empty\", "
                    + "\"intentionally_empty\", \"intentionally_empty\", \"intentionally_empty\"]";
        }
        Object id = key.get().getClass().getMethod("identifier").invoke(key.get());
        String path = (String) id.getClass().getMethod("getPath").invoke(id);
        String resource = "data/minecraft/block_sound_set/" + path + ".json";
        String json;
        try (InputStream in = SoundDump.class.getClassLoader().getResourceAsStream(resource)) {
            if (in == null) {
                throw new IllegalStateException("no " + resource);
            }
            json = new String(in.readAllBytes(), StandardCharsets.UTF_8);
        }
        StringBuilder sb = new StringBuilder("[");
        sb.append(number(json, "volume")).append(", ").append(number(json, "pitch"));
        for (String field : new String[] { "break_sound", "step_sound", "place_sound", "hit_sound", "fall_sound" }) {
            // An event is its id, or inline as `{"sound_id": ...}`.
            Matcher m = Pattern.compile("\"" + field + "\":\\s*(?:\\{\\s*\"sound_id\":\\s*)?\"(?:minecraft:)?([^\"]+)\"")
                    .matcher(json);
            sb.append(", \"").append(m.find() ? m.group(1) : "intentionally_empty").append('"');
        }
        return sb.append(']').toString();
    }

    /** A top-level number field of a sound set, 1 when absent (its codec's default). */
    private static float number(String json, String field) {
        Matcher m = Pattern.compile("\"" + field + "\":\\s*([0-9.eE+-]+)").matcher(json);
        return m.find() ? Float.parseFloat(m.group(1)) : 1.0f;
    }

    private SoundDump() {}
}
