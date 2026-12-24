use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/agentsoul-prism.ico");
    println!("cargo:rerun-if-changed=../../build/assets/agentsoul.ico");
    println!("cargo:rerun-if-env-changed=AGENT_SOUL_SKIN_ASSETS_DIR");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };

    let Some(ico_src) = resolve_icon_source(Path::new(&manifest_dir)) else {
        return;
    };

    let out_path = PathBuf::from(&out_dir);
    let ico_local = out_path.join("agentsoul.ico");
    let rc_path = out_path.join("agentsoul.rc");

    // 复制图标至 OUT_DIR 并使用纯相对文件名生成 .rc，杜绝任何本机绝对路径落入资源对象或最终 PE
    if fs::copy(&ico_src, &ico_local).is_err() {
        return;
    }
    if fs::write(&rc_path, "1 ICON \"agentsoul.ico\"\n").is_err() {
        return;
    }

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_env == "gnu" {
        let obj_path = out_path.join("agentsoul-icon.o");
        if compile_gnu_windres(&out_path, &target_arch, &obj_path) {
            println!("cargo:rustc-link-arg={}", obj_path.display());
            return;
        }
        // GNU ld 同样支持直接链接标准 32-bit Windows .res 资源文件作为兜底
        let res_path = out_path.join("agentsoul-icon.res");
        if generate_win32_res_from_ico(&ico_local, &res_path) {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
    } else {
        // MSVC (link.exe / lld-link)：优先尝试 rc.exe，缺失时自动启用纯 Rust .ico -> .res 生成器兜底
        let res_path = out_path.join("agentsoul-icon.res");
        if compile_msvc_rc(&out_path, &res_path)
            || generate_win32_res_from_ico(&ico_local, &res_path)
        {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
        // 显式写入 PE Export Table，确保双显卡笔记本自动路由至 NVIDIA/AMD 独显 OpenGL 驱动，避开老 Intel 集显 ig9icd64.dll 崩溃
        println!("cargo:rustc-link-arg-bins=/EXPORT:NvOptimusEnablement,DATA");
        println!("cargo:rustc-link-arg-bins=/EXPORT:AmdPowerXpressRequestHighPerformance,DATA");
    }
}

fn resolve_icon_source(manifest_dir: &Path) -> Option<PathBuf> {
    // 若显式注入了私享皮肤资产目录且内含合法 .ico，优先采用（复制到 OUT_DIR/agentsoul.ico，不暴露源路径）
    if let Ok(skin_dir) = env::var("AGENT_SOUL_SKIN_ASSETS_DIR") {
        let trimmed = skin_dir.trim();
        if !trimmed.is_empty() {
            let base = PathBuf::from(trimmed);
            for name in [
                "agentsoul-prism.ico",
                "agentsoul.ico",
                "agentsoul-v23.ico",
                "agentsoul-v22.ico",
            ] {
                let cand = base.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }

    // v3.2.0 JOUSKA 液璃典藏：优先采用原生内置液璃星鲸 EXE 图标
    let prism_ico = manifest_dir.join("assets").join("agentsoul-prism.ico");
    if prism_ico.is_file() {
        return Some(prism_ico);
    }

    let public_ico = manifest_dir
        .join("..")
        .join("..")
        .join("build")
        .join("assets")
        .join("agentsoul.ico");
    if public_ico.is_file() {
        return Some(public_ico);
    }
    None
}

fn compile_gnu_windres(out_path: &Path, target_arch: &str, obj_path: &Path) -> bool {
    let Some(windres) = find_windres() else {
        return false;
    };
    let _ = fs::remove_file(obj_path);

    let mut cmd = Command::new(&windres);
    cmd.current_dir(out_path)
        .arg("--use-temp-file")
        .args(["-O", "coff"]);
    match target_arch {
        "x86_64" => {
            cmd.args(["-F", "pe-x86-64"]);
        }
        "x86" => {
            cmd.args(["-F", "pe-i386"]);
        }
        _ => {}
    }
    cmd.args(["-i", "agentsoul.rc", "-o", "agentsoul-icon.o"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    cmd.status()
        .map(|s| s.success() && obj_path.is_file())
        .unwrap_or(false)
}

fn compile_msvc_rc(out_path: &Path, res_path: &Path) -> bool {
    let Some(rc_bin) = find_msvc_rc() else {
        return false;
    };
    let _ = fs::remove_file(res_path);
    Command::new(&rc_bin)
        .current_dir(out_path)
        .args(["/nologo", "/fo", "agentsoul-icon.res", "agentsoul.rc"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success() && res_path.is_file())
        .unwrap_or(false)
}

fn find_windres() -> Option<PathBuf> {
    // 1. 从当前 Cargo 传入的 GNU linker / CC / AR 同级目录精确推导（离线免 PATH 环境也能 100% 命中）
    for env_key in [
        "WINDRES",
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
        "CC_x86_64_pc_windows_gnu",
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_AR",
        "AR_x86_64_pc_windows_gnu",
    ] {
        if let Ok(val) = env::var(env_key) {
            let p = PathBuf::from(val.trim());
            if env_key == "WINDRES" && p.is_file() {
                return Some(p);
            }
            if let Some(bin_dir) = p.parent() {
                for name in [
                    "windres.exe",
                    "x86_64-w64-mingw32-windres.exe",
                    "llvm-windres.exe",
                    "windres",
                ] {
                    let cand = bin_dir.join(name);
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }
    }

    // 2. 从 PATH 中探测标准 GNU / LLVM windres
    for candidate in ["windres", "x86_64-w64-mingw32-windres", "llvm-windres"] {
        if tool_exists(candidate, "--version") {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

fn find_msvc_rc() -> Option<PathBuf> {
    if let Ok(rc_env) = env::var("RC") {
        let p = PathBuf::from(rc_env.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    for candidate in ["rc.exe", "llvm-rc.exe"] {
        if tool_exists(candidate, "/?") {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

fn tool_exists(program: &str, probe_arg: &str) -> bool {
    if Path::new(program).is_file() {
        return true;
    }
    Command::new(program)
        .arg(probe_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 纯 Rust 零外部依赖 `.ico -> Win32 32-bit .res` 资源编译器：
/// 当宿主机未安装 Windows SDK `rc.exe` 或 `windres.exe` 时，直接按 PE 资源规范编码
/// `RT_ICON` (3) 与 `RT_GROUP_ICON` (14, ID=1)，供 MSVC `link.exe` / GNU `ld` 直接链接进 `.exe`。
fn generate_win32_res_from_ico(ico_path: &Path, res_out: &Path) -> bool {
    let Ok(ico) = fs::read(ico_path) else {
        return false;
    };
    if ico.len() < 22 {
        return false;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || ico_type != 1 || count == 0 || count > 64 {
        return false;
    }
    let dir_end = 6 + count * 16;
    if ico.len() < dir_end {
        return false;
    }

    let mut entries: Vec<([u8; 12], &[u8])> = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let mut head12 = [0u8; 12];
        head12.copy_from_slice(&ico[base..base + 12]);
        let size =
            u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]])
                as usize;
        let offset = u32::from_le_bytes([
            ico[base + 12],
            ico[base + 13],
            ico[base + 14],
            ico[base + 15],
        ]) as usize;
        if size == 0 || offset.saturating_add(size) > ico.len() {
            return false;
        }
        entries.push((head12, &ico[offset..offset + size]));
    }

    let mut out = Vec::with_capacity(ico.len() + 512);
    // 1. 32-bit .res 标准空前导记录 (DataSize=0, HeaderSize=32, Type=0, Name=0)
    write_ordinal_res_record(&mut out, 0, 0, 0x0000, 0x0000, &[]);

    // 2. 逐张写入 RT_ICON (Type = 3, Name = 1..=count)
    for (idx, (_, img_bytes)) in entries.iter().enumerate() {
        let icon_id = (idx + 1) as u16;
        write_ordinal_res_record(&mut out, 3, icon_id, 0x1010, 0x0409, img_bytes);
    }

    // 3. 写入主程序图标组 RT_GROUP_ICON (Type = 14, Name = 1)
    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes());
    grp.extend_from_slice(&1u16.to_le_bytes());
    grp.extend_from_slice(&(count as u16).to_le_bytes());
    for (idx, (head12, _)) in entries.iter().enumerate() {
        let icon_id = (idx + 1) as u16;
        grp.extend_from_slice(head12);
        grp.extend_from_slice(&icon_id.to_le_bytes());
    }
    write_ordinal_res_record(&mut out, 14, 1, 0x1030, 0x0409, &grp);

    fs::write(res_out, &out).is_ok()
}

fn write_ordinal_res_record(
    buf: &mut Vec<u8>,
    type_id: u16,
    name_id: u16,
    mem_flags: u16,
    lang_id: u16,
    data: &[u8],
) {
    let data_size = data.len() as u32;
    let header_size = 32u32;
    buf.extend_from_slice(&data_size.to_le_bytes());
    buf.extend_from_slice(&header_size.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&type_id.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&name_id.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    buf.extend_from_slice(&mem_flags.to_le_bytes());
    buf.extend_from_slice(&lang_id.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(data);
    let pad = (4 - (data.len() % 4)) % 4;
    for _ in 0..pad {
        buf.push(0);
    }
}
