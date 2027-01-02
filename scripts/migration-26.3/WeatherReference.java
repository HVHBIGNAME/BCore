import java.util.*;
import java.util.function.Supplier;

/** Native weather commands and one uninterrupted sequence of ServerLevel ticks. */
public final class WeatherReference {
    private static final String LEVEL = "world.level.Level";
    private static final String SERVER = "server.MinecraftServer";
    private static final long SEED = 73L;
    private static Object level, server, weather, dispatcher, source, permissions;
    private static final List<Object> sent = new ArrayList<>(), messages = new ArrayList<>();

    public static final class LevelInputs {
        public static boolean canHaveWeather() { return true; }
    }

    public static final class Players {
        public static void broadcastAll(Object packet) { sent.add(packet); }
        public static void broadcastAll(Object packet, Object dimension) { sent.add(packet); }
    }

    public static final class SourceInputs {
        public static Object getServer() { return server; }
        public static Object getLevel() { return level; }
        public static Object permissions() { return permissions; }
        public static void sendSuccess(Object supplier, boolean broadcast) throws Exception {
            Object text = ((Supplier<?>)supplier).get();
            messages.add(List.of(call(call(text, "getContents"), "getKey"), broadcast));
        }
    }

    private static Object call(Object target, String method, Object... args) throws Exception {
        return NativeAccess.call(target, method, args);
    }

    private static void init() throws Exception {
        SurvivalReference.bootstrap(null, LevelInputs.class);
        level = SurvivalReference.level;
        server = TreeEffectReference.allocate(NativeAccess.type("server.dedicated.DedicatedServer"));
        TreeEffectReference.setField(level, "server.level.ServerLevel", "server", server);
        TreeEffectReference.setField(level, LEVEL, "dimension", NativeAccess.constant(LEVEL, "OVERWORLD"));
        TreeEffectReference.setField(server, SERVER, "gameRules", SurvivalReference.getGameRules());
        TreeEffectReference.setField(server, SERVER, "playerList",
            SurvivalReference.fixture("server.dedicated.DedicatedPlayerList", List.of(), Players.class));
        permissions = NativeAccess.constant("server.permissions.LevelBasedPermissionSet", "OWNER");
        source = SurvivalReference.fixture("commands.CommandSourceStack",
            List.of("enabledFeatures", "registryAccess"), SourceInputs.class);
        dispatcher = Class.forName("com.mojang.brigadier.CommandDispatcher").getConstructor().newInstance();
        call(NativeAccess.type("server.commands.WeatherCommand"), "register", dispatcher);
    }

    private static void reset() throws Exception {
        weather = NativeAccess.make("world.level.saveddata.WeatherData");
        TreeEffectReference.setField(server, SERVER, "weatherData", weather);
        TreeEffectReference.setField(level, LEVEL, "random", call(NativeAccess.type("util.RandomSource"), "create", SEED));
        if (call(level, "getWeatherData") != weather) throw new AssertionError("detached weather data");
    }

    private static int bits(String name) throws Exception {
        return Float.floatToRawIntBits((float)NativeAccess.field(level, name));
    }

    private static List<Object> state() throws Exception {
        return List.of(call(weather, "getClearWeatherTime"), call(weather, "getRainTime"),
            call(weather, "getThunderTime"), call(weather, "isRaining"), call(weather, "isThundering"),
            bits("rainLevel"), bits("thunderLevel"));
    }

    private static Object execute(String suffix) throws Exception {
        messages.clear();
        return call(dispatcher, "execute", "weather " + suffix, source);
    }

    private static Map<String,Object> argument() throws Exception {
        Object root = call(call(dispatcher, "getRoot"), "getChild", "weather");
        Object duration = call(call(call(root, "getChild", "rain"), "getChild", "duration"), "getType");
        Object info = call(NativeAccess.type("commands.synchronization.ArgumentTypeInfos"), "byClass", duration);
        Object registry = NativeAccess.constant("core.registries.BuiltInRegistries", "COMMAND_ARGUMENT_TYPE");
        return Map.of("id", call(registry, "getId", info), "minimum", NativeAccess.field(duration, "minimum"),
            "name", call(registry, "getKey", info).toString());
    }

    private static List<Object> feedback() throws Exception {
        Object player = NativeAccess.make("server.level.ServerPlayer$3", SurvivalReference.player);
        Object rule = NativeAccess.constant("world.level.gamerules.GameRules", "SEND_COMMAND_FEEDBACK");
        List<Object> rows = new ArrayList<>();
        for (boolean enabled : List.of(false, true)) {
            call(SurvivalReference.getGameRules(), "set", rule, enabled, null);
            rows.add(List.of(enabled, call(player, "acceptsSuccess"), call(player, "acceptsFailure"),
                call(server, "acceptsSuccess"), call(server, "acceptsFailure")));
        }
        return rows;
    }

    private static List<Object> restarts() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (boolean rain : List.of(false, true)) for (boolean thunder : List.of(false, true)) {
            reset();
            TreeEffectReference.setField(level, LEVEL, "rainLevel", 0f);
            TreeEffectReference.setField(level, LEVEL, "thunderLevel", 0f);
            call(server, "setWeatherParameters", 0, 75, rain, thunder);
            call(level, "prepareWeather", weather);
            rows.add(state());
        }
        TreeEffectReference.setField(level, LEVEL, "rainLevel", 0f);
        TreeEffectReference.setField(level, LEVEL, "thunderLevel", 0f);
        return rows;
    }

    private static List<Object> commands() throws Exception {
        reset();
        List<Object> rows = new ArrayList<>();
        // Share the seeded stream across commands, including repeated default durations.
        for (String kind : List.of("clear", "rain", "thunder")) {
            for (String duration : List.of("", " 17", " 17t", " 2s", " 1d", " 0.5s", " 1.5t",
                    " 0t", " -1s", " 0.01s", " 2m", " 1S", " abc", " 3t extra", "")) {
                String suffix = kind + duration;
                List<Object> before = state();
                Object result;
                try {
                    result = execute(suffix);
                } catch (Exception e) {
                    if (!e.getClass().getSimpleName().equals("CommandSyntaxException")) throw e;
                    Object reason = call(e, "getRawMessage");
                    result = reason.getClass().getName().startsWith("net.minecraft.")
                        ? call(call(reason, "getContents"), "getKey") : "rejected";
                }
                rows.add(List.of(suffix, result, List.copyOf(messages), before, state()));
            }
        }
        return rows;
    }

    private static List<Object> packets() throws Exception {
        List<Object> rows = new ArrayList<>();
        for (Object packet : sent) {
            SurvivalReference.recordPacket("weather", packet);
            List<?> row = (List<?>)SurvivalReference.packets.remove("weather");
            rows.add(List.of(row.get(1), row.get(2)));
        }
        sent.clear();
        return rows;
    }

    public static void main(String[] args) throws Exception {
        init();
        Map<String,Object> result = new TreeMap<>();
        result.put("seed", SEED);
        result.put("argument", argument());
        result.put("feedback", feedback());
        result.put("restarts", restarts());
        result.put("commands", commands());
        // Start an independent stream. Only advanceWeatherCycle changes level intensity.
        reset();
        result.put("initial", state());
        Object rules = SurvivalReference.getGameRules();
        Object advance = NativeAccess.constant("world.level.gamerules.GameRules", "ADVANCE_WEATHER");
        List<Object> ticks = new ArrayList<>();
        Map<String,Object> packets = new TreeMap<>();
        for (int tick = 1; tick <= 300; tick++) {
            if (tick == 50 || tick == 70) call(rules, "set", advance, tick == 70, null);
            String command = switch (tick) {
                case 2 -> "rain 40t";
                case 25 -> "thunder 120t";
                case 170 -> "clear 110t";
                default -> "";
            };
            if (!command.isEmpty()) execute(command);
            sent.clear();
            NativeAccess.call(level, "advanceWeatherCycle");
            ticks.add(List.of(tick, call(rules, "get", advance), command, state()));
            if (!sent.isEmpty()) packets.put(Integer.toString(tick), packets());
        }
        result.put("ticks", ticks);
        result.put("packets", packets);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", result));
    }
}
