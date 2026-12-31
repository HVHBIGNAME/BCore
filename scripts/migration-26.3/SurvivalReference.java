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
    private static Object registries, level, player, rules, difficulty;
    private static float health, damage;
    private static boolean sprinting;

    // Targets for the generated fixture overrides. The game classes require Java 25,
    // while the probes compile on JDK 21 without the game on the compiler classpath.
    public static Object getDifficulty() { return difficulty; }
    public static Object getGameRules() { return rules; }
    public static float getHealth() { return health; }
    public static void setHealth(float value) { health = Math.min(20f, Math.max(0f, value)); }
    public static boolean hurtServer(Object level, Object source, float amount) {
        damage += amount;
        return true;
    }
    public static void increaseScore(int amount) {}
    public static void awardStat(Object stat, int count) {}
    public static boolean onGround() { return true; }
    public static boolean isSprinting() { return sprinting; }
    public static boolean isCrouching() { return false; }
    public static boolean isSwimming() { return false; }
    public static boolean isInWater() { return false; }
    public static boolean isEyeInFluid(Object fluid) { return false; }
    public static boolean onClimbable() { return false; }

    private static void code(Object target, String op, Object... args) throws Exception {
        NativeEntityLevel.api("java.lang.classfile.CodeBuilder", target, op, args);
    }

    private static MethodTypeDesc signature(Method m) {
        return MethodTypeDesc.ofDescriptor(MethodType.methodType(m.getReturnType(), m.getParameterTypes()).descriptorString());
    }

    private static void override(Object builder, Method method) throws Exception {
        String name = method.getName();
        Class<?>[] inputs = method.getParameterTypes();
        Class<?> output = method.getReturnType();
        for (int i = 0; i < inputs.length; i++) if (!inputs[i].isPrimitive()) inputs[i] = Object.class;
        Method bridge = SurvivalReference.class.getMethod(name, inputs);
        Consumer<Object> body = target -> {
            try {
                for (int i = 0; i < inputs.length; i++) {
                    code(target, inputs[i] == int.class ? "iload" : inputs[i] == float.class ? "fload" : "aload", i + 1);
                }
                code(target, "invokestatic", ClassDesc.of("SurvivalReference"), name, signature(bridge));
                if (!output.isPrimitive()) code(target, "checkcast", ClassDesc.of(output.getName()));
                code(target, output == void.class ? "return_" : output == float.class ? "freturn" :
                    output == boolean.class ? "ireturn" : "areturn");
            } catch (Exception error) { throw new IllegalStateException(error); }
        };
        NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withMethodBody", name,
            signature(method), Modifier.PUBLIC, body);
    }

    private static Object fixture(String parent, List<String> methods) throws Exception {
        Class<?> base = NativeAccess.type(parent);
        Consumer<Object> build = builder -> {
            try {
                NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withFlags", Modifier.PUBLIC);
                NativeEntityLevel.api("java.lang.classfile.ClassBuilder", builder, "withSuperclass", ClassDesc.of(base.getName()));
                for (String name : methods) {
                    Method target = Arrays.stream(base.getMethods()).filter(m -> m.getName().equals(name)
                        && !m.isBridge() && (!name.equals("awardStat") || (m.getParameterCount() == 2
                        && m.getParameterTypes()[0].getSimpleName().equals("Identifier")))).findFirst().orElseThrow();
                    override(builder, target);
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

    private static void bootstrap() throws Exception {
        call(NativeAccess.type("SharedConstants"), "tryDetectVersion");
        call(NativeAccess.type("server.Bootstrap"), "bootStrap");
        Method load = BlockActionReference.class.getDeclaredMethod("registries");
        load.setAccessible(true);
        registries = load.invoke(null);
        level = fixture(LEVEL, List.of("getGameRules", "getDifficulty"));
        rules = make("world.level.gamerules.GameRules", field("world.flag.FeatureFlags", "VANILLA_SET"));
        difficulty = field("world.Difficulty", "NORMAL");
        TreeEffectReference.setField(level, "world.level.Level", "damageSources", make("world.damagesource.DamageSources", registries));
        player = fixture("server.level.ServerPlayer", List.of("getHealth", "setHealth", "hurtServer", "increaseScore",
            "awardStat", "onGround", "isSprinting", "isCrouching", "isSwimming", "isInWater", "isEyeInFluid", "onClimbable"));
        Object type = field("world.entity.EntityTypes", "PLAYER");
        TreeEffectReference.setField(player, "world.entity.Entity", "type", type);
        TreeEffectReference.setField(player, "world.entity.Entity", "level", level);
        TreeEffectReference.setField(player, PLAYER, "abilities", make("world.entity.player.Abilities"));
        Object attributes = call(NativeAccess.type(ATTR + "DefaultAttributes"), "getSupplier", type);
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "attributes", make(ATTR + "AttributeMap", attributes));
        call(player, "setId", 392);
        if ((float) call(player, "getMaxHealth") != 20f) throw new AssertionError("player health");
    }

    private static Object reset(float hp, int food, float saturation, float exhaustion) throws Exception {
        health = hp;
        damage = 0f;
        Object data = make("world.food.FoodData");
        call(data, "setFoodLevel", food);
        call(data, "setSaturation", saturation);
        call(data, "addExhaustion", exhaustion);
        TreeEffectReference.setField(player, PLAYER, "foodData", data);
        return data;
    }

    private static List<Object> snapshot(Object food) throws Exception {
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

    private static final Map<String, Object> packets = new TreeMap<>();
    private static final Map<String, Object> ids = new HashMap<>();
    private static void packet(String key, String type, Object... args) throws Exception {
        String direction = type.startsWith("Clientbound") ? "clientbound" : "serverbound";
        if (!ids.containsKey(direction)) {
            Method load = ProtocolSchema.class.getDeclaredMethod("packetIds", String.class, String.class);
            load.setAccessible(true);
            ids.put(direction, load.invoke(null, "play", direction));
        }
        Method encode = BlockActionReference.class.getDeclaredMethod("encode", String.class, Object.class,
            Object.class, Map.class, Map.class);
        encode.setAccessible(true);
        Object value = make(GAME + type, args);
        Map<?, ?> row = (Map<?, ?>) encode.invoke(null, key, value, registries, ids.get(direction), Map.of());
        packets.put(key, List.of(row.get("packet"), row.get("protocol_id"), row.get("payload_hex")));
    }

    private static void packets() throws Exception {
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
        for (String name : List.of("fall", "starve", "magic", "wither", "genericKill", "fellOutOfWorld")) {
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
        Object holder = field("world.effect.MobEffects", "REGENERATION");
        for (boolean visible : List.of(true, false)) {
            Object instance = make("world.effect.MobEffectInstance", holder, 257, 2, false, visible, visible);
            packet("effect_" + visible, "ClientboundUpdateMobEffectPacket", 392, instance, visible);
        }
        packet("remove", "ClientboundRemoveMobEffectPacket", 392, holder);
    }

    public static void main(String[] args) throws Exception {
        bootstrap();
        Map<String, Object> capture = new TreeMap<>();
        capture.put("falls", falls());
        capture.put("hunger", hunger());
        capture.put("foods", foods());
        capture.put("movement", movement());
        capture.put("experience", experience());
        capture.put("effects", effects());
        packets();
        capture.put("packets", packets);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", capture));
    }
}
