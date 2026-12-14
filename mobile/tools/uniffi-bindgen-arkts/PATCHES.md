# 本地修改说明

来源：crates.io 上的 `uniffi-bindgen-arkts` 0.0.1-beta.2（MIT，原 LICENSE、README 原样保留）。只拷了 `src/`、`templates/`，没有拷测试夹具。

为什么要改：我们的内核锁定 uniffi 0.33（`mobile/Cargo.toml`），而原版依赖 uniffi_bindgen 0.31。用原版读 0.33 的元数据会出错：`SoulEngine::open` 返回 `Result<Arc<Self>, _>`，原版直接报「Constructor return type must be Self or Arc<Self>」。

改了这些地方，都是为了跟上 uniffi_bindgen 0.33 的接口：

1. `Cargo.toml`：
   - 改成独立的包，用空的 `[workspace]`，不并进手机端工作区；
   - `uniffi_bindgen = "=0.33.0"`；
   - `cargo_metadata` 升到 0.23、`toml` 升到 1，和 uniffi_bindgen 0.33 用的版本一致。
2. `src/arkts/mod.rs`：
   - `BindgenLoader::new` 多了 `GlobalConfig` 参数；
   - `load_cis` 多了源库路径参数；
   - `add_cargo_metadata_layer` 和 `CrateConfigSupplier::from_cargo_metadata` 改为接收 `CargoMetadataOptions`。
3. `src/bindings/api/render.rs`、`support.rs`：uniffi 0.33 新增了 `Type::Box`、`Type::Set` 两个变体。
   - `Box<T>` 在线上格式里是透明的，按 `T` 处理；
   - `Set<T>` 和序列格式相同，对外类型给 `Array<T>`。
4. `templates/native/Cargo.toml.j2`：生成的 N-API 适配层依赖改为 `uniffi = "=0.33.0"`，并加一个空的 `[workspace]`。适配层永远是独立 crate，生成在 `mobile/` 工作区的目录树里时，也不能被 cargo 当成工作区成员。

5. `templates/package/module.json5.j2`：HAR 的 deviceTypes 去掉 `phone`。hvigor 5 会提示 phone 已不支持，建议改用 `default`（`default` 本来就覆盖手机）。

已知限制（原版的设计，没有改）：同步回调如果从非 JS 线程调进来，适配层直接报错，不会阻塞 JS 线程。所以鸿蒙上的回合流、引擎事件、加密器不用 ArkTS 实现的回调，改用内核提供的拉取式队列（`TurnEventQueue` / `EngineEventQueue`）和 Rust 侧的 `memoryKeyCipher`，见 `mobile/UI-CONTRACT.md` §1.16。

验证：主机上用 Node 的 N-API 加载生成的适配层（Windows 上是 `.node`），把 ArkTS 包转成 JS 后逐条跑 FfiRoundTripTest 的用例，见 `mobile/harmony/host-test/`。
