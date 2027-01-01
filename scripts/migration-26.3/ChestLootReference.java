import java.util.*;
import java.util.concurrent.*;
import java.util.stream.Stream;

/** Reload vanilla chest tables, then run seeded fills with and without a player. */
public final class ChestLootReference {
    private static final String LOOT = "world.level.storage.loot.";
    private static final String BUILTINS = "core.registries.BuiltInRegistries";
    private static Object server, holder, ops, biome;
    private static final Map<String, Object> samples = new TreeMap<>();
    private static final Map<String, Object> sampleStacks = new TreeMap<>();

    public static final class LevelInputs {
        public static Object getServer() { return server; }
        public static boolean isLoaded(Object pos) { return true; }
        public static Object getBiome(Object pos) { return biome; }
    }

    public static final class ServerInputs {
        public static Object reloadableRegistries() { return holder; }
        public static Object registryAccess() { return SurvivalReference.registries; }
    }

    private static Object call(Object obj, String name, Object... args) throws Exception {
        return NativeAccess.call(obj, name, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static Object encode(String type, String fieldName, Object value) throws Exception {
        return call(call(field(type, fieldName), "encodeStart", ops, value), "getOrThrow");
    }

    private static Object registry(String name) throws Exception {
        return call(call(holder, "lookup"), "lookupOrThrow", field("core.registries.Registries", name));
    }

    private static String key(Object entry) throws Exception {
        return call(call(entry,"key"),"identifier").toString();
    }

    private static List<?> list(Object stream) {
        try (Stream<?> rows = (Stream<?>) stream) { return rows.toList(); }
    }

    private static void load(boolean modern) throws Exception {
        SurvivalReference.bootstrap(null, LevelInputs.class);
        server = SurvivalReference.fixture("server.dedicated.DedicatedServer", List.of(), ServerInputs.class);
        Object pack = call(NativeAccess.type("server.packs.repository.ServerPacksSource"), "createVanillaPackSource");
        Object resources = NativeAccess.make("server.packs.resources.MultiPackResourceManager",
            field("server.packs.PackType", "SERVER_DATA"), List.of(modern ? call(pack, "fullResources") : pack));
        try {
            Object layers = call(NativeAccess.type("server.RegistryLayer"), "createRegistryAccess");
            Object root = call(layers,"compositeAccess");
            List<?> entries = list(call(SurvivalReference.registries,"registries"));
            List<Object> world = new ArrayList<>();
            for (Object entry : entries) {
                if (((Optional<?>)call(root,"lookup",call(entry,"key"))).isEmpty()) world.add(entry);
            }
            Object loaded = call(NativeAccess.make("core.RegistryAccess$ImmutableRegistryAccess", world.stream()), "freeze");
            layers = call(layers,"replaceFrom", field("server.RegistryLayer",modern ? "WORLD" : "WORLDGEN"),List.of(loaded));
            Object future = call(NativeAccess.type("server.ReloadableServerRegistries"), "reload", layers,
                List.of(), resources, ForkJoinPool.commonPool());
            Object lookup = call(((CompletableFuture<?>)future).join(), "lookupWithUpdatedTags");
            holder = NativeAccess.make("server.ReloadableServerRegistries$Holder", lookup);
            ops = call(lookup, "createSerializationContext", Class.forName("com.mojang.serialization.JsonOps").getField("INSTANCE").get(null));
        } finally { call(resources,"close"); }
    }

    private static Object params(boolean present, long seed) throws Exception {
        Object builder = NativeAccess.make(LOOT+"LootParams$Builder", SurvivalReference.level);
        String keys = LOOT+"parameters.LootContextParams";
        Object origin = seed == 826240632038851698L ? NativeAccess.make("world.phys.Vec3", 34.5, -49.5, -17.5)
            : NativeAccess.make("world.phys.Vec3", 9.5, -46.5, seed == -5176942597052474429L ? 18.5 : 10.5);
        call(builder, "withParameter", field(keys, "ORIGIN"), origin);
        if (present) call(builder, "withParameter", field(keys,"THIS_ENTITY"), SurvivalReference.player);
        call(builder, "withLuck", 0.0f);
        return call(builder, "create", field(LOOT+"parameters.LootContextParamSets","CHEST"));
    }

    private static Map<String,Object> fill(Object table, long seed, Object params) throws Exception {
        Object container = NativeAccess.make("world.SimpleContainer",27);
        call(table, "fill", container, params, seed);
        Map<String,Object> result = new TreeMap<>();
        for (int i=0; i<27; i++) {
            Object stack = call(container,"getItem",i);
            if ((boolean)call(stack,"isEmpty")) continue;
            Object encoded = encode("world.item.ItemStack","CODEC",stack);
            result.put(Integer.toString(i),encoded);
            if ((boolean)call(encoded,"has","components")) sample(stack, encoded);
        }
        return result;
    }

    // Keep wire samples independent of hash iteration order in multi-entry maps.
    private static void sample(Object stack, Object encoded) throws Exception {
        Object patch = call(encoded, "getAsJsonObject", "components");
        if ((int)call(patch, "size") != 1) return;
        String key = (String)((Set<?>)call(patch, "keySet")).iterator().next();
        if (samples.containsKey(key)) return;
        if (key.endsWith("enchantments") && (int)call(call(patch,"getAsJsonObject",key),"size") != 1) return;
        SurvivalReference.packet(key,"ClientboundSetPlayerInventoryPacket",8,stack);
        samples.put(key, encoded);
        sampleStacks.put(key, call(stack, "copy"));
    }

    static Map<String,Object> creativeSamples(boolean modern) throws Exception {
        capture(modern);
        SurvivalReference.packets.clear();
        for (var entry : sampleStacks.entrySet()) {
            SurvivalReference.packet(entry.getKey(), "ServerboundSetCreativeModeSlotPacket", 36, entry.getValue());
        }
        return Map.of("samples", samples, "packets", SurvivalReference.packets);
    }

    private static void observe(Object table, String name, Map<String,Object> observations) throws Exception {
        List<Long> seeds = new ArrayList<>(List.of(42L, -131L, 846692123413862008L));
        if (name.equals("ancient_city")) seeds.addAll(List.of(-7254086727650229488L, -5176942597052474429L, 826240632038851698L));
        if (name.equals("trial_chambers/reward_ominous_common")) seeds.add(3L);
        for (long seed : seeds) {
            Map<String,Object> result = fill(table,seed,params(true,seed));
            if (!result.equals(fill(table,seed,params(false,seed)))) throw new AssertionError("player changes " + name);
            observations.put(Long.toString(seed), result);
        }
    }

    private static Map<String,Object> tags(Object registry) throws Exception {
        Map<String,Object> tags = new TreeMap<>();
        for (Object tag : list(call(registry,"listTags"))) {
            List<String> members = new ArrayList<>();
            for (Object ref : (Iterable<?>)tag) members.add(key(ref));
            tags.put(call(call(tag,"key"),"location").toString(),members);
        }
        return tags;
    }

    private static Map<String,Object> metadata() throws Exception {
        Map<String,Object> data = new TreeMap<>();
        Object items = field(BUILTINS, "ITEM");
        Map<String,Object> defaults = new TreeMap<>();
        for (Object item : (Iterable<?>)items) {
            defaults.put(call(items,"getKey",item).toString(), encode("core.component.DataComponentMap","CODEC",call(item,"components")));
        }
        data.put("items",defaults);
        data.put("item_tags",tags(items));
        for (String name : List.of("ENCHANTMENT","INSTRUMENT")) {
            Object registry = registry(name);
            List<Object> values = new ArrayList<>();
            String type = name.equals("ENCHANTMENT") ? "world.item.enchantment.Enchantment" : "world.item.Instrument";
            for (Object ref : list(call(registry,"listElements"))) {
                values.add(List.of(key(ref),encode(type,"DIRECT_CODEC",call(ref,"value"))));
            }
            data.put(name,values);
            data.put(name+"_tags",tags(registry));
        }
        return data;
    }

    static Map<String,Object> capture(boolean modern) throws Exception {
        load(modern);
        Map<String,Object> tables = new TreeMap<>(), fills = new TreeMap<>(), locations = new TreeMap<>();
        Set<String> skip = Set.of("abandoned_camp_common_chest", "abandoned_camp_secret_chest", "shipwreck_map",
            "underwater_ruin_big", "underwater_ruin_small");
        Map<String,Object> chests = new TreeMap<>();
        for (Object ref : list(call(registry("LOOT_TABLE"),"listElements"))) {
            if (key(ref).startsWith("minecraft:chests/")) chests.put(key(ref),call(ref,"value"));
        }
        for (var entry : chests.entrySet()) {
            String key = entry.getKey();
            Object table = entry.getValue();
            tables.put(key,encode(LOOT+"LootTable","DIRECT_CODEC",table));
            String name = key.substring("minecraft:chests/".length());
            if (skip.contains(name)) continue;
            if (name.equals("abandoned_mineshaft")) {
                for (String id : List.of("plains", "sulfur_caves")) {
                    Object location = call(NativeAccess.type("resources.Identifier"),"withDefaultNamespace",id);
                    biome = ((Optional<?>)call(registry("BIOME"),"get",location)).orElseThrow();
                    Map<String,Object> rows = new TreeMap<>();
                    observe(table,name,rows);
                    locations.put(location.toString(),rows);
                }
                continue;
            }
            Map<String,Object> observations = new TreeMap<>();
            observe(table,name,observations);
            fills.put(key,observations);
        }
        Map<String,Object> data = metadata();
        data.put("tables",tables);
        data.put("fills",fills);
        data.put("mineshaft",locations);
        data.put("samples",samples);
        data.put("packets",new TreeMap<>(SurvivalReference.packets));
        return data;
    }

    public static void main(String[] args) throws Exception {
        Map<String,Object> data = capture(args[0].equals("26.3"));
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL="+call(gson,"toJson",data));
    }
}
