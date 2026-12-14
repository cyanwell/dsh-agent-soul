//! cargo xtask —— 构建编排（DESIGN.md v0.2 §4.5）。只用 std。
//!
//!   cargo xtask gate                       禁用依赖检查、cc 白名单、_ref 不进仓库
//!   cargo xtask android [--profile P]      gate → cargo ndk 编两个 ABI → 生成 Kotlin 绑定 → 16KB 检查
//!   cargo xtask bindings                   只重新生成 Kotlin 绑定
//!   cargo xtask check-16k [--apk]          检查 .so 的 LOAD 段对齐 ≥ 0x4000（--apk 查打包后的全部 .so）
//!   cargo xtask sandbox                    主机上的 SANDBOX 判据测试全套（§7.2），并逐条核对设计点名的必过测试
//!   cargo xtask kill-test [--rounds N]     真机：压力写账本时 am force-stop 杀进程，重启后体检 mo 必须是 ok（要先装 debug 包）
//!   cargo xtask ios [--profile P]          只在 macOS：gate → 编 3 个 iOS 目标的静态库 → 模拟器两片 lipo 合并 →
//!                                          生成 Swift 绑定 → XCFramework 放进 ios/SoulCore/Artifacts，soul_ffi.swift 放进 Generated/
//!   cargo xtask ohos [--profile P]         鸿蒙 NEXT：要 OHOS_NDK_HOME。两个 ABI 编内核和 N-API 适配层 → 生成 ArkTS 包
//!                                          → .so 剥离后放进 harmony/SoulCore/libs/<abi>/（见 ohos.rs）
//!   cargo xtask ohos-host-test             不要鸿蒙 SDK：适配层编成 Node 插件，在 Node 里跑 ArkTS 绑定的往返用例
//!   cargo xtask ohos-hap [--release]       要 OHOS_NDK_HOME 与 HVIGOR_HOME：hvigor 编未签名 HAP（先跑 ohos）
//!
//! 不修改系统环境变量：NDK 路径只传给子进程。SDK 位置按顺序取
//! android/local.properties 的 sdk.dir → ANDROID_HOME / ANDROID_SDK_ROOT → %LOCALAPPDATA%\Android\Sdk。

mod ohos;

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
        Some("kill-test") => kill_test(&args[1..]),
        Some("ios") => ios(&args[1..]),
        Some("ohos") => ohos::ohos(&args[1..]),
        Some("ohos-host-test") => ohos::ohos_host_test(),
        Some("ohos-hap") => ohos::ohos_hap(&args[1..]),
        _ => {
            eprintln!(
                "用法：cargo xtask <gate | android [--profile release|debug] | bindings | check-16k [--apk] | sandbox | kill-test [--rounds N] [--serial S] [--seed N] | ios [--profile release|debug] | ohos [--profile release|debug] | ohos-host-test | ohos-hap [--release]>"
            );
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

/// mobile/ 目录。先取运行时的 `CARGO_MANIFEST_DIR`（`cargo xtask` 即 `cargo run -p xtask`，cargo 会把当前工作区里
/// xtask 的清单目录传进来），取不到才退回编译时写进二进制的路径。
///
/// 只用编译时的值会出错：几个工作树共用一个 `CARGO_TARGET_DIR`（鸿蒙要 ASCII 路径的 target，ohos-env.ps1 设的是共享的
/// `<共享目录>\ohos-target`）时，cargo 会直接复用别的工作树编出来的 xtask。那个二进制里写死的是别的工作树的路径，
/// 结果整个 ohos / ohos-hap 都跑在别的工作树上（12-10 打 0.3.0 时，鸿蒙包就因此编成了旧树的 FFI 16 版本）。
fn mobile_root() -> PathBuf {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    manifest.parent().expect("xtask 在 mobile/ 下").to_path_buf()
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

// —— ios ——

/// 真机 arm64、模拟器 arm64（Apple 芯片的 Mac）、模拟器 x86_64（Intel 的 Mac）。
const IOS_DEVICE: &str = "aarch64-apple-ios";
const IOS_SIMS: &[&str] = &["aarch64-apple-ios-sim", "x86_64-apple-ios"];

fn ios_soulcore_dir() -> PathBuf {
    mobile_root().join("ios").join("SoulCore")
}

fn cargo_target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| mobile_root().join("target"))
}

/// 只在 macOS 上跑：要 Xcode 的 lipo 和 xcodebuild。Windows 上的 iOS 构建与测试交给 CI（GitHub Actions macOS 运行器）。
fn ios(args: &[String]) -> R {
    if !cfg!(target_os = "macos") {
        return Err("xtask ios 只能在 macOS 上跑（要 Xcode 的 lipo 和 xcodebuild）；Windows 上请走 CI".into());
    }
    let profile = args
        .iter()
        .position(|a| a == "--profile")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "release".into());
    gate()?;
    let rev = git_rev();
    // 和安卓一样把本机路径映射成中性路径；iOS 不需要 16KB 对齐参数
    let remaps: Vec<String> = target_rustflags().into_iter().skip(2).collect();
    let cflags = target_cflags();
    for t in std::iter::once(IOS_DEVICE).chain(IOS_SIMS.iter().copied()) {
        let mut cmd = cargo();
        cmd.env("SOUL_GIT_REV", &rev)
            .env("CARGO_ENCODED_RUSTFLAGS", remaps.join("\u{1f}"))
            .env(format!("CFLAGS_{}", t.replace('-', "_")), &cflags)
            .args(["build", "-p", "soul-ffi", "--lib", "--target", t]);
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
    }
    // cargo 的产物目录名就是 profile 名（release / debug / 自定义）
    let prof_dir = profile.as_str();
    let lib = |t: &str| cargo_target_dir().join(t).join(prof_dir).join("libsoul_ffi.a");
    for t in std::iter::once(IOS_DEVICE).chain(IOS_SIMS.iter().copied()) {
        if !lib(t).is_file() {
            return Err(format!("没有产出 {}", lib(t).display()));
        }
    }

    let work = cargo_target_dir().join("ios-xcframework-work");
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| format!("清理 {} 失败：{e}", work.display()))?;
    }
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;

    // 模拟器两片合成一个通用静态库（XCFramework 每个平台只能有一个库）
    let sim = work.join("libsoul_ffi_sim.a");
    let mut lipo = Command::new("lipo");
    lipo.arg("-create");
    for t in IOS_SIMS {
        lipo.arg(lib(t));
    }
    run(lipo.arg("-output").arg(&sim))?;

    // Swift 绑定：从这次构建的真机静态库里读元数据，保证 .a 和 .swift 出自同一次构建（checksum 才对得上）
    let swift_out = work.join("swift");
    run(cargo()
        .args(["run", "--quiet", "-p", "uniffi-bindgen", "--", "generate", "--library"])
        .arg(lib(IOS_DEVICE))
        .args(["--language", "swift", "--no-format", "--out-dir"])
        .arg(&swift_out))?;
    let headers = work.join("Headers");
    fs::create_dir_all(&headers).map_err(|e| e.to_string())?;
    copy_file(&swift_out.join("soul_ffiFFI.h"), &headers.join("soul_ffiFFI.h"))?;
    // Clang 模块名必须是 soul_ffiFFI（soul_ffi.swift 里 `import soul_ffiFFI`），XCFramework 里要叫 module.modulemap
    copy_file(&swift_out.join("soul_ffiFFI.modulemap"), &headers.join("module.modulemap"))?;

    let xcf = ios_soulcore_dir().join("Artifacts").join("SoulFFI.xcframework");
    if xcf.exists() {
        fs::remove_dir_all(&xcf).map_err(|e| format!("清理旧 XCFramework 失败：{e}"))?;
    }
    fs::create_dir_all(xcf.parent().expect("Artifacts 目录")).map_err(|e| e.to_string())?;
    run(Command::new("xcodebuild")
        .args(["-create-xcframework", "-library"])
        .arg(lib(IOS_DEVICE))
        .arg("-headers")
        .arg(&headers)
        .arg("-library")
        .arg(&sim)
        .arg("-headers")
        .arg(&headers)
        .arg("-output")
        .arg(&xcf))?;

    let gen_dir = ios_soulcore_dir().join("Sources").join("SoulCore").join("Generated");
    if gen_dir.exists() {
        fs::remove_dir_all(&gen_dir).map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(&gen_dir).map_err(|e| e.to_string())?;
    copy_file(&swift_out.join("soul_ffi.swift"), &gen_dir.join("soul_ffi.swift"))?;
    println!("已生成：{}", xcf.strip_prefix(mobile_root()).unwrap_or(&xcf).display());
    println!("已生成：{}", gen_dir.join("soul_ffi.swift").strip_prefix(mobile_root()).unwrap_or(&gen_dir).display());
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> R {
    fs::copy(from, to).map(|_| ()).map_err(|e| format!("复制 {} → {} 失败：{e}", from.display(), to.display()))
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
    // 2026-12-06 晚补：账本展示名、会话索引的读写竞争
    n("P5 补充", "账本展示名只是叫法（门牌、目录、体检 id 不变；首启和设置可改；下一个回合就生效）", FFI, "ledger_display_name_is_presentation_only", 5),
    n("P5 补充", "读方等写方写完帧和索引行再判断（确定性复现旧的重复索引行）", CORE, "session::store::tests::reader_waits_for_writer_between_frame_and_index_line", 5),
    n("P5 补充", "重复或缺失的索引行会自愈", CORE, "session::store::tests::duplicate_or_missing_index_lines_self_heal", 5),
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

// —— kill-test（DESIGN.md v0.2 §7.3 真机部分、§8 P6）——

const APP_ID: &str = "dev.agentsoul.mobile";
/// 只在 debug 构建里的设备端入口（app/src/debug），由 android.permission.DUMP 保护，只有 adb shell 发得进去。
const KILL_RECEIVER: &str = "dev.agentsoul.mobile/.debug.KillTestReceiver";

struct Adb {
    exe: PathBuf,
    serial: Option<String>,
}

impl Adb {
    fn find(serial: Option<String>) -> R<Adb> {
        let exe = sdk_dir()?.join("platform-tools").join(if cfg!(windows) { "adb.exe" } else { "adb" });
        if exe.is_file() { Ok(Adb { exe, serial }) } else { Err(format!("找不到 adb（应在 {}）", exe.display())) }
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(&self.exe);
        if let Some(s) = &self.serial {
            c.args(["-s", s]);
        }
        c
    }

    fn shell(&self, args: &[&str]) -> R<String> {
        capture(self.cmd().arg("shell").args(args))
    }
}

/// `am broadcast` 打印的 `Broadcast completed: result=1, data="…"` 里的 data。接收方进程被杀时没有 data。
fn broadcast_data(out: &str) -> Option<String> {
    let start = out.find("data=\"")? + 6;
    let end = start + out[start..].rfind('"')?;
    Some(out[start..end].to_string())
}

/// 从 `k=v k=v` 里取一个键。
fn field<'a>(data: &'a str, key: &str) -> Option<&'a str> {
    data.split_whitespace().find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

struct DeviceDoctor {
    mo: String,
    overall: String,
    rows: u64,
    errors: String,
}

fn device_doctor(adb: &Adb, deep: bool) -> R<DeviceDoctor> {
    let mut args = vec!["am", "broadcast", "--include-stopped-packages", "-n", KILL_RECEIVER, "--es", "op", "doctor"];
    if deep {
        args.extend(["--ez", "deep", "true"]);
    }
    let out = adb.shell(&args)?;
    let data = broadcast_data(&out).ok_or_else(|| format!("体检广播没有回报（装的是 debug 包吗？）：{}", out.trim()))?;
    if let Some(e) = field(&data, "error") {
        return Err(format!("体检广播出错：{e}"));
    }
    Ok(DeviceDoctor {
        mo: field(&data, "mo").unwrap_or("?").to_string(),
        overall: field(&data, "overall").unwrap_or("?").to_string(),
        rows: field(&data, "rows").and_then(|v| v.parse().ok()).ok_or_else(|| format!("回报里没有账本行数：{data}"))?,
        errors: field(&data, "errors").unwrap_or("").to_string(),
    })
}

/// 冷启动主界面，返回 `am start -W` 的 TotalTime（毫秒）。
fn device_start(adb: &Adb) -> R<Option<u64>> {
    let out = adb.shell(&["am", "start", "-W", "-n", &format!("{APP_ID}/.MainActivity")])?;
    Ok(out.lines().find_map(|l| l.trim().strip_prefix("TotalTime:")).and_then(|v| v.trim().parse().ok()))
}

/// 设备自己掉线或系统服务（system_server）重启时 adb 和 am 给的话。
/// MuMu 每拉起一次 Activity 新建一块虚拟屏、各注册一个方向传感器监听，累计超过 128 个时 system_server 会崩。
fn device_down(msg: &str) -> bool {
    ["Can't find service", "device offline", "no devices/emulators found", "device not found", "DeadSystemException", "error: closed"]
        .iter()
        .any(|p| msg.contains(p))
}

/// 等设备回来：adb 连得上、开机完成、activity 服务在。最多等 3 分钟。
fn wait_device(adb: &Adb) -> R {
    for _ in 0..90 {
        if let Some(s) = adb.serial.as_deref().filter(|s| s.contains(':')) {
            let _ = capture(Command::new(&adb.exe).args(["connect", s]));
        }
        let booted = adb.shell(&["getprop", "sys.boot_completed"]).unwrap_or_default();
        let svc = adb.shell(&["service", "check", "activity"]).unwrap_or_default();
        if booted.trim() == "1" && svc.contains(": found") {
            std::thread::sleep(std::time::Duration::from_secs(3));
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Err("设备 3 分钟内没有恢复".into())
}

/// 重启 App 并体检；设备或系统服务掉线时等它回来，再把这一轮的重启和体检重做一遍（不跳过）。
fn restart_and_check(adb: &Adb, cold: &mut Vec<u64>, outages: &mut u32) -> R<DeviceDoctor> {
    let once = |cold: &mut Vec<u64>| -> R<DeviceDoctor> {
        if let Some(ms) = device_start(adb)? {
            cold.push(ms);
        }
        device_doctor(adb, false)
    };
    match once(cold) {
        Err(e) if device_down(&e) => {
            *outages += 1;
            println!("      设备或系统服务掉线（{}），等它回来，重做这一轮的重启和体检", e.lines().next().unwrap_or(""));
            wait_device(adb)?;
            adb.shell(&["am", "force-stop", APP_ID])?;
            once(cold)
        }
        r => r,
    }
}

/// 确定性的小伪随机（xorshift），只用来挑杀进程的时机；同一个种子可以复现同一串时机。
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
}

/// 压力写账本的同时 `am force-stop` 杀进程，重启后体检的 `mo` 项必须是 ok，已提交的行一行不少。
/// 每 5 轮另在冷启动途中（引擎打开、首装补齐、冷启动心跳）再杀一次。
fn kill_test(args: &[String]) -> R {
    use std::process::Stdio;
    use std::time::Duration;

    let mut rounds = 50u32;
    let mut serial = std::env::var("ANDROID_SERIAL").ok().filter(|s| !s.is_empty());
    let mut seed = 0x5eed_2026_1206_u64;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--rounds" => {
                rounds = it.next().and_then(|v| v.parse().ok()).filter(|n| (1..=1000).contains(n)).ok_or("--rounds 要 1–1000 的整数")?;
            }
            "--serial" => serial = Some(it.next().ok_or("--serial 后面要设备号")?.clone()),
            "--seed" => seed = it.next().and_then(|v| v.parse().ok()).ok_or("--seed 要整数")?,
            other => return Err(format!("kill-test 不认识的参数：{other}")),
        }
    }
    let adb = Adb::find(serial)?;
    if !adb.shell(&["pm", "path", APP_ID])?.contains("package:") {
        return Err(format!("设备上没有装 {APP_ID}：先跑 gradlew :app:installDebug"));
    }
    adb.shell(&["am", "force-stop", APP_ID])?;
    device_start(&adb)?;
    let base = device_doctor(&adb, false)?;
    println!("基线：账本 {} 行，mo={}，整体 {}（种子 {seed}）", base.rows, base.mo, base.overall);
    if base.mo != "ok" {
        return Err(format!("开始之前 mo 就不是 ok：{}", base.mo));
    }

    let mut rng = Rng(seed | 1);
    let mut prev = base.rows;
    let mut count = 400u32;
    let (mut mid_write, mut before_write, mut finished, mut startup_kills, mut outages) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut cold: Vec<u64> = Vec::new();
    let mut problems: Vec<String> = Vec::new();
    for i in 1..=rounds {
        // 1. 压力写（不等它返回），随机等一会儿就杀
        let count_s = count.to_string();
        let child = adb
            .cmd()
            .args(["shell", "am", "broadcast", "-n", KILL_RECEIVER, "--es", "op", "stress", "--ei", "count", &count_s])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("启动 adb 失败：{e}"))?;
        let delay = rng.range(80, 1500);
        std::thread::sleep(Duration::from_millis(delay));
        adb.shell(&["am", "force-stop", APP_ID])?;
        let out = child.wait_with_output().map_err(|e| format!("等 adb 返回失败：{e}"))?;
        let done = broadcast_data(&String::from_utf8_lossy(&out.stdout)).is_some_and(|d| d.starts_with("written="));

        // 2. 每 5 轮在冷启动途中再杀一次
        if i % 5 == 0 {
            let mut c = adb
                .cmd()
                .args(["shell", "am", "start", "-n", &format!("{APP_ID}/.MainActivity")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("启动 adb 失败：{e}"))?;
            std::thread::sleep(Duration::from_millis(rng.range(0, 400)));
            adb.shell(&["am", "force-stop", APP_ID])?;
            let _ = c.wait();
            startup_kills += 1;
        }

        // 3. 重启，体检
        let d = match restart_and_check(&adb, &mut cold, &mut outages) {
            Ok(d) => d,
            Err(e) => {
                println!("第 {i:>3}/{rounds} 轮  重启后体检失败：{e}");
                problems.push(format!("第 {i} 轮重启后体检失败：{e}"));
                continue;
            }
        };
        let grew = d.rows.saturating_sub(prev);
        let kind = if done {
            finished += 1;
            // 写完了才杀，下一轮多写一些，让杀进程落在写的途中
            count = (count * 2).min(20_000);
            "写完才杀"
        } else if grew > 0 {
            mid_write += 1;
            "写到一半"
        } else {
            before_write += 1;
            "还没开写"
        };
        let errs = if d.errors.is_empty() { String::new() } else { format!("  error 项：{}", d.errors) };
        println!("第 {i:>3}/{rounds} 轮  {delay:>4}ms 后杀（{kind}）  账本 {prev} → {}（+{grew}）  mo={}  整体 {}{errs}", d.rows, d.mo, d.overall);
        if d.mo != "ok" {
            problems.push(format!("第 {i} 轮：mo={}", d.mo));
        }
        if d.rows < prev {
            problems.push(format!("第 {i} 轮：账本从 {prev} 行变成 {} 行（已提交的行丢了）", d.rows));
        }
        if !d.errors.is_empty() {
            problems.push(format!("第 {i} 轮：体检报 error 的项 {}", d.errors));
        }
        prev = d.rows.max(prev);
    }

    // 4. 收尾：深检一次
    let deep = device_doctor(&adb, true)?;
    println!("\n收尾深检：mo={}，整体 {}，账本 {} 行{}", deep.mo, deep.overall, deep.rows, if deep.errors.is_empty() { String::new() } else { format!("，error 项 {}", deep.errors) });
    if deep.mo != "ok" {
        problems.push(format!("收尾深检 mo={}", deep.mo));
    }
    if !deep.errors.is_empty() {
        problems.push(format!("收尾深检报 error 的项 {}", deep.errors));
    }
    cold.sort_unstable();
    let cold_s = if cold.is_empty() {
        "没有拿到".to_string()
    } else {
        format!("最快 {}ms、中位 {}ms、最慢 {}ms（{} 次）", cold[0], cold[cold.len() / 2], cold[cold.len() - 1], cold.len())
    };
    println!(
        "{rounds} 轮：写到一半被杀 {mid_write}，开写前被杀 {before_write}，写完才杀 {finished}；冷启动途中另杀 {startup_kills} 次；账本 {} → {} 行\n冷启动（debug 包，杀后重启）：{cold_s}",
        base.rows, deep.rows
    );
    if outages > 0 {
        println!("期间设备或系统服务掉线 {outages} 次（不是 App 的问题），每次都等它回来后把那一轮的重启和体检重做了");
    }
    if problems.is_empty() {
        println!("kill-test 通过");
        Ok(())
    } else {
        Err(format!("kill-test 有 {} 个问题：\n  {}", problems.len(), problems.join("\n  ")))
    }
}
