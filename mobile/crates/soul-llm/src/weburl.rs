//! 只认 http / https 的严格网址解析，替代仓库里的 `new URL()`。
//!
//! 不引 `url` 库（它会带进一串 ICU 依赖）。对常规地址，结果与浏览器的 `new URL()` 一致：
//! 协议和主机名转小写、去掉默认端口、`origin + pathname` 去尾斜杠。
//! 不常规的写法一律拒绝，而不是去猜：八进制 / 十六进制 / 缩写的 IP（`0x7f.1`、`127.1`）、中文域名、
//! 反斜杠、`.` / `..` 路径段、空白和控制字符。这样拿去做防 SSRF 判定时不会被绕过。

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Http,
    Https,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Host {
    Domain(String),
    V4(Ipv4Addr),
    V6(Ipv6Addr),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebUrl {
    pub scheme: Scheme,
    pub host: Host,
    /// 显式写出且不是默认值的端口。
    pub port: Option<u16>,
    /// 以 `/` 开头。
    pub path: String,
    pub has_userinfo: bool,
    /// `?` 后面有内容（只有一个 `?` 时与浏览器一样当作没有）。
    pub has_query: bool,
    pub has_fragment: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    /// 解析不了。
    Invalid,
    /// 能解析，但不是 http / https。
    UnsupportedScheme,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UrlError::Invalid => "格式无效",
            UrlError::UnsupportedScheme => "只支持 http:// 或 https://",
        })
    }
}

fn split_scheme(s: &str) -> Result<(Scheme, &str), UrlError> {
    let Some(colon) = s.find(':') else { return Err(UrlError::Invalid) };
    let scheme = &s[..colon];
    let valid_scheme = scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid_scheme {
        return Err(UrlError::Invalid);
    }
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "http" => Scheme::Http,
        "https" => Scheme::Https,
        _ => return Err(UrlError::UnsupportedScheme),
    };
    let rest = s[colon + 1..].strip_prefix("//").ok_or(UrlError::Invalid)?;
    Ok((scheme, rest))
}

/// 严格的点分十进制 IPv4：4 段、每段 0–255、不带前导零。
fn strict_ipv4(s: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
            return None;
        }
        octets[i] = p.parse().ok()?;
    }
    Some(Ipv4Addr::from(octets))
}

fn parse_host(h: &str) -> Result<Host, UrlError> {
    if let Some(inner) = h.strip_prefix('[') {
        let inner = inner.strip_suffix(']').ok_or(UrlError::Invalid)?;
        // 不收区域 id（%eth0）
        return inner.parse::<Ipv6Addr>().map(Host::V6).map_err(|_| UrlError::Invalid);
    }
    if h.is_empty() || h.len() > 253 {
        return Err(UrlError::Invalid);
    }
    let lower = h.to_ascii_lowercase();
    if !lower.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')) {
        return Err(UrlError::Invalid);
    }
    // 浏览器把「最后一段是数字」的主机名当 IPv4 解析（127.1、0x7f.0.0.1 都会变成 127.0.0.1）；
    // 这里只认规范写法，其余拒绝，免得绕过地址判定。
    let last = lower.trim_end_matches('.').rsplit('.').next().unwrap_or("");
    let numeric_last = !last.is_empty() && (last.bytes().all(|b| b.is_ascii_digit()) || last.starts_with("0x"));
    if numeric_last {
        return strict_ipv4(&lower).map(Host::V4).ok_or(UrlError::Invalid);
    }
    if lower.split('.').any(|label| label.len() > 63) || lower.starts_with('.') || lower.contains("..") {
        return Err(UrlError::Invalid);
    }
    Ok(Host::Domain(lower))
}

impl WebUrl {
    pub fn parse(input: &str) -> Result<WebUrl, UrlError> {
        let s = input.trim();
        if s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
            return Err(UrlError::Invalid);
        }
        let (scheme, rest) = split_scheme(s)?;
        let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        let after = &rest[auth_end..];

        let (has_userinfo, hostport) = match authority.rfind('@') {
            Some(at) => (true, &authority[at + 1..]),
            None => (false, authority),
        };
        let (host_str, port_str) = if hostport.starts_with('[') {
            let close = hostport.find(']').ok_or(UrlError::Invalid)?;
            let rest = &hostport[close + 1..];
            let port = match rest.strip_prefix(':') {
                Some(p) => Some(p),
                None if rest.is_empty() => None,
                None => return Err(UrlError::Invalid),
            };
            (&hostport[..=close], port)
        } else {
            match hostport.rfind(':') {
                Some(c) => (&hostport[..c], Some(&hostport[c + 1..])),
                None => (hostport, None),
            }
        };
        let host = parse_host(host_str)?;
        let default_port = match scheme {
            Scheme::Http => 80,
            Scheme::Https => 443,
        };
        let port = match port_str {
            None | Some("") => None,
            Some(p) => {
                if !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 5 {
                    return Err(UrlError::Invalid);
                }
                let n: u32 = p.parse().map_err(|_| UrlError::Invalid)?;
                if n == 0 || n > 65535 {
                    return Err(UrlError::Invalid);
                }
                (n as u16 != default_port).then_some(n as u16)
            }
        };

        let frag_at = after.find('#');
        let (before_frag, fragment) = match frag_at {
            Some(i) => (&after[..i], &after[i + 1..]),
            None => (after, ""),
        };
        let (path, query) = match before_frag.find('?') {
            Some(i) => (&before_frag[..i], &before_frag[i + 1..]),
            None => (before_frag, ""),
        };
        let path = if path.is_empty() { "/" } else { path };
        if path.split('/').any(|seg| seg == "." || seg == ".." || seg.eq_ignore_ascii_case("%2e") || seg.eq_ignore_ascii_case("%2e%2e")) {
            return Err(UrlError::Invalid);
        }
        Ok(WebUrl {
            scheme,
            host,
            port,
            path: path.to_string(),
            has_userinfo,
            has_query: !query.is_empty(),
            has_fragment: !fragment.is_empty(),
        })
    }

    /// 主机名（小写，IPv6 不带方括号），对应 `URL.hostname` 去掉方括号。
    pub fn hostname(&self) -> String {
        match &self.host {
            Host::Domain(d) => d.clone(),
            Host::V4(ip) => ip.to_string(),
            Host::V6(ip) => ip.to_string(),
        }
    }

    pub fn effective_port(&self) -> u16 {
        self.port.unwrap_or(match self.scheme {
            Scheme::Http => 80,
            Scheme::Https => 443,
        })
    }

    /// `URL.origin`。
    pub fn origin(&self) -> String {
        let scheme = match self.scheme {
            Scheme::Http => "http",
            Scheme::Https => "https",
        };
        let host = match &self.host {
            Host::V6(ip) => format!("[{ip}]"),
            _ => self.hostname(),
        };
        match self.port {
            Some(p) => format!("{scheme}://{host}:{p}"),
            None => format!("{scheme}://{host}"),
        }
    }

    /// `(origin + pathname)` 去掉结尾的斜杠。
    pub fn clean_base(&self) -> String {
        format!("{}{}", self.origin(), self.path).trim_end_matches('/').to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_urls_match_browser() {
        let u = WebUrl::parse("  HTTPS://API.DeepSeek.com:443/v1/  ").unwrap();
        assert_eq!((u.origin().as_str(), u.clean_base().as_str()), ("https://api.deepseek.com", "https://api.deepseek.com/v1"));
        let u = WebUrl::parse("http://192.168.1.10:11434/v1").unwrap();
        assert_eq!((u.hostname().as_str(), u.effective_port(), u.clean_base().as_str()), ("192.168.1.10", 11434, "http://192.168.1.10:11434/v1"));
        let u = WebUrl::parse("http://[::1]:8000").unwrap();
        assert_eq!((u.hostname().as_str(), u.origin().as_str(), u.path.as_str()), ("::1", "http://[::1]:8000", "/"));
        assert!(!WebUrl::parse("https://a.example/?").unwrap().has_query, "只有一个 ? 当作没有");
        assert!(WebUrl::parse("https://a.example/x?q=1").unwrap().has_query);
        assert!(WebUrl::parse("https://a.example/#top").unwrap().has_fragment);
        assert!(WebUrl::parse("https://u:p@a.example/").unwrap().has_userinfo);
        assert_eq!(WebUrl::parse("http://localhost:1234/v1").unwrap().host, Host::Domain("localhost".into()));
    }

    #[test]
    fn unusual_forms_are_rejected() {
        assert_eq!(WebUrl::parse("ftp://a.example/"), Err(UrlError::UnsupportedScheme));
        for bad in [
            "", "api.deepseek.com", "https://", "https:///x", "https://a b.com", "https://a.example\\x",
            "http://0x7f.0.0.1/", "http://127.1/", "http://2130706433/", "http://0251.0376.0.1/", "http://010.0.0.1/",
            "http://256.0.0.1/", "https://例子.cn/v1", "https://a.example/../x", "https://a.example/./x",
            "https://a.example:0/", "https://a.example:65536/", "https://a.example:12a/", "http://[fe80::1%25eth0]/",
            "https://a..b/", "javascript:alert(1)",
        ] {
            assert!(WebUrl::parse(bad).is_err(), "应拒绝：{bad:?}");
        }
    }
}
