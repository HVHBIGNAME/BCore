import java.util.*;

/** Observe the reloaded item catalog, then round-trip plain stacks at their native limits. */
public final class ItemCatalogReference {
    private static final String BUILTINS = "core.registries.BuiltInRegistries";

    private static Object call(Object obj, String name, Object... args) throws Exception {
        return NativeAccess.call(obj, name, args);
    }

    private static Object field(String type, String name) throws Exception {
        return NativeAccess.constant(type, name);
    }

    private static List<Object> entries(String name) throws Exception {
        Object registry = field(BUILTINS, name);
        List<Object> rows = new ArrayList<>();
        for (Object entry : (Iterable<?>)registry) {
            rows.add(Map.of("key", call(registry, "getKey", entry).toString(), "id", call(registry, "getId", entry)));
        }
        return rows;
    }

    private static List<String> transientTypes(Object item) throws Exception {
        List<String> result = new ArrayList<>();
        for (Object component : (Iterable<?>)call(item, "components")) {
            Object type = call(component, "type");
            if ((boolean)call(type, "isTransient")) {
                result.add(call(field(BUILTINS, "DATA_COMPONENT_TYPE"), "getKey", type).toString());
            }
        }
        Collections.sort(result);
        return result;
    }

    @SuppressWarnings("unchecked")
    private static void click(String name, Object stack, int count, Object patch) throws Exception {
        Object hashed = NativeAccess.make("network.HashedStack$ActualItem", call(stack, "typeHolder"), count, patch);
        Map<Integer,Object> changes = (Map<Integer,Object>)Class.forName(
            "it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap").getConstructor().newInstance();
        changes.put(36, hashed);
        SurvivalReference.packet(name, "ServerboundContainerClickPacket", 0, 257, (short)36, (byte)0,
            field("world.inventory.ContainerInput", "PICKUP"), changes, hashed);
    }

    private static void packets(String name, Object item, int count, Object patch) throws Exception {
        Object stack = NativeAccess.make("world.item.ItemStack", item, count);
        if ((boolean)call(stack, "isEmpty") || (int)call(stack, "getMaxStackSize") != count) {
            throw new AssertionError(name);
        }
        SurvivalReference.packet("inventory/" + name, "ClientboundSetPlayerInventoryPacket", 8, stack);
        SurvivalReference.packet("creative/" + name, "ServerboundSetCreativeModeSlotPacket", 36, stack);
        SurvivalReference.packet("cursor/" + name, "ClientboundSetCursorItemPacket", stack);
        SurvivalReference.packet("slot/" + name, "ClientboundContainerSetSlotPacket", 1, 257, 26, stack);
        Object accessor = NativeAccess.field(NativeAccess.type("world.entity.item.ItemEntity"), "DATA_ITEM");
        Object value = call(NativeAccess.type("network.syncher.SynchedEntityData$DataValue"), "create", accessor, stack);
        SurvivalReference.packet("metadata/" + name, "ClientboundSetEntityDataPacket", 513, List.of(value));
        click("click/" + name, stack, count, patch);
        if (name.equals("minecraft:poplar_planks")) {
            String types = "core.component.DataComponents";
            Object modified = NativeAccess.make("network.HashedPatchMap", Map.of(field(types, "COOKING_FUEL"), 0x12345678),
                Set.of(field(types, "INTERACT_ANIMATION")));
            click("exclusive", stack, count, modified);
        }
    }

    public static void main(String[] args) throws Exception {
        Map<String,Object> data = ChestLootReference.capture(args[0].equals("26.3"));
        SurvivalReference.packets.clear();
        Object patch = NativeAccess.make("network.HashedPatchMap", Map.of(), Set.of());
        Object items = field(BUILTINS, "ITEM");
        List<Object> rows = new ArrayList<>();
        List<String> blockEntities = new ArrayList<>();
        for (Object item : (Iterable<?>)items) {
            String name = call(items, "getKey", item).toString();
            int limit = (int)call(call(item, "getDefaultInstance"), "getMaxStackSize");
            rows.add(List.of(call(items, "getId", item), name, limit, transientTypes(item)));
            if (NativeAccess.type("world.item.BlockItem").isInstance(item)
                    && (boolean)call(call(call(item, "getBlock"), "defaultBlockState"), "hasBlockEntity")) {
                blockEntities.add(name);
            }
            if (!name.equals("minecraft:air")) packets(name, item, limit, patch);
        }
        data.put("rows", rows);
        data.put("block_entities", blockEntities);
        data.put("component_types", entries("DATA_COMPONENT_TYPE"));
        data.put("potions", entries("POTION"));
        data.put("wire", SurvivalReference.packets);
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson, "toJson", data));
    }
}
