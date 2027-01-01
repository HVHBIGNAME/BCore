import java.io.*;
import java.util.*;

/** Exercise the native dropped-item save, motion, merge and packet codecs. The
 * floor is flat and dry. Fluid impulses are measured separately without flow. */
public final class ItemDropReference {
    private static final String DROP = "world.entity.item.ItemEntity";
    private static final String STORAGE = "world.level.storage.";
    private static Object problems, level, border, air, server, chunk;
    static Object floor;
    static List<Object> nearby = List.of();
    static final Map<Integer, Object> strip = new HashMap<>(); // x → state at y=65
    static final Map<TreeReference.Pos, Object> cells = new LinkedHashMap<>();
    static final List<List<Object>> sounds = new ArrayList<>();
    static final List<Object> spawned = new ArrayList<>();
    private static List<Double> searchBox;
    static int searches;

    public static final class LevelInputs {
        private static int nextId = 400;
        public static int getNextEntityId() { return nextId++; }
        public static boolean addFreshEntity(Object entity) { return spawned.add(entity); }
        public static Object getServer() { return server; }
        public static void gameEvent(Object event, Object position, Object context) {}
        public static void playSound(Object source, double x, double y, double z,
                                     Object sound, Object channel, float volume, float pitch) {
            sounds.add(List.of(sound, channel, x, y, z, volume, pitch));
        }
        public static void addParticle(Object particle, double x, double y, double z,
                                       double dx, double dy, double dz) {}
        // Keep the test strip intact when a burning item touches powder snow.
        public static boolean destroyBlock(Object pos, boolean drops, Object source, int limit) { return false; }
        public static int getMinY() { return -64; }
        public static int getHeight() { return 384; }
        public static Object getWorldBorder() { return border; }
        public static Object getChunkForCollisions(int x, int z) { return level; }
        public static Object getChunk(int x, int z, Object status, boolean create) {
            if (create) throw new AssertionError("fixture cannot generate chunks");
            return chunk;
        }
        public static Object getEntityCollisions(Object entity, Object box) { return List.of(); }
        public static boolean hasChunkAt(Object pos) { return true; }
        public static boolean hasChunksAt(int a, int b, int c, int d) { return true; }
        public static boolean isLoaded(Object pos) { return true; }
        public static boolean isRainingAt(Object pos) { return false; }
        public static Object getBlockState(Object pos) throws Exception {
            return stateAt((int)call(pos, "getX"), (int)call(pos, "getY"), (int)call(pos, "getZ"));
        }
        public static Object getFluidState(Object pos) throws Exception { return call(getBlockState(pos), "getFluidState"); }
        public static Object getEntitiesOfClass(Object type, Object bounds, Object filter) throws Exception {
            if (type != NativeAccess.type(DROP)) throw new IllegalArgumentException(type.toString());
            searches++;
            searchBox = new ArrayList<>();
            for (String field : List.of("minX", "minY", "minZ", "maxX", "maxY", "maxZ")) {
                searchBox.add((double)NativeAccess.field(bounds, field));
            }
            return nearby;
        }
    }

    private static Object stateAt(int x, int y, int z) {
        if (!cells.isEmpty()) {
            Object override = cells.get(new TreeReference.Pos(x, y, z));
            if (override != null) return override;
        }
        if (y < 65) return floor;
        return y == 65 ? strip.getOrDefault(x, air) : air;
    }

    public static final class FluidSection {
        public static boolean hasFluid() { return true; }
    }

    public static final class FluidChunk {
        public static int getMinY() { return -64; }
        public static int getHeight() { return 384; }
        public static Object getBlockState(Object pos) throws Exception { return LevelInputs.getBlockState(pos); }
        public static Object getFluidState(Object pos) throws Exception { return LevelInputs.getFluidState(pos); }
        public static Object getFluidState(int x, int y, int z) throws Exception {
            return call(stateAt(x, y, z), "getFluidState");
        }
    }

    private static Object call(Object target, String name, Object... args) throws Exception {
        return NativeAccess.call(target, name, args);
    }

    static Object entity(int n, String item, int count, int age, int delay) throws Exception {
        Object stack = NativeAccess.make("world.item.ItemStack", NativeAccess.constant("world.item.Items", item), count);
        if (item.equals("IRON_PICKAXE")) call(stack, "setDamageValue", 41);
        Object drop = NativeAccess.make(DROP, level, -0.5, 65.25, 2.5, stack, 0.125, 0.2, -0.25);
        call(drop, "setUUID", new UUID(0x123456789abc4defL, 0x8123456789abcd00L + n));
        call(drop, "setRot", 0f, 0f);
        TreeEffectReference.setField(drop, DROP, "age", age);
        if (delay < 0) call(drop, "setDefaultPickUpDelay");
        else call(drop, "setPickUpDelay", delay);
        return drop;
    }

    private static Object save(Object drop) throws Exception {
        Object output = call(NativeAccess.type(STORAGE + "TagValueOutput"), "createWithContext", problems,
            SurvivalReference.registries);
        if (!(boolean)call(drop, "save", output)) throw new IllegalStateException("native save was refused");
        return call(output, "buildResult");
    }

    static String roundTrip(Object drop) throws Exception {
        Object tag = save(drop);
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        Class<?> io = NativeAccess.type("nbt.NbtIo");
        call(io, "writeCompressed", tag, bytes);
        Object quota = call(NativeAccess.type("nbt.NbtAccounter"), "create", 2_097_152L);
        Object loaded = call(io, "readCompressed", new ByteArrayInputStream(bytes.toByteArray()), quota);
        Object input = call(NativeAccess.type(STORAGE + "TagValueInput"), "create", problems,
            SurvivalReference.registries, loaded);
        Object other = NativeAccess.make(DROP, NativeAccess.constant("world.entity.EntityTypes", "ITEM"), level);
        call(other, "load", input);
        Object after = save(other);
        if (!tag.equals(after)) throw new IllegalStateException("reload differs: " + tag + " vs " + after);
        bytes.reset();
        call(io, "write", tag, new DataOutputStream(bytes));
        return HexFormat.of().formatHex(bytes.toByteArray());
    }

    private static List<Object> state(Object entity) throws Exception {
        return List.of(call(entity, "isAlive"), call(call(entity, "getItem"), "getCount"),
            call(entity, "getAge"), NativeAccess.field(entity, "pickupDelay"));
    }

    private static List<Object> merge(String left, int count, String right, int other) throws Exception {
        Object a = entity(1, left, count, 205, 8);
        Object b = entity(2, right, other, 130, 32);
        Object same = call(NativeAccess.type(DROP), "areMergable", call(a, "getItem"), call(b, "getItem"));
        Object first = call(a, "isMergable"), second = call(b, "isMergable");
        if ((boolean)first && (boolean)second) call(a, "tryToMerge", b);
        return List.of(left, count, right, other, first, second, same, state(a), state(b));
    }

    private static List<Object> tickMerge() throws Exception {
        floor = TreeReference.state("STONE");
        List<Object> rows = new ArrayList<>();
        for (int first : new int[]{1, 3, 8, 61, 63, 64}) {
            for (int age : new int[]{1, 205, 5999}) {
                Object a = entity(1, "BREAD", first, age, 8);
                Object b = entity(2, "BREAD", 3, 130, 2);
                nearby = List.of(b);
                TreeEffectReference.setField(a, "world.entity.Entity", "tickCount", 40);
                call(a, "setOldPosAndRot");
                searches = 0;
                call(a, "tick");
                rows.add(List.of(first, age, searches, state(a), state(b)));
            }
        }
        nearby = List.of();
        return rows;
    }

    private static List<Object> motion(String support, boolean moving, int id) throws Exception {
        floor = blockState(support);
        nearby = List.of();
        Object drop = entity(1, "BREAD", 3, 7, 10);
        call(drop, "setId", id);
        if (!moving) {
            call(drop, "setPos", -0.5, 65., 2.5);
            call(drop, "setDeltaMovement", 0., 0., 0.);
            call(drop, "setOnGround", true);
        }
        List<Object> rows = new ArrayList<>();
        for (int tick = 1; tick <= 90; tick++) {
            TreeEffectReference.setField(drop, "world.entity.Entity", "tickCount", tick);
            call(drop, "setOldPosAndRot");
            searches = 0;
            call(drop, "tick");
            Object v = call(drop, "getDeltaMovement");
            rows.add(List.of(call(drop, "getX"), call(drop, "getY"), call(drop, "getZ"),
                call(v, "x"), call(v, "y"), call(v, "z"), call(drop, "onGround"),
                call(drop, "getAge"), NativeAccess.field(drop, "pickupDelay"), searches,
                NativeAccess.field(drop, "fallDistance"), call(drop, "getRemainingFireTicks")));
        }
        return rows;
    }

    private static List<Object> fluid(String kind) throws Exception {
        Object drop = entity(1, "BREAD", 1, 5, 10);
        List<Object> rows = new ArrayList<>();
        for (double y : new double[]{-1.25, -0.01, 0., 0.059, 0.06, 0.061, 0.2}) {
            call(drop, "setDeltaMovement", 0.125, y, -0.25);
            call(drop, kind);
            Object vector = call(drop, "getDeltaMovement");
            rows.add(List.of(y, call(vector, "x"), call(vector, "y"), call(vector, "z")));
        }
        return rows;
    }

    static Object blockState(String name) throws Exception {
        Object blocks = NativeAccess.constant("core.registries.BuiltInRegistries", "BLOCK");
        Object key = call(NativeAccess.type("resources.Identifier"), "withDefaultNamespace", name.toLowerCase(Locale.ROOT));
        Object holder = ((Optional<?>)call(blocks, "get", key)).orElseThrow();
        return call(call(holder, "value"), "defaultBlockState");
    }

    private static List<Object> speedFactors() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String name : List.of("HONEY_BLOCK", "SOUL_SAND")) {
            floor = blockState(name);
            for (double y : new double[]{65., 65.125, 65.499, 65.5, 65.51, 65.999, 66., 66.1, 67.}) {
                Object drop = entity(1, "BREAD", 2, 14, 8);
                call(drop, "setPos", -0.5, y, 2.5);
                call(drop, "setDeltaMovement", 0.125, 0.04, -0.25);
                call(drop, "setOldPosAndRot");
                call(drop, "tick");
                Object v = call(drop, "getDeltaMovement");
                rows.add(List.of(name, y, call(v, "x"), call(v, "y"), call(v, "z")));
            }
        }
        return rows;
    }

    static void enableFluids() throws Exception {
        Object section = SurvivalReference.fixture("world.level.chunk.LevelChunkSection", List.of(), FluidSection.class);
        chunk = SurvivalReference.fixture("world.level.chunk.LevelChunk", List.of(), FluidChunk.class);
        Object[] sections = (Object[])java.lang.reflect.Array.newInstance(NativeAccess.type("world.level.chunk.LevelChunkSection"), 24);
        Arrays.fill(sections, section);
        TreeEffectReference.setField(chunk, "world.level.chunk.ChunkAccess", "sections", sections);
    }

    // A still, level sheet. Measure the native fluid depth before displacement.
    private static List<Object> depths() throws Exception {
        List<Object> rows = new ArrayList<>();
        enableFluids();
        float height = (float)NativeAccess.constant(DROP, "FLOAT_HEIGHT");
        for (String name : List.of("WATER", "LAVA")) {
            floor = blockState(name);
            Object tag = NativeAccess.constant("tags.FluidTags", name);
            double surface = 64. + (float)call(call(floor, "getFluidState"), "getOwnHeight");
            double threshold = surface - height;
            for (double y : new double[]{65., surface, surface-0.0005, surface-0.01, surface-0.1,
                    Math.nextUp(threshold), threshold, Math.nextDown(threshold), surface-0.11,
                    surface-0.12, surface-0.21, surface-0.25, surface-0.5, 64.}) {
                Object drop = entity(1, "BREAD", 2, 16, 0);
                call(drop, "setPos", -0.5, y, 2.5);
                Object fluid = NativeAccess.field(drop, "fluidInteraction");
                call(fluid, "update", drop, false);
                double h = (double)call(drop, "getFluidHeight", tag);
                call(drop, "setOldPosAndRot");
                call(drop, "tick");
                Object v = call(drop, "getDeltaMovement");
                rows.add(List.of(name, y, h, call(drop, "getX"), call(drop, "getY"), call(drop, "getZ"),
                    call(v, "x"), call(v, "y"), call(v, "z")));
            }
        }
        chunk = null;
        return rows;
    }

    private static List<Object> packets() throws Exception {
        String lp = "network.LpVec3";
        double min = (double)NativeAccess.constant(lp, "ABS_MIN_VALUE");
        double max = (double)NativeAccess.constant(lp, "ABS_MAX_VALUE");
        List<Object> samples = new ArrayList<>();
        for (double x : new double[]{0., Math.nextDown(min), min, Math.nextUp(min), 0.001, 0.125,
                0.5, 0.99, 1., 1.00001, 1.99, 2., 2.1, 3., 3.125, 4., 8.5, -0.34, -5.1,
                719.875, -1.e6, max, -max - 1}) {
            samples.add(new double[]{x, -x * 0.5, x * 0.25});
        }
        samples.addAll(List.of(new double[]{0., 0.2, 0.}, new double[]{0.125, 0.2, -0.25},
            new double[]{0., 0., -1.}, new double[]{0., -1.96, 0.}, new double[]{0.03, 0., 0.45}));
        int id = 513;
        for (Object sample : samples) {
            double[] v = (double[])sample;
            Object pos = NativeAccess.make("world.phys.Vec3", -0.5, 65.25, 2.5);
            Object velocity = NativeAccess.make("world.phys.Vec3", v[0], v[1], v[2]);
            Object pose = NativeAccess.make("world.entity.PositionMoveRotation", pos, velocity, 0f, 0f);
            SurvivalReference.packet("spawn_" + id, "ClientboundAddEntityPacket", id, new UUID(0, id),
                -0.5, 65.25, 2.5, 0f, 0f, NativeAccess.constant("world.entity.EntityTypes", "ITEM"), 0, velocity, 0.0);
            SurvivalReference.packet("move_" + id, "ClientboundTeleportEntityPacket", id, pose, Set.of(), true);
            id++;
        }
        return samples;
    }

    private static List<Object> impacts() throws Exception {
        List<Object> results = new ArrayList<>();
        for (String block : List.of("STONE", "SLIME_BLOCK", "WHITE_BED")) {
            floor = blockState(block);
            Object shape = call(floor, "getCollisionShape", level, NativeAccess.constant("core.BlockPos", "ZERO"));
            double top = 64. + (double)call(shape, "max", NativeAccess.constant("core.Direction$Axis", "Y"));
            for (double speed : new double[]{0.005, 0.01, 0.025, 0.03, 0.03999, Math.nextDown(0.04),
                    0.04, Math.nextUp(0.04), 0.04001, 0.045, 0.04999, 0.05,
                    0.05001, 0.06, 0.0625, 0.07, 0.08, 0.1, 0.125, 0.16, 0.5, 1.95}) {
                for (double part : new double[]{0., 0.125, 0.5, 0.999}) {
                    Object drop = entity(1, "BREAD", 3, 9, 7);
                    call(drop, "setPos", 0.5, top + speed * part, 0.5);
                    call(drop, "setDeltaMovement", 0.05, 0.04 - speed, 0.);
                    call(drop, "setOldPosAndRot");
                    call(drop, "tick");
                    Object v = call(drop, "getDeltaMovement");
                    results.add(List.of(block, top, speed, part, call(drop, "getY"), call(v, "x"),
                        call(v, "y"), call(drop, "onGround")));
                }
            }
        }
        return results;
    }

    static void bootstrap() throws Exception { bootstrap(null); }

    static void bootstrap(Class<?> playerInputs) throws Exception {
        bootstrap(playerInputs, null);
    }

    static void bootstrap(Class<?> playerInputs, Class<?> serverInputs) throws Exception {
        SurvivalReference.bootstrap(playerInputs, LevelInputs.class);
        level = SurvivalReference.level;
        Object environment = call(NativeAccess.type("world.attribute.EnvironmentAttributeSystem"), "builder");
        TreeEffectReference.setField(level, "server.level.ServerLevel", "environmentAttributes", call(environment, "build"));
        String type = "server.dedicated.DedicatedServer";
        server = serverInputs == null ? TreeEffectReference.allocate(NativeAccess.type(type))
            : SurvivalReference.fixture(type, List.of("registryAccess", "getGameRules"), serverInputs);
        TreeEffectReference.setField(server, "server.MinecraftServer", "debugSubscribers",
            NativeAccess.make("util.debug.ServerDebugSubscribers", server));
        border = NativeAccess.make("world.level.border.WorldBorder");
        air = TreeReference.state("AIR");
        floor = TreeReference.state("STONE");
        TreeEffectReference.setField(level, "world.level.Level", "random", call(NativeAccess.type("util.RandomSource"), "create", 42L));
        problems = NativeAccess.make("util.ProblemReporter$Collector");
    }

    static void checkProblems() throws Exception {
        if (!(boolean)call(problems, "isEmpty")) throw new IllegalStateException(call(problems, "getReport").toString());
    }

    public static void main(String[] args) throws Exception {
        bootstrap();
        Map<String,Object> data = new TreeMap<>();
        for (String key : List.of("DEFAULT_AGE", "DEFAULT_PICKUP_DELAY", "DEFAULT_HEALTH", "LIFETIME", "EYE_HEIGHT", "FLOAT_HEIGHT")) {
            data.put(key, NativeAccess.constant(DROP, key));
        }
        data.put("saves", List.of(
            roundTrip(entity(1, "DIRT", 1, 0, -1)),
            roundTrip(entity(2, "EGG", 16, 0, 40)),
            roundTrip(entity(3, "IRON_PICKAXE", 1, 321, 3)),
            roundTrip(entity(4, "BREAD", 13, 5999, 0))));
        List<Object> cases = new ArrayList<>();
        for (String item : List.of("BREAD", "EGG")) {
            int max = item.equals("BREAD") ? 64 : 16;
            for (int count : new int[]{1, 2, max/2, max - 1, max}) {
                for (int other : new int[]{1, 2, max/2, max - 1, max}) {
                    cases.add(merge(item, count, item, other));
                }
            }
        }
        cases.add(merge("BREAD", 2, "DIRT", 2));
        cases.add(merge("IRON_PICKAXE", 1, "IRON_PICKAXE", 1));
        data.put("merge", cases);
        Object item = entity(1, "BREAD", 7, 51, 2);
        nearby = List.of(entity(2, "BREAD", 3, 239, 6));
        call(item, "mergeWithNeighbours");
        data.put("search", searchBox);
        data.put("neighbors", List.of(state(item), state(nearby.get(0))));
        data.put("tick_merge", tickMerge());
        Map<String,Float> friction = new TreeMap<>(), speed = new TreeMap<>();
        Map<String,Double> bounce = new TreeMap<>();
        Object blocks = NativeAccess.constant("core.registries.BuiltInRegistries", "BLOCK");
        for (Object block : (Iterable<?>)blocks) {
            String name = call(blocks, "getKey", block).toString();
            float value = (float)call(block, "getFriction");
            if (value != 0.6f) friction.put(name, value);
            float factor = (float)call(block, "getSpeedFactor");
            if (factor != 1f) speed.put(name, factor);
            double coefficient = (double)call(item, "getBlockBounciness", block);
            if (coefficient != 0.) bounce.put(name, coefficient);
        }
        data.put("friction_exceptions", friction);
        data.put("speed_exceptions", speed);
        data.put("bounce", bounce);
        Map<String, Object> paths = new TreeMap<>();
        for (String block : List.of("STONE", "ICE", "BLUE_ICE", "SLIME_BLOCK", "AIR", "HONEY_BLOCK", "SOUL_SAND")) {
            paths.put(block, motion(block, true, 514));
        }
        for (int id = 512; id < 516; id++) paths.put("rest_" + id, motion("STONE", false, id));
        data.put("motion", paths);
        data.put("speed_factors", speedFactors());
        data.put("water", fluid("setUnderwaterMovement"));
        data.put("lava", fluid("setUnderLavaMovement"));
        data.put("depths", depths());
        data.put("impacts", impacts());
        data.put("velocities", packets());
        data.put("packets", SurvivalReference.packets);
        Map<String, Object> encoding = new TreeMap<>();
        for (String name : List.of("DATA_BITS", "DATA_BITS_MASK", "MAX_QUANTIZED_VALUE", "SCALE_BITS", "SCALE_BITS_MASK",
                "CONTINUATION_FLAG", "X_OFFSET", "Y_OFFSET", "Z_OFFSET", "ABS_MAX_VALUE", "ABS_MIN_VALUE")) {
            encoding.put(name, NativeAccess.constant("network.LpVec3", name));
        }
        data.put("vector", encoding);
        checkProblems();
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
