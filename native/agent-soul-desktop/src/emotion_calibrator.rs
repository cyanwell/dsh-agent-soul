//! 面向普通用户的纯 Rust 情绪调试与引导式校准引擎（`--emotion-calibrate`）。
//!
//! 解决的核心问题：
//! 1. **防过拟合**：不同用户的聊天习惯（内敛 vs 热烈、工程多 vs 杂谈多）与不同底模（强模型吐 `[e:...]` vs
//!    普通模型靠韵律兜底）差异极大，写死一套默认参数发出去必然偏移；
//! 2. **零门槛自助调参**：直接只读消费用户自己本机的 ECHO 历史消息（或本地 JSONL），完成
//!    「基线体检 → 语料画像诊断 → 结合用户倾向自动推参 → 同语料 Before/After 对比 → 人话中文调试引导」闭环；
//! 3. **灵敏度与动作随机区间联动**：用户选定的调参倾向（`--bias`）和分情绪灵敏度分配（`--sens`）
//!    同时指导识别门槛与动作随机幅度区间（越活泼的情绪随机幅度落在更大数值上，且严守防穿模红线）。

use crate::config::LaunchConfig;
use crate::emotion_dry_run::{
    evaluate_samples_with_profile, load_samples_for_cfg, resolve_profile_from_cfg, DryRunSample,
    EmotionDryRunReport,
};
use crate::stage_director::{
    EmotionKind, EmotionMotionEnvelopeBand, EmotionTuningProfile, TuningBiasPreset,
};
use serde::Serialize;
use std::collections::HashSet;
use std::path::Path;

/// 针对用户真实历史语料的自动画像诊断结论
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorpusDiagnostics {
    pub total_samples: usize,
    pub active_samples: usize,
    pub noise_ratio: f32,
    pub baseline_hit_rate: f32,
    pub target_hit_rate_min: f32,
    pub target_hit_rate_max: f32,
    pub assistant_inline_tag_rate: f32,
    pub dominant_emotion: Option<String>,
    pub dominant_emotion_zh: Option<String>,
    pub dominant_share: f32,
    pub corpus_style_zh: String,
    pub model_tag_mode_zh: String,
}

/// 每一类情绪的灵敏度分配、联动动作随机区间与 Before/After 命中对照
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionAllocationRow {
    pub emotion: String,
    pub emotion_zh: String,
    pub sensitivity: f32,
    pub user_locked: bool,
    pub motion_band: EmotionMotionEnvelopeBand,
    pub before_hits: usize,
    pub after_hits: usize,
}

/// 单项自动校准动作的透明变更记录
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationAdjustment {
    pub param: String,
    pub before: String,
    pub after: String,
    pub reason: String,
}

/// 完整的用户校准与调试引导报告
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionCalibrationReport {
    pub ok: bool,
    pub source_desc: String,
    pub seed: u64,
    pub selected_bias: String,
    pub selected_bias_zh: String,
    pub diagnostics: CorpusDiagnostics,
    pub baseline_profile: EmotionTuningProfile,
    pub recommended_profile: EmotionTuningProfile,
    pub before: EmotionDryRunReport,
    pub after: EmotionDryRunReport,
    pub adjustments: Vec<CalibrationAdjustment>,
    pub allocation_table: Vec<EmotionAllocationRow>,
    pub guidance_steps: Vec<String>,
    pub saved_profile_path: Option<String>,
    pub notes: Vec<String>,
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

fn find_dominant_emotion(report: &EmotionDryRunReport) -> (Option<EmotionKind>, usize, f32) {
    let mut best_kind = None;
    let mut best_cnt = 0usize;
    let mut non_neutral_total = 0usize;
    for (k, &cnt) in &report.emotion_distribution {
        if k == "neutral" {
            continue;
        }
        non_neutral_total += cnt;
        if cnt > best_cnt {
            best_cnt = cnt;
            best_kind = EmotionKind::from_tag_alias(k);
        }
    }
    let share = if non_neutral_total == 0 {
        0.0
    } else {
        best_cnt as f32 / non_neutral_total as f32
    };
    (best_kind, best_cnt, share)
}

fn diagnose_corpus(
    report: &EmotionDryRunReport,
    preset: TuningBiasPreset,
) -> CorpusDiagnostics {
    let total = report.total_samples;
    let active = report.active_samples;
    let noise_count = report.system_injected_blocked + report.pure_noise_silenced;
    let noise_ratio = if total == 0 {
        0.0
    } else {
        noise_count as f32 / total as f32
    };

    let assistant_active = report.assistant_samples.max(1);
    let inline_tag_rate = report.inline_tag_hits as f32 / assistant_active as f32;
    let (target_lo, target_hi) = preset.target_hit_rate_band();
    let (dom_kind, _, dom_share) = find_dominant_emotion(report);

    let corpus_style_zh = if active == 0 {
        "有效自然语言样本不足（多为系统注入或纯代码）".to_string()
    } else if noise_ratio >= 0.35 && report.active_hit_rate < target_lo {
        "高工程代码混合 + 内敛克制表达型".to_string()
    } else if noise_ratio >= 0.35 {
        "高工程代码与杂谈混合型".to_string()
    } else if report.active_hit_rate < target_lo {
        "内敛克制型（口语感叹与显式情绪词偏少）".to_string()
    } else if report.active_hit_rate > target_hi {
        "热烈高表达型（口语感叹与情绪词密度较高）".to_string()
    } else {
        "均衡自然日常型".to_string()
    };

    let model_tag_mode_zh = if report.assistant_samples < 3 {
        "助手样本较少，默认按通用韵律兼容模式处理".to_string()
    } else if inline_tag_rate >= 0.25 {
        format!(
            "已检测到强模型句内微标记 [e:...]（覆盖 {:.0}%），句尾兜底将保持极克制",
            inline_tag_rate * 100.0
        )
    } else if inline_tag_rate > 0.0 {
        format!(
            "检测到少量句内微标记（覆盖 {:.0}%），采用标签优先 + 温和韵律补帧",
            inline_tag_rate * 100.0
        )
    } else {
        "历史助手回复暂未含 [e:...] 微标记，自动启用增强韵律兜底防面瘫".to_string()
    };

    CorpusDiagnostics {
        total_samples: total,
        active_samples: active,
        noise_ratio: round3(noise_ratio),
        baseline_hit_rate: round3(report.active_hit_rate),
        target_hit_rate_min: target_lo,
        target_hit_rate_max: target_hi,
        assistant_inline_tag_rate: round3(inline_tag_rate),
        dominant_emotion: dom_kind.map(|e| e.code().to_string()),
        dominant_emotion_zh: dom_kind.map(|e| e.label_zh().to_string()),
        dominant_share: round3(dom_share),
        corpus_style_zh,
        model_tag_mode_zh,
    }
}

/// 核心纯内存校准与引导式调试算法（同时被 CLI 与单元测试调用）。
pub fn calibrate_for_samples(
    samples: &[DryRunSample],
    source_desc: String,
    seed: u64,
    baseline_profile_raw: &EmotionTuningProfile,
    target_preset: TuningBiasPreset,
    user_overrides: &[(EmotionKind, f32)],
    notes: Vec<String>,
) -> EmotionCalibrationReport {
    let baseline_profile = baseline_profile_raw.clone().normalized();
    let before = evaluate_samples_with_profile(
        samples,
        source_desc.clone(),
        seed,
        &baseline_profile,
        Vec::new(),
    );
    let diagnostics = diagnose_corpus(&before, target_preset);

    // 1. 以用户选择的倾向预设为起点，严格锁定用户显式覆盖的灵敏度
    let mut candidate = EmotionTuningProfile::from_preset(target_preset);
    candidate.apply_sensitivity_overrides(user_overrides);
    let locked_set: HashSet<EmotionKind> = user_overrides.iter().map(|&(e, _)| e).collect();
    let mut adjustments: Vec<CalibrationAdjustment> = Vec::new();

    if target_preset != baseline_profile.preset {
        adjustments.push(CalibrationAdjustment {
            param: "preset".to_string(),
            before: baseline_profile.preset.label_zh().to_string(),
            after: target_preset.label_zh().to_string(),
            reason: format!(
                "按你的调参倾向切换为「{}」，同步调整分情绪灵敏度与动作幅度随机区间",
                target_preset.label_zh()
            ),
        });
    }
    for &(emo, val) in user_overrides {
        adjustments.push(CalibrationAdjustment {
            param: format!("sensitivity.{}", emo.code()),
            before: format!("{:.2}x", baseline_profile.sensitivity(emo)),
            after: format!("{:.2}x（用户锁定）", val),
            reason: format!(
                "尊重你手动分配的「{}」灵敏度，并同步更新该情绪动作幅度随机区间",
                emo.label_zh()
            ),
        });
    }

    let (target_lo, target_hi) = target_preset.target_hit_rate_band();

    if diagnostics.active_samples >= 5 {
        // 2. 针对用户底模是否已输出 `[e:...]` 内联标签自适应调整韵律兜底强度上限
        if before.assistant_samples >= 3 && diagnostics.assistant_inline_tag_rate < 0.05 {
            let old_cap = candidate.prosody_fallback_cap;
            let new_cap = match target_preset {
                TuningBiasPreset::Lively | TuningBiasPreset::Tsundere => 0.38,
                TuningBiasPreset::Calm => 0.28,
                _ => 0.35,
            };
            if (new_cap - old_cap).abs() >= 0.02 {
                candidate.prosody_fallback_cap = new_cap;
                adjustments.push(CalibrationAdjustment {
                    param: "prosodyFallbackCap".to_string(),
                    before: format!("{:.2}", old_cap),
                    after: format!("{:.2}", new_cap),
                    reason: "你的历史助手回复尚未包含 [e:...] 微标记，适度抬升无标签句尾兜底上限，确保换用普通/非微调底模时同样灵动不面瘫".to_string(),
                });
            }
        } else if diagnostics.assistant_inline_tag_rate >= 0.25 {
            let old_cap = candidate.prosody_fallback_cap;
            let new_cap = 0.24_f32;
            if (new_cap - old_cap).abs() >= 0.02 {
                candidate.prosody_fallback_cap = new_cap;
                adjustments.push(CalibrationAdjustment {
                    param: "prosodyFallbackCap".to_string(),
                    before: format!("{:.2}", old_cap),
                    after: format!("{:.2}", new_cap),
                    reason: "检测到你的底模已稳定输出 [e:...] 句内标签，收紧句尾韵律兜底以免干扰主模型精准表达".to_string(),
                });
            }
        }

        // 3. 高工程代码噪声语料收紧工程语境门槛，防止技术交流误触
        if diagnostics.noise_ratio >= 0.35 || before.total_code_blocks_stripped >= 4 {
            let old_eng = candidate.engineering_trigger_threshold;
            let new_eng = (old_eng + 0.06).min(0.78);
            if new_eng > old_eng + 0.005 {
                candidate.engineering_trigger_threshold = round2(new_eng);
                adjustments.push(CalibrationAdjustment {
                    param: "engineeringTriggerThreshold".to_string(),
                    before: format!("{:.2}", old_eng),
                    after: format!("{:.2}", candidate.engineering_trigger_threshold),
                    reason: format!(
                        "历史语料中宿主/工程噪声占比 {:.0}%（含 {} 段代码块），收紧工程语境门槛，写代码排障更稳重",
                        diagnostics.noise_ratio * 100.0,
                        before.total_code_blocks_stripped
                    ),
                });
            }
        }

        // 4. 最多两轮闭环微调全局触发门槛 `base_trigger_threshold`，让命中率落进健康区间
        let orig_thresh = candidate.base_trigger_threshold;
        for _ in 0..2 {
            let trial = evaluate_samples_with_profile(
                samples,
                source_desc.clone(),
                seed,
                &candidate,
                Vec::new(),
            );
            let hr = trial.active_hit_rate;
            if hr < target_lo {
                let gap = (target_lo - hr).min(0.30);
                let step = (gap * 0.35).clamp(0.03, 0.09);
                let next = (candidate.base_trigger_threshold - step).max(0.26);
                if (next - candidate.base_trigger_threshold).abs() < 0.005 {
                    break;
                }
                candidate.base_trigger_threshold = round2(next);
            } else if hr > target_hi {
                let excess = (hr - target_hi).min(0.30);
                let step = (excess * 0.40).clamp(0.03, 0.10);
                let next = (candidate.base_trigger_threshold + step).min(0.66);
                if (next - candidate.base_trigger_threshold).abs() < 0.005 {
                    break;
                }
                candidate.base_trigger_threshold = round2(next);
            } else {
                break;
            }
        }
        if (candidate.base_trigger_threshold - orig_thresh).abs() >= 0.01 {
            let dir_reason = if candidate.base_trigger_threshold < orig_thresh {
                format!(
                    "你的历史聊天偏内敛克制（基线触发率 {:.1}% 低于建议下限 {:.0}%），下调基础触发门槛，避免角色长期面瘫",
                    before.active_hit_rate * 100.0,
                    target_lo * 100.0
                )
            } else {
                format!(
                    "你的历史聊天情绪表达很密集（基线触发率 {:.1}% 高于建议上限 {:.0}%），抬高基础触发门槛，避免动作过于频密",
                    before.active_hit_rate * 100.0,
                    target_hi * 100.0
                )
            };
            adjustments.push(CalibrationAdjustment {
                param: "baseTriggerThreshold".to_string(),
                before: format!("{:.2}", orig_thresh),
                after: format!("{:.2}", candidate.base_trigger_threshold),
                reason: dir_reason,
            });
        }

        // 5. 反单情绪偏科阻尼：若某单一情绪独占非平静命中的 >48% 且未被用户锁定，温和回调避免“表情复读”
        let mid_trial = evaluate_samples_with_profile(
            samples,
            source_desc.clone(),
            seed,
            &candidate,
            Vec::new(),
        );
        let (dom_kind, dom_cnt, dom_share) = find_dominant_emotion(&mid_trial);
        if let Some(emo) = dom_kind {
            if dom_cnt >= 6 && dom_share > 0.48 && !locked_set.contains(&emo) {
                let old_s = candidate.sensitivity(emo);
                let new_s = round2((old_s * 0.80).max(0.55));
                if old_s - new_s >= 0.04 {
                    candidate.set_sensitivity(emo, new_s);
                    adjustments.push(CalibrationAdjustment {
                        param: format!("sensitivity.{}", emo.code()),
                        before: format!("{:.2}x", old_s),
                        after: format!("{:.2}x", new_s),
                        reason: format!(
                            "你的语料中「{}」单类占比偏高（{:.0}%，{} 条），略微阻尼以免直播间被单一表情刷屏",
                            emo.label_zh(),
                            dom_share * 100.0,
                            dom_cnt
                        ),
                    });
                }
            }
        }
    }

    let recommended_profile = candidate.normalized();
    let after = evaluate_samples_with_profile(
        samples,
        source_desc.clone(),
        seed,
        &recommended_profile,
        Vec::new(),
    );

    // 6. 构建 9 类情绪灵敏度分配与动作随机幅度区间对照表
    let mut allocation_table = Vec::with_capacity(9);
    for &emo in &EmotionKind::ALL[1..] {
        let code = emo.code().to_string();
        let before_hits = before.emotion_distribution.get(&code).copied().unwrap_or(0);
        let after_hits = after.emotion_distribution.get(&code).copied().unwrap_or(0);
        allocation_table.push(EmotionAllocationRow {
            emotion: code,
            emotion_zh: emo.label_zh().to_string(),
            sensitivity: round2(recommended_profile.sensitivity(emo)),
            user_locked: locked_set.contains(&emo),
            motion_band: recommended_profile.motion_band_for(emo),
            before_hits,
            after_hits,
        });
    }

    // 7. 生成面向非程序员用户的中文分步调试指南
    let guidance_steps = build_user_guidance(
        &diagnostics,
        &recommended_profile,
        &before,
        &after,
        target_preset,
    );

    EmotionCalibrationReport {
        ok: !samples.is_empty(),
        source_desc,
        seed,
        selected_bias: target_preset.code().to_string(),
        selected_bias_zh: target_preset.label_zh().to_string(),
        diagnostics,
        baseline_profile,
        recommended_profile,
        before,
        after,
        adjustments,
        allocation_table,
        guidance_steps,
        saved_profile_path: None,
        notes,
    }
}

fn build_user_guidance(
    diag: &CorpusDiagnostics,
    rec: &EmotionTuningProfile,
    before: &EmotionDryRunReport,
    after: &EmotionDryRunReport,
    preset: TuningBiasPreset,
) -> Vec<String> {
    let mut steps = Vec::new();
    if diag.active_samples < 15 {
        steps.push(format!(
            "步骤 1（扩充样本）：当前有效聊天仅 {} 条，建议把 `--limit` 调到 120~200 或用 `--queries` 填入你平时常说的口头禅，校准结果会更贴合你的日常说话方式。",
            diag.active_samples
        ));
    } else {
        steps.push(format!(
            "步骤 1（体检结论）：基于你的 {} 条真实有效对话（风格画像：{}），有效触发率已从 {:.1}% 校准到 {:.1}%（{}建议区间 {:.0}%~{:.0}%），60fps 最大单帧歪头跳变 {:.3}° 保持丝滑。",
            diag.active_samples,
            diag.corpus_style_zh,
            before.active_hit_rate * 100.0,
            after.active_hit_rate * 100.0,
            preset.label_zh(),
            diag.target_hit_rate_min * 100.0,
            diag.target_hit_rate_max * 100.0,
            after.smoothness.max_delta_head_roll_deg
        ));
    }

    steps.push(
        "步骤 2（挑选性格倾向）：如果想一键切换整体演出风格，可直接换 `--bias`：balanced(均衡自然) / lively(活泼外向) / gentle(温柔治愈) / tsundere(灵动傲娇) / calm(沉静克制)。".to_string(),
    );

    let happy_band = rec.motion_band_for(EmotionKind::Happy);
    let warm_band = rec.motion_band_for(EmotionKind::Warm);
    steps.push(format!(
        "步骤 3（分情绪灵敏度与动作幅度联动）：灵敏度越高，该情绪既更容易被识别，动作幅度随机区间也会自动上移（当前开心 {:.2}x -> 随机幅度 [{:.2}, {:.2}]，温柔 {:.2}x -> [{:.2}, {:.2}]）。想微调某几个情绪，直接追加 `--sens \"开心=1.45,调侃=1.25,惊讶=0.75\"` 复跑即可。",
        rec.sensitivity(EmotionKind::Happy),
        happy_band.amp_min,
        happy_band.amp_max,
        rec.sensitivity(EmotionKind::Warm),
        warm_band.amp_min,
        warm_band.amp_max,
    ));

    if diag.assistant_inline_tag_rate < 0.05 {
        steps.push(
            "步骤 4（底模提示）：当前历史助手消息里没有 [e:...] 句内标签，已自动帮你适度增强纯文本韵律兜底；将来接入直播间主模型提示词开启句内标签后，只需重跑一次 `--emotion-calibrate` 即可自动收紧兜底。".to_string(),
        );
    }

    steps.push(
        "步骤 5（落盘保存与验收）：手感满意后，在命令末尾加上 `--save-profile emotion-profile.json` 即可保存专属档案；之后随时可用 `--emotion-dry-run --profile emotion-profile.json` 做新语料回归验证。".to_string(),
    );

    steps
}

pub fn format_calibration_report(r: &EmotionCalibrationReport) -> String {
    let mut out = String::new();
    out.push_str("========================================================================\n");
    out.push_str("  AgentSoul 纯 Rust 情绪调试与自助校准引擎 (User Calibration Engine)\n");
    out.push_str("========================================================================\n");
    out.push_str(&format!(
        "数据源: {} | 选用倾向: {}({}) | 随机种子: {}\n",
        r.source_desc, r.selected_bias_zh, r.selected_bias, r.seed
    ));
    out.push_str(&format!(
        "语料画像: {} (总样本 {} / 有效 {} / 噪声占比 {:.0}%)\n",
        r.diagnostics.corpus_style_zh,
        r.diagnostics.total_samples,
        r.diagnostics.active_samples,
        r.diagnostics.noise_ratio * 100.0
    ));
    out.push_str(&format!("底模诊断: {}\n", r.diagnostics.model_tag_mode_zh));
    out.push_str(&format!(
        "效果对照: 有效触发率 {:.1}% -> {:.1}% (目标 {:.0}%~{:.0}%) | 60fps 最大歪头跳变 {:.3}° | 开心连发重复率 {:.1}%\n",
        r.before.active_hit_rate * 100.0,
        r.after.active_hit_rate * 100.0,
        r.diagnostics.target_hit_rate_min * 100.0,
        r.diagnostics.target_hit_rate_max * 100.0,
        r.after.smoothness.max_delta_head_roll_deg,
        r.after.randomness.consecutive_repeat_rate * 100.0,
    ));

    out.push_str("\n--- 自动校准调参明细 ---\n");
    if r.adjustments.is_empty() {
        out.push_str("  · 当前默认参数已经非常贴合你的历史语料，无需强行改动。\n");
    } else {
        for (i, adj) in r.adjustments.iter().enumerate() {
            out.push_str(&format!(
                "  #{:02} {}: {} -> {}\n      原因: {}\n",
                i + 1,
                adj.param,
                adj.before,
                adj.after,
                adj.reason
            ));
        }
    }

    out.push_str("\n--- 分情绪灵敏度分配与动作随机区间联动表 ---\n");
    out.push_str("  情绪               灵敏度   动作随机幅度区间    时长倍率   命中(前->后)\n");
    for row in &r.allocation_table {
        let lock_mark = if row.user_locked { "*" } else { " " };
        let zh_chars = row.emotion_zh.chars().count();
        let pad_zh = "　".repeat(4usize.saturating_sub(zh_chars));
        out.push_str(&format!(
            "  {:8}({}{})  {:4.2}x{}  [{:4.2}x .. {:4.2}x]    {:4.2}x     {:3} -> {:3}\n",
            row.emotion,
            row.emotion_zh,
            pad_zh,
            row.sensitivity,
            lock_mark,
            row.motion_band.amp_min,
            row.motion_band.amp_max,
            row.motion_band.duration_scale,
            row.before_hits,
            row.after_hits
        ));
    }

    out.push_str("\n--- 给你（或其他用户）的分步调参指引 ---\n");
    for step in &r.guidance_steps {
        out.push_str(&format!("  · {step}\n"));
    }

    if let Some(path) = r.saved_profile_path.as_deref() {
        out.push_str(&format!("\n[已保存] 推荐校准档案已写入: {path}\n"));
    }

    if !r.notes.is_empty() {
        out.push_str("\n--- 备注 ---\n");
        for n in &r.notes {
            out.push_str(&format!("  · {n}\n"));
        }
    }
    out
}

pub fn run_emotion_calibration(cfg: &LaunchConfig) -> EmotionCalibrationReport {
    let (samples, source_desc, mut notes) = load_samples_for_cfg(cfg);
    // 基线档案：若用户传了 --profile 则以已有档案为 Before，否则以默认 Balanced 为 Before
    let baseline = if let Some(path) = cfg.emotion_profile_path.as_deref() {
        match EmotionTuningProfile::load_from_file(path) {
            Ok(p) => {
                notes.push(format!("基线对照加载自已有档案：{}", path.display()));
                p
            }
            Err(e) => {
                notes.push(format!("{e}，基线对照回退默认均衡档案"));
                EmotionTuningProfile::default()
            }
        }
    } else {
        EmotionTuningProfile::default()
    };

    let (resolved, overrides, resolve_notes) = resolve_profile_from_cfg(cfg);
    notes.extend(resolve_notes);
    let target_preset = resolved.preset;

    let mut report = calibrate_for_samples(
        &samples,
        source_desc,
        cfg.dry_run_seed,
        &baseline,
        target_preset,
        &overrides,
        notes,
    );

    if let Some(save_path) = cfg.save_emotion_profile.as_deref() {
        if report.ok {
            match report.recommended_profile.save_to_file(Path::new(save_path)) {
                Ok(()) => {
                    report.saved_profile_path = Some(save_path.display().to_string());
                }
                Err(e) => {
                    report.notes.push(e);
                }
            }
        } else {
            report
                .notes
                .push("因未加载到有效样本，已跳过 --save-profile 写入".to_string());
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(role: &str, text: &str, idx: usize) -> DryRunSample {
        DryRunSample {
            role: role.to_string(),
            text: text.to_string(),
            ptr: format!("log:cal#seq={idx}"),
            query: "test".to_string(),
        }
    }

    #[test]
    fn calibrator_adapts_to_reserved_corpus_and_no_inline_tag_model() {
        // 模拟极度内敛克制 + 普通无标签模型的用户历史语料
        let samples = vec![
            mk("user", "今天去了趟超市买菜回来做饭。", 1),
            mk("assistant", "买完菜休息一下，今晚吃点清淡的。", 2),
            mk("user", "嗯，下午把文档整理完了。", 3),
            mk("assistant", "整理完就踏实了，明天直接用。", 4),
            mk("user", "外面天色暗下来了，可能要下雨。", 5),
            mk("assistant", "出门记得带伞，注意路面湿滑。", 6),
            mk("user", "刚刚吃了一碗面，感觉还行。", 7),
            mk("assistant", "吃饱了就歇会吧，今天也算顺利。", 8),
            mk("user", "明天上午十点有个例会要听。", 9),
            mk("assistant", "定好闹钟就行，今晚早点歇。", 10),
            mk("user", "好的，一会儿准备洗漱了。", 11),
            mk("assistant", "去吧，明天见。", 12),
        ];

        let report = calibrate_for_samples(
            &samples,
            "reserved-test".to_string(),
            20261205,
            &EmotionTuningProfile::default(),
            TuningBiasPreset::Balanced,
            &[],
            Vec::new(),
        );
        assert!(report.ok);
        assert!(
            report.recommended_profile.base_trigger_threshold
                < report.baseline_profile.base_trigger_threshold,
            "内敛语料应自动下调基础触发门槛防面瘫: before={} after={}",
            report.baseline_profile.base_trigger_threshold,
            report.recommended_profile.base_trigger_threshold
        );
        assert!(
            report.recommended_profile.prosody_fallback_cap
                > report.baseline_profile.prosody_fallback_cap,
            "无内联标签模型应自动温和提升韵律兜底上限"
        );
        assert!(!report.guidance_steps.is_empty());
        let txt = format_calibration_report(&report);
        assert!(txt.contains("分情绪灵敏度分配与动作随机区间联动表"));
    }

    #[test]
    fn calibrator_dampens_hyper_expressive_corpus_and_respects_user_locks() {
        // 模拟高感叹/高情绪密度 + 单情绪偏科的语料，同时测试用户手动锁定灵敏度不被覆写
        let samples = vec![
            mk("user", "哈哈太棒了笑死我了！", 1),
            mk("assistant", "哈哈哈真的太爽啦好耶！", 2),
            mk("user", "哈哈这也太丝滑了太喜欢了！", 3),
            mk("assistant", "哈哈搞定啦漂亮过瘾！", 4),
            mk("user", "哈哈今天好开心太牛逼了！", 5),
            mk("assistant", "嘿嘿好耶开心死了！", 6),
            mk("user", "哈哈又成功了笑死！", 7),
            mk("assistant", "哈哈绝了太棒了！", 8),
            mk("user", "哎呀这到底为什么怎么回事？？", 9),
            mk("assistant", "哈哈我来看看怎么回事！", 10),
        ];

        let report = calibrate_for_samples(
            &samples,
            "hyper-test".to_string(),
            20261205,
            &EmotionTuningProfile::default(),
            TuningBiasPreset::Lively,
            &[(EmotionKind::Happy, 1.55), (EmotionKind::Shock, 0.50)],
            Vec::new(),
        );
        assert!(report.ok);
        assert!(
            report.recommended_profile.base_trigger_threshold
                > EmotionTuningProfile::from_preset(TuningBiasPreset::Lively).base_trigger_threshold,
            "全篇高密度感叹语料应上调触发门槛防过激"
        );
        // 用户锁定的 Happy=1.55 和 Shock=0.50 必须精确保留，且动作随机区间 Happy 远大于 Shock
        assert!((report.recommended_profile.sensitivity(EmotionKind::Happy) - 1.55).abs() < 0.001);
        assert!((report.recommended_profile.sensitivity(EmotionKind::Shock) - 0.50).abs() < 0.001);
        let happy_band = report.recommended_profile.motion_band_for(EmotionKind::Happy);
        let shock_band = report.recommended_profile.motion_band_for(EmotionKind::Shock);
        assert!(
            happy_band.amp_min > shock_band.amp_min && happy_band.amp_max > shock_band.amp_max,
            "高灵敏开心区间 {:?} 应明显高于低灵敏惊讶区间 {:?}",
            happy_band,
            shock_band
        );
    }

    #[test]
    fn profile_json_roundtrip_persists_cleanly() {
        let mut p = EmotionTuningProfile::from_preset(TuningBiasPreset::Tsundere);
        p.set_sensitivity(EmotionKind::Shy, 1.48);
        let tmp = std::env::temp_dir().join(format!(
            "agentsoul-emotion-profile-test-{}.json",
            std::process::id()
        ));
        p.save_to_file(&tmp).expect("save profile");
        let loaded = EmotionTuningProfile::load_from_file(&tmp).expect("load profile");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.preset, TuningBiasPreset::Tsundere);
        assert!((loaded.sensitivity(EmotionKind::Shy) - 1.48).abs() < 0.001);
    }
}
