import java.util.*;

/** Exercise actual item entities and level ticks in the isolated flat drop fixture. */
public final class ItemDamageReference {
    private static final String ENTITY = "world.entity.Entity";
    private static final String ITEM = "world.entity.item.ItemEntity";
    private static final String BUILTINS = "core.registries.BuiltInRegistries";
    private static final List<String> ITEMS = List.of("BREAD", "NETHERITE_INGOT", "NETHER_STAR");
    private static final List<String> CONTACTS = List.of("FIRE", "SOUL_FIRE", "LAVA", "WATER", "CACTUS", "POWDER_SNOW");
    private static final Map<String,Object> sources = new LinkedHashMap<>();
    private static Object level, pos, flags;
    private static String sync;

    private static Object call(Object target, String method, Object... args) throws Exception {
        return NativeAccess.call(target, method, args);
    }

    private static Object field(String owner, String name) throws Exception {
        return NativeAccess.constant(owner, name);
    }

    private static void strip(String left, String right) throws Exception {
        Object a = TreeReference.state(left), b = TreeReference.state(right);
        for (int x = 0; x < 16; x++) ItemDropReference.strip.put(x, x < 8 ? a : b);
    }

    private static Object drop(String name, int count, int hp, int fire) throws Exception {
        Object item = ItemDropReference.entity(1, name, count, 7, 10);
        call(item, "setId", 513);
        call(item, "setPos", 8.5, 65.25, 2.5);
        call(item, "setDeltaMovement", 0., 0., 0.);
        call(item, "setRemainingFireTicks", fire);
        call(NativeAccess.field(item, "random"), "setSeed", -42L);
        TreeEffectReference.setField(item, ITEM, "health", hp);
        return item;
    }

    private static boolean vulnerable(Object stack, String damage) throws Exception {
        return (boolean)call(stack, "canBeHurtBy", sources.get(damage));
    }

    private static Map<String,Object> defaults() throws Exception {
        Object registry = field(BUILTINS, "ITEM");
        List<String> fire = new ArrayList<>(), explosion = new ArrayList<>();
        int count = 0;
        for (Object definition : (Iterable<?>)registry) {
            String key = call(registry, "getKey", definition).toString();
            Object stack = NativeAccess.make("world.item.ItemStack", definition, 1);
            if ((boolean)call(stack, "isEmpty")) {
                if (!key.equals("minecraft:air")) throw new AssertionError(key);
                continue;
            }
            count++;
            Object entity = NativeAccess.make(ITEM, level, 8.5, 65.25, 2.5, stack, 0., 0., 0.);
            boolean immune = (boolean)call(entity, "fireImmune");
            for (String type : List.of("inFire", "onFire", "lava", "campfire", "hotFloor")) {
                if (immune == vulnerable(stack, type)) throw new AssertionError(key + " " + type);
            }
            if (!vulnerable(stack, "cactus")) throw new AssertionError(key + " cactus");
            if (immune) fire.add(key);
            if (!vulnerable(stack, "explosion")) explosion.add(key);
        }
        Collections.sort(fire);
        Collections.sort(explosion);
        return Map.of("items", count, "fire_immune", fire, "explosion_resistant", explosion);
    }

    private static List<Object> damage() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String name : ITEMS) for (String source : sources.keySet()) {
            for (float amount : new float[]{1, 2, 4, 5, 6}) {
                Object item = drop(name, 3, 5, 0);
                Object accepted = call(item, "hurtServer", level, sources.get(source), amount);
                rows.add(List.of(name, source, (int)amount, accepted, NativeAccess.field(item, "health"),
                    call(item, "isAlive"), NativeAccess.field(item, sync)));
            }
        }
        return rows;
    }

    private static void contact(Object item, Object effects, String name, int step) throws Exception {
        call(effects, "advanceStep", step);
        Object state = TreeReference.state(name);
        if (name.equals("WATER") || name.equals("LAVA")) {
            call(call(state, "getFluidState"), "entityInside", level, pos, item, effects);
        } else {
            call(state, "entityInside", level, pos, item, effects, true);
        }
    }

    private static List<Object> crossings() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String name : ITEMS.subList(0, 2)) for (String a : CONTACTS) for (String b : CONTACTS) {
            for (int step : new int[]{0, 1}) for (int initial : new int[]{0, 12}) {
                Object item = drop(name, 3, 5, initial);
                Object effects = NativeAccess.make("world.entity.InsideBlockEffectApplier$StepBasedCollector");
                contact(item, effects, a, 0);
                contact(item, effects, b, step);
                call(effects, "applyAndClear", item);
                rows.add(List.of(name, a, b, step, initial, NativeAccess.field(item, "health"),
                    call(item, "getRemainingFireTicks"), call(item, "isAlive"), call(item, "getTicksFrozen")));
            }
        }
        return rows;
    }

    private static List<Object> state(Object item) throws Exception {
        return List.of(NativeAccess.field(item, "health"), call(item, "getRemainingFireTicks"),
            call(call(item, "getEntityData"), "get", flags), call(item, "isAlive"),
            call(item, "getAge"), NativeAccess.field(item, "pickupDelay"),
            call(call(item, "getItem"), "getCount"), NativeAccess.field(item, sync), call(item, "getTicksFrozen"));
    }

    private static List<String> tick(Object item) throws Exception {
        ItemDropReference.sounds.clear();
        ItemDropReference.searches = 0;
        TreeEffectReference.setField(item, ENTITY, sync, false);
        int count = (int)NativeAccess.field(item, "tickCount");
        // ServerLevel calls commonTick in 777, and advances old position/time itself in 776.
        call(level, "tickNonPassenger", item);
        if ((int)NativeAccess.field(item, "tickCount") != count + 1) throw new AssertionError("tick count");
        List<String> result = new ArrayList<>();
        for (List<Object> row : ItemDropReference.sounds) {
            for (String sound : List.of("GENERIC_BURN", "GENERIC_EXTINGUISH_FIRE")) {
                if (row.get(0) == field("sounds.SoundEvents", sound)) {
                    if (row.get(1) != field("sounds.SoundSource", "AMBIENT")) throw new AssertionError(row);
                    float volume = (float)row.get(5), pitch = (float)row.get(6);
                    if (sound.equals("GENERIC_BURN")) {
                        if (volume != 0.4f || pitch < 2.f || pitch > 2.4f) throw new AssertionError(row);
                    } else if (volume != 0.7f || pitch < 1.2f || pitch > 2.f) throw new AssertionError(row);
                    result.add(sound);
                }
            }
        }
        return result;
    }

    private static List<Object> timers() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String block : List.of("AIR", "FIRE", "SOUL_FIRE", "LAVA", "WATER", "POWDER_SNOW")) {
            strip(block, block);
            for (String name : ITEMS) for (int fire : new int[]{0, 1, 2, 19, 20, 21, 39, 40, 41, 159, 160, 161, 299, 300}) {
                Object item = drop(name, 3, 5, fire);
                List<String> events = tick(item);
                rows.add(List.of(name, block, fire, state(item), events));
            }
        }
        return rows;
    }

    private static List<Object> pose(Object item) throws Exception {
        Object motion = call(item, "getDeltaMovement");
        return List.of(call(item, "getX"), call(item, "getY"), call(item, "getZ"),
            call(motion, "x"), call(motion, "y"), call(motion, "z"), call(item, "onGround"),
            NativeAccess.field(item, "fallDistance"));
    }

    private static Object path(String name, int id, String left, String right, String support,
                               double x, double y, double dx, double dy, boolean grounded, int fire, int ticks) throws Exception {
        strip(left, right);
        ItemDropReference.floor = TreeReference.state(support);
        Object item = drop(name, 3, 5, fire);
        call(item, "setId", id);
        call(item, "setPos", x, y, 2.5);
        call(item, "setDeltaMovement", dx, dy, 0.);
        call(item, "setOnGround", grounded);
        List<Object> rows = new ArrayList<>();
        for (int i = 0; i < ticks && (boolean)call(item, "isAlive"); i++) {
            List<String> sounds = tick(item);
            rows.add(List.of(state(item), sounds, ItemDropReference.searches, pose(item)));
        }
        return NativeAccess.map("item", name, "id", id, "left", left, "right", right, "support", support,
            "x", x, "y", y, "vx", dx, "vy", dy, "grounded", grounded, "fire", fire, "ticks", rows);
    }

    private static List<Object> paths() throws Exception {
        List<Object> cases = new ArrayList<>();
        for (String item : ITEMS) {
            for (String name : List.of("FIRE", "SOUL_FIRE", "LAVA", "WATER", "SWEET_BERRY_BUSH", "POWDER_SNOW")) {
                cases.add(path(item, 513, name, name, "STONE", 8.5, 65.25, 0., 0., false, 0, 12));
            }
            cases.add(path(item, 513, "AIR", "CACTUS", "STONE", 7.5, 65., 0.6, 0., true, 0, 10));
            cases.add(path(item, 513, "AIR", "CACTUS", "STONE", 8.5, 66.25, 0., -0.35, false, 0, 10));
        }
        for (int id = 512; id <= 515; id++) {
            cases.add(path("BREAD", id, "FIRE", "FIRE", "STONE", 8.5, 65., 0., 0., true, 0, 12));
            cases.add(path("BREAD", id, "AIR", "AIR", "STONE", 8.5, 65., 0., 0., true, 160, 100));
        }
        for (String name : List.of("CAMPFIRE", "SOUL_CAMPFIRE")) {
            cases.add(path("BREAD", 513, name, name, "STONE", 8.5, 65.5, 0., 0., false, 0, 10));
        }
        cases.add(path("BREAD", 513, "AIR", "AIR", "MAGMA_BLOCK", 8.5, 65., 0., 0., false, 0, 10));
        for (String target : List.of("AIR", "WATER", "LAVA", "SOUL_FIRE")) {
            cases.add(path("BREAD", 513, "FIRE", target, "STONE", 7.75, 65.25, 0.51, 0., false, 0, 100));
            cases.add(path("BREAD", 513, target, "FIRE", "STONE", 8., 65.25, 0., 0., false, 0, 10));
        }
        for (String fluid : List.of("WATER", "LAVA")) {
            double surface = 65f + (float)call(call(TreeReference.state(fluid), "getFluidState"), "getOwnHeight");
            for (double offset : new double[]{-0.001, -0.00001, -0.000001, 0., 0.000001, 0.001}) {
                cases.add(path("BREAD", 513, fluid, fluid, "STONE", 8.5, surface + offset, 0., 0.04, false, 3, 1));
            }
        }
        for (String fluid : List.of("WATER", "LAVA")) {
            cases.add(path("BREAD", 513, fluid, "FIRE", "STONE", 7.75, 65.25, 0.51, 0., false, 0, 10));
        }
        cases.add(path("BREAD", 513, "AIR", "POWDER_SNOW", "STONE", 8.03, 65.25, -0.35, 0., false, 17, 5));
        cases.add(path("BREAD", 513, "POWDER_SNOW", "FIRE", "STONE", 7.75, 65.25, 0.51, 0., false, 0, 8));
        cases.add(path("BREAD", 513, "POWDER_SNOW", "POWDER_SNOW", "STONE", 8.5, 65.25, 0., 0., false, 0, 143));
        return cases;
    }

    private static List<Object> merging() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String block : List.of("AIR", "FIRE", "SOUL_FIRE", "LAVA")) {
            strip(block, block);
            for (int count : new int[]{1, 3, 7}) for (int hp : new int[]{1, 2, 5}) for (int fire : new int[]{0, 20}) {
                Object a = drop("BREAD", count, hp, fire), b = drop("BREAD", 3, 3, 13);
                call(a, "setPickUpDelay", 1);
                call(b, "setPickUpDelay", 0);
                call(b, "setId", 514);
                call(b, "setUUID", new UUID(0x123456789abc4defL, 0x8123456789abcd02L));
                TreeEffectReference.setField(a, ENTITY, "tickCount", 39);
                ItemDropReference.nearby = List.of(b);
                tick(a);
                rows.add(List.of(block, count, hp, fire, ItemDropReference.searches, state(a), state(b)));
            }
        }
        ItemDropReference.nearby = List.of();
        return rows;
    }

    private static List<String> saves() throws Exception {
        List<String> rows = new ArrayList<>();
        int index = 1;
        for (String block : List.of("AIR", "FIRE", "SOUL_FIRE", "LAVA", "WATER", "POWDER_SNOW")) {
            strip(block, block);
            Object item = drop("BREAD", 3, 5, List.of("AIR", "WATER", "POWDER_SNOW").contains(block) ? 40 : 0);
            call(item, "setUUID", new UUID(0x123456789abc4defL, 0x8123456789abcd00L + index++));
            tick(item);
            rows.add(ItemDropReference.roundTrip(item));
        }
        return rows;
    }

    private static void packets() throws Exception {
        Object item = drop("BREAD", 3, 5, 12);
        Object data = call(item, "getEntityData");
        call(data, "packDirty");
        call(item, "setSharedFlagOnFire", true);
        String metadata = "ClientboundSetEntityDataPacket";
        SurvivalReference.packet("pair", metadata, 513, call(data, "getNonDefaultValues"));
        SurvivalReference.packet("ignite", metadata, 513, call(data, "packDirty"));
        call(item, "setSharedFlagOnFire", false);
        SurvivalReference.packet("clear", metadata, 513, call(data, "packDirty"));
        for (int ticks : new int[]{1, 140, 0}) {
            call(item, "setTicksFrozen", ticks);
            SurvivalReference.packet("frozen_" + ticks, metadata, 513, call(data, "packDirty"));
        }
        int index = 0;
        for (double dx : new double[]{0., 0.00001, 0.125, -0.51, 1., 3.125}) {
            Object velocity = NativeAccess.make("world.phys.Vec3", dx, -0.5 * dx, 0.25 * dx);
            SurvivalReference.packet("motion_" + index++, "ClientboundSetEntityMotionPacket", 513, velocity);
        }
        for (String name : List.of("GENERIC_BURN", "GENERIC_EXTINGUISH_FIRE")) {
            boolean burn = name.equals("GENERIC_BURN");
            Object sound = call(field(BUILTINS, "SOUND_EVENT"), "wrapAsHolder", field("sounds.SoundEvents", name));
            SurvivalReference.packet(name, "ClientboundSoundPacket", sound, call(item, "getSoundSource"),
                -8.35, 65.25, 2.5, burn ? 0.4f : 0.7f, burn ? 2.1f : 1.6f, -42L);
        }
    }

    public static void main(String[] args) throws Exception {
        ItemDropReference.bootstrap();
        ItemDropReference.enableFluids();
        level = SurvivalReference.level;
        // 26.3 broadcasts snow particles from the server even without viewers.
        TreeEffectReference.setField(level, "server.level.ServerLevel", "players", List.of());
        pos = NativeAccess.make("core.BlockPos", 8, 65, 2);
        flags = field(ENTITY, "DATA_SHARED_FLAGS_ID");
        sync = args[0].equals("26.3") ? "syncVelocity" : "hurtMarked";
        Object damage = call(level, "damageSources");
        for (String type : List.of("inFire", "onFire", "lava", "campfire", "hotFloor", "cactus")) {
            sources.put(type, call(damage, type));
        }
        sources.put("explosion", call(damage, "explosion", null, null));
        Map<String,Object> result = new TreeMap<>();
        result.put("health", field(ITEM, "DEFAULT_HEALTH"));
        result.put("immunity_ticks", call(drop("BREAD", 1, 5, 0), "getFireImmuneTicks"));
        result.put("freeze_limit", call(drop("BREAD", 1, 5, 0), "getTicksRequiredToFreeze"));
        result.put("defaults", defaults());
        result.put("damage", damage());
        result.put("crossings", crossings());
        result.put("timers", timers());
        result.put("paths", paths());
        result.put("merging", merging());
        result.put("saves", saves());
        packets();
        result.put("packets", SurvivalReference.packets);
        ItemDropReference.checkProblems();
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", result));
    }
}
