import org.gradle.api.artifacts.component.ModuleComponentIdentifier

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

// The key for published builds, given by the release workflow. See docs/RELEASING.md.
val releaseKeystore: String? = System.getenv("OXIDECK_KEYSTORE")?.takeIf { it.isNotEmpty() }

android {
    namespace = "dev.oxideck.app"
    compileSdk {
        version = release(37) {
            minorApiLevel = 2
        }
    }

    defaultConfig {
        applicationId = "dev.oxideck.app"
        minSdk = 36
        targetSdk = 36
        versionCode = 4
        versionName = "0.4.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("OXIDECK_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("OXIDECK_KEY_ALIAS")
                keyPassword = System.getenv("OXIDECK_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            // Much smaller and faster than the debug build.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // On your own computer this is the debug key, so it installs over a debug build and stays paired.
            signingConfig = signingConfigs.getByName(if (releaseKeystore != null) "release" else "debug")
        }
    }

    buildFeatures {
        compose = true
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-compose:1.7.0")
    implementation("com.google.zxing:core:3.6.0")
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.13.0")

    testImplementation("junit:junit:4.13.2")
    androidTestImplementation(platform("androidx.compose:compose-bom:2026.12.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}

// The app has to carry the licenses of the libraries in it.
val checkLicenses = tasks.register("checkLicenses") {
    val notices = file("src/main/assets/licenses/THIRD-PARTY.txt")
    val libraries = configurations.named("releaseRuntimeClasspath").flatMap { it.incoming.artifacts.resolvedArtifacts }
        .map { all -> all.mapNotNull { (it.id.componentIdentifier as? ModuleComponentIdentifier)?.group }.toSortedSet() }
    inputs.file(notices)
    inputs.property("libraries", libraries)
    doLast {
        val named = Regex("[\\w.]+").findAll(notices.readText()).map { it.value }.toSet()
        val missing = libraries.get().filter { it !in named && it.substringBefore('.') != "androidx" }
        if (missing.isNotEmpty()) throw GradleException("Add the licenses of $missing to $notices")
    }
}
tasks.named("preBuild") { dependsOn(checkLicenses) }
