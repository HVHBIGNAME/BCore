import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;

/** Place the five solid poplar blocks against each face of a stone block. */
public final class PoplarReference {
    private static Object call(Object target, String method, Object... args) throws Exception {
        return NativeAccess.call(target, method, args);
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(null);
        Object items = NativeAccess.constant("core.registries.BuiltInRegistries", "ITEM");
        Object hand = NativeAccess.constant("world.InteractionHand", "MAIN_HAND");
        Object origin = NativeAccess.make("core.BlockPos", 15, 64, 0);
        Object center = call(NativeAccess.type("world.phys.Vec3"), "atCenterOf", origin);
        Class<?> blocks = NativeAccess.type("world.level.block.Block");
        Map<String,Object> rules = new TreeMap<>();
        for (String name : List.of("poplar_planks", "poplar_log", "poplar_wood",
                "stripped_poplar_log", "stripped_poplar_wood")) {
            Object key = call(NativeAccess.type("resources.Identifier"), "withDefaultNamespace", name);
            Object item = call(items, "getValue", key);
            if (!key.equals(call(items, "getKey", item))) throw new AssertionError(key);
            Object stack = NativeAccess.make("world.item.ItemStack", item, 1);
            Object block = call(item, "getBlock");
            List<Object> placements = new ArrayList<>();
            for (Object face : NativeAccess.type("core.Direction").getEnumConstants()) {
                Object hit = NativeAccess.make("world.phys.BlockHitResult", center, face, origin, false);
                Object context = NativeAccess.make("world.item.context.BlockPlaceContext",
                    SurvivalReference.player, hand, stack, hit);
                Object pos = call(origin, "relative", face);
                Object state = call(block, "getStateForPlacement", context);
                Object shape = call(state, "getCollisionShape", SurvivalReference.level, pos);
                if (!pos.equals(call(context, "getClickedPos")) || (boolean)call(state, "hasBlockEntity")
                        || !(boolean)call(call(state, "getFluidState"), "isEmpty")
                        || !(boolean)call(blocks, "isShapeFullBlock", shape)) throw new AssertionError(key);
                placements.add(List.of(face.toString(), call(blocks, "getId", state),
                    call(state, "getDestroySpeed", SurvivalReference.level, pos), call(state, "requiresCorrectToolForDrops")));
                SurvivalReference.packet(name + "/" + face, "ClientboundBlockUpdatePacket", pos, state);
            }
            rules.put(name, Map.of("item", call(items, "getId", item), "limit", call(stack, "getMaxStackSize"),
                "placements", placements));
        }
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", Map.of("rules", rules, "packets", SurvivalReference.packets)));
    }
}
