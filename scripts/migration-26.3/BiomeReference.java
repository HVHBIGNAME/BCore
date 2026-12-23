/** Native 26.3 multi-noise biome reference at quart coordinates. */
public class BiomeReference extends DensityReference {
    public static void main(String[] args) throws Exception {
        long seed = Long.parseLong(args[0]);
        String profile = args.length > 1 ? args[1] : "overworld";
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        Object loaded = load();
        Object settingsRegistry = call(loaded, "lookupOrThrow",
                field("core.registries.Registries", "NOISE_SETTINGS"));
        Object settingsHolder = call(settingsRegistry, "getOrThrow",
                call(type("resources.ResourceKey"), "create",
                        field("core.registries.Registries", "NOISE_SETTINGS"),
                        call(type("resources.Identifier"), "withDefaultNamespace", profile)));
        Object settings = call(settingsHolder, "value");
        Object noiseRegistry = call(loaded, "lookupOrThrow",
                field("core.registries.Registries", "NOISE"));
        Object randomState = call(type("world.level.levelgen.RandomState"), "create",
                noiseRegistry, seed, settings);
        Object presetRegistry = call(loaded, "lookupOrThrow",
                field("core.registries.Registries", "MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST"));
        Object presetHolder = call(presetRegistry, "getOrThrow",
                call(type("resources.ResourceKey"), "create",
                        field("core.registries.Registries",
                                "MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST"),
                        call(type("resources.Identifier"), "withDefaultNamespace", profile)));
        Object source = call(type("world.level.biome.MultiNoiseBiomeSource"),
                "createFromPreset", presetHolder);
        Object samplerContext = field("world.level.levelgen.densityfunction.SamplerContext",
                "EMPTY_UNCACHED");
        Object climate = call(randomState, "createClimateSampler", samplerContext);
        Object biomeRegistry = call(loaded, "lookupOrThrow",
                field("core.registries.Registries", "BIOME"));
        int[][] points = {
                {0, 16, 0},
                {1, 8, 1},
                {4, 16, 4},
                {16, 4, 16},
                {64, 8, 64},
                {-32, 20, -32},
                {128, 12, 256},
                {-256, 6, 128},
                {1000, 16, -1000},
                {32, 8, -64},
                {10, 8, -20},
                {-100, 10, -100},
                {200, 14, 50},
                {50, 24, -200},
                {-500, 16, 500},
                {300, 4, 300},
                {-75, 12, 88},
                {512, 18, -512},
                {77, 20, 77},
                {-17, 30, 43},
        };
        StringBuilder out = new StringBuilder("BIOME_REFERENCE={");
        boolean first = true;
        for (int[] p : points) {
            Object target = call(climate, "sample", p[0], p[1], p[2]);
            Object holder = call(source, "getNoiseBiome", target);
            Object biome = call(holder, "value");
            Object key = call(biomeRegistry, "getKey", biome);
            if (!first) out.append(',');
            first = false;
            out.append('"').append(p[0]).append(',').append(p[1]).append(',').append(p[2])
                    .append('=').append(key.toString()).append('"');
        }
        out.append('}');
        System.out.println(out);
    }
}
