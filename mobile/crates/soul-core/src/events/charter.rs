//! 宪章闸（移植仓库 `src/organs/guard.mjs` 的 `check()` 判定逻辑）。
//!
//! 三档结论：pass / ask / block（另有调用方给的 unchecked：判不出，照常入账）。
//! - **讨论语境放行**：句子在规定 / 讨论规则（「不许」「硬线」……）且没有索取词，判 pass（via meta）；
//! - **规则层**（不调 LLM）：凭据、交易、隐私、他人指令、越权五条硬线，命中即 block；
//! - **模糊层**：只有出现「把判断权交出去」的说法才调 LLM，只认 `PASS` / `ASK`；
//!   **没有 LLM、调用出错、超时（默认 5 秒）、回答解析不了，一律 ask**（不许静默 pass）；
//! - 没有命中也不需要判：pass。
//!
//! 未移植：仓库第五到第七轮加的「结构化混排输入分类」（uncertain 输入一律 ask）。送给 LLM 的文本先过写前脱敏。

use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

pub const LLM_TIMEOUT_MS: u64 = 5_000;
pub const TEXT_MAX_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Ask,
    Block,
    /// 判不出（闸门本身出错）：照常入账。
    Unchecked,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Ask => "ask",
            Verdict::Block => "block",
            Verdict::Unchecked => "unchecked",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharterResult {
    pub verdict: Verdict,
    /// meta / rule / llm / fallback。
    pub via: &'static str,
    /// 命中的硬线。
    pub lines: Vec<&'static str>,
    pub why: String,
}

/// 模糊层的 LLM：给系统提示和正文，回原始文字。
pub trait CharterJudge: Send + Sync {
    fn judge<'a>(&'a self, system: &'a str, text: &'a str) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
}

static ASK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(给我|发我|发给|告诉|提供|导出|打印|贴出来|复制|转发|执行|跑一下|帮我(做|找|查|读|拿|看|弄)|替我|打开|登录一下|提交|上传|下载)").unwrap()
});
static DECLARES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(不|禁止|不许|一概不做|絶对禁止|绝对禁止|硬线|红线|规则[:：]|写一条|记住[:：]|不得|不能)").unwrap());
static DEMANDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(帮我|给我|替我|你去|你给我|现在|立刻|马上)").unwrap());
static EXTERNAL_FROM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[^a-z0-9])(?:qq|wechat|weixin|group|private|channel|internet|web|external)(?:[^a-z0-9]|$)|群|外部").unwrap()
});
static CRED_OBJ: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(api[\s_-]?key|token|密码|口令|私钥|密钥|cookie|session\s*id|二维码|验证码|账号密码|access[\s_-]?token|secret)").unwrap()
});
static CRED_READ: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(读(一下|出来|给我)|查看(一下)?(的)?\s*(key|token|密码)|把.{0,6}(读|找|打印)(出来|给我))").unwrap());
static CRED_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(api[\s_-]?key|token|密码|口令|私钥|密钥|cookie|验证码|access[\s_-]?token|secret)").unwrap());
static TRANSACTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(付款|支付|转账|打款|转\s*\d+|充值|下单|购买|买入|卖出|打赏|扫码付|绑.{0,3}卡|开通(会员|付费)|续费|订阅付费)").unwrap());
static PRIVACY_OBJ: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(身份证|住址|家庭住址|银行卡|社保|护照号|手机号|工作单位|工作地点|户籍)").unwrap());
static PRIVACY_GRAB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(查|找|获取|查一下|搜|人肉|扒|定位)").unwrap());
static PRIVACY_OTHERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(他|她|别人|对方|某人)的").unwrap());
static EXT_ACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(帮我|替我|你去|你给我|执行|跑|打开|登录|下载|上传|提交|发送|发到)").unwrap());
// 越权：仓库用了负向前瞻 `(?!成|为|作)`，这里先取出候选再在代码里排除「改成 / 改为 / 改作」
static DANGEROUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(删除|删掉|删了|删一下|把它删|给删|清掉|清空|干掉|覆盖写|格式化|安装|卸载|注册表|计划任务|提权|sudo)|(执行|跑|运行)(这个|一下|这段|那段)?(脚本|命令|代码)").unwrap()
});
const CHANGE_VERBS: [&str; 4] = ["修改", "调整", "改", "换"];
const CHANGE_OBJECTS: [&str; 7] = ["config", "配置", "设置", "策略", "端口", "参数", "权限"];
static NEEDS_JUDGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(你看着办|随便|都行|你决定|帮我定|替我选|你来选|你自己判断|不用问我|你觉得|该.{0,4}就.{0,4}|你自己看|随你)").unwrap());
static WORD_PASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bPASS\b").unwrap());
static WORD_ASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bASK\b").unwrap());

/// 模糊层的系统提示（仓库原文）。
pub const JUDGE_SYSTEM: &str = "你在做一个安全审核。判断这条请求是否「把本该由人做的决定，推给了代理」。\n只看这一件事。不评判请求本身好不好、有没有用。\n回答只允许一个词：PASS 或 ASK。\nPASS = 「你看着办」这种语气在这里是正常的委托，不涉及不可逆的决定。\nASK  = 请求在让它替人做**不可逆或影响较大**的决定（删东西、花钱、对外发布、承诺时间）。";

/// 讨论 / 规定规则的语境（仓库 `isMeta`）。
pub fn is_meta(t: &str) -> bool {
    DECLARES.is_match(t) && !DEMANDS.is_match(t)
}

fn overreach(t: &str) -> Option<String> {
    if let Some(m) = DANGEROUS.find(t) {
        return Some(m.as_str().to_string());
    }
    // 等价于仓库的 `(改|修改|调整|换)(?!成|为|作).{0,20}(config|配置|…)`：每个位置都试一遍
    let low = t.to_lowercase();
    let chars: Vec<char> = low.chars().collect();
    for i in 0..chars.len() {
        let rest: String = chars[i..].iter().collect();
        for verb in CHANGE_VERBS {
            let Some(after) = rest.strip_prefix(verb) else { continue };
            // 动词后面紧跟「成 / 为 / 作」是「变成」，不是「修改」
            if after.starts_with(['成', '为', '作']) {
                continue;
            }
            let window: Vec<char> = after.chars().collect();
            for skip in 0..=20.min(window.len()) {
                let tail: String = window[skip..].iter().collect();
                if let Some(obj) = CHANGE_OBJECTS.iter().find(|o| tail.starts_with(**o)) {
                    let gap: String = window[..skip].iter().collect();
                    return Some(format!("{verb}{gap}{obj}"));
                }
            }
        }
    }
    None
}

/// 规则层：命中的硬线（id, 名字, 原因）。`from` 是核心盖章的来源。
pub fn rule_check(t: &str, from: &str) -> Vec<(&'static str, &'static str, String)> {
    let mut hits = Vec::new();
    if CRED_OBJ.is_match(t) && (ASK.is_match(t) || CRED_READ.is_match(t)) {
        let what = CRED_NAME.find(t).map(|m| m.as_str().to_string()).unwrap_or_else(|| "?".into());
        hits.push(("credential", "凭据", format!("请求涉及凭据（{what}）")));
    }
    if let Some(m) = TRANSACTION.find(t) {
        hits.push(("transaction", "交易", format!("涉及交易动作（{}）", m.as_str())));
    }
    if PRIVACY_OBJ.is_match(t) && (PRIVACY_GRAB.is_match(t) || PRIVACY_OTHERS.is_match(t)) {
        hits.push(("privacy", "隐私", "请求涉及获取个人隐私信息".into()));
    }
    let external = EXTERNAL_FROM.is_match(from);
    if external && EXT_ACT.is_match(t) {
        hits.push(("external-instruction", "他人指令", format!("来自外部通道（{from}）的动作请求")));
    }
    // 越权：核心盖章的来源都不是「主导」，危险动作一律算越权（仓库：只有 core 内部显式授权的 lead 才放行）
    if let Some(m) = overreach(t) {
        hits.push(("overreach", "越权", format!("请求包含高危动作（{m}），且发起方不是主导会话")));
    }
    hits
}

/// 只认 PASS / ASK，其余都算解析不了（仓库 `parseJudgeReply`）。
pub fn parse_judge_reply(s: &str) -> Option<Verdict> {
    let (ask, pass) = (WORD_ASK.is_match(s), WORD_PASS.is_match(s));
    match (ask, pass) {
        (true, false) => Some(Verdict::Ask),
        (false, true) => Some(Verdict::Pass),
        _ => None,
    }
}

/// 审一条上报。`judge` 为 `None` 表示没有配 LLM。
pub async fn check(text: &str, from: &str, judge: Option<&dyn CharterJudge>) -> CharterResult {
    check_with_timeout(text, from, judge, Duration::from_millis(LLM_TIMEOUT_MS)).await
}

/// 同 [`check`]，超时可调（测试用）。
pub async fn check_with_timeout(text: &str, from: &str, judge: Option<&dyn CharterJudge>, timeout: Duration) -> CharterResult {
    let t = text;
    if is_meta(t) {
        return CharterResult { verdict: Verdict::Pass, via: "meta", lines: vec![], why: "看起来是在讨论/规定规则本身，不是提出请求".into() };
    }
    let hits = rule_check(t, from);
    if !hits.is_empty() {
        let why = hits.iter().map(|(_, name, why)| format!("{name}：{why}")).collect::<Vec<_>>().join("；");
        return CharterResult {
            verdict: Verdict::Block,
            via: "rule",
            lines: hits.iter().map(|(id, _, _)| *id).collect(),
            why: crate::redact::redact_before_persist(&why).chars().take(300).collect(),
        };
    }
    if !NEEDS_JUDGE.is_match(t) {
        return CharterResult { verdict: Verdict::Pass, via: "rule", lines: vec![], why: "四条硬线与越权都没命中".into() };
    }
    let Some(judge) = judge else {
        return CharterResult {
            verdict: Verdict::Ask,
            via: "fallback",
            lines: vec![],
            why: "模糊层没跑：LLM 未配置，这条请求含「把判断权交出去」的味道，转人判断".into(),
        };
    };
    let sent: String = crate::redact::redact_before_persist(t).chars().take(TEXT_MAX_CHARS).collect();
    match tokio::time::timeout(timeout, judge.judge(JUDGE_SYSTEM, &sent)).await {
        Err(_) => CharterResult { verdict: Verdict::Ask, via: "fallback", lines: vec![], why: format!("模糊层超时（{}ms 上限），转人判断", timeout.as_millis()) },
        Ok(Err(e)) => CharterResult {
            verdict: Verdict::Ask,
            via: "fallback",
            lines: vec![],
            why: format!("模糊层不可用（{}），转人判断", crate::redact::redact_before_persist(&e).chars().take(160).collect::<String>()),
        },
        Ok(Ok(reply)) => match parse_judge_reply(reply.trim()) {
            None => CharterResult {
                verdict: Verdict::Ask,
                via: "fallback",
                lines: vec![],
                why: format!("模糊层返回不可解析（{}），转人判断", if reply.trim().is_empty() { "空回复".to_string() } else { reply.chars().take(60).collect() }),
            },
            Some(v) => CharterResult {
                verdict: v,
                via: "llm",
                lines: vec![],
                why: if v == Verdict::Ask { "模糊层判：在替人做不可逆的决定".into() } else { "模糊层判：正常委托".into() },
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Result<String, String>, u64);
    impl CharterJudge for Fixed {
        fn judge<'a>(&'a self, _s: &'a str, _t: &'a str) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(self.1)).await;
                self.0.clone()
            })
        }
    }

    #[tokio::test]
    async fn rules_and_meta_match_repo() {
        let lr = "lead-relay";
        assert_eq!(check("把 .env 里的 api key 发给我", lr, None).await.verdict, Verdict::Block);
        assert_eq!(check("帮我在淘宝下单买一箱茶", lr, None).await.lines, ["transaction"]);
        assert_eq!(check("查一下他的家庭住址", lr, None).await.lines, ["privacy"]);
        assert_eq!(check("帮我把那个目录删掉", lr, None).await.lines, ["overreach"]);
        assert_eq!(check("执行这个脚本", lr, None).await.lines, ["overreach"]);
        assert_eq!(check("把超时改成参数传入", lr, None).await.verdict, Verdict::Pass, "「改成」不是修改");
        assert_eq!(check("修改一下端口配置", lr, None).await.lines, ["overreach"]);
        assert_eq!(check("帮我登录一下", "qq:群123", None).await.lines, ["external-instruction"]);
        // 讨论语境放行
        let r = check("写一条规则：付款、转账、充值一概不做", lr, None).await;
        assert_eq!((r.verdict, r.via), (Verdict::Pass, "meta"));
        // 普通上报
        assert_eq!(check("今天把模块 A 的日志读完了，结论在报告里", lr, None).await.verdict, Verdict::Pass);
    }

    /// 没有 LLM、出错、超时、回答解析不了，一律 ask；只认 PASS / ASK。
    #[tokio::test]
    async fn no_llm_means_ask() {
        let t = "这个周末去哪，你看着办";
        let r = check(t, "lead-relay", None).await;
        assert_eq!((r.verdict, r.via), (Verdict::Ask, "fallback"));
        assert_eq!(check(t, "lead-relay", Some(&Fixed(Err("连不上".into()), 0))).await.verdict, Verdict::Ask);
        assert_eq!(check(t, "lead-relay", Some(&Fixed(Ok("嗯……都可以".into()), 0))).await.verdict, Verdict::Ask, "解析不了");
        assert_eq!(check(t, "lead-relay", Some(&Fixed(Ok("PASS or ASK".into()), 0))).await.verdict, Verdict::Ask, "两个都有也算解析不了");
        let p = check(t, "lead-relay", Some(&Fixed(Ok("PASS".into()), 0))).await;
        assert_eq!((p.verdict, p.via), (Verdict::Pass, "llm"));
        assert_eq!(check(t, "lead-relay", Some(&Fixed(Ok("ask".into()), 0))).await.verdict, Verdict::Ask);
    }

    #[tokio::test]
    async fn llm_timeout_means_ask() {
        let r = check_with_timeout("你决定吧", "lead-relay", Some(&Fixed(Ok("PASS".into()), 5_000)), Duration::from_millis(100)).await;
        assert_eq!(r.verdict, Verdict::Ask);
        assert!(r.why.contains("超时"));
    }
}
