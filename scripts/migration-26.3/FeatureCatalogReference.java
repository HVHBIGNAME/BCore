import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.jar.*;
import java.util.function.*;
import java.util.stream.*;

/** Lean native 26.3 registry/state/shape catalog probe. */
public class FeatureCatalogReference extends TreeReference {
    static Object gson, registries, biomeRegistry, biomeSource;
    static final Map<Object, Integer> stateIds = new IdentityHashMap<>();
    static final List<Object> statesById = new ArrayList<>();
    static final Map<String, Object> documents = new TreeMap<>();
    static Object air, supportSoil;
    static Method declaredMethod(Class<?> owner, String name) throws Exception {
        for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
            for (Method method : c.getDeclaredMethods()) if (method.getName().equals(name)) return method;
        }
        throw new NoSuchMethodException(owner + "." + name);
    }
    static Object parse(String text) throws Exception {
        return call(Class.forName("com.google.gson.JsonParser"), "parseString", text);
    }
    static Object holder(Object registry, String name) throws Exception {
        return ((Optional<?>) call(registry, "get", call(type("resources.Identifier"), "parse", name)))
            .orElseThrow(() -> new IllegalArgumentException("missing native holder " + name));
    }
    static Object emptyWorld() throws Exception {
        return Proxy.newProxyInstance(FeatureCatalogReference.class.getClassLoader(), new Class<?>[]{type("world.level.WorldGenLevel")}, (p, m, a) -> switch (m.getName()) {
            case "getBlockState" -> air;
            case "getFluidState" -> call(air, "getFluidState");
            case "getMinY" -> -64;
            case "getMaxY" -> 319;
            case "getHeight" -> 384;
            case "getBlockEntity" -> null;
            default -> throw new UnsupportedOperationException(m.toString());
        });
    }
    static Object supportWorld() throws Exception {
        Object empty = emptyWorld();
        return Proxy.newProxyInstance(FeatureCatalogReference.class.getClassLoader(), new Class<?>[]{type("world.level.WorldGenLevel")}, (p, m, a) -> {
            if (m.getName().equals("getBlockState") || m.getName().equals("getFluidState")) {
                Pos pos = new Pos((int) call(a[0], "getX"), (int) call(a[0], "getY"), (int) call(a[0], "getZ"));
                Object state = pos.equals(new Pos(0, 63, 0)) ? supportSoil : air;
                return m.getName().equals("getFluidState") ? call(state, "getFluidState") : state;
            }
            return m.invoke(empty, a);
        });
    }
    static void bootstrap(String jar) throws Exception {
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        registries = NativeWorldgenRegistries.load();
        biomeRegistry = call(registries, "lookupOrThrow", field("core.registries.Registries", "BIOME"));
        Object parameters = make("world.level.biome.MultiNoiseBiomeSourceParameterList",
            field("world.level.biome.MultiNoiseBiomeSourceParameterList$Preset", "OVERWORLD"), biomeRegistry);
        biomeSource = call(type("world.level.biome.MultiNoiseBiomeSource"), "createFromPreset", call(type("core.Holder"), "direct", parameters));
        air = state("AIR"); supportSoil = state("GRASS_BLOCK");
        for (Object state : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            stateIds.put(state, (int) call(type("world.level.block.Block"), "getId", state));
            statesById.add(state);
        }
        try (JarFile input = new JarFile(jar)) {
            for (JarEntry entry : input.stream().filter(e -> e.getName().endsWith(".json")).toList()) {
                String name = entry.getName();
                if (name.startsWith("data/minecraft/worldgen/") || name.startsWith("data/minecraft/tags/block/") || name.startsWith("data/minecraft/tags/fluid/")) {
                    try (var bytes = input.getInputStream(entry)) {
                        documents.put(name.substring("data/minecraft/".length()), parse(new String(bytes.readAllBytes(), StandardCharsets.UTF_8)));
                    }
                }
            }
        }
    }
    static Map<String, Object> catalog() throws Exception {
        Map<String, Object> result = new TreeMap<>();
        for (String directory : List.of("placed_feature", "feature", "biome")) {
            Map<String, Object> entries = new TreeMap<>();
            String prefix = "worldgen/" + directory + "/";
            for (var entry : documents.entrySet()) if (entry.getKey().startsWith(prefix)) {
                Object value = entry.getValue();
                if (directory.equals("biome")) value = Map.of("features", call(call(value, "getAsJsonObject"), "get", "features"));
                entries.put("minecraft:" + entry.getKey().substring(prefix.length(), entry.getKey().length() - 5), value);
            }
            result.put(directory, entries);
        }
        List<String> overworldBiomes = new ArrayList<>();
        for (Object biome : (Set<?>) call(biomeSource, "possibleBiomes")) overworldBiomes.add(call(call(biome, "key"), "identifier").toString());
        Collections.sort(overworldBiomes);
        result.put("overworld_biomes", overworldBiomes);
        for (String directory : List.of("block", "fluid")) {
            Map<String, Object> entries = new TreeMap<>();
            String prefix = "tags/" + directory + "/";
            for (var entry : documents.entrySet()) if (entry.getKey().startsWith(prefix))
                entries.put("minecraft:" + entry.getKey().substring(prefix.length(), entry.getKey().length() - 5), entry.getValue());
            result.put(directory + "_tags", entries);
        }
        Map<String, Object> blocks = new TreeMap<>();
        Object registry = field("core.registries.BuiltInRegistries", "BLOCK");
        Object supportWorld = supportWorld(), supportPos = make("core.BlockPos", 0, 63, 0);
        for (Object block : (Iterable<?>) registry) {
            String name = call(registry, "getKey", block).toString();
            Object definition = call(block, "getStateDefinition");
            List<?> states = (List<?>) call(definition, "getPossibleStates");
            int first = stateIds.get(states.getFirst());
            List<Object> properties = new ArrayList<>();
            List<?> props = new ArrayList<>((Collection<?>) call(definition, "getProperties"));
            for (Object property : props) {
                List<String> values = new ArrayList<>();
                for (Object value : (Collection<?>) call(property, "getPossibleValues")) values.add((String) call(property, "getName", value));
                properties.add(List.of(call(property, "getName"), values));
            }
            for (int i = 0; i < states.size(); i++) {
                if (stateIds.get(states.get(i)) != first + i) throw new IllegalStateException("non-contiguous " + name);
                int index = 0;
                for (Object property : props) {
                    List<?> values = new ArrayList<>((Collection<?>) call(property, "getPossibleValues"));
                    index = index * values.size() + values.indexOf(call(states.get(i), "getValue", property));
                }
                if (index != i) throw new IllegalStateException("state order " + name);
            }
            Method survival = declaredMethod(block.getClass(), "canSurvive");
            Map<String, Object> blockData = new TreeMap<>();
            blockData.putAll(Map.of("first", first, "count", states.size(), "default", stateIds.get(call(block, "defaultBlockState")),
                "properties", properties, "survival", survival.getDeclaringClass().getSimpleName(), "class", block.getClass().getSimpleName(),
                "double_plant", type("world.level.block.DoublePlantBlock").isInstance(block)));
            if (type("world.level.block.VegetationBlock").isInstance(block)) {
                Method mayPlaceOn = declaredMethod(block.getClass(), "mayPlaceOn");
                mayPlaceOn.setAccessible(true);
                List<int[]> support = new ArrayList<>();
                int[] range = null;
                for (Object soil : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
                    int id = stateIds.get(soil);
                    supportSoil = soil;
                    if ((boolean) mayPlaceOn.invoke(block, soil, supportWorld, supportPos)) {
                        if (range != null && range[1] == id) range[1]++;
                        else { range = new int[]{id, id + 1}; support.add(range); }
                    }
                }
                blockData.put("support", support);
            }
            blocks.put(name, blockData);
        }
        result.put("blocks", blocks);
        Object world = emptyWorld(), origin = make("core.BlockPos", 0, 64, 0);
        Object fluids = field("core.registries.BuiltInRegistries", "FLUID");
        Map<String, Integer> fluidIds = new TreeMap<>();
        Map<String, Object> fluidDefaults = new TreeMap<>();
        List<Object> fluidStates = new ArrayList<>();
        Object jsonOps = Class.forName("com.mojang.serialization.JsonOps").getField("INSTANCE").get(null);
        Object fluidCodec = field("world.level.material.FluidState", "CODEC");
        for (Object fluid : (Iterable<?>) fluids) {
            String name = call(fluids, "getKey", fluid).toString();
            int id = (int) call(fluids, "getId", fluid);
            fluidIds.put(name, id);
            fluidDefaults.put(name, call(call(fluidCodec, "encodeStart", jsonOps, call(fluid, "defaultFluidState")), "getOrThrow"));
            for (Object state : (Iterable<?>) call(call(fluid, "getStateDefinition"), "getPossibleStates")) {
                Object encoded = call(call(fluidCodec, "encodeStart", jsonOps, state), "getOrThrow");
                fluidStates.add(Map.of("state", encoded, "fluid", id, "block", stateIds.get(call(state, "createLegacyBlock"))));
            }
        }
        result.put("fluids", fluidIds);
        result.put("fluid_defaults", fluidDefaults);
        result.put("fluid_states", fluidStates);
        List<int[]> ranges = new ArrayList<>();
        List<int[]> shapeRanges = new ArrayList<>();
        int[] previous = null, previousShape = null;
        Object[] directions = (Object[]) type("core.Direction").getEnumConstants();
        Object fire = field("world.level.block.Blocks", "FIRE");
        Method canBurn = declaredMethod(fire.getClass(), "canBurn"); canBurn.setAccessible(true);
        for (Object state : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            int flags = 0;
            for (String method : List.of("isAir", "isSolid", "canBeReplaced", "liquid", "isSolid")) {
                flags = (flags << 1) | ((boolean) call(state, method) ? 1 : 0);
            }
            int faces = 0;
            for (int i = 0; i < directions.length; i++) if ((boolean) call(state, "isFaceSturdy", world, origin, directions[i])) faces |= 1 << i;
            Object fluid = call(state, "getFluidState");
            int id = stateIds.get(state);
            supportSoil = state;
            int attach = 0, center = 0;
            for (int i = 0; i < directions.length; i++) {
                if ((boolean) call(type("world.level.block.MultifaceBlock"), "canAttachTo", world, directions[i], origin, state)) attach |= 1 << i;
                if ((boolean) call(type("world.level.block.Block"), "canSupportCenter", supportWorld, supportPos, directions[i])) center |= 1 << i;
            }
            int[] shapeRow = {id, id + 1, attach, center, (boolean) canBurn.invoke(fire, state) ? 1 : 0};
            if (previousShape != null && Arrays.equals(Arrays.copyOfRange(previousShape, 2, 5), Arrays.copyOfRange(shapeRow, 2, 5))) previousShape[1]++;
            else { shapeRanges.add(shapeRow); previousShape = shapeRow; }
            int[] row = {id, id + 1, flags, (int) call(fluids, "getId", call(fluid, "getType")), (int) call(fluid, "getAmount"), faces};
            if (previous != null && Arrays.equals(Arrays.copyOfRange(previous, 2, 6), Arrays.copyOfRange(row, 2, 6))) previous[1]++;
            else { ranges.add(row); previous = row; }
        }
        result.put("state_count", stateIds.size());
        result.put("state_ranges", ranges);
        result.put("shape_ranges", shapeRanges);
        Map<String, Integer> biomeIds = new TreeMap<>();
        Object idMap = call(biomeRegistry, "asHolderIdMap");
        try (Stream<?> elements = (Stream<?>) call(biomeRegistry, "listElements")) {
            for (Object holder : elements.toList()) biomeIds.put(call(call(holder, "key"), "identifier").toString(), (int) call(idMap, "getId", holder));
        }
        result.put("biome_ids", biomeIds);
        return result;
    }
    public static void main(String[] args) throws Exception {
        bootstrap(args[0]);
        Map<String, Object> result = catalog();
        result.put("minecraft", "26.3");
        result.put("protocol", 777);
        result.put("jar_sha256", "a362163eec5d1612d520772bc16e5b39c09e3b234fdc045f56bf544284ee8ae6");
        System.out.println("FEATURE_CATALOG_REFERENCE=" + call(gson, "toJson", result));
    }
}
