import java.util.*;

/** Native chest slots, click results, lid events and block predicates on both releases. */
public final class ChestReference {
    private static final String BUILTINS = "core.registries.BuiltInRegistries";
    private static final String CHEST = "world.level.block.ChestBlock";
    private static Object player, inventory, menu, items, chestEntity, above;

    public static final class LevelInputs {
        public static Object getBlockEntity(Object pos) { return chestEntity; }
        public static Object getBlockState(Object pos) throws Exception {
            if (!pos.equals(call(call(chestEntity, "getBlockPos"), "above"))) throw new AssertionError(pos);
            return above;
        }
    }

    public static final class Inputs {
        public static boolean isCreative() { return false; }
        public static boolean isSpectator() { return false; }
        public static boolean hasInfiniteMaterials() { return false; }
    }

    private static Object call(Object obj, String name, Object... args) throws Exception {
        return NativeAccess.call(obj, name, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    static Object stack(String name, int count) throws Exception {
        return NativeAccess.make("world.item.ItemStack", field("world.item.Items", name), count);
    }

    private static Object contents(Object item) throws Exception {
        return List.of(call(items, "getKey", call(item, "getItem")).toString(), call(item, "getCount"));
    }

    static void bindMenu(Object playerInventory, Object chestMenu) throws Exception {
        player = SurvivalReference.player;
        inventory = playerInventory;
        menu = chestMenu;
        items = field(BUILTINS, "ITEM");
        TreeEffectReference.setField(player, "world.entity.player.Player", "containerMenu", menu);
    }

    static Map<String,Object> snapshot() throws Exception {
        Map<String,Object> result = new TreeMap<>();
        int index = 0;
        for (Object item : (List<?>) call(menu, "getItems")) {
            if (!(boolean) call(item, "isEmpty")) result.put(Integer.toString(index), contents(item));
            index++;
        }
        Object held = call(menu, "getCarried");
        if (!(boolean) call(held, "isEmpty")) result.put("cursor", contents(held));
        Object offhand = call(inventory, "getItem", 40);
        if (!(boolean) call(offhand, "isEmpty")) result.put("offhand", contents(offhand));
        return result;
    }

    static void click(List<Object> rows, String name, int index, int button) throws Exception {
        Object type = field("world.inventory.ContainerInput", name);
        call(menu, "clicked", index, button, type, player);
        rows.add(List.of(((Enum<?>) type).ordinal(), index, button, snapshot()));
    }

    private static List<Object> clicks() throws Exception {
        List<Object> rows = new ArrayList<>();
        click(rows, "PICKUP", 0, 1);
        click(rows, "PICKUP", 26, 1);
        click(rows, "PICKUP", 27, 0);
        click(rows, "QUICK_MOVE", 0, 0);
        click(rows, "QUICK_MOVE", 54, 0);
        click(rows, "QUICK_MOVE", 62, 0);
        click(rows, "SWAP", 1, 0);
        click(rows, "SWAP", 26, 40);
        click(rows, "SWAP", 27, 8);
        click(rows, "PICKUP", 62, 0);
        for (int[] pair : new int[][]{{-999,0},{2,1},{3,1},{28,1},{-999,2}}) {
            click(rows,"QUICK_CRAFT",pair[0],pair[1]);
        }
        click(rows, "PICKUP", 2, 0);
        click(rows, "PICKUP_ALL", 2, 0);
        click(rows, "PICKUP", 2, 0);
        click(rows, "PICKUP_ALL", 2, 0);
        return rows;
    }

    static List<Integer> slots() throws Exception {
        List<Integer> layout = new ArrayList<>();
        for (Object slot : (List<?>) NativeAccess.field(menu, "slots")) {
            int n = (int) call(slot, "getContainerSlot");
            layout.add(NativeAccess.field(slot, "container") == inventory ? n : -1-n);
        }
        return layout;
    }

    private static void packets(Object pos, Object chest, int event) throws Exception {
        Object title = call(chestEntity, "getDisplayName");
        SurvivalReference.packet("open", "ClientboundOpenScreenPacket", 13, call(menu, "getType"), title);
        SurvivalReference.packet("content", "ClientboundContainerSetContentPacket", 13, 257, call(menu, "getItems"), stack("DIAMOND_BLOCK", 3));
        SurvivalReference.packet("close", "ClientboundContainerClosePacket", 13);
        SurvivalReference.packet("client_close", "ServerboundContainerClosePacket", 13);
        Object changes = Class.forName("it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap").getConstructor().newInstance();
        SurvivalReference.packet("shift", "ServerboundContainerClickPacket", 13, 257, (short) 62, (byte) 0,
            field("world.inventory.ContainerInput", "QUICK_MOVE"), changes, field("network.HashedStack", "EMPTY"));
        Object block = call(chest, "getBlock");
        for (int count : new int[]{0, 1, 2}) {
            SurvivalReference.packet("lid_" + count, "ClientboundBlockEventPacket", pos, block, event, count);
        }
        Object sounds = field(BUILTINS, "SOUND_EVENT");
        for (String name : List.of("Open", "Close")) {
            Object sound = call(block, "get" + name + "ChestSound");
            SurvivalReference.packet("sound_" + name, "ClientboundSoundPacket", call(sounds, "wrapAsHolder", sound),
                field("sounds.SoundSource", "BLOCKS"), -16.5, 65.5, 32.5, 0.5f, 0.95f, -42L);
        }
    }

    private static List<Object> distances() throws Exception {
        List<Object> rows = new ArrayList<>();
        TreeEffectReference.setField(player, "world.entity.Entity", "eyeHeight", 1.62f);
        Object attribute = call(player, "getAttribute", field("world.entity.ai.attributes.Attributes", "BLOCK_INTERACTION_RANGE"));
        for (double range : new double[]{4.5, 5}) {
            call(attribute, "setBaseValue", range);
            for (double x : new double[]{0,4,4.99,5,5.99,6,6.01,6.49,6.5,6.99,7,7.01,7.99,8,8.01,
                                          8.49,8.5,8.51,8.99,9,9.01,9.49,9.5,9.51}) {
                for (double[] delta : List.of(new double[]{x,0,0}, new double[]{0,-x,0}, new double[]{-x,1,x})) {
                    Object at = NativeAccess.make("world.phys.Vec3", -16.5+delta[0],65.5-(double)1.62f+delta[1],32.5+delta[2]);
                    TreeEffectReference.setField(player, "world.entity.Entity", "position", at);
                    rows.add(List.of(range, delta, call(player,"isWithinBlockInteractionRange",call(chestEntity,"getBlockPos"),1.0),
                        call(chestEntity,"stillValid",player)));
                }
            }
        }
        return rows;
    }

    private static List<Integer> windows() throws Exception {
        List<Integer> result = new ArrayList<>();
        for (int i=0; i<105; i++) {
            call(player,"nextContainerCounter");
            result.add((int)NativeAccess.field(player,"containerCounter"));
        }
        return result;
    }

    private static List<Boolean> conductors() throws Exception {
        Object empty = field("world.level.EmptyBlockGetter", "INSTANCE");
        Object origin = field("core.BlockPos", "ZERO");
        List<Boolean> states = new ArrayList<>();
        for (Object state : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            if ((int)call(NativeAccess.type("world.level.block.Block"), "getId", state) != states.size()) {
                throw new AssertionError("state order");
            }
            above = state;
            boolean blocked = (boolean)call(NativeAccess.type(CHEST), "isBlockedChestByBlock",
                SurvivalReference.level, call(chestEntity,"getBlockPos"));
            if (blocked != (boolean)call(state, "isRedstoneConductor", empty, origin)) throw new AssertionError(state);
            states.add(blocked);
        }
        return states;
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(Inputs.class, LevelInputs.class);
        player = SurvivalReference.player;
        SurvivalReference.health = 20;
        Object equipment = NativeAccess.make("world.entity.EntityEquipment");
        inventory = NativeAccess.make("world.entity.player.Inventory", player, equipment);
        TreeEffectReference.setField(player, "world.entity.player.Player", "inventory", inventory);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "equipment", equipment);
        Object backing = NativeAccess.make("world.SimpleContainer", 27);
        call(backing, "setItem", 0, stack("DIAMOND_BLOCK", 7));
        call(backing, "setItem", 1, stack("BREAD", 63));
        call(inventory, "setItem", 0, stack("BREAD", 9));
        call(inventory, "setItem", 8, stack("DIAMOND_BLOCK", 62));
        call(inventory, "setItem", 9, stack("DIAMOND_BLOCK", 4));
        bindMenu(inventory, call(NativeAccess.type("world.inventory.ChestMenu"), "threeRows", 13, inventory, backing));
        Map<String,Object> data = new TreeMap<>();
        data.put("layout", slots());
        data.put("state", call(menu, "incrementStateId"));
        data.put("initial", snapshot());
        int event = (int)field(CHEST, "EVENT_SET_OPEN_COUNT");
        data.put("lid_event", event);
        Object pos = NativeAccess.make("core.BlockPos", -17, 65, 32);
        Object chest = TreeReference.state("CHEST");
        chestEntity = NativeAccess.make("world.level.block.entity.ChestBlockEntity", pos, chest);
        call(chestEntity, "setLevel", SurvivalReference.level);
        packets(pos, chest, event);
        data.put("packets", SurvivalReference.packets);
        data.put("clicks", clicks());
        data.put("windows", windows());
        data.put("distances", distances());
        data.put("conductors", conductors());
        Map<String,Object> limits = new TreeMap<>();
        for (Object item : (Iterable<?>) items) {
            limits.put(call(items, "getKey", item).toString(), call(call(item, "getDefaultInstance"), "getMaxStackSize"));
        }
        data.put("limits", limits);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
