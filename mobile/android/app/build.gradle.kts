plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// Public Firebase app identifiers (not server credentials). Builds without a
// Firebase project remain usable locally, including the offline test build.
val firebase = mapOf(
    "google_app_id" to "PUPPYONE_FCM_APP_ID",
    "google_api_key" to "PUPPYONE_FCM_API_KEY",
    "gcm_defaultSenderId" to "PUPPYONE_FCM_SENDER_ID",
    "project_id" to "PUPPYONE_FCM_PROJECT_ID",
).mapValues { providers.environmentVariable(it.value).orNull.orEmpty() }
val pushEnabled = firebase.values.all { it.isNotEmpty() }
require(pushEnabled || firebase.values.all { it.isEmpty() }) { "Incomplete FCM configuration" }

android {
    namespace = "ai.puppyone.mobile"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "ai.puppyone.mobile"
        manifestPlaceholders["mobilePushEnabled"] = pushEnabled.toString()
        if (pushEnabled) firebase.forEach { (key, value) -> resValue("string", key, value) }
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    sourceSets {
        getByName("test").resources.srcDir("../../../tests/regression/chat/unit/fixtures")
        getByName("test").kotlin.srcDir("../../../tests/regression/workbench/unit/android")
        getByName("test").kotlin.srcDir("../../../tests/regression/screen/unit/android")
        getByName("androidTest").kotlin.srcDir("../../../tests/smoke/chat/android")
        getByName("androidTest").kotlin.srcDir("../../../tests/smoke/screen/android")
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets["main"].apply {
        kotlin.directories.add(if (pushEnabled) "src/push/java" else "src/noPush/java")
    }
    buildFeatures {
        compose = true
        resValues = true
    }
}

dependencies {
    if (pushEnabled) implementation("com.google.firebase:firebase-messaging:25.0.1")
    val bom = platform("androidx.compose:compose-bom:2026.12.00")
    implementation(bom)
    implementation("androidx.compose.material3:material3:1.5.0")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.animation:animation")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.core:core-ktx:1.19.1")
    // The sign-in page (Custom Tabs) and the shared Rust core's Kotlin bindings (UniFFI over JNA).
    implementation("androidx.browser:browser:1.8.0")
    implementation("net.java.dev.jna:jna:5.17.0@aar")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    testImplementation("org.mockito:mockito-core:5.14.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")

    androidTestImplementation(bom)
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test:rules:1.6.1")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
