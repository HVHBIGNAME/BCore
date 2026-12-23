import java.lang.reflect.Method;
import java.lang.reflect.Proxy;

public class NoiseReference {
    private static Object call(Object target, String name, Class<?>[] types, Object... args)
            throws Exception {
        Method method = target.getClass().getMethod(name, types);
        method.setAccessible(true);
        return method.invoke(target, args);
    }

    private static Object staticCall(Class<?> owner, String name, Class<?>[] types, Object... args)
            throws Exception {
        Method method = owner.getMethod(name, types);
        method.setAccessible(true);
        return method.invoke(null, args);
    }

    public static void main(String[] args) throws Exception {
        long seed = Long.parseLong(args[0]);
        String name = args[1];
        int baseOctave = Integer.parseInt(args[2]);
        int octaveCount = Integer.parseInt(args[3]);
        double baseAmplitude = Double.parseDouble(args[4]);

        Class<?> normalNoise = Class.forName("net.minecraft.world.level.levelgen.synth.NormalNoise");
        Object builder = staticCall(normalNoise, "builder", new Class<?>[0]);
        call(builder, "setBaseOctave", new Class<?>[] { int.class }, baseOctave);
        call(builder, "setOctaveCount", new Class<?>[] { int.class }, octaveCount);
        call(builder, "setBaseAmplitude", new Class<?>[] { double.class }, baseAmplitude);
        for (int i = 5; i < args.length; i += 2) {
            call(builder, "setAmplitudeModifier", new Class<?>[] { int.class, double.class },
                    Integer.parseInt(args[i]), Double.parseDouble(args[i + 1]));
        }
        Object built = call(builder, "build", new Class<?>[0]);

        Class<?> algorithm = Class.forName("net.minecraft.world.level.levelgen.WorldgenRandom$Algorithm");
        Object xoroshiro = Enum.valueOf(algorithm.asSubclass(Enum.class), "XOROSHIRO");
        Object root = call(xoroshiro, "newInstance", new Class<?>[] { long.class }, seed);
        Class<?> randomSource = Class.forName("net.minecraft.util.RandomSource");
        Object factory = call(root, "forkPositional", new Class<?>[0]);
        Class<?> positionalFactory = Class.forName("net.minecraft.world.level.levelgen.PositionalRandomFactory");
        Method fromHash = positionalFactory.getMethod("fromHashOf", String.class);
        Object random = fromHash.invoke(factory, name);
        Object noise = call(built, "create", new Class<?>[] { randomSource }, random);
        for (int i = 0; i < 5; i++) {
            double x = i * 12.5 - 3.25;
            double y = 64.0 + i * 17.0;
            double z = i * 7.5 + 1.5;
            Object value = call(noise, "get", new Class<?>[] { double.class, double.class, double.class }, x, y, z);
            System.out.println(x + "," + y + "," + z + "=" + value);
        }
    }
}
