import java.io.*;
import java.util.*;

/** Observe both menu providers, the native combiner, opener counters and signal sources. */
public final class DoubleChestReference {
    private static final String BLOCK = "world.level.block.ChestBlock";
    private static final String BUILTINS = "core.registries.BuiltInRegistries";
    private static final Map<Object, Object> states = new HashMap<>(), entities = new HashMap<>();
    private static final List<Object> events = new ArrayList<>();
    private static Object air, origin, level, player, inventory;
    private static boolean spectator;

    public static final class PlayerInputs {
        public static boolean isCreative() { return false; }
        public static boolean isSpectator() { return spectator; }
        public static boolean hasInfiniteMaterials() { return false; }
    }

    public static final class LevelInputs {
        public static Object getBlockEntity(Object pos) { return entities.get(pos); }
        public static Object getBlockState(Object pos) { return states.getOrDefault(pos, air); }
        public static Object getEntitiesOfClass(Object type, Object box) { return List.of(); }
        public static Object getEntitiesOfClass(Object type, Object box, Object predicate) { return List.of(); }
        public static void blockEntityChanged(Object pos) {}
        public static void updateNeighbourForOutputSignal(Object pos, Object block) {}
        public static void gameEvent(Object source, Object event, Object pos) {}
        public static void scheduleTick(Object pos, Object block, int delay) throws Exception {
            events.add(List.of("tick", xyz(pos), delay));
        }
        public static void updateNeighborsAt(Object pos, Object block) throws Exception {
            events.add(List.of("neighbors", xyz(pos)));
        }
        public static void updateNeighborsAt(Object pos, Object block, Object orientation) throws Exception {
            updateNeighborsAt(pos, block);
        }
        public static void blockEvent(Object pos, Object block, int event, int count) throws Exception {
            events.add(List.of("lid", xyz(pos), key("BLOCK", block), event, count));
        }
        public static void playSound(Object source, double x, double y, double z, Object sound,
                                     Object category, float volume, float pitch) throws Exception {
            events.add(List.of("sound", List.of(x, y, z), key("SOUND_EVENT", sound),
                category.toString(), volume, pitch));
        }
    }

    private static Object call(Object obj, String name, Object... args) throws Exception {
        return NativeAccess.call(obj, name, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static String key(String registry, Object value) throws Exception {
        return call(field(BUILTINS, registry), "getKey", value).toString();
    }

    private static List<Object> xyz(Object pos) throws Exception {
        return List.of(call(pos, "getX"), call(pos, "getY"), call(pos, "getZ"));
    }

    private static Object state(String block, String facing, String type, boolean wet) throws Exception {
        Object state = call(TreeReference.state(block), "setValue", field(BLOCK, "FACING"), field("core.Direction", facing));
        state = call(state, "setValue", field(BLOCK, "TYPE"), field("world.level.block.state.properties.ChestType", type));
        return call(state, "setValue", field(BLOCK, "WATERLOGGED"), wet);
    }

    private static void put(Object pos, Object state) throws Exception {
        Object entity = call(call(state, "getBlock"), "newBlockEntity", pos, state);
        call(entity, "setLevel", level);
        entities.put(pos, entity);
        states.put(pos, state);
    }

    private static Object container(Object pos, boolean ignoreLids) throws Exception {
        Object state = states.get(pos);
        return call(NativeAccess.type(BLOCK), "getContainer", call(state, "getBlock"), state, level, pos, ignoreLids);
    }

    private static Object provider(Object pos) throws Exception {
        Object state = states.get(pos);
        return call(call(state, "getBlock"), "getMenuProvider", state, level, pos);
    }

    private static int order(Object pos, boolean ignoreLids) throws Exception {
        Object backing = container(pos, ignoreLids);
        if (!ignoreLids && (provider(pos) == null) != (backing == null)) throw new AssertionError("provider");
        if (backing == null) return 0;
        if (backing == entities.get(pos)) return 27;
        Object first = NativeAccess.field(backing, "container1");
        Object second = NativeAccess.field(backing, "container2");
        if (first == second || !entities.containsValue(first) || !entities.containsValue(second)
                || (int)call(backing, "getContainerSize") != 54) throw new AssertionError("pair");
        return first == entities.get(pos) ? 54 : -54;
    }

    private static List<Object> combinations() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String block : List.of("CHEST", "TRAPPED_CHEST")) {
            for (String facing : List.of("NORTH", "SOUTH", "WEST", "EAST")) {
                for (String type : List.of("LEFT", "RIGHT")) {
                    Object state = state(block, facing, type, false);
                    Object other = call(NativeAccess.type(BLOCK), "getConnectedBlockPos", origin, state);
                    String partner = type.equals("LEFT") ? "RIGHT" : "LEFT";
                    String rotated = facing.equals("EAST") ? "SOUTH" : "EAST";
                    String mixed = block.equals("CHEST") ? "TRAPPED_CHEST" : "CHEST";
                    Map<String, Object> cases = new TreeMap<>();
                    for (String test : List.of("valid", "waterlogged", "mixed", "rotated", "same", "single", "air",
                            "blocked", "blocked_partner", "missing", "missing_partner", "blocked_missing_partner",
                            "blocked_mixed")) {
                        states.clear(); entities.clear();
                        put(origin, state);
                        if (!test.equals("air")) put(other, state(test.endsWith("mixed") ? mixed : block,
                            test.equals("rotated") ? rotated : facing, switch (test) {
                                case "same" -> type;
                                case "single" -> "SINGLE";
                                default -> partner;
                            }, test.equals("waterlogged")));
                        if (test.equals("blocked")) states.put(call(origin, "above"), TreeReference.state("STONE"));
                        if (test.startsWith("blocked_")) states.put(call(other, "above"), TreeReference.state("STONE"));
                        if (test.equals("missing")) entities.remove(origin);
                        if (test.endsWith("missing_partner")) entities.remove(other);
                        cases.put(test, List.of(order(origin, false), order(origin, true)));
                    }
                    rows.add(List.of(block, facing, type, xyz(other), cases));
                }
            }
        }
        return rows;
    }

    private static Object setup(String block, String type) throws Exception {
        states.clear(); entities.clear(); events.clear();
        Object first = state(block, "NORTH", type, false);
        put(origin, first);
        if (type.equals("LEFT")) {
            Object other = call(NativeAccess.type(BLOCK), "getConnectedBlockPos", origin, first);
            put(other, state(block, "NORTH", "RIGHT", true));
        }
        TreeEffectReference.setField(level, "world.level.Level", "random", call(NativeAccess.type("util.RandomSource"), "create", 42L));
        return container(origin, false);
    }

    private static List<Object> signals() throws Exception {
        Object backing = setup("TRAPPED_CHEST", "LEFT");
        List<Object> rows = new ArrayList<>();
        Object state = states.get(origin), block = call(state, "getBlock");
        for (int i = 0; i <= 17; i++) {
            if (i > 0) call(backing, "startOpen", player);
            List<Object> direct = new ArrayList<>();
            for (Object dir : NativeAccess.type("core.Direction").getEnumConstants()) {
                direct.add(call(block, "getDirectSignal", state, level, origin, dir));
            }
            rows.add(List.of(i, call(block, "ownSignal", state, level, origin), direct));
        }
        for (int i = 0; i < 17; i++) call(backing, "stopOpen", player);
        return rows;
    }

    private static List<Object> lifecycle(String block, String type) throws Exception {
        Object backing = setup(block, type);
        spectator = true;
        call(backing, "startOpen", player);
        call(backing, "stopOpen", player);
        if (!events.isEmpty()) throw new AssertionError("spectator: " + events);
        spectator = false;
        for (String action : List.of("startOpen", "startOpen", "stopOpen", "stopOpen")) call(backing, action, player);
        String prefix = block + "_" + type + "_";
        Object screen = provider(origin);
        Object menuType = field("world.inventory.MenuType", (int)call(backing, "getContainerSize") == 54 ? "GENERIC_9x6" : "GENERIC_9x3");
        SurvivalReference.packet(prefix + "title", "ClientboundOpenScreenPacket", 13, menuType, call(screen, "getDisplayName"));
        int index = 0;
        for (Object event : events) {
            List<?> row = (List<?>)event;
            List<?> point = (List<?>)row.get(1);
            if (row.getFirst().equals("lid")) {
                Object pos = NativeAccess.make("core.BlockPos", point.toArray());
                SurvivalReference.packet(prefix + index++, "ClientboundBlockEventPacket", pos,
                    call(states.get(pos), "getBlock"), row.get(3), row.get(4));
            } else if (row.getFirst().equals("sound")) {
                Object sound = call(call(states.get(origin), "getBlock"), row.get(2).toString().endsWith(".open")
                    ? "getOpenChestSound" : "getCloseChestSound");
                SurvivalReference.packet(prefix + index++, "ClientboundSoundPacket", call(field(BUILTINS,"SOUND_EVENT"),
                    "wrapAsHolder", sound), field("sounds.SoundSource", "BLOCKS"), point.get(0), point.get(1), point.get(2),
                    row.get(4), row.get(5), -42L);
            }
        }
        return List.copyOf(events);
    }

    private static List<Object> orphan(String type) throws Exception {
        states.clear(); entities.clear(); events.clear();
        put(origin, state("CHEST", "NORTH", type, false));
        Object single = container(origin, false);
        call(single, "startOpen", player);
        call(single, "stopOpen", player);
        return List.copyOf(events);
    }

    private static String nbt(Object tag) throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        call(NativeAccess.type("nbt.NbtIo"), "write", tag, new DataOutputStream(out));
        return HexFormat.of().formatHex(out.toByteArray());
    }

    private static Map<String,Object> factory(String block) throws Exception {
        Object entity = setup(block, "SINGLE");
        Object registries = SurvivalReference.registries;
        Map<String,Object> result = new TreeMap<>();
        result.put("id", call(field(BUILTINS, "BLOCK_ENTITY_TYPE"), "getId", call(entity, "getType")));
        result.put("randomizable", NativeAccess.type("world.level.block.entity.RandomizableContainerBlockEntity").isInstance(entity));
        result.put("empty", nbt(call(entity, "saveWithFullMetadata", registries)));
        call(entity, "setItem", 0, ChestReference.stack("EGG", 13));
        call(entity, "setItem", 26, ChestReference.stack("BREAD", 5));
        Object full = call(entity, "saveWithFullMetadata", registries);
        Object loaded = call(NativeAccess.type("world.level.block.entity.BlockEntity"), "loadStatic", origin,
            states.get(origin), full, registries);
        if (!full.equals(call(loaded, "saveWithFullMetadata", registries))) throw new AssertionError("chest reload");
        result.put("saved", nbt(full));
        result.put("update", nbt(call(entity, "getUpdateTag", registries)));
        return result;
    }

    private static List<Object> distances(Object backing) throws Exception {
        List<Object> rows = new ArrayList<>();
        TreeEffectReference.setField(player, "world.entity.Entity", "eyeHeight", 1.62f);
        Object attribute = call(player, "getAttribute", field("world.entity.ai.attributes.Attributes", "BLOCK_INTERACTION_RANGE"));
        for (double range : new double[]{4.5, 5}) {
            call(attribute, "setBaseValue", range);
            for (double x : new double[]{-9.5,-9,-8.51,-8.5,-8.49,-8,-7.99,-6,0,6,7,8.49,8.5,8.51,9,9.01,9.49,9.5,10}) {
                for (double z : new double[]{0,3.5,6.5}) {
                    Object at = NativeAccess.make("world.phys.Vec3", -16.5+x,65.5-(double)1.62f,32.5+z);
                    TreeEffectReference.setField(player, "world.entity.Entity", "position", at);
                    rows.add(List.of(range, x, z, call(player, "isWithinBlockInteractionRange", origin, 1.0),
                        call(backing, "stillValid", player)));
                }
            }
        }
        return rows;
    }

    private static List<Object> clicks() throws Exception {
        List<Object> rows = new ArrayList<>();
        ChestReference.click(rows, "PICKUP", 0, 1);
        ChestReference.click(rows, "PICKUP", 27, 1);
        ChestReference.click(rows, "PICKUP", 54, 0);
        ChestReference.click(rows, "QUICK_MOVE", 0, 0);
        ChestReference.click(rows, "QUICK_MOVE", 81, 0);
        ChestReference.click(rows, "QUICK_MOVE", 89, 0);
        ChestReference.click(rows, "SWAP", 53, 0);
        ChestReference.click(rows, "SWAP", 26, 40);
        ChestReference.click(rows, "SWAP", 27, 40);
        ChestReference.click(rows, "SWAP", 54, 8);
        ChestReference.click(rows, "PICKUP", 89, 0);
        for (int[] pair : new int[][]{{-999,0},{2,1},{28,1},{55,1},{-999,2}}) {
            ChestReference.click(rows, "QUICK_CRAFT", pair[0], pair[1]);
        }
        ChestReference.click(rows, "PICKUP", 2, 0);
        ChestReference.click(rows, "PICKUP_ALL", 2, 0);
        ChestReference.click(rows, "PICKUP", 2, 0);
        ChestReference.click(rows, "PICKUP_ALL", 2, 0);
        return rows;
    }

    private static void menu(Map<String,Object> data) throws Exception {
        Object backing = setup("CHEST", "LEFT");
        call(backing, "setItem", 0, ChestReference.stack("DIAMOND_BLOCK", 7));
        call(backing, "setItem", 1, ChestReference.stack("BREAD", 63));
        call(backing, "setItem", 26, ChestReference.stack("EGG", 14));
        call(backing, "setItem", 27, ChestReference.stack("DIAMOND_BLOCK", 5));
        call(backing, "setItem", 53, ChestReference.stack("BREAD", 21));
        call(inventory, "setItem", 0, ChestReference.stack("BREAD", 9));
        call(inventory, "setItem", 8, ChestReference.stack("DIAMOND_BLOCK", 62));
        call(inventory, "setItem", 9, ChestReference.stack("DIAMOND_BLOCK", 4));
        Object provider = provider(origin);
        Object menu = call(provider, "createMenu", 13, inventory, player);
        ChestReference.bindMenu(inventory, menu);
        data.put("rows", call(menu, "getRowCount"));
        data.put("state", call(menu, "incrementStateId"));
        data.put("layout", ChestReference.slots());
        data.put("initial", ChestReference.snapshot());
        SurvivalReference.packet("open", "ClientboundOpenScreenPacket", 13, call(menu, "getType"), call(provider, "getDisplayName"));
        SurvivalReference.packet("content", "ClientboundContainerSetContentPacket", 13, 257, call(menu, "getItems"),
            ChestReference.stack("DIAMOND_BLOCK", 3));
        Object changes = Class.forName("it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap").getConstructor().newInstance();
        SurvivalReference.packet("shift", "ServerboundContainerClickPacket", 13, 257, (short)89, (byte)0,
            field("world.inventory.ContainerInput", "QUICK_MOVE"), changes, field("network.HashedStack", "EMPTY"));
        data.put("clicks", clicks());
        data.put("distances", distances(backing));
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(PlayerInputs.class, LevelInputs.class);
        level = SurvivalReference.level;
        player = SurvivalReference.player;
        SurvivalReference.health = 20;
        Object equipment = NativeAccess.make("world.entity.EntityEquipment");
        inventory = NativeAccess.make("world.entity.player.Inventory", player, equipment);
        TreeEffectReference.setField(player, "world.entity.player.Player", "inventory", inventory);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "equipment", equipment);
        air = TreeReference.state("AIR");
        origin = NativeAccess.make("core.BlockPos", -17, 65, 32);
        Map<String,Object> data = new TreeMap<>();
        data.put("combinations", combinations());
        for (String block : List.of("CHEST", "TRAPPED_CHEST")) {
            data.put(block + "_factory", factory(block));
            for (String type : List.of("SINGLE", "LEFT")) data.put(block + "_" + type, lifecycle(block, type));
        }
        for (String type : List.of("LEFT", "RIGHT")) data.put("orphan_" + type, orphan(type));
        data.put("signals", signals());
        menu(data);
        data.put("packets", SurvivalReference.packets);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
