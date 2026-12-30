plugins {
    id("com.android.application")
}

tasks.named("preBuild") {
    doFirst {
        check(!fileTree("src/main/jniLibs").matching { include("*/libbcore_jni.so") }.isEmpty) {
            "Build a native library with scripts/build-android-jni.py before packaging."
        }
    }
}

android {
    namespace = "dev.bcore.app"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.bcore.app"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "0.7.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
