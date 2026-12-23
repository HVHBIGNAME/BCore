import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

/** Native 26.3 NoiseRouter density-function reference sampled via RandomState. */
public class DensityReference {
    static final String MC = "net.minecraft.";

    static Class<?> type(String name) throws Exception {
        return Class.forName(MC + name);
    }

    static Object field(String type, String name) throws Exception {
        return type(type).getField(name).get(null);
    }

    static boolean matches(Class<?>[] types, Object[] args) {
        if (types.length != args.length) return false;
        for (int i = 0; i < types.length; i++) {
            Class<?> t = types[i];
            if (t == int.class) t = Integer.class;
            if (t == long.class) t = Long.class;
            if (t == double.class) t = Double.class;
            if (t == float.class) t = Float.class;
            if (t == boolean.class) t = Boolean.class;
            if (args[i] != null && !t.isInstance(args[i])) return false;
        }
        return true;
    }

    static Object call(Object target, String name, Object... args) throws Exception {
        Class<?> owner = target instanceof Class<?> c ? c : target.getClass();
        for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
            for (Method m : c.getDeclaredMethods()) {
                if (m.getName().equals(name) && matches(m.getParameterTypes(), args)) {
                    m.setAccessible(true);
                    return m.invoke(target instanceof Class<?> ? null : target, args);
                }
            }
        }
        for (Method m : owner.getMethods()) {
            if (m.getName().equals(name) && matches(m.getParameterTypes(), args)) {
                return m.invoke(target instanceof Class<?> ? null : target, args);
            }
        }
        throw new NoSuchMethodException(owner + "." + name);
    }

    static Object make(String name, Object... args) throws Exception {
        for (Constructor<?> c : type(name).getConstructors()) {
            if (matches(c.getParameterTypes(), args)) return c.newInstance(args);
        }
        throw new NoSuchMethodException(name + " constructor");
    }

    static Object load() throws Exception {
        Object pack = call(type("server.packs.repository.ServerPacksSource"), "createVanillaPackSource");
        Object resources = make("server.packs.resources.MultiPackResourceManager",
                field("server.packs.PackType", "SERVER_DATA"), List.of(call(pack, "fullResources")));
        try {
            Object root = call(type("core.RegistryAccess"), "fromRegistryOfRegistries",
                    field("core.registries.BuiltInRegistries", "REGISTRY"));
            List<?> tags = (List<?>) call(type("tags.TagLoader"), "loadTagsForExistingRegistries",
                    resources, root);
            Object lookups = call(type("tags.TagLoader"), "buildUpdatedLookups", root, tags);
            Object future = call(type("resources.RegistryDataLoader"), "load", resources, lookups,
                    field("resources.RegistryDataLoader", "WORLD_REGISTRIES"),
                    java.util.concurrent.ForkJoinPool.commonPool());
            Object result = ((java.util.concurrent.CompletableFuture<?>) future).join();
            for (Object pending : tags) call(pending, "apply");
            return result;
        } finally {
            call(resources, "close");
        }
    }

    public static void main(String[] args) throws Exception {
        long seed = Long.parseLong(args[0]);
        String profile = args.length > 1 ? args[1] : "overworld";
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        Object loaded = load();
        Object settingsRegistry = call(loaded, "lookupOrThrow", field("core.registries.Registries", "NOISE_SETTINGS"));
        Object settingsHolder = call(settingsRegistry, "getOrThrow",
                call(type("resources.ResourceKey"), "create",
                        field("core.registries.Registries", "NOISE_SETTINGS"),
                        call(type("resources.Identifier"), "withDefaultNamespace", profile)));
        Object settings = call(settingsHolder, "value");
        Object noiseRegistry = call(loaded, "lookupOrThrow", field("core.registries.Registries", "NOISE"));
        Object randomState = call(type("world.level.levelgen.RandomState"), "create",
                noiseRegistry, seed, settings);
        Object router = call(settings, "noiseRouter");
        List<String> fields = List.of(
                "temperature", "vegetation", "continents", "erosion", "depth", "ridges",
                "chunk_surface_level", "final_density");
        int[][] points = {
                {0, 0, 0},
                {16, 64, 16},
                {17, -40, -9},
                {-123, 96, 45},
                {321, 200, -456},
                {-77, 250, 98},
                {1000, -64, -1000},
                {8, 120, -8},
        };
        StringBuilder out = new StringBuilder("DENSITY_REFERENCE={");
        boolean first = true;
        for (String field : fields) {
            String getter = field;
            if (field.equals("chunk_surface_level")) getter = "chunkSurfaceLevel";
            if (field.equals("final_density")) getter = "finalDensity";
            Object function = call(router, getter);
            for (int[] p : points) {
                Object value = call(randomState, "sampleBlockValueUncached",
                        function, p[0], p[1], p[2]);
                if (!first) out.append(',');
                first = false;
                out.append('"').append(profile).append('|').append(field)
                        .append('|').append(p[0]).append(',').append(p[1]).append(',').append(p[2])
                        .append("=").append(Float.toString((Float) value)).append('"');
            }
        }
        out.append('}');
        System.out.println(out);
    }
}
