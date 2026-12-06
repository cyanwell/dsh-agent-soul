// :soulcore —— 生成的 Kotlin 绑定 + jniLibs 里的 libsoul_ffi.so + JNA（DESIGN.md v0.2 §4.4）
plugins {
    alias(libs.plugins.android.library)
}

android {
    namespace = "dev.agentsoul.mobile.core"
    compileSdk = 37
    compileSdkMinor = 2
    ndkVersion = "30.0.16248370"

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDir("src/main/jniLibs")                 // cargo xtask android 写入
            kotlin.srcDir("build/generated/uniffi/kotlin")     // uniffi-bindgen 生成
        }
    }
}

dependencies {
    // Android 必须用 aar 包：里面带各 ABI 的 libjnidispatch.so
    api(variantOf(libs.jna) { artifactType("aar") })
    // UniFFI 的 async 函数在 Kotlin 侧是 suspend
    api(libs.kotlinx.coroutines.android)
}

// 每次构建前先编 Rust 并重新生成绑定（.so 和绑定必须同一次构建产出，§5.7）。
// 只改界面时可以加 -PskipRust 跳过。
val skipRust = providers.gradleProperty("skipRust").isPresent
val buildRust by tasks.registering(Exec::class) {
    group = "rust"
    description = "cargo xtask android：编 libsoul_ffi.so、生成 Kotlin 绑定、检查 16KB 对齐"
    workingDir = rootProject.projectDir.parentFile
    commandLine("cargo", "xtask", "android", "--profile", "release")
    onlyIf { !skipRust }
}
tasks.named("preBuild") { dependsOn(buildRust) }
