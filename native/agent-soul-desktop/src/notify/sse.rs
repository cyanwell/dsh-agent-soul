//! 增量 SSE（`text/event-stream`）解析器，按 WHATWG 规范逐行处理：
//! - 行尾支持 LF、CRLF 和单独的 CR，`\r\n` 被劈在两个分片之间也能正确识别；
//! - 多行 `data:` 按 `\n` 拼接，空行派发事件；
//! - `:` 开头的注释行（心跳 `: ping`）单独报告，不产生事件；
//! - 支持 `event:` / `id:` / `retry:` 字段，流首 UTF-8 BOM 会被去掉；
//! - 按完整行解码 UTF-8，中文多字节序列被任意切开也不会乱码。
//!
//! ★ 与 `api.rs` 里给 `/api/turn` 用的 `SseStreamParser` 分开：那个直接产出对话事件，
//!   这里只做协议层，事件含义交给调用方，便于单独测试。

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseItem {
    /// 一条完整事件；`event` 为空表示默认的 `message` 类型。
    Event {
        event: String,
        data: String,
        id: Option<String>,
    },
    /// 注释行（去掉开头的 `:` 与空格），例如心跳 `ping`。
    Comment(String),
    /// 服务端建议的重连间隔（毫秒）。
    Retry(u64),
}

#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    after_cr: bool,
    first_line_done: bool,
    discarding_line: bool,
    data: String,
    has_data: bool,
    event: String,
    last_id: Option<String>,
}

impl SseParser {
    /// 单行上限；超过后丢弃该行与当前事件，防止异常流把内存撑爆。
    pub const MAX_LINE_BYTES: usize = 256 * 1024;
    /// 单条事件 `data` 累计上限。
    pub const MAX_EVENT_BYTES: usize = 1024 * 1024;

    pub fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)]
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_id.as_deref()
    }

    /// 喂入任意切分的字节，返回这一段里完成的条目。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseItem> {
        let mut out = Vec::new();
        for &b in chunk {
            if self.after_cr {
                self.after_cr = false;
                if b == b'\n' {
                    continue;
                }
            }
            match b {
                b'\n' => self.end_line(&mut out),
                b'\r' => {
                    self.end_line(&mut out);
                    self.after_cr = true;
                }
                _ => {
                    if self.discarding_line {
                        continue;
                    }
                    if self.line.len() >= Self::MAX_LINE_BYTES {
                        self.line.clear();
                        self.discarding_line = true;
                        self.reset_event();
                        continue;
                    }
                    self.line.push(b);
                }
            }
        }
        out
    }

    fn end_line(&mut self, out: &mut Vec<SseItem>) {
        if self.discarding_line {
            self.discarding_line = false;
            self.first_line_done = true;
            self.line.clear();
            return;
        }
        let mut bytes = std::mem::take(&mut self.line);
        if !self.first_line_done {
            self.first_line_done = true;
            if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
                bytes.drain(..3);
            }
        }
        let line = String::from_utf8_lossy(&bytes).into_owned();
        bytes.clear();
        self.line = bytes;
        self.process_line(&line, out);
    }

    fn process_line(&mut self, line: &str, out: &mut Vec<SseItem>) {
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if let Some(rest) = line.strip_prefix(':') {
            out.push(SseItem::Comment(rest.trim_start().to_string()));
            return;
        }
        let (field, value) = match line.find(':') {
            Some(p) => {
                let v = &line[p + 1..];
                (&line[..p], v.strip_prefix(' ').unwrap_or(v))
            }
            None => (line, ""),
        };
        match field {
            "data" => {
                if self.data.len() + value.len() + 1 > Self::MAX_EVENT_BYTES {
                    self.reset_event();
                    return;
                }
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => {
                self.event.clear();
                self.event.push_str(value);
            }
            "id" => {
                if !value.contains('\0') {
                    self.last_id = Some(value.to_string());
                }
            }
            "retry" => {
                if !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit()) {
                    if let Ok(ms) = value.parse::<u64>() {
                        out.push(SseItem::Retry(ms));
                    }
                }
            }
            _ => {}
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseItem>) {
        if !self.has_data {
            self.event.clear();
            return;
        }
        let data = std::mem::take(&mut self.data);
        let event = std::mem::take(&mut self.event);
        self.has_data = false;
        out.push(SseItem::Event {
            event,
            data,
            id: self.last_id.clone(),
        });
    }

    fn reset_event(&mut self) {
        self.data.clear();
        self.has_data = false;
        self.event.clear();
    }
}

/// 事件类型是否按提示事件处理（缺省 / `message` / `notify`）。
pub fn is_notify_event_type(event: &str) -> bool {
    let e = event.trim();
    e.is_empty() || e.eq_ignore_ascii_case("message") || e.eq_ignore_ascii_case("notify")
}
