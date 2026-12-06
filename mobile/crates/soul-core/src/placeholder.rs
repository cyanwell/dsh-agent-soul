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

/// 首启向导：把占位符换成答案（只换还没填的；HTML 注释里的说明文字不动）。返回换掉了几个。
pub fn fill(text: &str, answers: &[(&str, &str)]) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut n = 0;
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        let (body, tail) = rest.split_at(start);
        let (b, k) = fill_plain(body, answers);
        out.push_str(&b);
        n += k;
        match tail.find("-->") {
            Some(end) => {
                out.push_str(&tail[..end + 3]);
                rest = &tail[end + 3..];
            }
            None => {
                // 没闭合的注释不算注释（同 strip_html_comments），里面的占位符照常填，判定处和这里口径一致
                let (b, k) = fill_plain(tail, answers);
                out.push_str(&b);
                n += k;
                rest = "";
            }
        }
    }
    let (b, k) = fill_plain(rest, answers);
    out.push_str(&b);
    (out, n + k)
}

fn fill_plain(text: &str, answers: &[(&str, &str)]) -> (String, usize) {
    let mut s = text.to_string();
    let mut n = 0;
    for (ph, v) in answers {
        let c = s.matches(ph).count();
        if c > 0 && !v.trim().is_empty() {
            s = s.replace(ph, v.trim());
            n += c;
        }
    }
    (s, n)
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

    /// 首启向导填占位符：注释里的说明文字不动，填完之后判定处不再报（两处口径一致）。
    #[test]
    fn fill_replaces_outside_comments_only_and_matches_finder() {
        let t = "<!-- 填法：{助手名称} 写名字 -->\n名字：{助手名称}，称呼：{用户称呼}，再说一次 {助手名称}";
        let (out, n) = fill(t, &[("{助手名称}", " 小墨 "), ("{用户称呼}", "你")]);
        assert_eq!(n, 3);
        assert_eq!(out, "<!-- 填法：{助手名称} 写名字 -->\n名字：小墨，称呼：你，再说一次 小墨");
        assert!(find_placeholders(&out).is_empty(), "{out}");
        // 没闭合的注释：判定处照常认里面的占位符，填的时候也照常填
        let (out, n) = fill("<!-- 没闭合 {助手名称}", &[("{助手名称}", "小墨")]);
        assert_eq!((out.as_str(), n), ("<!-- 没闭合 小墨", 1));
        assert!(find_placeholders(&out).is_empty());
        // 空答案不填
        let (out, n) = fill("{用户称呼}", &[("{用户称呼}", "  ")]);
        assert_eq!((out.as_str(), n), ("{用户称呼}", 0));
        // 随包的模板填完就干净
        let tpl = crate::skeleton::TEMPLATES.iter().find(|t| t.path == "hub/SELF.src.md").unwrap();
        let (out, n) = fill(tpl.content, &[("{助手名称}", "小墨"), ("{用户称呼}", "你")]);
        assert!(n >= 2, "{n}");
        assert!(find_placeholders(&out).is_empty());
    }
}
