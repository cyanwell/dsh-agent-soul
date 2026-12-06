//! cargo xtask —— 构建编排（DESIGN.md v0.2 §4.5）。只用 std。
//!
//!   cargo xtask gate                       禁用依赖检查、cc 白名单、_ref 不进仓库
//!   cargo xtask android [--profile P]      gate → cargo ndk 编两个 ABI → 生成 Kotlin 绑定 → 16KB 检查
//!   cargo xtask bindings                   只重新生成 Kotlin 绑定
//!   cargo xtask check-16k [--apk]          检查 .so 的 LOAD 段对齐 ≥ 0x4000（--apk 查打包后的全部 .so）
//!   cargo xtask sandbox                    主机上的 SANDBOX 判据测试全套（§7.2），并逐条核对设计点名的必过测试
//!
//! 不修改系统环境变量：NDK 路径只传给子进程。SDK 位置按顺序取
//! android/local.properties 的 sdk.dir → ANDROID_HOME / ANDROID_SDK_ROOT → %LOCALAPPDATA%\Android\Sdk。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type R<T = ()> = Result<T, String>;

/// 核心层禁止出现的包（§0.2）。
const BANNED: &[&str] = &[
    "openssl-sys",
    "openssl",
    "native-tls",
    "aws-lc-sys",
    "aws-lc-rs",
    "libsqlite3-sys",
    "rusqlite",
    "rustls-platform-verifier",
    "cmake",
    "bindgen",
    "pkg-config",
];
/// 允许在构建期调用 C 编译器（cc）的包。
const CC_ALLOW: &[&str] = &["ring"];
const GATE_TARGET: &str = "aarch64-linux-android";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("gate") => gate(),
        Some("android") => android(&args[1..]),
        Some("bindings") => bindings(),
        Some("check-16k") => check_16k(args.iter().any(|a| a == "--apk")),
        Some("sandbox") => sandbox(),
        _ => {
            eprintln!("用法：cargo xtask <gate | android [--profile release|debug] | bindings | check-16k [--apk] | sandbox>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask 失败：{e}");
            ExitCode::FAILURE
        }
    }
}

fn mobile_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask 在 mobile/ 下").to_path_buf()
}

fn repo_root() -> PathBuf {
    mobile_root().parent().expect("mobile/ 在仓库根下").to_path_buf()
}

// —— 配置 ——

struct Cfg {
    ndk: String,
    platform: String,
    abis: Vec<String>,
}

/// 解析 xtask.toml 的极小子集：`key = "v"`、`key = 26`、`key = ["a", "b"]`。
fn read_cfg() -> R<Cfg> {
    let path = mobile_root().join("xtask.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("读不到 {}：{e}", path.display()))?;
    let get = |key: &str| -> Option<String> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('#'))
            .find_map(|l| l.strip_prefix(key).map(str::trim).and_then(|r| r.strip_prefix('=')).map(|v| v.trim().to_string()))
    };
    let unquote = |s: String| s.trim_matches('"').to_string();
    let ndk = get("ndk").map(unquote).ok_or("xtask.toml 缺 ndk")?;
    let platform = get("platform").map(unquote).ok_or("xtask.toml 缺 platform")?;
    let abis = get("abis")
        .ok_or("xtask.toml 缺 abis")?
        .trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect();
    Ok(Cfg { ndk, platform, abis })
}

fn sdk_dir() -> R<PathBuf> {
    let props = mobile_root().join("android").join("local.properties");
    if let Ok(text) = fs::read_to_string(&props) {
        for line in text.lines() {
            if let Some(v) = line.trim().strip_prefix("sdk.dir=") {
                // local.properties 用 Java properties 转义：`C\:\\Users\\…`
                let p = PathBuf::from(v.replace("\\:", ":").replace("\\\\", "\\"));
                if p.is_dir() {
                    return Ok(p);
                }
            }
        }
    }
    for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(v) = std::env::var_os(key) {
            let p = PathBuf::from(v);
            if p.is_dir() {
                return Ok(p);
            }
        }
    }
    if let Some(v) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(v).join("Android").join("Sdk");
        if p.is_dir() {
            return Ok(p);
        }
    }
    Err("找不到 Android SDK：请在 android/local.properties 写 sdk.dir，或设置 ANDROID_HOME".into())
}

fn ndk_dir(cfg: &Cfg) -> R<PathBuf> {
    let p = sdk_dir()?.join("ndk").join(&cfg.ndk);
    if p.is_dir() { Ok(p) } else { Err(format!("找不到 NDK {}（应在 {}）", cfg.ndk, p.display())) }
}

// —— 进程 ——

fn run(cmd: &mut Command) -> R {
    let shown = format!("{cmd:?}");
    let status = cmd.status().map_err(|e| format!("启动失败 {shown}：{e}"))?;
    if status.success() { Ok(()) } else { Err(format!("命令失败（{status}）：{shown}")) }
}

/// 运行并合并 stdout + stderr；不论退出码。
fn capture(cmd: &mut Command) -> R<String> {
    let out = cmd.output().map_err(|e| format!("启动失败 {cmd:?}：{e}"))?;
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok(s)
}

fn cargo() -> Command {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.current_dir(mobile_root());
    c
}

// —— gate ——

fn gate() -> R {
    let mut problems = Vec::new();

    for bad in BANNED {
        let out = capture(cargo().args(["tree", "-p", "soul-ffi", "--target", GATE_TARGET, "-e", "all", "-i", bad]))?;
        let absent = out.contains("did not match any packages") || out.contains("nothing to print");
        if !absent {
            problems.push(format!("禁用依赖出现在 soul-ffi 的 {GATE_TARGET} 依赖树里：{bad}"));
        }
    }

    let out = capture(cargo().args([
        "tree", "-p", "soul-ffi", "--target", GATE_TARGET, "-e", "normal,build", "-i", "cc", "--depth", "1", "--prefix", "none",
    ]))?;
    let mut cc_users = Vec::new();
    if !(out.contains("did not match any packages") || out.contains("nothing to print")) {
        for line in out.lines().skip(1) {
            let name = line.split_whitespace().next().unwrap_or("");
            if name.is_empty() || name.starts_with('[') || name.starts_with("warning") {
                continue;
            }
            cc_users.push(name.to_string());
            if !CC_ALLOW.contains(&name) {
                problems.push(format!("不在白名单里的包要在构建期编 C：{name}（只允许 {CC_ALLOW:?}）"));
            }
        }
    }

    let tracked = capture(Command::new("git").arg("-C").arg(repo_root()).arg("ls-files"))?;
    for path in tracked.lines() {
        if path.starts_with("_ref/") || path.contains("/_ref/") || path.contains("pre-v4-") {
            problems.push(format!("参考快照进了仓库：{path}"));
        }
    }

    if problems.is_empty() {
        cc_users.sort();
        cc_users.dedup();
        println!("gate 通过：禁用依赖 {} 个全部不在；需要 cc 的包 {:?}；仓库里没有 _ref 快照", BANNED.len(), cc_users);
        Ok(())
    } else {
        Err(format!("gate 未通过：\n  {}", problems.join("\n  ")))
    }
}

// —— android ——

fn git_rev() -> String {
    let rev = capture(Command::new("git").arg("-C").arg(repo_root()).args(["rev-parse", "--short", "HEAD"]))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "unknown".into());
    let dirty = capture(Command::new("git").arg("-C").arg(repo_root()).args(["status", "--porcelain", "--", "mobile"]))
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if dirty { format!("{rev}-dirty") } else { rev }
}

fn jni_libs_dir() -> PathBuf {
    mobile_root().join("android").join("soulcore").join("src").join("main").join("jniLibs")
}

fn android(args: &[String]) -> R {
    let profile = args
        .iter()
        .position(|a| a == "--profile")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "release".into());
    gate()?;
    let cfg = read_cfg()?;
    let ndk = ndk_dir(&cfg)?;
    let out_dir = jni_libs_dir();
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    let mut cmd = cargo();
    // 仓库路径带空格，所以用 0x1F 分隔的 CARGO_ENCODED_RUSTFLAGS；它会覆盖 .cargo/config.toml 里的
    // target rustflags，所以 16KB 对齐参数在这里一并给出。带 --target 时它只作用于目标产物，不影响构建脚本。
    cmd.env("ANDROID_NDK_HOME", &ndk)
        .env("SOUL_GIT_REV", git_rev())
        .env("CARGO_ENCODED_RUSTFLAGS", target_rustflags().join("\u{1f}"));
    // ring 的 C/汇编由 cc crate 调 clang 编译，--remap-path-prefix 管不到，要单独给 clang 传 -ffile-prefix-map
    let cflags = target_cflags();
    for triple in ["aarch64_linux_android", "x86_64_linux_android"] {
        cmd.env(format!("CFLAGS_{triple}"), &cflags);
    }
    cmd.arg("ndk");
    for abi in &cfg.abis {
        cmd.args(["-t", abi]);
    }
    cmd.args(["-P", &cfg.platform, "-o"]).arg(&out_dir).args(["build", "-p", "soul-ffi"]);
    match profile.as_str() {
        "release" => {
            cmd.arg("--release");
        }
        "debug" => {}
        other => {
            cmd.args(["--profile", other]);
        }
    }
    run(&mut cmd)?;
    check_local_paths()?;
    bindings()?;
    check_16k(false)
}

fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".cargo")))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
}

fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// 安卓目标产物的 rustflags：16KB 页对齐，加上把本机路径映射成中性路径（安全与卫生要求第 4 条：
/// 产物里不能带本机用户名）。rustc 对多个前缀取「最后一个匹配」，所以越具体的放越后面。
fn target_rustflags() -> Vec<String> {
    let mut flags = vec!["-C".to_string(), "link-arg=-Wl,-z,max-page-size=16384".to_string()];
    if let Some(home) = user_home() {
        flags.push(format!("--remap-path-prefix={}=/home", home.display()));
    }
    flags.push(format!("--remap-path-prefix={}=/agentsoul", repo_root().display()));
    if let Some(cargo_home) = cargo_home() {
        flags.push(format!("--remap-path-prefix={}=/cargo", cargo_home.display()));
    }
    flags
}

/// 给 clang 的路径映射（cc crate 按空白切分，所以只放不含空格的路径；ring 来自 cargo 目录，用不到仓库路径）。
/// cargo 目录在用户目录之下，两条都可能匹配；不论哪条生效，结果里都不会再有本机路径。
fn target_cflags() -> String {
    let mut flags = Vec::new();
    for (path, to) in [(cargo_home(), "/cargo"), (user_home(), "/home")] {
        let Some(path) = path else { continue };
        let s = path.display().to_string();
        if s.contains(char::is_whitespace) {
            continue;
        }
        flags.push(format!("-ffile-prefix-map={s}={to}"));
        flags.push(format!("-ffile-prefix-map={}={to}", s.replace('\\', "/")));
    }
    flags.join(" ")
}

fn llvm_tool(cfg: &Cfg, name: &str) -> R<PathBuf> {
    let readelf = readelf(cfg)?;
    let dir = readelf.parent().ok_or("llvm 工具目录异常")?;
    for n in [format!("{name}.exe"), name.to_string()] {
        let p = dir.join(n);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!("NDK 里找不到 {name}"))
}

/// 真正进 APK 的 .so 里不许出现本机的绝对路径（用户目录、cargo 目录、仓库目录）。
/// AGP 打包时会用 `llvm-strip --strip-unneeded` 剥离，这里照做一份临时副本再扫；未剥离的数量只作参考。
fn check_local_paths() -> R {
    let cfg = read_cfg()?;
    let strip = llvm_tool(&cfg, "llvm-strip")?;
    let mut needles: Vec<String> = Vec::new();
    for p in [user_home(), cargo_home(), Some(repo_root())].into_iter().flatten() {
        let s = p.display().to_string();
        needles.push(s.replace('\\', "\\\\"));
        needles.push(s.replace('\\', "/"));
        needles.push(s);
    }
    let count = |bytes: &[u8]| -> usize {
        let text = String::from_utf8_lossy(bytes);
        needles.iter().map(|n| text.matches(n.as_str()).count()).sum()
    };
    let mut libs = Vec::new();
    collect_files(&jni_libs_dir(), "so", &mut libs);
    let tmp_dir = std::env::temp_dir().join(format!("agentsoul-strip-check-{}", std::process::id()));
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let mut bad = Vec::new();
    for (i, lib) in libs.iter().enumerate() {
        let raw = count(&fs::read(lib).map_err(|e| format!("读不到 {}：{e}", lib.display()))?);
        let stripped_path = tmp_dir.join(format!("{i}.so"));
        run(Command::new(&strip).arg("--strip-unneeded").arg(lib).arg("-o").arg(&stripped_path))?;
        let stripped = count(&fs::read(&stripped_path).map_err(|e| e.to_string())?);
        let shown = lib.strip_prefix(mobile_root()).unwrap_or(lib).display().to_string();
        if stripped > 0 {
            bad.push(format!("{shown}：剥离后仍有 {stripped} 处"));
        } else {
            println!("OK       剥离后没有本机路径（剥离前 {raw} 处，只在符号表里）  {shown}");
        }
    }
    let _ = fs::remove_dir_all(&tmp_dir);
    if bad.is_empty() { Ok(()) } else { Err(format!("进 APK 的 .so 里还带着本机绝对路径：{bad:?}")) }
}

// —— bindings ——

fn bindings() -> R {
    let so = jni_libs_dir().join("arm64-v8a").join("libsoul_ffi.so");
    if !so.is_file() {
        return Err(format!("找不到 {}，先跑 cargo xtask android", so.display()));
    }
    let out = mobile_root().join("android").join("soulcore").join("build").join("generated").join("uniffi").join("kotlin");
    if out.exists() {
        fs::remove_dir_all(&out).map_err(|e| format!("清理旧绑定失败：{e}"))?;
    }
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    run(cargo()
        .args(["run", "--quiet", "-p", "uniffi-bindgen", "--", "generate", "--library"])
        .arg(&so)
        .args(["--language", "kotlin", "--no-format", "--out-dir"])
        .arg(&out))?;
    let mut generated = Vec::new();
    collect_files(&out, "kt", &mut generated);
    if generated.is_empty() {
        return Err("uniffi-bindgen 没有生成任何 .kt 文件".into());
    }
    for f in &generated {
        println!("已生成绑定：{}", f.strip_prefix(mobile_root()).unwrap_or(f).display());
    }
    Ok(())
}

// —— sandbox ——

/// 设计点名的一条测试：设计里的名字、实际的测试路径（libtest 打印的那个）、哪一阶段起必须通过。
struct Named {
    group: &'static str,
    design: &'static str,
    krate: &'static str,
    path: &'static str,
    due: u8,
}

const fn n(group: &'static str, design: &'static str, krate: &'static str, path: &'static str, due: u8) -> Named {
    Named { group, design, krate, path, due }
}

const CORE: &str = "soul-core";
const LLM: &str = "soul-llm";
const FFI: &str = "soul-ffi";
const LATER: &str = "";

/// 只在本机手动跑的测试（需要真实凭据），sandbox 只列出来、不跑。
const MANUAL: &[(&str, &str)] = &[(
    "P2 实网",
    "live_deepseek：先在当前终端设 SOUL_TEST_DEEPSEEK_KEY，再 cargo test -p soul-llm --test live_deepseek -- --ignored --nocapture",
)];

/// §7.2 的五条判据，加上 §8 各阶段点名的必过测试。`path` 为空表示还没写（到期前显示为推迟）。
const NAMED: &[Named] = &[
    n("判据① 装了不等于生效，要验身份", "sandbox::fresh_root_reports_effective_components", FFI, "fresh_root_reports_effective_components", 1),
    n("判据② 判据本身要先被验证", "doctor::every_check_has_good_and_bad_fixture", CORE, "doctor::tests::every_check_has_good_and_bad_fixture", 1),
    n("判据③ 工具不许编造", "plan::steps_derived_from_manifest", CORE, "ops::plan::tests::steps_derived_from_manifest", 1),
    n("判据③ 工具不许编造", "源码检查：不许硬编码零件名", CORE, "component_names_are_never_hand_written", 1),
    n("判据③ 工具不许编造", "源码检查器自身的坏样本", CORE, "checker_catches_known_bad_code", 1),
    n("判据③ 工具不许编造", "capabilities::why_from_probe", CORE, "capabilities::tests::why_from_probe", 4),
    n("判据④ 真正整体跑一次", "sandbox::boot_full_engine_and_doctor_deep_clean（主机，不含回合）", FFI, "boot_full_engine_and_doctor_deep_clean", 1),
    n("判据④ 真正整体跑一次", "模拟 LLM 跑一个不联网的回合（引擎 → soul-llm → 本机 SSE）", FFI, "mock_llm_turn_offline", 3),
    n("判据⑤ 负结论也要写下来", "doctor::failures_carry_evidence（evidence + diagnose）", CORE, "doctor::tests::failures_carry_evidence", 4),
    n("P1 必过", "atomic::kill_at_every_step_never_partial", CORE, "fsx::atomic::tests::kill_at_every_step_never_partial", 1),
    n("P1 必过", "applog::torn_tail_is_truncated_and_logged", CORE, "fsx::applog::tests::torn_tail_is_truncated_and_logged", 1),
    n("P1 必过", "ledger::gate_order_and_codes_match_repo", CORE, "ledger::tests::gate_order_and_codes_match_repo", 1),
    n("P1 必过", "ledger::hash_chain_detects_tamper", CORE, "ledger::tests::hash_chain_detects_tamper", 1),
    n("P1 必过", "ledger::segment_rollover_survives_kill", CORE, "ledger::tests::segment_rollover_survives_kill", 1),
    n("P1 必过", "ledger::legacy_fields_text_gaiyao_summary_read", CORE, "ledger::tests::legacy_fields_text_gaiyao_summary_read", 1),
    n("P1 必过", "ledger::ref_formats_match_v4", CORE, "ledger::tests::ref_formats_match_v4", 1),
    n("P1 必过", "ledger::promise_requires_human_signature", CORE, "ledger::tests::promise_requires_human_signature", 1),
    n("P1 必过", "ledger::redacted_before_persist_and_hashed_after", CORE, "ledger::tests::redacted_before_persist_and_hashed_after", 1),
    n("P1 必过", "ledger::seed_container_fact_idempotent", CORE, "ledger::tests::seed_container_fact_idempotent", 1),
    n("P1 必过", "ledger::import_batch_rules", CORE, "ledger::tests::import_batch_rules", 1),
    n("P1 必过", "ptr::roundtrip_and_reject_leading_zero", CORE, "ptr::tests::roundtrip_and_reject_leading_zero", 1),
    n("P1 必过", "ptr::ledger_ref_rejects_range_and_idx", CORE, "ptr::tests::ledger_ref_rejects_range_and_idx", 1),
    n("P1 必过", "bootstrap::idempotent_never_overwrites", CORE, "ops::bootstrap::tests::idempotent_never_overwrites", 1),
    n("P1 必过", "bootstrap::killed_midway_recovers", CORE, "ops::bootstrap::tests::killed_midway_recovers", 1),
    n("P1 必过", "layers::every_layer_declares_four_criteria", CORE, "layers::tests::every_layer_declares_four_criteria", 1),
    n("P1 必过", "authority::no_two_layers_share_authority", CORE, "authority::tests::no_two_layers_share_authority", 1),
    n("P1 必过", "authority::derived_rebuild_is_deterministic", CORE, "authority::tests::derived_rebuild_is_deterministic", 1),
    n("P1 必过", "manifest::v3_manifest_parses_and_required_slots_implemented", CORE, "manifest::tests::v3_manifest_parses_and_required_slots_implemented", 1),
    n("P1 必过", "session::actor_uuid_in_header（会话存储在 P3）", CORE, "session::store::tests::actor_uuid_in_header", 3),
    n("P2 必过", "SSE：\\r\\n、[DONE]、只含 usage 的块、reasoning_content", LLM, "sse::tests::crlf_reasoning_usage_only_chunk_and_done", 2),
    n("P2 必过", "SSE：UTF-8 字符切在两块之间", LLM, "sse::tests::utf8_split_across_chunks", 2),
    n("P2 必过", "SSE：tool_calls 按 index 拼接、坏参数保留为 __raw", LLM, "sse::tests::tool_calls_by_index_and_raw_args", 2),
    n("P2 必过", "请求体：stream_options.include_usage、prompt_cache_key、工具排序", LLM, "body::tests::stream_options_cache_key_and_tools", 2),
    n("P2 必过", "body::thinking_matrix_snapshots", LLM, "body::tests::thinking_matrix_snapshots", 2),
    n("P2 必过", "downgrade::targeted_max_two_rounds", LLM, "targeted_max_two_rounds", 2),
    n("P2 必过", "downgrade::deepseek_effort_special_case", LLM, "deepseek_effort_special_case", 2),
    n("P2 必过", "strict_template::remembered_per_base_model", LLM, "remembered_per_base_model", 2),
    n("P2 必过", "send_phase::before_send_retryable_after_send_unconfirmed", LLM, "before_send_retryable_after_send_unconfirmed", 2),
    n("P2 必过", "重试口径：4xx 只重试 429、5xx 重试、中止和未配置不重试", LLM, "retry_policy_and_preflight", 2),
    n("P2 必过", "providers::custom_validation_rules", LLM, "custom::tests::custom_validation_rules", 2),
    n("P2 必过", "probe::limits_and_key_source", LLM, "limits_and_key_source", 2),
    n("P2 必过", "probe::lan_allowed_metadata_blocked", LLM, "lan_allowed_metadata_blocked", 2),
    n("P2 必过", "本地 TLS：测试 CA 能连上，webpki-roots 拒绝测试 CA", LLM, "local_ca_accepted_webpki_rejects_test_ca", 2),
    n("P2 必过", "预设表防漂移", LLM, "presets::tests::presets_match_repo_source", 2),
    n("P2 必过", "免 key 规则", LLM, "profile::tests::keyless_rules", 2),
    n("P2 必过", "密钥不落明文、可用状态跟着 key 走", FFI, "api_key_never_lands_in_plaintext_and_readiness_follows", 2),
    n("P2 必过", "密钥失效后需要重新输入", FFI, "key_invalidation_needs_reentry", 2),
    // P3（v0.1 的 P3 必过 + v0.2 另加 + 使用者 2026-12-06 补充）
    n("P3 必过", "runtime_tail::never_persisted", CORE, "agent::run::tests::never_persisted", 3),
    n("P3 必过", "runtime_tail::envelope_spoof_neutralized", CORE, "agent::runtime_tail::tests::envelope_spoof_neutralized", 3),
    n("P3 必过", "agent::max_steps_and_repeat_fuse", CORE, "agent::run::tests::max_steps_and_repeat_fuse", 3),
    n("P3 必过", "agent::readonly_tools_run_in_parallel", CORE, "agent::run::tests::readonly_tools_run_in_parallel", 3),
    n("P3 必过", "tools::sandbox_rejects_dotdot_absolute_symlink", CORE, "tools::files::tests::sandbox_rejects_dotdot_absolute_symlink", 3),
    n("P3 必过", "agent::interrupted_turn_detected_never_auto_resent", CORE, "agent::run::tests::interrupted_turn_detected_never_auto_resent", 3),
    n("P3 必过", "tail::section_order_snapshot", CORE, "agent::tail::tests::section_order_snapshot", 3),
    n("P3 必过", "tail::providers_step1_only_with_timeout（并行、超时、16KB）", CORE, "agent::tail::tests::providers_step1_only_with_timeout", 3),
    n("P3 必过", "tail::providers_step1_only_with_timeout（只在第 1 步）", CORE, "agent::run::tests::providers_collected_on_step_one_only", 3),
    n("P3 必过", "budget::plugin_sections_never_trimmed", CORE, "agent::budget::tests::plugin_sections_never_trimmed", 3),
    n("P3 必过", "guard::explicit_levels_no_heuristic_misfire", CORE, "capability::tests::explicit_levels_no_heuristic_misfire", 3),
    n("P3 必过", "guard::ticket_consume_order", CORE, "capability::tests::ticket_consume_order", 3),
    n("P3 必过", "turn::interrupted_detection_skips_continuity_summary_event", CORE, "agent::turn::tests::interrupted_detection_skips_continuity_summary_event", 3),
    n("P3 必过", "turn::unconfirmed_never_auto_retried", CORE, "agent::run::tests::unconfirmed_never_auto_retried", 3),
    n("P3 必过", "turn::unconfirmed_never_auto_retried（经 FFI 与 soul-llm）", FFI, "unconfirmed_never_auto_retried_over_ffi", 3),
    n("P3 必过", "ffi::approval_roundtrip", FFI, "approval_roundtrip", 3),
    n("P3 必过", "ffi::attach_replays_pending_ask_and_approval", FFI, "attach_replays_pending_ask_and_approval", 3),
    n("P3 必过", "session::paging_never_decodes_base64", CORE, "session::store::tests::paging_never_decodes_base64", 3),
    // P4（v0.1 的 P4 必过 + v0.2 另加 + §6.1、§7.1 第 3 条、§7.3）
    n("P4 必过", "autonomy::defaults_and_order_match_repo", CORE, "autonomy::tests::defaults_and_order_match_repo", 4),
    n("P4 必过", "autonomy::idle_unknown_does_not_act", CORE, "autonomy::tests::idle_unknown_does_not_act", 4),
    n("P4 必过", "autonomy::utc_day_rollover_local_quiet_hours", CORE, "autonomy::tests::utc_day_rollover_local_quiet_hours", 4),
    n("P4 必过", "autonomy::record_run_only_on_delivery", CORE, "heartbeat::tests::record_run_only_on_delivery", 4),
    n("P4 必过", "autonomy::periodic_respects_deadline", CORE, "heartbeat::tests::periodic_respects_deadline", 4),
    n("P4 必过", "lead_target::exactly_one_match_else_refuse", CORE, "autonomy::tests::lead_target_exactly_one_match_else_refuse", 4),
    n("P4 必过", "charter::block_writes_receipt_and_advances_cursor", CORE, "events::tests::block_writes_receipt_and_advances_cursor", 4),
    n("P4 必过", "charter::no_llm_means_ask", CORE, "events::charter::tests::no_llm_means_ask", 4),
    n("P4 必过", "events::envelopes_authority_events_derived", CORE, "events::tests::envelopes_authority_events_derived", 4),
    n("P4 必过", "continuity::limits_and_render_into_user_message", CORE, "continuity::tests::limits_and_render_into_user_message", 4),
    n("P4 必过", "continuity::frame_before_disarm_survives_kill", CORE, "continuity::tests::frame_before_disarm_survives_kill", 4),
    n("P4 必过", "ngram::incremental_equals_full_rebuild", CORE, "echo::ngram::tests::incremental_equals_full_rebuild", 4),
    n("P4 必过", "ngram::kill_during_update_recovers", CORE, "echo::ngram::tests::kill_during_update_recovers", 4),
    n("P4 必过", "ngram::shard_delete_rebuild_identical", CORE, "echo::ngram::tests::shard_delete_rebuild_identical", 4),
    n("P4 必过", "ngram::base64_frames_not_indexed", CORE, "echo::ngram::tests::base64_frames_not_indexed", 4),
    n("P4 必过", "ngram::search_returns_ptrs_resolvable", CORE, "echo::ngram::tests::search_returns_ptrs_resolvable", 4),
    n("P4 必过", "self_asm::over_12288_is_error_not_truncated", CORE, "echo::self_asm::tests::over_12288_is_error_not_truncated", 4),
    n("P4 必过", "heartbeat::three_day_gap_runs_once", CORE, "heartbeat::tests::three_day_gap_runs_once", 4),
    n("P4 必过", "heartbeat::killed_at_s3_resumes_from_s3", CORE, "heartbeat::tests::killed_at_s3_resumes_from_s3", 4),
    n("P4 必过", "heartbeat::clock_rollback_runs_cheap_only", CORE, "heartbeat::tests::clock_rollback_runs_cheap_only", 4),
    n("P4 必过", "heartbeat::rapid_foreground_toggle_debounced", CORE, "heartbeat::tests::rapid_foreground_toggle_debounced", 4),
    n("P4 必过", "lead_relay::v3_line_format_compat", CORE, "events::tests::v3_line_format_compat", 4),
    n("P4 必过", "lead_relay::half_line_left_for_next_read", CORE, "events::tests::half_line_left_for_next_read", 4),
    n("P4 必过", "doctor::report_json_shape", CORE, "doctor::tests::report_json_shape", 4),
    n("P4 必过", "心跳、收件箱、自主经 FFI 整体跑一次", FFI, "heartbeat_runs_s1_to_s7_and_feeds_inbox", 4),
    n("P4 必过", "S8 只在用户真的离开时动（经 FFI 与 soul-llm）", FFI, "autonomy_acts_only_when_user_really_away", 4),
    // P5（v0.1 的 P5 必过 + v0.2 另加；Compose UI 测试在设备上跑，见 connectedDebugAndroidTest 的 UiFlowTest）
    n("P5 必过", "export::never_contains_secrets（config/ 不出包、配置的 key 原文全文扫描）", CORE, "export::tests::never_contains_secrets", 5),
    n("P5 必过", "export：长路径走 PAX 头、校验和正确", CORE, "export::tests::tar_header_long_path_and_checksum", 5),
    n("P5 必过", "导出拦截经 FFI：已配置 key 的原文出现在帧里就整个拦下", FFI, "export_blocks_configured_key_plaintext", 5),
    n("P5 必过", "会话归档 / 恢复 / 删除（Busy 保护）与图片原图经 FFI", FFI, "archive_restore_delete_with_busy_and_images", 5),
    n("P5 必过", "图片：张数、单张与合计大小、文件头", CORE, "session::images::tests::limits_and_magic_checked", 5),
    n("P5 必过", "首启：只填注释外的占位符，填完判定处不再报", CORE, "placeholder::tests::fill_replaces_outside_comments_only_and_matches_finder", 5),
    // 带门牌的压缩（echo-compactor）没做：依赖它的两项推迟（见 DESIGN.md §0.3「P4 实测后的修正」）
    n("推迟", "doctor::doorsign_good_bad_degraded（依赖压缩检查点）", CORE, LATER, 6),
];

/// soul-core 的 `BUILD_PHASE`（这个构建要交付的阶段），从源码里读，不在这里另写一份。
fn build_phase() -> R<u8> {
    let path = mobile_root().join("crates").join("soul-core").join("src").join("components.rs");
    let text = fs::read_to_string(&path).map_err(|e| format!("读不到 {}：{e}", path.display()))?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("pub const BUILD_PHASE: Phase = Phase::P"))
        .and_then(|rest| rest.trim_end_matches(';').parse().ok())
        .ok_or_else(|| "components.rs 里找不到 BUILD_PHASE".to_string())
}

fn sandbox() -> R {
    let phase = build_phase()?;
    let runs: [(&str, &[&str]); 3] = [
        (CORE, &["test", "-p", "soul-core", "--features", "failpoints sandbox-tests"]),
        (LLM, &["test", "-p", "soul-llm"]),
        (FFI, &["test", "-p", "soul-ffi", "--features", "sandbox-tests"]),
    ];
    // (crate, 测试路径) → 结果
    let mut results: Vec<(&str, String, String)> = Vec::new();
    let mut failed_runs = Vec::new();
    for (krate, args) in runs {
        println!("== cargo {}", args.join(" "));
        let out = cargo().args(args).output().map_err(|e| format!("启动 cargo test 失败：{e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            if let Some(rest) = line.strip_prefix("test ")
                && let Some((path, outcome)) = rest.split_once(" ... ")
            {
                results.push((krate, path.to_string(), outcome.trim().to_string()));
            }
            if line.starts_with("test result:") || line.contains("panicked at") {
                println!("   {line}");
            }
        }
        if !out.status.success() {
            eprintln!("{}", String::from_utf8_lossy(&out.stderr));
            failed_runs.push(krate);
        }
    }

    println!("\n设计点名的测试（当前构建：P{phase}）");
    let mut problems = Vec::new();
    let mut group = "";
    for t in NAMED {
        if t.group != group {
            group = t.group;
            println!("  {group}");
        }
        let found = results.iter().find(|(k, p, _)| *k == t.krate && p == t.path).map(|(_, _, o)| o.as_str());
        let status = match (t.path.is_empty(), found) {
            (true, _) if t.due > phase => format!("推迟到 P{}", t.due),
            (true, _) => {
                problems.push(format!("{} 到期（P{}）但还没写", t.design, t.due));
                "缺失".to_string()
            }
            (false, Some("ok")) => "通过".to_string(),
            (false, Some(other)) => {
                problems.push(format!("{}：{other}", t.design));
                other.to_string()
            }
            (false, None) => {
                problems.push(format!("{} 没有跑到（{} 里找不到 {}）", t.design, t.krate, t.path));
                "没跑到".to_string()
            }
        };
        println!("    {status:<10} {}", t.design);
    }
    for (group, how) in MANUAL {
        println!("  {group}\n    {:<10} {how}", "手动");
    }
    let total = results.len();
    let passed = results.iter().filter(|(_, _, o)| o == "ok").count();
    let ignored = results.iter().filter(|(_, _, o)| o.starts_with("ignored")).count();
    println!("\n{} 套测试共 {total} 条，通过 {passed} 条，跳过（手动）{ignored} 条", runs.len());
    if passed + ignored != total {
        problems.push(format!("有 {} 条测试没有通过", total - passed - ignored));
    }
    for k in failed_runs {
        problems.push(format!("{k} 的 cargo test 没有全部通过"));
    }
    if problems.is_empty() {
        println!("sandbox 通过");
        Ok(())
    } else {
        Err(format!("sandbox 未通过：\n  {}", problems.join("\n  ")))
    }
}

// —— check-16k ——

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn readelf(cfg: &Cfg) -> R<PathBuf> {
    let prebuilt = ndk_dir(cfg)?.join("toolchains").join("llvm").join("prebuilt");
    let host = fs::read_dir(&prebuilt)
        .map_err(|e| format!("读不到 {}：{e}", prebuilt.display()))?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
        .ok_or("NDK 里没有 llvm 预编译工具链")?;
    for name in ["llvm-readelf.exe", "llvm-readelf"] {
        let p = host.join("bin").join(name);
        if p.is_file() {
            return Ok(p);
        }
    }
    Err("NDK 里找不到 llvm-readelf".into())
}

fn check_16k(apk: bool) -> R {
    let cfg = read_cfg()?;
    let readelf = readelf(&cfg)?;
    let root = if apk {
        mobile_root().join("android").join("app").join("build").join("intermediates")
    } else {
        jni_libs_dir()
    };
    let mut libs = Vec::new();
    collect_files(&root, "so", &mut libs);
    libs.sort();
    libs.dedup();
    if libs.is_empty() {
        return Err(format!(
            "在 {} 下没找到 .so（{}）",
            root.display(),
            if apk { "先跑 gradlew assemble" } else { "先跑 cargo xtask android" }
        ));
    }
    let mut bad = Vec::new();
    for lib in &libs {
        let out = capture(Command::new(&readelf).args(["-lW"]).arg(lib))?;
        let aligns: Vec<u64> = out
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("LOAD"))
            .filter_map(|l| l.split_whitespace().last())
            .filter_map(|a| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok())
            .collect();
        let min = aligns.iter().copied().min().unwrap_or(0);
        let shown = lib.strip_prefix(mobile_root()).unwrap_or(lib).display().to_string();
        println!("{:<8} 最小 LOAD 对齐 0x{min:x}  {shown}", if min >= 0x4000 { "OK" } else { "不达标" });
        if min < 0x4000 {
            bad.push(shown);
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(format!("这些 .so 不是 16KB 对齐：{bad:?}")) }
}
