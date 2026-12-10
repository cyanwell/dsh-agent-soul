//! 检查点压缩的测试。
//!
//! 黄金值 `golden.json` 是在电脑端 2.5.0 源码（`wt/desktop-ref`，只读 import）上真实跑出来的：
//! 内存假 store 加固定的「现在」（覆盖 `Date`），调用 `compactNativeSession`（同步规则版），以及导出的纯函数、
//! `buildTimelineSkeleton` / `buildModelFillPrompt` / `validateAndMergeModelFill` / `finalizeTimelineState` / `renderTimelineCheckpoint`。
//! 场景 A 是规格 §14 的帧；B 是 A 之后续写再压（新格式继承 + 读 sidecar）；C 是 24 轮长会话、时间轴预算 120（触发 L0→L1→L2 合并）。

use std::fs;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{Value, json};

use super::text::*;
use super::threads::{self, ThreadState};
use super::timeline::{self, Skeleton, SkeletonInput};
use super::tokens::*;
use super::*;
use crate::paths::Paths;
use crate::session::SessionStore;
use crate::session::store::FRAMES_FILE;

static GOLDEN: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| serde_json::from_str(include_str!("golden.json")).expect("黄金文件是合法 JSON"));

const SID: &str = "s_0123456789abcdef";
const SID_C: &str = "s_00000000000000cc";
const NOW_A: u64 = 1_796_705_110_000;
const NOW_B: u64 = 1_796_720_000_000;
const NOW_C: u64 = 1_796_700_000_000;

fn golden(path: &[&str]) -> &'static Value {
    path.iter().fold(&*GOLDEN, |v, k| &v[*k])
}

fn store() -> (tempfile::TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(dir.path().join("data"), dir.path().join("cache")).unwrap();
    (dir, paths)
}

/// 直接往帧文件里追加（帧的 t 要照黄金场景写死，`append` 会改成现在）。
fn write_frames(paths: &Paths, sid: &str, frames: &[Value]) {
    let s = SessionStore::new(paths.clone());
    let dir = s.dir(sid).unwrap();
    fs::create_dir_all(&dir).unwrap();
    let mut text = fs::read_to_string(dir.join(FRAMES_FILE)).unwrap_or_default();
    for f in frames {
        text.push_str(&serde_json::to_string(f).unwrap());
        text.push('\n');
    }
    fs::write(dir.join(FRAMES_FILE), text).unwrap();
}

fn frames_a() -> Vec<Value> {
    vec![
        json!({"seq": 1, "t": 1796691000000u64, "type": "session", "v": 1, "id": SID}),
        json!({"seq": 2, "t": 1796691605000u64, "type": "user", "text": "帮我排查 WebGPU 渲染报错"}),
        json!({"seq": 3, "t": 1796691670000u64, "type": "assistant", "text": "定位到根因是 wgpu 版本不兼容，需要升级到 0.20。"}),
        json!({"seq": 4, "t": 1796691720000u64, "type": "tool_call", "name": "shell"}),
        json!({"seq": 5, "t": 1796691750000u64, "type": "tool_result", "name": "shell", "ok": true}),
        json!({"seq": 6, "t": 1796691820000u64, "type": "assistant", "text": "已修复，测试全部通过。"}),
        json!({"seq": 7, "t": 1796704200000u64, "type": "user", "text": "好累，今天先到这里吧"}),
        json!({"seq": 8, "t": 1796704280000u64, "type": "assistant", "text": "辛苦了，早点休息。"}),
        json!({"seq": 9, "t": 1796704800000u64, "type": "user", "text": "明天继续排查渲染性能"}),
        json!({"seq": 10, "t": 1796704860000u64, "type": "assistant", "text": "收到，届时从着色器编译耗时查起。"}),
    ]
}

fn frames_b_more() -> Vec<Value> {
    vec![
        json!({"seq": 13, "t": 1796705200000u64, "type": "user", "text": "继续排查渲染性能，先看着色器编译耗时"}),
        json!({"seq": 14, "t": 1796705260000u64, "type": "assistant", "text": "实测着色器编译占 70%，决定改用管线缓存。"}),
        json!({"seq": 15, "t": 1796705300000u64, "type": "tool_call", "name": "shell", "args": {"cmd": "cargo bench"}}),
        json!({"seq": 16, "t": 1796705330000u64, "type": "tool_result", "name": "shell", "ok": false, "content": "[失败] timeout"}),
        json!({"seq": 17, "t": 1796705400000u64, "type": "user", "text": "好的，就按这个方案，记得写进 README.md"}),
        json!({"seq": 18, "t": 1796705460000u64, "type": "assistant", "text": "收到，已提交 pipeline_cache.rs 改动。"}),
        json!({"seq": 19, "t": 1796712000000u64, "type": "user", "text": "下午3点再看看 src/render/pipeline.rs 的性能"}),
        json!({"seq": 20, "t": 1796712060000u64, "type": "assistant", "text": "好的。"}),
    ]
}

fn frames_c() -> Vec<Value> {
    let topics = ["排查 WebGPU 着色器编译报错", "优化 sqlite 索引查询性能", "整理 README.md 文档结构", "好累，想聊聊天"];
    let base = 1_796_600_000_000u64;
    let mut out = vec![json!({"seq": 0, "t": base, "type": "session", "v": 1, "id": SID_C})];
    for i in 0..24u64 {
        let t = base + i * 40 * 60_000;
        out.push(json!({"seq": out.len(), "t": t, "type": "user", "text": format!("{} 第{i}步", topics[(i % 4) as usize])}));
        let reply = if i % 3 == 0 { format!("已完成第{i}项修改。") } else { format!("定位到原因是配置不兼容，继续处理 {i}。") };
        out.push(json!({"seq": out.len(), "t": t + 60_000, "type": "assistant", "text": reply}));
    }
    out
}

fn opts(reason: &str, keep: usize, ratio: f64) -> CompactOptions {
    CompactOptions { reason: reason.into(), keep_tail_frames: keep, ratio, model_fill: false, ..CompactOptions::default() }
}

/// 帧的字段（去掉 seq / t / type）和电脑端的那一帧逐个比；summary 帧的 text 先单独比，失败时看得清。
fn assert_frame_matches(got: &crate::session::Frame, want: &Value) {
    let mut want = want.as_object().unwrap().clone();
    assert_eq!(Some(&Value::from(got.seq)), want.get("seq"), "seq");
    assert_eq!(Some(&Value::from(got.kind.clone())), want.get("type"), "type");
    for k in ["seq", "t", "type"] {
        want.remove(k);
    }
    if let Some(Value::String(t)) = want.get("text") {
        assert_eq!(got.text(), t, "text 必须逐字节一致");
    }
    let keys_got: Vec<&String> = got.fields.keys().collect();
    let keys_want: Vec<&String> = want.keys().collect();
    assert_eq!(keys_got, keys_want, "字段齐全");
    for (k, v) in &want {
        assert_eq!(&got.fields[k], v, "字段 {k}");
    }
}

fn last_two(paths: &Paths, sid: &str) -> (crate::session::Frame, crate::session::Frame) {
    let frames = SessionStore::new(paths.clone()).load(sid).unwrap();
    let n = frames.len();
    (frames[n - 2].clone(), frames[n - 1].clone())
}

fn sidecar_text(paths: &Paths, sid: &str) -> String {
    fs::read_to_string(SessionStore::new(paths.clone()).dir(sid).unwrap().join(threads::SIDECAR_FILE)).unwrap()
}

// —— 端到端黄金比对 ——

/// 规格 §14：电脑端真实跑出的正文和 §14.5 手工推演的一致；帧的所有字段（含 timelineState、token 数）都对得上。
#[test]
fn golden_scenario_a_matches_desktop() {
    let (_d, paths) = store();
    write_frames(&paths, SID, &frames_a());
    let s = SessionStore::new(paths.clone());
    let o = compact_session_rules(&s, SID, &opts("manual-compact", 2, 0.8), NOW_A).unwrap();
    let (summary, event) = last_two(&paths, SID);
    assert_frame_matches(&summary, golden(&["scenarios", "A", "summary"]));
    assert_frame_matches(&event, golden(&["scenarios", "A", "event"]));
    assert_eq!(sidecar_text(&paths, SID), golden(&["scenarios", "A", "sidecar"]).as_str().unwrap(), "sidecar 逐字节一致");
    assert_eq!(
        o,
        CompactOutcome {
            compacted: true,
            reason: "manual-compact".into(),
            summary_seq: Some(11),
            event_seq: Some(12),
            covered_from_seq: Some(2),
            covered_to_seq: Some(8),
            tail_start_seq: Some(9),
            compacted_frames: 7,
            kept_tail_frames: 2,
            before_tokens: 66,
            after_tokens: 288,
            saved_tokens: 0,
            used_model: false,
            degraded: false,
            degrade_reason: None,
        }
    );
    // §14.5 的手工推演（逐字节）
    let spec = "> ⛬ 会话检查点（内嵌 Harness 检查点摘要 · 原因：manual-compact · 生成于 2026-12-08 12:45 · 覆盖 v4log:s_0123456789abcdef#seq=2-8）\n> 时间均为绝对时间（UTC+8）；判断“多久以前”请以包尾里的当前时间换算。\n\n【时间-事件轴】\n  12-08 09:00–09:03    T1 webgpu·排查·渲染  [完成] 排查 WebGPU 渲染报错  v4log:s_0123456789abcdef#seq=2-6\n  —— 间隔约 3 小时 ——\n  12-08 12:30–12:31    T1 webgpu·排查·渲染  [互动/情绪] 好累，某次先到这里吧  v4log:s_0123456789abcdef#seq=7-8\n\n【线索现状】\n  T1（已结）webgpu·排查·渲染：排查 WebGPU 渲染报错  自 12-08 09:03 起\n\n【工具与事实证据】\n  · shell ×1（成功 1 / 失败 0）\n\n【未决与下一步】\n  · T1 (seq=2)：排查 WebGPU 渲染报错\n  · 下方紧接未压缩热尾（自 seq=9 起），请无缝延续当前任务。\n\n【回取】任一行可凭门牌用 soul_frame / soul_query / tool_log_read 回取原文（总范围 v4log:s_0123456789abcdef#seq=2-8）。";
    assert_eq!(summary.text(), spec);
}

/// A 之后续写 8 帧再压：首帧是新格式检查点，事件与线索继承、读 sidecar 续编号、决定类里程碑进历史。
#[test]
fn golden_scenario_b_inherits_previous_checkpoint() {
    let (_d, paths) = store();
    write_frames(&paths, SID, &frames_a());
    compact_session_rules(&SessionStore::new(paths.clone()), SID, &opts("manual-compact", 2, 0.8), NOW_A).unwrap();
    write_frames(&paths, SID, &frames_b_more());
    let s = SessionStore::new(paths.clone());
    let o = compact_session_rules(&s, SID, &opts("watermark", 2, 0.8), NOW_B).unwrap();
    let (summary, event) = last_two(&paths, SID);
    assert_frame_matches(&summary, golden(&["scenarios", "B", "summary"]));
    assert_frame_matches(&event, golden(&["scenarios", "B", "event"]));
    assert_eq!(sidecar_text(&paths, SID), golden(&["scenarios", "B", "sidecar"]).as_str().unwrap());
    assert_eq!((o.summary_seq, o.covered_from_seq, o.covered_to_seq, o.tail_start_seq), (Some(21), Some(2), Some(18), Some(19)));
    // 只追加：A 的 summary / event 帧原样还在
    let frames = s.load(SID).unwrap();
    let first_cp = frames.iter().find(|f| f.seq == 11).unwrap();
    assert_frame_matches(first_cp, golden(&["scenarios", "A", "summary"]));
}

/// 24 轮长会话、预算 120：L0→L1→L2 合并与「另 N 件」、跨线索标题、互动行，和电脑端一致。
#[test]
fn golden_scenario_c_tier_budget() {
    let (_d, paths) = store();
    write_frames(&paths, SID_C, &frames_c());
    let s = SessionStore::new(paths.clone());
    let o = CompactOptions { timeline_token_budget: 120, ..opts("manual", 4, 0.8) };
    compact_session_rules(&s, SID_C, &o, NOW_C).unwrap();
    let (summary, event) = last_two(&paths, SID_C);
    assert_frame_matches(&summary, golden(&["scenarios", "C", "summary"]));
    assert_frame_matches(&event, golden(&["scenarios", "C", "event"]));
    assert!(summary.text().contains("（另 5 件）"));
}

// —— 纯函数黄金用例 ——

#[test]
fn pure_functions_match_desktop() {
    let p = golden(&["pure"]);
    let texts = [
        "帮我排查 WebGPU 渲染报错",
        "定位到根因是 wgpu 版本不兼容，需要升级到 0.20。",
        "看下 src/agent/context-manager.mjs 和 ./db/echo-graph.mjs 里的 buildTimelineSkeleton 与 tail_frames_v2",
        "Fix the SessionStore in session_store.rs and README.md, version 2026-12-08, a-1 and gsas-ii plus SQLite",
        "我们今天聊聊天吧，你觉得怎么样？",
        "𠀀𠀁扩展区汉字和😀表情",
    ];
    for (i, t) in texts.iter().enumerate() {
        assert_eq!(json!(extract_topic_terms(t, 24)), p["terms"][i], "terms {t}");
        assert_eq!(json!(extract_strong_entities(t, 16)), p["entities"][i], "entities {t}");
        assert_eq!(json!(estimate_segmented_tokens(t)), p["tokens"][i], "tokens {t}");
    }
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(json!(compute_topic_similarity(&s(&["排查", "渲染", "abc"]), &s(&["渲染", "排查", "性能", "x", "y"])).0), p["sim"]);
    let bag: Vec<(String, u64)> = vec![("排查".into(), 3), ("渲染".into(), 3), ("webgpu".into(), 2), ("性能问题".into(), 1)];
    assert_eq!(json!(build_rule_thread_title(&bag, &s(&["dom:webgpu", "file:src/main.rs"]), "x")), p["title"]);
    assert_eq!(json!(build_rule_thread_title(&[], &[], "  很长很长的一句话   用来当作兜底标题超过十四个字  ")), p["title2"]);

    let forb = ["于2026年3月开会", "下午3点再看", "下午 3 点", "在10:30开会", "版本v2026-12不算", "12月8日", "刚才说的", "没有时间词", "2026-12-08"];
    for (i, t) in forb.iter().enumerate() {
        let got = detect_forbidden_time(t).map(|(r, m)| json!({"reason": r, "match": m})).unwrap_or(Value::Null);
        assert_eq!(got, p["forbidden"][i], "禁词 {t}");
    }

    // 电脑端拼的是 `code + ' ' + message`
    let ov: [(Option<u16>, &str, &str); 8] = [
        (Some(400), " This model's maximum context length is 128000 tokens", "openai"),
        (Some(400), " prompt is too long: 210000 tokens > 200000 maximum", "anthropic"),
        (Some(400), " The input token count (1200000) exceeds the maximum number of tokens allowed", "gemini"),
        (Some(401), " maximum context length", "openai"),
        (Some(400), " invalid tool schema", "openai"),
        (Some(0), "context_length_exceeded ", "openai"),
        (Some(413), " Request payload size exceeds the limit", "gemini"),
        (Some(400), " max_tokens: 4096 > context window", "anthropic"),
    ];
    for (i, (st, t, proto)) in ov.iter().enumerate() {
        assert_eq!(json!(is_context_overflow(*st, t, proto)), p["overflow"][i], "400 判定 {t}");
    }

    let spans = [
        format_abs_span(1796691605000, 1796691605000, 480),
        format_abs_span(1796691605000, 1796691820000, 480),
        format_abs_span(1796691605000, 1796691605000 + 86_400_000, 480),
        format_abs_span(1796691605000, 1796691605000 + 3 * 86_400_000, 480),
        format_abs_span(1796691605000, 0, 480),
        format_abs_full(0, 480),
    ];
    assert_eq!(json!(spans), p["spans"]);
    let gaps: Vec<String> = [60_000i64, 89 * 60_000, 90 * 60_000, 35 * 3_600_000, 36 * 3_600_000, 100 * 3_600_000].iter().map(|g| format_gap_label(*g)).collect();
    assert_eq!(json!(gaps), p["gaps"]);
}

/// 规格 §0 / §15.1 第 5 条：JS 的 `\b` 只认 ASCII，汉字紧贴数字时仍是词边界；Rust 默认的 Unicode `\b` 会漏判。
#[test]
fn ascii_word_boundary_next_to_chinese() {
    assert_eq!(detect_forbidden_time("于2026年3月开会"), Some(("invented-time", "2026年3".into())));
    assert_eq!(detect_forbidden_time("下午3点再看"), Some(("invented-time", "下午3点".into())));
    assert_eq!(detect_forbidden_time("凌晨\u{3000}2\u{3000}时"), Some(("invented-time", "凌晨\u{3000}2\u{3000}时".into())), "\\s 含全角空格");
    assert_eq!(detect_forbidden_time("会议在第10:30"), Some(("invented-time", "10:30".into())));
    assert_eq!(detect_forbidden_time("版本v2026-12"), None, "字母贴着数字不是词边界");
    assert!(!regex::Regex::new(r"\b20[0-9]{2}").unwrap().is_match("于2026"), "反证：Unicode 的 \\b 在汉字和数字之间不算边界");
    assert_eq!(detect_forbidden_time("   "), None);
}

#[test]
fn sanitize_rule_text_cases() {
    // 反向引用折叠：最短的重复单元（≥4 码元）优先，重复次数贪婪
    assert_eq!(fold_repeats("测试一下测试一下测试一下好的"), "测试一下好的");
    assert_eq!(fold_repeats("abababab"), "abab");
    assert_eq!(fold_repeats("aaaaaaaaa"), "aaaaa");
    assert_eq!(fold_repeats("abcabc"), "abcabc", "单元不足 4 不折叠");
    assert_eq!(fold_repeats("x哈哈哈哈哈哈哈哈y"), "x哈哈哈哈y");
    // 前缀、相对时间词、截断
    assert_eq!(sanitize_rule_text("好的，帮我看看今天的报错", 40), "帮我看看某次的报错");
    assert_eq!(sanitize_rule_text("  帮我\n\n排查   WebGPU\t渲染报错 ", 40), "排查 WebGPU 渲染报错");
    assert_eq!(sanitize_rule_text("一二三四五六七", 5), "一二三四…");
    assert_eq!(sanitize_rule_text("刚刚才说过", 40), "某次说过");
    assert_eq!(sanitize_rule_text("😀😀😀😀😀", 4), "😀…", "按码元截：emoji 占 2");
}

#[test]
fn utf16_helpers() {
    assert_eq!(len16("a😀汉"), 4);
    assert_eq!(slice16("a😀b", 2), "a", "截在代理对中间：整字丢弃");
    assert_eq!(slice16("a😀b", 3), "a😀");
    assert_eq!(slice16("短", 10), "短");
    assert_eq!(pad_end16("12-08 09:00–09:03", 20), "12-08 09:00–09:03   ");
    assert_eq!(pad_end16("😀", 4), "😀  ");
    assert_eq!(pad_end16("这串已经超过了二十个码元的长度没错吧真的超过", 20), "这串已经超过了二十个码元的长度没错吧真的超过");
    assert!(cmp16("\u{FF5E}", "😀").is_gt(), "UTF-16 序：BMP 高区排在代理对后面");
    assert_eq!(collapse_ws("a\u{FEFF}\u{3000} b"), "a b");
    assert_eq!(js_trim("\u{FEFF} x \u{A0}"), "x");
    assert_eq!(js_number(Some(&Value::Null)), 0.0);
    assert!(js_number(None).is_nan());
    assert_eq!(js_number(Some(&json!(" 12 "))), 12.0);
    assert_eq!(js_number(Some(&json!(""))), 0.0);
    assert_eq!(js_string(&json!([1, null, "a"])), "1,,a");
}

#[test]
fn segmented_tokens_and_frame_tokens() {
    let b = estimate_breakdown("ab 中，\n😀");
    assert_eq!((b.ascii_alnum, b.whitespace, b.cjk, b.cjk_punct, b.other), (2, 2, 1, 1, 1));
    assert_eq!(b.tokens, (2.0f64 * 0.27 + 2.0 * 0.18 + 0.68 + 0.90 + 0.85).ceil() as u64);
    assert_eq!(estimate_segmented_tokens(""), 0);
    assert_eq!(estimate_segmented_tokens(" "), 1, "非空至少 1");
    assert_eq!(estimate_segmented_tokens_with("中文中文中文", 1.45), (estimate_segmented_tokens("中文中文中文") as f64 * 1.45).ceil() as u64);
    let f = crate::session::Frame {
        seq: 1,
        t: 1,
        kind: "tool_call".into(),
        fields: json!({"name": "grep", "args": {"q": "x"}, "content": "", "message": 0}).as_object().unwrap().clone(),
    };
    assert_eq!(frame_tokens(&f), estimate_segmented_tokens("{\"q\":\"x\"}"), "args 按 JSON；空串和 0 是假值不计");
}

#[test]
fn calibrator_ema() {
    let mut c = TokenCalibrator::new();
    assert_eq!(c.factor("m"), 1.0);
    assert_eq!(c.observe("m", "s1", 100, 5000, 0), None, "样本不足 128 不记");
    let e = c.observe(" GPT-X ", "s1", 1000, 1200, 1_000).unwrap();
    assert_eq!((e.factor, e.samples), (1.2, 1));
    let e = c.observe("gpt-x", "s1", 1000, 9000, 2_000).unwrap();
    assert_eq!(e.factor, 1.2875, "比值夹到 1.45，再 EMA：1.2×0.65 + 1.45×0.35");
    assert_eq!(c.factor("GPT-X"), 1.2875, "模型名大小写、空白不敏感");
    // 同会话、10 分钟内、估算只增不减：真实值 + 校准后的增量
    assert_eq!(c.refine_estimate("gpt-x", "s1", 1500, 3_000), 9000 + (500.0f64 * 1.2875).round() as u64);
    assert_eq!(c.refine_estimate("gpt-x", "s2", 1500, 3_000), (1500.0f64 * 1.2875).ceil() as u64, "别的会话按因子");
    assert_eq!(c.refine_estimate("gpt-x", "s1", 1500, 2_000 + 10 * 60_000), 1932, "超过 10 分钟按因子");
    assert_eq!(c.refine_estimate("gpt-x", "s1", 900, 3_000), (900.0f64 * 1.2875).ceil() as u64, "估算变小按因子");
    assert_eq!(c.refine_estimate("other", "s1", 1500, 3_000), 1500, "换了模型不用这条记录");
    let e = c.observe("low", "", 1000, 200, 0).unwrap();
    assert_eq!(e.factor, 0.72, "下限");
}

// —— 计划与切点 ——

fn fr(seq: u64, kind: &str) -> crate::session::Frame {
    crate::session::Frame { seq, t: seq * 1000, kind: kind.into(), fields: json!({"text": format!("帧{seq}")}).as_object().unwrap().clone() }
}

#[test]
fn safe_cut_keeps_tool_pairs_together() {
    let f: Vec<_> = [(1, "user"), (2, "assistant"), (3, "tool_call"), (4, "tool_result"), (5, "tool_result"), (6, "assistant"), (7, "user")].iter().map(|(s, k)| fr(*s, k)).collect();
    let a: Vec<&crate::session::Frame> = f.iter().collect();
    assert_eq!(commit::find_safe_cut_index(&a, 5, 2), 5, "切点不是 tool_result：不动");
    assert_eq!(commit::find_safe_cut_index(&a, 4, 2), 2, "往前把整组 tool_call + tool_result 划进热尾");
    assert_eq!(commit::find_safe_cut_index(&a, 3, 2), 2);
    let g: Vec<_> = [(1, "tool_call"), (2, "tool_result"), (3, "tool_result"), (4, "user"), (5, "assistant")].iter().map(|(s, k)| fr(*s, k)).collect();
    let b: Vec<&crate::session::Frame> = g.iter().collect();
    assert_eq!(commit::find_safe_cut_index(&b, 2, 1), 3, "退到 0 时往后跳过这批 tool_result");
    assert_eq!(commit::find_safe_cut_index(&b, 0, 1), 3, "至少 1，再往后跳过 tool_result");
    assert_eq!(commit::find_safe_cut_index(&b, 9, 2), 3, "最多 n - minTail");
}

#[test]
fn active_window_starts_at_last_checkpoint() {
    let mut cp = fr(5, "summary");
    cp.fields.insert("coveredToSeq".into(), json!(3));
    let mut dj = fr(8, "summary");
    dj.fields.insert("kind".into(), json!("dejavu-continuity"));
    let f = vec![fr(0, "session"), fr(1, "user"), fr(2, "assistant"), fr(3, "user"), fr(4, "tool_result"), cp, fr(6, "event"), fr(7, "error"), dj, fr(9, "user")];
    let raw: Vec<&crate::session::Frame> = f.iter().collect();
    let seqs: Vec<u64> = commit::select_active_window(&raw).iter().map(|f| f.seq).collect();
    assert_eq!(seqs, [5, 9], "检查点在首位；去掉 coveredToSeq 之前的帧、孤立 tool_result、event / error、其他 summary");
    let mut old = fr(2, "summary");
    old.fields.insert("coveredToSeq".into(), Value::Null);
    let g = [fr(1, "user"), old, fr(3, "tool_result"), fr(4, "user")];
    let raw: Vec<&crate::session::Frame> = g.iter().collect();
    let seqs: Vec<u64> = commit::select_active_window(&raw).iter().map(|f| f.seq).collect();
    assert_eq!(seqs, [2, 1, 3, 4], "Number(null) = 0 是有限值：seq > 0 的帧全算，含检查点之前的（电脑端原样）");
}

#[test]
fn plan_skips_and_not_found() {
    let (_d, paths) = store();
    let s = SessionStore::new(paths.clone());
    assert_eq!(compact_session_rules(&s, "s_ffffffffffffffff", &CompactOptions::default(), NOW_A).unwrap_err().kind(), std::io::ErrorKind::NotFound);
    write_frames(&paths, SID, &frames_a()[..6]);
    let o = compact_session_rules(&s, SID, &CompactOptions::default(), NOW_A).unwrap();
    assert_eq!((o.compacted, o.reason.as_str(), o.kept_tail_frames), (false, "below-min-frames", 12));
    // force：5 帧 ≤ 12，热尾减半成 2；切点 3 落在 tool_result 上，往前把 tool_call 一起留给热尾
    let o = compact_session_rules(&s, SID, &CompactOptions { force: true, ..CompactOptions::default() }, NOW_A).unwrap();
    assert!(o.compacted);
    assert_eq!((o.covered_from_seq, o.covered_to_seq, o.tail_start_seq, o.kept_tail_frames), (Some(2), Some(3), Some(4), 3));
}

/// 防空压①②（电脑端 v2.6.1）：要压的段太小报 low-savings，净省太少报 low-net-saving；两种都一个字节不写
/// （不追加 summary / event，不写 sidecar）。门槛为 0 时照常压。
#[test]
fn anti_empty_compaction_skips_without_writing() {
    let (_d, paths) = store();
    let s = SessionStore::new(paths.clone());
    write_frames(&paths, SID, &frames_a());
    let before = s.load(SID).unwrap().len();
    let sidecar = s.dir(SID).unwrap().join(threads::SIDECAR_FILE);
    let base = opts("watermark", 4, 0.8);

    let o = compact_session_rules(&s, SID, &CompactOptions { min_compact_tokens: u64::MAX, ..base.clone() }, NOW_A).unwrap();
    assert_eq!((o.compacted, o.reason.as_str()), (false, "low-savings"));
    let o = compact_session_rules(&s, SID, &CompactOptions { min_net_saving: u64::MAX, ..base.clone() }, NOW_A).unwrap();
    assert_eq!((o.compacted, o.reason.as_str()), (false, "low-net-saving"));
    assert!(o.after_tokens > 0 && o.before_tokens > 0, "{o:?}");
    assert_eq!(s.load(SID).unwrap().len(), before, "没追加任何帧");
    assert!(!sidecar.exists(), "没写 sidecar");

    // 门槛为 0：照常压
    assert!(compact_session_rules(&s, SID, &base, NOW_A).unwrap().compacted);
}

/// 防空压门槛的数值同电脑端：预算 < 16000 时按比例收小。
#[test]
fn anti_empty_thresholds_follow_budget() {
    use crate::agent::run::AntiEmptyCompaction as G;
    let g = |b: u64| {
        let x = G::for_budget(b);
        (x.min_compact, x.min_net_saving, x.min_history)
    };
    assert_eq!(g(40_000), (2000, 1000, 6000));
    assert_eq!(g(200_000), (2000, 1000, 30_000));
    assert_eq!(g(10_000), (2000, 1000, 4000));
    assert_eq!(g(5_000), (1500, 750, 2250));
}

/// 手机端旧的 summary 帧（没有 format）：折成一条 L2「历史承接」事件。
#[test]
fn legacy_checkpoint_becomes_l2_row() {
    let (_d, paths) = store();
    let mut frames = frames_a();
    frames.insert(1, json!({"seq": 11, "t": 1796691500000u64, "type": "summary", "text": "旧检查点", "coveredFromSeq": 1, "coveredToSeq": 1}));
    for (i, f) in frames.iter_mut().enumerate() {
        f["seq"] = json!(i + 1);
    }
    write_frames(&paths, SID, &frames);
    let s = SessionStore::new(paths.clone());
    compact_session_rules(&s, SID, &opts("manual", 2, 0.8), NOW_A).unwrap();
    let (summary, _) = last_two(&paths, SID);
    assert!(summary.text().contains("  12-08 08:58          T0 历史承接  [发现] 前序旧格式检查点承接（原文见门牌）  v4log:s_0123456789abcdef#seq=1"), "{}", summary.text());
    assert_eq!(summary.fields["timelineState"]["events"][0]["episodeId"], json!("LEGACY_1_1"));
}

#[test]
fn sidecar_keeps_six_samples_and_drops_turn_ordinals() {
    let mut st = ThreadState::empty(SID, 5);
    let f: Vec<_> = (1..=20u64).map(|i| fr(i, if i % 2 == 1 { "user" } else { "assistant" })).collect();
    let mut f = f;
    for x in &mut f {
        x.fields.insert("text".into(), json!("排查 WebGPU 渲染报错"));
    }
    let raw: Vec<&crate::session::Frame> = f.iter().collect();
    threads::ingest(&mut st, &raw, threads::DEFAULT_GAP_MS, 5);
    assert!(st.threads[0].episodes[0].samples.len() > 6);
    let v: Value = serde_json::from_str(&st.to_sidecar_json(5)).unwrap();
    assert_eq!(v["threads"][0]["episodes"][0]["_samples"].as_array().unwrap().len(), 6);
    assert!(v.get("nextTurnOrdinal").is_none());
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("threads.json");
    threads::save_sidecar(&p, &st, 5).unwrap();
    let back = threads::load_sidecar(&p).unwrap();
    assert_eq!((back.next_turn_ordinal, back.threads[0].episodes[0].samples.len()), (None, 6));
    fs::write(&p, r#"{"version":2,"threads":[]}"#).unwrap();
    assert!(threads::load_sidecar(&p).is_none(), "版本不对视为无效");
}

// —— 模型填写 ——

/// 在场景 A 上搭骨架（同电脑端 golden2.mjs 的 mk()）。
fn skeleton_a() -> Skeleton {
    let frames: Vec<crate::session::Frame> = frames_a().into_iter().map(|v| serde_json::from_value(v).unwrap()).collect();
    let raw: Vec<&crate::session::Frame> = frames.iter().collect();
    let dir = tempfile::tempdir().unwrap();
    let st = threads::sync_threads(&dir.path().join("threads.json"), SID, &raw, threads::DEFAULT_GAP_MS, NOW_A as i64);
    timeline::build_skeleton(SkeletonInput {
        session_id: SID,
        to_compact: &raw[1..8],
        covered_from_seq: 2,
        covered_to_seq: 8,
        tail_start_seq: Some(9),
        reason: "manual-compact",
        thread_state: Some(&st),
        generated_at_ms: NOW_A as i64,
        keep_relational: true,
        tz_offset_minutes: 480,
        gap_ms: threads::DEFAULT_GAP_MS,
    })
}

fn model_output() -> String {
    let body = json!({
        "threads": [{"threadId": "T1", "title": "WebGPU 渲染排障", "status": "active", "state": "已修复 wgpu 版本问题，待查渲染性能"}, {"threadId": "T9", "title": "不存在"}],
        "episodes": [
            {"episodeId": "E1", "kind": "完成", "decider": null, "fact": "升级 wgpu 修复 WebGPU 渲染报错", "relation": ""},
            {"episodeId": "E2", "kind": "互动/情绪", "fact": "用户疲惫收工，助手提醒休息，这一句故意写得非常非常长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长长", "relation": "用户说好累"},
            {"episodeId": "E9", "kind": "发现", "fact": "不存在"},
            {"episodeId": "E1", "kind": "瞎写"}
        ],
        "flips": [{"threadId": "T1", "episodeId": "E1", "summary": "原方案手动降级 -> 不兼容 -> 改为升级 wgpu"}],
        "openItems": [],
        "nextSteps": ["从着色器编译耗时查起", "2026-12-09 继续"]
    });
    format!("好的，结果如下：\n```json\n{body}\n```")
}

#[test]
fn model_fill_prompt_and_merge_match_desktop() {
    let p = golden(&["pure"]);
    let mut sk = skeleton_a();
    assert_eq!(timeline::build_model_fill_prompt(&sk), p["prompt"].as_str().unwrap(), "提示词逐字节一致");
    timeline::validate_and_merge_model_fill(&mut sk, &model_output());
    assert_eq!(serde_json::to_value(&sk.model_fill_meta).unwrap(), p["mergeMeta"], "驳回明细一致（超长、未知 id、非法 kind、禁词）");
    assert_eq!(sk.new_episodes[0].fact, "升级 wgpu 修复 WebGPU 渲染报错", "fact 覆盖");
    assert_eq!(sk.new_episodes[1].fact, "好累，某次先到这里吧", "超长驳回，保留规则版");
    assert!(sk.open_items.is_empty(), "模型返回 [] 清空规则版未决项");
    assert_eq!(timeline::render(&timeline::finalize(&sk, 2000)), p["mergeText"].as_str().unwrap());

    let mut sk = skeleton_a();
    timeline::validate_and_merge_model_fill(&mut sk, "不是 JSON");
    assert_eq!(serde_json::to_value(&sk.model_fill_meta).unwrap(), p["invalidMeta"]);

    let mut sk = skeleton_a();
    timeline::validate_and_merge_model_fill(
        &mut sk,
        r#"{"episodes":[{"episodeId":"E1","kind":"决定","decider":"别人","fact":"于2026年3月决定"}],"openItems":[{"text":"补测试"}],"nextSteps":[]}"#,
    );
    assert_eq!(serde_json::to_value(&sk.model_fill_meta).unwrap(), p["decideMeta"]);
    assert_eq!(timeline::render(&timeline::finalize(&sk, 2000)), p["decideText"].as_str().unwrap());
}

#[test]
fn extract_json_variants() {
    assert!(timeline::extract_first_json_object("").is_none());
    assert_eq!(timeline::extract_first_json_object("```JSON\n{\"a\":1}\n```").unwrap()["a"], json!(1));
    assert_eq!(timeline::extract_first_json_object("前言 {\"a\":2} 后记").unwrap()["a"], json!(2));
    assert!(timeline::extract_first_json_object("[1,2]").is_none(), "数组不收");
    assert!(timeline::extract_first_json_object("{坏的}").is_none());
}

enum Reply {
    Text(String),
    Fail(&'static str),
    Hang,
}

struct FakeFiller {
    reply: Reply,
    seen: Mutex<Vec<(Vec<Value>, u32)>>,
}

impl FakeFiller {
    fn new(reply: Reply) -> Self {
        Self { reply, seen: Mutex::new(Vec::new()) }
    }
}

impl CheckpointFiller for FakeFiller {
    fn fill<'a>(&'a self, messages: Vec<Value>, max_tokens: u32) -> BoxFuture<'a, Result<String, String>> {
        self.seen.lock().unwrap().push((messages, max_tokens));
        Box::pin(async move {
            match &self.reply {
                Reply::Text(t) => Ok(t.clone()),
                Reply::Fail(e) => Err(e.to_string()),
                Reply::Hang => {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    Ok(String::new())
                }
            }
        })
    }
}

async fn run_a(filler: &FakeFiller, timeout_ms: u64) -> (CompactOutcome, crate::session::Frame) {
    let (_d, paths) = store();
    write_frames(&paths, SID, &frames_a());
    let s = SessionStore::new(paths.clone());
    let o = CompactOptions { model_fill: true, timeout_ms, ..opts("manual-compact", 2, 0.8) };
    let out = compact_session(&s, SID, &o, Some(filler as &dyn CheckpointFiller), NOW_A).await.unwrap();
    (out, last_two(&paths, SID).0)
}

#[tokio::test]
async fn compact_with_fake_filler_merges() {
    let f = FakeFiller::new(Reply::Text(model_output()));
    let (o, summary) = run_a(&f, 25_000).await;
    assert_eq!((o.used_model, o.degraded, o.degrade_reason.clone()), (true, false, None));
    assert_eq!(summary.text(), golden(&["pure", "mergeText"]).as_str().unwrap());
    assert_eq!(summary.fields["timelineState"]["modelFillMeta"]["rejectedFields"], json!(5));
    let seen = f.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (msgs, max) = &seen[0];
    assert_eq!(*max, 3200);
    assert_eq!(msgs.len(), 2);
    assert_eq!((msgs[0]["role"].as_str(), msgs[0]["content"].as_str()), (Some("system"), Some(timeline::MODEL_FILL_SYSTEM)));
    assert_eq!(msgs[1]["content"], golden(&["pure", "prompt"]).clone());
}

#[tokio::test]
async fn compact_falls_back_to_rules() {
    let rules = golden(&["scenarios", "A", "summary", "text"]).as_str().unwrap();
    // 不是 JSON
    let (o, summary) = run_a(&FakeFiller::new(Reply::Text("抱歉，我不会".into())), 25_000).await;
    assert_eq!((o.used_model, o.degraded, o.degrade_reason.as_deref()), (false, true, Some("invalid-json")));
    assert_eq!(summary.text(), rules);
    // 调用出错
    let (o, summary) = run_a(&FakeFiller::new(Reply::Fail("llm-unavailable")), 25_000).await;
    assert_eq!(o.degrade_reason.as_deref(), Some("llm-unavailable"));
    assert_eq!(summary.text(), rules);
    assert_eq!(summary.fields["timelineState"]["modelFillMeta"]["degradeReason"], json!("llm-unavailable"));
    // 超时（硬超时最少 1 秒）
    let t0 = std::time::Instant::now();
    let (o, summary) = run_a(&FakeFiller::new(Reply::Hang), 10).await;
    assert_eq!((o.used_model, o.degrade_reason.as_deref()), (false, Some("timeout")));
    assert!(t0.elapsed() >= Duration::from_millis(1000) && t0.elapsed() < Duration::from_secs(10));
    assert_eq!(summary.text(), rules);
    // 不要模型：不调填写器
    let f = FakeFiller::new(Reply::Text(model_output()));
    let (_d, paths) = store();
    write_frames(&paths, SID, &frames_a());
    let o = compact_session(&SessionStore::new(paths), SID, &opts("manual-compact", 2, 0.8), Some(&f as &dyn CheckpointFiller), NOW_A).await.unwrap();
    assert!(!o.used_model && !o.degraded && f.seen.lock().unwrap().is_empty());
}
