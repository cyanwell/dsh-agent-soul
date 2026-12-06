# R8 保留规则（DESIGN.md v0.2 §4.4）：不加的话 release 构建运行时 JNA 找不到类和方法会直接崩。
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class dev.agentsoul.mobile.core.** { *; }
-dontwarn java.awt.**
