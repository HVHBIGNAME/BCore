import java.lang.constant.*;
import java.lang.invoke.*;
import java.lang.reflect.*;
import java.util.*;
import java.util.function.Consumer;

/** Exercise the server's player calculations with no network, scoreboard or live level.
 * Only the inputs and sinks listed in bootstrap() are supplied by the fixture. In
 * particular hurtServer records requested damage before armour or cooldowns.
 */
public final class SurvivalReference {
    private static final String PLAYER = "world.entity.player.Player";
    private static final String LEVEL = "server.level.ServerLevel";
    private static final String GAME = "network.protocol.game.";
    private static final String ATTR = "world.entity.ai.attributes.";
    private static final String COMPONENTS = "core.component.DataComponents";
    private static Object rules, difficulty;
    static Object level, player, registries;
    static float health, damage;
    private static boolean sprinting, airborne, suppressBounce;
    private static List<Object> landing;

    // Targets for the generated fixture overrides. The game classes require Java 25,
    // while the probes compile on JDK 21 without the game on the compiler classpath.
    public static Object getDifficulty() { return difficulty; }
    static void setDifficulty(String name) throws Exception { difficulty = field("world.Difficulty", name); }
    public static Object getGameRules() { return rules; }
    public static Object enabledFeatures() throws Exception { return field("world.flag.FeatureFlags", "VANILLA_SET"); }
    public static Object registryAccess() { return registries; }
    public static float getHealth() { return health; }
    public static void setHealth(float value) { health = Math.min(20f, Math.max(0f, value)); }
    public static boolean hurtServer(Object level, Object source, float amount) {
        damage += amount;
        return true;
    }
    public static void increaseScore(int amount) {}
    public static void awardStat(Object stat, int count) {}
    public static boolean onGround() { return !airborne; }
    public static boolean isSprinting() { return sprinting; }
    public static boolean isCrouching() { return false; }
    public static boolean isSwimming() { return false; }
    public static boolean isInWater() { return false; }
    public static boolean isEyeInFluid(Object fluid) { return false; }
    public static boolean onClimbable() { return false; }
    public static boolean isNoGravity() { return false; }
    public static boolean isSuppressingBounce() { return suppressBounce; }
    public static void playSound(Object event, float volume, float pitch) {}
    public static void broadcastEntityEvent(Object entity, byte event) {}
    public static void move(Object type, Object displacement) {}
    public static Object getBlockState(Object pos) throws Exception { return TreeReference.state("STONE"); }
    public static boolean causeFallDamage(double distance, float scale, Object source) throws Exception {
        landing = List.of(distance, scale, call(player, "calculateFallDamage", distance, scale));
        return true;
    }

    private static void code(Object target, String op, Object... args) throws Exception {
        NativeEntityLevel.api("java.lang.classfile.CodeBuilder", target, op, args);
    }

    private static MethodTypeDesc signature(Method m) {
        return MethodTypeDesc.ofDescriptor(MethodType.methodType(m.getReturnType(), m.getParameterTypes()).descriptorString());
    }

    private static Class<?>[] bridgeInputs(Method method) {
        Class<?>[] inputs = method.getParameterTypes();
        for (int i = 0; i < inputs.length; i++) if (!inputs[i].isPrimitive()) inputs[i] = Object.class;
        return inputs;
    }

    private static void override(Object builder, Method method, Class<?> inputsFrom) throws Exception {
        String name = method.getName();
        Class<?>[] inputs = bridgeInputs(method);
        Class<?> output = method.getReturnType();
        Method bridge = inputsFrom.getMethod(name, inputs);
        Consumer<Object> body = target -> {
            try {
                int slot = 1;
                for (Class<?> input : inputs) {
                    String op = input == double.class ? "dload" : input == float.class ? "fload" :
                        input.isPrimitive() ? "iload" : "aload";
                    code(target, op, slot);
                    slot += input == double.class ? 2 : 1;
                }
                code(target, "invokestatic", ClassDesc.of(inputsFrom.getName()), name, signature(bridge));
                if (!output.isPrimitive()) code(target, "checkcast", ClassDesc.of(output.getName()));
                code(target, output == void.class ? "return_" : output == float.class ? "freturn" :
                    output == boolean.class || output == int.class ? "ireturn" : "areturn");
            } catch (Exception error) { throw new IllegalStateException(error); }
        };
        NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withMethodBody", name,
            signature(method), Modifier.PUBLIC, body);
    }

    static Object fixture(String parent, List<String> methods, Class<?> extra) throws Exception {
        Class<?> base = NativeAccess.type(parent);
        Map<String, Class<?>> sources = new LinkedHashMap<>();
        for (String method : methods) sources.put(method, SurvivalReference.class);
        if (extra != null) for (Method method : extra.getDeclaredMethods()) {
            if (Modifier.isPublic(method.getModifiers()) && !method.getName().equals("main")) {
                sources.put(method.getName(), extra);
            }
        }
        Consumer<Object> build = builder -> {
            try {
                NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withFlags", Modifier.PUBLIC);
                NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withSuperclass", ClassDesc.of(base.getName()));
                for (String name : sources.keySet()) {
                    Class<?> source = sources.get(name);
                    boolean found = false;
                    for (Method target : base.getMethods()) {
                        if (!target.getName().equals(name) || target.isBridge()
                                || Modifier.isStatic(target.getModifiers()) || Modifier.isFinal(target.getModifiers())) continue;
                        // Block and fluid ticks, for example, have the same erased probe inputs.
                        if (Arrays.stream(source.getDeclaredMethods()).noneMatch(m -> m.getName().equals(name)
                                && Arrays.equals(m.getParameterTypes(), bridgeInputs(target)))) continue;
                        override(builder, target, source);
                        found = true;
                    }
                    if (!found) throw new NoSuchMethodException(parent + "." + name);
                }
            } catch (Exception error) { throw new IllegalStateException(error); }
        };
        Object api = NativeEntityLevel.api("java.lang.classfile.ClassFile", null, "of");
        byte[] bytes = (byte[]) NativeEntityLevel.api("java.lang.classfile.ClassFile", api, "build",
            ClassDesc.of("SurvivalProbe" + base.getSimpleName()), build);
        return TreeEffectReference.allocate(MethodHandles.lookup().defineClass(bytes));
    }

    private static Object call(Object target, String name, Object... args) throws Exception {
        return NativeAccess.call(target, name, args);
    }
    private static Object field(String owner, String name) throws Exception {
        return NativeAccess.constant(owner, name);
    }
    private static Object make(String owner, Object... args) throws Exception {
        return NativeAccess.make(owner, args);
    }

    static void bootstrap(Class<?> extraPlayerInputs) throws Exception {
        bootstrap(extraPlayerInputs, null);
    }

    static void bootstrap(Class<?> extraPlayerInputs, Class<?> levelInputs) throws Exception {
        call(NativeAccess.type("SharedConstants"), "tryDetectVersion");
        call(NativeAccess.type("server.Bootstrap"), "bootStrap");
        Method load = BlockActionReference.class.getDeclaredMethod("registries");
        load.setAccessible(true);
        registries = load.invoke(null);
        level = fixture(LEVEL, List.of("getGameRules", "getDifficulty", "getBlockState", "broadcastEntityEvent",
            "enabledFeatures", "registryAccess"), levelInputs);
        rules = make("world.level.gamerules.GameRules", field("world.flag.FeatureFlags", "VANILLA_SET"));
        difficulty = field("world.Difficulty", "NORMAL");
        TreeEffectReference.setField(level, "world.level.Level", "damageSources", make("world.damagesource.DamageSources", registries));
        player = fixture("server.level.ServerPlayer", List.of("getHealth", "setHealth", "hurtServer", "increaseScore",
            "awardStat", "onGround", "isSprinting", "isCrouching", "isSwimming", "isInWater", "isEyeInFluid", "onClimbable",
            "isNoGravity", "playSound", "move", "causeFallDamage", "isSuppressingBounce"), extraPlayerInputs);
        Object type = field("world.entity.EntityTypes", "PLAYER");
        TreeEffectReference.setField(player, "world.entity.Entity", "type", type);
        TreeEffectReference.setField(player, "world.entity.Entity", "level", level);
        TreeEffectReference.setField(player, "world.entity.Entity", "mainSupportingBlockPos", Optional.empty());
        TreeEffectReference.setField(player, "world.entity.Entity", "position", field("world.phys.Vec3", "ZERO"));
        TreeEffectReference.setField(player, "world.entity.Entity", "blockPosition", field("core.BlockPos", "ZERO"));
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "activeEffects", new HashMap<>());
        TreeEffectReference.setField(player, PLAYER, "abilities", make("world.entity.player.Abilities"));
        Object attributes = call(NativeAccess.type(ATTR + "DefaultAttributes"), "getSupplier", type);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "attributes", make(ATTR + "AttributeMap", attributes));
        call(player, "setId", 392);
        if ((float) call(player, "getMaxHealth") != 20f) throw new AssertionError("player health");
    }

    static Object reset(float hp, int food, float saturation, float exhaustion) throws Exception {
        health = hp;
        damage = 0f;
        Object data = make("world.food.FoodData");
        call(data, "setFoodLevel", food);
        call(data, "setSaturation", saturation);
        call(data, "addExhaustion", exhaustion);
        TreeEffectReference.setField(player, PLAYER, "foodData", data);
        return data;
    }

    static List<Object> snapshot(Object food) throws Exception {
        return List.of(health, call(food, "getFoodLevel"), call(food, "getSaturationLevel"),
            NativeAccess.field(food, "exhaustionLevel"), NativeAccess.field(food, "tickTimer"), damage);
    }

    private static List<Object> hunger() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String mode : List.of("NORMAL", "EASY", "HARD", "PEACEFUL")) {
            difficulty = field("world.Difficulty", mode);
            for (float[] initial : List.of(new float[]{20, 20, 5, 4}, new float[]{20, 20, 5, 4.0001f},
                    new float[]{20, 20, 0, 100}, new float[]{8, 20, 5, 0}, new float[]{19.75f, 20, 9, 0},
                    new float[]{12, 20, 0.25f, 0}, new float[]{10, 18, 0, 0}, new float[]{10, 17, 0, 0},
                    new float[]{11, 0, 0, 0}, new float[]{10, 0, 0, 0}, new float[]{1, 0, 0, 0})) {
                if (!mode.equals("NORMAL") && initial[1] != 0 && initial[3] != 100) continue;
                Object data = reset(initial[0], (int) initial[1], initial[2], initial[3]);
                for (int tick = 0; tick <= 80; tick++) {
                    if (tick > 0) call(data, "tick", player);
                    if (Set.of(0, 1, 9, 10, 11, 79, 80).contains(tick)) {
                        rows.add(List.of(mode, initial, tick, snapshot(data)));
                    }
                }
            }
        }
        difficulty = field("world.Difficulty", "NORMAL");
        return rows;
    }

    private static Map<String, Object> foods() throws Exception {
        Object items = field("core.registries.BuiltInRegistries", "ITEM");
        Map<String, Object> result = new TreeMap<>();
        for (Object item : (Iterable<?>) items) {
            Object stack = make("world.item.ItemStack", item, 1);
            Object food = call(stack, "get", field(COMPONENTS, "FOOD"));
            if (food == null) continue;
            Object use = call(stack, "get", field(COMPONENTS, "CONSUMABLE"));
            if (use == null || call(stack, "get", field(COMPONENTS, "USE_REMAINDER")) != null
                    || call(stack, "get", field(COMPONENTS, "USE_COOLDOWN")) != null
                    || (int) call(stack, "getMaxStackSize") != 64 || (boolean) call(food, "canAlwaysEat")
                    || call(use, "animation") != field("world.item.ItemUseAnimation", "EAT")
                    || !((List<?>) call(use, "onConsumeEffects")).isEmpty()) continue;
            Object data = reset(20f, 15, 1.25f, 0f);
            if (!(boolean) call(use, "canConsume", player, stack)) throw new AssertionError("hungry player");
            call(data, "eat", food);
            List<Object> after = snapshot(data);
            reset(20f, 20, 5f, 0f);
            if ((boolean) call(use, "canConsume", player, stack)) throw new AssertionError("full player");
            result.put(call(items, "getKey", item).toString(), Map.of("nutrition", call(food, "nutrition"),
                "saturation", call(food, "saturation"), "ticks", call(use, "consumeTicks"), "after", after));
        }
        return result;
    }

    private static List<Object> falls() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (double distance : new double[]{0, 2.999998, 3, 3.9, 3.999998, 3.9999995, 4, 4.5, 5, 7.8, 12, 22, 23, 48.5, 256}) {
            for (float scale : new float[]{1, 0.2f, 0.5f}) {
                rows.add(List.of(distance, scale, call(player, "calculateFallDamage", distance, scale)));
            }
        }
        return rows;
    }

    private static List<Object> movement() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (boolean sprint : List.of(false, true)) {
            sprinting = sprint;
            for (double[] step : List.of(new double[]{0.004, 0}, new double[]{0.005, 0}, new double[]{0.1, -0.4},
                                        new double[]{-0.25, 0}, new double[]{0, 1}, new double[]{3, 4})) {
                Object food = reset(20f, 20, 5f, 0f);
                call(player, "checkMovementStatistics", step[0], 0.0, step[1]);
                rows.add(List.of(sprint, step, NativeAccess.field(food, "exhaustionLevel")));
            }
        }
        sprinting = false;
        return rows;
    }

    private static List<Object> experience() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (int start : new int[]{0, 1, 14, 15, 16, 29, 30, 31, 50, 1000}) {
            call(player, "setExperienceLevels", start);
            int needed = (int) call(player, "getXpNeededForNextLevel");
            for (int change : new int[]{0, -100, -1, 1, needed, 300}) {
                call(player, "setExperienceLevels", start);
                call(player, "setExperiencePoints", needed / 2);
                TreeEffectReference.setField(player, PLAYER, "totalExperience", 50);
                call(player, "giveExperiencePoints", change);
                rows.add(List.of(start, needed, change, NativeAccess.field(player, "experienceLevel"),
                    NativeAccess.field(player, "experienceProgress"), NativeAccess.field(player, "totalExperience")));
            }
        }
        return rows;
    }

    private static Map<String, Object> motion(boolean modern) throws Exception {
        List<Object> air = new ArrayList<>(), jumps = new ArrayList<>(), landings = new ArrayList<>(), peaceful = new ArrayList<>();
        Object zero = field("world.phys.Vec3", "ZERO");
        airborne = true;
        // No position integration or collision here: measure the velocity update in travelInAir.
        for (double vy : new double[]{-3.92, -0.8, -0.08, 0, 0.25, 0.42}) {
            call(player, "setDeltaMovement", 0.0, vy, 0.0);
            call(player, "travelInAir", zero);
            air.add(List.of(vy, NativeAccess.field(call(player, "getDeltaMovement"), "y")));
        }
        airborne = false;
        for (boolean sprint : List.of(false, true)) {
            sprinting = sprint;
            Object food = reset(20f, 20, 5f, 0f);
            call(player, "setDeltaMovement", zero);
            call(player, "jumpFromGround");
            jumps.add(List.of(sprint, NativeAccess.field(call(player, "getDeltaMovement"), "y"),
                              NativeAccess.field(food, "exhaustionLevel")));
        }
        sprinting = false;
        List<String> surfaces = new ArrayList<>(List.of("STONE", "HONEY_BLOCK", "HAY_BLOCK", "SLIME_BLOCK", "WHITE_BED"));
        if (modern) surfaces.addAll(List.of("STRAW_BED", "SHELF_MUSHROOM"));
        for (String name : surfaces) {
            Object blocks = field("core.registries.BuiltInRegistries", "BLOCK");
            Object key = call(NativeAccess.type("resources.Identifier"), "withDefaultNamespace", name.toLowerCase(Locale.ROOT));
            Object holder = ((Optional<?>) call(blocks, "get", key)).orElseThrow();
            Object state = call(call(holder, "value"), "defaultBlockState");
            for (boolean sneaking : List.of(false, true)) {
                suppressBounce = sneaking;
                for (double distance : new double[]{4.0, 8.0, 14.5, 40.0}) {
                    landing = List.of();
                    call(call(state, "getBlock"), "fallOn", level, state, field("core.BlockPos", "ZERO"), player, distance);
                    landings.add(List.of("minecraft:" + name.toLowerCase(Locale.ROOT), sneaking, distance, landing));
                }
            }
        }
        difficulty = field("world.Difficulty", "PEACEFUL");
        Object data = reset(10f, 15, 5f, 0f);
        for (int i = 1; i <= 60; i++) {
            TreeEffectReference.setField(player, "world.entity.Entity", "tickCount", i);
            call(player, "tickRegeneration");
            if (i % 5 == 0) peaceful.add(List.of(i, snapshot(data)));
        }
        difficulty = field("world.Difficulty", "NORMAL");
        return Map.of("air", air, "jumps", jumps, "landings", landings, "peaceful", peaceful);
    }

    private static List<Object> effects() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (String name : List.of("REGENERATION", "POISON", "WITHER", "HUNGER", "SATURATION", "INSTANT_HEALTH", "INSTANT_DAMAGE")) {
            Object effect = call(field("world.effect.MobEffects", name), "value");
            for (int amp : new int[]{0, 1, 2, 5, 6, 31, 32, 255}) {
                StringBuilder schedule = new StringBuilder();
                for (int time = 1; time <= 100; time++) {
                    schedule.append((boolean) call(effect, "shouldApplyEffectTickThisTick", time, amp) ? '1' : '0');
                }
                Object food = reset(10f, 12, 1f, 0f);
                call(effect, "applyEffectTick", level, player, amp);
                rows.add(List.of(name.toLowerCase(Locale.ROOT), amp, call(effect, "isInstantaneous"),
                    schedule.toString(), snapshot(food)));
            }
        }
        return rows;
    }

    static final Map<String, Object> packets = new TreeMap<>();
    private static final Map<String, Object> ids = new HashMap<>();
    static void packet(String key, String type, Object... args) throws Exception {
        recordPacket(key, make(GAME + type, args));
    }

    static void recordPacket(String key, Object value) throws Exception {
        String direction = value.getClass().getName().startsWith("net.minecraft." + GAME + "Clientbound") ? "clientbound" : "serverbound";
        if (!ids.containsKey(direction)) {
            Method load = ProtocolSchema.class.getDeclaredMethod("packetIds", String.class, String.class);
            load.setAccessible(true);
            ids.put(direction, load.invoke(null, "play", direction));
        }
        Method encode = BlockActionReference.class.getDeclaredMethod("encode", String.class, Object.class,
            Object.class, Map.class, Map.class);
        encode.setAccessible(true);
        Map<?, ?> row = (Map<?, ?>) encode.invoke(null, key, value, registries, ids.get(direction), Map.of());
        packets.put(key, List.of(row.get("packet"), row.get("protocol_id"), row.get("payload_hex")));
    }

    private static void packets() throws Exception {
        for (int type : new int[] {2019, 2020}) {
            packet("level_" + type, "ClientboundLevelEventPacket", type, make("core.BlockPos", -17, 319, 32), 5, false);
        }
        for (Object action : NativeAccess.type(GAME + "ServerboundPlayerActionPacket$Action").getEnumConstants()) {
            packet("action_" + ((Enum<?>)action).name(), "ServerboundPlayerActionPacket", action,
                make("core.BlockPos", -17, 319, 32), field("core.Direction", "UP"), 257);
        }
        for (Object direction : NativeAccess.type("core.Direction").getEnumConstants()) {
            Object hit = make("world.phys.BlockHitResult", make("world.phys.Vec3", -16.75, -63.5, 33.0),
                direction, make("core.BlockPos", -17, -64, 32), false, false);
            packet("place_" + ((Enum<?>)direction).name(), "ServerboundUseItemOnPacket",
                field("world.InteractionHand", "MAIN_HAND"), hit, 128);
        }
        packet("pos_rot", "ServerboundMovePlayerPacket$PosRot", -0.5, 67.875, 4.25, 90f, -15f, true, true);
        packet("status", "ServerboundMovePlayerPacket$StatusOnly", false, true);
        packet("input", "ServerboundPlayerInputPacket", make("world.entity.player.Input", true, false, false, true, true, false, true));
        for (String kind : List.of("START_SPRINTING", "STOP_SPRINTING")) {
            packet(kind, "ServerboundPlayerCommandPacket", player, field(GAME + "ServerboundPlayerCommandPacket$Action", kind));
        }
        for (String hand : List.of("MAIN_HAND", "OFF_HAND")) {
            packet(hand, "ServerboundUseItemPacket", field("world.InteractionHand", hand), 257, 90f, -15f);
        }
        packet("xp", "ClientboundSetExperiencePacket", 0.625f, 1234, 37);
        packet("hurt", "ClientboundHurtAnimationPacket", 392, 0f);
        for (String name : List.of("fall", "starve", "magic", "wither", "genericKill", "fellOutOfWorld",
                "drown", "lava", "inFire", "onFire", "inWall", "cactus", "hotFloor", "freeze", "sweetBerryBush")) {
            Object source = call(call(player, "damageSources"), name);
            packet(name, "ClientboundDamageEventPacket", player, source);
        }
        for (String event : List.of("DEATH", "USE_ITEM_COMPLETE")) {
            packet(event, "ClientboundEntityEventPacket", player, field("world.entity.EntityEvent", event));
        }
        for (byte flags = 0; flags <= 3; flags++) {
            if (flags == 2) continue;
            Object value = call(NativeAccess.type("network.syncher.SynchedEntityData$DataValue"), "create",
                field("world.entity.LivingEntity", "DATA_LIVING_ENTITY_FLAGS"), flags);
            packet("use_" + flags, "ClientboundSetEntityDataPacket", 392, List.of(value));
        }
        for (int air : new int[]{-19, 0, 257, 300}) {
            Object value = call(NativeAccess.type("network.syncher.SynchedEntityData$DataValue"), "create",
                field("world.entity.Entity", "DATA_AIR_SUPPLY_ID"), air);
            packet("air_" + air, "ClientboundSetEntityDataPacket", 392, List.of(value));
        }
        for (byte flags : new byte[]{0, 1, 3, 9}) {
            Object value = call(NativeAccess.type("network.syncher.SynchedEntityData$DataValue"), "create",
                field("world.entity.Entity", "DATA_SHARED_FLAGS_ID"), flags);
            packet("flags_" + flags, "ClientboundSetEntityDataPacket", 392, List.of(value));
        }
        Object holder = field("world.effect.MobEffects", "REGENERATION");
        for (boolean visible : List.of(true, false)) {
            Object instance = make("world.effect.MobEffectInstance", holder, 257, 2, false, visible, visible);
            packet("effect_" + visible, "ClientboundUpdateMobEffectPacket", 392, instance, visible);
        }
        packet("remove", "ClientboundRemoveMobEffectPacket", 392, holder);
    }

    public static void main(String[] args) throws Exception {
        bootstrap(null);
        Map<String, Object> capture = new TreeMap<>();
        capture.put("motion", motion(args[0].equals("26.3")));
        capture.put("falls", falls());
        capture.put("hunger", hunger());
        capture.put("foods", foods());
        capture.put("movement", movement());
        capture.put("experience", experience());
        capture.put("effects", effects());
        packets();
        for (String mode : List.of("PEACEFUL", "EASY", "NORMAL", "HARD")) {
            packet(mode, "ClientboundChangeDifficultyPacket", field("world.Difficulty", mode), false);
        }
        capture.put("packets", packets);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", capture));
    }
}
