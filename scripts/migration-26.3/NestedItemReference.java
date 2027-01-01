import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Optional;

/** Native packets for optional decorations and stack templates within other templates. */
public final class NestedItemReference {
    private static Object stack(String name, int count) throws Exception {
        Object registry = NativeAccess.constant("core.registries.BuiltInRegistries", "ITEM");
        Object key = NativeAccess.call(NativeAccess.type("resources.Identifier"), "withDefaultNamespace",
            name.toLowerCase(Locale.ROOT));
        Object item = NativeAccess.call(registry, "getValue", key);
        if (!key.equals(NativeAccess.call(registry, "getKey", item))) throw new AssertionError(key);
        return NativeAccess.make("world.item.ItemStack", item, count);
    }

    private static Object template(Object stack) throws Exception {
        return NativeAccess.call(NativeAccess.type("world.item.ItemStackTemplate"), "fromStack", stack);
    }

    private static void set(Object stack, String key, Object value) throws Exception {
        NativeAccess.call(stack, "set", NativeAccess.constant("core.component.DataComponents", key), value);
    }

    private static void sample(String key, Object value) throws Exception {
        SurvivalReference.packet(key + "/cursor", "ClientboundSetCursorItemPacket", value);
        SurvivalReference.packet(key + "/creative", "ServerboundSetCreativeModeSlotPacket", 36, value);
    }

    private static Optional<Object> decoration(boolean modern, String name) throws Exception {
        if (name == null) return Optional.empty();
        return Optional.of(modern ? template(stack(name, 1)) : NativeAccess.constant("world.item.Items", name));
    }

    private static void pots(boolean modern) throws Exception {
        for (int mask = 1; mask < 16; mask++) {
            Object pot = stack("DECORATED_POT", 1);
            Object[] sides = new Object[4];
            String[] patterns = {"ARCHER", "BLADE", "HEART", "SKULL"};
            for (int i = 0; i < 4; i++) {
                String name = (mask & (1 << i)) == 0 ? null : patterns[i] + "_POTTERY_SHERD";
                sides[i] = decoration(modern, name);
            }
            set(pot, "POT_DECORATIONS", NativeAccess.make("world.level.block.entity.PotDecorations", sides));
            sample("pot/" + mask, pot);
            if (modern && mask != 15) {
                for (int i = 0; i < 4; i++) {
                    if ((mask & (1 << i)) == 0) sides[i] = decoration(true, "BRICK");
                }
                set(pot, "POT_DECORATIONS", NativeAccess.make("world.level.block.entity.PotDecorations", sides));
                sample("brick/" + mask, pot);
            }
        }
    }

    private static void contents(String name, String item) throws Exception {
        Object bundle = stack("BUNDLE", 1);
        set(bundle, "BUNDLE_CONTENTS", NativeAccess.make("world.item.component.BundleContents",
            List.of(template(stack("BREAD", 3)), template(stack(item, 7)))));
        sample(name + "/bundle", bundle);
        Object sword = stack("IRON_SWORD", 1);
        set(sword, "DAMAGE", 215);
        Object box = stack("SHULKER_BOX", 1);
        set(box, "CONTAINER", NativeAccess.call(NativeAccess.type("world.item.component.ItemContainerContents"),
            "fromItems", List.of(bundle, NativeAccess.constant("world.item.ItemStack", "EMPTY"), sword)));
        sample(name + "/box", box);
        set(box, "CONTAINER", NativeAccess.call(NativeAccess.type("world.item.component.ItemContainerContents"),
            "fromItems", Collections.nCopies(27, bundle)));
        sample(name + "/full", box);
    }

    public static void main(String[] args) throws Exception {
        SurvivalReference.bootstrap(null);
        boolean modern = args[0].equals("26.3");
        pots(modern);
        contents("shared", "CHERRY_LOG");
        if (modern) contents("exclusive", "BLUE_CUSHION");
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + NativeAccess.call(gson, "toJson", Map.of("packets", SurvivalReference.packets)));
    }
}
