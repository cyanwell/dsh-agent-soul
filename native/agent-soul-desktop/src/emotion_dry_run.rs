//! 基于 ECHO 历史真实消息的纯 Rust 情绪导演引擎离线干跑评测器（`--emotion-dry-run`）。
//!
//! 职责：
//! 1. **零写盘、纯只读**：通过本机回环 `GET /api/echo/search` 与 `GET /api/echo/open` 召回真实历史对话帧
//!    （或读取 `--input <jsonl>` 本地样本），不修改任何记忆或配置；
//! 2. **端到端压测四层算法**：
//!    - Layer 0 净化器：验证宿主时间注入、代码块、行内代码、工具 JSON 与堆栈隔离；
//!    - Layer 1 双段识别：验证用户倾听预热（<=0.35）与助手口语韵律/句内微标记识别；
//!    - Layer 2 V/A 弹簧：60fps 连续模拟步进，核验最大单帧跳变（平滑不抽搐）；
//!    - Layer 3 受控随机：同情绪连发压测去重动作池重复率、方向均衡与有界抖动；
//!    - 性能基准：单条识别与单帧 60fps 调音台 P99 耗时（微秒级）。

use crate::config::LaunchConfig;
use crate::stage_director::{
    analyze_user_message_with_profile, parse_sensitivity_overrides, EmotionKind,
    EmotionMotionEnvelopeBand, EmotionSignal, EmotionSource, EmotionTuningProfile, StageDirector,
    StreamingEmotionParser, TuningBiasPreset,
};
use bytes::Bytes;
use http::{Method, Request};
use http_body_util::{BodyExt, Empty};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;

const DEFAULT_ECHO_QUERIES: &[&str] = &[
    "哈哈",
    "辛苦",
    "晚安",
    "卧槽",
    "怎么",
    "烦死",
    "困了",
    "害羞",
    "思路",
    "报错",
    "代码",
    "谢谢",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunSample {
    pub role: String,
    pub text: String,
    #[serde(default)]
    pub ptr: String,
    #[serde(default)]
    pub query: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunSampleTrace {
    pub role: String,
    pub ptr: String,
    pub raw_preview: String,
    pub clean_preview: String,
    pub trigger_preview: String,
    pub stripped_code_blocks: usize,
    pub stripped_inline_code: usize,
    pub stripped_noise_lines: usize,
    pub is_system_injected: bool,
    pub emotion: String,
    pub emotion_zh: String,
    pub intensity: f32,
    pub confidence: f32,
    pub source: String,
    pub motion_clip: String,
    pub motion_clip_zh: String,
    pub motion_dir: f32,
    pub motion_amp: f32,
    pub motion_dur_sec: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmoothnessMetrics {
    pub simulated_frames: usize,
    pub max_delta_head_roll_deg: f32,
    pub max_delta_head_yaw_deg: f32,
    pub max_delta_valence: f32,
    pub max_delta_arousal: f32,
    pub tick_avg_us: f64,
    pub tick_p99_us: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomnessHealthMetrics {
    pub trials: usize,
    pub consecutive_repeat_count: usize,
    pub consecutive_repeat_rate: f32,
    pub distinct_clips_used: usize,
    pub left_dir_count: usize,
    pub right_dir_count: usize,
    pub min_amp_scale: f32,
    pub max_amp_scale: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionDryRunReport {
    pub ok: bool,
    pub source_desc: String,
    pub seed: u64,
    pub profile_preset: String,
    pub profile_preset_zh: String,
    pub total_samples: usize,
    pub active_samples: usize,
    pub user_samples: usize,
    pub assistant_samples: usize,
    pub system_injected_blocked: usize,
    pub pure_noise_silenced: usize,
    pub total_code_blocks_stripped: usize,
    pub total_inline_code_stripped: usize,
    pub total_noise_lines_stripped: usize,
    pub emotion_hits: usize,
    pub active_hit_rate: f32,
    pub listener_preheat_hits: usize,
    pub inline_tag_hits: usize,
    pub prosody_fallback_hits: usize,
    pub emotion_distribution: BTreeMap<String, usize>,
    pub motion_bands: BTreeMap<String, EmotionMotionEnvelopeBand>,
    pub analyze_avg_us: f64,
    pub smoothness: SmoothnessMetrics,
    pub randomness: RandomnessHealthMetrics,
    pub hit_examples: Vec<DryRunSampleTrace>,
    pub blocked_noise_examples: Vec<DryRunSampleTrace>,
    pub notes: Vec<String>,
}

fn clip_preview(s: &str, max_chars: usize) -> String {
    let flat = s
        .replace('\r', " ")
        .replace('\n', " / ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let mut out: String = flat.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn percent_encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        let ok = b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~');
        if ok {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

async fn loopback_get_json(
    base_url: &str,
    token: Option<&str>,
    path_and_query: &str,
    timeout: Duration,
) -> Result<Value, String> {
    let full = format!("{}{}", base_url.trim_end_matches('/'), path_and_query);
    let parsed = url::Url::parse(&full).map_err(|e| format!("URL 无效: {e}"))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let addr = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };

    let work = async {
        let stream = TcpStream::connect(&addr)
            .await
            .map_err(|e| format!("连接 {addr} 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("HTTP 握手失败: {e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut req_b = Request::builder()
            .method(Method::GET)
            .uri(path_and_query)
            .header("Host", format!("{host}:{port}"))
            .header("Accept", "application/json");
        if let Some(tok) = token {
            if !tok.trim().is_empty() {
                req_b = req_b.header("X-Soul-Token", tok.trim());
            }
        }
        let req = req_b
            .body(Empty::<Bytes>::new())
            .map_err(|e| format!("构造请求失败: {e}"))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("请求失败: {e}"))?;
        let status = resp.status();
        let body = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取响应失败: {e}"))?
            .to_bytes();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        serde_json::from_slice::<Value>(&body).map_err(|e| format!("JSON 解析失败: {e}"))
    };

    tokio::time::timeout(timeout, work)
        .await
        .map_err(|_| "请求超时".to_string())?
}

fn load_samples_from_jsonl(path: &Path, limit: usize) -> Result<Vec<DryRunSample>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("读取 JSONL 失败: {e}"))?;
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(t)
            .map_err(|e| format!("第 {} 行 JSON 解析失败: {e}", idx + 1))?;
        let role = v
            .get("role")
            .and_then(|x| x.as_str())
            .unwrap_or("user")
            .to_string();
        let text = v
            .get("text")
            .or_else(|| v.get("snippet"))
            .or_else(|| v.get("content"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if text.trim().is_empty() {
            continue;
        }
        let ptr = v
            .get("ptr")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        out.push(DryRunSample {
            role,
            text,
            ptr,
            query: "jsonl".to_string(),
        });
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

fn fetch_samples_from_echo(
    cfg: &LaunchConfig,
    queries: &[String],
    limit: usize,
) -> Result<(Vec<DryRunSample>, Vec<String>), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建 Tokio 运行时失败: {e}"))?;

    let q_list: Vec<String> = if queries.is_empty() {
        DEFAULT_ECHO_QUERIES.iter().map(|s| s.to_string()).collect()
    } else {
        queries.to_vec()
    };

    rt.block_on(async {
        let mut samples = Vec::new();
        let mut seen_ptrs = HashSet::new();
        let mut notes = Vec::new();
        let quota_per_query = (limit / q_list.len().max(1)).max(4);
        let search_limit = quota_per_query.clamp(4, 10);

        for q in &q_list {
            if samples.len() >= limit {
                break;
            }
            let mut added_for_q = 0usize;
            let path = format!(
                "/api/echo/search?q={}&limit={}&surface=words",
                percent_encode_query(q),
                search_limit
            );
            let val = match loopback_get_json(
                &cfg.base_url,
                cfg.token.as_deref(),
                &path,
                Duration::from_secs(6),
            )
            .await
            {
                Ok(v) => v,
                Err(e) => {
                    notes.push(format!("查询「{q}」跳过：{e}"));
                    continue;
                }
            };
            let results = val
                .get("results")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();

            let mut opened_for_q = 0usize;
            for item in results {
                if samples.len() >= limit || added_for_q >= quota_per_query {
                    break;
                }
                let ptr = item
                    .get("ptr")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                let role = item
                    .get("role")
                    .and_then(|x| x.as_str())
                    .unwrap_or("user")
                    .to_string();
                let snippet = item
                    .get("snippet")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if !ptr.is_empty() && seen_ptrs.insert(ptr.clone()) && !snippet.trim().is_empty() {
                    // 对每个查询词的首条命中调用 /api/echo/open 回取完整原文与邻帧，确保覆盖全部查询词配额
                    if opened_for_q < 1 {
                        opened_for_q += 1;
                        let open_path = format!(
                            "/api/echo/open?ptr={}&window=1",
                            percent_encode_query(&ptr)
                        );
                        if let Ok(ov) = loopback_get_json(
                            &cfg.base_url,
                            cfg.token.as_deref(),
                            &open_path,
                            Duration::from_secs(5),
                        )
                        .await
                        {
                            let full_text = ov
                                .get("word")
                                .and_then(|w| w.get("text"))
                                .and_then(|t| t.as_str())
                                .unwrap_or(&snippet)
                                .to_string();
                            samples.push(DryRunSample {
                                role: role.clone(),
                                text: full_text,
                                ptr: ptr.clone(),
                                query: q.clone(),
                            });
                            added_for_q += 1;
                            for side in ["before", "after"] {
                                if let Some(arr) = ov
                                    .get("context")
                                    .and_then(|c| c.get(side))
                                    .and_then(|a| a.as_array())
                                {
                                    for nb in arr {
                                        if samples.len() >= limit || added_for_q >= quota_per_query {
                                            break;
                                        }
                                        let nb_ptr = nb
                                            .get("ptr")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("")
                                            .to_string();
                                        let nb_role = nb
                                            .get("role")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("user")
                                            .to_string();
                                        let nb_text = nb
                                            .get("snippet")
                                            .or_else(|| nb.get("text"))
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("")
                                            .to_string();
                                        if !nb_ptr.is_empty()
                                            && seen_ptrs.insert(nb_ptr.clone())
                                            && !nb_text.trim().is_empty()
                                        {
                                            samples.push(DryRunSample {
                                                role: nb_role,
                                                text: nb_text,
                                                ptr: nb_ptr,
                                                query: format!("{q}({side})"),
                                            });
                                            added_for_q += 1;
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                    }

                    samples.push(DryRunSample {
                        role,
                        text: snippet,
                        ptr,
                        query: q.clone(),
                    });
                    added_for_q += 1;
                }
            }
        }

        Ok((samples, notes))
    })
}

/// 核心纯内存干跑评测函数（默认均衡档案，兼容单元测试直接调用）
#[allow(dead_code)]
pub fn evaluate_samples(
    samples: &[DryRunSample],
    source_desc: String,
    seed: u64,
    notes: Vec<String>,
) -> EmotionDryRunReport {
    evaluate_samples_with_profile(
        samples,
        source_desc,
        seed,
        &EmotionTuningProfile::default(),
        notes,
    )
}

/// 核心纯内存干跑评测函数（支持注入任意用户调参档案与灵敏度分配）
pub fn evaluate_samples_with_profile(
    samples: &[DryRunSample],
    source_desc: String,
    seed: u64,
    profile_raw: &EmotionTuningProfile,
    notes: Vec<String>,
) -> EmotionDryRunReport {
    let profile = profile_raw.clone().normalized();
    let mut director = StageDirector::with_profile(seed, profile.clone());
    let mut parser = StreamingEmotionParser::with_profile(profile.clone());

    let mut user_samples = 0usize;
    let mut assistant_samples = 0usize;
    let mut system_injected_blocked = 0usize;
    let mut pure_noise_silenced = 0usize;
    let mut total_code_blocks_stripped = 0usize;
    let mut total_inline_code_stripped = 0usize;
    let mut total_noise_lines_stripped = 0usize;
    let mut emotion_hits = 0usize;
    let mut listener_preheat_hits = 0usize;
    let mut inline_tag_hits = 0usize;
    let mut prosody_fallback_hits = 0usize;
    let mut dist: BTreeMap<String, usize> = BTreeMap::new();
    let mut hit_by_emo: BTreeMap<String, usize> = BTreeMap::new();
    let mut hit_examples = Vec::new();
    let mut blocked_noise_examples = Vec::new();

    let mut total_analyze_ns: u128 = 0;
    let mut simulated_frames = 0usize;
    let mut max_d_roll = 0.0_f32;
    let mut max_d_yaw = 0.0_f32;
    let mut max_d_val = 0.0_f32;
    let mut max_d_aro = 0.0_f32;
    let mut tick_durations_ns: Vec<u128> = Vec::with_capacity(samples.len() * 30 + 60);
    let mut prev_frame = director.tick(1.0 / 60.0, 0.0);

    for s in samples {
        let is_user = !s.role.eq_ignore_ascii_case("assistant");
        if is_user {
            user_samples += 1;
        } else {
            assistant_samples += 1;
        }

        let t0 = Instant::now();
        let (san, opt_sig, trigger_text) = if is_user {
            let (san, sig) = analyze_user_message_with_profile(&s.text, &profile);
            let trig = san.clean.clone();
            (san, sig, trig)
        } else {
            // 助手历史回复按流式说话期走：支持句内 `[e:...]` 与无标记句尾韵律补帧
            let san = crate::stage_director::sanitize_for_emotion(&s.text);
            parser.reset_turn();
            let mut sig_pairs: Vec<(EmotionSignal, String)> = Vec::new();
            // 按 24 字节切片模拟真实流式 chunk 抵达
            let mut start = 0usize;
            let bytes = s.text.as_bytes();
            while start < bytes.len() {
                let mut end = (start + 24).min(bytes.len());
                while end < bytes.len() && !s.text.is_char_boundary(end) {
                    end += 1;
                }
                let out = parser.push_chunk(&s.text[start..end]);
                for (sig, trig) in out.signals.into_iter().zip(out.signal_triggers.into_iter()) {
                    sig_pairs.push((sig, trig));
                }
                start = end;
            }
            let fin = parser.finish_turn();
            for (sig, trig) in fin.signals.into_iter().zip(fin.signal_triggers.into_iter()) {
                sig_pairs.push((sig, trig));
            }
            // 取本轮最强（同强度取高置信度）信号用于汇总展示
            let top = sig_pairs.into_iter().max_by(|a, b| {
                a.0.intensity
                    .partial_cmp(&b.0.intensity)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        a.0.confidence
                            .partial_cmp(&b.0.confidence)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });
            match top {
                Some((sig, trig)) => (san, Some(sig), trig),
                None => (san, None, String::new()),
            }
        };
        total_analyze_ns += t0.elapsed().as_nanos();

        total_code_blocks_stripped += san.stripped_code_blocks;
        total_inline_code_stripped += san.stripped_inline_code;
        total_noise_lines_stripped += san.stripped_noise_lines;
        if san.is_system_injected {
            system_injected_blocked += 1;
        } else if san.is_empty_for_emotion() {
            pure_noise_silenced += 1;
        }

        let (emo, intensity, confidence, source_str, motion_opt) = if let Some(sig) = opt_sig {
            emotion_hits += 1;
            match sig.source {
                EmotionSource::ListenerPreheat => listener_preheat_hits += 1,
                EmotionSource::InlineTag => inline_tag_hits += 1,
                EmotionSource::ProsodyFallback => prosody_fallback_hits += 1,
                EmotionSource::ExplicitEvent => {}
            }
            let inst = director.push_emotion_signal(&sig);
            let src_label = match sig.source {
                EmotionSource::ListenerPreheat => "listener_preheat",
                EmotionSource::InlineTag => "inline_tag",
                EmotionSource::ProsodyFallback => "prosody_fallback",
                EmotionSource::ExplicitEvent => "explicit_event",
            };
            (sig.emotion, sig.intensity, sig.confidence, src_label, Some(inst))
        } else {
            (EmotionKind::Neutral, 0.0, 0.0, "silent", None)
        };

        *dist.entry(emo.code().to_string()).or_insert(0) += 1;

        // 对每条样本模拟 0.5 秒（30 帧 @ 60fps）连续骨骼调音台步进，测平滑度与延迟
        for frame_i in 0..30 {
            let speaking = if !is_user && frame_i < 22 && !san.is_empty_for_emotion() {
                0.45
            } else {
                0.0
            };
            let ft0 = Instant::now();
            let cur = director.tick(1.0 / 60.0, speaking);
            tick_durations_ns.push(ft0.elapsed().as_nanos());

            max_d_roll = max_d_roll.max((cur.head_roll - prev_frame.head_roll).abs());
            max_d_yaw = max_d_yaw.max((cur.head_yaw - prev_frame.head_yaw).abs());
            max_d_val = max_d_val.max((cur.valence - prev_frame.valence).abs());
            max_d_aro = max_d_aro.max((cur.arousal - prev_frame.arousal).abs());
            prev_frame = cur;
            simulated_frames += 1;
        }

        let trace = DryRunSampleTrace {
            role: s.role.clone(),
            ptr: s.ptr.clone(),
            raw_preview: clip_preview(&s.text, 56),
            clean_preview: clip_preview(&san.clean, 48),
            trigger_preview: clip_preview(&trigger_text, 52),
            stripped_code_blocks: san.stripped_code_blocks,
            stripped_inline_code: san.stripped_inline_code,
            stripped_noise_lines: san.stripped_noise_lines,
            is_system_injected: san.is_system_injected,
            emotion: emo.code().to_string(),
            emotion_zh: emo.label_zh().to_string(),
            intensity: (intensity * 100.0).round() / 100.0,
            confidence: (confidence * 100.0).round() / 100.0,
            source: source_str.to_string(),
            motion_clip: motion_opt
                .as_ref()
                .map(|m| format!("{:?}", m.clip))
                .unwrap_or_else(|| "-".to_string()),
            motion_clip_zh: motion_opt
                .as_ref()
                .map(|m| m.clip.label_zh().to_string())
                .unwrap_or_else(|| "保持平稳".to_string()),
            motion_dir: motion_opt.as_ref().map(|m| m.direction).unwrap_or(0.0),
            motion_amp: motion_opt
                .as_ref()
                .map(|m| (m.amp_scale * 100.0).round() / 100.0)
                .unwrap_or(0.0),
            motion_dur_sec: motion_opt
                .as_ref()
                .map(|m| (m.duration_sec * 100.0).round() / 100.0)
                .unwrap_or(0.0),
        };

        if motion_opt.is_some() && hit_examples.len() < 18 {
            let cnt = hit_by_emo.entry(trace.emotion.clone()).or_insert(0);
            if *cnt < 2 {
                *cnt += 1;
                hit_examples.push(trace);
            }
        } else if (san.is_system_injected
            || san.stripped_code_blocks > 0
            || san.stripped_noise_lines > 0
            || san.stripped_inline_code > 0)
            && blocked_noise_examples.len() < 10
        {
            blocked_noise_examples.push(trace);
        }
    }

    // 独立受控随机健康度压测（60 次连续触发 Happy 检验去重动作池与灵敏度联动幅度区间）
    let mut rand_dir = StageDirector::with_profile(seed ^ 0x55AA_1234, profile.clone());
    let trials = 60usize;
    let mut consecutive_repeat_count = 0usize;
    let mut prev_clip = None;
    let mut distinct_clips = HashSet::new();
    let mut left_dir_count = 0usize;
    let mut right_dir_count = 0usize;
    let mut min_amp = f32::MAX;
    let mut max_amp = f32::MIN;
    let probe_sig = EmotionSignal::new(EmotionKind::Happy, 0.78, EmotionSource::InlineTag, 0.95);
    for _ in 0..trials {
        let inst = rand_dir.push_emotion_signal(&probe_sig);
        if prev_clip == Some(inst.clip) {
            consecutive_repeat_count += 1;
        }
        prev_clip = Some(inst.clip);
        distinct_clips.insert(inst.clip);
        if inst.direction < 0.0 {
            left_dir_count += 1;
        } else {
            right_dir_count += 1;
        }
        min_amp = min_amp.min(inst.amp_scale);
        max_amp = max_amp.max(inst.amp_scale);
    }

    tick_durations_ns.sort_unstable();
    let tick_avg_us = if tick_durations_ns.is_empty() {
        0.0
    } else {
        (tick_durations_ns.iter().sum::<u128>() as f64 / tick_durations_ns.len() as f64) / 1000.0
    };
    let tick_p99_us = if tick_durations_ns.is_empty() {
        0.0
    } else {
        let p99_idx = ((tick_durations_ns.len() as f64) * 0.99).floor() as usize;
        tick_durations_ns[p99_idx.min(tick_durations_ns.len() - 1)] as f64 / 1000.0
    };
    let analyze_avg_us = if samples.is_empty() {
        0.0
    } else {
        (total_analyze_ns as f64 / samples.len() as f64) / 1000.0
    };

    let active_samples = samples
        .len()
        .saturating_sub(system_injected_blocked + pure_noise_silenced);
    let active_hit_rate = if active_samples == 0 {
        0.0
    } else {
        ((emotion_hits as f32 / active_samples as f32) * 1000.0).round() / 1000.0
    };
    let mut motion_bands = BTreeMap::new();
    for &emo in &EmotionKind::ALL[1..] {
        motion_bands.insert(emo.code().to_string(), profile.motion_band_for(emo));
    }

    EmotionDryRunReport {
        ok: !samples.is_empty(),
        source_desc,
        seed,
        profile_preset: profile.preset.code().to_string(),
        profile_preset_zh: profile.preset.label_zh().to_string(),
        total_samples: samples.len(),
        active_samples,
        user_samples,
        assistant_samples,
        system_injected_blocked,
        pure_noise_silenced,
        total_code_blocks_stripped,
        total_inline_code_stripped,
        total_noise_lines_stripped,
        emotion_hits,
        active_hit_rate,
        listener_preheat_hits,
        inline_tag_hits,
        prosody_fallback_hits,
        emotion_distribution: dist,
        motion_bands,
        analyze_avg_us: (analyze_avg_us * 100.0).round() / 100.0,
        smoothness: SmoothnessMetrics {
            simulated_frames,
            max_delta_head_roll_deg: (max_d_roll * 1000.0).round() / 1000.0,
            max_delta_head_yaw_deg: (max_d_yaw * 1000.0).round() / 1000.0,
            max_delta_valence: (max_d_val * 10000.0).round() / 10000.0,
            max_delta_arousal: (max_d_aro * 10000.0).round() / 10000.0,
            tick_avg_us: (tick_avg_us * 100.0).round() / 100.0,
            tick_p99_us: (tick_p99_us * 100.0).round() / 100.0,
        },
        randomness: RandomnessHealthMetrics {
            trials,
            consecutive_repeat_count,
            consecutive_repeat_rate: ((consecutive_repeat_count as f32 / trials as f32) * 1000.0)
                .round()
                / 1000.0,
            distinct_clips_used: distinct_clips.len(),
            left_dir_count,
            right_dir_count,
            min_amp_scale: (min_amp * 1000.0).round() / 1000.0,
            max_amp_scale: (max_amp * 1000.0).round() / 1000.0,
        },
        hit_examples,
        blocked_noise_examples,
        notes,
    }
}

pub fn format_human_report(r: &EmotionDryRunReport) -> String {
    let mut out = String::new();
    out.push_str("====================================================================\n");
    out.push_str("  AgentSoul 纯 Rust 情绪导演引擎 · 离线干跑评测报告 (Stage A Dry-Run)\n");
    out.push_str("====================================================================\n");
    out.push_str(&format!(
        "数据源: {} | 倾向档案: {}({}) | 随机种子: {} | 样本: {} (有效 {} / 用户 {} / 助手 {})\n",
        r.source_desc,
        r.profile_preset_zh,
        r.profile_preset,
        r.seed,
        r.total_samples,
        r.active_samples,
        r.user_samples,
        r.assistant_samples
    ));
    out.push_str(&format!(
        "触发统计: 有效命中 {} 条 ({:.1}%) | 倾听预热 {} | 句内标签 {} | 韵律兜底 {}\n",
        r.emotion_hits,
        r.active_hit_rate * 100.0,
        r.listener_preheat_hits,
        r.inline_tag_hits,
        r.prosody_fallback_hits
    ));
    out.push_str(&format!(
        "净化隔离: 拦宿主系统注入 {} 条 | 静默纯工程/空白 {} 条 | 剥离围栏代码块 {} 段 | 行内代码 {} 处 | 噪声行 {} 行\n",
        r.system_injected_blocked,
        r.pure_noise_silenced,
        r.total_code_blocks_stripped,
        r.total_inline_code_stripped,
        r.total_noise_lines_stripped
    ));
    out.push_str(&format!(
        "识别性能: 平均 {:.2} µs/条 | 60fps 调音台模拟 {} 帧，平均 {:.2} µs/帧，P99 {:.2} µs/帧\n",
        r.analyze_avg_us,
        r.smoothness.simulated_frames,
        r.smoothness.tick_avg_us,
        r.smoothness.tick_p99_us
    ));
    out.push_str(&format!(
        "曲线平滑: 最大单帧歪头跳变 {:.3}° | 最大单帧转头跳变 {:.3}° | ΔValence {:.4} | ΔArousal {:.4}\n",
        r.smoothness.max_delta_head_roll_deg,
        r.smoothness.max_delta_head_yaw_deg,
        r.smoothness.max_delta_valence,
        r.smoothness.max_delta_arousal
    ));
    out.push_str(&format!(
        "受控随机 (Happy × {} 连发): 连续重复 {} 次 ({:.1}%，纯随机基线 25%) | 覆盖变体 {}/4 | 左/右方向 {}/{} | 幅度区间 [{:.2}, {:.2}]\n",
        r.randomness.trials,
        r.randomness.consecutive_repeat_count,
        r.randomness.consecutive_repeat_rate * 100.0,
        r.randomness.distinct_clips_used,
        r.randomness.left_dir_count,
        r.randomness.right_dir_count,
        r.randomness.min_amp_scale,
        r.randomness.max_amp_scale
    ));

    out.push_str("\n--- 情绪分布 ---\n");
    for (k, v) in &r.emotion_distribution {
        let zh = EmotionKind::from_tag_alias(k)
            .map(|e| e.label_zh())
            .unwrap_or(k.as_str());
        let bar_len = (*v).min(30);
        let bar: String = "█".repeat(bar_len);
        out.push_str(&format!("  {:8} ({:4}): {:3}  {}\n", k, zh, v, bar));
    }

    if !r.hit_examples.is_empty() {
        out.push_str("\n--- 真实历史消息情绪命中样例 ---\n");
        for (i, ex) in r.hit_examples.iter().enumerate() {
            let dir_zh = if ex.motion_dir < 0.0 { "左" } else { "右" };
            let shown = if !ex.trigger_preview.is_empty() {
                ex.trigger_preview.as_str()
            } else {
                ex.clean_preview.as_str()
            };
            out.push_str(&format!(
                "  #{:02} [{}] {}({:.2}, conf={:.2}, {}) -> {} ({}向 {:.2}x {:.2}s)\n      触发句: {}\n",
                i + 1,
                ex.role,
                ex.emotion_zh,
                ex.intensity,
                ex.confidence,
                ex.source,
                ex.motion_clip_zh,
                dir_zh,
                ex.motion_amp,
                ex.motion_dur_sec,
                shown
            ));
        }
    }

    if !r.blocked_noise_examples.is_empty() {
        out.push_str("\n--- 噪声/代码/宿主注入净化隔离样例 ---\n");
        for (i, ex) in r.blocked_noise_examples.iter().enumerate() {
            out.push_str(&format!(
                "  #{:02} [{}] sys={} code={} inline={} noise={} -> {}\n      原文: {}\n      净后: {}\n",
                i + 1,
                ex.role,
                ex.is_system_injected,
                ex.stripped_code_blocks,
                ex.stripped_inline_code,
                ex.stripped_noise_lines,
                ex.emotion_zh,
                ex.raw_preview,
                if ex.clean_preview.is_empty() { "（已完全静默隔离）" } else { ex.clean_preview.as_str() }
            ));
        }
    }

    if !r.notes.is_empty() {
        out.push_str("\n--- 备注 ---\n");
        for n in &r.notes {
            out.push_str(&format!("  · {n}\n"));
        }
    }
    out
}

pub(crate) fn load_samples_for_cfg(
    cfg: &LaunchConfig,
) -> (Vec<DryRunSample>, String, Vec<String>) {
    let limit = cfg.dry_run_limit.clamp(5, 300);
    if let Some(path) = cfg.dry_run_input.as_deref() {
        match load_samples_from_jsonl(path, limit) {
            Ok(s) => (s, format!("JSONL({})", path.display()), Vec::new()),
            Err(e) => (Vec::new(), format!("JSONL({})", path.display()), vec![e]),
        }
    } else {
        match fetch_samples_from_echo(cfg, &cfg.dry_run_queries, limit) {
            Ok((s, notes)) => (s, format!("ECHO({})", cfg.base_url), notes),
            Err(e) => (Vec::new(), format!("ECHO({})", cfg.base_url), vec![e]),
        }
    }
}

pub(crate) fn resolve_profile_from_cfg(
    cfg: &LaunchConfig,
) -> (EmotionTuningProfile, Vec<(EmotionKind, f32)>, Vec<String>) {
    let mut notes = Vec::new();
    let mut profile = if let Some(path) = cfg.emotion_profile_path.as_deref() {
        match EmotionTuningProfile::load_from_file(path) {
            Ok(p) => {
                notes.push(format!("已加载已有情绪档案：{}", path.display()));
                p
            }
            Err(e) => {
                notes.push(format!("{e}，回退默认均衡档案"));
                EmotionTuningProfile::default()
            }
        }
    } else {
        EmotionTuningProfile::default()
    };

    if let Some(bias_raw) = cfg.emotion_bias.as_deref() {
        if let Some(preset) = TuningBiasPreset::from_alias(bias_raw) {
            profile = EmotionTuningProfile::from_preset(preset);
        } else {
            notes.push(format!(
                "未识别调参倾向「{bias_raw}」（可选：balanced / lively / gentle / tsundere / calm），保持当前预设"
            ));
        }
    }

    let mut overrides = Vec::new();
    if let Some(sens_raw) = cfg.emotion_sens_overrides.as_deref() {
        match parse_sensitivity_overrides(sens_raw) {
            Ok(parsed) => {
                profile.apply_sensitivity_overrides(&parsed);
                overrides = parsed;
            }
            Err(e) => notes.push(e),
        }
    }

    (profile.normalized(), overrides, notes)
}

pub fn run_emotion_dry_run(cfg: &LaunchConfig) -> EmotionDryRunReport {
    let (samples, source_desc, mut notes) = load_samples_for_cfg(cfg);
    let (profile, _, profile_notes) = resolve_profile_from_cfg(cfg);
    notes.extend(profile_notes);
    evaluate_samples_with_profile(&samples, source_desc, cfg.dry_run_seed, &profile, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_evaluates_mixed_chat_and_noise_samples_end_to_end() {
        let samples = vec![
            DryRunSample {
                role: "user".to_string(),
                text: "Time sampled while preparing turn 88, step 1: 2026-12-05T12:00:00+08:00".to_string(),
                ptr: "log:s1#seq=1".to_string(),
                query: "test".to_string(),
            },
            DryRunSample {
                role: "user".to_string(),
                text: "哈哈今天这个桌宠穿透终于丝滑了！".to_string(),
                ptr: "log:s1#seq=2".to_string(),
                query: "test".to_string(),
            },
            DryRunSample {
                role: "assistant".to_string(),
                text: "[e:shock,0.7]哎呀差点漏掉那一行！[e:tease,0.8]不过现在彻底服帖啦~".to_string(),
                ptr: "log:s1#seq=3".to_string(),
                query: "test".to_string(),
            },
            DryRunSample {
                role: "user".to_string(),
                text: "帮看报错：\n```rust\npanic!(\"炸了 fatal error\");\n```\nthread 'main' panicked at src/main.rs:1".to_string(),
                ptr: "log:s1#seq=4".to_string(),
                query: "test".to_string(),
            },
        ];

        let report = evaluate_samples(&samples, "unit-test".to_string(), 42, Vec::new());
        assert!(report.ok);
        assert_eq!(report.total_samples, 4);
        assert_eq!(report.system_injected_blocked, 1);
        assert_eq!(report.total_code_blocks_stripped, 1);
        assert_eq!(report.emotion_hits, 2);
        assert!(report.smoothness.max_delta_head_roll_deg < 2.2);
        assert!(report.randomness.consecutive_repeat_rate < 0.18);
        let text = format_human_report(&report);
        assert!(text.contains("离线干跑评测报告"));
        assert!(text.contains("受控随机"));
    }
}
