import java.util.ArrayList;
import java.util.List;

/** Reuse the native face and snow queries without constructing a chunk generator. */
public final class LightCatalogReference extends LightingReference {
    public static void main(String[] args) throws Exception {
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        registries = NativeWorldgenRegistries.load();
        biomeRegistry = call(registries, "lookupOrThrow", field("core.registries.Registries", "BIOME"));
        air = state("AIR");
        px = type("core.Vec3i").getMethod("getX");
        py = type("core.Vec3i").getMethod("getY");
        pz = type("core.Vec3i").getMethod("getZ");
        List<int[]> updates = new ArrayList<>();
        for (Object state : (Iterable<?>) field("world.level.block.Block", "BLOCK_STATE_REGISTRY")) {
            int id = (int) call(type("world.level.block.Block"), "getId", state);
            if (id != statesById.size()) throw new AssertionError(id);
            statesById.add(state);
            stateIds.put(state, id);
            int flags = (boolean) call(state, "useShapeForLightOcclusion") ? 1 : 0;
            if ((boolean) call(type("world.level.lighting.LightEngine"), "isEmptyShape", state)) flags |= 2;
            if (!updates.isEmpty() && updates.getLast()[2] == flags) updates.getLast()[1]++;
            else updates.add(new int[]{id, id + 1, flags});
        }
        var catalog = lightCatalog();
        catalog.put("update_state_ranges", updates);
        System.out.println("SURVIVAL=" + call(gson, "toJson", catalog));
    }
}
