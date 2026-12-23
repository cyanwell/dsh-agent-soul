# Desktop Pet 2.0（实验归档 / 规划于 4.6+ 独立里程碑）

本目录收纳原 `native/agent-soul-desktop/src/` 中尚未编入 `AgentSoulNative` 主程序的 12 个独立桌宠 2.0 与情绪导演原型文件（合计 ~30,295 行）：

- `pet_app.rs`（独立进程桌宠主入口）
- `pet_window.rs` / `pet_capture.rs` / `pet_dropcatcher.rs` / `pet_hotkeys.rs` / `pet_renderer.rs` / `pet_tts.rs`
- `stage_director.rs` / `voice_ptt.rs` / `desktop_context.rs` / `emotion_calibrator.rs` / `emotion_dry_run.rs`

## 为何在 4.5.1 诚实归档

1. `pet_app.rs` 当前存在约 175 处历史 GBK/UTF-8 编码损坏（部分注释换行与字符串右引号被吞，暂无法通过 `rustc` 语法解析）；
2. 现役主程序已稳定内置并编译运行 `pet_hit_mask.rs` + `live2d.rs` 悬浮桌宠（支持像素级 Alpha 穿透、功耗三档、全屏策略、VRAM 预算、气泡队列与设置页完整联动）；
3. 为确保 4.5.1 发布稳定度，本目录作为独立实验归档保留，待 4.6+ 专项里程碑完成 `pet_app.rs` UTF-8 恢复、零警告编译与 Win32 COM/PTT 真机验收后独立接入。
