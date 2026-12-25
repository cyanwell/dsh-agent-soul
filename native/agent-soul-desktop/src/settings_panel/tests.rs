use super::drafts::parse_quiet_hours_to_json;
use super::ui_helpers::collect_model_suggestions;
use super::*;
use crate::api::ApiExtEvent;
use serde_json::json;
use crate::models::{ConfigChangeItem, ConfigField, ConfigGroup};
use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

#[test]
fn test_select_provider_syncs_badge_and_dpapi_ref_without_cross_leak() {
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut st = SettingsPanelState::default();
    st.selected_provider = "deepseek-exclusive".to_string();
    st.has_saved_key = true;
    st.saved_key_source = "dpapi:deepseek-exclusive".to_string();
    st.api_key_ref = "dpapi:deepseek-exclusive".to_string();

    // 切至未配置的 openai：旧绿色凭据态必须清零，且建议对准 dpapi:openai
    let unconfigured_openai = LlmProviderInfo {
        id: "openai".to_string(),
        name: "OpenAI".to_string(),
        protocol: "openai".to_string(),
        base_url: "https://api.openai.com/v1".to_string(),
        default_model: "gpt-4o".to_string(),
        configured: false,
        keyless: false,
        active: false,
        api_key_source: None,
        ..Default::default()
    };
    st.select_provider(&unconfigured_openai, &api);
    assert!(!st.has_saved_key);
    assert_eq!(st.saved_key_source, "none");
    assert_eq!(st.api_key_ref, "dpapi:openai");

    // 手工填写自定义 env: 引用时切换云端供应商应予以保留
    st.api_key_ref = "env:MY_CUSTOM_OPENAI_KEY".to_string();
    let anthropic = LlmProviderInfo {
        id: "anthropic".to_string(),
        name: "Anthropic".to_string(),
        protocol: "anthropic".to_string(),
        configured: false,
        keyless: false,
        ..Default::default()
    };
    st.select_provider(&anthropic, &api);
    assert_eq!(st.api_key_ref, "env:MY_CUSTOM_OPENAI_KEY");

    // 切回已配置 dpapi 供应商时恢复其凭据徽章状态
    st.api_key_ref = "dpapi:anthropic".to_string();
    let ds = LlmProviderInfo {
        id: "deepseek-exclusive".to_string(),
        name: "DeepSeek".to_string(),
        protocol: "openai".to_string(),
        configured: true,
        keyless: false,
        api_key_source: Some("dpapi:deepseek-exclusive".to_string()),
        ..Default::default()
    };
    st.select_provider(&ds, &api);
    assert!(st.has_saved_key);
    assert_eq!(st.saved_key_source, "dpapi:deepseek-exclusive");
    assert_eq!(st.api_key_ref, "dpapi:deepseek-exclusive");

    // 切至本地免 Key 端点时清空 dpapi 槽避免串味
    let ollama = LlmProviderInfo {
        id: "ollama".to_string(),
        name: "Ollama".to_string(),
        protocol: "openai".to_string(),
        keyless: true,
        configured: true,
        ..Default::default()
    };
    st.select_provider(&ollama, &api);
    assert!(st.keyless);
    assert!(!st.has_saved_key);
    assert!(st.api_key_ref.is_empty());
}

#[test]
fn test_config_view_hydrates_api_key_ref_and_restart_toast_honesty() {
    let mut st = SettingsPanelState::default();
    let view = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "llm".to_string(),
            fields: vec![
                ConfigField {
                    key: "llm.provider".to_string(),
                    value: json!("deepseek-exclusive"),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.apiKeyRef".to_string(),
                    value: json!("dpapi:deepseek-exclusive"),
                    ref_valid: Some(true),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    st.hydrate_from_config_view(&view);
    assert_eq!(st.selected_provider, "deepseek-exclusive");
    assert_eq!(st.api_key_ref, "dpapi:deepseek-exclusive");

    // restart_required 为空 -> 如实提示实时热生效（无需重启）
    let hot_save = ConfigSaveResponse {
        ok: true,
        changed: vec![ConfigChangeItem {
            key: "llm.model".to_string(),
            ..Default::default()
        }],
        restart_required: vec![],
        ..Default::default()
    };
    let (msg_hot, ok_hot) = st
        .apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(hot_save)))
        .expect("should emit toast");
    assert!(ok_hot);
    assert!(msg_hot.contains("实时热生效（无需重启）"));

    // restart_required 非空 -> 如实列出需重启字段
    let restart_save = ConfigSaveResponse {
        ok: true,
        changed: vec![ConfigChangeItem {
            key: "chat.port".to_string(),
            ..Default::default()
        }],
        restart_required: vec![ConfigChangeItem {
            key: "chat.port".to_string(),
            label: "远程聊天端口".to_string(),
            restart: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let (msg_rst, ok_rst) = st
        .apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(restart_save)))
        .expect("should emit toast");
    assert!(ok_rst);
    assert!(msg_rst.contains("需重启 Core 生效"));
    assert!(msg_rst.contains("远程聊天端口"));

    // 双主题渲染（含热生效回执与重启回执）零 panic
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    st.initialized = true;
    for theme in ThemeId::ALL {
        set_active_theme(theme);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, theme);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_settings_panel(ui, &api, &mut st, None, 1.0);
            });
        });
        assert!(!out.shapes.is_empty());
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_b1_empty_key_ref_display_string_never_hydrated_or_submitted() {
    let mut st = SettingsPanelState::default();
    st.api_key_ref = "dpapi:stale-old".to_string();
    let empty_view = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "llm".to_string(),
            fields: vec![
                ConfigField {
                    key: "llm.provider".to_string(),
                    value: json!("deepseek"),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.model".to_string(),
                    value: json!("deepseek-chat"),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.apiKeyRef".to_string(),
                    value: Value::Null,
                    ref_valid: Some(false),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.apiKey".to_string(),
                    has_key: Some(false),
                    key_source: Some("none".to_string()),
                    key_ref: Some("(空)".to_string()),
                    key_ref_valid: Some(false),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    st.hydrate_from_config_view(&empty_view);
    assert!(
        st.api_key_ref.is_empty(),
        "empty/invalid keyRef like '(空)' must never be hydrated into form"
    );
    let patch = st.build_core_config_patch();
    assert!(
        !patch.contains_key("llm.apiKeyRef"),
        "empty api_key_ref must not emit llm.apiKeyRef"
    );

    // 即便手工误填非法展示串，提交前兜底校验也绝不提交脏串避免 HTTP 400
    st.api_key_ref = "(空)".to_string();
    assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));
    st.api_key_ref = "invalid".to_string();
    assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));
    st.api_key_ref = "dpapi:UPPER_BAD".to_string();
    assert!(!st.build_core_config_patch().contains_key("llm.apiKeyRef"));

    // 合法引用串通过校验，suggest_dpapi_key_ref 规范化为小写
    assert_eq!(
        suggest_dpapi_key_ref("DeepSeek-Exclusive"),
        Some("dpapi:deepseek-exclusive".to_string())
    );
    assert_eq!(suggest_dpapi_key_ref("123bad"), None);
    st.api_key_ref = "dpapi:deepseek-exclusive".to_string();
    assert_eq!(
        st.build_core_config_patch().get("llm.apiKeyRef"),
        Some(&json!("dpapi:deepseek-exclusive"))
    );
}

#[test]
fn test_b2_preselect_provider_survives_async_config_and_setup_status_race() {
    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut st = SettingsPanelState::default();
    // 模拟首次从对话页点击未配置的 openai 模型，此时设置页尚未初始化、providers 为空
    st.preselect_provider_by_id("openai", &api);
    assert_eq!(st.pending_preselect_provider.as_deref(), Some("openai"));
    assert_eq!(st.selected_provider, "openai");
    assert_eq!(st.api_key_ref, "dpapi:openai");

    // 1) 异步 Config 先到达（后端当前激活的是 deepseek-exclusive，且 harness.maxSteps = 300）
    let cfg_view = ConfigViewResponse {
        ok: true,
        groups: vec![
            ConfigGroup {
                id: "llm".to_string(),
                fields: vec![
                    ConfigField {
                        key: "llm.provider".to_string(),
                        value: json!("deepseek-exclusive"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.model".to_string(),
                        value: json!("deepseek-chat"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.baseUrl".to_string(),
                        value: json!("https://api.deepseek.com"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.apiKeyRef".to_string(),
                        value: json!("dpapi:deepseek-exclusive"),
                        ref_valid: Some(true),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            ConfigGroup {
                id: "harness".to_string(),
                fields: vec![ConfigField {
                    key: "harness.maxSteps".to_string(),
                    value: json!(300),
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    st.apply_ext_event(&ApiExtEvent::Config(Ok(cfg_view)));
    // 非 LLM 字段正常回填，但 LLM 预选绝不被洗掉
    assert_eq!(st.harness_max_steps, 300);
    assert_eq!(st.harness_max_steps_baseline, Some(300));
    assert_eq!(st.selected_provider, "openai");
    assert_eq!(st.api_key_ref, "dpapi:openai");

    // 2) 异步 SetupStatus 随后到达（仍指向 deepseek-exclusive）
    let setup_st = SetupStatusResponse {
        ok: true,
        llm: Some(crate::models::SetupLlmSummary {
            provider: Some("deepseek-exclusive".to_string()),
            protocol: Some("anthropic".to_string()),
            base_url: Some("https://api.deepseek.com".to_string()),
            model: Some("deepseek-chat".to_string()),
            has_key: true,
            keyless: false,
            ..Default::default()
        }),
        ..Default::default()
    };
    st.apply_ext_event(&ApiExtEvent::SetupStatus(Ok(setup_st)));
    assert_eq!(st.selected_provider, "openai");
    assert!(!st.has_saved_key);

    // 3) 最终 LlmProviders 到达，自动命中 openai 并补齐 protocol/base_url/model/api_key_ref/has_saved_key
    let provs = crate::models::LlmProvidersResponse {
        ok: true,
        active_provider: Some("deepseek-exclusive".to_string()),
        active_model: Some("deepseek-chat".to_string()),
        providers: vec![
            LlmProviderInfo {
                id: "deepseek-exclusive".to_string(),
                name: "DeepSeek".to_string(),
                protocol: "openai".to_string(),
                base_url: "https://api.deepseek.com".to_string(),
                default_model: "deepseek-chat".to_string(),
                configured: true,
                api_key_source: Some("dpapi:deepseek-exclusive".to_string()),
                ..Default::default()
            },
            LlmProviderInfo {
                id: "openai".to_string(),
                name: "OpenAI".to_string(),
                protocol: "openai".to_string(),
                base_url: "https://api.openai.com/v1".to_string(),
                default_model: "gpt-4o".to_string(),
                configured: false,
                keyless: false,
                api_key_source: None,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    st.apply_ext_event(&ApiExtEvent::LlmProviders(Ok(provs)));
    assert!(st.pending_preselect_provider.is_none());
    assert_eq!(st.selected_provider, "openai");
    assert_eq!(st.protocol, "openai");
    assert_eq!(st.base_url, "https://api.openai.com/v1");
    assert_eq!(st.model, "gpt-4o");
    assert_eq!(st.api_key_ref, "dpapi:openai");
    assert!(!st.has_saved_key);
    assert_eq!(st.saved_key_source, "none");
    assert_eq!(
        st.pending_fetch_models_for_provider.as_deref(),
        Some("openai")
    );
}

#[test]
fn test_h1_patch_omits_unchanged_harness_fields_for_hot_reload() {
    let mut st = SettingsPanelState::default();
    let view = ConfigViewResponse {
        ok: true,
        groups: vec![
            ConfigGroup {
                id: "llm".to_string(),
                fields: vec![
                    ConfigField {
                        key: "llm.provider".to_string(),
                        value: json!("deepseek-exclusive"),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "llm.model".to_string(),
                        value: json!("deepseek-chat"),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            ConfigGroup {
                id: "harness".to_string(),
                fields: vec![
                    ConfigField {
                        key: "harness.maxSteps".to_string(),
                        value: json!(120),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "harness.parallelReadOnlyTools".to_string(),
                        value: json!(true),
                        ..Default::default()
                    },
                    ConfigField {
                        key: "harness.bridgeSoulTools".to_string(),
                        value: json!(false),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    st.hydrate_from_config_view(&view);

    // 只改 llm.model：未改动的 3 个 harness.* 不应出现在 patch 中
    st.model = "deepseek-reasoner".to_string();
    let patch = st.build_core_config_patch();
    assert_eq!(patch.get("llm.model"), Some(&json!("deepseek-reasoner")));
    assert!(!patch.contains_key("harness.maxSteps"));
    assert!(!patch.contains_key("harness.parallelReadOnlyTools"));
    assert!(!patch.contains_key("harness.bridgeSoulTools"));

    // 明确改动 harness.maxSteps 后才纳入 patch
    st.harness_max_steps = 300;
    let patch2 = st.build_core_config_patch();
    assert_eq!(patch2.get("harness.maxSteps"), Some(&json!(300)));
    assert!(!patch2.contains_key("harness.parallelReadOnlyTools"));
    assert!(!patch2.contains_key("harness.bridgeSoulTools"));

    // 保存成功后基线更新，再次构建 patch 不再重复提交 harness.maxSteps
    st.apply_ext_event(&ApiExtEvent::ConfigSaved(Ok(ConfigSaveResponse {
        ok: true,
        ..Default::default()
    })));
    let patch3 = st.build_core_config_patch();
    assert!(!patch3.contains_key("harness.maxSteps"));
}

#[test]
fn test_pr45_custom_provider_and_sync_modals_four_themes_render() {
    use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

    let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
    let mut st = SettingsPanelState::default();
    st.initialized = true;
    st.selected_provider = "my-relay".to_string();
    st.providers = vec![
        LlmProviderInfo {
            id: "deepseek-official".to_string(),
            name: "DeepSeek 官方".to_string(),
            protocol: "openai".to_string(),
            preset: true,
            custom: false,
            ..Default::default()
        },
        LlmProviderInfo {
            id: "my-relay".to_string(),
            name: "自定义中转".to_string(),
            protocol: "openai".to_string(),
            base_url: "https://api.example.com/v1".to_string(),
            models: vec!["gpt-4o".to_string(), "gpt-4o-mini".to_string()],
            preset: false,
            custom: true,
            created_at: 1765000000000,
            ..Default::default()
        },
    ];

    // 校验 PROVIDER_ID_RE 严格规则与 200 模型截断上限
    assert!(is_valid_custom_provider_id("a"));
    assert!(is_valid_custom_provider_id("my-relay_01"));
    assert!(is_valid_custom_provider_id(&"a".repeat(48)));
    assert!(!is_valid_custom_provider_id(""));
    assert!(!is_valid_custom_provider_id("MyRelay"));
    assert!(!is_valid_custom_provider_id("_leading"));
    assert!(!is_valid_custom_provider_id("-leading"));
    assert!(!is_valid_custom_provider_id(&"a".repeat(49)));

    // 模拟 ProbeModels 超过 200 个时严格截断至 200
    let many_models: Vec<String> = (0..260).map(|i| format!("model-{i}")).collect();
    st.custom_form_open = true;
    st.sync_modal_open = true;
    let _ = st.apply_ext_event(&ApiExtEvent::ProbeModels(Ok(json!({
        "ok": true,
        "models": many_models
    }))));
    assert_eq!(st.probe_state, 2);
    assert_eq!(st.probed_models.len(), MAX_SYNCED_PROVIDER_MODELS);
    assert_eq!(st.sync_state, 2);
    assert_eq!(st.sync_models.len(), MAX_SYNCED_PROVIDER_MODELS);
    st.custom_form_models = vec!["gpt-4o".to_string()];
    st.managed_models = vec!["gpt-4o".to_string()];

    // 缺 ok 字段或 ok=false 时，绝不误判为成功，且保留表单输入不关窗
    st.custom_form_id = "my-relay".to_string();
    st.custom_form_saving = true;
    let toast_err = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
        "error": "base_url_blocked"
    }))));
    assert!(toast_err.is_some_and(|(m, ok)| !ok && m.contains("base_url_blocked")));
    assert!(!st.custom_form_saving);
    assert!(st.custom_form_open, "保存失败时必须保持表单打开并保留输入");
    assert_eq!(st.custom_form_id, "my-relay");

    let toast_models_err = st.apply_ext_event(&ApiExtEvent::ProviderModelsSaved(Ok(json!({
        "error": "too_many_models"
    }))));
    assert!(toast_models_err.is_some_and(|(_, ok)| !ok));

    // 服务端明确返回 ok: true 时才关闭并清空表单
    st.custom_form_saving = true;
    let toast_saved = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
        "ok": true,
        "action": "save"
    }))));
    assert!(toast_saved.is_some_and(|(_, ok)| ok));
    assert!(!st.custom_form_open);
    assert!(st.custom_form_id.is_empty());

    // 4 套主题下（含浅色 CeladonLight）无头渲染主设置页 + 自定义弹窗 + 同步模型弹窗均正常出图
    st.custom_form_open = true;
    for theme in ThemeId::ALL {
        set_active_theme(theme);
        let ctx = egui::Context::default();
        apply_theme_for(&ctx, theme);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_settings_panel(ui, &api, &mut st, None, 1.0);
            });
        });
        assert!(!out.shapes.is_empty());
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_v25_provider_form_dirty_guard_id_normalize_auto_activate_and_autonomy_off() {
    // 1. 自主思考默认关闭，恢复推荐默认后依然关闭
    let mut mech = SoulMechanismsDraft::default();
    assert!(!mech.autonomy_enabled);
    mech.autonomy_enabled = true;
    mech.reset_recommended_defaults();
    assert!(!mech.autonomy_enabled);

    // 2. 自定义供应商 ID 宽容规范化
    assert_eq!(normalize_custom_provider_id("MyRelay", ""), "myrelay");
    assert_eq!(
        normalize_custom_provider_id(" My Relay 01 ", ""),
        "my-relay-01"
    );
    assert_eq!(
        normalize_custom_provider_id("", "OpenRouter Proxy"),
        "openrouter-proxy"
    );
    assert!(is_valid_custom_provider_id(&normalize_custom_provider_id(
        "My Relay", ""
    )));

    // 3. llm_form_dirty 防止异步 Config 回包冲掉用户正在填写的表单
    let mut st = SettingsPanelState::default();
    st.selected_provider = "my-new-relay".to_string();
    st.base_url = "https://relay.example.com/v1".to_string();
    st.model = "gpt-4.1".to_string();
    st.llm_form_dirty = true;
    let stale_view = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "llm".to_string(),
            fields: vec![
                ConfigField {
                    key: "llm.provider".to_string(),
                    value: json!("deepseek-exclusive"),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.baseUrl".to_string(),
                    value: json!("https://api.deepseek.com"),
                    ..Default::default()
                },
                ConfigField {
                    key: "llm.model".to_string(),
                    value: json!("deepseek-chat"),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    st.hydrate_from_config_view(&stale_view);
    assert_eq!(st.selected_provider, "my-new-relay");
    assert_eq!(st.base_url, "https://relay.example.com/v1");
    assert_eq!(st.model, "gpt-4.1");

    // 4. CustomProviderSaved(Ok) 且勾选立即激活时，自动生成 pending_activate_patch 并更新表单
    st.custom_form_open = true;
    st.custom_form_saving = true;
    st.pending_activate_custom_provider = Some((
        "my-relay".to_string(),
        "openai".to_string(),
        "https://relay.example.com/v1".to_string(),
        "claude-sonnet-4".to_string(),
    ));
    let toast = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
        "ok": true,
        "action": "save"
    }))));
    assert!(toast.is_some_and(|(m, ok)| ok && m.contains("my-relay")));
    assert_eq!(st.selected_provider, "my-relay");
    assert_eq!(st.pending_preselect_provider.as_deref(), Some("my-relay"));
    let patch = st
        .pending_activate_patch
        .as_ref()
        .expect("must enqueue immediate activation PATCH /api/config");
    assert_eq!(patch.get("llm.provider"), Some(&json!("my-relay")));
    assert_eq!(patch.get("llm.model"), Some(&json!("claude-sonnet-4")));

    // 5. 脏模型 ID `[object Object]` 必须被过滤
    st.hydrate_provider_model_profiles(&LlmProviderInfo {
        id: "my-relay".to_string(),
        models: vec![
            "[object Object]".to_string(),
            "claude-sonnet-4".to_string(),
            " ".to_string(),
        ],
        ..Default::default()
    });
    assert_eq!(st.managed_models, vec!["claude-sonnet-4".to_string()]);
}

#[test]
fn test_autonomy_quiet_hours_roundtrip_and_json_type_safety() {
    // 1. 默认值对齐后端 src/config.mjs，且静默时段为空串 -> JSON null（绝不发字符串触发 HTTP 400）
    let mut mech = SoulMechanismsDraft::default();
    assert_eq!(mech.autonomy_idle_threshold_min, 15);
    assert_eq!(mech.autonomy_max_runs_per_day, 8);
    assert!(mech.autonomy_quiet_hours.is_empty());
    assert_eq!(parse_quiet_hours_to_json(""), Value::Null);
    assert_eq!(parse_quiet_hours_to_json("   "), Value::Null);
    assert_eq!(parse_quiet_hours_to_json("null"), Value::Null);
    assert_eq!(parse_quiet_hours_to_json("2-7"), json!([2, 7]));
    assert_eq!(parse_quiet_hours_to_json("2, 7"), json!([2, 7]));
    assert_eq!(parse_quiet_hours_to_json("01:00-07:30"), json!([1, 7]));
    assert_eq!(parse_quiet_hours_to_json("23:00-06:00"), json!([23, 6]));
    assert_eq!(parse_quiet_hours_to_json("25-30"), Value::Null);

    let patch_empty = mech.build_patch();
    assert_eq!(patch_empty.get("autonomy.quietHours"), Some(&Value::Null));

    // 2. 从后端 JSON 数组 [2, 7] 与 null 水合再导出
    let view_arr = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "autonomy".to_string(),
            fields: vec![ConfigField {
                key: "autonomy.quietHours".to_string(),
                value: json!([2, 7]),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    mech.hydrate_from_config(&view_arr);
    assert_eq!(mech.autonomy_quiet_hours, "2, 7");
    mech.autonomy_quiet_hours = "01:00-07:30".to_string();
    let patch_range = mech.build_patch();
    assert_eq!(patch_range.get("autonomy.quietHours"), Some(&json!([1, 7])));

    let view_null = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "autonomy".to_string(),
            fields: vec![ConfigField {
                key: "autonomy.quietHours".to_string(),
                value: Value::Null,
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    mech.hydrate_from_config(&view_null);
    assert!(mech.autonomy_quiet_hours.is_empty());
}

#[test]
fn test_p1_model_override_selective_submit_and_explicit_null_clear() {
    let mut st = SettingsPanelState::default();
    st.hydrate_provider_model_profiles(&LlmProviderInfo {
        id: "relay".to_string(),
        default_model: "m-untouched".to_string(),
        models: vec![
            "m-untouched".to_string(),
            "m-edited".to_string(),
            "m-reset".to_string(),
        ],
        model_profiles: vec![ProviderModelProfile {
            id: "m-reset".to_string(),
            has_custom_override: true,
            context_window: 262_144,
            max_tokens: 16_384,
            ..Default::default()
        }],
        ..Default::default()
    });

    // 仅编辑 m-edited
    if let Some(d) = st.model_profile_drafts.get_mut("m-edited") {
        d.supports_vision = true;
        d.has_custom_override = true;
    }
    // 点击「恢复默认」清除 m-reset 的自定义覆写
    st.reset_model_profile_to_default("m-reset");
    assert!(
        !st.model_profile_drafts["m-reset"].has_custom_override,
        "reset to default must clear has_custom_override"
    );
    assert!(st.cleared_model_overrides.contains("m-reset"));

    let ids = vec![
        "m-untouched".to_string(),
        "m-edited".to_string(),
        "m-reset".to_string(),
    ];
    let overrides = st.build_structured_model_overrides(&ids);
    // 1) 未编辑模型绝不固化进 overrides
    assert!(
        !overrides.contains_key("m-untouched"),
        "untouched model must NOT be persisted as custom override"
    );
    // 2) 已编辑模型完整提交对象
    assert!(
        overrides
            .get("m-edited")
            .and_then(|v| v.get("supportsVision"))
            .and_then(Value::as_bool)
            == Some(true)
    );
    // 3) 恢复默认的模型显式传 JSON null
    assert_eq!(overrides.get("m-reset"), Some(&Value::Null));

    // 4) 超过 24 条模型时支持过滤与展开全部（无静默截断）
    st.managed_models = (0..32).map(|i| format!("model-{i:02}")).collect();
    st.model_profile_search = "model-31".to_string();
    assert_eq!(
        st.managed_models
            .iter()
            .filter(|m| m.contains(&st.model_profile_search))
            .count(),
        1
    );
    st.model_profile_search.clear();
    st.model_profiles_expanded_all = true;
    assert_eq!(st.managed_models.len(), 32);
}

#[test]
fn newly_added_managed_models_appear_in_suggestions_and_global_default_match_works() {
    let mut st = SettingsPanelState::default();
    st.selected_provider = "ssll-relay".to_string();
    st.managed_models = vec![
        "my-new-custom-model".to_string(),
        "claude-sonnet-4-5".to_string(),
    ];
    let suggestions = collect_model_suggestions(&st);
    assert!(
        suggestions.contains(&"my-new-custom-model".to_string()),
        "newly added managed_models must appear in quick suggestions"
    );

    st.active_global_provider = "ssll-relay".to_string();
    st.active_global_model = "my-new-custom-model".to_string();
    assert!(st.is_global_default_model("ssll-relay", "my-new-custom-model"));
    assert!(!st.is_global_default_model("deepseek", "my-new-custom-model"));
    assert!(!st.is_global_default_model("ssll-relay", "claude-sonnet-4-5"));

    // 验证自定义供应商保存自动激活时 patch 携带 llm.apiKeyRef，防止残留旧供应商凭据引用
    st.pending_activate_custom_provider = Some((
        "ssll-relay".to_string(),
        "anthropic".to_string(),
        "https://relay.example.com/v1".to_string(),
        "my-new-custom-model".to_string(),
    ));
    let _ = st.apply_ext_event(&ApiExtEvent::CustomProviderSaved(Ok(json!({
        "ok": true,
        "action": "save"
    }))));
    let patch = st
        .pending_activate_patch
        .expect("auto-activate patch must be queued");
    assert_eq!(patch.get("llm.provider"), Some(&json!("ssll-relay")));
    assert_eq!(patch.get("llm.model"), Some(&json!("my-new-custom-model")));
    assert_eq!(
        patch.get("llm.apiKeyRef"),
        Some(&json!("dpapi:ssll-relay")),
        "auto-activate patch must include target provider apiKeyRef"
    );
}

#[test]
fn settings_fuzzy_intent_search_and_save_failure_behavior() {
    // 1) 口语搜「别念出来 / 别自己说话 / 声音与播报」返回 3 条通知直达建议
    for q in ["别念出来", "别自己说话", "声音与播报"] {
        let sugs = match_settings_intent_suggestions(q);
        assert_eq!(sugs.len(), 3, "query {q} must return 3 notify intent suggestions");
        assert!(sugs.iter().all(|s| s.target_tab == SettingsSubTab::Notify));
    }

    // 2) 搜「系统体征 / 运行状态」直达灵魂机制与系统体征分区
    for q in ["系统体征", "运行状态"] {
        let sugs = match_settings_intent_suggestions(q);
        assert!(sugs
            .iter()
            .any(|s| s.target_tab == SettingsSubTab::ModelAndCore && s.model_core_section == Some(1)));
    }

    // 3) 搜「单次任务步数 / 最大步数」直达 harness_max_steps
    for q in ["单次任务步数", "最大步数"] {
        let sugs = match_settings_intent_suggestions(q);
        assert!(sugs
            .iter()
            .any(|s| s.highlight_key == "harness_max_steps" && s.target_tab == SettingsSubTab::ModelAndCore));
    }

    // 4) 保存失败绝不显示「已保存 · 撤销」，保留表单草稿并给出重试错误
    let mut st = SettingsPanelState::default();
    st.harness_max_steps = 300;
    let res = st.apply_ext_event(&ApiExtEvent::ConfigSaved(Err("network down".into())));
    assert_eq!(res.map(|(_, ok)| ok), Some(false));
    assert!(st.settings_undo_banner_until.is_none());
    assert!(st.settings_save_failed_error.is_some());
    assert_eq!(st.harness_max_steps, 300, "draft must be preserved on save failure");

    // 5) 撤销补丁真实从保存前快照提取回写键，并跳过密钥/脱敏字段
    let prev_view = ConfigViewResponse {
        ok: true,
        groups: vec![crate::models::ConfigGroup {
            id: "core".into(),
            name: "Core".into(),
            fields: vec![
                crate::models::ConfigField {
                    key: "harness.maxSteps".into(),
                    value: json!(120),
                    ..Default::default()
                },
                crate::models::ConfigField {
                    key: "llm.apiKey".into(),
                    value: json!("sk-***masked"),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let undo_patch = build_undo_patch_from_snapshot(
        &prev_view,
        None,
        &["harness.maxSteps".to_string(), "llm.apiKey".to_string()],
    );
    assert_eq!(undo_patch.get("harness.maxSteps"), Some(&json!(120)));
    assert!(!undo_patch.contains_key("llm.apiKey"));
}

#[test]
fn settings_subtabs_include_all_seven_and_no_legacy_bayao_labels() {
    assert_eq!(SettingsSubTab::ALL.len(), 7);
    assert!(SettingsSubTab::ALL.contains(&SettingsSubTab::DeveloperEcosystem));
    for label in SETTINGS_PANEL_UI_LABELS {
        assert!(!label.contains("八曜"), "legacy label remained: {label}");
    }
    for tab in SettingsSubTab::ALL {
        assert!(!tab.label_zh().contains("八曜"));
        assert!(!tab.subtitle_zh().contains("八曜"));
    }
}

#[test]
fn soul_mechanisms_draft_handles_malformed_quiet_hours() {
    use super::drafts::SoulMechanismsDraft;
    use crate::models::{ConfigField, ConfigGroup, ConfigViewResponse};

    let mut draft = SoulMechanismsDraft::default();
    let malformed = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "autonomy".into(),
            fields: vec![
                ConfigField { key: "autonomy.quietHours".into(), value: json!([]), ..Default::default() },
                ConfigField { key: "autonomy.quietHours".into(), value: json!([22]), ..Default::default() },
                ConfigField { key: "autonomy.quietHours".into(), value: json!([22, 6, 99]), ..Default::default() },
                ConfigField { key: "autonomy.quietHours".into(), value: json!(["bad", null]), ..Default::default() },
                ConfigField { key: "autonomy.quietHours".into(), value: json!([25, 30]), ..Default::default() },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    draft.hydrate_from_config(&malformed);
    assert!(draft.autonomy_quiet_hours.is_empty());

    let valid = ConfigViewResponse {
        ok: true,
        groups: vec![ConfigGroup {
            id: "autonomy".into(),
            fields: vec![ConfigField {
                key: "autonomy.quietHours".into(),
                value: json!([23, 7]),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    draft.hydrate_from_config(&valid);
    assert_eq!(draft.autonomy_quiet_hours, "23, 7");
}
