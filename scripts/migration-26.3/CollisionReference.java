import java.lang.reflect.*;
import java.util.*;

/** Query empty-context static collision geometry and native single-axis clips. */
public final class CollisionReference extends TreeReference {
    private static final String LEVEL = "world.level.";
    private static final String SHAPES = "world.phys.shapes.";

    private static List<List<Double>> boxes(Object shape, Field[] coordinates) throws Exception {
        List<List<Double>> result = new ArrayList<>();
        for (Object box : (List<?>) call(shape, "toAabbs")) {
            List<Double> xyz = new ArrayList<>();
            for (Field coordinate : coordinates) xyz.add(coordinate.getDouble(box));
            result.add(xyz);
        }
        return result;
    }

    private static List<Map<String,Object>> clips() throws Exception {
        List<Map<String,Object>> clips = new ArrayList<>();
        Class<?> box = type("world.phys.AABB");
        Constructor<?> ctor = box.getConstructor(double.class, double.class, double.class,
                                                 double.class, double.class, double.class);
        Class<?> axis = type("core.Direction$Axis");
        Method collide = type(SHAPES + "Shapes").getMethod("collide", axis, box, Iterable.class, double.class);
        Object world = field(LEVEL+"EmptyBlockGetter", "INSTANCE");
        Object origin = make("core.BlockPos", 0, 0, 0);
        for (String name : List.of("STONE", "OAK_SLAB", "OAK_STAIRS", "OAK_FENCE", "SNOW", "AIR")) {
            Object block = state(name);
            Object shape = call(block, "getCollisionShape", world, origin);
            for (int a = 0; a < 3; a++) {
                for (double distance : new double[]{-3, -0.25, 0.25, 3}) {
                    Double[] bounds = {0.2, 0.2, 0.2, 0.8, 0.8, 0.8};
                    bounds[a] = distance > 0 ? -1.1 : 1.6;
                    bounds[a+3] = bounds[a] + 0.6;
                    Object body = ctor.newInstance((Object[]) bounds);
                    clips.add(Map.of("state", call(type(LEVEL+"block.Block"), "getId", block),
                        "axis", a, "bounds", bounds, "distance", distance,
                        "clipped", collide.invoke(null, axis.getEnumConstants()[a], body, List.of(shape), distance)));
                }
            }
        }
        return clips;
    }

    public static void main(String[] args) throws Exception {
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        NativeWorldgenRegistries.load();
        Class<?> state = type(LEVEL + "block.state.BlockState");
        Object world = field(LEVEL + "EmptyBlockGetter", "INSTANCE");
        Object origin = make("core.BlockPos", 0, 0, 0);
        Method shapeOf = state.getMethod("getCollisionShape", type(LEVEL+"BlockGetter"), type("core.BlockPos"));
        Method offset = state.getMethod("hasOffsetFunction");
        Method getBlock = state.getMethod("getBlock");
        Method dynamic = type(LEVEL+"block.Block").getMethod("hasDynamicShape");
        Method getId = type(LEVEL+"block.Block").getMethod("getId", state);
        Method fluid = state.getMethod("getFluidState");
        Method empty = type(LEVEL+"material.FluidState").getMethod("isEmpty");
        Field[] coordinates = new Field[6];
        int at = 0;
        for (String key : List.of("minX", "minY", "minZ", "maxX", "maxY", "maxZ")) {
            coordinates[at++] = type("world.phys.AABB").getField(key);
        }
        Map<List<List<Double>>, Integer> shapes = new LinkedHashMap<>();
        shapes.put(List.of(), 0);
        List<Integer> ids = new ArrayList<>();
        List<Integer> fluids = new ArrayList<>();
        Map<Object, Integer> byIdentity = new IdentityHashMap<>();
        for (Object s : (Iterable<?>) field(LEVEL+"block.Block", "BLOCK_STATE_REGISTRY")) {
            if ((int) getId.invoke(null,s) != ids.size()) throw new AssertionError("state order");
            if (!(boolean) empty.invoke(fluid.invoke(s))) fluids.add(ids.size());
            if ((boolean) dynamic.invoke(getBlock.invoke(s)) || (boolean) offset.invoke(s)) {
                ids.add(-1);
                continue;
            }
            Object shape = shapeOf.invoke(s,world,origin);
            Integer index = byIdentity.get(shape);
            if (index == null) {
                index = shapes.computeIfAbsent(boxes(shape,coordinates), k -> shapes.size());
                byIdentity.put(shape, index);
            }
            ids.add(index);
        }
        Map<String,Object> result = new TreeMap<>();
        result.put("shapes", shapes.keySet());
        result.put("ids", ids);
        result.put("fluids", fluids);
        result.put("clips", clips());
        Object dimensions = call(field("world.entity.EntityTypes", "ITEM"), "getDimensions");
        result.put("item", List.of(call(dimensions,"width"), call(dimensions,"height")));
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("COLLISION=" + call(gson,"toJson",result));
    }
}
