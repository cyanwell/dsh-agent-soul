//! SoulRig 热加载插件适配平台 (`RigPluginHost`)。
//!
//! 扫描 `<plugins_dir>/<plugin-id>/plugin.json`，跟踪文件 mtime 与内容 CRC32 指纹，
//! 支持零重启热加载、启用/禁用切换与四类扩展能力：
//! 1. `semantic_pack`：追加/覆盖多语种部位语义识别词典；
//! 2. `rig_preset`：覆盖自动绑定的物理柔韧度/阻尼/摆幅/转头幅度风格曲线；
//! 3. `exporter`：内置声明式开放导出器或受控外部进程导出器（无 shell、严格白名单、
//!    路径不出插件目录、硬上限 15s 超时熔断）；
//! 4. `decomposer`：Phase 2 单图自动拆层后端注册契约。

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crc32fast::Hasher as Crc32;
use serde::{Deserialize, Serialize};

use crate::container::{
    reject_existing_symlink, save_soulrig_dir, validate_safe_filename_id, write_soulrig_file,
};
use crate::ir::SoulRigDocument;
use crate::semantic::SemanticPackRule;
use crate::{Result, RigError};

pub const MAX_EXTERNAL_PLUGIN_TIMEOUT_SECS: u64 = 15;
const MAX_CAPTURED_PIPE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigPluginKind {
    SemanticPack,
    RigPreset,
    Exporter,
    Decomposer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalCommandSpec {
    /// 可执行文件名（插件目录内相对路径，或白名单运行时 `node` / `python` / `python3`）
    pub program: String,
    /// 参数模板列表（支持 `{input}` 和 `{output}` 占位符，直接 argv 传入，绝不经 shell）
    #[serde(default)]
    pub args: Vec<String>,
    /// 超时秒数（硬上限 15 秒）
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_timeout_secs() -> u64 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigPluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: RigPluginKind,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub config: serde_json::Value,
    #[serde(default)]
    pub command: Option<ExternalCommandSpec>,
}

fn default_true() -> bool {
    true
}

/// `rig_preset` 插件可覆盖的自动绑定风格与物理参数。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigPresetConfig {
    /// 发丝物理活动度/柔韧度倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub hair_flexibility: f32,
    /// 发丝空气阻尼倍率（越小越飘逸慢停，默认 1.0）
    #[serde(default = "default_one")]
    pub hair_damping: f32,
    /// 发丝摆动幅度倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub hair_amplitude: f32,
    /// 发饰弹动倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub accessory_bounce: f32,
    /// 伪 3D 转头幅度倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub head_turn_scale: f32,
    /// 呼吸胸腔起伏倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub breath_amplitude: f32,
    /// 重力倍率（默认 1.0）
    #[serde(default = "default_one")]
    pub gravity_scale: f32,
}

fn default_one() -> f32 {
    1.0
}

impl Default for RigPresetConfig {
    fn default() -> Self {
        Self {
            hair_flexibility: 1.0,
            hair_damping: 1.0,
            hair_amplitude: 1.0,
            accessory_bounce: 1.0,
            head_turn_scale: 1.0,
            breath_amplitude: 1.0,
            gravity_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileFingerprint {
    mtime_nanos: u128,
    byte_len: u64,
    crc32: u32,
}

#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    pub manifest: RigPluginManifest,
    pub plugin_dir: PathBuf,
    pub manifest_path: PathBuf,
    root_dir: PathBuf,
    fingerprint: FileFingerprint,
}

impl LoadedPlugin {
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginReloadReport {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub errors: Vec<String>,
    pub total_loaded: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportPluginOutcome {
    pub plugin_id: String,
    pub mode: String,
    pub output_path: String,
    pub bytes_written: u64,
    pub stdout_tail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecomposerPluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub description: String,
    pub config: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct RigPluginHost {
    plugins_dir: PathBuf,
    extra_plugins_dirs: Vec<PathBuf>,
    plugins: BTreeMap<String, LoadedPlugin>,
}

impl RigPluginHost {
    pub fn new(plugins_dir: impl Into<PathBuf>) -> Self {
        Self {
            plugins_dir: plugins_dir.into(),
            extra_plugins_dirs: Vec::new(),
            plugins: BTreeMap::new(),
        }
    }

    /// 注册兼容次级插件扫描目录（仅当目录存在且非符号链接时扫描，主目录同 ID 优先）。
    pub fn with_extra_plugins_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.extra_plugins_dirs.push(dir.into());
        self
    }

    pub fn plugins_dir(&self) -> &Path {
        &self.plugins_dir
    }

    pub fn list(&self) -> Vec<&LoadedPlugin> {
        self.plugins.values().collect()
    }

    pub fn manifests(&self) -> Vec<RigPluginManifest> {
        self.plugins.values().map(|p| p.manifest.clone()).collect()
    }

    pub fn get(&self, id: &str) -> Option<&LoadedPlugin> {
        self.plugins.get(id)
    }

    /// 零重启扫描并热重载 `<plugins_dir>/<plugin-id>/plugin.json`（及可选兼容目录）。
    pub fn reload(&mut self) -> Result<PluginReloadReport> {
        if !self.plugins_dir.exists() {
            fs::create_dir_all(&self.plugins_dir)?;
        }
        let canon_primary = fs::canonicalize(&self.plugins_dir)?;

        let mut scan_roots: Vec<PathBuf> = vec![canon_primary];
        let mut errors: Vec<String> = Vec::new();
        for extra in &self.extra_plugins_dirs {
            let meta = match fs::symlink_metadata(extra) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    errors.push(format!("{}: {e}", extra.display()));
                    continue;
                }
            };
            if meta.file_type().is_symlink() {
                errors.push(format!(
                    "{}: symlinked extra plugins directory is forbidden",
                    extra.display()
                ));
                continue;
            }
            if !meta.is_dir() {
                continue;
            }
            match fs::canonicalize(extra) {
                Ok(canon) => {
                    if !scan_roots.iter().any(|r| r == &canon) {
                        scan_roots.push(canon);
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", extra.display())),
            }
        }

        let mut seen: HashMap<String, LoadedPlugin> = HashMap::new();

        for canon_root in &scan_roots {
            let entries = match fs::read_dir(canon_root) {
                Ok(rd) => rd,
                Err(e) => {
                    errors.push(format!("{}: {e}", canon_root.display()));
                    continue;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(e) => e,
                    Err(e) => {
                        errors.push(format!("read_dir entry error: {e}"));
                        continue;
                    }
                };
                let path = entry.path();
                let dir_meta = match fs::symlink_metadata(&path) {
                    Ok(m) => m,
                    Err(e) => {
                        errors.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                if dir_meta.file_type().is_symlink() {
                    errors.push(format!(
                        "{}: symlinked plugin directory is forbidden",
                        path.display()
                    ));
                    continue;
                }
                if !dir_meta.is_dir() {
                    continue;
                }
                let manifest_path = path.join("plugin.json");
                let manifest_meta = match fs::symlink_metadata(&manifest_path) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => {
                        errors.push(format!("{}: {e}", manifest_path.display()));
                        continue;
                    }
                };
                if manifest_meta.file_type().is_symlink() {
                    errors.push(format!(
                        "{}: symlinked plugin.json is forbidden",
                        manifest_path.display()
                    ));
                    continue;
                }
                if !manifest_meta.is_file() {
                    continue;
                }

                match read_plugin_entry(canon_root, &path, &manifest_path) {
                    Ok(loaded) => {
                        seen.entry(loaded.manifest.id.clone()).or_insert(loaded);
                    }
                    Err(e) => {
                        errors.push(format!("{}: {e}", manifest_path.display()));
                    }
                }
            }
        }

        let mut added = Vec::new();
        let mut updated = Vec::new();
        let mut removed = Vec::new();

        let prev_keys: Vec<String> = self.plugins.keys().cloned().collect();
        for key in prev_keys {
            if !seen.contains_key(&key) {
                self.plugins.remove(&key);
                removed.push(key);
            }
        }

        for (id, loaded) in seen {
            match self.plugins.get(&id) {
                None => {
                    added.push(id.clone());
                    self.plugins.insert(id, loaded);
                }
                Some(prev) if prev.fingerprint != loaded.fingerprint => {
                    updated.push(id.clone());
                    self.plugins.insert(id, loaded);
                }
                Some(_) => {}
            }
        }

        added.sort();
        updated.sort();
        removed.sort();

        Ok(PluginReloadReport {
            added,
            updated,
            removed,
            errors,
            total_loaded: self.plugins.len(),
        })
    }

    /// 切换插件启用状态并持久化写回其 `plugin.json`（写入前重验边界防 symlink 逃逸）。
    pub fn set_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<RigPluginManifest> {
        let entry = self
            .plugins
            .get_mut(plugin_id)
            .ok_or_else(|| RigError::Plugin(format!("plugin '{plugin_id}' not found")))?;

        verify_plugin_boundaries(&entry.root_dir, &entry.plugin_dir, &entry.manifest_path)?;

        let mut updated = entry.manifest.clone();
        updated.enabled = enabled;
        let json_bytes = serde_json::to_vec_pretty(&updated)
            .map_err(|e| RigError::Plugin(format!("serialize manifest failed: {e}")))?;
        fs::write(&entry.manifest_path, &json_bytes)?;
        entry.manifest = updated;
        entry.fingerprint = compute_fingerprint(&entry.manifest_path, &json_bytes)?;
        Ok(entry.manifest.clone())
    }

    /// 收集全部启用状态的 `semantic_pack` 插件规则。
    pub fn semantic_rules(&self) -> Vec<SemanticPackRule> {
        let mut out = Vec::new();
        for loaded in self.plugins.values() {
            if !loaded.manifest.enabled || loaded.manifest.kind != RigPluginKind::SemanticPack {
                continue;
            }
            if let Some(arr) = loaded.manifest.config.get("rules") {
                if let Ok(rules) = serde_json::from_value::<Vec<SemanticPackRule>>(arr.clone()) {
                    out.extend(rules);
                }
            }
        }
        out
    }

    /// 解析指定的或首个启用的 `rig_preset` 插件配置。
    pub fn resolve_rig_preset(
        &self,
        preferred_id: Option<&str>,
    ) -> Option<(String, RigPresetConfig)> {
        if let Some(pid) = preferred_id {
            if let Some(loaded) = self.plugins.get(pid) {
                if loaded.manifest.enabled && loaded.manifest.kind == RigPluginKind::RigPreset {
                    if let Ok(cfg) = serde_json::from_value::<RigPresetConfig>(
                        loaded.manifest.config.clone(),
                    ) {
                        return Some((loaded.manifest.id.clone(), cfg));
                    }
                }
            }
            return None;
        }

        for loaded in self.plugins.values() {
            if loaded.manifest.enabled && loaded.manifest.kind == RigPluginKind::RigPreset {
                if let Ok(cfg) =
                    serde_json::from_value::<RigPresetConfig>(loaded.manifest.config.clone())
                {
                    return Some((loaded.manifest.id.clone(), cfg));
                }
            }
        }
        None
    }

    /// 列出已注册的 Phase 2 拆层后端（`decomposer` 插件契约）。
    pub fn list_decomposers(&self) -> Vec<DecomposerPluginInfo> {
        self.plugins
            .values()
            .filter(|p| p.manifest.kind == RigPluginKind::Decomposer)
            .map(|p| DecomposerPluginInfo {
                id: p.manifest.id.clone(),
                name: p.manifest.name.clone(),
                version: p.manifest.version.clone(),
                enabled: p.manifest.enabled,
                description: p.manifest.description.clone(),
                config: p.manifest.config.clone(),
            })
            .collect()
    }

    /// 运行指定 `exporter` 插件，将 `SoulRigDocument` 导出到 `output_path`。
    pub fn run_exporter(
        &self,
        plugin_id: &str,
        doc: &SoulRigDocument,
        output_path: impl AsRef<Path>,
    ) -> Result<ExportPluginOutcome> {
        let loaded = self
            .plugins
            .get(plugin_id)
            .ok_or_else(|| RigError::Plugin(format!("exporter plugin '{plugin_id}' not found")))?;
        run_loaded_exporter(loaded, &loaded.root_dir, doc, output_path)
    }
}

/// 独立无锁执行已克隆的 `LoadedPlugin` 导出器（便于服务端释放宿主 `RwLock` 后再执行耗时外部进程）。
pub fn run_loaded_exporter(
    loaded: &LoadedPlugin,
    plugins_root: &Path,
    doc: &SoulRigDocument,
    output_path: impl AsRef<Path>,
) -> Result<ExportPluginOutcome> {
    let plugin_id = loaded.manifest.id.as_str();
    if loaded.manifest.kind != RigPluginKind::Exporter {
        return Err(RigError::Plugin(format!(
            "plugin '{plugin_id}' is {:?}, not exporter",
            loaded.manifest.kind
        )));
    }
    if !loaded.manifest.enabled {
        return Err(RigError::Plugin(format!(
            "exporter plugin '{plugin_id}' is disabled"
        )));
    }

    // 执行前重验插件目录与清单边界，防止 TOCTOU 符号链接替换
    let (canon_plugin_dir, _) =
        verify_plugin_boundaries(plugins_root, &loaded.plugin_dir, &loaded.manifest_path)?;

    let output_path = output_path.as_ref();
    reject_existing_symlink(output_path)?;
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    // 1. 外部受控命令模式（若声明了 command）
    if let Some(cmd_spec) = &loaded.manifest.command {
        return run_external_exporter(loaded, &canon_plugin_dir, cmd_spec, doc, output_path);
    }

    // 2. 内置声明式导出模式
    let mode = loaded
        .manifest
        .config
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("soulrig_json");

    match mode {
        "inochi_json" => {
            let payload = build_inochi_compatible_json(doc);
            let bytes = serde_json::to_vec_pretty(&payload)
                .map_err(|e| RigError::Plugin(format!("serialize inochi json failed: {e}")))?;
            fs::write(output_path, &bytes)?;
            Ok(ExportPluginOutcome {
                plugin_id: plugin_id.to_string(),
                mode: mode.to_string(),
                output_path: output_path.display().to_string(),
                bytes_written: bytes.len() as u64,
                stdout_tail: String::new(),
            })
        }
        "soulrig_json" => {
            let mut stripped = doc.clone();
            if loaded
                .manifest
                .config
                .get("strip_textures")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                for t in &mut stripped.textures {
                    t.png_bytes.clear();
                }
            }
            let bytes = serde_json::to_vec_pretty(&stripped)
                .map_err(|e| RigError::Plugin(format!("serialize soulrig json failed: {e}")))?;
            fs::write(output_path, &bytes)?;
            Ok(ExportPluginOutcome {
                plugin_id: plugin_id.to_string(),
                mode: mode.to_string(),
                output_path: output_path.display().to_string(),
                bytes_written: bytes.len() as u64,
                stdout_tail: String::new(),
            })
        }
        "soulrig_binary" => {
            write_soulrig_file(doc, output_path)?;
            let len = fs::metadata(output_path)?.len();
            Ok(ExportPluginOutcome {
                plugin_id: plugin_id.to_string(),
                mode: mode.to_string(),
                output_path: output_path.display().to_string(),
                bytes_written: len,
                stdout_tail: String::new(),
            })
        }
        "soulrig_dir" => {
            save_soulrig_dir(doc, output_path)?;
            let rig_len = fs::metadata(output_path.join("rig.json"))?.len();
            Ok(ExportPluginOutcome {
                plugin_id: plugin_id.to_string(),
                mode: mode.to_string(),
                output_path: output_path.display().to_string(),
                bytes_written: rig_len,
                stdout_tail: String::new(),
            })
        }
        other => Err(RigError::Plugin(format!(
            "unsupported declarative exporter mode '{other}'"
        ))),
    }
}

/// 生成开放的 Inochi-style 映射 JSON（100% 原创纯结构映射，供跨生态兼容与示例插件使用）。
fn build_inochi_compatible_json(doc: &SoulRigDocument) -> serde_json::Value {
    let nodes: Vec<serde_json::Value> = doc
        .meshes
        .iter()
        .map(|m| {
            serde_json::json!({
                "uuid": m.id,
                "name": m.name,
                "type": "Part",
                "semantic": m.semantic,
                "zsort": -(m.draw_order as f32),
                "opacity": m.opacity,
                "blend_mode": m.blend_mode,
                "texture_id": m.texture_id,
                "parent_deformer": m.parent_deformer_id,
                "mask_meshes": m.mask_meshes,
                "invert_mask": m.invert_mask,
                "mesh": {
                    "verts": m.positions,
                    "uvs": m.uvs,
                    "indices": m.indices,
                }
            })
        })
        .collect();

    let params: Vec<serde_json::Value> = doc
        .parameters
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "min": p.min,
                "default": p.default,
                "max": p.max,
                "group": p.group,
            })
        })
        .collect();

    serde_json::json!({
        "format": "soulrig.open_puppet.v1",
        "exporter": "inochi-json-exporter",
        "meta": {
            "id": doc.id,
            "name": doc.name,
            "canvas": [doc.canvas.width, doc.canvas.height],
            "schema_version": doc.schema_version,
        },
        "deformers": doc.deformers,
        "nodes": nodes,
        "parameters": params,
        "physics": doc.physics_groups,
    })
}

struct TempFileGuard {
    path: PathBuf,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn spawn_pipe_drainer<R: Read + Send + 'static>(
    mut reader: R,
    cap: usize,
) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut captured = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if captured.len() < cap {
                        let remain = cap - captured.len();
                        captured.extend_from_slice(&buf[..n.min(remain)]);
                    }
                }
                Err(_) => break,
            }
        }
        captured
    })
}

fn verify_plugin_boundaries(
    plugins_root: &Path,
    plugin_dir: &Path,
    manifest_path: &Path,
) -> Result<(PathBuf, PathBuf)> {
    let dir_meta = fs::symlink_metadata(plugin_dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(RigError::Plugin(format!(
            "plugin directory '{}' must be a real non-symlink directory",
            plugin_dir.display()
        )));
    }
    let man_meta = fs::symlink_metadata(manifest_path)?;
    if man_meta.file_type().is_symlink() || !man_meta.is_file() {
        return Err(RigError::Plugin(format!(
            "plugin manifest '{}' must be a real non-symlink file",
            manifest_path.display()
        )));
    }

    let canon_root = fs::canonicalize(plugins_root)?;
    let canon_dir = fs::canonicalize(plugin_dir)?;
    let canon_manifest = fs::canonicalize(manifest_path)?;
    if !canon_dir.starts_with(&canon_root) || canon_dir == canon_root {
        return Err(RigError::Plugin(format!(
            "plugin directory '{}' escapes plugins root boundary",
            plugin_dir.display()
        )));
    }
    if !canon_manifest.starts_with(&canon_dir) {
        return Err(RigError::Plugin(format!(
            "plugin manifest '{}' escapes plugin directory boundary",
            manifest_path.display()
        )));
    }
    Ok((canon_dir, canon_manifest))
}

/// 严格沙箱门禁的外部导出器执行：
/// - 禁止任何 shell 解释器与 Windows 隐式批处理脚本（`.bat`/`.cmd`/`.ps1`/`.vbs`/`.com`/`.msi`/`.scr`）；
/// - 仅允许插件目录内的普通可执行文件（Windows 限 `.exe`），或白名单运行时 (`node`/`python`/`python3`)
///   + 插件目录内受控扩展名脚本（并剥离 `NODE_OPTIONS`/`PYTHONPATH`/`PYTHONSTARTUP`/`PYTHONHOME`）；
/// - `canonicalize` 后强校验路径严格留在插件目录内；
/// - 双线程并行排空 stdout/stderr（上限保留 64 KiB）彻底根治管道死锁；
/// - 硬上限 15s 超时熔断并强制 kill + wait + join，RAII 保证清理临时文件。
fn run_external_exporter(
    loaded: &LoadedPlugin,
    canon_plugin_dir: &Path,
    spec: &ExternalCommandSpec,
    doc: &SoulRigDocument,
    output_path: &Path,
) -> Result<ExportPluginOutcome> {
    let prog = spec.program.trim();
    if prog.is_empty() {
        return Err(RigError::Plugin("external exporter program is empty".into()));
    }

    let lower_prog = prog.to_ascii_lowercase();
    let forbidden_shells = [
        "cmd",
        "cmd.exe",
        "powershell",
        "powershell.exe",
        "pwsh",
        "pwsh.exe",
        "sh",
        "bash",
        "zsh",
        "fish",
        "wsl",
        "wsl.exe",
    ];
    let prog_file_name = Path::new(prog)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(prog)
        .to_ascii_lowercase();
    if forbidden_shells.contains(&lower_prog.as_str())
        || forbidden_shells.contains(&prog_file_name.as_str())
    {
        return Err(RigError::Plugin(format!(
            "shell execution '{prog}' is strictly forbidden in SoulRig plugins"
        )));
    }

    let trusted_node = ["node", "node.exe"];
    let trusted_python = ["python", "python.exe", "python3", "python3.exe"];
    let is_node = trusted_node.contains(&lower_prog.as_str());
    let is_python = trusted_python.contains(&lower_prog.as_str());
    let is_runtime = is_node || is_python;

    // 将当前模型写成临时 JSON 供外部导出器读取，由 RAII guard 保证任意退出路径自动清理
    let temp_input = std::env::temp_dir().join(format!(
        "soulrig_export_{}_{}.json",
        loaded.manifest.id,
        uuid::Uuid::new_v4()
    ));
    let mut stripped = doc.clone();
    for t in &mut stripped.textures {
        t.png_bytes.clear();
    }
    fs::write(
        &temp_input,
        serde_json::to_vec(&stripped)
            .map_err(|e| RigError::Plugin(format!("write temp input json failed: {e}")))?,
    )?;
    let _temp_guard = TempFileGuard {
        path: temp_input.clone(),
    };

    let resolved_program: PathBuf;
    let mut resolved_args: Vec<String> = Vec::with_capacity(spec.args.len());

    if is_runtime {
        resolved_program = PathBuf::from(prog);
        let first_arg = spec.args.first().ok_or_else(|| {
            RigError::Plugin(
                "runtime exporter must provide a plugin-local script path as args[0]".into(),
            )
        })?;
        let script_rel = Path::new(first_arg);
        if script_rel.is_absolute() || first_arg.contains("..") {
            return Err(RigError::Plugin(format!(
                "exporter script path '{first_arg}' must be relative inside plugin directory"
            )));
        }
        let joined = loaded.plugin_dir.join(script_rel);
        let meta = fs::symlink_metadata(&joined).map_err(|e| {
            RigError::Plugin(format!("script '{}' not found: {e}", script_rel.display()))
        })?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(RigError::Plugin(format!(
                "exporter script '{}' must be a regular non-symlink file",
                script_rel.display()
            )));
        }
        let canon_script = fs::canonicalize(&joined).map_err(|e| {
            RigError::Plugin(format!("script '{}' not found: {e}", script_rel.display()))
        })?;
        if !canon_script.starts_with(canon_plugin_dir) || !canon_script.is_file() {
            return Err(RigError::Plugin(
                "exporter script escapes plugin directory boundary".into(),
            ));
        }

        let ext = canon_script
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let ext_allowed = if is_node {
            matches!(ext.as_str(), "js" | "mjs" | "cjs")
        } else {
            ext == "py"
        };
        if !ext_allowed {
            return Err(RigError::Plugin(format!(
                "disallowed script extension '.{ext}' for runtime '{prog}'"
            )));
        }

        resolved_args.push(canon_script.to_string_lossy().into_owned());
        for arg in &spec.args[1..] {
            resolved_args.push(substitute_placeholders(arg, &temp_input, output_path));
        }
    } else {
        let exe_rel = Path::new(prog);
        if exe_rel.is_absolute() || prog.contains("..") {
            return Err(RigError::Plugin(format!(
                "custom exporter executable '{prog}' must be a relative path inside plugin directory"
            )));
        }
        let joined = loaded.plugin_dir.join(exe_rel);
        let meta = fs::symlink_metadata(&joined)
            .map_err(|e| RigError::Plugin(format!("executable '{prog}' not found: {e}")))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(RigError::Plugin(format!(
                "exporter executable '{prog}' must be a regular non-symlink file"
            )));
        }
        let canon_exe = fs::canonicalize(&joined)
            .map_err(|e| RigError::Plugin(format!("executable '{prog}' not found: {e}")))?;
        if !canon_exe.starts_with(canon_plugin_dir) || !canon_exe.is_file() {
            return Err(RigError::Plugin(
                "exporter executable escapes plugin directory boundary".into(),
            ));
        }

        let ext = canon_exe
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let forbidden_exts = ["bat", "cmd", "ps1", "vbs", "com", "msi", "scr"];
        if forbidden_exts.contains(&ext.as_str()) {
            return Err(RigError::Plugin(format!(
                "script/batch executable '.{ext}' is forbidden to prevent implicit shell invocation"
            )));
        }
        #[cfg(windows)]
        if ext != "exe" {
            return Err(RigError::Plugin(format!(
                "on Windows custom exporter executable must have '.exe' extension, got '{prog}'"
            )));
        }

        resolved_program = canon_exe;
        for arg in &spec.args {
            resolved_args.push(substitute_placeholders(arg, &temp_input, output_path));
        }
    }

    let timeout = Duration::from_secs(spec.timeout_secs.clamp(1, MAX_EXTERNAL_PLUGIN_TIMEOUT_SECS));
    let mut cmd = Command::new(&resolved_program);
    cmd.args(&resolved_args)
        .current_dir(canon_plugin_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if is_runtime {
        cmd.env_remove("NODE_OPTIONS")
            .env_remove("PYTHONPATH")
            .env_remove("PYTHONSTARTUP")
            .env_remove("PYTHONHOME");
    }

    let mut child = cmd.spawn().map_err(|e| {
        RigError::Plugin(format!(
            "failed to spawn exporter '{}': {e}",
            resolved_program.display()
        ))
    })?;

    // 立即并行排空 stdout / stderr 管道，彻底杜绝子进程写满缓冲区导致 try_wait 死锁
    let stdout_handle = child
        .stdout
        .take()
        .map(|pipe| spawn_pipe_drainer(pipe, MAX_CAPTURED_PIPE_BYTES));
    let stderr_handle = child
        .stderr
        .take()
        .map(|pipe| spawn_pipe_drainer(pipe, MAX_CAPTURED_PIPE_BYTES));

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stdout_handle {
                        let _ = h.join();
                    }
                    if let Some(h) = stderr_handle {
                        let _ = h.join();
                    }
                    return Err(RigError::PluginTimeout(timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = stdout_handle {
                    let _ = h.join();
                }
                if let Some(h) = stderr_handle {
                    let _ = h.join();
                }
                return Err(RigError::Plugin(format!("wait exporter failed: {e}")));
            }
        }
    };

    let stdout_bytes = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        return Err(RigError::Plugin(format!(
            "exporter '{}' exited with status {:?}: {}",
            loaded.manifest.id,
            status.code(),
            stderr.trim()
        )));
    }

    let stdout_s = String::from_utf8_lossy(&stdout_bytes);
    let tail: String = stdout_s
        .chars()
        .rev()
        .take(240)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let bytes_written = fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);

    Ok(ExportPluginOutcome {
        plugin_id: loaded.manifest.id.clone(),
        mode: "external_command".to_string(),
        output_path: output_path.display().to_string(),
        bytes_written,
        stdout_tail: tail,
    })
}

fn substitute_placeholders(arg: &str, input: &Path, output: &Path) -> String {
    arg.replace("{input}", &input.to_string_lossy())
        .replace("{output}", &output.to_string_lossy())
}

fn compute_fingerprint(path: &Path, bytes: &[u8]) -> Result<FileFingerprint> {
    let meta = fs::metadata(path)?;
    let mtime_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Crc32::new();
    h.update(bytes);
    Ok(FileFingerprint {
        mtime_nanos,
        byte_len: bytes.len() as u64,
        crc32: h.finalize(),
    })
}

fn validate_plugin_manifest_schema(manifest: &RigPluginManifest, dir_name: &str) -> Result<()> {
    validate_safe_filename_id(&manifest.id)
        .map_err(|_| RigError::Plugin(format!("invalid plugin id '{}'", manifest.id)))?;
    if manifest.id != dir_name {
        return Err(RigError::Plugin(format!(
            "plugin id '{}' does not match directory name '{dir_name}'",
            manifest.id
        )));
    }

    match manifest.kind {
        RigPluginKind::SemanticPack => {
            let rules_val = manifest.config.get("rules").ok_or_else(|| {
                RigError::Plugin(format!(
                    "semantic_pack '{}' missing required config.rules array",
                    manifest.id
                ))
            })?;
            serde_json::from_value::<Vec<SemanticPackRule>>(rules_val.clone()).map_err(|e| {
                RigError::Plugin(format!(
                    "semantic_pack '{}' invalid config.rules schema: {e}",
                    manifest.id
                ))
            })?;
        }
        RigPluginKind::RigPreset => {
            let cfg =
                serde_json::from_value::<RigPresetConfig>(manifest.config.clone()).map_err(|e| {
                    RigError::Plugin(format!(
                        "rig_preset '{}' invalid config schema: {e}",
                        manifest.id
                    ))
                })?;
            let fields = [
                cfg.hair_flexibility,
                cfg.hair_damping,
                cfg.hair_amplitude,
                cfg.accessory_bounce,
                cfg.head_turn_scale,
                cfg.breath_amplitude,
                cfg.gravity_scale,
            ];
            if !fields.iter().all(|v| v.is_finite() && *v > 0.0) {
                return Err(RigError::Plugin(format!(
                    "rig_preset '{}' config multipliers must be positive finite numbers",
                    manifest.id
                )));
            }
        }
        RigPluginKind::Exporter => {
            if let Some(cmd) = &manifest.command {
                if cmd.program.trim().is_empty() {
                    return Err(RigError::Plugin(format!(
                        "exporter '{}' command.program must not be empty",
                        manifest.id
                    )));
                }
            } else {
                let mode = manifest
                    .config
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("soulrig_json");
                if !matches!(
                    mode,
                    "inochi_json" | "soulrig_json" | "soulrig_binary" | "soulrig_dir"
                ) {
                    return Err(RigError::Plugin(format!(
                        "exporter '{}' unsupported declarative mode '{mode}'",
                        manifest.id
                    )));
                }
            }
        }
        RigPluginKind::Decomposer => {
            if let Some(mode_val) = manifest.config.get("default_mode") {
                let mode = mode_val.as_str().ok_or_else(|| {
                    RigError::Plugin(format!(
                        "decomposer '{}' config.default_mode must be a string",
                        manifest.id
                    ))
                })?;
                if !matches!(
                    mode,
                    "industrial_v4" | "industrial_v3" | "hybrid_cloud" | "local_fast"
                ) {
                    return Err(RigError::Plugin(format!(
                        "decomposer '{}' unsupported default_mode '{mode}'",
                        manifest.id
                    )));
                }
            }
            for dim_key in ["max_dim", "default_max_dim"] {
                if let Some(max_dim_val) = manifest.config.get(dim_key) {
                    let max_dim = max_dim_val.as_u64().ok_or_else(|| {
                        RigError::Plugin(format!(
                            "decomposer '{}' config.{dim_key} must be a positive integer",
                            manifest.id
                        ))
                    })?;
                    if !(256..=2048).contains(&max_dim) {
                        return Err(RigError::Plugin(format!(
                            "decomposer '{}' {dim_key} {max_dim} out of range 256..=2048",
                            manifest.id
                        )));
                    }
                }
            }
            if let Some(ncc_val) = manifest.config.get("min_align_ncc") {
                let ncc = ncc_val.as_f64().ok_or_else(|| {
                    RigError::Plugin(format!(
                        "decomposer '{}' config.min_align_ncc must be a finite number in 0.0..=1.0",
                        manifest.id
                    ))
                })?;
                if !ncc.is_finite() || !(0.0..=1.0).contains(&ncc) {
                    return Err(RigError::Plugin(format!(
                        "decomposer '{}' config.min_align_ncc {ncc} out of range 0.0..=1.0",
                        manifest.id
                    )));
                }
            }
            if let Some(engine_val) = manifest.config.get("industrial_engine") {
                let engine = engine_val.as_str().ok_or_else(|| {
                    RigError::Plugin(format!(
                        "decomposer '{}' config.industrial_engine must be a string",
                        manifest.id
                    ))
                })?;
                if engine.trim().is_empty() {
                    return Err(RigError::Plugin(format!(
                        "decomposer '{}' config.industrial_engine must not be empty",
                        manifest.id
                    )));
                }
            }
            if let Some(slots) = manifest.config.get("cloud_slots") {
                let arr = slots.as_array().ok_or_else(|| {
                    RigError::Plugin(format!(
                        "decomposer '{}' config.cloud_slots must be a string array",
                        manifest.id
                    ))
                })?;
                for item in arr {
                    let s = item.as_str().ok_or_else(|| {
                        RigError::Plugin(format!(
                            "decomposer '{}' cloud_slots entries must be strings",
                            manifest.id
                        ))
                    })?;
                    if !is_valid_decomposer_cloud_slot(s) {
                        return Err(RigError::Plugin(format!(
                            "decomposer '{}' unknown cloud slot '{s}'",
                            manifest.id
                        )));
                    }
                }
            }
            if let Some(prompts_val) = manifest.config.get("plate_prompts") {
                let map = prompts_val.as_object().ok_or_else(|| {
                    RigError::Plugin(format!(
                        "decomposer '{}' config.plate_prompts must be a JSON object",
                        manifest.id
                    ))
                })?;
                for (slot, val) in map {
                    if !is_valid_decomposer_cloud_slot(slot) {
                        return Err(RigError::Plugin(format!(
                            "decomposer '{}' unknown plate_prompts slot '{slot}'",
                            manifest.id
                        )));
                    }
                    let text = val.as_str().ok_or_else(|| {
                        RigError::Plugin(format!(
                            "decomposer '{}' plate_prompts.{slot} must be a string",
                            manifest.id
                        ))
                    })?;
                    if text.trim().is_empty() {
                        return Err(RigError::Plugin(format!(
                            "decomposer '{}' plate_prompts.{slot} must not be empty",
                            manifest.id
                        )));
                    }
                }
            }
            if let Some(py_val) = manifest.config.get("python_executable") {
                validate_decomposer_tool_path_field(
                    &manifest.id,
                    "python_executable",
                    py_val,
                    true,
                    None,
                )?;
            }
            if let Some(script_val) = manifest.config.get("decomposer_script") {
                validate_decomposer_tool_path_field(
                    &manifest.id,
                    "decomposer_script",
                    script_val,
                    false,
                    Some("py"),
                )?;
            }
            if let Some(script_v4_val) = manifest.config.get("decomposer_script_v4") {
                validate_decomposer_tool_path_field(
                    &manifest.id,
                    "decomposer_script_v4",
                    script_v4_val,
                    false,
                    Some("py"),
                )?;
            }
            if let Some(ckpt_val) = manifest.config.get("sam_checkpoint") {
                validate_decomposer_tool_path_field(
                    &manifest.id,
                    "sam_checkpoint",
                    ckpt_val,
                    false,
                    None,
                )?;
            }
        }
    }

    Ok(())
}

fn read_plugin_entry(
    canon_root: &Path,
    plugin_dir: &Path,
    manifest_path: &Path,
) -> Result<LoadedPlugin> {
    let (canon_dir, canon_manifest) =
        verify_plugin_boundaries(canon_root, plugin_dir, manifest_path)?;
    let dir_name = canon_dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| RigError::Plugin("plugin directory has invalid UTF-8 name".into()))?;

    let bytes = fs::read(&canon_manifest)?;
    let manifest: RigPluginManifest = serde_json::from_slice(&bytes)
        .map_err(|e| RigError::Plugin(format!("invalid plugin.json: {e}")))?;
    validate_plugin_manifest_schema(&manifest, dir_name)?;

    let fingerprint = compute_fingerprint(&canon_manifest, &bytes)?;
    Ok(LoadedPlugin {
        manifest,
        plugin_dir: canon_dir,
        manifest_path: canon_manifest,
        root_dir: canon_root.to_path_buf(),
        fingerprint,
    })
}

pub fn path_contains_parent_dir(raw: &str) -> bool {
    Path::new(raw)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || raw.split(['/', '\\']).any(|seg| seg == "..")
}

/// 严格的 Python 可执行文件名白名单：
/// 仅允许 `python`、`python.exe`、`python3`、`python3.exe` 或 `python3.<digits>` / `python3.<digits>.exe`。
pub fn is_allowed_python_filename(file_name: &str) -> bool {
    let lower = file_name.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "python" | "python.exe" | "python3" | "python3.exe") {
        return true;
    }
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    if let Some(minor) = stem.strip_prefix("python3.") {
        !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    }
}

fn validate_decomposer_tool_path_field(
    manifest_id: &str,
    field: &str,
    val: &serde_json::Value,
    require_python_filename: bool,
    required_ext: Option<&str>,
) -> Result<()> {
    let raw = val.as_str().ok_or_else(|| {
        RigError::Plugin(format!(
            "decomposer '{manifest_id}' config.{field} must be a string"
        ))
    })?;
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(RigError::Plugin(format!(
            "decomposer '{manifest_id}' config.{field} must be a non-empty string without control characters"
        )));
    }
    if path_contains_parent_dir(trimmed) {
        return Err(RigError::Plugin(format!(
            "decomposer '{manifest_id}' config.{field} must not contain parent traversal ('..')"
        )));
    }
    let p = Path::new(trimmed);
    let file_name = p
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            RigError::Plugin(format!(
                "decomposer '{manifest_id}' config.{field} must specify a valid file name"
            ))
        })?;
    if require_python_filename && !is_allowed_python_filename(file_name) {
        return Err(RigError::Plugin(format!(
            "decomposer '{manifest_id}' config.{field} '{file_name}' is not an allowed python executable"
        )));
    }
    if let Some(ext_req) = required_ext {
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !ext.eq_ignore_ascii_case(ext_req) {
            return Err(RigError::Plugin(format!(
                "decomposer '{manifest_id}' config.{field} must have .{ext_req} extension"
            )));
        }
    }
    Ok(())
}

pub fn is_valid_decomposer_cloud_slot(slot: &str) -> bool {
    matches!(
        slot,
        "face_clean"
            | "eyes_sclera_clean"
            | "mouth_open_ref"
            | "hair_back_clean"
            | "hair_back_complete"
            | "head_clean_base"
            | "torso_armless_clean"
            | "sclera_openmouth"
            | "front_side_hair"
    )
}

/// 在 `plugins_dir` 中初始化三份声明式内置示例插件（仅当目录/清单不存在时写入，绝不覆盖用户修改）：
/// 1. `yanqing-slow-hair-preset`：慢物理飘逸长发风格预设；
/// 2. `inochi-json-exporter`：开放模型骨架 JSON 导出器范本；
/// 3. `soulrig-hybrid-decomposer`：Phase 2 端云协同单图自动拆层后端配置。
pub fn ensure_builtin_sample_plugins(plugins_dir: impl AsRef<Path>) -> Result<Vec<PathBuf>> {
    let root = plugins_dir.as_ref();
    fs::create_dir_all(root)?;
    let mut created = Vec::new();

    let presets = [
        RigPluginManifest {
            id: "yanqing-slow-hair-preset".to_string(),
            name: "慢物理飘逸长发与灵动发饰预设".to_string(),
            version: "1.0.0".to_string(),
            kind: RigPluginKind::RigPreset,
            enabled: true,
            description: "柔缓低阻尼长发摆动与轻盈饰品弹动预设，适合长发古风/新中式立绘。".to_string(),
            config: serde_json::json!({
                "hair_flexibility": 1.32,
                "hair_damping": 0.74,
                "hair_amplitude": 1.25,
                "accessory_bounce": 1.18,
                "head_turn_scale": 1.0,
                "breath_amplitude": 1.05,
                "gravity_scale": 0.88
            }),
            command: None,
        },
        RigPluginManifest {
            id: "inochi-json-exporter".to_string(),
            name: "开放模型 JSON 导出器（Inochi 风格范本）".to_string(),
            version: "1.0.0".to_string(),
            kind: RigPluginKind::Exporter,
            enabled: true,
            description: "声明式开放骨架/网格/参数 JSON 导出器示例，便于对接外部 2D 运行时。".to_string(),
            config: serde_json::json!({
                "mode": "inochi_json",
                "pretty": true
            }),
            command: None,
        },
        RigPluginManifest {
            id: "soulrig-hybrid-decomposer".to_string(),
            name: "SoulRig 端云协同单图自动拆层器".to_string(),
            version: "1.0.0".to_string(),
            kind: RigPluginKind::Decomposer,
            enabled: true,
            description: "端云协同单图自动拆层后端：支持纯 Rust 动漫解剖定位、多尺度梯度 NCC 亚像素配准、Reinhard 色彩校准与 4 路盲区定向补全。".to_string(),
            config: serde_json::json!({
                "default_mode": "hybrid_cloud",
                "max_dim": 1024,
                "cloud_slots": [
                    "face_clean",
                    "eyes_sclera_clean",
                    "mouth_open_ref",
                    "hair_back_clean"
                ],
                "min_align_ncc": 0.25
            }),
            command: None,
        },
    ];

    for manifest in presets {
        let dir = root.join(&manifest.id);
        let path = dir.join("plugin.json");
        if !path.exists() {
            fs::create_dir_all(&dir)?;
            let bytes = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| RigError::Plugin(format!("serialize builtin plugin failed: {e}")))?;
            fs::write(&path, bytes)?;
            created.push(path);
        }
    }

    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seethrough_industrial_v3_manifest_schema_validates_and_rejects_invalid_entries() {
        let tmp = std::env::temp_dir().join(format!(
            "soulrig_plugins_v3_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let extra = tmp.join("extra_plugins");
        let v3_dir = extra.join("seethrough-industrial-v3");
        fs::create_dir_all(&v3_dir).unwrap();

        let v3_manifest = serde_json::json!({
            "id": "seethrough-industrial-v3",
            "name": "See-through + 云端多Provider 31层 Live2D 工业拆件引擎 v3",
            "version": "3.0.0",
            "kind": "decomposer",
            "enabled": true,
            "description": "工业31层端云协同拆件引擎",
            "config": {
                "default_mode": "industrial_v3",
                "industrial_engine": "seethrough_cloud_v3",
                "default_max_dim": 1536,
                "max_dim": 2048,
                "min_align_ncc": 0.45,
                "cloud_slots": [
                    "hair_back_complete",
                    "head_clean_base",
                    "torso_armless_clean",
                    "sclera_openmouth",
                    "front_side_hair"
                ],
                "plate_prompts": {
                    "hair_back_complete": "custom back hair prompt override"
                },
                "supports_provider_override": true
            }
        });
        fs::write(
            v3_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&v3_manifest).unwrap(),
        )
        .unwrap();

        // 也验证非法 mode / 非法 slot / 超界 max_dim 仍被严格拒绝
        let bad_cases = [
            (
                "bad-v3-mode",
                serde_json::json!({
                    "id": "bad-v3-mode",
                    "name": "Bad Mode",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "default_mode": "turbo_magic" }
                }),
            ),
            (
                "bad-v3-slot",
                serde_json::json!({
                    "id": "bad-v3-slot",
                    "name": "Bad Slot",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "cloud_slots": ["hair_back_complete", "invented_slot"] }
                }),
            ),
            (
                "bad-v3-dim",
                serde_json::json!({
                    "id": "bad-v3-dim",
                    "name": "Bad Dim",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "max_dim": 4096 }
                }),
            ),
        ];
        let primary = tmp.join("rig-plugins");
        fs::create_dir_all(&primary).unwrap();
        for (id, val) in &bad_cases {
            let d = primary.join(id);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("plugin.json"), serde_json::to_vec_pretty(val).unwrap()).unwrap();
        }

        let mut host = RigPluginHost::new(&primary).with_extra_plugins_dir(&extra);
        let report = host.reload().expect("reload plugins");
        assert_eq!(report.errors.len(), bad_cases.len(), "errors: {:?}", report.errors);
        assert!(host.get("seethrough-industrial-v3").is_some());
        assert!(host.get("bad-v3-mode").is_none());
        assert!(host.get("bad-v3-slot").is_none());
        assert!(host.get("bad-v3-dim").is_none());

        // 验证次级目录插件也能正常持久化切换启停
        let toggled = host.set_enabled("seethrough-industrial-v3", false).unwrap();
        assert!(!toggled.enabled);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn decomposer_tool_paths_reject_parent_traversal_and_non_python_executables() {
        let tmp = std::env::temp_dir().join(format!(
            "soulrig_plugin_sec_test_{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();

        assert!(is_allowed_python_filename("python"));
        assert!(is_allowed_python_filename("python.exe"));
        assert!(is_allowed_python_filename("python3"));
        assert!(is_allowed_python_filename("python3.exe"));
        assert!(is_allowed_python_filename("python3.11"));
        assert!(is_allowed_python_filename("PYTHON3.12.EXE"));
        assert!(!is_allowed_python_filename("mshta.exe"));
        assert!(!is_allowed_python_filename("cmd.exe"));
        assert!(!is_allowed_python_filename("python.bat"));
        assert!(!is_allowed_python_filename("python3.exe.bat"));
        assert!(!is_allowed_python_filename("python3."));
        assert!(!is_allowed_python_filename("python3.11a.exe"));

        let bad_cases = [
            (
                "bad-py-mshta",
                serde_json::json!({
                    "id": "bad-py-mshta",
                    "name": "Bad Py",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "python_executable": "C:\\Windows\\System32\\mshta.exe" }
                }),
            ),
            (
                "bad-py-parent",
                serde_json::json!({
                    "id": "bad-py-parent",
                    "name": "Bad Py Parent",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "python_executable": "/opt/studio/venv/../bin/python.exe" }
                }),
            ),
            (
                "bad-script-parent",
                serde_json::json!({
                    "id": "bad-script-parent",
                    "name": "Bad Script Parent",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "decomposer_script": "/opt/studio/tools/../evil.py" }
                }),
            ),
            (
                "bad-script-ext",
                serde_json::json!({
                    "id": "bad-script-ext",
                    "name": "Bad Script Ext",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "decomposer_script": "/opt/studio/tools/run.bat" }
                }),
            ),
            (
                "bad-script-v4-parent",
                serde_json::json!({
                    "id": "bad-script-v4-parent",
                    "name": "Bad Script V4 Parent",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "decomposer_script_v4": "/opt/studio/tools/../evil_v4.py" }
                }),
            ),
            (
                "bad-script-v4-ext",
                serde_json::json!({
                    "id": "bad-script-v4-ext",
                    "name": "Bad Script V4 Ext",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "decomposer_script_v4": "/opt/studio/tools/run_v4.cmd" }
                }),
            ),
            (
                "bad-ckpt-parent",
                serde_json::json!({
                    "id": "bad-ckpt-parent",
                    "name": "Bad Ckpt Parent",
                    "version": "1.0.0",
                    "kind": "decomposer",
                    "enabled": true,
                    "config": { "sam_checkpoint": "/opt/studio/models/../checkpoint.pt" }
                }),
            ),
        ];

        for (id, val) in &bad_cases {
            let d = tmp.join(id);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("plugin.json"), serde_json::to_vec_pretty(val).unwrap()).unwrap();
        }

        let good_dir = tmp.join("good-v3-paths");
        fs::create_dir_all(&good_dir).unwrap();
        fs::write(
            good_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "id": "good-v3-paths",
                "name": "Good V3 Paths",
                "version": "3.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": {
                    "default_mode": "industrial_v3",
                    "python_executable": "/opt/studio/venv/bin/python3.11.exe",
                    "decomposer_script": "/opt/studio/tools/see-through/soulrig_v3_industrial_decomposer.py",
                    "sam_checkpoint": "/opt/studio/models/seethrough/checkpoint-18000.pt"
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let good_v4_dir = tmp.join("good-v4-paths");
        fs::create_dir_all(&good_v4_dir).unwrap();
        fs::write(
            good_v4_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "id": "good-v4-paths",
                "name": "Good V4 Paths",
                "version": "4.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": {
                    "default_mode": "industrial_v4",
                    "max_dim": 2048,
                    "python_executable": "/opt/studio/venv/bin/python3.11.exe",
                    "decomposer_script_v4": "/opt/studio/tools/see-through/soulrig_v4_industrial_decomposer.py",
                    "sam_checkpoint": "/opt/studio/models/seethrough/checkpoint-18000.pt"
                }
            }))
            .unwrap(),
        )
        .unwrap();

        let mut host = RigPluginHost::new(&tmp);
        let report = host.reload().expect("reload");
        assert_eq!(report.errors.len(), bad_cases.len(), "errors: {:?}", report.errors);
        for (id, _) in &bad_cases {
            assert!(host.get(id).is_none(), "{id} must be rejected");
        }
        assert!(host.get("good-v3-paths").is_some());
        assert!(host.get("good-v4-paths").is_some());

        let _ = fs::remove_dir_all(&tmp);
    }
}
