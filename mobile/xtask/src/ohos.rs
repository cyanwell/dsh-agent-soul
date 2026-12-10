//! 鸿蒙 NEXT（OpenHarmony API 12+）：`cargo xtask ohos` 与 `cargo xtask ohos-host-test`。只用 std。
//!
//! ohos：
//!   - 环境变量 OHOS_NDK_HOME 指向 OpenHarmony SDK 的某个 API 目录（里面有 native/），例如 `.../sdk/12`。
//!     只传给子进程，不改系统环境变量。
//!   - 仓库路径含非 ASCII 字符时，CARGO_TARGET_DIR 必须是纯 ASCII 路径：ld.lld 打不开中文路径下的 .o。
//!   - 步骤：gate → 两个 ABI 编 libsoul_ffi.so → 用 tools/uniffi-bindgen-arkts 生成 ArkTS 包到 harmony/SoulCore
//!     （生成物，不提交）→ 两个 ABI 编 N-API 适配层 libsoul_ffi_napi.so → 剥离后放进 harmony/SoulCore/libs/<abi>/，
//!     并检查没有本机路径。
//!
//! ohos-host-test（不需要鸿蒙 SDK）：
//!   - 在主机上编 soul-ffi 动态库，从它生成 ArkTS 包；
//!   - 把适配层编成 Node 插件（.node），ArkTS 用 tsc 转成 JS；
//!   - 在 Node 里跑 harmony/host-test/roundtrip.cjs，也就是 FfiRoundTripTest 的同一套用例。
//!     Node 实现了同一套 N-API，所以验证的是绑定层本身。
//!   - napi-derive-ohos 的模块初始化在静态构造里直接调 napi_module_register。鸿蒙上这样没问题，
//!     但 Windows 的 Node 上这时 N-API 符号还没载入，一调就崩。所以主机验证时从 cargo 缓存解出这个 crate，
//!     把那段构造限定为 target_env = "ohos"，用 [patch.crates-io] 接上。鸿蒙构建不受影响。

use super::*;

struct OhosTarget {
    rust: &'static str,
    clang: &'static str,
    abi: &'static str,
}

const OHOS_TARGETS: &[OhosTarget] = &[
    OhosTarget { rust: "aarch64-unknown-linux-ohos", clang: "aarch64-linux-ohos", abi: "arm64-v8a" },
    OhosTarget { rust: "x86_64-unknown-linux-ohos", clang: "x86_64-linux-ohos", abi: "x86_64" },
];

const PACKAGE_NAME: &str = "@agentsoul/soulcore";
const MODULE_NAME: &str = "soul_ffi_napi";

fn harmony_dir() -> PathBuf {
    mobile_root().join("harmony")
}

fn exe(dir: &Path, name: &str) -> PathBuf {
    let with_exe = dir.join(format!("{name}.exe"));
    if with_exe.is_file() { with_exe } else { dir.join(name) }
}

fn profile_of(args: &[String]) -> String {
    args.iter()
        .position(|a| a == "--profile")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "release".into())
}

fn add_profile(cmd: &mut Command, profile: &str) {
    match profile {
        "release" => {
            cmd.arg("--release");
        }
        "debug" => {}
        other => {
            cmd.args(["--profile", other]);
        }
    }
}

/// OHOS_NDK_HOME → 带 llvm/bin 与 sysroot 的 native 目录。
fn ohos_native_dir() -> R<PathBuf> {
    let home = std::env::var_os("OHOS_NDK_HOME")
        .map(PathBuf::from)
        .ok_or("没有设置 OHOS_NDK_HOME：要指向 OpenHarmony SDK 的 API 目录（里面有 native/），例如 .../sdk/12")?;
    for cand in [home.join("native"), home.clone()] {
        if cand.join("llvm").join("bin").is_dir() && cand.join("sysroot").is_dir() {
            if cand.display().to_string().contains(char::is_whitespace) {
                return Err(format!("OHOS NDK 路径不能有空格（cc 按空白切分 CFLAGS）：{}", cand.display()));
            }
            return Ok(cand);
        }
    }
    Err(format!("{} 下面找不到 native/llvm/bin 和 native/sysroot", home.display()))
}

fn require_ascii_target_dir() -> R {
    let dir = cargo_target_dir();
    if dir.display().to_string().is_ascii() {
        Ok(())
    } else {
        Err(format!(
            "构建目录 {} 含非 ASCII 字符，链接器打不开里面的 .o；请把 CARGO_TARGET_DIR 设成纯 ASCII 路径",
            dir.display()
        ))
    }
}

/// 给一次 cargo 调用配好某个鸿蒙目标的 clang、sysroot、路径映射。只作用于这一个子进程。
fn ohos_env(cmd: &mut Command, native: &Path, t: &OhosTarget) {
    let llvm = native.join("llvm").join("bin");
    let sysroot = native.join("sysroot");
    let clang = exe(&llvm, "clang");
    let base = format!("--target={} --sysroot={} -D__MUSL__", t.clang, sysroot.display());
    let mut rustflags: Vec<String> = Vec::new();
    for a in base.split(' ') {
        rustflags.push("-C".into());
        rustflags.push(format!("link-arg={a}"));
    }
    // 只要路径映射；安卓的 16KB 对齐参数（前两项）鸿蒙用不着
    rustflags.extend(target_rustflags().into_iter().skip(2));
    let under = t.rust.replace('-', "_");
    let cflags = format!("{base} {}", target_cflags());
    cmd.env(format!("CARGO_TARGET_{}_LINKER", under.to_uppercase()), &clang)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags.join("\u{1f}"))
        .env(format!("CC_{under}"), &clang)
        .env(format!("CXX_{under}"), exe(&llvm, "clang++"))
        .env(format!("AR_{under}"), exe(&llvm, "llvm-ar"))
        .env(format!("CFLAGS_{under}"), &cflags)
        .env(format!("CXXFLAGS_{under}"), &cflags)
        .env("SOUL_GIT_REV", git_rev());
}

/// 用仓库里的 tools/uniffi-bindgen-arkts（已升到 uniffi 0.33）从一个 UniFFI 动态库生成 ArkTS 包。
fn generate_arkts(lib: &Path, out: &Path) -> R {
    if out.exists() {
        fs::remove_dir_all(out).map_err(|e| format!("清理 {} 失败：{e}", out.display()))?;
    }
    let generator = mobile_root().join("tools").join("uniffi-bindgen-arkts").join("Cargo.toml");
    // 生成器是独立工作区：不给 --target-dir 的话会在 tools/ 下面另建 target/（那里不许进 git）
    run(cargo()
        .args(["run", "--quiet", "--release", "--target-dir"])
        .arg(cargo_target_dir())
        .arg("--manifest-path")
        .arg(&generator)
        .args(["--", "generate"])
        .arg(lib)
        .arg("--manifest-path")
        .arg(mobile_root().join("crates").join("soul-ffi").join("Cargo.toml"))
        .arg("--out-dir")
        .arg(out)
        .args(["--package-name", PACKAGE_NAME, "--module-name", MODULE_NAME, "--manual-load", "--no-stage-library"]))?;
    if !out.join("native").join("Cargo.toml").is_file() {
        return Err(format!("生成器没有产出 {}", out.join("native").join("Cargo.toml").display()));
    }
    Ok(())
}

/// 剥离后的产物里不许出现本机用户目录、cargo 目录、仓库路径（安全与卫生要求第 4 条）。
fn local_path_hits(bytes: &[u8]) -> usize {
    let mut needles: Vec<String> = Vec::new();
    for p in [user_home(), cargo_home(), Some(repo_root())].into_iter().flatten() {
        let s = p.display().to_string();
        needles.push(s.replace('\\', "\\\\"));
        needles.push(s.replace('\\', "/"));
        needles.push(s);
    }
    let text = String::from_utf8_lossy(bytes);
    needles.iter().map(|n| text.matches(n.as_str()).count()).sum()
}

pub(crate) fn ohos(args: &[String]) -> R {
    let profile = profile_of(args);
    let native = ohos_native_dir()?;
    require_ascii_target_dir()?;
    gate()?;

    // 1. 内核
    for t in OHOS_TARGETS {
        let mut cmd = cargo();
        ohos_env(&mut cmd, &native, t);
        cmd.args(["build", "-p", "soul-ffi", "--lib", "--target", t.rust]);
        add_profile(&mut cmd, &profile);
        run(&mut cmd)?;
    }
    let out_dir = |t: &OhosTarget| cargo_target_dir().join(t.rust).join(&profile);

    // 2. ArkTS 包（从真机 ABI 的库读元数据；两个 ABI 的元数据相同）
    let pkg = harmony_dir().join("SoulCore");
    generate_arkts(&out_dir(&OHOS_TARGETS[0]).join("libsoul_ffi.so"), &pkg)?;

    // 3. N-API 适配层（独立 crate，带自己的 Cargo.lock；工具链跟随 mobile/rust-toolchain.toml）
    for t in OHOS_TARGETS {
        let mut cmd = cargo();
        ohos_env(&mut cmd, &native, t);
        cmd.env("UNIFFI_ARKTS_LINK_SEARCH_DIR", out_dir(t))
            .args(["build", "--target-dir"])
            .arg(cargo_target_dir())
            .arg("--manifest-path")
            .arg(pkg.join("native").join("Cargo.toml"))
            .args(["--target", t.rust]);
        add_profile(&mut cmd, &profile);
        run(&mut cmd)?;
    }

    // 4. 剥离、放进 HAR 的 libs/<abi>/、查本机路径
    let strip = exe(&native.join("llvm").join("bin"), "llvm-strip");
    let mut bad = Vec::new();
    for t in OHOS_TARGETS {
        let dst = pkg.join("libs").join(t.abi);
        fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
        for name in ["libsoul_ffi.so", "libsoul_ffi_napi.so"] {
            let src = out_dir(t).join(name);
            let out = dst.join(name);
            run(Command::new(&strip).arg("--strip-unneeded").arg(&src).arg("-o").arg(&out))?;
            let bytes = fs::read(&out).map_err(|e| format!("读不到 {}：{e}", out.display()))?;
            let shown = out.strip_prefix(mobile_root()).unwrap_or(&out).display().to_string();
            match local_path_hits(&bytes) {
                0 => println!("OK       {:>6} KB，剥离后没有本机路径  {shown}", bytes.len() / 1024),
                n => bad.push(format!("{shown}：剥离后仍有 {n} 处本机路径")),
            }
        }
    }
    if !bad.is_empty() {
        return Err(format!("鸿蒙产物里还带着本机路径：{bad:?}"));
    }
    println!("已生成 ArkTS 包：{}", pkg.strip_prefix(mobile_root()).unwrap_or(&pkg).display());
    Ok(())
}

// —— HAP ——

/// 递归复制目录，跳过构建产物与依赖目录。
fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> R {
    fs::create_dir_all(to).map_err(|e| format!("建不了 {}：{e}", to.display()))?;
    for e in fs::read_dir(from).map_err(|e| format!("读不到 {}：{e}", from.display()))?.flatten() {
        let name = e.file_name();
        if skip.iter().any(|s| name == *s) {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if src.is_dir() { copy_tree(&src, &dst, skip)? } else { copy_file(&src, &dst)? }
    }
    Ok(())
}

/// 目录链接：Windows 用目录联接（不要管理员权限），其余平台用符号链接。
fn link_dir(link: &Path, target: &Path) -> R {
    fs::create_dir_all(link.parent().expect("链接的上级目录")).map_err(|e| e.to_string())?;
    if cfg!(windows) {
        run(Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target))
    } else {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).map_err(|e| format!("建符号链接失败：{e}"))
        }
        #[cfg(not(unix))]
        {
            Err("这个平台不支持目录链接".into())
        }
    }
}

/// cargo xtask ohos-hap [--release]：用 hvigor 编鸿蒙 App 的未签名 HAP。
/// - 先跑过 cargo xtask ohos（生成 harmony/SoulCore）；
/// - OHOS_NDK_HOME 同 ohos（用它找 SDK 根目录）；
/// - HVIGOR_HOME 指向装了 @ohos/hvigor、@ohos/hvigor-ohos-plugin 的 node_modules 目录
///   （华为公开源 https://repo.harmonyos.com/npm/ 用 npm 装，版本跟工程的 modelVersion 对上：5.x）。
///
/// 工程和 HAR 拷到纯 ASCII 的构建目录再编；本机没有 ohpm，oh_modules 用目录链接模拟 ohpm install。
/// 签名要使用者的华为开发者账号（DevEco Studio 里生成 signingConfigs），这里不签。
pub(crate) fn ohos_hap(args: &[String]) -> R {
    let mode = if args.iter().any(|a| a == "--release") { "release" } else { "debug" };
    let native = ohos_native_dir()?;
    let sdk_dir = native
        .parent()
        .and_then(Path::parent)
        .ok_or("OHOS_NDK_HOME 下面的目录结构不对（要 <sdk>/<api>/native）")?
        .to_path_buf();
    require_ascii_target_dir()?;
    let hvigor_home = std::env::var_os("HVIGOR_HOME")
        .map(PathBuf::from)
        .ok_or("没有设置 HVIGOR_HOME：要指向装了 @ohos/hvigor 和 @ohos/hvigor-ohos-plugin 的 node_modules 目录")?;
    let hvigor_js = hvigor_home.join("@ohos").join("hvigor").join("bin").join("hvigor.js");
    if !hvigor_js.is_file() {
        return Err(format!("找不到 {}", hvigor_js.display()));
    }
    let soulcore = harmony_dir().join("SoulCore");
    if !soulcore.join("libs").is_dir() {
        return Err("还没有 harmony/SoulCore/libs：先跑 cargo xtask ohos".into());
    }

    let work = cargo_target_dir().join("ohos-hap");
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| format!("清理 {} 失败：{e}", work.display()))?;
    }
    let app = work.join("AgentSoul");
    let har = work.join("SoulCore");
    copy_tree(&harmony_dir().join("AgentSoul"), &app, &["build", "oh_modules", ".hvigor", ".preview", "local.properties"])?;
    copy_tree(&soulcore, &har, &["native", "build", "oh_modules", ".hvigor"])?;
    fs::write(app.join("local.properties"), format!("sdk.dir={}\n", sdk_dir.display().to_string().replace('\\', "/")))
        .map_err(|e| e.to_string())?;
    // 模拟 ohpm install：entry 依赖 @agentsoul/soulcore（file:../../SoulCore），HAR 依赖它的原生模块类型声明
    link_dir(&app.join("entry").join("oh_modules").join("@agentsoul").join("soulcore"), &har)?;
    link_dir(&har.join("oh_modules").join("libsoul_ffi_napi.so"), &har.join("types").join("libsoul_ffi_napi"))?;

    run(Command::new("node")
        .arg(&hvigor_js)
        .args(["--mode", "module", "-p", "product=default", "-p"])
        .arg(format!("buildMode={mode}"))
        .args(["assembleHap", "--no-daemon"])
        .current_dir(&app)
        .env("NODE_PATH", &hvigor_home))?;
    let mut haps = Vec::new();
    collect_files(&app.join("entry").join("build"), "hap", &mut haps);
    let hap = haps.into_iter().next().ok_or("hvigor 说成功了，但没找到 .hap")?;
    let size = fs::metadata(&hap).map(|m| m.len() / 1024).unwrap_or(0);
    println!("已生成（未签名）：{}  {size} KB", hap.display());
    Ok(())
}

// —— 主机验证 ——

/// 主机上 cargo 产出的动态库文件名：(给 Node 加载的库, 链接时用的库)。
fn host_lib_names(stem: &str) -> (String, String) {
    if cfg!(windows) {
        (format!("{stem}.dll"), format!("{stem}.dll.lib"))
    } else if cfg!(target_os = "macos") {
        (format!("lib{stem}.dylib"), format!("lib{stem}.dylib"))
    } else {
        (format!("lib{stem}.so"), format!("lib{stem}.so"))
    }
}

fn npx() -> Command {
    if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", "npx"]);
        c
    } else {
        Command::new("npx")
    }
}

/// 在 Cargo.lock 里找某个包的版本。
fn locked_version(lock: &Path, name: &str) -> R<String> {
    let text = fs::read_to_string(lock).map_err(|e| format!("读不到 {}：{e}", lock.display()))?;
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        if l.trim() == format!("name = \"{name}\"")
            && let Some(v) = lines.next().and_then(|v| v.trim().strip_prefix("version = \""))
        {
            return Ok(v.trim_end_matches('"').to_string());
        }
    }
    Err(format!("{} 里没有 {name}", lock.display()))
}

/// 从 cargo 下载缓存里解出 napi-derive-ohos，把模块初始化的静态构造限定为鸿蒙。返回补丁后的 crate 目录。
fn patched_napi_derive(work: &Path, version: &str) -> R<PathBuf> {
    let file = format!("napi-derive-ohos-{version}.crate");
    let cache = cargo_home().ok_or("找不到 CARGO_HOME")?.join("registry").join("cache");
    let krate = fs::read_dir(&cache)
        .map_err(|e| format!("读不到 {}：{e}", cache.display()))?
        .flatten()
        .map(|e| e.path().join(&file))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("cargo 缓存里没有 {file}（先 cargo fetch）"))?;
    let dst = work.join("patches");
    fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
    run(Command::new("tar").arg("-xzf").arg(&krate).arg("-C").arg(&dst))?;
    let dir = dst.join(format!("napi-derive-ohos-{version}"));
    let lib = dir.join("src").join("lib.rs");
    let text = fs::read_to_string(&lib).map_err(|e| format!("读不到 {}：{e}", lib.display()))?;
    let anchor = "#[napi_derive_ohos::module_init]";
    if text.matches(anchor).count() != 1 {
        return Err(format!("napi-derive-ohos {version} 的模块初始化写法变了，补丁需要更新（找 {anchor}）"));
    }
    let patched = text.replacen(anchor, &format!("#[cfg(target_env = \"ohos\")]\n        {anchor}"), 1);
    fs::write(&lib, patched).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// 把 ArkTS 包转成 Node 能跑的 JS：.ets → .ts → tsc → 改写两个 ArkTS 专有导入。
fn transpile_arkts(pkg: &Path, work: &Path, node_module: &Path) -> R<PathBuf> {
    let ts = work.join("ts");
    let js = work.join("js");
    for d in [&ts, &js] {
        if d.exists() {
            fs::remove_dir_all(d).map_err(|e| e.to_string())?;
        }
    }
    let src = pkg.join("src").join("main").join("ets");
    let mut ets = Vec::new();
    collect_files(&src, "ets", &mut ets);
    for f in &ets {
        let rel = f.strip_prefix(&src).map_err(|e| e.to_string())?;
        let dst = ts.join(rel).with_extension("ts");
        fs::create_dir_all(dst.parent().expect("ts 目录")).map_err(|e| e.to_string())?;
        copy_file(f, &dst)?;
    }
    fs::write(ts.join("shims.d.ts"), format!("declare module '@ohos.util';\ndeclare module 'lib{MODULE_NAME}.so';\n"))
        .map_err(|e| e.to_string())?;
    let tsconfig = work.join("tsconfig.json");
    fs::write(
        &tsconfig,
        r#"{ "compilerOptions": { "target": "ES2022", "module": "commonjs", "lib": ["ES2022"], "rootDir": "ts", "outDir": "js",
  "strict": false, "noImplicitAny": false, "skipLibCheck": true, "noEmitOnError": false, "esModuleInterop": true, "types": [] },
  "include": ["ts/**/*.ts"] }"#,
    )
    .map_err(|e| e.to_string())?;
    // ArkTS 的类型 tsc 不全认识，类型错误不拦；只要求产出 JS
    let _ = npx().args(["-y", "-p", "typescript@5", "tsc", "-p"]).arg(&tsconfig).status();
    let entry = js.join(format!("{}.js", MODULE_NAME.replace('_', "-")));
    if !entry.is_file() {
        return Err(format!("tsc 没有产出 {}", entry.display()));
    }
    // 仓库根目录的 package.json 是 "type": "module"（电脑端），tsc 产出的 CommonJS 要单独声明
    fs::write(js.join("package.json"), "{\"type\":\"commonjs\"}\n").map_err(|e| e.to_string())?;
    let util_shim = harmony_dir().join("host-test").join("shims").join("ohos-util.cjs");
    let esc = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let mut outputs = Vec::new();
    collect_files(&js, "js", &mut outputs);
    for f in outputs {
        let text = fs::read_to_string(&f).map_err(|e| e.to_string())?;
        let new = text
            .replace(&format!("require(\"lib{MODULE_NAME}.so\")"), &format!("require(\"{}\")", esc(node_module)))
            .replace("require(\"@ohos.util\")", &format!("require(\"{}\")", esc(&util_shim)));
        if new != text {
            fs::write(&f, new).map_err(|e| e.to_string())?;
        }
    }
    Ok(js)
}

pub(crate) fn ohos_host_test() -> R {
    let host_dir = cargo_target_dir().join("debug");
    let work = cargo_target_dir().join("ohos-host-test");
    if work.exists() {
        fs::remove_dir_all(&work).map_err(|e| format!("清理 {} 失败：{e}", work.display()))?;
    }
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;

    // 1. 主机上的内核动态库
    run(cargo().args(["build", "-p", "soul-ffi", "--lib"]))?;
    let (core_load, core_link) = host_lib_names("soul_ffi");

    // 2. 从主机库生成 ArkTS 包（不依赖鸿蒙 SDK）
    let pkg = work.join("SoulCore");
    generate_arkts(&host_dir.join(&core_load), &pkg)?;

    // 3. 链接目录：MSVC 链 soul_ffi.lib（cargo 产出的是 soul_ffi.dll.lib）
    let link = work.join("link");
    fs::create_dir_all(&link).map_err(|e| e.to_string())?;
    let link_name = if cfg!(windows) { "soul_ffi.lib".to_string() } else { core_link.clone() };
    copy_file(&host_dir.join(&core_link), &link.join(link_name))?;

    // 4. napi-derive-ohos 主机补丁
    let native_manifest = pkg.join("native").join("Cargo.toml");
    run(cargo().arg("fetch").arg("--manifest-path").arg(&native_manifest))?;
    let version = locked_version(&pkg.join("native").join("Cargo.lock"), "napi-derive-ohos")?;
    let patched = patched_napi_derive(&work, &version)?;
    let mut manifest = fs::read_to_string(&native_manifest).map_err(|e| e.to_string())?;
    manifest.push_str(&format!(
        "\n[patch.crates-io]\nnapi-derive-ohos = {{ path = \"{}\" }}\n",
        patched.display().to_string().replace('\\', "/")
    ));
    fs::write(&native_manifest, manifest).map_err(|e| e.to_string())?;

    // 5. 适配层编成主机动态库
    run(cargo()
        .env("UNIFFI_ARKTS_LINK_SEARCH_DIR", &link)
        .args(["build", "--target-dir"])
            .arg(cargo_target_dir())
            .arg("--manifest-path")
        .arg(&native_manifest))?;
    let (adapter, _) = host_lib_names(MODULE_NAME);

    // 6. Node 运行目录：适配层改名 .node，内核库放同目录（Windows 按 .node 所在目录找依赖）
    let bin = work.join("bin");
    fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    let node_module = bin.join(format!("{MODULE_NAME}.node"));
    copy_file(&host_dir.join(&adapter), &node_module)?;
    copy_file(&host_dir.join(&core_load), &bin.join(&core_load))?;

    // 7. ArkTS → JS，跑用例
    let js = transpile_arkts(&pkg, &work, &node_module)?;
    let path = std::env::join_paths(
        std::iter::once(bin.clone()).chain(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default()),
    )
    .map_err(|e| e.to_string())?;
    run(Command::new("node")
        .arg(harmony_dir().join("host-test").join("roundtrip.cjs"))
        .env("SOUL_OHOS_HOST_JS", &js)
        .env("PATH", path))
}
