//! FFI 17 用量与价格的合同测试（UI-CONTRACT §1.17 D）：落盘、失败也记、坏行跳过、汇总、价目、花费、只读。
//!
//! 回合里的 LLM 走真实的 soul-llm 客户端，对面是本机的模拟 SSE 服务器（不联网）；key 是带 fake / EXAMPLE 字样的假值。
//! 汇总和价目用直接写进 `hub/usage/` 的记录测（固定在 2026 年 11 月，和「今天」互不干扰）。

mod common;
#[path = "../../soul-llm/tests/mock/mod.rs"]
mod mock;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, SecondsFormat};
use common::*;
use mock::{Captured, Reply};
use serde_json::{Value, json};
use soul_ffi::usage::*;
use soul_ffi::*;

const KEY: &str = "fake-EXAMPLE-provider-key-for-test-0017";
const PROVIDER: &str = "mock-local";
const MODEL: &str = "mock-model";

// —— 跑回合 ——

struct World {
    rt: tokio::runtime::Runtime,
    mock: mock::Mock,
    dir: tempfile::TempDir,
    engine: Arc<SoulEngine>,
    sid: String,
}

fn world(handler: impl Fn(&Captured, usize) -> Reply + Send + Sync + 'static) -> World {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let mock = rt.block_on(mock::start(handler));
    let dir = tempfile::tempdir().unwrap();
    let (engine, _events) = open(dir.path(), true);
    engine
        .save_provider(ProviderInput {
            id: PROVIDER.into(),
            name: "本机模拟".into(),
            protocol: "openai".into(),
            base_url: format!("{}/v1", mock.url),
            model: Some(MODEL.into()),
            models: None,
            api_key: Some(KEY.into()),
            temperature: None,
            auth_style: None,
            context_window: None,
        })
        .unwrap();
    let r = engine.select_model(ModelSelection { provider: PROVIDER.into(), model: MODEL.into(), reasoning_effort: None }).unwrap();
    assert!(r.ready, "{r:?}");
    let sid = engine.create_session(Some("用量会话".into())).unwrap().session_id;
    World { rt, mock, dir, engine, sid }
}

fn input(text: &str) -> UserInput {
    UserInput { text: text.into(), images: vec![], max_steps: None }
}

fn wait_finished(rt: &tokio::runtime::Runtime, q: &TurnEventQueue) -> TurnSummary {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "30 秒内回合没结束");
        for e in rt.block_on(q.next_batch(64, 1_000)) {
            if let TurnEvent::Finished { summary, .. } = e {
                return summary;
            }
        }
    }
}

/// 开一个回合、等它结束：返回回合 id 和总结。
fn run_turn(w: &World, text: &str) -> (String, TurnSummary) {
    let q = TurnEventQueue::new();
    let h = w.engine.start_turn(w.sid.clone(), input(text), q.clone().observer()).unwrap();
    (h.turn_id(), wait_finished(&w.rt, &q))
}

/// 一段 openai 流：一块正文，再一块用量，再 [DONE]。
fn sse_with_usage(text: &str, usage: Value) -> Reply {
    Reply::Sse {
        chunks: vec![
            format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": text}}]})),
            format!("data: {}\n\n", json!({"choices": [], "usage": usage})),
            "data: [DONE]\n\n".into(),
        ],
        delay: Duration::ZERO,
    }
}

fn usage_dir(root: &Path) -> std::path::PathBuf {
    root.join("hub").join("usage")
}

/// 用量目录下全部文件的原文（按文件名排）。
fn usage_text(root: &Path) -> String {
    let Ok(rd) = std::fs::read_dir(usage_dir(root)) else { return String::new() };
    let mut names: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    names.sort();
    names.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

fn usage_lines(root: &Path) -> Vec<Value> {
    usage_text(root).lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

// —— 直接写记录 ——

fn rec(t: &str, sid: &str, origin: &str, provider: &str, model: &str, ok: bool, toks: [u64; 5]) -> Value {
    let error_code = if ok { Value::Null } else { json!("HTTP_500") };
    json!({
        "t": t, "sessionId": sid, "turnId": "t_test", "origin": origin, "provider": provider, "model": model,
        "promptTokens": toks[0], "completionTokens": toks[1], "cachedTokens": toks[2], "cacheWriteTokens": toks[3],
        "reasoningTokens": toks[4], "latencyMs": 12, "ok": ok, "errorCode": error_code,
    })
}

/// 按记录时间的年月追加到对应文件（原样文本，方便插坏行）。
fn append_raw(root: &Path, month: &str, text: &str) {
    use std::io::Write;
    std::fs::create_dir_all(usage_dir(root)).unwrap();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(usage_dir(root).join(format!("requests-{month}.jsonl"))).unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

fn append_recs(root: &Path, recs: &[Value]) {
    for r in recs {
        let t = r["t"].as_str().unwrap();
        append_raw(root, &t[..7], &format!("{r}\n"));
    }
}

fn price(provider: &str, model: &str, currency: &str, input: f64, output: f64) -> ModelPrice {
    ModelPrice {
        provider: provider.into(),
        model: model.into(),
        currency: currency.into(),
        input_per_m: input,
        output_per_m: output,
        cached_input_per_m: None,
        cache_write_per_m: None,
        source: PriceSource::User,
    }
}

fn nov(group_by: UsageGroup) -> UsageRange {
    UsageRange { since: Some("2026-11-01".into()), until: Some("2026-11-30".into()), group_by }
}

fn invalid_field<T: std::fmt::Debug>(r: Result<T, SoulError>) -> String {
    match r {
        Err(SoulError::Invalid { field, .. }) => field,
        other => panic!("应报 Invalid：{other:?}"),
    }
}

// —— 测试 ——

/// 成功的回合：恰好一行，字段齐全，会话 / 回合 / 发起方对得上；文件里没有提示词、回复正文、key、地址。
/// 回合的 UsageView 带上缓存写入和未命中（soul-llm 已经算好）。
#[test]
fn turn_logs_one_line_without_content() {
    let usage = json!({"prompt_tokens": 1200, "completion_tokens": 30, "total_tokens": 1230,
        "prompt_tokens_details": {"cached_tokens": 1000, "cache_creation_tokens": 50},
        "completion_tokens_details": {"reasoning_tokens": 7}});
    let w = world(move |_, _| sse_with_usage("收到，这是回复正文里独有的一句。", usage.clone()));
    let (turn_id, s) = run_turn(&w, "请记住暗号青柠檬三号");
    assert_eq!(s.outcome, TurnOutcome::Completed, "{s:?}");
    assert_eq!((s.usage.prompt_tokens, s.usage.cached_tokens, s.usage.reasoning_tokens, s.usage.calls), (1200, 1000, 7, 1));
    assert_eq!((s.usage.cache_write_tokens, s.usage.cache_miss_tokens), (50, 200), "openai 口径：未命中 = 输入 − 命中");

    let root = data_root(w.dir.path());
    let lines = usage_lines(&root);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let l = &lines[0];
    assert_eq!(l.as_object().unwrap().len(), 14, "只有约定的 14 个字段：{l}");
    assert_eq!((l["sessionId"].as_str(), l["turnId"].as_str(), l["origin"].as_str()), (Some(w.sid.as_str()), Some(turn_id.as_str()), Some("user")));
    assert_eq!((l["provider"].as_str(), l["model"].as_str()), (Some(PROVIDER), Some(MODEL)));
    assert_eq!(
        (&l["promptTokens"], &l["completionTokens"], &l["cachedTokens"], &l["cacheWriteTokens"], &l["reasoningTokens"]),
        (&json!(1200), &json!(30), &json!(1000), &json!(50), &json!(7))
    );
    assert_eq!((&l["ok"], &l["errorCode"]), (&json!(true), &Value::Null));
    assert!(l["latencyMs"].is_u64());
    let t = l["t"].as_str().unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(t).is_ok() && t.len() == "2026-12-09T21:30:05.123+08:00".len(), "RFC 3339 精确到毫秒：{t}");
    // 隐私：没有正文、key、地址
    let text = usage_text(&root);
    for banned in ["青柠檬", "独有的一句", KEY, "127.0.0.1", w.mock.url.as_str(), "/v1", "Bearer"] {
        assert!(!text.contains(banned), "用量记录里不该有「{banned}」：{text}");
    }

    // 明细：同一条，发起方是 User；没有价目，花费为 null
    let ev = w.rt.block_on(w.engine.request_events(RequestQuery::default())).unwrap();
    assert_eq!(ev.len(), 1);
    assert_eq!((ev[0].turn_id.as_str(), ev[0].origin, ev[0].ok, ev[0].cost), (turn_id.as_str(), TurnOrigin::User, true, None));
    assert_eq!((ev[0].cached_tokens, ev[0].cache_write_tokens), (1000, 50));
    // 今天的花费：有用量没价目，花费「不知道」
    let sp = w.rt.block_on(w.engine.spend_summary());
    assert_eq!((sp.today.requests, sp.month.requests, sp.today.cost, sp.currency), (1, 1, None, None));
}

/// 失败也记，按实际发出的请求数：5xx 重试 3 次记 3 行；401 不重试记 1 行；发出后结果不明记 1 行；
/// 半路取消记 1 行 CANCELLED。
#[test]
fn failed_requests_are_logged_per_attempt() {
    // 5xx：chat_retry 的策略，3 次
    let w = world(|_, _| mock::text_reply(500, "upstream boom"));
    let (turn_id, s) = run_turn(&w, "在吗");
    assert_eq!(s.outcome, TurnOutcome::Failed);
    assert_eq!(w.mock.count(), 3);
    let lines = usage_lines(&data_root(w.dir.path()));
    assert_eq!(lines.len(), 3, "每次实际发出的请求各一行：{lines:?}");
    assert!(lines.iter().all(|l| l["ok"] == json!(false) && l["errorCode"] == json!("HTTP_500") && l["turnId"].as_str() == Some(turn_id.as_str())));
    assert!(!usage_text(&data_root(w.dir.path())).contains("upstream boom"), "只记错误码，不记报错原文");
    let failed = w.rt.block_on(w.engine.request_events(RequestQuery { failed_only: true, ..Default::default() })).unwrap();
    assert_eq!(failed.len(), 3);
    let o = w.rt.block_on(w.engine.usage_overview(UsageRange::default())).unwrap();
    assert_eq!((o.totals.requests, o.totals.failures, o.totals.cost, o.unpriced_requests), (3, 3, Some(0.0), 0), "没有用量：花费 0，不算没价目");

    // 401：不重试
    let w = world(|_, _| mock::text_reply(401, "bad key"));
    run_turn(&w, "在吗");
    let lines = usage_lines(&data_root(w.dir.path()));
    assert_eq!((lines.len(), lines[0]["errorCode"].as_str()), (1, Some("HTTP_401")));

    // 发出后结果不明：只发一次，记 UNCONFIRMED
    let w = world(|_, _| Reply::SseThenDrop { chunks: vec![format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": {"content": "说到一半"}}]}))] });
    assert_eq!(run_turn(&w, "讲个故事").1.outcome, TurnOutcome::Unconfirmed);
    let lines = usage_lines(&data_root(w.dir.path()));
    assert_eq!((lines.len(), lines[0]["errorCode"].as_str()), (1, Some("UNCONFIRMED")));

    // 半路取消：请求发出去以后用户取消
    let w = world(|_, _| Reply::Hang);
    let q = TurnEventQueue::new();
    let h = w.engine.start_turn(w.sid.clone(), input("等等"), q.clone().observer()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while w.mock.count() == 0 {
        assert!(Instant::now() < deadline, "10 秒内请求没发出去");
        std::thread::sleep(Duration::from_millis(20));
    }
    h.cancel();
    assert_eq!(wait_finished(&w.rt, &q).outcome, TurnOutcome::Cancelled);
    let lines = usage_lines(&data_root(w.dir.path()));
    assert_eq!((lines.len(), lines[0]["ok"].as_bool(), lines[0]["errorCode"].as_str()), (1, Some(false), Some("CANCELLED")));
}

/// 坏行跳过；按天 / 模型 / 供应商 / 会话 / 发起方汇总，键和显示名照约定。
#[test]
fn bad_lines_skipped_and_grouping() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let sid = engine.create_session(Some("用量会话".into())).unwrap().session_id;
    let root = data_root(dir.path());
    let gone = "s_feedfacefeedface";
    append_recs(
        &root,
        &[
            rec("2026-11-01T09:00:00.000+08:00", &sid, "user", "deepseek-official", "deepseek-chat", true, [100, 10, 0, 0, 0]),
            rec("2026-11-01T10:00:00.000+08:00", &sid, "resume", "deepseek-official", "deepseek-chat", false, [0; 5]),
            rec("2026-11-02T09:00:00.000+08:00", gone, "autonomy", "router-x", "vendor/model-a", true, [50, 5, 0, 0, 0]),
        ],
    );
    // 坏行：解析不了、缺字段、发起方不认识、空行，以及写了一半的末行
    append_raw(&root, "2026-11", "not json\n{\"t\":\"2026-11-03T00:00:00+08:00\"}\n\n");
    let odd = rec("2026-11-03T09:00:00.000+08:00", &sid, "martian", "p", "m", true, [1, 1, 0, 0, 0]);
    append_raw(&root, "2026-11", &format!("{odd}\n"));
    append_raw(&root, "2026-11", "{\"t\":\"2026-11-0");

    let o = |g| rt.block_on(engine.usage_overview(nov(g))).unwrap();
    let days = o(UsageGroup::Day);
    assert_eq!((days.totals.requests, days.totals.failures, days.totals.prompt_tokens), (3, 1, 150), "坏行都跳过了");
    assert_eq!(days.rows.iter().map(|r| (r.key.as_str(), r.label.as_str(), r.totals.requests)).collect::<Vec<_>>(), [
        ("2026-11-01", "2026-11-01", 2),
        ("2026-11-02", "2026-11-02", 1)
    ]);

    let models = o(UsageGroup::Model);
    let keys: Vec<(&str, &str)> = models.rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect();
    assert_eq!(keys, [("deepseek-official/deepseek-chat", "deepseek-chat"), ("router-x/vendor/model-a", "vendor/model-a")], "键 <provider>/<model>，显示名是模型名");

    let providers = o(UsageGroup::Provider);
    let ds_name = engine.providers().into_iter().find(|p| p.id == "deepseek-official").unwrap().name;
    assert_eq!(providers.rows[0].key, "deepseek-official");
    assert_eq!(providers.rows[0].label, ds_name, "显示名是供应商显示名");
    assert_eq!((providers.rows[1].key.as_str(), providers.rows[1].label.as_str()), ("router-x", "router-x"), "不认识的供应商用 id");

    let sessions = o(UsageGroup::Session);
    assert_eq!(sessions.rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect::<Vec<_>>(), [
        (sid.as_str(), "用量会话"),
        (gone, "s_feedfa")
    ], "没有标题（会话已删）用 id 前 8 位");

    let origins = o(UsageGroup::Origin);
    let labels: Vec<(&str, &str)> = origins.rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect();
    assert_eq!(labels, [("autonomy", "自主"), ("resume", "续跑"), ("user", "对话")], "一样多按键排");

    // 范围：闭区间；格式不对、结束早于开始报 Invalid
    let one = rt.block_on(engine.usage_overview(UsageRange { since: Some("2026-11-02".into()), until: Some("2026-11-02".into()), group_by: UsageGroup::Day })).unwrap();
    assert_eq!(one.totals.requests, 1);
    assert_eq!(invalid_field(rt.block_on(engine.usage_overview(UsageRange { since: Some("11/02".into()), ..Default::default() }))), "since");
    assert_eq!(
        invalid_field(rt.block_on(engine.usage_overview(UsageRange { since: Some("2026-11-02".into()), until: Some("2026-11-01".into()), ..Default::default() }))),
        "until"
    );
}

/// 价目：内置表照电脑端为空；用户的整表替换；精确优先于前缀；按价目现算花费（命中、写入各按各的价）；
/// 没价目的记 unpricedRequests；混了币种 currency 为 null。
#[test]
fn pricing_match_and_cost() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let root = data_root(dir.path());
    assert!(engine.pricing().is_empty(), "内置价目照电脑端是空表，不编造价格");

    let chat = ModelPrice { cached_input_per_m: Some(0.25), ..price("deepseek-official", "deepseek-chat", "CNY", 1.0, 4.0) };
    engine.set_pricing(vec![price("deepseek-official", "deepseek-*", "cny", 2.0, 8.0), chat]).unwrap();
    let listed = engine.pricing();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|p| p.source == PriceSource::User && p.currency == "CNY"), "{listed:?}");
    assert!(std::fs::read_to_string(root.join("config").join("pricing.json")).unwrap().contains("deepseek-*"));

    append_recs(
        &root,
        &[
            // 精确：未命中 50 万 × 1 + 命中 40 万 × 0.25 + 写入 10 万 × 1（没填写入价按输入价）+ 输出 50 万 × 4 = 2.7
            rec("2026-11-05T09:00:00.000+08:00", "s_a", "user", "deepseek-official", "deepseek-chat", true, [1_000_000, 500_000, 400_000, 100_000, 0]),
            // 前缀：100 万输入 × 2 = 2.0
            rec("2026-11-05T10:00:00.000+08:00", "s_a", "user", "deepseek-official", "deepseek-reasoner", true, [1_000_000, 0, 0, 0, 0]),
            // 没价目、有用量
            rec("2026-11-05T11:00:00.000+08:00", "s_a", "user", "other", "qwen-max", true, [10, 1, 0, 0, 0]),
            // 失败、没有用量：不计花费，也不算没价目
            rec("2026-11-05T12:00:00.000+08:00", "s_a", "user", "deepseek-official", "deepseek-chat", false, [0; 5]),
        ],
    );
    let close = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
    let o = rt.block_on(engine.usage_overview(nov(UsageGroup::Model))).unwrap();
    assert!(close(o.totals.cost, 4.7), "{:?}", o.totals.cost);
    assert_eq!((o.currency.as_deref(), o.unpriced_requests), (Some("CNY"), 1));
    let row = |k: &str| o.rows.iter().find(|r| r.key == k).unwrap().totals.cost;
    assert!(close(row("deepseek-official/deepseek-chat"), 2.7));
    assert!(close(row("deepseek-official/deepseek-reasoner"), 2.0));
    assert_eq!(row("other/qwen-max"), None, "有用量没价目：不知道");

    let ev = rt.block_on(engine.request_events(RequestQuery::default())).unwrap();
    assert_eq!(ev.len(), 4);
    assert_eq!((ev[0].ok, ev[0].cost), (false, None), "没有用量的请求花费为 null");
    assert_eq!(ev[1].cost, None);
    assert!(close(ev[2].cost, 2.0) && close(ev[3].cost, 2.7));

    // 混币种：再给一个 USD 的价目
    engine.set_pricing(vec![price("deepseek-official", "deepseek-*", "CNY", 2.0, 8.0), price("other", "qwen-*", "USD", 1.0, 1.0)]).unwrap();
    let o = rt.block_on(engine.usage_overview(nov(UsageGroup::Provider))).unwrap();
    assert_eq!((o.currency, o.totals.cost, o.unpriced_requests), (None, None, 0), "混了币种：没法相加");
    assert!(o.rows.iter().all(|r| r.totals.cost.is_some()), "单个供应商里币种一致，照常给出");

    // 清空自定义
    engine.set_pricing(vec![]).unwrap();
    assert!(engine.pricing().is_empty());
}

/// setPricing 的校验：field 是 prices[<下标>].<字段名>；校验没过一个字节都不写。
#[test]
fn set_pricing_validation() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let file = data_root(dir.path()).join("config").join("pricing.json");
    let good = price("deepseek-official", "deepseek-chat", "CNY", 1.0, 2.0);
    let set = |p: ModelPrice| invalid_field(engine.set_pricing(vec![good.clone(), p]));
    assert_eq!(set(price("p", "m", "USD", -1.0, 1.0)), "prices[1].inputPerM");
    assert_eq!(set(price("p", "m", "USD", 1.0, f64::NAN)), "prices[1].outputPerM");
    assert_eq!(set(ModelPrice { cached_input_per_m: Some(-0.5), ..price("p", "m", "USD", 1.0, 1.0) }), "prices[1].cachedInputPerM");
    assert_eq!(set(ModelPrice { cache_write_per_m: Some(f64::INFINITY), ..price("p", "m", "USD", 1.0, 1.0) }), "prices[1].cacheWritePerM");
    assert_eq!(set(price("p", "m", "EUR", 1.0, 1.0)), "prices[1].currency");
    assert_eq!(set(price("p", "   ", "USD", 1.0, 1.0)), "prices[1].model");
    assert_eq!(set(price("", "m", "USD", 1.0, 1.0)), "prices[1].provider");
    assert_eq!(set(price("DeepSeek-Official", "DEEPSEEK-CHAT", "USD", 1.0, 1.0)), "prices[1].model", "provider + model 重复");
    assert_eq!(invalid_field(engine.set_pricing(vec![price("p", "", "USD", 1.0, 1.0)])), "prices[0].model");
    assert!(!file.exists(), "校验没过不写");
    engine.set_pricing(vec![good]).unwrap();
    assert!(file.exists());
}

/// 翻页：before 严格早于；拿上一页最后一条的 t 当 before，不重不漏；还能按会话过滤。
#[test]
fn request_events_paging_before_is_strict() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let root = data_root(dir.path());
    let ts: Vec<String> = (0..5).map(|i| format!("2026-11-0{}T09:00:00.{:03}+08:00", i + 1, i * 7)).collect();
    append_recs(&root, &ts.iter().enumerate().map(|(i, t)| rec(t, if i % 2 == 0 { "s_a" } else { "s_b" }, "user", "p", "m", true, [1, 1, 0, 0, 0])).collect::<Vec<_>>());
    // 跨月也能翻到：再加一条 12 月的
    append_recs(&root, &[rec("2026-12-01T09:00:00.000+08:00", "s_a", "user", "p", "m", true, [1, 1, 0, 0, 0])]);

    let page = |before: Option<String>| rt.block_on(engine.request_events(RequestQuery { limit: 2, before, ..Default::default() })).unwrap();
    let mut seen: Vec<String> = Vec::new();
    let mut before = None;
    loop {
        let p = page(before.clone());
        if p.is_empty() {
            break;
        }
        assert!(p.len() <= 2);
        if let Some(b) = &before {
            assert!(p.iter().all(|e| e.t < *b), "严格早于 before");
        }
        seen.extend(p.iter().map(|e| e.t.clone()));
        before = p.last().map(|e| e.t.clone());
    }
    let mut want: Vec<String> = ts.clone();
    want.push("2026-12-01T09:00:00.000+08:00".into());
    want.reverse();
    assert_eq!(seen, want, "倒序、不重不漏");
    let exact = page(Some(ts[2].clone()));
    assert_eq!(exact.iter().map(|e| e.t.as_str()).collect::<Vec<_>>(), [ts[1].as_str(), ts[0].as_str()], "等于 before 的那条不算");

    let b = rt.block_on(engine.request_events(RequestQuery { session_id: Some("s_b".into()), ..Default::default() })).unwrap();
    assert_eq!(b.len(), 2);
    assert_eq!(invalid_field(rt.block_on(engine.request_events(RequestQuery { before: Some("昨天".into()), ..Default::default() }))), "before");
}

/// 今天、本月：上个月的不算；本月 1 号的算进本月。
#[test]
fn spend_summary_today_and_month() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let root = data_root(dir.path());
    engine.set_pricing(vec![price("p", "m", "USD", 1.0, 0.0)]).unwrap();
    let now = Local::now();
    let today = now.date_naive();
    let at_noon = |d: chrono::NaiveDate| d.and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).earliest().unwrap().to_rfc3339_opts(SecondsFormat::Millis, false);
    let first = today.with_day(1).unwrap();
    let last_month = first.pred_opt().unwrap();
    append_recs(
        &root,
        &[
            rec(&now.to_rfc3339_opts(SecondsFormat::Millis, false), "s_a", "user", "p", "m", true, [1_000_000, 0, 0, 0, 0]),
            rec(&at_noon(first), "s_a", "user", "p", "m", true, [2_000_000, 0, 0, 0, 0]),
            rec(&at_noon(last_month), "s_a", "user", "p", "m", true, [4_000_000, 0, 0, 0, 0]),
        ],
    );
    let s = rt.block_on(engine.spend_summary());
    let first_is_today = first == today;
    assert_eq!(s.month.requests, 2, "上个月的不算");
    assert_eq!(s.month.cost, Some(3.0));
    assert_eq!(s.today.requests, if first_is_today { 2 } else { 1 });
    assert_eq!(s.today.cost, Some(if first_is_today { 3.0 } else { 1.0 }));
    assert_eq!(s.currency.as_deref(), Some("USD"));
}

/// 整体只读：setPricing 报 ReadOnly；读照常；一个字节都不写。
#[test]
fn whole_read_only_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (engine, _e) = open(dir.path(), true);
        engine.set_pricing(vec![price("p", "m", "CNY", 1.0, 1.0)]).unwrap();
    }
    let root = data_root(dir.path());
    append_recs(&root, &[rec("2026-11-05T09:00:00.000+08:00", "s_a", "user", "p", "m", true, [1_000_000, 0, 0, 0, 0])]);
    let _other = soul_core::fsx::SingleWriterLock::acquire(&root.join(".lock"), "另一个进程", "t").unwrap();
    let before = snapshot(&root);
    let (ro, _e) = open(dir.path(), true);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(matches!(ro.set_pricing(vec![]), Err(SoulError::ReadOnly { .. })));
    assert_eq!(ro.pricing().len(), 1, "读照常");
    let o = rt.block_on(ro.usage_overview(nov(UsageGroup::Day))).unwrap();
    assert_eq!((o.totals.requests, o.totals.cost, o.currency.as_deref()), (1, Some(1.0), Some("CNY")));
    assert_eq!(rt.block_on(ro.request_events(RequestQuery::default())).unwrap().len(), 1);
    rt.block_on(ro.spend_summary());
    assert_eq!(snapshot(&root), before, "整体只读时一个字节都不写");
}
