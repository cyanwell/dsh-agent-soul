use crate::api::{ApiEvent, ApiExtEvent, ApiHub};
use crate::config::{resolve_code_dir, LaunchConfig, APP_VERSION};
use crate::lifecycle::{
    is_pet_sibling_wing_forced, load_desktop_theme_pref, load_pet_prefs,
    resolve_desktop_prefs_dir, save_pet_prefs, spawn_pet_sibling_wing,
    spawn_sibling_mode_with_session, CoreLifecycle, GlobalHotkeyService, PetPrefs, SystemTrayIcon,
    TrayMenuCommand, PET_CAPTURE_SCR_HOTKEY_ID, PET_CAPTURE_SEL_HOTKEY_ID,
    PET_SIBLING_WING_ENTRY_READY,
};
use crate::live2d::{
    apply_director_emotion_to_live2d, AvatarHitTester, AvatarRigHitCatalog,
    CompositeAvatarHitTester, HitTestQuery, Live2DAction, Live2DState, Live2DTextureBank,
};
use crate::models::{
    AttachmentRefDto, CompanionAsrCapabilitiesDto, CompanionAsrPrefsDto, CompanionBusCommandDto,
    CompanionBusPrefsDto, CompanionPrefsDto, CompanionTurnOptions, CompanionWatchPrefsDto,
    CompanionWatchReminderDto, CompanionWatchSnapshotDto, DelegatedTaskSummaryDto,
    DelegationStatusDto, GrantReadPathsResponseDto, SessionMeta, TurnRequest, TurnStreamEvent,
};
use crate::pet_capture::{
    capture_external_selection, capture_window_or_screen_png, copy_text_to_clipboard,
    inspect_target_window_for_writeback, pick_image_with_dialog, sanitize_writeback_text,
    save_text_with_dialog, write_back_text_to_target_window, ScreenCaptureOutcome,
    SelectionCaptureOutcome, WriteBackOutcome, WriteBackWindowGuard, MAX_WRITEBACK_TEXT_BYTES,
    WRITEBACK_DISABLED_MESSAGE,
};
use crate::pet_dropcatcher::{
    detect_image_mime, truncate_utf8_bytes, validate_dropped_path_with_sensitive_dirs,
    DropCatcherEvent, DropCatcherHost, DropCatcherState, DropPayload, DroppedPathVerdict,
    MAX_DROP_TEXT_BYTES, MAX_STAGE_IMAGE_BYTES,
};
use crate::pet_hotkeys::{
    HotkeyCaptureResult, HotkeyRecorder, KeyBinding, PetHotkeyConfig, PetHotkeySlot,
};
use crate::pet_renderer::{
    is_pet_animating_actively, render_live2d_pet_with_ceremony, trigger_mode_ceremony_particles,
    trigger_pet_companion_action, PetRenderHitContext,
};
use crate::pet_tts::{sanitize_text_for_tts, PetTtsPlayer};
use crate::pet_window::{
    clamp_companion_wing_width, clamp_focus_wing_size, clamp_pet_scale,
    compute_adaptive_wing_logical_size, compute_anchored_physical_rect,
    compute_character_physical_rect, compute_input_wing_logical_size, compute_wing_anchor_rect,
    map_physical_cursor_to_logical, AnchorPlacement, PetEnvSample, PetVisibilityMode,
    PetWindowController, RectPx, Win32PetWindowBridge, FOCUS_WING_DEFAULT_SIZE_DP,
    INPUT_WING_WIDTH_DP,
};
use crate::stage_director::{
    BrainModeKind, EmotionTuningProfile, ModeTransitionDirection, RigParameterFrame, StageDirector,
};
use crate::theme::{
    active_palette, active_theme, apply_theme_for, install_cjk_fonts, palette, set_active_theme,
    ThemeId, ThemePalette,
};
use crate::voice_ptt::{
    mic_gain_to_db, rms_to_meter_pos, PttEvent, PttVoiceController, VoiceTriggerMode,
    MIC_GAIN_MAX, MIC_GAIN_MIN,
};
use eframe::glow::HasContext as _;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout,
    Margin, Modifiers, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, ViewportBuilder,
    ViewportCommand, ViewportId,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// 供零豆腐块静态审计的独立桌宠固定中文标签（严禁易乱码 Unicode / Emoji）
#[allow(dead_code)]
pub(crate) const PET_UI_LABELS: &[&str] = &[
    "发送",
    "停止",
    "设置",
    "主窗",
    "收起",
    "退出",
    "避让",
    "实化",
    "蝶影",
    "鲸歌",
    "月璃",
    "青釉",
    "关闭",
    "保存人格",
    "自定义人格",
    "继承主会话",
    "极简",
    "日常",
    "舒展",
    "纯聊",
    "只读记忆",
    "自动避让虚化",
    "全屏应用时自动隐藏让位",
    "轻量心情联动",
    "展开到主窗",
    "桌宠陪伴设定",
    "墨曜蝶影",
    "深海鲸歌",
    "星穹月光",
    "月白青釉",
    "站姿",
    "开心",
    "思考",
    "惊叹",
    "蝶舞",
    "困倦",
    "语音",
    "结束说话",
    "按键说话",
    "按住说话",
    "按键开关",
    "系统默认",
    "刷新",
    "自动发送",
    "填入确认",
    "自动",
    "离线识别",
    "云端兼容",
    "本地脚本",
    "保存语音配置",
    "清空密钥",
    "自动适配",
    "开启试麦",
    "停止试麦",
    "麦克风增强",
    "全部交互热键自定义",
    "录制",
    "取消录制",
    "写回原窗",
    "确认写入",
    "取消写回",
    "启用受控输出写回（默认关闭 · 二次确认）",
    "注意：多行内容请确认光标位于编辑器而非内置终端",
    "清空",
    "恢复默认热键",
    "未绑定",
    "语音输出",
    "回复时语音播报",
    "重新检测",
    "试播一句",
    "停止播报",
    "多会话状态监听与主动提醒",
    "启用会话状态监听",
    "纯动作",
    "低频省流",
    "高频陪伴",
    "监听联邦消息",
    "单独提醒子任务",
    "试测提醒",
    "电脑休闲感知（宿主静默时）",
    "启用电脑状态感知",
    "宿主静默时允许主动搭话",
    "内置 B 站一起看解析",
    "试测休闲搭话",
    "安静",
    "适中",
    "健谈",
    "去主窗看看",
    "伴聊",
    "专注",
    "连接会话",
    "自动委派",
    "中止",
    "替换",
    "查看",
    "结案",
    "追问",
    "后台处理中",
    "后台排队中",
    "后台已完成",
    "后台回复",
    "选区",
    "截屏",
    "复制",
    "另存",
    "写回",
    "取消",
    "实体",
    "退出桌宠",
    "待发送附件",
    "去主窗",
    "继续追问这件事...",
    "更多",
    "折叠",
    "隐藏",
    "后台",
    "背景",
    "后台好了",
    "后台中",
    "桌宠大小",
    "小",
    "标准",
    "大",
    "特大",
    "专注窗口",
    "紧凑",
    "舒适",
    "宽屏",
    "我",
    "助手",
    "当前会话暂无历史消息，直接发一句开始吧...",
    "快捷取选区",
    "快捷截屏",
    "由伴聊委派",
    "等比锁定",
    "专注聊天背景",
    "选择图片",
    "清除背景",
    "背景显影",
    "文字暗化",
    "开放接口（插件与 MCP 联动）",
    "启用外部插件与模块推送",
    "允许外部发起伴聊模型请求",
    "允许外部模型请求触发后台委派",
    "清空静音列表",
    "外部联动",
    "外部推送简记",
    "插件指令",
    "填参",
    "上下键选择 / Tab 填参 / Enter 执行",
    "已选",
    "参数提示",
    "开放接口总开关已关闭，可在设置页重新开启",
    "当前暂无已注册的桌宠插件指令",
    "未匹配到插件指令，按回车将作为普通消息发送",
];

/// 桌宠输入窗句首 `@` 主动唤起插件指令菜单状态（伴聊 / 专注 / 独立侧翼共用）。
#[derive(Debug, Default, Clone)]
struct AtCommandMenuState {
    selected_idx: usize,
    dismissed_for_text: Option<String>,
    last_query: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AtCommandMenuAction {
    None,
    FillArgs(String),
    Execute {
        command: String,
        args: String,
        raw_text: String,
    },
}

/// 仅解析句首 `@` 或全角 `＠` 触发的插件指令，正文中的邮箱或代码注解绝不误触。
/// - 返回 `Some((token, None))`：用户仍在输入/挑选指令名（弹出候选菜单）；
/// - 返回 `Some((token, Some(args)))`：指令名后已有空白分隔，用户正在填参数（收起菜单，回车直接触发）。
pub(crate) fn parse_leading_at_mention(input: &str) -> Option<(String, Option<String>)> {
    let trimmed = input.trim_start();
    let rest = trimmed
        .strip_prefix('@')
        .or_else(|| trimmed.strip_prefix('＠'))?;
    if let Some((idx, _)) = rest.char_indices().find(|(_, c)| c.is_whitespace()) {
        let token = rest[..idx].trim();
        let args = rest[idx..].trim();
        if token.is_empty() {
            return None;
        }
        Some((token.to_string(), Some(args.to_string())))
    } else {
        Some((rest.to_string(), None))
    }
}

pub(crate) fn filter_bus_commands<'a>(
    commands: &'a [CompanionBusCommandDto],
    query: &str,
) -> Vec<&'a CompanionBusCommandDto> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return commands.iter().collect();
    }
    let mut scored: Vec<(u8, usize, &'a CompanionBusCommandDto)> = Vec::new();
    for (idx, cmd) in commands.iter().enumerate() {
        let dn = cmd.display_name.to_lowercase();
        let nm = cmd.name.to_lowercase();
        let id = cmd.id.to_lowercase();
        let desc = cmd.description.to_lowercase();
        let exact = dn == q
            || nm == q
            || id == q
            || cmd.aliases.iter().any(|a| a.to_lowercase() == q);
        let prefix = dn.starts_with(&q)
            || nm.starts_with(&q)
            || cmd.aliases.iter().any(|a| a.to_lowercase().starts_with(&q));
        let contains = dn.contains(&q)
            || nm.contains(&q)
            || cmd.aliases.iter().any(|a| a.to_lowercase().contains(&q));
        let score = if exact {
            Some(0)
        } else if prefix {
            Some(1)
        } else if contains {
            Some(2)
        } else if desc.contains(&q) {
            Some(3)
        } else {
            None
        };
        if let Some(s) = score {
            scored.push((s, idx, cmd));
        }
    }
    scored.sort_by_key(|(s, idx, _)| (*s, *idx));
    scored.into_iter().map(|(_, _, c)| c).collect()
}

pub(crate) fn match_exact_bus_command<'a>(
    commands: &'a [CompanionBusCommandDto],
    token: &str,
) -> Option<&'a CompanionBusCommandDto> {
    let t = token
        .trim()
        .trim_start_matches(['@', '＠'])
        .to_lowercase();
    if t.is_empty() {
        return None;
    }
    commands.iter().find(|c| {
        c.id.to_lowercase() == t
            || c.name.to_lowercase() == t
            || c.display_name.to_lowercase() == t
            || c.aliases.iter().any(|a| a.to_lowercase() == t)
    })
}

fn move_text_edit_cursor_to_end(ctx: &egui::Context, input_id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, input_id) {
        let cpos = egui::text::CCursor::new(text.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(cpos)));
        state.store(ctx, input_id);
    }
}

fn at_menu_mode_for_input<'a>(
    input: &str,
    commands: &'a [CompanionBusCommandDto],
    menu_state: &AtCommandMenuState,
) -> (Option<String>, Option<&'a CompanionBusCommandDto>) {
    match parse_leading_at_mention(input) {
        Some((query, None)) => {
            if menu_state.dismissed_for_text.as_deref() == Some(input) {
                (None, None)
            } else {
                (Some(query), None)
            }
        }
        Some((token, Some(_))) => (None, match_exact_bus_command(commands, &token)),
        None => (None, None),
    }
}

/// 在渲染 `TextEdit` 之前抢先处理 `@` 菜单的上下键 / Tab / Enter / Escape，避免与输入框冲突。
fn handle_at_menu_keys(
    ctx: &egui::Context,
    input_text: &str,
    commands: &[CompanionBusCommandDto],
    bus_enabled: bool,
    menu_state: &mut AtCommandMenuState,
) -> (AtCommandMenuAction, bool) {
    if menu_state
        .dismissed_for_text
        .as_deref()
        .is_some_and(|s| s != input_text)
    {
        menu_state.dismissed_for_text = None;
    }
    let (Some(query), _) = at_menu_mode_for_input(input_text, commands, menu_state) else {
        return (AtCommandMenuAction::None, false);
    };
    if menu_state.last_query != query {
        menu_state.last_query = query.clone();
        menu_state.selected_idx = 0;
    }
    let filtered = filter_bus_commands(commands, &query);
    if !filtered.is_empty() && menu_state.selected_idx >= filtered.len() {
        menu_state.selected_idx = filtered.len() - 1;
    }

    let mut consumed_escape = false;
    let mut action = AtCommandMenuAction::None;

    ctx.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
            menu_state.dismissed_for_text = Some(input_text.to_string());
            consumed_escape = true;
            return;
        }
        if !bus_enabled || filtered.is_empty() {
            return;
        }
        if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
            menu_state.selected_idx = (menu_state.selected_idx + 1) % filtered.len();
        } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
            menu_state.selected_idx = if menu_state.selected_idx == 0 {
                filtered.len() - 1
            } else {
                menu_state.selected_idx - 1
            };
        } else if i.consume_key(egui::Modifiers::NONE, Key::Tab) {
            if let Some(cmd) = filtered.get(menu_state.selected_idx) {
                let label = if cmd.display_name.trim().is_empty() {
                    cmd.name.as_str()
                } else {
                    cmd.display_name.as_str()
                };
                action = AtCommandMenuAction::FillArgs(format!("@{label} "));
            }
        } else if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
            if let Some(cmd) = filtered.get(menu_state.selected_idx) {
                let label = if cmd.display_name.trim().is_empty() {
                    cmd.name.as_str()
                } else {
                    cmd.display_name.as_str()
                };
                action = AtCommandMenuAction::Execute {
                    command: cmd.id.clone(),
                    args: String::new(),
                    raw_text: format!("@{label}"),
                };
            }
        }
    });

    (action, consumed_escape)
}

/// 渲染 `@` 插件指令磨砂玻璃候选卡片，或在用户已选指令进入填参态时展示参数微提示条。
fn render_at_command_panel(
    ui: &mut egui::Ui,
    input_text: &str,
    commands: &[CompanionBusCommandDto],
    bus_enabled: bool,
    menu_state: &mut AtCommandMenuState,
    glass: &PetGlassTokens,
    tp: ThemePalette,
    scroll_id: &str,
) -> AtCommandMenuAction {
    let (active_query, active_arg_cmd) = at_menu_mode_for_input(input_text, commands, menu_state);

    // 态 B：已选中指令并输入空格（如 `@今天吃什么 辣`），展示一行极轻参数提示
    if let Some(cmd) = active_arg_cmd {
        let label = if cmd.display_name.trim().is_empty() {
            cmd.name.as_str()
        } else {
            cmd.display_name.as_str()
        };
        Frame::NONE
            .fill(glass_rgba(255, 255, 255, 11))
            .stroke(Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 96)))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(9, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(format!("已选 @{label}"))
                            .size(10.6)
                            .strong()
                            .color(glass.accent_glass),
                    );
                    if !cmd.placeholder.trim().is_empty() {
                        ui.label(
                            RichText::new(format!("参数提示：{}", cmd.placeholder))
                                .size(10.2)
                                .color(glass.text_mid),
                        );
                    } else if !cmd.description.trim().is_empty() {
                        ui.label(
                            RichText::new(cmd.description.as_str())
                                .size(10.2)
                                .color(glass.text_mid),
                        );
                    }
                });
            });
        return AtCommandMenuAction::None;
    }

    // 态 A：正在输入 `@...` 挑选插件指令
    let Some(query) = active_query else {
        return AtCommandMenuAction::None;
    };
    let filtered = filter_bus_commands(commands, &query);
    if !filtered.is_empty() && menu_state.selected_idx >= filtered.len() {
        menu_state.selected_idx = filtered.len() - 1;
    }

    let mut out_action = AtCommandMenuAction::None;
    Frame::NONE
        .fill(glass_rgba(glass.base_rgb.0, glass.base_rgb.1, glass.base_rgb.2, 224))
        .stroke(Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 112)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("插件指令")
                            .size(10.6)
                            .strong()
                            .color(glass.accent_glass),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("上下键选择 / Tab 填参 / Enter 执行")
                                .size(9.6)
                                .color(glass.text_dim),
                        );
                    });
                });

                if !bus_enabled {
                    ui.label(
                        RichText::new("开放接口总开关已关闭，可在设置页重新开启")
                            .size(10.4)
                            .color(palette::AMBER),
                    );
                } else if commands.is_empty() {
                    ui.label(
                        RichText::new("当前暂无已注册的桌宠插件指令")
                            .size(10.4)
                            .color(glass.text_dim),
                    );
                } else if filtered.is_empty() {
                    ui.label(
                        RichText::new("未匹配到插件指令，按回车将作为普通消息发送")
                            .size(10.4)
                            .color(glass.text_dim),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt(scroll_id)
                        .max_height(148.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            for (idx, cmd) in filtered.iter().enumerate() {
                                let selected = idx == menu_state.selected_idx;
                                let label = if cmd.display_name.trim().is_empty() {
                                    cmd.name.as_str()
                                } else {
                                    cmd.display_name.as_str()
                                };
                                let row_fill = if selected {
                                    glass_tint(tp.accent_primary, 46)
                                } else {
                                    glass_rgba(255, 255, 255, 8)
                                };
                                let row_stroke = if selected {
                                    Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 138))
                                } else {
                                    Stroke::new(0.8_f32, glass_rgba(255, 255, 255, 16))
                                };
                                let mut fill_clicked = false;
                                let row_frame = Frame::NONE
                                    .fill(row_fill)
                                    .stroke(row_stroke)
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(8, 5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let title_resp = ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("@{label}"))
                                                        .size(11.4)
                                                        .strong()
                                                        .color(glass.text_hi),
                                                )
                                                .sense(Sense::click()),
                                            );
                                            if !cmd.name.trim().is_empty()
                                                && cmd.name.to_lowercase() != label.to_lowercase()
                                            {
                                                ui.label(
                                                    RichText::new(format!("@{}", cmd.name))
                                                        .size(9.8)
                                                        .color(glass.text_dim),
                                                );
                                            }
                                            if !cmd.description.trim().is_empty() {
                                                let desc = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(truncate_chars(
                                                            &cmd.description,
                                                            24,
                                                        ))
                                                        .size(10.1)
                                                        .color(glass.text_mid),
                                                    )
                                                    .sense(Sense::click()),
                                                );
                                                if desc.clicked() {
                                                    out_action = AtCommandMenuAction::Execute {
                                                        command: cmd.id.clone(),
                                                        args: String::new(),
                                                        raw_text: format!("@{label}"),
                                                    };
                                                }
                                            }
                                            if title_resp.clicked() {
                                                out_action = AtCommandMenuAction::Execute {
                                                    command: cmd.id.clone(),
                                                    args: String::new(),
                                                    raw_text: format!("@{label}"),
                                                };
                                            }
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if pet_ghost_button(
                                                        ui,
                                                        "填参",
                                                        Some(glass.accent_glass),
                                                        9.8,
                                                        glass,
                                                    )
                                                    .on_hover_text(if cmd.placeholder.is_empty() {
                                                        "补全指令并输入参数".to_string()
                                                    } else {
                                                        format!("填参提示：{}", cmd.placeholder)
                                                    })
                                                    .clicked()
                                                    {
                                                        fill_clicked = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                                let row_resp = row_frame.response.interact(Sense::click());
                                if row_resp.hovered() {
                                    menu_state.selected_idx = idx;
                                }
                                if fill_clicked {
                                    out_action =
                                        AtCommandMenuAction::FillArgs(format!("@{label} "));
                                } else if row_resp.clicked()
                                    && matches!(out_action, AtCommandMenuAction::None)
                                {
                                    out_action = AtCommandMenuAction::Execute {
                                        command: cmd.id.clone(),
                                        args: String::new(),
                                        raw_text: format!("@{label}"),
                                    };
                                }
                            }
                        });
                }
            });
        });

    out_action
}

/// Phase 2：0-Token 暂存闸门单轮最多暂存条目数。
pub(crate) const MAX_STAGED_ITEMS: usize = 8;

/// Phase 2：0-Token 多模态暂存槽条目（全部纯本地或直传 `/api/attachments/stage`，绝对 0 LLM 调用）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StagedItem {
    Image {
        client_id: String,
        filename: String,
        mime: String,
        bytes_len: usize,
        attachment: Option<AttachmentRefDto>,
        staging: bool,
        error: Option<String>,
    },
    ExternalFile {
        path: PathBuf,
        display_name: String,
    },
    TextQuote {
        source_label: String,
        text: String,
    },
}

/// 原子提交打包结果（一次性送入 `grant_read_paths` 与 `TurnRequest`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StagedTurnPayload {
    pub(crate) composed_text: String,
    pub(crate) attachments: Vec<AttachmentRefDto>,
    pub(crate) granted_read_paths: Vec<String>,
}

/// 原子提交前置校验失败原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StagingPrepareError {
    StagingInFlight,
    HasFailedImage(String),
    EmptySubmission,
}

/// Phase 2：0-Token 多模态暂存槽（支持连拖追加最多 8 项、`Esc` / 单项 `x` 零成本取消、发送时原子打包）。
#[derive(Debug, Clone, Default)]
pub(crate) struct StagingTray {
    pub(crate) items: Vec<StagedItem>,
    next_seq: u64,
}

impl StagingTray {
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
    }

    pub(crate) fn remove(&mut self, index: usize) -> Option<StagedItem> {
        if index < self.items.len() {
            Some(self.items.remove(index))
        } else {
            None
        }
    }

    pub(crate) fn has_staging_in_flight(&self) -> bool {
        self.items
            .iter()
            .any(|it| matches!(it, StagedItem::Image { staging: true, .. }))
    }

    pub(crate) fn push_image_pending(
        &mut self,
        filename: String,
        mime: String,
        bytes_len: usize,
    ) -> Result<String, String> {
        if self.items.len() >= MAX_STAGED_ITEMS {
            return Err(format!(
                "暂存槽已满（最多 {MAX_STAGED_ITEMS} 项），请先发送或移除旧项"
            ));
        }
        if bytes_len == 0 {
            return Err("图片内容为空，已忽略".to_string());
        }
        if bytes_len > MAX_STAGE_IMAGE_BYTES {
            return Err(format!(
                "图片体积 {:.2}MB 超过 8MB 暂存上限，已拒收（严禁静默压缩）",
                bytes_len as f64 / (1024.0 * 1024.0)
            ));
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let client_id = format!("stg_img_{}", self.next_seq);
        let clean_name = if filename.trim().is_empty() {
            "image.png".to_string()
        } else {
            filename.trim().to_string()
        };
        self.items.push(StagedItem::Image {
            client_id: client_id.clone(),
            filename: clean_name,
            mime,
            bytes_len,
            attachment: None,
            staging: true,
            error: None,
        });
        Ok(client_id)
    }

    pub(crate) fn apply_image_staged(
        &mut self,
        client_id: &str,
        result: Result<AttachmentRefDto, String>,
    ) -> bool {
        for item in &mut self.items {
            if let StagedItem::Image {
                client_id: cid,
                attachment,
                staging,
                error,
                ..
            } = item
            {
                if cid == client_id {
                    *staging = false;
                    match result {
                        Ok(att) => {
                            *attachment = Some(att);
                            *error = None;
                        }
                        Err(e) => {
                            *attachment = None;
                            *error = Some(e);
                        }
                    }
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn push_external_file(&mut self, path: PathBuf) -> Result<String, String> {
        let norm_new = path.to_string_lossy().to_ascii_lowercase();
        for existing in &self.items {
            if let StagedItem::ExternalFile {
                path: ep,
                display_name,
            } = existing
            {
                if ep.to_string_lossy().to_ascii_lowercase() == norm_new {
                    return Ok(display_name.clone());
                }
            }
        }
        if self.items.len() >= MAX_STAGED_ITEMS {
            return Err(format!(
                "暂存槽已满（最多 {MAX_STAGED_ITEMS} 项），请先发送或移除旧项"
            ));
        }
        let display_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| path.display().to_string());
        self.items.push(StagedItem::ExternalFile {
            path,
            display_name: display_name.clone(),
        });
        Ok(display_name)
    }

    pub(crate) fn push_text_quote(
        &mut self,
        source_label: String,
        text: String,
    ) -> Result<(), String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("引用文本为空，已忽略".to_string());
        }
        if self.items.len() >= MAX_STAGED_ITEMS {
            return Err(format!(
                "暂存槽已满（最多 {MAX_STAGED_ITEMS} 项），请先发送或移除旧项"
            ));
        }
        let clean_source = if source_label.trim().is_empty() {
            "外部选区".to_string()
        } else {
            source_label.trim().to_string()
        };
        let bounded = truncate_utf8_bytes(trimmed, MAX_DROP_TEXT_BYTES);
        self.items.push(StagedItem::TextQuote {
            source_label: clean_source,
            text: bounded,
        });
        Ok(())
    }

    /// 原子打包当前全部暂存项与用户输入指令（仅在用户显式按 Enter / 点发送时调用）。
    pub(crate) fn prepare_turn_payload(
        &self,
        user_text: &str,
    ) -> Result<StagedTurnPayload, StagingPrepareError> {
        let clean_input = user_text.trim();
        if clean_input.is_empty() {
            return Err(StagingPrepareError::EmptySubmission);
        }
        if self.has_staging_in_flight() {
            return Err(StagingPrepareError::StagingInFlight);
        }

        let mut attachments = Vec::new();
        let mut granted_read_paths = Vec::new();
        let mut prefix_blocks = Vec::new();

        for item in &self.items {
            match item {
                StagedItem::Image {
                    attachment, error, ..
                } => {
                    if let Some(err) = error {
                        return Err(StagingPrepareError::HasFailedImage(err.clone()));
                    }
                    if let Some(att) = attachment {
                        attachments.push(att.clone());
                    }
                }
                StagedItem::ExternalFile { path, display_name } => {
                    let path_str = path.to_string_lossy().to_string();
                    if !granted_read_paths.iter().any(|p| p == &path_str) {
                        granted_read_paths.push(path_str.clone());
                    }
                    prefix_blocks.push(format!("[已附带只读文件 {display_name}: {path_str}]"));
                }
                StagedItem::TextQuote { source_label, text } => {
                    prefix_blocks.push(format!("[引用来自 {source_label}]:\n{text}"));
                }
            }
        }

        let composed_text = if prefix_blocks.is_empty() {
            clean_input.to_string()
        } else {
            format!("{}\n\n{clean_input}", prefix_blocks.join("\n\n"))
        };

        Ok(StagedTurnPayload {
            composed_text,
            attachments,
            granted_read_paths,
        })
    }
}

#[derive(Debug, Clone)]
struct PendingPetSubmission {
    text: String,
    attachments: Vec<AttachmentRefDto>,
    granted_read_paths: Vec<String>,
}

#[derive(Debug, Clone)]
struct PendingWriteBackConfirm {
    target_hwnd: isize,
    app_label: String,
    proc_name: String,
    text: String,
    preview: String,
    multiline_ide_warn: bool,
}

/// MEDIUM-2：目标为 IDE / 工作开发工具且待写回内容包含换行符时，提示用户确认焦点位于编辑器而非内置终端。
fn should_warn_multiline_ide_writeback(proc_name: &str, category: &str, text: &str) -> bool {
    if !text.contains('\n') {
        return false;
    }
    if category.eq_ignore_ascii_case("work") {
        return true;
    }
    let base = proc_name
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "code.exe"
            | "code - insiders.exe"
            | "cursor.exe"
            | "windsurf.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "rustrover64.exe"
            | "goland64.exe"
            | "rider64.exe"
            | "devenv.exe"
            | "zed.exe"
            | "sublime_text.exe"
            | "antigravity.exe"
    )
}

enum BackgroundTaskResult {
    Selection(SelectionCaptureOutcome),
    Screenshot(ScreenCaptureOutcome),
    SavedFile(Result<Option<PathBuf>, String>),
    PickedFocusBg(Result<Option<PathBuf>, String>),
    WriteBackProbe {
        guard: WriteBackWindowGuard,
        text: String,
    },
    WriteBackDone(WriteBackOutcome),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveStreamTarget {
    Foreground,
    WorkerFollowup(String),
}

#[derive(Debug, Clone, Copy)]
struct WingResizeDrag {
    start_cursor_px: (i32, i32),
    start_size_dp: [f32; 2],
    is_route_b: bool,
    grow_left: bool,
}

#[derive(Debug, Clone)]
struct PetBubbleState {
    bubbles: Vec<String>,
    truncated: bool,
    badge: Option<(String, Color32)>,
    show_open_main: bool,
    updated_at: f32,
    expire_at: f32,
}

/// 独立常驻透明陪伴桌宠应用（`AgentSoulNative.exe --pet`）
pub struct PetApp {
    cfg: LaunchConfig,
    prefs_dir: PathBuf,
    pet_prefs: PetPrefs,
    api: ApiHub,
    _lifecycle: CoreLifecycle,
    hotkey_service: GlobalHotkeyService,
    capture_sel_hotkey_service: GlobalHotkeyService,
    capture_scr_hotkey_service: GlobalHotkeyService,
    tray_icon: SystemTrayIcon,

    // 窗口自主虚化、穿透、多视口精确 HWND 与物理像素 DPI 桥接
    win_bridge: Win32PetWindowBridge,
    win_ctrl: PetWindowController,
    last_sent_passthrough: Option<bool>,
    avatar_title: String,
    bubble_title: String,
    input_wing_title: String,
    settings_title: String,
    pending_restore_pos: Option<[f32; 2]>,
    last_monitor_dpi: Option<(u32, u32)>,
    last_avatar_phys_rect: Option<RectPx>,
    avatar_drag_anchor: Option<((i32, i32), (i32, i32))>,
    avatar_scale_anchor: Option<((i32, i32), f32)>,
    scale_guide_until: Option<Instant>,
    wing_resize_anchor: Option<WingResizeDrag>,
    wing_tools_expanded: bool,
    delegation_banner_hidden: bool,
    measured_companion_wing_h: Option<f32>,
    last_companion_layout_sig: (bool, bool, bool, bool, usize, bool, bool, (bool, usize, bool)),
    pet_scale: f32,
    companion_wing_width: f32,
    focus_wing_size: [f32; 2],
    focus_bg_image_path: Option<String>,
    focus_bg_opacity: f32,
    focus_bg_dim: f32,
    focus_bg_picking: bool,
    focus_bg_tex: Option<(String, egui::TextureHandle, [usize; 2])>,
    focus_bg_load_failed_path: Option<String>,
    focus_messages: Vec<(bool, String)>,
    focus_loaded_sid: Option<String>,
    last_bubble_action_rect: Option<Rect>,
    last_bubble_screen_rect: Rect,
    last_wing_on_left: bool,
    fullscreen_hidden: bool,
    fullscreen_watchdog_stop: Option<Arc<AtomicBool>>,
    fullscreen_wake_flag: Arc<AtomicBool>,
    input_wing_focus_attempts_left: u8,
    gl: Option<std::sync::Arc<eframe::glow::Context>>,
    wgl_error_count: u32,
    last_wgl_error: u32,
    sibling_wing_fallback_active: bool,
    wgl_fallback_diag_noted: bool,

    // Live2D 角色、统一 StageDirector 情绪导演引擎、纹理与真实像素 Alpha 双阈值轮廓命中器
    stage_director: StageDirector,
    last_rig_frame: RigParameterFrame,
    live2d_state: Live2DState,
    live2d_bank: Live2DTextureBank,
    last_draw_rect: Rect,
    last_render_hit_ctx: Option<PetRenderHitContext>,
    alpha_hit_tester: CompositeAvatarHitTester,
    started_at: Instant,
    frame_idx: u64,

    // Phase 1：显式双脑模式、附身会话列表、后台委派进度与柔接管面板状态
    brain_mode: BrainModeKind,
    bound_session_id: Option<String>,
    available_sessions: Vec<SessionMeta>,
    delegation_status: Option<DelegationStatusDto>,
    last_delegation_poll: Instant,
    soft_modal_expanded: bool,
    soft_modal_anim: f32,
    soft_modal_task_id: Option<String>,
    soft_modal_worker_sid: Option<String>,
    soft_modal_reply_text: String,
    worker_followup_input: String,
    worker_streaming: bool,
    worker_stream_buf: String,
    active_stream_target: ActiveStreamTarget,
    last_auto_opened_task_id: String,
    last_user_input_for_replace: Option<(String, Option<String>, Option<String>)>,
    queue_full_replace_ready: bool,

    // Phase 2：独立无激活 COM DropCatcher、0-Token 多模态暂存闸门与后台采集/另存为通道
    drop_catcher: DropCatcherHost,
    staging_tray: StagingTray,
    bg_tx: mpsc::Sender<BackgroundTaskResult>,
    bg_rx: mpsc::Receiver<BackgroundTaskResult>,
    capture_busy: bool,
    save_dialog_busy: bool,
    pending_writeback: Option<PendingWriteBackConfirm>,
    writeback_busy: bool,

    // 独立陪伴会话与流式对话状态
    online: bool,
    session_id: Option<String>,
    creating_session: bool,
    pending_message: Option<PendingPetSubmission>,
    input_text: String,
    input_focus_pending: bool,
    streaming: bool,
    stream_raw_buf: String,
    streaming_text_energy: f32,
    pending_delegated_badge: Option<(String, Color32)>,
    bubble: Option<PetBubbleState>,
    last_action_at: f32,
    last_interaction_elapsed: f32,

    // 桌宠独立人格与陪伴偏好（默认 custom，不沿用主会话）
    companion_prefs: CompanionPrefsDto,
    bus_commands: Vec<CompanionBusCommandDto>,
    bus_commands_last_fetch: Instant,
    at_menu_state: AtCommandMenuState,
    asr_caps: CompanionAsrCapabilitiesDto,
    asr_key_draft: String,
    persona_draft: String,
    persona_loaded: bool,
    persona_saving: bool,
    status_hint: Option<(String, bool, Instant)>,

    // Phase 2 + Batch 1：按键说话语音输入状态机、全部自定义热键与 Soul 官方语音输出
    ptt: PttVoiceController,
    voice_notice: Option<(String, bool, Instant)>,
    hotkeys: PetHotkeyConfig,
    hotkey_recorder: HotkeyRecorder,
    hotkey_fallback_note: Option<String>,
    prev_toggle_input_down: bool,
    prev_toggle_avoid_down: bool,
    prev_cancel_down: bool,
    prev_capture_sel_down: bool,
    prev_capture_scr_down: bool,
    tts: PetTtsPlayer,

    // Batch 2：多会话并发状态监听焦点、LLM 主动提醒去重与交互避让暂存
    watch_snapshot: Option<CompanionWatchSnapshotDto>,
    watch_focus_expire_at: Option<Instant>,
    last_watch_reminder_id: String,
    last_watch_focus_sig: String,
    deferred_watch_reminder: Option<CompanionWatchReminderDto>,
    watch_testing: bool,

    // Phase 3.5：宿主静默 P3 电脑状态感知与伪随机休闲搭话
    last_desktop_sample: Instant,
    desktop_status_line: String,
    desktop_testing: bool,

    elapsed: f32,
    last_health_poll: Instant,
    last_pos_save: Instant,
    last_hotkey_at: Instant,
}

impl PetApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: LaunchConfig,
        api: ApiHub,
        mut lifecycle: CoreLifecycle,
        mut hotkey_service: GlobalHotkeyService,
        tray_icon: SystemTrayIcon,
    ) -> Self {
        // 进程级幂等开启 PerMonitorV2 DPI 感知（配合 build.rs 内嵌应用清单双保险）
        Win32PetWindowBridge::enable_per_monitor_v2_dpi();
        // 桌宠退出绝不强杀共享的 7310 Core（主工作台或宿主可能仍在使用）
        lifecycle.stop_on_exit = false;

        let pid = std::process::id();
        let avatar_title = format!("AgentSoul Pet v{APP_VERSION}");
        let bubble_title = format!("AgentSoulPet::QuickBubble::{pid}");
        let input_wing_title = format!("AgentSoulPet::InputWing::{pid}");
        let settings_title = "桌宠陪伴设定".to_string();

        let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
        let pet_prefs = load_pet_prefs(&prefs_dir);
        // 优先使用桌宠独立主题（pet-prefs.json）；首次启动才只读参考主界面主题作为初始值，绝不回写 desktop-prefs.json
        let saved_theme = pet_prefs
            .theme
            .as_deref()
            .map(ThemeId::from_str_id)
            .unwrap_or_else(|| load_desktop_theme_pref(&prefs_dir));

        set_active_theme(saved_theme);
        cc.egui_ctx.set_theme(if saved_theme.is_light() {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        apply_theme_for(&cc.egui_ctx, saved_theme);
        let _ = install_cjk_fonts(&cc.egui_ctx);

        let hotkeys = PetHotkeyConfig {
            toggle_input: {
                let parsed = KeyBinding::parse(&pet_prefs.hotkey_toggle_input);
                if parsed.is_empty() {
                    KeyBinding::default_toggle_input()
                } else {
                    parsed
                }
            },
            ptt: {
                let parsed = KeyBinding::parse(&pet_prefs.ptt_hotkey);
                if parsed.is_empty() {
                    KeyBinding::default_ptt()
                } else {
                    parsed
                }
            },
            hold_interact: {
                let parsed = KeyBinding::parse(&pet_prefs.hotkey_hold_interact);
                if parsed.is_empty() {
                    KeyBinding::default_hold_interact()
                } else {
                    parsed
                }
            },
            cancel: KeyBinding::parse(&pet_prefs.hotkey_cancel),
            toggle_avoid: KeyBinding::parse(&pet_prefs.hotkey_toggle_avoid),
            capture_selection: KeyBinding::parse(&pet_prefs.hotkey_capture_selection),
            capture_screenshot: KeyBinding::parse(&pet_prefs.hotkey_capture_screenshot),
        };

        // 若用户自定义了非默认的「唤起/收起打字」热键，立即重绑系统全局热键
        let mut hotkey_fallback_note = None;
        if hotkeys.toggle_input != KeyBinding::default_toggle_input() {
            hotkey_service = GlobalHotkeyService::disabled();
            if let Some((mods, vk)) = hotkeys.toggle_input.to_win32_register_hotkey() {
                hotkey_service = GlobalHotkeyService::start_custom(cfg.self_check, true, mods, vk);
                if !cfg.self_check && !hotkey_service.is_registered() {
                    hotkey_fallback_note = Some(format!(
                        "{} 已被其他软件占用，已自动改用轻量轮询监听",
                        hotkeys.toggle_input.label_zh()
                    ));
                }
            }
        }
        let capture_sel_hotkey_service = hotkeys
            .capture_selection
            .to_win32_register_hotkey()
            .map(|(mods, vk)| {
                GlobalHotkeyService::start_custom_with_id(
                    cfg.self_check,
                    true,
                    PET_CAPTURE_SEL_HOTKEY_ID,
                    mods,
                    vk,
                )
            })
            .unwrap_or_else(GlobalHotkeyService::disabled);
        let capture_scr_hotkey_service = hotkeys
            .capture_screenshot
            .to_win32_register_hotkey()
            .map(|(mods, vk)| {
                GlobalHotkeyService::start_custom_with_id(
                    cfg.self_check,
                    true,
                    PET_CAPTURE_SCR_HOTKEY_ID,
                    mods,
                    vk,
                )
            })
            .unwrap_or_else(GlobalHotkeyService::disabled);

        api.attach_egui_ctx(cc.egui_ctx.clone());
        hotkey_service.attach_egui_ctx(cc.egui_ctx.clone());
        capture_sel_hotkey_service.attach_egui_ctx(cc.egui_ctx.clone());
        capture_scr_hotkey_service.attach_egui_ctx(cc.egui_ctx.clone());
        tray_icon.attach_egui_ctx(cc.egui_ctx.clone());

        let mut live2d_state = Live2DState::default();
        live2d_state.sync_theme(saved_theme);
        live2d_state.speech = None;
        let mut live2d_bank = Live2DTextureBank::new(cfg.app_root.as_deref());
        live2d_bank.sync_theme(&cc.egui_ctx, saved_theme);

        // 恢复上次记住的桌面位置：交由 Win32 真实显示器工作区校验（完整支持负坐标左副屏，彻底去除 px > -2000.0 误拒）
        let pending_restore_pos = pet_prefs.pos;

        // 启动拉取基础遥测、可用形象、桌宠独立人格配置、后台委派状态，探测 Soul 官方语音输出并订阅多会话状态监听流
        api.fetch_health();
        api.fetch_avatars();
        api.fetch_sessions();
        api.fetch_companion_state();
        api.fetch_companion_persona();
        api.fetch_delegation_status();
        api.probe_notify_tts_status();
        api.start_companion_watch_stream(pet_prefs.session_id.clone());

        let fallback_pairs: [(&'static str, &'static str, bool); 9] = [
            ("open", "base.png", live2d_bank.manifest.open.is_none()),
            ("blink", "eyesClosed.png", live2d_bank.manifest.blink.is_none()),
            ("talk", "mouthOpen.png", live2d_bank.manifest.talk.is_none()),
            ("alert", "alert.png", live2d_bank.manifest.alert.is_none()),
            ("happy", "happy.png", live2d_bank.manifest.happy.is_none()),
            ("think", "think.png", live2d_bank.manifest.think.is_none()),
            ("focus", "focus.png", live2d_bank.manifest.focus.is_none()),
            ("butterfly", "butterfly.png", live2d_bank.manifest.butterfly.is_none()),
            ("sleepy", "sleepy.png", live2d_bank.manifest.sleepy.is_none()),
        ];
        for (key, fname, missing) in fallback_pairs {
            if missing {
                api.fetch_avatar_asset_fallback(key, fname);
            }
        }

        let mut win_ctrl = PetWindowController::default();
        win_ctrl.auto_avoid_cursor = pet_prefs.auto_avoid_cursor;
        win_ctrl.hide_on_fullscreen = pet_prefs.hide_on_fullscreen;
        win_ctrl.idle_opacity = pet_prefs.idle_opacity;
        win_ctrl.ghost_opacity = pet_prefs.ghost_opacity;

        let initial_brain_mode = pet_prefs
            .brain_mode
            .as_deref()
            .map(BrainModeKind::from_str_id)
            .unwrap_or(BrainModeKind::RouteA);
        let initial_bound_session = pet_prefs.bound_session_id.clone();
        let initial_pet_scale = clamp_pet_scale(pet_prefs.scale);
        let initial_companion_w = pet_prefs
            .companion_wing_width
            .map(clamp_companion_wing_width)
            .unwrap_or(INPUT_WING_WIDTH_DP);
        let initial_focus_size = pet_prefs
            .focus_wing_size
            .map(clamp_focus_wing_size)
            .unwrap_or(FOCUS_WING_DEFAULT_SIZE_DP);
        let initial_focus_bg_image = pet_prefs
            .focus_bg_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let initial_focus_bg_opacity = pet_prefs.focus_bg_opacity.clamp(0.10, 0.90);
        let initial_focus_bg_dim = pet_prefs.focus_bg_dim.clamp(0.15, 0.80);
        if initial_brain_mode == BrainModeKind::RouteB {
            if let Some(ref bsid) = initial_bound_session {
                api.fetch_session_frames(bsid.clone(), 40);
            }
        }

        let default_prefs = CompanionPrefsDto {
            persona_mode: "custom".to_string(),
            length_preset: "normal".to_string(),
            tool_policy: "delegate-only".to_string(),
            tool_policy_explicit: false,
            enable_action_tag: true,
            enable_mood: false,
            asr: CompanionAsrPrefsDto {
                engine: "auto".to_string(),
                language: "zh".to_string(),
                endpoint: String::new(),
                model: "FunAudioLLM/SenseVoiceSmall".to_string(),
            },
            watch: CompanionWatchPrefsDto::default(),
            bus: CompanionBusPrefsDto::default(),
            brain_mode: initial_brain_mode.code().to_string(),
            bound_session_id: initial_bound_session.clone(),
        };

        let mut stage_director = StageDirector::with_profile(20261205, EmotionTuningProfile::default());
        if initial_brain_mode != BrainModeKind::RouteA {
            let _ = stage_director.start_mode_transition(initial_brain_mode);
        }

        let mut ptt = PttVoiceController::default();
        ptt.enabled = pet_prefs.ptt_enabled;
        ptt.hotkey = hotkeys.ptt;
        ptt.cancel_key = hotkeys.cancel;
        ptt.trigger_mode = VoiceTriggerMode::from_id(&pet_prefs.ptt_mode);
        ptt.device_name = pet_prefs.ptt_device.clone();
        ptt.auto_send = pet_prefs.ptt_auto_send;
        ptt.vad_threshold = pet_prefs.ptt_vad_threshold.clamp(0.002, 0.08);
        ptt.mic_gain = pet_prefs.ptt_mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
        ptt.sync_mic_gain_atomic();

        let mut tts = PetTtsPlayer::default();
        tts.enabled = pet_prefs.tts_enabled;
        tts.volume = pet_prefs.tts_volume.min(100);
        let (bg_tx, bg_rx) = mpsc::channel();
        let drop_catcher = DropCatcherHost::new();

        Self {
            cfg,
            prefs_dir,
            session_id: pet_prefs.session_id.clone(),
            pet_prefs,
            api,
            _lifecycle: lifecycle,
            hotkey_service,
            capture_sel_hotkey_service,
            capture_scr_hotkey_service,
            tray_icon,
            win_bridge: Win32PetWindowBridge::new(),
            win_ctrl,
            last_sent_passthrough: None,
            avatar_title,
            bubble_title,
            input_wing_title,
            settings_title,
            pending_restore_pos,
            last_monitor_dpi: None,
            last_avatar_phys_rect: None,
            avatar_drag_anchor: None,
            avatar_scale_anchor: None,
            scale_guide_until: None,
            wing_resize_anchor: None,
            wing_tools_expanded: false,
            delegation_banner_hidden: false,
            measured_companion_wing_h: None,
            last_companion_layout_sig: (
                false,
                false,
                false,
                false,
                0,
                false,
                false,
                (false, 0, false),
            ),
            pet_scale: initial_pet_scale,
            companion_wing_width: initial_companion_w,
            focus_wing_size: initial_focus_size,
            focus_bg_image_path: initial_focus_bg_image,
            focus_bg_opacity: initial_focus_bg_opacity,
            focus_bg_dim: initial_focus_bg_dim,
            focus_bg_picking: false,
            focus_bg_tex: None,
            focus_bg_load_failed_path: None,
            focus_messages: Vec::new(),
            focus_loaded_sid: None,
            last_bubble_action_rect: None,
            last_bubble_screen_rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 176.0)),
            last_wing_on_left: true,
            fullscreen_hidden: false,
            fullscreen_watchdog_stop: None,
            fullscreen_wake_flag: Arc::new(AtomicBool::new(false)),
            input_wing_focus_attempts_left: 0,
            gl: cc.gl.clone(),
            wgl_error_count: 0,
            last_wgl_error: 0,
            sibling_wing_fallback_active: PET_SIBLING_WING_ENTRY_READY
                && is_pet_sibling_wing_forced(),
            wgl_fallback_diag_noted: false,
            stage_director,
            last_rig_frame: RigParameterFrame::default(),
            live2d_state,
            live2d_bank,
            last_draw_rect: Rect::from_min_size(pos2(40.0, 90.0), vec2(240.0, 320.0)),
            last_render_hit_ctx: None,
            alpha_hit_tester: CompositeAvatarHitTester::default(),
            started_at: Instant::now(),
            frame_idx: 0,
            brain_mode: initial_brain_mode,
            bound_session_id: initial_bound_session,
            available_sessions: Vec::new(),
            delegation_status: None,
            last_delegation_poll: Instant::now() - Duration::from_secs(3),
            soft_modal_expanded: false,
            soft_modal_anim: 0.0,
            soft_modal_task_id: None,
            soft_modal_worker_sid: None,
            soft_modal_reply_text: String::new(),
            worker_followup_input: String::new(),
            worker_streaming: false,
            worker_stream_buf: String::new(),
            active_stream_target: ActiveStreamTarget::Foreground,
            last_auto_opened_task_id: String::new(),
            last_user_input_for_replace: None,
            queue_full_replace_ready: false,
            drop_catcher,
            staging_tray: StagingTray::default(),
            bg_tx,
            bg_rx,
            capture_busy: false,
            save_dialog_busy: false,
            pending_writeback: None,
            writeback_busy: false,
            online: false,
            creating_session: false,
            pending_message: None,
            input_text: String::new(),
            input_focus_pending: false,
            streaming: false,
            stream_raw_buf: String::new(),
            streaming_text_energy: 0.0,
            pending_delegated_badge: None,
            bubble: None,
            last_action_at: 0.0,
            last_interaction_elapsed: 0.0,
            companion_prefs: default_prefs,
            bus_commands: Vec::new(),
            bus_commands_last_fetch: Instant::now() - Duration::from_secs(10),
            at_menu_state: AtCommandMenuState::default(),
            asr_caps: CompanionAsrCapabilitiesDto::default(),
            asr_key_draft: String::new(),
            persona_draft: String::new(),
            persona_loaded: false,
            persona_saving: false,
            status_hint: None,
            ptt,
            voice_notice: None,
            hotkeys,
            hotkey_recorder: HotkeyRecorder::default(),
            hotkey_fallback_note,
            prev_toggle_input_down: false,
            prev_toggle_avoid_down: false,
            prev_cancel_down: false,
            prev_capture_sel_down: false,
            prev_capture_scr_down: false,
            tts,
            watch_snapshot: None,
            watch_focus_expire_at: None,
            last_watch_reminder_id: String::new(),
            last_watch_focus_sig: String::new(),
            deferred_watch_reminder: None,
            watch_testing: false,
            last_desktop_sample: Instant::now() - Duration::from_secs(3),
            desktop_status_line: "当前感知：等待首次采样...".to_string(),
            desktop_testing: false,
            elapsed: 0.0,
            last_health_poll: Instant::now(),
            last_pos_save: Instant::now(),
            last_hotkey_at: Instant::now() - Duration::from_secs(1),
        }
    }

    fn set_hint(&mut self, msg: impl Into<String>, ok: bool) {
        self.status_hint = Some((msg.into(), ok, Instant::now() + Duration::from_secs(3)));
    }

    /// 统一同步 Avatar 透明本体根视口点击穿透态：
    /// 1. 仅作用于精确绑定的 `avatar_hwnd`，锁定 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST`，永不误伤子视口；
    /// 2. 同步 `ViewportCommand::MousePassthrough` 与 Win32 `GWL_EXSTYLE`，防止 winit 洗白穿透位。
    fn sync_click_through(&mut self, ctx: &egui::Context) {
        let ct = self
            .win_bridge
            .resolve_avatar_click_through(self.win_ctrl.click_through);
        let report = self.win_bridge.sync_window_styles(ct);
        if self.last_sent_passthrough != Some(ct) || report.passthrough_desynced {
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(ct));
            self.last_sent_passthrough = Some(ct);
        }
    }

    /// 唤起并聚焦**实心非透明 IME 输入侧翼子视口**（绝不激活透明 Avatar 本体窗）；
    /// 仅当 `PET_SIBLING_WING_ENTRY_READY == true` 且运行期已切入 WGL 回退线时才调用 `spawn_pet_sibling_wing`，
    /// 避免 Phase 0 在 `--pet-wing` 入口就绪前误拉起主工作台。
    fn open_and_focus_input_wing(&mut self, ctx: &egui::Context) {
        if PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active {
            let anchor = self
                .last_avatar_phys_rect
                .map(|r| [r.right + 12, r.top]);
            match spawn_pet_sibling_wing(&self.cfg, self.session_id.as_deref(), anchor) {
                Ok(()) => self.set_hint("已通过独立实心侧翼子进程唤起输入", true),
                Err(e) => self.set_hint(e, false),
            }
            self.win_ctrl.close_input();
            self.input_focus_pending = false;
            self.input_wing_focus_attempts_left = 0;
            return;
        }

        // HIGH-3 ①：不再无条件关闭 Avatar 穿透，保持 Avatar 透明留白始终 click_through = true
        self.input_focus_pending = true;
        // MEDIUM-1：有限尝试预算（最多 2 帧），防止系统前台锁拒绝 SetForegroundWindow 时 60FPS 无限重入
        self.input_wing_focus_attempts_left = 2;
        self.sync_click_through(ctx);
        self.sync_child_viewport_anchors(ctx.screen_rect());
        let hwnd_bound = self.win_bridge.has_input_wing_hwnd();
        let _ = consume_input_wing_focus_attempt(
            &mut self.input_wing_focus_attempts_left,
            hwnd_bound,
            || self.win_bridge.show_and_focus_input_wing(),
        );
    }

    /// 运行期 WGL 错误探测钩子（HIGH-1）：
    /// - 每帧有界循环（最多 16 次）排空 `gl.get_error()` 队列；
    /// - 任一干净帧立即归零连续出错帧数；
    /// - 仅在 `PET_SIBLING_WING_ENTRY_READY == true` 时切换独立子进程侧翼回退线，Phase 0 仅记录诊断告警而不锁死同进程实心侧翼。
    fn poll_wgl_health(&mut self) {
        if PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active {
            return;
        }
        if let Some(gl) = &self.gl {
            let tripped = update_wgl_error_streak(
                &mut self.wgl_error_count,
                &mut self.last_wgl_error,
                || unsafe { gl.get_error() },
            );
            if tripped {
                if PET_SIBLING_WING_ENTRY_READY {
                    self.sibling_wing_fallback_active = true;
                    self.win_bridge.set_input_wing_visible_noactivate(false);
                    self.set_hint(
                        format!(
                            "探测到多视口 WGL 异常 (0x{:X})，已自动切入独立侧翼回退模式",
                            self.last_wgl_error
                        ),
                        false,
                    );
                } else if !self.wgl_fallback_diag_noted {
                    self.wgl_fallback_diag_noted = true;
                    self.set_hint(
                        format!(
                            "WGL 探测诊断：连续观测到 GL 错误 0x{:X}（Phase 0 保持同进程实心侧翼运行）",
                            self.last_wgl_error
                        ),
                        false,
                    );
                }
            }
        }
    }

    fn has_active_status_hint(&self) -> bool {
        self.status_hint
            .as_ref()
            .is_some_and(|(_, _, until)| Instant::now() <= *until)
    }

    fn at_menu_layout_key(&self) -> (bool, usize, bool) {
        let (q, arg_cmd) = at_menu_mode_for_input(
            &self.input_text,
            &self.bus_commands,
            &self.at_menu_state,
        );
        if let Some(query) = q {
            let cnt = filter_bus_commands(&self.bus_commands, &query).len().min(5);
            (true, cnt, false)
        } else {
            (false, 0, arg_cmd.is_some())
        }
    }

    fn at_menu_extra_height(&self) -> f32 {
        let (menu_open, rows, has_arg_hint) = self.at_menu_layout_key();
        if menu_open {
            if rows == 0 {
                68.0
            } else {
                44.0 + (rows as f32) * 32.0
            }
        } else if has_arg_hint {
            34.0
        } else {
            0.0
        }
    }

    fn maybe_refresh_bus_commands(&mut self) {
        if self.bus_commands_last_fetch.elapsed() >= Duration::from_secs(5) {
            self.bus_commands_last_fetch = Instant::now();
            self.api.fetch_companion_bus_commands();
        }
    }

    fn invoke_at_bus_command(&mut self, command: String, args: String, raw_text: String) {
        self.tts.stop();
        self.win_ctrl.mark_message_sent();
        self.last_interaction_elapsed = self.elapsed;
        // 派发瞬间先给轻好奇起势，避免提前占用 Happy 导致结果回传时跳过切态弹跳与光环动画
        self.trigger_stage_emotion("curious", 0.42, false);
        self.at_menu_state = AtCommandMenuState::default();
        self.api
            .invoke_companion_bus_command(command, args, raw_text, self.session_id.clone());
    }

    fn companion_layout_signature(
        &self,
    ) -> (bool, bool, bool, bool, usize, bool, bool, (bool, usize, bool)) {
        (
            self.brain_mode == BrainModeKind::RouteB,
            self.wing_tools_expanded,
            self.has_delegation_banner(),
            self.soft_modal_expanded,
            self.staging_tray.len(),
            self.pending_writeback.is_some(),
            self.has_active_status_hint(),
            self.at_menu_layout_key(),
        )
    }

    fn desired_wing_logical_size(&self) -> (f32, f32) {
        let is_route_b = self.brain_mode == BrainModeKind::RouteB;
        let wb_extra = self
            .pending_writeback
            .as_ref()
            .map(|wb| 72.0 + if wb.multiline_ide_warn { 18.0 } else { 0.0 })
            .unwrap_or(0.0);
        let at_extra = if is_route_b {
            0.0
        } else {
            self.at_menu_extra_height()
        };
        let (w, mut static_h) = compute_adaptive_wing_logical_size(
            is_route_b,
            self.companion_wing_width,
            self.focus_wing_size,
            self.wing_tools_expanded,
            self.has_delegation_banner(),
            self.soft_modal_anim,
            !self.staging_tray.is_empty(),
            wb_extra,
            self.has_active_status_hint(),
        );
        if !is_route_b {
            static_h = (static_h + at_extra).min(720.0);
            if let Some(measured) = self.measured_companion_wing_h {
                return (w, static_h.max(measured).round());
            }
        }
        (w, static_h)
    }

    fn has_delegation_item(&self) -> bool {
        if self.soft_modal_expanded || self.queue_full_replace_ready {
            return true;
        }
        if let Some(st) = self.delegation_status.as_ref() {
            if st.running_task.is_some()
                || st.queued_task.is_some()
                || st.recent_tasks.iter().any(|t| t.status == "completed")
            {
                return true;
            }
        }
        false
    }

    fn has_delegation_banner(&self) -> bool {
        self.has_delegation_item() && (!self.delegation_banner_hidden || self.soft_modal_expanded)
    }

    /// 启动轻量全屏恢复看门狗：解决 Avatar `SW_HIDE` 后 Windows 暂停 `WM_PAINT` 导致 `eframe::update` 停转、
    /// 退出全屏后桌宠不自动回来的问题（全屏期间 0 GPU 渲染，退出全屏后 <= 400ms 自动恢复显示与置顶）。
    fn start_fullscreen_wakeup_watchdog(&mut self, ctx: &egui::Context) {
        if self.fullscreen_watchdog_stop.is_some() {
            return;
        }
        let avatar_hwnd = self.win_bridge.avatar_hwnd();
        if avatar_hwnd == 0 {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop);
        let wake_clone = Arc::clone(&self.fullscreen_wake_flag);
        let repaint_ctx = ctx.clone();
        self.fullscreen_watchdog_stop = Some(stop);
        let _ = std::thread::Builder::new()
            .name("as-pet-fs-watch".to_string())
            .spawn(move || {
                while !stop_clone.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(400));
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    if !Win32PetWindowBridge::query_fullscreen_for_hwnd(avatar_hwnd) {
                        wake_clone.store(true, Ordering::SeqCst);
                        let _ = Win32PetWindowBridge::show_avatar_topmost_noactivate(avatar_hwnd);
                        repaint_ctx.request_repaint();
                        break;
                    }
                }
            });
    }

    fn stop_fullscreen_wakeup_watchdog(&mut self) {
        if let Some(stop) = self.fullscreen_watchdog_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn spawn_pick_focus_bg_dialog(&mut self, ctx: &egui::Context) {
        if self.focus_bg_picking {
            return;
        }
        self.focus_bg_picking = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let res = pick_image_with_dialog();
            let _ = tx.send(BackgroundTaskResult::PickedFocusBg(res));
            repaint.request_repaint();
        });
    }

    /// 懒加载并缓存专注模式自定义聊天背景 GPU 纹理（超大壁纸平滑缩放到 <=1920 边长，不占爆显存）。
    fn ensure_focus_bg_texture(&mut self, ctx: &egui::Context) {
        let Some(path) = self.focus_bg_image_path.clone() else {
            self.focus_bg_tex = None;
            self.focus_bg_load_failed_path = None;
            return;
        };
        if self
            .focus_bg_tex
            .as_ref()
            .is_some_and(|(loaded_p, _, _)| loaded_p == &path)
        {
            return;
        }
        if self.focus_bg_load_failed_path.as_deref() == Some(path.as_str()) {
            return;
        }
        match image::open(&path) {
            Ok(img) => {
                let resized = if img.width() > 1920 || img.height() > 1920 {
                    img.resize(1920, 1920, image::imageops::FilterType::Triangle)
                } else {
                    img
                };
                let rgba = resized.to_rgba8();
                let size = [rgba.width() as usize, rgba.height() as usize];
                let color_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                let tex = ctx.load_texture(
                    "pet_focus_custom_bg_tex",
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                self.focus_bg_tex = Some((path, tex, size));
                self.focus_bg_load_failed_path = None;
            }
            Err(e) => {
                self.focus_bg_tex = None;
                self.focus_bg_load_failed_path = Some(path);
                self.set_hint(format!("读取自定义背景图失败：{e}"), false);
            }
        }
    }

    /// 跨显示器物理像素锚定轻气泡与实心输入侧翼，并自动响应 DPI 切换（`WM_DPICHANGED`）及柔接管展开高度。
    fn sync_child_viewport_anchors(&mut self, screen_rect: Rect) {
        let Some((avatar_rect, mon)) = self.win_bridge.query_avatar_window_and_monitor() else {
            return;
        };
        let cur_dpi = (mon.dpi_x, mon.dpi_y);
        let dpi_changed = self.last_monitor_dpi != Some(cur_dpi);
        if dpi_changed {
            self.last_monitor_dpi = Some(cur_dpi);
        }
        self.last_avatar_phys_rect = Some(avatar_rect);

        let char_phys = compute_character_physical_rect(avatar_rect, self.last_draw_rect, screen_rect);
        let bubble_rect = compute_anchored_physical_rect(
            char_phys,
            (360.0, 176.0),
            AnchorPlacement::QuickBubbleTop,
            mon,
            8.0,
        );
        self.win_bridge.set_bubble_rect_physical(bubble_rect);

        if !(PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active) {
            // HIGH-3 ③：WingBeside 水平参考改用完整 avatar_rect，保证 InputWing 与透明 Avatar 零水平重叠
            let wing_anchor = compute_wing_anchor_rect(avatar_rect, char_phys);
            let wing_size_dp = self.desired_wing_logical_size();
            let wing_rect = compute_anchored_physical_rect(
                wing_anchor,
                wing_size_dp,
                AnchorPlacement::WingBeside,
                mon,
                10.0,
            );
            self.last_wing_on_left = wing_rect.right <= avatar_rect.left + 8;
            self.win_bridge.set_input_wing_rect_physical(wing_rect);
        }
    }

    /// 基于上帧真实 `DeformGrid` 与全分辨率 max-alpha `DualAlphaMask` 执行零 GPU 回读轮廓命中（含过渡态并集与 180ms 防抖），
    /// 并同步输出宽松（8px）轮廓命中供 `DropCatcher` 探测使用；贴图尚未加载完成时首项返回 `None` 交由旧矩形兜底。
    fn evaluate_alpha_silhouette_hit_pair(
        &mut self,
        env: &PetEnvSample,
        screen_rect: Rect,
    ) -> (Option<bool>, bool) {
        let fallback_loose =
            env.cursor_in_window && PetWindowController::is_cursor_in_character_silhouette(env.cursor_norm);
        let Some(hit_ctx) = self.last_render_hit_ctx.as_ref() else {
            return (None, fallback_loose);
        };
        let Some(grid) = hit_ctx.deform_grid.as_ref() else {
            return (None, fallback_loose);
        };
        let Some(primary_mask) = self.live2d_bank.mask_for_action(hit_ctx.action) else {
            return (None, fallback_loose);
        };

        let prev_mask = if hit_ctx.action_blend < 0.995 {
            self.live2d_bank.mask_for_action(hit_ctx.prev_action)
        } else if hit_ctx.theme_transition < 0.995 {
            self.live2d_bank
                .mask_for_theme_action(hit_ctx.prev_theme, hit_ctx.action)
        } else {
            None
        };
        let effective_blend = hit_ctx.action_blend.min(hit_ctx.theme_transition);

        let logical_pos = if env.cursor_in_window {
            env.cursor_px
                .zip(env.avatar_rect_px)
                .and_then(|(cpx, rpx)| map_physical_cursor_to_logical(cpx, rpx, screen_rect))
                .or_else(|| {
                    env.cursor_norm.map(|(nx, ny)| {
                        pos2(
                            screen_rect.left() + nx * screen_rect.width(),
                            screen_rect.top() + ny * screen_rect.height(),
                        )
                    })
                })
                .unwrap_or_else(|| pos2(-10_000.0, -10_000.0))
        } else {
            pos2(-10_000.0, -10_000.0)
        };

        let now_ms = self.started_at.elapsed().as_millis() as u64;
        let res = self.alpha_hit_tester.hit_test(&HitTestQuery {
            pos: logical_pos,
            now_ms,
            primary_mask,
            prev_mask,
            action_blend: effective_blend,
            grid,
        });
        let loose_hit = if let Some((u, v)) = res.uv {
            let p_loose = primary_mask.loose.sample_uv(u, v);
            let prev_loose = effective_blend < 0.995
                && prev_mask.is_some_and(|pm| pm.loose.sample_uv(u, v));
            p_loose || prev_loose
        } else {
            false
        };
        (Some(res.hit), loose_hit || res.hit)
    }

    fn has_visible_bubble_content(&self) -> bool {
        if self.has_active_voice_banner() {
            return true;
        }
        if let Some(bub) = &self.bubble {
            if self.streaming || self.elapsed < bub.expire_at {
                return true;
            }
        }
        if let Some(snap) = &self.watch_snapshot {
            if snap.enabled
                && snap
                    .focus
                    .as_ref()
                    .is_some_and(|f| !f.phase.starts_with("desktop_"))
            {
                return true;
            }
        }
        false
    }

    fn persist_pet_prefs(&mut self) {
        self.pet_prefs.auto_avoid_cursor = self.win_ctrl.auto_avoid_cursor;
        self.pet_prefs.hide_on_fullscreen = self.win_ctrl.hide_on_fullscreen;
        self.pet_prefs.idle_opacity = self.win_ctrl.idle_opacity;
        self.pet_prefs.ghost_opacity = self.win_ctrl.ghost_opacity;
        self.pet_prefs.scale = clamp_pet_scale(self.pet_scale);
        self.pet_prefs.companion_wing_width =
            Some(clamp_companion_wing_width(self.companion_wing_width));
        self.pet_prefs.focus_wing_size = Some(clamp_focus_wing_size(self.focus_wing_size));
        self.pet_prefs.focus_bg_image = self.focus_bg_image_path.clone();
        self.pet_prefs.focus_bg_opacity = self.focus_bg_opacity.clamp(0.10, 0.90);
        self.pet_prefs.focus_bg_dim = self.focus_bg_dim.clamp(0.15, 0.80);
        self.pet_prefs.session_id = self.session_id.clone();
        self.pet_prefs.brain_mode = Some(self.brain_mode.code().to_string());
        self.pet_prefs.bound_session_id = self.bound_session_id.clone();
        self.pet_prefs.ptt_enabled = self.ptt.enabled;
        self.pet_prefs.ptt_hotkey = self.hotkeys.ptt.to_config_string();
        self.pet_prefs.ptt_mode = self.ptt.trigger_mode.id().to_string();
        self.pet_prefs.ptt_device = self.ptt.device_name.clone();
        self.pet_prefs.ptt_auto_send = self.ptt.auto_send;
        self.pet_prefs.ptt_vad_threshold = self.ptt.vad_threshold;
        self.pet_prefs.ptt_mic_gain = self.ptt.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
        self.pet_prefs.hotkey_toggle_input = self.hotkeys.toggle_input.to_config_string();
        self.pet_prefs.hotkey_hold_interact = self.hotkeys.hold_interact.to_config_string();
        self.pet_prefs.hotkey_cancel = self.hotkeys.cancel.to_config_string();
        self.pet_prefs.hotkey_toggle_avoid = self.hotkeys.toggle_avoid.to_config_string();
        self.pet_prefs.hotkey_capture_selection = self.hotkeys.capture_selection.to_config_string();
        self.pet_prefs.hotkey_capture_screenshot =
            self.hotkeys.capture_screenshot.to_config_string();
        self.pet_prefs.tts_enabled = self.tts.enabled;
        self.pet_prefs.tts_volume = self.tts.volume.min(100);
        let _ = save_pet_prefs(&self.prefs_dir, &self.pet_prefs);
    }

    /// 将最新热键配置热生效到系统全局热键线程与 PTT 控制器（无需重启桌宠）
    fn apply_hotkeys_live(&mut self, ctx: &egui::Context, rebind_global: bool) {
        self.ptt.hotkey = self.hotkeys.ptt;
        self.ptt.cancel_key = self.hotkeys.cancel;
        if rebind_global {
            // 先显式注销旧全局热键再注册新热键
            self.hotkey_service = GlobalHotkeyService::disabled();
            self.capture_sel_hotkey_service = GlobalHotkeyService::disabled();
            self.capture_scr_hotkey_service = GlobalHotkeyService::disabled();
            self.hotkey_fallback_note = None;
            if let Some((mods, vk)) = self.hotkeys.toggle_input.to_win32_register_hotkey() {
                let svc = GlobalHotkeyService::start_custom(self.cfg.self_check, true, mods, vk);
                if !self.cfg.self_check && !svc.is_registered() {
                    self.hotkey_fallback_note = Some(format!(
                        "{} 已被其他软件占用，已自动改用轻量轮询监听",
                        self.hotkeys.toggle_input.label_zh()
                    ));
                }
                svc.attach_egui_ctx(ctx.clone());
                self.hotkey_service = svc;
            }
            if let Some((mods, vk)) = self.hotkeys.capture_selection.to_win32_register_hotkey() {
                let svc = GlobalHotkeyService::start_custom_with_id(
                    self.cfg.self_check,
                    true,
                    PET_CAPTURE_SEL_HOTKEY_ID,
                    mods,
                    vk,
                );
                svc.attach_egui_ctx(ctx.clone());
                self.capture_sel_hotkey_service = svc;
            }
            if let Some((mods, vk)) = self.hotkeys.capture_screenshot.to_win32_register_hotkey() {
                let svc = GlobalHotkeyService::start_custom_with_id(
                    self.cfg.self_check,
                    true,
                    PET_CAPTURE_SCR_HOTKEY_ID,
                    mods,
                    vk,
                );
                svc.attach_egui_ctx(ctx.clone());
                self.capture_scr_hotkey_service = svc;
            }
            self.prev_toggle_input_down = self.hotkeys.toggle_input.is_pressed(false);
            self.prev_capture_sel_down = self.hotkeys.capture_selection.is_pressed(false);
            self.prev_capture_scr_down = self.hotkeys.capture_screenshot.is_pressed(false);
        }
        self.persist_pet_prefs();
    }

    fn speak_text_if_ready(&mut self, raw_text: &str) {
        if !self.tts.can_speak() {
            return;
        }
        let clean = sanitize_text_for_tts(raw_text);
        if clean.is_empty() {
            return;
        }
        let seq = self.tts.next_request_seq();
        self.tts.synthesizing = true;
        self.api.synthesize_pet_tts_via_soul(seq, clean);
    }

    fn set_voice_notice(&mut self, msg: impl Into<String>, ok: bool, secs: u64) {
        self.voice_notice = Some((msg.into(), ok, Instant::now() + Duration::from_secs(secs)));
    }

    fn apply_theme(&mut self, ctx: &egui::Context, target: ThemeId) {
        set_active_theme(target);
        ctx.set_theme(if target.is_light() {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        apply_theme_for(ctx, target);
        self.live2d_state.sync_theme(target);
        self.live2d_bank.sync_theme(ctx, target);
        self.win_bridge.sync_wing_backdrop_theme(target);
        // 仅持久化到桌宠独立配置 pet-prefs.json，绝不影响主界面 desktop-prefs.json
        self.pet_prefs.theme = Some(target.as_str().to_string());
        self.persist_pet_prefs();
        self.set_hint(format!("已切换至「{}」", target.display_name()), true);
        ctx.request_repaint();
    }

    /// 统一通过单个 `StageDirector` 驱动动作、脸红/呼吸与粒子表现（覆盖全部 10 类 `EmotionKind`）。
    fn trigger_stage_emotion(&mut self, emotion_or_action: &str, intensity: f32, shy: bool) {
        let raw_key = if shy { "shy" } else { emotion_or_action.trim() };
        let (sig, inst) = self.stage_director.push_delegated_emotion(raw_key, intensity);
        apply_director_emotion_to_live2d(&mut self.live2d_state, &sig, &inst);
        let origin = self.last_draw_rect.center();
        if shy || raw_key.eq_ignore_ascii_case("shy") {
            self.live2d_state.spawn_pat_particles(origin);
        } else if raw_key.eq_ignore_ascii_case("butterfly") || raw_key.eq_ignore_ascii_case("whale")
        {
            trigger_pet_companion_action(&mut self.live2d_state, raw_key, false, origin);
        }
        self.last_action_at = self.elapsed;
    }

    /// 显式切换双脑模式（仅由用户点击触发，绝不自动猜测）：
    /// 驱动 `StageDirector::start_mode_transition` 仪式感过渡并调用 `POST /api/companion/brain-mode` 抑制 Watcher 自扰。
    fn switch_brain_mode(&mut self, next: BrainModeKind, bound_sid: Option<String>) {
        if let Some(sid) = bound_sid {
            let trimmed = sid.trim().to_string();
            if !trimmed.is_empty() {
                self.bound_session_id = Some(trimmed);
            }
        }
        if next == BrainModeKind::RouteB {
            if self.bound_session_id.is_none() {
                self.bound_session_id = self
                    .available_sessions
                    .iter()
                    .find(|s| Some(s.id.as_str()) != self.session_id.as_deref())
                    .or_else(|| self.available_sessions.first())
                    .map(|s| s.id.clone());
            }
            self.api.fetch_sessions();
            if let Some(ref bsid) = self.bound_session_id {
                if self.focus_loaded_sid.as_deref() != Some(bsid.as_str()) {
                    self.focus_messages.clear();
                }
                self.api.fetch_session_frames(bsid.clone(), 40);
            }
        }
        let changed = self.brain_mode != next;
        self.brain_mode = next;
        self.companion_prefs.brain_mode = next.code().to_string();
        self.companion_prefs.bound_session_id = self.bound_session_id.clone();
        if changed {
            let custom_cue = self.alpha_hit_tester.catalog().and_then(|cat| match next {
                BrainModeKind::RouteB => cat.enter_focus_cue.clone(),
                BrainModeKind::RouteA => cat.leave_focus_cue.clone(),
            });
            let _ = self
                .stage_director
                .start_mode_transition_with_cue(next, custom_cue);
            let dir = match next {
                BrainModeKind::RouteB => ModeTransitionDirection::EnterFocus,
                BrainModeKind::RouteA => ModeTransitionDirection::LeaveFocus,
            };
            trigger_mode_ceremony_particles(
                &mut self.live2d_state,
                dir,
                self.last_draw_rect.center(),
            );
            let ceremony_act = match dir {
                ModeTransitionDirection::EnterFocus => Live2DAction::Focus,
                ModeTransitionDirection::LeaveFocus => Live2DAction::Happy,
            };
            self.live2d_state.set_action(ceremony_act);
            self.last_action_at = self.elapsed;
        }
        self.api.set_companion_brain_mode(
            next.code().to_string(),
            self.bound_session_id.clone(),
            Some(self.soft_modal_expanded),
        );
        self.persist_pet_prefs();
        self.set_hint(format!("已切换至{}", next.label_zh()), true);
    }

    fn open_soft_takeover_modal(&mut self, task_id: Option<String>, worker_sid: Option<String>) {
        if let Some(tid) = task_id.filter(|s| !s.trim().is_empty()) {
            self.soft_modal_task_id = Some(tid);
        }
        if let Some(wsid) = worker_sid.filter(|s| !s.trim().is_empty()) {
            self.soft_modal_worker_sid = Some(wsid.clone());
            self.api.fetch_session_frames(wsid, 16);
        }
        self.soft_modal_expanded = true;
        self.win_ctrl.modal_pinned = true;
        if !self.win_ctrl.input_open {
            self.win_ctrl.open_input();
        }
        self.api.set_companion_brain_mode(
            self.brain_mode.code().to_string(),
            self.bound_session_id.clone(),
            Some(true),
        );
    }

    /// 统一在任何收起输入侧翼 / 退出 / 切去设置窗路径上同步清空柔接管展开状态，
    /// 防止后端 Watcher 的 `workerModalExpanded` 永久卡在 `true` 抑制后台提醒。
    fn sync_soft_modal_collapsed(&mut self) {
        if self.soft_modal_expanded || self.win_ctrl.modal_pinned {
            self.soft_modal_expanded = false;
            self.win_ctrl.modal_pinned = false;
            self.api.set_companion_brain_mode(
                self.brain_mode.code().to_string(),
                self.bound_session_id.clone(),
                Some(false),
            );
        }
    }

    fn close_soft_takeover_modal(&mut self) {
        let task_id = pick_close_modal_task_id(
            self.soft_modal_task_id.as_deref(),
            self.delegation_status.as_ref(),
        );
        let closed_via_endpoint = if let Some((tid, fg_sid, summary_note)) =
            plan_close_delegation_modal(
                task_id.as_deref(),
                self.session_id.as_deref(),
                &self.soft_modal_reply_text,
            )
        {
            self.api.close_delegation_modal(tid, fg_sid, summary_note);
            true
        } else {
            false
        };
        if self.worker_streaming {
            if let Some(wsid) = self.soft_modal_worker_sid.clone().or_else(|| {
                self.delegation_status
                    .as_ref()
                    .and_then(|st| st.worker_sid.clone())
            }) {
                self.api
                    .abort_turn(wsid, Some("pet_close_soft_modal".to_string()));
            }
            self.worker_streaming = false;
            self.active_stream_target = ActiveStreamTarget::Foreground;
        }
        self.soft_modal_expanded = false;
        self.win_ctrl.modal_pinned = false;
        self.worker_followup_input.clear();
        // 严格保持显式双脑模式不变（绝不隐式覆盖 RouteB），且仅当未走 close-modal 端点时补发 modalExpanded=false，避免并发双 POST 竞态
        if !closed_via_endpoint {
            self.api.set_companion_brain_mode(
                self.brain_mode.code().to_string(),
                self.bound_session_id.clone(),
                Some(false),
            );
        }
        self.persist_pet_prefs();
        self.set_hint("已关闭柔接管并回灌摘要至前台会话", true);
    }

    fn submit_worker_followup(&mut self, text: String) {
        let clean = text.trim().to_string();
        if clean.is_empty() {
            return;
        }
        if is_worker_busy_for_followup(self.delegation_status.as_ref()) {
            self.set_hint("当前后台任务运行中，请先中止或等待完成后再追问", false);
            return;
        }
        let Some(worker_sid) = self.soft_modal_worker_sid.clone().or_else(|| {
            self.delegation_status
                .as_ref()
                .and_then(|st| st.worker_sid.clone())
        }) else {
            self.set_hint("暂无可追问的后台会话", false);
            return;
        };
        self.win_ctrl.touch_input_activity();
        self.last_interaction_elapsed = self.elapsed;
        self.trigger_stage_emotion("think", 0.55, false);
        self.worker_streaming = true;
        self.worker_stream_buf.clear();
        self.active_stream_target = ActiveStreamTarget::WorkerFollowup(worker_sid.clone());
        let req = TurnRequest::new(worker_sid, Some(clean), None, false);
        self.api.start_turn_stream_with_request(req);
    }

    fn apply_delegation_status(&mut self, st: DelegationStatusDto) {
        if let Some(wsid) = st.worker_sid.as_deref().filter(|s| !s.trim().is_empty()) {
            if self.soft_modal_worker_sid.is_none() {
                self.soft_modal_worker_sid = Some(wsid.to_string());
            }
        }
        self.queue_full_replace_ready = st.running_task.is_some() && st.queued_task.is_some();

        // 监测最新完工且尚未结案（closedAt == None）的后台任务（Node 按时间顺序 append 到队尾，必须从尾部倒序取最新）
        if let Some(done) = latest_unclosed_completed_task(&st).cloned() {
            if done.id != self.last_auto_opened_task_id {
                self.last_auto_opened_task_id = done.id.clone();
                if let Some(prev) = done.effective_result_preview() {
                    self.soft_modal_reply_text = prev.to_string();
                }
                if let Some(emo) = done.emotion.as_deref().filter(|s| !s.trim().is_empty()) {
                    self.trigger_stage_emotion(emo, 0.72, false);
                } else {
                    self.trigger_stage_emotion("happy", 0.65, false);
                }
                self.delegation_banner_hidden = false;
                self.open_soft_takeover_modal(Some(done.id), Some(done.worker_sid));
            }
        }
        self.delegation_status = Some(st);
    }

    fn active_target_session_id(&self) -> Option<String> {
        match self.brain_mode {
            BrainModeKind::RouteA => self.session_id.clone(),
            BrainModeKind::RouteB => self.bound_session_id.clone(),
        }
    }

    /// 0-Token 暂存互动反馈：绝对不调用 LLM，仅本地触发预设表情 + 轻气泡询问 + 自动展开实心 InputWing。
    fn on_staged_item_added(
        &mut self,
        ctx: &egui::Context,
        emotion: &str,
        hint: Option<String>,
    ) {
        self.trigger_stage_emotion(emotion, 0.72, false);
        self.last_interaction_elapsed = self.elapsed;
        self.bubble = Some(PetBubbleState {
            bubbles: vec!["收到啦，想让我怎么处理？".to_string()],
            truncated: false,
            badge: Some((
                format!("暂存闸门 · {} 项 (0-Token)", self.staging_tray.len()),
                palette::NEON_CYAN,
            )),
            show_open_main: false,
            updated_at: self.elapsed,
            expire_at: self.elapsed + 9.0,
        });
        self.win_ctrl.open_input();
        self.win_ctrl.staging_pinned = self.win_ctrl.input_open && !self.staging_tray.is_empty();
        self.open_and_focus_input_wing(ctx);
        if let Some(msg) = hint {
            self.set_hint(msg, true);
        }
        ctx.request_repaint();
    }

    fn show_staging_reject(&mut self, ctx: &egui::Context, msg: String) {
        self.trigger_stage_emotion("alert", 0.72, false);
        self.set_hint(msg.clone(), false);
        self.bubble = Some(PetBubbleState {
            bubbles: vec![msg],
            truncated: false,
            badge: Some(("安全拦截".to_string(), palette::SOFT_RED)),
            show_open_main: false,
            updated_at: self.elapsed,
            expire_at: self.elapsed + 6.5,
        });
        ctx.request_repaint();
    }

    fn stage_image_into_tray(
        &mut self,
        ctx: &egui::Context,
        filename: String,
        claimed_mime: String,
        bytes: Vec<u8>,
    ) {
        if bytes.len() > MAX_STAGE_IMAGE_BYTES {
            self.show_staging_reject(
                ctx,
                format!(
                    "图片体积 {:.2}MB 超过 8MB 暂存上限，已拒收（严禁静默压缩）",
                    bytes.len() as f64 / (1024.0 * 1024.0)
                ),
            );
            return;
        }
        let Some(detected_mime) = detect_image_mime(&bytes) else {
            let _ = claimed_mime;
            self.show_staging_reject(
                ctx,
                "仅支持 PNG / JPEG / GIF / WEBP 有效图像，魔数校验未通过已拒收".to_string(),
            );
            return;
        };
        let bytes_len = bytes.len();
        match self.staging_tray.push_image_pending(
            filename.clone(),
            detected_mime.to_string(),
            bytes_len,
        ) {
            Ok(client_id) => {
                let sid = self.active_target_session_id();
                self.api.stage_attachment_async_with_session(
                    client_id,
                    filename.clone(),
                    detected_mime.to_string(),
                    bytes,
                    sid,
                );
                self.on_staged_item_added(
                    ctx,
                    "curious",
                    Some(format!(
                        "已暂存图片 {filename} ({} KB)，输入指令后随本轮发送",
                        (bytes_len / 1024).max(1)
                    )),
                );
            }
            Err(err) => self.show_staging_reject(ctx, err),
        }
    }

    fn handle_dropped_path(&mut self, ctx: &egui::Context, path: &Path) {
        let extra_dirs = collect_core_sensitive_dirs(&self.prefs_dir, self.cfg.app_root.as_deref());
        match validate_dropped_path_with_sensitive_dirs(path, &extra_dirs) {
            DroppedPathVerdict::RejectedSensitive(reason) => {
                self.show_staging_reject(ctx, format!("已拦截敏感路径：{reason}"));
            }
            DroppedPathVerdict::ImageFile(img_path) => {
                let Ok(meta) = std::fs::metadata(&img_path) else {
                    self.show_staging_reject(
                        ctx,
                        format!("无法读取图片文件：{}", img_path.display()),
                    );
                    return;
                };
                if meta.len() > MAX_STAGE_IMAGE_BYTES as u64 {
                    self.show_staging_reject(
                        ctx,
                        format!(
                            "图片体积 {:.2}MB 超过 8MB 暂存上限，已拒收（严禁静默压缩）",
                            meta.len() as f64 / (1024.0 * 1024.0)
                        ),
                    );
                    return;
                }
                match std::fs::read(&img_path) {
                    Ok(bytes) => {
                        let fname = img_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image.png")
                            .to_string();
                        let mime = detect_image_mime(&bytes)
                            .unwrap_or("image/png")
                            .to_string();
                        self.stage_image_into_tray(ctx, fname, mime, bytes);
                    }
                    Err(e) => {
                        self.show_staging_reject(ctx, format!("读取图片失败：{e}"));
                    }
                }
            }
            DroppedPathVerdict::ReadableExternalFile(file_path) => {
                match self.staging_tray.push_external_file(file_path) {
                    Ok(display_name) => {
                        self.on_staged_item_added(
                            ctx,
                            "think",
                            Some(format!("已暂存只读文件 {display_name}（发送时一次性授权）")),
                        );
                    }
                    Err(err) => self.show_staging_reject(ctx, err),
                }
            }
        }
    }

    fn handle_dropped_payload(&mut self, ctx: &egui::Context, payload: DropPayload) {
        match payload {
            DropPayload::Files(files) => {
                for p in files {
                    self.handle_dropped_path(ctx, &p);
                }
            }
            DropPayload::ImageBytes {
                filename,
                mime,
                bytes,
            } => {
                self.stage_image_into_tray(ctx, filename, mime, bytes);
            }
            DropPayload::Text(text) => {
                match self
                    .staging_tray
                    .push_text_quote("拖入文本".to_string(), text)
                {
                    Ok(()) => {
                        self.on_staged_item_added(
                            ctx,
                            "happy",
                            Some("已暂存拖入文本引用（0 Token）".to_string()),
                        );
                    }
                    Err(err) => self.set_hint(err, false),
                }
            }
        }
    }

    fn handle_egui_dropped_files(&mut self, ctx: &egui::Context, files: Vec<egui::DroppedFile>) {
        for df in files {
            if let Some(path) = df.path {
                self.handle_dropped_path(ctx, &path);
            } else if let Some(bytes) = df.bytes {
                let raw = bytes.to_vec();
                let fname = if df.name.trim().is_empty() {
                    "dropped-image.png".to_string()
                } else {
                    df.name
                };
                self.stage_image_into_tray(ctx, fname, df.mime, raw);
            }
        }
    }

    fn spawn_capture_selection(&mut self, ctx: &egui::Context) {
        if self.capture_busy {
            return;
        }
        self.capture_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let self_pid = std::process::id();
        std::thread::spawn(move || {
            let outcome = capture_external_selection(self_pid);
            let _ = tx.send(BackgroundTaskResult::Selection(outcome));
            repaint.request_repaint();
        });
    }

    fn spawn_capture_screenshot(&mut self, ctx: &egui::Context) {
        if self.capture_busy {
            return;
        }
        self.capture_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let self_pid = std::process::id();
        std::thread::spawn(move || {
            let outcome = capture_window_or_screen_png(self_pid);
            let _ = tx.send(BackgroundTaskResult::Screenshot(outcome));
            repaint.request_repaint();
        });
    }

    fn spawn_save_reply_dialog(&mut self, ctx: &egui::Context, content: String) {
        if self.save_dialog_busy {
            return;
        }
        if content.trim().is_empty() {
            self.set_hint("当前暂无可保存的正文内容", false);
            return;
        }
        self.save_dialog_busy = true;
        let default_name = self
            .soft_modal_task_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|tid| format!("agentsoul-{tid}.md"))
            .unwrap_or_else(|| "agentsoul-reply.md".to_string());
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let res = save_text_with_dialog(&default_name, &content);
            let _ = tx.send(BackgroundTaskResult::SavedFile(res));
            repaint.request_repaint();
        });
    }

    /// Phase 3：受控输出写回第一步——仅探测目标外部窗口并弹出二次确认条，绝不直接发送粘贴按键。
    fn spawn_writeback_probe(&mut self, ctx: &egui::Context, raw_content: String) {
        if !self.pet_prefs.writeback_enabled {
            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
            return;
        }
        // HIGH-2：独立侧翼回退模式下同进程 InputWing 已被禁用，避免在 PetApp 中产生不可见的孤儿待确认写回
        if PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active {
            self.pending_writeback = None;
            self.set_hint("当前处于独立输入侧翼模式，请在独立侧翼中发起写回原窗", false);
            return;
        }
        if self.writeback_busy {
            return;
        }
        let clean = sanitize_writeback_text(&raw_content, MAX_WRITEBACK_TEXT_BYTES);
        if clean.trim().is_empty() {
            self.set_hint("当前暂无可写回的正文内容", false);
            return;
        }
        self.writeback_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let self_pid = std::process::id();
        std::thread::spawn(move || {
            let guard = inspect_target_window_for_writeback(self_pid);
            let _ = tx.send(BackgroundTaskResult::WriteBackProbe { guard, text: clean });
            repaint.request_repaint();
        });
    }

    /// Phase 3：用户显式点击「确认写入」后，在后台线程带 TOCTOU 复检与 RAII 剪贴板恢复执行单次安全写回（永不发 Enter）。
    fn confirm_pending_writeback(&mut self, ctx: &egui::Context) {
        let Some(req) = self.pending_writeback.take() else {
            return;
        };
        let enabled = self.pet_prefs.writeback_enabled;
        if !enabled {
            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
            return;
        }
        if self.writeback_busy {
            return;
        }
        self.writeback_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let outcome = write_back_text_to_target_window(enabled, req.target_hwnd, &req.text);
            let _ = tx.send(BackgroundTaskResult::WriteBackDone(outcome));
            repaint.request_repaint();
        });
    }

    fn drain_background_tasks(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.bg_rx.try_recv() {
            match res {
                BackgroundTaskResult::Selection(outcome) => {
                    self.capture_busy = false;
                    match outcome {
                        SelectionCaptureOutcome::BlockedPrivacy(msg) => {
                            self.show_staging_reject(ctx, msg);
                        }
                        SelectionCaptureOutcome::Text { text, source_app } => {
                            match self.staging_tray.push_text_quote(source_app.clone(), text) {
                                Ok(()) => {
                                    self.on_staged_item_added(
                                        ctx,
                                        "happy",
                                        Some(format!("已采集来自「{source_app}」的选区引用")),
                                    );
                                }
                                Err(e) => self.set_hint(e, false),
                            }
                        }
                        SelectionCaptureOutcome::Empty => {
                            self.set_hint("未检测到外部窗口选中文本", false);
                        }
                        SelectionCaptureOutcome::Failed(err) => {
                            self.set_hint(format!("取选区失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::Screenshot(outcome) => {
                    self.capture_busy = false;
                    match outcome {
                        ScreenCaptureOutcome::BlockedPrivacy(msg) => {
                            self.show_staging_reject(ctx, msg);
                        }
                        ScreenCaptureOutcome::TooLarge { bytes, limit } => {
                            self.show_staging_reject(
                                ctx,
                                format!(
                                    "截屏 PNG 体积 {:.2}MB 超过 {}MB 上限，已拒收（严禁静默压缩）",
                                    bytes as f64 / (1024.0 * 1024.0),
                                    limit / (1024 * 1024)
                                ),
                            );
                        }
                        ScreenCaptureOutcome::Png {
                            bytes,
                            filename,
                            source_app,
                            width,
                            height,
                        } => {
                            self.stage_image_into_tray(
                                ctx,
                                filename,
                                "image/png".to_string(),
                                bytes,
                            );
                            if !self.staging_tray.is_empty() {
                                self.set_hint(
                                    format!("已截取「{source_app}」({width}x{height}) 进暂存槽"),
                                    true,
                                );
                            }
                        }
                        ScreenCaptureOutcome::Failed(err) => {
                            self.set_hint(format!("截屏失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::SavedFile(res) => {
                    self.save_dialog_busy = false;
                    match res {
                        Ok(Some(path)) => {
                            self.set_hint(format!("已安全另存为：{}", path.display()), true);
                        }
                        Ok(None) => {
                            self.set_hint("已取消另存为", true);
                        }
                        Err(err) => {
                            self.set_hint(format!("另存为失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::PickedFocusBg(res) => {
                    self.focus_bg_picking = false;
                    match res {
                        Ok(Some(path)) => {
                            let path_str = path.to_string_lossy().to_string();
                            self.focus_bg_image_path = Some(path_str);
                            self.focus_bg_tex = None;
                            self.focus_bg_load_failed_path = None;
                            self.persist_pet_prefs();
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("背景图");
                            self.set_hint(format!("已更换专注模式背景：{name}"), true);
                            ctx.request_repaint();
                        }
                        Ok(None) => {}
                        Err(err) => {
                            self.set_hint(format!("选择背景图失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::WriteBackProbe { guard, text } => {
                    self.writeback_busy = false;
                    // HIGH-2：探测完成瞬间复检 opt-in 开关与独立侧翼回退态，防止关闭开关或切回退后仍弹出确认条
                    if !self.pet_prefs.writeback_enabled
                        || (PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active)
                    {
                        self.pending_writeback = None;
                        continue;
                    }
                    match guard {
                        WriteBackWindowGuard::Allowed {
                            hwnd,
                            app_label,
                            proc_name,
                            category,
                        } => {
                            let preview = truncate_chars(&text, 64);
                            let multiline_ide_warn =
                                should_warn_multiline_ide_writeback(&proc_name, &category, &text);
                            self.pending_writeback = Some(PendingWriteBackConfirm {
                                target_hwnd: hwnd,
                                app_label: app_label.clone(),
                                proc_name,
                                text,
                                preview,
                                multiline_ide_warn,
                            });
                            if !self.win_ctrl.input_open {
                                self.win_ctrl.open_input();
                            }
                            self.open_and_focus_input_wing(ctx);
                            self.set_hint(
                                format!("已就绪：确认后粘贴至「{app_label}」（不自动回车）"),
                                true,
                            );
                        }
                        WriteBackWindowGuard::BlockedPrivacy(msg)
                        | WriteBackWindowGuard::BlockedHighRisk(msg) => {
                            self.pending_writeback = None;
                            self.show_staging_reject(ctx, msg);
                        }
                        WriteBackWindowGuard::NoTargetWindow => {
                            self.pending_writeback = None;
                            self.set_hint("未检测到可写回的外部应用窗口", false);
                        }
                    }
                }
                BackgroundTaskResult::WriteBackDone(outcome) => {
                    self.writeback_busy = false;
                    match outcome {
                        WriteBackOutcome::Written { target_app, chars } => {
                            self.set_hint(
                                format!("已粘贴至「{target_app}」（{chars} 字）"),
                                true,
                            );
                        }
                        WriteBackOutcome::Disabled => {
                            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
                        }
                        WriteBackOutcome::EmptyText => {
                            self.set_hint("写回正文为空，已取消", false);
                        }
                        WriteBackOutcome::BlockedPrivacy(msg)
                        | WriteBackOutcome::BlockedHighRisk(msg) => {
                            self.show_staging_reject(ctx, msg);
                        }
                        WriteBackOutcome::TargetChanged(msg)
                        | WriteBackOutcome::Failed(msg) => {
                            self.set_hint(msg, false);
                        }
                    }
                }
            }
        }
    }

    fn submit_user_message(&mut self, text: String) -> bool {
        // 句首 `@插件指令` 主动唤起（伴聊与专注模式均启用，0-Token 直出，不误伤正文或普通消息）
        if self.staging_tray.is_empty() {
            if let Some((token, opt_args)) = parse_leading_at_mention(&text) {
                if let Some(cmd) = match_exact_bus_command(&self.bus_commands, &token).cloned() {
                    if !self.companion_prefs.bus.enabled {
                        self.set_hint("开放接口总开关已关闭，可在设置页重新开启", false);
                        return false;
                    }
                    self.invoke_at_bus_command(
                        cmd.id,
                        opt_args.unwrap_or_default(),
                        text.trim().to_string(),
                    );
                    return true;
                }
            }
        }

        let payload = match self.staging_tray.prepare_turn_payload(&text) {
            Ok(p) => p,
            Err(StagingPrepareError::StagingInFlight) => {
                self.set_hint("图片仍在暂存上传中，请稍候 1 秒后再发送", false);
                return false;
            }
            Err(StagingPrepareError::HasFailedImage(err)) => {
                self.set_hint(format!("存在暂存失败的图片（{err}），请先点 x 移除"), false);
                return false;
            }
            Err(StagingPrepareError::EmptySubmission) => {
                if !self.staging_tray.is_empty() {
                    self.set_hint("请输入想让我怎么处理的指令后再发送", false);
                }
                return false;
            }
        };

        self.tts.stop();
        self.win_ctrl.mark_message_sent();
        self.last_interaction_elapsed = self.elapsed;
        self.trigger_stage_emotion("think", 0.55, false);

        if self.streaming {
            if let Some(sid) = self.active_target_session_id() {
                self.api.abort_turn(sid, Some("pet_new_message".to_string()));
            }
            self.streaming = false;
        }

        if self.brain_mode == BrainModeKind::RouteB {
            match build_pet_turn_request_with_staging(
                BrainModeKind::RouteB,
                self.session_id.as_deref(),
                self.bound_session_id.as_deref(),
                &text,
                &self.companion_prefs,
                &self.staging_tray,
            ) {
                Ok((req, granted_paths)) => {
                    if !granted_paths.is_empty() {
                        self.api
                            .grant_read_paths(req.session_id.clone(), granted_paths);
                    }
                    let clean_u = text.trim();
                    if !clean_u.is_empty() {
                        self.focus_messages.push((true, clean_u.to_string()));
                        if self.focus_messages.len() > 60 {
                            let drop_n = self.focus_messages.len() - 60;
                            self.focus_messages.drain(..drop_n);
                        }
                    }
                    self.staging_tray.clear();
                    self.win_ctrl.staging_pinned = false;
                    self.launch_turn_request(req);
                    return true;
                }
                Err(e) => {
                    self.set_hint(e, false);
                    return false;
                }
            }
        }

        self.last_user_input_for_replace = Some((payload.composed_text.clone(), None, None));

        if let Some(sid) = self.session_id.clone() {
            if !payload.granted_read_paths.is_empty() {
                self.api
                    .grant_read_paths(sid.clone(), payload.granted_read_paths.clone());
            }
            self.staging_tray.clear();
            self.win_ctrl.staging_pinned = false;
            self.launch_companion_turn_with_staging(
                sid,
                payload.composed_text,
                payload.attachments,
                payload.granted_read_paths,
            );
        } else {
            self.staging_tray.clear();
            self.win_ctrl.staging_pinned = false;
            self.pending_message = Some(PendingPetSubmission {
                text: payload.composed_text,
                attachments: payload.attachments,
                granted_read_paths: payload.granted_read_paths,
            });
            if !self.creating_session {
                self.creating_session = true;
                self.api.create_session(Some("桌宠陪伴".to_string()));
            }
            self.bubble = Some(PetBubbleState {
                bubbles: vec!["正在准备陪伴频道...".to_string()],
                truncated: false,
                badge: None,
                show_open_main: false,
                updated_at: self.elapsed,
                expire_at: self.elapsed + 12.0,
            });
        }
        true
    }

    fn launch_companion_turn_with_staging(
        &mut self,
        sid: String,
        text: String,
        attachments: Vec<AttachmentRefDto>,
        granted_read_paths: Vec<String>,
    ) {
        if let Ok(req) = build_pet_turn_request(
            BrainModeKind::RouteA,
            Some(&sid),
            self.bound_session_id.as_deref(),
            text,
            &self.companion_prefs,
        ) {
            self.launch_turn_request(req.with_attachments_and_grants(attachments, granted_read_paths));
        }
    }

    fn launch_turn_request(&mut self, req: TurnRequest) {
        self.active_stream_target = ActiveStreamTarget::Foreground;
        self.streaming = true;
        self.stream_raw_buf.clear();
        self.streaming_text_energy = 0.0;
        self.pending_delegated_badge = None;
        self.bubble = Some(PetBubbleState {
            bubbles: vec!["...".to_string()],
            truncated: false,
            badge: None,
            show_open_main: false,
            updated_at: self.elapsed,
            expire_at: self.elapsed + 30.0,
        });
        self.api.start_turn_stream_with_request(req);
    }

    fn refresh_bubble_from_raw(&mut self, duration_sec: f32) {
        let (bubbles, truncated) = split_pet_bubbles(&self.stream_raw_buf, 3, 110);
        if bubbles.is_empty() {
            return;
        }
        self.bubble = Some(PetBubbleState {
            bubbles,
            truncated,
            badge: self.pending_delegated_badge.clone(),
            show_open_main: false,
            updated_at: self.elapsed,
            expire_at: self.elapsed + duration_sec,
        });
    }

    fn apply_watch_snapshot(&mut self, snap: CompanionWatchSnapshotDto) {
        let focus_sig = snap
            .focus
            .as_ref()
            .map(|f| format!("{}:{}", f.session_id, f.phase))
            .unwrap_or_default();
        let focus_action = snap.focus.as_ref().map(|f| f.action.clone());
        let focus_is_p0 = snap
            .focus
            .as_ref()
            .map(|f| {
                matches!(
                    f.phase.as_str(),
                    "waiting_user" | "waiting_user_block" | "stopped_alert"
                )
            })
            .unwrap_or(false);
        // 计算本地兜底过期时刻（与后端定时器双保险，防止网络抖动或旧快照导致胶囊常驻不退）
        self.watch_focus_expire_at = snap.focus.as_ref().and_then(|f| {
            if f.expires_at > snap.ts {
                let rem_ms = (f.expires_at - snap.ts).min(60_000);
                Some(Instant::now() + Duration::from_millis(rem_ms))
            } else if !f.active && matches!(f.phase.as_str(), "stopped_alert" | "done_recent") {
                Some(Instant::now() + Duration::from_secs(20))
            } else {
                None
            }
        });
        let enabled = snap.enabled;
        self.watch_snapshot = Some(snap);

        if !enabled {
            self.last_watch_focus_sig.clear();
            return;
        }
        // 不干扰用户正在与桌宠直接对话或语音交互
        if self.streaming || self.win_ctrl.voice_active {
            return;
        }
        if focus_sig == self.last_watch_focus_sig {
            return;
        }
        let had_focus = !self.last_watch_focus_sig.is_empty();
        self.last_watch_focus_sig = focus_sig;

        if let Some(act_key) = focus_action {
            let allow_override = focus_is_p0 || self.bubble.is_none();
            if allow_override && !act_key.is_empty() {
                self.trigger_stage_emotion(&act_key, 0.62, false);
            }
        } else if had_focus
            && self.bubble.is_none()
            && !matches!(
                self.live2d_state.action,
                Live2DAction::Idle | Live2DAction::Sleepy
            )
        {
            self.trigger_stage_emotion("neutral", 0.35, false);
        }
    }

    fn present_watch_reminder(&mut self, rem: CompanionWatchReminderDto) {
        if !rem.id.is_empty() && rem.id == self.last_watch_reminder_id {
            return;
        }
        let is_p0 = rem.priority == "P0";
        let is_bus = rem.via == "bus_direct" || rem.via == "bus_llm";
        let is_active_user_bus =
            rem.source == "pet-input" || (is_bus && rem.priority == "P1");
        let user_busy_typing = self.win_ctrl.input_open && !self.input_text.trim().is_empty();
        // 用户正在语音录音或打字时，非 P0 后台提醒先入暂存队列不抢话头；用户主动 `@` 指令结果立即可见不延后
        if (self.ptt.is_recording() || self.ptt.transcribing || user_busy_typing)
            && !is_p0
            && !is_active_user_bus
        {
            self.deferred_watch_reminder = Some(rem);
            return;
        }

        if !rem.id.is_empty() {
            self.last_watch_reminder_id = rem.id.clone();
        }
        let text = rem.text.trim();
        if text.is_empty() {
            return;
        }

        let act_key = if rem.action.trim().is_empty() {
            "alert"
        } else {
            rem.action.as_str()
        };
        self.trigger_stage_emotion(act_key, 0.78, rem.shy);
        if is_bus {
            // 开放总线主动推送 / `@` 插件结果附加生动动作冲量、星尘/气泡粒子与短暂口型动画，连抽也有清晰反馈
            trigger_pet_companion_action(
                &mut self.live2d_state,
                act_key,
                rem.shy,
                self.last_draw_rect.center(),
            );
            self.live2d_state.talk_until = self
                .live2d_state
                .talk_until
                .max(self.live2d_state.elapsed + 1.8);
        }
        self.last_interaction_elapsed = self.elapsed;

        let is_p3_desktop = rem.priority == "P3" && rem.via != "bus_direct" && rem.via != "bus_llm";
        let tp = active_palette();
        let (badge_col, duration_sec) = match rem.priority.as_str() {
            "P0" => (palette::AMBER, 16.0_f32),
            "P1" => (palette::NEON_CYAN, 12.0_f32),
            "P3" => (tp.accent_primary, 9.5_f32),
            _ => (tp.accent_primary, 9.0_f32),
        };
        let extra = rem
            .sessions
            .len()
            .saturating_sub(1)
            .max(rem.concurrent_active.saturating_sub(1) as usize);
        let focus_name = if !rem.badge.trim().is_empty() {
            rem.badge.trim().to_string()
        } else if !rem.focus_title.trim().is_empty() {
            rem.focus_title.clone()
        } else if !rem.source.trim().is_empty() {
            rem.source.trim().to_string()
        } else if is_p3_desktop {
            "电脑陪伴".to_string()
        } else if is_bus {
            "外部联动".to_string()
        } else {
            "后台会话".to_string()
        };
        let badge = if is_bus {
            Some((format!("外部联动 · {focus_name}"), badge_col))
        } else if is_p3_desktop {
            Some((format!("桌面陪伴 · {focus_name}"), badge_col))
        } else if extra > 0 {
            Some((format!("会话提醒 · {focus_name} (+{extra} 并发)"), badge_col))
        } else {
            Some((format!("会话提醒 · {focus_name}"), badge_col))
        };

        let show_open_main = rem.show_open_main.unwrap_or(!is_p3_desktop && !is_bus);
        let should_speak = rem.speak.unwrap_or(true);
        let (bubbles, truncated) = split_pet_bubbles(text, 3, 120);
        if !bubbles.is_empty() {
            self.pending_delegated_badge = None;
            self.bubble = Some(PetBubbleState {
                bubbles,
                truncated,
                badge,
                show_open_main,
                updated_at: self.elapsed,
                expire_at: self.elapsed + duration_sec,
            });
            if should_speak {
                self.speak_text_if_ready(text);
            }
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Some(ev) = self.api.try_recv() {
            match ev {
                ApiEvent::AvatarAsset { key, bytes } => {
                    self.live2d_bank.ingest_http_texture(ctx, key, &bytes);
                }
                ApiEvent::Health { result, .. } => {
                    self.online = result.map(|h| h.ok).unwrap_or(false);
                }
                _ => {}
            }
        }

        while let Some(ev) = self.api.try_recv_ext() {
            match ev {
                ApiExtEvent::Sessions(Ok(list)) => {
                    self.available_sessions = list.sessions.clone();
                    // 校验持久化 session_id 是否仍有效；无效则清空等待按需新建
                    if let Some(cur_sid) = self.session_id.as_deref() {
                        let exists = list.sessions.iter().any(|s| s.id == cur_sid);
                        if !exists {
                            self.session_id = None;
                            self.persist_pet_prefs();
                        }
                    }
                    // 校验路线 B 附身会话是否仍有效；若尚未选择则自动预填第一个非桌宠会话
                    if let Some(bound) = self.bound_session_id.as_deref() {
                        if !list.sessions.iter().any(|s| s.id == bound) {
                            self.bound_session_id = None;
                        }
                    }
                    if self.bound_session_id.is_none() && self.brain_mode == BrainModeKind::RouteB {
                        self.bound_session_id = list
                            .sessions
                            .iter()
                            .find(|s| Some(s.id.as_str()) != self.session_id.as_deref())
                            .or_else(|| list.sessions.first())
                            .map(|s| s.id.clone());
                    }
                    if self.brain_mode == BrainModeKind::RouteB {
                        if let Some(ref bsid) = self.bound_session_id {
                            if self.focus_loaded_sid.as_deref() != Some(bsid.as_str()) {
                                self.api.fetch_session_frames(bsid.clone(), 40);
                            }
                        }
                    }
                }
                ApiExtEvent::SessionFrames {
                    session_id,
                    result: Ok(resp),
                } => {
                    if self.soft_modal_worker_sid.as_deref() == Some(session_id.as_str()) {
                        if let Some(latest) = extract_latest_assistant_reply(&resp.frames) {
                            self.soft_modal_reply_text = latest;
                        }
                    }
                    if self.bound_session_id.as_deref() == Some(session_id.as_str()) {
                        self.focus_messages = extract_focus_conversation_messages(&resp.frames);
                        self.focus_loaded_sid = Some(session_id);
                    }
                }
                ApiExtEvent::SessionCreated(res) => {
                    self.creating_session = false;
                    match res {
                        Ok(resp) => {
                            if let Some(sess) = resp.session {
                                let sid = sess.id;
                                self.session_id = Some(sid.clone());
                                self.api
                                    .set_companion_watch_ignore_session(Some(sid.clone()));
                                self.persist_pet_prefs();
                                if let Some(sub) = self.pending_message.take() {
                                    if !sub.granted_read_paths.is_empty() {
                                        self.api.grant_read_paths(
                                            sid.clone(),
                                            sub.granted_read_paths.clone(),
                                        );
                                    }
                                    self.launch_companion_turn_with_staging(
                                        sid,
                                        sub.text,
                                        sub.attachments,
                                        sub.granted_read_paths,
                                    );
                                }
                            } else {
                                self.pending_message = None;
                                self.set_hint("创建陪伴会话失败", false);
                            }
                        }
                        Err(e) => {
                            self.pending_message = None;
                            self.set_hint(format!("创建会话失败: {e}"), false);
                        }
                    }
                }
                ApiExtEvent::Avatars(Ok(resp)) => {
                    self.live2d_state.apply_avatars_list(&resp);
                    let active_av = resp
                        .avatars
                        .iter()
                        .find(|a| a.id == resp.active_id)
                        .or_else(|| resp.avatars.first());
                    let catalog = active_av
                        .map(AvatarRigHitCatalog::from_avatar_item)
                        .filter(|c| {
                            c.has_custom_areas()
                                || c.enter_focus_cue.is_some()
                                || c.leave_focus_cue.is_some()
                        });
                    self.alpha_hit_tester.set_catalog(catalog);
                }
                ApiExtEvent::CompanionState(Ok(st)) => {
                    if st.ok {
                        self.companion_prefs = st.prefs;
                        self.companion_prefs.tool_policy = hydrate_companion_tool_policy(
                            &self.companion_prefs.tool_policy,
                            self.companion_prefs.tool_policy_explicit,
                        );
                        self.asr_caps = st.asr_capabilities;
                        if let Some(ws) = st.watch_snapshot {
                            self.apply_watch_snapshot(ws);
                        }
                        if let Some(del) = st.delegation {
                            self.apply_delegation_status(del);
                        }
                        if let Some(bus_st) = st.bus {
                            self.bus_commands = bus_st.commands;
                            self.bus_commands_last_fetch = Instant::now();
                        }
                    }
                }
                ApiExtEvent::CompanionBusCommands(Ok(resp)) => {
                    if resp.ok {
                        self.bus_commands = resp.commands;
                        self.bus_commands_last_fetch = Instant::now();
                    }
                }
                ApiExtEvent::CompanionBusInvoked(res) => match res {
                    Ok(resp) if resp.ok => {
                        if !resp.badge.trim().is_empty() {
                            self.set_hint(format!("已触发 @{}", resp.badge.trim()), true);
                        }
                        // 若 SSE 尚未推到且返回了正文，兜底立刻弹出气泡不让用户干等
                        let rem_id = resp.reminder_id.clone().unwrap_or_default();
                        if !resp.text.trim().is_empty()
                            && (rem_id.is_empty() || rem_id != self.last_watch_reminder_id)
                        {
                            self.present_watch_reminder(CompanionWatchReminderDto {
                                id: rem_id,
                                priority: "P1".to_string(),
                                action: if resp.action.trim().is_empty() {
                                    "happy".to_string()
                                } else {
                                    resp.action.clone()
                                },
                                shy: resp.shy,
                                text: resp.text.clone(),
                                via: "bus_direct".to_string(),
                                source: "pet-input".to_string(),
                                badge: resp.badge.clone(),
                                speak: Some(true),
                                show_open_main: Some(false),
                                ..Default::default()
                            });
                        }
                    }
                    Ok(resp) => {
                        self.set_hint(
                            resp.error
                                .unwrap_or_else(|| "插件指令执行失败".to_string()),
                            false,
                        );
                    }
                    Err(e) => self.set_hint(format!("插件指令调用失败: {e}"), false),
                },
                ApiExtEvent::CompanionDelegationStatus(Ok(st)) => {
                    if st.ok {
                        self.apply_delegation_status(st);
                    }
                }
                ApiExtEvent::CompanionBrainModeSet(res) => match res {
                    Ok(resp) if resp.ok => {
                        if let Some(del) = resp.extract_delegation_status() {
                            self.apply_delegation_status(del);
                        }
                    }
                    Ok(resp) => {
                        if let Some(err) = resp.error {
                            self.set_hint(format!("双脑模式同步失败：{err}"), false);
                        }
                    }
                    Err(e) => self.set_hint(format!("双脑模式同步失败：{e}"), false),
                },
                ApiExtEvent::CompanionDelegationAborted(res) => match res {
                    Ok(resp) if resp.ok => {
                        self.set_hint("已中止当前后台任务", true);
                        if let Some(del) = resp.extract_delegation_status() {
                            self.apply_delegation_status(del);
                        } else {
                            self.api.fetch_delegation_status();
                        }
                    }
                    Ok(resp) => self.set_hint(
                        resp.error.unwrap_or_else(|| "中止后台任务失败".to_string()),
                        false,
                    ),
                    Err(e) => self.set_hint(format!("中止后台任务失败：{e}"), false),
                },
                ApiExtEvent::CompanionDelegationReplaced(res) => match res {
                    Ok(resp) if resp.ok => {
                        self.queue_full_replace_ready = false;
                        self.set_hint("已替换排队中的后台任务", true);
                        if let Some(del) = resp.extract_delegation_status() {
                            self.apply_delegation_status(del);
                        } else {
                            self.api.fetch_delegation_status();
                        }
                    }
                    Ok(resp) => self.set_hint(
                        resp.error.unwrap_or_else(|| "替换排队任务失败".to_string()),
                        false,
                    ),
                    Err(e) => self.set_hint(format!("替换排队任务失败：{e}"), false),
                },
                ApiExtEvent::CompanionDelegationModalClosed(res) => match res {
                    Ok(resp) if resp.ok => {
                        // Phase 1 审计备忘：关闭柔接管成功时清空 soft_modal_task_id 防旧任务 ID 串台
                        self.soft_modal_task_id = None;
                        if let Some(del) = resp.delegation {
                            self.apply_delegation_status(del);
                        } else {
                            self.api.fetch_delegation_status();
                        }
                        if resp.compacted {
                            self.set_hint("柔接管已关闭回灌，后台上下文已自动折叠", true);
                        } else if resp.compact_suggested {
                            self.set_hint("柔接管已关闭回灌，建议适时压缩会话上下文", true);
                        }
                    }
                    Ok(resp) => {
                        if let Some(err) = resp.error {
                            self.set_hint(format!("柔接管回灌提示：{err}"), false);
                        }
                    }
                    Err(e) => self.set_hint(format!("关闭柔接管回灌失败：{e}"), false),
                },
                ApiExtEvent::AttachmentStaged { client_id, result } => {
                    match &result {
                        Ok(att) => {
                            self.staging_tray.apply_image_staged(&client_id, Ok(att.clone()));
                        }
                        Err(err) => {
                            self.staging_tray
                                .apply_image_staged(&client_id, Err(err.clone()));
                            self.set_hint(format!("图片暂存失败：{err}"), false);
                        }
                    }
                }
                ApiExtEvent::ReadPathsGranted { result } => {
                    if let Some(warn) = format_read_paths_grant_warning(&result) {
                        self.set_hint(warn, false);
                    }
                }
                ApiExtEvent::CompanionPersona(Ok(resp)) => {
                    if resp.ok {
                        self.persona_draft = resp.text;
                        if !resp.mode.trim().is_empty() {
                            self.companion_prefs.persona_mode = resp.mode;
                        }
                        self.persona_loaded = true;
                    }
                }
                ApiExtEvent::CompanionPersonaSaved(res) => {
                    self.persona_saving = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            self.persona_draft = resp.text;
                            if !resp.mode.trim().is_empty() {
                                self.companion_prefs.persona_mode = resp.mode;
                            }
                            self.set_hint("桌宠独立人格已保存", true);
                        }
                        Ok(resp) => {
                            self.set_hint(
                                resp.error.unwrap_or_else(|| "保存桌宠人格失败".to_string()),
                                false,
                            );
                        }
                        Err(e) => self.set_hint(format!("保存人格失败: {e}"), false),
                    }
                }
                ApiExtEvent::CompanionConfigSaved(res) => match res {
                    Ok(resp) if resp.ok => {
                        self.companion_prefs = resp.prefs;
                        self.companion_prefs.tool_policy = hydrate_companion_tool_policy(
                            &self.companion_prefs.tool_policy,
                            self.companion_prefs.tool_policy_explicit,
                        );
                        self.asr_caps = resp.asr_capabilities;
                        self.asr_key_draft.clear();
                        self.set_hint("陪伴与语音参数已保存", true);
                    }
                    Ok(resp) => {
                        self.set_hint(
                            resp.error.unwrap_or_else(|| "保存参数失败".to_string()),
                            false,
                        );
                    }
                    Err(e) => self.set_hint(format!("保存参数失败: {e}"), false),
                },
                ApiExtEvent::CompanionAsrResult(res) => {
                    self.ptt.transcribing = false;
                    match res {
                        Ok(resp) if resp.ok => {
                            let spoken = resp.text.trim().to_string();
                            if resp.empty || spoken.is_empty() {
                                self.set_voice_notice("没听清刚才那句，再试一次吧", false, 3);
                                self.live2d_state.set_action(Live2DAction::Idle);
                            } else if self.ptt.auto_send {
                                let preview: String = spoken.chars().take(26).collect();
                                self.set_voice_notice(format!("你说：{preview}"), true, 3);
                                let _ = self.submit_user_message(spoken);
                            } else {
                                self.input_text = spoken;
                                self.win_ctrl.open_input();
                                self.open_and_focus_input_wing(ctx);
                                self.last_sent_passthrough = None;
                                self.set_voice_notice("已填入输入框，按回车发送", true, 3);
                            }
                        }
                        Ok(resp) => {
                            let err = resp
                                .error
                                .unwrap_or_else(|| "语音识别返回失败".to_string());
                            self.set_voice_notice(format!("识别失败：{err}"), false, 4);
                            self.live2d_state.set_action(Live2DAction::Alert);
                        }
                        Err(e) => {
                            let clipped: String = e.chars().take(52).collect();
                            self.set_voice_notice(format!("识别失败：{clipped}"), false, 4);
                            self.live2d_state.set_action(Live2DAction::Alert);
                        }
                    }
                }
                ApiExtEvent::PetNotifyStatus(cap) => {
                    self.tts.capability = cap;
                }
                ApiExtEvent::PetTtsAudioReady { seq, result } => {
                    if seq != self.tts.current_seq() {
                        continue;
                    }
                    self.tts.synthesizing = false;
                    match result {
                        Ok((cache_key, wav_bytes)) => {
                            if let Err(e) = self.tts.cache_and_play(cache_key, wav_bytes) {
                                self.set_hint(e, false);
                            }
                        }
                        Err(e) => {
                            if e.contains("未提供") {
                                self.tts.capability =
                                    crate::pet_tts::PetTtsCapability::Unsupported(e);
                            } else if self.win_ctrl.settings_open {
                                self.set_hint(format!("语音播报跳过：{e}"), false);
                            }
                        }
                    }
                }
                ApiExtEvent::CompanionWatchSnapshot(snap) => {
                    self.apply_watch_snapshot(snap);
                }
                ApiExtEvent::CompanionWatchReminder(rem) => {
                    self.present_watch_reminder(rem);
                }
                ApiExtEvent::CompanionWatchTestResult(res) => {
                    self.watch_testing = false;
                    match res {
                        Ok(Some(rem)) => {
                            let via_zh = if rem.via == "llm" { "LLM 决策" } else { "规则兜底" };
                            self.set_hint(format!("试测提醒已发出（{via_zh}）"), true);
                            self.present_watch_reminder(rem);
                        }
                        Ok(None) => {
                            self.set_hint("LLM 决定本次保持静默（未打扰）", true);
                        }
                        Err(e) => {
                            self.set_hint(format!("试测提醒失败：{e}"), false);
                        }
                    }
                }
                ApiExtEvent::CompanionDesktopReportAck(res) => {
                    if let Ok(ack) = res {
                        let stab_zh = match ack.stability.as_str() {
                            "stable" => "状态稳定",
                            "switching" => "频繁切窗·暂停",
                            "warming" => "刚切入·观察中",
                            _ => "待机中",
                        };
                        let role_zh = if ack.host_idle {
                            if ack.remaining_sec > 0 {
                                format!("宿主静默 · 约 {} 分后随缘搭话", (ack.remaining_sec + 59) / 60)
                            } else {
                                "宿主静默 · 待唤醒".to_string()
                            }
                        } else {
                            "宿主优先让位中".to_string()
                        };
                        self.desktop_status_line = format!(
                            "当前感知：{}（{}）｜{}",
                            ack.scene_label, stab_zh, role_zh
                        );
                    }
                }
                ApiExtEvent::CompanionDesktopTestResult(res) => {
                    self.desktop_testing = false;
                    match res {
                        Ok(Some(rem)) => {
                            self.set_hint("休闲搭话试测已发出", true);
                            self.present_watch_reminder(rem);
                        }
                        Ok(None) => {
                            self.set_hint("模型选择保持安静（未打扰）", true);
                        }
                        Err(e) => {
                            self.set_hint(format!("试测休闲搭话失败：{e}"), false);
                        }
                    }
                }
                ApiExtEvent::TurnStream(sev) => self.handle_turn_stream(sev),
                _ => {}
            }
        }
    }

    fn handle_turn_stream(&mut self, ev: TurnStreamEvent) {
        if let ActiveStreamTarget::WorkerFollowup(worker_sid) = self.active_stream_target.clone() {
            match ev {
                TurnStreamEvent::Delta { delta_type, delta } => {
                    if delta_type == "text" && !delta.is_empty() {
                        self.worker_stream_buf.push_str(&delta);
                        self.soft_modal_reply_text = self.worker_stream_buf.clone();
                        let boost =
                            (0.40 + (delta.chars().count() as f32 * 0.06)).clamp(0.40, 0.90);
                        self.streaming_text_energy = self.streaming_text_energy.max(boost);
                    }
                }
                TurnStreamEvent::Text { text } => {
                    if !text.trim().is_empty() {
                        self.worker_stream_buf = text.clone();
                        self.soft_modal_reply_text = text;
                    }
                }
                TurnStreamEvent::Error { message } => {
                    self.worker_streaming = false;
                    self.active_stream_target = ActiveStreamTarget::Foreground;
                    self.trigger_stage_emotion("shock", 0.65, false);
                    self.set_hint(format!("后台追问失败：{message}"), false);
                }
                TurnStreamEvent::End { .. } | TurnStreamEvent::Aborted { .. } => {
                    self.worker_streaming = false;
                    self.active_stream_target = ActiveStreamTarget::Foreground;
                    self.api.fetch_session_frames(worker_sid, 16);
                    self.api.fetch_delegation_status();
                }
                _ => {}
            }
            return;
        }

        match ev {
            TurnStreamEvent::CompanionAction { action, shy, .. } => {
                self.trigger_stage_emotion(&action, 0.72, shy);
            }
            TurnStreamEvent::DelegatedTaskOpened {
                task_id,
                worker_sid,
                emotion,
                reply_to_user,
                queue_status,
                ..
            } => {
                self.trigger_stage_emotion(&emotion, 0.78, emotion.eq_ignore_ascii_case("shy"));
                if !task_id.trim().is_empty() {
                    self.soft_modal_task_id = Some(task_id);
                }
                if !worker_sid.trim().is_empty() {
                    self.soft_modal_worker_sid = Some(worker_sid);
                }
                let q_low = queue_status.trim().to_ascii_lowercase();
                if matches!(q_low.as_str(), "rejected_full" | "queue_full" | "full") {
                    self.queue_full_replace_ready = true;
                    if let Some((raw, _, _)) = self.last_user_input_for_replace.take() {
                        self.last_user_input_for_replace = Some((
                            raw,
                            Some(emotion.clone()),
                            if reply_to_user.trim().is_empty() {
                                None
                            } else {
                                Some(reply_to_user.clone())
                            },
                        ));
                    }
                }
                let badge_label = match q_low.as_str() {
                    "queued" => ("后台排队中".to_string(), palette::AMBER),
                    "rejected_full" | "queue_full" | "full" => {
                        ("排队已满 · 可替换排队".to_string(), palette::SOFT_RED)
                    }
                    _ => ("后台任务进行中".to_string(), palette::NEON_CYAN),
                };
                self.pending_delegated_badge = Some(badge_label);
                self.delegation_banner_hidden = false;
                if !reply_to_user.trim().is_empty() {
                    self.stream_raw_buf = reply_to_user.clone();
                    self.refresh_bubble_from_raw(12.0);
                }
                self.api.fetch_delegation_status();
            }
            TurnStreamEvent::Delta { delta_type, delta } => {
                if delta_type == "text" && !delta.is_empty() {
                    self.stream_raw_buf.push_str(&delta);
                    let boost = (0.42 + (delta.chars().count() as f32 * 0.08)).clamp(0.42, 0.96);
                    self.streaming_text_energy = self.streaming_text_energy.max(boost);
                    self.refresh_bubble_from_raw(14.0);
                }
            }
            TurnStreamEvent::Text { text } => {
                if !text.trim().is_empty() {
                    self.stream_raw_buf = text;
                    self.refresh_bubble_from_raw(12.0);
                }
            }
            TurnStreamEvent::HmmPush { ptr, snippet, .. } => {
                let title = if snippet.trim().is_empty() {
                    ptr.clone()
                } else {
                    snippet.chars().take(24).collect()
                };
                self.live2d_state
                    .trigger_proactive_memory(title, snippet, Some(ptr));
                self.last_action_at = self.elapsed;
            }
            TurnStreamEvent::Error { message } => {
                self.streaming = false;
                self.streaming_text_energy = 0.0;
                self.pending_delegated_badge = None;
                self.trigger_stage_emotion("shock", 0.72, false);
                let clipped: String = message.chars().take(68).collect();
                self.bubble = Some(PetBubbleState {
                    bubbles: vec![format!("连接出了一点小状况：{clipped}")],
                    truncated: false,
                    badge: None,
                    show_open_main: false,
                    updated_at: self.elapsed,
                    expire_at: self.elapsed + 8.0,
                });
            }
            TurnStreamEvent::End { .. } => {
                self.streaming = false;
                self.last_interaction_elapsed = self.elapsed;
                if !self.stream_raw_buf.trim().is_empty() {
                    self.refresh_bubble_from_raw(10.0);
                    if self.brain_mode == BrainModeKind::RouteB {
                        let clean_reply =
                            strip_leading_action_tag(&self.stream_raw_buf).trim().to_string();
                        if !clean_reply.is_empty() {
                            self.focus_messages.push((false, clean_reply));
                            if self.focus_messages.len() > 60 {
                                let drop_n = self.focus_messages.len() - 60;
                                self.focus_messages.drain(..drop_n);
                            }
                        }
                        if let Some(ref bsid) = self.bound_session_id {
                            self.api.fetch_session_frames(bsid.clone(), 40);
                        }
                    }
                    let spoken = self.stream_raw_buf.clone();
                    self.speak_text_if_ready(&spoken);
                }
            }
            TurnStreamEvent::Aborted { .. } => {
                self.streaming = false;
                self.last_interaction_elapsed = self.elapsed;
                if !self.stream_raw_buf.trim().is_empty() {
                    self.refresh_bubble_from_raw(10.0);
                }
            }
            _ => {}
        }
    }

    fn has_active_voice_banner(&self) -> bool {
        if self.ptt.is_recording() || self.ptt.transcribing {
            return true;
        }
        self.voice_notice
            .as_ref()
            .map(|(_, _, until)| Instant::now() <= *until)
            .unwrap_or(false)
    }

    fn handle_ptt_event(&mut self, ev: PttEvent) {
        match ev {
            PttEvent::Started => {
                self.tts.stop();
                self.voice_notice = None;
                self.live2d_state.set_action(Live2DAction::Focus);
                self.live2d_state.head_roll.impulse(0.42);
                self.last_action_at = self.elapsed;
                self.last_interaction_elapsed = self.elapsed;
            }
            PttEvent::Cancelled => {
                self.set_voice_notice("已取消本次语音", false, 2);
                self.live2d_state.set_action(Live2DAction::Idle);
                self.last_action_at = self.elapsed;
            }
            PttEvent::AudioReady { wav_bytes, .. } => {
                self.ptt.transcribing = true;
                self.live2d_state.set_action(Live2DAction::Think);
                self.last_action_at = self.elapsed;
                self.last_interaction_elapsed = self.elapsed;
                self.api.transcribe_companion_audio(wav_bytes);
            }
            PttEvent::Ignored { reason } => {
                self.set_voice_notice(reason, false, 2);
                self.live2d_state.set_action(Live2DAction::Idle);
                self.last_action_at = self.elapsed;
            }
            PttEvent::Error(msg) => {
                self.set_voice_notice(msg, false, 4);
                self.live2d_state.set_action(Live2DAction::Alert);
                self.last_action_at = self.elapsed;
            }
        }
    }

    fn render_bubbles_overlay(
        &mut self,
        ui: &mut Ui,
        open_main_out: &mut bool,
        copy_reply_out: &mut bool,
        save_reply_out: &mut bool,
        writeback_reply_out: &mut bool,
    ) -> Option<Rect> {
        let tp = active_palette();
        let glass = PetGlassTokens::for_theme(active_theme(), false);
        let (br, bg, bb) = glass.base_rgb;

        // 1. 优先绘制按键说话实时声波条 / 转写中 / 语音轻提示（纯展示，100% 鼠标穿透）
        if self.ptt.is_recording() {
            let level = self.ptt.live_level();
            let secs = self.ptt.recording_seconds();
            let cancel_lbl = self.hotkeys.cancel.label_zh();
            let hint_tail = match self.ptt.trigger_mode {
                VoiceTriggerMode::PushToTalkHold if !self.hotkeys.cancel.is_empty() => {
                    format!("松开结束 · {cancel_lbl} 取消")
                }
                VoiceTriggerMode::PushToTalkHold => "松开结束".to_string(),
                _ if !self.hotkeys.cancel.is_empty() => format!("再按结束 · {cancel_lbl} 取消"),
                _ => "再按结束".to_string(),
            };
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(6.0);
                Frame::NONE
                    .fill(glass_rgba(br, bg, bb, 204))
                    .stroke(Stroke::new(1.0_f32, glass_tint(palette::NEON_CYAN, 92)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(13, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let pulse = 0.55 + 0.45 * (self.elapsed * 7.5).sin().abs();
                            let (dot_r, _) =
                                ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                            ui.painter().circle_filled(
                                dot_r.center(),
                                4.0,
                                glass_tint(palette::SOFT_RED, (255.0 * pulse) as u8),
                            );
                            ui.label(
                                RichText::new(format!("正在倾听 {secs:.1}s"))
                                    .size(11.6)
                                    .strong()
                                    .color(glass.text_hi),
                            );
                            // 8 根实时声波能量柱
                            let (bars_r, _) =
                                ui.allocate_exact_size(vec2(58.0, 16.0), Sense::hover());
                            for i in 0..8 {
                                let phase = (self.elapsed * 9.0 + i as f32 * 0.72).sin().abs();
                                let amp = (0.18 + level * (0.45 + 0.55 * phase)).clamp(0.15, 1.0);
                                let bh = (bars_r.height() * amp).max(3.0);
                                let bx = bars_r.left() + i as f32 * 7.2;
                                let bar = Rect::from_min_size(
                                    pos2(bx, bars_r.center().y - bh * 0.5),
                                    vec2(4.2, bh),
                                );
                                ui.painter().rect_filled(
                                    bar,
                                    CornerRadius::same(2),
                                    palette::NEON_CYAN,
                                );
                            }
                        });
                        ui.label(
                            RichText::new(hint_tail)
                                .size(10.0)
                                .color(glass.text_dim),
                        );
                    });
            });
            return None;
        } else if self.ptt.transcribing {
            ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                ui.add_space(6.0);
                Frame::NONE
                    .fill(glass_rgba(br, bg, bb, 200))
                    .stroke(Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 86)))
                    .corner_radius(CornerRadius::same(13))
                    .inner_margin(Margin::symmetric(13, 7))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("正在转写语音...")
                                .size(11.6)
                                .color(glass.text_hi),
                        );
                    });
            });
            return None;
        } else if let Some((msg, ok, until)) = self.voice_notice.clone() {
            if Instant::now() <= until {
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.add_space(6.0);
                    Frame::NONE
                        .fill(glass_rgba(br, bg, bb, 198))
                        .stroke(Stroke::new(
                            1.0_f32,
                            glass_tint(
                                if ok { palette::NEON_CYAN } else { palette::AMBER },
                                88,
                            ),
                        ))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_max_width((ui.available_width() - 24.0).clamp(180.0, 352.0));
                            ui.label(
                                RichText::new(msg)
                                    .size(11.2)
                                    .color(if ok { glass.text_hi } else { palette::AMBER }),
                            );
                        });
                });
                if self.bubble.is_none() {
                    return None;
                }
            } else {
                self.voice_notice = None;
            }
        }

        let Some(bub) = self.bubble.clone() else {
            // 无语音条与聊天气泡时，若有活跃后台 Soul 会话则以精确居中单行胶囊浮在头顶正上方（纯展示，100% 穿透）
            if let Some(snap) = self.watch_snapshot.as_ref() {
                if snap.enabled {
                    if let Some(focus) = snap.focus.as_ref().filter(|f| !f.phase.starts_with("desktop_")) {
                        let dot_col = match focus.phase.as_str() {
                            "waiting_user" | "waiting_user_block" | "stopped_alert" => {
                                palette::AMBER
                            }
                            "step_warning" | "tool_error_streak" => palette::SOFT_RED,
                            "done_recent" => Color32::from_rgb(0x4A, 0xDE, 0x80),
                            "high_freq_tools" => palette::NEON_CYAN,
                            _ => tp.accent_primary,
                        };
                        let name = if focus.title.trim().is_empty() {
                            "后台会话"
                        } else {
                            focus.title.as_str()
                        };
                        let label = if focus.phase_label.trim().is_empty() {
                            "运行中"
                        } else {
                            focus.phase_label.as_str()
                        };
                        let extra = if snap.other_active_count > 0 {
                            format!(" · +{} 后台", snap.other_active_count)
                        } else if focus.elapsed_sec >= 5 && focus.active {
                            format!(" ({}s)", focus.elapsed_sec)
                        } else {
                            String::new()
                        };
                        let summary = format!("{label} · {name}{extra}");
                        let op_scale = self.win_ctrl.current_opacity.max(0.55);
                        let fill_a = (190.0 * op_scale).round() as u8;
                        let rim_a = (48.0 * op_scale).round() as u8;
                        let text_a = (242.0 * op_scale).round() as u8;
                        let area = ui.available_rect_before_wrap();
                        let font = FontId::proportional(10.8);
                        let max_text_w = (area.width() - 48.0).max(80.0);
                        let galley = ui.painter().layout(
                            summary,
                            font,
                            glass_tint(glass.text_hi, text_a),
                            max_text_w,
                        );
                        let pill_w = (galley.size().x + 32.0).min(area.width() - 16.0);
                        let pill_h = (galley.size().y + 12.0).max(26.0);
                        // 紧贴角色头顶上方正中浮现，轻盈雾面玻璃胶囊
                        let pill_rect = Rect::from_center_size(
                            pos2(area.center().x, area.bottom() - pill_h * 0.5 - 6.0),
                            vec2(pill_w, pill_h),
                        );
                        ui.painter().rect_filled(
                            pill_rect,
                            CornerRadius::same(13),
                            glass_rgba(br, bg, bb, fill_a),
                        );
                        ui.painter().rect_stroke(
                            pill_rect,
                            CornerRadius::same(13),
                            Stroke::new(1.0_f32, glass_rgba(255, 255, 255, rim_a.max(28))),
                            StrokeKind::Inside,
                        );
                        let dot_pos = pos2(pill_rect.left() + 13.0, pill_rect.center().y);
                        let pulse = 0.55 + 0.45 * (self.elapsed * 3.2).sin().abs();
                        ui.painter().circle_filled(
                            dot_pos,
                            5.2,
                            glass_tint(dot_col, (58.0 * pulse * op_scale) as u8),
                        );
                        ui.painter().circle_filled(dot_pos, 2.9, dot_col);
                        let text_pos = pos2(
                            pill_rect.left() + 23.0,
                            pill_rect.center().y - galley.size().y * 0.5,
                        );
                        ui.painter().galley(text_pos, galley, glass.text_hi);
                    }
                }
            }
            return None;
        };
        if !self.streaming && self.elapsed >= bub.expire_at {
            self.bubble = None;
            return None;
        }
        let fade_in = ((self.elapsed - bub.updated_at + 0.04) / 0.16).clamp(0.22, 1.0);
        let fade_out = if self.streaming {
            1.0
        } else {
            ((bub.expire_at - self.elapsed) / 0.6).clamp(0.0, 1.0)
        };
        let alpha_scale = (fade_in * fade_out * self.win_ctrl.current_opacity.max(0.45)).clamp(0.0, 1.0);
        if alpha_scale <= 0.03 {
            return None;
        }

        let fill_a = (204.0 * alpha_scale).round() as u8;
        let stroke_a = (46.0 * alpha_scale).round() as u8;
        let text_a = (248.0 * alpha_scale).round() as u8;
        let frosted_rim = glass_rgba(255, 255, 255, stroke_a.max(24));

        let bubble_max_w = (ui.available_width() - 24.0).clamp(180.0, 352.0);
        let mut action_capsule_rect: Option<Rect> = None;
        // 自底向上贴近角色头顶生长：雾光玻璃气泡，仅底部小操作条接收点击，其余全部鼠标穿透
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.add_space(4.0);
            let show_reply_reflow = !self.streaming
                && bub.badge.is_none()
                && !strip_leading_action_tag(&self.stream_raw_buf).trim().is_empty();
            if bub.truncated || bub.show_open_main || show_reply_reflow {
                let frame_resp = Frame::NONE
                    .fill(glass_rgba(br, bg, bb, (188.0 * alpha_scale) as u8))
                    .stroke(Stroke::new(1.0_f32, frosted_rim))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            if (bub.truncated || bub.show_open_main)
                                && pet_ghost_button(
                                    ui,
                                    if bub.show_open_main { "去主窗" } else { "展开到主窗" },
                                    Some(tp.accent_secondary),
                                    10.2,
                                    &glass,
                                )
                                .clicked()
                            {
                                *open_main_out = true;
                            }
                            if show_reply_reflow {
                                if pet_ghost_button(ui, "复制", Some(glass.text_mid), 10.2, &glass)
                                    .on_hover_text("将本轮完整回复复制到剪贴板")
                                    .clicked()
                                {
                                    *copy_reply_out = true;
                                }
                                if pet_ghost_button(ui, "另存", Some(glass.text_mid), 10.2, &glass)
                                    .on_hover_text("弹出原生保存对话框，将本轮正文保存为文件")
                                    .clicked()
                                {
                                    *save_reply_out = true;
                                }
                                if self.pet_prefs.writeback_enabled
                                    && !(PET_SIBLING_WING_ENTRY_READY
                                        && self.sibling_wing_fallback_active)
                                    && pet_ghost_button(
                                        ui,
                                        "写回",
                                        Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                        10.2,
                                        &glass,
                                    )
                                    .on_hover_text("受控写回：先预览目标应用窗口并二次确认，硬拦隐私窗与终端，永不自动回车")
                                    .clicked()
                                {
                                    *writeback_reply_out = true;
                                }
                            }
                        });
                    });
                action_capsule_rect = Some(frame_resp.response.rect);
            }
            for line in bub.bubbles.iter().rev() {
                Frame::NONE
                    .fill(glass_rgba(br, bg, bb, fill_a))
                    .stroke(Stroke::new(1.0_f32, frosted_rim))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(13, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(bubble_max_w);
                        ui.label(
                            RichText::new(line)
                                .size(12.3)
                                .color(glass_tint(glass.text_hi, text_a)),
                        );
                    });
            }
            if let Some((badge_txt, badge_col)) = &bub.badge {
                Frame::NONE
                    .fill(glass_rgba(br, bg, bb, (186.0 * alpha_scale) as u8))
                    .stroke(Stroke::new(
                        1.0_f32,
                        glass_tint(*badge_col, (96.0 * alpha_scale) as u8),
                    ))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(9, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(badge_txt)
                                .size(10.0)
                                .color(glass_tint(*badge_col, text_a)),
                        );
                    });
            }
        });
        action_capsule_rect
    }

    /// 独立透明不抢焦轻气泡子视口：
    /// 始终以 `.with_visible(false)` 每帧保活 `show_viewport_immediate`，显隐与点击穿透完全经由精确 `bubble_hwnd`
    /// 调用 Win32 FFI 管理——严禁对 `sub_ctx` 发送 `ViewportCommand::MousePassthrough`，否则 `winit` 的
    /// `WindowState::apply_diff` 会因 `WindowFlags::VISIBLE == false` 立刻执行 `ShowWindow(SW_HIDE)` 把气泡藏掉！
    fn render_quick_bubble_viewport(
        &mut self,
        ctx: &egui::Context,
        visible: bool,
        desired_click_through: bool,
        open_main_out: &mut bool,
        copy_reply_out: &mut bool,
        save_reply_out: &mut bool,
        writeback_reply_out: &mut bool,
    ) {
        let bubble_id = ViewportId::from_hash_of("agent_soul_pet_quick_bubble_vp");
        let bubble_builder = ViewportBuilder::default()
            .with_title(self.bubble_title.clone())
            .with_inner_size(vec2(360.0, 176.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_taskbar(false)
            .with_always_on_top()
            .with_active(false)
            .with_visible(false);

        let mut captured_action_rect: Option<Rect> = None;
        let mut captured_screen_rect = self.last_bubble_screen_rect;
        ctx.show_viewport_immediate(bubble_id, bubble_builder, |sub_ctx, _class| {
            sync_egui_theme_slot(sub_ctx, active_theme());
            captured_screen_rect = sub_ctx.screen_rect();
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(Color32::TRANSPARENT).inner_margin(Margin::same(4)))
                .show(sub_ctx, |ui| {
                    if visible {
                        captured_action_rect = self.render_bubbles_overlay(
                            ui,
                            open_main_out,
                            copy_reply_out,
                            save_reply_out,
                            writeback_reply_out,
                        );
                    }
                });
        });

        self.last_bubble_action_rect = if visible { captured_action_rect } else { None };
        self.last_bubble_screen_rect = captured_screen_rect;
        self.win_bridge.set_bubble_visible_noactivate(visible);
        let _ = self
            .win_bridge
            .sync_bubble_click_through(visible && desired_click_through);
    }

    /// 独立原生圆角磨砂玻璃 IME 速聊/专注侧翼子视口：
    /// 保持 `with_transparent(false)`（绝不附加 `WS_EX_LAYERED`）+ Win11 `DwmExtendFrameIntoClientArea(-1)` +
    /// `DWMSBT_TRANSIENTWINDOW` 硬件 Acrylic 实时高斯模糊，100% 承接原生键盘焦点与中文 IME 候选框。
    fn render_input_wing_viewport(
        &mut self,
        ctx: &egui::Context,
        visible: bool,
        cancel_consumed_this_frame: bool,
        open_main_out: &mut bool,
        quit_out: &mut bool,
    ) {
        if PET_SIBLING_WING_ENTRY_READY && self.sibling_wing_fallback_active {
            self.win_bridge.set_input_wing_visible_noactivate(false);
            return;
        }

        let tp = active_palette();
        let cur_theme = active_theme();
        let acrylic_active = self.win_bridge.wing_acrylic_active();
        let glass = PetGlassTokens::for_theme(cur_theme, acrylic_active);
        let _ = quit_out;
        let mut switch_brain_to: Option<(BrainModeKind, Option<String>)> = None;
        let mut refresh_sessions_now = false;
        let mut abort_delegated_id: Option<Option<String>> = None;
        let mut replace_queued_now = false;
        let mut toggle_soft_modal: Option<(bool, Option<String>, Option<String>)> = None;
        let mut close_soft_modal_now = false;
        let mut send_worker_followup: Option<String> = None;
        let mut abort_worker_followup = false;
        let mut send_msg: Option<String> = None;
        let mut abort_now = false;
        let mut close_input_now = false;
        let mut upgrade_to_open_input = false;
        let mut clear_staging_now = false;
        let mut remove_staged_idx: Option<usize> = None;
        let mut capture_selection_now = false;
        let mut capture_screenshot_now = false;
        let mut copy_reply_body: Option<String> = None;
        let mut save_reply_body: Option<String> = None;
        let mut writeback_reply_body: Option<String> = None;
        let mut confirm_writeback_now = false;
        let mut cancel_writeback_now = false;
        let mut pick_focus_bg_now = false;
        let mut start_wing_resize: Option<bool> = None;
        let mut wing_dropped_files: Vec<egui::DroppedFile> = Vec::new();
        let mut at_menu_action = AtCommandMenuAction::None;
        let is_recording_hotkey = self.hotkey_recorder.is_recording();

        if parse_leading_at_mention(&self.input_text).is_some() {
            self.maybe_refresh_bus_commands();
        }

        let layout_sig = self.companion_layout_signature();
        if layout_sig != self.last_companion_layout_sig {
            self.last_companion_layout_sig = layout_sig;
            self.measured_companion_wing_h = None;
        }
        let mut captured_companion_h: Option<f32> = None;

        let (wing_w, wing_h) = self.desired_wing_logical_size();
        let minimal_companion = self.brain_mode == BrainModeKind::RouteA
            && !self.wing_tools_expanded
            && !self.soft_modal_expanded
            && self.soft_modal_anim <= 0.05
            && self.pending_writeback.is_none();
        let grow_left = self.last_wing_on_left;
        let wing_id = ViewportId::from_hash_of("agent_soul_pet_input_wing_vp");
        let wing_builder = ViewportBuilder::default()
            .with_title(self.input_wing_title.clone())
            .with_inner_size(vec2(wing_w, wing_h))
            .with_decorations(false)
            .with_close_button(false)
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_resizable(false)
            .with_transparent(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_visible(false);

        ctx.show_viewport_immediate(wing_id, wing_builder, |sub_ctx, _class| {
            sync_egui_theme_slot(sub_ctx, cur_theme);
            if visible {
                let dropped = sub_ctx.input(|i| i.raw.dropped_files.clone());
                if !dropped.is_empty() {
                    wing_dropped_files.extend(dropped);
                }
            }
            let mut at_consumed_escape = false;
            if visible && !is_recording_hotkey {
                let (key_act, esc_hit) = handle_at_menu_keys(
                    sub_ctx,
                    &self.input_text,
                    &self.bus_commands,
                    self.companion_prefs.bus.enabled,
                    &mut self.at_menu_state,
                );
                if !matches!(key_act, AtCommandMenuAction::None) {
                    at_menu_action = key_act;
                }
                at_consumed_escape = esc_hit;
            }
            if visible
                && !is_recording_hotkey
                && !cancel_consumed_this_frame
                && !at_consumed_escape
                && sub_ctx.input(|i| i.key_pressed(Key::Escape))
            {
                match decide_pet_escape_action(
                    PetEscapeState {
                        voice_active: false,
                        tts_active: false,
                        settings_open: false,
                        pending_writeback: self.pending_writeback.is_some(),
                        soft_modal_expanded: self.soft_modal_expanded,
                        staging_non_empty: !self.staging_tray.is_empty(),
                        input_open: true,
                    },
                    cancel_consumed_this_frame,
                ) {
                    PetEscapeAction::CancelWriteBack => cancel_writeback_now = true,
                    PetEscapeAction::CloseSoftModal => close_soft_modal_now = true,
                    PetEscapeAction::ClearStagingTray => clear_staging_now = true,
                    PetEscapeAction::CloseInputWing => close_input_now = true,
                    _ => {}
                }
            }

            let panel_margin = if minimal_companion {
                if self.staging_tray.is_empty() {
                    Margin::symmetric(12, 10)
                } else {
                    Margin::symmetric(10, 8)
                }
            } else {
                Margin::symmetric(14, 11)
            };
            let mut panel_frame = Frame::NONE.fill(glass.panel_fill).inner_margin(panel_margin);
            if !acrylic_active {
                panel_frame = panel_frame.stroke(Stroke::new(1.0_f32, glass.rim_outer));
            }

            egui::CentralPanel::default()
                .frame(panel_frame)
                .show(sub_ctx, |ui| {
                    if !visible {
                        return;
                    }
                    // 专注模式自定义聊天背景：等比铺满裁剪（绝不拉伸变形）+ 护眼烟熏暗化层
                    if self.brain_mode == BrainModeKind::RouteB {
                        self.ensure_focus_bg_texture(sub_ctx);
                        if let Some((_, ref tex, [img_w, img_h])) = self.focus_bg_tex {
                            let full = sub_ctx.screen_rect();
                            let uv = compute_cover_uv(
                                full.width(),
                                full.height(),
                                img_w as f32,
                                img_h as f32,
                            );
                            let img_alpha = (self.focus_bg_opacity.clamp(0.10, 0.90) * 255.0)
                                .round() as u8;
                            let dim_alpha =
                                (self.focus_bg_dim.clamp(0.15, 0.80) * 255.0).round() as u8;
                            let painter = ui.painter();
                            painter.image(
                                tex.id(),
                                full,
                                uv,
                                glass_rgba(255, 255, 255, img_alpha),
                            );
                            painter.rect_filled(
                                full,
                                CornerRadius::same(0),
                                glass_rgba(
                                    glass.base_rgb.0,
                                    glass.base_rgb.1,
                                    glass.base_rgb.2,
                                    dim_alpha,
                                ),
                            );
                        }
                    }
                    paint_crystal_glass_atmosphere(ui, &glass);

                    // ─────────────────────────────────────────────────────────
                    // 模式 1：伴聊极简态 —— Spotlight 级一体化无重框单行磨砂胶囊
                    // ─────────────────────────────────────────────────────────
                    if minimal_companion {
                        let min_vert = ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            if !self.staging_tray.is_empty() {
                                render_staging_tray_bar(
                                    ui,
                                    tp,
                                    &glass,
                                    &self.staging_tray,
                                    "pet_wing_staging_tray_scroll",
                                    &mut remove_staged_idx,
                                    &mut clear_staging_now,
                                );
                            }

                            let popup_act = render_at_command_panel(
                                ui,
                                &self.input_text,
                                &self.bus_commands,
                                self.companion_prefs.bus.enabled,
                                &mut self.at_menu_state,
                                &glass,
                                tp,
                                "pet_wing_min_at_menu_scroll",
                            );
                            if !matches!(popup_act, AtCommandMenuAction::None) {
                                at_menu_action = popup_act;
                            }

                            let input_id = ui.make_persistent_id("pet_wing_main_input");
                            let input_focused = sub_ctx.memory(|m| m.has_focus(input_id));

                            // 若后台有运行/排队/完工任务，在极简栏右侧浮现一个小巧可点提示点
                            let bg_task_badge: Option<(
                                &'static str,
                                Color32,
                                Option<String>,
                                Option<String>,
                            )> = self.delegation_status.as_ref().and_then(|st| {
                                if let Some(rt) = st.running_task.as_ref() {
                                    Some((
                                        "后台中",
                                        glass.accent_glass,
                                        Some(rt.id.clone()),
                                        Some(rt.worker_sid.clone()),
                                    ))
                                } else if let Some(qt) = st.queued_task.as_ref() {
                                    Some((
                                        "后台中",
                                        glass.accent_gold,
                                        Some(qt.id.clone()),
                                        Some(qt.worker_sid.clone()),
                                    ))
                                } else {
                                    latest_unclosed_completed_task(st).map(|dt| {
                                        (
                                            "后台好了",
                                            Color32::from_rgb(0x5E, 0xE8, 0x9C),
                                            Some(dt.id.clone()),
                                            Some(dt.worker_sid.clone()),
                                        )
                                    })
                                }
                            });

                            let bar_resp = ui
                                .horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 7.0;
                                    let (dot_r, dot_resp) =
                                        ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                                    let dot_col = if !self.online {
                                        palette::SOFT_RED
                                    } else if self.streaming || self.worker_streaming {
                                        glass.accent_glass
                                    } else {
                                        Color32::from_rgb(0x5E, 0xE8, 0xC8)
                                    };
                                    let pulse = 0.55 + 0.45 * (self.elapsed * 3.0).sin().abs();
                                    ui.painter().circle_filled(
                                        dot_r.center(),
                                        5.2,
                                        glass_tint(dot_col, (64.0 * pulse) as u8),
                                    );
                                    ui.painter().circle_filled(dot_r.center(), 2.8, dot_col);
                                    dot_resp.on_hover_text(format!(
                                        "{} · {} · 取选区 {} · 点右侧「更多」展开",
                                        if self.online { "已连接" } else { "等待连接" },
                                        self.win_ctrl.mode.label_zh(),
                                        self.hotkeys.capture_selection.label_zh()
                                    ));

                                    let right_reserve = 104.0
                                        + if bg_task_badge.is_some() { 58.0 } else { 0.0 };
                                    let input_w = (ui.available_width() - right_reserve).max(96.0);
                                    let resp = ui.add_sized(
                                        vec2(input_w, 24.0),
                                        egui::TextEdit::singleline(&mut self.input_text)
                                            .id(input_id)
                                            .frame(false)
                                            .text_color(glass.text_hi),
                                    );
                                    if self.input_focus_pending {
                                        resp.request_focus();
                                        move_text_edit_cursor_to_end(
                                            sub_ctx,
                                            input_id,
                                            &self.input_text,
                                        );
                                        self.input_focus_pending = false;
                                    }
                                    if !self.win_ctrl.input_open
                                        && (resp.clicked() || resp.gained_focus())
                                    {
                                        upgrade_to_open_input = true;
                                    }
                                    if resp.changed() || resp.clicked() {
                                        self.win_ctrl.touch_input_activity();
                                    }
                                    let enter_hit = resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if self.streaming {
                                            if pet_glass_accent_pill(
                                                ui,
                                                "停止",
                                                palette::SOFT_RED,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                abort_now = true;
                                            }
                                        } else {
                                            let can_send = !self.input_text.trim().is_empty()
                                                || !self.staging_tray.is_empty();
                                            let clicked = pet_glass_accent_pill(
                                                ui,
                                                "发送",
                                                glass.accent_glass,
                                                true,
                                            )
                                            .clicked();
                                            if (enter_hit || clicked) && can_send {
                                                send_msg =
                                                    Some(self.input_text.trim().to_string());
                                            }
                                        }

                                        if pet_ghost_button(
                                            ui,
                                            "更多",
                                            Some(glass.text_mid),
                                            10.4,
                                            &glass,
                                        )
                                        .on_hover_text("展开伴聊/专注切换、语音、选区截屏与设置")
                                        .clicked()
                                        {
                                            self.win_ctrl.touch_input_activity();
                                            upgrade_to_open_input = true;
                                            self.wing_tools_expanded = true;
                                        }

                                        if let Some((lbl, col, tid, wsid)) = bg_task_badge {
                                            if pet_ghost_button(ui, lbl, Some(col), 10.2, &glass)
                                                .on_hover_text("点击展开查看后台任务详情与回复")
                                                .clicked()
                                            {
                                                self.win_ctrl.touch_input_activity();
                                                upgrade_to_open_input = true;
                                                self.wing_tools_expanded = true;
                                                toggle_soft_modal = Some((true, tid, wsid));
                                            }
                                        }
                                    });
                                })
                                .response;

                            // 聚焦时在底部浮现一道极纤细的月光流光底线（无重框）
                            if input_focused {
                                let br = bar_resp.rect;
                                ui.painter().line_segment(
                                    [
                                        pos2(br.left() + 18.0, br.bottom() + 2.0),
                                        pos2(br.right() - 108.0, br.bottom() + 2.0),
                                    ],
                                    Stroke::new(1.2_f32, glass_tint(glass.accent_glass, 140)),
                                );
                            }

                            if let Some((hint, ok, until)) = &self.status_hint {
                                if Instant::now() <= *until {
                                    ui.label(
                                        RichText::new(hint)
                                            .size(10.2)
                                            .color(if *ok {
                                                glass.text_mid
                                            } else {
                                                palette::SOFT_RED
                                            }),
                                    );
                                }
                            }
                        });
                        captured_companion_h = Some(
                            min_vert.response.rect.height()
                                + panel_margin.top as f32
                                + panel_margin.bottom as f32
                                + 4.0,
                        );

                        // 极简栏自由外侧宽度拖拽条（紧贴非锚定边，1:1 跟手调宽）
                        let full = ui.max_rect();
                        let grip_rect = if grow_left {
                            Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.max.y))
                        } else {
                            Rect::from_min_max(pos2(full.right() - 6.0, full.min.y), full.max)
                        };
                        let grip_resp = ui
                            .interact(
                                grip_rect,
                                ui.make_persistent_id("pet_wing_companion_width_grip"),
                                Sense::drag(),
                            )
                            .on_hover_cursor(CursorIcon::ResizeHorizontal)
                            .on_hover_text("左右拖动调整输入栏宽度");
                        if grip_resp.drag_started() {
                            start_wing_resize = Some(false);
                        }
                        return;
                    }

                    // ─────────────────────────────────────────────────────────
                    // 模式 2 & 3：展开工具的伴聊态 / 宽敞可缩放的专注对话大窗
                    // ─────────────────────────────────────────────────────────
                    let is_route_b = self.brain_mode == BrainModeKind::RouteB;
                    let main_vert = ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;

                        // 极简磨砂顶栏：呼吸状态点 + 一体化「伴聊 | 专注」分段切换 + 零边框幽灵动作
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_r, dot_resp) =
                                ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            let dot_col = if !self.online {
                                palette::SOFT_RED
                            } else if self.streaming || self.worker_streaming {
                                tp.accent_secondary
                            } else {
                                palette::NEON_CYAN
                            };
                            let pulse = 0.55 + 0.45 * (self.elapsed * 3.0).sin().abs();
                            ui.painter().circle_filled(
                                dot_r.center(),
                                4.8,
                                glass_tint(dot_col, (56.0 * pulse) as u8),
                            );
                            ui.painter().circle_filled(dot_r.center(), 2.8, dot_col);
                            dot_resp.on_hover_text(format!(
                                "{} · {}",
                                if self.online { "已连接" } else { "等待连接" },
                                self.win_ctrl.mode.label_zh()
                            ));

                            let is_route_a = !is_route_b;
                            if let Some(next_mode) =
                                pet_glass_mode_segment(ui, is_route_a, tp, &glass)
                            {
                                self.win_ctrl.touch_input_activity();
                                upgrade_to_open_input = true;
                                let bound = match next_mode {
                                    BrainModeKind::RouteA => None,
                                    BrainModeKind::RouteB => self.bound_session_id.clone(),
                                };
                                switch_brain_to = Some((next_mode, bound));
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if pet_ghost_button(ui, "收起", Some(glass.text_mid), 10.5, &glass)
                                    .on_hover_text(format!(
                                        "收起侧翼并恢复静息（{} 或 {}）",
                                        self.hotkeys.cancel.label_zh(),
                                        self.hotkeys.toggle_input.label_zh()
                                    ))
                                    .clicked()
                                {
                                    close_input_now = true;
                                }
                                if !is_route_b
                                    && pet_ghost_button(
                                        ui,
                                        "折叠",
                                        Some(glass.text_mid),
                                        10.5,
                                        &glass,
                                    )
                                    .on_hover_text("折叠回极简伴聊单行输入栏")
                                    .clicked()
                                {
                                    self.win_ctrl.touch_input_activity();
                                    self.wing_tools_expanded = false;
                                    if self.soft_modal_expanded {
                                        toggle_soft_modal = Some((false, None, None));
                                    }
                                }
                                if pet_ghost_button(ui, "设置", Some(glass.text_mid), 10.5, &glass)
                                    .on_hover_text("打开桌宠陪伴设置（大小 / 主题 / 热键 / 背景 / 写回）")
                                    .clicked()
                                {
                                    self.win_ctrl.settings_open = !self.win_ctrl.settings_open;
                                    if self.win_ctrl.settings_open {
                                        self.pending_writeback = None;
                                        self.sync_soft_modal_collapsed();
                                        self.win_ctrl.close_input();
                                        self.api.fetch_avatars();
                                        if !self.persona_loaded {
                                            self.api.fetch_companion_persona();
                                            self.api.fetch_companion_state();
                                        }
                                    }
                                }
                                if is_route_b {
                                    let bg_tint = if self.focus_bg_image_path.is_some() {
                                        Some(glass.accent_glass)
                                    } else {
                                        Some(glass.text_mid)
                                    };
                                    let bg_tip = if let Some(ref p) = self.focus_bg_image_path {
                                        format!(
                                            "更换专注模式聊天背景（当前：{}；清除或调透明度请点设置）",
                                            Path::new(p)
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or(p.as_str())
                                        )
                                    } else {
                                        "为专注模式选择自定义聊天背景图片（可在设置中调透明与暗化）"
                                            .to_string()
                                    };
                                    if ui
                                        .add_enabled_ui(!self.focus_bg_picking, |ui| {
                                            pet_ghost_button(ui, "背景", bg_tint, 10.5, &glass)
                                        })
                                        .inner
                                        .on_hover_text(bg_tip)
                                        .clicked()
                                    {
                                        self.win_ctrl.touch_input_activity();
                                        pick_focus_bg_now = true;
                                    }
                                }
                                if !is_route_b
                                    && self.has_delegation_item()
                                    && self.delegation_banner_hidden
                                {
                                    let bg_dot_col = if self
                                        .delegation_status
                                        .as_ref()
                                        .is_some_and(|s| s.running_task.is_some())
                                    {
                                        glass.accent_glass
                                    } else if self
                                        .delegation_status
                                        .as_ref()
                                        .is_some_and(|s| s.queued_task.is_some())
                                    {
                                        glass.accent_gold
                                    } else {
                                        Color32::from_rgb(0x5E, 0xE8, 0x9C)
                                    };
                                    if pet_ghost_button(
                                        ui,
                                        "后台",
                                        Some(bg_dot_col),
                                        10.5,
                                        &glass,
                                    )
                                    .on_hover_text("展开已隐藏的后台任务条并查看结果")
                                    .clicked()
                                    {
                                        self.win_ctrl.touch_input_activity();
                                        self.delegation_banner_hidden = false;
                                    }
                                }
                                if pet_ghost_button(ui, "主窗", Some(glass.text_mid), 10.5, &glass)
                                    .on_hover_text("唤起已打开的 AgentSoul 主工作台（未打开则启动）")
                                    .clicked()
                                {
                                    *open_main_out = true;
                                }
                                let (avoid_label, avoid_tint) = if self.win_ctrl.auto_avoid_cursor {
                                    ("避让", Some(glass.text_mid))
                                } else {
                                    ("实体", Some(glass.accent_gold))
                                };
                                if pet_ghost_button(ui, avoid_label, avoid_tint, 10.4, &glass)
                                    .on_hover_text(if self.win_ctrl.auto_avoid_cursor {
                                        "当前：鼠标靠近自动虚化让位（点击改为保持实体）"
                                    } else {
                                        "当前：保持实体可点击（点击恢复鼠标自动避让）"
                                    })
                                    .clicked()
                                {
                                    self.win_ctrl.touch_input_activity();
                                    self.win_ctrl.auto_avoid_cursor =
                                        !self.win_ctrl.auto_avoid_cursor;
                                    self.persist_pet_prefs();
                                }
                            });
                        });

                        // 专注模式：连接会话下拉 + 宽敞沉浸对话流（占据剩余全部垂直高度，绝不裁切底栏）
                        if is_route_b {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("连接会话")
                                        .size(10.6)
                                        .color(glass.text_dim),
                                );
                                let selected_label = self
                                    .bound_session_id
                                    .as_deref()
                                    .map(|sid| session_display_label(&self.available_sessions, sid))
                                    .unwrap_or_else(|| "请选择要连接的会话...".to_string());
                                let mut picked: Option<String> = None;
                                ui.scope(|ui| {
                                    let w = &mut ui.style_mut().visuals.widgets;
                                    w.inactive.bg_fill = glass.surface_well;
                                    w.inactive.weak_bg_fill = glass.surface_well;
                                    w.inactive.bg_stroke = Stroke::new(1.0_f32, glass.rim_hairline);
                                    w.hovered.bg_fill = glass.ghost_hover;
                                    w.hovered.bg_stroke = Stroke::new(1.0_f32, glass.rim_outer);
                                    egui::ComboBox::from_id_salt("pet_wing_route_b_session_picker")
                                        .width((ui.available_width() - 52.0).clamp(180.0, 480.0))
                                        .selected_text(
                                            RichText::new(selected_label)
                                                .size(10.8)
                                                .color(glass.text_hi),
                                        )
                                        .show_ui(ui, |ui| {
                                            for s in &self.available_sessions {
                                                let lbl = session_display_label(
                                                    &self.available_sessions,
                                                    &s.id,
                                                );
                                                let is_sel = self.bound_session_id.as_deref()
                                                    == Some(s.id.as_str());
                                                if ui.selectable_label(is_sel, lbl).clicked() {
                                                    picked = Some(s.id.clone());
                                                }
                                            }
                                        });
                                });
                                if let Some(sid) = picked {
                                    self.win_ctrl.touch_input_activity();
                                    upgrade_to_open_input = true;
                                    switch_brain_to = Some((BrainModeKind::RouteB, Some(sid)));
                                }
                                if pet_ghost_button(ui, "刷新", Some(glass.text_mid), 10.3, &glass)
                                    .on_hover_text("刷新主工作台会话列表并同步聊天记录")
                                    .clicked()
                                {
                                    self.win_ctrl.touch_input_activity();
                                    refresh_sessions_now = true;
                                }
                            });

                            // 极细 1px 蚀刻玻璃分隔丝线（替代厚重外框，让对话流轻盈漂浮在真磨砂玻璃之上）
                            paint_glass_hairline(ui, &glass);

                            // 动态计算下方固定区块总高，确保专注会话流充满剩余空间且永不挤裁输入栏
                            let mut bottom_reserved = 82.0_f32;
                            if !self.staging_tray.is_empty() {
                                bottom_reserved += 62.0;
                            }
                            if let Some(wb) = self.pending_writeback.as_ref() {
                                bottom_reserved +=
                                    72.0 + if wb.multiline_ide_warn { 18.0 } else { 0.0 };
                            }
                            if self.has_active_status_hint() {
                                bottom_reserved += 20.0;
                            }
                            let chat_h = (ui.available_height() - bottom_reserved).max(120.0);
                            let last_assistant_idx = self
                                .focus_messages
                                .iter()
                                .rposition(|(is_u, _)| !is_u);

                            ScrollArea::vertical()
                                .id_salt("pet_wing_focus_chat_scroll")
                                .max_height(chat_h)
                                .min_scrolled_height(chat_h)
                                .stick_to_bottom(true)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    let avail_w = ui.available_width().max(220.0);
                                    if self.focus_messages.is_empty() && !self.streaming {
                                        ui.add_space(28.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new(
                                                    "当前会话暂无历史消息，直接发一句开始吧...",
                                                )
                                                .size(11.8)
                                                .color(glass.text_dim),
                                            );
                                        });
                                    }
                                    for (idx, (is_user, text)) in
                                        self.focus_messages.iter().enumerate()
                                    {
                                        if *is_user {
                                            let (clean_u, is_delegated) =
                                                clean_focus_user_display_text(text);
                                            let bubble_max_w = (avail_w * 0.84).max(160.0);
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Min),
                                                |ui| {
                                                    Frame::NONE
                                                        .fill(glass_tint(glass.accent_glass, 52))
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            glass_tint(glass.accent_glass, 118),
                                                        ))
                                                        .corner_radius(CornerRadius::same(12))
                                                        .inner_margin(Margin::symmetric(12, 8))
                                                        .show(ui, |ui| {
                                                            ui.set_max_width(bubble_max_w);
                                                            ui.with_layout(
                                                                Layout::top_down(Align::Min),
                                                                |ui| {
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .y = 3.0;
                                                                    if is_delegated {
                                                                        ui.label(
                                                                            RichText::new(
                                                                                "由伴聊委派",
                                                                            )
                                                                            .size(9.8)
                                                                            .color(glass.text_mid),
                                                                        );
                                                                    }
                                                                    ui.label(
                                                                        RichText::new(clean_u)
                                                                            .size(12.2)
                                                                            .color(glass.text_hi),
                                                                    );
                                                                },
                                                            );
                                                        });
                                                },
                                            );
                                        } else {
                                            let is_last_assistant =
                                                !self.streaming && last_assistant_idx == Some(idx);
                                            let card_w = (avail_w * 0.94).max(180.0);
                                            Frame::NONE
                                                .fill(glass_rgba(10, 14, 26, 122))
                                                .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                                .corner_radius(CornerRadius::same(12))
                                                .inner_margin(Margin::symmetric(12, 9))
                                                .show(ui, |ui| {
                                                    ui.set_max_width(card_w);
                                                    ui.set_min_width(
                                                        (card_w - 24.0).min(240.0).max(140.0),
                                                    );
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 5.0;
                                                        let (dr, _) = ui.allocate_exact_size(
                                                            vec2(6.0, 6.0),
                                                            Sense::hover(),
                                                        );
                                                        ui.painter().circle_filled(
                                                            dr.center(),
                                                            2.6,
                                                            glass.accent_gold,
                                                        );
                                                        ui.label(
                                                            RichText::new("助手")
                                                                .size(10.5)
                                                                .strong()
                                                                .color(glass.accent_gold),
                                                        );
                                                        if is_last_assistant {
                                                            ui.with_layout(
                                                                Layout::right_to_left(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.spacing_mut()
                                                                        .item_spacing
                                                                        .x = 2.0;
                                                                    if self
                                                                        .pet_prefs
                                                                        .writeback_enabled
                                                                        && pet_ghost_button(
                                                                            ui,
                                                                            "写回",
                                                                            Some(glass.accent_gold),
                                                                            10.0,
                                                                            &glass,
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        writeback_reply_body =
                                                                            Some(text.clone());
                                                                    }
                                                                    if ui
                                                                        .add_enabled_ui(
                                                                            !self.save_dialog_busy,
                                                                            |ui| {
                                                                                pet_ghost_button(
                                                                                    ui,
                                                                                    "另存",
                                                                                    Some(
                                                                                        glass
                                                                                            .text_mid,
                                                                                    ),
                                                                                    10.0,
                                                                                    &glass,
                                                                                )
                                                                            },
                                                                        )
                                                                        .inner
                                                                        .clicked()
                                                                    {
                                                                        save_reply_body =
                                                                            Some(text.clone());
                                                                    }
                                                                    if pet_ghost_button(
                                                                        ui,
                                                                        "复制",
                                                                        Some(glass.text_mid),
                                                                        10.0,
                                                                        &glass,
                                                                    )
                                                                    .clicked()
                                                                    {
                                                                        copy_reply_body =
                                                                            Some(text.clone());
                                                                    }
                                                                },
                                                            );
                                                        }
                                                    });
                                                    ui.add_space(4.0);
                                                    ui.label(
                                                        RichText::new(text)
                                                            .size(12.2)
                                                            .color(glass.text_hi),
                                                    );
                                                });
                                        }
                                    }
                                    if self.streaming {
                                        let live_txt =
                                            strip_leading_action_tag(&self.stream_raw_buf).trim();
                                        let body = if live_txt.is_empty() {
                                            "正在思考中..."
                                        } else {
                                            live_txt
                                        };
                                        Frame::NONE
                                            .fill(glass_rgba(10, 14, 26, 128))
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                glass_tint(glass.accent_glass, 108),
                                            ))
                                            .corner_radius(CornerRadius::same(12))
                                            .inner_margin(Margin::symmetric(12, 9))
                                            .show(ui, |ui| {
                                                ui.set_min_width(
                                                    (avail_w * 0.90).max(160.0) - 24.0,
                                                );
                                                ui.label(
                                                    RichText::new("助手")
                                                        .size(10.5)
                                                        .strong()
                                                        .color(glass.accent_glass),
                                                );
                                                ui.add_space(4.0);
                                                ui.label(
                                                    RichText::new(body)
                                                        .size(12.2)
                                                        .color(glass.text_hi),
                                                );
                                            });
                                    }
                                });
                        }

                        // 伴聊展开态：后台委派状态胶囊 + 后台回复抽屉
                        if !is_route_b && self.has_delegation_banner() {
                            let running = self
                                .delegation_status
                                .as_ref()
                                .and_then(|s| s.running_task.clone());
                            let queued = self
                                .delegation_status
                                .as_ref()
                                .and_then(|s| s.queued_task.clone());
                            let latest_done = self
                                .delegation_status
                                .as_ref()
                                .and_then(|s| latest_completed_task(s).cloned());
                            let (badge_txt, dot_col, summary_txt, target_tid, target_wsid) =
                                if let Some(ref rt) = running {
                                    let q_suffix = if queued.is_some() { " · +1" } else { "" };
                                    let prev = rt
                                        .preview
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or("正在处理中...");
                                    (
                                        format!("后台处理中{q_suffix}"),
                                        tp.accent_secondary,
                                        truncate_chars(prev, 18),
                                        Some(rt.id.clone()),
                                        Some(rt.worker_sid.clone()),
                                    )
                                } else if let Some(ref qt) = queued {
                                    let prev = qt
                                        .preview
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or("排队等待执行");
                                    (
                                        "后台排队中".to_string(),
                                        palette::AMBER,
                                        truncate_chars(prev, 18),
                                        Some(qt.id.clone()),
                                        Some(qt.worker_sid.clone()),
                                    )
                                } else if let Some(ref dt) = latest_done {
                                    let prev = dt
                                        .effective_result_preview()
                                        .or(dt.preview.as_deref())
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or("点击查看结果或继续追问");
                                    (
                                        "后台已完成".to_string(),
                                        Color32::from_rgb(0x4A, 0xDE, 0x80),
                                        truncate_chars(prev, 20),
                                        Some(dt.id.clone()),
                                        Some(dt.worker_sid.clone()),
                                    )
                                } else {
                                    (
                                        "后台回复".to_string(),
                                        tp.accent_primary,
                                        "已就绪".to_string(),
                                        self.soft_modal_task_id.clone(),
                                        self.soft_modal_worker_sid.clone(),
                                    )
                                };

                            Frame::NONE
                                .fill(glass.surface_lift)
                                .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(9, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dr, _) = ui.allocate_exact_size(
                                            vec2(7.0, 7.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(dr.center(), 2.9, dot_col);
                                        ui.label(
                                            RichText::new(badge_txt)
                                                .size(10.5)
                                                .strong()
                                                .color(glass.text_hi),
                                        );
                                        ui.label(
                                            RichText::new(summary_txt)
                                                .size(10.3)
                                                .color(glass.text_dim),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                if pet_ghost_button(
                                                    ui,
                                                    "隐藏",
                                                    Some(glass.text_dim),
                                                    10.3,
                                                    &glass,
                                                )
                                                .on_hover_text("收进右上角「后台」按钮，不再占据列表高度")
                                                .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    self.delegation_banner_hidden = true;
                                                    if self.soft_modal_expanded {
                                                        toggle_soft_modal =
                                                            Some((false, None, None));
                                                    }
                                                }
                                                let expand_lbl = if self.soft_modal_expanded {
                                                    "收起"
                                                } else {
                                                    "查看"
                                                };
                                                if pet_ghost_button(
                                                    ui,
                                                    expand_lbl,
                                                    Some(tp.accent_secondary),
                                                    10.3,
                                                    &glass,
                                                )
                                                .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    upgrade_to_open_input = true;
                                                    toggle_soft_modal = Some((
                                                        !self.soft_modal_expanded,
                                                        target_tid.clone(),
                                                        target_wsid.clone(),
                                                    ));
                                                }
                                                if running.is_some()
                                                    && pet_ghost_button(
                                                        ui,
                                                        "中止",
                                                        Some(palette::SOFT_RED),
                                                        10.3,
                                                        &glass,
                                                    )
                                                    .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    abort_delegated_id =
                                                        Some(running.as_ref().map(|r| r.id.clone()));
                                                }
                                                if self.queue_full_replace_ready
                                                    && self.last_user_input_for_replace.is_some()
                                                    && pet_ghost_button(
                                                        ui,
                                                        "替换",
                                                        Some(palette::AMBER),
                                                        10.3,
                                                        &glass,
                                                    )
                                                    .on_hover_text("用刚才的输入替换正在排队的任务")
                                                    .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    replace_queued_now = true;
                                                }
                                            },
                                        );
                                    });
                                });
                        }

                        if !is_route_b && (self.soft_modal_expanded || self.soft_modal_anim > 0.05) {
                            let drawer_h = (238.0 * self.soft_modal_anim.clamp(0.15, 1.0)).max(48.0);
                            Frame::NONE
                                .fill(glass.surface_lift)
                                .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                .corner_radius(CornerRadius::same(11))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_height((drawer_h - 16.0).max(32.0));
                                    ui.horizontal(|ui| {
                                        let wsid_tip = self
                                            .soft_modal_worker_sid
                                            .as_deref()
                                            .map(|s| format!("后台会话：{s}"))
                                            .unwrap_or_else(|| "后台深度任务回复".to_string());
                                        ui.label(
                                            RichText::new("后台回复")
                                                .size(11.0)
                                                .strong()
                                                .color(glass.text_hi),
                                        )
                                        .on_hover_text(wsid_tip);
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                if pet_ghost_button(
                                                    ui,
                                                    "结案",
                                                    Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                                    10.2,
                                                    &glass,
                                                )
                                                .on_hover_text("结束本次后台追问，并将摘要带回伴聊")
                                                .clicked()
                                                {
                                                    close_soft_modal_now = true;
                                                }
                                                let modal_body = if !self
                                                    .soft_modal_reply_text
                                                    .trim()
                                                    .is_empty()
                                                {
                                                    self.soft_modal_reply_text.clone()
                                                } else {
                                                    strip_leading_action_tag(&self.stream_raw_buf)
                                                        .trim()
                                                        .to_string()
                                                };
                                                if ui
                                                    .add_enabled_ui(!self.save_dialog_busy, |ui| {
                                                        pet_ghost_button(
                                                            ui,
                                                            "另存",
                                                            None,
                                                            10.2,
                                                            &glass,
                                                        )
                                                    })
                                                    .inner
                                                    .on_hover_text("将本轮回复保存为本地文件")
                                                    .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    save_reply_body = Some(modal_body.clone());
                                                }
                                                if pet_ghost_button(ui, "复制", None, 10.2, &glass)
                                                    .on_hover_text("复制本轮回复正文到剪贴板")
                                                    .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    copy_reply_body = Some(modal_body.clone());
                                                }
                                                if self.pet_prefs.writeback_enabled
                                                    && pet_ghost_button(
                                                        ui,
                                                        "写回",
                                                        Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                                        10.2,
                                                        &glass,
                                                    )
                                                    .on_hover_text(
                                                        "受控写回原窗口：先预览确认，硬拦隐私窗与终端，永不自动回车",
                                                    )
                                                    .clicked()
                                                {
                                                    self.win_ctrl.touch_input_activity();
                                                    writeback_reply_body = Some(modal_body);
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(5.0);
                                    let reply_scroll_h = (drawer_h - 92.0).clamp(48.0, 144.0);
                                    Frame::NONE
                                        .fill(glass.surface_well)
                                        .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(9, 7))
                                        .show(ui, |ui| {
                                            ScrollArea::vertical()
                                                .id_salt("pet_wing_soft_modal_reply_scroll")
                                                .max_height(reply_scroll_h)
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    let body =
                                                        if self.soft_modal_reply_text.trim().is_empty()
                                                        {
                                                            if self.worker_streaming {
                                                                "正在后台整理回复..."
                                                            } else {
                                                                "正在同步后台结果，可直接在下方追问..."
                                                            }
                                                        } else {
                                                            self.soft_modal_reply_text.as_str()
                                                        };
                                                    ui.label(
                                                        RichText::new(body)
                                                            .size(11.6)
                                                            .color(glass.text_hi),
                                                    );
                                                });
                                        });
                                    ui.add_space(5.0);
                                    let worker_busy = is_worker_busy_for_followup(
                                        self.delegation_status.as_ref(),
                                    );
                                    Frame::NONE
                                        .fill(glass.surface_well)
                                        .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                        .corner_radius(CornerRadius::same(9))
                                        .inner_margin(Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                let f_w = (ui.available_width() - 56.0).max(120.0);
                                                let f_hint = if worker_busy && !self.worker_streaming {
                                                    "后台处理中，稍候可继续追问..."
                                                } else {
                                                    "继续追问这件事..."
                                                };
                                                let f_resp = ui.add_enabled(
                                                    !worker_busy || self.worker_streaming,
                                                    egui::TextEdit::singleline(
                                                        &mut self.worker_followup_input,
                                                    )
                                                    .frame(false)
                                                    .desired_width(f_w)
                                                    .hint_text(
                                                        RichText::new(f_hint).color(glass.text_dim),
                                                    ),
                                                );
                                                if f_resp.changed() || f_resp.clicked() {
                                                    self.win_ctrl.touch_input_activity();
                                                }
                                                let f_enter = f_resp.lost_focus()
                                                    && ui.input(|i| i.key_pressed(Key::Enter));
                                                if self.worker_streaming {
                                                    if pet_ghost_button(
                                                        ui,
                                                        "停止",
                                                        Some(palette::SOFT_RED),
                                                        10.4,
                                                        &glass,
                                                    )
                                                    .clicked()
                                                    {
                                                        abort_worker_followup = true;
                                                    }
                                                } else {
                                                    let clicked = ui
                                                        .add_enabled_ui(!worker_busy, |ui| {
                                                            pet_ghost_button(
                                                                ui,
                                                                "追问",
                                                                Some(tp.accent_secondary),
                                                                10.4,
                                                                &glass,
                                                            )
                                                        })
                                                        .inner
                                                        .on_disabled_hover_text(
                                                            "后台任务处理中，请稍候或先中止",
                                                        )
                                                        .clicked();
                                                    if !worker_busy && (f_enter || clicked) {
                                                        let q =
                                                            self.worker_followup_input.trim().to_string();
                                                        if !q.is_empty() {
                                                            send_worker_followup = Some(q);
                                                            self.worker_followup_input.clear();
                                                        }
                                                    }
                                                }
                                            });
                                        });
                                });
                        }

                        // Phase 3：受控输出写回温柔二次确认条（绝不静默写回）
                        if let Some(wb) = self.pending_writeback.as_ref() {
                            Frame::NONE
                                .fill(glass_rgba(245, 184, 65, 28))
                                .stroke(Stroke::new(1.0_f32, glass_rgba(245, 184, 65, 92)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("将粘贴至「{}」", wb.app_label))
                                                .size(10.6)
                                                .strong()
                                                .color(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                        )
                                        .on_hover_text(format!("目标进程：{}", wb.proc_name));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            if pet_ghost_button(
                                                ui,
                                                "取消",
                                                Some(glass.text_mid),
                                                10.2,
                                                &glass,
                                            )
                                            .clicked()
                                            {
                                                cancel_writeback_now = true;
                                            }
                                            if pet_glass_accent_pill(
                                                ui,
                                                "确认写入",
                                                tp.accent_secondary,
                                                !self.writeback_busy,
                                            )
                                            .on_hover_text(
                                                "复检前台焦点与安全边界后单次粘贴（绝不自动按回车提交）",
                                            )
                                            .clicked()
                                            {
                                                confirm_writeback_now = true;
                                            }
                                        });
                                    });
                                    ui.label(
                                        RichText::new(wb.preview.as_str())
                                            .size(10.2)
                                            .color(glass.text_mid),
                                    );
                                    if wb.multiline_ide_warn {
                                        ui.label(
                                            RichText::new("注意：多行内容请确认光标位于编辑器而非内置终端")
                                                .size(9.8)
                                                .color(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                        );
                                    }
                                });
                        }

                        // Phase 2：0-Token 多模态附件条
                        if !self.staging_tray.is_empty() {
                            render_staging_tray_bar(
                                ui,
                                tp,
                                &glass,
                                &self.staging_tray,
                                "pet_wing_staging_tray_scroll",
                                &mut remove_staged_idx,
                                &mut clear_staging_now,
                            );
                        }

                        // 一体化磨砂输入胶囊：顶行通栏无边框输入框 + 底行微工具栏（语音 · 选区 · 截屏 | 发送）
                        let popup_act = render_at_command_panel(
                            ui,
                            &self.input_text,
                            &self.bus_commands,
                            self.companion_prefs.bus.enabled,
                            &mut self.at_menu_state,
                            &glass,
                            tp,
                            "pet_wing_exp_at_menu_scroll",
                        );
                        if !matches!(popup_act, AtCommandMenuAction::None) {
                            at_menu_action = popup_act;
                        }
                        let input_id = ui.make_persistent_id("pet_wing_main_input");
                        let input_focused = sub_ctx.memory(|m| m.has_focus(input_id));
                        let composer_stroke = if input_focused {
                            Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 148))
                        } else {
                            Stroke::new(1.0_f32, glass.rim_hairline)
                        };
                        Frame::NONE
                            .fill(glass.surface_well)
                            .stroke(composer_stroke)
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 5.0;
                                    let resp = ui.add_sized(
                                        vec2(ui.available_width().max(160.0), 22.0),
                                        egui::TextEdit::singleline(&mut self.input_text)
                                            .id(input_id)
                                            .frame(false)
                                            .text_color(glass.text_hi),
                                    );
                                    if self.input_focus_pending {
                                        resp.request_focus();
                                        move_text_edit_cursor_to_end(
                                            sub_ctx,
                                            input_id,
                                            &self.input_text,
                                        );
                                        self.input_focus_pending = false;
                                    }
                                    if !self.win_ctrl.input_open
                                        && (resp.clicked() || resp.gained_focus())
                                    {
                                        upgrade_to_open_input = true;
                                    }
                                    if resp.changed() || resp.clicked() {
                                        self.win_ctrl.touch_input_activity();
                                    }
                                    let enter_hit =
                                        resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        let voice_lbl = if self.ptt.is_recording() {
                                            "结束说话"
                                        } else {
                                            "语音"
                                        };
                                        let voice_fg = if self.ptt.is_recording() {
                                            Some(palette::SOFT_RED)
                                        } else {
                                            Some(glass.text_mid)
                                        };
                                        if pet_ghost_button(ui, voice_lbl, voice_fg, 10.4, &glass)
                                            .on_hover_text(format!(
                                                "语音输入（也可按 {} 说话）",
                                                self.ptt.hotkey.label_zh()
                                            ))
                                            .clicked()
                                        {
                                            self.win_ctrl.touch_input_activity();
                                            if self.ptt.is_recording() {
                                                if let Some(ev) = self.ptt.stop_manual() {
                                                    self.handle_ptt_event(ev);
                                                }
                                            } else if !self.ptt.transcribing {
                                                let ev = self.ptt.start_manual(Some(ctx.clone()));
                                                self.handle_ptt_event(ev);
                                            }
                                        }
                                        if ui
                                            .add_enabled_ui(!self.capture_busy, |ui| {
                                                pet_ghost_button(
                                                    ui,
                                                    "选区",
                                                    Some(glass.text_mid),
                                                    10.4,
                                                    &glass,
                                                )
                                            })
                                            .inner
                                            .on_hover_text(format!(
                                                "读取外部窗口选中的文字（全局快捷键：{} · 隐私/支付窗自动保护）",
                                                self.hotkeys.capture_selection.label_zh()
                                            ))
                                            .clicked()
                                        {
                                            self.win_ctrl.touch_input_activity();
                                            upgrade_to_open_input = true;
                                            capture_selection_now = true;
                                        }
                                        if ui
                                            .add_enabled_ui(!self.capture_busy, |ui| {
                                                pet_ghost_button(
                                                    ui,
                                                    "截屏",
                                                    Some(glass.text_mid),
                                                    10.4,
                                                    &glass,
                                                )
                                            })
                                            .inner
                                            .on_hover_text(format!(
                                                "截取外部窗口画面（全局快捷键：{} · 隐私/支付窗自动保护）",
                                                self.hotkeys.capture_screenshot.label_zh()
                                            ))
                                            .clicked()
                                        {
                                            self.win_ctrl.touch_input_activity();
                                            upgrade_to_open_input = true;
                                            capture_screenshot_now = true;
                                        }

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if self.streaming {
                                                if pet_glass_accent_pill(
                                                    ui,
                                                    "停止",
                                                    palette::SOFT_RED,
                                                    true,
                                                )
                                                .clicked()
                                                {
                                                    abort_now = true;
                                                }
                                            } else {
                                                let can_send = !self.input_text.trim().is_empty()
                                                    || !self.staging_tray.is_empty();
                                                let clicked = pet_glass_accent_pill(
                                                    ui,
                                                    "发送",
                                                    glass.accent_glass,
                                                    true,
                                                )
                                                .clicked();
                                                if (enter_hit || clicked) && can_send {
                                                    send_msg =
                                                        Some(self.input_text.trim().to_string());
                                                }
                                            }
                                        });
                                    });
                                });
                            });

                        if let Some((hint, ok, until)) = &self.status_hint {
                            if Instant::now() <= *until {
                                ui.label(
                                    RichText::new(hint)
                                        .size(10.0)
                                        .color(if *ok {
                                            glass.text_mid
                                        } else {
                                            palette::SOFT_RED
                                        }),
                                );
                            }
                        }
                    });
                    if !is_route_b && (self.soft_modal_anim <= 0.01 || self.soft_modal_anim >= 0.99)
                    {
                        captured_companion_h = Some(
                            main_vert.response.rect.height()
                                + panel_margin.top as f32
                                + panel_margin.bottom as f32
                                + 6.0,
                        );
                    }

                    // 自由外角 / 自由外边拖拽缩放握把（贴合锚定方向 1:1 跟手缩放，绝不跳动）
                    let full = sub_ctx.screen_rect();
                    if is_route_b {
                        let corner_sz = 16.0_f32;
                        let (grip_rect, cursor_icon) = if grow_left {
                            (
                                Rect::from_min_size(full.min, vec2(corner_sz, corner_sz)),
                                CursorIcon::ResizeNwSe,
                            )
                        } else {
                            (
                                Rect::from_min_size(
                                    pos2(full.right() - corner_sz, full.top()),
                                    vec2(corner_sz, corner_sz),
                                ),
                                CursorIcon::ResizeNeSw,
                            )
                        };
                        let grip_resp = ui
                            .interact(
                                grip_rect,
                                ui.make_persistent_id("pet_wing_focus_corner_grip"),
                                Sense::drag(),
                            )
                            .on_hover_cursor(cursor_icon)
                            .on_hover_text("拖动此角自由调整专注会话窗口大小");
                        let stroke_a = if grip_resp.hovered() || self.wing_resize_anchor.is_some() {
                            120
                        } else {
                            52
                        };
                        let grip_stroke = Stroke::new(1.1_f32, glass_rgba(255, 255, 255, stroke_a));
                        if grow_left {
                            ui.painter().line_segment(
                                [pos2(full.left() + 4.0, full.top() + 10.0), pos2(full.left() + 10.0, full.top() + 4.0)],
                                grip_stroke,
                            );
                            ui.painter().line_segment(
                                [pos2(full.left() + 4.0, full.top() + 6.0), pos2(full.left() + 6.0, full.top() + 4.0)],
                                grip_stroke,
                            );
                        } else {
                            ui.painter().line_segment(
                                [pos2(full.right() - 4.0, full.top() + 10.0), pos2(full.right() - 10.0, full.top() + 4.0)],
                                grip_stroke,
                            );
                            ui.painter().line_segment(
                                [pos2(full.right() - 4.0, full.top() + 6.0), pos2(full.right() - 6.0, full.top() + 4.0)],
                                grip_stroke,
                            );
                        }
                        if grip_resp.drag_started() {
                            start_wing_resize = Some(true);
                        }
                    } else {
                        let grip_rect = if grow_left {
                            Rect::from_min_max(full.min, pos2(full.left() + 6.0, full.max.y))
                        } else {
                            Rect::from_min_max(pos2(full.right() - 6.0, full.min.y), full.max)
                        };
                        let grip_resp = ui
                            .interact(
                                grip_rect,
                                ui.make_persistent_id("pet_wing_companion_expanded_width_grip"),
                                Sense::drag(),
                            )
                            .on_hover_cursor(CursorIcon::ResizeHorizontal)
                            .on_hover_text("左右拖动调整侧翼宽度");
                        if grip_resp.drag_started() {
                            start_wing_resize = Some(false);
                        }
                    }
                });
        });

        if let Some(ch) = captured_companion_h {
            let clamped = ch.ceil().clamp(52.0, 720.0);
            let changed = self
                .measured_companion_wing_h
                .map(|prev| (prev - clamped).abs() > 1.5)
                .unwrap_or(true);
            if changed {
                self.measured_companion_wing_h = Some(clamped);
                if clamped > wing_h + 1.0 {
                    ctx.request_repaint();
                }
            }
        }
        if pick_focus_bg_now {
            self.spawn_pick_focus_bg_dialog(ctx);
        }
        if let Some(is_route_b_drag) = start_wing_resize {
            if let Some(cpx) = Win32PetWindowBridge::live_cursor_pos_px() {
                let start_size = if is_route_b_drag {
                    self.focus_wing_size
                } else {
                    [self.companion_wing_width, wing_h]
                };
                self.wing_resize_anchor = Some(WingResizeDrag {
                    start_cursor_px: cpx,
                    start_size_dp: start_size,
                    is_route_b: is_route_b_drag,
                    grow_left,
                });
                self.win_ctrl.touch_input_activity();
            }
        }
        if close_soft_modal_now {
            self.close_soft_takeover_modal();
        }
        if let Some((expand, tid, wsid)) = toggle_soft_modal {
            if expand {
                self.open_soft_takeover_modal(tid, wsid);
            } else {
                self.soft_modal_expanded = false;
                self.win_ctrl.modal_pinned = false;
                self.api.set_companion_brain_mode(
                    self.brain_mode.code().to_string(),
                    self.bound_session_id.clone(),
                    Some(false),
                );
            }
        }
        if let Some((next_mode, bound_sid)) = switch_brain_to {
            self.switch_brain_mode(next_mode, bound_sid);
        }
        if refresh_sessions_now {
            self.api.fetch_sessions();
            if let Some(ref bsid) = self.bound_session_id {
                self.api.fetch_session_frames(bsid.clone(), 40);
            }
            self.set_hint("正在刷新会话列表与聊天记录...", true);
        }
        if let Some(tid) = abort_delegated_id {
            self.api.abort_delegated_task(tid, true);
        }
        if replace_queued_now {
            if let (Some(fg_sid), Some((raw_input, emo, reply))) = (
                self.session_id.clone(),
                self.last_user_input_for_replace.clone(),
            ) {
                self.api
                    .replace_queued_delegated_task(fg_sid, raw_input, emo, reply);
            } else {
                self.set_hint("暂无可用于替换排队的输入内容", false);
            }
        }
        if abort_worker_followup {
            if let Some(wsid) = self.soft_modal_worker_sid.clone() {
                self.api
                    .abort_turn(wsid, Some("pet_worker_followup_stop".to_string()));
            }
            self.worker_streaming = false;
            self.active_stream_target = ActiveStreamTarget::Foreground;
        }
        if let Some(q) = send_worker_followup {
            self.submit_worker_followup(q);
        }

        if !wing_dropped_files.is_empty() {
            self.handle_egui_dropped_files(ctx, wing_dropped_files);
        }
        if let Some(idx) = remove_staged_idx {
            let _ = self.staging_tray.remove(idx);
            self.win_ctrl.staging_pinned = !self.staging_tray.is_empty();
            if self.staging_tray.is_empty() {
                self.set_hint("已清空暂存槽（0 Token）", true);
            }
        }
        if clear_staging_now {
            self.staging_tray.clear();
            self.win_ctrl.staging_pinned = false;
            self.set_hint("已清空暂存槽（0 Token）", true);
        }
        if capture_selection_now {
            self.spawn_capture_selection(ctx);
        }
        if capture_screenshot_now {
            self.spawn_capture_screenshot(ctx);
        }
        if let Some(body) = copy_reply_body {
            if body.trim().is_empty() {
                self.set_hint("当前暂无可复制的正文内容", false);
            } else {
                match copy_text_to_clipboard(&body) {
                    Ok(()) => self.set_hint("已复制正文到剪贴板", true),
                    Err(e) => self.set_hint(format!("复制失败：{e}"), false),
                }
            }
        }
        if let Some(body) = save_reply_body {
            self.spawn_save_reply_dialog(ctx, body);
        }
        if let Some(body) = writeback_reply_body {
            self.spawn_writeback_probe(ctx, body);
        }
        if cancel_writeback_now {
            self.pending_writeback = None;
            self.set_hint("已取消写回原窗", true);
        } else if confirm_writeback_now {
            self.confirm_pending_writeback(ctx);
        }

        if close_input_now {
            self.pending_writeback = None;
            self.wing_tools_expanded = false;
            self.win_ctrl.settings_open = false;
            self.sync_soft_modal_collapsed();
            self.win_ctrl.close_input();
            self.win_ctrl.staging_pinned = false;
            self.input_focus_pending = false;
            self.input_wing_focus_attempts_left = 0;
        } else if upgrade_to_open_input {
            self.win_ctrl.open_input();
            self.win_ctrl.staging_pinned = self.win_ctrl.input_open && !self.staging_tray.is_empty();
            self.input_focus_pending = true;
            self.input_wing_focus_attempts_left = 2;
        }
        if abort_now {
            let sid_opt = match self.brain_mode {
                BrainModeKind::RouteA => self.session_id.clone(),
                BrainModeKind::RouteB => self.bound_session_id.clone(),
            };
            if let Some(sid) = sid_opt {
                self.api.abort_turn(sid, Some("pet_user_stop".to_string()));
            }
            self.streaming = false;
        }
        match at_menu_action {
            AtCommandMenuAction::FillArgs(filled) => {
                self.input_text = filled.clone();
                self.input_focus_pending = true;
                self.at_menu_state = AtCommandMenuState::default();
                // 延迟到下一帧渲染时将光标落至末尾，同时清除本帧误触发的 send_msg
                send_msg = None;
                ctx.request_repaint();
            }
            AtCommandMenuAction::Execute {
                command,
                args,
                raw_text,
            } => {
                send_msg = None;
                self.invoke_at_bus_command(command, args, raw_text);
                self.input_text.clear();
            }
            AtCommandMenuAction::None => {}
        }
        if let Some(msg) = send_msg {
            if self.submit_user_message(msg) {
                self.input_text.clear();
            }
        }

        let effective_visible = visible && !close_input_now && self.win_ctrl.should_show_dock();
        if effective_visible && self.input_wing_focus_attempts_left > 0 {
            let hwnd_bound = self.win_bridge.has_input_wing_hwnd();
            let _ = consume_input_wing_focus_attempt(
                &mut self.input_wing_focus_attempts_left,
                hwnd_bound,
                || self.win_bridge.show_and_focus_input_wing(),
            );
            if !hwnd_bound {
                self.win_bridge.set_input_wing_visible_noactivate(true);
            }
        } else {
            self.win_bridge
                .set_input_wing_visible_noactivate(effective_visible);
        }
    }

    fn render_settings_window(
        &mut self,
        ctx: &egui::Context,
        cancel_consumed_this_frame: bool,
        quit_out: &mut bool,
    ) {
        if !self.win_ctrl.settings_open {
            return;
        }
        let tp = active_palette();
        let cur_theme = active_theme();
        let glass = PetGlassTokens::for_theme(cur_theme, false);
        let mut open = self.win_ctrl.settings_open;
        let mut quit_from_settings = false;
        let mut switch_theme_to: Option<ThemeId> = None;
        let mut preview_action: Option<&'static str> = None;
        let mut save_persona_now = false;
        let mut save_backend_prefs_now = false;
        let mut save_backend_asr_key: Option<String> = None;
        let mut save_local_prefs_now = false;
        let mut refresh_mics_now = false;
        let mut toggle_monitor_now = false;
        let mut restart_monitor_now = false;
        let mut start_record_slot: Option<PetHotkeySlot> = None;
        let mut stop_record_now = false;
        let mut clear_hotkey_slot: Option<PetHotkeySlot> = None;
        let mut reset_all_hotkeys_now = false;
        let mut reprobe_tts_now = false;
        let mut test_tts_now = false;
        let mut stop_tts_now = false;
        let mut trigger_watch_test_now = false;
        let mut trigger_desktop_test_now = false;
        let mut pick_focus_bg_from_settings = false;
        let mut clear_focus_bg_from_settings = false;

        let viewport_id = ViewportId::from_hash_of("agent_soul_pet_settings_window");
        let builder = ViewportBuilder::default()
            .with_title("桌宠陪伴设定")
            .with_inner_size(vec2(480.0, 620.0))
            .with_min_inner_size(vec2(400.0, 460.0))
            .with_transparent(false)
            .with_resizable(true);

        ctx.show_viewport_immediate(viewport_id, builder, |sub_ctx, _class| {
            // 锁定独立子视口与当前主题明暗一致，防止系统主题事件冲掉控件样式
            sync_egui_theme_slot(sub_ctx, cur_theme);
            let recording_hotkey = self.hotkey_recorder.is_recording();
            if sub_ctx.input(|i| i.viewport().close_requested())
                || (!cancel_consumed_this_frame
                    && !recording_hotkey
                    && sub_ctx.input(|i| i.key_pressed(Key::Escape)))
            {
                open = false;
            }

            egui::CentralPanel::default()
                .frame(
                    Frame::NONE
                        .fill(tp.bg_deep)
                        .inner_margin(Margin::same(16)),
                )
                .show(sub_ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("桌宠陪伴设定")
                                .size(15.5)
                                .strong()
                                .color(glass.text_hi),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if pet_ghost_button(ui, "关闭", Some(glass.text_mid), 10.8, &glass)
                                .clicked()
                            {
                                open = false;
                            }
                            if pet_ghost_button(
                                ui,
                                "退出桌宠",
                                Some(palette::SOFT_RED),
                                10.8,
                                &glass,
                            )
                            .on_hover_text("退出独立桌宠窗口（不会停止后台 Core 服务）")
                            .clicked()
                            {
                                quit_from_settings = true;
                                open = false;
                            }
                        });
                    });
                    ui.label(
                        RichText::new(
                            "仅作用于独立桌宠外观与陪伴方式，不影响主工作台配置",
                        )
                        .size(10.8)
                        .color(glass.text_dim),
                    );
                    ui.add_space(8.0);

                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        let card_w = (ui.available_width() - 4.0).max(260.0);

                        // 卡片 1：形象展示与动作试演（只读消费 Soul 资产，独立于主界面）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.label(
                                    RichText::new("形象展示与动作试演（独立于主界面）")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("桌宠主题")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    for (theme_opt, label) in [
                                        (ThemeId::YanqingObsidian, "墨曜蝶影"),
                                        (ThemeId::DeepSeekWhale, "深海鲸歌"),
                                        (ThemeId::MoonlightGlass, "星穹月光"),
                                        (ThemeId::CeladonLight, "月白青釉"),
                                    ] {
                                        if pet_choice_chip(
                                            ui,
                                            label,
                                            cur_theme == theme_opt,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                            && cur_theme != theme_opt
                                        {
                                            switch_theme_to = Some(theme_opt);
                                        }
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("桌宠大小")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut self.pet_scale, 0.60..=1.60)
                                                .step_by(0.05)
                                                .custom_formatter(|v, _| {
                                                    format!("{}%", (v * 100.0).round() as i32)
                                                }),
                                        )
                                        .on_hover_text("也可按住 Alt 并在桌宠身上滚动鼠标滚轮即时缩放")
                                        .changed()
                                    {
                                        self.pet_scale = clamp_pet_scale(self.pet_scale);
                                        save_local_prefs_now = true;
                                    }
                                    for (preset, lbl) in [
                                        (0.75_f32, "小"),
                                        (1.00_f32, "标准"),
                                        (1.25_f32, "大"),
                                        (1.50_f32, "特大"),
                                    ] {
                                        let active = (self.pet_scale - preset).abs() < 0.03;
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            active,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.pet_scale = preset;
                                            save_local_prefs_now = true;
                                        }
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("专注窗口")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    for (sz, lbl) in [
                                        ([480.0_f32, 420.0_f32], "紧凑"),
                                        ([560.0_f32, 520.0_f32], "舒适"),
                                        ([700.0_f32, 620.0_f32], "宽屏"),
                                    ] {
                                        let active = (self.focus_wing_size[0] - sz[0]).abs() < 12.0
                                            && (self.focus_wing_size[1] - sz[1]).abs() < 12.0;
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            active,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .on_hover_text("也可直接拖动专注会话窗口顶部外角自由缩放")
                                        .clicked()
                                        {
                                            self.focus_wing_size = clamp_focus_wing_size(sz);
                                            save_local_prefs_now = true;
                                        }
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{}x{}",
                                            self.focus_wing_size[0].round() as i32,
                                            self.focus_wing_size[1].round() as i32
                                        ))
                                        .size(10.4)
                                        .color(tp.text_muted),
                                    );
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("专注聊天背景")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add_enabled_ui(!self.focus_bg_picking, |ui| {
                                            pet_mini_chip_button(
                                                ui,
                                                "选择图片",
                                                tp.accent_primary,
                                                tp.bg_card,
                                            )
                                        })
                                        .inner
                                        .on_hover_text(
                                            "选择 PNG / JPG / WEBP 图片作为专注模式自定义聊天背景（等比裁剪铺满）",
                                        )
                                        .clicked()
                                    {
                                        pick_focus_bg_from_settings = true;
                                    }
                                    if self.focus_bg_image_path.is_some()
                                        && pet_mini_chip_button(
                                            ui,
                                            "清除背景",
                                            palette::SOFT_RED,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                    {
                                        clear_focus_bg_from_settings = true;
                                    }
                                    if let Some(ref p) = self.focus_bg_image_path {
                                        let fname = Path::new(p)
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or(p.as_str());
                                        ui.label(
                                            RichText::new(truncate_chars(fname, 24))
                                                .size(10.4)
                                                .color(tp.text_muted),
                                        );
                                    }
                                });
                                if self.focus_bg_image_path.is_some() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("背景显影")
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut self.focus_bg_opacity,
                                                    0.10..=0.90,
                                                )
                                                .step_by(0.02)
                                                .custom_formatter(|v, _| {
                                                    format!("{}%", (v * 100.0).round() as i32)
                                                }),
                                            )
                                            .changed()
                                        {
                                            save_local_prefs_now = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("文字暗化")
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        if ui
                                            .add(
                                                egui::Slider::new(
                                                    &mut self.focus_bg_dim,
                                                    0.15..=0.80,
                                                )
                                                .step_by(0.02)
                                                .custom_formatter(|v, _| {
                                                    format!("{}%", (v * 100.0).round() as i32)
                                                }),
                                            )
                                            .on_hover_text("在背景图和聊天气泡之间叠加烟熏护眼暗膜，确保亮色壁纸下文字依然锐利清晰")
                                            .changed()
                                        {
                                            save_local_prefs_now = true;
                                        }
                                    });
                                }

                                let avatar_summary = if self.live2d_state.available_avatars.is_empty()
                                {
                                    "当前已装载模型资产：等待 Core 同步（模型导入与管理请在 Soul 主界面操作）"
                                        .to_string()
                                } else {
                                    let names: Vec<String> = self
                                        .live2d_state
                                        .available_avatars
                                        .iter()
                                        .map(|a| {
                                            if a.name.trim().is_empty() {
                                                a.id.clone()
                                            } else {
                                                a.name.clone()
                                            }
                                        })
                                        .collect();
                                    format!(
                                        "Soul 资产库（{} 个）：{} · 增删模型请在主界面操作",
                                        names.len(),
                                        names.join(" / ")
                                    )
                                };
                                ui.label(
                                    RichText::new(avatar_summary)
                                        .size(10.8)
                                        .color(tp.text_muted),
                                );

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("动作试演")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    for (key, lbl) in [
                                        ("idle", "站姿"),
                                        ("happy", "开心"),
                                        ("think", "思考"),
                                        ("alert", "惊叹"),
                                        ("butterfly", "蝶舞"),
                                        ("sleepy", "困倦"),
                                    ] {
                                        if pet_mini_chip_button(
                                            ui,
                                            lbl,
                                            tp.accent_primary,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            preview_action = Some(key);
                                        }
                                    }
                                });
                            });

                        // 卡片 2：桌宠独立人格设定（默认不沿用主会话）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.label(
                                    RichText::new("桌宠独立人格（默认不沿用主会话）")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                ui.horizontal(|ui| {
                                    let is_custom =
                                        self.companion_prefs.persona_mode != "inherit-main";
                                    if pet_choice_chip(
                                        ui,
                                        "自定义人格",
                                        is_custom,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.companion_prefs.persona_mode = "custom".to_string();
                                        save_backend_prefs_now = true;
                                    }
                                    if pet_choice_chip(
                                        ui,
                                        "继承主会话",
                                        !is_custom,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.companion_prefs.persona_mode =
                                            "inherit-main".to_string();
                                        save_backend_prefs_now = true;
                                    }
                                });

                                if self.companion_prefs.persona_mode != "inherit-main" {
                                    ui.add(
                                        egui::TextEdit::multiline(&mut self.persona_draft)
                                            .desired_rows(5)
                                            .desired_width(f32::INFINITY)
                                            .hint_text(
                                                "写几句桌宠身份、称呼和语气（留空使用极简默认）...",
                                            ),
                                    );
                                    ui.horizontal(|ui| {
                                        let chars = self.persona_draft.chars().count();
                                        ui.label(
                                            RichText::new(format!("{chars} 字"))
                                                .size(10.8)
                                                .color(tp.text_muted),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let btn_lbl = if self.persona_saving {
                                                    "保存中..."
                                                } else {
                                                    "保存人格"
                                                };
                                                if ui
                                                    .add_enabled(
                                                        !self.persona_saving,
                                                        egui::Button::new(
                                                            RichText::new(btn_lbl)
                                                                .size(11.2)
                                                                .color(tp.text_primary),
                                                        )
                                                        .fill(tp.bg_card)
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            palette::with_alpha(
                                                                tp.accent_primary,
                                                                170,
                                                            ),
                                                        ))
                                                        .corner_radius(CornerRadius::same(7)),
                                                    )
                                                    .clicked()
                                                {
                                                    save_persona_now = true;
                                                }
                                            },
                                        );
                                    });
                                }
                            });

                        // 卡片 3：v41f 陪伴回复与工具隔离策略
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.label(
                                    RichText::new("陪伴回复策略")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("长度档位")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    for (id, label) in [
                                        ("compact", "极简"),
                                        ("normal", "日常"),
                                        ("free", "舒展"),
                                    ] {
                                        let selected = self.companion_prefs.length_preset == id
                                            || (id == "normal"
                                                && self.companion_prefs.length_preset.is_empty());
                                        if pet_choice_chip(
                                            ui,
                                            label,
                                            selected,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.companion_prefs.length_preset = id.to_string();
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                });

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("工具策略")
                                            .size(11.5)
                                            .color(tp.text_secondary),
                                    );
                                    let cur_tp = if self.companion_prefs.tool_policy.trim().is_empty()
                                    {
                                        "delegate-only".to_string()
                                    } else {
                                        self.companion_prefs.tool_policy.clone()
                                    };
                                    for (id, lbl) in [
                                        ("delegate-only", "自动委派"),
                                        ("none", "纯聊"),
                                        ("memory-readonly", "只读记忆"),
                                    ] {
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            cur_tp.as_str() == id,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.companion_prefs.tool_policy = id.to_string();
                                            self.companion_prefs.tool_policy_explicit = true;
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                });

                                if ui
                                    .checkbox(
                                        &mut self.companion_prefs.enable_mood,
                                        RichText::new("轻量心情联动")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .changed()
                                {
                                    save_backend_prefs_now = true;
                                }
                            });

                        // 卡片 4：自主虚化穿透与桌面保护
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.label(
                                    RichText::new("自主虚化与桌面交互")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                if ui
                                    .checkbox(
                                        &mut self.win_ctrl.auto_avoid_cursor,
                                        RichText::new("自动避让虚化")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .on_hover_text(
                                        "鼠标移入自动虚化并穿透点击；按住 Alt 移入可临时实化互动",
                                    )
                                    .changed()
                                {
                                    save_local_prefs_now = true;
                                }
                                if ui
                                    .checkbox(
                                        &mut self.win_ctrl.hide_on_fullscreen,
                                        RichText::new("全屏应用时自动隐藏让位")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .on_hover_text("默认不隐藏；开启后全屏看视频或打游戏时自动隐身降频，退出全屏恢复")
                                    .changed()
                                {
                                    save_local_prefs_now = true;
                                }
                                if ui
                                    .checkbox(
                                        &mut self.pet_prefs.writeback_enabled,
                                        RichText::new("启用受控输出写回（默认关闭 · 二次确认）")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .on_hover_text("开启后在回复操作条显示「写回原窗」，每次需预览目标窗口并二次确认；硬拦截隐私窗口与命令终端，且绝不自动按回车提交")
                                    .changed()
                                {
                                    if !self.pet_prefs.writeback_enabled {
                                        self.pending_writeback = None;
                                    }
                                    save_local_prefs_now = true;
                                }
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("静息透明")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add(egui::Slider::new(
                                            &mut self.win_ctrl.idle_opacity,
                                            0.40..=1.0,
                                        ))
                                        .changed()
                                    {
                                        save_local_prefs_now = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("虚化透明")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add(egui::Slider::new(
                                            &mut self.win_ctrl.ghost_opacity,
                                            0.12..=0.50,
                                        ))
                                        .changed()
                                    {
                                        save_local_prefs_now = true;
                                    }
                                });
                                ui.label(
                                    RichText::new(format!(
                                        "呼出/收起打字：{} · 拖拽/摸头：按住 {} 移入 · 托盘右键可开菜单",
                                        self.hotkeys.toggle_input.label_zh(),
                                        self.hotkeys.hold_interact.label_zh()
                                    ))
                                    .size(10.5)
                                    .color(tp.text_muted),
                                );
                            });

                        // 卡片 5：语音按键输入、麦克风增强与实时试麦调试
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.label(
                                    RichText::new("语音按键输入与麦克风调试 (PTT · 耳机优先抗噪)")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );

                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.ptt.enabled,
                                            RichText::new("启用按键说话")
                                                .size(11.5)
                                                .color(tp.text_primary),
                                        )
                                        .changed()
                                    {
                                        save_local_prefs_now = true;
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "当前按键：{}（可在下方热键区修改）",
                                            self.hotkeys.ptt.label_zh()
                                        ))
                                        .size(10.5)
                                        .color(tp.text_muted),
                                    );
                                });

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("触发方式")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let is_hold = matches!(
                                        self.ptt.trigger_mode,
                                        VoiceTriggerMode::PushToTalkHold
                                    );
                                    if pet_choice_chip(
                                        ui,
                                        "按住说话",
                                        is_hold,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.ptt.trigger_mode = VoiceTriggerMode::PushToTalkHold;
                                        save_local_prefs_now = true;
                                    }
                                    if pet_choice_chip(
                                        ui,
                                        "按键开关",
                                        !is_hold,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.ptt.trigger_mode = VoiceTriggerMode::PushToTalkToggle;
                                        save_local_prefs_now = true;
                                    }
                                });

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("识别后")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    if pet_choice_chip(
                                        ui,
                                        "自动发送",
                                        self.ptt.auto_send,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.ptt.auto_send = true;
                                        save_local_prefs_now = true;
                                    }
                                    if pet_choice_chip(
                                        ui,
                                        "填入确认",
                                        !self.ptt.auto_send,
                                        tp.accent_primary,
                                        tp.bg_card,
                                        tp.text_secondary,
                                    )
                                    .clicked()
                                    {
                                        self.ptt.auto_send = false;
                                        save_local_prefs_now = true;
                                    }
                                });

                                // 麦克风设备选择 + 刷新
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("麦克风")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let cur_dev_label = self
                                        .ptt
                                        .device_name
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or("系统默认");
                                    egui::ComboBox::from_id_salt("pet_ptt_mic_combo")
                                        .selected_text(cur_dev_label)
                                        .width(230.0)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    self.ptt.device_name.is_none(),
                                                    "系统默认",
                                                )
                                                .clicked()
                                            {
                                                self.ptt.device_name = None;
                                                save_local_prefs_now = true;
                                                restart_monitor_now = true;
                                            }
                                            let devs: Vec<String> = self
                                                .ptt
                                                .devices()
                                                .iter()
                                                .map(|d| d.name.clone())
                                                .collect();
                                            for name in devs {
                                                let selected =
                                                    self.ptt.device_name.as_deref() == Some(name.as_str());
                                                if ui.selectable_label(selected, &name).clicked() {
                                                    self.ptt.device_name = Some(name);
                                                    save_local_prefs_now = true;
                                                    restart_monitor_now = true;
                                                }
                                            }
                                        });
                                    if pet_mini_chip_button(ui, "刷新", tp.accent_primary, tp.bg_card)
                                        .clicked()
                                    {
                                        refresh_mics_now = true;
                                    }
                                });

                                // 麦克风软件增强（1.0x ~ 8.0x, 0 ~ +18.1 dB）+ C1 软限幅防爆音
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("麦克风增强")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.ptt.mic_gain,
                                                MIC_GAIN_MIN..=MIC_GAIN_MAX,
                                            )
                                            .step_by(0.1)
                                            .max_decimals(1)
                                            .suffix("x"),
                                        )
                                        .on_hover_text(
                                            "软件放大麦克风拾音（带软限幅防破音）；轻声耳麦建议 2.0x ~ 5.0x",
                                        )
                                        .changed()
                                    {
                                        self.ptt.sync_mic_gain_atomic();
                                        save_local_prefs_now = true;
                                    }
                                    let db = mic_gain_to_db(self.ptt.mic_gain);
                                    ui.label(
                                        RichText::new(format!("+{db:.1} dB"))
                                            .size(10.5)
                                            .color(tp.text_muted),
                                    );
                                });

                                // 实时试麦按钮 + 原始/增强双层电平表 + 门限竖标
                                ui.horizontal(|ui| {
                                    let mon_on = self.ptt.is_monitoring();
                                    let mon_lbl = if mon_on { "停止试麦" } else { "开启试麦" };
                                    let mon_fg = if mon_on {
                                        palette::SOFT_RED
                                    } else {
                                        palette::NEON_CYAN
                                    };
                                    if pet_mini_chip_button(ui, mon_lbl, mon_fg, tp.bg_card)
                                        .on_hover_text(
                                            "本地实时监测电平与门限，不发送识别；边说边拖增益滑块即可调顺手",
                                        )
                                        .clicked()
                                    {
                                        toggle_monitor_now = true;
                                    }

                                    let raw_pos = rms_to_meter_pos(self.ptt.live_raw_rms());
                                    let boosted_pos = self.ptt.live_level();
                                    let thresh_pos = rms_to_meter_pos(self.ptt.vad_threshold);
                                    let above = (mon_on || self.ptt.is_recording())
                                        && self.ptt.is_voice_above_threshold();

                                    let (bar_r, _) =
                                        ui.allocate_exact_size(vec2(178.0, 12.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        bar_r,
                                        CornerRadius::same(4),
                                        tp.bg_card,
                                    );
                                    // 增强后电平（主条：触发门限时亮绿，否则亮青）
                                    let boost_w = (bar_r.width() * boosted_pos).clamp(0.0, bar_r.width());
                                    if boost_w > 1.0 {
                                        let active_r = Rect::from_min_size(
                                            bar_r.min,
                                            vec2(boost_w, bar_r.height()),
                                        );
                                        let bar_col = if above {
                                            Color32::from_rgb(0x4A, 0xDE, 0x80)
                                        } else {
                                            palette::NEON_CYAN
                                        };
                                        ui.painter().rect_filled(
                                            active_r,
                                            CornerRadius::same(4),
                                            bar_col,
                                        );
                                    }
                                    // 原始未增强电平（下半部深蓝对比细条）
                                    let raw_w = (bar_r.width() * raw_pos).clamp(0.0, bar_r.width());
                                    if raw_w > 1.0 {
                                        let raw_r = Rect::from_min_size(
                                            pos2(bar_r.left(), bar_r.bottom() - 4.0),
                                            vec2(raw_w, 4.0),
                                        );
                                        ui.painter().rect_filled(
                                            raw_r,
                                            CornerRadius::same(2),
                                            palette::with_alpha(tp.accent_primary, 190),
                                        );
                                    }
                                    // 门限位置琥珀竖线
                                    let tx = bar_r.left() + (bar_r.width() * thresh_pos).clamp(2.0, bar_r.width() - 2.0);
                                    ui.painter().line_segment(
                                        [pos2(tx, bar_r.top() - 1.0), pos2(tx, bar_r.bottom() + 1.0)],
                                        Stroke::new(1.8_f32, palette::AMBER),
                                    );

                                    let state_txt = if self.ptt.is_recording() {
                                        format!("录音 {:.1}s", self.ptt.recording_seconds())
                                    } else if mon_on {
                                        if above {
                                            "已触发人声".to_string()
                                        } else {
                                            "试麦监听中".to_string()
                                        }
                                    } else if self.ptt.transcribing {
                                        "转写中...".to_string()
                                    } else {
                                        "点试麦调音量".to_string()
                                    };
                                    ui.label(
                                        RichText::new(state_txt).size(10.5).color(if above {
                                            Color32::from_rgb(0x4A, 0xDE, 0x80)
                                        } else {
                                            tp.text_muted
                                        }),
                                    );
                                });

                                if self.ptt.is_monitoring() {
                                    ui.label(
                                        RichText::new(format!(
                                            "实时读数：原始 {:.4} · 增强后 {:.4} · 峰值 {:.4}（竖线为门限）",
                                            self.ptt.live_raw_rms(),
                                            self.ptt.live_boosted_rms(),
                                            self.ptt.monitor_peak_boosted_rms()
                                        ))
                                        .size(10.2)
                                        .color(tp.text_muted),
                                    );
                                }

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("抗噪门限")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    if ui
                                        .add(
                                            egui::Slider::new(
                                                &mut self.ptt.vad_threshold,
                                                0.002..=0.050,
                                            )
                                            .max_decimals(3),
                                        )
                                        .on_hover_text("越低越灵敏（轻声耳机麦建议 0.003~0.012），越高越抗环境噪声")
                                        .changed()
                                    {
                                        save_local_prefs_now = true;
                                    }
                                    if let Some((rec_gain, rec_vad)) = self.ptt.suggested_mic_tuning() {
                                        if pet_mini_chip_button(
                                            ui,
                                            "自动适配",
                                            palette::NEON_CYAN,
                                            tp.bg_card,
                                        )
                                        .on_hover_text(format!(
                                            "按实测一键校准：增强 {rec_gain:.1}x · 门限 {rec_vad:.3}"
                                        ))
                                        .clicked()
                                        {
                                            self.ptt.mic_gain = rec_gain;
                                            self.ptt.vad_threshold = rec_vad;
                                            self.ptt.sync_mic_gain_atomic();
                                            save_local_prefs_now = true;
                                            self.set_hint(
                                                format!(
                                                    "已自动校准：增强 {rec_gain:.1}x · 门限 {rec_vad:.3}"
                                                ),
                                                true,
                                            );
                                        }
                                    }
                                });
                                if !self.ptt.is_monitoring() && self.ptt.last_peak_rms > 0.0 {
                                    ui.label(
                                        RichText::new(format!(
                                            "上次实测：底噪 {:.4} · 峰值 {:.4}（点「自动适配」可一键校准增益与门限）",
                                            self.ptt.last_noise_floor, self.ptt.last_peak_rms
                                        ))
                                        .size(10.2)
                                        .color(tp.text_muted),
                                    );
                                }

                                ui.separator();

                                // 后端可插拔 ASR 识别通道
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("识别引擎")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let cur_eng = if self.companion_prefs.asr.engine.is_empty() {
                                        "auto".to_string()
                                    } else {
                                        self.companion_prefs.asr.engine.clone()
                                    };
                                    for (id, lbl) in [
                                        ("auto", "自动"),
                                        ("windows-sapi", "离线识别"),
                                        ("openai-compatible", "云端兼容"),
                                        ("local-hook", "本地脚本"),
                                    ] {
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            cur_eng.as_str() == id,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.companion_prefs.asr.engine = id.to_string();
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                });

                                let eff_label = match self.asr_caps.effective_engine.as_str() {
                                    "local-hook" => "本地脚本 (companion-asr.mjs)",
                                    "openai-compatible" => "OpenAI 兼容接口",
                                    "windows-sapi" => "Windows 系统离线识别 (zh-CN)",
                                    _ => "待配置",
                                };
                                ui.label(
                                    RichText::new(format!("当前生效通道：{eff_label}"))
                                        .size(10.6)
                                        .color(palette::NEON_CYAN),
                                );

                                // OpenAI 兼容端点/模型/加密密钥配置区
                                if self.companion_prefs.asr.engine == "openai-compatible"
                                    || !self.companion_prefs.asr.endpoint.is_empty()
                                {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("接口地址")
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.companion_prefs.asr.endpoint,
                                            )
                                            .desired_width(f32::INFINITY)
                                            .hint_text("https://api.siliconflow.cn/v1/audio/transcriptions"),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("识别模型")
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.companion_prefs.asr.model,
                                            )
                                            .desired_width(f32::INFINITY)
                                            .hint_text("FunAudioLLM/SenseVoiceSmall"),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("接口密钥")
                                                .size(11.0)
                                                .color(tp.text_secondary),
                                        );
                                        let key_hint = if self.asr_caps.has_api_key {
                                            "已安全加密保存（留空保持不变）"
                                        } else {
                                            "可选，本地服务可留空（DPAPI 加密）"
                                        };
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.asr_key_draft)
                                                .password(true)
                                                .desired_width(f32::INFINITY)
                                                .hint_text(key_hint),
                                        );
                                    });
                                    ui.horizontal(|ui| {
                                        if pet_mini_chip_button(
                                            ui,
                                            "保存语音配置",
                                            palette::NEON_CYAN,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            save_backend_prefs_now = true;
                                            if !self.asr_key_draft.trim().is_empty() {
                                                save_backend_asr_key =
                                                    Some(self.asr_key_draft.trim().to_string());
                                            }
                                        }
                                        if self.asr_caps.has_api_key
                                            && pet_mini_chip_button(
                                                ui,
                                                "清空密钥",
                                                palette::SOFT_RED,
                                                tp.bg_card,
                                            )
                                            .clicked()
                                        {
                                            save_backend_prefs_now = true;
                                            save_backend_asr_key = Some(String::new());
                                        }
                                    });
                                } else if self.companion_prefs.asr.engine == "local-hook" {
                                    ui.label(
                                        RichText::new(
                                            "将脚本放在 data/companion-asr.mjs（兼容 Aurabot asr.mjs 约定），改完即时生效",
                                        )
                                        .size(10.5)
                                        .color(tp.text_muted),
                                    );
                                }
                            });

                        // 卡片 6：全部交互热键自由自定义（录制器 + 冲突检测 + 实时热生效）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("全部交互热键自定义")
                                            .size(12.5)
                                            .strong()
                                            .color(tp.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pet_mini_chip_button(
                                            ui,
                                            "恢复默认热键",
                                            tp.text_secondary,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            reset_all_hotkeys_now = true;
                                        }
                                    });
                                });

                                ui.label(
                                    RichText::new(
                                        "点「录制」后直接按键盘、组合键或鼠标侧键；绑单修饰键（如右 Ctrl / Alt）请按下后松开；改完即时生效",
                                    )
                                    .size(10.3)
                                    .color(tp.text_muted),
                                );

                                for slot in PetHotkeySlot::ALL {
                                    let binding = self.hotkeys.get(slot);
                                    let is_rec = self.hotkey_recorder.active_slot == Some(slot);
                                    let conflict = self.hotkeys.slot_has_conflict(slot);
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            vec2(126.0, 22.0),
                                            egui::Label::new(
                                                RichText::new(slot.label_zh())
                                                    .size(11.2)
                                                    .color(tp.text_secondary),
                                            ),
                                        );
                                        let badge_txt = if is_rec {
                                            "请按下目标键...".to_string()
                                        } else {
                                            binding.label_zh()
                                        };
                                        let badge_col = if is_rec {
                                            palette::NEON_CYAN
                                        } else if conflict.is_some() {
                                            palette::AMBER
                                        } else if binding.is_empty() {
                                            tp.text_muted
                                        } else {
                                            tp.text_primary
                                        };
                                        let badge_stroke = if is_rec {
                                            palette::NEON_CYAN
                                        } else if conflict.is_some() {
                                            palette::AMBER
                                        } else {
                                            palette::with_alpha(tp.border_glass, 160)
                                        };
                                        let badge_resp = Frame::NONE
                                            .fill(tp.bg_card)
                                            .stroke(Stroke::new(1.0_f32, badge_stroke))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(8, 3))
                                            .show(ui, |ui| {
                                                ui.set_min_width(126.0);
                                                ui.label(
                                                    RichText::new(badge_txt)
                                                        .size(11.0)
                                                        .color(badge_col),
                                                );
                                            })
                                            .response;
                                        if let Some(other) = conflict {
                                            badge_resp.on_hover_text(format!(
                                                "与「{}」热键冲突，建议修改其中一个",
                                                other.label_zh()
                                            ));
                                        }

                                        if is_rec {
                                            if pet_mini_chip_button(
                                                ui,
                                                "取消录制",
                                                palette::SOFT_RED,
                                                tp.bg_card,
                                            )
                                            .clicked()
                                            {
                                                stop_record_now = true;
                                            }
                                        } else if pet_mini_chip_button(
                                            ui,
                                            "录制",
                                            tp.accent_primary,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            start_record_slot = Some(slot);
                                        }

                                        if slot.allow_empty()
                                            && !binding.is_empty()
                                            && !is_rec
                                            && pet_mini_chip_button(
                                                ui,
                                                "清空",
                                                tp.text_muted,
                                                tp.bg_card,
                                            )
                                            .clicked()
                                        {
                                            clear_hotkey_slot = Some(slot);
                                        }
                                    });
                                }

                                let conflicts = self.hotkeys.detect_conflicts();
                                if !conflicts.is_empty() {
                                    let desc: Vec<String> = conflicts
                                        .iter()
                                        .map(|(a, b)| {
                                            format!("「{}」与「{}」", a.label_zh(), b.label_zh())
                                        })
                                        .collect();
                                    ui.label(
                                        RichText::new(format!(
                                            "检测到热键冲突：{}，请重新录制避免误触",
                                            desc.join("、")
                                        ))
                                        .size(10.5)
                                        .color(palette::AMBER),
                                    );
                                }
                                if let Some(note) = &self.hotkey_fallback_note {
                                    ui.label(
                                        RichText::new(note)
                                            .size(10.3)
                                            .color(palette::AMBER),
                                    );
                                }
                            });

                        // 卡片 7：语音输出（严格复用 Soul 官方 /api/notify/tts，不另建独立通道）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("语音输出（复用 Soul 官方语音接口）")
                                            .size(12.5)
                                            .strong()
                                            .color(tp.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if pet_mini_chip_button(
                                            ui,
                                            "重新检测",
                                            tp.accent_primary,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            reprobe_tts_now = true;
                                        }
                                    });
                                });

                                let cap_ok = self.tts.capability.is_available();
                                ui.label(
                                    RichText::new(self.tts.capability.summary_zh())
                                        .size(10.6)
                                        .color(if cap_ok {
                                            palette::NEON_CYAN
                                        } else {
                                            palette::AMBER
                                        }),
                                );

                                if ui
                                    .checkbox(
                                        &mut self.tts.enabled,
                                        RichText::new("回复时语音播报")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .on_hover_text(
                                        "仅调用 Soul 内核 /api/notify/tts，音色与引擎沿用主设置；内核未提供接口时自动静默",
                                    )
                                    .changed()
                                {
                                    save_local_prefs_now = true;
                                    if !self.tts.enabled {
                                        stop_tts_now = true;
                                    }
                                }

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("播报音量")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let mut vol = self.tts.volume;
                                    if ui
                                        .add(egui::Slider::new(&mut vol, 0..=100).suffix("%"))
                                        .changed()
                                    {
                                        self.tts.volume = vol;
                                        save_local_prefs_now = true;
                                    }
                                });

                                ui.horizontal(|ui| {
                                    if cap_ok {
                                        if pet_mini_chip_button(
                                            ui,
                                            "试播一句",
                                            palette::NEON_CYAN,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            test_tts_now = true;
                                        }
                                        if self.tts.is_playing() || self.tts.synthesizing {
                                            if pet_mini_chip_button(
                                                ui,
                                                "停止播报",
                                                palette::SOFT_RED,
                                                tp.bg_card,
                                            )
                                            .clicked()
                                            {
                                                stop_tts_now = true;
                                            }
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new(
                                                "已预留官方对接，待 Soul 内核启用 /api/notify/tts 后自动生效",
                                            )
                                            .size(10.3)
                                            .color(tp.text_muted),
                                        );
                                    }
                                });
                            });

                        // 卡片 8：多会话状态监听与 LLM 主动提醒
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("多会话状态监听与主动提醒")
                                            .size(12.5)
                                            .strong()
                                            .color(tp.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let test_lbl = if self.watch_testing {
                                            "试测中..."
                                        } else {
                                            "试测提醒"
                                        };
                                        if ui
                                            .add_enabled(
                                                !self.watch_testing,
                                                egui::Button::new(
                                                    RichText::new(test_lbl)
                                                        .size(10.5)
                                                        .color(palette::NEON_CYAN),
                                                )
                                                .fill(tp.bg_card)
                                                .stroke(Stroke::new(
                                                    1.0_f32,
                                                    palette::with_alpha(palette::NEON_CYAN, 110),
                                                ))
                                                .corner_radius(CornerRadius::same(6))
                                                .min_size(vec2(0.0, 19.0)),
                                            )
                                            .on_hover_text(
                                                "发送一条模拟多会话等待回答事件，验证 LLM 自主决策与桌宠气泡提醒",
                                            )
                                            .clicked()
                                        {
                                            trigger_watch_test_now = true;
                                        }
                                    });
                                });

                                if ui
                                    .checkbox(
                                        &mut self.companion_prefs.watch.enabled,
                                        RichText::new("启用会话状态监听")
                                            .size(11.5)
                                            .color(tp.text_primary),
                                    )
                                    .on_hover_text(
                                        "按会话 ID 独立追踪多会话状态，自动排除桌宠自身会话防止套娃",
                                    )
                                    .changed()
                                {
                                    save_backend_prefs_now = true;
                                }

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("LLM 提醒频率")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let cur_mode = if self.companion_prefs.watch.llm_mode.is_empty()
                                    {
                                        "low".to_string()
                                    } else {
                                        self.companion_prefs.watch.llm_mode.clone()
                                    };
                                    for (id, lbl) in [
                                        ("off", "纯动作"),
                                        ("low", "低频省流"),
                                        ("active", "高频陪伴"),
                                    ] {
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            cur_mode.as_str() == id,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.companion_prefs.watch.llm_mode = id.to_string();
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                });

                                let mode_note = match self.companion_prefs.watch.llm_mode.as_str() {
                                    "off" => "不调用 LLM（0 耗费），仅实时切换桌宠姿态与顶部状态胶囊",
                                    "active" => "深度思考、高频调用工具、联邦消息等过程态也会推给 LLM 自主决定是否搭话",
                                    _ => "默认省流：过程态（深度思考/高频工具）只切桌宠动作；等你回答、熔断报错、工具连错、超长思考与长任务完工才调 LLM",
                                };
                                ui.label(
                                    RichText::new(mode_note)
                                        .size(10.3)
                                        .color(tp.text_muted),
                                );

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("完工最短耗时")
                                            .size(11.0)
                                            .color(tp.text_secondary),
                                    );
                                    let mut min_s = self.companion_prefs.watch.min_turn_sec;
                                    if ui
                                        .add(egui::Slider::new(&mut min_s, 0..=120).suffix(" 秒"))
                                        .on_hover_text("短于该时长的普通对话结束后静默不吵")
                                        .changed()
                                    {
                                        self.companion_prefs.watch.min_turn_sec = min_s;
                                        save_backend_prefs_now = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("深度思考阈值")
                                            .size(11.0)
                                            .color(tp.text_secondary),
                                    );
                                    let mut dt_s = self.companion_prefs.watch.deep_think_sec;
                                    if ui
                                        .add(egui::Slider::new(&mut dt_s, 5..=90).suffix(" 秒"))
                                        .changed()
                                    {
                                        self.companion_prefs.watch.deep_think_sec = dt_s;
                                        save_backend_prefs_now = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("高频工具次数")
                                            .size(11.0)
                                            .color(tp.text_secondary),
                                    );
                                    let mut hf = self.companion_prefs.watch.high_freq_tools;
                                    if ui
                                        .add(egui::Slider::new(&mut hf, 2..=20).suffix(" 次/20s"))
                                        .changed()
                                    {
                                        self.companion_prefs.watch.high_freq_tools = hf;
                                        save_backend_prefs_now = true;
                                    }
                                });

                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.include_federation,
                                            RichText::new("监听联邦消息")
                                                .size(11.0)
                                                .color(tp.text_primary),
                                        )
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.include_subtask,
                                            RichText::new("单独提醒子任务")
                                                .size(11.0)
                                                .color(tp.text_primary),
                                        )
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                });

                                let live_summary = match self.watch_snapshot.as_ref() {
                                    Some(s) => {
                                        if let Some(f) = &s.focus {
                                            format!(
                                                "当前监听：{} 个活跃会话 · 焦点「{}」({})",
                                                s.active_count, f.title, f.phase_label
                                            )
                                        } else {
                                            "当前监听：后台会话均空闲（监听流在线）".to_string()
                                        }
                                    }
                                    None => "当前监听：等待连接监听总线...".to_string(),
                                };
                                ui.label(
                                    RichText::new(live_summary)
                                        .size(10.3)
                                        .color(palette::NEON_CYAN),
                                );
                            });

                        // 卡片 9：电脑休闲感知（宿主静默时）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 7.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("电脑休闲感知（宿主静默时）")
                                            .size(12.5)
                                            .strong()
                                            .color(tp.text_primary),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let btn_lbl = if self.desktop_testing {
                                            "试测中..."
                                        } else {
                                            "试测休闲搭话"
                                        };
                                        if ui
                                            .add_enabled(
                                                !self.desktop_testing,
                                                egui::Button::new(
                                                    RichText::new(btn_lbl)
                                                        .size(10.5)
                                                        .color(palette::NEON_CYAN),
                                                )
                                                .fill(tp.bg_card)
                                                .stroke(Stroke::new(
                                                    1.0_f32,
                                                    palette::with_alpha(palette::NEON_CYAN, 110),
                                                ))
                                                .corner_radius(CornerRadius::same(6))
                                                .min_size(vec2(0.0, 19.0)),
                                            )
                                            .on_hover_text(
                                                "立即按当前采集到的三层电脑状态（含内置 B 站纯文本解析）让桌宠试搭一句话",
                                            )
                                            .clicked()
                                        {
                                            trigger_desktop_test_now = true;
                                        }
                                    });
                                });

                                ui.label(
                                    RichText::new(
                                        "仅在全部宿主会话静默后生效，绝不挤占宿主监听；频繁切窗口自动暂停打扰，私聊/密码/办公标题源头脱敏",
                                    )
                                    .size(10.3)
                                    .color(tp.text_muted),
                                );

                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.desktop.enabled,
                                            RichText::new("启用电脑状态感知")
                                                .size(11.3)
                                                .color(tp.text_primary),
                                        )
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.desktop.chatter_enabled,
                                            RichText::new("宿主静默时允许主动搭话")
                                                .size(11.3)
                                                .color(tp.text_primary),
                                        )
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.desktop.media_probe,
                                            RichText::new("监听系统媒体播放")
                                                .size(11.0)
                                                .color(tp.text_primary),
                                        )
                                        .on_hover_text("通过 Windows 媒体总线识别听歌、B 站视频与直播黑听，不录音不截帧")
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.watch.desktop.bili_enrich,
                                            RichText::new("内置 B 站一起看解析")
                                                .size(11.0)
                                                .color(tp.text_primary),
                                        )
                                        .on_hover_text("稳定观看同一 B 站投稿视频时按需拉取简介、热评与弹幕热词纯文本")
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("伪随机搭话节奏")
                                            .size(11.2)
                                            .color(tp.text_secondary),
                                    );
                                    let cur_pace = if self.companion_prefs.watch.desktop.pace.is_empty() {
                                        "normal".to_string()
                                    } else {
                                        self.companion_prefs.watch.desktop.pace.clone()
                                    };
                                    for (id, lbl) in [
                                        ("quiet", "安静"),
                                        ("normal", "适中"),
                                        ("chatty", "健谈"),
                                    ] {
                                        if pet_choice_chip(
                                            ui,
                                            lbl,
                                            cur_pace.as_str() == id,
                                            tp.accent_primary,
                                            tp.bg_card,
                                            tp.text_secondary,
                                        )
                                        .clicked()
                                        {
                                            self.companion_prefs.watch.desktop.pace = id.to_string();
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                });

                                let pace_note = match self.companion_prefs.watch.desktop.pace.as_str() {
                                    "quiet" => "稳定后每 25~45 分钟伪随机唤醒一次（模型没新梗仍可主动安静）",
                                    "chatty" => "稳定后每 6~14 分钟伪随机唤醒一次（适合看番/打游戏想多聊几句）",
                                    _ => "默认适中：稳定后每 12~28 分钟伪随机唤醒一次，切窗期间自动冻结倒计时",
                                };
                                ui.label(
                                    RichText::new(pace_note)
                                        .size(10.2)
                                        .color(tp.text_muted),
                                );

                                ui.label(
                                    RichText::new(&self.desktop_status_line)
                                        .size(10.3)
                                        .color(palette::NEON_CYAN),
                                );
                            });

                        // 卡片：开放接口（插件与 MCP 联动）
                        Frame::NONE
                            .fill(glass_rgba(255, 255, 255, 10))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 22)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(13))
                            .show(ui, |ui| {
                                ui.set_min_width((card_w - 24.0).max(220.0));
                                ui.spacing_mut().item_spacing.y = 6.5;
                                ui.label(
                                    RichText::new("开放接口（插件与 MCP 联动）")
                                        .size(12.5)
                                        .strong()
                                        .color(tp.text_primary),
                                );
                                if ui
                                    .checkbox(
                                        &mut self.companion_prefs.bus.enabled,
                                        "启用外部插件与模块推送",
                                    )
                                    .changed()
                                {
                                    save_backend_prefs_now = true;
                                }
                                ui.add_enabled_ui(self.companion_prefs.bus.enabled, |ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.bus.allow_llm,
                                            "允许外部发起伴聊模型请求",
                                        )
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                    if ui
                                        .checkbox(
                                            &mut self.companion_prefs.bus.allow_delegate,
                                            "允许外部模型请求触发后台委派",
                                        )
                                        .on_hover_text("默认关闭以防外部插件越权触发后台满血任务")
                                        .changed()
                                    {
                                        save_backend_prefs_now = true;
                                    }
                                });
                                if !self.companion_prefs.bus.muted_sources.is_empty() {
                                    let mut unmute_idx: Option<usize> = None;
                                    let mut clear_muted = false;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("已静音来源")
                                                .size(10.8)
                                                .color(tp.text_secondary),
                                        );
                                        for (idx, src) in self
                                            .companion_prefs
                                            .bus
                                            .muted_sources
                                            .iter()
                                            .enumerate()
                                        {
                                            let chip = format!("{src} x");
                                            if pet_mini_chip_button(
                                                ui,
                                                &chip,
                                                palette::AMBER,
                                                tp.bg_card,
                                            )
                                            .on_hover_text("点击解除静音")
                                            .clicked()
                                            {
                                                unmute_idx = Some(idx);
                                            }
                                        }
                                        if pet_mini_chip_button(
                                            ui,
                                            "清空静音列表",
                                            palette::SOFT_RED,
                                            tp.bg_card,
                                        )
                                        .clicked()
                                        {
                                            clear_muted = true;
                                        }
                                    });
                                    if clear_muted {
                                        self.companion_prefs.bus.muted_sources.clear();
                                        save_backend_prefs_now = true;
                                    } else if let Some(idx) = unmute_idx {
                                        if idx < self.companion_prefs.bus.muted_sources.len() {
                                            self.companion_prefs.bus.muted_sources.remove(idx);
                                            save_backend_prefs_now = true;
                                        }
                                    }
                                }
                                ui.label(
                                    RichText::new(
                                        "支持 PluginHost 共享服务、HTTP 与 Soul 统一 MCP 调用；专注模式下自动静默非紧急推送",
                                    )
                                    .size(10.2)
                                    .color(tp.text_muted),
                                );
                            });

                        if let Some((hint, ok, until)) = &self.status_hint {
                            if Instant::now() <= *until {
                                ui.label(
                                    RichText::new(hint).size(11.2).color(if *ok {
                                        palette::NEON_CYAN
                                    } else {
                                        palette::SOFT_RED
                                    }),
                                );
                            }
                        }
                    });
                });
        });

        self.win_ctrl.settings_open = open;
        if !open {
            // 关闭设置小窗时自动停止试麦与热键录制，释放麦克风
            self.ptt.stop_monitor();
            self.hotkey_recorder.stop();
        }
        if refresh_mics_now {
            self.ptt.refresh_devices();
            self.set_hint(
                format!("已刷新麦克风列表（{} 个）", self.ptt.devices().len()),
                true,
            );
        }
        if toggle_monitor_now {
            if self.ptt.is_monitoring() {
                self.ptt.stop_monitor();
                self.set_hint("已关闭实时试麦", true);
            } else {
                match self.ptt.start_monitor(Some(ctx.clone())) {
                    Ok(()) => self.set_hint("已开启实时试麦，边说话边拖麦克风增强即可", true),
                    Err(e) => self.set_hint(e, false),
                }
            }
        }
        if restart_monitor_now {
            if let Err(e) = self.ptt.restart_monitor_if_active(Some(ctx.clone())) {
                self.set_hint(e, false);
            }
        }
        if let Some(slot) = start_record_slot {
            self.hotkey_recorder.start(slot);
            self.set_hint(format!("正在录制「{}」热键，请按下目标键", slot.label_zh()), true);
        }
        if stop_record_now {
            self.hotkey_recorder.stop();
            self.set_hint("已取消热键录制", true);
        }
        if let Some(slot) = clear_hotkey_slot {
            self.hotkeys.set(slot, KeyBinding::NONE);
            let rebind = matches!(
                slot,
                PetHotkeySlot::ToggleInput
                    | PetHotkeySlot::CaptureSelection
                    | PetHotkeySlot::CaptureScreenshot
            );
            self.apply_hotkeys_live(ctx, rebind);
            self.set_hint(format!("已清空「{}」热键", slot.label_zh()), true);
        }
        if reset_all_hotkeys_now {
            self.hotkey_recorder.stop();
            self.hotkeys = PetHotkeyConfig::default();
            self.apply_hotkeys_live(ctx, true);
            self.set_hint("已恢复全部默认交互热键", true);
        }
        if reprobe_tts_now {
            self.tts.capability = crate::pet_tts::PetTtsCapability::Probing;
            self.api.probe_notify_tts_status();
            self.set_hint("正在重新检测 Soul 语音接口...", true);
        }
        if test_tts_now {
            self.speak_text_if_ready("语音输出已联通，我在桌面陪着你。");
        }
        if stop_tts_now {
            self.tts.stop();
        }
        if trigger_watch_test_now {
            self.watch_testing = true;
            self.api.trigger_companion_watch_test(
                "ask_user".to_string(),
                "多会话试测".to_string(),
                "重构方案已就绪，等你确认是否立即应用".to_string(),
            );
        }
        if trigger_desktop_test_now {
            self.desktop_testing = true;
            // 先立即推一帧最新电脑采样，确保试测用到此刻最准的三层状态
            let sample = crate::desktop_context::sample_desktop_context();
            self.api.report_desktop_context(sample);
            self.api.trigger_companion_desktop_test();
        }
        if let Some(target) = switch_theme_to {
            self.apply_theme(ctx, target);
        }
        if let Some(act_key) = preview_action {
            self.trigger_stage_emotion(act_key, 0.78, false);
            ctx.request_repaint();
        }
        if save_persona_now {
            self.persona_saving = true;
            self.api.save_companion_persona(
                self.persona_draft.clone(),
                self.companion_prefs.persona_mode.clone(),
            );
        }
        if save_backend_prefs_now {
            self.api.save_companion_config_with_asr_key(
                self.companion_prefs.clone(),
                save_backend_asr_key,
            );
        }
        if save_local_prefs_now {
            self.persist_pet_prefs();
            ctx.request_repaint();
        }
        if pick_focus_bg_from_settings {
            self.spawn_pick_focus_bg_dialog(ctx);
        }
        if clear_focus_bg_from_settings {
            self.focus_bg_image_path = None;
            self.focus_bg_tex = None;
            self.focus_bg_load_failed_path = None;
            self.persist_pet_prefs();
            self.set_hint("已恢复专注模式纯磨砂背景", true);
            ctx.request_repaint();
        }
        if quit_from_settings {
            *quit_out = true;
        }
    }
}

impl Drop for PetApp {
    fn drop(&mut self) {
        self.stop_fullscreen_wakeup_watchdog();
    }
}

impl eframe::App for PetApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // 全透明清屏，配合 transparent viewport 实现无边框桌面透明合成
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        sync_egui_theme_slot(ctx, active_theme());
        self.frame_idx = self.frame_idx.saturating_add(1);
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.10);
        self.elapsed += dt;

        // 全屏恢复看门狗刚唤醒时立刻强制刷新全屏采样并清理看门狗，保证桌宠首帧瞬间现身
        if self.fullscreen_wake_flag.swap(false, Ordering::SeqCst) {
            self.win_bridge.force_refresh_fullscreen();
            self.stop_fullscreen_wakeup_watchdog();
            self.fullscreen_hidden = false;
            self.win_bridge.set_avatar_visible_noactivate(true);
        }

        // 0. 精确线程级 HWND 绑定（{avatar, bubble, input_wing, settings}）+ 首次位置按真实多显示器恢复
        self.win_bridge.bind_viewport_hwnds(
            &self.avatar_title,
            &self.bubble_title,
            &self.input_wing_title,
            &self.settings_title,
            self.win_ctrl.settings_open,
        );
        if self.win_bridge.avatar_hwnd() != 0 {
            if let Some(saved_pos) = self.pending_restore_pos.take() {
                let _ = self.win_bridge.restore_avatar_position_validated(saved_pos);
            }
            let _ = self.win_bridge.sync_avatar_scale(self.pet_scale);
        }

        self.drain_events(ctx);
        self.drain_background_tasks(ctx);
        // LOW-3：仅当输入侧翼处于打开态且暂存槽非空时才钉住，收起侧翼后不再阻止全屏自动隐身
        self.win_ctrl.staging_pinned = self.win_ctrl.input_open && !self.staging_tray.is_empty();

        // 前端本地兜底自动清空过期的非活跃状态焦点（与后端定时广播双保险，绝不常驻挂死）
        if let Some(exp) = self.watch_focus_expire_at {
            if Instant::now() >= exp {
                self.watch_focus_expire_at = None;
                self.last_watch_focus_sig.clear();
                if let Some(snap) = self.watch_snapshot.as_mut() {
                    snap.focus = None;
                }
                if !self.streaming
                    && !self.win_ctrl.voice_active
                    && self.bubble.is_none()
                    && !matches!(
                        self.live2d_state.action,
                        Live2DAction::Idle | Live2DAction::Sleepy
                    )
                {
                    self.live2d_state.set_action(Live2DAction::Idle);
                    self.last_action_at = self.elapsed;
                }
            }
        }

        // 用户结束录音/打字后，自动放出之前避让暂存的后台会话提醒
        let user_busy_typing = self.win_ctrl.input_open && !self.input_text.trim().is_empty();
        if !self.ptt.is_recording() && !self.ptt.transcribing && !user_busy_typing {
            if let Some(deferred) = self.deferred_watch_reminder.take() {
                self.present_watch_reminder(deferred);
            }
        }

        let mut open_main = false;
        let mut quit_pet = false;

        // 低频健康检查（每 12 秒一次，避免闲置网络轮询开销）
        if self.last_health_poll.elapsed() >= Duration::from_secs(12) {
            self.last_health_poll = Instant::now();
            self.api.fetch_health();
            self.api.fetch_delegation_status();
        }

        // Phase 1：有后台运行/排队任务时每 2.5 秒轻量同步一次委派队列状态，及时展开柔接管面板
        let has_active_delegation = self
            .delegation_status
            .as_ref()
            .is_some_and(|s| s.running_task.is_some() || s.queued_task.is_some());
        if self.online
            && has_active_delegation
            && self.last_delegation_poll.elapsed() >= Duration::from_millis(2500)
        {
            self.last_delegation_poll = Instant::now();
            self.api.fetch_delegation_status();
        }

        // 柔接管抽屉平滑高度插值（展开 14x 顺滑弹出，收起 16x 利落回收）
        self.win_ctrl.modal_pinned =
            self.soft_modal_expanded || self.pending_writeback.is_some();
        let modal_target = if self.soft_modal_expanded { 1.0_f32 } else { 0.0_f32 };
        let modal_speed = if self.soft_modal_expanded { 14.0_f32 } else { 16.0_f32 };
        let modal_rate = 1.0 - (-dt * modal_speed).exp();
        self.soft_modal_anim += (modal_target - self.soft_modal_anim) * modal_rate;
        let soft_modal_moving = (modal_target - self.soft_modal_anim).abs() > 0.008;
        if !soft_modal_moving {
            self.soft_modal_anim = modal_target;
        }

        // Phase 3.5：每 3 秒采集一次源头脱敏三层桌面状态，仅在开启电脑状态感知时轻量上报
        if self.online
            && self.companion_prefs.watch.enabled
            && self.companion_prefs.watch.desktop.enabled
            && self.last_desktop_sample.elapsed() >= Duration::from_secs(3)
        {
            self.last_desktop_sample = Instant::now();
            let sample = crate::desktop_context::sample_desktop_context();
            self.api.report_desktop_context(sample);
        }

        // 消费热键录制器（录制态下暂停一切桌宠热键触发，防止刚按下目标键就触发动作）
        let is_recording_hotkey = self.hotkey_recorder.is_recording();
        if is_recording_hotkey {
            let active_slot = self.hotkey_recorder.active_slot;
            match self.hotkey_recorder.poll_system() {
                HotkeyCaptureResult::Captured(binding) => {
                    if let Some(slot) = active_slot {
                        self.hotkeys.set(slot, binding);
                        let rebind = matches!(
                            slot,
                            PetHotkeySlot::ToggleInput
                                | PetHotkeySlot::CaptureSelection
                                | PetHotkeySlot::CaptureScreenshot
                        );
                        self.apply_hotkeys_live(ctx, rebind);
                        self.set_hint(
                            format!("已将「{}」设为 {}", slot.label_zh(), binding.label_zh()),
                            true,
                        );
                    }
                    ctx.request_repaint();
                }
                HotkeyCaptureResult::Cleared => {
                    if let Some(slot) = active_slot {
                        self.hotkeys.set(slot, KeyBinding::NONE);
                        let rebind = matches!(
                            slot,
                            PetHotkeySlot::ToggleInput
                                | PetHotkeySlot::CaptureSelection
                                | PetHotkeySlot::CaptureScreenshot
                        );
                        self.apply_hotkeys_live(ctx, rebind);
                        self.set_hint(format!("已清空「{}」热键", slot.label_zh()), true);
                    }
                    ctx.request_repaint();
                }
                HotkeyCaptureResult::Pending => {}
            }
        }

        // 消费全局自定义「唤起/收起打字」热键（优先走 RegisterHotKey，未注册时自动回退物理边沿轮询）
        let raw_hotkey_hit = if is_recording_hotkey {
            let _ = self.hotkey_service.take_triggered();
            self.prev_toggle_input_down = false;
            false
        } else if self.hotkey_service.is_registered() {
            self.prev_toggle_input_down = false;
            self.hotkey_service.take_triggered()
        } else {
            let down = self.hotkeys.toggle_input.is_pressed(false);
            let rising = down && !self.prev_toggle_input_down;
            self.prev_toggle_input_down = down;
            rising
        };
        if raw_hotkey_hit && self.last_hotkey_at.elapsed() >= Duration::from_millis(240) {
            self.last_hotkey_at = Instant::now();
            if self.win_ctrl.toggle_input() {
                self.open_and_focus_input_wing(ctx);
            } else {
                self.pending_writeback = None;
                self.wing_tools_expanded = false;
                self.sync_soft_modal_collapsed();
                self.input_focus_pending = false;
                self.input_wing_focus_attempts_left = 0;
                self.win_bridge.set_input_wing_visible_noactivate(false);
                self.sync_click_through(ctx);
            }
            ctx.request_repaint();
        }

        // 全局自定义「快捷取选区」与「快捷截屏」热键（默认 Ctrl+Alt+C / Ctrl+Alt+S，系统级即时唤醒，不依赖输入框展开）
        let capture_sel_hit = if is_recording_hotkey || self.hotkeys.capture_selection.is_empty() {
            let _ = self.capture_sel_hotkey_service.take_triggered();
            self.prev_capture_sel_down = false;
            false
        } else if self.capture_sel_hotkey_service.is_registered() {
            self.prev_capture_sel_down = false;
            self.capture_sel_hotkey_service.take_triggered()
        } else {
            let down = self.hotkeys.capture_selection.is_pressed(false);
            let rising = down && !self.prev_capture_sel_down;
            self.prev_capture_sel_down = down;
            rising
        };
        if capture_sel_hit && self.last_hotkey_at.elapsed() >= Duration::from_millis(260) {
            self.last_hotkey_at = Instant::now();
            self.spawn_capture_selection(ctx);
            ctx.request_repaint();
        }

        let capture_scr_hit = if is_recording_hotkey || self.hotkeys.capture_screenshot.is_empty() {
            let _ = self.capture_scr_hotkey_service.take_triggered();
            self.prev_capture_scr_down = false;
            false
        } else if self.capture_scr_hotkey_service.is_registered() {
            self.prev_capture_scr_down = false;
            self.capture_scr_hotkey_service.take_triggered()
        } else {
            let down = self.hotkeys.capture_screenshot.is_pressed(false);
            let rising = down && !self.prev_capture_scr_down;
            self.prev_capture_scr_down = down;
            rising
        };
        if capture_scr_hit && self.last_hotkey_at.elapsed() >= Duration::from_millis(260) {
            self.last_hotkey_at = Instant::now();
            self.spawn_capture_screenshot(ctx);
            ctx.request_repaint();
        }

        // 可选自定义热键：一键开关自动虚化避让
        if !is_recording_hotkey && !self.hotkeys.toggle_avoid.is_empty() {
            let down = self.hotkeys.toggle_avoid.is_pressed(false);
            let rising = down && !self.prev_toggle_avoid_down;
            self.prev_toggle_avoid_down = down;
            if rising && self.last_hotkey_at.elapsed() >= Duration::from_millis(240) {
                self.last_hotkey_at = Instant::now();
                self.win_ctrl.auto_avoid_cursor = !self.win_ctrl.auto_avoid_cursor;
                self.persist_pet_prefs();
                self.set_voice_notice(
                    if self.win_ctrl.auto_avoid_cursor {
                        "已开启自动虚化避让"
                    } else {
                        "已保持实体可点"
                    },
                    true,
                    2,
                );
                ctx.request_repaint();
            }
        } else {
            self.prev_toggle_avoid_down = false;
        }

        if self.tray_icon.take_activate_requested() {
            if self.win_ctrl.toggle_input() {
                self.open_and_focus_input_wing(ctx);
            } else {
                self.pending_writeback = None;
                self.wing_tools_expanded = false;
                self.sync_soft_modal_collapsed();
                self.input_focus_pending = false;
                self.input_wing_focus_attempts_left = 0;
                self.win_bridge.set_input_wing_visible_noactivate(false);
                self.sync_click_through(ctx);
            }
            ctx.request_repaint();
        }
        if let Some(cmd) = self.tray_icon.take_menu_command() {
            match cmd {
                TrayMenuCommand::Activate => {
                    self.win_ctrl.open_input();
                    self.open_and_focus_input_wing(ctx);
                }
                TrayMenuCommand::OpenSettings => {
                    self.pending_writeback = None;
                    self.win_ctrl.settings_open = true;
                    self.sync_soft_modal_collapsed();
                    self.win_ctrl.close_input();
                    self.api.fetch_avatars();
                    if !self.persona_loaded {
                        self.api.fetch_companion_persona();
                        self.api.fetch_companion_state();
                    }
                }
                TrayMenuCommand::ToggleAvoid => {
                    self.win_ctrl.auto_avoid_cursor = !self.win_ctrl.auto_avoid_cursor;
                    self.persist_pet_prefs();
                    self.set_hint(
                        if self.win_ctrl.auto_avoid_cursor {
                            "已开启鼠标自动避让虚化"
                        } else {
                            "已关闭避让（保持实体可点）"
                        },
                        true,
                    );
                }
                TrayMenuCommand::OpenMain => {
                    open_main = true;
                }
                TrayMenuCommand::Quit => {
                    quit_pet = true;
                }
                TrayMenuCommand::OpenPet => {}
            }
            ctx.request_repaint();
        }

        // 自定义取消键（默认 Esc）：HIGH-2 严格按优先级每帧仅消费一层，并标记 cancel_consumed_this_frame 防同帧子视口双消费
        let cancel_hit = if is_recording_hotkey || self.hotkeys.cancel.is_empty() {
            self.prev_cancel_down = false;
            false
        } else if self.hotkeys.cancel == KeyBinding::default_cancel() {
            let egui_esc = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            let phys = self.hotkeys.cancel.is_pressed(false);
            let phys_rising = phys && !self.prev_cancel_down;
            self.prev_cancel_down = phys;
            egui_esc
                || (phys_rising
                    && (self.win_ctrl.input_open
                        || self.pending_writeback.is_some()
                        || self.soft_modal_expanded
                        || !self.staging_tray.is_empty()
                        || self.win_ctrl.settings_open
                        || self.tts.is_playing()
                        || self.tts.synthesizing
                        || self.ptt.is_recording()))
        } else {
            let phys = self.hotkeys.cancel.is_pressed(false);
            let phys_rising = phys && !self.prev_cancel_down;
            self.prev_cancel_down = phys;
            phys_rising
        };
        let mut cancel_consumed_this_frame = false;
        if cancel_hit {
            let action = decide_pet_escape_action(
                PetEscapeState {
                    voice_active: self.ptt.is_recording(),
                    tts_active: self.tts.is_playing() || self.tts.synthesizing,
                    settings_open: self.win_ctrl.settings_open,
                    pending_writeback: self.pending_writeback.is_some(),
                    soft_modal_expanded: self.soft_modal_expanded,
                    staging_non_empty: !self.staging_tray.is_empty(),
                    input_open: self.win_ctrl.input_open,
                },
                false,
            );
            match action {
                PetEscapeAction::CancelVoice => {
                    if self.ptt.cancel() {
                        self.handle_ptt_event(PttEvent::Cancelled);
                    }
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::StopTts => {
                    self.tts.stop();
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::CloseSettings => {
                    self.win_ctrl.settings_open = false;
                    self.ptt.stop_monitor();
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::CancelWriteBack => {
                    self.pending_writeback = None;
                    self.set_hint("已取消写回原窗", true);
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::CloseSoftModal => {
                    self.close_soft_takeover_modal();
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::ClearStagingTray => {
                    self.staging_tray.clear();
                    self.win_ctrl.staging_pinned = false;
                    self.set_hint("已清空暂存槽（0 Token）", true);
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::CloseInputWing => {
                    self.pending_writeback = None;
                    self.wing_tools_expanded = false;
                    self.sync_soft_modal_collapsed();
                    self.win_ctrl.close_input();
                    self.win_ctrl.staging_pinned = false;
                    self.input_focus_pending = false;
                    self.input_wing_focus_attempts_left = 0;
                    self.win_bridge.set_input_wing_visible_noactivate(false);
                    self.sync_click_through(ctx);
                    cancel_consumed_this_frame = true;
                }
                PetEscapeAction::None => {}
            }
            if cancel_consumed_this_frame {
                ctx.request_repaint();
            }
        }
        // 同步更新 staging_pinned（含刚由热键/Esc 开关侧翼后的最新状态）
        self.win_ctrl.staging_pinned = self.win_ctrl.input_open && !self.staging_tray.is_empty();

        // Phase 2 + Batch 1：轮询自定义物理 PTT 按键与实时试麦电平
        let suspend_ptt = is_recording_hotkey
            || (self.win_ctrl.input_open && self.hotkeys.ptt.may_conflict_with_typing());
        if let Some(ptt_ev) = self.ptt.poll(dt, suspend_ptt, Some(ctx.clone())) {
            self.handle_ptt_event(ptt_ev);
            ctx.request_repaint();
        }
        self.win_ctrl.voice_active = self.ptt.is_recording() || self.ptt.transcribing;

        // 流式文字口型 + Soul 官方语音输出真实音频包络口型（有真实 TTS 播放时优先使用音频能量）
        let decay_rate = if self.streaming { 3.2 } else { 11.0 };
        self.streaming_text_energy *= (-dt * decay_rate).exp();
        if self.streaming_text_energy < 0.008 {
            self.streaming_text_energy = 0.0;
        }
        let tts_lip = self.tts.current_lip_energy();
        let (speaking, lip_energy) = if let Some(e) = tts_lip {
            (e > 0.05, e)
        } else {
            (
                self.streaming && self.streaming_text_energy > 0.04,
                self.streaming_text_energy,
            )
        };
        self.live2d_state
            .drive_streaming_lip_sync(speaking, lip_energy, dt);

        // Phase 1：单一 StageDirector 实时驱动双脑仪式感切换、呼吸底噪、脸红与 10 类情绪姿态
        let _ = self.stage_director.tick_transition(dt);
        let rig = self.stage_director.tick(dt, lip_energy);
        self.last_rig_frame = rig;
        let follow_k = (1.0 - (-dt * 10.0).exp()).clamp(0.05, 0.45);
        let rig_roll = (rig.head_roll / 16.0).clamp(-1.35, 1.35);
        let rig_yaw = (rig.head_yaw / 22.0).clamp(-1.25, 1.25);
        let rig_pitch = (rig.head_pitch / 20.0).clamp(-1.10, 1.10);
        let rig_sway = (rig.body_sway / 9.5).clamp(-1.15, 1.15);
        self.live2d_state.head_roll.pos +=
            (rig_roll - self.live2d_state.head_roll.pos) * follow_k * 0.45;
        self.live2d_state.head_yaw.pos +=
            (rig_yaw - self.live2d_state.head_yaw.pos) * follow_k * 0.40;
        self.live2d_state.head_pitch.pos +=
            (rig_pitch - self.live2d_state.head_pitch.pos) * follow_k * 0.35;
        self.live2d_state.body_sway.pos +=
            (rig_sway - self.live2d_state.body_sway.pos) * follow_k * 0.45;
        if rig.blush > 0.04 {
            self.live2d_state.blush_alpha = self.live2d_state.blush_alpha.max(rig.blush * 0.92);
        }

        // 动作自然回落：回复完 8 秒回落 Idle；久无交互 20 分钟自动过渡 Sleepy（录音/转写/播报期间不回落）
        if !self.streaming && !self.win_ctrl.voice_active && tts_lip.is_none() {
            let since_action = self.elapsed - self.last_action_at;
            let since_interact = self.elapsed - self.last_interaction_elapsed;
            if since_interact > 1200.0 && self.live2d_state.action != Live2DAction::Sleepy {
                self.live2d_state.set_action(Live2DAction::Sleepy);
                self.last_action_at = self.elapsed;
            } else if since_action > 8.5
                && !matches!(self.live2d_state.action, Live2DAction::Idle | Live2DAction::Sleepy)
            {
                self.live2d_state.set_action(Live2DAction::Idle);
                self.last_action_at = self.elapsed;
            }
        }

        // Win32 光标 / 自定义临时实化键 / 同屏全屏感知 + 真实像素 Alpha 轮廓命中 + 自主虚化穿透状态机 + 动态降频调度
        let screen_rect = ctx.screen_rect();
        let interact_key = if is_recording_hotkey {
            KeyBinding::NONE
        } else {
            self.hotkeys.hold_interact
        };
        let mut env = self.win_bridge.sample_environment(interact_key);
        let (alpha_hit, loose_silhouette_hit) =
            self.evaluate_alpha_silhouette_hit_pair(&env, screen_rect);
        env.alpha_silhouette_hit = alpha_hit;

        // 0b. 60FPS 非抢焦物理像素拖动 Avatar（暂存闸门/InputWing 聚焦期间也可流畅拖移，且侧翼与气泡实时同步跟随）
        let mut dragging_avatar_now = false;
        if let Some(((start_cx, start_cy), (orig_x, orig_y))) = self.avatar_drag_anchor {
            if Win32PetWindowBridge::is_primary_mouse_down() {
                dragging_avatar_now = true;
                if let Some((cur_cx, cur_cy)) = Win32PetWindowBridge::live_cursor_pos_px() {
                    let nx = orig_x.saturating_add(cur_cx.saturating_sub(start_cx));
                    let ny = orig_y.saturating_add(cur_cy.saturating_sub(start_cy));
                    let _ = self.win_bridge.move_avatar_physical(nx, ny);
                }
            } else {
                self.avatar_drag_anchor = None;
                self.last_pos_save = Instant::now() - Duration::from_secs(3);
            }
        }

        // 0b2. 60FPS 严格锁比例拖角缩放桌宠（仅更新单一 pet_scale，Live2D 永不变形）
        let mut scaling_avatar_now = false;
        if let Some(((start_cx, start_cy), start_scale)) = self.avatar_scale_anchor {
            if Win32PetWindowBridge::is_primary_mouse_down() {
                scaling_avatar_now = true;
                self.scale_guide_until = Some(Instant::now() + Duration::from_millis(600));
                if let (Some((cur_cx, cur_cy)), Some((_, mon))) = (
                    Win32PetWindowBridge::live_cursor_pos_px(),
                    self.win_bridge.query_avatar_window_and_monitor(),
                ) {
                    let sx = mon.scale_x().max(0.5);
                    let sy = mon.scale_y().max(0.5);
                    let dx_dp = (cur_cx - start_cx) as f32 / sx;
                    let dy_dp = (cur_cy - start_cy) as f32 / sy;
                    let next_scale = compute_locked_ratio_drag_scale(start_scale, dx_dp, dy_dp);
                    if (next_scale - self.pet_scale).abs() > 0.003 {
                        self.pet_scale = next_scale;
                        let _ = self.win_bridge.sync_avatar_scale(self.pet_scale);
                    }
                }
            } else {
                self.avatar_scale_anchor = None;
                self.scale_guide_until = Some(Instant::now() + Duration::from_millis(700));
                self.persist_pet_prefs();
            }
        }

        // 0c. 60FPS 跟手拖拽调整伴聊栏宽 / 专注会话窗尺寸（松手自动持久化）
        let mut wing_resizing_now = false;
        if let Some(drag) = self.wing_resize_anchor {
            if Win32PetWindowBridge::is_primary_mouse_down() {
                wing_resizing_now = true;
                self.win_ctrl.touch_input_activity();
                if let (Some((cur_cx, cur_cy)), Some((_, mon))) = (
                    Win32PetWindowBridge::live_cursor_pos_px(),
                    self.win_bridge.query_avatar_window_and_monitor(),
                ) {
                    let sx = mon.scale_x().max(0.5);
                    let sy = mon.scale_y().max(0.5);
                    let dx_dp = (cur_cx - drag.start_cursor_px.0) as f32 / sx;
                    let dy_dp = (cur_cy - drag.start_cursor_px.1) as f32 / sy;
                    let next_w = drag.start_size_dp[0] + if drag.grow_left { -dx_dp } else { dx_dp };
                    if drag.is_route_b {
                        let next_h = drag.start_size_dp[1] - dy_dp;
                        self.focus_wing_size = clamp_focus_wing_size([next_w, next_h]);
                    } else {
                        self.companion_wing_width = clamp_companion_wing_width(next_w);
                    }
                }
            } else {
                self.wing_resize_anchor = None;
                self.persist_pet_prefs();
            }
        }

        // 0d. Alt + 鼠标滚轮即时缩放桌宠身材（脚部居中锚点原地站稳，严格锁定 420:620 Live2D 比例）
        if env.alt_held
            && env.cursor_in_window
            && !is_recording_hotkey
            && !dragging_avatar_now
            && !scaling_avatar_now
        {
            let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);
            if scroll_y.abs() > 0.5 {
                let next_scale = clamp_pet_scale(self.pet_scale + scroll_y.signum() * 0.05);
                if (next_scale - self.pet_scale).abs() > 0.002 {
                    self.pet_scale = next_scale;
                    self.scale_guide_until = Some(Instant::now() + Duration::from_millis(1200));
                    let _ = self.win_bridge.sync_avatar_scale(self.pet_scale);
                    self.persist_pet_prefs();
                    ctx.request_repaint();
                }
            }
        }

        // Phase 2：推进独立无激活 COM DropCatcher 探针与事件队列（绝不二次注册 winit 主窗）
        let drop_target_rect_px = env
            .avatar_rect_px
            .or(self.last_avatar_phys_rect)
            .map(|r| compute_character_physical_rect(r, self.last_draw_rect, screen_rect));
        let now_ms = self.started_at.elapsed().as_millis() as u64;
        let suppress_drop = self.win_ctrl.mode == PetVisibilityMode::FullscreenSleep
            || is_recording_hotkey
            || dragging_avatar_now;
        let drop_events = self.drop_catcher.tick(
            loose_silhouette_hit,
            drop_target_rect_px,
            now_ms,
            std::process::id(),
            suppress_drop,
        );
        for ev in drop_events {
            match ev {
                DropCatcherEvent::DragEnter => {
                    self.trigger_stage_emotion("curious", 0.52, false);
                }
                DropCatcherEvent::DragLeave => {}
                DropCatcherEvent::Dropped(payload) => {
                    self.handle_dropped_payload(ctx, payload);
                }
            }
        }
        let root_dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !root_dropped.is_empty() {
            self.handle_egui_dropped_files(ctx, root_dropped);
        }

        let has_bubble = self.has_visible_bubble_content();
        let l2d_active = is_pet_animating_actively(&self.live2d_state)
            || self.stage_director.active_transition().is_some()
            || soft_modal_moving
            || self.worker_streaming
            || tts_lip.is_some()
            || self.ptt.is_monitoring()
            || is_recording_hotkey
            || self.capture_busy
            || dragging_avatar_now
            || scaling_avatar_now
            || wing_resizing_now
            || self.scale_guide_until.is_some_and(|t| Instant::now() <= t)
            || self.last_bubble_action_rect.is_some()
            || self.win_bridge.is_layered_warming_up()
            || self.drop_catcher.is_armed()
            || self.drop_catcher.arbiter.state != DropCatcherState::Idle;
        let l2d_sleepy = self.live2d_state.action == Live2DAction::Sleepy;
        let cadence = self.win_ctrl.step(
            dt,
            env,
            self.streaming,
            has_bubble,
            l2d_active,
            l2d_sleepy,
        );
        if dragging_avatar_now || scaling_avatar_now {
            self.win_ctrl.mode = PetVisibilityMode::Interactive;
            self.win_ctrl.click_through = false;
        }
        self.sync_click_through(ctx);

        // 同显示器全屏应用静默态：直接对 Avatar / Bubble / InputWing 执行 SW_HIDE 彻底隐身（0 GPU 开销），
        // 同时启动轻量全屏恢复看门狗解决 Windows 对隐藏窗口停发 WM_PAINT 的限制，退出全屏 <= 400ms 自动复原！
        if self.win_ctrl.mode == PetVisibilityMode::FullscreenSleep && !quit_pet && !open_main {
            self.drop_catcher.disarm();
            if !self.fullscreen_hidden {
                self.win_bridge.set_avatar_visible_noactivate(false);
                self.win_bridge.set_bubble_visible_noactivate(false);
                self.win_bridge.set_input_wing_visible_noactivate(false);
                self.fullscreen_hidden = true;
            }
            self.start_fullscreen_wakeup_watchdog(ctx);
            let mut dummy_copy = false;
            let mut dummy_save = false;
            let mut dummy_writeback = false;
            self.render_quick_bubble_viewport(
                ctx,
                false,
                false,
                &mut open_main,
                &mut dummy_copy,
                &mut dummy_save,
                &mut dummy_writeback,
            );
            self.render_input_wing_viewport(
                ctx,
                false,
                cancel_consumed_this_frame,
                &mut open_main,
                &mut quit_pet,
            );
            ctx.request_repaint_after(cadence.interval());
            return;
        } else if self.fullscreen_hidden {
            self.stop_fullscreen_wakeup_watchdog();
            self.win_bridge.set_avatar_visible_noactivate(true);
            self.fullscreen_hidden = false;
        } else if self.fullscreen_watchdog_stop.is_some() {
            self.stop_fullscreen_wakeup_watchdog();
        }

        // 1. 透明无激活 Avatar 本体根视口（永不承接键盘焦点与中文 IME，仅呈现 Live2D 角色与热点交互）
        let (_bubble_rect, pet_rect, _dock_rect) = compute_pet_stage_rects(screen_rect);
        let mut avatar_double_clicked = false;
        let mut avatar_drag_started = false;
        let mut avatar_scale_drag_started = false;
        let mut quick_scale_delta: f32 = 0.0;
        let show_scale_guide = scaling_avatar_now
            || self.scale_guide_until.is_some_and(|t| Instant::now() <= t);
        let show_avatar_size_controls = !self.win_ctrl.click_through
            && !self.win_ctrl.input_open
            && !dragging_avatar_now
            && (env.alt_held || (!self.win_ctrl.auto_avoid_cursor && env.cursor_in_window) || scaling_avatar_now);
        let glass_hud = PetGlassTokens::for_theme(active_theme(), false);
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::TRANSPARENT).inner_margin(Margin::same(0)))
            .show(ctx, |ui| {
                self.live2d_bank.ensure_loaded(ctx);

                let mut captured_hit_ctx: Option<PetRenderHitContext> = None;
                let ceremony_frame = self.stage_director.ceremony_frame();
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(pet_rect), |ui| {
                    let (hit_ctx, act) = render_live2d_pet_with_ceremony(
                        ui,
                        &mut self.live2d_state,
                        &mut self.live2d_bank,
                        self.elapsed,
                        dt,
                        self.win_ctrl.current_opacity,
                        !self.win_ctrl.click_through && !scaling_avatar_now,
                        ceremony_frame.as_ref(),
                        self.alpha_hit_tester.catalog(),
                    );
                    if hit_ctx.double_clicked {
                        avatar_double_clicked = true;
                    }
                    if hit_ctx.drag_started {
                        avatar_drag_started = true;
                    }
                    self.last_draw_rect = hit_ctx.draw_rect;
                    let clicked_hotspot = hit_ctx.hotspot_clicked;
                    captured_hit_ctx = Some(hit_ctx);
                    if act.is_some() || clicked_hotspot {
                        self.last_action_at = self.elapsed;
                        self.last_interaction_elapsed = self.elapsed;
                        self.win_ctrl.mark_interaction();
                    }
                });
                self.last_render_hit_ctx = captured_hit_ctx;

                // 正在缩放桌宠时绘制轻盈半透等比引导框与比例胶囊，松手后自动隐去回归纯透明背景
                if show_scale_guide {
                    let guide_rect = self.last_draw_rect.expand(4.0).intersect(screen_rect.shrink(3.0));
                    ui.painter().rect_stroke(
                        guide_rect,
                        CornerRadius::same(14),
                        Stroke::new(1.2_f32, glass_tint(glass_hud.accent_glass, 148)),
                        StrokeKind::Inside,
                    );
                    let pct = (self.pet_scale * 100.0).round() as i32;
                    let badge_txt = format!("{pct}% · 等比锁定");
                    let badge_r = Rect::from_center_size(
                        pos2(guide_rect.center().x, (guide_rect.top() + 16.0).min(guide_rect.bottom() - 12.0)),
                        vec2(108.0, 22.0),
                    );
                    ui.painter().rect_filled(
                        badge_r,
                        CornerRadius::same(11),
                        glass_rgba(glass_hud.base_rgb.0, glass_hud.base_rgb.1, glass_hud.base_rgb.2, 206),
                    );
                    ui.painter().rect_stroke(
                        badge_r,
                        CornerRadius::same(11),
                        Stroke::new(1.0_f32, glass_tint(glass_hud.accent_glass, 150)),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        badge_r.center(),
                        Align2::CENTER_CENTER,
                        badge_txt,
                        FontId::proportional(10.2),
                        glass_hud.text_hi,
                    );
                }

                // 透明背景桌宠直观锁比例调节控件：右下角等比拖角 + 脚边极简「- 100% +」浮囊
                if show_avatar_size_controls {
                    let dr = self.last_draw_rect.intersect(screen_rect.shrink(4.0));
                    let corner_r = Rect::from_center_size(
                        pos2((dr.right() - 4.0).min(screen_rect.right() - 12.0), (dr.bottom() - 4.0).min(screen_rect.bottom() - 12.0)),
                        vec2(20.0, 20.0),
                    );
                    let corner_resp = ui
                        .interact(
                            corner_r,
                            ui.make_persistent_id("pet_avatar_locked_ratio_corner"),
                            Sense::drag(),
                        )
                        .on_hover_cursor(CursorIcon::ResizeNwSe)
                        .on_hover_text("按住拖动等比缩放桌宠（严格锁定 Live2D 原始比例）");
                    let c_alpha = if corner_resp.hovered() || scaling_avatar_now { 220 } else { 150 };
                    let c_stroke = Stroke::new(2.0_f32, glass_tint(glass_hud.accent_glass, c_alpha));
                    ui.painter().circle_filled(
                        corner_r.center(),
                        8.5,
                        glass_rgba(glass_hud.base_rgb.0, glass_hud.base_rgb.1, glass_hud.base_rgb.2, 185),
                    );
                    // 绘一枚精致的右下角缩放折角标志 ⌟
                    ui.painter().line_segment(
                        [
                            pos2(corner_r.center().x + 3.5, corner_r.center().y - 3.5),
                            pos2(corner_r.center().x + 3.5, corner_r.center().y + 3.5),
                        ],
                        c_stroke,
                    );
                    ui.painter().line_segment(
                        [
                            pos2(corner_r.center().x - 3.5, corner_r.center().y + 3.5),
                            pos2(corner_r.center().x + 3.5, corner_r.center().y + 3.5),
                        ],
                        c_stroke,
                    );
                    if corner_resp.drag_started() {
                        avatar_scale_drag_started = true;
                        avatar_drag_started = false;
                    }

                    // 脚边极简锁比例浮囊：[-] 100% [+]
                    let pct = (self.pet_scale * 100.0).round() as i32;
                    let pill = Rect::from_center_size(
                        pos2(pet_rect.center().x, (pet_rect.bottom() - 12.0).min(screen_rect.bottom() - 16.0)),
                        vec2(126.0, 24.0),
                    );
                    ui.painter().rect_filled(
                        pill,
                        CornerRadius::same(12),
                        glass_rgba(glass_hud.base_rgb.0, glass_hud.base_rgb.1, glass_hud.base_rgb.2, 206),
                    );
                    ui.painter().rect_stroke(
                        pill,
                        CornerRadius::same(12),
                        Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 42)),
                        StrokeKind::Inside,
                    );
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(pill), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.add_space(6.0);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if pet_ghost_button(ui, "-", Some(glass_hud.text_hi), 12.0, &glass_hud)
                                .on_hover_text("等比缩小桌宠 10%（也可 Alt + 滚轮）")
                                .clicked()
                            {
                                quick_scale_delta = -0.10;
                            }
                            ui.label(
                                RichText::new(format!("{pct}%"))
                                    .size(10.5)
                                    .strong()
                                    .color(glass_hud.text_hi),
                            )
                            .on_hover_text(format!(
                                "当前等比缩放 {pct}% · 拖动可移位 · 双击或 {} 聊",
                                self.hotkeys.toggle_input.label_zh()
                            ));
                            if pet_ghost_button(ui, "+", Some(glass_hud.text_hi), 12.0, &glass_hud)
                                .on_hover_text("等比放大桌宠 10%（也可 Alt + 滚轮）")
                                .clicked()
                            {
                                quick_scale_delta = 0.10;
                            }
                        });
                    });
                }
            });

        if quick_scale_delta.abs() > 0.001 {
            let next_scale = clamp_pet_scale(self.pet_scale + quick_scale_delta);
            if (next_scale - self.pet_scale).abs() > 0.002 {
                self.pet_scale = next_scale;
                self.scale_guide_until = Some(Instant::now() + Duration::from_millis(1200));
                let _ = self.win_bridge.sync_avatar_scale(self.pet_scale);
                self.persist_pet_prefs();
                ctx.request_repaint();
            }
        }
        if avatar_scale_drag_started {
            self.drop_catcher.disarm();
            self.win_ctrl.mark_interaction();
            if let Some(cpx) = Win32PetWindowBridge::live_cursor_pos_px().or(env.cursor_px) {
                self.avatar_scale_anchor = Some((cpx, self.pet_scale));
                self.scale_guide_until = Some(Instant::now() + Duration::from_millis(1200));
                scaling_avatar_now = true;
            }
            ctx.request_repaint();
        }
        if avatar_drag_started && !scaling_avatar_now {
            self.drop_catcher.disarm();
            self.win_ctrl.mark_interaction();
            #[cfg(windows)]
            {
                if let (Some(cpx), Some((rect, _))) = (
                    Win32PetWindowBridge::live_cursor_pos_px().or(env.cursor_px),
                    self.win_bridge.query_avatar_window_and_monitor(),
                ) {
                    self.avatar_drag_anchor = Some((cpx, (rect.left, rect.top)));
                    dragging_avatar_now = true;
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
            #[cfg(not(windows))]
            {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            ctx.request_repaint();
        }
        if avatar_double_clicked {
            self.win_ctrl.open_input();
            self.open_and_focus_input_wing(ctx);
            ctx.request_repaint();
        }

        // 2. 独立透明不抢焦轻气泡子视口（SW_SHOWNOACTIVATE / SW_HIDE）
        // 动态切换轻气泡鼠标穿透：透明空白区与纯展示文字/状态胶囊完成可见预热后 100% 穿透点击，仅光标落在底部操作条时拦截点击
        let mut copy_bubble_reply = false;
        let mut save_bubble_reply = false;
        let mut writeback_bubble_reply = false;
        let want_bubble_visible = self.has_visible_bubble_content();
        let bubble_interactive = if want_bubble_visible {
            if let (Some(act_dp), Some(cpx), Some(bub_px)) = (
                self.last_bubble_action_rect,
                Win32PetWindowBridge::live_cursor_pos_px().or(env.cursor_px),
                self.win_bridge.query_bubble_window_rect(),
            ) {
                let expanded = act_dp.expand(6.0);
                map_physical_cursor_to_logical(cpx, bub_px, self.last_bubble_screen_rect)
                    .is_some_and(|lp| expanded.contains(lp))
            } else {
                false
            }
        } else {
            false
        };
        self.render_quick_bubble_viewport(
            ctx,
            want_bubble_visible,
            !bubble_interactive,
            &mut open_main,
            &mut copy_bubble_reply,
            &mut save_bubble_reply,
            &mut writeback_bubble_reply,
        );
        if copy_bubble_reply {
            let body = strip_leading_action_tag(&self.stream_raw_buf).trim().to_string();
            if !body.is_empty() {
                match copy_text_to_clipboard(&body) {
                    Ok(()) => self.set_hint("已复制正文到剪贴板", true),
                    Err(e) => self.set_hint(format!("复制失败：{e}"), false),
                }
            }
        }
        if save_bubble_reply {
            let body = strip_leading_action_tag(&self.stream_raw_buf).trim().to_string();
            self.spawn_save_reply_dialog(ctx, body);
        }
        if writeback_bubble_reply {
            let body = strip_leading_action_tag(&self.stream_raw_buf).trim().to_string();
            self.spawn_writeback_probe(ctx, body);
        }

        // 3. 独立实心圆角 IME 输入侧翼子视口（with_transparent(false) + Win11 DWM 圆角）
        let want_wing_visible = self.win_ctrl.should_show_dock();
        self.render_input_wing_viewport(
            ctx,
            want_wing_visible,
            cancel_consumed_this_frame,
            &mut open_main,
            &mut quit_pet,
        );

        // 4. 独立原生设置小窗
        self.render_settings_window(ctx, cancel_consumed_this_frame, &mut quit_pet);

        // 子视口创建后的当帧即刻补绑精确 HWND 并同步物理像素锚定（响应拖拽位移与跨屏 DPI 变化）
        self.win_bridge.bind_viewport_hwnds(
            &self.avatar_title,
            &self.bubble_title,
            &self.input_wing_title,
            &self.settings_title,
            self.win_ctrl.settings_open,
        );
        if self.frame_idx <= 4
            || self.frame_idx % 4 == 0
            || want_bubble_visible
            || want_wing_visible
            || dragging_avatar_now
            || scaling_avatar_now
            || wing_resizing_now
        {
            self.sync_child_viewport_anchors(screen_rect);
        }

        // 定期记忆物理桌面位置（每 2 秒防抖写盘；LOW-4：Windows 下仅在 avatar_hwnd 有效时写入真实物理像素，绝不用逻辑 dp 覆写混写单位）
        if self.last_pos_save.elapsed() >= Duration::from_secs(2) {
            #[cfg(windows)]
            let new_pos_opt = self
                .win_bridge
                .query_avatar_window_and_monitor()
                .map(|(r, _)| [r.left as f32, r.top as f32]);
            #[cfg(not(windows))]
            let new_pos_opt = ctx
                .input(|i| i.viewport().outer_rect)
                .map(|outer| [outer.min.x, outer.min.y]);
            if let Some(new_pos) = new_pos_opt {
                let moved = self
                    .pet_prefs
                    .pos
                    .map(|[ox, oy]| (ox - new_pos[0]).abs() > 2.0 || (oy - new_pos[1]).abs() > 2.0)
                    .unwrap_or(true);
                if moved {
                    self.pet_prefs.pos = Some(new_pos);
                    self.persist_pet_prefs();
                }
            }
            self.last_pos_save = Instant::now();
        }

        self.poll_wgl_health();

        if open_main {
            let focus_sid = if self.soft_modal_expanded {
                self.delegation_status
                    .as_ref()
                    .and_then(|s| s.worker_sid.clone())
                    .or_else(|| self.active_target_session_id())
            } else {
                self.active_target_session_id().or_else(|| {
                    self.delegation_status
                        .as_ref()
                        .and_then(|s| s.worker_sid.clone())
                })
            };
            match spawn_sibling_mode_with_session(false, &self.cfg, focus_sid.as_deref()) {
                Ok(()) => self.set_hint("已唤起完整主工作台", true),
                Err(e) => self.set_hint(e, false),
            }
        }
        if quit_pet {
            self.stop_fullscreen_wakeup_watchdog();
            self.drop_catcher.disarm();
            self.sync_soft_modal_collapsed();
            self.ptt.stop_monitor();
            self.tts.stop();
            self.persist_pet_prefs();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // 按四档自适应帧率调度下一次重绘
        ctx.request_repaint_after(cadence.interval());
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// Phase 1：双脑路由纯函数 + 柔接管辅助 + `--pet-wing` 独立非透明实心侧翼回退入口
// ═════════════════════════════════════════════════════════════════════════════

/// 按显式双脑模式构造 `/api/turn` 请求体（纯函数，供 `PetApp`、`PetWingApp` 与单元测试共用）：
/// - `RouteA`（伴随）：发往前台陪伴会话，默认 `profile = "companion"`、`toolPolicy = "delegate-only"`；
/// - `RouteB`（专注附身）：直发用户选定的 `bound_session_id`，完整主会话推理能力（不带 `profile = "companion"`）。
pub(crate) fn build_pet_turn_request(
    brain_mode: BrainModeKind,
    foreground_sid: Option<&str>,
    bound_session_id: Option<&str>,
    text: String,
    prefs: &CompanionPrefsDto,
) -> Result<TurnRequest, String> {
    let clean = text.trim().to_string();
    if clean.is_empty() {
        return Err("消息不能为空".to_string());
    }
    match brain_mode {
        BrainModeKind::RouteA => {
            let fg_sid = foreground_sid
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "前台陪伴会话尚未就绪".to_string())?;
            let opts = CompanionTurnOptions {
                persona_mode: Some(if prefs.persona_mode.trim().is_empty() {
                    "custom".to_string()
                } else {
                    prefs.persona_mode.clone()
                }),
                length_preset: Some(if prefs.length_preset.trim().is_empty() {
                    "normal".to_string()
                } else {
                    prefs.length_preset.clone()
                }),
                enable_action_tag: Some(prefs.enable_action_tag),
                enable_mood: Some(prefs.enable_mood),
            };
            let tool_policy = Some(normalize_companion_tool_policy(&prefs.tool_policy));
            Ok(
                TurnRequest::new(fg_sid.to_string(), Some(clean), None, false)
                    .with_companion(tool_policy, opts),
            )
        }
        BrainModeKind::RouteB => {
            let bound_sid = bound_session_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "请先选择一个要连接的会话".to_string())?;
            Ok(TurnRequest::new(
                bound_sid.to_string(),
                Some(clean),
                None,
                false,
            ))
        }
    }
}

/// Phase 2：将 `StagingTray` 暂存的多模态图片/只读文件/选区文本与用户指令原子打包为单轮 `TurnRequest`
/// 与一次性只读路径授权清单（零静默触发，仅用户显式发送时调用）。
pub(crate) fn build_pet_turn_request_with_staging(
    brain_mode: BrainModeKind,
    foreground_sid: Option<&str>,
    bound_session_id: Option<&str>,
    user_text: &str,
    prefs: &CompanionPrefsDto,
    tray: &StagingTray,
) -> Result<(TurnRequest, Vec<String>), String> {
    let payload = tray.prepare_turn_payload(user_text).map_err(|e| match e {
        StagingPrepareError::StagingInFlight => {
            "图片仍在暂存上传中，请稍候 1 秒后再发送".to_string()
        }
        StagingPrepareError::HasFailedImage(err) => {
            format!("存在暂存失败的图片（{err}），请先点 x 移除")
        }
        StagingPrepareError::EmptySubmission => "消息不能为空".to_string(),
    })?;
    let req = build_pet_turn_request(
        brain_mode,
        foreground_sid,
        bound_session_id,
        payload.composed_text,
        prefs,
    )?
    .with_attachments_and_grants(payload.attachments, payload.granted_read_paths.clone());
    Ok((req, payload.granted_read_paths))
}

/// 雾光琉璃多模态附件条（供 `PetApp` 磨砂侧翼与 `--pet-wing` 独立侧翼复用，纯中文/ASCII 零豆腐块）。
fn render_staging_tray_bar(
    ui: &mut Ui,
    tp: crate::theme::ThemePalette,
    glass: &PetGlassTokens,
    tray: &StagingTray,
    scroll_id: &str,
    remove_idx_out: &mut Option<usize>,
    clear_all_out: &mut bool,
) {
    if tray.is_empty() {
        return;
    }
    Frame::NONE
        .fill(glass.surface_lift)
        .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    let (dot_r, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                    ui.painter()
                        .circle_filled(dot_r.center(), 2.8, tp.accent_secondary);
                    ui.label(
                        RichText::new(format!("待发送附件 · {} 项", tray.len()))
                            .size(10.2)
                            .color(glass.text_mid),
                    )
                    .on_hover_text("尚未消耗对话额度，发送消息时一并附带");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if pet_ghost_button(ui, "清空", Some(glass.text_dim), 10.0, glass)
                            .on_hover_text("清空全部待发送附件（也可直接按 Esc）")
                            .clicked()
                        {
                            *clear_all_out = true;
                        }
                    });
                });
                ScrollArea::horizontal()
                    .id_salt(scroll_id)
                    .max_height(24.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            for (idx, item) in tray.items.iter().enumerate() {
                                let (chip_label, dot_col, hover_txt) = match item {
                                    StagedItem::Image {
                                        filename,
                                        bytes_len,
                                        staging,
                                        error,
                                        ..
                                    } => {
                                        let kb = (*bytes_len / 1024).max(1);
                                        if *staging {
                                            (
                                                format!("图 · {} (处理中)", truncate_chars(filename, 11)),
                                                palette::AMBER,
                                                format!("正在准备图片附件：{filename} ({kb} KB)"),
                                            )
                                        } else if let Some(err) = error {
                                            (
                                                format!("图 · {} (失败)", truncate_chars(filename, 11)),
                                                palette::SOFT_RED,
                                                format!("图片暂存失败（{filename}）：{err}"),
                                            )
                                        } else {
                                            (
                                                format!("图 · {} ({kb}KB)", truncate_chars(filename, 11)),
                                                palette::NEON_CYAN,
                                                format!("已就绪图片附件：{filename} ({kb} KB)"),
                                            )
                                        }
                                    }
                                    StagedItem::ExternalFile { path, display_name } => (
                                        format!("文 · {}", truncate_chars(display_name, 14)),
                                        tp.accent_secondary,
                                        format!(
                                            "只读文件：{}\n发送时将仅授予本次会话只读权限",
                                            path.display()
                                        ),
                                    ),
                                    StagedItem::TextQuote { source_label, text } => (
                                        format!(
                                            "引 · {}: {}",
                                            truncate_chars(source_label, 8),
                                            truncate_chars(text, 12)
                                        ),
                                        tp.accent_primary,
                                        format!(
                                            "引用来自「{source_label}」:\n{}",
                                            truncate_chars(text, 220)
                                        ),
                                    ),
                                };
                                Frame::NONE
                                    .fill(glass.surface_well)
                                    .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let (dr, _) = ui.allocate_exact_size(
                                                vec2(5.0, 5.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(dr.center(), 2.2, dot_col);
                                            ui.label(
                                                RichText::new(chip_label)
                                                    .size(10.0)
                                                    .color(glass.text_hi),
                                            )
                                            .on_hover_text(hover_txt);
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("x")
                                                            .size(9.8)
                                                            .color(glass.text_dim),
                                                    )
                                                    .frame(false),
                                                )
                                                .on_hover_text("移除此项")
                                                .clicked()
                                            {
                                                *remove_idx_out = Some(idx);
                                            }
                                        });
                                    });
                            }
                        });
                    });
            });
        });
}

/// 规划关闭柔接管弹窗触发 0-LLM 回灌的参数 `(task_id, foreground_sid, summary_note)`。
pub(crate) fn plan_close_delegation_modal(
    task_id: Option<&str>,
    foreground_sid: Option<&str>,
    reply_text: &str,
) -> Option<(String, String, Option<String>)> {
    let tid = task_id.map(str::trim).filter(|s| !s.is_empty())?.to_string();
    let fg = foreground_sid
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let trimmed_reply = reply_text.trim();
    let note = if trimmed_reply.is_empty() {
        None
    } else {
        Some(truncate_chars(trimmed_reply, 160))
    };
    Some((tid, fg, note))
}

/// 归一化路线 A 工具策略：未知或空值一律回到 `delegate-only`，明确保留用户显式选择的 `none` / `memory-readonly`。
pub(crate) fn normalize_companion_tool_policy(raw: &str) -> String {
    match raw.trim() {
        "delegate-only" | "none" | "memory-readonly" => raw.trim().to_string(),
        _ => "delegate-only".to_string(),
    }
}

/// 水合后端下发的 `CompanionPrefsDto.tool_policy`：
/// 若用户从未显式保存过 `"none"`（`tool_policy_explicit == false`），
/// 桌面路线 A 保持默认 `"delegate-only"` 避免旧默认 `"none"` 覆盖自动委派；
/// 若用户显式选择过 `"none"` / `"memory-readonly"`，则完整尊重用户选择。
pub(crate) fn hydrate_companion_tool_policy(raw: &str, explicit: bool) -> String {
    if !explicit && (raw.trim().is_empty() || raw.trim().eq_ignore_ascii_case("none")) {
        return "delegate-only".to_string();
    }
    normalize_companion_tool_policy(raw)
}

/// Node `recentTasks` 按时间顺序 append 到队尾，必须从尾部倒序检索最新已完工任务。
pub(crate) fn latest_completed_task(st: &DelegationStatusDto) -> Option<&DelegatedTaskSummaryDto> {
    st.recent_tasks
        .iter()
        .rev()
        .find(|t| t.status == "completed" && !t.id.is_empty())
}

/// 自动弹出柔接管抽屉仅针对最新完工且尚未结案（`closed_at.is_none()`）的任务，避免重开已结案旧任务。
pub(crate) fn latest_unclosed_completed_task(
    st: &DelegationStatusDto,
) -> Option<&DelegatedTaskSummaryDto> {
    st.recent_tasks
        .iter()
        .rev()
        .find(|t| t.status == "completed" && !t.id.is_empty() && t.closed_at.is_none())
}

/// 关闭柔接管时挑选目标 `task_id`：显式绑定优先，否则倒序取最新未结案完工任务 → 最新完工任务 → 运行中任务 → 队尾任务。
pub(crate) fn pick_close_modal_task_id(
    explicit: Option<&str>,
    st: Option<&DelegationStatusDto>,
) -> Option<String> {
    if let Some(tid) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(tid.to_string());
    }
    let st = st?;
    latest_unclosed_completed_task(st)
        .or_else(|| latest_completed_task(st))
        .or(st.running_task.as_ref())
        .or(st.recent_tasks.last())
        .map(|t| t.id.trim().to_string())
        .filter(|id| !id.is_empty())
}

/// 当后台队列仍有运行中的委派任务时，禁止前端再并发向固定 `workerSid` 直发追问回合。
pub(crate) fn is_worker_busy_for_followup(st: Option<&DelegationStatusDto>) -> bool {
    st.is_some_and(|s| s.running_task.is_some())
}

fn extract_latest_assistant_reply(frames: &[crate::models::SessionFrame]) -> Option<String> {
    for f in frames.iter().rev() {
        let ty = f.frame_type.trim().to_ascii_lowercase();
        if matches!(ty.as_str(), "assistant" | "text" | "reply" | "assistant_text") {
            let body = f.content_text();
            let clean = body.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

/// 从会话帧中提取专注模式对话流 `(is_user, text)`（最近 40 条，剥离首部 `[act:xxx]` 标记）。
fn extract_focus_conversation_messages(
    frames: &[crate::models::SessionFrame],
) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    for f in frames {
        let ty = f.frame_type.trim().to_ascii_lowercase();
        let is_user = match ty.as_str() {
            "user" => true,
            "assistant" | "text" | "reply" | "assistant_text" => false,
            _ => continue,
        };
        let raw = f.content_text();
        let clean = if is_user {
            raw.trim()
        } else {
            strip_leading_action_tag(&raw).trim()
        };
        if !clean.is_empty() {
            out.push((is_user, clean.to_string()));
        }
    }
    if out.len() > 40 {
        let drop_n = out.len() - 40;
        out.drain(..drop_n);
    }
    out
}

/// 美化专注模式中的用户消息：若该轮消息源自伴聊后台委派信封（`<delegated_task ...>`），
/// 自动提取「本轮用户原始输入」净正文并返回 `is_delegated = true`，避免界面展示冗长 XML 包裹。
pub(crate) fn clean_focus_user_display_text(raw: &str) -> (&str, bool) {
    let trimmed = raw.trim();
    if !trimmed.starts_with("<delegated_task") {
        return (trimmed, false);
    }
    let body = trimmed
        .strip_suffix("</delegated_task>")
        .unwrap_or(trimmed)
        .trim();
    if let Some(idx) = body.find("【本轮用户原始输入】") {
        let after = body[idx + "【本轮用户原始输入】".len()..].trim();
        if !after.is_empty() {
            return (after, true);
        }
    }
    (trimmed, true)
}

fn session_display_label(sessions: &[SessionMeta], sid: &str) -> String {
    if let Some(meta) = sessions.iter().find(|s| s.id == sid) {
        if let Some(title) = meta
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return truncate_chars(title, 22);
        }
        let short_tail: String = sid.chars().rev().take(6).collect::<String>().chars().rev().collect();
        if let Some(role) = meta.role.as_deref() {
            match role {
                "companion" => return format!("桌宠伴聊 · {short_tail}"),
                "delegated" => return format!("后台任务 · {short_tail}"),
                _ => {}
            }
        }
        return format!("主会话 · {short_tail}");
    }
    let short_tail: String = sid.chars().rev().take(8).collect::<String>().chars().rev().collect();
    format!("会话 · {short_tail}")
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let single_line = raw.replace(['\r', '\n'], " ");
    let trimmed = single_line.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed.chars().take(max_chars.saturating_sub(3).max(1)).collect();
        format!("{prefix}...")
    }
}

/// HIGH-2：单次 `Esc` / 取消键在整帧内的层级动作枚举（每帧最多消费一层）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PetEscapeAction {
    CancelVoice,
    StopTts,
    CloseSettings,
    CancelWriteBack,
    CloseSoftModal,
    ClearStagingTray,
    CloseInputWing,
    None,
}

/// HIGH-2：`PetApp` 取消键当前各层可见/激活状态快照。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PetEscapeState {
    pub voice_active: bool,
    pub tts_active: bool,
    pub settings_open: bool,
    pub pending_writeback: bool,
    pub soft_modal_expanded: bool,
    pub staging_non_empty: bool,
    pub input_open: bool,
}

/// HIGH-2 纯函数：严格按「录音 -> 播报 -> 设置窗 -> 写回确认 -> 柔接管 -> 暂存槽 -> 关闭输入侧翼」优先级消费一层；
/// 若本帧已消费过（`already_consumed_this_frame == true`），同一帧内任何子视口一律返回 `None`，根治双消费。
pub(crate) fn decide_pet_escape_action(
    st: PetEscapeState,
    already_consumed_this_frame: bool,
) -> PetEscapeAction {
    if already_consumed_this_frame {
        return PetEscapeAction::None;
    }
    if st.voice_active {
        PetEscapeAction::CancelVoice
    } else if st.tts_active {
        PetEscapeAction::StopTts
    } else if st.settings_open {
        PetEscapeAction::CloseSettings
    } else if st.pending_writeback {
        PetEscapeAction::CancelWriteBack
    } else if st.soft_modal_expanded {
        PetEscapeAction::CloseSoftModal
    } else if st.staging_non_empty {
        PetEscapeAction::ClearStagingTray
    } else if st.input_open {
        PetEscapeAction::CloseInputWing
    } else {
        PetEscapeAction::None
    }
}

/// MEDIUM-3：收集本机 Core `dataDir` 候选路径列表，传入 `validate_dropped_path_with_sensitive_dirs`
/// 阻断图片直接 `std::fs::read` 绕过 Node 侧敏感目录保护。
pub(crate) fn collect_core_sensitive_dirs(
    prefs_dir: &Path,
    app_root: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if !prefs_dir.as_os_str().is_empty() {
        dirs.push(prefs_dir.to_path_buf());
    }
    if let Some(root) = app_root {
        let d = root.join("data");
        if !dirs.iter().any(|x| x == &d) {
            dirs.push(d);
        }
        let code_dir = resolve_code_dir(root);
        if code_dir != root {
            let cd = code_dir.join("data");
            if !dirs.iter().any(|x| x == &cd) {
                dirs.push(cd);
            }
        }
    }
    dirs
}

/// MEDIUM-1：统一格式化 `/api/companion/grant-read-paths` 失败或部分被拒提示，
/// 绝不静默吞掉 `ok: false`（如只读模式 403 `SOUL_READONLY`）。
pub(crate) fn format_read_paths_grant_warning(
    result: &Result<GrantReadPathsResponseDto, String>,
) -> Option<String> {
    match result {
        Ok(resp) if !resp.ok => {
            let detail = resp
                .why
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| resp.error.as_deref().filter(|s| !s.trim().is_empty()))
                .or_else(|| resp.code.as_deref().filter(|s| !s.trim().is_empty()))
                .unwrap_or("服务端拒绝外部路径白名单授权");
            Some(format!("外部文件授权受限：{detail}"))
        }
        Ok(resp) if !resp.rejected.is_empty() => {
            let reasons: Vec<String> = resp
                .rejected
                .iter()
                .take(2)
                .map(|r| {
                    if r.reason.trim().is_empty() {
                        if r.code.trim().is_empty() {
                            "路径未通过授权策略".to_string()
                        } else {
                            r.code.clone()
                        }
                    } else {
                        r.reason.clone()
                    }
                })
                .collect();
            Some(format!("部分外部文件被拒绝：{}", reasons.join("；")))
        }
        Ok(_) => None,
        Err(err) => Some(format!("外部文件白名单授权失败：{err}")),
    }
}

/// Phase 1 `--pet-wing` 轻量独立非透明实心侧翼窗口应用（WGL 多视口异常回退入口）：
/// - 强制非透明实心窗口（`with_transparent(false)` + Win11 DWM 圆角）原生承载中文 IME；
/// - 复用与主窗/`--pet` 相同的 Core HTTP API 与 Token，绝不拉起 1360x860 主工作台；
/// - 完整支持显式双脑切换（路线A / 路线B）、后台委派进度条与柔接管追问抽屉。
pub struct PetWingApp {
    cfg: LaunchConfig,
    prefs_dir: PathBuf,
    pet_prefs: PetPrefs,
    api: ApiHub,
    _lifecycle: CoreLifecycle,
    window_title: String,
    window_hwnd: isize,
    wing_acrylic_active: bool,
    last_wing_size_dp: Option<(f32, f32)>,

    online: bool,
    session_id: Option<String>,
    creating_session: bool,
    pending_message: Option<PendingPetSubmission>,
    brain_mode: BrainModeKind,
    bound_session_id: Option<String>,
    available_sessions: Vec<SessionMeta>,
    companion_prefs: CompanionPrefsDto,
    bus_commands: Vec<CompanionBusCommandDto>,
    bus_commands_last_fetch: Instant,
    at_menu_state: AtCommandMenuState,
    delegation_status: Option<DelegationStatusDto>,

    // Phase 2：0-Token 多模态暂存槽 + 后台选区/截屏/另存为任务通道
    staging_tray: StagingTray,
    bg_tx: mpsc::Sender<BackgroundTaskResult>,
    bg_rx: mpsc::Receiver<BackgroundTaskResult>,
    capture_busy: bool,
    save_dialog_busy: bool,
    pending_writeback: Option<PendingWriteBackConfirm>,
    writeback_busy: bool,

    input_text: String,
    input_focus_pending: bool,
    streaming: bool,
    last_reply_preview: String,
    soft_modal_expanded: bool,
    soft_modal_task_id: Option<String>,
    soft_modal_worker_sid: Option<String>,
    soft_modal_reply_text: String,
    worker_followup_input: String,
    worker_streaming: bool,
    worker_stream_buf: String,
    active_stream_target: ActiveStreamTarget,
    last_user_input_for_replace: Option<(String, Option<String>, Option<String>)>,
    queue_full_replace_ready: bool,

    status_hint: Option<(String, bool, Instant)>,
    elapsed: f32,
    last_poll: Instant,
}

impl PetWingApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: LaunchConfig,
        api: ApiHub,
        mut lifecycle: CoreLifecycle,
    ) -> Self {
        Win32PetWindowBridge::enable_per_monitor_v2_dpi();
        lifecycle.stop_on_exit = false;

        let prefs_dir = resolve_desktop_prefs_dir(cfg.app_root.as_deref());
        let pet_prefs = load_pet_prefs(&prefs_dir);
        let saved_theme = pet_prefs
            .theme
            .as_deref()
            .map(ThemeId::from_str_id)
            .unwrap_or_else(|| load_desktop_theme_pref(&prefs_dir));

        set_active_theme(saved_theme);
        cc.egui_ctx.set_theme(if saved_theme.is_light() {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        apply_theme_for(&cc.egui_ctx, saved_theme);
        let _ = install_cjk_fonts(&cc.egui_ctx);
        api.attach_egui_ctx(cc.egui_ctx.clone());

        api.fetch_health();
        api.fetch_sessions();
        api.fetch_companion_state();
        api.fetch_delegation_status();

        let initial_sid = cfg
            .pet_wing_session_id
            .clone()
            .or_else(|| pet_prefs.session_id.clone());
        let initial_brain_mode = pet_prefs
            .brain_mode
            .as_deref()
            .map(BrainModeKind::from_str_id)
            .unwrap_or(BrainModeKind::RouteA);
        let initial_bound = pet_prefs.bound_session_id.clone();

        let companion_prefs = CompanionPrefsDto {
            persona_mode: "custom".to_string(),
            length_preset: "normal".to_string(),
            tool_policy: "delegate-only".to_string(),
            tool_policy_explicit: false,
            enable_action_tag: true,
            enable_mood: false,
            asr: CompanionAsrPrefsDto::default(),
            watch: CompanionWatchPrefsDto::default(),
            bus: CompanionBusPrefsDto::default(),
            brain_mode: initial_brain_mode.code().to_string(),
            bound_session_id: initial_bound.clone(),
        };

        let (bg_tx, bg_rx) = mpsc::channel();

        Self {
            cfg,
            prefs_dir,
            pet_prefs,
            api,
            _lifecycle: lifecycle,
            window_title: format!("AgentSoul Pet Wing v{APP_VERSION}"),
            window_hwnd: 0,
            wing_acrylic_active: false,
            last_wing_size_dp: None,
            online: false,
            session_id: initial_sid,
            creating_session: false,
            pending_message: None,
            brain_mode: initial_brain_mode,
            bound_session_id: initial_bound,
            available_sessions: Vec::new(),
            companion_prefs,
            bus_commands: Vec::new(),
            bus_commands_last_fetch: Instant::now() - Duration::from_secs(10),
            at_menu_state: AtCommandMenuState::default(),
            delegation_status: None,
            staging_tray: StagingTray::default(),
            bg_tx,
            bg_rx,
            capture_busy: false,
            save_dialog_busy: false,
            pending_writeback: None,
            writeback_busy: false,
            input_text: String::new(),
            input_focus_pending: true,
            streaming: false,
            last_reply_preview: String::new(),
            soft_modal_expanded: false,
            soft_modal_task_id: None,
            soft_modal_worker_sid: None,
            soft_modal_reply_text: String::new(),
            worker_followup_input: String::new(),
            worker_streaming: false,
            worker_stream_buf: String::new(),
            active_stream_target: ActiveStreamTarget::Foreground,
            last_user_input_for_replace: None,
            queue_full_replace_ready: false,
            status_hint: None,
            elapsed: 0.0,
            last_poll: Instant::now(),
        }
    }

    fn set_hint(&mut self, msg: impl Into<String>, ok: bool) {
        self.status_hint = Some((msg.into(), ok, Instant::now() + Duration::from_secs(3)));
    }

    /// HIGH-3：从磁盘同步主桌宠设置窗刚修改的 `writeback_enabled`，关闭时立刻撤销待确认写回。
    fn sync_writeback_pref_from_disk(&mut self) {
        let disk = load_pet_prefs(&self.prefs_dir);
        self.pet_prefs.writeback_enabled = disk.writeback_enabled;
        if !self.pet_prefs.writeback_enabled {
            self.pending_writeback = None;
        }
    }

    /// HIGH-3：保存脑模式前先读盘合并最新 `PetPrefs`，仅更新双脑与绑定会话字段，绝不覆盖主窗设置项（如 `writeback_enabled`）。
    fn persist_brain_prefs(&mut self) {
        let mut merged = load_pet_prefs(&self.prefs_dir);
        merged.session_id = self.session_id.clone();
        merged.brain_mode = Some(self.brain_mode.code().to_string());
        merged.bound_session_id = self.bound_session_id.clone();
        self.pet_prefs = merged.clone();
        let _ = save_pet_prefs(&self.prefs_dir, &merged);
    }

    fn has_delegation_banner(&self) -> bool {
        if self.soft_modal_expanded || self.queue_full_replace_ready {
            return true;
        }
        self.delegation_status.as_ref().is_some_and(|st| {
            st.running_task.is_some()
                || st.queued_task.is_some()
                || st.recent_tasks.iter().any(|t| t.status == "completed")
        })
    }

    fn switch_brain_mode(&mut self, next: BrainModeKind, bound_sid: Option<String>) {
        if let Some(sid) = bound_sid.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            self.bound_session_id = Some(sid);
        }
        if next == BrainModeKind::RouteB && self.bound_session_id.is_none() {
            self.bound_session_id = self
                .available_sessions
                .iter()
                .find(|s| Some(s.id.as_str()) != self.session_id.as_deref())
                .or_else(|| self.available_sessions.first())
                .map(|s| s.id.clone());
            self.api.fetch_sessions();
        }
        self.brain_mode = next;
        self.companion_prefs.brain_mode = next.code().to_string();
        self.companion_prefs.bound_session_id = self.bound_session_id.clone();
        self.api.set_companion_brain_mode(
            next.code().to_string(),
            self.bound_session_id.clone(),
            Some(self.soft_modal_expanded),
        );
        self.persist_brain_prefs();
        self.set_hint(format!("已切换至{}", next.label_zh()), true);
    }

    fn active_target_session_id(&self) -> Option<String> {
        match self.brain_mode {
            BrainModeKind::RouteA => self.session_id.clone(),
            BrainModeKind::RouteB => self.bound_session_id.clone(),
        }
    }

    fn stage_image_into_tray(&mut self, filename: String, bytes: Vec<u8>) {
        if bytes.len() > MAX_STAGE_IMAGE_BYTES {
            self.set_hint(
                format!(
                    "图片体积 {:.2}MB 超过 8MB 暂存上限，已拒收（严禁静默压缩）",
                    bytes.len() as f64 / (1024.0 * 1024.0)
                ),
                false,
            );
            return;
        }
        let Some(detected_mime) = detect_image_mime(&bytes) else {
            self.set_hint("仅支持 PNG / JPEG / GIF / WEBP 有效图像，魔数校验未通过", false);
            return;
        };
        let bytes_len = bytes.len();
        match self.staging_tray.push_image_pending(
            filename.clone(),
            detected_mime.to_string(),
            bytes_len,
        ) {
            Ok(client_id) => {
                let sid = self.active_target_session_id();
                self.api.stage_attachment_async_with_session(
                    client_id,
                    filename.clone(),
                    detected_mime.to_string(),
                    bytes,
                    sid,
                );
                self.set_hint(
                    format!("已暂存图片 {filename} ({} KB)", (bytes_len / 1024).max(1)),
                    true,
                );
            }
            Err(e) => self.set_hint(e, false),
        }
    }

    fn handle_dropped_path(&mut self, path: &Path) {
        let extra_dirs = collect_core_sensitive_dirs(&self.prefs_dir, self.cfg.app_root.as_deref());
        match validate_dropped_path_with_sensitive_dirs(path, &extra_dirs) {
            DroppedPathVerdict::RejectedSensitive(reason) => {
                self.set_hint(format!("已拦截敏感路径：{reason}"), false);
            }
            DroppedPathVerdict::ImageFile(img_path) => {
                let Ok(meta) = std::fs::metadata(&img_path) else {
                    self.set_hint(format!("无法读取图片文件：{}", img_path.display()), false);
                    return;
                };
                if meta.len() > MAX_STAGE_IMAGE_BYTES as u64 {
                    self.set_hint(
                        format!(
                            "图片体积 {:.2}MB 超过 8MB 暂存上限，已拒收（严禁静默压缩）",
                            meta.len() as f64 / (1024.0 * 1024.0)
                        ),
                        false,
                    );
                    return;
                }
                match std::fs::read(&img_path) {
                    Ok(bytes) => {
                        let fname = img_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image.png")
                            .to_string();
                        self.stage_image_into_tray(fname, bytes);
                    }
                    Err(e) => self.set_hint(format!("读取图片失败：{e}"), false),
                }
            }
            DroppedPathVerdict::ReadableExternalFile(file_path) => {
                match self.staging_tray.push_external_file(file_path) {
                    Ok(name) => self.set_hint(format!("已暂存只读文件 {name}（发送时授权）"), true),
                    Err(e) => self.set_hint(e, false),
                }
            }
        }
    }

    fn handle_egui_dropped_files(&mut self, files: Vec<egui::DroppedFile>) {
        for df in files {
            if let Some(p) = df.path {
                self.handle_dropped_path(&p);
            } else if let Some(b) = df.bytes {
                let fname = if df.name.trim().is_empty() {
                    "dropped-image.png".to_string()
                } else {
                    df.name
                };
                self.stage_image_into_tray(fname, b.to_vec());
            }
        }
    }

    fn spawn_capture_selection(&mut self, ctx: &egui::Context) {
        if self.capture_busy {
            return;
        }
        self.capture_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let pid = std::process::id();
        std::thread::spawn(move || {
            let out = capture_external_selection(pid);
            let _ = tx.send(BackgroundTaskResult::Selection(out));
            repaint.request_repaint();
        });
    }

    fn spawn_capture_screenshot(&mut self, ctx: &egui::Context) {
        if self.capture_busy {
            return;
        }
        self.capture_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let pid = std::process::id();
        std::thread::spawn(move || {
            let out = capture_window_or_screen_png(pid);
            let _ = tx.send(BackgroundTaskResult::Screenshot(out));
            repaint.request_repaint();
        });
    }

    fn spawn_save_reply_dialog(&mut self, ctx: &egui::Context, content: String) {
        if self.save_dialog_busy {
            return;
        }
        if content.trim().is_empty() {
            self.set_hint("当前暂无可保存的正文内容", false);
            return;
        }
        self.save_dialog_busy = true;
        let default_name = self
            .soft_modal_task_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|tid| format!("agentsoul-{tid}.md"))
            .unwrap_or_else(|| "agentsoul-reply.md".to_string());
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let res = save_text_with_dialog(&default_name, &content);
            let _ = tx.send(BackgroundTaskResult::SavedFile(res));
            repaint.request_repaint();
        });
    }

    /// Phase 3：受控输出写回第一步——仅探测目标外部窗口并弹出二次确认条，绝不直接发送粘贴按键。
    fn spawn_writeback_probe(&mut self, ctx: &egui::Context, raw_content: String) {
        self.sync_writeback_pref_from_disk();
        if !self.pet_prefs.writeback_enabled {
            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
            return;
        }
        if self.writeback_busy {
            return;
        }
        let clean = sanitize_writeback_text(&raw_content, MAX_WRITEBACK_TEXT_BYTES);
        if clean.trim().is_empty() {
            self.set_hint("当前暂无可写回的正文内容", false);
            return;
        }
        self.writeback_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        let self_pid = std::process::id();
        std::thread::spawn(move || {
            let guard = inspect_target_window_for_writeback(self_pid);
            let _ = tx.send(BackgroundTaskResult::WriteBackProbe { guard, text: clean });
            repaint.request_repaint();
        });
    }

    /// Phase 3：用户显式点击「确认写入」后，在后台线程带 TOCTOU 复检与 RAII 剪贴板恢复执行单次安全写回（永不发 Enter）。
    fn confirm_pending_writeback(&mut self, ctx: &egui::Context) {
        self.sync_writeback_pref_from_disk();
        let Some(req) = self.pending_writeback.take() else {
            if !self.pet_prefs.writeback_enabled {
                self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
            }
            return;
        };
        let enabled = self.pet_prefs.writeback_enabled;
        if !enabled {
            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
            return;
        }
        if self.writeback_busy {
            return;
        }
        self.writeback_busy = true;
        let tx = self.bg_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let outcome = write_back_text_to_target_window(enabled, req.target_hwnd, &req.text);
            let _ = tx.send(BackgroundTaskResult::WriteBackDone(outcome));
            repaint.request_repaint();
        });
    }

    fn drain_background_tasks(&mut self) {
        while let Ok(res) = self.bg_rx.try_recv() {
            match res {
                BackgroundTaskResult::Selection(outcome) => {
                    self.capture_busy = false;
                    match outcome {
                        SelectionCaptureOutcome::BlockedPrivacy(msg) => self.set_hint(msg, false),
                        SelectionCaptureOutcome::Text { text, source_app } => {
                            match self.staging_tray.push_text_quote(source_app.clone(), text) {
                                Ok(()) => self.set_hint(
                                    format!("已采集来自「{source_app}」的选区引用"),
                                    true,
                                ),
                                Err(e) => self.set_hint(e, false),
                            }
                        }
                        SelectionCaptureOutcome::Empty => {
                            self.set_hint("未检测到外部窗口选中文本", false);
                        }
                        SelectionCaptureOutcome::Failed(err) => {
                            self.set_hint(format!("取选区失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::Screenshot(outcome) => {
                    self.capture_busy = false;
                    match outcome {
                        ScreenCaptureOutcome::BlockedPrivacy(msg) => self.set_hint(msg, false),
                        ScreenCaptureOutcome::TooLarge { bytes, limit } => {
                            self.set_hint(
                                format!(
                                    "截屏 PNG 体积 {:.2}MB 超过 {}MB 上限，已拒收",
                                    bytes as f64 / (1024.0 * 1024.0),
                                    limit / (1024 * 1024)
                                ),
                                false,
                            );
                        }
                        ScreenCaptureOutcome::Png {
                            bytes,
                            filename,
                            source_app,
                            width,
                            height,
                        } => {
                            self.stage_image_into_tray(filename, bytes);
                            if !self.staging_tray.is_empty() {
                                self.set_hint(
                                    format!("已截取「{source_app}」({width}x{height}) 进暂存槽"),
                                    true,
                                );
                            }
                        }
                        ScreenCaptureOutcome::Failed(err) => {
                            self.set_hint(format!("截屏失败：{err}"), false);
                        }
                    }
                }
                BackgroundTaskResult::SavedFile(res) => {
                    self.save_dialog_busy = false;
                    match res {
                        Ok(Some(p)) => self.set_hint(format!("已安全另存为：{}", p.display()), true),
                        Ok(None) => self.set_hint("已取消另存为", true),
                        Err(err) => self.set_hint(format!("另存为失败：{err}"), false),
                    }
                }
                BackgroundTaskResult::PickedFocusBg(_) => {}
                BackgroundTaskResult::WriteBackProbe { guard, text } => {
                    self.writeback_busy = false;
                    self.sync_writeback_pref_from_disk();
                    if !self.pet_prefs.writeback_enabled {
                        self.pending_writeback = None;
                        continue;
                    }
                    match guard {
                        WriteBackWindowGuard::Allowed {
                            hwnd,
                            app_label,
                            proc_name,
                            category,
                        } => {
                            let preview = truncate_chars(&text, 64);
                            let multiline_ide_warn =
                                should_warn_multiline_ide_writeback(&proc_name, &category, &text);
                            self.pending_writeback = Some(PendingWriteBackConfirm {
                                target_hwnd: hwnd,
                                app_label: app_label.clone(),
                                proc_name,
                                text,
                                preview,
                                multiline_ide_warn,
                            });
                            self.set_hint(
                                format!("已就绪：确认后粘贴至「{app_label}」（不自动回车）"),
                                true,
                            );
                        }
                        WriteBackWindowGuard::BlockedPrivacy(msg)
                        | WriteBackWindowGuard::BlockedHighRisk(msg) => {
                            self.pending_writeback = None;
                            self.set_hint(msg, false);
                        }
                        WriteBackWindowGuard::NoTargetWindow => {
                            self.pending_writeback = None;
                            self.set_hint("未检测到可写回的外部应用窗口", false);
                        }
                    }
                }
                BackgroundTaskResult::WriteBackDone(outcome) => {
                    self.writeback_busy = false;
                    match outcome {
                        WriteBackOutcome::Written { target_app, chars } => {
                            self.set_hint(
                                format!("已粘贴至「{target_app}」（{chars} 字）"),
                                true,
                            );
                        }
                        WriteBackOutcome::Disabled => {
                            self.set_hint(WRITEBACK_DISABLED_MESSAGE, false);
                        }
                        WriteBackOutcome::EmptyText => {
                            self.set_hint("写回正文为空，已取消", false);
                        }
                        WriteBackOutcome::BlockedPrivacy(msg)
                        | WriteBackOutcome::BlockedHighRisk(msg)
                        | WriteBackOutcome::TargetChanged(msg)
                        | WriteBackOutcome::Failed(msg) => {
                            self.set_hint(msg, false);
                        }
                    }
                }
            }
        }
    }

    fn submit_message(&mut self, text: String) -> bool {
        if self.staging_tray.is_empty() {
            if let Some((token, opt_args)) = parse_leading_at_mention(&text) {
                if let Some(cmd) = match_exact_bus_command(&self.bus_commands, &token).cloned() {
                    if !self.companion_prefs.bus.enabled {
                        self.set_hint("开放接口总开关已关闭，可在设置页重新开启", false);
                        return false;
                    }
                    self.at_menu_state = AtCommandMenuState::default();
                    self.api.invoke_companion_bus_command(
                        cmd.id,
                        opt_args.unwrap_or_default(),
                        text.trim().to_string(),
                        self.session_id.clone(),
                    );
                    return true;
                }
            }
        }

        let payload = match self.staging_tray.prepare_turn_payload(&text) {
            Ok(p) => p,
            Err(StagingPrepareError::StagingInFlight) => {
                self.set_hint("图片仍在暂存上传中，请稍候 1 秒后再发送", false);
                return false;
            }
            Err(StagingPrepareError::HasFailedImage(err)) => {
                self.set_hint(format!("存在暂存失败的图片（{err}），请先点 x 移除"), false);
                return false;
            }
            Err(StagingPrepareError::EmptySubmission) => {
                if !self.staging_tray.is_empty() {
                    self.set_hint("请输入想让我怎么处理的指令后再发送", false);
                }
                return false;
            }
        };

        if self.brain_mode == BrainModeKind::RouteB {
            match build_pet_turn_request_with_staging(
                BrainModeKind::RouteB,
                self.session_id.as_deref(),
                self.bound_session_id.as_deref(),
                &text,
                &self.companion_prefs,
                &self.staging_tray,
            ) {
                Ok((req, granted)) => {
                    if !granted.is_empty() {
                        self.api.grant_read_paths(req.session_id.clone(), granted);
                    }
                    self.staging_tray.clear();
                    self.active_stream_target = ActiveStreamTarget::Foreground;
                    self.streaming = true;
                    self.last_reply_preview.clear();
                    self.api.start_turn_stream_with_request(req);
                    return true;
                }
                Err(e) => {
                    self.set_hint(e, false);
                    return false;
                }
            }
        }

        self.last_user_input_for_replace = Some((payload.composed_text.clone(), None, None));
        if let Some(sid) = self.session_id.clone() {
            if !payload.granted_read_paths.is_empty() {
                self.api
                    .grant_read_paths(sid.clone(), payload.granted_read_paths.clone());
            }
            self.staging_tray.clear();
            if let Ok(req) = build_pet_turn_request(
                BrainModeKind::RouteA,
                Some(&sid),
                self.bound_session_id.as_deref(),
                payload.composed_text,
                &self.companion_prefs,
            ) {
                self.active_stream_target = ActiveStreamTarget::Foreground;
                self.streaming = true;
                self.last_reply_preview.clear();
                self.api.start_turn_stream_with_request(
                    req.with_attachments_and_grants(payload.attachments, payload.granted_read_paths),
                );
            }
        } else {
            self.staging_tray.clear();
            self.pending_message = Some(PendingPetSubmission {
                text: payload.composed_text,
                attachments: payload.attachments,
                granted_read_paths: payload.granted_read_paths,
            });
            if !self.creating_session {
                self.creating_session = true;
                self.api.create_session(Some("桌宠陪伴".to_string()));
            }
            self.set_hint("正在创建伴随会话...", true);
        }
        true
    }

    fn drain_events(&mut self) {
        while let Some(ev) = self.api.try_recv() {
            if let ApiEvent::Health { result, .. } = ev {
                self.online = result.map(|h| h.ok).unwrap_or(false);
            }
        }
        while let Some(ev) = self.api.try_recv_ext() {
            match ev {
                ApiExtEvent::Sessions(Ok(list)) => {
                    self.available_sessions = list.sessions;
                }
                ApiExtEvent::SessionCreated(res) => {
                    self.creating_session = false;
                    match res {
                        Ok(resp) => {
                            if let Some(sess) = resp.session {
                                let sid = sess.id;
                                self.session_id = Some(sid.clone());
                                self.persist_brain_prefs();
                                if let Some(pending) = self.pending_message.take() {
                                    if !pending.granted_read_paths.is_empty() {
                                        self.api.grant_read_paths(
                                            sid.clone(),
                                            pending.granted_read_paths.clone(),
                                        );
                                    }
                                    if let Ok(req) = build_pet_turn_request(
                                        BrainModeKind::RouteA,
                                        Some(&sid),
                                        self.bound_session_id.as_deref(),
                                        pending.text,
                                        &self.companion_prefs,
                                    ) {
                                        self.active_stream_target = ActiveStreamTarget::Foreground;
                                        self.streaming = true;
                                        self.last_reply_preview.clear();
                                        self.api.start_turn_stream_with_request(
                                            req.with_attachments_and_grants(
                                                pending.attachments,
                                                pending.granted_read_paths,
                                            ),
                                        );
                                    }
                                }
                            } else {
                                self.pending_message = None;
                                let err_msg = resp
                                    .error
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| "创建陪伴会话失败".to_string());
                                self.set_hint(err_msg, false);
                            }
                        }
                        Err(e) => {
                            self.pending_message = None;
                            self.set_hint(format!("创建会话失败：{e}"), false);
                        }
                    }
                }
                ApiExtEvent::AttachmentStaged { client_id, result } => {
                    let err_msg = result.as_ref().err().cloned();
                    let matched = self.staging_tray.apply_image_staged(&client_id, result);
                    if matched {
                        if let Some(err) = err_msg {
                            self.set_hint(format!("图片暂存失败：{err}"), false);
                        }
                    }
                }
                ApiExtEvent::ReadPathsGranted { result } => {
                    if let Some(warn) = format_read_paths_grant_warning(&result) {
                        self.set_hint(warn, false);
                    }
                }
                ApiExtEvent::SessionFrames {
                    session_id,
                    result: Ok(resp),
                } => {
                    if self.soft_modal_worker_sid.as_deref() == Some(session_id.as_str()) {
                        if let Some(latest) = extract_latest_assistant_reply(&resp.frames) {
                            self.soft_modal_reply_text = latest;
                        }
                    }
                }
                ApiExtEvent::CompanionState(Ok(st)) if st.ok => {
                    self.companion_prefs = st.prefs;
                    self.companion_prefs.tool_policy = hydrate_companion_tool_policy(
                        &self.companion_prefs.tool_policy,
                        self.companion_prefs.tool_policy_explicit,
                    );
                    if let Some(del) = st.delegation {
                        self.apply_delegation_status(del);
                    }
                    if let Some(bus_st) = st.bus {
                        self.bus_commands = bus_st.commands;
                        self.bus_commands_last_fetch = Instant::now();
                    }
                }
                ApiExtEvent::CompanionBusCommands(Ok(resp)) if resp.ok => {
                    self.bus_commands = resp.commands;
                    self.bus_commands_last_fetch = Instant::now();
                }
                ApiExtEvent::CompanionBusInvoked(res) => match res {
                    Ok(resp) if resp.ok => {
                        if !resp.text.trim().is_empty() {
                            self.last_reply_preview = resp.text.clone();
                        }
                        if !resp.badge.trim().is_empty() {
                            self.set_hint(format!("已触发 @{}", resp.badge.trim()), true);
                        }
                    }
                    Ok(resp) => self.set_hint(
                        resp.error
                            .unwrap_or_else(|| "插件指令执行失败".to_string()),
                        false,
                    ),
                    Err(e) => self.set_hint(format!("插件指令调用失败: {e}"), false),
                },
                ApiExtEvent::CompanionDelegationStatus(Ok(st)) if st.ok => {
                    self.apply_delegation_status(st);
                }
                ApiExtEvent::CompanionDelegationAborted(Ok(r)) if r.ok => {
                    self.set_hint("已中止当前后台任务", true);
                    self.api.fetch_delegation_status();
                }
                ApiExtEvent::CompanionDelegationReplaced(Ok(r)) if r.ok => {
                    self.queue_full_replace_ready = false;
                    self.set_hint("已替换排队中的后台任务", true);
                    self.api.fetch_delegation_status();
                }
                ApiExtEvent::CompanionDelegationModalClosed(Ok(r)) if r.ok => {
                    self.soft_modal_task_id = None;
                    self.api.fetch_delegation_status();
                }
                ApiExtEvent::TurnStream(sev) => match &self.active_stream_target {
                    ActiveStreamTarget::WorkerFollowup(wsid) => {
                        let wsid_owned = wsid.clone();
                        match sev {
                            TurnStreamEvent::Delta { delta_type, delta } if delta_type == "text" => {
                                self.worker_stream_buf.push_str(&delta);
                                self.soft_modal_reply_text = self.worker_stream_buf.clone();
                            }
                            TurnStreamEvent::Text { text } if !text.trim().is_empty() => {
                                self.worker_stream_buf = text.clone();
                                self.soft_modal_reply_text = text;
                            }
                            TurnStreamEvent::End { .. }
                            | TurnStreamEvent::Aborted { .. }
                            | TurnStreamEvent::Error { .. } => {
                                self.worker_streaming = false;
                                self.active_stream_target = ActiveStreamTarget::Foreground;
                                self.api.fetch_session_frames(wsid_owned, 16);
                                self.api.fetch_delegation_status();
                            }
                            _ => {}
                        }
                    }
                    ActiveStreamTarget::Foreground => match sev {
                        TurnStreamEvent::DelegatedTaskOpened {
                            task_id,
                            worker_sid,
                            reply_to_user,
                            queue_status,
                            ..
                        } => {
                            if !task_id.trim().is_empty() {
                                self.soft_modal_task_id = Some(task_id);
                            }
                            if !worker_sid.trim().is_empty() {
                                self.soft_modal_worker_sid = Some(worker_sid);
                            }
                            if !reply_to_user.trim().is_empty() {
                                self.last_reply_preview = reply_to_user;
                            }
                            let q = queue_status.to_ascii_lowercase();
                            if matches!(q.as_str(), "rejected_full" | "queue_full" | "full") {
                                self.queue_full_replace_ready = true;
                            }
                            self.api.fetch_delegation_status();
                        }
                        TurnStreamEvent::Delta { delta_type, delta } if delta_type == "text" => {
                            self.last_reply_preview.push_str(&delta);
                        }
                        TurnStreamEvent::Text { text } if !text.trim().is_empty() => {
                            self.last_reply_preview = text;
                        }
                        TurnStreamEvent::Error { message } => {
                            self.streaming = false;
                            self.set_hint(format!("发送失败：{message}"), false);
                        }
                        TurnStreamEvent::End { .. } | TurnStreamEvent::Aborted { .. } => {
                            self.streaming = false;
                        }
                        _ => {}
                    },
                },
                _ => {}
            }
        }
    }

    fn apply_delegation_status(&mut self, st: DelegationStatusDto) {
        if let Some(wsid) = st.worker_sid.as_deref().filter(|s| !s.trim().is_empty()) {
            if self.soft_modal_worker_sid.is_none() {
                self.soft_modal_worker_sid = Some(wsid.to_string());
            }
        }
        self.queue_full_replace_ready = st.running_task.is_some() && st.queued_task.is_some();
        self.delegation_status = Some(st);
    }
}

impl eframe::App for PetWingApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        sync_egui_theme_slot(ctx, active_theme());
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.10);
        self.elapsed += dt;

        if self.window_hwnd == 0 {
            self.window_hwnd = Win32PetWindowBridge::setup_standalone_wing_window(
                &self.window_title,
                self.cfg.pet_wing_anchor,
            );
            if self.window_hwnd != 0 {
                self.wing_acrylic_active = Win32PetWindowBridge::apply_standalone_wing_theme_backdrop(
                    self.window_hwnd,
                    active_theme(),
                );
            }
        }

        self.drain_events();
        self.drain_background_tasks();
        let wing_dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !wing_dropped.is_empty() {
            self.handle_egui_dropped_files(wing_dropped);
        }

        if self.last_poll.elapsed() >= Duration::from_secs(4) {
            self.last_poll = Instant::now();
            self.sync_writeback_pref_from_disk();
            self.api.fetch_health();
            self.api.fetch_delegation_status();
        }

        let has_hint = self
            .status_hint
            .as_ref()
            .is_some_and(|(_, _, until)| Instant::now() <= *until);
        let target_size = {
            let (w, mut h) = compute_input_wing_logical_size(
                self.brain_mode == BrainModeKind::RouteB,
                self.has_delegation_banner(),
                if self.soft_modal_expanded { 1.0 } else { 0.0 },
                !self.staging_tray.is_empty(),
            );
            let (at_q, at_arg) = at_menu_mode_for_input(
                &self.input_text,
                &self.bus_commands,
                &self.at_menu_state,
            );
            if let Some(q) = at_q {
                let rows = filter_bus_commands(&self.bus_commands, &q).len().min(5);
                h += if rows == 0 {
                    68.0
                } else {
                    44.0 + (rows as f32) * 32.0
                };
            } else if at_arg.is_some() {
                h += 34.0;
            }
            if !self.last_reply_preview.trim().is_empty() {
                h += 50.0;
            }
            if let Some(wb) = self.pending_writeback.as_ref() {
                h += 62.0 + if wb.multiline_ide_warn { 16.0 } else { 0.0 };
            }
            if has_hint {
                h += 18.0;
            }
            (w.max(INPUT_WING_WIDTH_DP), h)
        };
        if self.window_hwnd != 0 && self.last_wing_size_dp != Some(target_size) {
            let _ = Win32PetWindowBridge::resize_standalone_wing_physical(
                self.window_hwnd,
                target_size,
            );
            self.last_wing_size_dp = Some(target_size);
        }

        if parse_leading_at_mention(&self.input_text).is_some()
            && self.bus_commands_last_fetch.elapsed() >= Duration::from_secs(5)
        {
            self.bus_commands_last_fetch = Instant::now();
            self.api.fetch_companion_bus_commands();
        }
        let (mut wing_at_action, wing_at_consumed_esc) = handle_at_menu_keys(
            ctx,
            &self.input_text,
            &self.bus_commands,
            self.companion_prefs.bus.enabled,
            &mut self.at_menu_state,
        );

        let tp = active_palette();
        let glass = PetGlassTokens::for_theme(active_theme(), self.wing_acrylic_active);
        let esc_pressed = !wing_at_consumed_esc && ctx.input(|i| i.key_pressed(Key::Escape));
        let mut close_now = false;
        let mut clear_staging_now = false;
        let mut remove_staged_idx: Option<usize> = None;
        let mut capture_selection_now = false;
        let mut capture_screenshot_now = false;
        let mut copy_reply_text: Option<String> = None;
        let mut save_reply_text: Option<String> = None;
        let mut writeback_reply_text: Option<String> = None;
        let mut confirm_writeback_now = false;
        let mut cancel_writeback_now = false;
        let mut open_main = false;
        let mut switch_brain_to: Option<(BrainModeKind, Option<String>)> = None;
        let mut send_msg: Option<String> = None;
        let mut send_followup: Option<String> = None;
        let mut abort_followup = false;
        let mut close_modal = false;
        if esc_pressed {
            if self.pending_writeback.is_some() {
                cancel_writeback_now = true;
            } else if self.soft_modal_expanded {
                close_modal = true;
            } else if !self.staging_tray.is_empty() {
                clear_staging_now = true;
            } else {
                close_now = true;
            }
        }

        let mut wing_frame = Frame::NONE
            .fill(glass.panel_fill)
            .inner_margin(Margin::symmetric(12, 10));
        if !self.wing_acrylic_active {
            wing_frame = wing_frame.stroke(Stroke::new(1.0_f32, glass.rim_outer));
        }
        egui::CentralPanel::default()
            .frame(wing_frame)
            .show(ctx, |ui| {
                paint_crystal_glass_atmosphere(ui, &glass);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;

                    // 融合磨砂顶栏（支持拖动窗口 + 分段模式切换 + 幽灵按钮）
                    let header_resp = ui
                        .horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dot_r, _) =
                                ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                            let dot_col = if self.online {
                                palette::NEON_CYAN
                            } else {
                                palette::SOFT_RED
                            };
                            let pulse = 0.55 + 0.45 * (self.elapsed * 3.0).sin().abs();
                            ui.painter().circle_filled(
                                dot_r.center(),
                                4.8,
                                glass_tint(dot_col, (56.0 * pulse) as u8),
                            );
                            ui.painter().circle_filled(dot_r.center(), 2.8, dot_col);

                            let is_a = self.brain_mode == BrainModeKind::RouteA;
                            if let Some(next_mode) = pet_glass_mode_segment(ui, is_a, tp, &glass) {
                                let bound = match next_mode {
                                    BrainModeKind::RouteA => None,
                                    BrainModeKind::RouteB => self.bound_session_id.clone(),
                                };
                                switch_brain_to = Some((next_mode, bound));
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if pet_ghost_button(ui, "收起", Some(glass.text_dim), 10.4, &glass)
                                    .clicked()
                                {
                                    close_now = true;
                                }
                                if pet_ghost_button(ui, "主窗", None, 10.4, &glass).clicked() {
                                    open_main = true;
                                }
                            });
                        })
                        .response;
                    if header_resp.interact(Sense::drag()).drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    // 专注模式连接会话选择器
                    if self.brain_mode == BrainModeKind::RouteB {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                RichText::new("连接会话")
                                    .size(10.6)
                                    .color(glass.text_dim),
                            );
                            let selected_label = self
                                .bound_session_id
                                .as_deref()
                                .map(|sid| session_display_label(&self.available_sessions, sid))
                                .unwrap_or_else(|| "请选择要连接的会话...".to_string());
                            let mut picked: Option<String> = None;
                            ui.scope(|ui| {
                                let w = &mut ui.style_mut().visuals.widgets;
                                w.inactive.bg_fill = glass.surface_well;
                                w.inactive.weak_bg_fill = glass.surface_well;
                                w.inactive.bg_stroke = Stroke::new(1.0_f32, glass.rim_hairline);
                                w.hovered.bg_fill = glass.ghost_hover;
                                w.hovered.bg_stroke = Stroke::new(1.0_f32, glass.rim_outer);
                                egui::ComboBox::from_id_salt("standalone_wing_route_b_picker")
                                    .width((ui.available_width() - 48.0).clamp(150.0, 290.0))
                                    .selected_text(
                                        RichText::new(selected_label)
                                            .size(10.8)
                                            .color(glass.text_hi),
                                    )
                                    .show_ui(ui, |ui| {
                                        for s in &self.available_sessions {
                                            let lbl = session_display_label(
                                                &self.available_sessions,
                                                &s.id,
                                            );
                                            let is_sel = self.bound_session_id.as_deref()
                                                == Some(s.id.as_str());
                                            if ui.selectable_label(is_sel, lbl).clicked() {
                                                picked = Some(s.id.clone());
                                            }
                                        }
                                    });
                            });
                            if let Some(sid) = picked {
                                switch_brain_to = Some((BrainModeKind::RouteB, Some(sid)));
                            }
                            if pet_ghost_button(ui, "刷新", Some(glass.text_dim), 10.2, &glass)
                                .clicked()
                            {
                                self.api.fetch_sessions();
                            }
                        });
                    }

                    // 后台任务状态胶囊
                    if self.has_delegation_banner() {
                        let running = self
                            .delegation_status
                            .as_ref()
                            .and_then(|s| s.running_task.clone());
                        let done = self
                            .delegation_status
                            .as_ref()
                            .and_then(|s| latest_completed_task(s).cloned());
                        let (lbl, dot_col) = if running.is_some() {
                            ("后台处理中", tp.accent_secondary)
                        } else if done.is_some() {
                            ("后台已完成", Color32::from_rgb(0x4A, 0xDE, 0x80))
                        } else {
                            ("后台回复", tp.accent_primary)
                        };
                        Frame::NONE
                            .fill(glass.surface_lift)
                            .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(9, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (dr, _) =
                                        ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                    ui.painter().circle_filled(dr.center(), 2.9, dot_col);
                                    ui.label(
                                        RichText::new(lbl)
                                            .size(10.5)
                                            .strong()
                                            .color(glass.text_hi),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let btn = if self.soft_modal_expanded {
                                            "收起"
                                        } else {
                                            "查看"
                                        };
                                        if pet_ghost_button(
                                            ui,
                                            btn,
                                            Some(tp.accent_secondary),
                                            10.3,
                                            &glass,
                                        )
                                        .clicked()
                                        {
                                            self.soft_modal_expanded = !self.soft_modal_expanded;
                                            if self.soft_modal_expanded {
                                                let wsid = done
                                                    .as_ref()
                                                    .or(running.as_ref())
                                                    .map(|t| t.worker_sid.clone())
                                                    .or_else(|| self.soft_modal_worker_sid.clone());
                                                if let Some(ref id) = wsid {
                                                    self.soft_modal_worker_sid = Some(id.clone());
                                                    self.api.fetch_session_frames(id.clone(), 16);
                                                }
                                                self.api.set_companion_brain_mode(
                                                    self.brain_mode.code().to_string(),
                                                    self.bound_session_id.clone(),
                                                    Some(true),
                                                );
                                            } else {
                                                self.api.set_companion_brain_mode(
                                                    self.brain_mode.code().to_string(),
                                                    self.bound_session_id.clone(),
                                                    Some(false),
                                                );
                                            }
                                        }
                                        if let Some(ref rt) = running {
                                            if pet_ghost_button(
                                                ui,
                                                "中止",
                                                Some(palette::SOFT_RED),
                                                10.3,
                                                &glass,
                                            )
                                            .clicked()
                                            {
                                                self.api
                                                    .abort_delegated_task(Some(rt.id.clone()), true);
                                            }
                                        }
                                        if self.queue_full_replace_ready {
                                            if let (Some(fg), Some((raw, emo, rep))) = (
                                                self.session_id.clone(),
                                                self.last_user_input_for_replace.clone(),
                                            ) {
                                                if pet_ghost_button(
                                                    ui,
                                                    "替换",
                                                    Some(palette::AMBER),
                                                    10.3,
                                                    &glass,
                                                )
                                                .clicked()
                                                {
                                                    self.api.replace_queued_delegated_task(
                                                        fg, raw, emo, rep,
                                                    );
                                                }
                                            }
                                        }
                                    });
                                });
                            });
                    }

                    // 后台回复抽屉
                    if self.soft_modal_expanded {
                        Frame::NONE
                            .fill(glass.surface_lift)
                            .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                            .corner_radius(CornerRadius::same(11))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("后台回复")
                                            .size(11.0)
                                            .strong()
                                            .color(glass.text_hi),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        if pet_ghost_button(
                                            ui,
                                            "结案",
                                            Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                            10.2,
                                            &glass,
                                        )
                                        .clicked()
                                        {
                                            close_modal = true;
                                        }
                                        if ui
                                            .add_enabled_ui(!self.save_dialog_busy, |ui| {
                                                pet_ghost_button(ui, "另存", None, 10.2, &glass)
                                            })
                                            .inner
                                            .clicked()
                                        {
                                            save_reply_text = Some(self.soft_modal_reply_text.clone());
                                        }
                                        if pet_ghost_button(ui, "复制", None, 10.2, &glass)
                                            .clicked()
                                        {
                                            copy_reply_text = Some(self.soft_modal_reply_text.clone());
                                        }
                                        if self.pet_prefs.writeback_enabled
                                            && pet_ghost_button(
                                                ui,
                                                "写回",
                                                Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                                10.2,
                                                &glass,
                                            )
                                            .clicked()
                                        {
                                            writeback_reply_text =
                                                Some(self.soft_modal_reply_text.clone());
                                        }
                                    });
                                });
                                ui.add_space(5.0);
                                Frame::NONE
                                    .fill(glass.surface_well)
                                    .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(9, 7))
                                    .show(ui, |ui| {
                                        ScrollArea::vertical()
                                            .id_salt("standalone_wing_modal_scroll")
                                            .max_height(120.0)
                                            .show(ui, |ui| {
                                                let txt =
                                                    if self.soft_modal_reply_text.trim().is_empty()
                                                    {
                                                        "正在同步后台结果..."
                                                    } else {
                                                        self.soft_modal_reply_text.as_str()
                                                    };
                                                ui.label(
                                                    RichText::new(txt)
                                                        .size(11.4)
                                                        .color(glass.text_hi),
                                                );
                                            });
                                    });
                                ui.add_space(5.0);
                                let wing_worker_busy =
                                    is_worker_busy_for_followup(self.delegation_status.as_ref());
                                Frame::NONE
                                    .fill(glass.surface_well)
                                    .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                    .corner_radius(CornerRadius::same(9))
                                    .inner_margin(Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let w = (ui.available_width() - 56.0).max(120.0);
                                            let f_hint = if wing_worker_busy && !self.worker_streaming
                                            {
                                                "后台处理中，稍候可继续追问..."
                                            } else {
                                                "继续追问这件事..."
                                            };
                                            let r = ui.add_enabled(
                                                !wing_worker_busy || self.worker_streaming,
                                                egui::TextEdit::singleline(
                                                    &mut self.worker_followup_input,
                                                )
                                                .frame(false)
                                                .desired_width(w)
                                                .hint_text(
                                                    RichText::new(f_hint).color(glass.text_dim),
                                                ),
                                            );
                                            let enter = r.lost_focus()
                                                && ui.input(|i| i.key_pressed(Key::Enter));
                                            if self.worker_streaming {
                                                if pet_ghost_button(
                                                    ui,
                                                    "停止",
                                                    Some(palette::SOFT_RED),
                                                    10.4,
                                                    &glass,
                                                )
                                                .clicked()
                                                {
                                                    abort_followup = true;
                                                }
                                            } else {
                                                let click = ui
                                                    .add_enabled_ui(!wing_worker_busy, |ui| {
                                                        pet_ghost_button(
                                                            ui,
                                                            "追问",
                                                            Some(tp.accent_secondary),
                                                            10.4,
                                                            &glass,
                                                        )
                                                    })
                                                    .inner
                                                    .on_disabled_hover_text(
                                                        "后台任务处理中，请稍候或先中止",
                                                    )
                                                    .clicked();
                                                if !wing_worker_busy && (enter || click) {
                                                    let q = self
                                                        .worker_followup_input
                                                        .trim()
                                                        .to_string();
                                                    if !q.is_empty() {
                                                        send_followup = Some(q);
                                                        self.worker_followup_input.clear();
                                                    }
                                                }
                                            }
                                        });
                                    });
                            });
                    }

                    // Phase 3：独立侧翼受控写回温柔二次确认条
                    if let Some(wb) = self.pending_writeback.as_ref() {
                        Frame::NONE
                            .fill(glass_rgba(245, 184, 65, 28))
                            .stroke(Stroke::new(1.0_f32, glass_rgba(245, 184, 65, 92)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("将粘贴至「{}」", wb.app_label))
                                            .size(10.6)
                                            .strong()
                                            .color(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                    )
                                    .on_hover_text(format!("目标进程：{}", wb.proc_name));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if pet_ghost_button(
                                            ui,
                                            "取消",
                                            Some(glass.text_mid),
                                            10.2,
                                            &glass,
                                        )
                                        .clicked()
                                        {
                                            cancel_writeback_now = true;
                                        }
                                        if pet_glass_accent_pill(
                                            ui,
                                            "确认写入",
                                            tp.accent_secondary,
                                            !self.writeback_busy,
                                        )
                                        .clicked()
                                        {
                                            confirm_writeback_now = true;
                                        }
                                    });
                                });
                                ui.label(
                                    RichText::new(wb.preview.as_str())
                                        .size(10.2)
                                        .color(glass.text_mid),
                                );
                                if wb.multiline_ide_warn {
                                    ui.label(
                                        RichText::new("注意：多行内容请确认光标位于编辑器而非内置终端")
                                            .size(9.8)
                                            .color(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                    );
                                }
                            });
                    }

                    // 最近回复精简预览
                    if !self.last_reply_preview.trim().is_empty() {
                        let clean_preview =
                            strip_leading_action_tag(&self.last_reply_preview).to_string();
                        if !clean_preview.trim().is_empty() {
                            Frame::NONE
                                .fill(glass.surface_lift)
                                .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(9, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(truncate_chars(&clean_preview, 44))
                                                .size(11.0)
                                                .color(glass.text_hi),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                if ui
                                                    .add_enabled_ui(!self.save_dialog_busy, |ui| {
                                                        pet_ghost_button(
                                                            ui,
                                                            "另存",
                                                            None,
                                                            10.2,
                                                            &glass,
                                                        )
                                                    })
                                                    .inner
                                                    .clicked()
                                                {
                                                    save_reply_text = Some(clean_preview.clone());
                                                }
                                                if pet_ghost_button(ui, "复制", None, 10.2, &glass)
                                                    .clicked()
                                                {
                                                    copy_reply_text = Some(clean_preview.clone());
                                                }
                                                if self.pet_prefs.writeback_enabled
                                                    && pet_ghost_button(
                                                        ui,
                                                        "写回",
                                                        Some(Color32::from_rgb(0xF5, 0xC2, 0x6B)),
                                                        10.2,
                                                        &glass,
                                                    )
                                                    .on_hover_text("受控写回：先预览目标应用窗口并二次确认，硬拦隐私窗与终端，永不自动回车")
                                                    .clicked()
                                                {
                                                    writeback_reply_text =
                                                        Some(clean_preview.clone());
                                                }
                                            },
                                        );
                                    });
                                });
                        }
                    }

                    // Phase 2：0-Token 多模态附件条
                    if !self.staging_tray.is_empty() {
                        render_staging_tray_bar(
                            ui,
                            tp,
                            &glass,
                            &self.staging_tray,
                            "standalone_wing_staging_scroll",
                            &mut remove_staged_idx,
                            &mut clear_staging_now,
                        );
                    }

                    // 一体化磨砂输入胶囊
                    let wing_popup_act = render_at_command_panel(
                        ui,
                        &self.input_text,
                        &self.bus_commands,
                        self.companion_prefs.bus.enabled,
                        &mut self.at_menu_state,
                        &glass,
                        tp,
                        "standalone_wing_at_menu_scroll",
                    );
                    if !matches!(wing_popup_act, AtCommandMenuAction::None) {
                        wing_at_action = wing_popup_act;
                    }
                    let input_id = ui.make_persistent_id("standalone_wing_main_input");
                    let input_focused = ctx.memory(|m| m.has_focus(input_id));
                    let composer_stroke = if input_focused {
                        Stroke::new(1.0_f32, glass_tint(tp.accent_primary, 148))
                    } else {
                        Stroke::new(1.0_f32, glass.rim_hairline)
                    };
                    Frame::NONE
                        .fill(glass.surface_well)
                        .stroke(composer_stroke)
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(10, 7))
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                let r = ui.add_sized(
                                    vec2(ui.available_width().max(160.0), 22.0),
                                    egui::TextEdit::singleline(&mut self.input_text)
                                        .id(input_id)
                                        .frame(false)
                                        .text_color(glass.text_hi),
                                );
                                if self.input_focus_pending {
                                    r.request_focus();
                                    move_text_edit_cursor_to_end(ctx, input_id, &self.input_text);
                                    self.input_focus_pending = false;
                                }
                                let enter =
                                    r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 2.0;
                                    if ui
                                        .add_enabled_ui(!self.capture_busy, |ui| {
                                            pet_ghost_button(
                                                ui,
                                                "选区",
                                                Some(glass.text_mid),
                                                10.4,
                                                &glass,
                                            )
                                        })
                                        .inner
                                        .on_hover_text("读取外部窗口选中的文字作为待发附件")
                                        .clicked()
                                    {
                                        capture_selection_now = true;
                                    }
                                    if ui
                                        .add_enabled_ui(!self.capture_busy, |ui| {
                                            pet_ghost_button(
                                                ui,
                                                "截屏",
                                                Some(glass.text_mid),
                                                10.4,
                                                &glass,
                                            )
                                        })
                                        .inner
                                        .on_hover_text("截取外部窗口画面作为待发图片")
                                        .clicked()
                                    {
                                        capture_screenshot_now = true;
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if self.streaming {
                                            if pet_glass_accent_pill(
                                                ui,
                                                "停止",
                                                palette::SOFT_RED,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                let sid = match self.brain_mode {
                                                    BrainModeKind::RouteA => {
                                                        self.session_id.clone()
                                                    }
                                                    BrainModeKind::RouteB => {
                                                        self.bound_session_id.clone()
                                                    }
                                                };
                                                if let Some(s) = sid {
                                                    self.api.abort_turn(
                                                        s,
                                                        Some("pet_wing_stop".to_string()),
                                                    );
                                                }
                                                self.streaming = false;
                                            }
                                        } else {
                                            let can_send = !self.input_text.trim().is_empty()
                                                || !self.staging_tray.is_empty();
                                            let click = pet_glass_accent_pill(
                                                ui,
                                                "发送",
                                                tp.accent_primary,
                                                true,
                                            )
                                            .clicked();
                                            if (enter || click) && can_send {
                                                send_msg = Some(self.input_text.trim().to_string());
                                            }
                                        }
                                    });
                                });
                            });
                        });

                    if let Some((hint, ok, until)) = &self.status_hint {
                        if Instant::now() <= *until {
                            ui.label(
                                RichText::new(hint)
                                    .size(10.0)
                                    .color(if *ok {
                                        glass.text_mid
                                    } else {
                                        palette::SOFT_RED
                                    }),
                            );
                        }
                    }
                });
            });

        if let Some(idx) = remove_staged_idx {
            let _ = self.staging_tray.remove(idx);
            if self.staging_tray.is_empty() {
                self.set_hint("已清空暂存槽（0 Token）", true);
            }
        }
        if clear_staging_now {
            self.staging_tray.clear();
            self.set_hint("已清空暂存槽（0 Token）", true);
        }
        if capture_selection_now {
            self.spawn_capture_selection(ctx);
        }
        if capture_screenshot_now {
            self.spawn_capture_screenshot(ctx);
        }
        if let Some(body) = copy_reply_text {
            if body.trim().is_empty() {
                self.set_hint("当前暂无可复制的正文内容", false);
            } else {
                match copy_text_to_clipboard(&body) {
                    Ok(()) => self.set_hint("已复制正文到剪贴板", true),
                    Err(e) => self.set_hint(format!("复制失败：{e}"), false),
                }
            }
        }
        if let Some(body) = save_reply_text {
            self.spawn_save_reply_dialog(ctx, body);
        }
        if let Some(body) = writeback_reply_text {
            self.spawn_writeback_probe(ctx, body);
        }
        if cancel_writeback_now {
            self.pending_writeback = None;
            self.set_hint("已取消写回原窗", true);
        } else if confirm_writeback_now {
            self.confirm_pending_writeback(ctx);
        }

        if close_modal {
            let tid = pick_close_modal_task_id(
                self.soft_modal_task_id.as_deref(),
                self.delegation_status.as_ref(),
            );
            let closed_via_endpoint = if let Some((t, fg, note)) = plan_close_delegation_modal(
                tid.as_deref(),
                self.session_id.as_deref(),
                &self.soft_modal_reply_text,
            ) {
                self.api.close_delegation_modal(t, fg, note);
                true
            } else {
                false
            };
            if self.worker_streaming {
                if let Some(wsid) = self.soft_modal_worker_sid.clone().or_else(|| {
                    self.delegation_status
                        .as_ref()
                        .and_then(|st| st.worker_sid.clone())
                }) {
                    self.api
                        .abort_turn(wsid, Some("pet_wing_close_soft_modal".to_string()));
                }
                self.worker_streaming = false;
                self.active_stream_target = ActiveStreamTarget::Foreground;
            }
            self.soft_modal_expanded = false;
            self.worker_followup_input.clear();
            if !closed_via_endpoint {
                self.api.set_companion_brain_mode(
                    self.brain_mode.code().to_string(),
                    self.bound_session_id.clone(),
                    Some(false),
                );
            }
            self.set_hint("已关闭柔接管并回灌摘要至前台会话", true);
        }
        if let Some((m, sid)) = switch_brain_to {
            self.switch_brain_mode(m, sid);
        }
        if abort_followup {
            if let Some(wsid) = self.soft_modal_worker_sid.clone().or_else(|| {
                self.delegation_status
                    .as_ref()
                    .and_then(|st| st.worker_sid.clone())
            }) {
                self.api
                    .abort_turn(wsid, Some("pet_wing_followup_stop".to_string()));
            }
            self.worker_streaming = false;
            self.active_stream_target = ActiveStreamTarget::Foreground;
        }
        if let Some(q) = send_followup {
            if is_worker_busy_for_followup(self.delegation_status.as_ref()) {
                self.set_hint("当前后台任务运行中，请先中止或等待完成后再追问", false);
            } else if let Some(wsid) = self.soft_modal_worker_sid.clone().or_else(|| {
                self.delegation_status
                    .as_ref()
                    .and_then(|st| st.worker_sid.clone())
            }) {
                self.soft_modal_worker_sid = Some(wsid.clone());
                self.worker_streaming = true;
                self.worker_stream_buf.clear();
                self.active_stream_target = ActiveStreamTarget::WorkerFollowup(wsid.clone());
                self.api
                    .start_turn_stream_with_request(TurnRequest::new(wsid, Some(q), None, false));
            } else {
                self.set_hint("暂无可追问的后台会话", false);
            }
        }
        match wing_at_action {
            AtCommandMenuAction::FillArgs(filled) => {
                self.input_text = filled;
                self.input_focus_pending = true;
                self.at_menu_state = AtCommandMenuState::default();
                send_msg = None;
                ctx.request_repaint();
            }
            AtCommandMenuAction::Execute {
                command,
                args,
                raw_text,
            } => {
                send_msg = None;
                self.at_menu_state = AtCommandMenuState::default();
                self.api.invoke_companion_bus_command(
                    command,
                    args,
                    raw_text,
                    self.session_id.clone(),
                );
                self.input_text.clear();
            }
            AtCommandMenuAction::None => {}
        }
        if let Some(msg) = send_msg {
            if self.submit_message(msg) {
                self.input_text.clear();
            }
        }
        if open_main {
            let focus_sid = if self.soft_modal_expanded {
                self.delegation_status
                    .as_ref()
                    .and_then(|s| s.worker_sid.clone())
                    .or_else(|| self.session_id.clone())
            } else {
                self.session_id.clone().or_else(|| {
                    self.delegation_status
                        .as_ref()
                        .and_then(|s| s.worker_sid.clone())
                })
            };
            let _ = spawn_sibling_mode_with_session(false, &self.cfg, focus_sid.as_deref());
        }
        if close_now {
            if self.soft_modal_expanded {
                self.soft_modal_expanded = false;
                self.api.set_companion_brain_mode(
                    self.brain_mode.code().to_string(),
                    self.bound_session_id.clone(),
                    Some(false),
                );
            }
            self.persist_brain_prefs();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(if self.streaming || self.worker_streaming {
            16
        } else {
            100
        }));
    }
}

/// 计算桌宠透明画布的恒定三段区域 `(bubble_rect, pet_rect, dock_rect)`：
/// 支持 `0.60x..=1.60x` 自由缩放桌宠窗口，顶部预留充裕气泡空间，中央角色立绘按比例舒展，底部预留浮层槽。
pub(crate) fn compute_pet_stage_rects(screen_rect: Rect) -> (Rect, Rect, Rect) {
    let w = screen_rect.width().max(200.0);
    let h = screen_rect.height().max(300.0);
    let dock_h = 84.0_f32.min(h * 0.16);
    let bubble_h = (h * 0.32).clamp(96.0, 215.0);
    let pet_top = (screen_rect.top() + bubble_h - 14.0).max(screen_rect.top() + 72.0);
    let pet_bottom = (screen_rect.bottom() - dock_h + 6.0).max(pet_top + 160.0);

    let bubble_rect = Rect::from_min_max(
        pos2(screen_rect.left() + 6.0, screen_rect.top() + 4.0),
        pos2(screen_rect.right() - 6.0, screen_rect.top() + bubble_h),
    );
    let pet_w = (w * 0.86).max(200.0);
    let pet_left = screen_rect.center().x - pet_w * 0.5;
    let pet_rect = Rect::from_min_max(
        pos2(pet_left, pet_top),
        pos2(pet_left + pet_w, pet_bottom),
    );
    let dock_w = (w - 16.0).min(404.0);
    let dock_left = screen_rect.center().x - dock_w * 0.5;
    let dock_rect = Rect::from_min_max(
        pos2(dock_left, screen_rect.bottom() - dock_h),
        pos2(dock_left + dock_w, screen_rect.bottom() - 4.0),
    );
    (bubble_rect, pet_rect, dock_rect)
}

/// 专注模式自定义背景图等比铺满裁剪 UV（`object-fit: cover`），保证任意比例壁纸在任意拖拽尺寸下绝不拉伸变形。
pub(crate) fn compute_cover_uv(rect_w: f32, rect_h: f32, img_w: f32, img_h: f32) -> Rect {
    if rect_w <= 1.0 || rect_h <= 1.0 || img_w <= 1.0 || img_h <= 1.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let rect_aspect = rect_w / rect_h;
    let img_aspect = img_w / img_h;
    if img_aspect > rect_aspect {
        let visible_u = (rect_aspect / img_aspect).clamp(0.05, 1.0);
        let pad_u = (1.0 - visible_u) * 0.5;
        Rect::from_min_max(pos2(pad_u, 0.0), pos2(1.0 - pad_u, 1.0))
    } else {
        let visible_v = (img_aspect / rect_aspect).clamp(0.05, 1.0);
        let pad_v = (1.0 - visible_v) * 0.5;
        Rect::from_min_max(pos2(0.0, pad_v), pos2(1.0, 1.0 - pad_v))
    }
}

/// 严格锁比例的桌宠右下角拖拽缩放：将二维拖拽投影为单一等比缩放标量 `scale ∈ [0.60, 1.60]`。
#[inline]
pub(crate) fn compute_locked_ratio_drag_scale(start_scale: f32, dx_dp: f32, dy_dp: f32) -> f32 {
    let delta = (dx_dp / 420.0 + dy_dp / 620.0) * 0.5;
    clamp_pet_scale(start_scale + delta)
}

/// 严格线性预乘玻璃色：避开 egui `Color32::from_rgba_unmultiplied` 的 sRGB gamma 5x 提亮失真，
/// 让低 Alpha 雾白高光与半透烟熏玻璃在 Win11 硬件 Acrylic 之上呈现通透、细腻、无灰块的真磨砂质感。
#[inline]
pub(crate) fn glass_rgba(r: u8, g: u8, b: u8, alpha: u8) -> Color32 {
    let a = alpha as u16;
    Color32::from_rgba_premultiplied(
        ((r as u16 * a + 127) / 255) as u8,
        ((g as u16 * a + 127) / 255) as u8,
        ((b as u16 * a + 127) / 255) as u8,
        alpha,
    )
}

/// 对不透明主题色按线性预乘施加透明度。
#[inline]
fn glass_tint(c: Color32, alpha: u8) -> Color32 {
    glass_rgba(c.r(), c.g(), c.b(), alpha)
}

/// 月影琉璃（Smoked Crystal Frosted Glass）统一材质色板：
/// 在 Win11 官方硬件 Acrylic (`DWMSBT_TRANSIENTWINDOW`) 实时高斯模糊之上覆盖 65% 深烟熏琉璃雾膜，
/// 兼顾“纯白窗口之上依旧通透深邃且文字 WCAG AAA 锐利清晰”与“深色壁纸之上光影流动”的旗舰观感。
#[derive(Debug, Clone, Copy)]
struct PetGlassTokens {
    base_rgb: (u8, u8, u8),
    panel_fill: Color32,
    surface_lift: Color32,
    surface_well: Color32,
    surface_track: Color32,
    rim_outer: Color32,
    rim_hairline: Color32,
    ghost_hover: Color32,
    accent_glass: Color32,
    accent_gold: Color32,
    text_hi: Color32,
    text_mid: Color32,
    text_dim: Color32,
}

fn sync_egui_theme_slot(ctx: &egui::Context, theme: ThemeId) {
    let want = if theme.is_light() {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    };
    if ctx.theme() != want {
        ctx.set_theme(want);
        apply_theme_for(ctx, theme);
    }
}

impl PetGlassTokens {
    fn for_theme(theme: ThemeId, acrylic_active: bool) -> Self {
        if theme == ThemeId::CeladonLight {
            let base_rgb = (244, 249, 246);
            let panel_a = if acrylic_active { 206 } else { 244 };
            return Self {
                base_rgb,
                panel_fill: glass_rgba(base_rgb.0, base_rgb.1, base_rgb.2, panel_a),
                surface_lift: glass_rgba(255, 255, 255, 148),
                surface_well: glass_rgba(220, 232, 226, 168),
                surface_track: glass_rgba(206, 222, 215, 176),
                rim_outer: glass_rgba(30, 80, 74, 58),
                rim_hairline: glass_rgba(30, 80, 74, 38),
                ghost_hover: glass_rgba(30, 122, 110, 32),
                accent_glass: Color32::from_rgb(0x1E, 0x7A, 0x6E),
                accent_gold: Color32::from_rgb(0xB4, 0x53, 0x09),
                text_hi: Color32::from_rgb(0x12, 0x22, 0x26),
                text_mid: Color32::from_rgb(0x2D, 0x45, 0x4A),
                text_dim: Color32::from_rgb(0x52, 0x6A, 0x70),
            };
        }
        let (base_rgb, accent_glass) = match theme {
            ThemeId::YanqingObsidian => ((13, 16, 28), Color32::from_rgb(0x9A, 0x86, 0xFF)),
            ThemeId::DeepSeekWhale => ((8, 22, 42), Color32::from_rgb(0x52, 0xC2, 0xFF)),
            ThemeId::MoonlightGlass => ((12, 11, 32), Color32::from_rgb(0x9A, 0x8C, 0xFF)),
            ThemeId::CeladonLight => unreachable!(),
        };
        let panel_a = match (theme, acrylic_active) {
            (ThemeId::YanqingObsidian, true) => 166,
            (ThemeId::DeepSeekWhale, true) => 172,
            (ThemeId::MoonlightGlass, true) => 164,
            (ThemeId::YanqingObsidian, false) => 232,
            (ThemeId::DeepSeekWhale, false) => 236,
            (ThemeId::MoonlightGlass, false) => 232,
            (ThemeId::CeladonLight, _) => unreachable!(),
        };
        Self {
            base_rgb,
            panel_fill: glass_rgba(base_rgb.0, base_rgb.1, base_rgb.2, panel_a),
            surface_lift: glass_rgba(255, 255, 255, 18),
            surface_well: glass_rgba(6, 9, 18, 122),
            surface_track: glass_rgba(6, 9, 18, 140),
            rim_outer: glass_rgba(255, 255, 255, 42),
            rim_hairline: glass_rgba(255, 255, 255, 30),
            ghost_hover: glass_rgba(255, 255, 255, 28),
            accent_glass,
            accent_gold: Color32::from_rgb(0xF6, 0xC8, 0x72),
            text_hi: Color32::from_rgb(0xF7, 0xF9, 0xFF),
            text_mid: Color32::from_rgb(0xD5, 0xDF, 0xF2),
            text_dim: Color32::from_rgb(0xA4, 0xB5, 0xD2),
        }
    }
}

/// 在磨砂玻璃面板内绘制极纤细的 1px 顶部晶光反射丝边与左上角柔和主题微光（绝不画 22px 灰条）。
fn paint_crystal_glass_atmosphere(ui: &Ui, glass: &PetGlassTokens) {
    let rect = ui.max_rect();
    if rect.width() <= 28.0 || rect.height() <= 20.0 {
        return;
    }
    let painter = ui.painter();
    let glow_center = pos2(rect.left() + 26.0, rect.top() + 18.0);
    painter.circle_filled(glow_center, 58.0, glass_tint(glass.accent_glass, 10));
    painter.circle_filled(glow_center, 28.0, glass_tint(glass.accent_glass, 14));
    painter.line_segment(
        [
            pos2(rect.left() + 14.0, rect.top() + 0.5),
            pos2(rect.right() - 14.0, rect.top() + 0.5),
        ],
        Stroke::new(1.0_f32, glass.rim_outer),
    );
}

/// 绘制横贯面板的 1px 蚀刻玻璃分隔细线。
fn paint_glass_hairline(ui: &mut Ui, glass: &PetGlassTokens) {
    let w = ui.available_width().max(24.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 2.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.center().y),
            pos2(rect.right(), rect.center().y),
        ],
        Stroke::new(1.0_f32, glass.rim_hairline),
    );
}

/// 零边框雾光幽灵按钮：静息态完全无框隐融入玻璃，仅悬停时浮现轻盈雾光胶囊，彻底消灭方框杂乱感。
fn pet_ghost_button(
    ui: &mut Ui,
    label: &str,
    fg_opt: Option<Color32>,
    size: f32,
    glass: &PetGlassTokens,
) -> egui::Response {
    let fg = fg_opt.unwrap_or(glass.text_mid);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(size), fg);
    let pad_x = 7.0_f32;
    let pad_y = 3.5_f32;
    let desired = vec2((galley.size().x + pad_x * 2.0).max(24.0), (galley.size().y + pad_y * 2.0).max(21.0));
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), glass_tint(fg, 34));
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), glass.ghost_hover);
        }
        let text_col = if resp.hovered() || resp.is_pointer_button_down_on() {
            if fg_opt.is_some() { fg } else { glass.text_hi }
        } else {
            fg
        };
        let text_galley = ui
            .painter()
            .layout_no_wrap(label.to_string(), FontId::proportional(size), text_col);
        let text_pos = pos2(
            rect.center().x - text_galley.size().x * 0.5,
            rect.center().y - text_galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, text_galley, text_col);
    }
    resp
}

/// 一体化磨砂分段切换胶囊（`伴聊` | `专注`），零生硬双框。
fn pet_glass_mode_segment(
    ui: &mut Ui,
    is_route_a: bool,
    _tp: crate::theme::ThemePalette,
    glass: &PetGlassTokens,
) -> Option<BrainModeKind> {
    let mut picked = None;
    Frame::NONE
        .fill(glass.surface_track)
        .stroke(Stroke::new(1.0_f32, glass.rim_hairline))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (mode, lbl, accent, tip) in [
                    (
                        BrainModeKind::RouteA,
                        "伴聊",
                        glass.accent_glass,
                        "日常轻聊陪伴，遇到复杂事务会自动交由后台处理",
                    ),
                    (
                        BrainModeKind::RouteB,
                        "专注",
                        glass.accent_gold,
                        "直接连接选定主会话，使用完整深度能力与宽敞对话窗",
                    ),
                ] {
                    let active = (mode == BrainModeKind::RouteA) == is_route_a;
                    let fg = if active { glass.text_hi } else { glass.text_mid };
                    let galley = ui
                        .painter()
                        .layout_no_wrap(lbl.to_string(), FontId::proportional(11.0), fg);
                    let (rect, resp) = ui.allocate_exact_size(
                        vec2((galley.size().x + 20.0).max(48.0), 22.0),
                        Sense::click(),
                    );
                    if ui.is_rect_visible(rect) {
                        if active {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(9),
                                glass_tint(accent, 118),
                            );
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(9),
                                Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 92)),
                                StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(9),
                                glass.ghost_hover,
                            );
                        }
                        let pos = pos2(
                            rect.center().x - galley.size().x * 0.5,
                            rect.center().y - galley.size().y * 0.5,
                        );
                        ui.painter().galley(pos, galley, fg);
                    }
                    if resp.on_hover_text(tip).clicked() {
                        picked = Some(mode);
                    }
                }
            });
        });
    picked
}

/// 磨砂玻璃主操作胶囊按钮（用于 `发送` / `停止` / `确认写入` 等主行动点，晶润高对比流光质感）。
fn pet_glass_accent_pill(
    ui: &mut Ui,
    label: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(
            RichText::new(label)
                .size(11.0)
                .strong()
                .color(Color32::from_rgb(0xFF, 0xFF, 0xFF)),
        )
        .fill(glass_tint(accent, if enabled { 152 } else { 54 }))
        .stroke(Stroke::new(
            1.0_f32,
            glass_rgba(255, 255, 255, if enabled { 86 } else { 32 }),
        ))
        .corner_radius(CornerRadius::same(11))
        .min_size(vec2(52.0, 24.0)),
    )
}

/// 轻盈磨砂小胶囊按钮（用于独立设置窗等次级操作，克制柔边零刺眼荧光框）。
fn pet_mini_chip_button(ui: &mut Ui, label: &str, fg: Color32, _bg: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(10.4).color(fg))
            .fill(glass_rgba(255, 255, 255, 16))
            .stroke(Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 26)))
            .corner_radius(CornerRadius::same(7))
            .min_size(vec2(0.0, 20.0)),
    )
}

/// 独立设置窗磨砂单选胶囊按钮（选中态柔光染色，未选中态柔和暗玻璃，零粗描边）。
fn pet_choice_chip(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    accent: Color32,
    _card_bg: Color32,
    muted_fg: Color32,
) -> egui::Response {
    let (fill, stroke, text_col) = if selected {
        (
            glass_tint(accent, 62),
            Stroke::new(1.0_f32, glass_tint(accent, 165)),
            Color32::from_rgb(0xF3, 0xF7, 0xFF),
        )
    } else {
        (
            glass_rgba(255, 255, 255, 12),
            Stroke::new(1.0_f32, glass_rgba(255, 255, 255, 24)),
            muted_fg,
        )
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(text_col))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(8))
            .min_size(vec2(0.0, 24.0)),
    )
}

/// 客户端防漏剥离首部 `[act:xxx]` 标记并按 `|||` 切分短气泡（与后端双保险）。
pub(crate) fn split_pet_bubbles(
    raw: &str,
    max_bubbles: usize,
    max_total_chars: usize,
) -> (Vec<String>, bool) {
    let cleaned = strip_leading_action_tag(raw).trim();
    if cleaned.is_empty() {
        return (Vec::new(), false);
    }

    let mut raw_parts: Vec<&str> = cleaned
        .split("|||")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if raw_parts.len() == 1 && raw_parts[0].contains('\n') && raw_parts[0].chars().count() <= 160 {
        let lines: Vec<&str> = raw_parts[0]
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if lines.len() > 1 {
            raw_parts = lines;
        }
    }

    let limit = max_bubbles.clamp(1, 5);
    let mut truncated = raw_parts.len() > limit;
    let mut out = Vec::new();
    let mut budget = max_total_chars.max(30);

    for part in raw_parts.into_iter().take(limit) {
        if budget == 0 {
            truncated = true;
            break;
        }
        let count = part.chars().count();
        if count > budget {
            let clipped: String = part.chars().take(budget).collect();
            out.push(format!("{}...", clipped.trim_end()));
            budget = 0;
            truncated = true;
        } else {
            out.push(part.to_string());
            budget -= count;
        }
    }

    (out, truncated)
}

fn strip_leading_action_tag(raw: &str) -> &str {
    let s = raw.trim_start();
    let (open, close) = if s.starts_with('[') {
        ('[', ']')
    } else if s.starts_with('<') {
        ('<', '>')
    } else {
        return s;
    };
    let Some(end_idx) = s.find(close) else {
        return s;
    };
    if end_idx > 24 {
        return s;
    }
    let inside = &s[open.len_utf8()..end_idx];
    let lower = inside.trim().to_ascii_lowercase();
    if lower.starts_with("act:")
        || lower.starts_with("action:")
        || lower.starts_with("mood:")
        || lower.starts_with("emote:")
    {
        s[end_idx + close.len_utf8()..].trim_start()
    } else {
        s
    }
}

/// HIGH-1：有界排空每帧 WGL 错误队列（最多 16 次）并维护连续出错帧计数（任一干净帧归零）。
/// 当连续出错帧数 `>= 3` 时返回 `true`。
pub(crate) fn update_wgl_error_streak(
    consecutive_err_frames: &mut u32,
    last_err: &mut u32,
    mut next_gl_error: impl FnMut() -> u32,
) -> bool {
    let mut saw_err = false;
    for _ in 0..16 {
        let err = next_gl_error();
        if err == 0 {
            break;
        }
        saw_err = true;
        *last_err = err;
    }
    if saw_err {
        *consecutive_err_frames = consecutive_err_frames.saturating_add(1);
        *consecutive_err_frames >= 3
    } else {
        *consecutive_err_frames = 0;
        false
    }
}

/// MEDIUM-1：有限次数焦点尝试预算控制：
/// - `attempts_left == 0` 或 `hwnd_bound == false` 时不扣减预算、不触发无效 Win32 调用；
/// - `hwnd_bound == true` 时成功立刻清零，失败扣减 1 次（最多尝试 2 帧即停止，彻底消除 60FPS 重试风暴）。
pub(crate) fn consume_input_wing_focus_attempt(
    attempts_left: &mut u8,
    hwnd_bound: bool,
    attempt_focus: impl FnOnce() -> bool,
) -> bool {
    if *attempts_left == 0 || !hwnd_bound {
        return false;
    }
    if attempt_focus() {
        *attempts_left = 0;
        true
    } else {
        *attempts_left = attempts_left.saturating_sub(1);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pet_bubbles_strips_tag_splits_bars_and_truncates() {
        let (bubs, trunc) = split_pet_bubbles("[act:shy] 哼 突然夸人|||干嘛啦", 3, 100);
        assert!(!trunc);
        assert_eq!(bubs, vec!["哼 突然夸人", "干嘛啦"]);

        let long = "这是一段非常非常长的测试回答用来检查桌宠气泡超过字数上限时是否会优雅折叠并提示展开主窗";
        let (bubs2, trunc2) = split_pet_bubbles(long, 3, 30);
        assert!(trunc2);
        assert_eq!(bubs2.len(), 1);
        assert!(bubs2[0].ends_with("..."));
    }

    #[test]
    fn pet_stage_rects_keep_figure_invariant_with_ample_bubble_headroom() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 620.0));
        let (bubble, pet, dock) = compute_pet_stage_rects(screen);
        assert!(bubble.height() >= 185.0, "顶部气泡区应够装多段气泡与徽章: {}", bubble.height());
        assert!(pet.height() >= 330.0, "立绘区应保持恒定舒展高度: {}", pet.height());
        assert!(dock.height() >= 76.0, "底部输入坞预留槽高度不足: {}", dock.height());
        assert!(pet.top() >= bubble.bottom() - 18.0);
        assert!(dock.top() >= pet.bottom() - 10.0);

        // 1.60x 放大时角色立绘区随窗口等比舒展，不被旧 360dp 上限锁死
        let big = Rect::from_min_size(pos2(0.0, 0.0), vec2(672.0, 992.0));
        let (_, big_pet, _) = compute_pet_stage_rects(big);
        assert!(big_pet.width() > 540.0 && big_pet.height() > 650.0);
    }

    #[test]
    fn frosted_glass_rgba_is_strictly_linear_premultiplied_without_gamma_bloom() {
        // 避免 Color32::from_rgba_unmultiplied(255,255,255,14) 经 sRGB gamma 膨胀成 (66,66,66,14) 浑灰块
        let lift = glass_rgba(255, 255, 255, 14);
        assert_eq!(lift.r(), 14);
        assert_eq!(lift.g(), 14);
        assert_eq!(lift.b(), 14);
        assert_eq!(lift.a(), 14);

        let tokens = PetGlassTokens::for_theme(ThemeId::YanqingObsidian, true);
        assert!(
            (140..=185).contains(&tokens.panel_fill.a()),
            "Win11 Acrylic 激活时面板烟熏雾膜 alpha 应处于 140..=185 甜点区（白底高对比 + 透出真实模糊）: {}",
            tokens.panel_fill.a()
        );
        assert!(tokens.surface_lift.r() <= 22);
        assert!(
            tokens.text_mid.r() >= 0xC8 && tokens.text_dim.r() >= 0x98,
            "白底磨砂之上次级文字须保持高对比星光银，不得发灰发暗"
        );
        let moon_tokens = PetGlassTokens::for_theme(ThemeId::MoonlightGlass, true);
        assert!((140..=185).contains(&moon_tokens.panel_fill.a()));
        let celadon_tokens = PetGlassTokens::for_theme(ThemeId::CeladonLight, true);
        assert!(celadon_tokens.text_hi.r() < 0x30 && celadon_tokens.panel_fill.a() >= 190);

        let wrapped = "<delegated_task id=\"dt_1\" status=\"open\">\n【前台近期对话原文】\n- 用户：早安\n【本轮用户原始输入】\n帮我查下 PR 合并了吗\n</delegated_task>";
        let (clean_u, is_del) = clean_focus_user_display_text(wrapped);
        assert!(is_del);
        assert_eq!(clean_u, "帮我查下 PR 合并了吗");
        assert_eq!(clean_focus_user_display_text("普通消息"), ("普通消息", false));

        // 专注模式自定义背景图 cover 等比裁剪 UV 校验（宽图配竖窗裁左右，高图配宽窗裁上下）
        let uv_wide = compute_cover_uv(500.0, 500.0, 1920.0, 1080.0);
        assert!(uv_wide.left() > 0.15 && uv_wide.right() < 0.85);
        assert_eq!(uv_wide.top(), 0.0);
        assert_eq!(uv_wide.bottom(), 1.0);

        let uv_tall = compute_cover_uv(800.0, 400.0, 1000.0, 2000.0);
        assert_eq!(uv_tall.left(), 0.0);
        assert_eq!(uv_tall.right(), 1.0);
        assert!(uv_tall.top() > 0.30 && uv_tall.bottom() < 0.70);

        // 锁比例拖角缩放边界钳位
        assert!((compute_locked_ratio_drag_scale(1.0, 420.0, 620.0) - 1.60).abs() < 0.001);
        assert!((compute_locked_ratio_drag_scale(1.0, -420.0, -620.0) - 0.60).abs() < 0.001);

        let frames = vec![
            crate::models::SessionFrame {
                frame_type: "user".to_string(),
                text: Some("帮我看下这个".to_string()),
                ..Default::default()
            },
            crate::models::SessionFrame {
                frame_type: "assistant".to_string(),
                text: Some("[act:happy] 好的，已经帮你查完了！".to_string()),
                ..Default::default()
            },
        ];
        let msgs = extract_focus_conversation_messages(&frames);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0], (true, "帮我看下这个".to_string()));
        assert_eq!(msgs[1], (false, "好的，已经帮你查完了！".to_string()));
    }

    #[test]
    fn phase0_high1_wgl_error_streak_drains_bounded_and_resets_on_clean_frame() {
        let mut streak = 0u32;
        let mut last = 0u32;

        // 1. 单帧队列里堆积超过 16 条错误，有界循环最多拉取 16 次且仅记为 1 个连续出错帧
        let mut pulls = 0u32;
        let tripped1 = update_wgl_error_streak(&mut streak, &mut last, || {
            pulls += 1;
            0x0502
        });
        assert_eq!(pulls, 16, "必须有界排空防止死循环");
        assert!(!tripped1);
        assert_eq!(streak, 1);
        assert_eq!(last, 0x0502);

        // 2. 第 2 帧再错 1 次 → streak = 2（仍未触发）
        let mut seq = [0x0505u32, 0].into_iter();
        assert!(!update_wgl_error_streak(&mut streak, &mut last, || {
            seq.next().unwrap_or(0)
        }));
        assert_eq!(streak, 2);

        // 3. 第 3 帧干净（返回 0）→ 必须立即归零计数！
        assert!(!update_wgl_error_streak(&mut streak, &mut last, || 0));
        assert_eq!(streak, 0, "干净帧必须归零连续出错帧计数");

        // 4. 真正连续 3 个出错帧才返回 true
        for expected in 1..=3 {
            let mut one = [0x0501u32, 0].into_iter();
            let tripped = update_wgl_error_streak(&mut streak, &mut last, || {
                one.next().unwrap_or(0)
            });
            assert_eq!(streak, expected);
            assert_eq!(tripped, expected == 3);
        }
        // Phase 1 已正式打通 --pet-wing 独立实心侧翼入口，标志位已置 true
        assert!(PET_SIBLING_WING_ENTRY_READY);
    }

    #[test]
    fn phase0_medium1_focus_attempt_budget_prevents_60fps_retry_storm() {
        let mut budget = 2u8;
        let mut calls = 0u32;

        // 1. HWND 尚未绑定时不扣减预算，也不调用 focus_fn
        assert!(!consume_input_wing_focus_attempt(&mut budget, false, || {
            calls += 1;
            false
        }));
        assert_eq!(budget, 2);
        assert_eq!(calls, 0);

        // 2. HWND 绑定后若系统前台锁持续拒绝 SetForegroundWindow，仅尝试 2 帧即停止，绝不 60FPS 无限重入
        for _ in 0..20 {
            let _ = consume_input_wing_focus_attempt(&mut budget, true, || {
                calls += 1;
                false
            });
        }
        assert_eq!(budget, 0);
        assert_eq!(calls, 2, "失败重试最多执行 2 帧");

        // 3. 成功时立刻归零预算
        let mut budget2 = 2u8;
        let mut calls2 = 0u32;
        assert!(consume_input_wing_focus_attempt(&mut budget2, true, || {
            calls2 += 1;
            true
        }));
        assert_eq!(budget2, 0);
        assert_eq!(calls2, 1);
    }

    #[test]
    fn phase1_route_a_and_route_b_turn_request_construction_and_close_modal_plan() {
        let mut prefs = CompanionPrefsDto::default();
        prefs.persona_mode = "custom".to_string();
        prefs.length_preset = "normal".to_string();
        prefs.enable_action_tag = true;

        // 1. 路线 A（伴随）：发往前台陪伴会话，默认 profile="companion"、toolPolicy="delegate-only"
        let req_a = build_pet_turn_request(
            BrainModeKind::RouteA,
            Some("fg_pet_1"),
            Some("main_sess_9"),
            "帮我检查一下昨天的日志".to_string(),
            &prefs,
        )
        .expect("RouteA request should build");
        assert_eq!(req_a.session_id, "fg_pet_1");
        assert_eq!(req_a.profile.as_deref(), Some("companion"));
        assert_eq!(req_a.tool_policy.as_deref(), Some("delegate-only"));
        assert!(req_a.companion_options.is_some());

        // 2. 路线 B（专注附身）：直发 bound_session_id，不带 profile="companion" 与 companion_options
        let req_b = build_pet_turn_request(
            BrainModeKind::RouteB,
            Some("fg_pet_1"),
            Some("main_sess_9"),
            "直接修改 Cargo 工作区配置".to_string(),
            &prefs,
        )
        .expect("RouteB request should build");
        assert_eq!(req_b.session_id, "main_sess_9");
        assert!(req_b.profile.is_none(), "路线 B 必须直连主会话而非 companion profile");
        assert!(req_b.tool_policy.is_none());
        assert!(req_b.companion_options.is_none());

        // 路线 B 未选定连接会话时明确返回错误
        let err_b = build_pet_turn_request(
            BrainModeKind::RouteB,
            Some("fg_pet_1"),
            None,
            "测试".to_string(),
            &prefs,
        )
        .unwrap_err();
        assert!(err_b.contains("会话"), "err={err_b}");

        // 3. 柔接管关闭回灌规划：生成 0-LLM summary_note 并截断超长回复
        let long_reply = "已完成全部检查：".repeat(30);
        let (tid, fg, note) =
            plan_close_delegation_modal(Some("task_42"), Some("fg_pet_1"), &long_reply)
                .expect("plan close modal");
        assert_eq!(tid, "task_42");
        assert_eq!(fg, "fg_pet_1");
        let note_str = note.expect("non-empty summary note");
        assert!(note_str.chars().count() <= 160);
        assert!(note_str.ends_with("..."));

        // 缺少 task_id 或 foreground_sid 时安全跳过
        assert!(plan_close_delegation_modal(None, Some("fg_pet_1"), "ok").is_none());
        assert!(plan_close_delegation_modal(Some("task_42"), None, "ok").is_none());
    }

    #[test]
    fn phase1_audit_recent_tasks_reverse_selection_and_busy_followup_guard() {
        let old_closed = DelegatedTaskSummaryDto {
            id: "dt_old".into(),
            status: "completed".into(),
            result_preview: Some("旧结果".into()),
            summary_note: Some("旧摘要".into()),
            closed_at: Some("1765000000000".into()),
            ..Default::default()
        };
        let new_unclosed = DelegatedTaskSummaryDto {
            id: "dt_new".into(),
            status: "completed".into(),
            result_preview: Some("新结果".into()),
            summary_note: None,
            closed_at: None,
            ..Default::default()
        };
        let st = DelegationStatusDto {
            ok: true,
            worker_sid: Some("wk_1".into()),
            recent_tasks: vec![old_closed.clone(), new_unclosed.clone()],
            ..Default::default()
        };
        // HIGH-3：必须从尾部倒序命中最新任务，而不是队首旧任务
        assert_eq!(latest_completed_task(&st).map(|t| t.id.as_str()), Some("dt_new"));
        assert_eq!(
            latest_unclosed_completed_task(&st).map(|t| t.id.as_str()),
            Some("dt_new")
        );
        assert_eq!(pick_close_modal_task_id(None, Some(&st)).as_deref(), Some("dt_new"));

        // 全部已结案时 latest_unclosed_completed_task 返回 None，不再反复自动弹窗
        let all_closed = DelegationStatusDto {
            ok: true,
            recent_tasks: vec![old_closed],
            ..Default::default()
        };
        assert!(latest_unclosed_completed_task(&all_closed).is_none());
        assert_eq!(
            latest_completed_task(&all_closed).map(|t| t.id.as_str()),
            Some("dt_old")
        );

        // MEDIUM-2：running_task 存在时禁止并发追问
        assert!(!is_worker_busy_for_followup(Some(&st)));
        let busy = DelegationStatusDto {
            ok: true,
            running_task: Some(DelegatedTaskSummaryDto {
                id: "dt_run".into(),
                status: "running".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(is_worker_busy_for_followup(Some(&busy)));

        // HIGH-2：toolPolicy 水合与归一化（未显式保存过的旧默认 none 自动升级为 delegate-only；显式保存的 none 完整保留）
        assert_eq!(normalize_companion_tool_policy(""), "delegate-only");
        assert_eq!(normalize_companion_tool_policy("unknown"), "delegate-only");
        assert_eq!(normalize_companion_tool_policy("none"), "none");
        assert_eq!(normalize_companion_tool_policy("memory-readonly"), "memory-readonly");
        assert_eq!(hydrate_companion_tool_policy("none", false), "delegate-only");
        assert_eq!(hydrate_companion_tool_policy("none", true), "none");
        assert_eq!(hydrate_companion_tool_policy("memory-readonly", false), "memory-readonly");
    }

    #[test]
    fn phase2_zero_token_staging_tray_aggregates_clears_and_packs_atomically() {
        let mut tray = StagingTray::default();
        assert!(tray.is_empty());

        // 1. 超过 8MB 的图片必须显式拒收（绝不静默压缩）
        let oversized = tray.push_image_pending(
            "huge.png".into(),
            "image/png".into(),
            MAX_STAGE_IMAGE_BYTES + 1,
        );
        assert!(oversized.is_err());
        assert!(oversized.unwrap_err().contains("8MB"));

        // 2. 连拖追加多模态项（图片 + 外部文件 + 选区引用），全程 0 Token 本地状态聚合
        let img_cid = tray
            .push_image_pending("screen.png".into(), "image/png".into(), 2048)
            .expect("stage pending image");
        assert!(tray.has_staging_in_flight());
        // 图片仍在上传中时阻止提交，避免丢失附件
        assert_eq!(
            tray.prepare_turn_payload("帮我看下截图"),
            Err(StagingPrepareError::StagingInFlight)
        );

        // 上传回调落盘 AttachmentRefDto
        let att_ref = AttachmentRefDto {
            id: "att_stage_99".into(),
            sha256: "deadbeef".into(),
            mime: "image/png".into(),
            bytes: 2048,
            kind: "image".into(),
            filename: Some("screen.png".into()),
        };
        assert!(tray.apply_image_staged(&img_cid, Ok(att_ref.clone())));
        assert!(!tray.has_staging_in_flight());

        // 追加外部只读文件（重复路径自动去重）与外部选区引用
        let f_name = tray
            .push_external_file(PathBuf::from(r"C:\work\logs\crash.log"))
            .expect("stage external file");
        assert_eq!(f_name, "crash.log");
        let _ = tray
            .push_external_file(PathBuf::from(r"C:\work\logs\crash.log"))
            .expect("dedup external file");
        assert_eq!(tray.len(), 2, "同路径外部文件应去重");

        tray.push_text_quote("VS Code".into(), "panic at line 42".into())
            .expect("stage quote");
        assert_eq!(tray.len(), 3);

        // 空指令即使暂存槽非空也不允许误发
        assert_eq!(
            tray.prepare_turn_payload("   "),
            Err(StagingPrepareError::EmptySubmission)
        );

        // 3. 原子打包为 RouteA TurnRequest + grantedReadPaths，且附带正确引用前缀
        let prefs = CompanionPrefsDto::default();
        let (req, grants) = build_pet_turn_request_with_staging(
            BrainModeKind::RouteA,
            Some("fg_pet_2"),
            None,
            "帮我定位报错原因",
            &prefs,
            &tray,
        )
        .expect("atomic staged turn request");
        assert_eq!(req.session_id, "fg_pet_2");
        let atts = req.attachments.as_deref().expect("attachments present");
        assert_eq!(atts.len(), 1);
        assert_eq!(atts[0].id, "att_stage_99");
        assert_eq!(grants, vec![r"C:\work\logs\crash.log".to_string()]);
        assert_eq!(req.granted_read_paths, grants);
        let text_body = req.text.as_deref().unwrap_or("");
        assert!(text_body.contains("[引用来自 VS Code]:\npanic at line 42"));
        assert!(text_body.contains("[已附带只读文件 crash.log: C:\\work\\logs\\crash.log]"));
        assert!(text_body.ends_with("帮我定位报错原因"));

        // 4. 单项移除与 Esc 全清（0 Token 取消）
        let removed = tray.remove(1);
        assert!(matches!(removed, Some(StagedItem::ExternalFile { .. })));
        assert_eq!(tray.len(), 2);
        tray.clear();
        assert!(tray.is_empty());

        // 5. 暂存槽上限 MAX_STAGED_ITEMS (= 8) 保护
        for i in 0..MAX_STAGED_ITEMS {
            tray.push_text_quote("Editor".into(), format!("snippet #{i}"))
                .expect("within cap");
        }
        let overflow = tray.push_text_quote("Editor".into(), "overflow".into());
        assert!(overflow.is_err());
    }

    #[test]
    fn phase2_high2_single_escape_consumes_strictly_one_layer_and_blocks_same_frame_reconsume() {
        let mut st = PetEscapeState {
            voice_active: true,
            tts_active: true,
            settings_open: true,
            pending_writeback: true,
            soft_modal_expanded: true,
            staging_non_empty: true,
            input_open: true,
        };

        // 1. 录音态按一次 Esc -> 仅取消录音；同一帧子视口检查时因 already_consumed_this_frame=true 必返回 None
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::CancelVoice);
        st.voice_active = false;
        assert_eq!(decide_pet_escape_action(st, true), PetEscapeAction::None);

        // 2. 播报态 -> 仅停止 TTS
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::StopTts);
        st.tts_active = false;
        assert_eq!(decide_pet_escape_action(st, true), PetEscapeAction::None);

        // 3. 设置窗 -> 仅关闭设置窗
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::CloseSettings);
        st.settings_open = false;
        assert_eq!(decide_pet_escape_action(st, true), PetEscapeAction::None);

        // 3.5 Phase 3：待确认的受控写回条 -> 优先取消写回，绝不同帧关闭柔接管或清空暂存槽
        assert_eq!(
            decide_pet_escape_action(st, false),
            PetEscapeAction::CancelWriteBack
        );
        st.pending_writeback = false;
        assert_eq!(decide_pet_escape_action(st, true), PetEscapeAction::None);

        // 4. 柔接管 + 暂存槽同时存在 -> 第一次 Esc 仅关闭柔接管，绝不同帧清空暂存槽或关侧翼
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::CloseSoftModal);
        st.soft_modal_expanded = false;
        assert_eq!(
            decide_pet_escape_action(st, true),
            PetEscapeAction::None,
            "同帧子视口绝不可二次消费暂存槽"
        );

        // 5. 暂存槽非空 + 输入侧翼打开 -> 下一次 Esc 仅清空暂存槽，同帧绝不可顺手关闭输入侧翼
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::ClearStagingTray);
        st.staging_non_empty = false;
        assert_eq!(
            decide_pet_escape_action(st, true),
            PetEscapeAction::None,
            "同帧 InputWing 绝不可因暂存槽刚清空而二次关窗"
        );

        // 6. 暂存槽已空 -> 下一次 Esc 才关闭输入侧翼
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::CloseInputWing);
        st.input_open = false;
        assert_eq!(decide_pet_escape_action(st, false), PetEscapeAction::None);
    }

    #[test]
    fn phase2_medium1_read_paths_grant_warning_surfaces_readonly_403_and_rejected() {
        let readonly_resp = Ok(GrantReadPathsResponseDto {
            ok: false,
            session_id: Some("s1".into()),
            granted: vec![],
            rejected: vec![],
            code: Some("SOUL_READONLY".into()),
            why: Some("只读模式下禁止新增外部只读白名单".into()),
            error: None,
        });
        let w = format_read_paths_grant_warning(&readonly_resp)
            .expect("ok=false 403 SOUL_READONLY 必须显式告警绝不静默吞错");
        assert!(w.contains("只读模式"), "warn={w}");

        let ok_resp = Ok(GrantReadPathsResponseDto {
            ok: true,
            session_id: Some("s1".into()),
            granted: vec![],
            rejected: vec![],
            code: None,
            why: None,
            error: None,
        });
        assert!(format_read_paths_grant_warning(&ok_resp).is_none());

        let err_resp = Err("network timeout".to_string());
        assert!(format_read_paths_grant_warning(&err_resp)
            .unwrap()
            .contains("network timeout"));
    }

    #[test]
    fn phase3_medium2_multiline_ide_writeback_warning_predicate() {
        assert!(should_warn_multiline_ide_writeback(
            "code.exe",
            "work",
            "line1\nline2"
        ));
        assert!(should_warn_multiline_ide_writeback(
            "Cursor.exe",
            "other",
            "echo hi\necho bye"
        ));
        assert!(!should_warn_multiline_ide_writeback(
            "code.exe",
            "work",
            "single line only"
        ));
        assert!(!should_warn_multiline_ide_writeback(
            "notepad.exe",
            "other",
            "line1\nline2"
        ));
    }

    #[test]
    fn leading_at_mention_parser_and_command_filter_avoid_false_positives() {
        // 句首 @ 与全角 ＠ 均应正确解析
        assert_eq!(parse_leading_at_mention("@"), Some((String::new(), None)));
        assert_eq!(
            parse_leading_at_mention("  ＠吃"),
            Some(("吃".to_string(), None))
        );
        assert_eq!(
            parse_leading_at_mention("@今天吃什么 辣一点"),
            Some(("今天吃什么".to_string(), Some("辣一点".to_string())))
        );
        assert_eq!(
            parse_leading_at_mention("@eat   "),
            Some(("eat".to_string(), Some(String::new())))
        );

        // 正文中间的邮箱、装饰器、普通文本绝不误触发
        assert_eq!(parse_leading_at_mention("发邮件给 foo@bar.com"), None);
        assert_eq!(parse_leading_at_mention("看看这个 @Override 注解"), None);
        assert_eq!(parse_leading_at_mention("今天天气真不错"), None);

        let cmds = vec![
            CompanionBusCommandDto {
                id: "companion-what-to-eat:eat".into(),
                plugin_id: "companion-what-to-eat".into(),
                name: "eat".into(),
                display_name: "今天吃什么".into(),
                aliases: vec!["吃什么".into(), "干饭".into()],
                description: "0-Token 随机抽一道今天吃什么".into(),
                placeholder: "可选：辣 / 清淡".into(),
                badge: "今天吃什么".into(),
                mode: "direct".into(),
            },
            CompanionBusCommandDto {
                id: "pomodoro:focus".into(),
                plugin_id: "pomodoro".into(),
                name: "pomo".into(),
                display_name: "番茄钟".into(),
                aliases: vec!["计时".into()],
                description: "开启 25 分钟专注倒计时".into(),
                placeholder: String::new(),
                badge: "番茄钟".into(),
                mode: "direct".into(),
            },
        ];

        assert_eq!(filter_bus_commands(&cmds, "").len(), 2);
        let hits = filter_bus_commands(&cmds, "吃什么");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "eat");

        let exact = match_exact_bus_command(&cmds, "干饭").expect("应通过别名精确命中");
        assert_eq!(exact.display_name, "今天吃什么");
        assert!(match_exact_bus_command(&cmds, "不存在的插件").is_none());
    }
}
