import java.io.*;
import java.util.*;

/** Exercise the native player save codecs with a fresh inventory on reload. */
public final class PlayerDataReference {
    private static final String STORAGE = "world.level.storage.";
    private static final String EFFECT = "world.effect.MobEffectInstance";
    private static final String EQUIPMENT = "world.entity.EntityEquipment";
    private static final String INVENTORY = "world.entity.player.Inventory";
    private static final String ABILITIES = "world.entity.player.Abilities";
    private static final String TYPE = "world.level.GameType";
    private static Object registries, problems, player;

    private static Object call(Object obj, String name, Object... args) throws Exception {
        return NativeAccess.call(obj, name, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static Object codec(String type) throws Exception {
        return field(type, "CODEC");
    }

    private static Object makeInventory(Object equipment) throws Exception {
        Object inventory = NativeAccess.make(INVENTORY, player, equipment);
        TreeEffectReference.setField(player, "world.entity.player.Player", "inventory", inventory);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "equipment", equipment);
        return inventory;
    }

    private static Object save(Object inventory, Object equipment, Object food, Object effect) throws Exception {
        Object output = call(NativeAccess.type(STORAGE + "TagValueOutput"), "createWithContext", problems, registries);
        call(inventory, "save", call(output, "list", "Inventory", codec("world.ItemStackWithSlot")));
        call(output, "putInt", "SelectedItemSlot", call(inventory, "getSelectedSlot"));
        call(output, "store", "equipment", codec(EQUIPMENT), equipment);
        call(food, "addAdditionalSaveData", output);
        call(call(output, "list", "active_effects", codec(EFFECT)), "add", effect);
        return call(output, "buildResult");
    }

    private static Object compressedRoundTrip(Object root) throws Exception {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        Class<?> io = NativeAccess.type("nbt.NbtIo");
        call(io, "writeCompressed", root, bytes);
        Object quota = call(NativeAccess.type("nbt.NbtAccounter"), "create", 2_097_152L);
        Object read = call(io, "readCompressed", new ByteArrayInputStream(bytes.toByteArray()), quota);
        if (!root.equals(read)) throw new IllegalStateException("gzip round trip changed tag");
        return read;
    }

    private static String namedRoot(Object tag) throws Exception {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        call(NativeAccess.type("nbt.NbtIo"), "write", tag, new DataOutputStream(bytes));
        return HexFormat.of().formatHex(bytes.toByteArray());
    }

    private static Object read(Object in, String key, String type) throws Exception {
        return ((Optional<?>)call(in, "read", key, codec(type))).orElseThrow();
    }

    private static String snapshot(int selected, boolean full, boolean hidden) throws Exception {
        Object equipment = NativeAccess.make(EQUIPMENT);
        Object inventory = makeInventory(equipment);
        call(inventory, "setSelectedSlot", selected);
        if (full) {
            for (int slot = 0; slot < 36; slot++) {
                Object stack = NativeAccess.make("world.item.ItemStack", field("world.item.Items", "STONE"), slot + 1);
                call(inventory, "setItem", slot, stack);
            }
            Object pick = NativeAccess.make("world.item.ItemStack", field("world.item.Items", "IRON_PICKAXE"), 1);
            call(pick, "setDamageValue", 41);
            call(inventory, "setItem", 8, pick);
            Object eggs = NativeAccess.make("world.item.ItemStack", field("world.item.Items", "EGG"), 13);
            call(inventory, "setItem", 40, eggs);
        }
        Object food = NativeAccess.make("world.food.FoodData");
        call(food, "setFoodLevel", 14);
        call(food, "setSaturation", 3.25f);
        call(food, "addExhaustion", 1.75f);
        TreeEffectReference.setField(food, "world.food.FoodData", "tickTimer", 37);
        Object resistance = field("world.effect.MobEffects", "RESISTANCE");
        Object effect = NativeAccess.make(EFFECT, resistance, -1, 0, false, true, true);
        if (hidden) effect = NativeAccess.make(EFFECT, resistance, 321, 255, false, false, false, effect);
        Object tag = compressedRoundTrip(save(inventory, equipment, food, effect));
        Object in = call(NativeAccess.type(STORAGE + "TagValueInput"), "create", problems, registries, tag);
        Object loaded = read(in, "equipment", EQUIPMENT);
        Object slots = makeInventory(loaded);
        call(slots, "load", call(in, "listOrEmpty", "Inventory", codec("world.ItemStackWithSlot")));
        call(slots, "setSelectedSlot", call(in, "getIntOr", "SelectedItemSlot", -1));
        Object hunger = NativeAccess.make("world.food.FoodData");
        call(hunger, "readAdditionalSaveData", in);
        Iterable<?> effects = (Iterable<?>)call(in, "listOrEmpty", "active_effects", codec(EFFECT));
        if (!tag.equals(save(slots, loaded, hunger, effects.iterator().next()))) {
            throw new IllegalStateException("player codec reload differs");
        }
        return namedRoot(tag);
    }

    private static String abilities(String name) throws Exception {
        Object mode = field(TYPE, name);
        Object abilities = NativeAccess.make(ABILITIES);
        call(mode, "updatePlayerAbilities", abilities);
        Object output = call(NativeAccess.type(STORAGE + "TagValueOutput"), "createWithContext", problems, registries);
        call(output, "store", "playerGameType", field(TYPE, "LEGACY_ID_CODEC"), mode);
        call(output, "store", "abilities", codec(ABILITIES + "$Packed"), call(abilities, "pack"));
        return namedRoot(compressedRoundTrip(call(output, "buildResult")));
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(null);
        registries = SurvivalReference.registries;
        player = SurvivalReference.player;
        problems = NativeAccess.make("util.ProblemReporter$Collector");
        Map<String, Object> names = new TreeMap<>();
        for (String name : List.of("Builder", "builder", "BCoreProbe", "Player_17", "\u0418\u0433\u0440\u043e\u043a", "A\ud83d\udc1d")) {
            names.put(name, call(NativeAccess.type("core.UUIDUtil"), "createOfflinePlayerUUID", name).toString());
        }
        Map<String, Object> data = new TreeMap<>();
        data.put("profiles", names);
        data.put("directory", call(field(STORAGE + "LevelResource", "PLAYER_DATA_DIR"), "id"));
        Map<String, String> modes = new TreeMap<>();
        for (String name : List.of("SURVIVAL", "CREATIVE", "ADVENTURE", "SPECTATOR")) {
            modes.put(name.toLowerCase(Locale.ROOT), abilities(name));
        }
        data.put("modes", modes);
        data.put("empty", snapshot(0, false, false));
        data.put("occupied", snapshot(8, true, true));
        if (!(boolean)call(problems, "isEmpty")) throw new IllegalStateException(call(problems, "getReport").toString());
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
