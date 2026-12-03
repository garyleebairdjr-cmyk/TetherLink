plugins {
    alias(libs.plugins.android)
    alias(libs.plugins.compose)
}

// Release signing comes from ~/.gradle/gradle.properties or the environment, never from this repository.
// Without all four the release build is unsigned. Keep using the key the app was first released with:
// a different key makes users uninstall before they can update.
val releaseSigning = listOf("TETHERLINK_STORE_FILE", "TETHERLINK_STORE_PASSWORD", "TETHERLINK_KEY_ALIAS", "TETHERLINK_KEY_PASSWORD")
    .associateWith { (findProperty(it) as String?) ?: System.getenv(it) }

android {
    namespace = "link.tether.app"
    compileSdk = 37
    defaultConfig {
        applicationId = "link.tether.app"
        minSdk = 29
        targetSdk = 36
        versionCode = 17
        versionName = "0.6.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // WebRTC's native library for 64-bit and 32-bit ARM phones only (x86 is for emulators).
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
    }
    signingConfigs {
        if (releaseSigning.values.all { !it.isNullOrBlank() }) create("release") {
            storeFile = file(releaseSigning.getValue("TETHERLINK_STORE_FILE")!!)
            storePassword = releaseSigning.getValue("TETHERLINK_STORE_PASSWORD")
            keyAlias = releaseSigning.getValue("TETHERLINK_KEY_ALIAS")
            keyPassword = releaseSigning.getValue("TETHERLINK_KEY_PASSWORD")
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    // Demo mode's fictional data, in debug builds only (see Demo.kt).
    sourceSets { getByName("debug") { assets.srcDir("../../demo") } }
    // The default debug block embeds a list of dependencies readable only by Google Play.
    dependenciesInfo { includeInApk = false; includeInBundle = false }
}

dependencies {
    implementation(project(":protocol"))
    implementation("androidx.core:core-ktx:1.19.1")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation(platform("androidx.compose:compose-bom:2026.06.00"))
    implementation("androidx.compose.material3:material3")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    // Video calls: Google's libwebrtc, built by the webrtc-sdk project. BSD-3-Clause. Approved 2026-12-02.
    implementation("io.github.webrtc-sdk:android:150.7871.09")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
