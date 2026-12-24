plugins {
    id("com.android.application")
}

val abiSplitsEnabled = providers.gradleProperty("abiSplits")
    .map { it.equals("true", ignoreCase = true) }
    .getOrElse(false)
val requestedAbis = providers.gradleProperty("abiList")
    .map { raw -> raw.split(",").map { it.trim() }.filter { it.isNotEmpty() } }
    .getOrElse(listOf("arm64-v8a", "armeabi-v7a", "x86_64"))

android {
    namespace = "com.pommemc.client"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.pommemc.client"
        // Android 10, the first with a Vulkan 1.1 loader everywhere.
        minSdk = 29
        targetSdk = 35
        versionCode = 1
        versionName = "0.1-tfg"
        if (!abiSplitsEnabled) {
            ndk {
                abiFilters += "arm64-v8a"
            }
        }
    }

    if (abiSplitsEnabled) {
        splits {
            abi {
                isEnable = true
                reset()
                include(*requestedAbis.toTypedArray())
                isUniversalApk = true
            }
        }
    }
}
