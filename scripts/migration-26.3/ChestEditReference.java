import java.util.*;

/** Query real placement contexts, adjacent state changes and container removal. */
public final class ChestEditReference {
    private static final String CHEST = "world.level.block.ChestBlock";
    private static final String DIRECTION = "core.Direction";
    private static final String BUILTINS = "core.registries.BuiltInRegistries";
    private static final List<String> kinds = List.of("CHEST", "TRAPPED_CHEST");
    private static final List<String> horizontal = List.of("NORTH", "EAST", "SOUTH", "WEST");
    private static final List<Object> states = new ArrayList<>();
    private static final Map<Object, Object> cells = new HashMap<>();
    private static final List<Object> drops = new ArrayList<>();
    private static final List<Object> events = new ArrayList<>();
    private static Object level, player, server, center, air, random, entity, converted;
    private static boolean secondary;
    private static int scheduled;

    public static final class PlayerInputs {
        public static boolean isSecondaryUseActive() { return secondary; }
        public static boolean isCreative() { return false; }
        public static boolean isSpectator() { return false; }
        public static boolean hasInfiniteMaterials() { return false; }
    }

    public static final class LightInputs {
        public static void updateSectionStatus(Object section, boolean empty) {}
        public static void checkBlock(Object pos) {}
    }

    public static final class LevelInputs {
        private static int nextId = 400;
        public static int getNextEntityId() { return nextId++; }
        public static Object getServer() { return server; }
        public static int getMinY() { return -64; }
        public static int getHeight() { return 384; }
        public static Object getBlockState(Object p) throws Exception {
            return converted == null ? cells.getOrDefault(p, air) : call(converted, "getBlockState", p);
        }
        public static Object getFluidState(Object p) throws Exception { return call(getBlockState(p), "getFluidState"); }
        public static Object getBlockEntity(Object p) throws Exception {
            if (converted != null) return call(converted, "getBlockEntity", p);
            return center.equals(p) ? entity : null;
        }
        public static void removeBlockEntity(Object p) throws Exception { call(converted, "removeBlockEntity", p); }
        public static void onBlockEntityAdded(Object be) {}
        public static void updateNeighborsAt(Object pos, Object block) {}
        public static void updateNeighborsAt(Object pos, Object block, Object orientation) {}
        public static Object getEntitiesOfClass(Object type, Object box) { return List.of(); }
        public static Object getEntitiesOfClass(Object type, Object box, Object predicate) { return List.of(); }
        public static boolean isUnobstructed(Object state, Object pos, Object context) { return true; }
        public static boolean setBlock(Object pos, Object state, int flags) throws Exception {
            if (!pos.equals(center)) throw new AssertionError(pos);
            cells.put(pos, state);
            entity = call(call(state, "getBlock"), "newBlockEntity", center, state);
            call(entity, "setLevel", level);
            return true;
        }
        public static void playSound(Object source, Object pos, Object sound, Object channel,
                                     float volume, float pitch) throws Exception {
            if (!pos.equals(center)) throw new AssertionError(pos);
            events.add(List.of("place", call(field(BUILTINS, "SOUND_EVENT"), "getKey", sound).toString(),
                channel.toString(), volume, pitch));
            SurvivalReference.packet("place_" + index(cells.get(center)), "ClientboundSoundPacket",
                call(field(BUILTINS, "SOUND_EVENT"), "wrapAsHolder", sound), channel,
                -16.5, 65.5, 32.5, volume, pitch, -42L);
        }
        public static void levelEvent(Object source, int code, Object pos, int data) throws Exception {
            int id = index(cells.get(pos));
            if (source != player || !center.equals(pos) || data != (int)call(NativeAccess.type("world.level.block.Block"),
                    "getId", states.get(id))) throw new AssertionError(List.of(code, pos, data));
            events.add(List.of("break", code, id));
            SurvivalReference.packet("break_" + id, "ClientboundLevelEventPacket", code, pos, data, false);
        }
        public static void scheduleTick(Object pos, Object type, int delay) throws Exception {
            if (!center.equals(pos) || type != field("world.level.material.Fluids", "WATER") || delay != 5) {
                throw new AssertionError(List.of(pos, type, delay));
            }
            scheduled++;
        }
        public static void blockEntityChanged(Object pos) {}
        public static void updateNeighbourForOutputSignal(Object pos, Object block) {}
        public static void gameEvent(Object event, Object pos, Object context) {}
        public static boolean addFreshEntity(Object drop) throws Exception {
            Object item = call(drop, "getItem"), motion = call(drop, "getDeltaMovement");
            String key = call(field(BUILTINS, "ITEM"), "getKey", call(item, "getItem")).toString();
            drops.add(List.of(key, call(item, "getCount"), call(item, "getDamageValue"),
                call(drop, "getX"), call(drop, "getY"), call(drop, "getZ"),
                call(motion, "x"), call(motion, "y"), call(motion, "z"),
                call(drop, "getAge"), NativeAccess.field(drop, "pickupDelay")));
            return true;
        }
    }

    private static Object call(Object on, String method, Object... args) throws Exception {
        return NativeAccess.call(on, method, args);
    }

    private static Object field(String owner, String name) throws Exception {
        return NativeAccess.constant(owner, name);
    }

    private static void seed(long value) throws Exception {
        random = call(NativeAccess.type("util.RandomSource"), "create", value);
        TreeEffectReference.setField(level, "world.level.Level", "random", random);
    }

    private static Object stack(String key, int n) throws Exception {
        return NativeAccess.make("world.item.ItemStack", field("world.item.Items", key), n);
    }

    private static Object chest(String kind, String facing, String type, boolean wet) throws Exception {
        Object s = call(TreeReference.state(kind), "setValue", field(CHEST, "FACING"), field(DIRECTION, facing));
        s = call(s, "setValue", field(CHEST, "TYPE"), field("world.level.block.state.properties.ChestType", type));
        return call(s, "setValue", field(CHEST, "WATERLOGGED"), wet);
    }

    private static int index(Object state) {
        int i = states.indexOf(state);
        if (i < 0) throw new AssertionError(state);
        return i;
    }

    private static void catalog(Map<String, Object> data) throws Exception {
        states.add(air);
        states.add(TreeReference.state("WATER"));
        states.add(call(states.get(1), "setValue", field("world.level.block.LiquidBlock", "LEVEL"), 1));
        states.add(TreeReference.state("LAVA"));
        states.add(TreeReference.state("STONE"));
        List<Object> rules = new ArrayList<>();
        for (String kind : kinds) for (String facing : horizontal) for (String type : List.of("SINGLE", "LEFT", "RIGHT")) {
            for (boolean wet : new boolean[]{false, true}) {
                Object state = chest(kind, facing, type, wet);
                states.add(state);
                Object fluid = call(call(state, "getFluidState"), "createLegacyBlock");
                rules.add(List.of(kind, facing, type, wet, call(state, "getDestroySpeed", level, center),
                    call(state, "requiresCorrectToolForDrops"), index(fluid)));
            }
        }
        List<Integer> ids = new ArrayList<>();
        for (Object s : states) {
            ids.add((int)call(NativeAccess.type("world.level.block.Block"), "getId", s));
            SurvivalReference.packet("state_" + index(s), "ClientboundBlockUpdatePacket", center, s);
        }
        data.put("states", rules);
        data.put("ids", ids);
        data.put("packets", SurvivalReference.packets);
        List<Integer> order = new ArrayList<>();
        for (Object face : (Object[])field("world.level.block.state.BlockBehaviour", "UPDATE_SHAPE_ORDER")) {
            order.add(((Enum<?>)face).ordinal());
        }
        data.put("update_order", order);
    }

    private static List<Object> place(int item, float yaw, Object face, boolean shift,
                                      int target, Map<String, Object> neighbors) throws Exception {
        cells.clear();
        cells.put(center, states.get(target));
        for (var entry : neighbors.entrySet()) {
            cells.put(call(center, "relative", field(DIRECTION, entry.getKey())), entry.getValue());
        }
        Object clicked = call(center, "relative", call(face, "getOpposite"));
        cells.putIfAbsent(clicked, states.get(4));
        secondary = shift;
        call(player, "setYRot", yaw);
        Object hit = NativeAccess.make("world.phys.BlockHitResult",
            call(NativeAccess.type("world.phys.Vec3"), "atCenterOf", clicked), face, clicked, false);
        Object context = NativeAccess.make("world.item.context.BlockPlaceContext", player,
            field("world.InteractionHand", "MAIN_HAND"), stack(kinds.get(item), 1), hit);
        if (!center.equals(call(context, "getClickedPos")) || !(boolean)call(context, "canPlace")) {
            throw new AssertionError("invalid target: " + target);
        }
        Object block = field("world.level.block.Blocks", kinds.get(item));
        Object result = call(block, "getStateForPlacement", context);
        List<Integer> around = new ArrayList<>();
        for (String dir : horizontal) {
            around.add(index(LevelInputs.getBlockState(call(center, "relative", field(DIRECTION, dir)))));
        }
        return List.of(item, yaw, ((Enum<?>)face).ordinal(), shift, target, around, index(result));
    }

    private static List<Object> placements() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (int i = 0; i < kinds.size(); i++) {
            String kind = kinds.get(i);
            for (int rot = 0; rot < 4; rot++) {
                String facing = horizontal.get(rot), cw = horizontal.get((rot + 1) % 4), ccw = horizontal.get((rot + 3) % 4);
                Object single = chest(kind, facing, "SINGLE", false);
                Object other = chest(kinds.get(1 - i), facing, "SINGLE", false);
                List<Map<String, Object>> layouts = List.of(Map.of(), Map.of(cw, single), Map.of(ccw, single),
                    Map.of(ccw, single, cw, single), Map.of(cw, other, ccw, single), Map.of(ccw, other),
                    Map.of(cw, chest(kind, facing, "LEFT", false)), Map.of(ccw, chest(kind, facing, "RIGHT", true)),
                    Map.of(cw, chest(kind, facing, "SINGLE", true)), Map.of(facing, chest(kind, cw, "SINGLE", true)),
                    Map.of(ccw, chest(kind, horizontal.get((rot + 2) % 4), "SINGLE", false)),
                    Map.of(cw, chest(kind, cw, "SINGLE", false), ccw, single));
                for (Object face : NativeAccess.type(DIRECTION).getEnumConstants()) for (boolean shift : new boolean[]{false, true}) {
                    for (var layout : layouts) rows.add(place(i, rot * 90f, face, shift, 0, layout));
                    for (int target : new int[]{1, 2, 3}) rows.add(place(i, rot * 90f, face, shift, target, Map.of(cw, single)));
                }
            }
            Object up = field(DIRECTION, "UP");
            for (int degrees = -495; degrees <= 495; degrees += 90) {
                for (float yaw : new float[]{Math.nextDown((float)degrees), degrees, Math.nextUp((float)degrees)}) {
                    rows.add(place(i, yaw, up, false, 0, Map.of()));
                }
            }
        }
        return rows;
    }

    private static List<Object> updates() throws Exception {
        List<Object> matrix = new ArrayList<>();
        for (Object state : states.subList(5, states.size())) {
            List<Object> byFace = new ArrayList<>();
            for (Object face : NativeAccess.type(DIRECTION).getEnumConstants()) {
                Object adjacent = call(center, "relative", face);
                List<Integer> row = new ArrayList<>();
                cells.clear();
                cells.put(center, state);
                for (Object neighbor : states) {
                    cells.put(adjacent, neighbor);
                    scheduled = 0;
                    Object after = call(state, "updateShape", level, level, center, face, adjacent, neighbor, random);
                    if (scheduled != ((boolean)call(state, "getValue", field(CHEST, "WATERLOGGED")) ? 1 : 0)) {
                        throw new AssertionError("water tick count " + scheduled);
                    }
                    row.add(index(after));
                }
                byFace.add(row);
            }
            matrix.add(byFace);
        }
        return matrix;
    }

    private static List<Object> remove(String kind, long value, boolean full) throws Exception {
        Object state = TreeReference.state(kind);
        cells.clear();
        cells.put(center, state);
        entity = call(call(state, "getBlock"), "newBlockEntity", center, state);
        call(entity, "setLevel", level);
        if (full) {
            call(entity, "setItem", 0, stack("BREAD", 64));
            call(entity, "setItem", 2, stack("EGG", 16));
            Object pick = stack("IRON_PICKAXE", 1);
            call(pick, "setDamageValue", 41);
            call(entity, "setItem", 5, pick);
            call(entity, "setItem", 26, stack("STONE", 31));
        }
        drops.clear();
        seed(value);
        call(entity, "preRemoveSideEffects", center, state);
        if (!(boolean)call(entity, "isEmpty")) throw new AssertionError("contents not released");
        return List.of(kind, Long.toString(value), full, List.copyOf(drops), call(random, "nextLong").toString());
    }

    private static void effects(String kind) throws Exception {
        cells.clear();
        Object below = call(center, "below");
        cells.put(below, states.get(4));
        Object hit = NativeAccess.make("world.phys.BlockHitResult", NativeAccess.make("world.phys.Vec3", -16.5, 65., 32.5),
            field(DIRECTION, "UP"), below, false);
        Object held = stack(kind, 3);
        // No player for the placement sound: avoid server-player advancement tracking.
        Object context = NativeAccess.make("world.item.context.BlockPlaceContext", level, null,
            field("world.InteractionHand", "MAIN_HAND"), held, hit);
        call(call(held, "getItem"), "place", context);
        if ((int)call(held, "getCount") != 2) throw new AssertionError("stack consumption");
        Object state = cells.get(center);
        call(call(state, "getBlock"), "playerWillDestroy", level, center, state, player);
    }

    private static List<Object> reward(String kind, long value) throws Exception {
        drops.clear();
        seed(value);
        call(NativeAccess.type("world.level.block.Block"), "popResource", level, center, stack(kind, 1));
        if (drops.size() != 1) throw new AssertionError(drops);
        List<?> row = (List<?>)drops.getFirst();
        // The item constructor also uses an independent source. Bound those draws
        // separately from the seeded level position and random continuation.
        if (Math.abs((double)row.get(6)) > 0.1 || Math.abs((double)row.get(8)) > 0.1) throw new AssertionError(row);
        return List.of(kind, Long.toString(value), row.subList(3, 6), row.get(7), row.get(10), call(random, "nextLong").toString());
    }

    private static List<Object> observe(Object proto, Object original) throws Exception {
        Object old = call(proto, "getBlockEntity", center);
        Object saved = call(proto, "getBlockEntityNbtForSaving", center, SurvivalReference.registries);
        int retained = -1;
        if (saved != null) {
            Object s = call(original, "getBlockState");
            Object copy = call(NativeAccess.type("world.level.block.entity.BlockEntity"), "loadStatic",
                center, s, saved, SurvivalReference.registries);
            retained = (int)call(call(copy, "getItem", 0), "getCount");
        }
        Object live = ((Map<?,?>)call(converted, "getBlockEntities")).get(center);
        int active = live == null ? -1 : (int)call(call(live, "getItem", 0), "getCount");
        return List.of(index(call(proto, "getBlockState", center)), index(call(converted, "getBlockState", center)),
            old == original, live == original, retained, active);
    }

    private static List<Object> retained(String kind, boolean pending, String status) throws Exception {
        Object factory = call(NativeAccess.type("world.level.chunk.PalettedContainerFactory"), "create", SurvivalReference.registries);
        TreeEffectReference.setField(level, "world.level.Level", "palettedContainerFactory", factory);
        Object proto = NativeAccess.make("world.level.chunk.ProtoChunk", NativeAccess.make("world.level.ChunkPos", -2, 2),
            field("world.level.chunk.UpgradeData", "EMPTY"), level, factory, null);
        call(proto, "setPersistedStatus", field("world.level.chunk.status.ChunkStatus", status));
        Object state = TreeReference.state(kind);
        call(proto, "setBlockState", center, state, 18);
        Object chest = call(call(state, "getBlock"), "newBlockEntity", center, state);
        call(chest, "setItem", 0, stack("BREAD", 13));
        if (pending) call(proto, "setBlockEntityNbt", call(chest, "saveWithFullMetadata", SurvivalReference.registries));
        else call(proto, "setBlockEntity", chest);
        converted = NativeAccess.make("world.level.chunk.LevelChunk", level, proto, null);
        call(converted, "setLoaded", true);
        Object original = call(converted, "getBlockEntity", center);
        List<Object> steps = new ArrayList<>();
        steps.add(observe(proto, original));
        call(original, "setItem", 0, stack("BREAD", 7));
        steps.add(observe(proto, original));
        drops.clear();
        call(converted, "setBlockState", center, air, 3);
        steps.add(observe(proto, original));
        call(converted, "setBlockState", center, state, 3);
        call(call(converted, "getBlockEntity", center), "setItem", 0, stack("BREAD", 3));
        steps.add(observe(proto, original));
        converted = null;
        if (drops.size() != 1 || !((List<?>)drops.getFirst()).get(1).equals(7)) throw new AssertionError(drops);
        return List.of(kind, pending, steps);
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(PlayerInputs.class, LevelInputs.class);
        level = SurvivalReference.level;
        player = SurvivalReference.player;
        Object chunks = TreeEffectReference.allocate(NativeAccess.type("server.level.ServerChunkCache"));
        Object light = SurvivalReference.fixture("server.level.ThreadedLevelLightEngine", List.of(), LightInputs.class);
        TreeEffectReference.setField(chunks, "server.level.ServerChunkCache", "lightEngine", light);
        TreeEffectReference.setField(level, "server.level.ServerLevel", "chunkSource", chunks);
        call(player, "setBoundingBox", NativeAccess.make("world.phys.AABB", -16.8, 65., 30.2, -16.2, 66.8, 30.8));
        Object environment = call(NativeAccess.type("world.attribute.EnvironmentAttributeSystem"), "builder");
        TreeEffectReference.setField(level, "server.level.ServerLevel", "environmentAttributes", call(environment, "build"));
        server = TreeEffectReference.allocate(NativeAccess.type("server.dedicated.DedicatedServer"));
        TreeEffectReference.setField(server, "server.MinecraftServer", "debugSubscribers",
            NativeAccess.make("util.debug.ServerDebugSubscribers", server));
        TreeEffectReference.setField(level, "server.level.ServerLevel", "debugSynchronizers",
            NativeAccess.make("util.debug.LevelDebugSynchronizers", level));
        seed(42);
        center = NativeAccess.make("core.BlockPos", -17, 65, 32);
        air = TreeReference.state("AIR");
        Map<String, Object> data = new TreeMap<>();
        catalog(data);
        data.put("placements", placements());
        data.put("updates", updates());
        List<Object> removals = new ArrayList<>();
        List<Object> rewards = new ArrayList<>();
        for (String kind : kinds) {
            effects(kind);
            for (long value : new long[]{0, 42, -42, 123456789, Long.MIN_VALUE + 12345}) {
                removals.add(remove(kind, value, false));
                removals.add(remove(kind, value, true));
                rewards.add(reward(kind, value));
            }
        }
        data.put("removals", removals);
        data.put("rewards", rewards);
        data.put("events", events);
        List<Object> histories = new ArrayList<>();
        for (String kind : kinds) for (boolean pending : new boolean[]{false, true}) {
            histories.add(retained(kind, pending, args[0].equals("26.3") ? "TERRAIN" : "CARVERS"));
        }
        data.put("retained", histories);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
