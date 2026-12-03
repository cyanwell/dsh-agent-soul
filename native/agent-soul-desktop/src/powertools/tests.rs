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
    build_progress_view, group_quotas, quota_ratio, sidebar_width, BadgeTone, LocalTurn,
    TrailStatus,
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
              { "key": "costWeek", "label": "花费", "window": "周", "used": 9.5, "limit": 10, "pct": 0.05, "level": "" } ] }"#;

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
    assert_eq!(it.input_tokens, 4110);
    assert_eq!(it.output_tokens, 0);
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

    assert_eq!(quota_tone(Some(0.87), ""), QuotaTone::Ok);
    assert_eq!(quota_tone(Some(0.24), ""), QuotaTone::Warning);
    assert_eq!(quota_tone(Some(0.09), ""), QuotaTone::Critical);
    assert_eq!(
        quota_tone(Some(0.9), "warn"),
        QuotaTone::Warning,
        "内核 level 优先"
    );
    assert_eq!(quota_tone(Some(0.01), "ok"), QuotaTone::Ok);
    assert_eq!(quota_tone(None, "error"), QuotaTone::Critical);
    assert_eq!(quota_tone(None, ""), QuotaTone::Ok);

    assert_eq!(bucket_tone("ok", 3, 0), BucketTone::Ok);
    assert_eq!(bucket_tone("mixed", 2, 1), BucketTone::Error, "含错误优先");
    assert_eq!(bucket_tone("", 0, 2), BucketTone::Error);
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
    s.on_success(1.0, true);
    assert!(approx(s.next_at, 2.0, 1e-9), "回合进行中 1 秒一次");
    assert!(!s.due(1.5) && s.due(2.0));
    s.mark_sent(2.0);
    s.on_success(2.0, false);
    assert!(approx(s.next_at, 7.0, 1e-9), "空闲 5 秒一次");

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
    s.on_success(150.0, false);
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
    };
    let qs = q.to_query_string();
    assert!(
        qs.starts_with("q=%E9%AA%A4%E9%99%8D+a%26b&model=deepseek-chat"),
        "{qs}"
    );
    assert!(!qs.contains("status=") && !qs.contains("source="));
    assert!(qs.ends_with("limit=50&before=r3"));
    let q0 = EventsQuery::default();
    assert_eq!(q0.to_query_string(), "limit=1");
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
    assert_eq!(
        quota_tone(quota_ratio(&live.quotas[3]), &live.quotas[3].level),
        QuotaTone::Critical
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
    assert!(out.extra.contains_key("updatedAt"));
    assert_eq!(out.models[2].model, "glm-4");
    assert_eq!(out.models[2].standard.as_ref().unwrap().output, Some(2.0));
    assert!(out.models[1].standard.is_none(), "全空行仍保持未定价");
    assert_eq!(out.notes, table.notes);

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
    assert!(ui.sidebar.pinned, "默认固定");
    ui.sidebar.pinned = false;
    ui.sidebar.open_quota = false;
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
    assert!(ui.sidebar.pinned);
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
            ui.sidebar.pinned = pinned;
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
        ui.sidebar.pinned = true;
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
    set_active_theme(ThemeId::YanqingObsidian);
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
    ui.sidebar.pinned = true;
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
    ui.sidebar.pinned = false;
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
