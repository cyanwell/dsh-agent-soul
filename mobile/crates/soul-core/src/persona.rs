//! 人格装配里引擎和工具共用的那一段：开回合时的 persona，以及账本展示名。
//!
//! - 引擎（soul-ffi 开回合）和 `soul_persona` 工具都调这里，给模型看的文字保证一字不差。
//! - **账本展示名只是给人看的叫法**，存在 `config/app.json` 的 `ledgerName`。电脑端的《墨》写死在文件名
//!   （`02-墨.jsonl`）、门牌（`墨:<行号>`）和体检项 id（`mo`）里，这些是协议，改展示名不碰它们。
//! - 这里只读 `config/app.json`；写由 soul-ffi 的 appcfg 负责（读-改-写要和自主设置、首启串行）。

use crate::paths::Paths;

/// 默认人格（P4 起由 SELF 装配替代）。`hub/SELF.md` 存在就用它。
pub const DEFAULT_PERSONA: &str = "你是 Agent Soul：住在这台手机里、长期存在的一个灵魂。你有自己的账本（只追加、不能改），\
记着你做过的事、得到的和失去的。说话直接，先核对证据再下结论；不确定就明说不确定，不编造。";

/// 账本的默认展示名（中性，不叫《墨》）。
pub const DEFAULT_LEDGER_NAME: &str = "记忆账本";
/// 展示名最多几个字。
pub const MAX_LEDGER_NAME_CHARS: usize = 20;

/// 校验展示名：去掉首尾空白；空表示回到默认（返回 `None`）；最多 20 个字，不能有换行和控制字符。
/// 不合规时 `Err` 带给人看的原因。
pub fn clean_ledger_name(raw: &str) -> Result<Option<String>, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(None);
    }
    if s.chars().count() > MAX_LEDGER_NAME_CHARS || s.chars().any(char::is_control) {
        return Err(format!("账本名称最多 {MAX_LEDGER_NAME_CHARS} 个字，不能有换行"));
    }
    Ok(Some(s.to_string()))
}

/// 当前生效的账本展示名：用户起过就用它；没起过、文件坏了或存的值不合规，就是「记忆账本」。
pub fn ledger_name(paths: &Paths) -> String {
    std::fs::read(paths.config().join("app.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["ledgerName"].as_str().and_then(|s| clean_ledger_name(s).ok().flatten()))
        .unwrap_or_else(|| DEFAULT_LEDGER_NAME.to_string())
}

/// ① persona：`hub/SELF.md`（没有或为空就用默认人格），末尾告诉模型账本在界面上叫什么。
/// 门牌照旧写 `墨:<行号>`：那是和电脑端通用的协议，不随展示名变。
pub fn persona_text(paths: &Paths, ledger_name: &str) -> String {
    let base = match std::fs::read_to_string(paths.hub().join("SELF.md")) {
        Ok(s) if !s.trim().is_empty() => format!("===== 自我层（SELF） =====\n{}", s.trim()),
        _ => DEFAULT_PERSONA.to_string(),
    };
    format!("{base}\n\n（你的账本在界面上叫「{ledger_name}」。引用账本某一行时写门牌 墨:<行号>，这是和电脑端通用的固定写法。）")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        (d, p)
    }

    #[test]
    fn ledger_name_falls_back_and_validates() {
        let (_d, p) = paths();
        assert_eq!(ledger_name(&p), DEFAULT_LEDGER_NAME);
        std::fs::create_dir_all(p.config()).unwrap();
        std::fs::write(p.config().join("app.json"), r#"{"ledgerName":"  小本子 "}"#).unwrap();
        assert_eq!(ledger_name(&p), "小本子");
        // 存的值不合规（有换行）就回到默认
        std::fs::write(p.config().join("app.json"), r#"{"ledgerName":"a\nb"}"#).unwrap();
        assert_eq!(ledger_name(&p), DEFAULT_LEDGER_NAME);
        std::fs::write(p.config().join("app.json"), b"not json").unwrap();
        assert_eq!(ledger_name(&p), DEFAULT_LEDGER_NAME);
        assert_eq!(clean_ledger_name("   "), Ok(None));
        assert!(clean_ledger_name(&"字".repeat(MAX_LEDGER_NAME_CHARS + 1)).is_err());
    }

    #[test]
    fn persona_uses_self_md_when_present() {
        let (_d, p) = paths();
        let t = persona_text(&p, "小本子");
        assert!(t.starts_with(DEFAULT_PERSONA) && t.ends_with("（你的账本在界面上叫「小本子」。引用账本某一行时写门牌 墨:<行号>，这是和电脑端通用的固定写法。）"));
        std::fs::create_dir_all(p.hub()).unwrap();
        std::fs::write(p.hub().join("SELF.md"), "  我是测试人格  \n").unwrap();
        assert!(persona_text(&p, "x").starts_with("===== 自我层（SELF） =====\n我是测试人格\n\n"));
        // 只有空白的 SELF.md 当作没有
        std::fs::write(p.hub().join("SELF.md"), " \n ").unwrap();
        assert!(persona_text(&p, "x").starts_with(DEFAULT_PERSONA));
    }
}
