//! 用 ACP 官方 `schema/v1/schema.json` 对拍：夹具里双向的每一帧、我们自己序列化出来的几种结构，都要能通过 schema 校验。
//!
//! schema 不进仓库（Apache-2.0 的规范文件，放在仓库外的 `_ref/`），所以测试默认忽略：
//! ```text
//! git clone --depth 1 https://github.com/agentclientprotocol/agent-client-protocol.git <某处>/_ref/acp-spec
//! ACP_SCHEMA_V1=<某处>/_ref/acp-spec/schema/v1/schema.json cargo test -p soul-llm --test acp_schema -- --ignored
//! ```
//! 不设 `ACP_SCHEMA_V1` 时，从本 crate 往上逐级找 `_ref/acp-spec/schema/v1/schema.json`。
//!
//! 校验器是这里手写的极小子集（不引依赖）：`$ref`、`allOf` / `anyOf` / `oneOf` / `not`、`type`、`const`、`enum`、
//! `properties` / `required` / `additionalProperties`、`items`、`minimum` / `maximum`。`format`、`discriminator`、
//! `x-*` 这类注解忽略。哪个方法对应哪个定义，按 schema 里每个定义的 `x-method` 自动找。

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Map, Value, json};
use soul_llm::acp::transport::{Dir, frames_from_jsonl};
use soul_llm::acp::config::SetSessionConfigOptionRequest;
use soul_llm::acp::types::{
    CloseSessionRequest, CreateElicitationResponse, ElicitationAction, InitializeRequest, ListSessionsRequest, LoadSessionRequest, NewSessionRequest, PromptRequest,
    RequestPermissionOutcome, RequestPermissionResponse, ResumeSessionRequest, SessionNotification, SetSessionModeRequest,
};
use soul_llm::acp::{ConfigOption, ConfigValue, ContentBlock, Message, RequestId};

fn schema_path() -> PathBuf {
    if let Ok(p) = std::env::var("ACP_SCHEMA_V1") {
        return PathBuf::from(p);
    }
    let rel = ["_ref", "acp-spec", "schema", "v1", "schema.json"].iter().collect::<PathBuf>();
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join(&rel))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("找不到 ACP schema：设 ACP_SCHEMA_V1，或把规范仓库浅克隆到上级目录的 _ref/acp-spec"))
}

struct Schema {
    root: Value,
    /// 方法 → (参数定义名, 结果定义名)
    by_method: HashMap<String, (Option<String>, Option<String>)>,
}

impl Schema {
    fn load() -> Self {
        let root: Value = serde_json::from_str(&std::fs::read_to_string(schema_path()).expect("读 schema")).expect("schema 是 JSON");
        let mut by_method: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
        for (name, def) in root["$defs"].as_object().expect("$defs") {
            let Some(m) = def.get("x-method").and_then(Value::as_str) else { continue };
            let e = by_method.entry(m.to_string()).or_default();
            if name.ends_with("Response") {
                e.1 = Some(name.clone());
            } else {
                e.0 = Some(name.clone());
            }
        }
        Self { root, by_method }
    }

    fn def(&self, name: &str) -> &Value {
        self.root["$defs"].get(name).unwrap_or_else(|| panic!("schema 里没有定义 {name}"))
    }

    fn check(&self, def: &str, v: &Value) -> Vec<String> {
        let mut errs = Vec::new();
        self.validate(self.def(def), v, def, &mut errs);
        errs
    }

    fn passes(&self, s: &Value, v: &Value) -> bool {
        let mut e = Vec::new();
        self.validate(s, v, "", &mut e);
        e.is_empty()
    }

    fn validate(&self, s: &Value, v: &Value, at: &str, errs: &mut Vec<String>) {
        let s = match s {
            Value::Bool(true) => return,
            Value::Bool(false) => return errs.push(format!("{at}：schema 为 false")),
            Value::Object(o) => o,
            _ => return,
        };
        if let Some(r) = s.get("$ref").and_then(Value::as_str) {
            let name = r.strip_prefix("#/$defs/").unwrap_or_else(|| panic!("不支持的 $ref：{r}"));
            self.validate(self.def(name), v, &format!("{at}→{name}"), errs);
        }
        if let Some(all) = s.get("allOf").and_then(Value::as_array) {
            for sub in all {
                self.validate(sub, v, at, errs);
            }
        }
        if let Some(any) = s.get("anyOf").and_then(Value::as_array)
            && !any.iter().any(|sub| self.passes(sub, v))
        {
            errs.push(format!("{at}：anyOf 一个都不符合：{v}"));
        }
        if let Some(one) = s.get("oneOf").and_then(Value::as_array) {
            let n = one.iter().filter(|sub| self.passes(sub, v)).count();
            if n != 1 {
                errs.push(format!("{at}：oneOf 符合了 {n} 个：{v}"));
            }
        }
        if let Some(not) = s.get("not")
            && self.passes(not, v)
        {
            errs.push(format!("{at}：不该符合 not：{v}"));
        }
        if let Some(t) = s.get("type") {
            let types: Vec<&str> = match t {
                Value::String(x) => vec![x.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => vec![],
            };
            if !types.iter().any(|t| type_ok(t, v)) {
                errs.push(format!("{at}：类型应为 {types:?}，实际 {v}"));
            }
        }
        if let Some(c) = s.get("const")
            && c != v
        {
            errs.push(format!("{at}：应为 {c}，实际 {v}"));
        }
        if let Some(e) = s.get("enum").and_then(Value::as_array)
            && !e.contains(v)
        {
            errs.push(format!("{at}：不在 enum 里：{v}"));
        }
        if let Some(n) = v.as_f64() {
            if let Some(min) = s.get("minimum").and_then(Value::as_f64)
                && n < min
            {
                errs.push(format!("{at}：{n} 小于 {min}"));
            }
            if let Some(max) = s.get("maximum").and_then(Value::as_f64)
                && n > max
            {
                errs.push(format!("{at}：{n} 大于 {max}"));
            }
        }
        if let Value::Object(obj) = v {
            if let Some(req) = s.get("required").and_then(Value::as_array) {
                for k in req.iter().filter_map(Value::as_str) {
                    if !obj.contains_key(k) {
                        errs.push(format!("{at}：缺必填字段 {k}"));
                    }
                }
            }
            let props = s.get("properties").and_then(Value::as_object);
            for (k, x) in obj {
                match props.and_then(|p| p.get(k)) {
                    Some(ps) => self.validate(ps, x, &format!("{at}.{k}"), errs),
                    None => match s.get("additionalProperties") {
                        Some(Value::Bool(false)) => errs.push(format!("{at}：不允许多出字段 {k}")),
                        Some(ap @ Value::Object(_)) => self.validate(ap, x, &format!("{at}.{k}"), errs),
                        _ => {}
                    },
                }
            }
        }
        if let (Value::Array(items), Some(is)) = (v, s.get("items")) {
            for (i, x) in items.iter().enumerate() {
                self.validate(is, x, &format!("{at}[{i}]"), errs);
            }
        }
    }
}

fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "null" => v.is_null(),
        "boolean" => v.is_boolean(),
        "string" => v.is_string(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => true,
    }
}

/// 校验一帧：按方法找参数 / 结果的定义；扩展方法（`_` 开头）的参数不归 schema 管，只看信封。
fn check_frame(s: &Schema, msg: &Value, waiting: &mut HashMap<(bool, RequestId), String>, outgoing: bool) -> Vec<String> {
    let m = Message::from_value(msg.clone()).unwrap_or_else(|e| panic!("夹具里有不合法的帧 {msg}：{e}"));
    let mut errs = Vec::new();
    let mut against = |def: &Option<String>, v: &Value, what: &str| match def {
        Some(d) => errs.extend(s.check(d, v)),
        None => errs.push(format!("{what}：schema 里找不到对应定义")),
    };
    match m {
        Message::Request { id, method, params } => {
            // 记下谁在等这个 id 的响应：(响应方向是不是我们发出, id) → 方法
            waiting.insert((!outgoing, id), method.clone());
            if !method.starts_with('_') {
                let (p, _) = s.by_method.get(&method).cloned().unwrap_or_default();
                against(&p, &params.unwrap_or(Value::Null), &format!("请求 {method}"));
            }
        }
        Message::Notification { method, params } => {
            if !method.starts_with('_') {
                let (p, _) = s.by_method.get(&method).cloned().unwrap_or_default();
                against(&p, &params.unwrap_or(Value::Null), &format!("通知 {method}"));
            }
        }
        Message::Response { id, result } => {
            let method = waiting.remove(&(outgoing, id.clone())).unwrap_or_else(|| panic!("响应 {id} 找不到对应的请求"));
            match result {
                Ok(v) if !method.starts_with('_') => {
                    let (_, r) = s.by_method.get(&method).cloned().unwrap_or_default();
                    against(&r, &v, &format!("{method} 的结果"));
                }
                Ok(_) => {}
                Err(e) => errs.extend(s.check("Error", &serde_json::to_value(e).unwrap())),
            }
        }
    }
    errs
}

#[test]
#[ignore = "要官方 schema（仓库外的 _ref/），见文件头"]
fn fixture_frames_conform_to_schema() {
    let s = Schema::load();
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp/fake-agent-basic.jsonl")).expect("读夹具");
    let frames = frames_from_jsonl(&text).unwrap();
    assert!(frames.len() > 30, "夹具太短");
    let mut waiting = HashMap::new();
    let mut bad = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        for e in check_frame(&s, &f.msg, &mut waiting, f.dir == Dir::Out) {
            bad.push(format!("第 {} 帧（{:?}）：{e}", i + 1, f.dir));
        }
    }
    assert!(bad.is_empty(), "不符合 schema：\n{}", bad.join("\n"));
    assert!(waiting.is_empty(), "有请求没等到响应：{waiting:?}");
}

#[test]
#[ignore = "要官方 schema（仓库外的 _ref/），见文件头"]
fn our_serialized_types_conform() {
    let s = Schema::load();
    let mut meta = Map::new();
    meta.insert("dev.agentsoul/afterSeq".into(), json!(7));
    let mut content = Map::new();
    content.insert("name".into(), json!("小墨"));
    content.insert("tags".into(), json!(["a", "b"]));
    let samples: Vec<(&str, Value)> = vec![
        ("InitializeRequest", serde_json::to_value(InitializeRequest::agentsoul("1.0.0")).unwrap()),
        ("NewSessionRequest", serde_json::to_value(NewSessionRequest { cwd: "/soul".into(), mcp_servers: vec![], meta: None }).unwrap()),
        ("ListSessionsRequest", serde_json::to_value(ListSessionsRequest { cwd: Some("/soul".into()), cursor: Some("c".into()), meta: None }).unwrap()),
        ("LoadSessionRequest", serde_json::to_value(LoadSessionRequest { session_id: "s".into(), cwd: "/".into(), mcp_servers: vec![], meta: Some(meta) }).unwrap()),
        (
            "PromptRequest",
            serde_json::to_value(PromptRequest {
                session_id: "s".into(),
                prompt: vec![ContentBlock::text("看图"), serde_json::from_value(json!({"type": "image", "data": "AAAA", "mimeType": "image/png"})).unwrap()],
                meta: None,
            })
            .unwrap(),
        ),
        ("RequestPermissionResponse", serde_json::to_value(RequestPermissionResponse { outcome: RequestPermissionOutcome::Cancelled, meta: None }).unwrap()),
        (
            "RequestPermissionResponse",
            serde_json::to_value(RequestPermissionResponse { outcome: RequestPermissionOutcome::Selected { option_id: "ok".into(), meta: None }, meta: None }).unwrap(),
        ),
        ("CreateElicitationResponse", serde_json::to_value(CreateElicitationResponse { action: ElicitationAction::Accept { content: Some(content) }, meta: None }).unwrap()),
        ("CreateElicitationResponse", serde_json::to_value(CreateElicitationResponse { action: ElicitationAction::Decline, meta: None }).unwrap()),
        ("CreateElicitationResponse", serde_json::to_value(CreateElicitationResponse { action: ElicitationAction::Cancel, meta: None }).unwrap()),
        ("CancelNotification", json!({"sessionId": "s"})),
        ("CancelRequestNotification", json!({"requestId": 3})),
        (
            "SetSessionConfigOptionRequest",
            serde_json::to_value(SetSessionConfigOptionRequest { session_id: "s".into(), config_id: "effort".into(), value: ConfigValue::Choice("high".into()), meta: None }).unwrap(),
        ),
        (
            "SetSessionConfigOptionRequest",
            serde_json::to_value(SetSessionConfigOptionRequest { session_id: "s".into(), config_id: "brave".into(), value: ConfigValue::Bool(true), meta: None }).unwrap(),
        ),
        ("SetSessionModeRequest", serde_json::to_value(SetSessionModeRequest { session_id: "s".into(), mode_id: "ask".into(), meta: None }).unwrap()),
        ("ResumeSessionRequest", serde_json::to_value(ResumeSessionRequest { session_id: "s".into(), cwd: "/soul".into(), mcp_servers: vec![], meta: None }).unwrap()),
        ("CloseSessionRequest", serde_json::to_value(CloseSessionRequest { session_id: "s".into(), meta: None }).unwrap()),
    ];
    // 配置项：读进来再写出去，仍要符合 schema（含分组、开关）
    for raw in [
        json!({"id": "effort", "name": "思考", "category": "thought_level", "type": "select", "currentValue": "high", "options": [{"value": "low", "name": "低"}, {"value": "high", "name": "高"}]}),
        json!({"id": "model", "name": "模型", "category": "model", "type": "select", "currentValue": "a", "options": [{"group": "g", "name": "一组", "options": [{"value": "a", "name": "A"}]}]}),
        json!({"id": "brave", "name": "大胆", "type": "boolean", "currentValue": true}),
    ] {
        let o: ConfigOption = serde_json::from_value(raw).unwrap();
        let v = serde_json::to_value(&o).unwrap();
        let errs = s.check("SessionConfigOption", &v);
        assert!(errs.is_empty(), "SessionConfigOption {v}：{errs:?}");
        let u = json!({"sessionId": "s", "update": {"sessionUpdate": "config_option_update", "configOptions": [v]}});
        let n: SessionNotification = serde_json::from_value(u).unwrap();
        let errs = s.check("SessionNotification", &serde_json::to_value(&n).unwrap());
        assert!(errs.is_empty(), "config_option_update：{errs:?}");
    }
    let mut bad = Vec::new();
    for (def, v) in &samples {
        for e in s.check(def, v) {
            bad.push(format!("{def} {v}：{e}"));
        }
    }
    assert!(bad.is_empty(), "不符合 schema：\n{}", bad.join("\n"));
}

#[test]
#[ignore = "要官方 schema（仓库外的 _ref/），见文件头"]
fn validator_rejects_broken_frames() {
    // 校验器本身得会报错，不然上面两条「全过」没有意义
    let s = Schema::load();
    assert!(!s.check("PromptRequest", &json!({"sessionId": "s"})).is_empty(), "缺 prompt");
    assert!(!s.check("PromptResponse", &json!({"stopReason": "nap"})).is_empty(), "未知的 stopReason");
    assert!(!s.check("SessionNotification", &json!({"sessionId": "s", "update": {"sessionUpdate": "tool_call", "title": "缺 id"}})).is_empty());
    assert!(!s.check("RequestPermissionResponse", &json!({"outcome": {"outcome": "selected"}})).is_empty(), "缺 optionId");
    assert!(!s.check("ContentBlock", &json!({"type": "text"})).is_empty(), "缺 text");
    assert!(s.check("ContentBlock", &json!({"type": "text", "text": "ok"})).is_empty());
}
