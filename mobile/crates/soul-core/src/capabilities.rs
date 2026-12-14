//! 运行时能力清单（DESIGN.md §2.6；照仓库 `web/capabilities.mjs` 的 12 个 id 与字段 `{id, name, needs, available, why}`）。
//!
//! **工具不许编造**（SANDBOX 判据③）：每一项可用与否、为什么不可用，都由传进来的探测结果 [`Probe`] 推出来，
//! 不写死；探测结果变了，输出跟着变（`why_from_probe`）。可用时 `why` 为空。

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    /// 索引的 meta.json 在不在。
    pub index_built: bool,
    pub llm_ready: bool,
    /// LLM 不可用的原因（来自供应商状态）。
    pub llm_reason: Option<String>,
    pub keyless: bool,
    pub key_source: String,
    pub provider: String,
    pub model: String,
    pub autonomy_enabled: bool,
    /// Keystore 能不能用（密钥都解得开）。
    pub keystore_ok: bool,
    pub notifications_granted: bool,
    /// 能不能挂前台服务保活回合。
    pub foreground_service_ok: bool,
    /// WorkManager 周期心跳是否已排期。
    pub periodic_scheduled: bool,
    /// 已经和电脑配对（`config/link.json` 有地址和类型）。
    pub desktop_paired: bool,
    /// 配对失效、要重新配对。
    pub desktop_needs_repair: bool,
    /// 记忆同步的模式（`config/memsync.json`）：`off` / `pull` / `push` / `both`。空串按 `off`。
    pub memsync_mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    pub id: &'static str,
    pub name: &'static str,
    pub needs: &'static str,
    pub available: bool,
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub items: Vec<Capability>,
    pub llm_ready: bool,
    pub keyless: bool,
    pub key_source: String,
    pub provider: String,
    pub model: String,
}

fn f(id: &'static str, name: &'static str, needs: &'static str, available: bool, why: impl FnOnce() -> String) -> Capability {
    Capability { id, name, needs, available, why: if available { None } else { Some(why()) } }
}

/// 内核跑在哪个系统上：手机端追加的几项（密钥保管、后台回合、定时心跳）的名字和原因按系统写。
/// 编译目标决定，不靠界面上报：鸿蒙的目标三元组是 `*-linux-ohos`（`target_os = "linux"`、`target_env = "ohos"`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Android,
    Ios,
    Ohos,
    /// 主机（开发机上跑测试）：文字按安卓。
    Other,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else if cfg!(target_env = "ohos") {
            Self::Ohos
        } else {
            Self::Other
        }
    }
}

/// 按内核实际跑的系统出清单。
pub fn report(p: &Probe) -> Report {
    report_for(p, Platform::current())
}

/// 手机端追加的 4 项：名字和不可用的原因按系统写（`periodic_scheduled` 等探测值由各端平台层上报）。
fn device_items(p: &Probe, platform: Platform) -> [Capability; 4] {
    let (keystore, keystore_why) = match platform {
        Platform::Ios => ("iOS 钥匙串密钥保管", "有密钥解不开：需要重新输入（换机、从备份恢复到别的设备或钥匙串被清空）"),
        Platform::Ohos => ("系统密钥保管", "有密钥解不开：需要重新输入（换机、恢复出厂或系统密钥被清空）"),
        Platform::Android | Platform::Other => ("Android Keystore 密钥保管", "有密钥解不开：需要重新输入（换机、恢复出厂或 Keystore 被清空）"),
    };
    let (bg, bg_why) = match platform {
        Platform::Ios => ("回合在后台继续（系统给的后台时间）", "系统没给后台时间：切到后台后回合可能被暂停，回到前台会接着处理"),
        Platform::Ohos => ("回合在后台继续", "系统没给后台运行的许可：切到后台后回合可能被暂停，回到前台会接着处理"),
        Platform::Android | Platform::Other => ("回合在后台继续（前台服务保活）", "系统不让挂前台服务（例如 Android 15 的 dataSync 时长用完）"),
    };
    let (beat, beat_why) = match platform {
        Platform::Ios => ("定时心跳（BGTaskScheduler）", "后台刷新还没排上：打开 App 一次会向系统申请，什么时候跑由系统决定；系统设置里关了「后台 App 刷新」就不会跑"),
        Platform::Ohos => (
            "定时心跳（App 活着时）",
            "鸿蒙的后台周期任务暂时排不上：后台任务跑在单独的进程里，拿不到 App 的引擎。现在只在 App 活着时按策略定时做",
        ),
        Platform::Android | Platform::Other => ("定时心跳（WorkManager）", "周期任务还没排期（打开 App 一次就会排上）"),
    };
    [
        f("keystore", keystore, "device", p.keystore_ok, || keystore_why.into()),
        f("notifications", "通知（回合进行中、等你回答）", "permission", p.notifications_granted, || "没有通知权限：回合照常跑，只是通知栏看不到".into()),
        f("background-turns", bg, "device", p.foreground_service_ok, || bg_why.into()),
        f("periodic-heartbeat", beat, "device", p.periodic_scheduled, || beat_why.into()),
    ]
}

/// 手机端追加的「连接电脑」两项（内核#C-10）：和电脑配对、记忆同步。可用与否由配对状态和同步模式推出。
fn link_items(p: &Probe) -> [Capability; 2] {
    let link_why = || {
        if p.desktop_needs_repair {
            "配对失效了：重新配对一次（电脑那边换了令牌或者撤销了这台手机）".into()
        } else {
            "还没配对：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），再在手机上配对".into()
        }
    };
    let linked = p.desktop_paired && !p.desktop_needs_repair;
    let mode = if p.memsync_mode.is_empty() { "off" } else { p.memsync_mode.as_str() };
    [
        f("desktop-link", "连接电脑（局域网配对：看电脑上的会话、发消息过去）", "pairing", linked, link_why),
        f("memory-sync", "记忆同步与独立（和电脑互相拉取 / 推送账本）", "pairing", linked && mode != "off", || {
            if !linked { format!("先连接电脑：{}", link_why()) } else { "默认关闭：在 设置 → 连接电脑 → 记忆同步 中打开".into() }
        }),
    ]
}

/// 指定系统出清单（测试各系统的文字用）。
pub fn report_for(p: &Probe, platform: Platform) -> Report {
    let no_llm = || p.llm_reason.clone().unwrap_or_else(|| "还没配好模型（到设置里填 Key，或选本机免 key 的服务）".into());
    let mut items = vec![
        f("echo", "ECHO 记忆检索（词面 / 原文回取）", "index", p.index_built, || "索引还没建（心跳 S2 会自动建）".into()),
        f("memory-graph", "ECHO 记忆图谱（联想检索）", "graph", false, || "P7：手机端还没做".into()),
        f("semantic-search", "本地语义向量检索", "local-model", false, || "P7：手机端还没做".into()),
        f("huanqi", "换气系统（步数上限与死循环熔断、水位自动压缩与检查点、停滞检测、手动换气）", "none", true, String::new),
        f("persona", "人格层与自我层（SELF.md / 书房 / 账本）", "none", true, String::new),
        f("local-chat", "本地对话与代理回合", "llm", p.llm_ready, no_llm),
        f("mobile-chat", "手机通道（局域网配对）", "host", false, || "这是电脑端给手机开的通道，手机自己不提供；手机这一侧见「连接电脑」（desktop-link）".into()),
        f("aurabot-native", "Aurabot Native（QQ 社交闭环）", "host", false, || "需要桌面宿主".into()),
        f("rust-kernel", "Rust 原生内核（agent-soul-kernel）", "host", false, || "需要桌面宿主（手机端整个核心就是 Rust，不另挂内核）".into()),
        f("hosts", "多平台宿主接入（DSH / Antigravity / Claude Code / Codex / OpenClaw）", "host", false, || "需要桌面宿主（仓库里永远标为可用，手机端改为不可用）".into()),
        f("guard-fuzzy", "宪章审核 · 模糊判断层（规则层常驻，无需模型）", "llm", p.llm_ready, no_llm),
        f("autonomy", "自主唤醒（后台定时，默认关闭）", "llm", p.autonomy_enabled && p.llm_ready, || {
            if !p.autonomy_enabled { "默认关闭：在 设置 → 自主 中打开".into() } else { format!("开关已开，但{}", no_llm()) }
        }),
    ];
    // 手机端追加
    items.extend(device_items(p, platform));
    items.extend(link_items(p));
    Report { items, llm_ready: p.llm_ready, keyless: p.keyless, key_source: p.key_source.clone(), provider: p.provider.clone(), model: p.model.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get<'a>(r: &'a Report, id: &str) -> &'a Capability {
        r.items.iter().find(|c| c.id == id).unwrap()
    }

    /// 手机端追加的几项按系统写：鸿蒙的定时心跳不说「打开 App 就会排上」；三个系统的 id 和顺序一样。
    #[test]
    fn device_items_follow_platform() {
        let p = Probe::default();
        let beat = |pl| get(&report_for(&p, pl), "periodic-heartbeat").clone();
        let (a, i, o) = (beat(Platform::Android), beat(Platform::Ios), beat(Platform::Ohos));
        assert!(a.name.contains("WorkManager") && a.why.as_deref().unwrap().contains("打开 App 一次就会排上"));
        assert!(i.name.contains("BGTaskScheduler") && i.why.as_deref().unwrap().contains("由系统决定"));
        assert!(o.why.as_deref().unwrap().contains("暂时排不上") && !o.why.as_deref().unwrap().contains("打开 App 一次就会排上"));
        assert!(get(&report_for(&p, Platform::Ios), "keystore").name.contains("钥匙串"));
        assert_eq!(report_for(&p, Platform::Other), report_for(&p, Platform::Android), "主机上的文字按安卓");
        let ids = |pl| report_for(&p, pl).items.iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(ids(Platform::Ios), ids(Platform::Android));
        assert_eq!(ids(Platform::Ohos), ids(Platform::Android));
        // 排上了就不给原因
        let ok = Probe { periodic_scheduled: true, ..Default::default() };
        assert!(get(&report_for(&ok, Platform::Ohos), "periodic-heartbeat").why.is_none());
    }

    /// 工具不许编造：探测结果变了，可用与否和原因跟着变；可用时 why 为空。
    #[test]
    fn why_from_probe() {
        let mut p = Probe { index_built: false, llm_ready: false, llm_reason: Some("还没有填 API Key".into()), ..Default::default() };
        let r = report(&p);
        assert_eq!(r.items.len(), 18, "仓库 12 个 + 手机端 6 个（设备 4 个、连接电脑 2 个）");
        let mut ids: Vec<&str> = r.items.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 18);
        assert_eq!(get(&r, "local-chat").why.as_deref(), Some("还没有填 API Key"), "原因来自探测，不是写死的");
        assert!(!get(&r, "echo").available && get(&r, "echo").why.is_some());
        assert!(get(&r, "persona").available && get(&r, "persona").why.is_none());
        assert!(!get(&r, "hosts").available, "手机端没有宿主");
        // 探测变了，输出跟着变
        p.llm_ready = true;
        p.llm_reason = None;
        p.index_built = true;
        p.autonomy_enabled = true;
        p.keystore_ok = true;
        let r = report(&p);
        for id in ["local-chat", "guard-fuzzy", "echo", "autonomy", "keystore"] {
            assert!(get(&r, id).available && get(&r, id).why.is_none(), "{id}");
        }
        p.llm_reason = Some("密钥需要重新输入".into());
        p.llm_ready = false;
        let r = report(&p);
        assert!(get(&r, "autonomy").why.as_deref().unwrap().contains("密钥需要重新输入"));
        for c in &r.items {
            assert_eq!(c.available, c.why.is_none(), "{}：可用时 why 为空，不可用时必须说原因", c.id);
        }
    }

    /// 连接电脑、记忆同步两项（内核#C-10）：没配对、配对失效、同步关着、同步开着，各自给对原因。
    #[test]
    fn link_items_follow_pairing_and_mode() {
        let st = |paired: bool, repair: bool, mode: &str| {
            let r = report(&Probe { desktop_paired: paired, desktop_needs_repair: repair, memsync_mode: mode.into(), ..Default::default() });
            (get(&r, "desktop-link").clone(), get(&r, "memory-sync").clone())
        };
        let (l, m) = st(false, false, "");
        assert!(!l.available && l.why.as_deref().unwrap().contains("/pairing"));
        assert!(!m.available && m.why.as_deref().unwrap().starts_with("先连接电脑"));
        let (l, m) = st(true, true, "both");
        assert!(!l.available && l.why.as_deref().unwrap().contains("重新配对") && !m.available);
        let (l, m) = st(true, false, "off");
        assert!(l.available && l.why.is_none());
        assert!(!m.available && m.why.as_deref().unwrap().contains("默认关闭"));
        let (_, m) = st(true, false, "pull");
        assert!(m.available && m.why.is_none());
        // 说明不再是过时的那两句
        let r = report(&Probe::default());
        assert!(get(&r, "huanqi").name.contains("压缩") && !get(&r, "huanqi").name.contains("LoopGuard"));
        assert!(get(&r, "mobile-chat").why.as_deref().unwrap().contains("desktop-link"));
    }
}
