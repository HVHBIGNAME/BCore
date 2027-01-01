import java.security.MessageDigest;
import java.util.*;

/** Observe vanilla fluid gradients and full level ticks over fixed Overworld cells. */
public final class ItemFlowReference {
    private static final Map<TreeReference.Pos,Object> cells = ItemDropReference.cells;
    private static final List<Object> paths = new ArrayList<>();
    private static final List<Object> vectors = new ArrayList<>();
    private static final List<String> saves = new ArrayList<>();
    private static Object level, origin, stone, air, waterlogged, wall;

    private static Object call(Object target, String method, Object... args) throws Exception {
        return NativeAccess.call(target, method, args);
    }

    private static int id(Object state) throws Exception {
        return (int)call(NativeAccess.type("world.level.block.Block"), "getId", state);
    }

    private static Object liquid(String name, int height) throws Exception {
        Object property = NativeAccess.constant("world.level.block.LiquidBlock", "LEVEL");
        return call(TreeReference.state(name), "setValue", property, height);
    }

    private static double[] xyz(Object vector) throws Exception {
        return new double[]{(double)call(vector, "x"), (double)call(vector, "y"), (double)call(vector, "z")};
    }

    private static Map<String,Object> properties(boolean modern) throws Exception {
        MessageDigest hash = MessageDigest.getInstance("SHA-256");
        Object tag = modern ? NativeAccess.constant("tags.BlockTags", "BLOCKS_FLUID_FLOW") : null;
        // Resolve is(TagKey) explicitly; the erased is(Object) checks a single block.
        var inTag = NativeAccess.type("world.level.block.state.BlockState").getMethod("is", NativeAccess.type("tags.TagKey"));
        Object falling = NativeAccess.constant("world.level.material.FlowingFluid", "FALLING");
        Class<?> ice = NativeAccess.type("world.level.block.IceBlock");
        List<Object> faces = new ArrayList<>();
        for (String name : List.of("NORTH", "EAST", "SOUTH", "WEST")) {
            faces.add(NativeAccess.constant("core.Direction", name));
        }
        int count = 0, blocked = 0;
        List<Integer> falls = new ArrayList<>();
        for (Object state : (Iterable<?>)NativeAccess.constant("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            if (id(state) != count++) throw new AssertionError("state order");
            boolean barrier = modern ? (boolean)inTag.invoke(state, tag) : (boolean)call(state, "blocksMotion");
            Object fluid = call(state, "getFluidState");
            boolean down = !(boolean)call(fluid, "isEmpty") && (boolean)call(fluid, "getValue", falling);
            int mask = 0;
            if (!ice.isInstance(call(state, "getBlock"))) {
                for (int n = 0; n < faces.size(); n++) {
                    if ((boolean)call(state, "isFaceSturdy", level, origin, faces.get(n))) mask |= 1 << n;
                }
            }
            if (barrier) blocked++;
            if (down) falls.add(count - 1);
            hash.update((byte)((barrier ? 1 : 0) | (down ? 2 : 0) | mask << 2));
        }
        return Map.of("states", count, "barriers", blocked, "falling", falls,
            "sha256", HexFormat.of().formatHex(hash.digest()));
    }

    private static void put(int x, int y, int z, Object state) {
        cells.put(new TreeReference.Pos(x, y, z), state);
    }

    private static void vector(Object center, Object east, Object below, Object above,
                               Object north, Object south, Object west) throws Exception {
        cells.clear();
        put(8, 65, 8, center);
        put(9, 65, 8, east);
        put(9, 64, 8, below);
        put(9, 66, 8, above);
        put(8, 65, 7, north);
        put(8, 65, 9, south);
        put(7, 65, 8, west);
        List<Integer> ids = new ArrayList<>();
        for (Object state : cells.values()) ids.add(id(state));
        Object fluid = call(center, "getFluidState");
        vectors.add(List.of(ids, xyz(call(fluid, "getFlow", level, origin))));
    }

    private static void gradients(String name, Object other) throws Exception {
        Object[] levels = new Object[16];
        for (int n=0; n<16; n++) levels[n] = liquid(name, n);
        for (Object center : levels) {
            for (int e : new int[]{0, 1, 4, 7, 8, 15}) {
                vector(center, levels[e], stone, air, levels[2], levels[6], levels[3]);
            }
            for (Object east : List.of(air, stone, other, waterlogged, wall, TreeReference.state("COBWEB"))) {
                vector(center, east, levels[3], air, levels[7], air, air);
            }
            vector(center, air, other, air, air, air, air);
            vector(center, air, stone, air, air, air, air);
        }
        for (String block : List.of("STONE", "ICE", "FROSTED_ICE", "PACKED_ICE", "BLUE_ICE", "OAK_LEAVES",
                                    "OAK_STAIRS", "OAK_SLAB", "GLASS", "SOUL_SAND")) {
            Object face = TreeReference.state(block);
            vector(levels[8], face, stone, air, air, air, air);
            vector(levels[8], air, stone, face, levels[1], air, air);
            vector(levels[15], air, stone, air, face, air, levels[3]);
            vector(levels[15], air, stone, air, air, face, levels[3]);
        }
        if (name.equals("WATER")) {
            vector(waterlogged, levels[2], stone, air, levels[7], air, air);
            for (String grate : List.of("COPPER_GRATE", "WAXED_OXIDIZED_COPPER_GRATE")) {
                Object state = call(ItemDropReference.blockState(grate), "setValue",
                    NativeAccess.constant("world.level.block.state.properties.BlockStateProperties", "WATERLOGGED"), true);
                vector(state, stone, stone, air, levels[3], air, air);
            }
        }
    }

    private static void path(String key, double x, double y, double z, double vx, double vy, double vz,
                             boolean grounded, int ticks) throws Exception {
        Object item = ItemDropReference.entity(1, "NETHERITE_INGOT", 3, 7, 10);
        call(item, "setId", 513);
        call(item, "setPos", x, y, z);
        call(item, "setDeltaMovement", vx, vy, vz);
        call(item, "setOnGround", grounded);
        call(NativeAccess.field(item, "random"), "setSeed", -42L);
        List<Object> blocks = new ArrayList<>(), rows = new ArrayList<>();
        for (var cell : cells.entrySet()) {
            var p = cell.getKey();
            blocks.add(List.of(p.x(), p.y(), p.z(), id(cell.getValue())));
        }
        for (int n=1; n<=ticks; n++) {
            ItemDropReference.searches = 0;
            call(level, "tickNonPassenger", item);
            if (!(boolean)call(item, "isAlive") || (int)NativeAccess.field(item, "tickCount") != n) {
                throw new AssertionError(key + " tick " + n);
            }
            rows.add(List.of(xyz(call(item, "position")), xyz(call(item, "getDeltaMovement")),
                call(item, "onGround"), NativeAccess.field(item, "fallDistance"), ItemDropReference.searches));
            if (n == 5 && key.endsWith("/channel")) saves.add(ItemDropReference.roundTrip(item));
        }
        paths.add(Map.of("name", key, "cells", blocks, "position", new double[]{x,y,z},
            "motion", new double[]{vx,vy,vz}, "grounded", grounded, "ticks", rows));
    }

    private static void paths(String name) throws Exception {
        String prefix = name + "/";
        cells.clear();
        for (int i=0; i<8; i++) put(i-3, 65, 2, liquid(name, i));
        path(prefix+"channel", -2.5,65.08,2.5, 0.,0.,0., false, 56);
        path(prefix+"entry", -2.5,66.5,2.5, 0.06,-0.1,0., false, 35);
        path(prefix+"opposed", 0.25,65.12,2.5, -0.12,0.003,0., false, 24);
        path(prefix+"ground", 3.5,65.,2.5, 0.,0.,0., true, 40);
        for (double speed : new double[]{0., 0.00299, 0.003, -0.003, 0.03}) {
            path(prefix+"speed/"+speed, -1.5,65.3,2.5, speed,0.,0., false, 2);
        }
        double top = 65. + (float)call(call(liquid(name, 2),"getFluidState"), "getOwnHeight");
        for (double depth : new double[]{0.0009, 0.001, 0.003, 0.0032, 0.1, 0.10001, 0.4}) {
            path(prefix+"shallow/"+depth, -0.5,top-depth,2.5, 0.,0.,0., false, 2);
        }
        cells.clear();
        put(-1,65,-1,liquid(name, 6));
        put(0,65,-1,liquid(name, 2));
        put(-1,65,0,liquid(name, 0));
        put(0,65,0,liquid(name, 5));
        put(-1,65,-2,liquid(name, 4));
        put(1,65,-1,liquid(name, 1));
        put(-1,66,0,liquid(name, 3));
        for (double y : new double[]{65.05, 65.21, 65.29, 65.85}) {
            path(prefix+"corner/"+y, -0.03,y,0.03, -0.002,0.,0.001, false, 16);
        }
        cells.clear();
        put(0,65,0,liquid(name, 8));
        put(1,65,0,stone);
        path(prefix+"fall", 0.5,65.65,0.5, 0.,0.,0., false, 24);
        put(0,65,1,liquid(name, 5));
        path(prefix+"fall-side", 0.5,65.35,0.5, 0.,0.,0., false, 24);
        cells.clear();
        put(0,65,0,liquid(name, 0));
        put(1,64,0,liquid(name, 4));
        path(prefix+"ledge", 0.5,65.25,0.5, 0.,0.,0., false, 36);
        put(1,65,0,wall);
        path(prefix+"wall", 0.5,65.25,0.5, 0.,0.,0., false, 5);
    }

    public static void main(String[] args) throws Exception {
        ItemDropReference.bootstrap();
        ItemDropReference.enableFluids();
        level = SurvivalReference.level;
        TreeEffectReference.setField(level, "server.level.ServerLevel", "players", List.of());
        origin = NativeAccess.make("core.BlockPos", 8, 65, 8);
        air = TreeReference.state("AIR");
        stone = TreeReference.state("STONE");
        waterlogged = call(TreeReference.state("OAK_SLAB"), "setValue",
            NativeAccess.constant("world.level.block.SlabBlock", "WATERLOGGED"), true);
        wall = call(TreeReference.state("RESIN_BRICK_WALL"), "setValue",
            NativeAccess.constant("world.level.block.WallBlock", "UP"), false);
        var properties = properties(args[0].equals("26.3"));
        gradients("WATER", TreeReference.state("LAVA"));
        gradients("LAVA", TreeReference.state("WATER"));
        paths("WATER");
        paths("LAVA");
        cells.clear();
        put(0,65,0,liquid("WATER", 0));
        put(1,65,0,liquid("WATER", 1));
        put(0,65,1,liquid("LAVA", 0));
        put(0,65,2,liquid("LAVA", 2));
        path("mixed", 0.5,65.25,1., 0.,0.,0., false, 12);
        cells.clear();
        put(0,65,0,waterlogged);
        put(1,65,0,liquid("WATER", 1));
        path("slab", 0.5,65.5,0.5, 0.,0.,0., false, 18);
        ItemDropReference.checkProblems();
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", Map.of("properties", properties,
            "vectors", vectors, "paths", paths, "saves", saves)));
    }
}
