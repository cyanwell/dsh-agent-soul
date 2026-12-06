// 根工程只声明插件版本，具体配置在 :app 和 :soulcore（DESIGN.md v0.2 §4.4）
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
