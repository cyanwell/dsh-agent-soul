//! 提示音模块单元测试：SSE 解析、WAV 解析与音量缩放、sink 过滤、配置宽容解析，
//! 以及用本机回环假内核跑通的事件流 / 轮询兜底 / 设置接口链路（播放走 Capture 后端，不出声）。

use super::models::*;
use super::panel::{
    api_endpoint_unsaved, busy_note, fallback_note, render_notify_settings_with,
    render_toasts_with, toast_area_id, toast_bounds, toasts_should_yield, toasts_yield_now,
    volume_preview_step, FlashArea, NotifySettingsState, VolumeSliderInput,
    CACHE_MAX_ENTRIES_RANGE, CACHE_MAX_MB_RANGE, COOLDOWN_SEC_RANGE, MIN_TURN_SEC_RANGE,
    NOTIFY_UI_LABELS,
};
use super::player::{AudioCache, PlaybackBackend};
use super::service::{
    describe_http_failure, event_play_deadline, recent_poll_path, Backoff, NotifyCommand,
    NotifyOptions, NotifyService, NotifyUiEvent, PlayJob, PlayQueue, SeqTracker, StreamStatus,
    EVENT_PLAY_WINDOW_MS,
};
use super::sse::{is_notify_event_type, SseItem, SseParser};
use super::wav::*;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ═════════════════════════════════════════════════════════════════════════════
// 测试工具
// ═════════════════════════════════════════════════════════════════════════════

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn fmt_body(format: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let block_align = channels * ((bits + 7) / 8).max(1);
    let mut b = Vec::new();
    b.extend_from_slice(&format.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * block_align as u32).to_le_bytes());
    b.extend_from_slice(&block_align.to_le_bytes());
    b.extend_from_slice(&bits.to_le_bytes());
    b
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8], pad_odd: bool) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if pad_odd && body.len() % 2 == 1 {
        out.push(0);
    }
}

fn riff_wrap(chunks: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((chunks.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(chunks);
    out
}

fn samples_bytes(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn pcm16_wav(channels: u16, samples: &[i16]) -> Vec<u8> {
    let mut chunks = Vec::new();
    push_chunk(&mut chunks, b"fmt ", &fmt_body(1, channels, 8000, 16), true);
    push_chunk(&mut chunks, b"data", &samples_bytes(samples), true);
    riff_wrap(&chunks)
}

fn data_of(wav: &[u8]) -> Vec<u8> {
    let layout = parse_wav(wav).expect("应能解析");
    wav[layout.data_range].to_vec()
}

fn samples_of(wav: &[u8]) -> Vec<i16> {
    data_of(wav)
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]))
        .collect()
}

#[derive(Clone, Debug)]
struct Req {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Req {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

enum Reply {
    Json(u16, String),
    Bytes(u16, &'static str, Vec<u8>),
    Sse { frames: Vec<String>, hold: Duration },
}

type Handler = Arc<dyn Fn(&Req) -> Reply + Send + Sync>;

/// 本机回环假内核：每个连接一个线程，按处理函数回 JSON / 二进制 / chunked SSE。
struct FakeKernel {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Vec<Req>>>,
}

impl FakeKernel {
    fn start(handler: impl Fn(&Req) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let log = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let (stop2, log2) = (Arc::clone(&stop), Arc::clone(&log));
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((sock, _)) => {
                        let (h, l, s) =
                            (Arc::clone(&handler), Arc::clone(&log2), Arc::clone(&stop2));
                        std::thread::spawn(move || serve_conn(sock, h, l, s));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(4));
                    }
                    Err(_) => break,
                }
            }
        });
        Self { addr, stop, log }
    }

    fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }
}

impl Drop for FakeKernel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn read_request(sock: &mut TcpStream) -> Option<Req> {
    let mut raw = Vec::new();
    let mut tmp = [0u8; 2048];
    let header_end = loop {
        let n = sock.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&tmp[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let len = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + len {
        let n = sock.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&raw[header_end..]).to_string();
    Some(Req {
        method,
        path,
        headers,
        body,
    })
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Status",
    }
}

fn serve_conn(
    mut sock: TcpStream,
    handler: Handler,
    log: Arc<Mutex<Vec<Req>>>,
    stop: Arc<AtomicBool>,
) {
    let _ = sock.set_nonblocking(false);
    let _ = sock.set_read_timeout(Some(Duration::from_secs(3)));
    let Some(req) = read_request(&mut sock) else {
        return;
    };
    log.lock().unwrap().push(req.clone());
    match handler(&req) {
        Reply::Json(code, body) => {
            let head = format!(
                "HTTP/1.1 {code} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status_text(code),
                body.len()
            );
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.write_all(body.as_bytes());
        }
        Reply::Bytes(code, ctype, body) => {
            let head = format!(
                "HTTP/1.1 {code} {}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                status_text(code),
                body.len()
            );
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.write_all(&body);
        }
        Reply::Sse { frames, hold } => {
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            if sock.write_all(head.as_bytes()).is_err() {
                return;
            }
            for f in frames {
                let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                if sock.write_all(chunk.as_bytes()).is_err() {
                    return;
                }
                let _ = sock.flush();
                std::thread::sleep(Duration::from_millis(5));
            }
            let deadline = Instant::now() + hold;
            while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = sock.write_all(b"0\r\n\r\n");
        }
    }
    let _ = sock.flush();
    let _ = sock.shutdown(Shutdown::Both);
}

fn fast_opts() -> NotifyOptions {
    NotifyOptions {
        backoff_base: Duration::from_millis(50),
        backoff_max: Duration::from_millis(200),
        unsupported_retry: Duration::from_millis(400),
        poll_interval: Duration::from_millis(60),
        connect_timeout: Duration::from_secs(3),
        idle_timeout: Duration::from_secs(5),
        healthy_after: Duration::from_secs(5),
        audio_timeout: Duration::from_secs(3),
        stale_after_ms: EVENT_PLAY_WINDOW_MS,
        cache_max_entries: 16,
        cache_max_bytes: 4 * 1024 * 1024,
        play_gap: Duration::from_millis(20),
        play_hold_max: Duration::from_secs(3),
        event_play_max_wait: Duration::from_secs(10),
        event_backlog_max: 3,
    }
}

fn notify_json(seq: u64, kind: &str, sink: &str, title: &str, url: &str, volume: u32) -> Value {
    json!({
        "type": "notify", "seq": seq, "kind": kind, "sessionId": "s_demo",
        "title": title, "text": "回合正常结束",
        "audio": { "url": url, "volume": volume },
        "sink": sink, "ts": now_ms()
    })
}

fn sse_frame(v: &Value) -> String {
    format!("data: {v}\n\n")
}

fn collect_clips(rx: &mpsc::Receiver<Vec<u8>>, n: usize, timeout: Duration) -> Vec<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    while out.len() < n {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok(c) => out.push(c),
            Err(_) => break,
        }
    }
    out
}

/// 收件箱：一次取出的多条结果里，暂不匹配的留到下次再找，避免丢事件。
#[derive(Default)]
struct UiInbox {
    pending: Vec<NotifyUiEvent>,
}

impl UiInbox {
    fn wait(
        &mut self,
        svc: &NotifyService,
        timeout: Duration,
        mut pred: impl FnMut(&NotifyUiEvent) -> bool,
    ) -> Option<NotifyUiEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            self.pending.extend(svc.drain_ui_events());
            if let Some(pos) = self.pending.iter().position(&mut pred) {
                return Some(self.pending.remove(pos));
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// SSE 解析
// ═════════════════════════════════════════════════════════════════════════════

const SSE_SAMPLE: &str = concat!(
    ": ping\n\n",
    "data: {\"type\":\"notify\",\"seq\":1,\"title\":\"需要你来处理\"}\n\n",
    "data: {\"type\":\"notify\",\r\n",
    "data: \"seq\":2,\"title\":\"任务完成了\"}\r\n\r\n",
    "event: notify\n",
    "id: 7\n",
    "data:{\"seq\":3}\n\n",
    ": ping\r\n\r\n",
    "retry: 3000\n\n",
);

fn events_only(items: &[SseItem]) -> Vec<(String, String, Option<String>)> {
    items
        .iter()
        .filter_map(|it| match it {
            SseItem::Event { event, data, id } => Some((event.clone(), data.clone(), id.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn sse_split_at_every_byte_matches_whole_stream() {
    let bytes = SSE_SAMPLE.as_bytes();
    let mut whole = SseParser::new();
    let expected = whole.push(bytes);

    // ★ 逐字节喂入：会劈开中文 UTF-8 多字节序列和 \r\n
    let mut parser = SseParser::new();
    let mut got = Vec::new();
    for b in bytes {
        got.extend(parser.push(std::slice::from_ref(b)));
    }
    assert_eq!(got, expected);

    // 再按 3、5、7 字节等不规则分片
    for step in [2usize, 3, 5, 7, 11] {
        let mut p = SseParser::new();
        let mut items = Vec::new();
        for c in bytes.chunks(step) {
            items.extend(p.push(c));
        }
        assert_eq!(items, expected, "按 {step} 字节分片结果不一致");
    }

    let ev = events_only(&expected);
    assert_eq!(ev.len(), 3);
    assert_eq!(
        ev[0].1,
        "{\"type\":\"notify\",\"seq\":1,\"title\":\"需要你来处理\"}"
    );
    assert_eq!(
        ev[2],
        (
            "notify".to_string(),
            "{\"seq\":3}".to_string(),
            Some("7".to_string())
        )
    );
    assert!(expected.contains(&SseItem::Retry(3000)));
}

#[test]
fn sse_heartbeat_comments_never_produce_events() {
    let mut p = SseParser::new();
    let items = p.push(b": ping\n\n: ping\r\n\r\n:ping\n\n");
    assert!(items
        .iter()
        .all(|it| matches!(it, SseItem::Comment(c) if c == "ping")));
    assert_eq!(items.len(), 3);
    assert!(events_only(&items).is_empty());
}

#[test]
fn sse_multiline_data_is_joined_with_newline_and_parses_as_json() {
    let mut p = SseParser::new();
    let items =
        p.push(b"data: {\"type\":\"notify\",\ndata: \"seq\":9,\ndata: \"kind\":\"done\"}\n\n");
    let ev = events_only(&items);
    assert_eq!(ev.len(), 1);
    assert_eq!(
        ev[0].1,
        "{\"type\":\"notify\",\n\"seq\":9,\n\"kind\":\"done\"}"
    );
    let parsed = NotifyEvent::from_json_str(&ev[0].1).expect("多行 data 拼接后应是合法 JSON");
    assert_eq!(parsed.seq, 9);
    assert_eq!(parsed.kind, "done");
}

#[test]
fn sse_cr_only_line_endings_bom_and_trailing_partial_event() {
    let mut p = SseParser::new();
    let mut stream = vec![0xEF, 0xBB, 0xBF];
    stream.extend_from_slice(b"data: a\rdata: b\r\rdata: incomplete");
    let items = p.push(&stream);
    let ev = events_only(&items);
    assert_eq!(ev.len(), 1, "没有空行结尾的最后一条不应派发");
    assert_eq!(ev[0].1, "a\nb");
    // 一行只有字段名、没有冒号
    let mut p2 = SseParser::new();
    let ev2 = events_only(&p2.push(b"data\n\n"));
    assert_eq!(ev2, vec![(String::new(), String::new(), None)]);
}

#[test]
fn sse_oversized_line_is_dropped_without_breaking_the_stream() {
    let mut p = SseParser::new();
    let mut big = b"data: ".to_vec();
    big.extend(std::iter::repeat(b'x').take(SseParser::MAX_LINE_BYTES + 10));
    big.extend_from_slice(b"\n\ndata: ok\n\n");
    let ev = events_only(&p.push(&big));
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].1, "ok");
}

#[test]
fn sse_event_type_filter() {
    assert!(is_notify_event_type(""));
    assert!(is_notify_event_type("message"));
    assert!(is_notify_event_type("notify"));
    assert!(!is_notify_event_type("hello"));
}

// ═════════════════════════════════════════════════════════════════════════════
// 事件解析与 sink 过滤
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn notify_event_parses_contract_example() {
    let line = r#"{"type":"notify","seq":12,"kind":"done","sessionId":"s1","title":"任务完成","text":"回合结束","audio":{"url":"/api/notify/chime/done","volume":70},"sink":"native","ts":1733240000000}"#;
    let ev = NotifyEvent::from_json_str(line).unwrap();
    assert_eq!(ev.seq, 12);
    assert_eq!(ev.kind_enum(), Some(NotifyKind::Done));
    assert_eq!(ev.session_id, "s1");
    assert_eq!(
        ev.audio,
        Some(NotifyAudio {
            url: "/api/notify/chime/done".into(),
            volume: Some(70),
            mode: None,
        })
    );
    assert_eq!(ev.ts, 1_733_240_000_000);
    assert!(ev.fallback.is_none());
    assert!(ev.is_for_native());

    let fb = NotifyEvent::from_json_str(
        r#"{"type":"notify","seq":"13","kind":"ATTENTION","audio":{"url":"/api/notify/chime/attention","volume":"55.4"},"sink":"all","fallback":"chime"}"#,
    )
    .unwrap();
    assert_eq!(fb.seq, 13);
    assert_eq!(fb.kind_enum(), Some(NotifyKind::Attention));
    assert_eq!(fb.audio.unwrap().volume, Some(55));
    assert_eq!(fb.fallback.as_deref(), Some("chime"));
}

#[test]
fn notify_event_rejects_other_types_and_garbage() {
    assert!(NotifyEvent::from_json_str(r#"{"type":"hello","seq":1}"#).is_none());
    assert!(NotifyEvent::from_json_str(r#"{"seq":1}"#).is_none());
    assert!(NotifyEvent::from_json_str("not json").is_none());
    assert!(NotifyEvent::from_json_str("[1,2]").is_none());
    // 缺 type 但有 kind：宽容接受
    let ev = NotifyEvent::from_json_str(r#"{"kind":"done","sink":"native"}"#).unwrap();
    assert!(ev.audio.is_none());
    // 音频地址为空视为没有音频
    let ev = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"done","audio":{"url":"  "}}"#)
        .unwrap();
    assert!(ev.audio.is_none());
}

#[test]
fn sink_filter_accepts_only_native_or_all() {
    for (sink, want) in [
        ("native", true),
        ("all", true),
        ("NATIVE", true),
        (" All ", true),
        ("web", false),
        ("both", false),
        ("", false),
        ("natives", false),
    ] {
        assert_eq!(sink_accepts_native(sink), want, "sink={sink:?}");
    }
    // 从事件流一路过滤：三条里只有 native 与 all 两条
    let mut p = SseParser::new();
    let stream = [
        sse_frame(&notify_json(
            1,
            "done",
            "native",
            "a",
            "/api/notify/chime/done",
            70,
        )),
        sse_frame(&notify_json(
            2,
            "done",
            "web",
            "b",
            "/api/notify/chime/done",
            70,
        )),
        sse_frame(&notify_json(
            3,
            "attention",
            "all",
            "c",
            "/api/notify/chime/attention",
            70,
        )),
        sse_frame(&json!({"type":"notify","seq":4,"kind":"done"})),
    ]
    .concat();
    let accepted: Vec<u64> = events_only(&p.push(stream.as_bytes()))
        .into_iter()
        .filter_map(|(_, data, _)| NotifyEvent::from_json_str(&data))
        .filter(NotifyEvent::is_for_native)
        .map(|e| e.seq)
        .collect();
    assert_eq!(accepted, vec![1, 3]);
}

#[test]
fn audio_url_resolution_only_allows_local_notify_paths() {
    let base = "http://127.0.0.1:7310";
    assert_eq!(
        resolve_audio_path("/api/notify/chime/done", base).unwrap(),
        "/api/notify/chime/done"
    );
    assert_eq!(
        resolve_audio_path("http://127.0.0.1:7310/api/notify/audio/abc?v=1", base).unwrap(),
        "/api/notify/audio/abc?v=1"
    );
    for bad in [
        "",
        "/api/config",
        "//evil.example/api/notify/x",
        "http://evil.example/api/notify/chime/done",
        "http://127.0.0.1:9999/api/notify/chime/done",
        "/api/notify/../config",
        "/api/notify/%2e%2e/config",
        "/api/notify/chime/done\r\nX: y",
        "ftp://127.0.0.1:7310/api/notify/x",
    ] {
        assert!(resolve_audio_path(bad, base).is_err(), "应拒绝 {bad:?}");
    }
    assert!(valid_audio_id("0123456789abcdef"));
    assert!(!valid_audio_id("../x"));
    assert!(!valid_audio_id(""));
    assert_eq!(
        audio_path_for_id("abc_D-1").as_deref(),
        Some("/api/notify/audio/abc_D-1")
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// WAV 解析与音量缩放
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn wav_parse_pcm16_mono_basic_layout() {
    let wav = pcm16_wav(1, &[1, -2, 3]);
    let layout = parse_wav(&wav).unwrap();
    assert_eq!(layout.format.channels, 1);
    assert_eq!(layout.format.bits_per_sample, 16);
    assert!(layout.format.supports_gain());
    assert_eq!(layout.data_range.len(), 6);
    assert!(!layout.data_truncated);
    assert_eq!(volume_to_gain(70), 0.7);
    assert_eq!(volume_to_gain(0), 0.0);
    assert_eq!(volume_to_gain(250), 1.0);
}

#[test]
fn wav_gain_scales_mono_and_stereo_samples() {
    let wav = pcm16_wav(1, &[1000, -1000, 20000, -20001, 7]);
    let half = prepare_wav_for_playback(&wav, 0.5).unwrap();
    assert!(half.scaled);
    assert_eq!(samples_of(&half.bytes), vec![500, -500, 10000, -10001, 4]);

    let stereo = pcm16_wav(2, &[30000, -30000, 100, -100]);
    let q = prepare_wav_for_playback(&stereo, 0.25).unwrap();
    assert!(q.scaled);
    assert_eq!(samples_of(&q.bytes), vec![7500, -7500, 25, -25]);

    // 增益 1.0：不改动样本
    let same = prepare_wav_for_playback(&wav, 1.0).unwrap();
    assert!(!same.scaled);
    assert_eq!(samples_of(&same.bytes), vec![1000, -1000, 20000, -20001, 7]);
}

#[test]
fn wav_scaling_saturates_instead_of_wrapping() {
    // ★ 增益大于 1 时钳在 i16 范围内（防削顶回绕成反相爆音）
    let mut data = samples_bytes(&[i16::MAX, i16::MIN, 20000, -20000, 100]);
    let clipped = scale_pcm16_in_place(&mut data, 2.0);
    assert_eq!(clipped, 4);
    let out: Vec<i16> = data
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(out, vec![i16::MAX, i16::MIN, i16::MAX, i16::MIN, 200]);
    // 非法增益按 0 处理
    let mut d2 = samples_bytes(&[1234]);
    scale_pcm16_in_place(&mut d2, f32::NAN);
    assert_eq!(d2, samples_bytes(&[0]));
}

#[test]
fn wav_odd_data_length_keeps_trailing_byte_and_pads_chunk() {
    let mut data = samples_bytes(&[1000, -1000]);
    data.push(0x7F);
    let mut chunks = Vec::new();
    push_chunk(&mut chunks, b"fmt ", &fmt_body(1, 1, 8000, 16), true);
    push_chunk(&mut chunks, b"data", &data, true);
    let wav = riff_wrap(&chunks);
    let prepared = prepare_wav_for_playback(&wav, 0.5).unwrap();
    let out = data_of(&prepared.bytes);
    assert_eq!(out.len(), 5);
    assert_eq!(&out[..4], samples_bytes(&[500, -500]).as_slice());
    assert_eq!(out[4], 0x7F, "不足一个样本的残余字节保持原样");
    assert_eq!(
        prepared.bytes.len() % 2,
        0,
        "奇数长度的块应补齐 1 个填充字节"
    );
    // 直接对奇数长度缓冲缩放也不会越界
    let mut odd = vec![0x10, 0x00, 0x20];
    scale_pcm16_in_place(&mut odd, 0.5);
    assert_eq!(odd, vec![0x08, 0x00, 0x20]);
}

#[test]
fn wav_odd_sized_chunks_before_data_are_skipped_with_and_without_padding() {
    for pad in [true, false] {
        let mut chunks = Vec::new();
        push_chunk(&mut chunks, b"fmt ", &fmt_body(1, 1, 8000, 16), true);
        push_chunk(&mut chunks, b"LIST", b"abc", pad);
        push_chunk(&mut chunks, b"data", &samples_bytes(&[400, -400]), true);
        let wav = riff_wrap(&chunks);
        let p = prepare_wav_for_playback(&wav, 0.5).unwrap();
        assert_eq!(samples_of(&p.bytes), vec![200, -200], "pad={pad}");
        // 规整后不再带 LIST 元数据块
        assert!(!p.bytes.windows(4).any(|w| w == b"LIST"));
    }
}

#[test]
fn wav_non_16bit_formats_play_unscaled() {
    let raw: Vec<u8> = (0u8..24).collect();
    for (format, bits, name) in [
        (1u16, 8u16, "8-bit PCM"),
        (1, 24, "24-bit PCM"),
        (3, 32, "32-bit float"),
        (7, 8, "mu-law"),
    ] {
        let mut chunks = Vec::new();
        push_chunk(&mut chunks, b"fmt ", &fmt_body(format, 1, 8000, bits), true);
        push_chunk(&mut chunks, b"data", &raw, true);
        let wav = riff_wrap(&chunks);
        let p = prepare_wav_for_playback(&wav, 0.3).unwrap();
        assert!(!p.scaled, "{name} 不应缩放");
        assert!(!p.format.supports_gain());
        assert_eq!(data_of(&p.bytes), raw, "{name} 的样本应原样保留");
    }
    // 16-bit 但 6 声道：按约定只缩放单 / 双声道
    let mut chunks = Vec::new();
    push_chunk(&mut chunks, b"fmt ", &fmt_body(1, 6, 8000, 16), true);
    push_chunk(&mut chunks, b"data", &samples_bytes(&[100; 6]), true);
    let p = prepare_wav_for_playback(&riff_wrap(&chunks), 0.5).unwrap();
    assert!(!p.scaled);
}

#[test]
fn wav_extensible_pcm16_is_scaled() {
    let mut fmt = fmt_body(0xFFFE, 1, 16000, 16);
    fmt.extend_from_slice(&22u16.to_le_bytes()); // cbSize
    fmt.extend_from_slice(&16u16.to_le_bytes()); // valid bits
    fmt.extend_from_slice(&4u32.to_le_bytes()); // channel mask
    let mut guid = [0u8; 16];
    guid[0] = 1; // KSDATAFORMAT_SUBTYPE_PCM
    fmt.extend_from_slice(&guid);
    let mut chunks = Vec::new();
    push_chunk(&mut chunks, b"fmt ", &fmt, true);
    push_chunk(&mut chunks, b"data", &samples_bytes(&[1000, -1000]), true);
    let p = prepare_wav_for_playback(&riff_wrap(&chunks), 0.5).unwrap();
    assert_eq!(p.format.sub_format, Some(1));
    assert!(p.scaled);
    assert_eq!(samples_of(&p.bytes), vec![500, -500]);
}

#[test]
fn wav_streaming_header_lengths_are_normalized() {
    // ★ 流式 WAV 把 RIFF 与 data 长度写成 0xFFFFFFFF；规整后必须是真实长度，系统才不会越界读
    let mut chunks = Vec::new();
    push_chunk(&mut chunks, b"fmt ", &fmt_body(1, 1, 8000, 16), true);
    chunks.extend_from_slice(b"data");
    chunks.extend_from_slice(&u32::MAX.to_le_bytes());
    chunks.extend_from_slice(&samples_bytes(&[10, 20, 30]));
    let mut wav = riff_wrap(&chunks);
    wav[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let layout = parse_wav(&wav).unwrap();
    assert!(layout.data_truncated);
    let p = prepare_wav_for_playback(&wav, 1.0).unwrap();
    assert!(p.data_truncated);
    let riff_len = u32::from_le_bytes([p.bytes[4], p.bytes[5], p.bytes[6], p.bytes[7]]) as usize;
    assert_eq!(riff_len, p.bytes.len() - 8);
    let again = parse_wav(&p.bytes).unwrap();
    assert!(!again.data_truncated);
    assert_eq!(samples_of(&p.bytes), vec![10, 20, 30]);
}

#[test]
fn wav_rejects_garbage_and_incomplete_files() {
    assert_eq!(parse_wav(b"RIFF"), Err(WavError::TooShort));
    assert_eq!(parse_wav(b"RIFX\0\0\0\0WAVEfmt "), Err(WavError::NotRiff));
    assert_eq!(parse_wav(b"RIFF\0\0\0\0AVI fmt "), Err(WavError::NotWave));
    let mut only_data = Vec::new();
    push_chunk(&mut only_data, b"data", &[1, 2], true);
    assert_eq!(parse_wav(&riff_wrap(&only_data)), Err(WavError::MissingFmt));
    let mut only_fmt = Vec::new();
    push_chunk(&mut only_fmt, b"fmt ", &fmt_body(1, 1, 8000, 16), true);
    assert_eq!(parse_wav(&riff_wrap(&only_fmt)), Err(WavError::MissingData));
    let mut empty = only_fmt.clone();
    push_chunk(&mut empty, b"data", &[], true);
    assert_eq!(parse_wav(&riff_wrap(&empty)), Err(WavError::EmptyData));
    let mut short_fmt = Vec::new();
    push_chunk(&mut short_fmt, b"fmt ", &[1, 0, 1, 0], true);
    push_chunk(&mut short_fmt, b"data", &[1, 2], true);
    assert!(matches!(
        parse_wav(&riff_wrap(&short_fmt)),
        Err(WavError::BadFmt(_))
    ));
    let mut zero_ch = Vec::new();
    push_chunk(&mut zero_ch, b"fmt ", &fmt_body(1, 0, 8000, 16), true);
    push_chunk(&mut zero_ch, b"data", &[1, 2], true);
    assert!(matches!(
        parse_wav(&riff_wrap(&zero_ch)),
        Err(WavError::BadFmt(_))
    ));
    assert!(WavError::MissingData.message_zh().contains("data"));
    assert!(prepare_wav_for_playback(b"{\"ok\":false}", 1.0).is_err());
}

// ═════════════════════════════════════════════════════════════════════════════
// 配置宽容解析与部分更新
// ═════════════════════════════════════════════════════════════════════════════

const CONTRACT_CONFIG: &str = r#"{
  "enabled": true, "volume": 70, "playOn": "auto", "cooldownSec": 3,
  "events": {
    "attention": { "enabled": true, "sound": { "mode": "chime", "text": "需要你来处理一下", "phraseId": null } },
    "done":      { "enabled": true, "minTurnSec": 5, "sound": { "mode": "chime", "text": "任务完成了", "phraseId": null } }
  },
  "tts": {
    "engine": "local",
    "local": { "voice": "", "rate": 0 },
    "api":   { "baseUrl": "", "model": "tts-1", "voice": "alloy", "format": "wav", "hasKey": false }
  },
  "cache": { "maxEntries": 200, "maxMB": 50 }
}"#;

#[test]
fn config_contract_example_equals_defaults() {
    let v: Value = serde_json::from_str(CONTRACT_CONFIG).unwrap();
    assert_eq!(NotifyConfig::from_value(&v), NotifyConfig::default());
    // 序列化：密钥标记不外发，maxMB 键名保持约定写法
    let out = serde_json::to_value(NotifyConfig::default()).unwrap();
    assert!(out["tts"]["api"].get("hasKey").is_none());
    assert_eq!(out["cache"]["maxMB"], json!(50));
    assert_eq!(out["events"]["done"]["minTurnSec"], json!(5));
    // R2 约定新增的两项：默认值 3 秒 / false；约定 v1 的示例里没有它们，所以内核字段标记都为假
    assert_eq!(out["events"]["attention"]["minTurnSec"], json!(3));
    assert_eq!(out["events"]["done"]["includeFederation"], json!(false));
    assert!(out["events"]["attention"]
        .get("includeFederation")
        .is_none());
    assert!(out.get("kernelFields").is_none(), "内核字段标记不序列化");
    assert_eq!(
        NotifyConfig::default().kernel_fields,
        NotifyKernelFields::default()
    );
    assert_eq!(out["playOn"], json!("auto"));
}

#[test]
fn config_missing_fields_fall_back_to_contract_defaults() {
    assert_eq!(
        NotifyConfig::from_value(&json!({})),
        NotifyConfig::default()
    );
    assert_eq!(
        NotifyConfig::from_value(&Value::Null),
        NotifyConfig::default()
    );
    let partial = NotifyConfig::from_value(&json!({
        "volume": 30,
        "events": { "done": { "enabled": false } },
        "tts": { "api": { "hasKey": true } }
    }));
    assert_eq!(partial.volume, 30);
    assert!(partial.enabled);
    assert!(!partial.events.done.enabled);
    assert_eq!(
        partial.events.done.min_turn_sec,
        Some(DEFAULT_DONE_MIN_TURN_SEC)
    );
    assert_eq!(partial.events.done.sound.text, DEFAULT_DONE_TEXT);
    assert_eq!(partial.events.attention.sound.text, DEFAULT_ATTENTION_TEXT);
    assert_eq!(
        partial.events.attention.min_turn_sec,
        Some(DEFAULT_ATTENTION_MIN_TURN_SEC)
    );
    assert_eq!(
        partial.events.done.include_federation,
        Some(DEFAULT_DONE_INCLUDE_FEDERATION)
    );
    assert!(
        !partial.kernel_fields.attention_min_turn && !partial.kernel_fields.done_include_federation
    );
    assert!(partial.tts.api.has_key);
    assert_eq!(partial.tts.api.model, "tts-1");
    assert_eq!(partial.cache.max_entries, 200);
}

#[test]
fn config_ignores_unknown_fields_and_bad_types() {
    let c = NotifyConfig::from_value(&json!({
        "volume": "abc",
        "cooldownSec": 4.6,
        "playOn": "NATIVE",
        "unknownTopLevel": { "x": 1 },
        "events": {
            "attention": { "enabled": "false", "sound": { "mode": "TTS", "text": "请看一下", "phraseId": "p1", "extra": true } },
            "done": "not-an-object",
            "future": { "enabled": true }
        },
        "tts": { "engine": 5, "local": { "rate": 99, "voice": null }, "api": [] },
        "cache": { "maxEntries": -3, "maxMB": "12" }
    }));
    assert_eq!(c.volume, DEFAULT_VOLUME);
    assert_eq!(c.cooldown_sec, 5);
    assert_eq!(c.play_on, "native");
    assert!(!c.events.attention.enabled);
    assert_eq!(c.events.attention.sound.mode, "tts");
    assert_eq!(c.events.attention.sound.phrase_id.as_deref(), Some("p1"));
    assert_eq!(c.events.done, NotifyConfig::default().events.done);
    assert_eq!(c.tts.engine, "5");
    assert_eq!(c.tts.local.rate, TTS_RATE_MAX);
    assert_eq!(c.tts.local.voice, "");
    assert_eq!(c.cache.max_entries, 0);
    assert_eq!(c.cache.max_mb, 12);
    // 音量越界钳到 100
    assert_eq!(
        NotifyConfig::from_value(&json!({ "volume": 250 })).volume,
        100
    );
    // 兼容 { ok, config } 包装
    let wrapped = NotifyConfig::from_value(&json!({ "ok": true, "config": { "volume": 15 } }));
    assert_eq!(wrapped.volume, 15);
    assert!(NotifyConfig::looks_like_config(
        &json!({ "ok": true, "config": { "volume": 15 } })
    ));
    assert!(!NotifyConfig::looks_like_config(&json!({ "ok": true })));
}

#[test]
fn config_patch_contains_only_changed_fields() {
    let server = NotifyConfig::default();
    let mut draft = server.clone();
    assert!(draft.patch_against(&server).is_none());
    draft.volume = 35;
    draft.events.done.sound.mode = "phrase".into();
    draft.events.done.sound.phrase_id = Some("abc".into());
    draft.tts.api.has_key = true; // 只读标记，不应进入补丁
    let patch = draft.patch_against(&server).unwrap();
    assert_eq!(
        patch,
        json!({ "volume": 35, "events": { "done": { "sound": { "mode": "phrase", "phraseId": "abc" } } } })
    );
    let mut p = json!({});
    json_set_path(&mut p, &["tts", "api", "key"], json!("k"));
    assert_eq!(p, json!({ "tts": { "api": { "key": "k" } } }));
    assert_eq!(
        json_diff(&json!({"a": 1}), &json!({"a": 1, "b": 2})),
        Some(json!({"b": 2}))
    );
}

#[test]
fn voices_phrases_and_tts_results_parse_leniently() {
    let voices = NotifyVoices::from_value(&json!({
        "available": true,
        "local": [ { "name": "Microsoft Huihui", "culture": "zh-CN", "gender": "Female" }, { "culture": "x" }, "bad" ]
    }));
    assert!(voices.available);
    assert_eq!(voices.local.len(), 1);
    assert!(voices.local[0].label_zh().contains("女声"));
    assert!(!NotifyVoices::from_value(&json!({ "available": false })).available);

    let list = parse_phrase_list(&json!({ "items": [
        { "id": "abcdef0123456789", "name": "", "text": "这一步需要你确认一下，谢谢配合", "engine": "local",
          "bytes": "2048", "durationMs": 1500.4, "createdAt": 1733240000, "lastUsedAt": "2026-12-03T10:00:00.5+08:00",
          "uses": 3, "pinned": "true" },
        { "id": "../etc", "text": "非法 id 应被跳过" },
        { "name": "缺 id" }
    ]}));
    assert_eq!(list.len(), 1);
    let p = &list[0];
    assert_eq!(p.bytes, 2048);
    assert_eq!(p.duration_ms, 1500);
    assert!(p.pinned);
    assert_eq!(p.created_at_ms, Some(1_733_240_000_000));
    assert_eq!(p.last_used_at_ms, Some(1_796_263_200_500));
    assert_eq!(p.display_name(), "这一步需要你确认一下，谢谢配合");
    assert_eq!(
        audio_path_for_id(&p.id).as_deref(),
        Some("/api/notify/audio/abcdef0123456789")
    );
    assert_eq!(parse_phrase_list(&json!([{ "id": "a1" }])).len(), 1);
    assert!(NotifyPhrase::from_response(&json!({ "ok": true, "item": { "id": "b2" } })).is_some());

    let tts =
        NotifyTtsResult::from_value(&json!({ "id": "0123456789abcdef", "cached": true })).unwrap();
    assert_eq!(tts.url, "/api/notify/audio/0123456789abcdef");
    assert!(NotifyTtsResult::from_value(&json!({ "id": "../x" })).is_none());

    assert_eq!(parse_iso8601_ms("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_iso8601_ms("1970-01-02"), Some(86_400_000));
    assert_eq!(
        parse_iso8601_ms("2026-12-03T10:00:00Z"),
        Some(1_796_292_000_000)
    );
    assert_eq!(parse_iso8601_ms("garbage"), None);
    assert_eq!(relative_time_zh(0, 10_000), "刚刚");
    assert_eq!(relative_time_zh(0, 7_200_000), "2 小时前");
}

// ═════════════════════════════════════════════════════════════════════════════
// 重连退避、序号去重、缓存
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn backoff_doubles_caps_and_resets() {
    let mut b = Backoff::new(Duration::from_secs(1), Duration::from_secs(15));
    let seq: Vec<u64> = (0..6).map(|_| b.next_delay().as_secs()).collect();
    assert_eq!(seq, vec![1, 2, 4, 8, 15, 15]);
    b.reset();
    assert_eq!(b.next_delay(), Duration::from_secs(1));
}

fn ev(seq: u64, ts: i64) -> NotifyEvent {
    NotifyEvent {
        seq,
        ts,
        kind: "done".into(),
        sink: "native".into(),
        ..Default::default()
    }
}

#[test]
fn seq_tracker_baseline_gap_fill_dedupe_and_restart() {
    let now = now_ms();
    let mut t = SeqTracker::default();
    // 第一次轮询只建立基线，不重放历史
    assert!(t
        .accept_poll(vec![ev(4, now), ev(5, now)], Some(5), now, 120_000)
        .is_empty());
    assert_eq!(t.last_seq(), Some(5));
    // 实时事件
    assert!(t.accept_live(&ev(6, now)));
    assert!(!t.accept_live(&ev(6, now)), "同一事件不应处理两次");
    // 断线期间漏掉 7、8；8 已过期
    let gap = t.accept_poll(
        vec![ev(6, now), ev(7, now), ev(8, now - 600_000)],
        Some(8),
        now,
        120_000,
    );
    assert_eq!(gap.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![7]);
    assert_eq!(t.last_seq(), Some(8));
    assert_eq!(t.stale_skipped(), 1, "过期的只记数");
    // 内核重启：序号回退，补处理重启后的新事件
    let restarted = t.accept_poll(vec![ev(1, now + 1)], Some(1), now, 120_000);
    assert_eq!(restarted.len(), 1);
    assert_eq!(t.last_seq(), Some(1));
    // 重启后的实时事件即使 seq 与旧事件相同也能处理（去重键含时间戳）
    assert!(t.accept_live(&ev(7, now + 2)));
}

#[test]
fn audio_cache_lru_respects_entry_and_byte_limits() {
    let mut c = AudioCache::new(2, 100);
    assert!(c.insert("a".into(), Arc::new(vec![0; 40])));
    assert!(c.insert("b".into(), Arc::new(vec![0; 40])));
    assert!(c.get("a").is_some()); // a 变成最近使用
    assert!(c.insert("c".into(), Arc::new(vec![0; 10])));
    assert!(c.contains("a") && c.contains("c") && !c.contains("b"));
    assert!(c.insert("d".into(), Arc::new(vec![0; 90])));
    assert_eq!(c.total_bytes(), 100);
    assert!(c.contains("c") && c.contains("d") && !c.contains("a"));
    assert!(
        !c.insert("huge".into(), Arc::new(vec![0; 101])),
        "单条超过总上限不缓存"
    );
    assert!(c.get("missing").is_none());
    assert_eq!(c.len(), 2);
}

#[test]
fn http_failures_are_described_in_chinese() {
    use http::StatusCode;
    let e = describe_http_failure(
        StatusCode::BAD_REQUEST,
        "{\"ok\":false,\"error\":\"音量必须在 0 到 100 之间\"}".as_bytes(),
        "保存提示音设置",
    );
    assert_eq!(e, "保存提示音设置失败：音量必须在 0 到 100 之间");
    let e = describe_http_failure(
        StatusCode::UNAUTHORIZED,
        b"{\"error\":\"missing-or-bad-token\"}",
        "读取提示音设置",
    );
    assert!(e.contains("鉴权未通过"));
    let e = describe_http_failure(StatusCode::NOT_FOUND, b"", "订阅提示音事件流");
    assert!(e.contains("HTTP 404"));
    let e = describe_http_failure(StatusCode::INTERNAL_SERVER_ERROR, b"oops", "删除常用语音");
    assert!(e.starts_with("删除常用语音失败：内核内部错误"));
    // 503（事件流连接数满、本机合成不可用）不是内核出错，带上内核给的原因
    let e = describe_http_failure(
        StatusCode::SERVICE_UNAVAILABLE,
        "{\"ok\":false,\"error\":\"事件流的连接数满了\"}".as_bytes(),
        "订阅提示音事件流",
    );
    assert!(
        e.contains("HTTP 503") && e.contains("连接数满了") && !e.contains("内部错误"),
        "{e}"
    );
}

// ═════════════════════════════════════════════════════════════════════════════
// 回环假内核：事件流、轮询兜底、设置接口
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn service_stream_filters_sink_scales_volume_and_caches_audio() {
    let wav = pcm16_wav(1, &[1000, -1000, 20000, -20001, 7]);
    let streams = Arc::new(AtomicUsize::new(0));
    let downloads = Arc::new(AtomicUsize::new(0));
    let (s2, d2, w2) = (Arc::clone(&streams), Arc::clone(&downloads), wav.clone());
    let kernel = FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            let frames = if s2.fetch_add(1, Ordering::SeqCst) == 0 {
                vec![
                    ": ping\n\n".to_string(),
                    sse_frame(&notify_json(
                        11,
                        "done",
                        "native",
                        "任务完成 A",
                        "/api/notify/chime/done",
                        50,
                    )),
                    sse_frame(&notify_json(
                        12,
                        "done",
                        "web",
                        "只给网页端",
                        "/api/notify/chime/done",
                        50,
                    )),
                    sse_frame(&notify_json(
                        13,
                        "attention",
                        "all",
                        "需要处理 C",
                        "/api/notify/chime/done",
                        100,
                    )),
                ]
            } else {
                vec![": ping\n\n".to_string()]
            };
            Reply::Sse {
                frames,
                hold: Duration::from_millis(1500),
            }
        } else if req.path.starts_with("/api/notify/recent") {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.to_string())
        } else if req.path == "/api/notify/chime/done" {
            d2.fetch_add(1, Ordering::SeqCst);
            Reply::Bytes(200, "audio/wav", w2.clone())
        } else {
            Reply::Json(404, r#"{"ok":false,"error":"not found"}"#.to_string())
        }
    });

    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        Some("tok-notify-123".into()),
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();

    let clips = collect_clips(&rx, 2, Duration::from_secs(8));
    assert_eq!(clips.len(), 2, "native 与 all 两条应各播放一次");
    assert_eq!(samples_of(&clips[0]), vec![500, -500, 10000, -10001, 4]);
    assert_eq!(samples_of(&clips[1]), vec![1000, -1000, 20000, -20001, 7]);
    assert!(
        rx.recv_timeout(Duration::from_millis(300)).is_err(),
        "web 事件不应播放"
    );
    assert_eq!(
        downloads.load(Ordering::SeqCst),
        1,
        "第二次播放应命中内存缓存"
    );

    let titles: Vec<String> = svc
        .take_visible_toasts(Instant::now())
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(
        titles,
        vec!["任务完成 A".to_string(), "需要处理 C".to_string()]
    );
    let snap = svc.status_snapshot();
    assert_eq!(snap.events_seen, 3);
    assert_eq!(snap.events_handled, 2);
    assert_eq!(snap.downloads, 1);
    assert_eq!(snap.cache_hits, 1);
    assert!(snap.connects >= 1);

    let reqs = kernel.requests();
    let stream_req = reqs
        .iter()
        .find(|r| r.path.starts_with("/api/notify/stream"))
        .unwrap();
    assert_eq!(stream_req.method, "GET");
    assert_eq!(stream_req.path, "/api/notify/stream?client=native");
    assert_eq!(stream_req.header("x-soul-token"), Some("tok-notify-123"));
    assert!(stream_req
        .header("accept")
        .unwrap_or("")
        .contains("text/event-stream"));
    let audio_req = reqs
        .iter()
        .find(|r| r.path == "/api/notify/chime/done")
        .unwrap();
    assert_eq!(audio_req.header("x-soul-token"), Some("tok-notify-123"));
    svc.shutdown();
    assert_eq!(svc.status_snapshot().status, StreamStatus::Stopped);
}

#[test]
fn service_reconnects_after_stream_drop() {
    let streams = Arc::new(AtomicUsize::new(0));
    let s2 = Arc::clone(&streams);
    let kernel = FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            s2.fetch_add(1, Ordering::SeqCst);
            // 立即结束：模拟内核断开
            Reply::Sse {
                frames: vec![": ping\n\n".to_string()],
                hold: Duration::from_millis(0),
            }
        } else if req.path.starts_with("/api/notify/recent") {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.to_string())
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(6);
    while (streams.load(Ordering::SeqCst) < 3 || svc.status_snapshot().connects < 3)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        streams.load(Ordering::SeqCst) >= 3,
        "断线后应按退避自动重连"
    );
    assert!(svc.status_snapshot().connects >= 3);
    // 未配置令牌时不发送鉴权头
    assert!(kernel
        .requests()
        .iter()
        .all(|r| r.header("x-soul-token").is_none()));
    svc.shutdown();
}

#[test]
fn service_falls_back_to_polling_when_stream_is_unavailable() {
    let wav = pcm16_wav(1, &[1200, -1200]);
    let polls = Arc::new(AtomicUsize::new(0));
    let (p2, w2) = (Arc::clone(&polls), wav.clone());
    let kernel = FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            Reply::Json(404, r#"{"ok":false,"error":"not found"}"#.to_string())
        } else if req.path.starts_with("/api/notify/recent") {
            let n = p2.fetch_add(1, Ordering::SeqCst);
            let after: u64 = req
                .path
                .split("after=")
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let mut all = vec![notify_json(
                1,
                "done",
                "native",
                "历史事件",
                "/api/notify/chime/done",
                100,
            )];
            if n >= 1 {
                all.push(notify_json(
                    2,
                    "done",
                    "native",
                    "轮询到的新事件",
                    "/api/notify/chime/done",
                    100,
                ));
            }
            let latest = all.len() as u64;
            let items: Vec<Value> = all
                .into_iter()
                .filter(|v| v["seq"].as_u64().unwrap() > after)
                .collect();
            Reply::Json(200, json!({ "items": items, "seq": latest }).to_string())
        } else if req.path == "/api/notify/chime/done" {
            Reply::Bytes(200, "audio/wav", w2.clone())
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let clips = collect_clips(&rx, 1, Duration::from_secs(6));
    assert_eq!(clips.len(), 1, "应通过轮询补到新事件并播放");
    assert_eq!(samples_of(&clips[0]), vec![1200, -1200]);
    assert!(
        rx.recv_timeout(Duration::from_millis(400)).is_err(),
        "历史事件不应重放"
    );
    let titles: Vec<String> = svc
        .take_visible_toasts(Instant::now())
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["轮询到的新事件".to_string()]);
    let snap = svc.status_snapshot();
    assert!(snap.last_error.unwrap_or_default().contains("HTTP 404"));
    assert!(polls.load(Ordering::SeqCst) >= 2);
    // ★ 轮询必须带 client=native：内核据此把只轮询的原生端算作在线，auto 才会把事件路由给本端
    let recent: Vec<String> = kernel
        .requests()
        .into_iter()
        .filter(|r| r.path.starts_with("/api/notify/recent"))
        .map(|r| r.path)
        .collect();
    assert!(!recent.is_empty());
    assert!(
        recent
            .iter()
            .all(|p| p.starts_with("/api/notify/recent?client=native&after=")),
        "{recent:?}"
    );
    assert!(
        recent.iter().any(|p| p.ends_with("after=1")),
        "补轮询应带上已见过的序号: {recent:?}"
    );
    svc.shutdown();
}

#[test]
fn toasts_start_counting_when_shown_and_expire_after_ttl() {
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.push_toast_for_test(Some(NotifyKind::Done), "任务完成", "回合正常结束");
    let first = Instant::now();
    let visible = svc.take_visible_toasts(first);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].shown_at, Some(first), "从第一次显示开始计时");
    assert_eq!(
        svc.take_visible_toasts(first + Duration::from_secs(5))
            .len(),
        1
    );
    assert!(
        svc.take_visible_toasts(first + Duration::from_secs(7))
            .is_empty(),
        "超过显示时长后应自动消失"
    );
    svc.shutdown();
}

#[test]
fn service_backs_off_slowly_when_token_is_rejected() {
    let kernel = FakeKernel::start(|req| {
        if req.path.starts_with("/api/notify/") {
            Reply::Json(
                401,
                r#"{"ok":false,"error":"missing-or-bad-token"}"#.to_string(),
            )
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        Some("bad".into()),
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while svc.status_snapshot().status != StreamStatus::AuthFailed && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(svc.status_snapshot().status, StreamStatus::AuthFailed);
    assert!(svc
        .status_snapshot()
        .last_error
        .unwrap_or_default()
        .contains("鉴权未通过"));
    std::thread::sleep(Duration::from_millis(300));
    svc.shutdown();
    // ★ 令牌被拒时不按 60ms 间隔狂轮询：慢速重试间隔（测试里 400ms）内只各请求一次左右
    let reqs = kernel.requests();
    let streams = reqs
        .iter()
        .filter(|r| r.path.starts_with("/api/notify/stream"))
        .count();
    let polls = reqs
        .iter()
        .filter(|r| r.path.starts_with("/api/notify/recent"))
        .count();
    assert!(streams <= 3, "事件流重试过于频繁: {streams}");
    assert!(polls <= 3, "轮询过于频繁: {polls}");
}

#[test]
fn system_playback_stop_is_silent_and_safe() {
    // 只调用「停止」（空指针），不会发出任何声音；用来确认 winmm 导入与调用约定在本机可用
    PlaybackBackend::System.stop();
    PlaybackBackend::System.stop();
}

#[test]
fn service_settings_commands_roundtrip_with_chinese_errors() {
    let wav = pcm16_wav(1, &[800, -800]);
    let kernel = FakeKernel::start(move |req| {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", p) if p.starts_with("/api/notify/stream") => {
                Reply::Json(404, r#"{"ok":false}"#.to_string())
            }
            ("GET", p) if p.starts_with("/api/notify/recent") => Reply::Json(404, "{}".to_string()),
            ("GET", "/api/notify/config") => Reply::Json(
                200,
                r#"{"enabled":true,"volume":40,"unknownTopLevel":{"x":1},"events":{"done":{"enabled":false}},"tts":{"api":{"hasKey":true}}}"#.to_string(),
            ),
            ("POST", "/api/notify/config") => Reply::Json(
                400,
                r#"{"ok":false,"error":"音量必须在 0 到 100 之间"}"#.to_string(),
            ),
            ("POST", "/api/notify/tts") => Reply::Json(
                200,
                r#"{"id":"0123456789abcdef","cached":false,"bytes":48,"durationMs":3,"url":"/api/notify/audio/0123456789abcdef"}"#.to_string(),
            ),
            ("GET", "/api/notify/audio/0123456789abcdef") => Reply::Bytes(200, "audio/wav", wav.clone()),
            ("POST", "/api/notify/phrases") => Reply::Json(
                200,
                r#"{"id":"abcdef0123456789","name":"确认提醒","text":"请确认","pinned":true}"#.to_string(),
            ),
            ("GET", "/api/notify/phrases") => Reply::Json(
                200,
                r#"{"items":[{"id":"abcdef0123456789","name":"确认提醒","text":"请确认","engine":"local","uses":2,"pinned":true}]}"#.to_string(),
            ),
            ("DELETE", "/api/notify/phrases/abcdef0123456789") => Reply::Json(200, r#"{"ok":true}"#.to_string()),
            ("POST", "/api/notify/test") => Reply::Json(200, r#"{"ok":true}"#.to_string()),
            ("GET", "/api/notify/voices") => Reply::Json(401, r#"{"ok":false,"error":"missing-or-bad-token"}"#.to_string()),
            _ => Reply::Json(404, "{}".to_string()),
        }
    });
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        Some("tok".into()),
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let wait = Duration::from_secs(5);
    let mut inbox = UiInbox::default();

    // 1. 读取：缺字段取默认，未知字段忽略
    svc.send(NotifyCommand::FetchConfig);
    let Some(NotifyUiEvent::Config(Ok(cfg))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Config(_)))
    else {
        panic!("应收到配置");
    };
    assert_eq!(cfg.volume, 40);
    assert!(!cfg.events.done.enabled);
    assert_eq!(cfg.events.done.min_turn_sec, Some(5));
    assert!(cfg.tts.api.has_key);
    assert_eq!(
        cfg.events.attention,
        NotifyConfig::default().events.attention
    );

    // 2. 保存被 400 拒绝：中文错误，且请求体只含改动字段
    svc.send(NotifyCommand::SaveConfig(json!({ "volume": 120 })));
    let Some(NotifyUiEvent::ConfigSaved(Err(e))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)))
    else {
        panic!("应收到保存失败");
    };
    assert_eq!(e, "保存提示音设置失败：音量必须在 0 到 100 之间");

    // 3. 401：中文鉴权提示
    svc.send(NotifyCommand::FetchVoices);
    let Some(NotifyUiEvent::Voices(Err(e))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Voices(_)))
    else {
        panic!("应收到语音列表失败");
    };
    assert!(e.contains("鉴权未通过"), "{e}");

    // 4. 语音播报试听：先合成再按音量播放；草稿里的语速照发，语音为空（系统默认）也明确发空串
    svc.send(NotifyCommand::PreviewTts {
        text: "你好".into(),
        engine: Some("local".into()),
        voice: Some(String::new()),
        rate: Some(-3),
        volume: 50,
    });
    let Some(NotifyUiEvent::Played {
        result: Ok(report), ..
    }) = inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Played { .. }))
    else {
        panic!("应收到试听结果");
    };
    assert!(report.scaled && !report.from_cache);
    let clip = rx.recv_timeout(wait).unwrap();
    assert_eq!(samples_of(&clip), vec![400, -400]);

    // 5. 新增常用语音：返回条目后自动刷新列表
    svc.send(NotifyCommand::AddPhrase {
        text: "请确认".into(),
        name: Some("确认提醒".into()),
        engine: Some("local".into()),
        voice: Some(String::new()),
        rate: Some(2),
    });
    let Some(NotifyUiEvent::PhraseAdded(Ok(Some(p)))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::PhraseAdded(_)))
    else {
        panic!("应收到新增结果");
    };
    assert_eq!(p.id, "abcdef0123456789");
    let Some(NotifyUiEvent::Phrases(Ok(list))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Phrases(_)))
    else {
        panic!("新增后应刷新列表");
    };
    assert_eq!(list.len(), 1);
    assert!(list[0].pinned);

    // 6. 删除：非法 id 在本地拦截，合法 id 走 DELETE
    svc.send(NotifyCommand::DeletePhrase {
        id: "../config".into(),
    });
    let Some(NotifyUiEvent::PhraseDeleted { result: Err(e), .. }) = inbox.wait(&svc, wait, |e| {
        matches!(e, NotifyUiEvent::PhraseDeleted { .. })
    }) else {
        panic!("应拦截非法 id");
    };
    assert!(e.contains("不合法"));
    svc.send(NotifyCommand::DeletePhrase {
        id: "abcdef0123456789".into(),
    });
    let Some(NotifyUiEvent::PhraseDeleted { result, .. }) = inbox.wait(&svc, wait, |e| {
        matches!(e, NotifyUiEvent::PhraseDeleted { .. })
    }) else {
        panic!("应收到删除结果");
    };
    assert!(result.is_ok());

    // 7. 发送测试提示
    svc.send(NotifyCommand::SendTest {
        kind: NotifyKind::Attention,
    });
    let Some(NotifyUiEvent::TestSent { result, .. }) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::TestSent { .. }))
    else {
        panic!("应收到测试结果");
    };
    assert!(result.is_ok());

    let reqs = kernel.requests();
    let save = reqs
        .iter()
        .find(|r| r.method == "POST" && r.path == "/api/notify/config")
        .unwrap();
    assert_eq!(save.json(), json!({ "volume": 120 }));
    assert_eq!(save.header("x-soul-token"), Some("tok"));
    let tts = reqs.iter().find(|r| r.path == "/api/notify/tts").unwrap();
    assert_eq!(
        tts.json(),
        json!({ "text": "你好", "engine": "local", "voice": "", "rate": -3 })
    );
    let add = reqs
        .iter()
        .find(|r| r.method == "POST" && r.path == "/api/notify/phrases")
        .unwrap();
    assert_eq!(
        add.json(),
        json!({ "text": "请确认", "name": "确认提醒", "engine": "local", "voice": "", "rate": 2 })
    );
    let test = reqs.iter().find(|r| r.path == "/api/notify/test").unwrap();
    assert_eq!(test.json(), json!({ "kind": "attention" }));
    assert!(
        !reqs.iter().any(|r| r.path.contains("..")),
        "非法 id 不应发出请求"
    );
    svc.shutdown();
}

// ═════════════════════════════════════════════════════════════════════════════
// 界面：设置子页状态、无头渲染、角落提示
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn settings_state_hydrates_tracks_dirty_and_builds_minimal_patch() {
    let mut st = NotifySettingsState::default();
    assert!(st.build_save_patch().is_err(), "未读到内核配置时不应保存");
    let server =
        NotifyConfig::from_value(&json!({ "volume": 60, "tts": { "api": { "hasKey": true } } }));
    st.apply(NotifyUiEvent::Config(Ok(server.clone())), 1.0);
    assert_eq!(st.draft, server);
    assert!(!st.is_dirty());
    assert_eq!(st.build_save_patch().unwrap(), None);

    st.draft.volume = 25;
    st.key_input = "  sk-test-value  ".into();
    assert!(st.is_dirty() && st.has_pending_changes());
    let patch = st.build_save_patch().unwrap().unwrap();
    assert_eq!(
        patch,
        json!({ "volume": 25, "tts": { "api": { "key": "sk-test-value" } } })
    );

    // 改到一半时内核配置刷新：不吞掉草稿
    st.apply(
        NotifyUiEvent::Config(Ok(NotifyConfig::from_value(&json!({ "volume": 61 })))),
        2.0,
    );
    assert_eq!(st.draft.volume, 25);
    assert_eq!(st.server.as_ref().unwrap().volume, 61);

    // 校验：语音播报缺文字、常用语音未选择
    st.draft.events.attention.sound.mode = "tts".into();
    st.draft.events.attention.sound.text = "   ".into();
    assert!(st.validate().unwrap_err().contains("请填写播报文字"));
    st.draft.events.attention.sound.text = "x".repeat(MAX_TTS_TEXT_CHARS + 1);
    assert!(st.validate().unwrap_err().contains("上限"));
    st.draft.events.attention.sound.text = "请看一下".into();
    st.draft.events.done.sound.mode = "phrase".into();
    assert!(st.validate().unwrap_err().contains("常用语音"));
    st.draft.events.done.sound.phrase_id = Some("abc".into());
    assert!(st.validate().is_ok());

    // 保存成功后草稿与基准一致
    let saved = st.draft.clone();
    st.apply(NotifyUiEvent::ConfigSaved(Ok(saved.clone())), 3.0);
    assert_eq!(st.server.as_ref(), Some(&saved));
    assert!(!st.is_dirty());
    assert!(st.flash.as_ref().is_some_and(|f| f.ok));
    st.apply(
        NotifyUiEvent::ConfigSaved(Err("保存提示音设置失败：x".into())),
        4.0,
    );
    assert!(st
        .flash
        .as_ref()
        .is_some_and(|f| !f.ok && f.text.contains("保存提示音设置失败")));
}

fn rich_state() -> NotifySettingsState {
    let mut st = NotifySettingsState::default();
    let mut cfg = NotifyConfig::default();
    cfg.events.attention.sound.mode = "tts".into();
    cfg.events.done.sound.mode = "phrase".into();
    cfg.events.done.sound.phrase_id = Some("gone".into());
    cfg.tts.api.has_key = true;
    st.apply(NotifyUiEvent::Config(Ok(cfg)), 0.5);
    st.apply(
        NotifyUiEvent::Voices(Ok(NotifyVoices::from_value(&json!({
            "available": true, "local": [{ "name": "Microsoft Huihui", "culture": "zh-CN", "gender": "Female" }]
        })))),
        0.5,
    );
    st.apply(
        NotifyUiEvent::Phrases(Ok(parse_phrase_list(&json!({ "items": [
            { "id": "p1", "name": "确认提醒", "text": "请确认一下", "engine": "local", "durationMs": 900, "uses": 1, "lastUsedAt": now_ms(), "pinned": true },
            { "id": "p2", "text": "任务做完了", "engine": "api", "voice": "alloy" }
        ]})))),
        0.5,
    );
    st.rename = Some(("p2".into(), "完成".into()));
    st.confirm_delete = Some(("p1".into(), 99.0));
    st
}

#[test]
fn settings_tab_renders_headless_in_every_branch_without_service() {
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let mut st = NotifySettingsState::default();
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            render_notify_settings_with(ui, &mut st, None, 1.0);
        });
    });
    assert!(!out.shapes.is_empty(), "空状态下应能渲染");

    let mut rich = rich_state();
    for engine in ["breezeblue", "edge", "local", "api", "unknown"] {
        rich.draft.tts.engine = engine.into();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    render_notify_settings_with(ui, &mut rich, None, 1.0);
                });
            });
        });
        assert!(!out.shapes.is_empty(), "引擎 {engine} 分支应能渲染");
    }
    // 没有服务时，任何操作都只给出中文提示，不会崩溃
    assert!(rich.flash.is_none());
}

#[test]
fn phrase_and_test_results_update_flash_and_rename_state() {
    let mut st = rich_state();
    st.apply(
        NotifyUiEvent::PhraseAdded(Ok(Some(NotifyPhrase {
            id: "p3".into(),
            name: "新语音".into(),
            ..Default::default()
        }))),
        1.0,
    );
    assert!(st.flash.as_ref().unwrap().text.contains("新语音"));
    st.apply(
        NotifyUiEvent::PhraseDeleted {
            id: "p1".into(),
            result: Err("删除常用语音失败：HTTP 500".into()),
        },
        1.0,
    );
    assert!(!st.flash.as_ref().unwrap().ok);
    st.apply(
        NotifyUiEvent::Phrases(Ok(vec![NotifyPhrase {
            id: "p1".into(),
            ..Default::default()
        }])),
        1.0,
    );
    assert!(st.rename.is_none(), "被删条目的改名状态应清除");
    st.apply(
        NotifyUiEvent::TestSent {
            kind: NotifyKind::Done,
            result: Ok(()),
        },
        1.0,
    );
    assert!(st.flash.as_ref().unwrap().text.contains("任务完成时"));
}

#[test]
fn toasts_render_headless_without_intercepting_input() {
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.push_toast_for_test(
        Some(NotifyKind::Attention),
        "需要你来处理",
        "智能体在等你确认授权",
    );
    svc.push_toast_for_test(None, "测试提示音", "");

    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        render_toasts_with(ctx, Some(&svc));
    });
    assert!(!out.shapes.is_empty(), "角落提示应产出图元");
    let rect = ctx
        .memory(|m| m.area_rect(egui::Id::new("agentsoul_notify_toasts")))
        .expect("应记录角落提示的区域");
    // 鼠标移到提示上：提示不参与命中测试，鼠标仍属于下面的界面（同时走一遍悬停淡出分支）
    let hover = egui::RawInput {
        events: vec![egui::Event::PointerMoved(rect.center())],
        ..Default::default()
    };
    let out = ctx.run(hover, |ctx| render_toasts_with(ctx, Some(&svc)));
    assert!(!out.shapes.is_empty());
    assert!(!ctx.is_pointer_over_area(), "角落提示不应拦截鼠标");
    assert!(!ctx.wants_pointer_input());
    assert_eq!(svc.take_visible_toasts(Instant::now()).len(), 2);

    // 没有服务时什么都不画
    let out = ctx.run(egui::RawInput::default(), |ctx| {
        render_toasts_with(ctx, None)
    });
    assert!(out.shapes.is_empty());
    svc.shutdown();
}

// ═════════════════════════════════════════════════════════════════════════════
// 文案与源码零豆腐块审计
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn notify_labels_and_sources_have_no_tofu_symbols() {
    use crate::ui_kit::check_text_no_tofu_symbols;
    for label in NOTIFY_UI_LABELS {
        assert!(
            check_text_no_tofu_symbols(label),
            "文案含易乱码符号: {label}"
        );
    }
    for (_, label) in PLAY_ON_OPTIONS
        .iter()
        .chain(SOUND_MODES.iter())
        .chain(TTS_ENGINES.iter())
    {
        assert!(check_text_no_tofu_symbols(label), "{label}");
    }
    for kind in NotifyKind::ALL {
        assert!(check_text_no_tofu_symbols(kind.label_zh()));
        assert!(check_text_no_tofu_symbols(kind.default_title_zh()));
        assert!(check_text_no_tofu_symbols(kind.default_text()));
    }
    let sources: &[(&str, &str)] = &[
        ("notify/mod.rs", include_str!("mod.rs")),
        ("notify/models.rs", include_str!("models.rs")),
        ("notify/panel.rs", include_str!("panel.rs")),
        ("notify/player.rs", include_str!("player.rs")),
        ("notify/service.rs", include_str!("service.rs")),
        ("notify/sse.rs", include_str!("sse.rs")),
        ("notify/wav.rs", include_str!("wav.rs")),
    ];
    for &(name, src) in sources {
        for (i, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            assert!(
                check_text_no_tofu_symbols(code),
                "{name} 第 {} 行检出易乱码符号: {}",
                i + 1,
                code.trim()
            );
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 复核补充：对齐 docs/notify-api.md 的增补字段、播放排队、退出、角落提示避让
// ═════════════════════════════════════════════════════════════════════════════

#[test]
fn poll_path_always_identifies_native_client() {
    assert_eq!(
        recent_poll_path(None),
        "/api/notify/recent?client=native&after=0"
    );
    assert_eq!(
        recent_poll_path(Some(42)),
        "/api/notify/recent?client=native&after=42"
    );
}

#[test]
fn notify_event_parses_doc_example_with_additive_fields() {
    // docs/notify-api.md 第 6 节的事件形状：audio.mode、source、test、fallback + fallbackReason，sessionId 可为 null
    let line = r#"{"type":"notify","seq":7,"kind":"done","sessionId":null,"title":"测试提示音","text":"这是一条测试","audio":{"url":"/api/notify/chime/done","volume":70,"mode":"chime"},"sink":"native","ts":1733240000000,"source":"test","fallback":"chime","fallbackReason":"常用语音库里找不到这一条\n（可能被删了）","test":true}"#;
    let ev = NotifyEvent::from_json_str(line).unwrap();
    assert_eq!(ev.session_id, "");
    assert_eq!(ev.audio.as_ref().unwrap().mode.as_deref(), Some("chime"));
    assert_eq!(ev.source, "test");
    assert!(ev.test);
    assert_eq!(ev.fallback.as_deref(), Some("chime"));
    assert_eq!(
        ev.fallback_reason.as_deref(),
        Some("常用语音库里找不到这一条 （可能被删了）"),
        "原因压成单行"
    );
    // 没有回退时即使带了原因也不采用；mode 统一小写
    let ev = NotifyEvent::from_json_str(
        r#"{"type":"notify","kind":"attention","fallbackReason":"x","audio":{"url":"/api/notify/audio/0123456789abcdef","mode":"TTS"}}"#,
    )
    .unwrap();
    assert!(ev.fallback_reason.is_none());
    assert_eq!(ev.audio.unwrap().mode.as_deref(), Some("tts"));
    assert!(!ev.test);
    // 超长原因截断到 160 字
    let long = "很".repeat(400);
    let ev = NotifyEvent::from_value(
        &json!({ "type": "notify", "kind": "done", "fallback": "chime", "fallbackReason": long }),
    )
    .unwrap();
    assert_eq!(ev.fallback_reason.unwrap().chars().count(), 160);
}

#[test]
fn phrase_items_use_iso_times_null_last_used_and_kernel_url() {
    let list = parse_phrase_list(&json!({ "items": [
        { "id": "00112233aabbccdd", "name": "复核", "text": "请确认", "engine": "local", "voice": "",
          "bytes": 1000, "durationMs": 900, "createdAt": "2026-12-03T10:00:00.000Z", "lastUsedAt": null,
          "uses": 0, "pinned": true, "url": "/api/notify/audio/00112233aabbccdd" },
        { "id": "ffeeddccbbaa0099", "text": "旧内核没有 url" }
    ]}));
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].created_at_ms, Some(1_796_292_000_000));
    assert_eq!(list[0].last_used_at_ms, None);
    assert_eq!(
        list[0].audio_url().as_deref(),
        Some("/api/notify/audio/00112233aabbccdd")
    );
    assert_eq!(list[1].url, None);
    assert_eq!(
        list[1].audio_url().as_deref(),
        Some("/api/notify/audio/ffeeddccbbaa0099")
    );
}

#[test]
fn config_key_source_is_read_only_and_voices_error_is_kept() {
    let blank = NotifyConfig::default();
    assert_eq!(blank.tts.api.key_source, "none");
    assert_eq!(blank.tts.breezeblue.key_source, "none");
    let legacy = NotifyConfig::from_value(&json!({
        "tts": { "api":{"hasKey":true}, "breezeblue":{"hasKey":true} }
    }));
    assert!(legacy.tts.api.key_source.is_empty() && legacy.tts.breezeblue.key_source.is_empty());
    let cfg = NotifyConfig::from_value(
        &json!({ "tts": { "api": { "hasKey": true, "keySource": "ENV" } } }),
    );
    assert_eq!(cfg.tts.api.key_source, "env");
    let as_json = serde_json::to_value(&cfg).unwrap();
    assert!(
        as_json["tts"]["api"].get("keySource").is_none(),
        "只读字段不序列化"
    );
    assert!(as_json["tts"]["api"].get("hasKey").is_none());
    let mut draft = cfg.clone();
    draft.volume = 10;
    assert_eq!(draft.patch_against(&cfg).unwrap(), json!({ "volume": 10 }));

    let v = NotifyVoices::from_value(
        &json!({ "available": false, "local": [], "error": "  不是 Windows  " }),
    );
    assert!(!v.available);
    assert_eq!(v.error.as_deref(), Some("不是 Windows"));
}

#[test]
fn settings_state_follows_kernel_readonly_key_fields() {
    let mut st = NotifySettingsState::default();
    st.apply(
        NotifyUiEvent::Config(Ok(NotifyConfig::from_value(&json!({ "volume": 60 })))),
        1.0,
    );
    st.draft.volume = 30; // 改到一半
    st.apply(
        NotifyUiEvent::Config(Ok(NotifyConfig::from_value(&json!({
            "volume": 60, "tts": { "api": { "hasKey": true, "keySource": "dpapi" } }
        })))),
        2.0,
    );
    assert_eq!(st.draft.volume, 30, "草稿不被吞掉");
    assert!(st.draft.tts.api.has_key);
    assert_eq!(st.draft.tts.api.key_source, "dpapi");
    st.draft.volume = 60; // 改回原值
    assert!(!st.is_dirty(), "只读字段跟随内核，改回原值后不应再算有改动");
}

#[test]
fn numeric_ranges_match_kernel_validation() {
    // 与内核 src/notify/settings.mjs 的校验一致（真内核联调测试里还会逐个边界实测一遍）
    assert_eq!(COOLDOWN_SEC_RANGE, 0..=3600);
    assert_eq!(MIN_TURN_SEC_RANGE, 0..=86_400);
    assert_eq!(CACHE_MAX_ENTRIES_RANGE, 1..=10_000);
    assert_eq!(CACHE_MAX_MB_RANGE, 1..=2048);
}

#[test]
fn fallback_note_uses_kernel_reason_instead_of_blaming_tts() {
    assert_eq!(
        fallback_note(None),
        "设定的提示内容暂时用不了，已改用默认提示音"
    );
    assert_eq!(fallback_note(Some("   ")), fallback_note(None));
    let n = fallback_note(Some("常用语音库里找不到这一条（可能被删了）"));
    assert!(
        n.contains("找不到这一条") && n.contains("默认提示音"),
        "{n}"
    );
    assert!(!n.contains("语音合成失败"));
    assert!(fallback_note(Some(&"长".repeat(300))).chars().count() < 90);
}

#[test]
fn volume_preview_is_debounced_and_never_fires_while_dragging() {
    let i = VolumeSliderInput::default();
    // 拖动中不试听，松手试听一次
    let drag = VolumeSliderInput {
        dragged: true,
        changed: true,
        ..i
    };
    assert_eq!(volume_preview_step(drag, None, 1.0), (None, false));
    let stop = VolumeSliderInput {
        drag_stopped: true,
        ..i
    };
    assert_eq!(volume_preview_step(stop, Some(9.0), 1.1), (None, true));
    // 键盘连调：每次变化都往后推，停手之后只响一次
    let key = VolumeSliderInput { changed: true, ..i };
    let (due, now) = volume_preview_step(key, None, 2.0);
    assert!(!now);
    let d1 = due.unwrap();
    assert!(d1 > 2.0);
    let (due, now) = volume_preview_step(key, due, 2.1);
    assert!(!now && due.unwrap() > d1);
    let (same, now) = volume_preview_step(i, due, 2.2);
    assert!(!now);
    assert_eq!(same, due);
    assert_eq!(volume_preview_step(i, due, 5.0), (None, true));
    assert_eq!(volume_preview_step(i, None, 6.0), (None, false));
    // 单击滑轨后按住不放：一直顺延到松开
    let (d, _) = volume_preview_step(key, None, 7.0);
    let held = VolumeSliderInput {
        pointer_down: true,
        ..i
    };
    let (d2, now) = volume_preview_step(held, d, 9.0);
    assert!(!now && d2.unwrap() > 9.0);
}

#[test]
fn busy_note_shows_pending_preview_and_never_sticks_on_a_stopped_service() {
    let mut st = NotifySettingsState::default();
    assert_eq!(busy_note(&st, FlashArea::Events), None);
    st.previewing = Some("语音播报".into());
    assert!(busy_note(&st, FlashArea::Events)
        .unwrap()
        .contains("正在准备试听"));
    assert_eq!(
        busy_note(&st, FlashArea::Library),
        None,
        "只在发起试听的那一节显示"
    );
    st.apply(
        NotifyUiEvent::Played {
            label: "语音播报".into(),
            result: Err("合成试听语音失败：x".into()),
        },
        1.0,
    );
    assert_eq!(busy_note(&st, FlashArea::Events), None);
    st.testing = Some(NotifyKind::Done);
    assert!(busy_note(&st, FlashArea::Events)
        .unwrap()
        .contains("任务完成时"));

    // 服务已停止：命令发不出去时不显示「正在准备试听」，而是直接给出中文提示
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.shutdown();
    let mut st = NotifySettingsState::default();
    st.preview_chime(Some(&svc), NotifyKind::Done, FlashArea::Overview, 1.0);
    assert!(st.previewing.is_none());
    let f = st.flash.as_ref().unwrap();
    assert!(
        !f.ok && f.area == FlashArea::Overview && f.text.contains("已停止"),
        "{f:?}"
    );
}

#[test]
fn play_queue_merges_caps_backlog_and_keeps_latest_preview() {
    let mut q = PlayQueue::default();
    assert!(q.is_empty());
    let ev = |url: &str, vol: u32| PlayJob::event(url.to_string(), vol);
    q.push(ev("/api/notify/chime/done", 70), 3);
    q.push(ev("/api/notify/chime/done", 70), 3); // 同一段声音合并
    q.push(ev("/api/notify/chime/done", 40), 3); // 音量不同不合并
    q.push(ev("/api/notify/chime/attention", 70), 3);
    q.push(ev("/api/notify/audio/0123456789abcdef", 70), 3); // 超出积压上限，挤掉最旧的
    let left: Vec<(String, u32)> = q.events.iter().map(|j| (j.url.clone(), j.volume)).collect();
    assert_eq!(
        left,
        vec![
            ("/api/notify/chime/done".to_string(), 40),
            ("/api/notify/chime/attention".to_string(), 70),
            ("/api/notify/audio/0123456789abcdef".to_string(), 70),
        ]
    );
    assert_eq!(q.skipped, 2);
    q.push(
        PlayJob::preview("/api/notify/chime/done".into(), 10, "a".into()),
        3,
    );
    q.push(
        PlayJob::preview("/api/notify/chime/done".into(), 20, "b".into()),
        3,
    );
    assert_eq!(
        q.preview.as_ref().unwrap().label.as_deref(),
        Some("b"),
        "连续试听只放最后一次"
    );
    assert_eq!(q.skipped, 3);
    assert_eq!(q.events.len(), 3, "试听不占事件队列");

    // 合并时取较晚的过期时刻：补回的旧事件快过期了，又来一条同样的新事件，新事件的声音不能跟着丢
    let now = Instant::now();
    let mut q = PlayQueue::default();
    q.push(
        PlayJob::event_until(
            "/api/notify/chime/done".into(),
            70,
            now + Duration::from_secs(1),
        ),
        3,
    );
    q.push(
        PlayJob::event_until(
            "/api/notify/chime/done".into(),
            70,
            now + Duration::from_secs(30),
        ),
        3,
    );
    assert_eq!(q.events.len(), 1);
    assert_eq!(q.events[0].expires_at, Some(now + Duration::from_secs(30)));
    q.push(
        PlayJob::event_until(
            "/api/notify/chime/done".into(),
            70,
            now + Duration::from_secs(5),
        ),
        3,
    );
    assert_eq!(
        q.events[0].expires_at,
        Some(now + Duration::from_secs(30)),
        "不会被更早的缩短"
    );
}

#[test]
fn wav_duration_is_estimated_from_byte_rate() {
    let wav = pcm16_wav(1, &vec![0i16; 4000]); // 8000 Hz 单声道 16-bit：4000 个样本 = 500 ms
    let p = prepare_wav_for_playback(&wav, 1.0).unwrap();
    assert_eq!(p.duration, Duration::from_millis(500));
    // 头里的 nAvgBytesPerSec 写坏成 0 时按 采样率 x 块对齐 估算
    let mut broken = wav.clone();
    broken[28..32].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        prepare_wav_for_playback(&broken, 1.0).unwrap().duration,
        Duration::from_millis(500)
    );
}

/// 8000 Hz 单声道、指定时长的 16-bit PCM。
fn pcm16_wav_ms(ms: u32, level: i16) -> Vec<u8> {
    pcm16_wav(1, &vec![level; (8 * ms) as usize])
}

#[test]
fn service_plays_event_sounds_one_after_another_and_merges_duplicates() {
    let long = pcm16_wav_ms(400, 1000);
    let short = pcm16_wav(1, &[3000, -3000]);
    let kernel = FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            Reply::Sse {
                frames: vec![
                    sse_frame(&notify_json(
                        1,
                        "attention",
                        "native",
                        "需要处理",
                        "/api/notify/chime/attention",
                        100,
                    )),
                    sse_frame(&notify_json(
                        2,
                        "done",
                        "native",
                        "完成 1",
                        "/api/notify/chime/done",
                        100,
                    )),
                    sse_frame(&notify_json(
                        3,
                        "done",
                        "native",
                        "完成 2",
                        "/api/notify/chime/done",
                        100,
                    )),
                ],
                hold: Duration::from_secs(3),
            }
        } else if req.path.starts_with("/api/notify/recent") {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.to_string())
        } else if req.path == "/api/notify/chime/attention" {
            Reply::Bytes(200, "audio/wav", long.clone())
        } else if req.path == "/api/notify/chime/done" {
            Reply::Bytes(200, "audio/wav", short.clone())
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let first = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("第一条应播放");
    let t1 = Instant::now();
    assert_eq!(samples_of(&first).len(), 3200);
    let second = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("第二条应在第一条放完后播放");
    let gap = t1.elapsed();
    assert_eq!(samples_of(&second), vec![3000, -3000]);
    assert!(
        gap >= Duration::from_millis(350),
        "不应掐断上一条（只隔了 {gap:?}）"
    );
    assert!(gap < Duration::from_secs(2), "也不应拖太久（{gap:?}）");
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_err(),
        "排队中两条相同的完成提示音应合并成一次"
    );
    assert_eq!(svc.status_snapshot().plays_skipped, 1);
    assert_eq!(svc.status_snapshot().plays, 2);
    assert_eq!(
        svc.take_visible_toasts(Instant::now()).len(),
        3,
        "提示条一条不少"
    );
    svc.shutdown();
}

#[test]
fn service_preview_interrupts_a_long_event_sound_immediately() {
    let long = pcm16_wav_ms(2000, 1000);
    let phrase = pcm16_wav(1, &[5000, -5000]);
    let kernel = FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            Reply::Sse {
                frames: vec![sse_frame(&notify_json(
                    1,
                    "attention",
                    "native",
                    "需要处理",
                    "/api/notify/chime/attention",
                    100,
                ))],
                hold: Duration::from_secs(4),
            }
        } else if req.path.starts_with("/api/notify/recent") {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.to_string())
        } else if req.path == "/api/notify/chime/attention" {
            Reply::Bytes(200, "audio/wav", long.clone())
        } else if req.path == "/api/notify/audio/0123456789abcdef" {
            Reply::Bytes(200, "audio/wav", phrase.clone())
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let mut inbox = UiInbox::default();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("事件提示音应播放");
    let t = Instant::now();
    svc.send(NotifyCommand::PlayPhrase {
        id: "0123456789abcdef".into(),
        url: Some("/api/notify/audio/0123456789abcdef".into()),
        label: "常用语音「复核」".into(),
        volume: 100,
    });
    let clip = rx.recv_timeout(Duration::from_secs(3)).expect("试听应播放");
    assert_eq!(samples_of(&clip), vec![5000, -5000]);
    assert!(
        t.elapsed() < Duration::from_millis(600),
        "试听不应等 2 秒的事件提示音放完（{:?}）",
        t.elapsed()
    );
    let Some(NotifyUiEvent::Played {
        label,
        result: Ok(r),
    }) = inbox.wait(&svc, Duration::from_secs(3), |e| {
        matches!(e, NotifyUiEvent::Played { .. })
    })
    else {
        panic!("应回报试听结果");
    };
    assert_eq!(label, "常用语音「复核」");
    assert_eq!(r.duration_ms, 0);
    // 内核给的地址不在 /api/notify/ 之下：拒绝，不发请求
    svc.send(NotifyCommand::PlayPhrase {
        id: "0123456789abcdef".into(),
        url: Some("/api/config".into()),
        label: "坏地址".into(),
        volume: 100,
    });
    let Some(NotifyUiEvent::Played { result: Err(e), .. }) =
        inbox.wait(&svc, Duration::from_secs(3), |e| {
            matches!(e, NotifyUiEvent::Played { .. })
        })
    else {
        panic!("应拒绝不在白名单里的地址");
    };
    assert!(e.contains("/api/notify/"), "{e}");
    assert!(!kernel.requests().iter().any(|r| r.path == "/api/config"));
    svc.shutdown();
}

#[test]
fn shutdown_is_bounded_even_with_requests_in_flight() {
    let kernel = FakeKernel::start(|req| {
        if req.path.starts_with("/api/notify/stream") || req.path == "/api/notify/tts" {
            // 一直不回完：模拟卡住的事件流与合成
            Reply::Sse {
                frames: vec![],
                hold: Duration::from_secs(8),
            }
        } else if req.path.starts_with("/api/notify/recent") {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.to_string())
        } else {
            Reply::Json(404, "{}".to_string())
        }
    });
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.send(NotifyCommand::PreviewTts {
        text: "卡住的合成".into(),
        engine: None,
        voice: None,
        rate: None,
        volume: 50,
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while !kernel
        .requests()
        .iter()
        .any(|r| r.path == "/api/notify/tts")
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    let t = Instant::now();
    assert!(
        svc.shutdown_within(Duration::from_secs(3)),
        "后台线程应能结束"
    );
    assert!(
        t.elapsed() < Duration::from_millis(1500),
        "关闭不应被在途请求拖住（{:?}）",
        t.elapsed()
    );
    assert_eq!(svc.status_snapshot().status, StreamStatus::Stopped);
    assert!(!svc.send(NotifyCommand::FetchConfig), "关闭后不再接受命令");
    svc.shutdown(); // 幂等
}

#[test]
fn toast_bounds_prefer_area_left_by_panels() {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
    let avail = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(980.0, 770.0));
    assert_eq!(toast_bounds(screen, avail), avail);
    // 剩下的区域太窄、或不合法时退回整个窗口
    let narrow = egui::Rect::from_min_max(egui::pos2(0.0, 48.0), egui::pos2(150.0, 770.0));
    assert_eq!(toast_bounds(screen, narrow), screen);
    assert_eq!(toast_bounds(screen, egui::Rect::NOTHING), screen);
}

#[test]
fn toasts_stay_clear_of_right_side_panel_and_bottom_bar() {
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.push_toast_for_test(Some(NotifyKind::Done), "任务完成", "这一轮做完了");
    svc.push_toast_for_test(
        Some(NotifyKind::Attention),
        "需要你来处理",
        "智能体在等你回答",
    );
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        )),
        ..Default::default()
    };
    // 模拟主窗口：底部状态栏 + 右侧概览侧栏（SidePanel::right）+ 中央区，最后才画提示
    for _ in 0..3 {
        let _ = ctx.run(input.clone(), |ctx| {
            egui::TopBottomPanel::bottom("t_bottom_status")
                .exact_height(30.0)
                .show(ctx, |_| {});
            egui::SidePanel::right("t_overview_sidebar")
                .resizable(false)
                .exact_width(300.0)
                .show(ctx, |_| {});
            egui::CentralPanel::default().show(ctx, |_| {});
            render_toasts_with(ctx, Some(&svc));
        });
    }
    let rect = ctx
        .memory(|m| m.area_rect(egui::Id::new("agentsoul_notify_toasts")))
        .expect("应记录角落提示的区域");
    let side_left = 1280.0 - 300.0;
    assert!(
        rect.right() <= side_left + 0.5,
        "提示不应压在右侧侧栏上：{rect:?}，侧栏左缘 {side_left}"
    );
    assert!(rect.right() > side_left - 60.0, "仍应贴着右下角：{rect:?}");
    assert!(
        rect.bottom() <= 800.0 - 30.0 + 0.5,
        "提示不应压在底部状态栏上：{rect:?}"
    );
    assert!(rect.width() >= 200.0 && rect.height() > 40.0);
    svc.shutdown();
}

// ═════════════════════════════════════════════════════════════════════════════
// 第二轮：R2 约定的两个新增字段、试听带草稿参数、30 秒播放窗口、细栏 / 伴随态下的角落提示
// ═════════════════════════════════════════════════════════════════════════════

/// 一帧里画出来的所有文字（用来确认渲染走的是哪个分支）。
fn painted_text(out: &egui::FullOutput) -> String {
    fn walk(s: &egui::Shape, acc: &mut String) {
        match s {
            egui::Shape::Text(t) => {
                acc.push_str(t.galley.text());
                acc.push('\n');
            }
            egui::Shape::Vec(v) => v.iter().for_each(|x| walk(x, acc)),
            _ => {}
        }
    }
    let mut acc = String::new();
    for cs in &out.shapes {
        walk(&cs.shape, &mut acc);
    }
    acc
}

#[test]
fn config_r2_fields_default_when_missing_and_follow_kernel_when_present() {
    // 旧内核没有这两项：数值取约定默认值（3 秒 / false），并记下「内核没给」
    let old = NotifyConfig::from_value(&serde_json::from_str::<Value>(CONTRACT_CONFIG).unwrap());
    assert_eq!(
        old.events.attention.min_turn_sec,
        Some(DEFAULT_ATTENTION_MIN_TURN_SEC)
    );
    assert_eq!(
        old.events.done.include_federation,
        Some(DEFAULT_DONE_INCLUDE_FEDERATION)
    );
    assert_eq!(old.kernel_fields, NotifyKernelFields::default());
    // 新内核：照内核给的值
    let new = NotifyConfig::from_value(&json!({ "events": {
        "attention": { "minTurnSec": 12, "includeFederation": true },
        "done": { "minTurnSec": 7, "includeFederation": true }
    }}));
    assert_eq!(new.events.attention.min_turn_sec, Some(12));
    assert_eq!(
        new.events.attention.include_federation, None,
        "attention 没有这一项，内核带了也不认"
    );
    assert_eq!(new.events.done.min_turn_sec, Some(7));
    assert_eq!(new.events.done.include_federation, Some(true));
    assert!(new.kernel_fields.attention_min_turn && new.kernel_fields.done_include_federation);
    // 类型不对按没给处理：不崩、取默认、也不当成内核支持
    let bad = NotifyConfig::from_value(&json!({ "events": {
        "attention": { "minTurnSec": "abc" }, "done": { "includeFederation": "maybe" }
    }}));
    assert_eq!(
        bad.events.attention.min_turn_sec,
        Some(DEFAULT_ATTENTION_MIN_TURN_SEC)
    );
    assert_eq!(bad.events.done.include_federation, Some(false));
    assert_eq!(bad.kernel_fields, NotifyKernelFields::default());
    let huge =
        NotifyConfig::from_value(&json!({ "events": { "attention": { "minTurnSec": 1e9 } } }));
    assert_eq!(huge.events.attention.min_turn_sec, Some(86_400));
}

#[test]
fn patch_never_sends_r2_fields_the_kernel_did_not_report() {
    // 旧内核：只改了它不认识的两项 → 什么都不发（否则整次保存被「没有这个配置项」拒掉）
    let old_server = NotifyConfig::default();
    let mut draft = old_server.clone();
    draft.events.attention.min_turn_sec = Some(10);
    draft.events.done.include_federation = Some(true);
    assert_eq!(draft.patch_against(&old_server), None);
    draft.volume = 20;
    assert_eq!(
        draft.patch_against(&old_server),
        Some(json!({ "volume": 20 }))
    );

    // 新内核：照常发
    let new_server = NotifyConfig::from_value(&json!({ "events": {
        "attention": { "minTurnSec": 3 }, "done": { "includeFederation": false }
    }}));
    let mut draft = new_server.clone();
    assert_eq!(draft.patch_against(&new_server), None);
    draft.events.attention.min_turn_sec = Some(10);
    draft.events.done.include_federation = Some(true);
    assert_eq!(
        draft.patch_against(&new_server),
        Some(
            json!({ "events": { "attention": { "minTurnSec": 10 }, "done": { "includeFederation": true } } })
        )
    );

    // 删字段时顺手删掉变空的上层对象
    let mut v = json!({ "events": { "attention": { "minTurnSec": 1 } }, "volume": 2 });
    assert!(json_remove_path(
        &mut v,
        &["events", "attention", "minTurnSec"]
    ));
    assert_eq!(v, json!({ "volume": 2 }));
    assert!(!json_remove_path(&mut v, &["events", "done", "x"]));
    assert_eq!(v, json!({ "volume": 2 }));
}

#[test]
fn settings_tab_shows_r2_controls_only_when_kernel_reports_them() {
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let old_cfg = NotifyConfig::default();
    let new_cfg = NotifyConfig::from_value(&json!({ "events": {
        "attention": { "minTurnSec": 8 }, "done": { "includeFederation": true }
    }}));
    for (cfg, is_new) in [(old_cfg, false), (new_cfg, true)] {
        let mut st = NotifySettingsState::default();
        st.apply(NotifyUiEvent::Config(Ok(cfg.clone())), 0.0);
        let mut text = String::new();
        for _ in 0..2 {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_notify_settings_with(ui, &mut st, None, 1.0);
                });
            });
            text = painted_text(&out);
        }
        assert_eq!(
            text.contains("停下待处理时，回合至少持续"),
            is_new,
            "{text}"
        );
        assert_eq!(text.contains("联邦投递的回合完成时也提示"), is_new);
        assert_eq!(
            text.contains(super::panel::ATTENTION_MIN_TURN_LEGACY_NOTE),
            !is_new
        );
        assert_eq!(text.contains(super::panel::FEDERATION_LEGACY_NOTE), !is_new);
        assert!(
            !text.contains("等待确认或授权"),
            "内核没有工具授权流程，文案不应这样写"
        );
        assert!(
            !st.is_dirty(),
            "只渲染不应产生改动: {:?}",
            st.draft.patch_against(&cfg)
        );
    }
}

#[test]
fn save_rejected_for_an_unknown_field_keeps_draft_and_shows_reason() {
    // 半新不旧的内核：读配置时给了新字段，保存时却不认 —— 这一端照样不崩，草稿留着，提示内核的原因
    let kernel = FakeKernel::start(|req| {
        match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/notify/config") => Reply::Json(
            200,
            r#"{"volume":70,"events":{"attention":{"minTurnSec":3},"done":{"includeFederation":false}}}"#.into(),
        ),
        ("POST", "/api/notify/config") => Reply::Json(
            400,
            r#"{"ok":false,"error":"没有这个配置项：events.attention.minTurnSec","errors":[{"field":"events.attention.minTurnSec","message":"没有这个配置项：events.attention.minTurnSec"}]}"#.into(),
        ),
        (_, p) if p.starts_with("/api/notify/recent") => Reply::Json(200, r#"{"items":[],"seq":0}"#.into()),
        _ => Reply::Json(404, "{}".into()),
    }
    });
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        Some("tok".into()),
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let mut st = NotifySettingsState::default();
    let deadline = Instant::now() + Duration::from_secs(5);
    while st.server.is_none() && Instant::now() < deadline {
        st.pump(Some(&svc), 0.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(st
        .server
        .as_ref()
        .is_some_and(|s| s.kernel_fields.attention_min_turn));
    st.draft.events.attention.min_turn_sec = Some(20);
    st.submit_save(Some(&svc), FlashArea::Save, 1.0);
    assert!(st.saving);
    let deadline = Instant::now() + Duration::from_secs(5);
    while st.saving && Instant::now() < deadline {
        st.pump(Some(&svc), 1.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!st.saving);
    let f = st.flash.clone().expect("应提示保存结果");
    assert!(
        !f.ok && f.area == FlashArea::Save && f.text.contains("没有这个配置项"),
        "{f:?}"
    );
    assert_eq!(st.draft.events.attention.min_turn_sec, Some(20), "草稿保留");
    assert!(st.is_dirty());
    let save = kernel
        .requests()
        .into_iter()
        .find(|r| r.method == "POST" && r.path == "/api/notify/config")
        .unwrap();
    assert_eq!(
        save.json(),
        json!({ "events": { "attention": { "minTurnSec": 20 } } })
    );
    svc.shutdown();
}

#[test]
fn synth_params_carry_draft_voice_and_rate() {
    let mut c = NotifyConfig::default();
    c.tts.local.voice = "  ".into();
    c.tts.local.rate = 4;
    assert_eq!(
        c.synth_params().unwrap(),
        NotifySynthParams {
            engine: "local".into(),
            voice: String::new(),
            rate: Some(4),
            extra: serde_json::Map::new(),
        },
        "本机：语音为空也照发空串，语速照发"
    );
    c.tts.engine = String::new();
    assert_eq!(c.synth_params().unwrap().engine, "local");
    c.tts.engine = "api".into();
    c.tts.api.voice = " nova ".into();
    let api_p = c.synth_params().unwrap();
    assert_eq!(api_p.engine, "api");
    assert_eq!(api_p.voice, "nova");
    assert_eq!(api_p.rate, None);
    assert_eq!(api_p.extra.get("model"), Some(&json!("tts-1")));
    assert_eq!(api_p.extra.get("format"), Some(&json!("wav")));
    c.tts.api.voice = String::new();
    assert!(c.synth_params().unwrap_err().contains("音色"));

    // Edge 神经语音：默认音色 + 语速 + 音调
    c.tts.engine = "edge".into();
    c.tts.edge.voice = String::new();
    c.tts.edge.rate = 3;
    c.tts.edge.pitch = -5;
    let edge_p = c.synth_params().unwrap();
    assert_eq!(edge_p.engine, "edge");
    assert_eq!(edge_p.voice, DEFAULT_EDGE_VOICE);
    assert_eq!(edge_p.rate, Some(3));
    assert_eq!(edge_p.extra.get("pitch"), Some(&json!(-5)));

    // BreezeBlue 专属定制：缺 Voice ID 拦截；填好后透传多语与声线参数
    c.tts.engine = "breezeblue".into();
    c.tts.breezeblue.voice_id = "  ".into();
    assert!(c.synth_params().unwrap_err().contains("Voice ID"));
    c.tts.breezeblue.voice_id = "voice_demo_zh".into();
    c.tts.breezeblue.voice_id_en = "voice_demo_en".into();
    c.tts.breezeblue.stability = 0.62;
    c.tts.breezeblue.similarity_boost = 0.85;
    let bb_p = c.synth_params().unwrap();
    assert_eq!(bb_p.engine, "breezeblue");
    assert_eq!(bb_p.voice, "voice_demo_zh");
    assert_eq!(bb_p.rate, None);
    assert_eq!(bb_p.extra.get("voiceIdEn"), Some(&json!("voice_demo_en")));
    assert_eq!(bb_p.extra.get("cleanMarkdown"), Some(&json!(true)));
}

#[test]
fn breezeblue_and_edge_config_respect_kernel_fields_and_readonly_keys() {
    // 旧内核不含新字段：patch_against 不发新增字段
    let old = NotifyConfig::default();
    let mut draft = old.clone();
    draft.tts.local.volume = 60;
    draft.tts.edge.pitch = 10;
    draft.tts.breezeblue.voice_id = "voice_demo".into();
    draft.tts.api.provider = "fish".into();
    assert_eq!(draft.patch_against(&old), None);

    // 新内核回报新字段：宽容解析 + 只读密钥不序列化 + 最小补丁精确下发
    let new_srv = NotifyConfig::from_value(&json!({
        "tts": {
            "engine": "breezeblue",
            "local": { "voice": "", "rate": 0, "volume": 90 },
            "edge": { "voice": "zh-CN-YunxiNeural", "rate": 2, "pitch": -4 },
            "breezeblue": {
                "baseUrl": "https://api.breeze.blue/v1",
                "voiceId": "voice_demo_1",
                "voiceIdEn": "",
                "voiceIdJa": "",
                "stability": 0.5,
                "similarityBoost": 0.78,
                "cleanMarkdown": true,
                "hasKey": true,
                "keySource": "dpapi"
            },
            "api": { "provider": "openai", "format": "auto" }
        }
    }));
    assert!(new_srv.kernel_fields.local_volume);
    assert!(new_srv.kernel_fields.tts_edge);
    assert!(new_srv.kernel_fields.tts_breezeblue);
    assert!(new_srv.kernel_fields.api_provider);
    assert!(new_srv.tts.breezeblue.has_key);
    assert_eq!(new_srv.tts.breezeblue.key_source, "dpapi");
    let serialized = serde_json::to_value(&new_srv).unwrap();
    assert!(serialized["tts"]["breezeblue"].get("hasKey").is_none());
    assert!(serialized["tts"]["breezeblue"].get("keySource").is_none());

    let mut d2 = new_srv.clone();
    d2.tts.breezeblue.voice_id = "voice_demo_2".into();
    d2.tts.edge.pitch = 8;
    d2.tts.local.volume = 80;
    let patch = d2.patch_against(&new_srv).unwrap();
    assert_eq!(
        patch,
        json!({
            "tts": {
                "local": { "volume": 80 },
                "edge": { "pitch": 8 },
                "breezeblue": { "voiceId": "voice_demo_2" }
            }
        })
    );
}

#[test]
fn panel_preview_and_new_phrase_use_draft_voice_and_rate() {
    let wav = pcm16_wav(1, &[100, -100]);
    let kernel = FakeKernel::start(move |req| match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/api/notify/tts") => Reply::Json(
            200,
            r#"{"id":"0123456789abcdef","url":"/api/notify/audio/0123456789abcdef"}"#.into(),
        ),
        ("GET", "/api/notify/audio/0123456789abcdef") => {
            Reply::Bytes(200, "audio/wav", wav.clone())
        }
        ("POST", "/api/notify/phrases") => {
            Reply::Json(200, r#"{"id":"abcdef0123456789","pinned":true}"#.into())
        }
        ("GET", "/api/notify/phrases") => Reply::Json(200, r#"{"items":[]}"#.into()),
        (_, p) if p.starts_with("/api/notify/recent") => {
            Reply::Json(200, r#"{"items":[],"seq":0}"#.into())
        }
        _ => Reply::Json(404, "{}".into()),
    });
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let mut st = NotifySettingsState::default();
    // 内核里存的是慧慧、语速 0；草稿改成「系统默认语音」、语速 4，还没保存
    st.apply(
        NotifyUiEvent::Config(Ok(NotifyConfig::from_value(&json!({
            "tts": { "local": { "voice": "Microsoft Huihui Desktop", "rate": 0 } },
            "events": { "attention": { "sound": { "mode": "tts", "text": "请看一下" } } }
        })))),
        0.0,
    );
    st.draft.tts.local.voice = String::new();
    st.draft.tts.local.rate = 4;
    st.preview_rule(Some(&svc), NotifyKind::Attention, 1.0);
    assert!(st.previewing.is_some());
    st.new_phrase_text = "常用的一句".into();
    st.submit_add_phrase(Some(&svc), 1.0);
    assert!(st.adding_phrase);
    let find = |method: &str, path: &str| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(r) = kernel
                .requests()
                .into_iter()
                .find(|r| r.method == method && r.path == path)
            {
                return r;
            }
            assert!(Instant::now() < deadline, "没有收到 {method} {path}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(
        find("POST", "/api/notify/tts").json(),
        json!({ "text": "请看一下", "engine": "local", "voice": "", "rate": 4 })
    );
    assert_eq!(
        find("POST", "/api/notify/phrases").json(),
        json!({ "text": "常用的一句", "engine": "local", "voice": "", "rate": 4 })
    );

    // 在线 API 的音色为空：本地拦下、不发请求
    st.draft.tts.engine = "api".into();
    st.draft.tts.api.voice = "  ".into();
    st.previewing = None;
    st.preview_rule(Some(&svc), NotifyKind::Attention, 2.0);
    assert!(st.previewing.is_none());
    assert!(
        st.flash
            .as_ref()
            .is_some_and(|f| !f.ok && f.text.contains("音色")),
        "{:?}",
        st.flash
    );
    std::thread::sleep(Duration::from_millis(150));
    let tts_posts = kernel
        .requests()
        .iter()
        .filter(|r| r.path == "/api/notify/tts")
        .count();
    assert_eq!(tts_posts, 1);

    // 接口地址 / 模型改了没保存：试听用的是已保存的，界面要提醒
    assert!(!api_endpoint_unsaved(&st));
    st.draft.tts.api.base_url = "https://tts.example.invalid/v1".into();
    assert!(api_endpoint_unsaved(&st));
    svc.shutdown();
}

#[test]
fn event_play_deadline_caps_by_queue_wait_and_event_age() {
    let now = Instant::now();
    let t = now_ms();
    let max = Duration::from_secs(30);
    let w = EVENT_PLAY_WINDOW_MS;
    assert_eq!(w, 30_000, "与网页端播放器一致");
    assert_eq!(
        event_play_deadline(now, 0, t, w, max),
        now + max,
        "没有 ts：只按排队时长"
    );
    assert_eq!(event_play_deadline(now, t, t, w, max), now + max);
    assert_eq!(
        event_play_deadline(now, t - 25_000, t, w, max),
        now + Duration::from_secs(5)
    );
    assert_eq!(
        event_play_deadline(now, t - 45_000, t, w, max),
        now,
        "已经超出窗口"
    );
    assert_eq!(
        event_play_deadline(now, t + 60_000, t, w, max),
        now + max,
        "ts 比本机时钟还新：只按排队时长"
    );
    assert_eq!(
        event_play_deadline(now, t - 1_000, t, w, Duration::from_secs(10)),
        now + Duration::from_secs(10)
    );
    assert_eq!(NotifyOptions::default().stale_after_ms, 30_000);
}

/// 只轮询的假内核：第一次轮询给基线（seq=1），之后返回 `later()` 给的事件（每次现算 ts）。
fn polling_kernel(
    later: impl Fn(i64) -> Vec<Value> + Send + Sync + 'static,
    audio: Vec<(&'static str, Vec<u8>)>,
) -> FakeKernel {
    let polls = Arc::new(AtomicUsize::new(0));
    FakeKernel::start(move |req| {
        if req.path.starts_with("/api/notify/stream") {
            Reply::Json(404, r#"{"ok":false}"#.into())
        } else if req.path.starts_with("/api/notify/recent") {
            let n = polls.fetch_add(1, Ordering::SeqCst);
            let after: u64 = req
                .path
                .split("after=")
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if n == 0 {
                return Reply::Json(200, r#"{"items":[],"seq":1}"#.into());
            }
            let all = later(now_ms());
            let latest = all
                .iter()
                .filter_map(|v| v["seq"].as_u64())
                .max()
                .unwrap_or(1);
            let items: Vec<Value> = all
                .into_iter()
                .filter(|v| v["seq"].as_u64().unwrap() > after)
                .collect();
            Reply::Json(200, json!({ "items": items, "seq": latest }).to_string())
        } else if let Some((_, w)) = audio.iter().find(|(p, _)| *p == req.path) {
            Reply::Bytes(200, "audio/wav", w.clone())
        } else {
            Reply::Json(404, "{}".into())
        }
    })
}

fn with_ts(mut v: Value, ts: i64) -> Value {
    v["ts"] = json!(ts);
    v
}

#[test]
fn polled_events_older_than_30s_are_only_counted_not_played() {
    let chime = pcm16_wav(1, &[900, -900]);
    let kernel = polling_kernel(
        |now| {
            vec![
                with_ts(
                    notify_json(
                        2,
                        "done",
                        "native",
                        "31 秒前的完成",
                        "/api/notify/chime/done",
                        100,
                    ),
                    now - 31_000,
                ),
                with_ts(
                    notify_json(
                        3,
                        "done",
                        "web",
                        "网页端的旧事件",
                        "/api/notify/chime/done",
                        100,
                    ),
                    now - 31_000,
                ),
                with_ts(
                    notify_json(
                        4,
                        "attention",
                        "native",
                        "刚才的提醒",
                        "/api/notify/chime/attention",
                        100,
                    ),
                    now - 5_000,
                ),
            ]
        },
        vec![
            ("/api/notify/chime/attention", chime.clone()),
            ("/api/notify/chime/done", chime),
        ],
    );
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let clips = collect_clips(&rx, 1, Duration::from_secs(5));
    assert_eq!(clips.len(), 1, "30 秒内的那条应播放");
    assert!(
        rx.recv_timeout(Duration::from_millis(500)).is_err(),
        "超过 30 秒的不播放"
    );
    let titles: Vec<String> = svc
        .take_visible_toasts(Instant::now())
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(
        titles,
        vec!["刚才的提醒".to_string()],
        "超过 30 秒的也不弹提示"
    );
    let snap = svc.status_snapshot();
    assert_eq!(snap.events_stale, 1, "只记本端的过期事件");
    assert_eq!(snap.events_handled, 1);
    assert!(
        !kernel
            .requests()
            .iter()
            .any(|r| r.path == "/api/notify/chime/done"),
        "过期的连音频都不下载"
    );
    svc.shutdown();
}

#[test]
fn queued_event_sound_is_dropped_once_its_30s_window_passes() {
    let long = pcm16_wav_ms(1500, 1000);
    let short = pcm16_wav(1, &[3000, -3000]);
    // 一次补回两条：一条刚发出的长语音，一条 29 秒前的短提示音 —— 后者排在长语音后面，轮到它时已超出 30 秒
    let kernel = polling_kernel(
        |now| {
            vec![
                with_ts(
                    notify_json(
                        2,
                        "attention",
                        "native",
                        "刚发出的",
                        "/api/notify/chime/attention",
                        100,
                    ),
                    now,
                ),
                with_ts(
                    notify_json(
                        3,
                        "done",
                        "native",
                        "29 秒前的",
                        "/api/notify/chime/done",
                        100,
                    ),
                    now - 29_000,
                ),
            ]
        },
        vec![
            ("/api/notify/chime/attention", long),
            ("/api/notify/chime/done", short),
        ],
    );
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    let first = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("长语音应播放");
    assert_eq!(samples_of(&first).len(), 12_000);
    assert!(
        rx.recv_timeout(Duration::from_millis(2500)).is_err(),
        "排在长语音后面、已超出 30 秒窗口的提示音不应补放"
    );
    let snap = svc.status_snapshot();
    assert_eq!(snap.plays, 1);
    assert_eq!(snap.plays_skipped, 1);
    assert_eq!(
        svc.take_visible_toasts(Instant::now()).len(),
        2,
        "两条收到时都还在窗口内，提示条照常显示"
    );
    svc.shutdown();
}

fn toast_rect_after_frames(
    screen: egui::Vec2,
    layout: impl Fn(&egui::Context),
    svc: &NotifyService,
) -> egui::Rect {
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
        ..Default::default()
    };
    for _ in 0..3 {
        let _ = ctx.run(input.clone(), |ctx| {
            layout(ctx);
            egui::CentralPanel::default().show(ctx, |_| {});
            render_toasts_with(ctx, Some(svc));
        });
    }
    ctx.memory(|m| m.area_rect(egui::Id::new("agentsoul_notify_toasts")))
        .expect("应记录角落提示的区域")
}

#[test]
fn toasts_fit_companion_window_and_thin_rail_layouts() {
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.push_toast_for_test(Some(NotifyKind::Done), "任务完成", "这一轮做完了");
    svc.push_toast_for_test(
        Some(NotifyKind::Attention),
        "需要你来处理",
        "智能体在等你回答",
    );

    // 伴随态：380x540 的置顶小窗，顶部控制条 40、底部速聊条 92（与 main.rs 的伴随态布局一致）
    let rect = toast_rect_after_frames(
        egui::vec2(380.0, 540.0),
        |ctx| {
            egui::TopBottomPanel::top("c_top")
                .exact_height(40.0)
                .show(ctx, |_| {});
            egui::TopBottomPanel::bottom("c_quick_chat")
                .exact_height(92.0)
                .show(ctx, |_| {});
        },
        &svc,
    );
    assert!(rect.top() >= 40.0 - 0.5, "不压顶部控制条：{rect:?}");
    assert!(
        rect.bottom() <= 540.0 - 92.0 + 0.5,
        "不压底部速聊条：{rect:?}"
    );
    assert!(
        rect.left() >= -0.5 && rect.right() <= 380.0 + 0.5,
        "不出窗口：{rect:?}"
    );
    assert!(
        rect.width() >= 200.0 && rect.right() > 380.0 - 40.0,
        "仍贴右下角：{rect:?}"
    );

    // 细栏：概览侧栏取消固定后是右侧一条窄 SidePanel，提示摆在它左边
    let rail_w = 52.0;
    let rect = toast_rect_after_frames(
        egui::vec2(1280.0, 800.0),
        |ctx| {
            egui::TopBottomPanel::bottom("t_bottom_status")
                .exact_height(30.0)
                .show(ctx, |_| {});
            egui::SidePanel::right("t_overview_rail")
                .resizable(false)
                .exact_width(rail_w)
                .show(ctx, |_| {});
        },
        &svc,
    );
    assert!(rect.right() <= 1280.0 - rail_w + 0.5, "不压细栏：{rect:?}");
    assert!(
        rect.right() > 1280.0 - rail_w - 40.0,
        "仍贴着细栏：{rect:?}"
    );
    assert!(rect.bottom() <= 800.0 - 30.0 + 0.5);
    svc.shutdown();
}

#[test]
fn toasts_yield_when_pointer_rests_on_an_overlapping_overlay() {
    let toasts = egui::Rect::from_min_max(egui::pos2(900.0, 600.0), egui::pos2(1220.0, 760.0));
    // 细栏悬停浮出的概览卡片，下半截和提示叠在一起
    let card = egui::Rect::from_min_max(egui::pos2(880.0, 40.0), egui::pos2(1220.0, 700.0));
    let short_card = egui::Rect::from_min_max(egui::pos2(880.0, 40.0), egui::pos2(1220.0, 500.0));
    assert!(toasts_should_yield(
        Some(egui::pos2(1000.0, 300.0)),
        Some(toasts),
        Some(card)
    ));
    assert!(
        !toasts_should_yield(
            Some(egui::pos2(1000.0, 300.0)),
            Some(toasts),
            Some(short_card)
        ),
        "不重叠的浮层不用让"
    );
    assert!(
        toasts_should_yield(Some(egui::pos2(1000.0, 700.0)), Some(toasts), None),
        "鼠标就在提示上"
    );
    assert!(!toasts_should_yield(None, Some(toasts), Some(card)));
    assert!(!toasts_should_yield(
        Some(egui::pos2(1.0, 1.0)),
        None,
        Some(card)
    ));

    // 无头：提示不参与命中测试，鼠标所在的层是那张浮出卡片
    let kernel = FakeKernel::start(|_| Reply::Json(404, "{}".to_string()));
    let (tx, _rx) = mpsc::channel();
    let svc = NotifyService::start(
        &kernel.base(),
        None,
        None,
        PlaybackBackend::Capture(tx),
        fast_opts(),
    )
    .unwrap();
    svc.push_toast_for_test(Some(NotifyKind::Done), "任务完成", "这一轮做完了");
    let ctx = egui::Context::default();
    crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
    let peek = egui::Id::new("t_overview_peek");
    let frame = |events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            egui::Area::new(peek)
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(880.0, 40.0))
                .show(ctx, |ui| {
                    ui.allocate_space(egui::vec2(340.0, 740.0));
                });
            render_toasts_with(ctx, Some(&svc));
        })
    };
    let _ = frame(vec![]);
    assert!(!toasts_yield_now(&ctx), "鼠标不在任何浮层上：不让");
    let out = frame(vec![egui::Event::PointerMoved(egui::pos2(1000.0, 300.0))]);
    assert!(!out.shapes.is_empty());
    assert_eq!(
        ctx.layer_id_at(egui::pos2(1000.0, 300.0)).map(|l| l.id),
        Some(peek)
    );
    let toast_rect = ctx.memory(|m| m.area_rect(toast_area_id())).unwrap();
    assert!(ctx
        .memory(|m| m.area_rect(peek))
        .unwrap()
        .intersects(toast_rect));
    assert!(
        toasts_yield_now(&ctx),
        "鼠标停在与提示重叠的浮出卡片上：提示淡出让路"
    );
    // 鼠标移到中央区（背景层）：恢复
    let _ = frame(vec![egui::Event::PointerMoved(egui::pos2(300.0, 300.0))]);
    assert!(!toasts_yield_now(&ctx));
    svc.shutdown();
}

// ═════════════════════════════════════════════════════════════════════════════
// 真内核联调（默认跳过；夹具与令牌都不进仓库）
//
// 在隔离环境里起好集成分支的内核后：
//   1. 用录制脚本把 /api/notify/* 的真实响应存到一个临时目录，然后
//      $env:AS_NOTIFY_FIXTURES='<目录>'; cargo test ... real_kernel_fixtures -- --ignored
//   2. $env:AS_NOTIFY_LIVE_BASE='http://127.0.0.1:<端口>'; $env:AS_NOTIFY_LIVE_TOKEN_FILE='<dataDir>\token.txt'
//      cargo test ... real_kernel_live -- --ignored --test-threads=1
// ═════════════════════════════════════════════════════════════════════════════

fn fixture_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(
        std::env::var("AS_NOTIFY_FIXTURES")
            .expect("请设置 AS_NOTIFY_FIXTURES 指向录制好的夹具目录"),
    )
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let p = fixture_dir().join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("读取夹具 {} 失败: {e}", p.display()))
}

fn fixture_json(name: &str) -> Value {
    serde_json::from_slice(&fixture_bytes(name))
        .unwrap_or_else(|e| panic!("夹具 {name} 不是 JSON: {e}"))
}

#[test]
#[ignore = "需要先从真内核录制夹具：设置 AS_NOTIFY_FIXTURES"]
fn real_kernel_fixtures_parse() {
    let base = "http://127.0.0.1:7310";
    // 配置：默认值与约定一致；只读的密钥字段读得到
    let v = fixture_json("config-default.json");
    assert!(NotifyConfig::looks_like_config(&v));
    let cfg = NotifyConfig::from_value(&v);
    let mut want = NotifyConfig::default();
    assert_eq!(cfg.tts.api.key_source, "none");
    assert_eq!(cfg.tts.breezeblue.key_source, "none");
    // 新旧内核都要过：新增字段给没给由内核决定，数值都应是约定默认值
    want.kernel_fields = cfg.kernel_fields;
    assert_eq!(cfg, want, "真内核的默认配置应与约定默认值一致");
    let saved = NotifyConfig::from_value(&fixture_json("config-saved.json"));
    assert_eq!(saved.events.attention.sound.mode, "tts");
    assert_eq!(saved.events.attention.sound.text, "需要你来看一下");
    assert_eq!(saved.events.done.sound.mode, "phrase");
    assert!(saved
        .events
        .done
        .sound
        .phrase_id
        .as_deref()
        .is_some_and(valid_audio_id));
    assert_eq!(
        NotifyConfig::from_value(&fixture_json("config-volume55.json")).volume,
        55
    );
    let bad = fixture_bytes("config-400.json");
    let msg = describe_http_failure(http::StatusCode::BAD_REQUEST, &bad, "保存提示音设置");
    assert!(
        msg.starts_with("保存提示音设置失败：音量要是 0 到 100 之间的整数"),
        "{msg}"
    );

    // 语音列表
    let voices = NotifyVoices::from_value(&fixture_json("voices.json"));
    assert!(voices.available);
    assert!(!voices.local.is_empty() && voices.local.iter().all(|x| !x.name.is_empty()));

    // 合成结果
    let tts = NotifyTtsResult::from_value(&fixture_json("tts.json")).unwrap();
    assert_eq!(tts.url, format!("/api/notify/audio/{}", tts.id));
    assert!(tts.bytes > 0 && tts.duration_ms > 0);
    assert!(resolve_audio_path(&tts.url, base).is_ok());

    // 常用语音：新增、改、列表（ISO 时间、url）
    let added = NotifyPhrase::from_response(&fixture_json("phrase-add.json")).unwrap();
    assert!(added.pinned);
    assert!(added.created_at_ms.is_some() && added.last_used_at_ms.is_some());
    assert_eq!(
        added.url.as_deref(),
        Some(format!("/api/notify/audio/{}", added.id).as_str())
    );
    let updated = NotifyPhrase::from_response(&fixture_json("phrase-update.json")).unwrap();
    assert_eq!(updated.id, added.id);
    assert!(!updated.pinned);
    let list = parse_phrase_list(&fixture_json("phrases.json"));
    assert!(list.len() >= 2);
    for p in &list {
        assert!(
            p.created_at_ms.is_some_and(|t| t > 1_700_000_000_000),
            "{p:?}"
        );
        let url = p.audio_url().unwrap();
        assert_eq!(resolve_audio_path(&url, base).unwrap(), url);
    }
    assert_eq!(fixture_json("phrase-delete.json")["ok"], json!(true));

    // 音频：真内核出的 WAV 都能规整、缩放，时长与 durationMs 吻合
    let wav = fixture_bytes("audio-phrase.wav");
    let layout = parse_wav(&wav).unwrap();
    assert!(layout.format.supports_gain());
    let prepared = prepare_wav_for_playback(&wav, 0.5).unwrap();
    assert!(prepared.scaled);
    let diff = (prepared.duration.as_millis() as i64 - added.duration_ms as i64).abs();
    assert!(
        diff <= 30,
        "估算时长 {:?} 与内核 durationMs {} 不符",
        prepared.duration,
        added.duration_ms
    );
    for name in ["chime-attention.wav", "chime-done.wav"] {
        let w = fixture_bytes(name);
        let p = prepare_wav_for_playback(&w, 0.7).unwrap();
        assert!(p.scaled && p.clipped_samples == 0, "{name}");
        assert!(
            p.duration > Duration::from_millis(300) && p.duration < Duration::from_secs(3),
            "{name}"
        );
    }

    // 事件流：原始字节任意切分都解析出 4 条（chime / tts / phrase / 常用语音被删后的回退）
    let raw = fixture_bytes("stream.txt");
    for step in [1usize, 3, 7, 64, raw.len()] {
        let mut parser = SseParser::new();
        let mut items = Vec::new();
        for chunk in raw.chunks(step) {
            items.extend(parser.push(chunk));
        }
        assert!(items
            .iter()
            .any(|i| *i == SseItem::Comment("connected".into())));
        let events: Vec<NotifyEvent> = events_only(&items)
            .into_iter()
            .filter(|(t, _, _)| is_notify_event_type(t))
            .filter_map(|(_, d, _)| NotifyEvent::from_json_str(&d))
            .collect();
        assert_eq!(
            events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4],
            "切分 {step}"
        );
        let modes: Vec<Option<String>> = events
            .iter()
            .map(|e| e.audio.as_ref().and_then(|a| a.mode.clone()))
            .collect();
        assert_eq!(
            modes,
            vec![
                Some("chime".into()),
                Some("tts".into()),
                Some("phrase".into()),
                Some("chime".into())
            ]
        );
        for e in &events {
            assert!(e.is_for_native() && e.test && e.source == "test");
            assert_eq!(e.audio.as_ref().unwrap().volume, Some(70));
            assert!(resolve_audio_path(&e.audio.as_ref().unwrap().url, base).is_ok());
        }
        assert!(events[..3].iter().all(|e| e.fallback.is_none()));
        assert_eq!(events[3].fallback.as_deref(), Some("chime"));
        assert!(events[3]
            .fallback_reason
            .as_deref()
            .unwrap_or("")
            .contains("常用语音"));
    }

    // 轮询：after 与 seq
    let (items, latest) = parse_recent(&fixture_json("recent.json"));
    assert_eq!(items.len(), 4);
    assert_eq!(latest, Some(4));
    let (items, latest) = parse_recent(&fixture_json("recent-after2.json"));
    assert_eq!(items.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 4]);
    assert_eq!(latest, Some(4));
    let mut tracker = SeqTracker::default();
    assert!(
        tracker
            .accept_poll(items, latest, now_ms(), 120_000)
            .is_empty(),
        "第一次只建基线"
    );
    assert_eq!(tracker.last_seq(), Some(4));
    // 带 client=native 轮询之后，内核把原生端算作在线
    let st = fixture_json("status-polling.json");
    assert_eq!(st["nativePolling"], json!(true));
    assert_eq!(st["clients"]["native"], json!(0));
    assert_eq!(st["sinkNow"], json!("native"));
}

/// 不经服务直接发一个只读 GET（看内核状态用）。
fn live_get(base: &str, path: &str) -> Value {
    let addr = base.trim_start_matches("http://");
    let mut s = TcpStream::connect(addr).expect("连接内核");
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let body = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    serde_json::from_str(body).unwrap_or(Value::Null)
}

#[test]
#[ignore = "需要隔离环境里起好的真内核：设置 AS_NOTIFY_LIVE_BASE 与 AS_NOTIFY_LIVE_TOKEN_FILE"]
fn real_kernel_live_service_roundtrip() {
    let base = std::env::var("AS_NOTIFY_LIVE_BASE").expect("AS_NOTIFY_LIVE_BASE");
    let token_file = std::env::var("AS_NOTIFY_LIVE_TOKEN_FILE").expect("AS_NOTIFY_LIVE_TOKEN_FILE");
    let token = std::fs::read_to_string(token_file)
        .expect("读取令牌文件")
        .trim()
        .to_string();
    let wait = Duration::from_secs(20);

    // ── 1. 连上事件流，设置接口全链路 ──
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &base,
        Some(token.clone()),
        None,
        PlaybackBackend::Capture(tx),
        NotifyOptions::default(),
    )
    .unwrap();
    let deadline = Instant::now() + wait;
    while !matches!(svc.status_snapshot().status, StreamStatus::Connected { .. })
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matches!(svc.status_snapshot().status, StreamStatus::Connected { .. }),
        "{:?}",
        svc.status_snapshot()
    );
    let st = live_get(&base, "/api/notify/status");
    assert_eq!(
        st["clients"]["native"],
        json!(1),
        "内核应看到一个原生端连接: {st}"
    );
    let mut inbox = UiInbox::default();

    svc.send(NotifyCommand::FetchConfig);
    let Some(NotifyUiEvent::Config(Ok(cfg))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Config(_)))
    else {
        panic!("读取配置失败");
    };
    let original_volume = cfg.volume;
    // 恢复成普通提示音，免得受前面录制时的设置影响
    svc.send(NotifyCommand::SaveConfig(json!({
        "volume": 40, "playOn": "auto",
        "events": { "attention": { "sound": { "mode": "chime" } }, "done": { "sound": { "mode": "chime" } } }
    })));
    let Some(NotifyUiEvent::ConfigSaved(Ok(saved))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)))
    else {
        panic!("保存配置失败");
    };
    assert_eq!(saved.volume, 40);

    // 界面上的数值范围与内核校验逐个边界对一遍
    let lo = json!({ "cooldownSec": COOLDOWN_SEC_RANGE.start(), "events": { "done": { "minTurnSec": MIN_TURN_SEC_RANGE.start() } },
                     "cache": { "maxEntries": CACHE_MAX_ENTRIES_RANGE.start(), "maxMB": CACHE_MAX_MB_RANGE.start() } });
    let hi = json!({ "cooldownSec": COOLDOWN_SEC_RANGE.end(), "events": { "done": { "minTurnSec": MIN_TURN_SEC_RANGE.end() } },
                     "cache": { "maxEntries": CACHE_MAX_ENTRIES_RANGE.end(), "maxMB": CACHE_MAX_MB_RANGE.end() } });
    for ok in [lo, hi] {
        svc.send(NotifyCommand::SaveConfig(ok.clone()));
        let Some(NotifyUiEvent::ConfigSaved(r)) =
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)))
        else {
            panic!("没有保存结果");
        };
        assert!(r.is_ok(), "边界值 {ok} 应被内核接受: {r:?}");
    }
    for bad in [
        json!({ "cooldownSec": COOLDOWN_SEC_RANGE.end() + 1 }),
        json!({ "events": { "done": { "minTurnSec": MIN_TURN_SEC_RANGE.end() + 1 } } }),
        json!({ "cache": { "maxEntries": CACHE_MAX_ENTRIES_RANGE.start() - 1 } }),
        json!({ "cache": { "maxMB": CACHE_MAX_MB_RANGE.end() + 1 } }),
    ] {
        svc.send(NotifyCommand::SaveConfig(bad.clone()));
        let Some(NotifyUiEvent::ConfigSaved(r)) =
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)))
        else {
            panic!("没有保存结果");
        };
        assert!(r.is_err(), "越界值 {bad} 应被内核拒绝");
    }
    svc.send(NotifyCommand::SaveConfig(json!({ "cooldownSec": 3, "events": { "done": { "minTurnSec": 5 } }, "cache": { "maxEntries": 200, "maxMB": 50 } })));
    assert!(matches!(
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_))),
        Some(NotifyUiEvent::ConfigSaved(Ok(_)))
    ));

    // R2 新增的两项：新内核接受并回显；旧内核把整次保存拒掉（中文原因），这一端不崩，设置页也不会发这两项
    let new_fields =
        cfg.kernel_fields.attention_min_turn && cfg.kernel_fields.done_include_federation;
    svc.send(NotifyCommand::SaveConfig(json!({
        "events": { "attention": { "minTurnSec": MIN_TURN_SEC_RANGE.end() }, "done": { "includeFederation": true } }
    })));
    let Some(NotifyUiEvent::ConfigSaved(r)) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)))
    else {
        panic!("没有保存结果");
    };
    if new_fields {
        let c = r.expect("新内核应接受两个新增字段");
        assert_eq!(
            c.events.attention.min_turn_sec,
            Some(*MIN_TURN_SEC_RANGE.end())
        );
        assert_eq!(c.events.done.include_federation, Some(true));
        svc.send(NotifyCommand::SaveConfig(
            json!({ "events": { "attention": { "minTurnSec": MIN_TURN_SEC_RANGE.end() + 1 } } }),
        ));
        assert!(matches!(
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_))),
            Some(NotifyUiEvent::ConfigSaved(Err(_)))
        ));
        svc.send(NotifyCommand::SaveConfig(json!({ "events": { "attention": { "minTurnSec": 3 }, "done": { "includeFederation": false } } })));
        assert!(matches!(
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_))),
            Some(NotifyUiEvent::ConfigSaved(Ok(_)))
        ));
    } else {
        let e = r.expect_err("旧内核不认识新增字段");
        assert!(e.contains("没有这个配置项"), "{e}");
        let mut st = NotifySettingsState::default();
        st.apply(NotifyUiEvent::Config(Ok(cfg.clone())), 0.0);
        st.draft.events.attention.min_turn_sec = Some(9);
        st.draft.events.done.include_federation = Some(true);
        assert_eq!(
            st.build_save_patch().unwrap(),
            None,
            "旧内核时设置页不发这两项"
        );
    }

    svc.send(NotifyCommand::FetchVoices);
    let Some(NotifyUiEvent::Voices(Ok(voices))) =
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Voices(_)))
    else {
        panic!("读取语音列表失败");
    };
    assert!(voices.available || voices.error.is_some());

    // 测试事件：经事件流到达、按音量 40 播放、右下角出提示
    while rx.try_recv().is_ok() {}
    svc.send(NotifyCommand::SendTest {
        kind: NotifyKind::Done,
    });
    assert!(matches!(
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::TestSent { .. })),
        Some(NotifyUiEvent::TestSent { result: Ok(()), .. })
    ));
    let clip = rx.recv_timeout(wait).expect("测试事件应经事件流播放");
    assert!(parse_wav(&clip).unwrap().format.supports_gain());
    let toasts = svc.take_visible_toasts(Instant::now());
    assert!(
        toasts
            .iter()
            .any(|t| t.title == "测试提示音" && t.kind == Some(NotifyKind::Done)),
        "{toasts:?}"
    );

    // 语音播报试听（本机合成）
    if voices.available {
        // 草稿口径：语音为空（系统默认）照发空串，语速照发
        svc.send(NotifyCommand::PreviewTts {
            text: "联调试听".into(),
            engine: Some("local".into()),
            voice: Some(String::new()),
            rate: Some(2),
            volume: 60,
        });
        let Some(NotifyUiEvent::Played { result, .. }) =
            inbox.wait(&svc, Duration::from_secs(60), |e| {
                matches!(e, NotifyUiEvent::Played { .. })
            })
        else {
            panic!("没有试听结果");
        };
        let r = result.expect("试听应成功");
        assert!(r.scaled && r.duration_ms > 200);
        rx.recv_timeout(wait).expect("试听应播放");

        // 常用语音：新增 → 列表 → 播放（用内核给的 url）→ 改名 → 删除
        svc.send(NotifyCommand::AddPhrase {
            text: "联调常用语音".into(),
            name: Some("联调".into()),
            engine: Some("local".into()),
            voice: Some(String::new()),
            rate: Some(0),
        });
        let Some(NotifyUiEvent::PhraseAdded(Ok(Some(p)))) =
            inbox.wait(&svc, Duration::from_secs(60), |e| {
                matches!(e, NotifyUiEvent::PhraseAdded(_))
            })
        else {
            panic!("新增常用语音失败");
        };
        assert!(p.pinned && p.url.is_some() && p.created_at_ms.is_some());
        let Some(NotifyUiEvent::Phrases(Ok(list))) =
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Phrases(_)))
        else {
            panic!("新增后应刷新列表");
        };
        assert!(list.iter().any(|x| x.id == p.id));
        svc.send(NotifyCommand::PlayPhrase {
            id: p.id.clone(),
            url: p.audio_url(),
            label: "联调".into(),
            volume: 80,
        });
        assert!(matches!(
            inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::Played { .. })),
            Some(NotifyUiEvent::Played { result: Ok(_), .. })
        ));
        svc.send(NotifyCommand::UpdatePhrase {
            id: p.id.clone(),
            name: Some("联调改名".into()),
            pinned: None,
        });
        assert!(matches!(
            inbox.wait(&svc, wait, |e| matches!(
                e,
                NotifyUiEvent::PhraseUpdated { .. }
            )),
            Some(NotifyUiEvent::PhraseUpdated { result: Ok(()), .. })
        ));
        svc.send(NotifyCommand::DeletePhrase { id: p.id.clone() });
        assert!(matches!(
            inbox.wait(&svc, wait, |e| matches!(
                e,
                NotifyUiEvent::PhraseDeleted { .. }
            )),
            Some(NotifyUiEvent::PhraseDeleted { result: Ok(()), .. })
        ));
    }
    assert!(svc.shutdown_within(Duration::from_secs(3)));
    drop(svc);

    // ── 2. 事件流连不上（32 个连接占满 → 503）：退回轮询，带 client=native 仍算在线，事件照样路由到本端 ──
    let deadline = Instant::now() + wait;
    while live_get(&base, "/api/notify/status")["clients"]["native"] != json!(0)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    let addr = base.trim_start_matches("http://").to_string();
    let mut hogs = Vec::new();
    for _ in 0..64 {
        let mut s = TcpStream::connect(&addr).unwrap();
        write!(
            s,
            "GET /api/notify/stream?client=web HTTP/1.1\r\nHost: {addr}\r\n\r\n"
        )
        .unwrap();
        hogs.push(s);
        let st = live_get(&base, "/api/notify/status");
        let n = st["clients"]["web"].as_u64().unwrap_or(0)
            + st["clients"]["native"].as_u64().unwrap_or(0);
        if n >= 32 {
            break;
        }
    }
    let (tx, rx) = mpsc::channel();
    let svc = NotifyService::start(
        &base,
        Some(token),
        None,
        PlaybackBackend::Capture(tx),
        NotifyOptions::default(),
    )
    .unwrap();
    let deadline = Instant::now() + wait;
    while !matches!(
        svc.status_snapshot().status,
        StreamStatus::Waiting { polling: true, .. }
    ) && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matches!(
            svc.status_snapshot().status,
            StreamStatus::Waiting { polling: true, .. }
        ),
        "事件流满员时应退回轮询: {:?}",
        svc.status_snapshot()
    );
    let st = live_get(&base, "/api/notify/status");
    assert_eq!(st["clients"]["native"], json!(0), "{st}");
    assert_eq!(
        st["nativePolling"],
        json!(true),
        "带 client=native 轮询应被算作在线: {st}"
    );
    assert_eq!(st["sinkNow"], json!("native"), "{st}");
    let mut inbox = UiInbox::default();
    svc.send(NotifyCommand::SendTest {
        kind: NotifyKind::Attention,
    });
    assert!(matches!(
        inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::TestSent { .. })),
        Some(NotifyUiEvent::TestSent { result: Ok(()), .. })
    ));
    rx.recv_timeout(wait)
        .expect("轮询兜底期间的事件也应路由到原生端并播放");
    // 腾出连接后自动连回事件流
    drop(hogs);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !matches!(svc.status_snapshot().status, StreamStatus::Connected { .. })
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        matches!(svc.status_snapshot().status, StreamStatus::Connected { .. }),
        "{:?}",
        svc.status_snapshot()
    );
    svc.send(NotifyCommand::SaveConfig(
        json!({ "volume": original_volume }),
    ));
    let _ = inbox.wait(&svc, wait, |e| matches!(e, NotifyUiEvent::ConfigSaved(_)));
    assert!(svc.shutdown_within(Duration::from_secs(3)));
}
