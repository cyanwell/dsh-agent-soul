// swift-tools-version:5.9
//
// SoulCore：AgentSoul 的 Rust 内核（soul-core / soul-llm / soul-ffi）在 iOS 上的 SwiftPM 包。
//
// 组成：
// - SoulFFI：Rust 静态库打成的 XCFramework（真机 arm64 + 模拟器 arm64 / x86_64），
//   带 UniFFI 生成的 C 头文件 soul_ffiFFI.h 和 module.modulemap（Clang 模块名 soul_ffiFFI）。
//   由 `cargo xtask ios` 生成到 Artifacts/SoulFFI.xcframework，不提交。
// - SoulCore：
//   - Generated/soul_ffi.swift：UniFFI 生成的 Swift 绑定，由 xtask 拷进来，不提交；
//   - Platform/：平台层，包括 Keychain 版 SecretCipher、回合流和引擎事件的 Swift 封装、开引擎的便利入口。
// - SoulCoreTests：在 iOS 模拟器上跑的 XCTest，对应安卓的 FfiRoundTripTest。
//
// 本机（Windows）编不了，只在 CI 的 macOS 运行器上编译和测试，见 README.md。

import PackageDescription

let package = Package(
    name: "SoulCore",
    platforms: [
        .iOS(.v15),
    ],
    products: [
        .library(name: "SoulCore", targets: ["SoulCore"]),
    ],
    targets: [
        .binaryTarget(
            name: "SoulFFI",
            path: "Artifacts/SoulFFI.xcframework"
        ),
        .target(
            name: "SoulCore",
            dependencies: ["SoulFFI"],
            path: "Sources/SoulCore",
            linkerSettings: [
                // Rust 侧：getrandom 在 Apple 平台走 Security 的随机数；iana-time-zone 读时区走 CoreFoundation
                .linkedFramework("Security"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
        .testTarget(
            name: "SoulCoreTests",
            dependencies: ["SoulCore"],
            path: "Tests/SoulCoreTests"
        ),
    ]
)
