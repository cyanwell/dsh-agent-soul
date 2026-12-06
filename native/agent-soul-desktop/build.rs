use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const AGENTSOUL_MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="2.1.0.0" processorArchitecture="*" name="AgentSoul.Desktop.Native" type="win32"/>
  <description>AgentSoul v4 Native Desktop Client</description>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v2">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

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

    let Some(windres) = find_windres() else {
        return;
    };

    let ico_src = PathBuf::from(&manifest_dir)
        .join("..")
        .join("..")
        .join("build")
        .join("assets")
        .join("agentsoul.ico");

    let out_path = PathBuf::from(&out_dir);
    let ico_local = out_path.join("agentsoul.ico");
    let manifest_local = out_path.join("agentsoul.manifest");
    let rc_path = out_path.join("agentsoul.rc");
    let obj_path = out_path.join("agentsoul-icon.o");

    // 将图标与 PerMonitorV2 清单写入 OUT_DIR 并仅用纯相对文件名生成 .rc，
    // 杜绝任何本机绝对路径落入资源对象或最终 PE
    if fs::write(&manifest_local, AGENTSOUL_MANIFEST_XML).is_err() {
        return;
    }
    let has_icon = ico_src.is_file() && fs::copy(&ico_src, &ico_local).is_ok();
    let rc_content = if has_icon {
        "1 ICON \"agentsoul.ico\"\n1 24 \"agentsoul.manifest\"\n"
    } else {
        "1 24 \"agentsoul.manifest\"\n"
    };
    if fs::write(&rc_path, rc_content).is_err() {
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
            // WinLibs MinGW-w64 GCC 默认会在 *endfile 中追加带自定义 longPathAware 的 default-manifest.o，
            // 与应用自有 PerMonitorV2 清单冲突触发 GNU ld `.rsrc merge failure: multiple non-default manifests`。
            // 此处动态过滤 GCC *endfile 中的 default-manifest.o 项，确保 PE 仅嵌入唯一 PerMonitorV2 清单且零链接警告。
            if let Some(specs_path) = write_no_default_manifest_specs(&out_path) {
                println!("cargo:rustc-link-arg=-specs={}", specs_path.display());
            }
        }
        _ => {
            // 工具不可用或编译失败时优雅 no-op，不阻塞任何平台构建
        }
    }
}

fn write_no_default_manifest_specs(out_path: &Path) -> Option<PathBuf> {
    let gcc = find_mingw_gcc()?;
    let output = Command::new(gcc)
        .arg("-dumpspecs")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let specs = String::from_utf8_lossy(&output.stdout);
    let mut lines = specs.lines();
    let mut endfile_line: Option<String> = None;
    while let Some(line) = lines.next() {
        if line.trim() == "*endfile:" {
            if let Some(val) = lines.next() {
                endfile_line = Some(val.to_string());
            }
            break;
        }
    }
    let raw_endfile = endfile_line?;
    if !raw_endfile.contains("default-manifest.o") {
        return None;
    }
    let filtered = raw_endfile
        .replace("%{!shared:%:if-exists(default-manifest.o%s)}", "")
        .replace("%:if-exists(default-manifest.o%s)", "")
        .replace("default-manifest.o%s", "");
    let specs_path = out_path.join("agentsoul-no-default-manifest.specs");
    let content = format!("*endfile:\n{}\n", filtered.trim());
    fs::write(&specs_path, content).ok()?;
    Some(specs_path)
}

fn find_mingw_gcc() -> Option<String> {
    for env_key in [
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
        "CC_x86_64_pc_windows_gnu",
    ] {
        if let Ok(val) = env::var(env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() && tool_exists(trimmed) {
                return Some(trimmed.to_string());
            }
        }
    }
    for candidate in ["x86_64-w64-mingw32-gcc", "gcc"] {
        if tool_exists(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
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
