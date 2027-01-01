import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.util.*;
import java.util.function.Supplier;
import java.util.stream.Stream;

/** Native game rule registry, commands and their effects in a flat test level. */
public final class GameRuleReference {
    private static final String RULES = "world.level.gamerules.GameRules";
    private static final String PLAYER = "world.entity.player.Player";
    private static final String ENTITY = "world.entity.Entity";
    private static final String SERVER = "server.MinecraftServer";
    private static final List<String> GUARDS = List.of("DROWNING_DAMAGE", "FALL_DAMAGE", "FIRE_DAMAGE", "FREEZE_DAMAGE");
    private static Object rules, level, player, server, clocks, permissions, mode, day, end;
    private static final List<Object> messages = new ArrayList<>(), sent = new ArrayList<>();
    private static final List<String> broadcasts = new ArrayList<>();
    private static int commandIndex;

    public static final class PlayerInputs {
        public static Object gameMode() { return mode; }
        public static Object getDisplayName() throws Exception { return call(NativeAccess.type("network.chat.Component"), "literal", "Builder"); }
        public static Object getScoreboardName() { return "Builder"; }
        public static void resetStat(Object stat) {}
    }

    public static final class ServerInputs {
        public static Object getGlobalGameRules() { return rules; }
        public static boolean isHardcore() { return false; }
    }

    public static final class SourceInputs {
        public static Object getServer() { return server; }
        public static Object getLevel() { return level; }
        public static Object permissions() { return permissions; }
        public static void sendSuccess(Object supplier, boolean broadcast) throws Exception {
            Object text = ((Supplier<?>) supplier).get();
            messages.add(List.of(call(call(text, "getContents"), "getKey"), broadcast));
            SurvivalReference.packet("command_" + commandIndex, "ClientboundSystemChatPacket", text, false);
        }
    }

    public static final class Listener {
        public static void send(Object packet) { sent.add(packet); }
        public static void send(Object packet, Object listener) { sent.add(packet); }
    }

    public static final class Players {
        public static Object getPlayers() { return List.of(player); }
        public static void broadcastAll(Object packet) { sent.add(packet); }
        public static void broadcastSystemMessage(Object message, boolean overlay) throws Exception {
            broadcasts.add((String)call(message, "getString"));
        }
    }

    private static Object call(Object obj, String method, Object... args) throws Exception {
        return NativeAccess.call(obj, method, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static void set(String name, boolean enabled) throws Exception {
        call(rules, "set", field(RULES, name), enabled, null);
    }

    private static void init() throws Exception {
        ItemDropReference.bootstrap(PlayerInputs.class, ServerInputs.class);
        level = SurvivalReference.level;
        player = SurvivalReference.player;
        mode = field("world.level.GameType", "SURVIVAL");
        rules = SurvivalReference.getGameRules();
        server = ItemDropReference.LevelInputs.getServer();
        Object data = TreeEffectReference.allocate(NativeAccess.type("world.level.storage.PrimaryLevelData"));
        call(data, "setGameTime", 17357L);
        TreeEffectReference.setField(level, "world.level.Level", "levelData", data);
        TreeEffectReference.setField(level, "world.level.Level", "dimension", field("world.level.Level", "OVERWORLD"));
        TreeEffectReference.setField(level, "server.level.ServerLevel", "serverLevelData", data);
        TreeEffectReference.setField(level, "server.level.ServerLevel", "players", List.of(player));
        TreeEffectReference.setField(level, "server.level.ServerLevel", "server", server);
        TreeEffectReference.setField(server, SERVER, "worldData", data);
        TreeEffectReference.setField(server, SERVER, "levels", Map.of(field("world.level.Level", "OVERWORLD"), level));
        TreeEffectReference.setField(server, SERVER, "gameRules", rules);
        TreeEffectReference.setField(server, SERVER, "scoreboard", NativeAccess.make("server.ServerScoreboard", server));
        TreeEffectReference.setField(server, SERVER, "notificationManager", NativeAccess.make("server.notifications.NotificationManager"));
        TreeEffectReference.setField(server, SERVER, "tickRateManager", NativeAccess.make("server.ServerTickRateManager", server));
        TreeEffectReference.setField(server, SERVER, "playerList", SurvivalReference.fixture("server.dedicated.DedicatedPlayerList", List.of(), Players.class));
        TreeEffectReference.setField(player, "server.level.ServerPlayer", "server", server);
        TreeEffectReference.setField(player, "server.level.ServerPlayer", "connection",
            SurvivalReference.fixture("server.network.ServerGamePacketListenerImpl", List.of(), Listener.class));
        TreeEffectReference.setField(player, ENTITY, "random", call(NativeAccess.type("util.RandomSource"), "create", 73L));
        TreeEffectReference.setField(player, "world.entity.LivingEntity", "equipment", NativeAccess.make("world.entity.EntityEquipment"));
        initializeSyncedData(player);
        call(player, "setUUID", UUID.fromString("a1b1b4de-45be-3659-b2e1-5c9a1693e63b"));
        clocks = NativeAccess.make("world.clock.ServerClockManager", field("world.clock.PackedClockStates", "EMPTY"));
        TreeEffectReference.setField(server, SERVER, "clockManager", clocks);
        call(clocks, "init", server);
    }

    private static void initializeSyncedData(Object entity) throws Exception {
        Object data = NativeAccess.make("network.syncher.SynchedEntityData$Builder", entity);
        call(data, "define", field(ENTITY, "DATA_SHARED_FLAGS_ID"), (byte)0);
        call(data, "define", field(ENTITY, "DATA_AIR_SUPPLY_ID"), 300);
        call(data, "define", field(ENTITY, "DATA_CUSTOM_NAME"), Optional.empty());
        for (String key : List.of("DATA_CUSTOM_NAME_VISIBLE", "DATA_SILENT", "DATA_NO_GRAVITY")) {
            call(data, "define", field(ENTITY, key), false);
        }
        call(data, "define", field(ENTITY, "DATA_POSE"), field("world.entity.Pose", "STANDING"));
        call(data, "define", field(ENTITY, "DATA_TICKS_FROZEN"), 0);
        call(entity, "defineSynchedData", data);
        TreeEffectReference.setField(entity, ENTITY, "entityData", call(data, "build"));
    }

    private static Map<String,Object> catalogue() throws Exception {
        Map<String,Object> result = new TreeMap<>();
        try (Stream<?> stream = (Stream<?>)call(rules, "availableRules")) {
            for (Object rule : stream.toList()) {
                Object value = call(rules, "get", rule);
                if (!value.equals(call(rule, "defaultValue"))) throw new AssertionError(rule);
                List<Object> info = new ArrayList<>(List.of(call(rule, "id"), value, call(rule, "getCommandResult", value)));
                if (value instanceof Integer) {
                    Object arg = call(rule, "argument");
                    info.add(call(arg, "getMinimum"));
                    info.add(call(arg, "getMaximum"));
                }
                result.put(call(rule, "getIdentifier").toString(), info);
            }
        }
        return result;
    }

    private static Map<String,String> storedRules() throws Exception {
        Object flags = SurvivalReference.enabledFeatures();
        Object codec = call(NativeAccess.type(RULES), "codec", flags);
        Object copy = call(rules, "copy", flags);
        Map<String,String> rows = new TreeMap<>();
        for (boolean changed : List.of(false, true)) {
            if (changed) {
                call(copy, "set", field(RULES, "FIRE_DAMAGE"), false, null);
                call(copy, "set", field(RULES, "KEEP_INVENTORY"), true, null);
                call(copy, "set", field(RULES, "RANDOM_TICK_SPEED"), 0, null);
                call(copy, "set", field(RULES, "FIRE_SPREAD_RADIUS_AROUND_PLAYER"), -1, null);
            }
            Object problems = NativeAccess.make("util.ProblemReporter$Collector");
            Object output = call(NativeAccess.type("world.level.storage.TagValueOutput"), "createWithContext", problems, SurvivalReference.registries);
            call(output, "store", "data", codec, copy);
            Object tag = call(output, "buildResult");
            Object input = call(NativeAccess.type("world.level.storage.TagValueInput"), "create", problems, SurvivalReference.registries, tag);
            Object loaded = ((Optional<?>)call(input, "read", "data", codec)).orElseThrow();
            try (Stream<?> stream = (Stream<?>)call(copy, "availableRules")) {
                for (Object key : stream.toList()) {
                    if (!call(copy, "get", key).equals(call(loaded, "get", key))) throw new AssertionError(key);
                }
            }
            if (!(boolean)call(problems, "isEmpty")) throw new IllegalStateException(call(problems, "getReport").toString());
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            call(NativeAccess.type("nbt.NbtIo"), "write", tag, new DataOutputStream(bytes));
            rows.put(changed ? "custom" : "defaults", HexFormat.of().formatHex(bytes.toByteArray()));
        }
        return rows;
    }

    private static Map<String,Object> commands() throws Exception {
        Object dispatcher = Class.forName("com.mojang.brigadier.CommandDispatcher").getConstructor().newInstance();
        Object context = call(NativeAccess.type("commands.CommandBuildContext"), "simple", SurvivalReference.registries, SurvivalReference.enabledFeatures());
        call(NativeAccess.type("server.commands.GameRuleCommand"), "register", dispatcher, context);
        Object source = SurvivalReference.fixture("commands.CommandSourceStack", List.of("enabledFeatures", "registryAccess"), SourceInputs.class);
        Object root = call(call(dispatcher, "getRoot"), "getChild", "gamerule");
        Map<String,Object> access = new TreeMap<>();
        for (String kind : List.of("ALL", "MODERATOR", "GAMEMASTER", "ADMIN", "OWNER")) {
            permissions = field("server.permissions.LevelBasedPermissionSet", kind);
            access.put(kind, call(root, "canUse", source));
        }
        List<String> children = new ArrayList<>();
        for (Object node : (Collection<?>)call(root, "getChildren")) children.add((String)call(node, "getName"));
        Collections.sort(children);
        List<Object> rows = new ArrayList<>();
        for (String suffix : List.of("keep_inventory", "keep_inventory true", "keep_inventory", "keep_inventory true",
                "minecraft:keep_inventory false", "keep_inventory false", "keepInventory true", "keep_inventory 1",
                "keep_inventory True", "keep_inventory true extra", "unknown", "fall_damage false", "fall_damage true",
                "keep_inventory \"true\"", "keep_inventory false", "keep_inventory  true", "keep_inventory false ",
                "random_tick_speed", "random_tick_speed 0", "random_tick_speed -1", "random_tick_speed 2147483647",
                "random_tick_speed 2147483648", "random_tick_speed +4", "random_tick_speed 0.5", "random_tick_speed 003",
                "fire_spread_radius_around_player -1", "fire_spread_radius_around_player -2", "max_snow_accumulation_height 8",
                "max_snow_accumulation_height 9", "max_snow_accumulation_height 8", "max_snow_accumulation_height 0")) {
            messages.clear();
            commandIndex = rows.size();
            Object result;
            try {
                result = call(dispatcher, "execute", "gamerule " + suffix, source);
            } catch (Exception e) {
                if (!e.getClass().getSimpleName().equals("CommandSyntaxException")) throw e;
                Object reason = call(e, "getRawMessage");
                result = reason.getClass().getName().startsWith("net.minecraft.") ? call(call(reason, "getContents"), "getKey") : "rejected";
                if (result.equals("commands.gamerule.not_set")) {
                    SurvivalReference.packet("command_" + commandIndex, "ClientboundSystemChatPacket", reason, false);
                }
            }
            rows.add(List.of(suffix, result, List.copyOf(messages), call(rules, "get", field(RULES, "KEEP_INVENTORY"))));
        }
        return Map.of("permissions", access, "children", children, "commands", rows);
    }

    private static Map<String,Object> damage() throws Exception {
        Map<String,Object> tests = new TreeMap<>();
        for (int mask = 0; mask < 16; mask++) {
            for (int i = 0; i < GUARDS.size(); ++i) set(GUARDS.get(i), (mask & (1 << i)) != 0);
            List<String> protectedFrom = new ArrayList<>();
            for (String id : List.of("fall", "drown", "freeze", "inFire", "onFire", "campfire", "lava", "hotFloor",
                    "inWall", "cactus", "sweetBerryBush", "magic", "wither", "starve", "genericKill", "fellOutOfWorld")) {
                Object source = call(call(player, "damageSources"), id);
                if ((boolean)call(player, "isInvulnerableTo", level, source)) protectedFrom.add(id);
            }
            tests.put(Integer.toString(mask), protectedFrom);
        }
        return tests;
    }

    private static void record(String name) throws Exception {
        int index = 0;
        for (Object packet : sent) {
            String key = name + "_" + index++;
            if (packet.getClass().getSimpleName().equals("ClientboundSetTimePacket")) recordClock(key, packet);
            else SurvivalReference.recordPacket(key, packet);
        }
        sent.clear();
    }

    // The native clock map has no stable encounter order between JVMs. Retain all
    // entries and use the registry order from the join capture for byte comparisons.
    private static void recordClock(String key, Object packet) throws Exception {
        Map<?,?> states = (Map<?,?>)call(packet, "clockUpdates");
        Map<Object,Object> ordered = new LinkedHashMap<>();
        for (Object clock : List.of(end, day)) if (states.containsKey(clock)) ordered.put(clock, states.get(clock));
        if (!ordered.equals(states)) throw new AssertionError(states);
        SurvivalReference.packet(key, "ClientboundSetTimePacket", call(packet, "gameTime"), ordered);
    }

    private static List<Object> updates() throws Exception {
        if (!sent.isEmpty()) throw new AssertionError(sent);
        for (String key : List.of("IMMEDIATE_RESPAWN", "REDUCED_DEBUG_INFO", "LIMITED_CRAFTING")) {
            for (boolean enabled : List.of(true, false)) {
                call(rules, "set", field(RULES, key), enabled, server);
                record(key + "_" + enabled);
            }
        }
        List<Object> rows = new ArrayList<>();
        Object registry = call(SurvivalReference.registries, "lookupOrThrow", field("core.registries.Registries", "WORLD_CLOCK"));
        day = call(registry, "getOrThrow", field("world.clock.WorldClocks", "OVERWORLD"));
        end = call(registry, "getOrThrow", field("world.clock.WorldClocks", "THE_END"));
        call(clocks, "setTotalTicks", day, 1000L);
        sent.clear();
        for (int i = 0; i < 6; i++) {
            if (i == 1 || i == 4) call(rules, "set", field(RULES, "ADVANCE_TIME"), i == 4, server);
            if (i == 2 || i == 5) call(clocks, "setTotalTicks", day, i == 2 ? 18000L : 6000L);
            record("clock_change_" + i);
            call(clocks, "tick");
            Object sync = call(clocks, "createFullSyncPacket");
            Map<?,?> states = (Map<?,?>)call(sync, "clockUpdates");
            List<Object> pair = new ArrayList<>();
            for (Object clock : List.of(end, day)) {
                Object value = states.get(clock);
                pair.add(List.of(call(value, "totalTicks"), call(value, "partialTick"), call(value, "rate")));
            }
            rows.add(pair);
            recordClock("clock_" + i, sync);
        }
        return rows;
    }

    private static List<Object> hunger() throws Exception {
        List<Object> trials = new ArrayList<>();
        for (String difficulty : List.of("NORMAL", "PEACEFUL")) {
            SurvivalReference.setDifficulty(difficulty);
            for (int food : List.of(0, 15, 18, 20)) for (boolean enabled : List.of(false, true)) {
                set("NATURAL_HEALTH_REGENERATION", enabled);
                Object data = SurvivalReference.reset(11f, food, food == 20 ? 5f : 0f, 0f);
                for (int tick = 1; tick <= 90; tick++) {
                    if (tick == 81) set("NATURAL_HEALTH_REGENERATION", !enabled);
                    TreeEffectReference.setField(player, ENTITY, "tickCount", tick);
                    call(player, "tickRegeneration");
                    call(data, "tick", player);
                    if (Set.of(9, 10, 20, 79, 80, 81, 90).contains(tick)) {
                        trials.add(List.of(difficulty, food, enabled, tick, SurvivalReference.snapshot(data)));
                    }
                }
            }
        }
        set("NATURAL_HEALTH_REGENERATION", true);
        return trials;
    }

    private static Object stack(int n) throws Exception {
        return NativeAccess.make("world.item.ItemStack", field("world.item.Items", "BREAD"), n);
    }

    private static Object inventory(Object owner) throws Exception {
        Object equipment = NativeAccess.make("world.entity.EntityEquipment");
        Object inv = NativeAccess.make("world.entity.player.Inventory", owner, equipment);
        TreeEffectReference.setField(owner, PLAYER, "inventory", inv);
        TreeEffectReference.setField(owner, "world.entity.LivingEntity", "equipment", equipment);
        return inv;
    }

    private static void respawnInputs(Object p) throws Exception {
        String type = "server.level.ServerPlayer";
        TreeEffectReference.setField(p, type, "server", server);
        TreeEffectReference.setField(p, type, "recipeBook", NativeAccess.make("stats.ServerRecipeBook", (Object)null));
        for (String field : List.of("shoulderEntityLeft", "shoulderEntityRight")) {
            TreeEffectReference.setField(p, type, field, NativeAccess.make("nbt.CompoundTag"));
        }
        TreeEffectReference.setField(p, type, "enderPearls", new HashSet<>());
        TreeEffectReference.setField(p, type, "wardenSpawnTracker", NativeAccess.make("world.entity.monster.warden.WardenSpawnTracker"));
        TreeEffectReference.setField(p, "world.entity.LivingEntity", "locatorBarIcon", NativeAccess.make("world.waypoints.Waypoint$Icon"));
        TreeEffectReference.setField(p, ENTITY, "tags", new HashSet<>());
        TreeEffectReference.setField(p, PLAYER, "lastDeathLocation", Optional.empty());
        Object gameMode = NativeAccess.make("server.level.ServerPlayerGameMode", p);
        TreeEffectReference.setField(gameMode, "server.level.ServerPlayerGameMode", "gameModeForPlayer", mode);
        TreeEffectReference.setField(p, type, "gameMode", gameMode);
    }

    private static List<Object> restore(boolean keep) throws Exception {
        set("KEEP_INVENTORY", keep);
        Object p = TreeEffectReference.allocate(player.getClass());
        for (String name : List.of("type", "level", "blockPosition", "position")) {
            TreeEffectReference.setField(p, ENTITY, name, NativeAccess.field(player, name));
        }
        TreeEffectReference.setField(p, PLAYER, "abilities", NativeAccess.make("world.entity.player.Abilities"));
        TreeEffectReference.setField(p, "world.entity.LivingEntity", "activeEffects", new HashMap<>());
        Object attributes = call(NativeAccess.type("world.entity.ai.attributes.DefaultAttributes"), "getSupplier", call(player, "getType"));
        TreeEffectReference.setField(p, "world.entity.LivingEntity", "attributes", NativeAccess.make("world.entity.ai.attributes.AttributeMap", attributes));
        initializeSyncedData(p);
        respawnInputs(p);
        Object inv = inventory(p);
        call(p, "restoreFrom", player, false);
        return List.of(keep, call(inv, "getSelectedSlot"), call(inv, "isEmpty"), NativeAccess.field(p, "experienceLevel"),
            NativeAccess.field(p, "experienceProgress"), NativeAccess.field(p, "totalExperience"));
    }

    private static List<Object> deaths() throws Exception {
        List<Object> observations = new ArrayList<>();
        for (String kind : List.of("SURVIVAL", "CREATIVE", "ADVENTURE", "SPECTATOR")) for (boolean keep : List.of(false, true)) {
            mode = field("world.level.GameType", kind);
            set("KEEP_INVENTORY", keep);
            Object inv = inventory(player);
            respawnInputs(player);
            call(inv, "setSelectedSlot", 7);
            call(inv, "setItem", 0, stack(13));
            call(inv, "setItem", 40, stack(9));
            call(player, "setExperienceLevels", 12);
            TreeEffectReference.setField(player, PLAYER, "experienceProgress", 0.625f);
            TreeEffectReference.setField(player, PLAYER, "totalExperience", 1234);
            ItemDropReference.spawned.clear();
            Object reward = call(player, "getBaseExperienceReward", level);
            call(player, "dropEquipment", level);
            observations.add(List.of(kind, keep, reward, ItemDropReference.spawned.size(), call(inv, "isEmpty"), restore(keep), restore(!keep)));
        }
        return observations;
    }

    private static List<Object> blockDrops() throws Exception {
        List<Object> rows = new ArrayList<>();
        Object pos = NativeAccess.make("core.BlockPos", -2, 65, 3);
        Object rng = NativeAccess.field(level, "random");
        for (boolean enabled : List.of(false, true)) for (boolean container : List.of(false, true)) {
            set("BLOCK_DROPS", enabled);
            call(rng, "setSeed", 42L);
            Object item = stack(37);
            ItemDropReference.spawned.clear();
            if (container) call(NativeAccess.type("world.Containers"), "dropItemStack", level, -2., 65., 3., item);
            else call(NativeAccess.type("world.level.block.Block"), "popResource", level, pos, item);
            rows.add(List.of(enabled, container, ItemDropReference.spawned.size(), call(item, "getCount"), call(rng, "nextLong").toString()));
        }
        return rows;
    }

    private static List<Object> chests() throws Exception {
        List<Object> rows = new ArrayList<>();
        Object pos = NativeAccess.make("core.BlockPos", -2, 65, 3);
        Object rng = NativeAccess.field(level, "random");
        for (String kind : List.of("CHEST", "TRAPPED_CHEST")) for (boolean enabled : List.of(false, true)) {
            set("BLOCK_DROPS", enabled);
            Object state = TreeReference.state(kind);
            Object chest = call(call(state, "getBlock"), "newBlockEntity", pos, state);
            call(chest, "setItem", 0, stack(37));
            call(chest, "setLevel", level);
            call(rng, "setSeed", 42L);
            ItemDropReference.spawned.clear();
            call(chest, "preRemoveSideEffects", pos, state);
            Object reward = NativeAccess.make("world.item.ItemStack", field("world.item.Items", kind), 1);
            call(NativeAccess.type("world.level.block.Block"), "popResource", level, pos, reward);
            List<Object> counts = new ArrayList<>();
            for (Object drop : ItemDropReference.spawned) counts.add(call(call(drop, "getItem"), "getCount"));
            rows.add(List.of(kind, enabled, call(chest, "isEmpty"), counts, call(rng, "nextLong").toString()));
        }
        return rows;
    }

    private static List<Object> deathMessages() throws Exception {
        List<Object> rows = new ArrayList<>();
        set("FORGIVE_DEAD_PLAYERS", false);
        set("MOB_DROPS", false);
        set("KEEP_INVENTORY", false);
        for (String kind : List.of("SURVIVAL", "SPECTATOR")) for (boolean show : List.of(false, true)) {
            set("SHOW_DEATH_MESSAGES", show);
            mode = field("world.level.GameType", kind);
            SurvivalReference.reset(0f, 20, 5f, 0f);
            respawnInputs(player);
            Object inv = inventory(player);
            call(inv, "setItem", 0, stack(13));
            call(player, "setExperienceLevels", 0);
            TreeEffectReference.setField(player, "world.entity.LivingEntity", "combatTracker", NativeAccess.make("world.damagesource.CombatTracker", player));
            sent.clear();
            broadcasts.clear();
            ItemDropReference.spawned.clear();
            call(player, "die", call(call(player, "damageSources"), "genericKill"));
            record("death_" + kind + "_" + show);
            rows.add(List.of(kind, show, List.copyOf(broadcasts), ItemDropReference.spawned.size(), call(inv, "isEmpty")));
        }
        return rows;
    }

    public static void main(String[] args) throws Exception {
        init();
        Map<String,Object> result = new TreeMap<>();
        result.put("catalog", catalogue());
        result.put("saved", storedRules());
        result.put("dispatcher", commands());
        result.put("clocks", updates());
        result.put("packets", SurvivalReference.packets);
        result.put("damage", damage());
        result.put("hunger", hunger());
        result.put("deaths", deaths());
        result.put("block_drops", blockDrops());
        result.put("chests", chests());
        result.put("death_messages", deathMessages());
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", result));
    }
}
