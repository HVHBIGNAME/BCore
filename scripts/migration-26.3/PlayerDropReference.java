import java.util.*;

/** Native player item creation, random continuation and inventory death order. */
public final class PlayerDropReference {
    private static final String ENTITY = "world.entity.Entity";
    private static final UUID THROWER = UUID.fromString("a1b1b4de-45be-3659-b2e1-5c9a1693e63b");
    private static Object player, random;

    // Network delivery of the predicted hand animation has no connection in this fixture.
    public static final class PlayerInputs {
        public static boolean swing(Object hand, Object animation, boolean broadcast) { return true; }
    }

    private static Object call(Object instance, String name, Object... args) throws Exception {
        return NativeAccess.call(instance, name, args);
    }

    private static Object stack(int n) throws Exception {
        return NativeAccess.make("world.item.ItemStack", NativeAccess.constant("world.item.Items", "BREAD"), n);
    }

    private static void pose(float height, float yaw, float pitch) throws Exception {
        TreeEffectReference.setField(player, ENTITY, "eyeHeight", height);
        call(player, "setYRot", yaw);
        call(player, "setXRot", pitch);
    }

    private static List<Object> snapshot(Object item) throws Exception {
        Object velocity = call(item, "getDeltaMovement");
        List<String> bits = new ArrayList<>();
        for (Object v : List.of(call(item, "getX"), call(item, "getY"), call(item, "getZ"),
                call(velocity, "x"), call(velocity, "y"), call(velocity, "z"))) {
            bits.add(Long.toHexString(Double.doubleToRawLongBits((double)v)));
        }
        return List.of(call(call(item, "getItem"), "getCount"), bits, NativeAccess.field(item, "pickupDelay"),
            NativeAccess.field(item, "thrower") != null);
    }

    private static Object inventory() throws Exception {
        Object equipment = NativeAccess.make("world.entity.EntityEquipment");
        Object inv = NativeAccess.make("world.entity.player.Inventory", player, equipment);
        TreeEffectReference.setField(player, "world.entity.player.Player", "inventory", inv);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "equipment", equipment);
        return inv;
    }

    private static List<Object> death(long seed) throws Exception {
        call(random, "setSeed", seed);
        pose(1.62f, 0f, 0f);
        Object inv = inventory();
        call(inv, "setSelectedSlot", 7);
        int[] slots = {40, 35, 9, 18, 8, 7, 0};
        for (int n : slots) call(inv, "setItem", n, stack(n + 1));
        ItemDropReference.spawned.clear();
        call(inv, "dropAll");
        List<Object> rows = new ArrayList<>();
        for (Object item : ItemDropReference.spawned) rows.add(snapshot(item));
        for (int n : slots) if (!(boolean)call(call(inv, "getItem", n), "isEmpty")) throw new AssertionError(n);
        return List.of(Long.toString(seed), rows, call(random, "nextLong").toString());
    }

    private static List<Object> curse() throws Exception {
        Object registry = call(SurvivalReference.registries, "lookupOrThrow",
            NativeAccess.constant("core.registries.Registries", "ENCHANTMENT"));
        Object curse = call(registry, "getOrThrow", NativeAccess.constant("world.item.enchantment.Enchantments", "VANISHING_CURSE"));
        Object inv = inventory();
        List<Object> states = new ArrayList<>();
        for (int slot : new int[]{0, 1, 8, 9, 35, 40}) {
            String name = slot == 1 ? "ENCHANTED_BOOK" : "IRON_PICKAXE";
            Object item = NativeAccess.make("world.item.ItemStack", NativeAccess.constant("world.item.Items", name), 1);
            if (slot != 8) call(item, "enchant", curse, 1);
            call(inv, "setItem", slot, item);
        }
        call(player, "destroyVanishingCursedItems");
        for (int slot : new int[]{0, 1, 8, 9, 35, 40}) {
            states.add(List.of(slot, call(call(inv, "getItem", slot), "isEmpty")));
        }
        return states;
    }

    private static List<Object> throwsAndClose(boolean modern, long seed) throws Exception {
        call(random, "setSeed", seed);
        pose(1.62f, 0f, 21f);
        ItemDropReference.spawned.clear();
        List<Object> rows = new ArrayList<>();
        for (int size : new int[]{1, 12, 7, 0, 64, 2, 3}) {
            boolean trace = size != 7;
            Object stack = size == 0 ? NativeAccess.constant("world.item.ItemStack", "EMPTY") : stack(size);
            Object item = modern ? call(player, "drop", stack, trace,
                NativeAccess.constant("util.Prediction", trace ? "PREDICTED" : "SERVER_ONLY"))
                : call(player, "drop", stack, false, trace);
            if (size == 0) {
                if (item != null) throw new AssertionError("empty drop");
            } else {
                if (item != ItemDropReference.spawned.get(rows.size())) throw new AssertionError("publication order");
                rows.add(snapshot(item));
            }
        }
        return List.of(Long.toString(seed), rows, call(random, "nextLong").toString());
    }

    public static void main(String[] args) throws Exception {
        ItemDropReference.bootstrap(args[0].equals("26.3") ? PlayerInputs.class : null);
        player = SurvivalReference.player;
        call(player, "setUUID", THROWER);
        random = call(NativeAccess.type("util.RandomSource"), "create", 0L);
        TreeEffectReference.setField(player, ENTITY, "random", random);
        TreeEffectReference.setField(player, ENTITY, "position", NativeAccess.make("world.phys.Vec3", -16.25, 65.5, 31.875));
        List<Object> samples = new ArrayList<>(), deaths = new ArrayList<>(), saves = new ArrayList<>(), series = new ArrayList<>();
        for (long seed : new long[]{0, 1, -42, 987654321, -7254086727650229488L, Long.MIN_VALUE, Long.MAX_VALUE}) {
            for (float[] angle : List.of(new float[]{0,0}, new float[]{90,-90}, new float[]{-90,90},
                    new float[]{-179.875f,-15}, new float[]{45,21}, new float[]{360,30}, new float[]{17.5f,-65.25f},
                    new float[]{-720.125f,89.875f}, new float[]{0.0001f,-0.0001f}, new float[]{-0.5f,45})) {
                for (float eye : new float[]{1.62f, 1.27f}) {
                    pose(eye, angle[0], angle[1]);
                    for (int mode = 0; mode < 3; mode++) {
                        call(random, "setSeed", seed);
                        Object item = call(player, "createItemStackToDrop", stack(13), mode == 2, mode == 0);
                        int id = 513 + samples.size();
                        UUID uuid = new UUID(0x123456789abc4defL, 0x8123456789ab0000L + id);
                        call(item, "setUUID", uuid);
                        call(item, "setRot", 0f, 0f);
                        samples.add(List.of(Long.toString(seed), angle, eye, mode, snapshot(item), call(random, "nextLong").toString()));
                        if (samples.size() <= 6) saves.add(ItemDropReference.roundTrip(item));
                        if (samples.size() <= 60) {
                            SurvivalReference.packet("spawn_" + id, "ClientboundAddEntityPacket", id, uuid,
                                call(item, "getX"), call(item, "getY"), call(item, "getZ"), 0f, 0f,
                                NativeAccess.constant("world.entity.EntityTypes", "ITEM"), 0, call(item, "getDeltaMovement"), 0.0);
                        }
                    }
                }
            }
            deaths.add(death(seed));
            series.add(throwsAndClose(args[0].equals("26.3"), seed));
        }
        ItemDropReference.checkProblems();
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", Map.of("samples", samples, "deaths", deaths,
            "saves", saves, "packets", SurvivalReference.packets, "series", series, "curse", curse())));
    }
}
