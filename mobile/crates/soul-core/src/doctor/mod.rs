//! 自检 doctor（DESIGN.md §2.7、§7.2）。
//!
//! - 四级状态：ok / warn / error / pending，外加只作说明的 info。**跳过不等于通过**：
//!   还没实现的检查项、快检时跳过的深检项一律是 pending，不算 ok，界面要单独显示。
//! - 总判定只看真正跑过的项：有 error 即 error，否则有 warn 即 warn，否则 ok；pending 和 info 不计入。
//! - 检查项的标签、说明都来自这张注册表，不在别处硬编码（SANDBOX 判据「工具不许编造」）。
//! - 每个已实现的检查项都必须有一对好/坏样本（SANDBOX 判据「判据本身要先被验证」），见测试。

use std::fs;
use std::io;
use std::path::Path;
use std::time::Instant;

use serde::Serialize;

use crate::authority;
use crate::clock::now_local_iso;
use crate::fsx::atomic_write;
use crate::install_marker::{self, InstallMarker};
use crate::ledger::Ledger;
use crate::paths::Paths;
use crate::skeleton::{DIRS, EMPTY_FILES, TEMPLATES};

pub mod memory;
pub mod p4;
pub use p4::{Diagnosis, diagnose};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Error,
    Pending,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Fast,
    Deep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckItem {
    pub id: String,
    pub label: String,
    pub status: Status,
    pub detail: String,
    pub evidence: Vec<String>,
    pub deep: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub ok: u32,
    pub warn: u32,
    pub error: u32,
    pub pending: u32,
    pub info: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub at: String,
    pub mode: Mode,
    pub overall: Status,
    pub counts: Counts,
    pub ms: u64,
    pub checks: Vec<CheckItem>,
}

/// 密钥的状况（由引擎逐个解密核对后传进来；doctor 本身不碰 Keystore）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretsHealth {
    /// 存了几个密钥。
    pub slots: u32,
    /// 解不开的槽位（只有名字，没有任何密钥内容）。
    pub unreadable: Vec<String>,
}

/// 当前供应商能不能用（由引擎传进来）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmSummary {
    pub provider: String,
    pub model: String,
    pub ready: bool,
    pub keyless: bool,
    /// 不能用的原因。
    pub reason: Option<String>,
}

/// 体检时能看到的东西。
pub struct Context<'a> {
    pub paths: &'a Paths,
    pub ledger: Option<&'a Ledger>,
    /// 存储空间的 (warn, error) 阈值，字节。
    pub storage_thresholds: (u64, u64),
    /// 能不能往数据根写探针。整体只读（别人拿着单写锁）时为 false：一个字节都不写，
    /// 「可写」和「原子写」两项报 pending（跳过不等于通过）。
    pub write_probes: bool,
    pub secrets: Option<SecretsHealth>,
    pub llm: Option<LlmSummary>,
}

impl<'a> Context<'a> {
    pub fn new(paths: &'a Paths, ledger: Option<&'a Ledger>) -> Self {
        Self {
            paths,
            ledger,
            storage_thresholds: (50 * 1024 * 1024, 10 * 1024 * 1024),
            write_probes: true,
            secrets: None,
            llm: None,
        }
    }

    /// 整体只读时用：不写探针。
    pub fn read_only(mut self) -> Self {
        self.write_probes = false;
        self
    }
}

pub struct Outcome {
    pub status: Status,
    pub detail: String,
    pub evidence: Vec<String>,
}

pub(crate) fn out(status: Status, detail: impl Into<String>, evidence: Vec<String>) -> Outcome {
    Outcome { status, detail: detail.into(), evidence }
}

pub type CheckFn = fn(&Context<'_>, Mode) -> Outcome;

pub struct CheckDef {
    pub id: &'static str,
    pub label: &'static str,
    /// 只在深检时跑。
    pub deep: bool,
    /// 哪个阶段落地（已实现的写 P1）。
    pub phase: &'static str,
    pub run: Option<CheckFn>,
}

const fn todo(id: &'static str, label: &'static str, deep: bool, phase: &'static str) -> CheckDef {
    CheckDef { id, label, deep, phase, run: None }
}

/// 检查项注册表。六层登记里每条失败模式指向的检查项都必须在这里（见 layers 的测试）。
pub const REGISTRY: &[CheckDef] = &[
    CheckDef { id: "paths", label: "数据根与目录", deep: false, phase: "P1", run: Some(check_paths) },
    CheckDef { id: "atomic", label: "原子写", deep: false, phase: "P1", run: Some(check_atomic) },
    CheckDef { id: "install", label: "安装标记", deep: false, phase: "P1", run: Some(check_install) },
    CheckDef { id: "assets", label: "骨架与模板", deep: false, phase: "P1", run: Some(check_assets) },
    // id「mo」是协议（和电脑端一致）；标签是给人看的，soul-ffi 会换成用户起的账本名
    CheckDef { id: "mo", label: "账本", deep: false, phase: "P1", run: Some(check_mo) },
    CheckDef { id: "authority", label: "未登记的落盘", deep: false, phase: "P1", run: Some(check_authority) },
    CheckDef { id: "storage", label: "存储空间", deep: false, phase: "P1", run: Some(check_storage) },
    CheckDef { id: "secrets", label: "密钥能否解开", deep: false, phase: "P2", run: Some(check_secrets) },
    CheckDef { id: "net", label: "LLM 连通（不计入总判定）", deep: false, phase: "P2", run: Some(check_net) },
    CheckDef { id: "sessions", label: "会话日志", deep: false, phase: "P3", run: Some(p4::check_sessions) },
    todo("tools", "工具与守卫", false, "P5"),
    CheckDef { id: "sandbox", label: "工具沙盒", deep: false, phase: "P3", run: Some(p4::check_sandbox) },
    CheckDef { id: "loop", label: "绕圈与空转（换气）", deep: false, phase: "P3", run: Some(p4::check_loop) },
    CheckDef { id: "clock", label: "时钟", deep: false, phase: "P4", run: Some(p4::check_clock) },
    // 记忆类（内核#R-25，FFI 17 之后）：见 memory.rs
    CheckDef { id: "doorsign", label: "门牌：压缩后的回取链", deep: true, phase: "P5", run: Some(memory::check_doorsign) },
    CheckDef { id: "compaction", label: "压缩产物结构", deep: true, phase: "P5", run: Some(memory::check_compaction) },
    CheckDef { id: "index", label: "检索索引", deep: false, phase: "P4", run: Some(p4::check_index) },
    CheckDef { id: "self", label: "SELF 推送层", deep: false, phase: "P4", run: Some(p4::check_self) },
    CheckDef { id: "heartbeat", label: "心跳", deep: false, phase: "P4", run: Some(p4::check_heartbeat) },
    CheckDef { id: "hot", label: "热记忆上限", deep: false, phase: "P5", run: Some(memory::check_hot) },
    CheckDef { id: "identity", label: "身份判据（lead 代次）", deep: false, phase: "P5", run: Some(memory::check_identity) },
    CheckDef { id: "anchor", label: "门牌可回取", deep: false, phase: "P5", run: Some(memory::check_anchor) },
    CheckDef { id: "events", label: "事件层", deep: false, phase: "P4", run: Some(p4::check_events) },
    CheckDef { id: "vital", label: "预算与水位", deep: false, phase: "P4", run: Some(p4::check_vital) },
    todo("archive", "档案门面", false, "P5"),
    todo("migrate", "升级迁移", false, "P5"),
];

/// 不计入总判定的检查项（DESIGN.md §2.7：`net` 不计入）。
pub const NOT_IN_OVERALL: &[&str] = &["net"];

pub fn run(ctx: &Context<'_>, mode: Mode) -> Report {
    let started = Instant::now();
    let mut checks = Vec::with_capacity(REGISTRY.len());
    let mut counts = Counts::default();
    let mut worst = Status::Ok;
    for def in REGISTRY {
        let o = match def.run {
            None => out(Status::Pending, format!("尚未实现，计划在 {} 落地", def.phase), vec![]),
            Some(_) if def.deep && mode == Mode::Fast => out(Status::Pending, "待深检", vec![]),
            Some(f) => f(ctx, mode),
        };
        match o.status {
            Status::Ok => counts.ok += 1,
            Status::Warn => counts.warn += 1,
            Status::Error => counts.error += 1,
            Status::Pending => counts.pending += 1,
            Status::Info => counts.info += 1,
        }
        if !NOT_IN_OVERALL.contains(&def.id) {
            worst = match (worst, o.status) {
                (_, Status::Error) | (Status::Error, _) => Status::Error,
                (_, Status::Warn) | (Status::Warn, _) => Status::Warn,
                (w, _) => w,
            };
        }
        checks.push(CheckItem {
            id: def.id.into(),
            label: def.label.into(),
            status: o.status,
            detail: o.detail,
            evidence: o.evidence,
            deep: def.deep,
        });
    }
    Report { at: now_local_iso(), mode, overall: worst, counts, ms: started.elapsed().as_millis() as u64, checks }
}

// —— 各检查项 ——

fn check_paths(ctx: &Context<'_>, _: Mode) -> Outcome {
    let root = ctx.paths.root();
    let missing: Vec<String> = DIRS.iter().filter(|d| !root.join(d).is_dir()).map(|d| d.to_string()).collect();
    if !ctx.write_probes {
        return if missing.is_empty() {
            out(Status::Pending, format!("整体只读：{} 个目录齐全，没有做写探针", DIRS.len()), vec![])
        } else {
            out(Status::Error, format!("缺少 {} 个目录", missing.len()), missing)
        };
    }
    // 判据落到「真的写进去一次」，不能只看目录在不在（v4 portable 的做法）
    let probe = root.join(".write-probe");
    let writable = fs::write(&probe, b"ok").and_then(|_| fs::remove_file(&probe));
    match (missing.is_empty(), writable) {
        (_, Err(e)) => out(Status::Error, "数据根不可写", vec![format!("写探针失败：{e}")]),
        (false, Ok(())) => out(Status::Error, format!("缺少 {} 个目录", missing.len()), missing),
        (true, Ok(())) => out(Status::Ok, format!("数据根可写，{} 个目录齐全", DIRS.len()), vec![]),
    }
}

fn check_atomic(ctx: &Context<'_>, _: Mode) -> Outcome {
    if !ctx.write_probes {
        return out(Status::Pending, "整体只读：没有做原子写探针", vec![]);
    }
    let probe = ctx.paths.root().join(".atomic-probe");
    let content = format!("probe-{}", std::process::id());
    let result = atomic_write(&probe, content.as_bytes()).and_then(|_| fs::read(&probe)).and_then(|back| {
        fs::remove_file(&probe)?;
        if back == content.as_bytes() { Ok(()) } else { Err(io::Error::other("读回的内容与写入的不一致")) }
    });
    match result {
        Ok(()) => out(Status::Ok, "临时文件 → sync_all → 改名 → 读回，一致", vec![]),
        Err(e) => out(Status::Error, "原子写失败", vec![e.to_string()]),
    }
}

fn check_install(ctx: &Context<'_>, _: Mode) -> Outcome {
    let path = ctx.paths.install_marker();
    match fs::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => out(Status::Error, "install.json 不存在", vec![path.display().to_string()]),
        Err(e) => out(Status::Error, "install.json 读不出来", vec![e.to_string()]),
        Ok(bytes) => match serde_json::from_slice::<InstallMarker>(&bytes) {
            Err(e) => out(Status::Error, "install.json 解析不了", vec![e.to_string()]),
            Ok(m) if m.skeleton_version < install_marker::SKELETON_VERSION => out(
                Status::Warn,
                format!("骨架版本落后：{} < {}", m.skeleton_version, install_marker::SKELETON_VERSION),
                vec![format!("firstInstalledAt={}", m.first_installed_at)],
            ),
            Ok(m) => out(Status::Ok, format!("首次安装于 {}，骨架 v{}", m.first_installed_at, m.skeleton_version), vec![]),
        },
    }
}

fn check_assets(ctx: &Context<'_>, _: Mode) -> Outcome {
    let root = ctx.paths.root();
    let mut missing: Vec<String> = TEMPLATES.iter().filter(|t| !root.join(t.path).exists()).map(|t| t.path.to_string()).collect();
    missing.extend(EMPTY_FILES.iter().filter(|f| !root.join(f).exists()).map(|f| f.to_string()));
    if missing.is_empty() {
        out(Status::Ok, format!("{} 份模板和 {} 个热记忆文件齐全", TEMPLATES.len(), EMPTY_FILES.len()), vec![])
    } else {
        out(Status::Warn, format!("缺少 {} 份骨架文件", missing.len()), missing)
    }
}

fn check_mo(ctx: &Context<'_>, mode: Mode) -> Outcome {
    let Some(ledger) = ctx.ledger else {
        return out(Status::Error, "账本没有打开", vec![]);
    };
    let h = ledger.health();
    if let Some(reason) = h.read_only {
        return out(Status::Error, "账本处于只读", vec![reason]);
    }
    if h.rows == 0 {
        return out(Status::Warn, "账本为空：首装种子没有写成", vec![]);
    }
    if mode == Mode::Deep {
        // 深检：从磁盘重新读一遍，确认与内存一致
        match Ledger::open_read_only(&ctx.paths.ledger_dir(), &ctx.paths.import_batches(), "doctor 深检") {
            Ok(fresh) if fresh.health().read_only.as_deref() != Some("doctor 深检") => {
                return out(Status::Error, "从磁盘重读时校验失败", fresh.health().read_only.into_iter().collect());
            }
            Ok(fresh) if fresh.len() != ledger.len() => {
                return out(Status::Error, "磁盘上的行数与内存不一致", vec![format!("磁盘 {}，内存 {}", fresh.len(), ledger.len())]);
            }
            Ok(_) => {}
            Err(e) => return out(Status::Error, "深检时读不出账本", vec![e.to_string()]),
        }
    }
    out(Status::Ok, format!("{} 行，{} 段，哈希链完整", h.rows, h.segments), h.recovered)
}

fn check_authority(ctx: &Context<'_>, _: Mode) -> Outcome {
    match authority::scan_unregistered(ctx.paths.root()) {
        Ok(list) if list.is_empty() => out(Status::Ok, "每个落盘文件都归得到一种身份", vec![]),
        Ok(list) => out(
            Status::Warn,
            format!("{} 个未登记的落盘：可能成了第二个真源", list.len()),
            list.into_iter().take(20).collect(),
        ),
        Err(e) => out(Status::Error, "扫描数据根失败", vec![e.to_string()]),
    }
}

fn check_storage(ctx: &Context<'_>, _: Mode) -> Outcome {
    let (warn, error) = ctx.storage_thresholds;
    match free_bytes(ctx.paths.root()) {
        Ok(Some(free)) if free < error => out(Status::Error, format!("剩余空间只有 {} MB，账本应转为只读", free / 1_048_576), vec![]),
        Ok(Some(free)) if free < warn => out(Status::Warn, format!("剩余空间只有 {} MB", free / 1_048_576), vec![]),
        Ok(Some(free)) => out(Status::Ok, format!("剩余 {} MB", free / 1_048_576), vec![]),
        Ok(None) => out(Status::Info, "当前平台不检查存储空间", vec![]),
        Err(e) => out(Status::Error, "读不到存储空间", vec![e.to_string()]),
    }
}

fn check_secrets(ctx: &Context<'_>, _: Mode) -> Outcome {
    let Some(h) = &ctx.secrets else {
        return out(Status::Info, "这次体检没有带上密钥状态", vec![]);
    };
    if !h.unreadable.is_empty() {
        return out(
            Status::Error,
            format!("{} 个密钥解不开：需要重新输入（换机、恢复出厂或 Keystore 被清空都会这样）", h.unreadable.len()),
            h.unreadable.iter().map(|s| format!("槽位 {s}")).collect(),
        );
    }
    if h.slots == 0 {
        out(Status::Ok, "还没有保存任何密钥", vec![])
    } else {
        out(Status::Ok, format!("{} 个密钥都能解开", h.slots), vec![])
    }
}

fn check_net(ctx: &Context<'_>, _: Mode) -> Outcome {
    let Some(l) = &ctx.llm else {
        return out(Status::Info, "这次体检没有带上供应商状态", vec![]);
    };
    if l.ready {
        let how = if l.keyless { "本机或局域网服务，免 key" } else { "已存 key" };
        out(Status::Info, format!("当前供应商 {}（模型 {}）已配好（{how}）；快检不联网，联网请用「测试连接」", l.provider, l.model), vec![])
    } else {
        let why = l.reason.clone().unwrap_or_else(|| "还没配好".into());
        out(Status::Warn, format!("当前供应商 {} 还不能用：{why}", l.provider), vec![why])
    }
}

/// 数据根所在分区的剩余空间（`storage` 的占用统计也用它）。
#[cfg(unix)]
pub(crate) fn free_bytes(p: &Path) -> io::Result<Option<u64>> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(p.as_os_str().as_bytes()).map_err(io::Error::other)?;
    // SAFETY: statvfs 只写入我们给的结构体；路径是合法的 C 字符串。
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut s) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    #[allow(clippy::unnecessary_cast)]
    Ok(Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64)))
}

#[cfg(not(unix))]
pub(crate) fn free_bytes(_p: &Path) -> io::Result<Option<u64>> {
    Ok(None)
}

#[cfg(test)]
mod tests;
