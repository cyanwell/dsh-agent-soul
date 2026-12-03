use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../build/assets/agentsoul.ico");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "gnu" {
        return;
    }

    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };

    let ico_src = PathBuf::from(&manifest_dir)
        .join("..")
        .join("..")
        .join("build")
        .join("assets")
        .join("agentsoul.ico");
    if !ico_src.is_file() {
        return;
    }

    let Some(windres) = find_windres() else {
        return;
    };

    let out_path = PathBuf::from(&out_dir);
    let ico_local = out_path.join("agentsoul.ico");
    let rc_path = out_path.join("agentsoul.rc");
    let obj_path = out_path.join("agentsoul-icon.o");

    // 复制图标至 OUT_DIR 并使用纯相对文件名生成 .rc，杜绝任何本机绝对路径落入资源对象或最终 PE
    if fs::copy(&ico_src, &ico_local).is_err() {
        return;
    }
    if fs::write(&rc_path, "1 ICON \"agentsoul.ico\"\n").is_err() {
        return;
    }

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let mut cmd = Command::new(&windres);
    cmd.current_dir(&out_path)
        .arg("--use-temp-file")
        .args(["-O", "coff"]);
    match target_arch.as_str() {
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

    match cmd.status() {
        Ok(status) if status.success() && obj_path.is_file() => {
            println!("cargo:rustc-link-arg={}", obj_path.display());
        }
        _ => {
            // 工具不可用或编译失败时优雅 no-op，不阻塞任何平台构建
        }
    }
}

fn find_windres() -> Option<String> {
    for candidate in ["windres", "x86_64-w64-mingw32-windres"] {
        if tool_exists(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

fn tool_exists(program: &str) -> bool {
    if Path::new(program).is_file() {
        return true;
    }
    Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
