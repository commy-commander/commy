plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.roborazzi)
}

fun setting(name: String, fallback: String): String = (findProperty(name) as String?)?.takeIf { it.isNotBlank() } ?: fallback

val appId = setting("commy.appId", "chat.commy.tv.dev")
val appName = setting("commy.appName", "Commy Beta")
val accountServer = setting("commy.accountServer", "https://staging.commy.chat")
val coreOut = rootProject.layout.projectDirectory.dir("core-out")
val uploadKeystore = System.getenv("ANDROID_UPLOAD_KEYSTORE_FILE")
val debugKeystore = System.getenv("ANDROID_DEBUG_KEYSTORE_FILE")?.takeIf { it.isNotBlank() }

android {
    namespace = "chat.commy.tv"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = appId
        minSdk = 28
        targetSdk = 36
        versionCode = setting("commy.versionCode", "1").toInt()
        versionName = setting("commy.versionName", "0.0.1")
        resValue("string", "app_name", appName)
        val beta = appId != "chat.commy.mobile"
        manifestPlaceholders["banner"] = if (beta) "@drawable/banner_beta" else "@drawable/banner_commy"
        manifestPlaceholders["icon"] = if (beta) "@mipmap/ic_beta" else "@mipmap/ic_commy"
        buildConfigField("String", "ACCOUNT_SERVER", "\"$accountServer\"")
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
    }

    signingConfigs {
        if (debugKeystore != null) {
            getByName("debug") {
                storeFile = file(debugKeystore)
                storePassword = "android"
                keyAlias = "androiddebugkey"
                keyPassword = "android"
            }
        }
        if (uploadKeystore != null) {
            create("upload") {
                storeFile = file(uploadKeystore)
                storePassword = System.getenv("ANDROID_UPLOAD_PASSWORD")
                keyAlias = System.getenv("ANDROID_UPLOAD_ALIAS") ?: "upload"
                keyPassword = System.getenv("ANDROID_UPLOAD_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (uploadKeystore != null) signingConfig = signingConfigs.getByName("upload")
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
        resValues = true
    }

    sourceSets {
        getByName("main") {
            kotlin.directories += coreOut.dir("kotlin").asFile.path
            jniLibs.directories += coreOut.dir("jni").asFile.path
        }
    }

    testOptions {
        unitTests.isIncludeAndroidResources = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs.useLegacyPackaging = false
    }
}

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.tv.material)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.core.ktx)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.exoplayer.hls)
    implementation(libs.media3.ui)
    implementation(libs.coroutines.android)
    implementation(libs.serialization.json)
    implementation(libs.okhttp)
    implementation(libs.coil.compose)
    implementation(libs.coil.okhttp)
    implementation(libs.zxing)
    implementation("${libs.jna.get()}@aar")

    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    debugImplementation(libs.compose.ui.test.manifest)
}
