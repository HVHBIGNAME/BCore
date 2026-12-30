import dev.bcore.app.NativeStatus;

/** Run with -ea -Xcheck:jni on a host JVM. */
public final class NativeStatusSmoke {
    public static void main(String[] args) {
        if (!NativeStatusSmoke.class.desiredAssertionStatus()) throw new AssertionError("Use -ea");
        assert NativeStatus.abiVersion() == 1;
        long handle = NativeStatus.createServer();
        long other = NativeStatus.createServerWithViewDistance(3);
        assert handle > 0 && other > 0 && handle != other;
        try {
            assert NativeStatus.serverProtocol(handle) == 777;
            assert NativeStatus.serverDataVersion(handle) == 5023;
            assert NativeStatus.defaultHealthJson().equals("{\"status\":\"ok\",\"minecraft\":\"26.3\",\"protocol\":777}");
            assert NativeStatus.defaultHealthJson().equals(NativeStatus.healthJson(handle));
            assert NativeStatus.defaultMetricsJson().equals(NativeStatus.metricsJson(handle));
            assert NativeStatus.defaultPlayersJson().equals(NativeStatus.playersJson(handle));
            assert NativeStatus.playersJson(handle).equals("{\"players\":[]}");
            assert NativeStatus.metricsJson(handle).contains("\"view_distance\":8");
            assert NativeStatus.responseJson(other, "/metrics").contains("\"view_distance\":3");
            assert NativeStatus.responseJson(handle, "/unknown") == null;
            assert NativeStatus.responseJson(handle, null) == null;
            System.out.println(NativeStatus.healthJson(handle));
        } finally {
            boolean first = NativeStatus.destroyServer(handle);
            boolean second = NativeStatus.destroyServer(other);
            assert first && second;
        }
        for (long invalid : new long[]{-1, 0, handle, other}) {
            assert NativeStatus.serverProtocol(invalid) == -1;
            assert NativeStatus.serverDataVersion(invalid) == -1;
            assert NativeStatus.healthJson(invalid) == null;
            assert !NativeStatus.destroyServer(invalid);
        }
        System.out.println("NativeStatus: 13 JNI methods OK");
    }
}
