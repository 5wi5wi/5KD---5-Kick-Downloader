import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

fun resolveVersionTag(): String {
    val envTag = System.getenv("FIVEKD_RELEASE_TAG")?.trim()
    return if (!envTag.isNullOrEmpty()) envTag else "1.0.0"
}

fun resolveVersionCode(tag: String): Int {
    val nums = tag
        .trim()
        .trimStart('v', 'V')
        .trimEnd('v', 'V')
        .split('.', '-', '_')
        .mapNotNull { part ->
            val digits = part.takeWhile { it.isDigit() }
            digits.toIntOrNull()
        }
    if (nums.isEmpty()) return 10000
    val major = nums.getOrElse(0) { 1 }.coerceIn(0, 999)
    val minor = nums.getOrElse(1) { 0 }.coerceIn(0, 99)
    val patch = nums.getOrElse(2) { 0 }.coerceIn(0, 99)
    return (major * 10000 + minor * 100 + patch).coerceAtLeast(1)
}

fun resolveGithubRepo(): String {
    val repo = System.getenv("FIVEKD_GITHUB_REPO")?.trim()
        ?: System.getenv("GITHUB_REPOSITORY")?.trim()
        ?: ""
    return repo.replace("\"", "")
}

val appVersionTag = resolveVersionTag()
val appVersionCode = resolveVersionCode(appVersionTag)
val appGithubRepo = resolveGithubRepo()

android {
    namespace = "com.fivekd.downloader"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.fivekd.downloader"
        minSdk = 26
        targetSdk = 35
        versionCode = appVersionCode
        versionName = appVersionTag

        buildConfigField("String", "APP_VERSION_TAG", "\"${appVersionTag.replace("\"", "")}\"")
        buildConfigField("String", "GITHUB_REPO", "\"$appGithubRepo\"")
        buildConfigField("String", "APK_ASSET_NAME", "\"5KD-android-universal.apk\"")

        vectorDrawables {
            useSupportLibrary = true
        }
    }

    val keystorePath = System.getenv("ANDROID_KEYSTORE_PATH")?.trim().orEmpty()
    val keystorePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")?.trim().orEmpty()
    val keyAliasName = System.getenv("ANDROID_KEY_ALIAS")?.trim().orEmpty()
    val keyPasswordVal = System.getenv("ANDROID_KEY_PASSWORD")?.trim().orEmpty()
    val hasReleaseSigning = keystorePath.isNotEmpty() &&
        File(keystorePath).exists() &&
        keystorePassword.isNotEmpty() &&
        keyAliasName.isNotEmpty()

    signingConfigs {
        if (hasReleaseSigning) {
            create("release") {
                storeFile = File(keystorePath)
                storePassword = keystorePassword
                keyAlias = keyAliasName
                keyPassword = if (keyPasswordVal.isNotEmpty()) keyPasswordVal else keystorePassword
                enableV1Signing = true
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            signingConfig = if (hasReleaseSigning) {
                signingConfigs.getByName("release")
            } else {
                signingConfigs.getByName("debug")
            }
        }
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")

    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("io.coil-kt:coil-compose:2.7.0")
    implementation("androidx.documentfile:documentfile:1.0.1")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    debugImplementation("androidx.compose.ui:ui-tooling")
}
