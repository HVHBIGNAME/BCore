import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** Read the release's two dependency pyramids and the ticket ceilings used by holders. */
public class ChunkGraphReference extends FeatureDependencyReference {
    static Map<String, Object> tickets() throws Exception {
        Class<?> level = type("server.level.ChunkLevel");
        Map<String, Integer> levels = new LinkedHashMap<>();
        for (Object status : (List<?>) call(type(STATUS), "getStatusList")) {
            levels.put(statusName(status), (int) call(level, "byStatus", status));
        }
        Map<String, Integer> fullLevels = new LinkedHashMap<>();
        for (Object status : type("server.level.FullChunkStatus").getEnumConstants()) {
            fullLevels.put(((Enum<?>) status).name(), (int) call(level, "byStatus", status));
        }
        List<Object> rows = new ArrayList<>();
        for (int value = 0; value <= 255; value++) {
            Object ceiling = call(level, "generationStatus", value);
            rows.add(List.of(ceiling == null ? "unloaded" : statusName(ceiling),
                ((Enum<?>) call(level, "fullStatus", value)).name(),
                call(level, "isLoaded", value), call(level, "isBlockTicking", value),
                call(level, "isEntityTicking", value)));
        }
        return Map.of("by_status", levels, "by_full_status", fullLevels, "by_level", rows,
            "max_level", field("server.level.ChunkLevel", "MAX_LEVEL"),
            "radius_around_full", field("server.level.ChunkLevel", "RADIUS_AROUND_FULL_CHUNK"));
    }

    public static void main(String[] args) throws Exception {
        call(type("SharedConstants"), "tryDetectVersion");
        call(type("server.Bootstrap"), "bootStrap");
        Map<String, Object> graph = capture();
        graph.put("tickets", tickets());
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("CHUNK_GRAPH=" + call(gson, "toJson", graph));
    }
}
