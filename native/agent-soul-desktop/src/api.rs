use crate::config::validate_target_url;
use crate::models::{
    AnswerQuestionResponse, AttachmentRefDto, AttachmentStageResponseDto, AurabotStatusResponse,
    AutonomyResponse, AvatarsListResponse,
    CleanupResponse, ConfigSaveResponse, ConfigViewResponse, DiagnoseResponse, DiaryDocResponse,
    DiaryListResponse, DshTurboStatusResponse, DualCoreStatusResponse, EchoAuthorityViewResponse,
    EchoDoctorResponse, EchoGraphResponse, EchoLiveResponse, EchoOpenResponse, EchoSearchResponse,
    EchoSentinelResponse, EventsResponse, FederationDeliverResponse, FederationMessagesResponse,
    FederationPeersResponse, FederationSendRequest, FederationWorkspacesResponse,
    GenericActionResponse, GrantReadPathsResponseDto, GraphEnrichResponse, GraphTopologyResponse, HarnessAbortResponse,
    HarnessCompactResponse, HarnessStatusResponse, HarnessSteerResponse, HarnessesResponse,
    HealthResponse, HmmActionResponse, HmmCandidateDecideResponse, HmmCandidatesResponse,
    HmmObserveResponse, HmmStateResponse, HuanqiAutoResponse, HuanqiInterveneResponse,
    HuanqiPanelResponse, IndexSyncStatusResponse, IndexSyncTriggerResponse, LedgerAppendRequest,
    LedgerAppendResponse, LedgerListResponse, LedgerStatsResponse, LedgerTraceResponse,
    LlmModelsResponse, LlmProvidersResponse, McpHubActionResponse, McpHubStatusResponse,
    OrgansResponse, OutboxResponse, PairingCodeResponse, PairingRevokeResponse,
    PairingStatusResponse, PluginSnapshotsResponse, PluginsViewResponse, PromptPreviewResponse,
    QqConnectResponse, QqProbeResponse, QuestionsResponse, SearchResponse,
    SelectableModelsResponse, SessionCreateResponse, SessionEngineSnapshot, SessionFramesResponse,
    SessionsListResponse, SetSessionModelRequest, SetSessionModelResponse, SetupCompleteResponse,
    SetupSaveResponse, SetupStatusResponse, SoulArkResponse, StatusResponse,
    StorageMaintainResponse, TieredStorageHealthResponse, TurnRequest, TurnStreamEvent,
    VitalsResponse, WakerDecideRequest, WakerDecideResponse, WakerResponse,
    CommitteeGraphResponse, CommitteeOverviewResponse, DejaVuActionResponse, DejaVuCardsResponse,
    DejaVuContinuityPreviewResponse, DejaVuContinuityStatusResponse, DejaVuEventsResponse,
    DejaVuRecallResponse, DejaVuSeedsResponse, DejaVuStatusResponse, SwarmOverviewResponse,
};
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    EchoFts,
    EchoGraph,
    SessionFrames,
    RustKernel,
}

impl SearchMode {
    pub const ALL: [Self; 4] = [
        Self::EchoFts,
        Self::EchoGraph,
        Self::SessionFrames,
        Self::RustKernel,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::EchoFts => "ECHO 词/摘要真索引",
            Self::EchoGraph => "ECHO 图记忆联想",
            Self::SessionFrames => "会话帧库 /api/search",
            Self::RustKernel => "Rust 2-gram",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::EchoFts => "FTS5",
            Self::EchoGraph => "GRAPH",
            Self::SessionFrames => "FRAME",
            Self::RustKernel => "RUST",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoSurface {
    Both,
    Words,
    Summaries,
}

impl EchoSurface {
    pub const ALL: [Self; 3] = [Self::Both, Self::Words, Self::Summaries];

    pub fn as_param(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Words => "words",
            Self::Summaries => "summaries",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Both => "全部表面",
            Self::Words => "原始词句",
            Self::Summaries => "压缩摘要",
        }
    }
}

#[derive(Debug, Clone)]
pub enum ApiEvent {
    Health {
        result: Result<HealthResponse, String>,
        latency_ms: u64,
    },
    Status(Result<StatusResponse, String>),
    Harnesses(Result<HarnessesResponse, String>),
    Search {
        endpoint: String,
        result: Result<SearchResponse, String>,
        client_ms: u64,
    },
    EchoSearch {
        endpoint: String,
        result: Result<EchoSearchResponse, String>,
        client_ms: u64,
    },
    EchoGraph {
        endpoint: String,
        result: Result<EchoGraphResponse, String>,
        client_ms: u64,
    },
    EchoOpen {
        ptr: String,
        result: Result<EchoOpenResponse, String>,
    },
    LedgerStats(Result<LedgerStatsResponse, String>),
    LedgerList(Result<LedgerListResponse, String>),
    LedgerAppend(Result<LedgerAppendResponse, String>),
    LedgerTrace {
        row_id: i64,
        result: Result<LedgerTraceResponse, String>,
    },
    HmmState(Result<HmmStateResponse, String>),
    HmmObserve(Result<HmmObserveResponse, String>),
    HmmAck(Result<HmmActionResponse, String>),
    HmmReset(Result<HmmActionResponse, String>),
    Plugins(Result<PluginsViewResponse, String>),
    PluginSnapshots(Result<PluginSnapshotsResponse, String>),
    PluginAction {
        ok: bool,
        message: String,
    },
    HarnessStatus(Result<HarnessStatusResponse, String>),
    DshTurboStatus(Result<DshTurboStatusResponse, String>),
    DshTurboAction {
        ok: bool,
        message: String,
    },
    DualCoreStatus(Result<DualCoreStatusResponse, String>),
    DualCoreProbe {
        ok: bool,
        latency_ms: u64,
        message: String,
    },
    FederationPeers(Result<FederationPeersResponse, String>),
    FederationInbox {
        peer: String,
        result: Result<FederationMessagesResponse, String>,
    },
    FederationMessages(Result<FederationMessagesResponse, String>),
    FederationSend {
        ok: bool,
        message: String,
    },
    AvatarAsset {
        key: &'static str,
        bytes: Vec<u8>,
    },
}

/// v1.6.0 全量主程序对齐扩展事件通道（含真 SSE 流式 `/api/turn`）。
///
/// 通过 `ApiHub::try_recv_ext()` 独立消费，与既有 `ApiEvent` 100% 零冲突并存；
/// 绑定 `ApiHub::attach_egui_ctx(ctx)` 后，每条 SSE 帧与扩展响应都会即时触发 `ctx.request_repaint()`。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum ApiExtEvent {
    // ── 1. 真 SSE 流式对话 / 会话 / Harness Steer & Abort / Prompt ──
    TurnStream(TurnStreamEvent),
    CompanionState(Result<crate::models::CompanionStateResponse, String>),
    CompanionPersona(Result<crate::models::CompanionPersonaResponse, String>),
    CompanionPersonaSaved(Result<crate::models::CompanionPersonaResponse, String>),
    CompanionConfigSaved(Result<crate::models::CompanionStateResponse, String>),
    CompanionAsrResult(Result<crate::models::CompanionAsrResponse, String>),
    CompanionBusCommands(Result<crate::models::CompanionBusCommandsResponse, String>),
    CompanionBusInvoked(Result<crate::models::CompanionBusInvokeResponse, String>),
    /// 探测 Soul 官方语音播报接口状态 (`GET /api/notify/status`)
    PetNotifyStatus(crate::pet_tts::PetTtsCapability),
    /// 通过 Soul 官方 `POST /api/notify/tts` + `GET /api/notify/audio/<id>` 合成并拉取的 WAV
    PetTtsAudioReady {
        seq: u64,
        result: Result<(String, Vec<u8>), String>,
    },
    /// Batch 2：多会话并发状态监听实时快照
    CompanionWatchSnapshot(crate::models::CompanionWatchSnapshotDto),
    /// Batch 2：LLM 自主决策生成的主动提醒
    CompanionWatchReminder(crate::models::CompanionWatchReminderDto),
    /// Batch 2：模拟试测提醒回执
    CompanionWatchTestResult(Result<Option<crate::models::CompanionWatchReminderDto>, String>),
    /// 宿主静默 P3 电脑状态上报回执（供设置小窗实时展示感知状态）
    CompanionDesktopReportAck(Result<crate::models::CompanionDesktopReportAckDto, String>),
    /// 宿主静默 P3 休闲搭话一键试测回执
    CompanionDesktopTestResult(Result<Option<crate::models::CompanionWatchReminderDto>, String>),
    /// Phase 1：后台委派状态快照（`GET /api/companion/delegation/status` 或监听流推送）
    CompanionDelegationStatus(Result<crate::models::DelegationStatusDto, String>),
    /// Phase 1：显式切换双脑模式回执（`POST /api/companion/brain-mode`）
    CompanionBrainModeSet(Result<crate::models::DelegationActionResponseDto, String>),
    /// Phase 1：中止后台委派任务回执（`POST /api/companion/delegation/abort`）
    CompanionDelegationAborted(Result<crate::models::DelegationActionResponseDto, String>),
    /// Phase 1：替换排队中的委派任务回执（`POST /api/companion/delegation/replace`）
    CompanionDelegationReplaced(Result<crate::models::DelegationActionResponseDto, String>),
    /// Phase 1：关闭柔接管面板并触发 0-LLM 回灌回执（`POST /api/companion/delegation/close-modal`）
    CompanionDelegationModalClosed(Result<crate::models::CloseModalResponseDto, String>),
    /// Phase 2：0-Token 多模态暂存图片异步上传回执（`POST /api/attachments/stage`）
    AttachmentStaged {
        client_id: String,
        result: Result<AttachmentRefDto, String>,
    },
    /// Phase 2：会话级外部只读路径白名单授权回执（`POST /api/companion/grant-read-paths`）
    ReadPathsGranted {
        result: Result<GrantReadPathsResponseDto, String>,
    },
    TurnSteer(Result<HarnessSteerResponse, String>),
    TurnAbort(Result<HarnessAbortResponse, String>),
    Sessions(Result<SessionsListResponse, String>),
    SessionsArchived(Result<SessionsListResponse, String>),
    SessionCreated(Result<SessionCreateResponse, String>),
    SessionArchived {
        session_id: String,
        result: Result<Value, String>,
    },
    SessionRestored {
        session_id: String,
        result: Result<Value, String>,
    },
    SessionDeleted {
        session_id: String,
        result: Result<Value, String>,
    },
    ProbeModels(Result<Value, String>),
    CustomProviderSaved(Result<Value, String>),
    ProviderModelsSaved(Result<Value, String>),
    SessionFrames {
        session_id: String,
        result: Result<SessionFramesResponse, String>,
    },
    PromptPreview(Result<PromptPreviewResponse, String>),

    // ── 2. 事件 / 出站 / 拍板问答 / 唤醒台账 / Aurabot ──
    Events(Result<EventsResponse, String>),
    Outbox(Result<OutboxResponse, String>),
    Questions(Result<QuestionsResponse, String>),
    QuestionAnswered {
        id: String,
        result: Result<AnswerQuestionResponse, String>,
    },
    Waker(Result<WakerResponse, String>),
    WakerDecided {
        key: String,
        result: Result<WakerDecideResponse, String>,
    },
    AurabotStatus(Result<AurabotStatusResponse, String>),

    // ── 3. 设置 / LLM 供应商与模型 / 首启向导 / 手机配对 ──
    Config(Result<ConfigViewResponse, String>),
    ConfigSaved(Result<ConfigSaveResponse, String>),
    LlmProviders(Result<LlmProvidersResponse, String>),
    LlmModels {
        provider: Option<String>,
        result: Result<LlmModelsResponse, String>,
    },
    SetupStatus(Result<SetupStatusResponse, String>),
    SetupSaved(Result<SetupSaveResponse, String>),
    SetupCompleted(Result<SetupCompleteResponse, String>),
    PairingStatus(Result<PairingStatusResponse, String>),
    PairingCode(Result<PairingCodeResponse, String>),
    PairingRevoked(Result<PairingRevokeResponse, String>),

    // ── 4. ECHO 权威视图 / 实时增量 / 索引同步 / 体检 / 哨兵 / 日记 ──
    EchoAuthority(Result<EchoAuthorityViewResponse, String>),
    EchoLive(Result<EchoLiveResponse, String>),
    IndexStatus(Result<IndexSyncStatusResponse, String>),
    IndexSyncTriggered(Result<IndexSyncTriggerResponse, String>),
    EchoDoctor(Result<EchoDoctorResponse, String>),
    EchoSentinel(Result<EchoSentinelResponse, String>),
    DiaryList(Result<DiaryListResponse, String>),
    DiaryDoc {
        name: String,
        result: Result<DiaryDocResponse, String>,
    },

    // ── 5. 体征 / 器官 / 自主 / 换气诊断与实控 / Live2D / MCP Client Hub ──
    Vitals(Result<VitalsResponse, String>),
    Organs(Result<OrgansResponse, String>),
    Autonomy(Result<AutonomyResponse, String>),
    Diagnose(Result<DiagnoseResponse, String>),
    Cleanup(Result<CleanupResponse, String>),
    HuanqiPanel(Result<HuanqiPanelResponse, String>),
    HuanqiAuto(Result<HuanqiAutoResponse, String>),
    HuanqiIntervene(Result<HuanqiInterveneResponse, String>),
    Avatars(Result<AvatarsListResponse, String>),
    AvatarSelected(Result<AvatarsListResponse, String>),
    McpHubStatus(Result<McpHubStatusResponse, String>),
    McpHubAction {
        action: String,
        result: Result<McpHubActionResponse, String>,
    },

    // ── 6. v1.6.0 Aurabot QQ 一键打通 / Harness 换气整理 / 联邦工作区与直投 ──
    QqProbe(Result<QqProbeResponse, String>),
    QqConnect(Result<QqConnectResponse, String>),
    HarnessCompact(Result<HarnessCompactResponse, String>),
    FederationWorkspaces(Result<FederationWorkspacesResponse, String>),
    FederationWorkspaceSaved(Result<GenericActionResponse, String>),
    FederationDeliver(Result<FederationDeliverResponse, String>),

    // ── 7. v2.0.0 模型目录 / 思考强度 / Harness 六槽位遥测 / 3D 星图拓扑 / 候选《墨》 / 四域存储 / Soul Ark ──
    SelectableModels(Result<SelectableModelsResponse, String>),
    SessionModelSet {
        session_id: String,
        result: Result<SetSessionModelResponse, String>,
    },
    HarnessEngine {
        session_id: String,
        result: Result<SessionEngineSnapshot, String>,
    },
    GraphTopology(Result<GraphTopologyResponse, String>),
    GraphEnrich(Result<GraphEnrichResponse, String>),
    HmmCandidates(Result<HmmCandidatesResponse, String>),
    HmmCandidateDecided {
        candidate_id: String,
        action: String,
        result: Result<HmmCandidateDecideResponse, String>,
    },
    StorageHealth(Result<TieredStorageHealthResponse, String>),
    StorageMaintain(Result<StorageMaintainResponse, String>),
    SoulArkExport(Result<SoulArkResponse, String>),
    SoulArkVerify(Result<SoulArkResponse, String>),
    SoulArkImport(Result<SoulArkResponse, String>),

    // ── 8. 插件扩展工作台：既视感 3.0 与 智能体委员会 / Swarm ──
    DejaVuStatus(Result<DejaVuStatusResponse, String>),
    DejaVuCards(Result<DejaVuCardsResponse, String>),
    DejaVuRecall(Result<DejaVuRecallResponse, String>),
    DejaVuSeeds(Result<DejaVuSeedsResponse, String>),
    DejaVuEvents(Result<DejaVuEventsResponse, String>),
    DejaVuContinuityStatus(Result<DejaVuContinuityStatusResponse, String>),
    DejaVuContinuityPreview(Result<DejaVuContinuityPreviewResponse, String>),
    DejaVuAction {
        action: String,
        result: Result<DejaVuActionResponse, String>,
    },
    CommitteeOverview(Result<CommitteeOverviewResponse, String>),
    CommitteeGraph {
        committee_id: String,
        result: Result<CommitteeGraphResponse, String>,
    },
    SwarmOverview(Result<SwarmOverviewResponse, String>),
}

/// 向后兼容且便于调用方按 `ApiClient` 引用的统一类型别名。
#[allow(dead_code)]
pub type ApiClient = ApiHub;

#[derive(Debug, Clone)]
pub struct ApiClientConfig {
    pub base_url: String,
    pub token: Option<String>,
}

pub struct ApiHub {
    rt: Runtime,
    cfg: Arc<ApiClientConfig>,
    tx: Sender<ApiEvent>,
    rx: Receiver<ApiEvent>,
    tx_ext: Sender<ApiExtEvent>,
    rx_ext: Receiver<ApiExtEvent>,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    watch_started: Arc<std::sync::atomic::AtomicBool>,
    watch_ignore_session: Arc<Mutex<Option<String>>>,
}

impl ApiHub {
    pub fn new(base_url: String, token: Option<String>) -> Result<Self, String> {
        let safe_url = validate_target_url(&base_url)?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("as-desktop-net")
            .build()
            .map_err(|e| format!("初始化 Tokio 运行时失败: {e}"))?;
        let (tx, rx) = mpsc::channel();
        let (tx_ext, rx_ext) = mpsc::channel();
        Ok(Self {
            rt,
            cfg: Arc::new(ApiClientConfig {
                base_url: safe_url,
                token,
            }),
            tx,
            rx,
            tx_ext,
            rx_ext,
            repaint_ctx: Arc::new(Mutex::new(None)),
            watch_started: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            watch_ignore_session: Arc::new(Mutex::new(None)),
        })
    }

    /// 绑定 egui 上下文以在每个 SSE Token 与异步响应到达时即时触发 60FPS 重绘。
    #[allow(dead_code)]
    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn try_recv(&self) -> Option<ApiEvent> {
        self.rx.try_recv().ok()
    }

    #[allow(dead_code)]
    pub fn try_recv_ext(&self) -> Option<ApiExtEvent> {
        self.rx_ext.try_recv().ok()
    }

    /// 同步探活一次 `/api/health`（启动阶段决定“无感接管”还是“后台拉起 Core”）。
    pub fn probe_health_blocking(&self, timeout_ms: u64) -> Option<HealthResponse> {
        let cfg = Arc::clone(&self.cfg);
        self.rt.block_on(async move {
            let (status, body) =
                http_request(&cfg, Method::GET, "/api/health", None, Duration::from_millis(timeout_ms))
                    .await
                    .ok()?;
            if !status.is_success() {
                return None;
            }
            let h: HealthResponse = serde_json::from_slice(&body).ok()?;
            if h.ok {
                Some(h)
            } else {
                None
            }
        })
    }

    /// 退出前优雅请求 `POST /api/shutdown`（仅由本端拉起的 Core 才调用）。
    pub fn request_graceful_shutdown_blocking(&self) {
        let cfg = Arc::clone(&self.cfg);
        let _ = self.rt.block_on(async move {
            let _ = http_request(
                &cfg,
                Method::POST,
                "/api/shutdown",
                Some(b"{}".to_vec()),
                Duration::from_millis(900),
            )
            .await;
        });
    }

    /// Phase 0 受控附件二进制暂存上传：`POST /api/attachments/stage`。
    /// - 以 raw binary 流直传，不经过 JSON base64 膨胀；
    /// - 强制走 `x-soul-token` 鉴权头，携带 `Content-Type: <mime>` 及可选 `x-attachment-filename` / `x-session-id`；
    /// - 精确解析 200 / 413 / 415 / 401 等结构化回执。
    #[allow(dead_code)]
    pub fn stage_attachment_bytes(
        &self,
        bytes: Vec<u8>,
        mime: &str,
        filename: Option<&str>,
        session_id: Option<&str>,
    ) -> Result<AttachmentRefDto, String> {
        let cfg = Arc::clone(&self.cfg);
        let mime_owned = mime.trim().to_string();
        let filename_owned = filename.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let session_owned = session_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

        self.rt.block_on(async move {
            stage_attachment_bytes_async(&cfg, bytes, mime_owned, filename_owned, session_owned)
                .await
        })
    }

    /// Phase 2：异步非阻塞暂存多模态图片附件（`POST /api/attachments/stage`，0 LLM 调用）。
    #[allow(dead_code)]
    pub fn stage_attachment_async(
        &self,
        client_id: String,
        filename: String,
        mime: String,
        bytes: Vec<u8>,
    ) {
        self.stage_attachment_async_with_session(client_id, filename, mime, bytes, None);
    }

    /// Phase 2：异步非阻塞暂存多模态图片附件（可选绑定会话 ID，通过 `ApiExtEvent::AttachmentStaged` 回传）。
    #[allow(dead_code)]
    pub fn stage_attachment_async_with_session(
        &self,
        client_id: String,
        filename: String,
        mime: String,
        bytes: Vec<u8>,
        session_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let filename_owned = Some(filename.trim().to_string()).filter(|s| !s.is_empty());
        let session_owned = session_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        self.rt.spawn(async move {
            let res =
                stage_attachment_bytes_async(&cfg, bytes, mime, filename_owned, session_owned)
                    .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AttachmentStaged {
                    client_id,
                    result: res,
                },
            );
        });
    }

    /// Phase 2：登记会话级只读外部路径白名单（`POST /api/companion/grant-read-paths`，Header-only `X-Soul-Token`）。
    #[allow(dead_code)]
    pub fn grant_read_paths(&self, session_id: String, paths: Vec<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let clean_paths: Vec<String> = paths
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "paths": clean_paths,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<GrantReadPathsResponseDto>(
                &cfg,
                Method::POST,
                "/api/companion/grant-read-paths",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ReadPathsGranted { result: res });
        });
    }

    pub fn fetch_health(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let res = get_json::<HealthResponse>(&cfg, "/api/health", Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::Health {
                result: res,
                latency_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn fetch_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<StatusResponse>(&cfg, "/api/status", Duration::from_secs(6)).await;
            let _ = tx.send(ApiEvent::Status(res));
        });
    }

    pub fn fetch_harnesses(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<HarnessesResponse>(&cfg, "/api/harnesses", Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::Harnesses(res));
        });
    }

    /// 统一 4 路检索引擎入口：
    /// - `EchoFts`       -> `GET /api/echo/search?q=...&surface=...&limit=...`
    /// - `EchoGraph`     -> `GET /api/echo/graph?q=...&limit=...&session=...`
    /// - `SessionFrames` -> `GET /api/search?q=...&limit=...`
    /// - `RustKernel`    -> `GET /api/kernel/search` (fallback `/api/sessions/search`)
    pub fn search_unified(
        &self,
        query: String,
        mode: SearchMode,
        surface: EchoSurface,
        limit: usize,
        hmm_session: Option<String>,
    ) {
        match mode {
            SearchMode::EchoFts => self.search_echo_fts(query, surface, limit),
            SearchMode::EchoGraph => self.search_echo_graph(query, limit.min(25), hmm_session),
            SearchMode::SessionFrames | SearchMode::RustKernel => {
                self.search_legacy_frames(query, mode, limit)
            }
        }
    }

    pub fn search_echo_fts(&self, query: String, surface: EchoSurface, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("q", &query)
                .append_pair("surface", surface.as_param())
                .append_pair("limit", &limit.clamp(1, 50).to_string())
                .finish();
            let ep = format!("/api/echo/search?{encoded}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(10)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoSearchResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() || parsed.hint.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 ECHO 真索引响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoSearch {
                endpoint: ep,
                result: res,
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn search_echo_graph(&self, query: String, limit: usize, hmm_session: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let ep = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("q", &query);
                ser.append_pair("limit", &limit.clamp(1, 50).to_string());
                if let Some(s) = hmm_session.as_deref().filter(|v| !v.trim().is_empty()) {
                    ser.append_pair("session", s.trim());
                }
                format!("/api/echo/graph?{}", ser.finish())
            };
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(8)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoGraphResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 ECHO 图记忆响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoGraph {
                endpoint: ep,
                result: res,
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    pub fn open_echo_ptr(&self, ptr: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("ptr", &ptr)
                .append_pair("context", "3")
                .finish();
            let ep = format!("/api/echo/open?{encoded}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(6)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<EchoOpenResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析一手原文失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoOpen { ptr, result: res });
        });
    }

    fn search_legacy_frames(&self, query: String, mode: SearchMode, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("q", &query)
                .append_pair("limit", &limit.clamp(1, 50).to_string())
                .finish();

            let candidates: Vec<String> = match mode {
                SearchMode::RustKernel => vec![
                    format!("/api/kernel/search?{encoded}"),
                    format!("/api/sessions/search?{encoded}"),
                ],
                _ => vec![format!("/api/search?{encoded}")],
            };

            let mut used_ep = candidates[0].clone();
            let mut last_err = String::from("无可用检索端点");
            let mut final_res: Option<SearchResponse> = None;

            for ep in candidates {
                used_ep = ep.clone();
                match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(9)).await {
                    Ok((status, body)) if status.is_success() => {
                        match serde_json::from_slice::<SearchResponse>(&body) {
                            Ok(mut parsed) => {
                                if parsed.engine.is_none() {
                                    parsed.engine = Some(
                                        if ep.contains("sessions") || ep.contains("kernel") {
                                            "rust-2gram".to_string()
                                        } else {
                                            "session-frames".to_string()
                                        },
                                    );
                                }
                                final_res = Some(parsed);
                                break;
                            }
                            Err(e) => {
                                last_err = format!("解析检索结果失败: {e}");
                            }
                        }
                    }
                    Ok((status, _)) if status == StatusCode::NOT_FOUND => continue,
                    Ok((status, body)) => {
                        last_err = extract_error_text(status, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }

            let _ = tx.send(ApiEvent::Search {
                endpoint: used_ep,
                result: final_res.ok_or(last_err),
                client_ms: t0.elapsed().as_millis() as u64,
            });
        });
    }

    // ── v1.5.0 SQLite《墨》主动记忆账本 (/api/ledger/*) ─────────────────────

    pub fn fetch_ledger_stats(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<LedgerStatsResponse>(&cfg, "/api/ledger/stats", Duration::from_secs(5))
                    .await;
            let _ = tx.send(ApiEvent::LedgerStats(res));
        });
    }

    pub fn fetch_ledger_list(
        &self,
        limit: usize,
        filter_type: Option<String>,
        query: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("limit", &limit.clamp(1, 200).to_string());
                if let Some(t) = filter_type.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("type", t.trim());
                }
                if let Some(q) = query.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("q", q.trim());
                }
                format!("/api/ledger/list?{}", ser.finish())
            };
            let res = get_json::<LedgerListResponse>(&cfg, &ep, Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::LedgerList(res));
        });
    }

    pub fn append_ledger(&self, req: LedgerAppendRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&req).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/ledger/append",
                Some(payload),
                Duration::from_secs(6),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<LedgerAppendResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析写入《墨》响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::LedgerAppend(res));
        });
    }

    pub fn trace_ledger(&self, row_id: i64) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = format!("/api/ledger/trace/{row_id}");
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(6)).await
            {
                Ok((status, body)) => match serde_json::from_slice::<LedgerTraceResponse>(&body) {
                    Ok(parsed) => Ok(parsed),
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析门牌溯源失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::LedgerTrace {
                row_id,
                result: res,
            });
        });
    }

    // ── v1.5.0 HMM 图脉冲 · Top-1 主动推送 (/api/echo/hmm/*) ────────────────

    pub fn fetch_hmm_state(&self, session: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = match session.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("session", sid.trim())
                        .finish();
                    format!("/api/echo/hmm/state?{qs}")
                }
                None => "/api/echo/hmm/state".to_string(),
            };
            let res = get_json::<HmmStateResponse>(&cfg, &ep, Duration::from_secs(5)).await;
            let _ = tx.send(ApiEvent::HmmState(res));
        });
    }

    pub fn observe_hmm(&self, session_id: String, text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "text": text,
            }))
            .unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/observe",
                Some(payload),
                Duration::from_secs(8),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmObserveResponse>(&body) {
                    Ok(parsed) => {
                        if status.is_success() || parsed.error.is_some() {
                            Ok(parsed)
                        } else {
                            Err(extract_error_text(status, &body))
                        }
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 观测响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmObserve(res));
        });
    }

    pub fn ack_hmm(
        &self,
        session_id: String,
        ptr: Option<String>,
        node_id: Option<String>,
        sid: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let mut body_obj = serde_json::Map::new();
            body_obj.insert("sessionId".into(), json!(session_id));
            if let Some(p) = ptr.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("ptr".into(), json!(p));
            }
            if let Some(n) = node_id.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("nodeId".into(), json!(n));
            }
            if let Some(s) = sid.filter(|s| !s.trim().is_empty()) {
                body_obj.insert("sid".into(), json!(s));
            }
            let payload = serde_json::to_vec(&Value::Object(body_obj)).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/ack",
                Some(payload),
                Duration::from_secs(6),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmActionResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 采纳响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmAck(res));
        });
    }

    pub fn reset_hmm(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({ "sessionId": session_id })).unwrap_or_default();
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/echo/hmm/reset",
                Some(payload),
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, body)) => match serde_json::from_slice::<HmmActionResponse>(&body) {
                    Ok(mut parsed) => {
                        if !status.is_success() && parsed.ok {
                            parsed.ok = false;
                        }
                        if !parsed.ok && parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &body));
                        }
                        Ok(parsed)
                    }
                    Err(e) => {
                        if !status.is_success() {
                            Err(extract_error_text(status, &body))
                        } else {
                            Err(format!("解析 HMM 重置响应失败: {e}"))
                        }
                    }
                },
                Err(e) => Err(e),
            };
            let _ = tx.send(ApiEvent::HmmReset(res));
        });
    }

    pub fn fetch_plugins(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<PluginsViewResponse>(&cfg, "/api/plugins", Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::Plugins(res));
        });
    }

    pub fn fetch_plugin_snapshots(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<PluginSnapshotsResponse>(
                &cfg,
                "/api/plugins/snapshots",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::PluginSnapshots(res));
        });
    }

    pub fn create_plugin_snapshot(&self, reason: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({ "reason": reason })).unwrap_or_default();
            match post_json_value(&cfg, "/api/plugins/snapshots", payload, Duration::from_secs(5))
                .await
            {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
                    let id = v
                        .pointer("/snapshot/id")
                        .and_then(|x| x.as_str())
                        .unwrap_or("ok");
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: if ok {
                            format!("已拍摄时光机快照: {id}")
                        } else {
                            v.get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("拍摄快照失败")
                                .to_string()
                        },
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn plugin_action(&self, plugin_id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let path = format!("/api/plugins/{}/{}", encode_segment(&plugin_id), action);
            let body = if action == "reload" {
                b"{\"rollbackOnError\":true,\"reason\":\"native-desktop\"}".to_vec()
            } else {
                b"{}".to_vec()
            };
            match post_json_value(&cfg, &path, body, Duration::from_secs(6)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let new_rev = v
                        .pointer("/plugin/rev")
                        .and_then(|x| x.as_u64())
                        .or_else(|| v.get("rev").and_then(|x| x.as_u64()));
                    let msg = if ok {
                        match (action.as_str(), new_rev) {
                            ("reload", Some(r)) => format!("插件 {plugin_id} 热重载成功 (rev {r})"),
                            ("reload", None) => format!("插件 {plugin_id} 热重载成功"),
                            ("enable", _) => format!("插件 {plugin_id} 已启用"),
                            ("disable", _) => format!("插件 {plugin_id} 已停用"),
                            _ => format!("插件 {plugin_id} {action} 成功"),
                        }
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("插件操作失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn rollback_plugin_snapshot(&self, snapshot_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "snapshotId": snapshot_id })).unwrap_or_default();
            match post_json_value(&cfg, "/api/plugins/rollback", body, Duration::from_secs(8)).await
            {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        format!("已回滚至快照 {snapshot_id}")
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("回滚快照失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn fetch_harness_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res =
                get_json::<HarnessStatusResponse>(&cfg, "/api/harness/status", Duration::from_secs(4))
                    .await;
            let _ = tx.send(ApiEvent::HarnessStatus(res));
        });
    }

    pub fn fetch_dsh_turbo_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<DshTurboStatusResponse>(
                &cfg,
                "/api/dsh-turbo/status",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::DshTurboStatus(res));
        });
    }

    pub fn dsh_turbo_action(&self, action: &str, listen_port: u16, upstream_port: u16) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let action = action.to_string();
        self.rt.spawn(async move {
            let path = format!("/api/dsh-turbo/{action}");
            let body = if action == "start" {
                serde_json::to_vec(&json!({
                    "listenPort": listen_port,
                    "upstreamPort": upstream_port,
                    "upstreamUrl": format!("http://127.0.0.1:{upstream_port}"),
                }))
                .unwrap_or_else(|_| b"{}".to_vec())
            } else {
                b"{}".to_vec()
            };
            match post_json_value(&cfg, &path, body, Duration::from_secs(6)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        match action.as_str() {
                            "start" => format!("Rust DSH Turbo 反代已启动 (127.0.0.1:{listen_port})"),
                            "stop" => "Rust DSH Turbo 反代已停止".to_string(),
                            "purge" => "DSH Turbo 静态 LRU 缓存已清空".to_string(),
                            _ => format!("DSH Turbo {action} 完成"),
                        }
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("DSH Turbo 操作失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::DshTurboAction {
                        ok,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::DshTurboAction {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    pub fn fetch_dualcore_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            // 优先 /api/dualcore/status，若 404 自动回退到 peer-watchdog 插件动态路由 /api/p/watchdog/status
            let mut last_err = String::from("双核看护接口不可用");
            let mut parsed: Option<DualCoreStatusResponse> = None;
            for path in ["/api/dualcore/status", "/api/p/watchdog/status"] {
                match http_request(&cfg, Method::GET, path, None, Duration::from_secs(4)).await {
                    Ok((st, body)) if st.is_success() => {
                        match serde_json::from_slice::<DualCoreStatusResponse>(&body) {
                            Ok(v) => {
                                parsed = Some(v);
                                break;
                            }
                            Err(e) => last_err = format!("解析双核状态失败: {e}"),
                        }
                    }
                    Ok((st, _)) if st == StatusCode::NOT_FOUND => continue,
                    Ok((st, body)) => {
                        last_err = extract_error_text(st, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }
            let _ = tx.send(ApiEvent::DualCoreStatus(parsed.ok_or(last_err)));
        });
    }

    pub fn probe_dualcore(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let mut last_err = String::from("双核探测接口不可用");
            let mut outcome: Option<(bool, String)> = None;
            for path in ["/api/dualcore/probe", "/api/p/watchdog/probe"] {
                match http_request(
                    &cfg,
                    Method::POST,
                    path,
                    Some(b"{}".to_vec()),
                    Duration::from_secs(6),
                )
                .await
                {
                    Ok((st, body)) if st.is_success() => {
                        let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
                        let summary = if let Some(dsh) = v.pointer("/results/dsh") {
                            let state = dsh.get("state").and_then(|x| x.as_str()).unwrap_or("unknown");
                            let ms = dsh
                                .get("latencyMs")
                                .and_then(|x| x.as_u64())
                                .map(|m| format!("{m}ms"))
                                .unwrap_or_else(|| "—".into());
                            let err = dsh
                                .get("lastError")
                                .and_then(|x| x.as_str())
                                .map(|s| format!(" · {s}"))
                                .unwrap_or_default();
                            format!("双核探测完成: DSH={state} (延迟 {ms}{err})")
                        } else {
                            format!("双核探测完成 ({path})")
                        };
                        outcome = Some((ok, summary));
                        break;
                    }
                    Ok((st, _)) if st == StatusCode::NOT_FOUND => continue,
                    Ok((st, body)) => {
                        last_err = extract_error_text(st, &body);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        break;
                    }
                }
            }
            let latency_ms = t0.elapsed().as_millis() as u64;
            let (ok, message) = outcome.unwrap_or((false, last_err));
            let _ = tx.send(ApiEvent::DualCoreProbe {
                ok,
                latency_ms,
                message,
            });
        });
    }

    pub fn fetch_federation_peers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<FederationPeersResponse>(
                &cfg,
                "/api/federation/peers",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::FederationPeers(res));
        });
    }

    pub fn fetch_federation_inbox(&self, peer: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let qs = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("peer", &peer)
                .append_pair("unreadOnly", "false")
                .append_pair("limit", "30")
                .finish();
            let path = format!("/api/federation/inbox?{qs}");
            let res = get_json::<FederationMessagesResponse>(&cfg, &path, Duration::from_secs(4)).await;
            let _ = tx.send(ApiEvent::FederationInbox { peer, result: res });
        });
    }

    pub fn fetch_federation_messages(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let res = get_json::<FederationMessagesResponse>(
                &cfg,
                "/api/federation/messages?limit=30",
                Duration::from_secs(4),
            )
            .await;
            let _ = tx.send(ApiEvent::FederationMessages(res));
        });
    }

    pub fn fetch_avatar_asset_fallback(&self, key: &'static str, filename: &'static str) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let path = format!("/api/avatars/asset/default/{filename}");
            if let Ok((st, bytes)) =
                http_request(&cfg, Method::GET, &path, None, Duration::from_secs(4)).await
            {
                if st.is_success() && bytes.len() > 256 {
                    let _ = tx.send(ApiEvent::AvatarAsset { key, bytes });
                }
            }
        });
    }

    pub fn send_federation_message(&self, req: FederationSendRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req).unwrap_or_default();
            match post_json_value(&cfg, "/api/federation/send", body, Duration::from_secs(5)).await {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    let msg = if ok {
                        let via = v
                            .get("deliveredVia")
                            .and_then(|x| x.as_str())
                            .unwrap_or("inbox");
                        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        format!("已发送到 {} (通道: {via} · {id})", req.to_peer)
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("联邦发送失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::FederationSend { ok, message: msg });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::FederationSend {
                        ok: false,
                        message: e,
                    });
                }
            }
        });
    }

    // ═══════════════════════════════════════════════════════════════════════════
    // v1.6.0 全量主程序 API 对齐与真 SSE 流式引擎（统一投递至 ApiExtEvent + 即时重绘）
    // ═══════════════════════════════════════════════════════════════════════════

    /// 1. 真 SSE 流式 `/api/turn`：按 HTTP Response Body 帧逐包消费并实时推送 `TurnStreamEvent`。
    ///    完全保持既有 4 参数签名向后兼容；需单回合指定模型/供应商/思考强度请调用 `start_turn_stream_with_request`。
    #[allow(dead_code)]
    pub fn start_turn_stream(
        &self,
        session_id: String,
        text: Option<String>,
        max_steps: Option<u32>,
        continue_turn: bool,
    ) {
        self.start_turn_stream_with_request(TurnRequest::new(
            session_id,
            text,
            max_steps,
            continue_turn,
        ));
    }

    /// 1b. v2.0.0 扩展真 SSE 流式 `/api/turn`：支持通过 `TurnRequest` 透传可选 `provider`、`model`、`reasoningEffort`，
    ///     并在流中实时推送 `TurnStreamEvent::CacheTelemetry(CacheTelemetrySnapshot)`。
    #[allow(dead_code)]
    pub fn start_turn_stream_with_request(&self, req: TurnRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            run_turn_sse_stream(&cfg, &tx_ext, &repaint, req).await;
        });
    }

    /// 活跃/空闲会话注入 Steer 纠偏指令（`POST /api/harness/steer`）。
    #[allow(dead_code)]
    pub fn steer_turn(&self, session_id: String, text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "text": text,
                "meta": { "source": "native-desktop" },
            }))
            .unwrap_or_default();
            let res = request_json_lenient::<HarnessSteerResponse>(
                &cfg,
                Method::POST,
                "/api/harness/steer",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TurnSteer(res));
        });
    }

    /// 优雅中止运行中的会话回合（`POST /api/harness/abort`）。
    #[allow(dead_code)]
    pub fn abort_turn(&self, session_id: String, reason: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "reason": reason.unwrap_or_else(|| "user_aborted".to_string()),
                "cascade": true,
            }))
            .unwrap_or_default();
            let res = request_json_lenient::<HarnessAbortResponse>(
                &cfg,
                Method::POST,
                "/api/harness/abort",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TurnAbort(res));
        });
    }

    /// 获取会话列表（`GET /api/sessions`）。
    #[allow(dead_code)]
    pub fn fetch_sessions(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<SessionsListResponse>(&cfg, "/api/sessions", Duration::from_secs(6))
                .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Sessions(res));
        });
    }

    /// 新建会话（`POST /api/sessions`；不硬编码本机工作区路径，由后端按配置解析）。
    #[allow(dead_code)]
    pub fn create_session(&self, title: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
                obj.insert("title".into(), json!(t.trim()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SessionCreateResponse>(
                &cfg,
                Method::POST,
                "/api/sessions",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SessionCreated(res));
        });
    }

    /// 拉取已归档会话列表（`GET /api/sessions?archived=1`）。
    pub fn fetch_archived_sessions(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<SessionsListResponse>(
                &cfg,
                "/api/sessions?archived=1",
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SessionsArchived(res));
        });
    }

    /// 归档会话至归档箱（`POST /api/sessions/<id>/archive`，可恢复）。
    pub fn archive_session(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}/archive", encode_segment(&session_id));
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionArchived {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 从归档箱恢复会话到活跃列表（`POST /api/sessions/<id>/restore`）。
    pub fn restore_session(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}/restore", encode_segment(&session_id));
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionRestored {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 彻底删除会话（`DELETE /api/sessions/<id>`，不可恢复）。
    pub fn delete_session(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}", encode_segment(&session_id));
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::DELETE,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionDeleted {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 按协议探测指定端点上的可用模型清单（`POST /api/llm/probe-models`）。
    pub fn probe_models(
        &self,
        base_url: String,
        api_key: String,
        protocol: String,
        provider: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = json!({
                "baseUrl": base_url,
                "apiKey": api_key,
                "protocol": protocol,
                "provider": provider,
            });
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/llm/probe-models",
                Some(serde_json::to_vec(&body).unwrap_or_default()),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ProbeModels(res));
        });
    }

    /// 保存或更新自定义供应商（`POST /api/llm/custom-providers`，action=save）。
    #[allow(clippy::too_many_arguments)]
    pub fn save_custom_provider(
        &self,
        id: String,
        name: String,
        protocol: String,
        base_url: String,
        model: String,
        models: Vec<String>,
        api_key: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut spec = serde_json::Map::new();
            spec.insert("id".into(), json!(id));
            spec.insert("name".into(), json!(name));
            spec.insert("protocol".into(), json!(protocol));
            spec.insert("baseUrl".into(), json!(base_url));
            if !model.trim().is_empty() {
                spec.insert("model".into(), json!(model));
            }
            if !models.is_empty() {
                spec.insert("models".into(), json!(models));
            }
            if !api_key.trim().is_empty() {
                spec.insert("apiKey".into(), json!(api_key));
            }
            let body = json!({ "action": "save", "spec": Value::Object(spec) });
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/llm/custom-providers",
                Some(serde_json::to_vec(&body).unwrap_or_default()),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CustomProviderSaved(res));
        });
    }

    /// 删除指定自定义供应商（`POST /api/llm/custom-providers`，action=remove）。
    pub fn remove_custom_provider(&self, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = json!({ "action": "remove", "id": id });
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/llm/custom-providers",
                Some(serde_json::to_vec(&body).unwrap_or_default()),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CustomProviderSaved(res));
        });
    }

    /// 保存指定供应商的快捷模型清单（`POST /api/llm/provider-models`）。
    pub fn save_provider_models(&self, provider: String, models: Vec<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = json!({ "provider": provider, "models": models });
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/llm/provider-models",
                Some(serde_json::to_vec(&body).unwrap_or_default()),
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ProviderModelsSaved(res));
        });
    }

    /// 读取会话尾部帧（`GET /api/session/:id/frames?tail=<limit>`，自动走 Rust 内核高速尾读）。
    #[allow(dead_code)]
    pub fn fetch_session_frames(&self, session_id: String, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let tail = limit.clamp(1, 2000);
            let ep = format!("/api/session/{}/frames?tail={tail}", encode_segment(&session_id));
            let res =
                get_json::<SessionFramesResponse>(&cfg, &ep, Duration::from_secs(8)).await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionFrames {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 预览当前系统提示词头部（`GET /api/prompt` 或 `GET /api/prompt?session=...`）。
    #[allow(dead_code)]
    pub fn fetch_prompt_preview(&self, session_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("session", sid.trim())
                        .finish();
                    format!("/api/prompt?{qs}")
                }
                None => "/api/prompt".to_string(),
            };
            let res = request_json_lenient::<PromptPreviewResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PromptPreview(res));
        });
    }

    // ── 2. 事件 / 出站 / 拍板问答 / 唤醒台账 / Aurabot ──────────────────────

    /// 读取事件总线、调度器与事件接入只读视图（`GET /api/events`）。
    #[allow(dead_code)]
    pub fn fetch_events(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<EventsResponse>(&cfg, "/api/events", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Events(res));
        });
    }

    /// 读取出站只读视图（`GET /api/outbox`）。
    #[allow(dead_code)]
    pub fn fetch_outbox(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<OutboxResponse>(&cfg, "/api/outbox", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Outbox(res));
        });
    }

    /// 读取待拍板与已回答问题列表（`GET /api/questions`）。
    #[allow(dead_code)]
    pub fn fetch_questions(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<QuestionsResponse>(&cfg, "/api/questions", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Questions(res));
        });
    }

    /// 回答 `ask_user` 问题（`POST /api/answer`，后端真实字段为 `questionId` + `text`）。
    #[allow(dead_code)]
    pub fn answer_question(&self, id: String, answer: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "questionId": id,
                "text": answer,
                "by": "native-desktop",
            }))
            .unwrap_or_default();
            let res = request_json_lenient::<AnswerQuestionResponse>(
                &cfg,
                Method::POST,
                "/api/answer",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::QuestionAnswered { id, result: res },
            );
        });
    }

    /// 读取唤醒台账五视图（`GET /api/waker`）。
    #[allow(dead_code)]
    pub fn fetch_waker(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<WakerResponse>(
                &cfg,
                Method::GET,
                "/api/waker",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Waker(res));
        });
    }

    /// 写入唤醒台账判定（`POST /api/waker/decide`）。
    #[allow(dead_code)]
    pub fn decide_waker(&self, req: WakerDecideRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let key = req.key.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req).unwrap_or_default();
            let res = request_json_lenient::<WakerDecideResponse>(
                &cfg,
                Method::POST,
                "/api/waker/decide",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::WakerDecided { key, result: res },
            );
        });
    }

    /// 读取内置 Aurabot 运行态（`GET /api/aurabot/status`）。
    #[allow(dead_code)]
    pub fn fetch_aurabot_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<AurabotStatusResponse>(
                &cfg,
                "/api/aurabot/status",
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotStatus(res));
        });
    }

    // ── 3. 设置 / LLM 供应商与模型 / 首启向导 / 手机配对 ────────────────────

    /// 读取完整参数视图（`GET /api/config`，凭据已由服务端脱敏仅给 `hasKey`）。
    #[allow(dead_code)]
    pub fn fetch_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<ConfigViewResponse>(
                &cfg,
                Method::GET,
                "/api/config",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Config(res));
        });
    }

    /// 原子保存配置补丁（`POST /api/config`）。
    /// 安全铁律：绝不在任何日志、错误文案或调试信息中打印 `patch` 或 API Key 原文。
    #[allow(dead_code)]
    pub fn save_config(&self, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let wrapped = match patch {
                Value::Object(map) if map.contains_key("patch") => Value::Object(map),
                other => json!({ "patch": other }),
            };
            let body = serde_json::to_vec(&wrapped).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ConfigSaveResponse>(
                &cfg,
                Method::POST,
                "/api/config",
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ConfigSaved(res));
        });
    }

    /// 读取 13+ 内置与已配 LLM 供应商清单（`GET /api/llm/providers`）。
    #[allow(dead_code)]
    pub fn fetch_llm_providers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<LlmProvidersResponse>(
                &cfg,
                "/api/llm/providers",
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::LlmProviders(res));
        });
    }

    /// 读取可用模型清单（`GET /api/llm/models`，支持可选按 `provider` 过滤）。
    #[allow(dead_code)]
    pub fn fetch_llm_models(&self, provider: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match provider.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(p) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("provider", p.trim())
                        .finish();
                    format!("/api/llm/models?{qs}")
                }
                None => "/api/llm/models".to_string(),
            };
            let res = get_json::<LlmModelsResponse>(&cfg, &ep, Duration::from_secs(5)).await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::LlmModels {
                    provider,
                    result: res,
                },
            );
        });
    }

    /// 读取首启向导状态（`GET /api/setup/status`）。
    #[allow(dead_code)]
    pub fn fetch_setup_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SetupStatusResponse>(
                &cfg,
                Method::GET,
                "/api/setup/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SetupStatus(res));
        });
    }

    /// 保存首启向导配置（`POST /api/setup/save`，绝不打印密钥原文）。
    #[allow(dead_code)]
    pub fn save_setup(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SetupSaveResponse>(
                &cfg,
                Method::POST,
                "/api/setup/save",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SetupSaved(res));
        });
    }

    /// 完成首启向导并可选携带配置一步保存（`POST /api/setup/complete`，绝不打印密钥原文）。
    #[allow(dead_code)]
    pub fn complete_setup(&self, payload: Option<Value>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = match payload {
                Some(v) => serde_json::to_vec(&v).unwrap_or_else(|_| b"{}".to_vec()),
                None => b"{}".to_vec(),
            };
            let res = request_json_lenient::<SetupCompleteResponse>(
                &cfg,
                Method::POST,
                "/api/setup/complete",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SetupCompleted(res));
        });
    }

    /// 读取手机配对通道与已配对设备状态（真实后端路由 `GET /api/chat/status`）。
    #[allow(dead_code)]
    pub fn fetch_pairing_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<PairingStatusResponse>(
                &cfg,
                Method::GET,
                "/api/chat/status",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingStatus(res));
        });
    }

    /// 生成一次性 6 位手机配对码（真实后端路由 `POST /api/chat/pair-code`）。
    #[allow(dead_code)]
    pub fn create_pairing_code(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<PairingCodeResponse>(
                &cfg,
                Method::POST,
                "/api/chat/pair-code",
                Some(b"{}".to_vec()),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingCode(res));
        });
    }

    /// 撤销指定手机设备（传 `Some(id)`）或撤销全部已配对设备（传 `None`）。
    /// 真实后端路由：`POST /api/chat/revoke` / `POST /api/chat/revoke?id=...`
    #[allow(dead_code)]
    pub fn revoke_pairing_device(&self, device_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match device_id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(id) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("id", id.trim())
                        .finish();
                    format!("/api/chat/revoke?{qs}")
                }
                None => "/api/chat/revoke".to_string(),
            };
            let res = request_json_lenient::<PairingRevokeResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::PairingRevoked(res));
        });
    }

    // ── 4. ECHO 权威视图 / 实时增量 / 索引同步 / 体检 / 哨兵 / 日记 ─────────

    /// 读取 ECHO 权威源只读快照（`GET /api/echo/authority-view`）。
    #[allow(dead_code)]
    pub fn fetch_echo_authority(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoAuthorityViewResponse>(
                &cfg,
                Method::GET,
                "/api/echo/authority-view",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoAuthority(res));
        });
    }

    /// 读取 ECHO 实时增量器官状态（`GET /api/echo-live`）。
    #[allow(dead_code)]
    pub fn fetch_echo_live(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<EchoLiveResponse>(&cfg, "/api/echo-live", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoLive(res));
        });
    }

    /// 读取自动索引增量同步状态与写锁（`GET /api/index/status`）。
    #[allow(dead_code)]
    pub fn fetch_index_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<IndexSyncStatusResponse>(
                &cfg,
                Method::GET,
                "/api/index/status",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::IndexStatus(res));
        });
    }

    /// 立即触发一次 ECHO 索引增量同步（`POST /api/index/sync`，202 表示后台启动）。
    #[allow(dead_code)]
    pub fn trigger_index_sync(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<IndexSyncTriggerResponse>(
                &cfg,
                Method::POST,
                "/api/index/sync",
                Some(b"{}".to_vec()),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::IndexSyncTriggered(res));
        });
    }

    /// 读取 ECHO 15 项深度体检（真实后端路由 `GET /api/echo`，`force=true` 带 `?force=1`）。
    #[allow(dead_code)]
    pub fn fetch_echo_doctor(&self, force: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if force { "/api/echo?force=1" } else { "/api/echo" };
            let res = request_json_lenient::<EchoDoctorResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoDoctor(res));
        });
    }

    /// 读取回声哨兵体检结果（`GET /api/echo-sentinel`，`refresh=true` 触发实时探测）。
    #[allow(dead_code)]
    pub fn fetch_echo_sentinel(&self, refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if refresh {
                "/api/echo-sentinel?refresh=1"
            } else {
                "/api/echo-sentinel"
            };
            let res = request_json_lenient::<EchoSentinelResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoSentinel(res));
        });
    }

    /// 列出日记目录中的 Markdown 日记（`GET /api/diary/list`）。
    #[allow(dead_code)]
    pub fn fetch_diary_list(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<DiaryListResponse>(&cfg, "/api/diary/list", Duration::from_secs(5))
                    .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DiaryList(res));
        });
    }

    /// 读取单篇日记全文（`GET /api/diary/doc?name=...`）。
    #[allow(dead_code)]
    pub fn fetch_diary_doc(&self, name: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let qs = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("name", &name)
                .finish();
            let ep = format!("/api/diary/doc?{qs}");
            let res = request_json_lenient::<DiaryDocResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DiaryDoc { name, result: res });
        });
    }

    // ── 5. 体征 / 器官 / 自主 / 换气诊断与实控 / Live2D / MCP Client Hub ────

    /// 读取轻量心跳体征（`GET /api/vitals`）。
    #[allow(dead_code)]
    pub fn fetch_vitals(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<VitalsResponse>(&cfg, "/api/vitals", Duration::from_secs(4)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Vitals(res));
        });
    }

    /// 读取 7 项核心器官状态卡（`GET /api/organs`）。
    #[allow(dead_code)]
    pub fn fetch_organs(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<OrgansResponse>(&cfg, "/api/organs", Duration::from_secs(6)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Organs(res));
        });
    }

    /// 读取自主状态与当前 lead 解析结论（`GET /api/autonomy`）。
    #[allow(dead_code)]
    pub fn fetch_autonomy(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<AutonomyResponse>(&cfg, "/api/autonomy", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Autonomy(res));
        });
    }

    /// 读取换气候选污染段诊断详情（`GET /api/diagnose`，可选指定 `session`）。
    #[allow(dead_code)]
    pub fn fetch_diagnose(&self, session: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match session.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("session", sid.trim())
                        .finish();
                    format!("/api/diagnose?{qs}")
                }
                None => "/api/diagnose".to_string(),
            };
            let res = request_json_lenient::<DiagnoseResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Diagnose(res));
        });
    }

    /// 读取定点清理回执历史（只读 `GET /api/cleanup`）。
    #[allow(dead_code)]
    pub fn fetch_cleanup(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<CleanupResponse>(&cfg, "/api/cleanup", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Cleanup(res));
        });
    }

    /// 读取换气活跃会话预警面板与近 20 次巡视记录（`GET /api/huanqi/panel`）。
    #[allow(dead_code)]
    pub fn fetch_huanqi_panel(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<HuanqiPanelResponse>(
                &cfg,
                Method::GET,
                "/api/huanqi/panel",
                None,
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HuanqiPanel(res));
        });
    }

    /// 触发一次换气主动巡视（`POST /api/huanqi/auto`，默认推荐 `dry_run=true`）。
    #[allow(dead_code)]
    pub fn trigger_huanqi_auto(&self, dry_run: bool, active_minutes: Option<u32>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("dryRun".into(), json!(dry_run));
            if let Some(mins) = active_minutes {
                obj.insert("activeMinutes".into(), json!(mins));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<HuanqiAutoResponse>(
                &cfg,
                Method::POST,
                "/api/huanqi/auto",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HuanqiAuto(res));
        });
    }

    /// 对指定会话触发换气诊断或干预（`POST /api/huanqi/intervene`）。
    #[allow(dead_code)]
    pub fn trigger_huanqi_intervene(&self, session_id: String, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "dryRun": dry_run,
            }))
            .unwrap_or_default();
            let res = request_json_lenient::<HuanqiInterveneResponse>(
                &cfg,
                Method::POST,
                "/api/huanqi/intervene",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HuanqiIntervene(res));
        });
    }

    /// 获取全部内置 + 用户导入 Live2D 形象列表与当前激活偏好（`GET /api/avatars`）。
    #[allow(dead_code)]
    pub fn fetch_avatars(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res =
                get_json::<AvatarsListResponse>(&cfg, "/api/avatars", Duration::from_secs(5)).await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Avatars(res));
        });
    }

    /// 切换当前激活 Live2D 形象与可选默认舞台模式（`POST /api/avatars/active`）。
    #[allow(dead_code)]
    pub fn select_avatar(&self, id: String, stage_mode: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("activeId".into(), json!(id));
            if let Some(m) = stage_mode.filter(|s| s == "galaxy" || s == "live2d") {
                obj.insert("stageMode".into(), json!(m));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_default();
            let res = request_json_lenient::<AvatarsListResponse>(
                &cfg,
                Method::POST,
                "/api/avatars/active",
                Some(body),
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AvatarSelected(res));
        });
    }

    /// 按指定角色 id 异步拉取立绘贴图资产（`GET /api/avatars/asset/:id/:filename`），回送到既有 `ApiEvent::AvatarAsset`。
    #[allow(dead_code)]
    pub fn fetch_avatar_asset_for(&self, avatar_id: String, key: &'static str, filename: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let path = format!(
                "/api/avatars/asset/{}/{}",
                encode_segment(&avatar_id),
                encode_segment(&filename)
            );
            if let Ok((st, bytes)) =
                http_request(&cfg, Method::GET, &path, None, Duration::from_secs(5)).await
            {
                if st.is_success() && bytes.len() > 256 {
                    let _ = tx.send(ApiEvent::AvatarAsset { key, bytes });
                    notify_repaint(&repaint);
                }
            }
        });
    }

    /// 获取外部 MCP Client Hub 全部已登记 Server 状态（真实后端路由 `GET /api/harness/mcp-servers`）。
    #[allow(dead_code)]
    pub fn fetch_mcp_hub_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<McpHubStatusResponse>(
                &cfg,
                Method::GET,
                "/api/harness/mcp-servers",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::McpHubStatus(res));
        });
    }

    /// 添加并连接外部 MCP Server（`POST /api/harness/mcp-servers`）。
    #[allow(dead_code)]
    pub fn add_mcp_server(&self, spec: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&spec).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<McpHubActionResponse>(
                &cfg,
                Method::POST,
                "/api/harness/mcp-servers",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::McpHubAction {
                    action: "add".to_string(),
                    result: res,
                },
            );
        });
    }

    /// 重连指定外部 MCP Server（`POST /api/harness/mcp-servers/:id/reconnect`）。
    #[allow(dead_code)]
    pub fn reconnect_mcp_server(&self, server_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/harness/mcp-servers/{}/reconnect",
                encode_segment(&server_id)
            );
            let res = request_json_lenient::<McpHubActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(18),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::McpHubAction {
                    action: format!("reconnect:{server_id}"),
                    result: res,
                },
            );
        });
    }

    /// 断开指定外部 MCP Server（`POST /api/harness/mcp-servers/:id/disconnect`）。
    #[allow(dead_code)]
    pub fn disconnect_mcp_server(&self, server_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/harness/mcp-servers/{}/disconnect",
                encode_segment(&server_id)
            );
            let res = request_json_lenient::<McpHubActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::McpHubAction {
                    action: format!("disconnect:{server_id}"),
                    result: res,
                },
            );
        });
    }

    /// 移除指定外部 MCP Server 并回收工具（`DELETE /api/harness/mcp-servers/:id`）。
    #[allow(dead_code)]
    pub fn remove_mcp_server(&self, server_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/harness/mcp-servers/{}", encode_segment(&server_id));
            let res = request_json_lenient::<McpHubActionResponse>(
                &cfg,
                Method::DELETE,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::McpHubAction {
                    action: format!("remove:{server_id}"),
                    result: res,
                },
            );
        });
    }

    // ── 6. v1.6.0 Aurabot QQ 一键打通 / Harness 换气整理 / 联邦工作区与直投 ──

    /// 只读探诊 QQ / OneBot 网关与登录态（`GET /api/aurabot/qq-probe`，0 写盘，绝不回显 token）。
    #[allow(dead_code)]
    pub fn probe_qq_gateway(&self) {
        self.probe_qq_gateway_with_options(None, None, None, None);
    }

    /// 带可选覆盖参数只读探诊 QQ / OneBot 网关（`GET /api/aurabot/qq-probe?...`）。
    #[allow(dead_code)]
    pub fn probe_qq_gateway_with_options(
        &self,
        http_url: Option<String>,
        ws_url: Option<String>,
        onebot_config_path: Option<String>,
        token_env: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(u) = http_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("httpUrl", u);
                has_q = true;
            }
            if let Some(u) = ws_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("wsUrl", u);
                has_q = true;
            }
            if let Some(p) = onebot_config_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("onebotConfigPath", p);
                has_q = true;
            }
            if let Some(te) = token_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("tokenEnv", te);
                has_q = true;
            }
            if has_q {
                format!("/api/aurabot/qq-probe?{}", ser.finish())
            } else {
                "/api/aurabot/qq-probe".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<QqProbeResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::QqProbe(res));
        });
    }

    /// 一键打通 Aurabot QQ / OneBot 连接（`POST /api/aurabot/qq-connect`）。
    /// 安全红线：绝不在任何日志、错误文案或调试输出中回显 payload 或 token 原文。
    #[allow(dead_code)]
    pub fn connect_qq_one_click(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<QqConnectResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/qq-connect",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::QqConnect(res));
        });
    }

    /// 对指定原生 Harness 会话触发换气整理上下文（`POST /api/harness/compact`）。
    #[allow(dead_code)]
    pub fn trigger_harness_compact(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "reason": "manual-compact",
            }))
            .unwrap_or_default();
            let res = request_json_lenient::<HarnessCompactResponse>(
                &cfg,
                Method::POST,
                "/api/harness/compact",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HarnessCompact(res));
        });
    }

    /// 读取跨平台宿主专属通信工作区与活跃会话路由映射（`GET /api/federation/workspaces`）。
    #[allow(dead_code)]
    pub fn fetch_federation_workspaces(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<FederationWorkspacesResponse>(
                &cfg,
                Method::GET,
                "/api/federation/workspaces",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::FederationWorkspaces(res));
        });
    }

    /// 保存宿主专属通信工作区与默认承接会话映射（`POST /api/federation/workspaces`）。
    #[allow(dead_code)]
    pub fn save_federation_workspace(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<GenericActionResponse>(
                &cfg,
                Method::POST,
                "/api/federation/workspaces",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::FederationWorkspaceSaved(res));
        });
    }

    /// 按目标宿主、工作区与会话 ID 执行跨平台真实投递（含自愈拉起，`POST /api/federation/deliver`）。
    #[allow(dead_code)]
    pub fn deliver_federation_session(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<FederationDeliverResponse>(
                &cfg,
                Method::POST,
                "/api/federation/deliver",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::FederationDeliver(res));
        });
    }

    // ── 7. v2.0.0 可选模型目录 / 5 档思考强度 / Harness 六槽位与前缀缓存遥测 /
    //       3D 星图拓扑与织网 / HMM 候选《墨》 / 四域存储健康与维护 / Soul Ark ──

    /// 拉取完整可选模型目录、按供应商分组与 5 档思考强度（`GET /api/models`，零密钥回显）。
    #[allow(dead_code)]
    #[allow(dead_code)]
    pub fn fetch_companion_state(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<crate::models::CompanionStateResponse>(
                &cfg,
                Method::GET,
                "/api/companion/state",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionState(res));
        });
    }

    #[allow(dead_code)]
    pub fn fetch_companion_bus_commands(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<crate::models::CompanionBusCommandsResponse>(
                &cfg,
                Method::GET,
                "/api/companion/bus/commands",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionBusCommands(res));
        });
    }

    #[allow(dead_code)]
    pub fn invoke_companion_bus_command(
        &self,
        command: String,
        args: String,
        raw_text: String,
        session_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("command".to_string(), Value::String(command));
            obj.insert("args".to_string(), Value::String(args));
            obj.insert("rawText".to_string(), Value::String(raw_text));
            obj.insert("source".to_string(), Value::String("pet-input".to_string()));
            if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
                obj.insert("sessionId".to_string(), Value::String(sid));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::CompanionBusInvokeResponse>(
                &cfg,
                Method::POST,
                "/api/companion/bus/invoke",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionBusInvoked(res));
        });
    }

    #[allow(dead_code)]
    pub fn fetch_companion_persona(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<crate::models::CompanionPersonaResponse>(
                &cfg,
                Method::GET,
                "/api/companion/persona",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionPersona(res));
        });
    }

    #[allow(dead_code)]
    pub fn save_companion_persona(&self, text: String, persona_mode: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "text": text,
                "personaMode": persona_mode,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::CompanionPersonaResponse>(
                &cfg,
                Method::POST,
                "/api/companion/persona",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionPersonaSaved(res));
        });
    }

    #[allow(dead_code)]
    pub fn save_companion_config(&self, prefs: crate::models::CompanionPrefsDto) {
        self.save_companion_config_with_asr_key(prefs, None);
    }

    #[allow(dead_code)]
    pub fn save_companion_config_with_asr_key(
        &self,
        prefs: crate::models::CompanionPrefsDto,
        asr_api_key: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut val = serde_json::to_value(&prefs).unwrap_or_else(|_| json!({}));
            if let Some(key) = asr_api_key {
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("asrApiKey".to_string(), Value::String(key));
                }
            }
            let body = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::CompanionStateResponse>(
                &cfg,
                Method::POST,
                "/api/companion/config",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionConfigSaved(res));
        });
    }

    #[allow(dead_code)]
    pub fn transcribe_companion_audio(&self, wav_bytes: Vec<u8>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let b64 = encode_base64_standard(&wav_bytes);
            let body = serde_json::to_vec(&json!({ "audioBase64": b64 }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::CompanionAsrResponse>(
                &cfg,
                Method::POST,
                "/api/companion/asr",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionAsrResult(res));
        });
    }

    /// 探测当前 Soul 内核是否提供官方 `/api/notify/status` 语音播报接口（404 时清晰上报 Unsupported，不自建替代接口）
    #[allow(dead_code)]
    pub fn probe_notify_tts_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let cap = match http_request(
                &cfg,
                Method::GET,
                "/api/notify/status",
                None,
                Duration::from_secs(4),
            )
            .await
            {
                Ok((status, bytes)) if status.is_success() => {
                    let v: serde_json::Value =
                        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                    if ok {
                        let tts = v.get("tts");
                        let engine = tts
                            .and_then(|t| t.get("engine"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("local")
                            .to_string();
                        let local_available = tts
                            .and_then(|t| t.get("localAvailable"))
                            .and_then(|x| x.as_bool())
                            .unwrap_or(false);
                        let api_configured = tts
                            .and_then(|t| t.get("apiConfigured"))
                            .and_then(|x| x.as_bool())
                            .unwrap_or(false);
                        crate::pet_tts::PetTtsCapability::Available {
                            engine,
                            local_available,
                            api_configured,
                        }
                    } else {
                        crate::pet_tts::PetTtsCapability::Unsupported(
                            "状态响应无效".to_string(),
                        )
                    }
                }
                Ok((status, _)) if status == StatusCode::NOT_FOUND => {
                    crate::pet_tts::PetTtsCapability::Unsupported("内核版本暂未内置 /api/notify".to_string())
                }
                Ok((status, _)) => crate::pet_tts::PetTtsCapability::Unsupported(format!(
                    "HTTP {}",
                    status.as_u16()
                )),
                Err(_) => {
                    crate::pet_tts::PetTtsCapability::Unsupported("暂未连接到内核".to_string())
                }
            };
            send_ext(&tx_ext, &repaint, ApiExtEvent::PetNotifyStatus(cap));
        });
    }

    /// 复用 Soul 官方 `POST /api/notify/tts` 合成语音，随后 `GET /api/notify/audio/<id>` 拉取 WAV
    #[allow(dead_code)]
    pub fn synthesize_pet_tts_via_soul(&self, seq: u64, text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "text": text }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let result: Result<(String, Vec<u8>), String> = async {
                let (status, bytes) = http_request(
                    &cfg,
                    Method::POST,
                    "/api/notify/tts",
                    Some(body),
                    Duration::from_secs(20),
                )
                .await?;
                if status == StatusCode::NOT_FOUND {
                    return Err("内核未提供 /api/notify/tts 语音接口".to_string());
                }
                let val: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|e| format!("解析 TTS 响应失败: {e}"))?;
                if !status.is_success() {
                    let msg = val
                        .get("error")
                        .and_then(|x| x.as_str())
                        .unwrap_or("语音合成失败");
                    return Err(msg.to_string());
                }
                let audio_url = val
                    .get("url")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !audio_url.starts_with("/api/notify/audio/") {
                    return Err("内核未返回有效的语音音频地址".to_string());
                }
                let (a_status, wav_bytes) = http_request(
                    &cfg,
                    Method::GET,
                    &audio_url,
                    None,
                    Duration::from_secs(15),
                )
                .await?;
                if !a_status.is_success() || wav_bytes.len() < 44 {
                    return Err(format!("获取语音音频失败 (HTTP {})", a_status.as_u16()));
                }
                Ok((audio_url, wav_bytes))
            }
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::PetTtsAudioReady { seq, result },
            );
        });
    }

    /// 登记桌宠自身陪伴会话 ID，通知后端多会话监听总线彻底屏蔽，防自我套娃
    #[allow(dead_code)]
    pub fn set_companion_watch_ignore_session(&self, sid: Option<String>) {
        if let Ok(mut g) = self.watch_ignore_session.lock() {
            *g = sid.clone();
        }
        let Some(id) = sid.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let path = format!(
                "/api/companion/watch/state?ignoreSession={}",
                encode_query_component(&id)
            );
            if let Ok(snap) = request_json_lenient::<crate::models::CompanionWatchSnapshotDto>(
                &cfg,
                Method::GET,
                &path,
                None,
                Duration::from_secs(4),
            )
            .await
            {
                if snap.ok {
                    send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionWatchSnapshot(snap));
                }
            }
        });
    }

    /// 启动长驻断线重连 SSE 监听流 (`GET /api/companion/watch/stream`)，零阻塞推送多会话焦点与 LLM 提醒
    #[allow(dead_code)]
    pub fn start_companion_watch_stream(&self, ignore_session: Option<String>) {
        if let Ok(mut g) = self.watch_ignore_session.lock() {
            *g = ignore_session;
        }
        if self
            .watch_started
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ignore_slot = Arc::clone(&self.watch_ignore_session);

        self.rt.spawn(async move {
            let mut backoff_sec: u64 = 1;
            loop {
                let ignore_q = ignore_slot
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .filter(|s| !s.trim().is_empty());
                let path = match ignore_q {
                    Some(id) => format!(
                        "/api/companion/watch/stream?ignoreSession={}",
                        encode_query_component(&id)
                    ),
                    None => "/api/companion/watch/stream".to_string(),
                };

                let stream_outcome = run_companion_watch_sse_once(
                    &cfg,
                    &path,
                    &tx_ext,
                    &repaint,
                )
                .await;

                match stream_outcome {
                    WatchSseExit::HealthyDrop => {
                        backoff_sec = 1;
                    }
                    WatchSseExit::Unsupported => {
                        tokio::time::sleep(Duration::from_secs(45)).await;
                        continue;
                    }
                    WatchSseExit::Error => {
                        backoff_sec = (backoff_sec * 2).min(15);
                    }
                }
                tokio::time::sleep(Duration::from_secs(backoff_sec)).await;
            }
        });
    }

    /// 触发一次多会话监听模拟提醒（`POST /api/companion/watch/test`），方便设置窗一键验收
    #[allow(dead_code)]
    pub fn trigger_companion_watch_test(
        &self,
        event_type: String,
        title: String,
        detail: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "eventType": event_type,
                "title": title,
                "detail": detail,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res: Result<Option<crate::models::CompanionWatchReminderDto>, String> = async {
                let (status, bytes) = http_request(
                    &cfg,
                    Method::POST,
                    "/api/companion/watch/test",
                    Some(body),
                    Duration::from_secs(15),
                )
                .await?;
                let val: Value =
                    serde_json::from_slice(&bytes).map_err(|e| format!("解析响应失败: {e}"))?;
                if !status.is_success() {
                    let msg = val
                        .get("error")
                        .and_then(|x| x.as_str())
                        .unwrap_or("试测请求失败");
                    return Err(msg.to_string());
                }
                let latest = val
                    .get("latestReminder")
                    .filter(|v| !v.is_null())
                    .and_then(|v| {
                        serde_json::from_value::<crate::models::CompanionWatchReminderDto>(
                            v.clone(),
                        )
                        .ok()
                    });
                Ok(latest)
            }
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionWatchTestResult(res));
        });
    }

    /// 轻量异步上报经源头脱敏的三层桌面状态快照（`POST /api/companion/desktop/report`）
    #[allow(dead_code)]
    pub fn report_desktop_context(&self, sample: crate::desktop_context::DesktopContextSample) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&sample).unwrap_or_else(|_| b"{}".to_vec());
            let res: Result<crate::models::CompanionDesktopReportAckDto, String> = async {
                let (status, bytes) = http_request(
                    &cfg,
                    Method::POST,
                    "/api/companion/desktop/report",
                    Some(body),
                    Duration::from_secs(4),
                )
                .await?;
                if !status.is_success() {
                    return Err(format!("HTTP {}", status.as_u16()));
                }
                serde_json::from_slice(&bytes).map_err(|e| format!("解析桌面状态回执失败: {e}"))
            }
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionDesktopReportAck(res));
        });
    }

    /// 触发一次基于当前电脑真实三层状态（含内置 B 站解析）的休闲搭话试测（`POST /api/companion/desktop/test`）
    #[allow(dead_code)]
    pub fn trigger_companion_desktop_test(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res: Result<Option<crate::models::CompanionWatchReminderDto>, String> = async {
                let (status, bytes) = http_request(
                    &cfg,
                    Method::POST,
                    "/api/companion/desktop/test",
                    Some(b"{}".to_vec()),
                    Duration::from_secs(20),
                )
                .await?;
                let val: Value =
                    serde_json::from_slice(&bytes).map_err(|e| format!("解析响应失败: {e}"))?;
                if !status.is_success() {
                    let msg = val
                        .get("error")
                        .and_then(|x| x.as_str())
                        .unwrap_or("试测休闲搭话失败");
                    return Err(msg.to_string());
                }
                let rem = val
                    .get("reminder")
                    .filter(|v| !v.is_null())
                    .and_then(|v| {
                        serde_json::from_value::<crate::models::CompanionWatchReminderDto>(
                            v.clone(),
                        )
                        .ok()
                    });
                Ok(rem)
            }
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionDesktopTestResult(res));
        });
    }

    /// Phase 1：拉取双脑与后台委派队列实时状态（`GET /api/companion/delegation/status`，携带 `x-soul-token`）。
    #[allow(dead_code)]
    pub fn fetch_delegation_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<crate::models::DelegationStatusDto>(
                &cfg,
                Method::GET,
                "/api/companion/delegation/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionDelegationStatus(res));
        });
    }

    /// Phase 1：显式切换桌宠双脑模式并同步柔接管展开状态以抑制后端 SessionWatcher 自扰（`POST /api/companion/brain-mode`）。
    #[allow(dead_code)]
    pub fn set_companion_brain_mode(
        &self,
        brain_mode: String,
        bound_session_id: Option<String>,
        modal_expanded: Option<bool>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("brainMode".to_string(), Value::String(brain_mode));
            if let Some(sid) = bound_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("boundSessionId".to_string(), Value::String(sid.to_string()));
            }
            if let Some(expanded) = modal_expanded {
                obj.insert("modalExpanded".to_string(), Value::Bool(expanded));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::DelegationActionResponseDto>(
                &cfg,
                Method::POST,
                "/api/companion/brain-mode",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionBrainModeSet(res));
        });
    }

    /// Phase 1：中止当前运行中的后台委派任务，并按需顺位拉起排队中的下一条任务（`POST /api/companion/delegation/abort`）。
    #[allow(dead_code)]
    pub fn abort_delegated_task(&self, task_id: Option<String>, run_queued_next: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            if let Some(tid) = task_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("taskId".to_string(), Value::String(tid.to_string()));
            }
            obj.insert("runQueuedNext".to_string(), Value::Bool(run_queued_next));
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::DelegationActionResponseDto>(
                &cfg,
                Method::POST,
                "/api/companion/delegation/abort",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionDelegationAborted(res));
        });
    }

    /// Phase 1：在满队（1 running + 1 queued）时显式替换排队槽中的任务（`POST /api/companion/delegation/replace`）。
    #[allow(dead_code)]
    pub fn replace_queued_delegated_task(
        &self,
        foreground_sid: String,
        raw_user_input: String,
        emotion: Option<String>,
        reply_to_user: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("foregroundSid".to_string(), Value::String(foreground_sid));
            obj.insert("rawUserInput".to_string(), Value::String(raw_user_input));
            if let Some(emo) = emotion
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("emotion".to_string(), Value::String(emo.to_string()));
            }
            if let Some(reply) = reply_to_user
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("replyToUser".to_string(), Value::String(reply.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::DelegationActionResponseDto>(
                &cfg,
                Method::POST,
                "/api/companion/delegation/replace",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CompanionDelegationReplaced(res));
        });
    }

    /// Phase 1：关闭柔接管弹窗并触发 0-LLM 摘要回灌至前台陪伴会话（`POST /api/companion/delegation/close-modal`）。
    #[allow(dead_code)]
    pub fn close_delegation_modal(
        &self,
        task_id: String,
        foreground_sid: String,
        summary_note: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("taskId".to_string(), Value::String(task_id));
            obj.insert("foregroundSid".to_string(), Value::String(foreground_sid));
            if let Some(note) = summary_note
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("summaryNote".to_string(), Value::String(note.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<crate::models::CloseModalResponseDto>(
                &cfg,
                Method::POST,
                "/api/companion/delegation/close-modal",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::CompanionDelegationModalClosed(res),
            );
        });
    }

    pub fn fetch_models(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SelectableModelsResponse>(
                &cfg,
                Method::GET,
                "/api/models",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SelectableModels(res));
        });
    }

    /// 动态切换指定会话的模型、供应商与 5 档思考强度（`POST /api/harness/model`）。
    #[allow(dead_code)]
    pub fn set_session_model(&self, req: SetSessionModelRequest) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let session_id = req.session_id.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SetSessionModelResponse>(
                &cfg,
                Method::POST,
                "/api/harness/model",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionModelSet {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 读取指定会话的内置 Harness 引擎快照（六槽位分布、99% 前缀缓存命中率、子任务树，`GET /api/harness/engine`）。
    #[allow(dead_code)]
    pub fn fetch_harness_engine(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let trimmed = session_id.trim();
            let ep = if trimmed.is_empty() {
                "/api/harness/engine".to_string()
            } else {
                let qs = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("sessionId", trimmed)
                    .finish();
                format!("/api/harness/engine?{qs}")
            };
            let res = request_json_lenient::<SessionEngineSnapshot>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::HarnessEngine {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 只读采样图记忆 3D 星图拓扑（节点/异构边/跨平台桥边统计/HMM 活跃脉冲，`GET /api/echo/graph/topology`）。
    #[allow(dead_code)]
    pub fn fetch_graph_topology(
        &self,
        active_session_id: Option<String>,
        limit_nodes: Option<usize>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(lim) = limit_nodes {
                let clamped = lim.clamp(1, 1000);
                ser.append_pair("limitNodes", &clamped.to_string());
                has_q = true;
            }
            if let Some(sid) = active_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("session", sid);
                has_q = true;
            }
            if has_q {
                format!("/api/echo/graph/topology?{}", ser.finish())
            } else {
                "/api/echo/graph/topology".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<GraphTopologyResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GraphTopology(res));
        });
    }

    /// 触发跨平台图记忆增量织网（`mo_anchor` / `semantic_bridge` / `co_entity`，`POST /api/echo/graph/enrich`）。
    #[allow(dead_code)]
    pub fn trigger_graph_enrich(&self, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "dryRun": dry_run }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<GraphEnrichResponse>(
                &cfg,
                Method::POST,
                "/api/echo/graph/enrich",
                Some(body),
                Duration::from_secs(45),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GraphEnrich(res));
        });
    }

    /// 只读拉取待审核 HMM 候选《墨》队列（`GET /api/echo/hmm/candidates`）。
    #[allow(dead_code)]
    pub fn fetch_hmm_candidates(&self) {
        self.fetch_hmm_candidates_filtered(None, None, None);
    }

    /// 按状态、会话与条数过滤拉取 HMM 候选《墨》队列（`GET /api/echo/hmm/candidates?...`）。
    #[allow(dead_code)]
    pub fn fetch_hmm_candidates_filtered(
        &self,
        status: Option<String>,
        session_id: Option<String>,
        limit: Option<usize>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            let mut has_q = false;
            if let Some(st) = status.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                ser.append_pair("status", st);
                has_q = true;
            }
            if let Some(sid) = session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                ser.append_pair("session", sid);
                has_q = true;
            }
            if let Some(lim) = limit {
                ser.append_pair("limit", &lim.clamp(1, 200).to_string());
                has_q = true;
            }
            if has_q {
                format!("/api/echo/hmm/candidates?{}", ser.finish())
            } else {
                "/api/echo/hmm/candidates".to_string()
            }
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<HmmCandidatesResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HmmCandidates(res));
        });
    }

    /// 审核决定候选《墨》（`action`: `"accept"` | `"dismiss"`，`POST /api/echo/hmm/candidates/decide`）。
    #[allow(dead_code)]
    pub fn decide_hmm_candidate(&self, candidate_id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let cid = candidate_id.clone();
        let act = action.clone();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "id": candidate_id,
                "decision": action,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<HmmCandidateDecideResponse>(
                &cfg,
                Method::POST,
                "/api/echo/hmm/candidates/decide",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::HmmCandidateDecided {
                    candidate_id: cid,
                    action: act,
                    result: res,
                },
            );
        });
    }

    /// 纯只读四域分层存储健康体检（`GET /api/storage/health`，0 字节写盘）。
    #[allow(dead_code)]
    pub fn fetch_storage_health(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<TieredStorageHealthResponse>(
                &cfg,
                Method::GET,
                "/api/storage/health",
                None,
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::StorageHealth(res));
        });
    }

    /// 触发 SQLite 查询优化器维护（`ANALYZE` + `PRAGMA optimize`，`POST /api/storage/maintain`）。
    #[allow(dead_code)]
    pub fn run_storage_maintain(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<StorageMaintainResponse>(
                &cfg,
                Method::POST,
                "/api/storage/maintain",
                Some(b"{}".to_vec()),
                Duration::from_secs(60),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::StorageMaintain(res));
        });
    }

    /// 导出零凭据泄露 Soul Ark 灵魂方舟迁徙包（`POST /api/ark/export`）。
    #[allow(dead_code)]
    pub fn export_soul_ark(&self, label: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            if let Some(lb) = label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("label".into(), json!(lb));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SoulArkResponse>(
                &cfg,
                Method::POST,
                "/api/ark/export",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SoulArkExport(res));
        });
    }

    /// 纯只读校验 Soul Ark 迁徙包 SHA-256 清单与零凭据泄露约束（`GET /api/ark/verify?path=...`）。
    #[allow(dead_code)]
    pub fn verify_soul_ark(&self, ark_path: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let qs = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("path", ark_path.trim())
                .finish();
            let ep = format!("/api/ark/verify?{qs}");
            let res = request_json_lenient::<SoulArkResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SoulArkVerify(res));
        });
    }

    /// 校验并导入/预演还原 Soul Ark 迁徙包（`POST /api/ark/import`）。
    #[allow(dead_code)]
    pub fn import_soul_ark(
        &self,
        ark_path: String,
        target_dir: Option<String>,
        dry_run: bool,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("arkPath".into(), json!(ark_path.trim()));
            obj.insert("dryRun".into(), json!(dry_run));
            if let Some(dir) = target_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                obj.insert("targetDir".into(), json!(dir));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SoulArkResponse>(
                &cfg,
                Method::POST,
                "/api/ark/import",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SoulArkImport(res));
        });
    }

    // ── 8. 插件扩展工作台：既视感 3.0 (DejaVu) 与 智能体委员会 (Committee / Swarm) ──

    pub fn fetch_dejavu_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<DejaVuStatusResponse>(
                &cfg,
                Method::GET,
                "/api/p/dejavu/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuStatus(res));
        });
    }

    pub fn fetch_dejavu_cards(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<DejaVuCardsResponse>(
                &cfg,
                Method::GET,
                "/api/p/dejavu/cards?history=1",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuCards(res));
        });
    }

    pub fn fetch_dejavu_seeds(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<DejaVuSeedsResponse>(
                &cfg,
                Method::GET,
                "/api/p/dejavu/seeds",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuSeeds(res));
        });
    }

    pub fn fetch_dejavu_events(&self, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = format!("/api/p/dejavu/events?limit={}", limit.clamp(10, 200));
        self.rt.spawn(async move {
            let res = request_json_lenient::<DejaVuEventsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuEvents(res));
        });
    }

    pub fn fetch_dejavu_continuity_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<DejaVuContinuityStatusResponse>(
                &cfg,
                Method::GET,
                "/api/p/dejavu/continuity/status",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuContinuityStatus(res));
        });
    }

    pub fn test_dejavu_recall(&self, text: String, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "text": text,
                "sessionId": "native-desktop-sandbox",
                "dryRun": dry_run,
                "skipCooldown": dry_run,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DejaVuRecallResponse>(
                &cfg,
                Method::POST,
                "/api/p/dejavu/recall",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuRecall(res));
        });
    }

    pub fn preview_dejavu_continuity(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DejaVuContinuityPreviewResponse>(
                &cfg,
                Method::POST,
                "/api/p/dejavu/continuity/preview",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::DejaVuContinuityPreview(res));
        });
    }

    pub fn dejavu_post_action(&self, action: &'static str, endpoint: &'static str, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let act = action.to_string();
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DejaVuActionResponse>(
                &cfg,
                Method::POST,
                endpoint,
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::DejaVuAction {
                    action: act,
                    result: res,
                },
            );
        });
    }

    pub fn fetch_committee_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CommitteeOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/p/agent-committee/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CommitteeOverview(res));
        });
    }

    pub fn fetch_committee_graph(&self, committee_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let cid = committee_id.trim().to_string();
        let ep = format!("/api/p/agent-committee/committees/{cid}/graph");
        self.rt.spawn(async move {
            let res = request_json_lenient::<CommitteeGraphResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::CommitteeGraph {
                    committee_id: cid,
                    result: res,
                },
            );
        });
    }

    pub fn fetch_swarm_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/p/soul-swarm/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::SwarmOverview(res));
        });
    }
}

#[allow(dead_code)]
fn notify_repaint(repaint_ctx: &Arc<Mutex<Option<egui::Context>>>) {
    if let Ok(guard) = repaint_ctx.lock() {
        if let Some(ctx) = guard.as_ref() {
            ctx.request_repaint();
        }
    }
}

#[allow(dead_code)]
fn send_ext(
    tx_ext: &Sender<ApiExtEvent>,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
    ev: ApiExtEvent,
) {
    let _ = tx_ext.send(ev);
    notify_repaint(repaint_ctx);
}

/// 字节级增量 SSE 事件块解析器：
/// - 维护原始字节缓冲，仅按 `\n\n` 或 `\r\n\r\n` 切分完整事件块，彻底避免多字节中文 UTF-8 跨 TCP 分包乱码；
/// - 支持多行 `data:` 拼接、忽略 `: comment` 心跳行与 `data: [DONE]`。
#[allow(dead_code)]
pub struct SseStreamParser {
    buf: Vec<u8>,
}

#[allow(dead_code)]
impl SseStreamParser {
    const MAX_PENDING_BYTES: usize = 8 * 1024 * 1024;

    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(4096),
        }
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<TurnStreamEvent> {
        let mut out = Vec::new();
        if chunk.is_empty() {
            return out;
        }
        self.buf.extend_from_slice(chunk);

        while let Some((split_at, delim_len)) = find_sse_block_boundary(&self.buf) {
            let block_bytes: Vec<u8> = self.buf.drain(..split_at).collect();
            self.buf.drain(..delim_len);
            if let Some(ev) = parse_sse_block_bytes(&block_bytes) {
                out.push(ev);
            }
        }

        if self.buf.len() > Self::MAX_PENDING_BYTES {
            self.buf.clear();
            out.push(TurnStreamEvent::Error {
                message: "SSE 单条事件帧超过 8MB 安全上限，已截断".to_string(),
            });
        }
        out
    }

    pub fn finish(&mut self) -> Vec<TurnStreamEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let tail = std::mem::take(&mut self.buf);
            if let Some(ev) = parse_sse_block_bytes(&tail) {
                out.push(ev);
            }
        }
        out
    }
}

#[allow(dead_code)]
fn find_sse_block_boundary(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < buf.len() {
        if buf[i] == b'\n' && buf[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < buf.len()
            && buf[i] == b'\r'
            && buf[i + 1] == b'\n'
            && buf[i + 2] == b'\r'
            && buf[i + 3] == b'\n'
        {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

#[allow(dead_code)]
fn parse_sse_block_bytes(block: &[u8]) -> Option<TurnStreamEvent> {
    let text = String::from_utf8_lossy(block);
    let mut data_lines: Vec<&str> = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    let joined = data_lines.join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    TurnStreamEvent::parse_sse_json(&val)
}

#[allow(dead_code)]
async fn run_turn_sse_stream(
    cfg: &ApiClientConfig,
    tx_ext: &Sender<ApiExtEvent>,
    repaint_ctx: &Arc<Mutex<Option<egui::Context>>>,
    req: TurnRequest,
) {
    let session_id = req.session_id.clone();
    let max_steps = req.max_steps;
    let emit_fail = |msg: String| {
        send_ext(
            tx_ext,
            repaint_ctx,
            ApiExtEvent::TurnStream(TurnStreamEvent::Error { message: msg }),
        );
        send_ext(
            tx_ext,
            repaint_ctx,
            ApiExtEvent::TurnStream(TurnStreamEvent::End {
                session_id: Some(session_id.clone()),
                steps: None,
                max_steps,
                max_steps_reached: false,
                can_continue: false,
                aborted: false,
                loop_guard_triggered: false,
            }),
        );
    };

    let safe_base = match validate_target_url(&cfg.base_url) {
        Ok(u) => u,
        Err(e) => {
            emit_fail(e);
            return;
        }
    };
    let parsed = match Url::parse(&safe_base) {
        Ok(u) => u,
        Err(e) => {
            emit_fail(format!("基础地址非法: {e}"));
            return;
        }
    };
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");

    let mut payload_obj = serde_json::Map::new();
    payload_obj.insert("sessionId".into(), json!(req.session_id));
    payload_obj.insert("continueTurn".into(), json!(req.continue_turn));
    if let Some(t) = req.text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        payload_obj.insert("text".into(), json!(t));
    }
    if let Some(ms) = req.max_steps {
        payload_obj.insert("maxSteps".into(), json!(ms));
    }
    if let Some(p) = req
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload_obj.insert("provider".into(), json!(p));
    }
    if let Some(m) = req.model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        payload_obj.insert("model".into(), json!(m));
    }
    if let Some(eff) = req
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload_obj.insert("reasoningEffort".into(), json!(eff));
    }
    if !req.images.is_empty() {
        let arr: Vec<Value> = req
            .images
            .iter()
            .filter(|im| !im.data.trim().is_empty())
            .map(|im| {
                let mt = if im.media_type.trim().is_empty() {
                    "image/png"
                } else {
                    im.media_type.trim()
                };
                json!({ "mediaType": mt, "data": im.data.trim() })
            })
            .collect();
        if !arr.is_empty() {
            payload_obj.insert("images".into(), Value::Array(arr));
        }
    }
    if let Some(prof) = req
        .profile
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload_obj.insert("profile".into(), json!(prof));
    }
    if let Some(mt) = req.max_output_tokens {
        payload_obj.insert("maxOutputTokens".into(), json!(mt));
    }
    if let Some(tp) = req
        .tool_policy
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        payload_obj.insert("toolPolicy".into(), json!(tp));
    }
    if let Some(co) = &req.companion_options {
        if let Ok(v) = serde_json::to_value(co) {
            payload_obj.insert("companionOptions".into(), v);
        }
    }
    if let Some(atts) = req.attachments.as_ref().filter(|v| !v.is_empty()) {
        if let Ok(v) = serde_json::to_value(atts) {
            payload_obj.insert("attachments".into(), v);
        }
    }
    if !req.granted_read_paths.is_empty() {
        let cleaned: Vec<&str> = req
            .granted_read_paths
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !cleaned.is_empty() {
            payload_obj.insert("grantedReadPaths".into(), json!(cleaned));
        }
    }
    let payload = serde_json::to_vec(&Value::Object(payload_obj)).unwrap_or_default();

    let connect_fut = async {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| format!("连接 {connect_addr} 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("SSE HTTP 握手失败: {e}"))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut builder = Request::builder()
            .method(Method::POST)
            .uri("/api/turn")
            .header("Host", host_header)
            .header("Accept", "text/event-stream")
            .header("Cache-Control", "no-cache")
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Connection", "close");

        if let Some(tok) = &cfg.token {
            if !tok.is_empty() {
                builder = builder.header("X-Soul-Token", tok.as_str());
            }
        }

        let req = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| format!("构造 /api/turn 请求失败: {e}"))?;

        sender
            .send_request(req)
            .await
            .map_err(|e| format!("发送 /api/turn 请求失败: {e}"))
    };

    let resp = match tokio::time::timeout(Duration::from_secs(20), connect_fut).await {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            emit_fail(e);
            return;
        }
        Err(_) => {
            emit_fail("连接 /api/turn 响应头超时 (20s)".to_string());
            return;
        }
    };

    let status = resp.status();
    if !status.is_success() {
        let err_bytes = match tokio::time::timeout(Duration::from_secs(5), resp.into_body().collect()).await {
            Ok(Ok(col)) => col.to_bytes().to_vec(),
            _ => Vec::new(),
        };
        emit_fail(extract_error_text(status, &err_bytes));
        return;
    }

    let mut parser = SseStreamParser::new();
    let mut saw_end = false;
    let mut body = resp.into_body();

    loop {
        match tokio::time::timeout(Duration::from_secs(300), body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Some(chunk) = frame.data_ref() {
                    for ev in parser.push_bytes(chunk) {
                        if matches!(ev, TurnStreamEvent::End { .. }) {
                            saw_end = true;
                        }
                        send_ext(tx_ext, repaint_ctx, ApiExtEvent::TurnStream(ev));
                    }
                }
            }
            Ok(Some(Err(e))) => {
                send_ext(
                    tx_ext,
                    repaint_ctx,
                    ApiExtEvent::TurnStream(TurnStreamEvent::Error {
                        message: format!("SSE 流式帧读取中断: {e}"),
                    }),
                );
                break;
            }
            Ok(None) => break,
            Err(_) => {
                send_ext(
                    tx_ext,
                    repaint_ctx,
                    ApiExtEvent::TurnStream(TurnStreamEvent::Error {
                        message: "SSE 响应流空闲超时 (300s)".to_string(),
                    }),
                );
                break;
            }
        }
    }

    for ev in parser.finish() {
        if matches!(ev, TurnStreamEvent::End { .. }) {
            saw_end = true;
        }
        send_ext(tx_ext, repaint_ctx, ApiExtEvent::TurnStream(ev));
    }

    if !saw_end {
        send_ext(
            tx_ext,
            repaint_ctx,
            ApiExtEvent::TurnStream(TurnStreamEvent::End {
                session_id: Some(session_id),
                steps: None,
                max_steps,
                max_steps_reached: false,
                can_continue: false,
                aborted: false,
                loop_guard_triggered: false,
            }),
        );
    }
}

/// 宽容 JSON 请求器：即使服务端返回 400/404/409/503，只要响应体是可反序列化为 `T` 的结构化业务回执就透传 `Ok(T)`，
/// 否则返回 `Err(extract_error_text(...))`；绝不回显任何请求体内容或密钥。
#[allow(dead_code)]
fn encode_base64_standard(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

async fn request_json_lenient<T: serde::de::DeserializeOwned>(
    cfg: &ApiClientConfig,
    method: Method,
    path_and_query: &str,
    body: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<T, String> {
    let (status, resp_body) = http_request(cfg, method, path_and_query, body, timeout).await?;
    match serde_json::from_slice::<T>(&resp_body) {
        Ok(parsed) => {
            if status.is_success() {
                Ok(parsed)
            } else if let Ok(v) = serde_json::from_slice::<Value>(&resp_body) {
                let has_structured = v.get("ok").is_some()
                    || v.get("error").is_some()
                    || v.get("errors").is_some()
                    || v.get("code").is_some()
                    || v.get("reason").is_some()
                    || v.get("hint").is_some();
                if has_structured {
                    Ok(parsed)
                } else {
                    Err(extract_error_text(status, &resp_body))
                }
            } else {
                Err(extract_error_text(status, &resp_body))
            }
        }
        Err(e) => {
            if !status.is_success() {
                Err(extract_error_text(status, &resp_body))
            } else {
                Err(format!("JSON 反序列化失败 ({path_and_query}): {e}"))
            }
        }
    }
}

fn encode_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn extract_error_text(status: StatusCode, body: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<Value>(body) {
        let code_prefix = v
            .get("code")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();
        if let Some(err) = v
            .get("error")
            .or_else(|| v.get("message"))
            .and_then(|x| x.as_str())
        {
            let hint = v
                .get("hint")
                .and_then(|x| x.as_str())
                .map(|h| format!(" ({h})"))
                .unwrap_or_default();
            return format!("HTTP {} · {code_prefix}{err}{hint}", status.as_u16());
        }
    }
    format!("HTTP {}", status.as_u16())
}

async fn get_json<T: serde::de::DeserializeOwned>(
    cfg: &ApiClientConfig,
    path_and_query: &str,
    timeout: Duration,
) -> Result<T, String> {
    let (status, body) = http_request(cfg, Method::GET, path_and_query, None, timeout).await?;
    if !status.is_success() {
        return Err(extract_error_text(status, &body));
    }
    serde_json::from_slice::<T>(&body).map_err(|e| format!("JSON 反序列化失败 ({path_and_query}): {e}"))
}

async fn post_json_value(
    cfg: &ApiClientConfig,
    path_and_query: &str,
    body: Vec<u8>,
    timeout: Duration,
) -> Result<Value, String> {
    let (status, resp_body) =
        http_request(cfg, Method::POST, path_and_query, Some(body), timeout).await?;
    if let Ok(v) = serde_json::from_slice::<Value>(&resp_body) {
        if status.is_success() || v.get("error").is_some() {
            return Ok(v);
        }
    }
    if !status.is_success() {
        return Err(extract_error_text(status, &resp_body));
    }
    Ok(json!({ "ok": true }))
}

enum WatchSseExit {
    HealthyDrop,
    Unsupported,
    Error,
}

fn encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

async fn run_companion_watch_sse_once(
    cfg: &ApiClientConfig,
    path_and_query: &str,
    tx_ext: &Sender<ApiExtEvent>,
    repaint: &Arc<Mutex<Option<egui::Context>>>,
) -> WatchSseExit {
    let Ok(safe_base) = validate_target_url(&cfg.base_url) else {
        return WatchSseExit::Error;
    };
    let Ok(parsed) = Url::parse(&safe_base) else {
        return WatchSseExit::Error;
    };
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");

    let stream = match tokio::time::timeout(
        Duration::from_secs(6),
        TcpStream::connect(&connect_addr),
    )
    .await
    {
        Ok(Ok(s)) => s,
        _ => return WatchSseExit::Error,
    };

    let io = TokioIo::new(stream);
    let (mut sender, conn) = match tokio::time::timeout(
        Duration::from_secs(6),
        hyper::client::conn::http1::handshake(io),
    )
    .await
    {
        Ok(Ok(pair)) => pair,
        _ => return WatchSseExit::Error,
    };

    tokio::spawn(async move {
        let _ = conn.await;
    });

    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(path_and_query)
        .header("Host", host_header)
        .header("Accept", "text/event-stream")
        .header("Cache-Control", "no-cache");
    if let Some(tok) = cfg.token.as_deref().filter(|s| !s.trim().is_empty()) {
        builder = builder.header("X-Soul-Token", tok.trim());
    }
    let Ok(req) = builder.body(Full::new(Bytes::new())) else {
        return WatchSseExit::Error;
    };

    let resp = match tokio::time::timeout(Duration::from_secs(6), sender.send_request(req)).await {
        Ok(Ok(r)) => r,
        _ => return WatchSseExit::Error,
    };

    let status = resp.status();
    if status == StatusCode::NOT_FOUND || status == StatusCode::METHOD_NOT_ALLOWED {
        return WatchSseExit::Unsupported;
    }
    if !status.is_success() {
        return WatchSseExit::Error;
    }

    let connected_at = std::time::Instant::now();
    let mut body = resp.into_body();
    let mut parser = crate::notify::sse::SseParser::new();

    loop {
        let next = tokio::time::timeout(Duration::from_secs(45), body.frame()).await;
        match next {
            Ok(Some(Ok(frame))) => {
                if let Some(chunk) = frame.data_ref() {
                    for item in parser.push(chunk) {
                        if let crate::notify::sse::SseItem::Event { event, data, .. } = item {
                            let ev_name = event.trim();
                            if ev_name == "watch_snapshot" {
                                if let Ok(snap) = serde_json::from_str::<
                                    crate::models::CompanionWatchSnapshotDto,
                                >(&data)
                                {
                                    send_ext(
                                        tx_ext,
                                        repaint,
                                        ApiExtEvent::CompanionWatchSnapshot(snap),
                                    );
                                }
                            } else if ev_name == "watch_reminder" {
                                if let Ok(rem) = serde_json::from_str::<
                                    crate::models::CompanionWatchReminderDto,
                                >(&data)
                                {
                                    send_ext(
                                        tx_ext,
                                        repaint,
                                        ApiExtEvent::CompanionWatchReminder(rem),
                                    );
                                }
                            } else if ev_name == "delegation_status" {
                                if let Ok(mut st) = serde_json::from_str::<
                                    crate::models::DelegationStatusDto,
                                >(&data)
                                {
                                    if st.error.is_none() {
                                        st.ok = true;
                                    }
                                    send_ext(
                                        tx_ext,
                                        repaint,
                                        ApiExtEvent::CompanionDelegationStatus(Ok(st)),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            Ok(None) | Ok(Some(Err(_))) | Err(_) => {
                return if connected_at.elapsed() >= Duration::from_secs(15) {
                    WatchSseExit::HealthyDrop
                } else {
                    WatchSseExit::Error
                };
            }
        }
    }
}

/// 纯本机 HTTP/1.1 请求执行器（基于 tokio + hyper + hyper-util，零 OpenSSL 依赖）
pub async fn http_request(
    cfg: &ApiClientConfig,
    method: Method,
    path_and_query: &str,
    body: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<(StatusCode, Vec<u8>), String> {
    let safe_base = validate_target_url(&cfg.base_url)?;
    let parsed = Url::parse(&safe_base).map_err(|e| format!("基础地址非法: {e}"))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");

    let fut = async move {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| format!("连接 {connect_addr} 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("HTTP 握手失败: {e}"))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let payload = body.unwrap_or_default();
        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header("Host", host_header)
            .header("Accept", "application/json")
            .header("Connection", "close");

        if !payload.is_empty() {
            builder = builder.header("Content-Type", "application/json; charset=utf-8");
        }
        if let Some(tok) = &cfg.token {
            if !tok.is_empty() {
                builder = builder.header("X-Soul-Token", tok.as_str());
            }
        }

        let req = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| format!("构造请求失败: {e}"))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("请求发送失败: {e}"))?;
        let status = resp.status();
        let collected = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取响应体失败: {e}"))?;
        Ok::<(StatusCode, Vec<u8>), String>((status, collected.to_bytes().to_vec()))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("请求超时 ({}ms): {path_and_query}", timeout.as_millis()))?
}

#[allow(dead_code)]
fn sanitize_header_value(raw: &str) -> String {
    raw.chars()
        .filter(|&c| c.is_ascii() && !matches!(c, '\r' | '\n' | '\0'))
        .collect::<String>()
        .trim()
        .to_string()
}

#[allow(dead_code)]
fn encode_header_value_safe(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed
        .bytes()
        .all(|b| (0x20..=0x7E).contains(&b) && !matches!(b, b'\r' | b'\n'))
        && !trimmed.contains('%')
    {
        trimmed.to_string()
    } else {
        encode_query_component(trimmed)
    }
}

#[allow(dead_code)]
fn parse_attachment_stage_response(
    status: StatusCode,
    resp_body: &[u8],
) -> Result<AttachmentRefDto, String> {
    let parsed_opt = serde_json::from_slice::<AttachmentStageResponseDto>(resp_body).ok();
    if status.is_success() {
        let parsed = parsed_opt
            .ok_or_else(|| format!("解析附件暂存响应失败 (HTTP {})", status.as_u16()))?;
        if parsed.ok {
            if let Some(att) = parsed.attachment {
                return Ok(att);
            }
            return Err("附件暂存响应缺少 attachment 字段".to_string());
        }
        let code_prefix = parsed
            .code
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();
        let err = parsed
            .error
            .filter(|s| !s.trim().is_empty())
            .or_else(|| parsed.why.filter(|s| !s.trim().is_empty()))
            .unwrap_or_else(|| "服务端拒绝暂存附件".to_string());
        return Err(format!("HTTP {} · {code_prefix}{err}", status.as_u16()));
    }

    if let Some(parsed) = parsed_opt {
        let code_prefix = parsed
            .code
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();
        let detail = parsed
            .error
            .filter(|s| !s.trim().is_empty())
            .or_else(|| parsed.why.filter(|s| !s.trim().is_empty()));
        if let Some(err) = detail {
            return Err(format!("HTTP {} · {code_prefix}{err}", status.as_u16()));
        }
        if !code_prefix.is_empty() {
            return Err(format!(
                "HTTP {} · {code_prefix}{}",
                status.as_u16(),
                default_attachment_stage_error(status)
            ));
        }
    }

    let extracted = extract_error_text(status, resp_body);
    if extracted == format!("HTTP {}", status.as_u16()) {
        Err(format!(
            "HTTP {} · {}",
            status.as_u16(),
            default_attachment_stage_error(status)
        ))
    } else {
        Err(extracted)
    }
}

#[allow(dead_code)]
fn default_attachment_stage_error(status: StatusCode) -> &'static str {
    match status {
        StatusCode::UNAUTHORIZED => "鉴权失败：缺少或无效的 x-soul-token",
        StatusCode::FORBIDDEN => "服务端拒绝暂存附件（可能处于只读模式）",
        StatusCode::PAYLOAD_TOO_LARGE => "附件体积超出暂存上限",
        StatusCode::UNSUPPORTED_MEDIA_TYPE => "不支持的附件类型或魔数校验未通过",
        _ => "附件暂存请求失败",
    }
}

#[allow(dead_code)]
async fn stage_attachment_bytes_async(
    cfg: &ApiClientConfig,
    bytes: Vec<u8>,
    mime: String,
    filename: Option<String>,
    session_id: Option<String>,
) -> Result<AttachmentRefDto, String> {
    let mime_trimmed = mime.trim();
    let content_type = if mime_trimmed.is_empty() {
        "application/octet-stream".to_string()
    } else {
        sanitize_header_value(mime_trimmed)
    };
    let mut extra_headers: Vec<(&'static str, String)> = Vec::with_capacity(2);
    if let Some(fname) = filename.filter(|s| !s.trim().is_empty()) {
        extra_headers.push(("x-attachment-filename", encode_header_value_safe(&fname)));
    }
    if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
        extra_headers.push(("x-session-id", encode_header_value_safe(&sid)));
    }

    let (status, resp_body) = http_request_raw_binary(
        cfg,
        Method::POST,
        "/api/attachments/stage",
        bytes,
        &content_type,
        &extra_headers,
        Duration::from_secs(15),
    )
    .await?;

    parse_attachment_stage_response(status, &resp_body)
}

/// 原始二进制流 HTTP/1.1 请求执行器（用于 `/api/attachments/stage`，零 JSON 膨胀，强制 `x-soul-token`）。
#[allow(dead_code)]
async fn http_request_raw_binary(
    cfg: &ApiClientConfig,
    method: Method,
    path_and_query: &str,
    payload: Vec<u8>,
    content_type: &str,
    extra_headers: &[(&'static str, String)],
    timeout: Duration,
) -> Result<(StatusCode, Vec<u8>), String> {
    let safe_base = validate_target_url(&cfg.base_url)?;
    let parsed = Url::parse(&safe_base).map_err(|e| format!("基础地址非法: {e}"))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(7310);
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");
    let ct = content_type.to_string();
    let headers_owned: Vec<(&'static str, String)> = extra_headers.to_vec();

    let fut = async move {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| format!("连接 {connect_addr} 失败: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("HTTP 握手失败: {e}"))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header("Host", host_header)
            .header("Accept", "application/json")
            .header("Content-Type", ct)
            .header("Connection", "close");

        if let Some(tok) = cfg.token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            builder = builder.header("x-soul-token", tok);
        }
        for (k, v) in headers_owned {
            if !v.is_empty() {
                builder = builder.header(k, v);
            }
        }

        let req = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| format!("构造二进制请求失败: {e}"))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("发送二进制请求失败: {e}"))?;
        let status = resp.status();
        let collected = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取响应体失败: {e}"))?;
        Ok::<(StatusCode, Vec<u8>), String>((status, collected.to_bytes().to_vec()))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("请求超时 ({}ms): {path_and_query}", timeout.as_millis()))?
}

#[cfg(test)]
mod v160_api_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener as StdTcpListener, TcpStream as StdTcpStream};

    fn read_http_request_blocking(stream: &mut StdTcpStream) -> String {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut raw = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            match stream.read(&mut tmp) {
                Ok(0) => break raw.len(),
                Ok(n) => {
                    raw.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                }
                Err(_) => break raw.len(),
            }
        };
        let header_str = String::from_utf8_lossy(&raw[..header_end]).to_string();
        let content_len: usize = header_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        while raw.len() < header_end + content_len {
            match stream.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => raw.extend_from_slice(&tmp[..n]),
            }
        }
        String::from_utf8_lossy(&raw).to_string()
    }

    #[test]
    fn test_sse_parser_incremental_and_utf8_split_chunks() {
        let mut parser = SseStreamParser::new();

        // 构造包含中文多字节 UTF-8、\r\n\r\n、注释心跳与多事件的原始流
        let raw_stream = concat!(
            ": keep-alive\n\n",
            "data: {\"kind\":\"start\",\"sessionId\":\"s_demo\",\"maxSteps\":60,\"continueTurn\":false}\n\n",
            "data: {\"kind\":\"step\",\"step\":1,\"maxSteps\":60,\"unlimited\":false}\r\n\r\n",
            "data: {\"kind\":\"delta\",\"type\":\"reasoning\",\"delta\":\"先查极光记忆\"}\n\n",
            "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"你好，星系观测站！\"}\n\n",
            "data: {\"type\":\"echo_proactive_push\",\"sessionId\":\"s_demo\",\"topicShifted\":true,\"pushed\":{\"nodeId\":\"w:7\",\"ptr\":\"log:s_demo#seq=3\",\"snippet\":\"图脉冲命中\",\"ephemeralWeight\":0.91}}\n\n",
            "data: {\"kind\":\"huanqi-break\",\"reason\":\"repeat-tail\",\"chars\":1500}\n\n",
            "data: [DONE]\n\n",
            "data: {\"kind\":\"end\",\"sessionId\":\"s_demo\",\"steps\":1,\"maxSteps\":60,\"canContinue\":false}"
        )
        .as_bytes();

        // 刻意按 5 字节极端切分（强制劈开中文 UTF-8 3 字节序列与 \r\n\r\n 边界）
        let mut events = Vec::new();
        for piece in raw_stream.chunks(5) {
            events.extend(parser.push_bytes(piece));
        }
        events.extend(parser.finish());

        assert_eq!(events.len(), 7);
        assert_eq!(
            events[0],
            TurnStreamEvent::Start {
                session_id: "s_demo".into(),
                max_steps: Some(60),
                continue_turn: false,
            }
        );
        assert_eq!(
            events[2],
            TurnStreamEvent::Delta {
                delta_type: "reasoning".into(),
                delta: "先查极光记忆".into(),
            }
        );
        assert_eq!(
            events[3],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "你好，星系观测站！".into(),
            }
        );
        assert_eq!(
            events[4],
            TurnStreamEvent::HmmPush {
                ptr: "log:s_demo#seq=3".into(),
                snippet: "图脉冲命中".into(),
                weight: 0.91,
                node_id: Some("w:7".into()),
                topic_shifted: true,
            }
        );
        assert_eq!(
            events[5],
            TurnStreamEvent::HuanqiBreak {
                reason: "repeat-tail".into(),
                chars: Some(1500),
            }
        );
        assert!(matches!(
            events[6],
            TurnStreamEvent::End {
                steps: Some(1),
                ..
            }
        ));
    }

    #[test]
    fn test_real_loopback_sse_turn_stream_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req_str = read_http_request_blocking(&mut sock);
            assert!(
                req_str.starts_with("POST /api/turn HTTP/1.1"),
                "unexpected request line: {req_str}"
            );
            assert!(req_str
                .to_ascii_lowercase()
                .contains("x-soul-token: test-token-123"));
            assert!(req_str.contains("\"sessionId\":\"s_live\""));
            assert!(req_str.contains("\"maxSteps\":40"));

            // 使用 chunked 编码模拟真实逐帧 SSE 推送
            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n\r\n"
            );
            sock.write_all(head.as_bytes()).unwrap();
            sock.flush().unwrap();

            let frames = [
                "data: {\"kind\":\"start\",\"sessionId\":\"s_live\",\"maxSteps\":40,\"continueTurn\":false}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"reasoning\",\"delta\":\"思考中\"}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"逐字\"}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"流式到达\"}\n\n",
                "data: {\"kind\":\"tool\",\"callId\":\"c1\",\"name\":\"soul_health\",\"args\":{}}\n\n",
                "data: {\"kind\":\"tool_result\",\"callId\":\"c1\",\"name\":\"soul_health\",\"ok\":true,\"content\":\"ok\"}\n\n",
                "data: {\"kind\":\"end\",\"sessionId\":\"s_live\",\"steps\":1,\"maxSteps\":40,\"canContinue\":false}\n\n",
            ];
            for f in frames {
                let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                sock.write_all(chunk.as_bytes()).unwrap();
                sock.flush().unwrap();
                std::thread::sleep(Duration::from_millis(8));
            }
            sock.write_all(b"0\r\n\r\n").unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(Shutdown::Both);
        });

        let hub = ApiHub::new(format!("http://{addr}"), Some("test-token-123".into())).unwrap();
        hub.start_turn_stream("s_live".into(), Some("测试流式".into()), Some(40), false);

        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::TurnStream(ev)) = hub.try_recv_ext() {
                let is_end = matches!(ev, TurnStreamEvent::End { .. });
                received.push(ev);
                if is_end {
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        server_handle.join().unwrap();

        assert_eq!(received.len(), 7);
        assert!(matches!(received[0], TurnStreamEvent::Start { .. }));
        assert_eq!(
            received[2],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "逐字".into(),
            }
        );
        assert_eq!(
            received[3],
            TurnStreamEvent::Delta {
                delta_type: "text".into(),
                delta: "流式到达".into(),
            }
        );
        assert!(matches!(received[6], TurnStreamEvent::End { .. }));
    }

    #[test]
    fn test_real_loopback_turn_stream_http_409_and_aligned_routes() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            // 顺序服务 3 个请求：409 /api/turn、POST /api/answer、GET /api/chat/status
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("POST /api/turn ") {
                    (
                        "HTTP/1.1 409 Conflict",
                        r#"{"ok":false,"busy":true,"error":"该会话已有正在运行的回合"}"#,
                    )
                } else if req.starts_with("POST /api/answer ") {
                    assert!(req.contains("\"questionId\":\"q-99\""), "req={req}");
                    assert!(req.contains("\"text\":\"同意\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"questionId":"q-99","sessionId":"s1","recordedAt":"2026-12-03T00:00:00Z"}"#,
                    )
                } else if req.starts_with("GET /api/chat/status ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"enabled":true,"started":true,"auth":"pair","port":7311,"urls":["http://127.0.0.1:7311"],"devices":[]}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let hub = ApiHub::new(format!("http://{addr}"), None).unwrap();

        // 1. 409 busy 应收到 Error + 兜底 End，不会挂死
        hub.start_turn_stream("s_busy".into(), Some("hi".into()), None, false);
        let mut saw_err = false;
        let mut saw_end = false;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && !saw_end {
            if let Some(ApiExtEvent::TurnStream(ev)) = hub.try_recv_ext() {
                match ev {
                    TurnStreamEvent::Error { message } => {
                        assert!(message.contains("409"));
                        saw_err = true;
                    }
                    TurnStreamEvent::End { .. } => saw_end = true,
                    _ => {}
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(saw_err && saw_end);

        // 2. POST /api/answer 字段校验
        hub.answer_question("q-99".into(), "同意".into());
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut answered_ok = false;
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::QuestionAnswered { id, result }) = hub.try_recv_ext() {
                assert_eq!(id, "q-99");
                assert!(result.unwrap().ok);
                answered_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(answered_ok);

        // 3. GET /api/chat/status 真实配对路由校验
        hub.fetch_pairing_status();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut pairing_ok = false;
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::PairingStatus(res)) = hub.try_recv_ext() {
                let st = res.unwrap();
                assert!(st.ok && st.started && st.port == Some(7311));
                pairing_ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(pairing_ok);

        server_handle.join().unwrap();
    }

    #[test]
    fn test_v160_qq_compact_and_federation_workspace_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..6 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/aurabot/qq-probe ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"status":"ready","hint":"已就绪","nextAction":"ready"}"#,
                    )
                } else if req.starts_with("POST /api/aurabot/qq-connect ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"connected":true,"status":"ready","steps":[{"id":"probe_gateway","ok":true,"detail":"ok"}],"nextAction":"connected","hint":"已打通"}"#,
                    )
                } else if req.starts_with("POST /api/harness/compact ") {
                    assert!(req.contains("\"sessionId\":\"s_cmp\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"mode":"native","sessionId":"s_cmp","compacted":true,"compactedFrames":12,"savedTokens":4800}"#,
                    )
                } else if req.starts_with("GET /api/federation/workspaces ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"hostWorkspaces":{"dsh":{"host":"dsh","workspace":"workspace/dsh","autoHeal":true,"online":true}},"routes":[],"recentDeliveries":[]}"#,
                    )
                } else if req.starts_with("POST /api/federation/workspaces ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"host":"dsh","message":"已保存"}"#,
                    )
                } else if req.starts_with("POST /api/federation/deliver ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"delivered":true,"host":"dsh","healed":false,"resolvedSessionId":"session-1"}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let hub = ApiHub::new(format!("http://{addr}"), None).unwrap();

        hub.probe_qq_gateway();
        let mut got = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 0 {
            if let Some(ApiExtEvent::QqProbe(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().ok);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 1);

        hub.connect_qq_one_click(json!({}));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 1 {
            if let Some(ApiExtEvent::QqConnect(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().connected);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 2);

        hub.trigger_harness_compact("s_cmp".into());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 2 {
            if let Some(ApiExtEvent::HarnessCompact(res)) = hub.try_recv_ext() {
                let r = res.unwrap();
                assert!(r.ok && r.compacted && r.saved_tokens == 4800);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 3);

        hub.fetch_federation_workspaces();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 3 {
            if let Some(ApiExtEvent::FederationWorkspaces(res)) = hub.try_recv_ext() {
                let w = res.unwrap();
                assert!(w.ok && w.host_workspaces.contains_key("dsh"));
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 4);

        hub.save_federation_workspace(json!({ "host": "dsh", "workspace": "workspace/dsh" }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 4 {
            if let Some(ApiExtEvent::FederationWorkspaceSaved(res)) = hub.try_recv_ext() {
                assert!(res.unwrap().ok);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 5);

        hub.deliver_federation_session(json!({ "host": "dsh", "message": "hello" }));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && got == 5 {
            if let Some(ApiExtEvent::FederationDeliver(res)) = hub.try_recv_ext() {
                let d = res.unwrap();
                assert!(d.ok && d.delivered);
                got += 1;
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(got, 6);

        server_handle.join().unwrap();
    }

    #[test]
    fn test_v200_sse_cache_telemetry_and_turn_request_model_override_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req_str = read_http_request_blocking(&mut sock);
            assert!(
                req_str.starts_with("POST /api/turn HTTP/1.1"),
                "unexpected request: {req_str}"
            );
            assert!(req_str.contains("\"sessionId\":\"s_v20_sse\""), "req={req_str}");
            assert!(req_str.contains("\"provider\":\"anthropic\""), "req={req_str}");
            assert!(req_str.contains("\"model\":\"claude-sonnet-4-5\""), "req={req_str}");
            assert!(req_str.contains("\"reasoningEffort\":\"high\""), "req={req_str}");

            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n\r\n"
            );
            sock.write_all(head.as_bytes()).unwrap();
            sock.flush().unwrap();

            let frames = [
                "data: {\"kind\":\"start\",\"sessionId\":\"s_v20_sse\",\"maxSteps\":80,\"continueTurn\":false}\n\n",
                "data: {\"type\":\"cache_telemetry\",\"kind\":\"cache_telemetry\",\"sessionId\":\"s_v20_sse\",\"step\":2,\"prefixStable\":true,\"prefixMatchTokens\":4950,\"prefixMatchRatio\":0.99,\"currPrefixRatio\":0.98,\"breakReason\":null,\"sixSlotBreakdown\":{\"persona\":1200,\"manual\":400,\"index\":300,\"history\":2800,\"material\":150,\"input\":150},\"usage\":{\"inputTokens\":5000,\"outputTokens\":140,\"cacheReadTokens\":4850,\"cacheWriteTokens\":0,\"cacheMissTokens\":150,\"cacheHitRatio\":0.97},\"cacheReadTokens\":4850,\"cacheWriteTokens\":0,\"cacheMissTokens\":150,\"cacheHitRatio\":0.97}\n\n",
                "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"缓存命中 97%\"}\n\n",
                "data: {\"kind\":\"end\",\"sessionId\":\"s_v20_sse\",\"steps\":2,\"maxSteps\":80,\"canContinue\":false}\n\n",
            ];
            for f in frames {
                let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                sock.write_all(chunk.as_bytes()).unwrap();
                sock.flush().unwrap();
                std::thread::sleep(Duration::from_millis(6));
            }
            sock.write_all(b"0\r\n\r\n").unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(Shutdown::Both);
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-v20".into())).unwrap();
        let req = TurnRequest::new(
            "s_v20_sse".into(),
            Some("测试六槽位缓存遥测".into()),
            Some(80),
            false,
        )
        .with_model_override(
            Some("anthropic".into()),
            Some("claude-sonnet-4-5".into()),
            Some("high".into()),
        );
        client.start_turn_stream_with_request(req);

        let mut received = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::TurnStream(ev)) = client.try_recv_ext() {
                let is_end = matches!(ev, TurnStreamEvent::End { .. });
                received.push(ev);
                if is_end {
                    break;
                }
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        server_handle.join().unwrap();

        assert_eq!(received.len(), 4);
        match &received[1] {
            TurnStreamEvent::CacheTelemetry(snap) => {
                assert_eq!(snap.step, 2);
                assert!(snap.prefix_stable);
                assert_eq!(snap.prefix_match_tokens, 4950);
                assert_eq!(snap.cache_read_tokens, 4850);
                assert_eq!(snap.cache_miss_tokens, Some(150));
                assert_eq!(snap.input_tokens, Some(5000));
                assert_eq!(snap.output_tokens, Some(140));
                assert_eq!(snap.cache_hit_ratio, Some(0.97));
                assert_eq!(snap.six_slot_breakdown.as_ref().unwrap().total_tokens(), 5000);
            }
            other => panic!("expected CacheTelemetry at index 1, got {other:?}"),
        }
    }

    #[test]
    fn test_v200_all_twelve_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..12 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/models ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"active":{"provider":"deepseek-official","protocol":"openai","model":"deepseek-chat","reasoningEffort":"medium"},"reasoningLevels":["off","low","medium","high","max"],"models":[{"id":"deepseek-official/deepseek-chat","provider":"deepseek-official","providerName":"DeepSeek 官方","protocol":"openai","model":"deepseek-chat","name":"DeepSeek Chat","configured":true,"active":true,"supportsReasoning":true,"reasoningEfforts":["off","low","medium","high","max"],"supportsCache":true,"contextWindow":131072,"maxTokens":8192,"inputModalities":["text"]}]}"#,
                    )
                } else if req.starts_with("POST /api/harness/model ") {
                    assert!(req.contains("\"sessionId\":\"s_m1\""), "req={req}");
                    assert!(req.contains("\"reasoningEffort\":\"max\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"sessionId":"s_m1","modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"}}"#,
                    )
                } else if req.starts_with("GET /api/harness/engine?sessionId=s_m1 ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"sessionId":"s_m1","active":false,"modelConfig":{"provider":"anthropic","protocol":"anthropic","model":"claude-sonnet-4-5","reasoningEffort":"max"},"sixSlotBreakdown":{"persona":900,"manual":300,"index":150,"history":1800,"material":100,"input":250},"cache":{"prefixStable":true,"prefixMatchTokens":3200,"prefixMatchRatio":0.99,"currPrefixRatio":0.96,"cacheReadTokens":3100,"cacheWriteTokens":0,"cacheMissTokens":100,"cacheHitRatio":0.968,"inputTokens":3500,"outputTokens":90},"subtasks":[]}"#,
                    )
                } else if req
                    .starts_with("GET /api/echo/graph/topology?limitNodes=180&session=s_m1 ")
                {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"graphReady":true,"nodes":[{"id":"mo::mo:1","kind":"mo","source":"mo","calls":3,"damping":1.0,"weight":1.4,"label":"星图主链","ptr":"墨:1","activePulse":0.92,"isPrimaryChain":true}],"edges":[],"stats":{"totalNodes":10,"totalEdges":20,"crossPlatformEdges":6,"activePulseNodes":1,"dampedNodes":0,"edgesByKind":{"mo_anchor":{"count":6,"ratio":0.3,"crossPlatform":6}}}}"#,
                    )
                } else if req.starts_with("POST /api/echo/graph/enrich ") {
                    assert!(req.contains("\"dryRun\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"dryRun":true,"written":false,"totals":{"nodesUpserted":1,"edgesUpserted":10,"crossPlatformEdges":8}}"#,
                    )
                } else if req.starts_with("GET /api/echo/hmm/candidates ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"count":1,"totalMatched":1,"pendingCount":1,"candidates":[{"id":"cand-9","sessionId":"s_m1","type":"fact","text":"验证四域分层","ref":"session:s_m1","status":"pending","confidence":0.87}]}"#,
                    )
                } else if req.starts_with("POST /api/echo/hmm/candidates/decide ") {
                    assert!(req.contains("\"id\":\"cand-9\""), "req={req}");
                    assert!(req.contains("\"decision\":\"accept\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"decision":"accept","candidate":{"id":"cand-9","status":"accepted","ledgerRowId":12},"ledgerRow":{"rowId":12,"type":"fact","text":"验证四域分层"}}"#,
                    )
                } else if req.starts_with("GET /api/storage/health ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"readonly":true,"tierStatus":"four-domain-optimal","domains":{"hotMeta":{"bytes":10000,"totalBytes":10000},"vectors":{"exists":true,"bytes":5000,"totalBytes":5000,"isolated":true},"graph":{"exists":true,"bytes":2000,"totalBytes":2000,"externalPresent":true},"archives":{"exists":true,"shardCount":1,"totalBytes":3000,"shards":[]},"totalLibraryBytes":20000},"vectorsHealth":{"deprecatedModelsCount":0},"legacyGraphHealth":{"hasLegacyGraphTables":false},"analyzeHealth":{"analyzed":true,"hasStat1Table":true,"stat1Rows":12},"reclaimEstimate":{"estimatedNetDiskSavingsBytes":0}}"#,
                    )
                } else if req.starts_with("POST /api/storage/maintain ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"readonly":false,"skipped":false,"actions":["ANALYZE","PRAGMA optimize"],"stat1Rows":12,"dbBytes":10000}"#,
                    )
                } else if req.starts_with("POST /api/ark/export ") {
                    assert!(req.contains("\"label\":\"release-v20\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"exported":true,"arkId":"soul-ark-release-v20","arkPath":"ark/soul-ark-release-v20","manifest":{"counts":{"ledgerRows":12},"credentialScan":{"passed":true,"findings":0},"manifestSha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}}"#,
                    )
                } else if req.starts_with("GET /api/ark/verify?path=ark%2Fdemo-1 ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"valid":true,"code":"OK","arkId":"demo-1","arkPath":"ark/demo-1","credentialLeakCount":0,"filesChecked":4,"counts":{"verifiedLedgerRows":12},"errors":[]}"#,
                    )
                } else if req.starts_with("POST /api/ark/import ") {
                    assert!(req.contains("\"arkPath\":\"ark/demo-1\""), "req={req}");
                    assert!(req.contains("\"targetDir\":\"restore/demo\""), "req={req}");
                    assert!(req.contains("\"dryRun\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"imported":false,"dryRun":true,"arkId":"demo-1","arkPath":"ark/demo-1","targetDir":"restore/demo","counts":{"verifiedLedgerRows":12},"verification":{"valid":true,"credentialLeakCount":0}}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected route"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-v20".into())).unwrap();

        let wait_ext = || -> ApiExtEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv_ext() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiExtEvent");
        };

        // 1. GET /api/models
        client.fetch_models();
        match wait_ext() {
            ApiExtEvent::SelectableModels(Ok(r)) => {
                assert!(r.ok && r.models.len() == 1 && r.providers.len() == 1);
                assert_eq!(r.reasoning_levels.len(), 5);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        // 2. POST /api/harness/model
        client.set_session_model(SetSessionModelRequest {
            session_id: "s_m1".into(),
            provider: Some("anthropic".into()),
            model: Some("claude-sonnet-4-5".into()),
            reasoning_effort: Some("max".into()),
            permission_mode: None,
        });
        match wait_ext() {
            ApiExtEvent::SessionModelSet { session_id, result } => {
                assert_eq!(session_id, "s_m1");
                let r = result.unwrap();
                assert!(r.ok && r.model_config.unwrap().reasoning_effort == "max");
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        // 3. GET /api/harness/engine
        client.fetch_harness_engine("s_m1".into());
        match wait_ext() {
            ApiExtEvent::HarnessEngine { session_id, result } => {
                assert_eq!(session_id, "s_m1");
                let snap = result.unwrap();
                assert!(snap.ok);
                assert_eq!(snap.six_slot_breakdown.unwrap().total_tokens(), 3500);
                assert_eq!(snap.cache.unwrap().cache_read_tokens, 3100);
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        // 4. GET /api/echo/graph/topology
        client.fetch_graph_topology(Some("s_m1".into()), Some(180));
        match wait_ext() {
            ApiExtEvent::GraphTopology(Ok(r)) => {
                assert!(r.ok && r.graph_ready && r.nodes.len() == 1);
                assert_eq!(r.stats.edge_counts.get("mo_anchor"), Some(&6));
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        // 5. POST /api/echo/graph/enrich
        client.trigger_graph_enrich(true);
        match wait_ext() {
            ApiExtEvent::GraphEnrich(Ok(r)) => {
                assert!(r.ok && r.dry_run && r.totals.unwrap().cross_platform_edges == 8);
            }
            other => panic!("unexpected event #5: {other:?}"),
        }

        // 6. GET /api/echo/hmm/candidates
        client.fetch_hmm_candidates();
        match wait_ext() {
            ApiExtEvent::HmmCandidates(Ok(r)) => {
                assert!(r.ok && r.pending_count == 1 && r.candidates[0].id == "cand-9");
            }
            other => panic!("unexpected event #6: {other:?}"),
        }

        // 7. POST /api/echo/hmm/candidates/decide
        client.decide_hmm_candidate("cand-9".into(), "accept".into());
        match wait_ext() {
            ApiExtEvent::HmmCandidateDecided {
                candidate_id,
                action,
                result,
            } => {
                assert_eq!(candidate_id, "cand-9");
                assert_eq!(action, "accept");
                let r = result.unwrap();
                assert!(r.ok && r.ledger_row.unwrap().row_id == 12);
            }
            other => panic!("unexpected event #7: {other:?}"),
        }

        // 8. GET /api/storage/health
        client.fetch_storage_health();
        match wait_ext() {
            ApiExtEvent::StorageHealth(Ok(r)) => {
                assert!(r.ok && r.domains.unwrap().total_library_bytes == 20_000);
                assert!(r.analyze_health.unwrap().analyzed);
            }
            other => panic!("unexpected event #8: {other:?}"),
        }

        // 9. POST /api/storage/maintain
        client.run_storage_maintain();
        match wait_ext() {
            ApiExtEvent::StorageMaintain(Ok(r)) => {
                assert!(r.ok && r.stat1_rows == 12 && r.actions.len() == 2);
            }
            other => panic!("unexpected event #9: {other:?}"),
        }

        // 10. POST /api/ark/export
        client.export_soul_ark(Some("release-v20".into()));
        match wait_ext() {
            ApiExtEvent::SoulArkExport(Ok(r)) => {
                assert!(r.ok && r.exported && r.credential_leak_count == Some(0));
                assert!(r.manifest_sha256.is_some());
            }
            other => panic!("unexpected event #10: {other:?}"),
        }

        // 11. GET /api/ark/verify
        client.verify_soul_ark("ark/demo-1".into());
        match wait_ext() {
            ApiExtEvent::SoulArkVerify(Ok(r)) => {
                assert!(r.ok && r.valid == Some(true) && r.credential_leak_count == Some(0));
            }
            other => panic!("unexpected event #11: {other:?}"),
        }

        // 12. POST /api/ark/import
        client.import_soul_ark("ark/demo-1".into(), Some("restore/demo".into()), true);
        match wait_ext() {
            ApiExtEvent::SoulArkImport(Ok(r)) => {
                assert!(r.ok && r.dry_run && r.valid == Some(true));
            }
            other => panic!("unexpected event #12: {other:?}"),
        }

        server_handle.join().unwrap();
    }

    fn read_http_request_raw_blocking(stream: &mut StdTcpStream) -> (String, Vec<u8>) {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut raw = Vec::new();
        let mut tmp = [0u8; 1024];
        let header_end = loop {
            match stream.read(&mut tmp) {
                Ok(0) => break raw.len(),
                Ok(n) => {
                    raw.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                }
                Err(_) => break raw.len(),
            }
        };
        let header_str = String::from_utf8_lossy(&raw[..header_end]).to_string();
        let content_len: usize = header_str
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("content-length") {
                    v.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .unwrap_or(0);
        while raw.len() < header_end + content_len {
            match stream.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => raw.extend_from_slice(&tmp[..n]),
            }
        }
        let body = raw[header_end..raw.len().min(header_end + content_len)].to_vec();
        (header_str, body)
    }

    #[test]
    fn test_phase0_turn_request_attachments_sse_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let req_str = read_http_request_blocking(&mut sock);
            assert!(
                req_str.starts_with("POST /api/turn HTTP/1.1"),
                "unexpected request: {req_str}"
            );
            assert!(req_str.contains("\"sessionId\":\"s_att_sse\""), "req={req_str}");
            assert!(req_str.contains("\"attachments\":["), "req={req_str}");
            assert!(req_str.contains("\"id\":\"att_99\""), "req={req_str}");
            assert!(req_str.contains("\"mime\":\"image/png\""), "req={req_str}");
            assert!(req_str.contains("\"filename\":\"shot.png\""), "req={req_str}");
            assert!(!req_str.contains("stagedPath"), "req must not contain stagedPath: {req_str}");

            let head = concat!(
                "HTTP/1.1 200 OK\r\n",
                "Content-Type: text/event-stream; charset=utf-8\r\n",
                "Cache-Control: no-cache\r\n",
                "Transfer-Encoding: chunked\r\n",
                "Connection: close\r\n\r\n"
            );
            sock.write_all(head.as_bytes()).unwrap();
            let f = "data: {\"kind\":\"end\",\"sessionId\":\"s_att_sse\",\"steps\":1,\"maxSteps\":40,\"canContinue\":false}\n\n";
            let chunk = format!("{:x}\r\n{}\r\n0\r\n\r\n", f.len(), f);
            sock.write_all(chunk.as_bytes()).unwrap();
            sock.flush().unwrap();
            let _ = sock.shutdown(Shutdown::Both);
        });

        let client = ApiHub::new(format!("http://{addr}"), Some("tok-att".into())).unwrap();
        let req = TurnRequest::new(
            "s_att_sse".into(),
            Some("请分析附件".into()),
            Some(40),
            false,
        )
        .with_attachments(vec![AttachmentRefDto {
            id: "att_99".into(),
            sha256: "a".repeat(64),
            mime: "image/png".into(),
            bytes: 1024,
            kind: "image".into(),
            filename: Some("shot.png".into()),
        }]);
        client.start_turn_stream_with_request(req);

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut saw_end = false;
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::TurnStream(TurnStreamEvent::End { .. })) =
                client.try_recv_ext()
            {
                saw_end = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        server_handle.join().unwrap();
        assert!(saw_end);
    }

    #[test]
    fn test_phase0_stage_attachment_bytes_200_413_415_401() {
        let png_sample: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF, 0x7F];
        let expected_png = png_sample.clone();

        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for case_idx in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                let (headers, body) = read_http_request_raw_blocking(&mut sock);
                let headers_lower = headers.to_ascii_lowercase();
                assert!(
                    headers.starts_with("POST /api/attachments/stage HTTP/1.1"),
                    "case={case_idx} headers={headers}"
                );
                let (status_line, resp_body) = match case_idx {
                    0 => {
                        assert!(
                            headers_lower.contains("x-soul-token: secret-stage-tok"),
                            "missing x-soul-token: {headers}"
                        );
                        assert!(
                            headers_lower.contains("content-type: image/png"),
                            "missing content-type: {headers}"
                        );
                        assert!(
                            headers_lower.contains("x-attachment-filename: clip.png"),
                            "missing filename header: {headers}"
                        );
                        assert!(
                            headers_lower.contains("x-session-id: sess-42"),
                            "missing session header: {headers}"
                        );
                        assert_eq!(body, expected_png, "raw binary payload must match byte-for-byte");
                        (
                            "HTTP/1.1 200 OK",
                            r#"{"ok":true,"attachment":{"id":"att_stage_1","sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","mime":"image/png","bytes":11,"kind":"image","filename":"clip.png"}}"#,
                        )
                    }
                    1 => (
                        "HTTP/1.1 413 Payload Too Large",
                        r#"{"ok":false,"code":"PAYLOAD_TOO_LARGE","error":"超过 8MB 上限"}"#,
                    ),
                    2 => (
                        "HTTP/1.1 415 Unsupported Media Type",
                        r#"{"ok":false,"code":"UNSUPPORTED_MEDIA_TYPE","error":"魔数校验失败"}"#,
                    ),
                    _ => (
                        "HTTP/1.1 401 Unauthorized",
                        r#"{"ok":false,"code":"UNAUTHORIZED","error":"缺少有效 x-soul-token"}"#,
                    ),
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let authed =
            ApiHub::new(format!("http://{addr}"), Some("secret-stage-tok".into())).unwrap();

        // 1. 200 OK raw binary
        let att = authed
            .stage_attachment_bytes(png_sample, "image/png", Some("clip.png"), Some("sess-42"))
            .expect("200 OK should parse AttachmentRefDto");
        assert_eq!(att.id, "att_stage_1");
        assert_eq!(att.mime, "image/png");
        assert_eq!(att.bytes, 11);
        assert_eq!(att.kind, "image");
        assert_eq!(att.filename.as_deref(), Some("clip.png"));

        // 2. 413 Payload Too Large
        let err_413 = authed
            .stage_attachment_bytes(vec![0u8; 16], "image/png", None, None)
            .unwrap_err();
        assert!(err_413.contains("413") && err_413.contains("PAYLOAD_TOO_LARGE"), "err={err_413}");

        // 3. 415 Unsupported Media Type
        let err_415 = authed
            .stage_attachment_bytes(b"not-a-png".to_vec(), "image/png", None, None)
            .unwrap_err();
        assert!(
            err_415.contains("415") && err_415.contains("UNSUPPORTED_MEDIA_TYPE"),
            "err={err_415}"
        );

        // 4. 401 Unauthorized
        let unauthed = ApiHub::new(format!("http://{addr}"), None).unwrap();
        let err_401 = unauthed
            .stage_attachment_bytes(vec![1, 2, 3], "image/png", None, None)
            .unwrap_err();
        assert!(err_401.contains("401") && err_401.contains("UNAUTHORIZED"), "err={err_401}");

        server_handle.join().unwrap();
    }

    #[test]
    fn test_phase0_low3_readonly_why_and_percent_filename_header_encoding() {
        // 1. 403 SOUL_READONLY 仅带 `why`（无 `error`）时，错误信息应完整保留 code 与 why
        let ro_body = r#"{"ok":false,"code":"SOUL_READONLY","why":"AGENT_SOUL_READONLY=1 禁止写入暂存区"}"#.as_bytes();
        let err_403 = parse_attachment_stage_response(StatusCode::FORBIDDEN, ro_body).unwrap_err();
        assert!(
            err_403.contains("403")
                && err_403.contains("SOUL_READONLY")
                && err_403.contains("禁止写入暂存区"),
            "err_403={err_403}"
        );

        // 2. 含字面 `%` 的 ASCII 文件名必须百分号编码，保证服务端 decodeURIComponent 无损往返
        let encoded = encode_header_value_safe("100%real_shot.png");
        assert_eq!(encoded, "100%25real_shot.png");
        assert_eq!(encode_header_value_safe("plain_shot.png"), "plain_shot.png");
    }

    #[test]
    fn test_phase1_delegation_five_http_routes_and_sse_delegated_task_opened_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            // 5 个 REST 控制端点 + 1 个 /api/turn SSE 流（携带 delegated_task_opened）
            for _ in 0..6 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let lower = req.to_ascii_lowercase();
                assert!(
                    lower.contains("x-soul-token: phase1-secret-tok"),
                    "all Phase 1 routes must carry x-soul-token: {req}"
                );

                if req.starts_with("POST /api/turn HTTP/1.1") {
                    assert!(req.contains("\"toolPolicy\":\"delegate-only\""), "req={req}");
                    let head = concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Content-Type: text/event-stream; charset=utf-8\r\n",
                        "Cache-Control: no-cache\r\n",
                        "Transfer-Encoding: chunked\r\n",
                        "Connection: close\r\n\r\n"
                    );
                    sock.write_all(head.as_bytes()).unwrap();
                    let frames = [
                        "data: {\"kind\":\"start\",\"sessionId\":\"fg_sse_1\",\"maxSteps\":8,\"continueTurn\":false}\n\n",
                        "data: {\"kind\":\"delegated_task_opened\",\"sessionId\":\"fg_sse_1\",\"taskId\":\"t_open_1\",\"workerSid\":\"wk_1\",\"emotion\":\"curious\",\"replyToUser\":\"收到，后台先跑着~\",\"queueStatus\":\"running\"}\n\n",
                        "data: {\"kind\":\"end\",\"sessionId\":\"fg_sse_1\",\"steps\":1,\"maxSteps\":8,\"canContinue\":false}\n\n",
                    ];
                    for f in frames {
                        let chunk = format!("{:x}\r\n{}\r\n", f.len(), f);
                        sock.write_all(chunk.as_bytes()).unwrap();
                    }
                    sock.write_all(b"0\r\n\r\n").unwrap();
                    sock.flush().unwrap();
                    let _ = sock.shutdown(Shutdown::Both);
                    continue;
                }

                let (status_line, body) = if req.starts_with("GET /api/companion/delegation/status ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"brainMode":"route_a","workerSid":"wk_1","modalExpanded":false,"runningTask":{"id":"t_1","foregroundSid":"fg_1","workerSid":"wk_1","status":"running","emotion":"think","preview":"检查单测"},"queuedTask":null,"recentTasks":[],"closedTasksSinceCompact":1,"queueLimit":1}"#,
                    )
                } else if req.starts_with("POST /api/companion/brain-mode ") {
                    assert!(req.contains("\"brainMode\":\"route_b\""), "req={req}");
                    assert!(req.contains("\"boundSessionId\":\"main_s_9\""), "req={req}");
                    assert!(req.contains("\"modalExpanded\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"brainMode":"route_b","boundSessionId":"main_s_9","modalExpanded":true}"#,
                    )
                } else if req.starts_with("POST /api/companion/delegation/abort ") {
                    assert!(req.contains("\"taskId\":\"t_1\""), "req={req}");
                    assert!(req.contains("\"runQueuedNext\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"aborted":true,"taskId":"t_1"}"#,
                    )
                } else if req.starts_with("POST /api/companion/delegation/replace ") {
                    assert!(req.contains("\"foregroundSid\":\"fg_1\""), "req={req}");
                    assert!(req.contains("\"rawUserInput\":\"改成跑全量测试\""), "req={req}");
                    assert!(req.contains("\"emotion\":\"happy\""), "req={req}");
                    assert!(req.contains("\"replyToUser\":\"好的，换掉排队里的旧任务\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"replaced":true,"taskId":"t_2","workerSid":"wk_1","queueStatus":"queued"}"#,
                    )
                } else if req.starts_with("POST /api/companion/delegation/close-modal ") {
                    assert!(req.contains("\"taskId\":\"t_1\""), "req={req}");
                    assert!(req.contains("\"foregroundSid\":\"fg_1\""), "req={req}");
                    assert!(req.contains("\"summaryNote\":\"已核对结论\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"closed":true,"taskId":"t_1","foregroundSid":"fg_1","workerSid":"wk_1","injectedSummary":"后台任务已归档","compactSuggested":false,"closedTasksSinceCompact":2}"#,
                    )
                } else {
                    (
                        "HTTP/1.1 404 Not Found",
                        r#"{"ok":false,"error":"unexpected route"}"#,
                    )
                };
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client =
            ApiHub::new(format!("http://{addr}"), Some("phase1-secret-tok".into())).unwrap();

        let wait_ext = || -> ApiExtEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv_ext() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiExtEvent");
        };

        // 1. GET /api/companion/delegation/status
        client.fetch_delegation_status();
        match wait_ext() {
            ApiExtEvent::CompanionDelegationStatus(Ok(st)) => {
                assert!(st.ok);
                assert_eq!(st.running_task.as_ref().unwrap().id, "t_1");
                assert_eq!(st.queue_limit, 1);
            }
            other => panic!("unexpected #1: {other:?}"),
        }

        // 2. POST /api/companion/brain-mode
        client.set_companion_brain_mode(
            "route_b".into(),
            Some("main_s_9".into()),
            Some(true),
        );
        match wait_ext() {
            ApiExtEvent::CompanionBrainModeSet(Ok(r)) => {
                assert!(r.ok);
                assert_eq!(r.brain_mode.as_deref(), Some("route_b"));
                assert_eq!(r.bound_session_id.as_deref(), Some("main_s_9"));
                assert_eq!(r.modal_expanded, Some(true));
            }
            other => panic!("unexpected #2: {other:?}"),
        }

        // 3. POST /api/companion/delegation/abort
        client.abort_delegated_task(Some("t_1".into()), true);
        match wait_ext() {
            ApiExtEvent::CompanionDelegationAborted(Ok(r)) => {
                assert!(r.ok && r.aborted == Some(true));
            }
            other => panic!("unexpected #3: {other:?}"),
        }

        // 4. POST /api/companion/delegation/replace
        client.replace_queued_delegated_task(
            "fg_1".into(),
            "改成跑全量测试".into(),
            Some("happy".into()),
            Some("好的，换掉排队里的旧任务".into()),
        );
        match wait_ext() {
            ApiExtEvent::CompanionDelegationReplaced(Ok(r)) => {
                assert!(r.ok && r.replaced == Some(true));
                assert_eq!(r.task_id.as_deref(), Some("t_2"));
            }
            other => panic!("unexpected #4: {other:?}"),
        }

        // 5. POST /api/companion/delegation/close-modal
        client.close_delegation_modal(
            "t_1".into(),
            "fg_1".into(),
            Some("已核对结论".into()),
        );
        match wait_ext() {
            ApiExtEvent::CompanionDelegationModalClosed(Ok(r)) => {
                assert!(r.ok && r.closed);
                assert_eq!(r.closed_tasks_since_compact, 2);
            }
            other => panic!("unexpected #5: {other:?}"),
        }

        // 6. SSE /api/turn delegated_task_opened
        let req = TurnRequest::new("fg_sse_1".into(), Some("查一下构建".into()), None, false)
            .with_companion(
                Some("delegate-only".into()),
                crate::models::CompanionTurnOptions::default(),
            );
        client.start_turn_stream_with_request(req);
        let mut saw_delegated = false;
        let mut saw_end = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !saw_end {
            if let Some(ApiExtEvent::TurnStream(ev)) = client.try_recv_ext() {
                match ev {
                    TurnStreamEvent::DelegatedTaskOpened {
                        session_id,
                        task_id,
                        worker_sid,
                        emotion,
                        reply_to_user,
                        queue_status,
                    } => {
                        assert_eq!(session_id, "fg_sse_1");
                        assert_eq!(task_id, "t_open_1");
                        assert_eq!(worker_sid, "wk_1");
                        assert_eq!(emotion, "curious");
                        assert_eq!(reply_to_user, "收到，后台先跑着~");
                        assert_eq!(queue_status, "running");
                        saw_delegated = true;
                    }
                    TurnStreamEvent::End { .. } => saw_end = true,
                    _ => {}
                }
            } else {
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        server_handle.join().unwrap();
        assert!(saw_delegated && saw_end);
    }

    #[test]
    fn test_phase2_stage_attachment_async_grant_read_paths_and_turn_grants_e2e() {
        let png_sample: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        let expected_png = png_sample.clone();

        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for idx in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                if idx == 0 {
                    let (headers, body) = read_http_request_raw_blocking(&mut sock);
                    let hl = headers.to_ascii_lowercase();
                    assert!(headers.starts_with("POST /api/attachments/stage HTTP/1.1"));
                    assert!(hl.contains("x-soul-token: phase2-tok"));
                    assert!(hl.contains("x-attachment-filename: %e6%88%aa%e5%9b%be.png"));
                    assert_eq!(body, expected_png);
                    let resp_body = r#"{"ok":true,"attachment":{"id":"att_p2_async","sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","mime":"image/png","bytes":12,"kind":"image","filename":"截图.png"}}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                    sock.flush().unwrap();
                    let _ = sock.shutdown(Shutdown::Both);
                    continue;
                }

                let req = read_http_request_blocking(&mut sock);
                let rl = req.to_ascii_lowercase();
                assert!(rl.contains("x-soul-token: phase2-tok"), "idx={idx} req={req}");

                if idx == 1 {
                    assert!(req.starts_with("POST /api/companion/grant-read-paths HTTP/1.1"));
                    assert!(req.contains("\"sessionId\":\"s_p2_live\""));
                    assert!(req.contains("app.log"));
                    let resp_body = r#"{"ok":true,"sessionId":"s_p2_live","granted":[{"path":"D:\\Logs\\app.log","kind":"file","displayName":"app.log"}],"rejected":[]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                } else if idx == 2 {
                    assert!(req.starts_with("POST /api/companion/grant-read-paths HTTP/1.1"));
                    let resp_body = r#"{"ok":false,"code":"SOUL_READONLY","why":"只读模式禁止授权"}"#;
                    let resp = format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                } else {
                    assert!(req.starts_with("POST /api/turn HTTP/1.1"));
                    assert!(req.contains("\"grantedReadPaths\":["), "req={req}");
                    assert!(req.contains("app.log"), "req={req}");
                    let head = concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Content-Type: text/event-stream; charset=utf-8\r\n",
                        "Cache-Control: no-cache\r\n",
                        "Transfer-Encoding: chunked\r\n",
                        "Connection: close\r\n\r\n"
                    );
                    sock.write_all(head.as_bytes()).unwrap();
                    let f = "data: {\"kind\":\"end\",\"sessionId\":\"s_p2_live\",\"steps\":1,\"maxSteps\":8,\"canContinue\":false}\n\n";
                    let chunk = format!("{:x}\r\n{}\r\n0\r\n\r\n", f.len(), f);
                    sock.write_all(chunk.as_bytes()).unwrap();
                }
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let client = ApiHub::new(format!("http://{addr}"), Some("phase2-tok".into())).unwrap();
        let wait_ext = || -> ApiExtEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv_ext() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for Phase 2 ApiExtEvent");
        };

        // 1. stage_attachment_async（中文文件名走百分号编码头）
        client.stage_attachment_async(
            "stg_1".into(),
            "截图.png".into(),
            "image/png".into(),
            png_sample,
        );
        match wait_ext() {
            ApiExtEvent::AttachmentStaged { client_id, result } => {
                assert_eq!(client_id, "stg_1");
                let att = result.expect("async stage should succeed");
                assert_eq!(att.id, "att_p2_async");
                assert_eq!(att.mime, "image/png");
            }
            other => panic!("unexpected #1: {other:?}"),
        }

        // 2. grant_read_paths 200 OK
        client.grant_read_paths("s_p2_live".into(), vec![r"D:\Logs\app.log".into()]);
        match wait_ext() {
            ApiExtEvent::ReadPathsGranted { result } => {
                let r = result.expect("grant should parse");
                assert!(r.ok && r.granted.len() == 1 && r.granted[0].display_name == "app.log");
            }
            other => panic!("unexpected #2: {other:?}"),
        }

        // 3. grant_read_paths 403 SOUL_READONLY
        client.grant_read_paths("s_p2_live".into(), vec![r"D:\Logs\app.log".into()]);
        match wait_ext() {
            ApiExtEvent::ReadPathsGranted { result } => {
                let r = result.expect("readonly 403 should parse structurally");
                assert!(!r.ok && r.code.as_deref() == Some("SOUL_READONLY"));
            }
            other => panic!("unexpected #3: {other:?}"),
        }

        // 4. POST /api/turn 实线透传 grantedReadPaths
        let req = TurnRequest::new("s_p2_live".into(), Some("看看日志".into()), None, false)
            .with_attachments_and_grants(Vec::new(), vec![r"D:\Logs\app.log".into()]);
        client.start_turn_stream_with_request(req);
        let mut saw_end = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(ApiExtEvent::TurnStream(TurnStreamEvent::End { .. })) =
                client.try_recv_ext()
            {
                saw_end = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        server_handle.join().unwrap();
        assert!(saw_end);
    }
}
