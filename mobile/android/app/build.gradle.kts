// :app —— Compose 应用（DESIGN.md v0.2 §4.4）
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "dev.agentsoul.mobile"
    // Compose 1.13（BOM 2026.12.00）要求 compileSdk ≥ 37.1，这里用 37.2（P0 实测）
    compileSdk = 37
    compileSdkMinor = 2
    ndkVersion = "30.0.16248370"   // AGP 打包时用 NDK 的 llvm-strip 剥离 .so 的符号

    defaultConfig {
        applicationId = "dev.agentsoul.mobile"
        minSdk = 26
        targetSdk = 36
        versionCode = 440
        versionName = "4.4.0-dev.1"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    // Opt in only for development installs beside the signed application.
    val pulseLab = providers.gradleProperty("pulseLab").isPresent
    if (pulseLab) sourceSets.getByName("debug").res.srcDir("src/pulseLab/res")
    buildTypes {
        debug {
            if (pulseLab) applicationIdSuffix = ".dev44"
        }
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs { useLegacyPackaging = false }   // .so 不压缩、按页对齐
    }

    testOptions {
        // JVM 单元测试（src/test）只测纯逻辑；碰到 android.* 返回默认值，不抛「not mocked」
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(project(":soulcore"))

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.lifecycle.service)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.work.runtime.ktx)

    debugImplementation(libs.compose.ui.tooling)
    debugImplementation(libs.compose.ui.test.manifest)

    testImplementation(libs.junit)
    testImplementation("org.json:json:20240303")

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.work.testing)
}
