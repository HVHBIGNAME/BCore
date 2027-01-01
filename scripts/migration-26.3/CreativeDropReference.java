import java.util.*;

/** Exercise the server's negative creative slot handler and its TickThrottler. */
public final class CreativeDropReference {
    private static final String LISTENER = "server.network.ServerGamePacketListenerImpl";
    private static final String PACKET = "ServerboundSetCreativeModeSlotPacket";
    private static boolean creative;
    private static Object listener, throttle, random;

    public static class Inputs {
        public static boolean hasInfiniteMaterials() { return creative; }
        public static Object getPlainTextName() { return "Builder"; }
    }

    public static final class ModernInputs {
        public static boolean hasInfiniteMaterials() { return creative; }
        public static Object getPlainTextName() { return "Builder"; }
        public static boolean swing(Object hand, Object animation, boolean broadcast) { return true; }
    }

    private static Object call(Object target, String name, Object... args) throws Exception {
        return NativeAccess.call(target, name, args);
    }

    private static Object packet(int slot, String name, int count) throws Exception {
        Object stack = count == 0 ? NativeAccess.constant("world.item.ItemStack", "EMPTY")
            : NativeAccess.make("world.item.ItemStack", NativeAccess.constant("world.item.Items", name), count);
        if (name.equals("IRON_PICKAXE")) call(stack, "setDamageValue", 41);
        String key = slot + "/" + name + "/" + count;
        SurvivalReference.packet(key, PACKET, slot, stack);
        return NativeAccess.make("network.protocol.game." + PACKET, slot, stack);
    }

    private static List<Object> apply(int ticks, Object packet) throws Exception {
        for (int i=0; i<ticks; i++) call(throttle, "tick");
        int before = ItemDropReference.spawned.size();
        call(listener, "handleSetCreativeModeSlot", packet);
        int size = ItemDropReference.spawned.size();
        if (size > before) {
            Object drop = ItemDropReference.spawned.get(before);
            if (size != before + 1 || NativeAccess.field(drop, "thrower") == null
                    || (int)NativeAccess.field(drop,"pickupDelay") != 40) throw new AssertionError("drop");
        }
        Object stack = call(packet, "itemStack");
        return List.of(ticks, creative, call(packet, "slotNum"), call(stack, "getCount"),
            NativeAccess.field(throttle, "count"), size > before);
    }

    public static void main(String[] args) throws Exception {
        ItemDropReference.bootstrap(args[0].equals("26.3") ? ModernInputs.class : Inputs.class);
        Object server = ItemDropReference.LevelInputs.getServer();
        TreeEffectReference.setField(server,"server.MinecraftServer","packetProcessor",
            NativeAccess.make("network.PacketProcessor",Thread.currentThread()));
        Object player = SurvivalReference.player;
        call(player, "setUUID", UUID.fromString("a1b1b4de-45be-3659-b2e1-5c9a1693e63b"));
        random = call(NativeAccess.type("util.RandomSource"), "create", -42L);
        TreeEffectReference.setField(player,"world.entity.Entity","random",random);
        TreeEffectReference.setField(player,"world.entity.Entity","eyeHeight",1.62f);
        listener = TreeEffectReference.allocate(NativeAccess.type(LISTENER));
        TreeEffectReference.setField(listener,LISTENER,"player",player);
        // Constructor parameters of the pinned packet listeners in both releases.
        throttle = NativeAccess.make("util.TickThrottler",20,1480);
        TreeEffectReference.setField(listener,LISTENER,"dropSpamThrottler",throttle);
        List<Object> rows = new ArrayList<>();
        Object one = packet(-1,"BREAD",1);
        rows.add(apply(0,one));
        creative = true;
        rows.add(apply(0,packet(-1,"AIR",0)));
        rows.add(apply(0,packet(0,"BREAD",1)));
        rows.add(apply(0,packet(46,"BREAD",1)));
        rows.add(apply(0,packet(-999,"BREAD",64)));
        rows.add(apply(0,packet(-32768,"BREAD",3)));
        rows.add(apply(0,packet(-1,"IRON_PICKAXE",1)));
        for (int i=0; i<75; i++) rows.add(apply(0,one));
        for (int ticks : new int[]{1, 0, 18, 1, 1, 0, 100, 1500}) rows.add(apply(ticks,one));
        ItemDropReference.checkProblems();
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + call(gson,"toJson",Map.of("cases",rows,"continuation",call(random,"nextLong").toString(),
            "packets",SurvivalReference.packets)));
    }
}
