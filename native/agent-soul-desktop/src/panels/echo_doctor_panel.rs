use super::{
    extract_json_field_str, filter_chip, format_bytes_human, format_value_brief, render_chip_badge,
    render_empty_glass_notice, render_inline_icon, render_mini_stat, render_section_title,
    themed_glass_card, truncate_chars, PanelsState,
};
use crate::api::ApiHub;
use crate::models::{StorageDomainsBreakdown, TieredStorageHealthResponse};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, paint_metric_ring, status_beacon, IconKind};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, RichText,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, TextFormat, Ui,
};

// ════════════════════════════════════════════════════════════════════════════
// 子页 6：15 项 ECHO 体检 & 哨兵 + 四域分层存储健康 & 库维护卡
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_doctor_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();

    // 首次进入体检子页按需懒加载四域分层存储健康快照
    if !state.storage_health_loaded && !state.storage_health_busy {
        state.storage_health_loaded = true;
        state.storage_health_busy = true;
        state.storage_health_error = None;
        api.fetch_storage_health();
    }

    ScrollArea::vertical()
        .id_salt("echo_doctor_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            // 顶部控制栏：强制重跑体检 + 刷新哨兵
            themed_glass_card(ui, Some(crate::theme::active_palette().semantic_warn), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::DualCoreShield,
                        "15 项 ECHO 深度体检、回声哨兵与四域分层存储健康",
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    if action_pill_button(
                        ui,
                        Some(IconKind::DualCoreShield),
                        if state.doctor_busy {
                            "体检运行中…"
                        } else {
                            "强制重跑体检"
                        },
                        crate::theme::active_palette().semantic_warn,
                        !state.doctor_busy,
                        elapsed,
                    )
                    .clicked()
                        && !state.doctor_busy
                    {
                        state.doctor_busy = true;
                        state.doctor_error = None;
                        api.fetch_echo_doctor(true);
                        state.storage_health_busy = true;
                        api.fetch_storage_health();
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        if state.sentinel_busy {
                            "哨兵探测中…"
                        } else {
                            "刷新哨兵"
                        },
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                        && !state.sentinel_busy
                    {
                        state.sentinel_busy = true;
                        api.fetch_echo_sentinel(true);
                    }
                });

                if let Some(err) = state.doctor_error.as_deref() {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("体检/哨兵请求异常: {err}"))
                            .size(12.0)
                            .color(crate::theme::active_palette().semantic_err),
                    );
                }
            });

            ui.add_space(10.0);

            // 顶部双列：左 = 健康度环形仪表 + 体检统计，右 = 哨兵探针卡片
            let doc = state.echo_doctor.as_ref();
            let (ok_cnt, warn_cnt, err_cnt, total_cnt) = match doc {
                Some(d) => {
                    let mut ok_n = 0usize;
                    let mut warn_n = 0usize;
                    let mut err_n = 0usize;
                    for c in &d.checks {
                        match classify_doctor_check(c.ok, c.status.as_deref(), c.level.as_deref()) {
                            0 => ok_n += 1,
                            1 => warn_n += 1,
                            _ => err_n += 1,
                        }
                    }
                    (ok_n, warn_n, err_n, d.checks.len())
                }
                None => (0, 0, 0, 0),
            };
            let health_ratio = if total_cnt > 0 {
                (ok_cnt as f32 + warn_cnt as f32 * 0.5) / total_cnt as f32
            } else {
                0.0
            };
            let ring_col = if total_cnt == 0 {
                tp.text_muted
            } else if err_cnt > 0 {
                crate::theme::active_palette().semantic_err
            } else if warn_cnt > 0 {
                crate::theme::active_palette().semantic_warn
            } else {
                crate::theme::active_palette().semantic_ok
            };
            let ring_val = if total_cnt > 0 {
                format!("{}%", (health_ratio * 100.0).round() as u32)
            } else {
                "待检".to_string()
            };

            ui.columns(2, |cols| {
                themed_glass_card(&mut cols[0], Some(ring_col), |ui| {
                    ui.set_min_height(132.0);
                    ui.horizontal(|ui| {
                        let (ring_r, _) = ui.allocate_exact_size(vec2(92.0, 92.0), Sense::hover());
                        paint_metric_ring(
                            ui.painter(),
                            ring_r.center(),
                            38.0,
                            health_ratio,
                            ring_col,
                            5.5,
                            "体检健康度",
                            &ring_val,
                        );
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 5.0;
                            let overall = doc
                                .and_then(|d| d.overall.as_deref())
                                .unwrap_or("尚未体检");
                            status_beacon(
                                ui,
                                &format!("综合评级: {overall}"),
                                ring_col,
                                err_cnt == 0 && total_cnt > 0,
                                elapsed,
                            );
                            ui.horizontal_wrapped(|ui| {
                                render_chip_badge(
                                    ui,
                                    &format!("通过 {ok_cnt}"),
                                    crate::theme::active_palette().semantic_ok,
                                );
                                render_chip_badge(ui, &format!("告警 {warn_cnt}"), crate::theme::active_palette().semantic_warn);
                                render_chip_badge(
                                    ui,
                                    &format!("异常 {err_cnt}"),
                                    if err_cnt > 0 {
                                        crate::theme::active_palette().semantic_err
                                    } else {
                                        tp.text_muted
                                    },
                                );
                            });
                            if let Some(d) = state.echo_doctor.as_ref() {
                                let cache_txt = if d.cached {
                                    format!(
                                        "缓存快照 ({}ms 前) · 时间 {}",
                                        d.age_ms.unwrap_or(0),
                                        d.at.as_deref().unwrap_or("—")
                                    )
                                } else {
                                    format!("实时直跑 · 时间 {}", d.at.as_deref().unwrap_or("—"))
                                };
                                ui.label(RichText::new(cache_txt).size(12.0).color(tp.text_muted));
                                if let Some(why) = d.why.as_deref().or(d.error.as_deref()) {
                                    ui.label(
                                        RichText::new(why).size(12.0).color(crate::theme::active_palette().semantic_warn),
                                    );
                                }
                            } else {
                                ui.label(
                                    RichText::new("点击「强制重跑体检」执行全部 15 项 ECHO 诊断。")
                                        .size(12.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                    });
                });

                let sent = state.echo_sentinel.as_ref();
                let sent_col = match sent {
                    Some(s) if s.probing => tp.accent_secondary,
                    Some(s) if s.ok && s.stale != Some(true) => crate::theme::active_palette().semantic_ok,
                    Some(s) if s.stale == Some(true) => crate::theme::active_palette().semantic_warn,
                    Some(_) => crate::theme::active_palette().semantic_err,
                    None => tp.text_muted,
                };
                themed_glass_card(&mut cols[1], Some(sent_col), |ui| {
                    ui.set_min_height(132.0);
                    ui.horizontal_wrapped(|ui| {
                        render_section_title(
                            ui,
                            IconKind::VitalPulse,
                            "回声哨兵探针 (/api/echo-sentinel)",
                            sent_col,
                            elapsed,
                        );
                        ui.scope(|ui| {
                            if let Some(s) = sent {
                                status_beacon(
                                    ui,
                                    if s.probing {
                                        "探针巡检中"
                                    } else {
                                        s.state.as_deref().unwrap_or("就绪")
                                    },
                                    sent_col,
                                    s.probing || s.ok,
                                    elapsed,
                                );
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if let Some(s) = sent {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(
                                ui,
                                if s.stale == Some(true) {
                                    "已过鲜 (stale)"
                                } else {
                                    "新鲜有效"
                                },
                                if s.stale == Some(true) {
                                    crate::theme::active_palette().semantic_warn
                                } else {
                                    crate::theme::active_palette().semantic_ok
                                },
                            );
                            if let Some(age) = s.age_ms {
                                render_chip_badge(
                                    ui,
                                    &format!("距今 {:.1}s", age as f64 / 1000.0),
                                    tp.accent_secondary,
                                );
                            }
                            if let Some(ttl) = s.ttl_ms {
                                render_chip_badge(
                                    ui,
                                    &format!("TTL {}s", ttl / 1000),
                                    tp.text_secondary,
                                );
                            }
                        });
                        ui.add_space(5.0);
                        ui.label(
                            RichText::new(format!(
                                "最近探针时间: {}",
                                s.result_at
                                    .as_deref()
                                    .or(s.at.as_deref())
                                    .unwrap_or("—")
                            ))
                            .size(12.0)
                            .color(tp.text_secondary),
                        );
                        if let Some(why) = s.why.as_deref().filter(|w| !w.trim().is_empty()) {
                            ui.label(
                                RichText::new(format!("哨兵说明: {why}"))
                                    .size(12.0)
                                    .color(crate::theme::active_palette().semantic_warn),
                            );
                        }
                        if let Some(rec) = &s.record {
                            ui.label(
                                RichText::new(format!("探针摘要: {}", format_value_brief(rec, 120)))
                                    .monospace()
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("等待同步回声哨兵状态，可点击右上角「刷新哨兵」即时探活。")
                                .size(12.0)
                                .color(tp.text_muted),
                        );
                    }
                });
            });

            // ── v2.0.0 新增核心区：四域分层存储健康 & 库维护卡 ─────────────
            ui.add_space(12.0);
            render_tiered_storage_health_card(ui, api, state, elapsed);

            ui.add_space(12.0);

            // 下方：15 项体检条目清单
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                ui.horizontal_wrapped(|ui| {
                    render_section_title(
                        ui,
                        IconKind::Layers,
                        &format!("ECHO 体检条目清单 ({total_cnt} 项)"),
                        tp.accent_secondary,
                        elapsed,
                    );
                    ui.add_space(6.0);
                    if filter_chip(
                        ui,
                        "全部条目",
                        Some(total_cnt as u64),
                        !state.doctor_only_issues,
                        tp.accent_secondary,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.doctor_only_issues = false;
                    }
                    if filter_chip(
                        ui,
                        "仅看告警与异常",
                        Some((warn_cnt + err_cnt) as u64),
                        state.doctor_only_issues,
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.doctor_only_issues = !state.doctor_only_issues;
                    }
                });
                ui.add_space(8.0);

                if let Some(d) = state.echo_doctor.as_ref() {
                    let mut shown = 0usize;
                    for (idx, chk) in d.checks.iter().enumerate() {
                        let sev = classify_doctor_check(
                            chk.ok,
                            chk.status.as_deref(),
                            chk.level.as_deref(),
                        );
                        if state.doctor_only_issues && sev == 0 {
                            continue;
                        }
                        shown += 1;
                        let (col, badge_txt) = match sev {
                            0 => (crate::theme::active_palette().semantic_ok, "通过 OK"),
                            1 => (crate::theme::active_palette().semantic_warn, "告警 WARN"),
                            _ => (crate::theme::active_palette().semantic_err, "异常 FAIL"),
                        };
                        let name = chk
                            .name
                            .as_deref()
                            .or(chk.id.as_deref())
                            .unwrap_or("未命名检查项");
                        Frame::NONE
                            .fill(palette::mix_color(tp.bg_input, col, 0.04, 205))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 96)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(11, 8))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    render_chip_badge(
                                        ui,
                                        &format!("{:02}", idx + 1),
                                        tp.text_secondary,
                                    );
                                    render_chip_badge(ui, badge_txt, col);
                                    ui.label(
                                        crate::ui_kit::bold_text(name, 12.5, tp.text_primary),
                                    );
                                    if let Some(id) = chk.id.as_deref() {
                                        ui.label(
                                            RichText::new(id)
                                                .monospace()
                                                .size(12.0)
                                                .color(tp.text_muted),
                                        );
                                    }
                                    if let Some(ms) = chk.ms {
                                        render_chip_badge(
                                            ui,
                                            &format!("{ms}ms"),
                                            tp.text_muted,
                                        );
                                    }
                                });
                                if let Some(msg) =
                                    chk.message.as_deref().filter(|s| !s.trim().is_empty())
                                {
                                    ui.add_space(3.0);
                                    ui.label(
                                        RichText::new(msg).size(12.0).color(tp.text_primary),
                                    );
                                }
                                if let Some(det) = &chk.detail {
                                    let hint = extract_json_field_str(
                                        Some(det),
                                        &["hint", "suggestion", "advice", "reason"],
                                    )
                                    .unwrap_or_else(|| format_value_brief(det, 140));
                                    if !hint.is_empty() && hint != "null" {
                                        ui.label(
                                            RichText::new(format!("详情/建议: {hint}"))
                                                .size(12.0)
                                                .color(tp.text_secondary),
                                        );
                                    }
                                }
                            });
                        ui.add_space(5.0);
                    }
                    if shown == 0 {
                        render_empty_glass_notice(
                            ui,
                            IconKind::Check,
                            "当前筛选条件下无告警或异常检查项，全部体检通过。",
                            crate::theme::active_palette().semantic_ok,
                            elapsed,
                        );
                    }
                } else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::DualCoreShield,
                        "尚未加载体检清单，点击上方「强制重跑体检」即可查看全部 15 项体检结果与修复建议。",
                        crate::theme::active_palette().semantic_warn,
                        elapsed,
                    );
                }
            });
        });
}

/// v2.0.0 新增：四域分层存储健康 & 无损库维护 (ANALYZE) 暗玻璃卡片。
fn render_tiered_storage_health_card(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let health = state.storage_health.as_ref();

    let tier_status = health
        .and_then(|h| h.tier_status.as_deref())
        .unwrap_or("待检测");
    let tier_col = match tier_status {
        "four-domain-optimal" | "optimal" | "healthy" => crate::theme::active_palette().semantic_ok,
        "partially-tiered" | "warn" | "degraded" => crate::theme::active_palette().semantic_warn,
        "待检测" => tp.accent_secondary,
        _ => tp.accent_primary,
    };

    themed_glass_card(ui, Some(tier_col), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "四域分层存储健康与无损库维护 (/api/storage/health)",
                tier_col,
                elapsed,
            );
            render_chip_badge(ui, &format!("分层态: {tier_status}"), tier_col);
            if let Some(h) = health {
                if h.readonly {
                    render_chip_badge(ui, "只读体检", tp.accent_secondary);
                }
                if let Some(dom) = &h.domains {
                    render_chip_badge(
                        ui,
                        &format!("总库体积 {}", format_bytes_human(dom.total_library_bytes)),
                        tp.text_primary,
                    );
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.storage_health_busy {
                    "体检中…"
                } else {
                    "刷新存储健康"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.storage_health_busy
            {
                state.storage_health_busy = true;
                state.storage_health_error = None;
                api.fetch_storage_health();
            }

            if action_pill_button(
                ui,
                Some(IconKind::Sparkles),
                if state.storage_maintain_busy {
                    "维护执行中…"
                } else {
                    "执行无损库维护 (ANALYZE)"
                },
                crate::theme::active_palette().semantic_ok,
                !state.storage_maintain_busy,
                elapsed,
            )
            .clicked()
                && !state.storage_maintain_busy
            {
                state.storage_maintain_busy = true;
                state.storage_health_error = None;
                api.run_storage_maintain();
            }
        });

        if let Some(err) = state.storage_health_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("存储健康/维护异常: {err}"))
                    .size(12.0)
                    .color(crate::theme::active_palette().semantic_err),
            );
        }

        // 库维护执行回执条
        if let Some(m) = &state.storage_last_maintain {
            ui.add_space(7.0);
            let m_col = if m.ok && !m.skipped {
                crate::theme::active_palette().semantic_ok
            } else if m.skipped || m.readonly {
                crate::theme::active_palette().semantic_warn
            } else {
                crate::theme::active_palette().semantic_err
            };
            Frame::NONE
                .fill(palette::mix_color(tp.bg_input, m_col, 0.12, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(m_col, 150)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        render_chip_badge(
                            ui,
                            if m.ok && !m.skipped {
                                "无损维护完成"
                            } else if m.readonly {
                                "只读跳过维护"
                            } else if m.skipped {
                                "已跳过"
                            } else {
                                "维护失败"
                            },
                            m_col,
                        );
                        if !m.actions.is_empty() {
                            render_chip_badge(
                                ui,
                                &format!("执行动作: {}", m.actions.join(" + ")),
                                tp.accent_secondary,
                            );
                        }
                        render_chip_badge(
                            ui,
                            &format!("sqlite_stat1 {} 行", m.stat1_rows),
                            crate::theme::active_palette().accent_highlight,
                        );
                        if m.db_bytes > 0 {
                            render_chip_badge(
                                ui,
                                &format!(
                                    "热库 {} · 空闲页 {}",
                                    format_bytes_human(m.db_bytes),
                                    m.freelist_count
                                ),
                                tp.text_primary,
                            );
                        }
                        if let Some(msg) = m
                            .error
                            .as_deref()
                            .or(m.reason.as_deref())
                            .filter(|s| !s.trim().is_empty())
                        {
                            ui.label(RichText::new(msg).size(12.0).color(m_col));
                        }
                    });
                });
        }

        ui.add_space(10.0);

        let Some(h) = health else {
            render_empty_glass_notice(
                ui,
                IconKind::Layers,
                if state.storage_health_busy {
                    "正在执行纯只读四域分层存储体检（0 字节写盘）…"
                } else {
                    "点击「刷新存储健康」查看热库 / 独立向量库 / 唯一图库 / 季度归档体积分布与无损瘦身空间。"
                },
                tp.accent_secondary,
                elapsed,
            );
            return;
        };

        // 1. 四域体积分布可视化彩条 + 4 列明细卡
        if let Some(dom) = &h.domains {
            paint_four_domain_bar(ui, dom);
            ui.add_space(8.0);

            let total_b = dom.total_library_bytes.max(1) as f64;
            let hot_b = dom.hot_meta.total_bytes.max(dom.hot_meta.bytes);
            let vec_b = dom.vectors.total_bytes.max(dom.vectors.bytes);
            let gr_b = dom.graph.total_bytes.max(dom.graph.bytes);
            let arc_b = dom.archives.total_bytes;

            let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
                0 => {
                // 域 1: 热库 meta.sqlite
                render_storage_domain_tile(
                    ui,
                    "热库 meta.sqlite",
                    &format_bytes_human(hot_b),
                    &format!(
                        "占比 {:.1}% · WAL {} · {}",
                        (hot_b as f64 / total_b) * 100.0,
                        format_bytes_human(dom.hot_meta.wal_bytes),
                        dom.hot_meta.journal_mode.as_deref().unwrap_or("wal")
                    ),
                    &format!(
                        "页 {} ({}B) · 空闲 {}",
                        dom.hot_meta.page_count,
                        dom.hot_meta.page_size,
                        format_bytes_human(dom.hot_meta.freelist_bytes)
                    ),
                    tp.accent_secondary,
                );
                }
                1 => {
                // 域 2: 独立向量库 vectors.sqlite
                render_storage_domain_tile(
                    ui,
                    "独立向量库 vectors.sqlite",
                    if dom.vectors.exists {
                        format_bytes_human(vec_b)
                    } else {
                        "未分离".to_string()
                    }
                    .as_str(),
                    &format!(
                        "占比 {:.1}% · {}",
                        (vec_b as f64 / total_b) * 100.0,
                        if dom.vectors.isolated {
                            "已独立隔离"
                        } else {
                            "内嵌于热库"
                        }
                    ),
                    &format!("WAL {}", format_bytes_human(dom.vectors.wal_bytes)),
                    tp.accent_primary,
                );
                }
                2 => {
                // 域 3: 唯一图库 echo-graph.db
                let legacy_note = h
                    .legacy_graph_health
                    .as_ref()
                    .map(|lg| {
                        if lg.has_legacy_graph_tables {
                            if lg.can_safely_retire {
                                "旧内置图表可安全退役".to_string()
                            } else {
                                format!("旧内置图表滞后 {} 行", lg.lag_rows)
                            }
                        } else {
                            "热库零遗留旧图表".to_string()
                        }
                    })
                    .unwrap_or_else(|| "唯一权威图库".to_string());
                render_storage_domain_tile(
                    ui,
                    "唯一图库 echo-graph.db",
                    if dom.graph.exists {
                        format_bytes_human(gr_b)
                    } else {
                        "未建立".to_string()
                    }
                    .as_str(),
                    &format!(
                        "占比 {:.1}% · {}",
                        (gr_b as f64 / total_b) * 100.0,
                        if dom.graph.external_present {
                            "外置图库在线"
                        } else {
                            "外置图库缺失"
                        }
                    ),
                    &legacy_note,
                    crate::theme::active_palette().semantic_ok,
                );
                }
                _ => {
                // 域 4: 只读季度归档 archive/
                let shard_preview = if dom.archives.shards.is_empty() {
                    "暂无冷归档分片".to_string()
                } else {
                    dom.archives
                        .shards
                        .iter()
                        .take(3)
                        .map(|s| s.quarter.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                };
                render_storage_domain_tile(
                    ui,
                    "只读季度归档 archive/",
                    if dom.archives.exists || dom.archives.shard_count > 0 {
                        format_bytes_human(arc_b)
                    } else {
                        "0 B".to_string()
                    }
                    .as_str(),
                    &format!(
                        "占比 {:.1}% · {} 分片",
                        (arc_b as f64 / total_b) * 100.0,
                        dom.archives.shard_count
                    ),
                    &shard_preview,
                    crate::theme::active_palette().semantic_warn,
                );
                }
            };
            let cols_n = if ui.available_width() < 580.0 { 2usize } else { 4usize };
            let mut tile_i = 0usize;
            while tile_i < 4 {
                ui.columns(cols_n, |cols| {
                    for c in 0..cols_n {
                        if tile_i + c < 4 {
                            draw(&mut cols[c], tile_i + c);
                        }
                    }
                });
                tile_i += cols_n;
            }
        }

        ui.add_space(10.0);

        // 2. 四项深度健康指标（废弃向量占比 / FTS 形态 / sqlite_stat1 状态 / 预计安全瘦身空间）
        let (dep_val, dep_col) = summarize_deprecated_vectors(h);
        let (fts_val, fts_col) = summarize_fts_health(h);
        let (stat1_val, stat1_col) = match &h.analyze_health {
            Some(a) if a.analyzed => (
                format!("已分析 ({} 行)", a.stat1_rows),
                crate::theme::active_palette().semantic_ok,
            ),
            Some(a) if a.has_stat1_table => (
                format!("待刷新 ({} 行)", a.stat1_rows),
                crate::theme::active_palette().semantic_warn,
            ),
            Some(_) => (
                "未建立 stat1 · 建议维护".to_string(),
                crate::theme::active_palette().semantic_warn,
            ),
            None => ("无读数".to_string(), tp.text_muted),
        };
        let (reclaim_val, reclaim_col) = match &h.reclaim_estimate {
            Some(rec) => {
                let net = format_bytes_human(rec.estimated_net_disk_savings_bytes);
                let shrink = format_bytes_human(rec.estimated_hot_meta_shrink_bytes);
                (
                    format!("净省 {net} (热库瘦身 {shrink})"),
                    if rec.estimated_net_disk_savings_bytes > 0 {
                        crate::theme::active_palette().semantic_warn
                    } else {
                        crate::theme::active_palette().semantic_ok
                    },
                )
            }
            None => ("无估算".to_string(), tp.text_muted),
        };

        let draw = |ui: &mut Ui, tile_i: usize| match tile_i {
            0 => {
            render_mini_stat(ui, "废弃向量占比", &dep_val, dep_col);
            }
            1 => {
            render_mini_stat(ui, "FTS 形态", &fts_val, fts_col);
            }
            2 => {
            render_mini_stat(ui, "sqlite_stat1 状态", &stat1_val, stat1_col);
            }
            _ => {
            render_mini_stat(ui, "预计安全瘦身空间", &reclaim_val, reclaim_col);
            }
        };
        let cols_n = if ui.available_width() < 580.0 { 2usize } else { 4usize };
        let mut tile_i = 0usize;
        while tile_i < 4 {
            ui.columns(cols_n, |cols| {
                for c in 0..cols_n {
                    if tile_i + c < 4 {
                        draw(&mut cols[c], tile_i + c);
                    }
                }
            });
            tile_i += cols_n;
        }

        // 3. 存储健康建议列表 (recommendations)
        if !h.recommendations.is_empty() {
            ui.add_space(10.0);
            ui.label(crate::ui_kit::bold_text(
                format!("存储健康优化建议 ({} 项)", h.recommendations.len()),
                11.0,
                tp.text_primary,
            ));
            ui.add_space(5.0);
            for rec in &h.recommendations {
                let sev_col = match rec.severity.to_ascii_lowercase().as_str() {
                    "high" | "critical" | "error" => crate::theme::active_palette().semantic_err,
                    "medium" | "warn" | "warning" => crate::theme::active_palette().semantic_warn,
                    _ => tp.accent_secondary,
                };
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, sev_col, 0.06, 210))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(sev_col, 115)))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            render_chip_badge(ui, &rec.severity, sev_col);
                            if !rec.code.is_empty() {
                                render_chip_badge(ui, &rec.code, tp.text_secondary);
                            }
                            ui.label(
                                RichText::new(&rec.message)
                                    .size(12.0)
                                    .color(tp.text_primary),
                            );
                        });
                    });
                ui.add_space(4.0);
            }
        }
    });
}

fn paint_four_domain_bar(ui: &mut Ui, dom: &StorageDomainsBreakdown) {
    let tp = active_palette();
    let hot = dom.hot_meta.total_bytes.max(dom.hot_meta.bytes);
    let vecs = dom.vectors.total_bytes.max(dom.vectors.bytes);
    let graph = dom.graph.total_bytes.max(dom.graph.bytes);
    let arch = dom.archives.total_bytes;
    let sum = (hot + vecs + graph + arch)
        .max(dom.total_library_bytes)
        .max(1) as f32;

    let segs: [(f32, Color32); 4] = [
        (hot as f32 / sum, tp.accent_secondary),
        (vecs as f32 / sum, tp.accent_primary),
        (
            graph as f32 / sum,
            crate::theme::active_palette().semantic_ok,
        ),
        (
            arch as f32 / sum,
            crate::theme::active_palette().semantic_warn,
        ),
    ];

    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 12.0), Sense::hover());
    let p = ui.painter();
    let cr = CornerRadius::same(6);
    p.rect_filled(rect, cr, tp.bg_void);

    let mut cur_x = rect.left();
    for (frac, col) in segs {
        if frac <= 0.002 {
            continue;
        }
        let seg_w = (rect.width() * frac).max(3.0).min(rect.right() - cur_x);
        if seg_w <= 0.5 {
            break;
        }
        let sr = egui::Rect::from_min_size(
            pos2(cur_x, rect.top() + 1.0),
            vec2(seg_w, rect.height() - 2.0),
        );
        p.rect_filled(sr, CornerRadius::same(4), col);
        cur_x += seg_w;
    }
    p.rect_stroke(
        rect,
        cr,
        Stroke::new(0.9_f32, palette::with_alpha(tp.border_glass, 165)),
        StrokeKind::Inside,
    );
}

fn render_storage_domain_tile(
    ui: &mut Ui,
    title: &str,
    size_str: &str,
    sub1: &str,
    sub2: &str,
    accent: Color32,
) {
    let tp = active_palette();
    Frame::NONE
        .fill(palette::mix_color(tp.bg_input, accent, 0.06, 215))
        .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 115)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dot_r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(dot_r.center(), 3.6, accent);
                ui.label(RichText::new(title).size(12.0).color(tp.text_secondary));
            });
            ui.add_space(3.0);
            ui.label(crate::ui_kit::bold_text(size_str, 16.0, accent));
            ui.label(RichText::new(sub1).size(12.0).color(tp.text_primary));
            ui.label(RichText::new(sub2).size(12.0).color(tp.text_muted));
        });
}

pub(crate) fn summarize_deprecated_vectors(h: &TieredStorageHealthResponse) -> (String, Color32) {
    let tp = active_palette();
    let Some(vh) = &h.vectors_health else {
        return ("无读数".to_string(), tp.text_muted);
    };
    let total_rows = vh.meta_window_rows.saturating_add(vh.meta_word_rows);
    let pct = if total_rows > 0 {
        (vh.deprecated_rows_in_meta as f64 / total_rows as f64) * 100.0
    } else if vh.deprecated_models_count > 0 {
        100.0
    } else {
        0.0
    };
    if vh.deprecated_models_count == 0 && vh.deprecated_rows_in_meta == 0 {
        (
            "0% (无废弃向量)".to_string(),
            crate::theme::active_palette().semantic_ok,
        )
    } else {
        let col = if pct >= 30.0 || vh.deprecated_models_count >= 2 {
            crate::theme::active_palette().semantic_warn
        } else {
            tp.accent_secondary
        };
        (
            format!(
                "{pct:.1}% ({} 模型 · {} 行)",
                vh.deprecated_models_count, vh.deprecated_rows_in_meta
            ),
            col,
        )
    }
}

pub(crate) fn summarize_fts_health(h: &TieredStorageHealthResponse) -> (String, Color32) {
    let tp = active_palette();
    if let Some(fts) = &h.fts_health {
        if let Some(form) = extract_json_field_str(
            Some(fts),
            &["mode", "form", "storageMode", "contentMode", "status"],
        ) {
            let col = if form.to_ascii_lowercase().contains("external")
                || form.to_ascii_lowercase().contains("contentless")
            {
                crate::theme::active_palette().semantic_ok
            } else {
                tp.accent_secondary
            };
            return (truncate_chars(&form, 24), col);
        }
        if let Some(obj) = fts.as_object() {
            if obj.get("externalContent").and_then(|v| v.as_bool()) == Some(true) {
                return (
                    "外置内容 FTS5".to_string(),
                    crate::theme::active_palette().semantic_ok,
                );
            }
            if obj.get("externalContent").and_then(|v| v.as_bool()) == Some(false) {
                return (
                    "常规双写 FTS5".to_string(),
                    crate::theme::active_palette().semantic_warn,
                );
            }
        }
        return (format_value_brief(fts, 24), tp.accent_secondary);
    }
    if let Some(rec) = &h.reclaim_estimate {
        if rec.fts_external_content_savings_bytes > 0 {
            return (
                format!(
                    "可外置瘦身 {}",
                    format_bytes_human(rec.fts_external_content_savings_bytes)
                ),
                crate::theme::active_palette().semantic_warn,
            );
        }
    }
    (
        "FTS5 标准形态".to_string(),
        crate::theme::active_palette().semantic_ok,
    )
}

fn classify_doctor_check(ok: Option<bool>, status: Option<&str>, level: Option<&str>) -> u8 {
    let tag = status.or(level).unwrap_or("").to_ascii_lowercase();
    if tag.contains("err") || tag.contains("fail") || tag.contains("bad") || tag.contains("crit") {
        return 2;
    }
    if tag.contains("warn")
        || tag.contains("degrad")
        || tag.contains("stale")
        || tag.contains("skip")
    {
        return 1;
    }
    match ok {
        Some(true) => 0,
        Some(false) => 2,
        None => {
            if tag == "ok" || tag == "pass" || tag == "healthy" {
                0
            } else {
                1
            }
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════
// 子页 7：日记档案沉浸阅读器
// ════════════════════════════════════════════════════════════════════════════

pub(super) fn render_echo_diary_subtab(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut PanelsState,
    elapsed: f32,
) {
    let tp = active_palette();
    let entries_total = state
        .diary_list
        .as_ref()
        .map(|l| l.entries.len())
        .unwrap_or(0);
    let dir_state_ok = state
        .diary_list
        .as_ref()
        .map(|l| l.state.ok)
        .unwrap_or(true);

    themed_glass_card(ui, Some(crate::theme::active_palette().seal_red), |ui| {
        ui.horizontal_wrapped(|ui| {
            render_section_title(
                ui,
                IconKind::Layers,
                "日记档案沉浸阅读器 (/api/diary/*)",
                crate::theme::active_palette().seal_red,
                elapsed,
            );
            render_chip_badge(
                ui,
                &format!("{entries_total} 篇归档"),
                crate::theme::active_palette().seal_red,
            );
            if let Some(list) = &state.diary_list {
                let code_col = if list.state.ok {
                    crate::theme::active_palette().semantic_ok
                } else {
                    crate::theme::active_palette().semantic_warn
                };
                render_chip_badge(
                    ui,
                    if list.state.code.is_empty() {
                        "OK"
                    } else {
                        &list.state.code
                    },
                    code_col,
                );
            }
            ui.scope(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.diary_loading {
                        "加载中…"
                    } else {
                        "刷新日记"
                    },
                    crate::theme::active_palette().seal_red,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.diary_loading = true;
                    state.diary_error = None;
                    api.fetch_diary_list();
                }
            });
        });

        if let Some(err) = state.diary_error.as_deref() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("日记读取异常: {err}"))
                    .size(12.0)
                    .color(crate::theme::active_palette().semantic_err),
            );
        }
    });

    ui.add_space(10.0);

    if let Some(list) = &state.diary_list {
        if !dir_state_ok {
            themed_glass_card(
                ui,
                Some(crate::theme::active_palette().semantic_warn),
                |ui| {
                    ui.horizontal(|ui| {
                        render_inline_icon(
                            ui,
                            IconKind::Warn,
                            15.0,
                            crate::theme::active_palette().semantic_warn,
                            elapsed,
                        );
                        ui.label(crate::ui_kit::bold_text(
                            format!("日记目录暂不可读 ({})", list.state.code),
                            12.5,
                            crate::theme::active_palette().semantic_warn,
                        ));
                    });
                    if let Some(hint) = list.state.hint.as_deref() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(hint).size(12.5).color(tp.text_secondary));
                    }
                },
            );
            return;
        }
    }

    let total_w = ui.available_width();
    let left_w = (total_w * 0.32).clamp(230.0, 340.0);
    let right_w = (total_w - left_w - 14.0).max(280.0);
    let body_h = ui.available_height().max(320.0);
    let mut doc_to_load: Option<String> = None;

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(left_w, body_h), Layout::top_down(Align::LEFT), |ui| {
            themed_glass_card(ui, Some(crate::theme::active_palette().seal_red), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.diary_filter)
                        .hint_text("按日期或标题过滤日记…")
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 6)),
                );
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("diary_timeline_scroll")
                    .max_height((body_h - 74.0).max(160.0))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        let Some(list) = &state.diary_list else {
                            ui.label(
                                RichText::new("点击「刷新日记」加载日记时间轴。")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                            return;
                        };
                        if list.entries.is_empty() {
                            ui.label(
                                RichText::new("日记目录已连通，当前暂无 .md 日记归档。")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                            return;
                        }
                        let needle = state.diary_filter.trim().to_lowercase();
                        let mut matched = 0usize;
                        for entry in &list.entries {
                            if !needle.is_empty()
                                && !entry.title.to_lowercase().contains(&needle)
                                && !entry.name.to_lowercase().contains(&needle)
                            {
                                continue;
                            }
                            matched += 1;
                            let is_sel =
                                state.diary_selected_name.as_deref() == Some(entry.name.as_str());
                            let card_col = if is_sel {
                                crate::theme::active_palette().seal_red
                            } else {
                                tp.border_glass
                            };
                            let resp = Frame::NONE
                                .fill(if is_sel {
                                    palette::mix_color(
                                        tp.bg_elevated,
                                        crate::theme::active_palette().seal_red,
                                        0.16,
                                        232,
                                    )
                                } else {
                                    palette::with_alpha(tp.bg_input, 195)
                                })
                                .stroke(Stroke::new(
                                    if is_sel { 1.2_f32 } else { 1.0_f32 },
                                    if is_sel {
                                        palette::with_alpha(
                                            crate::theme::active_palette().seal_red,
                                            185,
                                        )
                                    } else {
                                        card_col
                                    },
                                ))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        if is_sel {
                                            let (bar, _) = ui.allocate_exact_size(
                                                vec2(3.0, 26.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                bar,
                                                CornerRadius::same(2),
                                                crate::theme::active_palette().seal_red,
                                            );
                                        }
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            let title = if entry.title.trim().is_empty() {
                                                entry.name.as_str()
                                            } else {
                                                entry.title.as_str()
                                            };
                                            ui.label(crate::ui_kit::bold_text(
                                                truncate_chars(title, 26),
                                                crate::theme::type_scale::CAPTION,
                                                if is_sel {
                                                    tp.accent_primary
                                                } else {
                                                    tp.text_primary
                                                },
                                            ));
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {}",
                                                    entry.name,
                                                    format_bytes_human(entry.size)
                                                ))
                                                .size(12.0)
                                                .color(tp.text_muted),
                                            );
                                        });
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                doc_to_load = Some(entry.name.clone());
                            }
                            ui.add_space(5.0);
                        }
                        if matched == 0 {
                            ui.label(
                                RichText::new("没有匹配过滤关键词的日记条目。")
                                    .size(12.0)
                                    .color(tp.text_muted),
                            );
                        }
                    });
            });
        });

        ui.add_space(14.0);

        ui.allocate_ui_with_layout(vec2(right_w, body_h), Layout::top_down(Align::LEFT), |ui| {
            themed_glass_card(ui, Some(tp.accent_secondary), |ui| {
                if state.diary_loading && state.diary_doc.is_none() {
                    status_beacon(
                        ui,
                        "正在读取日记正文…",
                        crate::theme::active_palette().seal_red,
                        true,
                        elapsed,
                    );
                    return;
                }
                let Some(doc) = &state.diary_doc else {
                    render_empty_glass_notice(
                        ui,
                        IconKind::Layers,
                        "在左侧时间轴选择一篇日记，即可在此沉浸阅读排版后的 Markdown 正文。",
                        crate::theme::active_palette().seal_red,
                        elapsed,
                    );
                    return;
                };
                if !doc.ok {
                    ui.label(
                        RichText::new(format!(
                            "读取失败 ({}): {}",
                            doc.code.as_deref().unwrap_or("ERR"),
                            doc.hint.as_deref().unwrap_or("请确认该日记文件可读")
                        ))
                        .size(12.5)
                        .color(crate::theme::active_palette().semantic_warn),
                    );
                    return;
                }

                let text = doc.text.as_deref().unwrap_or("");
                let char_count = text.chars().filter(|c| !c.is_whitespace()).count();
                let title = doc
                    .title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or(doc.name.as_deref())
                    .unwrap_or("未命名日记");

                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::ui_kit::bold_text(title, 16.0, tp.text_primary));
                    ui.scope(|ui| {
                        render_chip_badge(
                            ui,
                            &format!("{char_count} 字"),
                            crate::theme::active_palette().semantic_ok,
                        );
                        if let Some(sz) = doc.size {
                            render_chip_badge(ui, &format_bytes_human(sz), tp.accent_secondary);
                        }
                        if let Some(name) = doc.name.as_deref() {
                            render_chip_badge(ui, name, crate::theme::active_palette().seal_red);
                        }
                    });
                });
                ui.add_space(6.0);
                let (sep_r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().line_segment(
                    [sep_r.left_center(), sep_r.right_center()],
                    Stroke::new(
                        1.0_f32,
                        palette::with_alpha(crate::theme::active_palette().seal_red, 85),
                    ),
                );
                ui.add_space(10.0);

                ScrollArea::vertical()
                    .id_salt("diary_reader_body_scroll")
                    .max_height((body_h - 92.0).max(160.0))
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        let col_w = avail_w.min(720.0);
                        let side_pad = ((avail_w - col_w) * 0.5).max(8.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(side_pad);
                            ui.allocate_ui_with_layout(
                                vec2((col_w - 8.0).max(220.0), 0.0),
                                Layout::top_down(Align::LEFT),
                                |ui| {
                                    ui.add_space(4.0);
                                    render_markdown_reader_body(ui, text);
                                    ui.add_space(16.0);
                                },
                            );
                        });
                    });
            });
        });
    });

    if let Some(name) = doc_to_load {
        state.diary_selected_name = Some(name.clone());
        state.diary_loading = true;
        state.diary_error = None;
        api.fetch_diary_doc(name);
    }
}

fn render_markdown_reader_body(ui: &mut Ui, src: &str) {
    let tp = active_palette();
    let warm_body = tp.text_primary;
    let warm_quote = tp.text_secondary;
    let warm_heading = tp.text_primary;

    let mut in_code = false;
    let mut code_lines: Vec<&str> = Vec::new();

    for raw_line in src.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                let code_txt = code_lines.join("\n");
                Frame::NONE
                    .fill(palette::mix_color(
                        tp.bg_input,
                        tp.accent_secondary,
                        0.04,
                        224,
                    ))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.accent_secondary, 78),
                    ))
                    .corner_radius(CornerRadius::same(tp.chip_radius()))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            RichText::new(code_txt)
                                .monospace()
                                .size(crate::theme::scaled_px(12.5))
                                .color(tp.accent_secondary),
                        );
                    });
                ui.add_space(10.0);
                code_lines.clear();
                in_code = false;
            } else {
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_lines.push(raw_line);
            continue;
        }
        if trimmed.is_empty() {
            ui.add_space(8.0);
            continue;
        }
        if let Some(h1) = trimmed.strip_prefix("# ") {
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3.5, 22.0), Sense::hover());
                ui.painter().rect_filled(
                    bar,
                    CornerRadius::same(2),
                    crate::theme::active_palette().seal_red,
                );
                ui.add_space(4.0);
                ui.label(crate::ui_kit::bold_text(h1, 16.0, warm_heading));
            });
            ui.add_space(4.0);
            let (sep, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().line_segment(
                [sep.left_center(), sep.right_center()],
                Stroke::new(
                    0.9_f32,
                    palette::with_alpha(crate::theme::active_palette().seal_red, 64),
                ),
            );
            ui.add_space(8.0);
        } else if let Some(h2) = trimmed.strip_prefix("## ") {
            ui.add_space(11.0);
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
                ui.painter()
                    .rect_filled(bar, CornerRadius::same(2), tp.accent_secondary);
                ui.add_space(3.0);
                ui.label(crate::ui_kit::bold_text(h2, 16.0, tp.accent_secondary));
            });
            ui.add_space(6.0);
        } else if let Some(h3) = trimmed.strip_prefix("### ") {
            ui.add_space(8.0);
            ui.label(crate::ui_kit::bold_text(
                h3,
                14.0,
                crate::theme::active_palette().accent_highlight,
            ));
            ui.add_space(4.0);
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin {
                    left: 16,
                    right: 14,
                    top: 9,
                    bottom: 9,
                })
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(q).size(12.5).italics().color(warm_quote));
                });
            let qr = inner.response.rect;
            let bar_r = egui::Rect::from_min_max(
                pos2(qr.left() + 3.0, qr.top() + 5.0),
                pos2(qr.left() + 6.0, qr.bottom() - 5.0),
            );
            ui.painter().set(
                bg_slot,
                Shape::Vec(vec![
                    Shape::rect_filled(
                        qr,
                        CornerRadius::same(9),
                        palette::mix_color(
                            tp.bg_input,
                            crate::theme::active_palette().seal_red,
                            0.08,
                            198,
                        ),
                    ),
                    Shape::rect_stroke(
                        qr,
                        CornerRadius::same(9),
                        Stroke::new(
                            0.9_f32,
                            palette::with_alpha(crate::theme::active_palette().seal_red, 82),
                        ),
                        StrokeKind::Inside,
                    ),
                    Shape::rect_filled(
                        bar_r,
                        CornerRadius::same(2),
                        crate::theme::active_palette().seal_red,
                    ),
                ]),
            );
            ui.add_space(7.0);
        } else if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            ui.horizontal_top(|ui| {
                ui.add_space(8.0);
                let (dot_r, _) = ui.allocate_exact_size(vec2(12.0, 18.0), Sense::hover());
                let dc = pos2(dot_r.center().x, dot_r.top() + 9.5);
                ui.painter().circle_filled(
                    dc,
                    4.2,
                    palette::with_alpha(crate::theme::active_palette().seal_red, 42),
                );
                ui.painter()
                    .circle_filled(dc, 2.2, crate::theme::active_palette().seal_red);
                ui.label(RichText::new(item).size(14.0).color(warm_body));
            });
            ui.add_space(5.0);
        } else if trimmed == "---" || trimmed == "***" {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().line_segment(
                [r.left_center(), r.right_center()],
                Stroke::new(
                    1.0_f32,
                    palette::with_alpha(crate::theme::active_palette().seal_red, 54),
                ),
            );
            ui.add_space(10.0);
        } else {
            let mut job = LayoutJob::default();
            job.append(
                trimmed,
                0.0,
                TextFormat {
                    font_id: FontId::proportional(14.0),
                    color: warm_body,
                    line_height: Some(22.5),
                    ..Default::default()
                },
            );
            ui.label(job);
            ui.add_space(7.0);
        }
    }
    if in_code && !code_lines.is_empty() {
        let code_txt = code_lines.join("\n");
        Frame::NONE
            .fill(palette::mix_color(
                tp.bg_input,
                tp.accent_secondary,
                0.04,
                224,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.accent_secondary, 78),
            ))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(code_txt)
                        .monospace()
                        .size(12.5)
                        .color(tp.accent_secondary),
                );
            });
    }
}
