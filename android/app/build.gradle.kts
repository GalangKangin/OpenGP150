// SPDX-License-Identifier: GPL-3.0-only
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "org.opengp150.suite"
    compileSdk = 35

    defaultConfig {
        applicationId = "org.opengp150.suite"
        minSdk = 26
        targetSdk = 35
        val propVersionCode = (project.findProperty("opengp150VersionCode") as String?)?.toIntOrNull()
        val propVersionName = project.findProperty("opengp150VersionName") as String?
        val propBuildId = (project.findProperty("opengp150BuildId") as String?)?.trim()?.toLongOrNull()
        val envBuildId = System.getenv("OPENGP150_BUILD_ID")?.trim()?.toLongOrNull()
        val fileBuildId = rootProject.file("../BUILD_ID").takeIf { it.isFile }?.readText()?.trim()?.toLongOrNull()
        val resolvedBuildId = propBuildId ?: envBuildId ?: fileBuildId ?: 0L
        val propGitHash = (project.findProperty("opengp150GitHash") as String?)?.trim()?.lowercase()?.takeIf { it.isNotEmpty() }
        val envGitHash = System.getenv("OPENGP150_GIT_HASH")?.trim()?.lowercase()?.takeIf { it.isNotEmpty() }
        val resolvedGitHash = (propGitHash ?: envGitHash ?: runCatching {
            val proc = ProcessBuilder("git", "rev-parse", "--short=8", "HEAD")
                .directory(rootProject.projectDir)
                .redirectErrorStream(true)
                .start()
            val out = proc.inputStream.bufferedReader().readText().trim().lowercase()
            if (proc.waitFor() == 0 && out.matches(Regex("[0-9a-f]{7,}"))) out else ""
        }.getOrDefault("")).take(8)
        versionCode = propVersionCode ?: 16
        versionName = propVersionName?.takeIf { it.isNotBlank() } ?: "0.5.3-hotfix.3" // x-release-please-version
        buildConfigField("long", "SUITE_BUILD_ID", "${resolvedBuildId}L")
        buildConfigField("String", "SUITE_GIT_HASH", "\"$resolvedGitHash\"")
    }

    val ksPath = System.getenv("ANDROID_KEYSTORE_PATH")
    val ksPass = System.getenv("ANDROID_KEYSTORE_PASSWORD")
    val ksAlias = System.getenv("ANDROID_KEY_ALIAS")
    val keyPass = System.getenv("ANDROID_KEY_PASSWORD")

    signingConfigs {
        if (!ksPath.isNullOrBlank() && !ksPass.isNullOrBlank() && !ksAlias.isNullOrBlank() && !keyPass.isNullOrBlank()) {
            create("release") {
                storeFile = file(ksPath)
                storePassword = ksPass
                keyAlias = ksAlias
                keyPassword = keyPass
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
            val relSigning = signingConfigs.findByName("release")
            if (relSigning != null) {
                signingConfig = relSigning
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }

    kotlinOptions {
        jvmTarget = "21"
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
    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-graphics")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")

    testImplementation("junit:junit:4.13.2")
}
