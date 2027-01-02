import java.io.BufferedWriter;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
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
    /** The event an intentionally silent action plays. */
    private static final String SILENT = "intentionally_empty";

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
                String[] paths = new String[events.length];
                for (int i = 0; i < events.length; i++) {
                    paths[i] = path(location.invoke(soundType.getMethod(events[i]).invoke(sound)));
                }
                row = row(soundType.getMethod("getVolume").invoke(sound),
                        soundType.getMethod("getPitch").invoke(sound), paths);
            }
            entries.put(path(getKey.invoke(registry, block)), row);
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
        String[] fields = { "break_sound", "step_sound", "place_sound", "hit_sound", "fall_sound" };
        String[] events = new String[fields.length];
        if (key.isEmpty()) {
            Arrays.fill(events, SILENT);
            return row(1.0f, 1.0f, events);
        }
        Object id = key.get().getClass().getMethod("identifier").invoke(key.get());
        String resource = "data/minecraft/block_sound_set/" + path(id) + ".json";
        String json;
        try (InputStream in = SoundDump.class.getClassLoader().getResourceAsStream(resource)) {
            if (in == null) {
                throw new IllegalStateException("no " + resource);
            }
            json = new String(in.readAllBytes(), StandardCharsets.UTF_8);
        }
        for (int i = 0; i < fields.length; i++) {
            // An event is its id, or inline as `{"sound_id": ...}`.
            Matcher m = Pattern.compile("\"" + fields[i] + "\":\\s*(?:\\{\\s*\"sound_id\":\\s*)?\"(?:minecraft:)?([^\"]+)\"")
                    .matcher(json);
            events[i] = m.find() ? m.group(1) : SILENT;
        }
        return row(number(json, "volume"), number(json, "pitch"), events);
    }

    /** `[volume, pitch, events...]`, the events quoted. */
    private static String row(Object volume, Object pitch, String[] events) {
        StringBuilder sb = new StringBuilder("[").append(volume).append(", ").append(pitch);
        for (String event : events) {
            sb.append(", \"").append(event).append('"');
        }
        return sb.append(']').toString();
    }

    /** An `Identifier`'s path, its id without the namespace. */
    private static String path(Object id) throws Exception {
        return (String) id.getClass().getMethod("getPath").invoke(id);
    }

    /** A top-level number field of a sound set, 1 when absent (its codec's default). */
    private static float number(String json, String field) {
        Matcher m = Pattern.compile("\"" + field + "\":\\s*([0-9.eE+-]+)").matcher(json);
        return m.find() ? Float.parseFloat(m.group(1)) : 1.0f;
    }

    private SoundDump() {}
}
