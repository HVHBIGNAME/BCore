/** Encode the native stacks used by the persistent chest fixture in creative slots. */
public final class CreativePatchReference {
    public static void main(String[] args) throws Exception {
        var data = ChestLootReference.creativeSamples(args[0].equals("26.3"));
        Object gson = Class.forName("com.google.gson.Gson").getConstructor().newInstance();
        System.out.println("SURVIVAL=" + NativeAccess.call(gson, "toJson", data));
    }
}
