//! 「自我层还差哪些占位符没填」——唯一的判定处（移植 v3 `kit/echo/placeholder.mjs`）。
//!
//! - 顺序固定：**先剔 HTML 注释，再找占位符**。v3 踩过的坑：反过来做，模板里的「填法」注释会被当成
//!   永远填不完的占位符，引导器卡在这一步，后面的步骤全都到不了。
//! - 占位符的样子跟着模板走。手机端用的是 v4 的 `hub/SELF.src.md`，占位符写成 `{助手名称}`；
//!   正文里的 `<sessionId>`、`<path>` 是说明文字，不是占位符。照搬 v3 的尖括号规则，
//!   引导器同样会永远卡住，所以这里认花括号。
//! - 长度 2–80，按 UTF-16 码元计（与 v3 的 JS 正则 `{2,80}` 一致），中间不含花括号和换行。

/// 剔掉 HTML 注释（含跨行）。没闭合的 `<!--` 原样保留（同 JS 的非贪婪正则）。
pub fn strip_html_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        match rest[start + 4..].find("-->") {
            Some(end) => {
                out.push_str(&rest[..start]);
                rest = &rest[start + 4 + end + 3..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// 列出还没填的占位符（去重，保持首次出现的顺序）。
pub fn find_placeholders(text: &str) -> Vec<String> {
    let clean = strip_html_comments(text);
    let chars: Vec<(usize, char)> = clean.char_indices().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1 != '{' {
            i += 1;
            continue;
        }
        let mut units = 0usize;
        let mut close = None;
        for (j, &(_, ch)) in chars.iter().enumerate().skip(i + 1) {
            if ch == '}' {
                if (2..=80).contains(&units) {
                    close = Some(j);
                }
                break;
            }
            if ch == '{' || ch == '\n' {
                break;
            }
            units += ch.len_utf16();
            if units > 80 {
                break;
            }
        }
        match close {
            Some(j) => {
                let p = &clean[chars[i].0..chars[j].0 + 1];
                if !out.iter().any(|x| x == p) {
                    out.push(p.to_string());
                }
                i = j + 1;
            }
            None => i += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_self_template_has_exactly_the_real_placeholders() {
        let t = crate::skeleton::TEMPLATES.iter().find(|t| t.path == "hub/SELF.src.md").unwrap();
        assert_eq!(find_placeholders(t.content), ["{助手名称}", "{用户称呼}"], "正文里的 <sessionId> 之类是说明文字，不能算占位符");
    }

    #[test]
    fn comments_are_stripped_before_matching() {
        let t = "<!-- 填法：把 {hub} 换成你实际的记忆中枢路径。\n跨行也算 {x2} -->\n名字：{助手名称}";
        assert_eq!(find_placeholders(t), ["{助手名称}"]);
        assert_eq!(find_placeholders("<!-- 没闭合 {名字}"), ["{名字}"], "没闭合的注释不剔");
    }

    #[test]
    fn length_and_shape_rules() {
        assert!(find_placeholders("{a}").is_empty(), "少于 2 个字符不算");
        assert_eq!(find_placeholders("{ab}{ab}"), ["{ab}"], "去重");
        assert!(find_placeholders("{跨\n行}").is_empty());
        assert_eq!(find_placeholders("{{嵌套}}"), ["{嵌套}"]);
        let long80 = format!("{{{}}}", "字".repeat(80));
        let long81 = format!("{{{}}}", "字".repeat(81));
        assert_eq!(find_placeholders(&long80).len(), 1);
        assert!(find_placeholders(&long81).is_empty());
        // 代理对按两个码元计：40 个表情 = 80 个码元，41 个就超了
        assert_eq!(find_placeholders(&format!("{{{}}}", "😀".repeat(40))).len(), 1);
        assert!(find_placeholders(&format!("{{{}}}", "😀".repeat(41))).is_empty());
    }
}
