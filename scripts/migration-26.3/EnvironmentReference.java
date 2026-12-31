import java.lang.reflect.*;
import java.util.*;
import java.util.function.Consumer;

/** Isolated player inputs for native air, heat, frost, fluid and contact calculations. */
public final class EnvironmentReference {
    private static Object player, level, pos, movement;
    private static int air, frozen;
    private static boolean shift;

    public static final class Inputs {
        public static int getAirSupply() { return air; }
        public static int getTicksFrozen() { return frozen; }
        public static void setTicksFrozen(int value) { frozen = value; }
        public static boolean canFreeze() { return true; }
        public static boolean isSilent() { return true; }
        public static boolean isShiftKeyDown() { return shift; }
        public static boolean isClientAuthoritative() { return true; }
        // Keep the probe world immutable when a burning player touches powder snow.
        public static boolean mayInteract(Object world, Object position) { return false; }
        public static Object getKnownMovement() { return movement; }
        public static void makeStuckInBlock(Object state, Object multiplier) {}
    }

    private static Object call(Object obj, String method, Object... args) throws Exception {
        return NativeAccess.call(obj, method, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static int id(Object state) throws Exception {
        return (int) call(NativeAccess.type("world.level.block.Block"), "getId", state);
    }

    // Capture predicates at the same origin and empty context as CollisionReference.
    private static List<int[]> states() throws Exception {
        Object world = field("world.level.EmptyBlockGetter", "INSTANCE");
        Object down = field("core.Direction", "DOWN");
        Object registry = field("core.registries.BuiltInRegistries", "FLUID");
        List<int[]> rows = new ArrayList<>();
        for (Object state : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            if (id(state) != rows.size()) throw new AssertionError("state order");
            Object fluid = call(state, "getFluidState");
            rows.add(new int[]{(boolean) call(state, "isSuffocating", world, pos) ? 1 : 0,
                (boolean) call(state, "isFaceSturdy", world, pos, down) ? 1 : 0,
                (int) call(registry, "getId", call(fluid, "getType")), (int) call(fluid, "getAmount"),
                (boolean) call(fluid, "isSource") ? 1 : 0});
        }
        return rows;
    }

    private static List<Object> heights(boolean modern) throws Exception {
        List<Object> rows = new ArrayList<>();
        Class<?> reader = NativeAccess.type("world.level.BlockGetter");
        Object property = field("world.level.block.LiquidBlock", "LEVEL");
        Object up = call(pos, "above");
        for (String top : List.of("AIR", "WATER", "LAVA", "STONE", "OAK_SLAB", "OAK_LEAVES")) {
            Object above = TreeReference.state(top);
            Object world = Proxy.newProxyInstance(reader.getClassLoader(), new Class<?>[]{reader}, (p, m, args) -> {
                if (!up.equals(args[0])) throw new AssertionError(m.toString());
                return switch (m.getName()) {
                    case "getBlockState" -> above;
                    case "getFluidState" -> call(above, "getFluidState");
                    default -> throw new AssertionError(m.toString());
                };
            });
            for (String name : List.of("WATER", "LAVA")) {
                for (int n = 0; n < 16; n++) {
                    Object block = call(TreeReference.state(name), "setValue", property, n);
                    Object fluid = call(block, "getFluidState");
                    Object height = call(fluid, "getHeight", world, pos);
                    Object eyes = modern ? call(fluid, "getHeightForCamera", world, pos) : height;
                    rows.add(List.of(id(block), id(above), height, eyes));
                }
            }
        }
        return rows;
    }

    @SuppressWarnings("unchecked")
    private static Map<String,Object> timers() throws Exception {
        List<Object> breathing = new ArrayList<>(), snow = new ArrayList<>(), fire = new ArrayList<>();
        for (int n : new int[]{-20, -19, -1, 0, 1, 285, 296, 297, 299, 300}) {
            air = (int) call(player, "decreaseAirSupply", n);
            breathing.add(List.of(n, air, call(player, "shouldTakeDrowningDamage"), call(player, "increaseAirSupply", n)));
        }
        Consumer<Object> freeze = (Consumer<Object>) call(field("world.entity.InsideBlockEffectType", "FREEZE"), "effect");
        for (int n : new int[]{0, 1, 138, 139, 140}) {
            frozen = n;
            freeze.accept(player);
            snow.add(List.of(n, frozen, call(player, "isFullyFrozen")));
        }
        TreeEffectReference.setField(level, "world.level.Level", "random", call(NativeAccess.type("util.RandomSource"), "create", 42L));
        for (int n : new int[]{-20, -2, -1, 0, 1, 40, 159, 160, 161, 199, 299, 300, 301}) {
            frozen = 12;
            call(player, "setRemainingFireTicks", n);
            call(NativeAccess.type("world.level.block.BaseFireBlock"), "fireIgnite", player);
            int ticks = (int) call(player, "getRemainingFireTicks");
            call(player, "setRemainingFireTicks", n);
            call(player, "lavaIgnite");
            fire.add(List.of(n, ticks, call(player, "getRemainingFireTicks")));
        }
        return Map.of("max_air", call(player, "getMaxAirSupply"), "breathing", breathing,
            "freeze", snow, "freeze_limit", call(player, "getTicksRequiredToFreeze"),
            "fire", fire, "fire_immunity", call(player, "getFireImmuneTicks"));
    }

    private static float inside(Object state) throws Exception {
        SurvivalReference.damage = 0;
        Object effects = NativeAccess.make("world.entity.InsideBlockEffectApplier$StepBasedCollector");
        call(effects, "advanceStep", 0);
        call(state, "entityInside", level, pos, player, effects, true);
        call(effects, "applyAndClear", player);
        return SurvivalReference.damage;
    }

    private static void collect(Object effects, String block, int step) throws Exception {
        call(effects, "advanceStep", step);
        Object state = TreeReference.state(block);
        if (block.equals("FIRE") || block.equals("POWDER_SNOW")) {
            call(state, "entityInside", level, pos, player, effects, true);
        } else {
            call(call(state, "getFluidState"), "entityInside", level, pos, player, effects);
        }
    }

    private static List<Object> crossings() throws Exception {
        List<Object> rows = new ArrayList<>();
        List<String> blocks = List.of("LAVA", "WATER", "FIRE", "POWDER_SNOW");
        for (String first : blocks) for (String second : blocks) {
            for (int step : new int[]{0, 1}) for (int start : new int[]{-20, -1, 12}) {
                SurvivalReference.damage = 0;
                frozen = 12;
                call(player, "setRemainingFireTicks", start);
                TreeEffectReference.setField(level, "world.level.Level", "random", call(NativeAccess.type("util.RandomSource"), "create", 42L));
                Object effects = NativeAccess.make("world.entity.InsideBlockEffectApplier$StepBasedCollector");
                collect(effects, first, 0);
                collect(effects, second, step);
                call(effects, "applyAndClear", player);
                rows.add(List.of(first, second, step, start, call(player, "getRemainingFireTicks"), frozen, SurvivalReference.damage));
            }
        }
        return rows;
    }

    private static Map<String,Object> contact() throws Exception {
        Map<String,Object> result = new TreeMap<>();
        SurvivalReference.health = 20;
        for (String block : List.of("CACTUS", "FIRE", "SOUL_FIRE", "CAMPFIRE", "SOUL_CAMPFIRE")) {
            Object state = TreeReference.state(block);
            result.put(block, inside(state));
            if (block.endsWith("CAMPFIRE")) {
                result.put(block + "_OFF", inside(call(state, "setValue", field("world.level.block.CampfireBlock", "LIT"), false)));
            }
        }
        SurvivalReference.damage = 0;
        call(player, "lavaHurt");
        result.put("LAVA", SurvivalReference.damage);
        Object magma = TreeReference.state("MAGMA_BLOCK");
        for (boolean crouch : List.of(false, true)) {
            shift = crouch;
            SurvivalReference.damage = 0;
            call(call(magma, "getBlock"), "stepOn", level, pos, magma, player);
            result.put("MAGMA_" + crouch, SurvivalReference.damage);
        }
        shift = false;
        List<Object> bushes = new ArrayList<>();
        for (int age = 0; age < 4; age++) {
            Object bush = call(TreeReference.state("SWEET_BERRY_BUSH"), "setValue", field("world.level.block.SweetBerryBushBlock", "AGE"), age);
            for (double speed : new double[]{0, 0.003, 0.003f, -0.01, 0.1}) {
                movement = NativeAccess.make("world.phys.Vec3", speed, 0.5, 0.0);
                bushes.add(List.of(age, speed, inside(bush)));
            }
        }
        result.put("bushes", bushes);
        return result;
    }

    private static Map<String,Object> damageTypes() throws Exception {
        Map<String,Object> rows = new TreeMap<>();
        for (String name : List.of("drown", "lava", "inFire", "onFire", "campfire", "inWall", "cactus", "hotFloor", "freeze", "sweetBerryBush")) {
            Object source = call(call(player, "damageSources"), name);
            rows.put(name, List.of(call(source, "getFoodExhaustion"), call(source, "is", field("tags.DamageTypeTags", "IS_FIRE"))));
            SurvivalReference.packet(name, "ClientboundDamageEventPacket", player, source);
        }
        SurvivalReference.packet("DROWN_PARTICLES", "ClientboundEntityEventPacket", player, field("world.entity.EntityEvent", "DROWN_PARTICLES"));
        for (int ticks : new int[]{0, 139, 140}) {
            Object entry = call(NativeAccess.type("network.syncher.SynchedEntityData$DataValue"), "create",
                field("world.entity.Entity", "DATA_TICKS_FROZEN"), ticks);
            SurvivalReference.packet("frozen_" + ticks, "ClientboundSetEntityDataPacket", 392, List.of(entry));
        }
        return rows;
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(Inputs.class);
        level = SurvivalReference.level;
        player = SurvivalReference.player;
        pos = field("core.BlockPos", "ZERO");
        movement = field("world.phys.Vec3", "ZERO");
        Map<String,Object> data = new TreeMap<>();
        data.put("timers", timers());
        data.put("contact", contact());
        data.put("crossings", crossings());
        data.put("damage", damageTypes());
        data.put("packets", SurvivalReference.packets);
        data.put("heights", heights(args[0].equals("26.3")));
        data.put("states", states());
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
