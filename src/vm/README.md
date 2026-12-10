# Soul VM — AgentSoul 内置虚拟机技术方案书 v1.1

> **定位**：AgentSoul 内生的原生子系统（「灵魂电脑」），而非外挂或兼容第三方虚拟机软件。用户可在原生桌面端可视化接管，Soul 可在**用户不打开可视化界面的情况下静默后台常驻使用**（含命令执行、读取屏幕与键鼠操控）。

---

## 1. 已拍板的核心规格

| 维度 | 决议 |
|---|---|
| **产品形态** | AgentSoul 内部原生模块（`src/vm/` + 原生工作台），QEMU 引擎静默托管，不要求用户单独装 VMware/VirtualBox |
| **引擎获取** | **按需下载**（不打进安装包），首次使用时拉取精简 `x86_64` 包并校验 SHA256，支持断点续传 |
| **镜像策略** | **不内置系统镜像**，保持客户端极致轻量，由用户自由导入本地 `.iso`（可选支持用户自行拉取云镜像） |
| **存储路径** | 默认落在 `<dataDir>/vms/`（引擎在 `<dataDir>/runtime/qemu/`），支持用户在设置中**自定义任意盘符或目录** |
| **宿主平台** | v1 优先完整支持 **Windows 宿主**（WHPX + JobObject），进程托管层做平台抽象以便后续扩展 macOS/Linux |
| **运行模式** | 支持**静默后台常驻（Headless）**：关闭可视化窗口不关闭虚拟机，Soul 仍可全功能操控 |

---

## 2. 总体架构

```mermaid
flowchart TD
    subgraph UI["AgentSoul 原生桌面端 (Rust / egui)"]
        VMPanel["Soul VM 工作台 (可随时关闭，不影响后台 VM)"]
        ScreenUI["可视化画面 (VNC / 独立窗，按需连接)"]
    end

    subgraph Core["AgentSoul Core (Node.js · src/vm/)"]
        Manager["VM Manager (全局多 VM 资源账本 / 生命周期 / 空间看门狗)"]
        QMP["QMP 控制通道 (screendump 截屏 / input-send-event 键鼠 / savevm)"]
        NetCtrl["可控网关 (离线 / 受控 NAT / 端口转发)"]
        Tools["Soul 原生工具集 (权限分级 + 审计日志)"]
    end

    subgraph Runtime["隐形托管引擎层 (<dataDir>/runtime/qemu/)"]
        QEMU["qemu-system-x86_64 (WHPX 加速 / TCG 降级)"]
        QGA["QEMU Guest Agent (virtio-serial 通道)"]
        VNC["本地回环 VNC (127.0.0.1:59xx)"]
    end

    subgraph Storage["可变存储与镜像 (<dataDir>/vms/ 或自定义路径)"]
        Disk["qcow2 动态稀疏盘 (discard=unmap 防泄漏)"]
        ISO["用户导入的 .iso 镜像"]
    end

    VMPanel <-->|HTTP API| Manager
    ScreenUI -.->|按需连接 VNC| VNC
    Manager --> QMP
    Manager --> NetCtrl
    Manager --> Tools
    Manager -->|JobObject 托管| QEMU
    QMP <-->|本地 Socket| QEMU
    Tools <--> QGA
    QEMU --- QGA
    QEMU --- VNC
    QEMU --- Disk
    QEMU --- ISO
```

---

## 3. 核心技术决议（M1–M3 细化）

### 3.1 Soul 静默后台使用（无头常驻 + 画面/键鼠操控）
**可行性结论：完全可行，且不依赖可视化界面打开。**
- **UI 与虚拟机解耦**：虚拟机进程由 Core 托管，默认以 **无头/后台常驻模式** 运行。用户关闭「Soul VM」窗口或最小化客户端，虚拟机**不会自动关闭**；用户随时可以点「打开画面」连上 VNC 旁观或接管，关窗即断开画面流。
- **后台读屏（不依赖 VNC 窗口）**：通过 **QMP（QEMU Machine Protocol）的 `screendump` 命令**直接从虚拟显卡帧缓冲导出 PPM/PNG 图像供多模态模型读取，画质清晰、时序可控、零窗口依赖。
- **后台键鼠操控**：通过 **QMP `input-send-event`** 直接向虚拟机注入绝对坐标鼠标移动/点击、滚轮和键盘事件，即使无界面也能完整操作桌面软件。
- **后台命令执行（通道优先级写死）**：
  1. **首选**：**QEMU Guest Agent（QGA）**（经 `virtio-serial` 通道，免配网络、断网也能用）；
  2. **降级兜底**：串口控制台 / 本地映射 SSH（用于未安装 QGA 的自定义 ISO 系统）。

### 3.2 可变存储空间 + 宿主机实时双重约束 + 防空间泄漏
**可行性结论：完全可行，通过三层机制联合兜底。**
1. **动态按需占用（可变存储）**：
   - 采用 `qcow2` 稀疏镜像格式。例如上限设为 `30 GB`，系统内仅写入 `3 GB` 时，宿主机磁盘实际只占约 `3 GB`，剩余 `27 GB` 绝不白白预占。
2. **双重实时空间约束（防撑爆宿主机）**：
   - **第一重（逻辑上限）**：虚拟磁盘最大容量不超过用户设定的 `diskGb`（如 30 GB）；
   - **第二重（宿主机物理余量看门狗）**：开机前检查存储目录所在盘符的可用空间；运行中每 10~30 秒轮询宿主机剩余空间，若可用空间低于安全红线（如 `< 2 GB` 或 `< 5%`），立即向 UI 告警并暂停高写入任务（必要时通过 QMP `stop` 挂起 VM 保护宿主机不崩溃）。
3. **解决空间泄漏（删文件后外部体积不缩小）**：
   - 启动参数对虚拟磁盘显式开启 **`discard=unmap,detect-zeroes=unmap`**（配合 `virtio-scsi` 或支持 discard 的 `virtio-blk`）；
   - 当虚拟机内部删除文件并触发 Trim（Linux `fstrim` / Windows 自动优化驱动器）时，QEMU 会实时把空闲块打洞释放回宿主机文件系统；
   - 关机状态下额外提供一键 **「压缩整理磁盘」**（`qemu-img convert -O qcow2`）彻底回收碎片空间。

### 3.3 Windows ISO 免驱装机策略
- **问题**：Windows 安装程序默认不含 `virtio` 驱动，直接挂 `virtio-blk` 会找不到硬盘。
- **方案**：在新建 VM 时提供硬件预设切换：
  - **Linux 高性能模式（默认）**：`virtio-scsi`（支持 `discard=unmap`）+ `virtio-net-pci`；
  - **Windows 兼容免驱模式**：`AHCI/SATA` 磁盘 + `e1000e` 网卡（零额外驱动即可直接识别硬盘与网络完成安装，同时保留挂载 `virtio-win.iso` 的高级选项）。

### 3.4 快照与回滚语义
- **M1/M2 采用 `qcow2` 内部快照 + 暂停/关机安全语义**：
  - 高危操作前自动打保护快照（运行中先通过 QMP `stop` 暂停再 `savevm`，确保文件系统一致；回滚时暂停并 `loadvm` 恢复）；
  - 不盲目承诺“零停顿 1 秒热回滚”，优先保证数据不损坏；后续有需要再评估外部快照链（overlay）。

### 3.5 全局多 VM 资源账本与安全边界
- **全局资源配额**：`SoulVmManager` 维护所有运行中 VM 的总核数与总内存账本，单台及多台合计均不得超过宿主机总内存的 **60%** 与总线程的 **75%**，防止多开导致宿主机卡死。
- **三级可控网络**：
  1. `offline`（`-nic none`）：完全断网；
  2. `nat`（受控用户态 NAT）：允许出网，默认阻断 VM 访问宿主机敏感管理端口；
  3. 端口转发：仅允许显式映射至 `127.0.0.1`。
- **高危工具分级与审计**：`vm_delete`、`vm_exec`、`vm_input` 全部记入审计日志；`vm_delete` 等破坏性操作要求二次确认或前置自动快照。
- **安全声明**：虚拟机隔离可大幅降低但不能绝对消除逃逸风险，宿主机侧仍应以最小权限运行 AgentSoul。

### 3.6 引擎按需下载与 WHPX 降级提示
- **按需下载**：首次使用虚拟机时从官方/镜像源按需拉取精简 `x86_64` 包（约 80~150 MB），强制 **SHA256 校验** 并支持断点续传。
- **WHPX 提示**：若宿主机未开启 Windows WHPX，UI 顶部明确提示「当前为 TCG 软件模拟，性能受限（跑 Windows 会较慢），建议开启 Windows 虚拟机监控程序平台」。

---

## 4. 分阶段路线图

- **Phase 1（M1，已完成核心骨架）**：`src/vm/manager.mjs`、`http.mjs`、`tools.mjs` 已落地，实现存储目录自定义、`qcow2` 动态磁盘、可控网关、快照与 7 个合规原生工具。
- **Phase 1.5（M1 加固）**：补齐 QMP 通道（`screendump` / `input-send-event` / 暂停快照）、`discard=unmap` 防空间泄漏、宿主机余量实时看门狗、Windows 免驱预设、全局多 VM 资源账本与 QEMU 按需下载校验。
- **Phase 2（M2，已上线初版工作台）**：原生桌面端「Soul VM」工作台，支持环境探测、自定义存储、新建/导入 ISO、硬件滑块、启停与快照。
- **Phase 3（M3）**：内嵌 VNC 实时画面（预留 SPICE / 共享内存升级口），实现用户随时旁观/接管与 Soul 静默后台视觉操控无缝切换。
