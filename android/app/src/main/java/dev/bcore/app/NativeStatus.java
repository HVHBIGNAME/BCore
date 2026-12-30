package dev.bcore.app;

/** Read-only JNI bridge to bcore-ffi (libbcore_jni.so). */
public final class NativeStatus {
    static {
        System.loadLibrary("bcore_jni");
    }

    private NativeStatus() {}

    public static native int abiVersion();
    public static native long createServer();
    public static native long createServerWithViewDistance(int viewDistance);
    public static native boolean destroyServer(long handle);
    public static native String defaultHealthJson();
    public static native String defaultMetricsJson();
    public static native String defaultPlayersJson();
    public static native String healthJson(long handle);
    public static native String metricsJson(long handle);
    public static native String playersJson(long handle);
    public static native int serverProtocol(long handle);
    public static native int serverDataVersion(long handle);
    public static native String responseJson(long handle, String path);
}
