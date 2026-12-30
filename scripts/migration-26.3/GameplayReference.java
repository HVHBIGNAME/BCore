import java.lang.reflect.*;
import java.nio.file.*;
import java.util.*;

/** Invoke both pinned Java servers' codecs and block queries in isolated JVMs. */
public final class GameplayReference extends TreeReference {
    private static final String GAME = "network.protocol.game.";
    private static final String PARTICLES = "core.particles.";
    private static final int ENTITY = 513;
    private static Object registries;
    private static Object blockState;
    private static Object item;
    private static final Map<String, String> packets = new TreeMap<>();

    // Use the existing probe's constructor selection, including byte/short overloads.
    private static Object construct(String name, Object... args) throws Exception {
        Method factory = ProtocolSchema.class.getDeclaredMethod("make", String.class, Object[].class);
        factory.setAccessible(true);
        return factory.invoke(null, name, args);
    }

    private static Object declared(String owner, String name) throws Exception {
        Field f = type(owner).getDeclaredField(name);
        f.setAccessible(true);
        return f.get(null);
    }

    private static void record(String name, String packet, Object... args) throws Exception {
        Object value = construct(GAME + packet + "Packet", args);
        roundTrip(name, value);
    }

    private static void roundTrip(String name, Object value) throws Exception {
        Object codec = value.getClass().getField("STREAM_CODEC").get(null);
        Object raw = call(Class.forName("io.netty.buffer.Unpooled"), "buffer");
        try {
            Object buffer = make("network.RegistryFriendlyByteBuf", raw, registries);
            call(codec, "encode", buffer, value);
            byte[] encoded = new byte[(int) call(raw, "readableBytes")];
            call(raw, "getBytes", 0, encoded);
            Object decoded = call(codec, "decode", buffer);
            if ((int) call(raw, "readableBytes") != 0 || decoded.getClass() != value.getClass()) {
                throw new AssertionError("Incomplete native decode: " + name);
            }
            call(raw, "clear");
            call(codec, "encode", buffer, decoded);
            byte[] second = new byte[(int) call(raw, "readableBytes")];
            call(raw, "readBytes", second);
            if (!Arrays.equals(encoded, second)) throw new AssertionError("Round trip: " + name);
            packets.put(name, HexFormat.of().formatHex(encoded));
        } finally {
            call(raw, "release");
        }
    }

    private static void bootstrapPackets(boolean modern) throws Exception {
        Object level = field("world.level.Level", "OVERWORLD");
        Object dimensionTypes = call(registries, "lookupOrThrow", field("core.registries.Registries", "DIMENSION_TYPE"));
        Object dimension = call(dimensionTypes, "getOrThrow", field("world.level.dimension.BuiltinDimensionTypes", "OVERWORLD"));
        Object survival = field("world.level.GameType", "SURVIVAL");
        Object creative = field("world.level.GameType", "CREATIVE");
        for (boolean previous : new boolean[]{false, true}) {
            Object old = previous ? creative : null;
            Object info = construct(GAME + "CommonPlayerSpawnInfo", dimension, level, 123L, survival,
                modern ? Optional.ofNullable(old) : old, false, false, Optional.empty(), 0, 63);
            String suffix = previous ? "_previous" : "";
            record("respawn" + suffix, "ClientboundRespawn", info, (byte) 0);
            record("login" + suffix, "ClientboundLogin", 392, false, Set.of(level), 20, 8, 8,
                   false, true, false, info, false, false);
        }
        record("dead", "ClientboundSetHealth", 0f, 17, 0f);
        record("death", "ClientboundPlayerCombatKill", 392, call(type("network.chat.Component"), "literal", "Test"));
        record("request_respawn", "ServerboundClientCommand", field(GAME + "ServerboundClientCommandPacket$Action", "PERFORM_RESPAWN"));
        record("load_start", "ClientboundGameEvent", field(GAME + "ClientboundGameEventPacket", "LEVEL_CHUNKS_LOAD_START"), 0f);

        BitSet sky = BitSet.valueOf(new long[]{(1L << 25) | 1});
        BitSet block = BitSet.valueOf(new long[]{(1L << 8) | (1L << 7)});
        if (modern) {
            Object light = make(GAME + "ClientboundLightUpdatePacketData", new BitSet(), new BitSet(),
                sky, block, List.of(), List.of());
            record("light", "ClientboundLightUpdate", -1, 2, light);
        } else {
            Object raw = call(Class.forName("io.netty.buffer.Unpooled"), "buffer");
            try {
                Object buf = make("network.FriendlyByteBuf", raw);
                call(buf, "writeVarInt", -1);
                call(buf, "writeVarInt", 2);
                for (BitSet mask : List.of(new BitSet(), new BitSet(), sky, block)) call(buf, "writeBitSet", mask);
                call(buf, "writeVarInt", 0);
                call(buf, "writeVarInt", 0);
                roundTrip("light", construct(GAME + "ClientboundLightUpdatePacket", buf));
            } finally { call(raw, "release"); }
        }
    }

    private static Object stack(int count) throws Exception {
        return make("world.item.ItemStack", item, count);
    }

    @SuppressWarnings("unchecked")
    private static void inventory() throws Exception {
        Object empty = field("world.item.ItemStack", "EMPTY");
        List<Object> slots = new ArrayList<>(Collections.nCopies(46, empty));
        record("initial", "ClientboundContainerSetContent", 0, 1, slots, empty);
        slots.set(9, stack(4));
        slots.set(36, stack(7));
        slots.set(45, stack(1));
        record("content", "ClientboundContainerSetContent", 0, 257, slots, stack(3));
        record("inventory", "ClientboundSetPlayerInventory", 40, stack(4));
        record("slot", "ClientboundContainerSetSlot", 0, 257, 36, stack(7));
        record("cursor", "ClientboundSetCursorItem", stack(3));
        record("close", "ServerboundContainerClose", 0);
        Object emptyHash = field("network.HashedStack", "EMPTY");
        Object holder = call(stack(1), "typeHolder");
        Object patch = make("network.HashedPatchMap", Map.of(), Set.of());
        Object carried = make("network.HashedStack$ActualItem", holder, 4, patch);
        Map<Integer, Object> changed = (Map<Integer, Object>) Class.forName(
            "it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap").getConstructor().newInstance();
        for (Object mode : type("world.inventory.ContainerInput").getEnumConstants()) {
            record("click_" + mode, "ServerboundContainerClick", 0, 257, (short) 36, (byte) 0,
                   mode, changed, emptyHash);
        }
        Object pick = field("world.inventory.ContainerInput", "PICKUP");
        changed.put(36, make("network.HashedStack$ActualItem", holder, 3, patch));
        record("split", "ServerboundContainerClick", 0, 257, (short) 36, (byte) 1, pick, changed, carried);
        changed.put(36, emptyHash);
        record("empty_slot", "ServerboundContainerClick", 0, 1, (short) 36, (byte) 0, pick, changed, carried);
        String components = "core.component.DataComponents";
        Object modified = make("network.HashedPatchMap", Map.of(field(components, "CUSTOM_NAME"), 0x12345678),
                               Set.of(field(components, "DAMAGE")));
        changed.put(36, make("network.HashedStack$ActualItem", holder, 3, modified));
        record("hashes", "ServerboundContainerClick", 0, 257, (short) 36, (byte) 1, pick, changed, carried);
    }

    private static void itemEntity() throws Exception {
        Object zero = field("world.phys.Vec3", "ZERO");
        Object pos = construct("world.phys.Vec3", -0.5, 65.25, 2.5);
        Object pose = construct("world.entity.PositionMoveRotation", pos, zero, 0f, 0f);
        record("spawn", "ClientboundAddEntity", ENTITY, new UUID(0, ENTITY), -0.5, 65.25, 2.5,
               0f, 0f, field("world.entity.EntityTypes", "ITEM"), 0, zero, 0.0);
        Object key = declared("world.entity.item.ItemEntity", "DATA_ITEM");
        Object data = call(type("network.syncher.SynchedEntityData$DataValue"), "create", key, stack(7));
        record("item_metadata", "ClientboundSetEntityData", ENTITY, List.of(data));
        record("teleport", "ClientboundTeleportEntity", ENTITY, pose, Set.of(), true);
        record("pickup", "ClientboundTakeItemEntity", ENTITY, 392, 7);
        record("remove", "ClientboundRemoveEntities", new int[]{ENTITY});
    }

    private static Object option(String name, Object kind) throws Exception {
        if (type(PARTICLES + "SimpleParticleType").isInstance(kind)) return kind;
        return switch (name) {
            case "block", "block_marker", "falling_dust", "dust_pillar", "block_crumble" ->
                make(PARTICLES + "BlockParticleOption", kind, blockState);
            case "item" -> make(PARTICLES + "ItemParticleOption", kind,
                call(type("world.item.ItemStackTemplate"), "fromStack", stack(7)));
            case "geyser", "geyser_plume" -> make(PARTICLES + "GeyserParticleOptions", kind, 5);
            case "geyser_base", "geyser_poof" -> construct(PARTICLES + "GeyserBaseParticleOptions", kind, 5, 1.5f);
            case "dragon_breath" -> type(PARTICLES + "PowerParticleOption").getMethod("create",
                type(PARTICLES + "ParticleType"), float.class).invoke(null, kind, 1.5f);
            case "dust" -> construct(PARTICLES + "DustParticleOptions", 0x123456, 1.5f);
            case "dust_color_transition" -> construct(PARTICLES + "DustColorTransitionOptions", 0x123456, 0x456789, 1.5f);
            case "effect", "instant_effect" -> type(PARTICLES + "SpellParticleOption").getMethod("create",
                type(PARTICLES + "ParticleType"), int.class, float.class).invoke(null, kind, 0xff123456, 1.5f);
            case "tinted_leaves", "entity_effect", "flash" ->
                call(type(PARTICLES + "ColorParticleOption"), "create", kind, 0xff123456);
            case "sculk_charge" -> construct(PARTICLES + "SculkChargeParticleOptions", 0.25f);
            case "trail" -> make(PARTICLES + "TrailParticleOption", construct("world.phys.Vec3", 0.25, -0.5, 2.0), 0x123456, 257);
            case "shriek" -> make(PARTICLES + "ShriekParticleOption", 257);
            case "vibration" -> make(PARTICLES + "VibrationParticleOption",
                make("world.level.gameevent.BlockPositionSource", make("core.BlockPos", -1, 65, 2)), 257);
            default -> throw new IllegalArgumentException("Missing particle sample: " + name);
        };
    }

    private static void particlePacket(String name, Object value, String serializer) throws Exception {
        Object data = make("network.syncher.SynchedEntityData$DataValue", 8,
            field("network.syncher.EntityDataSerializers", serializer), value);
        record("particle_" + name, "ClientboundSetEntityData", ENTITY, List.of(data));
    }

    private static List<String> particles() throws Exception {
        Object registry = field("core.registries.BuiltInRegistries", "PARTICLE_TYPE");
        List<String> keys = new ArrayList<>();
        Map<String, Object> options = new HashMap<>();
        for (Object kind : (Iterable<?>) registry) {
            String key = call(registry, "getKey", kind).toString().substring("minecraft:".length());
            if ((int) call(registry, "getId", kind) != keys.size()) throw new AssertionError(key);
            keys.add(key);
            Object particle = option(key, kind);
            options.put(key, particle);
            particlePacket(key, particle, "PARTICLE");
        }
        Class<?> either = Class.forName("com.mojang.datafixers.util.Either");
        Object destination = construct("world.level.gameevent.EntityPositionSource",
            call(either, "right", call(either, "right", ENTITY)), 0.25f);
        particlePacket("vibration_entity", make(PARTICLES + "VibrationParticleOption", destination, 258), "PARTICLE");
        particlePacket("mixed_list", List.of(options.get("item"), options.get("block"), options.get("dust"),
            options.get("vibration"), options.get("trail"), options.get("flame")), "PARTICLES");
        for (String name : List.of("flame", "item", "block")) {
            record("level_" + name, "ClientboundLevelParticles", options.get(name), true, false,
                   -0.5, 65.25, 2.5, 0.25f, 0.5f, 0.75f, 1.5f, name.equals("block") ? 257 : 7);
        }
        return keys;
    }

    private static Map<String, Object> mining(Path names) throws Exception {
        Object world = field("world.level.EmptyBlockGetter", "INSTANCE");
        Object origin = make("core.BlockPos", 0, 0, 0);
        Object registry = field("core.registries.BuiltInRegistries", "BLOCK");
        Map<String, Object> result = new TreeMap<>();
        for (String name : Files.readAllLines(names)) {
            Object key = call(type("resources.Identifier"), "withDefaultNamespace", name);
            Object block = ((Optional<?>) call(registry, "get", key)).orElseThrow();
            Object state = call(call(block, "value"), "defaultBlockState");
            if (!(boolean) call(state, "isCollisionShapeFullBlock", world, origin)
                    || (boolean) call(state, "hasBlockEntity") || !(boolean) call(call(state, "getFluidState"), "isEmpty")) {
                throw new AssertionError("Expected a dry full cube: " + name);
            }
            result.put(name, List.of(call(state, "getDestroySpeed", world, origin), call(state, "requiresCorrectToolForDrops")));
        }
        return result;
    }

    public static void main(String[] args) throws Exception {
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        Method load = BlockActionReference.class.getDeclaredMethod("registries");
        load.setAccessible(true);
        registries = load.invoke(null);
        item = field("world.item.Items", "DIAMOND_BLOCK");
        blockState = state("DIAMOND_BLOCK");
        inventory();
        itemEntity();
        bootstrapPackets(args[1].equals("26.3"));
        Map<String, Object> data = new TreeMap<>();
        data.put("particle_keys", particles());
        data.put("mining", mining(Path.of(args[0])));
        data.put("packets", packets);
        data.put("item_lifetime", declared("world.entity.item.ItemEntity", "LIFETIME"));
        data.put("max_slot_count", declared(GAME + "ServerboundContainerClickPacket", "MAX_SLOT_COUNT"));
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("GAMEPLAY=" + call(gson, "toJson", data));
    }
}
