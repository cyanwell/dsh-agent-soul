# 鸿蒙绑定的主机验证

在主机上跑：`cargo xtask ohos-host-test`。需要 Node（含 npx），不需要鸿蒙 SDK。

验证的是 `tools/uniffi-bindgen-arkts` 生成的 ArkTS 绑定，加上 N-API 适配层，到 Rust 内核这一整条链：

1. 在主机上编 soul-ffi 的动态库，从它生成 ArkTS 包（元数据和鸿蒙版一样）。
2. 把生成的适配层编成 Node 插件（`.node`）。Node 和 ArkTS 运行时实现的是同一套 Node-API。
3. ArkTS 源码先改成 `.ts`，再用 tsc 转成 JS。两个 ArkTS 专有导入要换掉：
   - `@ohos.util` 换成 `shims/ohos-util.cjs`，只模拟 TextEncoder / TextDecoder 这两处；
   - `libsoul_ffi_napi.so` 换成刚编好的 `.node`。
4. 跑 `roundtrip.cjs`，用例逐条对照安卓的 FfiRoundTripTest。

文件用 `.cjs` 后缀：仓库根目录的 package.json 是 `"type": "module"`（电脑端用），`.js` 会被当成 ES 模块。tsc 的输出目录里，xtask 会另写一个 `{"type":"commonjs"}`。

覆盖不到的地方：ArkTS 运行时自己的行为，比如线程模型、ArkTS 的严格类型检查。这些要在鸿蒙模拟器或真机上测。

`napi-derive-ohos` 的模块初始化放在静态构造里，直接调用 `napi_module_register`。鸿蒙上没问题；但在 Windows 的 Node 上，这一步发生在 N-API 符号载入之前，会崩。

所以主机验证时，xtask 会从 cargo 缓存里解出这个 crate，把那段构造限定为 `target_env = "ohos"`，再通过 `[patch.crates-io]` 接上。鸿蒙构建不经过这个补丁。
