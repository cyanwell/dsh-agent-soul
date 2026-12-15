//! Powertools 原生端单元测试：约定 JSON 宽容解析、数字格式化、热力图档位与骨架、阈值着色、
//! 状态球阻尼收敛与停帧、Tab 指示器插值、轮询退避、价格编辑、Onyx 取色、无头渲染与零豆腐块。
//! 全部离线：网络相关只连本机临时 mock 端口，不连真实内核或外部服务。

use super::client::{
    classify_response, EventsQuery, FetchError, Fetchable, PollScheduler, PtClient, PtEvent,
    PtRequest,
};
use super::dashboard::{
    bucket_tone, cubic_bezier, donut_segments, ease_tab, events_column_widths, parse_price,
    split_tags, BucketTone, DashTab, PriceDraft, PriceDraftRow, RangeKey, TabIndicator,
};
use super::format::*;
use super::models::*;
use super::orb::{damping_factor, particle_target, OrbMode, OrbState, ORB_N, SETTLE_EPS};
use super::sidebar::{
    build_progress_view, group_quotas, quota_ratio, quota_text, quota_tooltip, quota_window,
    sidebar_width, BadgeTone, LocalTurn, TrailStatus,
};
use super::widgets::tabular_runs;
use super::*;
use crate::chat_panel::ChatPanelState;
use crate::onyx::{alpha, color_mix, css_rgba, css_unmultiply, mix, ONYX_DARK, ONYX_LIGHT};
use crate::theme::{set_active_theme, ThemeId};
use crate::ui_kit::check_text_no_tofu_symbols;
use egui::{pos2, vec2, Color32, Pos2, Rect};
use http::StatusCode;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

// ═════════════════════════════════════════════════════════════════════════════
// 样例数据（取自接口约定里的示例并补全）
// ═════════════════════════════════════════════════════════════════════════════

const OVERVIEW_JSON: &str = r#"{
  "range": "7d", "generatedAt": 1796256000000,
  "kpis": [
    { "key": "requests", "label": "请求", "value": 150, "display": "150", "deltaPct": 12.5, "series": [0,3,5,2,9] },
    { "key": "tokens", "label": "Token", "value": 35130000, "display": "35.13M", "deltaPct": -3.1, "series": [] },
    { "key": "cost", "label": "花费", "value": 16.08, "display": "$16.08", "deltaPct": null, "series": [1,2,3], "unpriced": 3 }
  ],
  "cacheHitRatio": 0.87,
  "heatmap": { "cells": [
      { "date": "2026-12-01", "requests": 3, "tokens": 30000, "level": 1 },
      { "date": "2026-12-02", "requests": 0, "tokens": 0, "level": 0 },
      { "date": "2026-12-03", "requests": 12, "tokens": 120000, "level": 4, "costUsd": 1.25 } ], "max": 120000 },
  "health": [ { "model": "deepseek-chat", "provider": "deepseek", "okRatio": 0.98,
               "buckets": [ { "start": 1796200000000, "ok": 3, "error": 0, "state": "ok" },
                            { "start": 1796210000000, "ok": 2, "error": 1, "state": "mixed" },
                            { "start": 1796220000000, "ok": 0, "error": 0, "state": "empty" } ] } ],
  "distribution": [ { "model": "deepseek-chat", "requests": 80, "tokens": 30000000, "costUsd": 12.5, "share": 0.53 },
                    { "model": "glm-4", "requests": 70, "tokens": 5130000, "costUsd": null, "share": 0.47 } ]
}"#;

const EVENTS_JSON: &str = r#"{ "items": [
   { "id": "r1", "ts": 1796271751000, "sessionId": "s1", "source": "harness", "provider": "deepseek", "model": "deepseek-chat", "thinking": "high",
     "status": "ok", "httpStatus": 200, "error": null, "inputTokens": 4110, "outputTokens": 1310, "cacheReadTokens": 115470, "cacheWriteTokens": 0,
     "cacheHitRatio": 0.966, "cacheDrop": false, "latencyMs": 820, "durationMs": 5400, "tokensPerSec": 191.4, "costUsd": 0.08 },
   { "id": "r2", "ts": 1796271700000, "sessionId": "s1", "source": "harness", "provider": "deepseek", "model": "deepseek-chat", "thinking": null,
     "status": "error", "httpStatus": 429, "error": "rate limited", "inputTokens": 82400, "outputTokens": 0, "cacheReadTokens": 2100, "cacheWriteTokens": 300,
     "cacheHitRatio": 0.025, "cacheDrop": true, "latencyMs": null, "durationMs": 4100, "tokensPerSec": null, "costUsd": 1.5 },
   { "id": "r3", "ts": 1796271600000, "sessionId": "s2", "source": "chat", "provider": "zhipu", "model": "glm-4", "thinking": "off",
     "status": "aborted", "inputTokens": 100, "outputTokens": 10, "cacheReadTokens": 0, "cacheWriteTokens": 0,
     "cacheHitRatio": 0.0, "cacheDrop": false, "latencyMs": 300, "durationMs": 900, "tokensPerSec": 142.0, "costUsd": null } ],
  "nextBefore": "r3", "models": ["deepseek-chat", "glm-4"], "sources": ["harness", "chat"] }"#;

const PRICING_JSON: &str = r#"{ "currency": "USD", "mode": "standard",
  "models": [ { "group": "DeepSeek", "model": "deepseek-chat", "thinkingTags": ["Low","High"],
                "standard": { "input": 0.27, "cacheRead": 0.07, "cacheWrite": null, "output": 1.10 },
                "discount": null, "note": "", "officialUrl": "https://example.invalid/pricing" },
              { "group": "Orchestrator", "model": "planner", "thinkingTags": [], "standard": null, "discount": null,
                "note": "按实际规划 / 执行模型计价" } ],
  "notes": ["价格来自仓库默认值"], "updatedAt": 1796256000000 }"#;

const LIVE_JSON: &str = r#"{ "sessionId": "s1",
  "orb": { "mode": "working", "since": 1796271000000 },
  "task": { "title": "整理今天的待办", "status": "running", "startedAt": 1796270000000, "elapsedMs": 5000, "steps": 3 },
  "timeline": [
    { "id": "t1", "kind": "think", "name": "", "status": "ok", "startedAt": 1796270000000, "durationMs": 1200, "detail": "" },
    { "id": "t2", "kind": "tool", "name": "soul_echo_search", "status": "ok", "startedAt": 1796270001200, "durationMs": 3500, "detail": "今日待办" },
    { "id": "t3", "kind": "tool", "name": "read_file", "status": "running", "startedAt": 1796270004700, "durationMs": null, "detail": "notes.md" } ],
  "subagents": [ { "id": "a1", "title": "检索子代理", "status": "running", "elapsedMs": 65000 },
                 { "id": "a2", "title": "汇总子代理", "status": "done", "elapsedMs": 2000 } ],
  "background": [ { "id": "b1", "title": "index-sync", "status": "running", "progress": 0.42 },
                  { "id": "b2", "title": "quota-poller", "status": "idle", "progress": null } ],
  "quotas": [ { "key": "context", "label": "上下文", "window": "", "used": 42000, "limit": 100000, "pct": 0.42, "level": "ok" },
              { "key": "cache", "label": "前缀缓存", "window": "", "pct": 0.96, "level": "ok" },
              { "key": "cost5h", "label": "花费", "window": "5h", "used": 1.2, "limit": 10, "pct": 0.12, "level": "warn" },
              { "key": "costWeek", "label": "花费", "window": "周", "used": 9.5, "limit": 10, "pct": 0.95, "level": "" } ] }"#;

fn sample_overview() -> OverviewResponse {
    serde_json::from_str(OVERVIEW_JSON).expect("overview")
}
fn sample_events() -> EventsResponse {
    serde_json::from_str(EVENTS_JSON).expect("events")
}
fn sample_pricing() -> PricingTable {
    serde_json::from_str(PRICING_JSON).expect("pricing")
}
fn sample_live() -> LiveResponse {
    serde_json::from_str(LIVE_JSON).expect("live")
}

fn approx(a: f64, b: f64, eps: f64) -> bool {
    (a - b).abs() <= eps
}

fn rgb_close(c: Color32, hex: u32, tol: i32) -> bool {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let (er, eg, eb) = (
        (hex >> 16) as i32 & 255,
        (hex >> 8) as i32 & 255,
        hex as i32 & 255,
    );
    (r as i32 - er).abs() <= tol && (g as i32 - eg).abs() <= tol && (b as i32 - eb).abs() <= tol
}

// ═════════════════════════════════════════════════════════════════════════════
// 1. 约定 JSON：缺字段默认、未知字段忽略、类型不符宽容
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_01_contract_json_full_examples_parse() {
    let ov = sample_overview();
    assert_eq!(ov.range, "7d");
    assert_eq!(ov.kpis.len(), 3);
    let req = ov.kpi("requests").unwrap();
    assert_eq!(req.value, Some(150.0));
    assert_eq!(req.delta_pct, Some(12.5));
    assert_eq!(req.series, vec![0.0, 3.0, 5.0, 2.0, 9.0]);
    let cost = ov.kpi("COST").unwrap();
    assert_eq!(cost.unpriced, Some(3));
    assert_eq!(cost.delta_pct, None);
    assert_eq!(ov.cache_hit_ratio, Some(0.87));
    assert_eq!(ov.heatmap.cells.len(), 3);
    assert_eq!(ov.heatmap.cells[2].cost_usd, Some(1.25));
    assert_eq!(ov.health[0].totals(), (5, 1));
    assert_eq!(ov.distribution[1].cost_usd, None);

    let ev = sample_events();
    assert_eq!(ev.items.len(), 3);
    assert!(ev.items[1].cache_drop);
    assert_eq!(ev.items[1].http_status, Some(429));
    assert_eq!(ev.items[1].latency_ms, None);
    assert_eq!(ev.items[0].tokens_per_sec, Some(191.4));
    assert_eq!(ev.next_before.as_deref(), Some("r3"));
    assert_eq!(ev.sources, vec!["harness", "chat"]);

    let pr = sample_pricing();
    assert_eq!(pr.models.len(), 2);
    assert_eq!(pr.models[0].standard.as_ref().unwrap().cache_write, None);
    assert_eq!(pr.models[0].thinking_tags, vec!["Low", "High"]);
    assert!(pr.models[1].is_unpriced());
    assert!(!pr.is_discount());

    let live = sample_live();
    assert_eq!(live.orb.mode, "working");
    assert!(live.turn_active());
    assert_eq!(live.timeline.len(), 3);
    assert_eq!(live.quotas.len(), 4);
    assert_eq!(live.background[0].progress, Some(0.42));
}

#[test]
fn test_02_contract_json_missing_fields_default_and_unknown_ignored() {
    // 空对象：全部取默认值
    let ov: OverviewResponse = serde_json::from_str("{}").unwrap();
    assert!(ov.kpis.is_empty() && ov.heatmap.cells.is_empty() && ov.cache_hit_ratio.is_none());
    let ev: EventsResponse = serde_json::from_str("{}").unwrap();
    assert!(ev.items.is_empty() && ev.next_before.is_none());
    let pr: PricingTable = serde_json::from_str("{}").unwrap();
    assert!(pr.models.is_empty() && pr.mode.is_empty());
    let live: LiveResponse = serde_json::from_str("{}").unwrap();
    assert!(live.task.is_none() && live.orb.mode.is_empty() && !live.turn_active());

    // 未知字段在各层都被忽略
    let ov: OverviewResponse = serde_json::from_str(
        r#"{"range":"24h","futureTop":{"a":1},"kpis":[{"key":"requests","value":2,"newField":[1,2]}],
            "heatmap":{"cells":[{"date":"2026-12-03","requests":1,"extra":true}],"weird":"x"}}"#,
    )
    .unwrap();
    assert_eq!(ov.range, "24h");
    assert_eq!(ov.kpis[0].value, Some(2.0));
    assert_eq!(ov.heatmap.cells[0].requests, 1);

    // 类型不符：数字字符串、null、混合数组、坏元素
    let ev: EventsResponse = serde_json::from_str(
        r#"{"items":[{"id":7,"ts":"1796271751000","inputTokens":"4110","outputTokens":null,
                     "cacheHitRatio":"0.5","cacheDrop":1,"costUsd":"abc","status":"ok"}, 42, "bad", null],
            "nextBefore":12345,"models":["a",null,3],"sources":"harness"}"#,
    )
    .unwrap();
    assert_eq!(ev.items.len(), 1, "坏元素应被丢弃而不是让整份响应失败");
    let it = &ev.items[0];
    assert_eq!(it.id, "7");
    assert_eq!(it.ts, Some(1796271751000.0));
    assert_eq!(it.input_tokens, Some(4110));
    assert_eq!(it.output_tokens, None, "null 保留为「没回报」，不折成 0");
    assert_eq!(it.cache_read_tokens, None, "缺字段同样是没回报");
    assert_eq!(it.cache_hit_ratio, Some(0.5));
    assert!(it.cache_drop);
    assert_eq!(it.cost_usd, None);
    assert_eq!(ev.next_before.as_deref(), Some("12345"));
    assert_eq!(ev.models, vec!["a", "3"]);
    assert!(ev.sources.is_empty());

    let kpi: KpiItem = serde_json::from_str(
        r#"{"key":"tokens","value":null,"series":[1,null,"3","x"],"unpriced":-2}"#,
    )
    .unwrap();
    assert_eq!(kpi.value, None);
    assert_eq!(
        kpi.series,
        vec![1.0, 0.0, 3.0, 0.0],
        "非数字按 0 保持桶位置"
    );
    assert_eq!(kpi.unpriced, None);

    // heatmap 不是对象 / task 形状不符时回退默认
    let ov: OverviewResponse =
        serde_json::from_str(r#"{"heatmap":[1,2,3],"health":{"x":1}}"#).unwrap();
    assert!(ov.heatmap.cells.is_empty() && ov.health.is_empty());
    let live: LiveResponse =
        serde_json::from_str(r#"{"task":"oops","orb":null,"quotas":[{"pct":"0.3"}]}"#).unwrap();
    assert!(live.task.is_none());
    assert_eq!(live.orb.mode, "");
    assert_eq!(live.quotas[0].pct, Some(0.3));
}

#[test]
fn test_03_pricing_roundtrip_keeps_unknown_fields() {
    let pr = sample_pricing();
    assert!(pr.extra.contains_key("updatedAt"));
    assert!(pr.models[0].extra.contains_key("officialUrl"));
    let v = serde_json::to_value(&pr).unwrap();
    assert_eq!(v["updatedAt"], serde_json::json!(1796256000000u64));
    assert_eq!(
        v["models"][0]["officialUrl"],
        "https://example.invalid/pricing"
    );
    assert_eq!(
        v["models"][0]["standard"]["cacheWrite"],
        serde_json::Value::Null
    );
    assert_eq!(v["models"][0]["thinkingTags"][1], "High");
    let back: PricingTable = serde_json::from_value(v).unwrap();
    assert_eq!(back, pr);
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. 数字格式化
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_04_number_formatting() {
    assert_eq!(tok_per_sec(191.4), "191.4 tok/s");
    assert_eq!(tok_per_sec(142.0), "142 tok/s");
    assert_eq!(pct1(0.966), "96.6%");
    assert_eq!(pct1(0.0), "0.0%");
    assert_eq!(pct1(96.6), "96.6%", "百分数形态也能正确显示");
    assert_eq!(pct0(0.87), "87%");
    assert_eq!(usd(0.08), "$0.08");
    assert_eq!(usd(16.08), "$16.08");
    assert_eq!(usd(1234.5), "$1,234.50");
    assert_eq!(usd(1234567.891), "$1,234,567.89");
    assert_eq!(usd(0.0), "$0.00");
    assert_eq!(usd(0.001), "<$0.01");
    assert_eq!(usd_opt(None), "-");
    assert_eq!(compact_count(35_130_000.0), "35.13M");
    assert_eq!(compact_count(4110.0), "4.11K");
    assert_eq!(compact_count(115_470.0), "115.47K");
    assert_eq!(compact_count(2400.0), "2.4K");
    assert_eq!(compact_count(363.0), "363");
    assert_eq!(compact_count(0.0), "0");
    assert_eq!(compact_count(999.6), "1K");
    assert_eq!(compact_count(999_995.0), "1M", "四舍五入进位时升级单位");
    assert_eq!(compact_count(1_200_000_000.0), "1.2B");
    assert_eq!(compact_count(f64::NAN), "--");
    assert_eq!(unit_price(Some(4.0)), "$4");
    assert_eq!(unit_price(Some(0.075)), "$0.075");
    assert_eq!(unit_price(Some(1.10)), "$1.1");
    assert_eq!(unit_price(None), "-");
    assert_eq!(secs(6800.0), "6.8s");
    assert_eq!(secs(10200.0), "10.2s");
    assert_eq!(secs(65_000.0), "1m05s");
    assert_eq!(secs(3_720_000.0), "1h02m");
    assert_eq!(clock(315_000.0), "5:15");
    assert_eq!(clock(3_723_000.0), "1:02:03");
    assert_eq!(clock(-1.0), "0:00");
    assert_eq!(delta_pct(12.5), "+12.5%");
    assert_eq!(delta_pct(-3.1), "-3.1%");
    assert!(approx(normalize_ratio(0.5), 0.5, 1e-12));
    assert!(approx(normalize_ratio(87.0), 0.87, 1e-12));
    assert_eq!(trim_decimals(2.0, 2), "2");
}

#[test]
fn test_05_tabular_runs_and_local_time() {
    assert_eq!(
        tabular_runs("工具调用 4"),
        vec![("工具调用 ", false), ("4", true)]
    );
    assert_eq!(
        tabular_runs("191.4 tok/s"),
        vec![("191.4", true), (" tok/s", false)]
    );
    assert_eq!(tabular_runs("$0.08"), vec![("$0.08", true)]);
    assert_eq!(
        tabular_runs("用时 5:15"),
        vec![("用时 ", false), ("5:15", true)]
    );
    assert_eq!(tabular_runs("Gemini"), vec![("Gemini", false)]);
    assert!(tabular_runs("").is_empty());

    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(20_790), (2026, 12, 3));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    assert_eq!(civil_from_days(-1), (1969, 12, 31));
    let base = 1_796_256_000_000.0; // 2026-12-03 00:00:00 UTC
    let ms = base + (4.0 * 3600.0 + 22.0 * 60.0 + 31.0) * 1000.0;
    assert_eq!(fmt_datetime(ms, 0), "2026-12-03 04:22:31");
    assert_eq!(fmt_datetime(ms, 480), "2026-12-03 12:22:31");
    assert_eq!(fmt_datetime(base, -60), "2026-12-02 23:00:00");
    assert_eq!(fmt_ymd_hm(base, 480), "2026/12/03 08:00");
    assert_eq!(date_to_md("2026-12-03"), "12/03");
    assert_eq!(date_to_md("2026/1/5"), "01/05");
    let off = local_offset_minutes();
    assert!((-720..=840).contains(&off), "时区偏移应在合法范围：{off}");
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. 热力图档位与骨架
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_06_heatmap_levels_and_skeleton() {
    assert_eq!(heat_level(0.0, 10.0), 0);
    assert_eq!(heat_level(-1.0, 10.0), 0);
    assert_eq!(heat_level(5.0, 0.0), 0);
    assert_eq!(heat_level(f64::NAN, 10.0), 0);
    assert_eq!(heat_level(0.1, 10.0), 1);
    assert_eq!(heat_level(2.5, 10.0), 1);
    assert_eq!(heat_level(2.6, 10.0), 2);
    assert_eq!(heat_level(5.0, 10.0), 2);
    assert_eq!(heat_level(7.5, 10.0), 3);
    assert_eq!(heat_level(7.6, 10.0), 4);
    assert_eq!(heat_level(10.0, 10.0), 4);
    assert_eq!(heat_level(30.0, 10.0), 4);
    assert_eq!(heat_opacity(0), None);
    let ops: Vec<f32> = (1..=4).map(|l| heat_opacity(l).unwrap()).collect();
    for (o, e) in ops.iter().zip([0.4_f32, 0.6, 0.8, 1.0]) {
        assert!((o - e).abs() < 1e-6);
    }
    // 任意取值只会落在 4 个离散不透明度上
    let mut distinct: Vec<u32> = (1..=200)
        .map(|v| heat_opacity(heat_level(v as f64, 200.0)).unwrap())
        .map(|o| (o * 100.0).round() as u32)
        .collect();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct, vec![40, 60, 80, 100]);

    assert_eq!(HEAT_CELLS, 371);
    assert_eq!((HEAT_ROWS, HEAT_COLS), (7, 53));
    assert_eq!(*HEAT_AXIS_TICKS.last().unwrap(), HEAT_CELLS - 1);
    let mk = |n: usize| -> Vec<HeatCell> {
        (0..n)
            .map(|i| HeatCell {
                date: format!("d{i}"),
                requests: i as u64,
                ..Default::default()
            })
            .collect()
    };
    assert!(heat_skeleton(&[]).iter().all(Option::is_none));
    assert_eq!(heat_skeleton(&[]).len(), 371);
    let ten = mk(10);
    let sk = heat_skeleton(&ten);
    assert_eq!(sk.len(), 371);
    assert!(sk[..361].iter().all(Option::is_none));
    assert_eq!(sk[370].unwrap().date, "d9", "最后一格永远是最新一天");
    let many = mk(400);
    let sk = heat_skeleton(&many);
    assert_eq!(sk.len(), 371);
    assert_eq!(sk[0].unwrap().date, "d29");
    assert_eq!(sk[370].unwrap().date, "d399");
    assert_eq!(heat_cell_grid_pos(0), (0, 0));
    assert_eq!(heat_cell_grid_pos(6), (0, 6));
    assert_eq!(heat_cell_grid_pos(7), (1, 0));
    assert_eq!(heat_cell_grid_pos(370), (52, 6));
}

// ═════════════════════════════════════════════════════════════════════════════
// 4. 阈值着色
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_07_threshold_tones() {
    assert_eq!(cache_tone(Some(0.966), false), CacheTone::High);
    assert_eq!(cache_tone(Some(0.75), false), CacheTone::High);
    assert_eq!(cache_tone(Some(0.749), false), CacheTone::Neutral);
    assert_eq!(cache_tone(Some(0.40), false), CacheTone::Neutral);
    assert_eq!(cache_tone(Some(0.399), false), CacheTone::Low);
    assert_eq!(cache_tone(Some(0.025), false), CacheTone::Low);
    assert_eq!(
        cache_tone(Some(0.0), false),
        CacheTone::Neutral,
        "0% 无异常时用普通色"
    );
    assert_eq!(cache_tone(None, false), CacheTone::Neutral);
    assert_eq!(cache_tone(Some(0.99), true), CacheTone::Drop, "骤降优先");
    assert_eq!(cache_tone(Some(87.8), false), CacheTone::High);

    assert!(cost_is_high(Some(1.0)));
    assert!(cost_is_high(Some(3.2)));
    assert!(!cost_is_high(Some(0.99)));
    assert!(!cost_is_high(None));
    assert!(!cost_is_high(Some(f64::NAN)));

    // 没给 level 的旧形状：pct 是底条填充比例（占用），占用高才告警（docs 5.4）
    assert_eq!(
        quota_tone("context", Some(0.09), ""),
        QuotaTone::Ok,
        "占用 9% 是健康的，不能按「剩余 9%」画红"
    );
    assert_eq!(quota_tone("context", Some(0.74), ""), QuotaTone::Ok);
    assert_eq!(quota_tone("context", Some(0.75), ""), QuotaTone::Warning);
    assert_eq!(quota_tone("context", Some(0.87), ""), QuotaTone::Warning);
    assert_eq!(quota_tone("context", Some(0.90), ""), QuotaTone::Critical);
    assert_eq!(
        quota_tone("context", Some(96.0), ""),
        QuotaTone::Critical,
        "百分数形态"
    );
    assert_eq!(
        quota_tone("budget", Some(0.95), ""),
        QuotaTone::Critical,
        "旧形状的预算用量同口径"
    );
    // 缓存命中越高越好；首条 / 骤降只有内核判得了，客户端不自行着色
    assert_eq!(quota_tone("cache", Some(0.03), ""), QuotaTone::Ok);
    assert_eq!(quota_tone("cache", Some(0.99), ""), QuotaTone::Ok);
    // 内核 level 永远优先
    assert_eq!(
        quota_tone("context", Some(0.1), "warn"),
        QuotaTone::Warning,
        "内核 level 优先"
    );
    assert_eq!(quota_tone("context", Some(0.99), "ok"), QuotaTone::Ok);
    assert_eq!(quota_tone("cache", Some(0.9), "error"), QuotaTone::Critical);
    assert_eq!(quota_tone("spend5h", None, "error"), QuotaTone::Critical);
    assert_eq!(quota_tone("spend5h", None, ""), QuotaTone::Ok);

    // 健康轨：R2 约定按比例分档，mixed 单独成 warning 档
    assert_eq!(bucket_tone("ok", 3, 0), BucketTone::Ok);
    assert_eq!(bucket_tone("mixed", 9, 1), BucketTone::Mixed);
    assert_eq!(
        bucket_tone("mixed", 0, 0),
        BucketTone::Mixed,
        "没计数时信内核"
    );
    assert_eq!(bucket_tone("error", 1, 3), BucketTone::Error);
    assert_eq!(
        bucket_tone("", 0, 2),
        BucketTone::Error,
        "旧形状：含错误即 error"
    );
    assert_eq!(bucket_tone("", 5, 1), BucketTone::Error, "旧形状不推 mixed");
    assert_eq!(bucket_tone("empty", 0, 0), BucketTone::Empty);
    assert_eq!(bucket_tone("pending", 0, 0), BucketTone::Pending);
}

// ═════════════════════════════════════════════════════════════════════════════
// 5. 状态球：指数阻尼收敛与停帧
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_08_orb_damping_convergence_and_stop_frame() {
    let dt = 1.0 / 60.0;
    let k = damping_factor(dt);
    assert!((k - (1.0 - (-dt * 6.2_f32).exp())).abs() < 1e-7);
    assert!(k > 0.09 && k < 0.11);

    // 10 种模式全部可解析，未知值回落待命
    for m in OrbMode::ALL {
        assert_eq!(OrbMode::from_api(m.as_str()), m);
        assert!(check_text_no_tofu_symbols(m.label_zh()));
    }
    assert_eq!(OrbMode::from_api("???"), OrbMode::Idle);
    assert_eq!(OrbMode::ALL.iter().filter(|m| m.is_animated()).count(), 6);

    // 终态开局即停帧
    let mut orb = OrbState::new(OrbMode::Complete);
    assert!(orb.is_settled());
    assert!(!orb.step(dt), "已停帧时不再请求重绘");
    assert_eq!(orb.particles().len(), ORB_N);
    assert_eq!(
        orb.particles().iter().filter(|p| p.a > 0.0).count(),
        43,
        "complete 态 43 个可见点"
    );

    // 单步阻尼：静态目标下每个分量都按 (1 - k) 收缩
    let mut probe = OrbState::new(OrbMode::Idle);
    probe.set_mode(OrbMode::Complete);
    let target = particle_target(OrbMode::Complete, 0, 0.0);
    let before = probe.particles()[0];
    assert!(probe.step(0.02));
    let after = probe.particles()[0];
    let ratio = (after.x - target.x) / (before.x - target.x);
    assert!((ratio - (1.0 - damping_factor(0.02))).abs() < 1e-4);

    // 动画态持续运动、永不停帧
    orb.set_mode(OrbMode::Working);
    assert!(!orb.is_settled());
    orb.set_pointer(Some((1.0, -1.0)));
    for _ in 0..600 {
        assert!(orb.step(dt));
    }
    let (tx, ty) = orb.tilt();
    assert!(tx > 0.2 && ty > 0.2, "动画态悬停产生视差倾斜：{tx},{ty}");

    // 切回终态：在有限帧内收敛并停帧，视差归零
    orb.set_mode(OrbMode::Complete);
    let mut frames = 0;
    while orb.step(dt) {
        frames += 1;
        assert!(frames < 600, "应在 10 秒内收敛");
    }
    assert!(frames > 10, "收敛应是平滑过渡而不是瞬切：{frames}");
    assert!(orb.is_settled());
    let (tx, ty) = orb.tilt();
    assert!(tx.abs() < 0.002 && ty.abs() < 0.002);
    for (i, pt) in orb.particles().iter().enumerate() {
        let tg = particle_target(OrbMode::Complete, i, 0.0);
        let d =
            (pt.x - tg.x).abs() + (pt.y - tg.y).abs() + (pt.z - tg.z).abs() + (pt.a - tg.a).abs();
        assert!(d < SETTLE_EPS * 1.5, "粒子 {i} 未收敛：{d}");
    }
    assert!(orb.channels().check > 0.99 && orb.channels().edge < 0.01);
    let snapshot = orb.particles().to_vec();
    assert!(!orb.step(dt));
    assert_eq!(snapshot, orb.particles(), "停帧后粒子不再变化");

    // 同一模式重复设置不会唤醒
    orb.set_mode(OrbMode::Complete);
    assert!(orb.is_settled());
    // 终态下悬停不产生倾斜，也不唤醒
    orb.set_pointer(Some((1.0, 1.0)));
    assert!(orb.is_settled());

    // 每种模式的目标形态都是有限值
    for m in OrbMode::ALL {
        for i in 0..ORB_N {
            let p = particle_target(m, i, 3.7);
            assert!(p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && p.a.is_finite());
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 6. Tab 指示器插值
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_09_tab_indicator_interpolation() {
    assert_eq!(ease_tab(0.0), 0.0);
    assert_eq!(ease_tab(1.0), 1.0);
    let mut prev = 0.0;
    for i in 0..=100 {
        let v = ease_tab(i as f32 / 100.0);
        assert!(v + 1e-6 >= prev, "缓动必须单调");
        prev = v;
    }
    assert!(ease_tab(0.5) > 0.9, "强 ease-out：半程已走过九成");
    assert!((cubic_bezier(0.0, 0.0, 1.0, 1.0, 0.3) - 0.3).abs() < 1e-3);

    let a = Rect::from_min_size(pos2(3.0, 3.0), vec2(40.0, 24.0));
    let b = Rect::from_min_size(pos2(45.0, 3.0), vec2(66.0, 24.0));
    let mut ind = TabIndicator::default();
    assert_eq!(ind.update(0, a, 10.0), a, "首帧直接就位");
    assert!(!ind.animating(10.0));
    assert_eq!(ind.update(1, b, 10.0), a, "切换瞬间从旧位置出发");
    assert!(ind.animating(10.0));
    let mid = ind.rect_at(10.09);
    let linear_left = a.left() + (b.left() - a.left()) * 0.5;
    assert!(mid.left() > linear_left && mid.left() < b.left());
    assert!(mid.width() > a.width() && mid.width() < b.width());
    assert_eq!(ind.update(1, b, 10.0 + TabIndicator::DURATION + 0.01), b);
    assert!(!ind.animating(10.3));
    // 缩放 / 字体加载导致目标变化：静默重算，不加过渡
    let b2 = b.translate(vec2(5.0, 0.0));
    assert_eq!(ind.update(1, b2, 10.4), b2);
    assert!(!ind.animating(10.4));
    // 动画中途再切回：从当前插值位置出发，不跳变
    let _ = ind.update(0, a, 11.0);
    let mid2 = ind.rect_at(11.05);
    let _ = ind.update(1, b2, 11.05);
    assert_eq!(ind.rect_at(11.05), mid2);
}

// ═════════════════════════════════════════════════════════════════════════════
// 7. 轮询调度、退避与回包分类
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_10_poll_scheduler_backoff_and_fetchable() {
    let mut s = PollScheduler::default();
    assert!(s.due(0.0));
    s.mark_sent(0.0);
    assert!(!s.due(0.5), "在途时不重复发");
    s.on_success_after(1.0, PollScheduler::FAST_SECS);
    assert!(approx(s.next_at, 2.0, 1e-9), "回合进行中 1 秒一次");
    assert!(!s.due(1.5) && s.due(2.0));
    s.mark_sent(2.0);
    s.on_success_after(2.0, PollScheduler::IDLE_SECS);
    assert!(approx(s.next_at, 7.0, 1e-9), "空闲 5 秒一次");
    // 异常间隔被夹住：既不会 0 秒刷屏，也不会一停几小时
    let mut c = PollScheduler::default();
    c.on_success_after(0.0, 0.0);
    assert!(approx(c.next_at, 0.5, 1e-9));
    c.on_success_after(0.0, 1e9);
    assert!(approx(c.next_at, 60.0, 1e-9));
    c.on_success_after(0.0, f64::NAN);
    assert!(approx(c.next_at, PollScheduler::IDLE_SECS, 1e-9));

    let expect = [5.0, 10.0, 20.0, 40.0, 60.0, 60.0];
    for (i, e) in expect.iter().enumerate() {
        assert!(approx(PollScheduler::backoff_secs(i as u32 + 1), *e, 1e-9));
    }
    let net = FetchError::Network("refused".into());
    s.mark_sent(7.0);
    s.on_failure(7.0, &net);
    assert_eq!(s.failures, 1);
    assert!(approx(s.next_at, 12.0, 1e-9));
    s.poke(8.0);
    assert!(approx(s.next_at, 12.0, 1e-9), "退避期内 poke 不提前");
    s.mark_sent(12.0);
    s.on_failure(12.0, &net);
    assert!(approx(s.next_at, 22.0, 1e-9));
    s.mark_sent(22.0);
    s.on_failure(22.0, &FetchError::Unsupported);
    assert!(s.unsupported);
    assert!(approx(
        s.next_at,
        22.0 + PollScheduler::UNSUPPORTED_RETRY_SECS,
        1e-9
    ));
    s.mark_sent(150.0);
    s.on_success_after(150.0, PollScheduler::IDLE_SECS);
    assert!(!s.unsupported && s.failures == 0);
    s.poke(151.0);
    assert!(approx(s.next_at, 151.0, 1e-9), "正常时 poke 立即取数");

    let mut g = PollScheduler::default();
    g.mark_sent(0.0);
    assert!(!g.due(10.0));
    assert!(g.due(16.0), "在途超时兜底");
    assert_eq!(g.wait_secs(16.0), Some(0.0));

    // Fetchable：过期回包丢弃；失败后退避，不刷屏
    let mut f: Fetchable<u32> = Fetchable::default();
    assert!(f.wants_auto_fetch(0.0, 60.0));
    f.begin(1);
    assert!(!f.wants_auto_fetch(0.0, 60.0), "加载中不重复拉");
    f.begin(2);
    assert!(!f.accept(1, Ok(7), 0.5), "旧序号回包丢弃");
    assert!(f.loading);
    assert!(f.accept(2, Err(FetchError::Network("x".into())), 1.0));
    assert!(approx(f.retry_at, 11.0, 1e-9));
    assert!(!f.wants_auto_fetch(5.0, 60.0));
    assert!(f.wants_auto_fetch(11.0, 60.0));
    f.begin(3);
    f.accept(3, Err(FetchError::Network("x".into())), 11.0);
    assert!(approx(f.retry_at, 31.0, 1e-9));
    f.begin(4);
    f.accept(4, Ok(9), 40.0);
    assert_eq!(f.data, Some(9));
    assert!(f.error.is_none() && f.failures == 0);
    assert!(!f.wants_auto_fetch(50.0, 60.0));
    assert!(f.wants_auto_fetch(101.0, 60.0), "过期后自动刷新");
    f.begin(5);
    f.accept(5, Err(FetchError::Unsupported), 102.0);
    assert_eq!(f.data, Some(9), "失败不丢已有数据");
    assert!(f.unsupported());
    assert!(
        !f.wants_auto_fetch(10_000.0, 60.0),
        "接口不存在时不自动重试"
    );
}

#[test]
fn test_11_classify_response_and_events_query() {
    let ok: Result<OverviewResponse, _> =
        classify_response(StatusCode::OK, OVERVIEW_JSON.as_bytes());
    assert!(ok.is_ok());
    let r: Result<OverviewResponse, _> =
        classify_response(StatusCode::NOT_FOUND, br#"{"error":"not found"}"#);
    assert_eq!(r.unwrap_err(), FetchError::Unsupported);
    let r: Result<OverviewResponse, _> = classify_response(StatusCode::METHOD_NOT_ALLOWED, b"");
    assert_eq!(r.unwrap_err(), FetchError::Unsupported);
    let r: Result<OverviewResponse, _> =
        classify_response(StatusCode::OK, b"  <!doctype html><html></html>");
    assert_eq!(r.unwrap_err(), FetchError::Unsupported, "旧内核的网页兜底");
    let r: Result<OverviewResponse, _> = classify_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        r#"{"error":"数据库忙"}"#.as_bytes(),
    );
    assert_eq!(
        r.unwrap_err(),
        FetchError::Http {
            status: 500,
            message: "数据库忙".into()
        }
    );
    let r: Result<OverviewResponse, _> =
        classify_response(StatusCode::OK, br#"{"ok":false,"error":"invalid range"}"#);
    assert!(matches!(
        r.unwrap_err(),
        FetchError::Http { status: 200, .. }
    ));
    let r: Result<OverviewResponse, _> = classify_response(StatusCode::OK, b"[1,2]");
    assert!(matches!(r.unwrap_err(), FetchError::Decode(_)));
    let r: Result<OverviewResponse, _> = classify_response(StatusCode::OK, b"{oops");
    assert!(matches!(r.unwrap_err(), FetchError::Decode(_)));
    assert!(FetchError::Unsupported.summary().contains("Powertools"));
    assert!(check_text_no_tofu_symbols(
        &FetchError::Network("x".into()).summary()
    ));

    let q = EventsQuery {
        q: " 骤降 a&b ".into(),
        model: "deepseek-chat".into(),
        status: "all".into(),
        source: String::new(),
        limit: 50,
        before: Some("r3".into()),
        ..Default::default()
    };
    let qs = q.to_query_string();
    assert!(
        qs.starts_with("q=%E9%AA%A4%E9%99%8D+a%26b&model=deepseek-chat"),
        "{qs}"
    );
    assert!(!qs.contains("status=") && !qs.contains("source="));
    assert!(!qs.contains("sessionId=") && !qs.contains("cacheDrop="));
    assert!(qs.ends_with("limit=50&before=r3"));
    let q0 = EventsQuery::default();
    assert_eq!(q0.to_query_string(), "limit=1");

    // 附加参数 sessionId / cacheDrop=1；limit 夹到内核上限 200（超出内核直接 400）
    let q = EventsQuery {
        session_id: " s 1&x ".into(),
        cache_drop: true,
        limit: 500,
        ..Default::default()
    };
    assert_eq!(
        q.to_query_string(),
        "sessionId=s+1%26x&cacheDrop=1&limit=200"
    );

    // q 超过 200 个 UTF-16 码元或含控制字符时内核会 400：本端先截断、换掉控制字符
    let long = EventsQuery {
        q: format!("a\tb{}", "骤".repeat(300)),
        ..Default::default()
    };
    let qs = long.to_query_string();
    let sent: String = url::form_urlencoded::parse(qs.as_bytes())
        .find(|(k, _)| k == "q")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert!(sent.encode_utf16().count() <= 200);
    assert!(!sent.chars().any(char::is_control));
    assert!(sent.starts_with("a b"));
    assert_eq!(
        super::client::clip_utf16("ab\u{1F600}c", 3),
        "ab",
        "不切开代理对"
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// 8. 概览侧栏视图模型
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_12_progress_view_and_quota_grouping() {
    let live = sample_live();
    let local = LocalTurn::default();
    let now_ms = 1_796_270_010_000.0;
    let v = build_progress_view(Some(&live), None, &local, now_ms, 1500.0);
    assert_eq!(v.mode, OrbMode::Working);
    assert_eq!(v.title, "正在执行：read_file");
    assert_eq!(v.sub.as_deref(), Some("整理今天的待办"));
    assert_eq!(v.badge_tone, BadgeTone::Active);
    assert_eq!(v.badge, "3");
    assert_eq!(v.tool_calls, 2);
    assert_eq!(v.elapsed_ms, Some(6500.0), "运行中按 live 数据年龄外推");
    assert_eq!(v.trail.len(), 3);
    assert_eq!(v.trail[0].label, "思考");
    assert_eq!(v.trail[1].label, "soul_echo_search 今日待办");
    assert_eq!(v.trail[1].dur, "3.5s");
    assert_eq!(v.trail[1].status, TrailStatus::Complete);
    assert_eq!(v.trail[2].status, TrailStatus::Running);
    assert_eq!(v.trail[2].dur, "5.3s", "运行中步骤显示实时耗时");
    assert!(v.hint.is_none());

    let mut done = live.clone();
    done.orb.mode = "complete".into();
    done.task.as_mut().unwrap().status = "done".into();
    let v = build_progress_view(Some(&done), None, &local, now_ms, 99_000.0);
    assert_eq!(v.title, "已完成");
    assert_eq!(v.badge_tone, BadgeTone::Default);
    assert_eq!(v.elapsed_ms, Some(5000.0), "结束后不再外推");

    let mut wait = live.clone();
    wait.orb.mode = "breathing".into();
    let v = build_progress_view(Some(&wait), None, &local, now_ms, 0.0);
    assert!(v.title_warn && v.title.starts_with("等待操作确认"));
    assert_eq!(
        (v.badge.as_str(), v.badge_tone),
        ("等待确认", BadgeTone::Warning)
    );

    let mut err = live.clone();
    err.orb.mode = "error".into();
    err.timeline.push(TimelineItem {
        kind: "tool".into(),
        name: "fetch".into(),
        status: "error".into(),
        detail: "上游 429 限流".into(),
        ..Default::default()
    });
    let v = build_progress_view(Some(&err), None, &local, now_ms, 0.0);
    assert_eq!(v.title, "执行异常");
    assert_eq!(v.sub.as_deref(), Some("上游 429 限流"));
    assert_eq!(v.badge_tone, BadgeTone::Critical);

    let mut think = live.clone();
    think.orb.mode = "solving".into();
    think.orb.since = Some(now_ms - 12_400.0);
    assert_eq!(
        build_progress_view(Some(&think), None, &local, now_ms, 0.0).title,
        "正在思考 (12s)"
    );

    let mut long = live.clone();
    long.timeline = (0..15)
        .map(|i| TimelineItem {
            kind: "tool".into(),
            name: format!("step{i}"),
            status: "ok".into(),
            duration_ms: Some(100.0),
            ..Default::default()
        })
        .collect();
    let v = build_progress_view(Some(&long), None, &local, now_ms, 0.0);
    assert_eq!(v.trail.len(), 12);
    assert_eq!(v.hidden_earlier, 3);
    assert_eq!(v.trail[11].label, "step14");
    assert_eq!(v.tool_calls, 15);

    // 旧内核：没有 live 接口时用本地对话状态兜底并说明原因
    let local_busy = LocalTurn {
        streaming: true,
        running_tool: Some("read_file".into()),
        waiting_user: false,
        tool_count: 4,
        step: 2,
    };
    let v = build_progress_view(
        None,
        Some(&FetchError::Unsupported),
        &local_busy,
        now_ms,
        0.0,
    );
    assert_eq!(v.mode, OrbMode::Working);
    assert_eq!(v.title, "正在执行：read_file");
    assert!(v.hint.as_deref().unwrap().contains("/api/powertools/live"));
    assert_eq!(v.tool_calls, 4);
    let v = build_progress_view(
        None,
        Some(&FetchError::Network("refused".into())),
        &LocalTurn::default(),
        now_ms,
        0.0,
    );
    assert_eq!(v.mode, OrbMode::Idle);
    assert!(v.hint.as_deref().unwrap().contains("稍后自动重试"));
    assert_eq!(
        LocalTurn {
            waiting_user: true,
            ..Default::default()
        }
        .orb_mode(),
        OrbMode::Breathing
    );

    // 额度：同名分组成行，保持顺序；比例优先 pct，否则 used / limit
    let groups = group_quotas(&live.quotas);
    let names: Vec<&str> = groups.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["上下文", "前缀缓存", "花费"]);
    assert_eq!(groups[2].1.len(), 2);
    assert_eq!(quota_ratio(&live.quotas[0]), Some(0.42));
    let q = QuotaItem {
        used: Some(3.0),
        limit: Some(4.0),
        ..Default::default()
    };
    assert_eq!(quota_ratio(&q), Some(0.75));
    assert_eq!(quota_ratio(&QuotaItem::default()), None);
    // costWeek：level 为空的旧形状，用量 95% → 余量不足一成
    let week = &live.quotas[3];
    assert_eq!(
        quota_tone(&week.key, quota_ratio(week), &week.level),
        QuotaTone::Critical
    );
    // cost5h：内核给了 warn 就以它为准
    let h5 = &live.quotas[2];
    assert_eq!(
        quota_tone(&h5.key, quota_ratio(h5), &h5.level),
        QuotaTone::Warning
    );

    // 侧栏宽度：常规 320，窄窗 clamp(220, 28vw, 320)
    assert_eq!(sidebar_width(1360.0), 320.0);
    assert!((sidebar_width(1024.0) - 286.72).abs() < 0.01);
    assert_eq!(sidebar_width(600.0), 220.0);
}

// ═════════════════════════════════════════════════════════════════════════════
// 9. 环图、事件表列宽与价格编辑
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_13_donut_segments_and_event_columns() {
    let segs = donut_segments(&[3.0, 1.0]);
    assert_eq!(segs.len(), 2);
    assert!(approx(segs[0].share, 0.75, 1e-9) && approx(segs[1].share, 0.25, 1e-9));
    assert!(
        (segs[0].start - (-std::f32::consts::FRAC_PI_2 + 1.5 / 78.0)).abs() < 1e-5,
        "12 点钟起、留半个间隙"
    );
    let circ = std::f32::consts::TAU;
    let total: f32 = segs.iter().map(|s| s.sweep).sum::<f32>() + 2.0 * 3.0 / 78.0;
    assert!((total - circ).abs() < 1e-4, "扫角 + 间隙 = 整圆");
    let single = donut_segments(&[5.0, 0.0, -1.0]);
    assert_eq!(single.len(), 1);
    assert!((single[0].sweep - circ).abs() < 1e-5, "单段不留间隙");
    assert!(donut_segments(&[0.0, 0.0]).is_empty());
    let tiny = donut_segments(&[1000.0, 0.001]);
    assert!(tiny[1].sweep >= 0.0);

    let w = events_column_widths(840.0);
    assert_eq!(w[1], 114.0);
    assert!((w.iter().sum::<f32>() - 840.0).abs() < 1e-3);
    assert_eq!(events_column_widths(1000.0)[1], 274.0);
    assert_eq!(
        events_column_widths(500.0)[1],
        114.0,
        "窄于 840 时横向滚动而不是挤压"
    );
    assert_eq!([w[0], w[2], w[3], w[8]], [148.0, 74.0, 98.0, 78.0]);
}

#[test]
fn test_14_price_draft_validation_and_roundtrip() {
    assert_eq!(parse_price(""), Ok(None));
    assert_eq!(parse_price(" - "), Ok(None));
    assert_eq!(parse_price("$0.27"), Ok(Some(0.27)));
    assert_eq!(parse_price(" 4 "), Ok(Some(4.0)));
    assert!(parse_price("-1").is_err());
    assert!(parse_price("abc").is_err());
    assert!(parse_price("1e400").is_err());
    // 与内核 MAX_PRICE_USD 同口径：超过 10000 在本端就标红，不等保存时 400
    assert_eq!(parse_price("10000"), Ok(Some(10000.0)));
    assert!(parse_price("10000.01").is_err());
    assert_eq!(
        split_tags("Low, High\u{FF0C}XHigh/Max  Medium\u{3001}Turbo"),
        vec!["Low", "High", "XHigh", "Max", "Medium", "Turbo"]
    );

    let table = sample_pricing();
    let mut d = PriceDraft::from_table(&table, false);
    assert_eq!(d.rows.len(), 2);
    assert_eq!(
        d.rows[0].prices,
        ["0.27", "1.1", "0.07", ""].map(String::from)
    );
    assert_eq!(d.rows[0].tags, "Low, High");
    assert!(d.is_valid());
    d.rows[0].prices[3] = "0.5".into();
    d.rows.push(PriceDraftRow {
        group: "Zhipu".into(),
        model: " glm-4 ".into(),
        tags: "High".into(),
        prices: ["1".into(), "2".into(), String::new(), String::new()],
        origin: None,
    });
    let out = d.to_table(&table).unwrap();
    assert_eq!(out.models.len(), 3);
    assert_eq!(
        out.models[0].standard.as_ref().unwrap().cache_write,
        Some(0.5)
    );
    assert!(
        out.models[0].extra.contains_key("officialUrl"),
        "保存时保留内核新增字段"
    );
    assert_eq!(out.models[2].model, "glm-4");
    assert_eq!(out.models[2].standard.as_ref().unwrap().output, Some(2.0));
    assert!(out.models[1].standard.is_none(), "全空行仍保持未定价");
    // ★ 真正发出去的 POST 体：只含内核白名单里的顶层字段，行内新增字段保留
    let body = out.to_post_body();
    let keys: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, vec!["mode", "models"], "不回传 updatedAt / notes");
    assert_eq!(
        body["models"][0]["officialUrl"],
        "https://example.invalid/pricing"
    );
    assert_eq!(body["models"][2]["model"], "glm-4");

    // 优惠口径：只编辑显式优惠价，留空回退标准价
    let mut dd = PriceDraft::from_table(&table, true);
    assert!(dd.rows[0].prices.iter().all(String::is_empty));
    dd.rows[0].prices[0] = "0.2".into();
    let out = dd.to_table(&table).unwrap();
    let m = &out.models[0];
    assert_eq!(m.discount.as_ref().unwrap().input, Some(0.2));
    assert_eq!(m.discount.as_ref().unwrap().output, None);
    assert_eq!(m.standard, table.models[0].standard, "改优惠价不动标准价");
    assert!(m.has_discount());
    let eff = m.effective(true);
    assert_eq!((eff.input, eff.output), (Some(0.2), Some(1.10)));
    assert_eq!(m.effective(false).input, Some(0.27));

    // 校验：空名、重名、负数
    let mut bad = PriceDraft::from_table(&table, false);
    bad.rows[1].model = "DeepSeek-Chat".into();
    assert_eq!(bad.row_errors()[1].as_deref(), Some("模型名重复"));
    bad.rows[1].model = "  ".into();
    assert_eq!(bad.row_errors()[1].as_deref(), Some("模型名不能为空"));
    bad.rows[1].model = "x".into();
    bad.rows[1].prices[2] = "-3".into();
    assert!(bad.row_errors()[1].is_some());
    assert!(!bad.is_valid());
    assert!(bad.to_table(&table).unwrap_err().contains("第 2 行"));
    for e in bad.row_errors().into_iter().flatten() {
        assert!(check_text_no_tofu_symbols(&e));
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 10. Onyx Token 与 color-mix
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_15_onyx_tokens_and_color_mix() {
    let t = ONYX_DARK;
    assert!(rgb_close(t.card, 0x17171C, 0));
    assert!(rgb_close(t.primary, 0x2F71E3, 0));
    // 设计稿实测值：顶栏 #1E1D22、时间线竖线 #404044（公式推导允许 ±1 的取整差）
    assert!(rgb_close(t.head_bg(), 0x1E1D22, 1), "{:?}", t.head_bg());
    assert!(
        rgb_close(t.trail_line(), 0x404044, 1),
        "{:?}",
        t.trail_line()
    );
    // success 78% + foreground：#95BD86；error 78% + foreground：#F06B6B
    assert!(
        rgb_close(t.success_text(), 0x95BD86, 0),
        "{:?}",
        t.success_text()
    );
    assert!(
        rgb_close(t.error_text(), 0xF06B6B, 0),
        "{:?}",
        t.error_text()
    );
    // 额度胶囊叠在卡片上实测 #2E2E32：按 egui_glow 的 gamma 空间预乘混合（src + dst * (1 - a)）验算
    let pill = t.quota_pill();
    let [pr, pg, pb, pa] = pill.to_array();
    let a = pa as f32 / 255.0;
    let [cr, cg, cb, _] = t.card.to_array();
    let over = |x: u8, y: u8| (x as f32 + y as f32 * (1.0 - a)).round() as u8;
    let composite = Color32::from_rgb(over(pr, cr), over(pg, cg), over(pb, cb));
    assert!(rgb_close(composite, 0x2E2E32, 1), "{composite:?}");
    // 8% 面积图叠在卡片上应只比卡片略亮（浏览器同款合成，不会被线性预乘放大）
    let fill = alpha(t.primary, 0.08);
    let [fr, fg, fb, fa] = fill.to_array();
    let fa = fa as f32 / 255.0;
    let blue = (fb as f32 + cb as f32 * (1.0 - fa)).round() as i32;
    let css_blue = (227.0 * 0.08 + cb as f32 * 0.92).round() as i32;
    assert!(
        (blue - css_blue).abs() <= 2,
        "8% 面积：{blue} vs CSS {css_blue}"
    );
    let _ = (fr, fg);

    // color-mix 语义
    assert_eq!(mix(Color32::WHITE, Color32::BLACK, 1.0), Color32::WHITE);
    assert_eq!(mix(Color32::WHITE, Color32::BLACK, 0.0), Color32::BLACK);
    let half = mix(
        Color32::from_rgb(200, 0, 0),
        Color32::from_rgb(0, 0, 100),
        0.5,
    );
    assert_eq!(half.to_srgba_unmultiplied(), [100, 0, 50, 255]);
    // 与透明混合只改不透明度（gamma 空间预乘存储，低透明度下 RGB 允许少量量化误差）
    let a16 = alpha(t.primary, 0.16);
    let [r, g, b, aa] = css_unmultiply(a16);
    assert!(rgb_close(
        Color32::from_rgb(r as u8, g as u8, b as u8),
        0x2F71E3,
        8
    ));
    assert!((aa - 0.16).abs() < 0.01);
    assert_eq!(
        css_unmultiply(css_rgba(200.0, 100.0, 50.0, 1.0)),
        [200.0, 100.0, 50.0, 1.0]
    );
    assert_eq!(
        css_rgba(255.0, 255.0, 255.0, 0.5).to_array(),
        [128, 128, 128, 128]
    );
    // 百分比之和小于 100：归一后整体乘以和 / 100 的不透明度
    let partial = color_mix(
        Color32::from_rgb(255, 0, 0),
        30.0,
        Color32::from_rgb(0, 0, 255),
        Some(30.0),
    );
    let [r, _, b, a] = css_unmultiply(partial);
    assert!((r - 128.0).abs() <= 2.0 && (b - 128.0).abs() <= 2.0);
    assert!((a - 0.6).abs() < 0.01);
    // 浅色回退值直接取表
    assert_eq!(ONYX_LIGHT.success_text(), ONYX_LIGHT.success);
    assert!(rgb_close(ONYX_LIGHT.head_bg(), 0xF5F5F7, 0));
    assert!(rgb_close(ONYX_LIGHT.trail_line(), 0xD6D6DC, 0));
}

// ═════════════════════════════════════════════════════════════════════════════
// 11. 偏好持久化
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_16_prefs_roundtrip_preserves_other_keys() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("as-pt-prefs-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("desktop-prefs.json"),
        r#"{"theme":"deepseek-whale"}"#,
    )
    .unwrap();

    let mut ui = PowertoolsUi::new("http://127.0.0.1:9", None, &dir);
    assert_eq!(ui.sidebar.pinned_pref, None, "没选过就按窗口宽度自适应");
    // 只改了别的偏好：不能顺手把「当前默认的固定状态」当成用户选择写进去
    ui.sidebar.open_quota = false;
    ui.sidebar.prefs_dirty = true;
    ui.save_prefs_if_dirty();
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("desktop-prefs.json")).unwrap())
            .unwrap();
    assert!(raw["powertools"].get("sidebarPinned").is_none(), "{raw}");
    assert_eq!(raw["powertools"]["sections"]["quota"], false);

    ui.sidebar.pinned_pref = Some(false);
    ui.dashboard.tab = DashTab::Pricing;
    ui.dashboard.range = RangeKey::D30;
    ui.sidebar.prefs_dirty = true;
    ui.save_prefs_if_dirty();
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("desktop-prefs.json")).unwrap())
            .unwrap();
    assert_eq!(raw["theme"], "deepseek-whale", "保留主题偏好");
    assert_eq!(raw["powertools"]["sidebarPinned"], false);
    assert_eq!(raw["powertools"]["range"], "30d");

    let again = PowertoolsUi::new("http://127.0.0.1:9", None, &dir);
    assert_eq!(again.sidebar.pinned_pref, Some(false));
    assert!(!again.sidebar.pinned);
    assert!(!again.sidebar.open_quota);
    assert_eq!(again.dashboard.tab, DashTab::Pricing);
    assert_eq!(again.dashboard.range, RangeKey::D30);
    drop(again);
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);

    // 坏偏好不影响启动
    let mut ui = PowertoolsUi::offline();
    ui.apply_prefs(&serde_json::json!({"sidebarPinned":"yes","sections":7,"range":"1y"}));
    assert_eq!(ui.sidebar.pinned_pref, None);
    assert_eq!(ui.dashboard.range, RangeKey::D7);
}

// ═════════════════════════════════════════════════════════════════════════════
// 12. 无头渲染：侧栏与仪表盘在两套世界主题、各种数据状态下都能出图且不刷屏
// ═════════════════════════════════════════════════════════════════════════════

fn raw_at(time: f64) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0))),
        time: Some(time),
        ..Default::default()
    }
}

#[test]
fn test_17_headless_render_sidebar_and_dashboard_all_states() {
    let ctx = egui::Context::default();
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    // 冻结轮询，保证注入的 live 数据在多帧里保持
    ui.sidebar.poll.next_at = f64::MAX;
    ui.sidebar.live = Some(sample_live());
    let mut time = 1.0;

    for theme in ThemeId::ALL {
        set_active_theme(theme);
        for pinned in [true, false] {
            ui.sidebar.pinned_pref = Some(pinned);
            ui.sidebar.open_subagents = true;
            ui.sidebar.open_background = true;
            let out = ctx.run(raw_at(time), |ctx| {
                let _ = ui.show_sidebar(ctx, &chat, 1.2);
                egui::CentralPanel::default().show(ctx, |_| {});
            });
            time += 0.016;
            assert!(!out.shapes.is_empty(), "侧栏（pinned={pinned}）应出图");
        }
        // 10 种状态球模式逐一渲染
        ui.sidebar.pinned_pref = Some(true);
        for m in OrbMode::ALL {
            let mut live = sample_live();
            live.orb.mode = m.as_str().to_string();
            ui.sidebar.live = Some(live);
            for _ in 0..3 {
                let out = ctx.run(raw_at(time), |ctx| {
                    let _ = ui.show_sidebar(ctx, &chat, 1.2);
                    egui::CentralPanel::default().show(ctx, |_| {});
                });
                time += 0.016;
                assert!(!out.shapes.is_empty());
            }
            assert_eq!(ui.sidebar.orb().mode(), m);
        }

        // 仪表盘三页：有数据
        ui.dashboard.open = true;
        ui.dashboard.overview.data = Some(sample_overview());
        ui.dashboard.overview.fetched_at = Some(time);
        ui.dashboard.overview_range = Some(ui.dashboard.range);
        ui.dashboard.events.data = Some(sample_events());
        ui.dashboard.events.fetched_at = Some(time);
        ui.dashboard.pricing.data = Some(sample_pricing());
        ui.dashboard.pricing.fetched_at = Some(time);
        for tab in DashTab::ALL {
            ui.dashboard.tab = tab;
            for discount in [false, true] {
                if let Some(p) = ui.dashboard.pricing.data.as_mut() {
                    p.mode = if discount { "discount" } else { "standard" }.into();
                }
                let out = ctx.run(raw_at(time), |ctx| {
                    egui::CentralPanel::default().show(ctx, |_| {});
                    ui.show_dashboard(ctx);
                });
                time += 0.016;
                assert!(!out.shapes.is_empty(), "仪表盘 {tab:?} 应出图");
            }
        }
        // 价格编辑态
        ui.dashboard.tab = DashTab::Pricing;
        ui.dashboard.draft = Some(PriceDraft::from_table(&sample_pricing(), false));
        let out = ctx.run(raw_at(time), |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        });
        time += 0.016;
        assert!(!out.shapes.is_empty());
        ui.dashboard.draft = None;

        // 空数据：空表 / 空事件 / 全零概览
        ui.dashboard.overview.data = Some(OverviewResponse::default());
        ui.dashboard.events.data = Some(EventsResponse::default());
        ui.dashboard.pricing.data = Some(PricingTable::default());
        for tab in DashTab::ALL {
            ui.dashboard.tab = tab;
            let out = ctx.run(raw_at(time), |ctx| {
                egui::CentralPanel::default().show(ctx, |_| {});
                ui.show_dashboard(ctx);
            });
            time += 0.016;
            assert!(!out.shapes.is_empty(), "空数据 {tab:?} 也应体面出图");
        }
    }
    set_active_theme(ThemeId::AstralLiquidGlass);
}

#[test]
fn test_18_unsupported_kernel_backs_off_without_spamming() {
    let ctx = egui::Context::default();
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Overview;
    let mut time = 100.0;
    let frame = |ui: &mut PowertoolsUi, time: f64| {
        ctx.run(raw_at(time), |ctx| {
            let _ = ui.show_sidebar(ctx, &chat, 1.0);
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        })
    };
    // 第 1 帧发出请求，第 2 帧收到离线回包
    frame(&mut ui, time);
    time += 0.016;
    frame(&mut ui, time);
    assert_eq!(ui.dashboard.overview.failures, 1);
    assert_eq!(ui.sidebar.poll.failures, 1);
    // 退避期内连续很多帧也不再发请求
    for _ in 0..120 {
        time += 0.016;
        let out = frame(&mut ui, time);
        assert!(!out.shapes.is_empty());
    }
    assert_eq!(
        ui.dashboard.overview.failures, 1,
        "仪表盘失败后按退避重试，不刷屏"
    );
    assert_eq!(
        ui.sidebar.poll.failures, 1,
        "侧栏 live 失败后按退避重试，不刷屏"
    );
    assert!(ui.sidebar.live.is_none());
    // 过了退避期才再试一次
    time += 11.0;
    frame(&mut ui, time);
    frame(&mut ui, time + 0.016);
    assert_eq!(ui.dashboard.overview.failures, 2);
    assert_eq!(ui.sidebar.poll.failures, 2);

    // 接口不存在：仪表盘显示提示页、不再自动重试；侧栏 live 用本地状态兜底
    ui.dashboard.overview.accept(
        ui.dashboard.overview.seq,
        Err(FetchError::Unsupported),
        time,
    );
    assert!(ui.dashboard.overview.unsupported());
    let out = frame(&mut ui, time + 1.0);
    assert!(!out.shapes.is_empty());
    assert!(!ui
        .dashboard
        .overview
        .wants_auto_fetch(time + 10_000.0, 60.0));
}

#[test]
fn test_21_orb_only_animates_when_visible() {
    let ctx = egui::Context::default();
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    ui.sidebar.poll.next_at = f64::MAX;
    let mut live = sample_live();
    live.orb.mode = "working".into();
    ui.sidebar.live = Some(live);
    ui.sidebar.pinned_pref = Some(true);
    let mut time = 5.0;
    let mut frame = |ui: &mut PowertoolsUi| {
        time += 0.016;
        let out = ctx.run(raw_at(time), |ctx| {
            let _ = ui.show_sidebar(ctx, &chat, 1.0);
            egui::CentralPanel::default().show(ctx, |_| {});
        });
        assert!(!out.shapes.is_empty());
    };
    // 「任务进度」收起：球不可见，不推进动画
    ui.sidebar.open_progress = false;
    frame(&mut ui);
    let frozen = ui.sidebar.orb().particles().to_vec();
    for _ in 0..10 {
        frame(&mut ui);
    }
    assert_eq!(ui.sidebar.orb().mode(), OrbMode::Working);
    assert_eq!(
        frozen,
        ui.sidebar.orb().particles(),
        "不可见时不占 CPU 推进动画"
    );
    // 展开后恢复推进
    ui.sidebar.open_progress = true;
    for _ in 0..5 {
        frame(&mut ui);
    }
    assert_ne!(frozen, ui.sidebar.orb().particles(), "可见后继续动画");
    // 取消固定：细栏常驻迷你球，即使卡片里的区块收起也继续推进
    ui.sidebar.pinned_pref = Some(false);
    ui.sidebar.open_progress = false;
    let before = ui.sidebar.orb().particles().to_vec();
    for _ in 0..5 {
        frame(&mut ui);
    }
    assert_ne!(before, ui.sidebar.orb().particles());
}

// ═════════════════════════════════════════════════════════════════════════════
// 13. 真实本机回环：后台线程取数、带令牌、404 归为接口不存在
// ═════════════════════════════════════════════════════════════════════════════

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut raw = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
                    let len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    while raw.len() < pos + 4 + len {
                        match stream.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => raw.extend_from_slice(&buf[..n]),
                        }
                    }
                    break;
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&raw).to_string()
}

#[test]
fn test_19_real_loopback_live_pricing_post_and_unsupported() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().unwrap();
            let req = read_http_request(&mut sock);
            let line = req.lines().next().unwrap_or("").to_string();
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let (code, body) = if path.starts_with("/api/powertools/live") {
                (200, LIVE_JSON.to_string())
            } else if path.starts_with("/api/powertools/pricing") && line.starts_with("POST") {
                (200, PRICING_JSON.replace("\"standard\",", "\"discount\","))
            } else {
                (404, r#"{"error":"not found"}"#.to_string())
            };
            let reason = if code == 200 { "OK" } else { "Not Found" };
            let resp = format!(
                "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
            let _ = sock.flush();
            seen.push(req);
        }
        seen
    });

    let client = PtClient::new(
        &format!("http://127.0.0.1:{port}"),
        Some("test-token-pt".into()),
    );
    client.request(
        1,
        PtRequest::Live {
            session_id: Some("s 1&x".into()),
        },
    );
    client.request(2, PtRequest::Overview { range: "7d".into() });
    client.request(
        3,
        PtRequest::PricingPost {
            body: serde_json::json!({ "mode": "discount" }),
        },
    );

    let deadline = Instant::now() + Duration::from_secs(8);
    let mut got = Vec::new();
    while got.len() < 3 && Instant::now() < deadline {
        match client.try_recv() {
            Some(ev) => got.push(ev),
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    assert_eq!(got.len(), 3, "三条回包都应到达");
    for ev in got {
        match ev {
            PtEvent::Live { seq, result } => {
                assert_eq!(seq, 1);
                let live = result.expect("live ok");
                assert_eq!(live.session_id.as_deref(), Some("s1"));
                assert_eq!(live.timeline.len(), 3);
            }
            PtEvent::Overview { seq, result } => {
                assert_eq!(seq, 2);
                assert_eq!(result.unwrap_err(), FetchError::Unsupported);
            }
            PtEvent::Pricing { seq, saved, result } => {
                assert_eq!(seq, 3);
                assert!(saved);
                assert!(result.expect("pricing ok").is_discount());
            }
            other => panic!("意外的回包：{other:?}"),
        }
    }
    let seen = server.join().unwrap();
    let live_req = seen
        .iter()
        .find(|r| r.contains("/api/powertools/live"))
        .expect("live 请求");
    assert!(
        live_req.starts_with("GET /api/powertools/live?sessionId=s+1%26x HTTP/1.1"),
        "{live_req}"
    );
    assert!(live_req
        .to_ascii_lowercase()
        .contains("x-soul-token: test-token-pt"));
    let post = seen
        .iter()
        .find(|r| r.starts_with("POST /api/powertools/pricing"))
        .expect("pricing POST");
    assert!(post.contains(r#"{"mode":"discount"}"#));
}

// ═════════════════════════════════════════════════════════════════════════════
// 14. 零豆腐块：固定文案与源码非注释行
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn test_20_zero_tofu_labels_and_sources() {
    for label in POWERTOOLS_UI_LABELS {
        assert!(
            check_text_no_tofu_symbols(label),
            "Powertools 文案含易乱码符号: {label}"
        );
    }
    for tab in DashTab::ALL {
        assert!(check_text_no_tofu_symbols(tab.label_zh()));
    }
    for r in RangeKey::ALL {
        assert!(check_text_no_tofu_symbols(r.label_zh()));
    }
    let sources: &[(&str, &str)] = &[
        ("onyx.rs", include_str!("../onyx.rs")),
        ("powertools/mod.rs", include_str!("mod.rs")),
        ("powertools/client.rs", include_str!("client.rs")),
        ("powertools/dashboard.rs", include_str!("dashboard.rs")),
        ("powertools/format.rs", include_str!("format.rs")),
        ("powertools/models.rs", include_str!("models.rs")),
        ("powertools/orb.rs", include_str!("orb.rs")),
        ("powertools/sidebar.rs", include_str!("sidebar.rs")),
        ("powertools/widgets.rs", include_str!("widgets.rs")),
    ];
    for (name, src) in sources {
        for (no, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("").trim();
            if code.is_empty() {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(code),
                "{name} 第 {} 行检出易乱码符号: {code}",
                no + 1
            );
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 15. 按内核实际形状（docs/powertools-api.md 与真内核联调）校验：附加字段、可空字段、分组与显示
// ═════════════════════════════════════════════════════════════════════════════

/// 回合进行中：带 active / polling / headline / toolCalls / 待办进度，额度带 group / display，花费类 pct 为 null。
const LIVE_KERNEL_RUNNING_JSON: &str = r#"{ "sessionId": "sess-k1", "source": "harness", "parentSessionId": null, "active": true,
  "orb": { "mode": "working", "since": 1796270004700, "label": "执行工具" },
  "task": { "title": "整理接口", "status": "running", "headline": "正在执行：read_file 等 2 个", "detail": null,
            "startedAt": 1796270000000, "endedAt": null, "elapsedMs": 5000, "steps": 4, "maxSteps": 120, "toolCalls": 61,
            "progress": { "done": 1, "total": 4, "pct": 0.25, "current": "写接口" } },
  "timeline": [ { "id": "t1", "kind": "tool", "name": "read_file", "status": "running", "startedAt": 1796270004700, "durationMs": 300, "detail": "src/a.mjs" } ],
  "subagents": [], "background": [ { "id": "job-1", "title": "npm run build", "status": "running", "progress": null, "elapsedMs": 2000, "exitCode": null } ],
  "quotas": [
    { "key": "context", "group": "上下文", "label": "上下文", "window": "", "used": 58800, "limit": 131072, "pct": 0.4486, "level": "ok", "display": "45%", "model": "deepseek-chat" },
    { "key": "cache", "group": "缓存", "label": "前缀缓存", "window": "", "used": 2000, "limit": 56000, "pct": 0.0357, "level": "error", "display": "4%" },
    { "key": "spend5h", "group": "花费", "label": "近 5 小时花费", "window": "5h", "used": 1.234, "limit": null, "pct": null, "level": "ok", "display": "$1.23", "unpriced": 3 },
    { "key": "spendWeek", "group": "花费", "label": "本周花费", "window": "周", "used": 1234.5, "limit": null, "pct": null, "level": "ok", "display": "$1234.50", "unpriced": 0 } ],
  "questions": [], "polling": { "activeMs": 1000, "idleMs": 5000 }, "generatedAt": 1796270005000 }"#;

/// 回合已结束、等用户回答：active 为 false，task.status = waiting，detail 是问题原文。
const LIVE_KERNEL_BREATHING_JSON: &str = r#"{ "sessionId": "sess-k1", "active": false,
  "orb": { "mode": "breathing", "since": 1796270100000, "label": "等待确认" },
  "task": { "title": "整理接口", "status": "waiting", "headline": "等待你的回答", "detail": "要不要把旧接口一起删掉？",
            "startedAt": 1796270000000, "endedAt": 1796270090000, "elapsedMs": 90000, "steps": 6, "toolCalls": 3, "progress": null },
  "timeline": [], "subagents": [], "background": [], "quotas": [],
  "questions": [ { "id": "q1", "question": "要不要把旧接口一起删掉？", "urgency": "normal", "askedAt": "2026-12-03T00:00:00Z" } ],
  "polling": { "activeMs": 1000, "idleMs": 5000 }, "generatedAt": 1796270200000 }"#;

/// 本机还没有任何 Harness 会话：顶层 sessionId、orb.since、task.startedAt / endedAt、额度的 used / limit / pct 都为 null。
const LIVE_KERNEL_IDLE_JSON: &str = r#"{ "sessionId": null, "source": null, "parentSessionId": null, "active": false,
  "orb": { "mode": "idle", "since": null, "label": "待命" },
  "task": { "title": "", "status": "idle", "headline": "待命", "detail": null, "startedAt": null, "endedAt": null,
            "elapsedMs": 0, "steps": 0, "maxSteps": null, "toolCalls": 0, "progress": null },
  "timeline": [], "subagents": [], "background": [],
  "quotas": [ { "key": "context", "group": "上下文", "label": "上下文", "window": "", "used": null, "limit": null, "pct": null, "level": "ok", "display": "—", "model": null },
              { "key": "cache", "group": "缓存", "label": "前缀缓存", "window": "", "used": null, "limit": null, "pct": null, "level": "ok", "display": "—" } ],
  "questions": [], "polling": { "activeMs": 1000, "idleMs": 5000 }, "generatedAt": 1796270000000 }"#;

/// GET /pricing 的实际形状：表上多了 source / updatedAt / seenModels，行上多了 discountUntil / url；
/// 空表时 notes 里混有内核追加的系统提示。
const PRICING_KERNEL_JSON: &str = r#"{ "currency": "USD", "mode": "standard",
  "models": [ { "group": "DeepSeek", "model": "deepseek-chat", "thinkingTags": ["High"],
                "standard": { "input": 0.27, "cacheRead": 0.07, "cacheWrite": null, "output": 1.1 },
                "discount": null, "discountUntil": "2026-12-31", "url": "https://example.invalid/pricing", "note": "" } ],
  "notes": [], "source": "file", "updatedAt": 1796270000000,
  "seenModels": [ { "model": "glm-4", "provider": "zhipu", "requests": 12, "thinking": ["high"], "priced": false } ] }"#;

#[test]
fn test_22_kernel_live_shapes_quotas_progress_and_polling() {
    let live: LiveResponse = serde_json::from_str(LIVE_KERNEL_RUNNING_JSON).unwrap();
    assert_eq!(live.active, Some(true));
    assert!(live.turn_active());
    assert!(approx(live.poll_interval_secs(true), 1.0, 1e-9));
    assert!(approx(live.poll_interval_secs(false), 5.0, 1e-9));
    let task = live.task.as_ref().expect("task 永远是对象");
    assert_eq!(task.tool_calls, Some(61));
    assert_eq!(task.progress.as_ref().unwrap().ratio(), Some(0.25));

    // 额度：按 group 分组，花费一行并排两颗胶囊；花费类 pct 为 null → 不画底条、文字取 display
    let groups = group_quotas(&live.quotas);
    let names: Vec<&str> = groups.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["上下文", "缓存", "花费"]);
    assert_eq!(groups[2].1.len(), 2, "5h 与本周并排在同一行");
    let spend = &live.quotas[2];
    assert_eq!(quota_ratio(spend), None);
    assert_eq!(quota_text(spend), "$1.23");
    assert_eq!(quota_window(spend), "5h");
    assert_eq!(quota_text(&live.quotas[3]), "$1234.50");
    assert!(quota_tooltip("花费", spend).contains("另有 3 次请求未定价"));
    let ctx_q = &live.quotas[0];
    assert_eq!(quota_text(ctx_q), "45%");
    assert_eq!(quota_window(ctx_q), "占用");
    assert!(
        approx(quota_ratio(ctx_q).unwrap(), 0.4486, 1e-9),
        "pct 即底条填充比例"
    );
    let tip = quota_tooltip("上下文", ctx_q);
    assert!(
        tip.contains("58800 / 131072 token") && tip.contains("deepseek-chat"),
        "{tip}"
    );
    let cache_q = &live.quotas[1];
    assert_eq!(quota_window(cache_q), "命中");
    assert_eq!(
        quota_tone(&cache_q.key, quota_ratio(cache_q), &cache_q.level),
        QuotaTone::Critical
    );
    for q in &live.quotas {
        assert!(check_text_no_tofu_symbols(&quota_tooltip("x", q)));
    }

    // 任务进度：标题取 headline，工具调用取 toolCalls（时间线只有 1 条），徽章给待办完成/总数，带点阵条
    let now_ms = 1_796_270_010_000.0;
    let v = build_progress_view(Some(&live), None, &LocalTurn::default(), now_ms, 1000.0);
    assert_eq!(v.title, "正在执行：read_file 等 2 个");
    assert_eq!(v.sub.as_deref(), Some("整理接口"));
    assert_eq!(v.tool_calls, 61);
    assert_eq!((v.badge.as_str(), v.badge_tone), ("1/4", BadgeTone::Active));
    let dots = v.dots.as_ref().expect("有待办就画点阵条");
    assert!(approx(dots.ratio, 0.25, 1e-9));
    assert!(dots.tooltip.contains("正在：写接口"));
    assert_eq!(v.elapsed_ms, Some(6000.0), "回合进行中按数据年龄外推");

    // 等待用户：active=false → 慢轮询；用时不再外推；副标题是问题原文
    let wait: LiveResponse = serde_json::from_str(LIVE_KERNEL_BREATHING_JSON).unwrap();
    assert!(!wait.turn_active(), "等用户回答时不必每秒轮询");
    let v = build_progress_view(Some(&wait), None, &LocalTurn::default(), now_ms, 120_000.0);
    assert_eq!(v.mode, OrbMode::Breathing);
    assert_eq!(v.title, "等待你的回答");
    assert_eq!(v.sub.as_deref(), Some("要不要把旧接口一起删掉？"));
    assert_eq!(v.elapsed_ms, Some(90_000.0), "回合已结束，用时不随轮询增长");
    assert!(v.dots.is_none());

    // 从没有会话：可空字段全为 null 也能解析；不显示「用时 0:00」，额度显示占位
    let idle: LiveResponse = serde_json::from_str(LIVE_KERNEL_IDLE_JSON).unwrap();
    assert!(idle.session_id.is_none() && idle.orb.since.is_none());
    assert!(!idle.turn_active());
    let v = build_progress_view(Some(&idle), None, &LocalTurn::default(), now_ms, 0.0);
    assert_eq!(v.title, "待命");
    assert_eq!(v.elapsed_ms, None);
    assert_eq!(v.badge, "0");
    assert_eq!(quota_ratio(&idle.quotas[0]), None);
    assert_eq!(quota_text(&idle.quotas[0]), "—");

    // 旧内核没有 active 时仍按状态推断
    let mut legacy = live.clone();
    legacy.active = None;
    assert!(legacy.turn_active());
    // 内核给的轮询间隔异常时夹住
    let mut odd = live.clone();
    odd.polling = Some(LivePolling {
        active_ms: Some(1.0),
        idle_ms: Some(9e9),
    });
    assert!(approx(odd.poll_interval_secs(true), 0.5, 1e-9));
    assert!(approx(odd.poll_interval_secs(false), 60.0, 1e-9));
}

#[test]
fn test_23_pricing_post_body_matches_kernel_whitelist() {
    let table: PricingTable = serde_json::from_str(PRICING_KERNEL_JSON).unwrap();
    // 原样序列化会带上内核拒收的字段（这正是修复前「保存永远 400」的原因）
    let raw = serde_json::to_value(&table).unwrap();
    for k in ["source", "updatedAt", "seenModels"] {
        assert!(raw.get(k).is_some(), "GET 视图里确实有 {k}");
    }
    let mut d = PriceDraft::from_table(&table, false);
    d.rows.push(PriceDraftRow {
        group: "Zhipu".into(),
        model: "glm-4".into(),
        tags: "High".into(),
        prices: ["1".into(), "2".into(), String::new(), String::new()],
        origin: None,
    });
    let body = d.to_table(&table).unwrap().to_post_body();
    let obj = body.as_object().unwrap();
    let allowed = ["currency", "mode", "models", "notes"];
    assert!(obj.keys().all(|k| allowed.contains(&k.as_str())), "{body}");
    assert!(
        obj.get("notes").is_none(),
        "不回传 notes，免得把系统提示落盘"
    );
    assert_eq!(body["mode"], "standard");
    let m0 = &body["models"][0];
    assert_eq!(
        m0["discountUntil"], "2026-12-31",
        "整表替换时保留优惠截止日"
    );
    assert_eq!(m0["url"], "https://example.invalid/pricing");
    assert_eq!(m0["standard"]["input"], 0.27);
    assert_eq!(body["models"][1]["standard"]["output"], 2.0);
    assert_eq!(body["models"][1]["discount"], serde_json::Value::Null);
    // 口径非法时不下发 mode（由内核保留原口径）
    let mut odd = table.clone();
    odd.mode = "weird".into();
    assert!(odd.to_post_body().get("mode").is_none());
}

#[test]
fn test_24_sidebar_pin_defaults_to_window_width_until_user_chooses() {
    use super::sidebar::{default_pinned, AUTO_PIN_MIN_WIDTH};
    assert!(!default_pinned(1360.0), "1360 宽默认收成细栏，不挤对话中栏");
    assert!(default_pinned(AUTO_PIN_MIN_WIDTH) && default_pinned(1920.0));

    let ctx = egui::Context::default();
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    ui.sidebar.poll.next_at = f64::MAX;
    let run = |ui: &mut PowertoolsUi, w: f32, time: f64| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, 900.0))),
            time: Some(time),
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            let _ = ui.show_sidebar(ctx, &chat, 1.0);
            egui::CentralPanel::default().show(ctx, |_| {});
        })
    };
    run(&mut ui, 1360.0, 1.0);
    assert!(!ui.sidebar.pinned);
    run(&mut ui, 1680.0, 1.1);
    assert!(ui.sidebar.pinned, "宽窗默认固定");
    assert_eq!(ui.sidebar.pinned_pref, None, "自适应默认不算用户选择");
    // 用户手动选择后以用户为准，不再随宽度变化
    ui.sidebar.pinned_pref = Some(false);
    run(&mut ui, 1920.0, 1.2);
    assert!(!ui.sidebar.pinned);
    ui.sidebar.pinned_pref = Some(true);
    run(&mut ui, 1100.0, 1.3);
    assert!(ui.sidebar.pinned);
}

#[test]
fn test_25_full_page_url_and_browser_fallback() {
    use super::dashboard::full_page_url;
    assert_eq!(
        full_page_url("http://127.0.0.1:27450", DashTab::Requests).as_deref(),
        Some("http://127.0.0.1:27450/powertools#requests")
    );
    assert_eq!(
        full_page_url("http://localhost:7310/", DashTab::Pricing).as_deref(),
        Some("http://localhost:7310/powertools#pricing")
    );
    // 非回环、带凭据、带空白的地址一律不拼
    for bad in [
        "http://example.com:7310",
        "http://user:pw@127.0.0.1:7310",
        "http://127.0.0.1:7310/?token=x y",
        "https://127.0.0.1:7310",
    ] {
        assert!(full_page_url(bad, DashTab::Overview).is_none(), "{bad}");
    }

    let ctx = egui::Context::default();
    let frame = |ui: &mut PowertoolsUi, time: f64| {
        ctx.run(raw_at(time), |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        })
    };
    let wait_open = |ui: &mut PowertoolsUi, mut time: f64| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while ui.dashboard.opening_full_page() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            time += 0.016;
            frame(ui, time);
        }
        time
    };

    // 打得开：不最大化，给出成功提示
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.opener = |url| {
        assert_eq!(url, "http://127.0.0.1:7310/powertools#overview");
        Ok(())
    };
    ui.dashboard.request_full_page();
    frame(&mut ui, 1.0);
    let t = wait_open(&mut ui, 1.0);
    assert!(!ui.dashboard.opening_full_page());
    assert!(!ui.dashboard.maximized);
    assert_eq!(
        ui.dashboard.page_notice_text(),
        Some("已在浏览器打开完整页")
    );
    let _ = frame(&mut ui, t + 10.0);
    assert!(
        ui.dashboard.page_notice_text().is_none(),
        "提示到期自动消失"
    );

    // 打不开：退回应用内最大化，并说明原因
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.opener = |_| Err("没有默认浏览器".into());
    ui.dashboard.request_full_page();
    frame(&mut ui, 1.0);
    wait_open(&mut ui, 1.0);
    assert!(ui.dashboard.maximized, "打不开浏览器时应用内铺满");
    assert!(ui
        .dashboard
        .page_notice_text()
        .unwrap()
        .contains("没有默认浏览器"));
    assert!(check_text_no_tofu_symbols(
        ui.dashboard.page_notice_text().unwrap()
    ));
}

#[test]
fn test_26_heat_levels_cost_metric_and_kpi_counts() {
    use super::dashboard::{heat_levels, kpi_ok_error, HeatMetric};
    let cells = vec![
        HeatCell {
            date: "2026-12-01".into(),
            requests: 4,
            tokens: 1000,
            level: Some(4),
            cost_usd: None,
        },
        HeatCell {
            date: "2026-12-02".into(),
            requests: 1,
            tokens: 4000,
            level: Some(1),
            cost_usd: Some(2.0),
        },
        HeatCell {
            date: "2026-12-03".into(),
            requests: 2,
            tokens: 0,
            level: Some(2),
            cost_usd: Some(0.5),
        },
    ];
    let slots: Vec<Option<&HeatCell>> = cells.iter().map(Some).collect();
    assert_eq!(heat_levels(&slots, HeatMetric::Requests), vec![4, 1, 2]);
    assert_eq!(heat_levels(&slots, HeatMetric::Tokens), vec![1, 4, 0]);
    assert_eq!(
        heat_levels(&slots, HeatMetric::Cost),
        vec![0, 4, 1],
        "未定价的日子画空格"
    );
    // 费用 / Token 全为 0：一片空格，不借请求数的档位
    let unpriced: Vec<HeatCell> = cells
        .iter()
        .cloned()
        .map(|mut c| {
            c.cost_usd = None;
            c.tokens = 0;
            c
        })
        .collect();
    let s2: Vec<Option<&HeatCell>> = unpriced.iter().map(Some).collect();
    assert_eq!(heat_levels(&s2, HeatMetric::Cost), vec![0, 0, 0]);
    assert_eq!(heat_levels(&s2, HeatMetric::Tokens), vec![0, 0, 0]);
    // 旧内核只给 level：请求指标兜底用它
    let legacy: Vec<HeatCell> = cells
        .iter()
        .cloned()
        .map(|mut c| {
            c.requests = 0;
            c
        })
        .collect();
    let s3: Vec<Option<&HeatCell>> = legacy.iter().map(Some).collect();
    assert_eq!(heat_levels(&s3, HeatMetric::Requests), vec![4, 1, 2]);

    // 成功 / 错误数：优先 requests KPI 的附加字段（健康轨只含前 8 个模型）
    let mut ov = sample_overview();
    assert_eq!(kpi_ok_error(&ov), (5, 1), "旧形状退回健康轨加总");
    let req = ov.kpis.iter_mut().find(|k| k.key == "requests").unwrap();
    req.ok = Some(140);
    req.error = Some(9);
    assert_eq!(kpi_ok_error(&ov), (140, 9));

    // 附加 KPI 字段：cost 的 priced / avgUsd，tokens 的 input / output / cacheRead
    let cost: KpiItem = serde_json::from_str(
        r#"{"key":"cost","value":0.06,"display":"$0.06","unpriced":12,"priced":28,"avgUsd":0.002143}"#,
    )
    .unwrap();
    assert_eq!((cost.priced, cost.unpriced), (Some(28), Some(12)));
    assert_eq!(cost.avg_usd, Some(0.002143));
    let tok: KpiItem = serde_json::from_str(
        r#"{"key":"tokens","value":638400,"input":614400,"output":24000,"cacheRead":400000,"cacheWrite":0}"#,
    )
    .unwrap();
    assert_eq!(
        (tok.input, tok.output, tok.cache_read),
        (Some(614400), Some(24000), Some(400000))
    );
}

#[test]
fn test_27_cache_quota_drills_into_session_cache_drops() {
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open_cache_drops(Some(" sess-k1 "));
    assert!(ui.dashboard.open && ui.dashboard.tab == DashTab::Requests);
    let q = ui.dashboard.events_query();
    assert_eq!(q.session_id, "sess-k1");
    assert!(q.cache_drop);
    assert!(q
        .to_query_string()
        .starts_with("sessionId=sess-k1&cacheDrop=1&limit=50"));
    // 无头渲染：带会话筛选与骤降筛选的请求事件页正常出图
    let ctx = egui::Context::default();
    ui.dashboard.events.data = Some(sample_events());
    ui.dashboard.events.fetched_at = Some(1.0);
    let out = ctx.run(raw_at(1.0), |ctx| {
        egui::CentralPanel::default().show(ctx, |_| {});
        ui.show_dashboard(ctx);
    });
    assert!(!out.shapes.is_empty());
}

fn repaint_delay(out: &egui::FullOutput) -> Duration {
    out.viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

#[test]
fn test_28_idle_has_no_polling_or_continuous_repaint() {
    // ① 不在 Chat 工作台（主程序不挂侧栏）、仪表盘关着：不发请求、不请求重绘
    let ctx = egui::Context::default();
    let mut ui = PowertoolsUi::offline();
    let mut time = 1.0;
    let mut last = None;
    for _ in 0..5 {
        time += 0.5;
        last = Some(ctx.run(raw_at(time), |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        }));
    }
    assert_eq!(repaint_delay(&last.unwrap()), Duration::MAX, "零重绘");
    assert_eq!(ui.next_seq, 0, "零请求");

    // ② Chat 工作台、窄窗默认收成细栏、球已停帧、live 刚取到：只在下次轮询时醒一次，不连续重绘
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    let idle: LiveResponse = serde_json::from_str(LIVE_KERNEL_IDLE_JSON).unwrap();
    let mut out = None;
    for i in 0..8 {
        time += 0.2;
        if i == 0 {
            // 首帧发出请求后，用真实形状的空闲回包顶替离线回包
            out = Some(ctx.run(raw_at(time), |ctx| {
                let _ = ui.show_sidebar(ctx, &chat, 1.0);
                egui::CentralPanel::default().show(ctx, |_| {});
            }));
            while ui.client.try_recv().is_some() {}
            let seq = ui.sidebar.live_seq_for_test();
            ui.sidebar.accept_live(seq, Ok(idle.clone()), time);
            continue;
        }
        out = Some(ctx.run(raw_at(time), |ctx| {
            let _ = ui.show_sidebar(ctx, &chat, 1.0);
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        }));
    }
    assert!(!ui.sidebar.pinned, "1360 宽默认细栏");
    assert!(ui.sidebar.orb().is_settled());
    let d = repaint_delay(&out.unwrap());
    assert!(
        d >= Duration::from_millis(3000),
        "空闲时只为 5 秒一次的轮询醒来，不能持续重绘：{d:?}"
    );
    assert_eq!(ui.next_seq, 1, "5 秒内不重复轮询");
}

// ═════════════════════════════════════════════════════════════════════════════
// 第二轮复核：导航行统一、健康轨 mixed、Token 空值、最小化停帧、偏好合并写
// ═════════════════════════════════════════════════════════════════════════════

/// 一帧侧栏（可带输入事件），返回本帧交给主程序的导航。
fn sidebar_frame(
    ctx: &egui::Context,
    ui: &mut PowertoolsUi,
    chat: &ChatPanelState,
    time: &mut f64,
    raw: egui::RawInput,
) -> (Option<PowertoolsNav>, egui::FullOutput) {
    *time += 0.016;
    let mut raw = raw;
    raw.time = Some(*time);
    let mut nav = None;
    let out = ctx.run(raw, |ctx| {
        if let Some(n) = ui.show_sidebar(ctx, chat, 1.0) {
            nav = Some(n);
        }
        egui::CentralPanel::default().show(ctx, |_| {});
    });
    (nav, out)
}

/// 在 `pos` 处完整点一下（移入、按下、抬起三帧），返回期间交给主程序的导航。
fn sidebar_click(
    ctx: &egui::Context,
    ui: &mut PowertoolsUi,
    chat: &ChatPanelState,
    time: &mut f64,
    screen: Rect,
    pos: Pos2,
) -> Option<PowertoolsNav> {
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut nav = None;
    for ev in [egui::Event::PointerMoved(pos), press(true), press(false)] {
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            events: vec![ev],
            ..Default::default()
        };
        nav = nav.or(sidebar_frame(ctx, ui, chat, time, raw).0);
    }
    nav
}

/// 渲染仪表盘直到浮窗完全显示：egui 的窗口首帧只做尺寸测量不出图、随后淡入，
/// 所以隔 1 秒跑几帧，取最后一帧（颜色不再被淡入透明度稀释）。
fn dashboard_settled_frame(ui: &mut PowertoolsUi, screen: Rect) -> egui::FullOutput {
    let ctx = egui::Context::default();
    let mut out = None;
    for i in 0..4 {
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(1.0 + i as f64),
            ..Default::default()
        };
        out = Some(ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        }));
    }
    out.unwrap()
}

/// 同一个 egui 上下文里连续渲染仪表盘，可以按文字找到控件并真点一下。
struct DashHarness {
    ctx: egui::Context,
    time: f64,
    screen: Rect,
}

impl DashHarness {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 1.0,
            screen: Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0)),
        }
    }

    fn frame(
        &mut self,
        ui: &mut PowertoolsUi,
        dt: f64,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        self.time += dt;
        let raw = egui::RawInput {
            screen_rect: Some(self.screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        })
    }

    /// 等浮窗淡入完成后，找到文字正好是 `label` 的控件并点它；找不到返回 false。
    fn click_text(&mut self, ui: &mut PowertoolsUi, label: &str) -> bool {
        let mut out = self.frame(ui, 1.0, vec![]);
        for _ in 0..2 {
            out = self.frame(ui, 1.0, vec![]);
        }
        let Some(pos) = find_text(&out, label) else {
            return false;
        };
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(ui, 0.016, vec![egui::Event::PointerMoved(pos)]);
        self.frame(ui, 0.016, vec![press(true)]);
        self.frame(ui, 0.016, vec![press(false)]);
        true
    }
}

/// 找到文字为 `label` 的文本形状，返回其中心点。
fn find_text(out: &egui::FullOutput, label: &str) -> Option<Pos2> {
    fn walk(s: &egui::Shape, label: &str) -> Option<Pos2> {
        match s {
            egui::Shape::Vec(v) => v.iter().find_map(|x| walk(x, label)),
            egui::Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        }
    }
    out.shapes.iter().find_map(|cs| walk(&cs.shape, label))
}

/// 递归收集一帧里所有矩形的填充色与文字。
fn collect_shapes(out: &egui::FullOutput) -> (Vec<Color32>, Vec<String>) {
    fn walk(s: &egui::Shape, fills: &mut Vec<Color32>, texts: &mut Vec<String>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, fills, texts)),
            egui::Shape::Rect(r) => fills.push(r.fill),
            egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
            _ => {}
        }
    }
    let (mut fills, mut texts) = (Vec::new(), Vec::new());
    for cs in &out.shapes {
        walk(&cs.shape, &mut fills, &mut texts);
    }
    (fills, texts)
}

#[test]
fn test_29_nav_rows_unified_and_settings_switches_workbench() {
    use super::sidebar::{nav_rows_spec, SidebarAction};
    // R2 约定第 3 条：两端统一为这四行
    let spec = nav_rows_spec();
    let labels: Vec<&str> = spec.iter().map(|r| r.1).collect();
    assert_eq!(labels, vec!["仪表盘", "请求事件", "价格", "设置"]);
    assert_eq!(spec[0].3, SidebarAction::OpenDashboard(DashTab::Overview));
    assert_eq!(spec[1].3, SidebarAction::OpenDashboard(DashTab::Requests));
    assert_eq!(spec[2].3, SidebarAction::OpenDashboard(DashTab::Pricing));
    assert_eq!(spec[3].3, SidebarAction::OpenSettings);
    assert!(spec[3].2 && !spec[0].2, "只有离开对话台的「设置」带箭头");
    for (_, label, _, _) in &spec {
        assert!(POWERTOOLS_UI_LABELS.contains(label) && check_text_no_tofu_symbols(label));
    }
    assert!(
        !POWERTOOLS_UI_LABELS.contains(&"插件"),
        "旧的「插件」行已移除"
    );

    // 路由：「设置」交给主程序、不开仪表盘；其余三行就地打开仪表盘对应页签
    let ctx = egui::Context::default();
    let mut ui = PowertoolsUi::offline();
    assert_eq!(
        ui.route(SidebarAction::OpenSettings, &ctx),
        Some(PowertoolsNav::Settings)
    );
    assert!(!ui.dashboard.open);

    // 无头真点击：先渲染一帧拿到导航行的位置，再逐行点
    let chat = ChatPanelState::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
    let mut ui = PowertoolsUi::offline();
    ui.sidebar.poll.next_at = f64::MAX;
    ui.sidebar.pinned_pref = Some(true);
    let mut time = 1.0;
    let raw = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    sidebar_frame(&ctx, &mut ui, &chat, &mut time, raw);
    let row = |i: usize| {
        ctx.read_response(egui::Id::new(("pt_overview_nav", i)))
            .map(|r| r.rect)
            .expect("导航行已渲染")
    };
    let rows: Vec<Rect> = (0..4).map(row).collect();
    assert!(
        rows.windows(2)
            .all(|w| (w[1].top() - w[0].top() - 33.0).abs() < 0.5),
        "行距 33px"
    );
    assert!(
        rows.iter().all(|r| (r.height() - 32.0).abs() < 0.5),
        "行高 32px"
    );

    let nav = sidebar_click(&ctx, &mut ui, &chat, &mut time, screen, rows[3].center());
    assert_eq!(
        nav,
        Some(PowertoolsNav::Settings),
        "点「设置」切到设置工作台"
    );
    assert!(!ui.dashboard.open, "点「设置」不打开仪表盘");

    let nav = sidebar_click(&ctx, &mut ui, &chat, &mut time, screen, rows[1].center());
    assert_eq!(nav, None);
    assert!(ui.dashboard.open && ui.dashboard.tab == DashTab::Requests);
    ui.dashboard.open = false;
    let nav = sidebar_click(&ctx, &mut ui, &chat, &mut time, screen, rows[2].center());
    assert_eq!(nav, None);
    assert!(ui.dashboard.open && ui.dashboard.tab == DashTab::Pricing);
    ui.dashboard.open = false;
    sidebar_click(&ctx, &mut ui, &chat, &mut time, screen, rows[0].center());
    assert!(ui.dashboard.open && ui.dashboard.tab == DashTab::Overview);
}

/// R2 内核的健康轨形状：同一个模型里 ok / mixed / error / empty 各一桶，外加一桶上一版内核
/// 「有错也有成功就给 mixed」的错误过半桶。
const OVERVIEW_HEALTH_R2_JSON: &str = r#"{ "range": "24h", "kpis": [],
  "health": [ { "model": "deepseek-chat", "provider": "deepseek", "okRatio": 0.7,
    "buckets": [ { "start": 1, "ok": 5, "error": 0, "state": "ok" },
                 { "start": 2, "ok": 9, "error": 1, "state": "mixed" },
                 { "start": 3, "ok": 1, "error": 3, "state": "error" },
                 { "start": 4, "ok": 0, "error": 0, "state": "empty" },
                 { "start": 5, "ok": 1, "error": 9, "state": "mixed" } ] } ] }"#;

#[test]
fn test_30_health_mixed_bucket_paints_warning() {
    use super::dashboard::bucket_color;
    let t = &ONYX_DARK;
    let ok = bucket_color(t, BucketTone::Ok);
    let mixed = bucket_color(t, BucketTone::Mixed);
    let err = bucket_color(t, BucketTone::Error);
    // 半透明色是 gamma 空间预乘的：按 CSS 合成模型还原直通色再比色相
    let [r, g, b, a] = css_unmultiply(mixed);
    assert!(
        (r - 245.0).abs() <= 2.0 && (g - 158.0).abs() <= 2.0 && (b - 11.0).abs() <= 2.0,
        "mixed 用 --warning #F59E0B：{mixed:?}"
    );
    assert!((a - 0.75).abs() < 0.01);
    assert_eq!(mixed.a(), ok.a(), "透明度与成功格相同");
    assert!(rgb_close(err, 0xEF4444, 0) && err.a() == 255);

    let ov: OverviewResponse = serde_json::from_str(OVERVIEW_HEALTH_R2_JSON).unwrap();
    let tones: Vec<BucketTone> = ov.health[0]
        .buckets
        .iter()
        .map(|b| bucket_tone(&b.state, b.ok, b.error))
        .collect();
    assert_eq!(
        tones,
        vec![
            BucketTone::Ok,
            BucketTone::Mixed,
            BucketTone::Error,
            BucketTone::Empty,
            BucketTone::Error
        ],
        "最后一桶是上一版内核的 mixed，错误过半按 error 画"
    );

    // 真渲染：概览页的健康轨里画出了 warning 格，且只有一格
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Overview;
    ui.dashboard.range = RangeKey::H24;
    ui.dashboard.overview_range = Some(RangeKey::H24);
    ui.dashboard.overview.data = Some(ov);
    ui.dashboard.overview.fetched_at = Some(1.0);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 1600.0));
    let out = dashboard_settled_frame(&mut ui, screen);
    let (fills, _) = collect_shapes(&out);
    // 兼容动态四界主题（onyx() 实时跟随 ThemeId）及并行测试环境：至少有一套活跃主题色槽精确匹配 1 mixed / 2 error / 1 ok
    let matched_any_theme = crate::theme::ThemeId::ALL.iter().any(|&tid| {
        let tt = crate::onyx::onyx_for(tid);
        let t_ok = bucket_color(&tt, BucketTone::Ok);
        let t_mixed = bucket_color(&tt, BucketTone::Mixed);
        let t_err = bucket_color(&tt, BucketTone::Error);
        fills.iter().filter(|c| **c == t_mixed).count() == 1
            && fills.iter().filter(|c| **c == t_err).count() == 2
            && fills.iter().filter(|c| **c == t_ok).count() == 1
    });
    assert!(
        matched_any_theme,
        "健康轨真渲染必须精确画出 1 格 mixed (warning)、2 格 error、1 格 ok"
    );
}

#[test]
fn test_31_events_null_tokens_show_placeholder_not_zero() {
    use super::dashboard::token_cell;
    let t = &ONYX_DARK;
    assert_eq!(token_cell(None, t), ("--".to_string(), t.muted_foreground));
    assert_eq!(token_cell(Some(0), t).0, "0", "真的是 0 就显示 0");
    assert_eq!(token_cell(Some(4110), t).0, "4.11K");

    // 内核形状：报错请求四个用量全是 null；其余列有值
    let ev: EventsResponse = serde_json::from_str(
        r#"{ "items": [ { "id": "e1", "ts": 1796271751000, "source": "harness", "model": "deepseek-chat",
             "status": "error", "httpStatus": 429, "error": "rate limited",
             "inputTokens": null, "outputTokens": null, "cacheReadTokens": null, "cacheWriteTokens": null,
             "cacheHitRatio": 0.5, "latencyMs": 300, "durationMs": 900, "tokensPerSec": 10, "costUsd": 0.5 } ] }"#,
    )
    .unwrap();
    let it = &ev.items[0];
    assert!(it.input_tokens.is_none() && it.output_tokens.is_none());
    assert!(it.cache_read_tokens.is_none() && it.cache_write_tokens.is_none());

    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Requests;
    ui.dashboard.events.data = Some(ev);
    // 远未过期：多帧渲染期间不触发自动刷新（离线客户端的回包会把数据换成错误态）
    ui.dashboard.events.fetched_at = Some(1e9);
    let out = dashboard_settled_frame(
        &mut ui,
        Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0)),
    );
    let (_, texts) = collect_shapes(&out);
    assert_eq!(
        texts.iter().filter(|s| s.as_str() == "--").count(),
        3,
        "输入 / 缓存读取 / 输出三列显示占位：{texts:?}"
    );
    assert!(
        !texts.iter().any(|s| s == "0"),
        "不能把 null 画成 0：{texts:?}"
    );
}

#[test]
fn test_32_minimized_window_pauses_polling_and_orb() {
    let ctx = egui::Context::default();
    let chat = ChatPanelState::default();
    let mut ui = PowertoolsUi::offline();
    let mut live: LiveResponse = serde_json::from_str(LIVE_KERNEL_BREATHING_JSON).unwrap();
    live.active = Some(false);
    ui.sidebar.live = Some(live);
    ui.sidebar.pinned_pref = Some(false); // 细栏：迷你球常显
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0));
    let raw = |minimized: bool| {
        let mut raw = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        if let Some(v) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
            v.minimized = Some(minimized);
        }
        raw
    };
    let mut time = 1.0;
    let before = ui.sidebar.orb().particles().to_vec();
    let mut last = None;
    for _ in 0..12 {
        last = Some(sidebar_frame(&ctx, &mut ui, &chat, &mut time, raw(true)).1);
    }
    assert_eq!(ui.next_seq, 0, "最小化时不轮询 live");
    assert_eq!(before, ui.sidebar.orb().particles(), "最小化时不推进状态球");
    assert_eq!(
        repaint_delay(&last.unwrap()),
        Duration::MAX,
        "最小化时不排重绘"
    );

    // 还原：下一帧立即补取 live，等待确认的呼吸动画恢复 30fps
    let (_, out) = sidebar_frame(&ctx, &mut ui, &chat, &mut time, raw(false));
    assert_eq!(ui.next_seq, 1, "还原后立即补取");
    assert!(repaint_delay(&out) <= Duration::from_millis(40));
}

#[test]
fn test_33_prefs_merge_keeps_unknown_powertools_subkeys() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("as-pt-prefs2-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("desktop-prefs.json"),
        r#"{"theme":"deepseek-whale","notify":{"volume":0.3},"powertools":{"futureKey":42,"range":"24h"}}"#,
    )
    .unwrap();
    let mut ui = PowertoolsUi::new("http://127.0.0.1:9", None, &dir);
    assert_eq!(ui.dashboard.range, RangeKey::H24);
    ui.dashboard.range = RangeKey::D30;
    ui.dashboard.prefs_dirty = true;
    ui.save_prefs_if_dirty();
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("desktop-prefs.json")).unwrap())
            .unwrap();
    assert_eq!(raw["theme"], "deepseek-whale");
    assert_eq!(raw["notify"]["volume"], 0.3, "其他模块的键不受影响");
    assert_eq!(raw["powertools"]["futureKey"], 42, "本版本不认识的子键保留");
    assert_eq!(raw["powertools"]["range"], "30d");
    assert!(raw["powertools"].get("sidebarPinned").is_none());
    assert!(
        !dir.join("desktop-prefs.json.pt.tmp").exists(),
        "临时文件已换名"
    );
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_34_pricing_promo_tag_shows_discount_until() {
    let mut table: PricingTable = serde_json::from_str(PRICING_KERNEL_JSON).unwrap();
    assert_eq!(
        table.models[0].discount_until_md().as_deref(),
        Some("12/31")
    );
    let mut bad = table.models[0].clone();
    for v in ["2026/12/31", "", "2026-13-01", "26-12-31"] {
        bad.extra
            .insert("discountUntil".into(), serde_json::Value::String(v.into()));
        assert_eq!(bad.discount_until_md(), None, "{v}");
    }
    // 优惠口径 + 命中优惠价：价格页画出「API 优惠至 12/31」
    table.mode = "discount".into();
    table.models[0].discount = Some(PriceSet {
        input: Some(0.135),
        ..Default::default()
    });
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Pricing;
    ui.dashboard.pricing.data = Some(table);
    ui.dashboard.pricing.fetched_at = Some(1e9);
    let out = dashboard_settled_frame(
        &mut ui,
        Rect::from_min_size(Pos2::ZERO, vec2(1360.0, 860.0)),
    );
    let (_, texts) = collect_shapes(&out);
    assert!(texts.iter().any(|s| s == "API 优惠至 12/31"), "{texts:?}");
}

#[test]
fn test_35_pricing_adds_seen_unpriced_models_in_one_click() {
    let table: PricingTable = serde_json::from_str(PRICING_KERNEL_JSON).unwrap();
    let seen = table.unpriced_seen();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].model.as_str(), seen[0].requests), ("glm-4", 12));

    // 已定价的、空名的、旧内核没有 seenModels 的都不算
    let mut t2 = table.clone();
    t2.extra.insert(
        "seenModels".into(),
        serde_json::json!([
            { "model": "deepseek-chat", "requests": 40, "thinking": [], "priced": true },
            { "model": " ", "requests": 1, "priced": false },
            { "model": "GLM-4", "requests": 3, "thinking": ["high", "off", "max"], "priced": false },
            7
        ]),
    );
    assert_eq!(t2.unpriced_seen().len(), 1);
    assert!(sample_pricing().unpriced_seen().is_empty());

    // 加进草稿：标准价口径，原有行保留，思考深度首字母大写，忽略大小写去重
    let mut d = PriceDraft::with_seen(&t2);
    assert!(!d.discount);
    let models: Vec<&str> = d.rows.iter().map(|r| r.model.as_str()).collect();
    assert_eq!(models, vec!["deepseek-chat", "GLM-4"]);
    assert_eq!(d.rows[1].tags, "High, Max");
    assert_eq!(d.rows[1].origin, None);
    assert_eq!(d.append_seen(&t2.unpriced_seen()), 0, "再加一次不重复");
    d.rows[1].prices = ["1".into(), "2".into(), String::new(), String::new()];
    let body = d.to_table(&t2).unwrap().to_post_body();
    assert_eq!(body["models"][1]["model"], "GLM-4");
    assert_eq!(
        body["models"][1]["thinkingTags"],
        serde_json::json!(["High", "Max"])
    );
    assert!(body.get("seenModels").is_none());

    // 无头真点击：空表 + 有已用模型 → 「从已用的 1 个模型开始填写」→ 草稿里就是 glm-4
    let mut empty = table.clone();
    empty.models.clear();
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Pricing;
    ui.dashboard.pricing.data = Some(empty);
    ui.dashboard.pricing.fetched_at = Some(1e9);
    let mut h = DashHarness::new();
    assert!(h.click_text(&mut ui, "从已用的 1 个模型开始填写"));
    let draft = ui.dashboard.draft.as_ref().expect("点了就进编辑态");
    assert_eq!(draft.rows.len(), 1);
    assert_eq!(
        (draft.rows[0].model.as_str(), draft.rows[0].tags.as_str()),
        ("glm-4", "High")
    );

    // 非空表：提示行 + 「加入价格表并填写」
    let mut ui = PowertoolsUi::offline();
    ui.dashboard.open = true;
    ui.dashboard.tab = DashTab::Pricing;
    ui.dashboard.pricing.data = Some(table);
    ui.dashboard.pricing.fetched_at = Some(1e9);
    let mut h = DashHarness::new();
    let out = h.frame(&mut ui, 1.0, vec![]);
    let out2 = h.frame(&mut ui, 1.0, vec![]);
    let (_, texts) = collect_shapes(&out2);
    drop(out);
    assert!(
        texts
            .iter()
            .any(|s| s == "有请求但还没定价：glm-4（12 次）"),
        "{texts:?}"
    );
    assert!(h.click_text(&mut ui, "加入价格表并填写"));
    let models: Vec<String> = ui
        .dashboard
        .draft
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| r.model.clone())
        .collect();
    assert_eq!(models, vec!["deepseek-chat", "glm-4"]);
}

// ═════════════════════════════════════════════════════════════════════════════
// 16. 真内核联调（默认忽略）：在隔离环境里起集成分支内核后手动运行
//     AS_PT_FIXTURE_DIR=<录下的响应目录> cargo test ... -- --ignored real_kernel
//     AS_PT_BASE_URL=http://127.0.0.1:27450 AS_PT_TOKEN=<隔离数据目录里的测试令牌>
//     录到的响应不入库；这里只放解析与断言逻辑。
// ═════════════════════════════════════════════════════════════════════════════

fn fixture(dir: &std::path::Path, name: &str) -> Option<(StatusCode, Vec<u8>)> {
    let body = std::fs::read(dir.join(format!("{name}.body"))).ok()?;
    let code: u16 = std::fs::read_to_string(dir.join(format!("{name}.status")))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some((StatusCode::from_u16(code).ok()?, body))
}

#[test]
#[ignore = "需要先在隔离环境里录真内核响应，设置 AS_PT_FIXTURE_DIR"]
fn real_kernel_recorded_fixtures_parse() {
    let root =
        std::path::PathBuf::from(std::env::var("AS_PT_FIXTURE_DIR").expect("AS_PT_FIXTURE_DIR"));
    let mut checked = 0;
    for entry in std::fs::read_dir(&root).unwrap() {
        let dir = entry.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        let tag = dir.file_name().unwrap().to_string_lossy().to_string();
        for range in ["overview-24h", "overview-7d", "overview-30d"] {
            let (st, body) = fixture(&dir, range).expect(range);
            let ov: OverviewResponse = classify_response(st, &body).expect(range);
            assert_eq!(ov.heatmap.cells.len(), 371, "{tag}/{range}");
            assert_eq!(ov.kpis.len(), 3);
            let req = ov.kpi("requests").unwrap();
            assert!(
                req.ok.is_some() && req.error.is_some(),
                "{tag}: 附加 ok/error"
            );
            let tok = ov.kpi("tokens").unwrap();
            assert!(tok.input.is_some() && tok.output.is_some() && tok.cache_read.is_some());
            let cost_k = ov.kpi("cost").unwrap();
            assert!(cost_k.priced.is_some() && cost_k.unpriced.is_some());
            let cost = ov.kpi("cost").unwrap();
            if cost.value.is_none() {
                assert_eq!(cost.display.as_deref(), Some("未定价"));
            }
            // 有已定价的花费，热力图就一定带 costUsd（「费用」页可用）；全未定价时整列为 null
            let has_cost = ov.heatmap.cells.iter().any(|c| c.cost_usd.is_some());
            if cost.value.unwrap_or(0.0) > 0.0 {
                assert!(has_cost, "{tag}/{range}");
            }
            if cost.priced == Some(0) && cost.unpriced.unwrap_or(0) > 0 && range == "overview-30d" {
                assert!(!has_cost, "{tag}: 全未定价时 costUsd 为 null");
            }
            // 健康轨按 R2 约定上色：错误占比 >= 0.5 画 error、低于 0.5 画 mixed（新旧内核都成立）
            for row in &ov.health {
                for b in &row.buckets {
                    let tone = bucket_tone(&b.state, b.ok, b.error);
                    if b.error > 0 && b.error * 2 >= b.ok + b.error {
                        assert_eq!(tone, BucketTone::Error, "{tag}/{range}: {b:?}");
                    } else if b.error > 0 {
                        assert_eq!(tone, BucketTone::Mixed, "{tag}/{range}: {b:?}");
                    }
                }
            }
            checked += 1;
        }
        let (st, body) = fixture(&dir, "overview-badrange").unwrap();
        assert!(matches!(
            classify_response::<OverviewResponse>(st, &body),
            Err(FetchError::Http { status: 400, .. })
        ));
        for name in [
            "events",
            "events-page1",
            "events-error",
            "events-cachedrop",
            "events-session",
            "events-session-drop",
        ] {
            let (st, body) = fixture(&dir, name).expect(name);
            let ev: EventsResponse = classify_response(st, &body).expect(name);
            if name.contains("cachedrop") || name.ends_with("-drop") {
                assert!(ev.items.iter().all(|e| e.cache_drop), "{tag}/{name}");
            }
            if name.contains("session") {
                assert!(ev.items.iter().all(|e| e.session_id == "sess-fixture-a"));
            }
            if name == "events-error" {
                assert!(ev.items.iter().all(|e| e.status == "error"));
                // 报错请求没有用量：四个 Token 字段保留为空，表格显示「--」而不是 0
                for e in ev.items.iter().filter(|e| e.http_status == Some(429)) {
                    assert!(
                        e.input_tokens.is_none() && e.output_tokens.is_none(),
                        "{e:?}"
                    );
                    let t = &ONYX_DARK;
                    assert_eq!(super::dashboard::token_cell(e.input_tokens, t).0, "--");
                }
            }
            checked += 1;
        }
        if let Some((st, body)) = fixture(&dir, "events-page2") {
            let (st1, body1) = fixture(&dir, "events-page1").unwrap();
            let p1: EventsResponse = classify_response(st1, &body1).unwrap();
            let p2: EventsResponse = classify_response(st, &body).unwrap();
            assert!(p1.next_before.is_some());
            assert!(
                p1.items
                    .iter()
                    .all(|a| p2.items.iter().all(|b| a.id != b.id)),
                "翻页不重复"
            );
        }
        let (st, body) = fixture(&dir, "events-badlimit").unwrap();
        assert!(matches!(
            classify_response::<EventsResponse>(st, &body),
            Err(FetchError::Http { status: 400, .. })
        ));
        let (st, body) = fixture(&dir, "pricing").unwrap();
        let pr: PricingTable = classify_response(st, &body).unwrap();
        let post = pr.to_post_body();
        assert!(post.get("seenModels").is_none() && post.get("source").is_none());
        for name in ["live", "live-session", "live-unknown"] {
            let (st, body) = fixture(&dir, name).expect(name);
            let live: LiveResponse = classify_response(st, &body).expect(name);
            assert!(live.task.is_some(), "{tag}/{name}: task 永远是对象");
            assert!(live.active.is_some() && live.polling.is_some());
            for (g, items) in group_quotas(&live.quotas) {
                assert!(!g.is_empty() && !items.is_empty());
                for q in items {
                    assert!(q.display.is_some(), "{tag}/{name}: 额度都带 display");
                    assert!(!quota_text(q).is_empty());
                    if q.key.starts_with("spend") {
                        assert_eq!(quota_ratio(q), None);
                        assert!(quota_text(q).starts_with('$'));
                    }
                }
            }
            let v = build_progress_view(Some(&live), None, &LocalTurn::default(), 0.0, 0.0);
            assert!(!v.title.is_empty());
            checked += 1;
        }
        let (st, body) = fixture(&dir, "unknown-route").unwrap();
        assert_eq!(
            classify_response::<LiveResponse>(st, &body).unwrap_err(),
            FetchError::Unsupported,
            "404 归为接口不存在"
        );
        let (st, body) = fixture(&dir, "pricing-post-noauth").unwrap();
        assert!(matches!(
            classify_response::<PricingTable>(st, &body),
            Err(FetchError::Http { status: 401, .. })
        ));
        eprintln!("{tag}: ok");
    }
    assert!(checked > 0, "目录里没有录到的响应");
}

/// 真内核端到端：真的 `PowertoolsUi`（后台运行时 + 侧栏 + 仪表盘）无头跑帧，直到 live 与三页数据都取到，
/// 再检查实际绘制：报错行的 Token 列画成「--」。
#[test]
#[ignore = "需要在隔离环境里起真内核并写入 sess-fixture-a 的请求记录，设置 AS_PT_BASE_URL"]
fn real_kernel_headless_ui_end_to_end() {
    let base = std::env::var("AS_PT_BASE_URL").expect("AS_PT_BASE_URL");
    let token = std::env::var("AS_PT_TOKEN").ok();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("as-pt-e2e-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut ui = PowertoolsUi::new(&base, token, &dir);
    let mut chat = ChatPanelState::default();
    chat.selected_session_id = Some("sess-fixture-a".into());
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
    let mut time = 1.0;
    let mut run = |ui: &mut PowertoolsUi, dt: f64| {
        time += dt;
        let raw = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            let _ = ui.show_sidebar(ctx, &chat, 1.0);
            egui::CentralPanel::default().show(ctx, |_| {});
            ui.show_dashboard(ctx);
        })
    };
    fn wait_until(
        ui: &mut PowertoolsUi,
        run: &mut impl FnMut(&mut PowertoolsUi, f64) -> egui::FullOutput,
        what: &str,
        done: impl Fn(&PowertoolsUi) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(ui) {
            assert!(Instant::now() < deadline, "等 {what} 超时");
            std::thread::sleep(Duration::from_millis(20));
            run(ui, 0.05);
        }
    }

    ui.dashboard.open_tab(DashTab::Overview);
    wait_until(&mut ui, &mut run, "live + overview", |ui| {
        ui.sidebar.live.is_some() && ui.dashboard.overview.data.is_some()
    });
    assert!(ui.sidebar.live_error.is_none() && ui.dashboard.overview.error.is_none());
    let live = ui.sidebar.live.clone().unwrap();
    assert_eq!(live.session_id.as_deref(), Some("sess-fixture-a"));
    assert!(group_quotas(&live.quotas)
        .iter()
        .any(|(g, _)| g == "上下文"));
    let ov = ui.dashboard.overview.data.clone().unwrap();
    assert_eq!(ov.heatmap.cells.len(), 371);

    ui.dashboard.open_tab(DashTab::Requests);
    wait_until(&mut ui, &mut run, "events", |ui| {
        ui.dashboard.events.data.is_some()
    });
    let events = ui.dashboard.events.data.clone().unwrap();
    assert!(
        events.items.iter().any(|e| e.input_tokens.is_none()),
        "夹具里有报错行"
    );
    let mut last = None;
    for _ in 0..3 {
        last = Some(run(&mut ui, 1.0));
    }
    let (_, texts) = collect_shapes(&last.unwrap());
    assert!(
        texts.iter().any(|s| s == "--"),
        "报错行的 Token 列画成「--」"
    );

    ui.dashboard.open_tab(DashTab::Pricing);
    wait_until(&mut ui, &mut run, "pricing", |ui| {
        ui.dashboard.pricing.data.is_some()
    });
    assert!(ui.dashboard.pricing.error.is_none());
    drop(ui);
    let _ = std::fs::remove_dir_all(&dir);
}

fn wait_pt_event(client: &PtClient) -> PtEvent {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(ev) = client.try_recv() {
            return ev;
        }
        assert!(Instant::now() < deadline, "等内核回包超时");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pricing_result(ev: PtEvent) -> Result<PricingTable, FetchError> {
    match ev {
        PtEvent::Pricing { result, .. } => result,
        other => panic!("意外的回包：{other:?}"),
    }
}

#[test]
#[ignore = "需要在隔离环境里起真内核，设置 AS_PT_BASE_URL 与 AS_PT_TOKEN"]
fn real_kernel_pricing_save_and_live_spend_quotas() {
    let base = std::env::var("AS_PT_BASE_URL").expect("AS_PT_BASE_URL");
    let token = std::env::var("AS_PT_TOKEN").ok();
    let client = PtClient::new(&base, token);

    client.request(1, PtRequest::PricingGet);
    let table = pricing_result(wait_pt_event(&client)).expect("GET pricing");
    assert!(table.extra.contains_key("seenModels"));

    // GET 回来的整张表原样 POST：第一轮内核复核后只读字段（source / updatedAt / seenModels）被忽略，
    // 空表引导提示也不落盘，所以同样保存成功；本端实际只发白名单字段（见下），两种请求体内核都收。
    client.request(
        2,
        PtRequest::PricingPost {
            body: serde_json::to_value(&table).unwrap(),
        },
    );
    let echoed = pricing_result(wait_pt_event(&client)).expect("原样回写被接受");
    assert_eq!(echoed.models.len(), table.models.len());
    // 表上不认识的字段仍然拒收（只放过三个只读字段）
    client.request(
        20,
        PtRequest::PricingPost {
            body: serde_json::json!({ "mode": "standard", "bogus": 1 }),
        },
    );
    match pricing_result(wait_pt_event(&client)) {
        Err(FetchError::Http { status, message }) => {
            assert_eq!(status, 400);
            assert!(message.contains("不认识的字段"), "{message}");
        }
        other => panic!("未知字段应被拒：{other:?}"),
    }

    // 修复后：只发白名单字段 → 200，返回完整表
    let mut d = PriceDraft::from_table(&table, false);
    if !d.rows.iter().any(|r| r.model == "deepseek-chat") {
        d.rows.push(PriceDraftRow {
            group: "DeepSeek".into(),
            model: "deepseek-chat".into(),
            tags: "High".into(),
            prices: ["0.27".into(), "1.1".into(), "0.07".into(), String::new()],
            origin: None,
        });
    }
    let body = d.to_table(&table).unwrap().to_post_body();
    client.request(3, PtRequest::PricingPost { body });
    let saved = pricing_result(wait_pt_event(&client)).expect("新请求体保存成功");
    assert!(saved.models.iter().any(|m| m.model == "deepseek-chat"));
    assert!(
        saved.notes.is_empty(),
        "空表引导提示没有被当成用户备注落盘：{:?}",
        saved.notes
    );

    // 定价后：overview 有花费、热力图有 costUsd（启用「费用」页）、live 出现花费胶囊
    client.request(4, PtRequest::Overview { range: "7d".into() });
    let ov = match wait_pt_event(&client) {
        PtEvent::Overview { result, .. } => result.expect("overview"),
        other => panic!("{other:?}"),
    };
    let cost = ov.kpi("cost").unwrap();
    assert!(cost.value.unwrap_or(0.0) > 0.0 && cost.priced.unwrap_or(0) > 0);
    assert!(ov.heatmap.cells.iter().any(|c| c.cost_usd.is_some()));

    client.request(
        5,
        PtRequest::Live {
            session_id: Some("sess-fixture-a".into()),
        },
    );
    let live = match wait_pt_event(&client) {
        PtEvent::Live { result, .. } => result.expect("live"),
        other => panic!("{other:?}"),
    };
    let groups = group_quotas(&live.quotas);
    let spend = groups
        .iter()
        .find(|(g, _)| g == "花费")
        .expect("有定价后出现花费一行");
    assert_eq!(spend.1.len(), 2, "5h 与本周并排");
    for q in &spend.1 {
        assert!(quota_text(q).starts_with('$'), "{q:?}");
        assert_eq!(quota_ratio(q), None);
    }

    client.request(
        6,
        PtRequest::Events(EventsQuery {
            session_id: "sess-fixture-a".into(),
            cache_drop: true,
            limit: 50,
            ..Default::default()
        }),
    );
    let ev = match wait_pt_event(&client) {
        PtEvent::Events { result, .. } => result.expect("events"),
        other => panic!("{other:?}"),
    };
    assert!(!ev.items.is_empty() && ev.items.iter().all(|e| e.cache_drop));
    assert!(ev.items.iter().all(|e| e.cost_usd.is_some()));

    // 切口径的部分更新照常可用
    client.request(
        7,
        PtRequest::PricingPost {
            body: serde_json::json!({ "mode": "discount" }),
        },
    );
    assert!(pricing_result(wait_pt_event(&client))
        .unwrap()
        .is_discount());
    client.request(
        8,
        PtRequest::PricingPost {
            body: serde_json::json!({ "mode": "standard" }),
        },
    );
    assert!(!pricing_result(wait_pt_event(&client))
        .unwrap()
        .is_discount());
}
