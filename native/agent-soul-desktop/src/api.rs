use crate::config::validate_target_url;
use crate::models::{
    AnswerQuestionResponse, ArtifactDetailResponse, ArtifactListResponse, ArtifactReviewResponse,
    AurabotActionResponse, AurabotStatusResponse, AutonomyResponse, AvatarsListResponse,
    CheckpointCreateResponse, CheckpointDiff, CleanupResponse, CodingCockpitSnapshot,
    CodingHookTestResponse, CodingHooksResponse, CodingReviewRunsResponse,
    CodingReviewTriggerResponse, CodingRunActionResponse, CodingRunsResponse,
    CodingWorktreesResponse, CodexActionResponse, CodexDeckOverviewResponse, CodexDiffResponse,
    CodexReportResponse, CodexSessionsResponse, CognitiveFeedbackResponse,
    CognitiveOverviewResponse,
    CognitiveQueryResponse, CognitiveTimelineResponse, CommitteeGraphResponse,
    CommitteeOverviewResponse, ComposerEnhanceResponse, ComposerPredictResponse,
    ConfigSaveResponse, ConfigViewResponse, ContextHuanqiResponse,
    ContextVitalsResponse, CoreRestartResponse, DejaVuActionResponse, DejaVuCardsResponse,
    DejaVuContinuityPreviewResponse, DejaVuContinuityStatusResponse, DejaVuEventsResponse,
    DejaVuRecallResponse, DejaVuSeedsResponse, DejaVuStatusResponse, DiagnoseResponse,
    DiaryDocResponse, DiaryListResponse, DshTurboStatusResponse, DualBatchSpawnResponse,
    DualCoreStatusResponse,
    EchoAuthorityViewResponse, EchoDoctorResponse, EchoEmbedderActionResponse,
    EchoEmbedderStatusResponse, EchoGraphResponse, EchoIsotropyStatusResponse, EchoLiveResponse,
    EchoOpenResponse, EchoSearchResponse, EchoSentinelResponse, EchoV31HygienePurifyResponse,
    EchoV31HygieneRestoreResponse, EchoV31HygieneScanResponse, EchoV31OverviewResponse,
    EchoV31ResolveBlindspotResponse, EchoV31SetConditionResponse, EchoV4GovernanceBundle,
    EchoVaultHistoryResponse, EchoVaultRollbackResponse, EchoVaultStatusResponse, EventsResponse,
    FederationDeliverResponse, FederationMessagesResponse, FederationPeersResponse,
    FederationSendRequest, FederationWorkspacesResponse, GenericActionResponse,
    GraphEnrichResponse, GraphTopologyResponse, HarnessAbortResponse, HarnessCompactResponse,
    HarnessPresetsResponse, HarnessStatusResponse, HarnessSteerResponse, HarnessesResponse,
    HealthResponse, HmmActionResponse, HmmCandidateDecideResponse, HmmCandidatesResponse,
    HmmObserveResponse, HmmStateResponse, HuanqiAutoResponse, HuanqiInterveneResponse,
    HuanqiPanelResponse, IndexSyncStatusResponse, IndexSyncTriggerResponse, LedgerAppendRequest,
    LedgerAppendResponse, LedgerListResponse, LedgerStatsResponse, LedgerTraceResponse,
    Live2dPetConfigResponse, LlmModelsResponse, LlmProvidersResponse, McpHubActionResponse,
    McpHubStatusResponse, MicroRigValidateResponse, OrgansResponse, OutboxResponse,
    PairingCodeResponse, PairingRevokeResponse, PairingStatusResponse, PluginSnapshotsResponse,
    PluginsViewResponse, PrefsEnvelope, PresenceStatusResponse, PromptPreviewResponse,
    QqConnectResponse,
    QqProbeResponse, QuestionsResponse, RewindResult, SearchResponse, SelectableModelsResponse,
    SessionCheckpoints, SessionCreateResponse, SessionEngineSnapshot, SessionFramesResponse,
    SessionPresetResponse, SessionsListResponse, SetSessionModelRequest, SetSessionModelResponse,
    SetupCompleteResponse, SetupSaveResponse, SetupStatusResponse, SoulArkResponse,
    SoulTeamSpawnResponse, StatusResponse,
    StorageMaintainResponse, SwarmBoardPostResponse, SwarmBoardResponse,
    SwarmChannelsResponse, SwarmCreateFromTemplateResponse,
    SwarmKnockResponse, SwarmMemberModelSwitchResponse, SwarmMemberSeatResponse,
    SwarmOverviewResponse, SwarmPlanResponse, SwarmStallCheckResponse, SwarmTemplatesResponse,
    TeamActionResponse, TeamInstanceDetailResponse, TeamInstancesResponse, TeamOverviewResponse,
    ThemeActiveSyncRequest, ThemeActiveSyncResponse, ThemeDeleteResponse, ThemeImportResponse,
    ThemeOverridesRemoteDto, ThemePackageResponse, ThemePreparePrResponse, ThemesCatalogResponse,
    TieredStorageHealthResponse, ToolOutputResponse, TurnRequest, TurnStreamEvent,
    UpdateApplyResponse, UpdateCheckResponse, UpdateDownloadStatus, VitalsResponse,
    WakerDecideRequest, WakerDecideResponse, WakerResponse,
};
#[allow(unused_imports)]
pub use crate::models::{
    RerankerActionResponse, RerankerDownloadProgress, RerankerHardwareProfile,
    RerankerRecommendation, RerankerStatusResponse, RerankerTierInfo,
};
use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use url::Url;

/// Wave 8 P1-13：灵犀 `/api/presence/status` 强类型错误分类，
/// 仅 HTTP 404 允许降级为「旧版兼容视图」，401/403/500/超时/解码失败必须诚实报错。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenceFetchError {
    NotFound,
    Unauthorized(u16, String),
    HttpError(u16, String),
    TransportOrTimeout(String),
    DecodeError(String),
}

impl PresenceFetchError {
    pub fn display_zh(&self) -> String {
        match self {
            Self::NotFound => "HTTP 404 · 当前 Core 未启用 /api/presence/status".to_string(),
            Self::Unauthorized(code, msg) => format!("HTTP {code} 鉴权拒绝: {msg}"),
            Self::HttpError(code, msg) => format!("HTTP {code} 服务端异常: {msg}"),
            Self::TransportOrTimeout(msg) => format!("连接/超时异常: {msg}"),
            Self::DecodeError(msg) => format!("Presence 响应反序列化失败: {msg}"),
        }
    }
}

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

fn echo_open_path(ptr:&str,source_id:Option<&str>)->String {
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    params.append_pair("ptr",ptr).append_pair("context","3");
    if let Some(sid)=source_id.filter(|v|!v.is_empty()){
        params.append_pair("echoSourceId",sid);
    }
    format!("/api/echo/open?{}",params.finish())
}

fn echo_search_path(surface:EchoSurface)->&'static str {
    match surface {
        EchoSurface::Both => "/api/echo/hybrid-search",
        EchoSurface::Words | EchoSurface::Summaries => "/api/echo/search",
    }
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
        source_id: Option<String>,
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
    RerankerStatus {
        force_refresh: bool,
        result: Result<RerankerStatusResponse, String>,
    },
    RerankerInstall {
        tier: String,
        use_mirror: bool,
        result: Result<RerankerActionResponse, String>,
    },
    RerankerCancel(Result<RerankerActionResponse, String>),
    RerankerUninstall {
        tier: String,
        result: Result<RerankerActionResponse, String>,
    },
    EchoV3ObservatorySnapshot(Result<serde_json::Value, String>),
    EchoV3Recall(Result<serde_json::Value, String>),
    PulseReview(Result<serde_json::Value, String>),
    EchoV3Action(Result<serde_json::Value, String>),
    EchoV31Overview(Result<EchoV31OverviewResponse, String>),
    EchoV31HygieneScan(Result<EchoV31HygieneScanResponse, String>),
    EchoV31HygienePurify(Result<EchoV31HygienePurifyResponse, String>),
    EchoV31HygieneRestore(Result<EchoV31HygieneRestoreResponse, String>),
    EchoV31SetCondition(Result<EchoV31SetConditionResponse, String>),
    EchoV31ResolveBlindspot {
        topic: String,
        result: Result<EchoV31ResolveBlindspotResponse, String>,
    },
    EchoEmbedderStatus(Result<EchoEmbedderStatusResponse, String>),
    EchoEmbedderInstall {
        tier: String,
        use_mirror: bool,
        result: Result<EchoEmbedderActionResponse, String>,
    },
    EchoEmbedderActivate {
        tier: String,
        result: Result<EchoEmbedderActionResponse, String>,
    },
    EchoEmbedderBuildWindows {
        tier: String,
        result: Result<EchoEmbedderActionResponse, String>,
    },
    EchoV4Governance(Result<EchoV4GovernanceBundle, String>),
    EchoVaultRollback {
        version_id: String,
        result: Result<EchoVaultRollbackResponse, String>,
    },
    // ── Codex 专家台 v3.0 (/api/team/codex/*) ──
    CodexOverview(Result<CodexDeckOverviewResponse, String>),
    CodexAction {
        op: String,
        result: Result<CodexActionResponse, String>,
    },
    CodexDiff {
        agent_id: String,
        file: Option<String>,
        result: Result<CodexDiffResponse, String>,
    },
    CodexSessions(Result<CodexSessionsResponse, String>),
    CodexReport(Result<CodexReportResponse, String>),
    SoulTeamSpawned(Result<SoulTeamSpawnResponse, String>),
    DualBatchSpawned(Result<DualBatchSpawnResponse, String>),
}

/// v1.6.0 全量主程序对齐扩展事件通道（含真 SSE 流式 `/api/turn`）。
///
/// 通过 `ApiHub::try_recv_ext()` 独立消费，与既有 `ApiEvent` 100% 零冲突并存；
/// 绑定 `ApiHub::attach_egui_ctx(ctx)` 后，每条 SSE 帧与扩展响应都会即时触发 `ctx.request_repaint()`。
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum ApiExtEvent {
    DevEcosystem {
        key: String,
        result: Result<Value, String>,
    },
    // ── 1. 真 SSE 流式对话 / 会话 / Harness Steer & Abort / Prompt ──
    TurnStream(TurnStreamEvent),
    TurnStreamSession {
        session_id: String,
        event: TurnStreamEvent,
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
    SessionUpdated {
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
    SessionCheckpoints {
        session_id: String,
        result: Result<SessionCheckpoints, String>,
    },
    CheckpointDiff {
        session_id: String,
        result: Result<CheckpointDiff, String>,
    },
    CheckpointCreated {
        session_id: String,
        result: Result<CheckpointCreateResponse, String>,
    },
    SessionRewound {
        session_id: String,
        result: Result<RewindResult, String>,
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
    AurabotAction {
        action: String,
        result: Result<AurabotActionResponse, String>,
    },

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
    RemoteAcpToggled(Result<PairingStatusResponse, String>),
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

    // ── 9. v2.2 ToolOutput 完整展开 / Artifact 审批 / Swarm 指挥台 / Core 一键重启 ──
    ToolOutput {
        output_ref: String,
        result: Result<ToolOutputResponse, String>,
    },
    ArtifactsList(Result<ArtifactListResponse, String>),
    ArtifactDetail {
        artifact_id: String,
        result: Result<ArtifactDetailResponse, String>,
    },
    ArtifactReviewed {
        artifact_id: String,
        result: Result<ArtifactReviewResponse, String>,
    },
    CoreRestarted(Result<CoreRestartResponse, String>),
    /// ECHO 4.5 最近真实回合三段回执（检索命中 → 进入上下文 → 回复引用 + eventDiagnostics）
    EchoLastTurnReceipt(Result<serde_json::Value, String>),
    /// ECHO 4.5 话题卡只读投影（active / proposed / withdrawn / unresolved）
    EchoTopicCard(Result<serde_json::Value, String>),

    // ── 10. v2.2 原生融合智能体团队 (/api/team/*) 与原生认知哨兵 (/api/cognitive/*) ──
    TeamOverview(Result<TeamOverviewResponse, String>),
    ChatRoomsList(Result<serde_json::Value, String>),
    ChatRoomDiscoveredAgents(Result<serde_json::Value, String>),
    ChatRoomDetail(Result<serde_json::Value, String>),
    ChatRoomAction(String, Result<serde_json::Value, String>),
    TeamInstances(Result<TeamInstancesResponse, String>),
    TeamDetail {
        kind: String,
        id: String,
        result: Result<TeamInstanceDetailResponse, String>,
    },
    TeamSteered {
        kind: String,
        id: String,
        result: Result<TeamActionResponse, String>,
    },
    TeamKilled {
        kind: String,
        id: String,
        result: Result<TeamActionResponse, String>,
    },
    CognitiveOverview(Result<CognitiveOverviewResponse, String>),
    CognitiveQuery(Result<CognitiveQueryResponse, String>),
    CognitiveTimeline(Result<CognitiveTimelineResponse, String>),
    CognitiveFeedback(Result<CognitiveFeedbackResponse, String>),

    // ── 11. v2.4 主题中心可选在线同步 (/api/themes & /api/themes/active) ──
    ThemesCatalog(Result<ThemesCatalogResponse, String>),
    ThemeSynced {
        request_id: Option<u64>,
        result: Result<ThemeActiveSyncResponse, String>,
    },
    ThemePackaged(Result<ThemePackageResponse, String>),
    ThemeImported(Result<ThemeImportResponse, String>),
    ThemePrPrepared(Result<ThemePreparePrResponse, String>),
    MicroRigValidated(Result<MicroRigValidateResponse, String>),
    ThemeDeleted {
        id: String,
        result: Result<ThemeDeleteResponse, String>,
    },

    // ── 11b. v2.5 提案 C：上下文肺活量与一键优雅换气 (/api/context/*) ──
    ContextVitals(Result<ContextVitalsResponse, String>),
    ContextHuanqi(Result<ContextHuanqiResponse, String>),

    // ── 11c. Wave 9：输入框意图预测 & 提示词增强 Beta (/api/composer/*) ──
    ComposerPredicted {
        req_id: u64,
        session_id: String,
        result: Result<ComposerPredictResponse, String>,
    },
    ComposerEnhanced {
        req_id: u64,
        result: Result<ComposerEnhanceResponse, String>,
    },

    // ── 12. v2.5 无痛检测更新 (/api/update/*) ──
    UpdateChecked {
        force: bool,
        result: Result<UpdateCheckResponse, String>,
    },
    UpdateDownloadStarted(Result<UpdateDownloadStatus, String>),
    UpdateDownloadStatus(Result<UpdateDownloadStatus, String>),
    UpdateApplied(Result<UpdateApplyResponse, String>),
    // ── 12b. v4.3.2 Wave 11 双轨更新检测与偏好 (/api/update/prefs, /api/update/check, /api/update/dismiss) ──
    DualUpdatePrefsLoaded(Result<crate::updater_ui::DualChannelUpdatePrefs, String>),
    DualUpdatePrefsSaved(Result<crate::updater_ui::DualChannelUpdatePrefs, String>),
    DualUpdateChecked {
        force: bool,
        result: Result<crate::updater_ui::DualChannelUpdateCheck, String>,
    },
    DualUpdateDismissed(Result<Option<String>, String>),

    // ── 13. v2.5 Wave 5 AuraBot Rust 原生控制面 (/api/aurabot/rust/*) ──
    AurabotRustStatus(Result<Value, String>),
    AurabotRustConfig(Result<Value, String>),
    AurabotRustConfigSaved(Result<Value, String>),
    AurabotRustPersonas(Result<Value, String>),
    AurabotRustPersonaSaved(Result<Value, String>),
    AurabotRustSimulate(Result<Value, String>),
    AurabotRustLogs(Result<Value, String>),
    AurabotRustUsage(Result<Value, String>),
    AurabotRustBackup(Result<Value, String>),
    AurabotRustStickers(Result<Value, String>),
    AurabotRustModules(Result<Value, String>),
    AurabotRustTtsTest(Result<Value, String>),

    // ── 14. v2.6.0 GitHub CLI 协作 / 在线主题商店 / Always-On Intent 情绪池 ──
    GithubStatus(Result<Value, String>),
    GithubInstallHint(Result<Value, String>),
    GithubAuthLogin(Result<Value, String>),
    GithubDiagnostics(Result<Value, String>),
    GithubIssueCreated(Result<Value, String>),
    GithubThemePrCreated(Result<Value, String>),
    ThemeStoreCatalog(Result<Value, String>),
    ThemeStoreInstalled {
        id: String,
        result: Result<Value, String>,
    },
    ThemeStoreUninstalled {
        id: String,
        result: Result<Value, String>,
    },
    ThemeStoreExternalAsset {
        theme_id: String,
        result: Result<Value, String>,
    },
    AlwaysOnStatus(Result<Value, String>),
    AlwaysOnEmotion(Result<Value, String>),
    AlwaysOnAction {
        action: String,
        result: Result<Value, String>,
    },
    /// v3.2.0 原生 Harness 运行预设列表（`GET /api/harness/presets`）
    HarnessPresets(Result<HarnessPresetsResponse, String>),
    /// v3.2.0 查询指定会话的 Preset 与按需 PTC 开关状态（`GET /api/harness/session/preset`）
    SessionPreset {
        session_id: String,
        result: Result<SessionPresetResponse, String>,
    },
    /// v3.2.0 切换指定会话的 Preset 或按需 PTC 开关回执（`POST /api/harness/session/preset`）
    SessionPresetSet {
        session_id: String,
        result: Result<SessionPresetResponse, String>,
    },
    /// v4.0.0 Wave 8-B 灵犀单通道租约与外联状态（`GET /api/presence/status`，强类型错误分类）
    PresenceStatus(Result<PresenceStatusResponse, PresenceFetchError>),
    /// v4.0.0 Wave 10 P1 #18 Live2D 与桌宠统一配置双向同步（`GET / PUT /api/live2d/config`）
    Live2dConfigLoaded(Result<Live2dPetConfigResponse, String>),
    Live2dConfigSaved(Result<Live2dPetConfigResponse, String>),
    /// v4.2.0-preview Harness v4 工程驾驶舱（SQLite WAL 持久 runs/worktrees/reviews/hooks）
    CodingCockpit(Result<CodingCockpitSnapshot, String>),
    CodingRunAction {
        run_id: String,
        action: String,
        result: Result<CodingRunActionResponse, String>,
    },
    CodingReviewTriggered(Result<CodingReviewTriggerResponse, String>),
    CodingHookTested {
        hook_id: String,
        result: Result<CodingHookTestResponse, String>,
    },
}

/// 社区反馈 / 一键 PR 拖拽附件载荷（传给 `POST /api/github/issue` 或 `POST /api/github/pr`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubFeedbackAttachmentPayload {
    pub name: String,
    pub mime: String,
    pub content_base64: String,
}

/// 社区反馈弹窗扩展字段暂存（用于在不改动旧调用方签名的前提下透传 `mode`、`attachments` 与 `prTargetPath`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GithubFeedbackRequestExtras {
    pub mode: String,
    pub attachments: Vec<GithubFeedbackAttachmentPayload>,
    pub pr_target_path: Option<String>,
    pub base_branch: Option<String>,
}

static PENDING_GITHUB_FEEDBACK_EXTRAS: OnceLock<Mutex<Option<GithubFeedbackRequestExtras>>> =
    OnceLock::new();

fn pending_feedback_extras_slot() -> &'static Mutex<Option<GithubFeedbackRequestExtras>> {
    PENDING_GITHUB_FEEDBACK_EXTRAS.get_or_init(|| Mutex::new(None))
}

/// 由反馈弹窗在触发预览/提交动作前暂存扩展参数，`ApiHub::create_github_issue` 会即时消费合并。
pub fn stage_github_feedback_request_extras(extras: GithubFeedbackRequestExtras) {
    if let Ok(mut guard) = pending_feedback_extras_slot().lock() {
        *guard = Some(extras);
    }
}

/// 消费一次已暂存的反馈扩展参数。
pub fn take_github_feedback_request_extras() -> Option<GithubFeedbackRequestExtras> {
    pending_feedback_extras_slot()
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
}

/// 将 `mode` / `attachments` / `prTargetPath` / `baseBranch` 安全并入 `/api/github/issue` 请求 JSON。
pub fn merge_github_feedback_extras(payload: &mut Value, extras: GithubFeedbackRequestExtras) {
    let Some(map) = payload.as_object_mut() else {
        return;
    };
    let mode = extras.mode.trim();
    if !mode.is_empty() && !map.contains_key("mode") {
        map.insert("mode".to_string(), Value::String(mode.to_string()));
    }
    if !extras.attachments.is_empty() && !map.contains_key("attachments") {
        let arr: Vec<Value> = extras
            .attachments
            .into_iter()
            .map(|a| {
                json!({
                    "name": a.name,
                    "mime": a.mime,
                    "contentBase64": a.content_base64,
                })
            })
            .collect();
        map.insert("attachments".to_string(), Value::Array(arr));
    }
    if let Some(target) = extras
        .pr_target_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if !map.contains_key("prTargetPath") {
            map.insert("prTargetPath".to_string(), Value::String(target));
        }
    }
    if let Some(branch) = extras
        .base_branch
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        if !map.contains_key("baseBranch") {
            map.insert("baseBranch".to_string(), Value::String(branch));
        }
    }
}

/// 向后兼容且便于调用方按 `ApiClient` 引用的统一类型别名。
#[allow(dead_code)]
pub type ApiClient = ApiHub;

#[derive(Debug)]
pub struct ApiClientConfig {
    pub base_url: String,
    pub token: RwLock<Option<String>>,
    pub app_root: Option<PathBuf>,
}

impl ApiClientConfig {
    pub fn new(base_url: String, token: Option<String>, app_root: Option<PathBuf>) -> Self {
        let cleaned = token.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        Self {
            base_url,
            token: RwLock::new(cleaned),
            app_root,
        }
    }

    pub fn current_token(&self) -> Option<String> {
        self.token
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|s| !s.is_empty())
    }

    pub fn set_token(&self, token: Option<String>) {
        let cleaned = token.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        if let Ok(mut guard) = self.token.write() {
            *guard = cleaned;
        }
    }

    /// 重新从磁盘探测 `<dataDir>/token.txt`（解决全新安装时先建 ApiHub 再拉起 Core 导致的空 token，以及 Core 重启/轮换 token 后的 401）。
    pub fn refresh_token_from_disk(&self) -> Option<String> {
        let discovered = crate::config::discover_token(self.app_root.as_deref());
        if let Some(ref tok) = discovered {
            self.set_token(Some(tok.clone()));
            return Some(tok.clone());
        }
        self.current_token()
    }

    /// 发请求前确保已持有 token：若内存尚为空（常见于首启 Core 刚落盘 `token.txt`），立即热加载一次。
    pub fn ensure_token(&self) -> Option<String> {
        if let Some(tok) = self.current_token() {
            return Some(tok);
        }
        self.refresh_token_from_disk()
    }
}

#[derive(Default)]
struct ApiRepaintSignal {
    context: Mutex<Option<egui::Context>>,
    pending: AtomicBool,
    queued_api: AtomicUsize,
    queued_ext: AtomicUsize,
    health_fingerprint: Mutex<Option<u64>>,
    themes_fingerprint: Mutex<Option<u64>>,
    sleeping: AtomicBool,
    health_online: AtomicBool,
}

#[derive(Clone)]
struct RepaintSender<T> {
    sender: Sender<T>,
    repaint: Arc<ApiRepaintSignal>,
}

impl<T> RepaintSender<T> {
    fn new(sender: Sender<T>, repaint: Arc<ApiRepaintSignal>) -> Self {
        Self { sender, repaint }
    }

    fn send(&self, event: T) -> Result<(), mpsc::SendError<T>> {
        self.send_inner(event, true)
    }

    fn send_if_changed(
        &self,
        event: T,
        fingerprint: u64,
        last_fingerprint: &Mutex<Option<u64>>,
    ) -> Result<(), mpsc::SendError<T>> {
        let changed = match last_fingerprint.lock() {
            Ok(mut previous) => {
                if *previous == Some(fingerprint) {
                    false
                } else {
                    *previous = Some(fingerprint);
                    true
                }
            }
            Err(error) => {
                eprintln!("异步状态指纹锁已损坏，按状态变化处理: {error}");
                *error.into_inner() = Some(fingerprint);
                true
            }
        };
        if changed {
            self.send_inner(event, true)
        } else {
            Ok(())
        }
    }

    fn send_inner(&self, event: T, notify: bool) -> Result<(), mpsc::SendError<T>> {
        self.repaint.queued_api.fetch_add(1, Ordering::AcqRel);
        match self.sender.send(event) {
            Ok(()) => {
                if notify {
                    notify_repaint(&self.repaint);
                }
                Ok(())
            }
            Err(error) => {
                self.repaint.queued_api.fetch_sub(1, Ordering::AcqRel);
                eprintln!("API UI 事件未能入队: receiver is closed");
                Err(error)
            }
        }
    }
}

fn stable_payload_fingerprint<T: serde::Serialize>(value: &T) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match serde_json::to_vec(value) {
        Ok(bytes) => bytes.hash(&mut hasher),
        Err(error) => {
            eprintln!("后台状态指纹序列化失败: {error}");
            error.to_string().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Swarm v2 深度融合专用非阻塞回传事件（直供 `panels/team_panel.rs` 消费，零耦合主事件分发）。
#[derive(Debug, Clone)]
pub enum SwarmV2Event {
    Templates(Result<SwarmTemplatesResponse, String>),
    Board {
        swarm_id: String,
        #[allow(dead_code)]
        channel: Option<String>,
        since: u64,
        result: Result<SwarmBoardResponse, String>,
    },
    BoardPosted {
        swarm_id: String,
        channel: String,
        result: Result<SwarmBoardPostResponse, String>,
    },
    Plan {
        swarm_id: String,
        result: Result<SwarmPlanResponse, String>,
    },
    Channels {
        swarm_id: String,
        result: Result<SwarmChannelsResponse, String>,
    },
    MemberModelSwitched {
        swarm_id: String,
        member: String,
        result: Result<SwarmMemberModelSwitchResponse, String>,
    },
    MemberSeatUpdated {
        swarm_id: String,
        member: String,
        action: String,
        result: Result<SwarmMemberSeatResponse, String>,
    },
    Knocked {
        swarm_id: String,
        result: Result<SwarmKnockResponse, String>,
    },
    StallChecked {
        swarm_id: String,
        result: Result<SwarmStallCheckResponse, String>,
    },
    CreatedFromTemplate {
        template: String,
        result: Result<SwarmCreateFromTemplateResponse, String>,
    },
}

fn send_swarm_v2(
    tx: &Sender<SwarmV2Event>,
    repaint: &Arc<ApiRepaintSignal>,
    ev: SwarmV2Event,
) {
    let _ = tx.send(ev);
    notify_repaint(repaint);
}

/// 已在后台 `spawn_blocking` 线程安全解码的 Soul VM 屏幕帧 RGBA 像素缓冲（零 UI 线程图像解码阻塞）。
#[derive(Debug, Clone)]
pub struct DecodedVmFrame {
    pub rgba: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

const MAX_VM_SCREEN_BYTES: usize = 16 * 1024 * 1024;
const MAX_VM_SCREEN_DIM: u32 = 4096;
const MAX_VM_SCREEN_PIXELS: u64 = 4096 * 2160;

/// 安全解码 VM 实时屏幕帧（带尺寸与分配上限，防压缩炸弹），供 `spawn_blocking` 调用。
pub fn decode_vm_screen_bytes_safe(bytes: &[u8]) -> Result<DecodedVmFrame, String> {
    if bytes.is_empty() || bytes.len() > MAX_VM_SCREEN_BYTES {
        return Err("屏幕帧字节数异常或超出上限".to_string());
    }
    let dim_reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("无法识别屏幕帧格式: {e}"))?;
    let (w, h) = dim_reader
        .into_dimensions()
        .map_err(|e| format!("无法解析屏幕帧尺寸: {e}"))?;
    let pixels = (w as u64).saturating_mul(h as u64);
    if w == 0
        || h == 0
        || w > MAX_VM_SCREEN_DIM
        || h > MAX_VM_SCREEN_DIM
        || pixels == 0
        || pixels > MAX_VM_SCREEN_PIXELS
    {
        return Err("屏幕帧分辨率超出安全上限".to_string());
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("无法识别屏幕帧格式: {e}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_VM_SCREEN_DIM);
    limits.max_image_height = Some(MAX_VM_SCREEN_DIM);
    limits.max_alloc = Some(MAX_VM_SCREEN_PIXELS.saturating_mul(4));
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|e| format!("屏幕帧解码失败: {e}"))?;
    let rgba_img = img.to_rgba8();
    let (rw, rh) = (rgba_img.width() as usize, rgba_img.height() as usize);
    if rw == 0 || rh == 0 {
        return Err("解码后屏幕帧为空".to_string());
    }
    Ok(DecodedVmFrame {
        rgba: rgba_img.into_raw(),
        width: rw,
        height: rh,
    })
}

/// Soul VM 原生面板专用异步回传事件（彻底替代旧裸 `TcpStream` 与 `thread::spawn`）。
#[derive(Debug, Clone)]
pub enum VmEvent {
    Refreshed {
        env: Result<Value, String>,
        list: Result<Value, String>,
    },
    Progress(Result<Value, String>),
    Action {
        label: String,
        result: Result<Value, String>,
    },
    ScreenFrame {
        vm_id: String,
        result: Result<DecodedVmFrame, String>,
    },
    InputError(String),
    PickedFile {
        kind: &'static str,
        path: String,
    },
}

/// Harness Projects 账本与 Computer Use 审批异步回传事件。
#[derive(Debug, Clone)]
pub enum HarnessProjectsEvent {
    List(Result<Value, String>),
    Detail {
        project_id: String,
        result: Result<Value, String>,
    },
    #[allow(dead_code)]
    Approvals(Result<Value, String>),
}

/// ECHO GeneVault 候选提案与本地人工签认审批回传事件。
#[derive(Debug, Clone)]
pub enum VaultProposalsEvent {
    List(Result<Value, String>),
    Approved {
        version_id: String,
        result: Result<Value, String>,
    },
}

/// Federation 收件箱签收 / 快捷回复 / 跨宿主协调作业与暂停控制回传事件。
#[derive(Debug, Clone)]
pub enum FederationExtraEvent {
    Acked {
        message_id: String,
        result: Result<Value, String>,
    },
    Replied {
        message_id: String,
        result: Result<Value, String>,
    },
    Jobs(Result<Value, String>),
    PauseToggled {
        paused: bool,
        result: Result<Value, String>,
    },
}

fn send_typed<T>(tx: &Sender<T>, repaint: &Arc<ApiRepaintSignal>, ev: T) {
    let _ = tx.send(ev);
    notify_repaint(repaint);
}

pub struct ApiHub {
    rt: Runtime,
    cfg: Arc<ApiClientConfig>,
    tx: RepaintSender<ApiEvent>,
    rx: Receiver<ApiEvent>,
    tx_ext: Sender<ApiExtEvent>,
    rx_ext: Receiver<ApiExtEvent>,
    tx_swarm_v2: Sender<SwarmV2Event>,
    rx_swarm_v2: Mutex<Receiver<SwarmV2Event>>,
    tx_vm: Sender<VmEvent>,
    rx_vm: Mutex<Receiver<VmEvent>>,
    vm_input_tx: tokio::sync::mpsc::Sender<(String, Value)>,
    vm_screen_gen: Arc<AtomicU64>,
    models_read: Arc<AtomicU64>,
    sessions_read: Arc<AtomicU64>,
    tx_harness_projects: Sender<HarnessProjectsEvent>,
    rx_harness_projects: Mutex<Receiver<HarnessProjectsEvent>>,
    tx_vault_proposals: Sender<VaultProposalsEvent>,
    rx_vault_proposals: Mutex<Receiver<VaultProposalsEvent>>,
    tx_fed_extra: Sender<FederationExtraEvent>,
    rx_fed_extra: Mutex<Receiver<FederationExtraEvent>>,
    repaint_ctx: Arc<ApiRepaintSignal>,
}

impl ApiHub {
    pub fn new(base_url: String, token: Option<String>) -> Result<Self, String> {
        Self::new_with_app_root(base_url, token, None)
    }

    pub fn new_with_app_root(
        base_url: String,
        token: Option<String>,
        app_root: Option<PathBuf>,
    ) -> Result<Self, String> {
        let safe_url = validate_target_url(&base_url)?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("as-desktop-net")
            .build()
            .map_err(|e| format!("初始化 Tokio 运行时失败: {e}"))?;
        let (tx, rx) = mpsc::channel();
        let (tx_ext, rx_ext) = mpsc::channel();
        let (tx_swarm_v2, rx_swarm_v2) = mpsc::channel();
        let (tx_vm, rx_vm) = mpsc::channel();
        let (vm_input_tx, mut vm_input_rx) = tokio::sync::mpsc::channel::<(String, Value)>(64);
        let (tx_harness_projects, rx_harness_projects) = mpsc::channel();
        let (tx_vault_proposals, rx_vault_proposals) = mpsc::channel();
        let (tx_fed_extra, rx_fed_extra) = mpsc::channel();
        let repaint_ctx = Arc::new(ApiRepaintSignal::default());
        let cfg = Arc::new(ApiClientConfig::new(safe_url, token, app_root));

        // 单队列节流派发 Soul VM 键鼠事件（零线程风暴 + 显式错误回传）
        {
            let cfg_in = Arc::clone(&cfg);
            let tx_vm_in = tx_vm.clone();
            let repaint_in = Arc::clone(&repaint_ctx);
            rt.spawn(async move {
                while let Some((path, body)) = vm_input_rx.recv().await {
                    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
                    match http_request(
                        &cfg_in,
                        Method::POST,
                        &path,
                        Some(bytes),
                        Duration::from_secs(4),
                    )
                    .await
                    {
                        Ok((status, resp_body)) if !status.is_success() => {
                            let err = extract_error_text(status, &resp_body);
                            send_typed(&tx_vm_in, &repaint_in, VmEvent::InputError(err));
                        }
                        Err(err) => {
                            send_typed(&tx_vm_in, &repaint_in, VmEvent::InputError(err));
                        }
                        Ok(_) => {}
                    }
                }
            });
        }

        let hub = Self {
            rt,
            cfg,
            tx: RepaintSender::new(tx, Arc::clone(&repaint_ctx)),
            rx,
            tx_ext,
            rx_ext,
            tx_swarm_v2,
            rx_swarm_v2: Mutex::new(rx_swarm_v2),
            tx_vm,
            rx_vm: Mutex::new(rx_vm),
            vm_input_tx,
            vm_screen_gen: Arc::new(AtomicU64::new(0)),
            models_read: Arc::new(AtomicU64::new(0)),
            sessions_read: Arc::new(AtomicU64::new(0)),
            tx_harness_projects,
            rx_harness_projects: Mutex::new(rx_harness_projects),
            tx_vault_proposals,
            rx_vault_proposals: Mutex::new(rx_vault_proposals),
            tx_fed_extra,
            rx_fed_extra: Mutex::new(rx_fed_extra),
            repaint_ctx,
        };
        hub.start_background_state_pollers();
        Ok(hub)
    }

    /// 非阻塞消费全部待处理的 Swarm v2 异步回传事件（供 `team_panel.rs` 每帧拉取）。
    pub fn drain_swarm_v2_events(&self) -> Vec<SwarmV2Event> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_swarm_v2.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// 非阻塞消费全部待处理的 Soul VM 异步回传事件（供 `vm_panel.rs` 拉取）。
    pub fn drain_vm_events(&self) -> Vec<VmEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_vm.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// 非阻塞消费全部待处理的 Harness Projects 异步回传事件（供 `right_inspector.rs` 拉取）。
    pub fn drain_harness_projects_events(&self) -> Vec<HarnessProjectsEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_harness_projects.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// 非阻塞消费全部待处理的 GeneVault 候选提案与审批回传事件（供 `echo_v3_observatory.rs` 拉取）。
    pub fn drain_vault_proposals_events(&self) -> Vec<VaultProposalsEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_vault_proposals.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// 非阻塞消费全部待处理的 Federation 签收/回复/作业控制回传事件（供 `federation_panel.rs` 拉取）。
    pub fn drain_federation_extra_events(&self) -> Vec<FederationExtraEvent> {
        let mut out = Vec::new();
        if let Ok(rx) = self.rx_fed_extra.lock() {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    /// 主动从磁盘重新探测最新 `token.txt` 并热同步到 `ApiHub`。
    pub fn refresh_token(&self) -> Option<String> {
        self.cfg.refresh_token_from_disk()
    }

    #[allow(dead_code)]
    pub fn current_token(&self) -> Option<String> {
        self.cfg.current_token()
    }

    /// 开发者生态请求统一通过 Core loopback，并由现有 HTTP 层注入 X-Soul-Token。
    pub fn dev_ecosystem_request(
        &self,
        key: String,
        method: Method,
        path: String,
        payload: Option<Value>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = payload.map(|value| serde_json::to_vec(&value).unwrap_or_default());
            let result =
                request_json_lenient::<Value>(&cfg, method, &path, body, Duration::from_secs(12))
                    .await;
            send_ext(&tx, &repaint, ApiExtEvent::DevEcosystem { key, result });
        });
    }

    pub fn fetch_dev_ecosystem(&self, key: &str, path: &str) {
        self.dev_ecosystem_request(key.to_string(), Method::GET, path.to_string(), None);
    }

    pub fn post_dev_ecosystem(&self, key: &str, path: &str, payload: Value) {
        self.dev_ecosystem_request(
            key.to_string(),
            Method::POST,
            path.to_string(),
            Some(payload),
        );
    }

    /// 绑定 egui 上下文以在每个 SSE Token 与异步响应到达时即时触发 60FPS 重绘。
    #[allow(dead_code)]
    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        match self.repaint_ctx.context.lock() {
            Ok(mut guard) => *guard = Some(ctx),
            Err(error) => eprintln!("无法绑定 API 重绘上下文: {error}"),
        }
        if self.repaint_ctx.queued_api.load(Ordering::Acquire) > 0
            || self.repaint_ctx.queued_ext.load(Ordering::Acquire) > 0
        {
            notify_repaint(&self.repaint_ctx);
        }
    }

    pub fn try_recv(&self) -> Option<ApiEvent> {
        match self.rx.try_recv() {
            Ok(event) => {
                self.repaint_ctx.queued_api.fetch_sub(1, Ordering::AcqRel);
                Some(event)
            }
            Err(_) => None,
        }
    }

    pub fn begin_repaint_batch(&self) {
        self.repaint_ctx.pending.store(false, Ordering::Release);
    }

    pub fn set_background_sleeping(&self, sleeping: bool) {
        self.repaint_ctx.sleeping.store(sleeping, Ordering::Release);
    }

    pub fn set_initial_health_online(&self, online: bool) {
        self.repaint_ctx.health_online.store(online, Ordering::Release);
    }

    #[allow(dead_code)]
    pub fn try_recv_ext(&self) -> Option<ApiExtEvent> {
        match self.rx_ext.try_recv() {
            Ok(event) => {
                self.repaint_ctx.queued_ext.fetch_sub(1, Ordering::AcqRel);
                Some(event)
            }
            Err(_) => None,
        }
    }

    pub fn drain_ext_events(&self) -> Vec<ApiExtEvent> {
        let mut events = Vec::new();
        while let Some(event) = self.try_recv_ext() {
            events.push(event);
        }
        let events = coalesce_adjacent_turn_deltas(events);
        self.repaint_ctx.pending.store(false, Ordering::Release);
        if self.repaint_ctx.queued_ext.load(Ordering::Acquire) > 0 {
            notify_repaint(&self.repaint_ctx);
        }
        events
    }

    /// 同步探活一次 `/api/health`（启动阶段决定“无感接管”还是“后台拉起 Core”）。
    pub fn probe_health_blocking(&self, timeout_ms: u64) -> Option<HealthResponse> {
        let cfg = Arc::clone(&self.cfg);
        self.rt.block_on(async move {
            let (status, body) = http_request(
                &cfg,
                Method::GET,
                "/api/health",
                None,
                Duration::from_millis(timeout_ms),
            )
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
        self.rt.block_on(async move {
            match http_request(
                &cfg,
                Method::POST,
                "/api/shutdown",
                Some(b"{}".to_vec()),
                Duration::from_millis(900),
            )
            .await
            {
                Ok((status, body)) if !status.is_success() => {
                    eprintln!(
                        "[api] graceful shutdown 返回异常状态 HTTP {}: {}",
                        status.as_u16(),
                        extract_error_text(status, &body)
                    );
                }
                Err(err) => {
                    eprintln!("[api] graceful shutdown 请求失败: {err}");
                }
                Ok(_) => {}
            }
        });
    }

    pub fn fetch_health(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let t0 = Instant::now();
            let res = get_json::<HealthResponse>(&cfg, "/api/health", Duration::from_secs(10))
                .await
                .map_err(|error| {
                    let lower = error.to_ascii_lowercase();
                    if lower.contains("timeout")
                        || lower.contains("timed out")
                        || error.contains("超时")
                    {
                        format!("health_timeout: {error}")
                    } else {
                        format!("health_disconnected: {error}")
                    }
                });
            tx.repaint.health_online.store(
                res.as_ref().is_ok_and(|health| health.ok),
                Ordering::Release,
            );
            let fingerprint = stable_payload_fingerprint(&res);
            let _ = tx.send_if_changed(
                ApiEvent::Health {
                    result: res,
                    latency_ms: t0.elapsed().as_millis() as u64,
                },
                fingerprint,
                &tx.repaint.health_fingerprint,
            );
        });
    }

    fn start_background_state_pollers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            loop {
                let delay = if tx.repaint.sleeping.load(Ordering::Acquire) {
                    if tx.repaint.health_online.load(Ordering::Acquire) { 15 } else { 1 }
                } else {
                    5
                };
                tokio::time::sleep(Duration::from_secs(delay)).await;
                let started = Instant::now();
                let result = get_json::<HealthResponse>(
                    &cfg,
                    "/api/health",
                    Duration::from_secs(10),
                )
                .await
                .map_err(|error| {
                    let lower = error.to_ascii_lowercase();
                    if lower.contains("timeout") || lower.contains("timed out") || error.contains("超时") {
                        format!("health_timeout: {error}")
                    } else {
                        format!("health_disconnected: {error}")
                    }
                });
                tx.repaint.health_online.store(
                    result.as_ref().is_ok_and(|health| health.ok),
                    Ordering::Release,
                );
                let fingerprint = stable_payload_fingerprint(&result);
                let _ = tx.send_if_changed(
                    ApiEvent::Health {
                        result,
                        latency_ms: started.elapsed().as_millis() as u64,
                    },
                    fingerprint,
                    &tx.repaint.health_fingerprint,
                );
            }
        });

        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            loop {
                let sleeping = repaint.sleeping.load(Ordering::Acquire);
                // P0-6 轮询瘦身：主题目录几乎静态，常态从 6s 降为 60s（托盘睡眠 120s），减少 90% 无效轮询
                tokio::time::sleep(Duration::from_secs(if sleeping { 120 } else { 60 })).await;
                if repaint.sleeping.load(Ordering::Acquire) {
                    continue;
                }
                let result = request_json_lenient::<ThemesCatalogResponse>(
                    &cfg,
                    Method::GET,
                    "/api/themes",
                    None,
                    Duration::from_secs(4),
                )
                .await;
                send_ext_if_changed(
                    &tx_ext,
                    &repaint,
                    ApiExtEvent::ThemesCatalog(result.clone()),
                    stable_payload_fingerprint(&result),
                    &repaint.themes_fingerprint,
                );
            }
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
    /// - `EchoFts`       -> `GET /api/echo/hybrid-search?q=...&surface=...&limit=...`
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
            // Hybrid retrieval includes the ledger. An explicit surface is
            // a strict request for words or summaries on the FTS endpoint.
            let ep = format!("{}?{encoded}",echo_search_path(surface));
            let res = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(10))
                .await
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

    pub fn open_echo_ptr(&self, ptr: String, source_id:Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let ep = echo_open_path(&ptr, source_id.as_deref());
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
            let _ = tx.send(ApiEvent::EchoOpen { ptr, source_id, result: res });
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
                SearchMode::RustKernel => vec![format!("/api/sessions/search?{encoded}")],
                _ => vec![format!("/api/search?{encoded}")],
            };

            let mut used_ep = candidates.first().cloned().unwrap_or_default();
            let mut last_err = String::from("无可用检索端点");
            let mut final_res: Option<SearchResponse> = None;

            for ep in candidates {
                used_ep = ep.clone();
                match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(9)).await {
                    Ok((status, body)) if status.is_success() => {
                        match serde_json::from_slice::<SearchResponse>(&body) {
                            Ok(mut parsed) => {
                                if parsed.engine.is_none() {
                                    parsed.engine =
                                        Some(if ep.contains("sessions") || ep.contains("kernel") {
                                            "rust-2gram".to_string()
                                        } else {
                                            "session-frames".to_string()
                                        });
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

    pub fn ack_hmm_from_user_click(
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
            body_obj.insert("verifiedHumanAction".into(), json!(true));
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
            let payload =
                serde_json::to_vec(&json!({ "sessionId": session_id })).unwrap_or_default();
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

    pub fn discover_plugins(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            match post_json_value(
                &cfg,
                "/api/plugins/discover",
                b"{}".to_vec(),
                Duration::from_secs(8),
            )
            .await
            {
                Ok(v) => {
                    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
                    let cnt = v
                        .get("discovered")
                        .and_then(|x| x.as_array().map(|a| a.len()).or_else(|| x.as_u64().map(|n| n as usize)))
                        .unwrap_or(0);
                    let added = v
                        .get("added")
                        .and_then(|x| x.as_array().map(|a| a.len()))
                        .unwrap_or(0);
                    let message = if ok {
                        if added > 0 {
                            format!("扫描完成：发现 {cnt} 个用户插件（新增 {added} 个）")
                        } else {
                            format!("扫描完成：共 {cnt} 个用户插件，列表已刷新")
                        }
                    } else {
                        v.get("error")
                            .and_then(|x| x.as_str())
                            .unwrap_or("扫描用户插件目录失败")
                            .to_string()
                    };
                    let _ = tx.send(ApiEvent::PluginAction { ok, message });
                }
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: format!("扫描用户插件目录失败: {e}"),
                    });
                }
            }
            if let Ok(g) = repaint.context.lock() {
                if let Some(c) = g.as_ref() {
                    c.request_repaint();
                }
            }
        });
    }

    pub fn create_plugin_snapshot(&self, reason: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let payload = serde_json::to_vec(&json!({ "reason": reason })).unwrap_or_default();
            match post_json_value(
                &cfg,
                "/api/plugins/snapshots",
                payload,
                Duration::from_secs(5),
            )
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

    #[cfg(target_os = "windows")]
    pub fn pick_and_import_plugin_zip(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let handle = self.rt.handle().clone();
        std::thread::spawn(move || {
            let ps = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '选择要导入的插件 ZIP 压缩包'; $d.Filter = '插件压缩包 (*.zip)|*.zip|所有文件 (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.FileName }"#;
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let chosen = match std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", ps])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            {
                Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: format!("打开文件选择框失败: {e}"),
                    });
                    if let Ok(g) = repaint.context.lock() {
                        if let Some(c) = g.as_ref() {
                            c.request_repaint();
                        }
                    }
                    return;
                }
            };
            if chosen.is_empty() {
                let _ = tx.send(ApiEvent::PluginAction {
                    ok: true,
                    message: "已取消导入插件".to_string(),
                });
                if let Ok(g) = repaint.context.lock() {
                    if let Some(c) = g.as_ref() {
                        c.request_repaint();
                    }
                }
                return;
            }
            let file_name = std::path::Path::new(&chosen)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("plugin.zip")
                .to_string();
            let bytes = match std::fs::read(&chosen) {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok: false,
                        message: format!("读取本地 ZIP 失败: {e}"),
                    });
                    if let Ok(g) = repaint.context.lock() {
                        if let Some(c) = g.as_ref() {
                            c.request_repaint();
                        }
                    }
                    return;
                }
            };
            let zip_b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
            let payload = serde_json::to_vec(&json!({
                "fileName": file_name,
                "zipBase64": zip_b64,
                "overwrite": true,
                "activate": true
            }))
            .unwrap_or_default();
            handle.spawn(async move {
                match post_json_value(
                    &cfg,
                    "/api/plugins/import-zip",
                    payload,
                    Duration::from_secs(25),
                )
                .await
                {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
                        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        let name = v.get("name").and_then(|x| x.as_str()).unwrap_or(id);
                        let activated = v.get("activated").and_then(|x| x.as_bool()).unwrap_or(false);
                        let message = if ok {
                            format!(
                                "插件导入成功：{name} ({id}){}",
                                if activated { "，已自动启用" } else { "" }
                            )
                        } else {
                            v.get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("导入插件失败")
                                .to_string()
                        };
                        let _ = tx.send(ApiEvent::PluginAction { ok, message });
                    }
                    Err(e) => {
                        let _ = tx.send(ApiEvent::PluginAction {
                            ok: false,
                            message: format!("导入插件请求失败: {e}"),
                        });
                    }
                }
                if let Ok(g) = repaint.context.lock() {
                    if let Some(c) = g.as_ref() {
                        c.request_repaint();
                    }
                }
            });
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
                    let _ = tx.send(ApiEvent::PluginAction { ok, message: msg });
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
            let body =
                serde_json::to_vec(&json!({ "snapshotId": snapshot_id })).unwrap_or_default();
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
                    let _ = tx.send(ApiEvent::PluginAction { ok, message: msg });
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
            let res = get_json::<HarnessStatusResponse>(
                &cfg,
                "/api/harness/status",
                Duration::from_secs(4),
            )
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
                            "start" => {
                                format!("Rust DSH Turbo 反代已启动 (127.0.0.1:{listen_port})")
                            }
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
                    let _ = tx.send(ApiEvent::DshTurboAction { ok, message: msg });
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
            // 优先 peer-watchdog 插件真实路由 /api/p/watchdog/status，仅 404 时兼容回退旧路径 /api/dualcore/status
            let mut last_err = String::from("双核看护接口不可用");
            let mut parsed: Option<DualCoreStatusResponse> = None;
            for path in ["/api/p/watchdog/status", "/api/dualcore/status"] {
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
            for path in ["/api/p/watchdog/probe", "/api/dualcore/probe"] {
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
                            let state = dsh
                                .get("state")
                                .and_then(|x| x.as_str())
                                .unwrap_or("unknown");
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
            let res =
                get_json::<FederationMessagesResponse>(&cfg, &path, Duration::from_secs(4)).await;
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
            match post_json_value(&cfg, "/api/federation/send", body, Duration::from_secs(5)).await
            {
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

    /// 获取会话列表（`GET /api/sessions`）。大库（3,000+ 会话）下使用有界 20s 超时，避免 6s 过早超时误报空屏。
    pub(crate) const SESSIONS_LIST_TIMEOUT: Duration = Duration::from_secs(20);
    pub(crate) const ARCHIVED_SESSIONS_TIMEOUT: Duration = Duration::from_secs(20);

    #[allow(dead_code)]
    pub fn fetch_sessions(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let request = Arc::clone(&self.sessions_read);
        let mine = request.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.rt.spawn(async move {
            let reply = read_catalogue(
                &request,
                mine,
                &[Duration::from_secs(2)],
                || {
                    get_json::<SessionsListResponse>(
                        &cfg,
                        "/api/sessions",
                        Self::SESSIONS_LIST_TIMEOUT,
                    )
                },
            )
            .await;
            if let Some(res) = reply {
                send_ext(&tx_ext, &repaint, ApiExtEvent::Sessions(res));
            }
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
        let request = Arc::clone(&self.sessions_read);
        let mine = request.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.rt.spawn(async move {
            let reply = read_catalogue(
                &request,
                mine,
                &[Duration::from_secs(2)],
                || {
                    get_json::<SessionsListResponse>(
                        &cfg,
                        "/api/sessions?archived=1",
                        Self::ARCHIVED_SESSIONS_TIMEOUT,
                    )
                },
            )
            .await;
            if let Some(res) = reply {
                send_ext(&tx_ext, &repaint, ApiExtEvent::SessionsArchived(res));
            }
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

    /// 更新会话元信息（`PATCH /api/sessions/<id>`：支持重命名、置顶/取消置顶）。
    pub fn patch_session(&self, session_id: String, title: Option<String>, pinned: Option<bool>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}", encode_segment(&session_id));
            let mut obj = serde_json::Map::new();
            if let Some(t) = title {
                obj.insert("title".into(), json!(t));
            }
            if let Some(p) = pinned {
                obj.insert("pinned".into(), json!(p));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::PATCH,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionUpdated {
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

    /// 保存指定供应商的逐模型结构化配置与能力覆写（`POST /api/llm/provider-models`，热生效）。
    pub fn save_provider_models_structured(
        &self,
        provider: String,
        models: Vec<String>,
        model_overrides: serde_json::Map<String, Value>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            // ★ models 固定传纯字符串数组，详细能力覆写放 modelOverrides：
            //   新 Core (v2.5+) 两者合并写入完整结构化能力；旧 Core (v2.4.x) 也绝不会把对象转成 "[object Object]"
            let body = json!({
                "provider": provider,
                "models": models,
                "modelOverrides": Value::Object(model_overrides),
            });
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

    /// 读取会话尾部帧（`GET /api/session/:id/frames?tail=<limit>`；当 `limit == 0` 时拉取全量历史帧）。
    #[allow(dead_code)]
    pub fn fetch_session_frames(&self, session_id: String, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if limit == 0 {
                format!("/api/session/{}/frames", encode_segment(&session_id))
            } else {
                let tail = limit.clamp(1, 2000);
                format!(
                    "/api/session/{}/frames?tail={tail}",
                    encode_segment(&session_id)
                )
            };
            let res = get_json::<SessionFramesResponse>(&cfg, &ep, Duration::from_secs(10)).await;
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

    #[allow(dead_code)]
    pub fn fetch_session_checkpoints(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}/checkpoints", encode_segment(&session_id));
            let result = request_json_lenient::<SessionCheckpoints>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx,
                &repaint,
                ApiExtEvent::SessionCheckpoints { session_id, result },
            );
        });
    }

    #[allow(dead_code)]
    pub fn create_session_checkpoint(
        &self,
        session_id: String,
        label: Option<String>,
        reason: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/sessions/{}/checkpoints", encode_segment(&session_id));
            let body =
                serde_json::to_vec(&json!({"label":label,"reason":reason})).unwrap_or_default();
            let result = request_json_lenient::<CheckpointCreateResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx,
                &repaint,
                ApiExtEvent::CheckpointCreated { session_id, result },
            );
        });
    }

    #[allow(dead_code)]
    pub fn fetch_checkpoint_diff(&self, session_id: String, checkpoint_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let qs = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("from", &checkpoint_id)
                .append_pair("to", "current")
                .finish();
            let ep = format!(
                "/api/sessions/{}/checkpoints/diff?{qs}",
                encode_segment(&session_id)
            );
            let result = request_json_lenient::<CheckpointDiff>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx,
                &repaint,
                ApiExtEvent::CheckpointDiff { session_id, result },
            );
        });
    }

    #[allow(dead_code)]
    pub fn rewind_session_checkpoint(&self, session_id: String, checkpoint_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/sessions/{}/checkpoints/{}/rewind",
                encode_segment(&session_id),
                encode_segment(&checkpoint_id)
            );
            let result = request_json_lenient::<RewindResult>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx,
                &repaint,
                ApiExtEvent::SessionRewound { session_id, result },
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
            let res = get_json::<EventsResponse>(&cfg, "/api/events", Duration::from_secs(5)).await;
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
            let res = get_json::<OutboxResponse>(&cfg, "/api/outbox", Duration::from_secs(5)).await;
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

    /// 读取 Wave 8-B 灵犀（Presence）单通道租约与外联诚实状态（`GET /api/presence/status`），
    /// 严格按 HTTP 状态码分类：仅 404 返回 `PresenceFetchError::NotFound`。
    #[allow(dead_code)]
    pub fn fetch_presence_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = match http_request(
                &cfg,
                Method::GET,
                "/api/presence/status",
                None,
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, body)) => {
                    let code = status.as_u16();
                    if status.is_success() {
                        serde_json::from_slice::<PresenceStatusResponse>(&body)
                            .map_err(|e| PresenceFetchError::DecodeError(e.to_string()))
                    } else if code == 404 {
                        Err(PresenceFetchError::NotFound)
                    } else if code == 401 || code == 403 {
                        Err(PresenceFetchError::Unauthorized(
                            code,
                            extract_error_text(status, &body),
                        ))
                    } else {
                        Err(PresenceFetchError::HttpError(
                            code,
                            extract_error_text(status, &body),
                        ))
                    }
                }
                Err(err) => Err(PresenceFetchError::TransportOrTimeout(err)),
            };
            send_ext(&tx_ext, &repaint, ApiExtEvent::PresenceStatus(res));
        });
    }

    /// 读取 Wave 10 Live2D 与桌宠统一配置（`GET /api/live2d/config`，自动附带鉴权头）。
    #[allow(dead_code)]
    pub fn fetch_live2d_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = get_json::<Live2dPetConfigResponse>(
                &cfg,
                "/api/live2d/config",
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Live2dConfigLoaded(res));
        });
    }

    /// 更新 Wave 10 Live2D 与桌宠统一配置（`PUT /api/live2d/config`，自动附带鉴权头）。
    #[allow(dead_code)]
    pub fn save_live2d_config(&self, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&patch).unwrap_or_default();
            let res = request_json_lenient::<Live2dPetConfigResponse>(
                &cfg,
                Method::PUT,
                "/api/live2d/config",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::Live2dConfigSaved(res));
        });
    }

    /// 热重载全部或指定 AuraBot 模块（纯 Rust 控制面：`POST /api/aurabot/rust/api/modules/reload`）。
    pub fn reload_aurabot_module(&self, module_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body_bytes =
                serde_json::to_vec(&serde_json::json!({ "id": module_id.unwrap_or_default() }))
                    .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/modules/reload",
                Some(body_bytes),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: "modules_reload".to_string(),
                    result: res,
                },
            );
        });
    }

    /// 启动、停止或附着注入 SnowLuma 网关（纯 Rust 控制面：`POST /api/aurabot/rust/api/snowluma/{start|stop|attach}`）。
    pub fn aurabot_snowluma_action(&self, action: &str) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let normalized = match action.trim().to_ascii_lowercase().as_str() {
            "stop" => "stop",
            "attach" => "attach",
            _ => "start",
        };
        let path = format!("/api/aurabot/rust/api/snowluma/{normalized}");
        let action_tag = format!("snowluma_{normalized}");
        self.rt.spawn(async move {
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                &path,
                Some(b"{}".to_vec()),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: action_tag,
                    result: res,
                },
            );
        });
    }

    /// 触发 AuraBot 自测发送（纯 Rust 控制面：`POST /api/aurabot/rust/api/test-send`）。
    pub fn aurabot_test_send(&self, target_qq: Option<String>, text: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let mut obj = serde_json::Map::new();
        if let Some(qq) = target_qq
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            obj.insert("targetQq".to_string(), Value::String(qq.clone()));
            obj.insert("userId".to_string(), Value::String(qq));
        }
        if let Some(msg) = text.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            obj.insert("text".to_string(), Value::String(msg.clone()));
            obj.insert("message".to_string(), Value::String(msg));
        }
        let body_bytes = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<AurabotActionResponse>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/test-send",
                Some(body_bytes),
                Duration::from_secs(10),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AurabotAction {
                    action: "test_send".to_string(),
                    result: res,
                },
            );
        });
    }

    // ── 2b. v2.5 Wave 5 AuraBot Rust 原生控制面 (/api/aurabot/rust/*) ────────

    /// 拉取 Rust AuraBot 引擎健康与状态摘要（`GET /api/aurabot/rust/status`）。
    pub fn fetch_aurabot_rust_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustStatus(res));
        });
    }

    /// 拉取脱敏 AuraBot 配置（`GET /api/aurabot/rust/api/config`）。
    pub fn fetch_aurabot_rust_config(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/config",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfig(res));
        });
    }

    /// 保存脱敏 AuraBot 配置补丁（唯一纯 Rust 权威写盘通道：`POST /api/aurabot/rust/api/config`）。
    /// 任何 4xx/5xx 校验或写盘失败原样透传，绝不静默吞错或回退遗留节点。
    /// 安全铁律：绝不在日志或错误消息中打印 patch 原文。
    pub fn save_aurabot_rust_config(&self, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&patch).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/config",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }

    /// 拉取人格卡列表（`GET /api/aurabot/rust/api/personas`）。
    pub fn fetch_aurabot_rust_personas(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/personas",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustPersonas(res));
        });
    }

    /// 保存/新建人格卡（`POST /api/aurabot/rust/api/personas`）。
    pub fn save_aurabot_rust_persona(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/personas",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustPersonaSaved(res));
        });
    }

    /// 单独更新群聊策略（`POST /api/aurabot/rust/api/groups/policy`）。
    pub fn save_aurabot_rust_group_policy(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/groups/policy",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }

    /// 单独更新鱼头衔过滤规则（`POST /api/aurabot/rust/api/title-filter`）。
    pub fn save_aurabot_rust_title_filter(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/title-filter",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustConfigSaved(res));
        });
    }

    /// 运行离线模拟推演（`POST /api/aurabot/rust/api/simulate`，零真 QQ 发送）。
    pub fn run_aurabot_rust_simulate(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/simulate",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustSimulate(res));
        });
    }

    /// 拉取脱敏运行日志与 SQLite 聊天流水（`GET /api/aurabot/rust/api/logs`）。
    pub fn fetch_aurabot_rust_logs(&self, limit: usize) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let path = format!("/api/aurabot/rust/api/logs?limit={}", limit.clamp(10, 300));
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                &path,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustLogs(res));
        });
    }

    /// 清空 Rust AuraBot 持久化运行日志并立刻拉回最新列表（`POST /api/aurabot/rust/api/logs/clear`）。
    pub fn clear_aurabot_rust_logs(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let _ = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/logs/clear",
                Some(b"{}".to_vec()),
                Duration::from_secs(6),
            )
            .await;
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/logs?limit=160",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustLogs(res));
        });
    }

    /// 拉取 Token 用量账本汇总（`GET /api/aurabot/rust/api/usage`）。
    pub fn fetch_aurabot_rust_usage(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/usage",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustUsage(res));
        });
    }

    /// 一键导出脱敏配置、人格与用量账本快照（`POST /api/aurabot/rust/api/backup`）。
    pub fn export_aurabot_rust_backup(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/backup",
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustBackup(res));
        });
    }

    /// 拉取纯 Rust 表情包索引列表（`GET /api/aurabot/rust/api/stickers`）。
    pub fn fetch_aurabot_stickers(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/stickers",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustStickers(res));
        });
    }

    /// 拉取纯 Rust 模块清单与启停状态（`GET /api/aurabot/rust/api/modules`）。
    pub fn fetch_aurabot_modules(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/aurabot/rust/api/modules",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustModules(res));
        });
    }

    /// 触发纯 Rust TTS 语音合成试听测试（`POST /api/aurabot/rust/api/tts/test`）。
    pub fn test_aurabot_tts(&self, text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&serde_json::json!({ "text": text }))
            .unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/aurabot/rust/api/tts/test",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AurabotRustTtsTest(res));
        });
    }

    // ── 2b. v2.6.0 GitHub CLI 协作 / 在线主题商店 / Always-On Intent 情绪池 ──

    /// 探测本机 GitHub CLI (`gh`) 安装状态与登录态（`GET /api/github/status`，零凭据回显）。
    ///
    /// 服务端把探测结果缓存 60 秒；`fresh = true`（用户点刷新、登录流程之后）带 `?fresh=1` 跳过缓存，
    /// 服务端只对带有效 token 的请求认这个参数。
    pub fn fetch_github_status(&self, fresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let path = if fresh {
            "/api/github/status?fresh=1"
        } else {
            "/api/github/status"
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                path,
                None,
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubStatus(res));
        });
    }

    /// 受控唤起 `gh auth login --web` 浏览器 OAuth 登录（`POST /api/github/auth-login`）。
    pub fn trigger_github_auth_login(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/github/auth-login",
                Some(b"{\"launch\":true}".to_vec()),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubAuthLogin(res));
        });
    }

    /// 收集并强制双重脱敏本机诊断快照供提交前预览（`POST /api/github/diagnostics`）。
    pub fn collect_github_diagnostics(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/github/diagnostics",
                Some(b"{}".to_vec()),
                Duration::from_secs(12),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubDiagnostics(res));
        });
    }

    /// 提交脱敏社区反馈 Issue / 一键 PR（`POST /api/github/issue`，支持 `mode: "issue" | "pr"` 与脱敏附件）。
    ///
    /// 预览（`dryRun`）和确认提交（带 `contentHash`）都走这里。若调用前由反馈弹窗暂存了
    /// `mode` / `attachments` / `prTargetPath`，此处自动合并，保持旧调用方签名 100% 兼容。
    /// Issue 模式给 90 秒超时；PR 模式（含 fork / clone / push / gh pr create）给 300 秒超时。
    pub fn create_github_issue(&self, mut payload: Value) {
        if let Some(extras) = take_github_feedback_request_extras() {
            merge_github_feedback_extras(&mut payload, extras);
        }
        let is_pr_submit = payload
            .get("mode")
            .and_then(Value::as_str)
            .is_some_and(|m| m.eq_ignore_ascii_case("pr"))
            && !payload
                .get("dryRun")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let timeout = if is_pr_submit {
            Duration::from_secs(300)
        } else {
            Duration::from_secs(90)
        };
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/github/issue",
                Some(body),
                timeout,
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubIssueCreated(res));
        });
    }

    /// 校验并通过 GitHub CLI 一键提交主题 PR 到 v4main（`POST /api/github/theme-pr`）。
    ///
    /// 服务端依次 fork（30 秒）、clone（60 秒）、checkout / add / commit（各 15 秒）、push（60 秒）、
    /// `gh pr create`（30 秒），最坏接近 4 分钟；超时给 300 秒，避免客户端先超时、用户重试又开一个 PR。
    pub fn submit_github_theme_pr(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/github/theme-pr",
                Some(body),
                Duration::from_secs(300),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::GithubThemePrCreated(res));
        });
    }

    /// 拉取 v4main 在线社区主题商店清单（`GET /api/themes/store`）。
    pub fn fetch_theme_store(&self, force_refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if force_refresh {
                "/api/themes/store?fresh=1"
            } else {
                "/api/themes/store"
            };
            let res =
                request_json_lenient::<Value>(&cfg, Method::GET, ep, None, Duration::from_secs(20))
                    .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemeStoreCatalog(res));
        });
    }

    /// 一键安装商店主题到本地（`POST /api/themes/store/install`）。
    pub fn install_store_theme(&self, id: String, raw_manifest: Option<Value>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let payload = build_store_install_payload(&id, raw_manifest);
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/install",
                Some(body),
                Duration::from_secs(25),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreInstalled { id, result: res },
            );
        });
    }

    /// 一键卸载商店已安装主题（`POST /api/themes/store/uninstall`）。
    pub fn uninstall_store_theme(&self, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "id": id })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/uninstall",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreUninstalled { id, result: res },
            );
        });
    }

    /// 按需下载主题关联的大型外链 4K 壁纸/动效资源包（`POST /api/themes/store/external-asset`）。
    pub fn download_theme_external_asset(&self, theme_id: String, url: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let payload = build_theme_external_asset_payload(&theme_id, &url);
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/themes/store/external-asset",
                Some(body),
                Duration::from_secs(120),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeStoreExternalAsset {
                    theme_id,
                    result: res,
                },
            );
        });
    }

    /// 读取常驻意图与状态机概览（`GET /api/p/always-on-intent/status`）。
    pub fn fetch_always_on_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/p/always-on-intent/status",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AlwaysOnStatus(res));
        });
    }

    /// 读取 Always-On 情绪引擎快照与动态规则池（`GET /api/p/always-on-intent/emotion`）。
    pub fn fetch_always_on_emotion(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/p/always-on-intent/emotion",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::AlwaysOnEmotion(res));
        });
    }

    /// 执行 Always-On 情绪引擎与桌面传感器的各类写入动作（`POST /api/p/always-on-intent/<subpath>`）。
    pub fn post_always_on_action(&self, subpath: &str, action: String, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = format!(
            "/api/p/always-on-intent/{}",
            subpath.trim_start_matches('/')
        );
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::AlwaysOnAction {
                    action,
                    result: res,
                },
            );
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

    #[allow(dead_code)]
    pub fn toggle_remote_acp(&self, enabled: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({"enabled": enabled})).unwrap_or_default();
            let res = request_json_lenient::<PairingStatusResponse>(
                &cfg,
                Method::POST,
                "/api/pairing/acp",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::RemoteAcpToggled(res));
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
            let ep = if force {
                "/api/echo?force=1"
            } else {
                "/api/echo"
            };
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
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::DiaryDoc { name, result: res },
            );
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
            let res = get_json::<VitalsResponse>(&cfg, "/api/vitals", Duration::from_secs(4)).await;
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
            let res = get_json::<OrgansResponse>(&cfg, "/api/organs", Duration::from_secs(6)).await;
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
                Duration::from_secs(35),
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
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::FederationWorkspaceSaved(res),
            );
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
    pub fn fetch_models(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let request = Arc::clone(&self.models_read);
        let mine = request.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.rt.spawn(async move {
            let reply = read_catalogue(
                &request,
                mine,
                &[Duration::from_millis(900), Duration::from_millis(2700)],
                || {
                    request_json_lenient::<SelectableModelsResponse>(
                        &cfg,
                        Method::GET,
                        "/api/models",
                        None,
                        Duration::from_secs(6),
                    )
                },
            )
            .await;
            if let Some(res) = reply {
                send_ext(&tx_ext, &repaint, ApiExtEvent::SelectableModels(res));
            }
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

    /// 读取全部内置与自定义 Harness 运行预设（`GET /api/harness/presets`）。
    pub fn fetch_harness_presets(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<HarnessPresetsResponse>(
                &cfg,
                Method::GET,
                "/api/harness/presets",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::HarnessPresets(res));
        });
    }

    /// 读取指定会话生效的 Preset 与按需 PTC 开关状态（`GET /api/harness/session/preset?sessionId=...`）。
    pub fn fetch_session_preset(&self, session_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let trimmed = session_id.trim();
            let ep = if trimmed.is_empty() {
                "/api/harness/session/preset".to_string()
            } else {
                let qs = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("sessionId", trimmed)
                    .finish();
                format!("/api/harness/session/preset?{qs}")
            };
            let res = request_json_lenient::<SessionPresetResponse>(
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
                ApiExtEvent::SessionPreset {
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// 切换指定会话的 Preset 或按需 PTC 开关（`POST /api/harness/session/preset`）。
    pub fn set_session_preset(
        &self,
        session_id: String,
        preset_id: Option<String>,
        ptc_enabled: Option<bool>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            map.insert("sessionId".to_string(), Value::String(session_id.clone()));
            if let Some(pid) = preset_id {
                map.insert("presetId".to_string(), Value::String(pid));
            }
            if let Some(en) = ptc_enabled {
                map.insert("ptcEnabled".to_string(), Value::Bool(en));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SessionPresetResponse>(
                &cfg,
                Method::POST,
                "/api/harness/session/preset",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::SessionPresetSet {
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
    pub fn import_soul_ark(&self, ark_path: String, target_dir: Option<String>, dry_run: bool) {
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

    // ── 9. v2.2 Antigravity 工作台新接口：ToolOutput / Artifact / Swarm / Core 重启 ──

    /// 拉取被截断工具输出的完整正文（优先 `/api/sessions/:id/tool-outputs/:callId`，404 依次回退旧路由）。
    #[allow(dead_code)]
    pub fn get_tool_output(&self, session_id: String, output_ref: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let candidates = [
                format!(
                    "/api/sessions/{}/tool-outputs/{}",
                    encode_segment(&session_id),
                    encode_segment(&output_ref)
                ),
                format!(
                    "/api/sessions/{}/tool-output/{}",
                    encode_segment(&session_id),
                    encode_segment(&output_ref)
                ),
                format!("/api/harness/tool-output/{}", encode_segment(&output_ref)),
            ];
            let mut res: Result<ToolOutputResponse, String> =
                Err("未找到对应工具输出记录".to_string());
            for ep in candidates {
                match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(8)).await {
                    Ok((status, body)) if status != StatusCode::NOT_FOUND => {
                        res = parse_lenient_response::<ToolOutputResponse>(status, &body, &ep);
                        break;
                    }
                    Ok(_) => continue,
                    Err(e) => {
                        res = Err(e);
                        break;
                    }
                }
            }
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ToolOutput {
                    output_ref,
                    result: res,
                },
            );
        });
    }

    /// 列出产物清单（`GET /api/artifacts`，支持按会话与类型筛选）。
    #[allow(dead_code)]
    pub fn list_artifacts(&self, session_id: Option<String>, kind: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                if let Some(s) = session_id.as_deref().filter(|v| !v.trim().is_empty()) {
                    ser.append_pair("sessionId", s.trim());
                }
                if let Some(k) = kind.as_deref().filter(|v| !v.trim().is_empty()) {
                    ser.append_pair("kind", k.trim());
                }
                let qs = ser.finish();
                if qs.is_empty() {
                    "/api/artifacts".to_string()
                } else {
                    format!("/api/artifacts?{qs}")
                }
            };
            let res = request_json_lenient::<ArtifactListResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ArtifactsList(res));
        });
    }

    /// 读取单个产物详情与完整内容（`GET /api/artifacts/:id`）。
    #[allow(dead_code)]
    pub fn get_artifact(&self, artifact_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/artifacts/{}", encode_segment(&artifact_id));
            let res = request_json_lenient::<ArtifactDetailResponse>(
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
                ApiExtEvent::ArtifactDetail {
                    artifact_id,
                    result: res,
                },
            );
        });
    }

    /// 对产物提交带行内批注数组与会话回注的完整审阅决定（`POST /api/artifacts/:id/review`）。
    pub fn review_artifact_full(
        &self,
        artifact_id: String,
        decision: String,
        comments: Vec<Value>,
        session_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/artifacts/{}/review", encode_segment(&artifact_id));
            let mut payload = serde_json::Map::new();
            payload.insert("decision".into(), json!(decision));
            payload.insert("comments".into(), Value::Array(comments));
            payload.insert("author".into(), json!("native-desktop"));
            if let Some(sid) = session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                payload.insert("sessionId".into(), json!(sid.trim()));
            }
            let body =
                serde_json::to_vec(&Value::Object(payload)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ArtifactReviewResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ArtifactReviewed {
                    artifact_id,
                    result: res,
                },
            );
        });
    }

    /// 一键平滑重启 AgentSoul Core（优先 `POST /api/system/restart-core`，仅 404 时优雅回退旧路径 `/api/core/restart` 与 `/api/restart`）。
    pub fn restart_core(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut final_res: Option<Result<CoreRestartResponse, String>> = None;
            for path in [
                "/api/system/restart-core",
                "/api/core/restart",
                "/api/restart",
            ] {
                match http_request(
                    &cfg,
                    Method::POST,
                    path,
                    Some(b"{}".to_vec()),
                    Duration::from_secs(6),
                )
                .await
                {
                    Ok((status, body)) if status == StatusCode::NOT_FOUND => {
                        final_res = Some(parse_lenient_response::<CoreRestartResponse>(
                            status, &body, path,
                        ));
                        continue;
                    }
                    Ok((status, body)) => {
                        final_res = Some(parse_lenient_response::<CoreRestartResponse>(
                            status, &body, path,
                        ));
                        break;
                    }
                    Err(e) => {
                        final_res = Some(Err(e));
                        break;
                    }
                }
            }
            let res = final_res.unwrap_or_else(|| Err("Core 重启接口不可用".to_string()));
            send_ext(&tx_ext, &repaint, ApiExtEvent::CoreRestarted(res));
        });
    }

    // ── 10. v2.2 原生融合智能体团队 (/api/team/*) & 原生认知哨兵 (/api/cognitive/*) ──

    /// 读取融合团队总览（`GET /api/team/overview`）。
    pub fn fetch_team_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<TeamOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/team/overview",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TeamOverview(res));
        });
    }

    pub fn fetch_chat_room_discovered_agents(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/p/soul-swarm/chat-rooms/discover-agents",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomDiscoveredAgents(res));
        });
    }

    pub fn fetch_chat_rooms(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/p/soul-swarm/chat-rooms",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomsList(res));
        });
    }

    pub fn create_chat_room(&self, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/p/soul-swarm/chat-rooms",
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction("create".to_string(), res));
        });
    }

    pub fn fetch_chat_room_detail(&self, room_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomDetail(res));
        });
    }

    pub fn post_chat_room_message(&self, room_id: String, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/messages", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(10),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction("send".to_string(), res));
        });
    }

    pub fn control_chat_room(&self, room_id: String, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let label = body
            .get("action")
            .and_then(|s| s.as_str())
            .unwrap_or("control")
            .to_string();
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/control", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction(label, res));
        });
    }

    pub fn add_chat_room_member(&self, room_id: String, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/members", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction("add_member".to_string(), res));
        });
    }

    pub fn pin_chat_room(&self, room_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/pin", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction("pin".to_string(), res));
        });
    }

    pub fn delete_chat_room(&self, room_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::DELETE,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ChatRoomAction("delete".to_string(), res));
        });
    }

    pub fn install_antigravity_hook(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/p/soul-swarm/chat-rooms/hosts/antigravity/install-hook",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ChatRoomAction("install_hook".to_string(), res),
            );
        });
    }

    pub fn update_chat_room_settings(&self, room_id: String, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/settings", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ChatRoomAction("update_settings".to_string(), res),
            );
        });
    }

    pub fn rename_chat_room_member(&self, room_id: String, member_id: String, display_name: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::json!({ "displayName": display_name });
        self.rt.spawn(async move {
            let ep = format!(
                "/api/p/soul-swarm/chat-rooms/{}/members/{}/rename",
                encode_segment(&room_id),
                encode_segment(&member_id)
            );
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ChatRoomAction("rename_member".to_string(), res),
            );
        });
    }

    pub fn send_chat_room_file(&self, room_id: String, body: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/p/soul-swarm/chat-rooms/{}/files", encode_segment(&room_id));
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                &ep,
                serde_json::to_vec(&body).ok(),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ChatRoomAction("send_file".to_string(), res),
            );
        });
    }

    #[cfg(target_os = "windows")]
    pub fn pick_and_send_chat_room_file(&self, room_id: String, note_text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let handle = self.rt.handle().clone();
        std::thread::spawn(move || {
            let ps = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '选择要发进群聊室的文件'; $d.Filter = '所有文件 (*.*)|*.*|文档 (*.md;*.txt;*.docx;*.doc;*.pdf)|*.md;*.txt;*.docx;*.doc;*.pdf'; if ($d.ShowDialog() -eq 'OK') { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.FileName }"#;
            if let Ok(out) = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-STA", "-Command", ps])
                .output()
            {
                let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !chosen.is_empty() {
                    let body = serde_json::json!({
                        "sourcePath": chosen,
                        "text": note_text,
                        "autoWake": true
                    });
                    handle.spawn(async move {
                        let ep = format!("/api/p/soul-swarm/chat-rooms/{}/files", encode_segment(&room_id));
                        let res = request_json_lenient::<serde_json::Value>(
                            &cfg,
                            Method::POST,
                            &ep,
                            serde_json::to_vec(&body).ok(),
                            Duration::from_secs(12),
                        )
                        .await;
                        send_ext(
                            &tx_ext,
                            &repaint,
                            ApiExtEvent::ChatRoomAction("send_file".to_string(), res),
                        );
                    });
                }
            }
        });
    }

    /// 读取团队实例列表（`GET /api/team/instances?kind=swarm|committee`）。
    pub fn fetch_team_instances(&self, kind: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match kind.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(k) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("kind", k.trim())
                        .finish();
                    format!("/api/team/instances?{qs}")
                }
                None => "/api/team/instances".to_string(),
            };
            let res = request_json_lenient::<TeamInstancesResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::TeamInstances(res));
        });
    }

    /// 读取指定团队明细、DAG 节点与日志流（`GET /api/team/instances/:kind/:id`）。
    pub fn fetch_team_detail(&self, kind: String, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let res = request_json_lenient::<TeamInstanceDetailResponse>(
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
                ApiExtEvent::TeamDetail {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }

    /// 向指定团队或分身发送 Steer 纠偏指令（`POST /api/team/instances/:kind/:id/steer`）。
    pub fn steer_team_instance(
        &self,
        kind: String,
        id: String,
        text: String,
        target: Option<String>,
        broadcast: bool,
    ) {
        self.steer_team_instance_ext(kind, id, text, target, None, broadcast);
    }

    /// 增强版团队群聊消息路由：支持定向 `@Soul`（`target`）、定向 `@CLI`（`targetCodexId`）与双引擎广播（`broadcast`）。
    pub fn steer_team_instance_ext(
        &self,
        kind: String,
        id: String,
        text: String,
        target: Option<String>,
        target_codex_id: Option<String>,
        broadcast: bool,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}/steer",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let mut map = serde_json::Map::new();
            map.insert("text".to_string(), Value::String(text));
            if let Some(t) = target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("target".to_string(), Value::String(t.to_string()));
            } else {
                map.insert("target".to_string(), Value::Null);
            }
            if let Some(cid) = target_codex_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                map.insert("targetCodexId".to_string(), Value::String(cid.to_string()));
            }
            map.insert("broadcast".to_string(), Value::Bool(broadcast));
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<TeamActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::TeamSteered {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }

    /// 安全终止指定团队或分身（`POST /api/team/instances/:kind/:id/kill`）。
    pub fn kill_team_instance(&self, kind: String, id: String, target: Option<String>, all: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/{}/{}/kill",
                encode_segment(&kind),
                encode_segment(&id)
            );
            let body = serde_json::to_vec(&json!({
                "target": target,
                "all": all,
                "reason": "desktop-user-confirmed",
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<TeamActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::TeamKilled {
                    kind,
                    id,
                    result: res,
                },
            );
        });
    }

    // ── 10b. Swarm v2 深度融合原生 API（/api/team/swarm/templates & /api/team/instances/swarm/:id/*） ──

    /// 读取内置红队守门与多路编排模板列表（`GET /api/team/swarm/templates`）。
    pub fn fetch_swarm_templates(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmTemplatesResponse>(
                &cfg,
                Method::GET,
                "/api/team/swarm/templates",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Templates(res));
        });
    }

    /// 增量或按频道/序号拉取 Swarm v2 有序 `#seq` 消息板（`GET /api/team/instances/swarm/:id/board`）。
    pub fn fetch_swarm_board(
        &self,
        swarm_id: String,
        since: u64,
        seqs: Option<String>,
        channel: Option<String>,
        agent: Option<String>,
        limit: usize,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let req_channel = channel.clone();
        let mut qs = url::form_urlencoded::Serializer::new(String::new());
        qs.append_pair("since", &since.to_string());
        qs.append_pair("limit", &limit.clamp(1, 200).to_string());
        if let Some(s) = seqs.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qs.append_pair("seqs", s);
        }
        if let Some(ch) = channel
            .as_deref()
            .map(|s| s.trim().trim_start_matches('#'))
            .filter(|s| !s.is_empty())
        {
            qs.append_pair("channel", ch);
        }
        if let Some(ag) = agent.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            qs.append_pair("agent", ag);
        }
        let ep = format!(
            "/api/team/instances/swarm/{}/board?{}",
            encode_segment(&swarm_id),
            qs.finish()
        );
        self.rt.spawn(async move {
            let res = request_json_lenient::<SwarmBoardResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Board {
                    swarm_id,
                    channel: req_channel,
                    since,
                    result: res,
                },
            );
        });
    }

    /// 向 Swarm v2 指定频道追加消息（`POST /api/team/instances/swarm/:id/board`）。
    pub fn post_swarm_board(
        &self,
        swarm_id: String,
        channel: String,
        text: String,
        agent: Option<String>,
        mentions: Vec<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let clean_ch = channel
            .trim()
            .trim_start_matches('#')
            .to_string();
        let eff_ch = if clean_ch.is_empty() {
            "main".to_string()
        } else {
            clean_ch
        };
        let eff_ch_for_ev = eff_ch.clone();
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/board",
                encode_segment(&swarm_id)
            );
            let body = serde_json::to_vec(&json!({
                "agent": agent.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("team-mission-control"),
                "channel": eff_ch,
                "text": text,
                "mentions": mentions,
                "kind": "post",
                "autoWake": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmBoardPostResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::BoardPosted {
                    swarm_id,
                    channel: eff_ch_for_ev,
                    result: res,
                },
            );
        });
    }

    /// 读取 Swarm v2 结构化 `plan.json` 作战总览（`GET /api/team/instances/swarm/:id/plan`）。
    pub fn fetch_swarm_plan(&self, swarm_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/plan",
                encode_segment(&swarm_id)
            );
            let res = request_json_lenient::<SwarmPlanResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Plan { swarm_id, result: res });
        });
    }

    /// 更新 Swarm v2 结构化 `plan.json` 作战总览（`PUT /api/team/instances/swarm/:id/plan`）。
    pub fn update_swarm_plan(&self, swarm_id: String, patch: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/plan",
                encode_segment(&swarm_id)
            );
            let body = serde_json::to_vec(&patch).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmPlanResponse>(
                &cfg,
                Method::PUT,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Plan { swarm_id, result: res });
        });
    }

    /// 列出 Swarm v2 多频道清单（`GET /api/team/instances/swarm/:id/channels`）。
    pub fn fetch_swarm_channels(&self, swarm_id: String, include_archived: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if include_archived {
                format!(
                    "/api/team/instances/swarm/{}/channels?includeArchived=1",
                    encode_segment(&swarm_id)
                )
            } else {
                format!(
                    "/api/team/instances/swarm/{}/channels",
                    encode_segment(&swarm_id)
                )
            };
            let res = request_json_lenient::<SwarmChannelsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Channels { swarm_id, result: res },
            );
        });
    }

    /// 管理 Swarm v2 频道：创建 / 订阅 / 退订 / 归档（`POST /api/team/instances/swarm/:id/channels`）。
    pub fn manage_swarm_channel(&self, swarm_id: String, body: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/channels",
                encode_segment(&swarm_id)
            );
            let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmChannelsResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(bytes),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::Channels { swarm_id, result: res },
            );
        });
    }

    /// 保上下文热切 Swarm 成员模型（`POST /api/team/instances/swarm/:id/members/:name/model`）。
    pub fn switch_swarm_member_model(
        &self,
        swarm_id: String,
        member_name: String,
        model: Option<String>,
        provider: Option<String>,
        pool: Option<String>,
        reason: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/members/{}/model",
                encode_segment(&swarm_id),
                encode_segment(&member_name)
            );
            let mut obj = serde_json::Map::new();
            if let Some(m) = model.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("model".to_string(), Value::String(m.to_string()));
            }
            if let Some(p) = provider.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("provider".to_string(), Value::String(p.to_string()));
            }
            if let Some(pl) = pool.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("pool".to_string(), Value::String(pl.to_string()));
            }
            if let Some(r) = reason.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("reason".to_string(), Value::String(r.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmMemberModelSwitchResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::MemberModelSwitched {
                    swarm_id,
                    member: member_name,
                    result: res,
                },
            );
        });
    }

    /// 控制 Swarm 成员四态与暂离/唤醒席位（`POST /api/team/instances/swarm/:id/members/:name/seat`）。
    pub fn manage_swarm_member_seat(
        &self,
        swarm_id: String,
        member_name: String,
        action: String,
        text: Option<String>,
        mentions_only: Option<bool>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let action_for_ev = action.clone();
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/members/{}/seat",
                encode_segment(&swarm_id),
                encode_segment(&member_name)
            );
            let mut obj = serde_json::Map::new();
            obj.insert("action".to_string(), Value::String(action));
            if let Some(t) = text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("text".to_string(), Value::String(t.to_string()));
            }
            if let Some(mo) = mentions_only {
                obj.insert("mentionsOnly".to_string(), Value::Bool(mo));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmMemberSeatResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::MemberSeatUpdated {
                    swarm_id,
                    member: member_name,
                    action: action_for_ev,
                    result: res,
                },
            );
        });
    }

    /// 定向敲门唤醒指定成员或全体成员（`POST /api/team/instances/swarm/:id/knock`）。
    pub fn knock_swarm_members(
        &self,
        swarm_id: String,
        targets: Vec<String>,
        all: bool,
        text: String,
        channel: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/knock",
                encode_segment(&swarm_id)
            );
            let ch = channel
                .as_deref()
                .map(|s| s.trim().trim_start_matches('#'))
                .filter(|s| !s.is_empty())
                .unwrap_or("main");
            let body = serde_json::to_vec(&json!({
                "targets": targets,
                "all": all,
                "text": text,
                "channel": ch,
                "sender": "team-mission-control",
                "wake": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmKnockResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            send_swarm_v2(&tx, &repaint, SwarmV2Event::Knocked { swarm_id, result: res });
        });
    }

    /// 触发静默破僵看门狗巡检（`POST /api/team/instances/swarm/:id/stall-check`）。
    pub fn check_swarm_stall(&self, swarm_id: String, force: bool, stall_ms: Option<u64>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/instances/swarm/{}/stall-check",
                encode_segment(&swarm_id)
            );
            let mut obj = serde_json::Map::new();
            obj.insert("force".to_string(), Value::Bool(force));
            if let Some(ms) = stall_ms {
                obj.insert("stallMs".to_string(), Value::Number(ms.into()));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SwarmStallCheckResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::StallChecked { swarm_id, result: res },
            );
        });
    }

    /// 按内置红队模板（`author-verifier` / `parallel-feature` / `research-review`）发起新 Swarm 并写入初始 `plan.json`。
    pub fn create_swarm_from_template(
        &self,
        title: String,
        goal_line: String,
        template_id: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_swarm_v2.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let tpl_for_ev = template_id.clone();
        self.rt.spawn(async move {
            let clean_title = title.trim().to_string();
            let clean_goal = goal_line.trim().to_string();
            let eff_prompt = if clean_goal.is_empty() {
                format!("按模板 [{template_id}] 启动协作任务：{clean_title}")
            } else {
                format!("[模板:{template_id}] {clean_goal}")
            };
            let role = match template_id.as_str() {
                "research-review" => "investigator",
                _ => "author",
            };
            let spawn_body = serde_json::to_vec(&json!({
                "title": if clean_title.is_empty() { format!("Swarm · {template_id}") } else { clean_title.clone() },
                "prompt": eff_prompt,
                "role": role,
                "template": template_id,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let spawned = request_json_lenient::<SwarmCreateFromTemplateResponse>(
                &cfg,
                Method::POST,
                "/api/team/soul/spawn",
                Some(spawn_body),
                Duration::from_secs(12),
            )
            .await;

            // 创建成功后顺带写入初始结构化 plan.json（目标与按模板预置 threads）
            if let Ok(ref ok_resp) = spawned {
                if ok_resp.ok {
                    if let Some(sid) = ok_resp.swarm_id.as_deref().filter(|s| !s.is_empty()) {
                        let plan_ep = format!(
                            "/api/team/instances/swarm/{}/plan",
                            encode_segment(sid)
                        );
                        let preset_threads = match template_id.as_str() {
                            "parallel-feature" => json!([
                                { "id": "th-dev", "title": "并行实现切片", "goal": clean_goal, "status": "active", "channel": "dev", "tasks": [] },
                                { "id": "th-qa", "title": "只读交叉验真", "goal": "实跑构建、单测与隐私门禁", "status": "pending", "channel": "qa", "tasks": [] }
                            ]),
                            "research-review" => json!([
                                { "id": "th-research", "title": "只读并发调研", "goal": clean_goal, "status": "active", "channel": "research", "tasks": [] },
                                { "id": "th-review", "title": "汇总交叉审查", "goal": "形成终审结论", "status": "pending", "channel": "main", "tasks": [] }
                            ]),
                            _ => json!([
                                { "id": "th-author", "title": "作者实现与自测", "goal": clean_goal, "status": "active", "channel": "main", "tasks": [] },
                                { "id": "th-verify", "title": "只读红队 Verifier 守门", "goal": "复核改动与回归风险", "status": "pending", "channel": "main", "tasks": [] }
                            ]),
                        };
                        let plan_body = serde_json::to_vec(&json!({
                            "goal": {
                                "title": if clean_title.is_empty() { format!("Swarm · {template_id}") } else { clean_title },
                                "line": clean_goal,
                            },
                            "threads": preset_threads,
                        }))
                        .unwrap_or_else(|_| b"{}".to_vec());
                        let _ = request_json_lenient::<SwarmPlanResponse>(
                            &cfg,
                            Method::PUT,
                            &plan_ep,
                            Some(plan_body),
                            Duration::from_secs(6),
                        )
                        .await;
                    }
                }
            }

            send_swarm_v2(
                &tx,
                &repaint,
                SwarmV2Event::CreatedFromTemplate {
                    template: tpl_for_ev,
                    result: spawned,
                },
            );
        });
    }

    /// 读取认知哨兵总览（`GET /api/cognitive/overview`）。
    pub fn fetch_cognitive_overview(&self, session_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("sessionId", sid.trim())
                        .finish();
                    format!("/api/cognitive/overview?{qs}")
                }
                None => "/api/cognitive/overview".to_string(),
            };
            let res = request_json_lenient::<CognitiveOverviewResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CognitiveOverview(res));
        });
    }

    /// 融合 HMM 上下文加权的既视感即时检索（`POST /api/cognitive/query`）。
    pub fn query_cognitive(&self, text: String, session_id: Option<String>, top_k: Option<usize>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("text".into(), json!(text));
            if let Some(sid) = session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                obj.insert("sessionId".into(), json!(sid.trim()));
            }
            if let Some(k) = top_k {
                obj.insert("topK".into(), json!(k.clamp(1, 20)));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CognitiveQueryResponse>(
                &cfg,
                Method::POST,
                "/api/cognitive/query",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CognitiveQuery(res));
        });
    }

    /// 读取统一认知时间线（`GET /api/cognitive/timeline`）。
    pub fn fetch_cognitive_timeline(
        &self,
        session_id: Option<String>,
        source: Option<String>,
        limit: usize,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let qs = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("limit", &limit.clamp(1, 200).to_string());
                if let Some(sid) = session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("sessionId", sid.trim());
                }
                if let Some(src) = source.as_deref().filter(|s| !s.trim().is_empty()) {
                    ser.append_pair("source", src.trim());
                }
                ser.finish()
            };
            let ep = format!("/api/cognitive/timeline?{qs}");
            let res = request_json_lenient::<CognitiveTimelineResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CognitiveTimeline(res));
        });
    }

    /// 提交认知召回采纳/忽略反哺反馈（`POST /api/cognitive/feedback`）。
    pub fn send_cognitive_feedback(
        &self,
        action: String,
        card_id: Option<String>,
        ptr: Option<String>,
        matched_state: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "action": action,
                "cardId": card_id,
                "ptr": ptr,
                "matchedState": matched_state,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CognitiveFeedbackResponse>(
                &cfg,
                Method::POST,
                "/api/cognitive/feedback",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CognitiveFeedback(res));
        });
    }

    // ── 11. v2.4 主题中心可选在线同步 (/api/themes & POST /api/themes/active) ──

    /// 拉取远端主题目录与当前激活状态（`GET /api/themes`，离线失败静默透传 Err）。
    /// 使用 `themes_fingerprint` 指纹去重，避免重复拉取相同目录时无条件 `notify_repaint` 轰炸主线程。
    #[allow(dead_code)]
    pub fn fetch_themes(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<ThemesCatalogResponse>(
                &cfg,
                Method::GET,
                "/api/themes",
                None,
                Duration::from_secs(4),
            )
            .await;
            let fp = stable_payload_fingerprint(&res);
            send_ext_if_changed(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemesCatalog(res),
                fp,
                &repaint.themes_fingerprint,
            );
        });
    }

    /// 将当前激活主题与稀疏覆写异步同步至 Core `POST /api/themes/active`（携带 `expectedRevision` 并识别 HTTP 409 乐观锁冲突）。
    pub fn set_active_theme_remote_with_options(
        &self,
        active_theme_id: String,
        overrides: ThemeOverridesRemoteDto,
        expected_revision: Option<u64>,
    ) {
        self.set_active_theme_remote_with_request_id(
            active_theme_id,
            overrides,
            expected_revision,
            None,
        );
    }

    pub fn set_active_theme_remote_with_request_id(
        &self,
        active_theme_id: String,
        overrides: ThemeOverridesRemoteDto,
        expected_revision: Option<u64>,
        request_id: Option<u64>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let req_payload = ThemeActiveSyncRequest {
            active_theme_id,
            overrides,
            expected_revision,
            reset_overrides: None,
            sync_stage_mode: None,
        };
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&req_payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = match http_request(
                &cfg,
                Method::POST,
                "/api/themes/active",
                Some(body),
                Duration::from_secs(5),
            )
            .await
            {
                Ok((status, resp_body)) => {
                    let code = status.as_u16();
                    let mut parsed = serde_json::from_slice::<ThemeActiveSyncResponse>(&resp_body)
                        .unwrap_or_else(|_| ThemeActiveSyncResponse {
                            ok: status.is_success(),
                            error: if status.is_success() {
                                None
                            } else {
                                Some(extract_error_text(status, &resp_body))
                            },
                            ..Default::default()
                        });
                    parsed.status_code = code;
                    if code == 409 {
                        parsed.ok = false;
                        parsed.conflict = true;
                        if parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &resp_body));
                        }
                    } else if !status.is_success() {
                        parsed.ok = false;
                        if parsed.error.is_none() {
                            parsed.error = Some(extract_error_text(status, &resp_body));
                        }
                    }
                    Ok(parsed)
                }
                Err(err) => Err(err),
            };
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ThemeSynced {
                    request_id,
                    result: res,
                },
            );
        });
    }

    /// 将当前激活主题与 5 轴稀疏覆写异步同步至 Core `POST /api/themes/active`（离线时静默失败，本地 `desktop-prefs.json` 仍为权威）。
    #[allow(dead_code)]
    pub fn set_active_theme_remote(
        &self,
        theme_id: crate::theme::ThemeId,
        overrides: &crate::theme::ThemeOverrides,
    ) {
        self.set_active_theme_remote_with_options(
            theme_id.as_str().to_string(),
            ThemeOverridesRemoteDto::from_local_sparse(overrides),
            None,
        );
    }

    // ── 12. v2.5 无痛检测更新 (/api/update/*，全部走本机 Core HTTP，零新增 TLS crate) ──

    /// 检查是否有新版本可用（`GET /api/update/check?force=0|1`）。
    pub fn check_update(&self, force: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = if force {
            "/api/update/check?force=1"
        } else {
            "/api/update/check?force=0"
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<UpdateCheckResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(15),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::UpdateChecked { force, result: res },
            );
        });
    }

    /// 触发后台下载并校验更新包（`POST /api/update/download`）。
    pub fn start_update_download(&self, version: String, asset_kind: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "version": version,
                "assetKind": asset_kind,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<UpdateDownloadStatus>(
                &cfg,
                Method::POST,
                "/api/update/download",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::UpdateDownloadStarted(res));
        });
    }

    /// 轮询下载进度与 SHA256 校验状态（`GET /api/update/download-status`）。
    pub fn fetch_update_download_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<UpdateDownloadStatus>(
                &cfg,
                Method::GET,
                "/api/update/download-status",
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::UpdateDownloadStatus(res));
        });
    }

    /// 按指定模式应用已下载更新（`POST /api/update/apply`：`in_place` | `open_folder` | `launch_setup`）。
    pub fn apply_update(&self, mode: String, version: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "mode": mode,
                "version": version,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<UpdateApplyResponse>(
                &cfg,
                Method::POST,
                "/api/update/apply",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::UpdateApplied(res));
        });
    }

    // ── 12b. v4.3.2 Wave 11 双轨更新检测中心 (/api/update/prefs, /api/update/check, /api/update/dismiss) ──

    /// 拉取持久化双轨更新偏好（`GET /api/update/prefs`）。
    pub fn fetch_dual_update_prefs(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<PrefsEnvelope>(
                &cfg,
                Method::GET,
                "/api/update/prefs",
                None,
                Duration::from_secs(8),
            )
            .await
            .and_then(|env| {
                if env.ok {
                    Ok(env.prefs.unwrap_or_default())
                } else {
                    Err(env
                        .error
                        .unwrap_or_else(|| "读取更新偏好失败".to_string()))
                }
            });
            send_ext(&tx_ext, &repaint, ApiExtEvent::DualUpdatePrefsLoaded(res));
        });
    }

    /// 原子保存双轨更新偏好（`POST /api/update/prefs`）。
    pub fn save_dual_update_prefs(&self, prefs: crate::updater_ui::DualChannelUpdatePrefs) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "channel": prefs.channel,
                "enablePreviewUpdates": prefs.enable_preview_updates,
                "autoCheckOnStartup": prefs.auto_check_on_startup,
                "dismissedVersion": prefs.dismissed_version,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<PrefsEnvelope>(
                &cfg,
                Method::POST,
                "/api/update/prefs",
                Some(body),
                Duration::from_secs(10),
            )
            .await
            .and_then(|env| {
                if env.ok {
                    Ok(env.prefs.unwrap_or_default())
                } else {
                    Err(env
                        .error
                        .unwrap_or_else(|| "保存更新偏好失败".to_string()))
                }
            });
            send_ext(&tx_ext, &repaint, ApiExtEvent::DualUpdatePrefsSaved(res));
        });
    }

    /// 调用双轨更新检测（`GET /api/update/check?force=0|1`）。
    pub fn check_dual_channel_update(&self, force: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = if force {
            "/api/update/check?force=1"
        } else {
            "/api/update/check?force=0"
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<crate::updater_ui::DualChannelUpdateCheck>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(15),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::DualUpdateChecked { force, result: res },
            );
        });
    }

    /// 忽略指定更新版本或恢复提醒（`POST /api/update/dismiss`）。
    pub fn dismiss_dual_update_version(&self, version: Option<String>) {
        #[derive(Debug, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct DismissEnvelope {
            #[serde(default)]
            ok: bool,
            #[serde(default)]
            dismissed_version: Option<String>,
            #[serde(default)]
            error: Option<String>,
        }

        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let payload = match version {
                Some(v) => json!({ "version": v }),
                None => json!({ "clear": true, "version": Value::Null }),
            };
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DismissEnvelope>(
                &cfg,
                Method::POST,
                "/api/update/dismiss",
                Some(body),
                Duration::from_secs(10),
            )
            .await
            .and_then(|env| {
                if env.ok {
                    Ok(env.dismissed_version)
                } else {
                    Err(env
                        .error
                        .unwrap_or_else(|| "更新版本忽略状态失败".to_string()))
                }
            });
            send_ext(&tx_ext, &repaint, ApiExtEvent::DualUpdateDismissed(res));
        });
    }

    // ── 13. v2.5 提案 C：上下文肺活量与一键优雅换气 (/api/context/*) ──

    /// 拉取当前会话的上下文肺活量与三档水位（`GET /api/context/vitals?session=<id>`）。
    pub fn fetch_context_vitals(&self, session_id: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(sid) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("session", sid.trim())
                        .finish();
                    format!("/api/context/vitals?{qs}")
                }
                None => "/api/context/vitals".to_string(),
            };
            let res = request_json_lenient::<ContextVitalsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(5),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ContextVitals(res));
        });
    }

    /// 触发一键优雅换气压缩（`POST /api/context/huanqi`）。
    pub fn trigger_context_huanqi(&self, session_id: String, force: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "force": force,
                "reason": "desktop-vitals-bar",
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ContextHuanqiResponse>(
                &cfg,
                Method::POST,
                "/api/context/huanqi",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ContextHuanqi(res));
        });
    }

    /// Wave 9：输入框意图预测 (Beta) (`POST /api/composer/predict`，6s 超时，带 `req_id` 去重防过期)。
    pub fn predict_composer_intent(
        &self,
        req_id: u64,
        session_id: String,
        workspace_hint: String,
        provider: String,
        model: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "sessionId": session_id,
                "workspaceHint": workspace_hint,
                "provider": provider,
                "model": model,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ComposerPredictResponse>(
                &cfg,
                Method::POST,
                "/api/composer/predict",
                Some(body),
                Duration::from_secs(6),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ComposerPredicted {
                    req_id,
                    session_id,
                    result: res,
                },
            );
        });
    }

    /// Wave 9：输入框提示词增强 (Beta) (`POST /api/composer/enhance`，18s 超时，带 `req_id` 防过期)。
    pub fn enhance_composer_prompt(
        &self,
        req_id: u64,
        text: String,
        session_id: String,
        workspace_hint: String,
        provider: String,
        model: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "text": text,
                "sessionId": session_id,
                "workspaceHint": workspace_hint,
                "provider": provider,
                "model": model,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ComposerEnhanceResponse>(
                &cfg,
                Method::POST,
                "/api/composer/enhance",
                Some(body),
                Duration::from_secs(18),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::ComposerEnhanced { req_id, result: res },
            );
        });
    }

    // ── 14. Wave 4 · 主题工坊打包 / 导入 / 社区 PR 投稿 / 活体 MicroRig 校验 ──

    /// 按任意主题 ID（含社区自制主题）激活远端主题（`POST /api/themes/active`，使用稀疏覆盖避免把默认值显式化）。
    #[allow(dead_code)]
    pub fn set_active_theme_remote_by_id(
        &self,
        theme_id: String,
        overrides: &crate::theme::ThemeOverrides,
    ) {
        self.set_active_theme_remote_with_options(
            theme_id,
            ThemeOverridesRemoteDto::from_local_sparse(overrides),
            None,
        );
    }

    /// 一键打包 `.soultheme` 单文件（`POST /api/themes/package`）。
    pub fn package_theme(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemePackageResponse>(
                &cfg,
                Method::POST,
                "/api/themes/package",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemePackaged(res));
        });
    }

    /// 导入 `.soultheme` 或主题 manifest JSON（`POST /api/themes/import`）。
    pub fn import_theme(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemeImportResponse>(
                &cfg,
                Method::POST,
                "/api/themes/import",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemeImported(res));
        });
    }

    /// 生成社区 PR 投稿目录与 GitHub PR 提交模板（`POST /api/themes/prepare-pr`）。
    pub fn prepare_theme_pr(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<ThemePreparePrResponse>(
                &cfg,
                Method::POST,
                "/api/themes/prepare-pr",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::ThemePrPrepared(res));
        });
    }

    /// 校验 `.microrig` 活体动作容器（`POST /api/themes/validate-microrig`）。
    pub fn validate_microrig(&self, file_path: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "filePath": file_path }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<MicroRigValidateResponse>(
                &cfg,
                Method::POST,
                "/api/themes/validate-microrig",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::MicroRigValidated(res));
        });
    }

    /// 删除用户自定义主题（`DELETE /api/themes/:id`）。
    pub fn delete_theme(&self, id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/themes/{}", encode_segment(&id));
            let res = request_json_lenient::<ThemeDeleteResponse>(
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
                ApiExtEvent::ThemeDeleted { id, result: res },
            );
        });
    }

    // ── 16. v3.0 ECHO 统一神经总线观测台与 Darwin 实验室 (/api/echo/kernel/*, /api/echo/darwin/*) ──

    pub fn fetch_echo_v3_observatory(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let st = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let tr = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/traces?limit=20",
                None,
                Duration::from_secs(6),
            )
            .await;
            let fit = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/kernel/fitness?limit=30",
                None,
                Duration::from_secs(6),
            )
            .await;
            let dar = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/darwin/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let bundle = match (st, tr, fit, dar) {
                (Ok(s), t, f, d) => Ok(json!({
                    "status": s,
                    "traces": t.unwrap_or_else(|_| json!({ "traces": [] })),
                    "fitness": f.unwrap_or_else(|_| json!({ "l0Reflex": [], "l2Dormant": [] })),
                    "darwin": d.unwrap_or_else(|_| json!({ "generation": 0 })),
                })),
                (Err(e), _, _, _) => Err(e),
            };
            let _ = tx.send(ApiEvent::EchoV3ObservatorySnapshot(bundle));
            notify_repaint(&repaint);
        });
    }

    pub fn pulse_review(&self, command: Option<Value>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let method = if command.is_some() { Method::POST } else { Method::GET };
            let body = command.map(|v| v.to_string().into_bytes());
            let event = request_json_lenient::<Value>(
                &cfg, method, "/api/echo/pulse-review", body, Duration::from_secs(7),
            ).await;
            let _ = tx.send(ApiEvent::PulseReview(event));
            notify_repaint(&repaint);
        });
    }

    pub fn run_echo_v3_recall(&self, query: String, stage: String, evidence_route:String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "query": query,
                "stage": stage,
                "evidenceRoute": evidence_route,
                "limit": 5,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/echo/kernel/recall",
                Some(body),
                Duration::from_secs(if stage=="L2" {60} else {16}),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Recall(res));
            notify_repaint(&repaint);
        });
    }

    pub fn confirm_echo_v3_fitness_action(&self, id: String, action: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({ "id": id, "action": action,"verifiedHumanAction":true }))
                .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                "/api/echo/kernel/fitness/action",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Action(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v3_darwin_action(&self, endpoint: &'static str, payload: serde_json::Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::POST,
                endpoint,
                Some(body),
                Duration::from_secs(45),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV3Action(res));
            notify_repaint(&repaint);
        });
    }

    // ── 16b. v3.1 ECHO 脏库可逆自净、条件级负路由与元认知盲区地图 (/api/echo/v31/*) ──

    pub fn fetch_echo_v31_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoV31OverviewResponse>(
                &cfg,
                Method::GET,
                "/api/echo/v31/overview",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31Overview(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v31_hygiene_scan(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = b"{}".to_vec();
            let res = request_json_lenient::<EchoV31HygieneScanResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/scan",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygieneScan(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v31_hygiene_purify(&self, dry_run: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "dryRun": dry_run,
                "limit": 500,
                "verifiedHumanAction": true,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31HygienePurifyResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/purify",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygienePurify(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v31_hygiene_restore_all(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "all": true })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31HygieneRestoreResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/hygiene/restore",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31HygieneRestore(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v31_set_condition(
        &self,
        mo_id: i64,
        not_applicable_when: Vec<String>,
        applicable_when: Vec<String>,
        note: String,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "moId": mo_id,
                "notApplicableWhen": not_applicable_when,
                "applicableWhen": applicable_when,
                "note": note,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31SetConditionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/conditions",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31SetCondition(res));
            notify_repaint(&repaint);
        });
    }

    pub fn echo_v31_resolve_blindspot(&self, topic: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "topic": topic })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoV31ResolveBlindspotResponse>(
                &cfg,
                Method::POST,
                "/api/echo/v31/blindspots/resolve",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoV31ResolveBlindspot { topic, result: res });
            notify_repaint(&repaint);
        });
    }

    // ── 16c. v3.1.1 高配可选向量底座升级 (/api/echo/embedder/*) ──

    /// 拉取当前向量底座双档状态、覆盖率、下载进度与后台建窗任务（`GET /api/echo/embedder/status`）。
    pub fn fetch_echo_embedder_status(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<EchoEmbedderStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/embedder/status",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderStatus(res));
            notify_repaint(&repaint);
        });
    }

    /// 触发高配向量底座按需下载安装（`POST /api/echo/embedder/install`）。
    pub fn echo_embedder_install(&self, tier: String, use_mirror: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": tier,
                "useMirror": use_mirror,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/install",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderInstall {
                tier,
                use_mirror,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 切换活跃向量底座（双 `model_key` 零覆盖共存，`POST /api/echo/embedder/activate`）。
    pub fn echo_embedder_activate(&self, tier: String, start_build: Option<bool>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("tier".to_string(), json!(tier));
            if let Some(sb) = start_build {
                obj.insert("startBuild".to_string(), json!(sb));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/activate",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderActivate { tier, result: res });
            notify_repaint(&repaint);
        });
    }

    /// 配置硬件自适应 ECHO-Qwen3-Elastic 向量档位与 Matryoshka 维度（`POST /api/echo/embedder/activate`）。
    pub fn echo_embedder_configure_elastic(&self, subtier: String, dimension: u32) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": "echo-qwen3-elastic",
                "elasticSubtier": subtier,
                "dimension": dimension,
                "configureOnly": false,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/activate",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderActivate {
                tier: format!("echo-qwen3-elastic:{subtier}({dimension}d)"),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 触发指定向量底座的后台增量建窗（`POST /api/echo/embedder/build-windows`）。
    pub fn echo_embedder_build_windows(&self, tier: String, max_words: Option<u64>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("tier".to_string(), json!(tier));
            if let Some(mw) = max_words {
                obj.insert("maxWords".to_string(), json!(mw));
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoEmbedderActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/embedder/build-windows",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoEmbedderBuildWindows { tier, result: res });
            notify_repaint(&repaint);
        });
    }

    // ── 16d. v4.2.0-preview ECHO Isotropy 软白化 + GeneVault 离线进化事务仓 ──

    /// 聚合拉取 `/api/echo/isotropy/status`、`/api/echo/vault/status` 与 `/api/echo/vault/history`（并兼容 `/api/echo/vault/versions`）。
    pub fn fetch_echo_v4_governance(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let iso = request_json_lenient::<EchoIsotropyStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/isotropy/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let vst = request_json_lenient::<EchoVaultStatusResponse>(
                &cfg,
                Method::GET,
                "/api/echo/vault/status",
                None,
                Duration::from_secs(6),
            )
            .await;
            let vhist = fetch_echo_vault_history_with_404_fallback(&cfg).await;

            let mut bundle = EchoV4GovernanceBundle::default();
            match iso {
                Ok(v) => bundle.isotropy = Some(v),
                Err(e) => bundle.errors.push(format!("Isotropy: {e}")),
            }
            match vst {
                Ok(v) => bundle.vault_status = Some(v),
                Err(e) => bundle.errors.push(format!("GeneVault 状态: {e}")),
            }
            match vhist {
                Ok(v) => bundle.vault_history = Some(v),
                Err(e) => bundle.errors.push(format!("GeneVault 历史: {e}")),
            }

            let res = if bundle.isotropy.is_none()
                && bundle.vault_status.is_none()
                && bundle.vault_history.is_none()
            {
                Err(bundle.errors.join("; "))
            } else {
                Ok(bundle)
            };
            let _ = tx.send(ApiEvent::EchoV4Governance(res));
            notify_repaint(&repaint);
        });
    }

    /// 拉取 ECHO 4.5 最近真实回合三段回执（`GET /api/echo/last-turn-receipt`）。
    pub fn fetch_echo_last_turn_receipt(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                "/api/echo/last-turn-receipt",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoLastTurnReceipt(res));
        });
    }

    /// 拉取 ECHO 4.5 话题卡只读投影（`GET /api/echo/topic-card`）。
    pub fn fetch_echo_topic_card(&self, topic: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let path = match topic.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(q) => format!("/api/echo/topic-card?topic={}", encode_segment(q)),
                None => "/api/echo/topic-card".to_string(),
            };
            let res = request_json_lenient::<serde_json::Value>(
                &cfg,
                Method::GET,
                &path,
                None,
                Duration::from_secs(6),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::EchoTopicCard(res));
        });
    }

    /// 执行 GeneVault 授权回滚（`POST /api/echo/vault/rollback`，携带 CAS `expectedActiveEpoch` 与人工确认标记）。
    pub fn rollback_echo_vault(&self, version_id: String, expected_active_epoch: u64) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "targetVersionId": version_id,
                "expectedActiveEpoch": expected_active_epoch.max(1),
                "confirmed": true,
                "verifiedHumanAction": true,
                "revokeCurrent": true,
                "actor": "desktop-operator",
                "reason": "desktop_observatory_rollback",
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<EchoVaultRollbackResponse>(
                &cfg,
                Method::POST,
                "/api/echo/vault/rollback",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::EchoVaultRollback {
                version_id,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    // ── 16d2. Codex 专家台 v3.0 (/api/team/codex/*) ──

    /// 读取 Codex 专家台总览（`GET /api/team/codex/overview`）。
    pub fn fetch_codex_overview(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexDeckOverviewResponse>(
                &cfg,
                Method::GET,
                "/api/team/codex/overview",
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexOverview(res));
            notify_repaint(&repaint);
        });
    }

    /// 切换 Codex 三池路由模式或清除官方冷却状态（`POST /api/team/codex/pool`）。
    pub fn update_codex_pool(&self, routing_mode: Option<String>, clear_cooldown: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            if let Some(rm) = routing_mode.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("routingMode".to_string(), Value::String(rm.to_string()));
                map.insert("routeMode".to_string(), Value::String(rm.to_string()));
            }
            if clear_cooldown {
                map.insert("clearCooldown".to_string(), Value::Bool(true));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/pool",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            let op = if clear_cooldown && routing_mode.is_none() {
                "pool_clear_cooldown".to_string()
            } else {
                "pool_update".to_string()
            };
            let _ = tx.send(ApiEvent::CodexAction { op, result: res });
            notify_repaint(&repaint);
        });
    }

    /// 派发单个 Codex 专家（`POST /api/team/codex/spawn`）。
    pub fn spawn_codex_agent(&self, payload: Value) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/spawn",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "spawn".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 一键发起红蓝对抗议会（`POST /api/team/codex/council`）。
    pub fn start_codex_council(&self, topic: String, cwd: String, include_researcher: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "topic": topic,
                "cwd": cwd,
                "includeResearcher": include_researcher,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/council",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "council".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 一键启动串联自动接力流水线（`POST /api/team/codex/pipeline`）。
    pub fn start_codex_pipeline(&self, preset: String, goal: String, cwd: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "preset": preset,
                "goal": goal,
                "cwd": cwd,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/pipeline",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "pipeline".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 向指定 Codex 专家追加中文追问/纠偏指令（`POST /api/team/codex/agents/:id/steer`）。
    pub fn steer_codex_agent(&self, agent_id: String, message: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/team/codex/agents/{}/steer", encode_segment(&agent_id));
            let body = serde_json::to_vec(&json!({
                "message": message,
                "text": message,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "steer".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 跨池热切指定 Codex 专家的算力池（`POST /api/team/codex/agents/:id/switch-provider`）。
    pub fn switch_codex_agent_provider(&self, agent_id: String, target_provider: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!(
                "/api/team/codex/agents/{}/switch-provider",
                encode_segment(&agent_id)
            );
            let body = serde_json::to_vec(&json!({
                "provider": target_provider,
                "targetProvider": target_provider,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "switch_provider".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 停止运行中的指定 Codex 专家（`POST /api/team/codex/agents/:id/stop`）。
    pub fn stop_codex_agent(&self, agent_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/team/codex/agents/{}/stop", encode_segment(&agent_id));
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                &ep,
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "stop".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 清理已结束的 Codex 专家记录（`POST /api/team/codex/clear`）。
    pub fn clear_codex_agents(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/clear",
                Some(b"{}".to_vec()),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "clear".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 读取指定 Codex 专家的源码 Diff 摘要或单文件 Diff（`GET /api/team/codex/agents/:id/diff`）。
    pub fn fetch_codex_diff(&self, agent_id: String, file: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let base = format!("/api/team/codex/agents/{}/diff", encode_segment(&agent_id));
            let ep = match file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(f) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("file", f)
                        .finish();
                    format!("{base}?{qs}")
                }
                None => base,
            };
            let res = request_json_lenient::<CodexDiffResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexDiff {
                agent_id,
                file,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 扫描 ~/.codex/sessions/ 近 14 天可打捞历史会话（`GET /api/team/codex/sessions`）。
    pub fn fetch_codex_sessions(&self, query: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = match query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(q) => {
                    let qs = url::form_urlencoded::Serializer::new(String::new())
                        .append_pair("query", q)
                        .finish();
                    format!("/api/team/codex/sessions?{qs}")
                }
                None => "/api/team/codex/sessions".to_string(),
            };
            let res = request_json_lenient::<CodexSessionsResponse>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexSessions(res));
            notify_repaint(&repaint);
        });
    }

    /// 打捞并续跑一条历史 Codex 会话（`POST /api/team/codex/sessions/resume`）。
    pub fn resume_codex_session(
        &self,
        session_id: String,
        prompt: String,
        cwd: String,
        provider: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            map.insert("sessionId".to_string(), Value::String(session_id));
            map.insert("prompt".to_string(), Value::String(prompt));
            if !cwd.trim().is_empty() {
                map.insert("cwd".to_string(), Value::String(cwd));
            }
            if let Some(p) = provider.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "auto") {
                map.insert("provider".to_string(), Value::String(p.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodexActionResponse>(
                &cfg,
                Method::POST,
                "/api/team/codex/sessions/resume",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexAction {
                op: "resume".to_string(),
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 导出 Codex 专家台 Markdown 战报（`GET /api/team/codex/report`）。
    pub fn fetch_codex_report(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<CodexReportResponse>(
                &cfg,
                Method::GET,
                "/api/team/codex/report",
                None,
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::CodexReport(res));
            notify_repaint(&repaint);
        });
    }

    /// 唤起 Soul 本体会话分身加入 Swarm 群聊（`POST /api/team/soul/spawn`，自动携带 `X-Soul-Token`）。
    pub fn spawn_soul_team_member(
        &self,
        title: String,
        member_name: String,
        role: String,
        prompt: String,
        swarm_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            let t = title.trim();
            if !t.is_empty() {
                map.insert("title".to_string(), Value::String(t.to_string()));
            }
            let mn = member_name.trim();
            if !mn.is_empty() {
                map.insert("memberName".to_string(), Value::String(mn.to_string()));
            }
            let r = role.trim();
            if !r.is_empty() {
                map.insert("role".to_string(), Value::String(r.to_string()));
            }
            map.insert("prompt".to_string(), Value::String(prompt));
            if let Some(sid) = swarm_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("swarmId".to_string(), Value::String(sid.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<SoulTeamSpawnResponse>(
                &cfg,
                Method::POST,
                "/api/team/soul/spawn",
                Some(body),
                Duration::from_secs(15),
            )
            .await;
            let _ = tx.send(ApiEvent::SoulTeamSpawned(res));
            notify_repaint(&repaint);
        });
    }

    /// 双引擎并发同时拉起 CLI 侧 + Soul 本体侧专家入同一联合作战群（`POST /api/team/dual-spawn`，自动携带 `X-Soul-Token`）。
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_dual_batch_team(
        &self,
        title: String,
        goal: String,
        cwd: String,
        provider: String,
        cli_count: u64,
        soul_count: u64,
        swarm_id: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut map = serde_json::Map::new();
            let t = title.trim();
            if !t.is_empty() {
                map.insert("title".to_string(), Value::String(t.to_string()));
            }
            map.insert("goal".to_string(), Value::String(goal));
            let c = cwd.trim();
            if !c.is_empty() {
                map.insert("cwd".to_string(), Value::String(c.to_string()));
            }
            let p = provider.trim();
            if !p.is_empty() {
                map.insert("provider".to_string(), Value::String(p.to_string()));
            }
            map.insert("cliCount".to_string(), Value::Number(cli_count.into()));
            map.insert("soulCount".to_string(), Value::Number(soul_count.into()));
            if let Some(sid) = swarm_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                map.insert("swarmId".to_string(), Value::String(sid.to_string()));
            }
            let body = serde_json::to_vec(&Value::Object(map)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<DualBatchSpawnResponse>(
                &cfg,
                Method::POST,
                "/api/team/dual-spawn",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            let _ = tx.send(ApiEvent::DualBatchSpawned(res));
            notify_repaint(&repaint);
        });
    }

    // ── 16e. v4.2.0-preview Harness v4 工程驾驶舱 (/api/coding/*) ──

    /// 聚合拉取 `/api/coding/runs`、`/api/coding/worktrees`、`/api/coding/review/runs` 与 `/api/coding/hooks`。
    pub fn fetch_coding_cockpit(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let runs_res = request_json_lenient::<CodingRunsResponse>(
                &cfg,
                Method::GET,
                "/api/coding/runs?limit=20",
                None,
                Duration::from_secs(6),
            )
            .await;
            let wts_res = request_json_lenient::<CodingWorktreesResponse>(
                &cfg,
                Method::GET,
                "/api/coding/worktrees",
                None,
                Duration::from_secs(6),
            )
            .await;
            let revs_res = request_json_lenient::<CodingReviewRunsResponse>(
                &cfg,
                Method::GET,
                "/api/coding/review/runs?limit=15",
                None,
                Duration::from_secs(6),
            )
            .await;
            let hooks_res = request_json_lenient::<CodingHooksResponse>(
                &cfg,
                Method::GET,
                "/api/coding/hooks",
                None,
                Duration::from_secs(6),
            )
            .await;

            let mut snap = CodingCockpitSnapshot::default();
            let mut any_ok = false;
            match runs_res {
                Ok(r) => {
                    any_ok = true;
                    snap.persistence = r.persistence;
                    snap.runs = r.runs;
                }
                Err(e) => snap.errors.push(format!("runs: {e}")),
            }
            match wts_res {
                Ok(w) => {
                    any_ok = true;
                    snap.worktrees = w.worktrees;
                }
                Err(e) => snap.errors.push(format!("worktrees: {e}")),
            }
            match revs_res {
                Ok(rv) => {
                    any_ok = true;
                    snap.review_runs = rv.runs;
                }
                Err(e) => snap.errors.push(format!("reviews: {e}")),
            }
            match hooks_res {
                Ok(hk) => {
                    any_ok = true;
                    snap.hooks = hk.hooks;
                }
                Err(e) => snap.errors.push(format!("hooks: {e}")),
            }

            let out = if any_ok {
                Ok(snap)
            } else {
                Err(snap.errors.join("; "))
            };
            send_ext(&tx_ext, &repaint, ApiExtEvent::CodingCockpit(out));
        });
    }

    /// 控制工程任务状态流转（`POST /api/coding/runs/:id/{pause|resume|abort}`）。
    pub fn coding_run_action(&self, run_id: String, action: &'static str) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = format!("/api/coding/runs/{}/{}", encode_segment(&run_id), action);
            let res = request_json_lenient::<CodingRunActionResponse>(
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
                ApiExtEvent::CodingRunAction {
                    run_id,
                    action: action.to_string(),
                    result: res,
                },
            );
        });
    }

    /// 触发独立代码审阅引擎（`POST /api/coding/review/trigger`）。
    pub fn coding_trigger_review(&self, target_ref: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "trigger": "manual",
                "targetRef": target_ref.unwrap_or_else(|| "HEAD".to_string()),
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodingReviewTriggerResponse>(
                &cfg,
                Method::POST,
                "/api/coding/review/trigger",
                Some(body),
                Duration::from_secs(30),
            )
            .await;
            send_ext(&tx_ext, &repaint, ApiExtEvent::CodingReviewTriggered(res));
        });
    }

    /// 真实受控测试指定项目钩子（`POST /api/coding/hooks/test`，返回真实 `durationMs` 与 `checkedFiles`）。
    pub fn coding_test_hook(&self, hook_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx_ext = self.tx_ext.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "id": hook_id })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<CodingHookTestResponse>(
                &cfg,
                Method::POST,
                "/api/coding/hooks/test",
                Some(body),
                Duration::from_secs(20),
            )
            .await;
            send_ext(
                &tx_ext,
                &repaint,
                ApiExtEvent::CodingHookTested {
                    hook_id,
                    result: res,
                },
            );
        });
    }

    // ── 15. P1 硬件感知记忆精排推荐与按需安装 (/api/echo/reranker/*) ──

    /// 拉取本机硬件画像、精排三档推荐、已安装态与下载进度（`GET /api/echo/reranker/status`）。
    pub fn fetch_reranker_status(&self, force_refresh: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let ep = if force_refresh {
            "/api/echo/reranker/status?refresh=1"
        } else {
            "/api/echo/reranker/status"
        };
        self.rt.spawn(async move {
            let res = request_json_lenient::<RerankerStatusResponse>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerStatus {
                force_refresh,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 触发受控白名单按需下载指定精排档位（`POST /api/echo/reranker/install`）。
    pub fn install_reranker(&self, tier: String, use_mirror: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "tier": tier,
                "useMirror": use_mirror,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/install",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerInstall {
                tier,
                use_mirror,
                result: res,
            });
            notify_repaint(&repaint);
        });
    }

    /// 取消进行中的精排模型按需下载并清理临时文件（`POST /api/echo/reranker/cancel`）。
    pub fn cancel_reranker(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/cancel",
                Some(b"{}".to_vec()),
                Duration::from_secs(8),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerCancel(res));
            notify_repaint(&repaint);
        });
    }

    /// 安全卸载指定档位的本机精排模型目录（`POST /api/echo/reranker/uninstall`）。
    pub fn uninstall_reranker(&self, tier: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body =
                serde_json::to_vec(&json!({ "tier": tier })).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<RerankerActionResponse>(
                &cfg,
                Method::POST,
                "/api/echo/reranker/uninstall",
                Some(body),
                Duration::from_secs(10),
            )
            .await;
            let _ = tx.send(ApiEvent::RerankerUninstall { tier, result: res });
            notify_repaint(&repaint);
        });
    }

    // ── Wave C1: Soul VM / Harness Projects / GeneVault Proposals / Federation Extra ──

    /// 刷新 Soul VM 宿主机环境与实例清单（`GET /api/vms/env` + `GET /api/vms`）。
    pub fn vm_refresh(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vm.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let env = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/vms/env",
                None,
                Duration::from_secs(8),
            )
            .await;
            let list = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/vms",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(&tx, &repaint, VmEvent::Refreshed { env, list });
        });
    }

    /// 静默轮询 QEMU 引擎下载/安装进度（`GET /api/vms/engine/progress`）。
    pub fn vm_poll_progress(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vm.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/vms/engine/progress",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_typed(&tx, &repaint, VmEvent::Progress(res));
        });
    }

    /// 执行 Soul VM 统一受控读写动作（覆盖全部 `/api/vms/*` 控制面，自动注入 `X-Soul-Token` 并校验 HTTP 状态码）。
    pub fn vm_action(&self, method: Method, path: String, body: Option<Value>, label: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vm.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let bytes = body.map(|b| serde_json::to_vec(&b).unwrap_or_else(|_| b"{}".to_vec()));
            let result = request_json_lenient::<Value>(
                &cfg,
                method,
                &path,
                bytes,
                Duration::from_secs(15),
            )
            .await;
            send_typed(&tx, &repaint, VmEvent::Action { label, result });
        });
    }

    /// 拉取 Soul VM 实时 PNG 帧（`GET /api/vms/:id/screen.png`，严格校验 2xx 状态码，并在 Tokio `spawn_blocking` 线程池中完成图像解码）。
    pub fn vm_fetch_screen(&self, vm_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vm.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        let screen_gen_ref = Arc::clone(&self.vm_screen_gen);
        let req_gen = screen_gen_ref.fetch_add(1, Ordering::AcqRel) + 1;
        self.rt.spawn(async move {
            let ep = format!("/api/vms/{}/screen.png", encode_segment(&vm_id));
            let result = match http_request(&cfg, Method::GET, &ep, None, Duration::from_secs(5))
                .await
            {
                Ok((status, body)) if status.is_success() => {
                    if req_gen != screen_gen_ref.load(Ordering::Acquire) {
                        return;
                    }
                    let raw = body.to_vec();
                    let gen_check = Arc::clone(&screen_gen_ref);
                    match tokio::task::spawn_blocking(move || {
                        if req_gen != gen_check.load(Ordering::Acquire) {
                            return None;
                        }
                        Some(decode_vm_screen_bytes_safe(&raw))
                    })
                    .await
                    {
                        Ok(Some(decoded)) => decoded,
                        Ok(None) => return,
                        Err(e) => Err(format!("屏幕帧后台解码任务异常: {e}")),
                    }
                }
                Ok((status, body)) => Err(extract_error_text(status, &body)),
                Err(e) => Err(e),
            };
            if req_gen != screen_gen_ref.load(Ordering::Acquire) {
                return;
            }
            send_typed(&tx, &repaint, VmEvent::ScreenFrame { vm_id, result });
        });
    }

    /// 将 Soul VM 键鼠事件投递到单队列异步节流通道（零每击键 `thread::spawn`）。
    pub fn vm_send_input(&self, path: String, body: Value) {
        let _ = self.vm_input_tx.try_send((path, body));
    }

    /// 后台异步调用本机文件选择框，避免阻塞 egui 主渲染循环。
    pub fn vm_pick_file_async(&self, kind: &'static str, title: String, filter: String) {
        let tx = self.tx_vm.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        std::thread::spawn(move || {
            #[cfg(target_os = "windows")]
            let chosen = {
                use std::os::windows::process::CommandExt;
                let script = format!(
                    "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '{}'; $d.Filter = '{}'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.FileName }}",
                    title.replace('\'', "''"),
                    filter.replace('\'', "''"),
                );
                let mut cmd = std::process::Command::new("powershell.exe");
                cmd.args([
                    "-NoProfile",
                    "-STA",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &script,
                ]);
                cmd.creation_flags(0x08000000);
                cmd.output()
                    .ok()
                    .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
            };
            #[cfg(not(target_os = "windows"))]
            let chosen: Option<String> = {
                let _ = (title, filter);
                None
            };
            if let Some(path) = chosen {
                send_typed(&tx, &repaint, VmEvent::PickedFile { kind, path });
            }
        });
    }

    /// 拉取 Harness Projects 项目执行账本（`GET /api/harness/projects[?inspect=1]`）。
    pub fn fetch_harness_projects(&self, inspect: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_harness_projects.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let ep = if inspect {
                "/api/harness/projects?inspect=1"
            } else {
                "/api/harness/projects"
            };
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(&tx, &repaint, HarnessProjectsEvent::List(res));
        });
    }

    /// 拉取指定 Harness 项目详情与最近事件时间线（`GET /api/harness/projects?projectId=...&events=1`）。
    pub fn fetch_harness_project_detail(&self, project_id: String, include_events: bool) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_harness_projects.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let qs = {
                let mut ser = url::form_urlencoded::Serializer::new(String::new());
                ser.append_pair("projectId", project_id.trim());
                if include_events {
                    ser.append_pair("events", "1");
                }
                ser.finish()
            };
            let ep = format!("/api/harness/projects?{qs}");
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                &ep,
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                HarnessProjectsEvent::Detail {
                    project_id,
                    result: res,
                },
            );
        });
    }

    /// 拉取 Computer Use 待审批请求清单（`GET /api/harness/computer-use/approvals`）。
    #[allow(dead_code)]
    pub fn fetch_harness_computer_use_approvals(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_harness_projects.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/harness/computer-use/approvals",
                None,
                Duration::from_secs(6),
            )
            .await;
            send_typed(&tx, &repaint, HarnessProjectsEvent::Approvals(res));
        });
    }

    /// 拉取 ECHO GeneVault 待审候选提案列表（`GET /api/echo/vault/proposals?limit=20`）。
    pub fn fetch_echo_vault_proposals(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vault_proposals.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/echo/vault/proposals?limit=20",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(&tx, &repaint, VaultProposalsEvent::List(res));
        });
    }

    /// 执行 GeneVault 本地人工签认审批（`POST /api/echo/vault/approve`，携带 `verifiedHumanAction=true` 与 CAS `expectedActiveEpoch`）。
    pub fn approve_echo_vault_proposal(
        &self,
        version_id: String,
        expected_active_epoch: u64,
        release_ticket: Option<Value>,
        approval_record: Option<Value>,
        reason: Option<String>,
    ) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_vault_proposals.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let mut obj = serde_json::Map::new();
            obj.insert("versionId".to_string(), json!(version_id));
            obj.insert(
                "expectedActiveEpoch".to_string(),
                json!(expected_active_epoch.max(1)),
            );
            obj.insert("verifiedHumanAction".to_string(), json!(true));
            obj.insert("actor".to_string(), json!("desktop-operator"));
            obj.insert(
                "reason".to_string(),
                json!(reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("desktop_observatory_local_approve")),
            );
            if let Some(t) = release_ticket {
                obj.insert("releaseTicket".to_string(), t);
            }
            if let Some(r) = approval_record {
                obj.insert("approvalRecord".to_string(), r);
            }
            let body = serde_json::to_vec(&Value::Object(obj)).unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/echo/vault/approve",
                Some(body),
                Duration::from_secs(12),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                VaultProposalsEvent::Approved {
                    version_id,
                    result: res,
                },
            );
        });
    }

    /// 签收联邦收件箱消息为已读已处理（`POST /api/federation/ack`）。
    pub fn ack_federation_message(&self, peer_id: String, message_id: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_fed_extra.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "peerId": peer_id,
                "messageId": message_id,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/federation/ack",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                FederationExtraEvent::Acked {
                    message_id,
                    result: res,
                },
            );
        });
    }

    /// 快捷回复联邦收件箱消息并自动路由回源平台（`POST /api/federation/reply`）。
    pub fn reply_federation_message(&self, message_id: String, from_peer: String, body_text: String) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_fed_extra.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "messageId": message_id,
                "fromPeer": from_peer,
                "body": body_text,
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/federation/reply",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                FederationExtraEvent::Replied {
                    message_id,
                    result: res,
                },
            );
        });
    }

    /// 拉取跨宿主联邦协调作业列表（`GET /api/federation/jobs`）。
    pub fn fetch_federation_jobs(&self) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_fed_extra.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::GET,
                "/api/federation/jobs",
                None,
                Duration::from_secs(8),
            )
            .await;
            send_typed(&tx, &repaint, FederationExtraEvent::Jobs(res));
        });
    }

    /// 切换跨宿主联邦协调紧急暂停/恢复状态（`POST /api/federation/coordination/pause`）。
    pub fn pause_federation_coordination(&self, paused: bool, reason: Option<String>) {
        let cfg = Arc::clone(&self.cfg);
        let tx = self.tx_fed_extra.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.rt.spawn(async move {
            let body = serde_json::to_vec(&json!({
                "paused": paused,
                "action": if paused { "pause" } else { "resume" },
                "reason": reason.as_deref().unwrap_or(if paused { "desktop_manual_pause" } else { "desktop_manual_resume" }),
            }))
            .unwrap_or_else(|_| b"{}".to_vec());
            let res = request_json_lenient::<Value>(
                &cfg,
                Method::POST,
                "/api/federation/coordination/pause",
                Some(body),
                Duration::from_secs(8),
            )
            .await;
            send_typed(
                &tx,
                &repaint,
                FederationExtraEvent::PauseToggled { paused, result: res },
            );
        });
    }
}

/// 构造 `POST /api/themes/store/install` 请求体，并透传商店目录项附带的 `manifestUrl`（兼容 `manifest_url`）。
pub(crate) fn build_store_install_payload(id: &str, raw_manifest: Option<Value>) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("id".into(), json!(id));
    if let Some(m) = raw_manifest {
        let manifest_url = m
            .get("manifestUrl")
            .or_else(|| m.get("manifest_url"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(u) = manifest_url {
            obj.insert("manifestUrl".into(), json!(u));
        }
        obj.insert("manifest".into(), m);
    }
    Value::Object(obj)
}

/// 构造 `POST /api/themes/store/external-asset` 请求体：
/// - 若 `url` 为 `asset://<key>` 伪协议，提取真实 `assetKey` 且**绝不**发送 `downloadUrl`（防后端 400 `DISALLOWED_URL`）；
/// - **仅当** `url` 以 `https://` 开头时才写入 `downloadUrl`。
pub(crate) fn build_theme_external_asset_payload(theme_id: &str, url: &str) -> Value {
    let trimmed = url.trim();
    let mut asset_key = "wallpapers4k".to_string();
    let mut download_url: Option<&str> = None;

    if let Some(rest) = trimmed.strip_prefix("asset://") {
        let key = rest.trim().trim_matches('/');
        if !key.is_empty()
            && key.len() <= 64
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        {
            asset_key = key.to_string();
        }
    } else if trimmed.starts_with("https://") {
        download_url = Some(trimmed);
    }

    let mut obj = serde_json::Map::new();
    obj.insert("themeId".into(), json!(theme_id));
    obj.insert("assetKey".into(), json!(asset_key));
    if let Some(u) = download_url {
        obj.insert("downloadUrl".into(), json!(u));
    }
    Value::Object(obj)
}

#[allow(dead_code)]
fn coalesce_adjacent_turn_deltas(events: Vec<ApiExtEvent>) -> Vec<ApiExtEvent> {
    let mut coalesced: Vec<ApiExtEvent> = Vec::with_capacity(events.len());
    for event in events {
        if let Some(previous) = coalesced.last_mut() {
            match merge_adjacent_turn_deltas(previous, event) {
                Ok(()) => continue,
                Err(event) => coalesced.push(event),
            }
        } else {
            coalesced.push(event);
        }
    }
    coalesced
}

fn merge_adjacent_turn_deltas(
    previous: &mut ApiExtEvent,
    next: ApiExtEvent,
) -> Result<(), ApiExtEvent> {
    match (previous, next) {
        (
            ApiExtEvent::TurnStream(TurnStreamEvent::Delta {
                delta_type: previous_type,
                delta: previous_delta,
            }),
            ApiExtEvent::TurnStream(TurnStreamEvent::Delta {
                delta_type: next_type,
                delta: next_delta,
            }),
        ) if *previous_type == next_type => {
            previous_delta.push_str(&next_delta);
            Ok(())
        }
        (
            ApiExtEvent::TurnStreamSession {
                session_id: previous_session,
                event: TurnStreamEvent::Delta {
                    delta_type: previous_type,
                    delta: previous_delta,
                },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: next_session,
                event: TurnStreamEvent::Delta {
                    delta_type: next_type,
                    delta: next_delta,
                },
            },
        ) if *previous_session == next_session && *previous_type == next_type => {
            previous_delta.push_str(&next_delta);
            Ok(())
        }
        (_, event) => Err(event),
    }
}

fn notify_repaint(repaint_ctx: &Arc<ApiRepaintSignal>) {
    if repaint_ctx.pending.swap(true, Ordering::AcqRel) {
        return;
    }
    match repaint_ctx.context.lock() {
        Ok(guard) => {
            if let Some(ctx) = guard.as_ref() {
                if !crate::frame_scheduler::request_repaint_if_visible(ctx) {
                    repaint_ctx.pending.store(false, Ordering::Release);
                }
            } else {
                repaint_ctx.pending.store(false, Ordering::Release);
            }
        }
        Err(error) => {
            repaint_ctx.pending.store(false, Ordering::Release);
            eprintln!("无法请求异步 API 事件重绘: {error}");
        }
    }
}

#[allow(dead_code)]
fn send_ext(
    tx_ext: &Sender<ApiExtEvent>,
    repaint_ctx: &Arc<ApiRepaintSignal>,
    ev: ApiExtEvent,
) {
    repaint_ctx.queued_ext.fetch_add(1, Ordering::AcqRel);
    if let Err(error) = tx_ext.send(ev) {
        repaint_ctx.queued_ext.fetch_sub(1, Ordering::AcqRel);
        eprintln!("异步 API 扩展事件未能入队: {error}");
        return;
    }
    notify_repaint(repaint_ctx);
}

fn send_ext_if_changed(
    tx_ext: &Sender<ApiExtEvent>,
    repaint_ctx: &Arc<ApiRepaintSignal>,
    event: ApiExtEvent,
    fingerprint: u64,
    last_fingerprint: &Mutex<Option<u64>>,
) {
    let changed = match last_fingerprint.lock() {
        Ok(mut previous) => {
            if *previous == Some(fingerprint) {
                false
            } else {
                *previous = Some(fingerprint);
                true
            }
        }
        Err(error) => {
            eprintln!("扩展状态指纹锁已损坏，按状态变化处理: {error}");
            *error.into_inner() = Some(fingerprint);
            true
        }
    };
    if changed {
        send_ext(tx_ext, repaint_ctx, event);
    }
}

/// 字节级增量 SSE 事件块解析器：
/// - 维护原始字节缓冲，仅按 `\n\n` 或 `\r\n\r\n` 切分完整事件块，彻底避免多字节中文 UTF-8 跨 TCP 分包乱码；
/// - 支持多行 `data:` 拼接、忽略 `: comment` 心跳行与 `data: [DONE]`。
#[allow(dead_code)]
pub struct SseStreamParser {
    buf: Vec<u8>,
    scan_from: usize,
}

#[allow(dead_code)]
impl SseStreamParser {
    const MAX_PENDING_BYTES: usize = 8 * 1024 * 1024;

    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(4096),
            scan_from: 0,
        }
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<TurnStreamEvent> {
        let mut out = Vec::new();
        if chunk.is_empty() {
            return out;
        }
        self.buf.extend_from_slice(chunk);

        let mut scan = self.scan_from.saturating_sub(3).min(self.buf.len());
        let mut frame_start = 0usize;
        while let Some((split_at, delim_len)) = find_sse_block_boundary_from(&self.buf, scan) {
            if let Some(slice) = self.buf.get(frame_start..split_at) {
                if let Some(ev) = parse_sse_block_bytes(slice) {
                    out.push(ev);
                }
            }
            frame_start = split_at.saturating_add(delim_len).min(self.buf.len());
            scan = frame_start;
        }
        if frame_start > 0 {
            let drain_end = frame_start.min(self.buf.len());
            self.buf.drain(..drain_end);
        }
        self.scan_from = self.buf.len().saturating_sub(3);

        if self.buf.len() > Self::MAX_PENDING_BYTES {
            self.buf.clear();
            self.scan_from = 0;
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
            self.scan_from = 0;
            if let Some(ev) = parse_sse_block_bytes(&tail) {
                out.push(ev);
            }
        }
        out
    }
}

#[allow(dead_code)]
fn find_sse_block_boundary_from(buf: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut i = start;
    while i.saturating_add(1) < buf.len() {
        if buf.get(i..i + 2) == Some(b"\n\n") {
            return Some((i, 2));
        }
        if buf.get(i..i + 4) == Some(b"\r\n\r\n") {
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
    repaint_ctx: &Arc<ApiRepaintSignal>,
    req: TurnRequest,
) {
    let session_id = req.session_id.clone();
    let max_steps = req.max_steps;
    let emit_ev = |ev: TurnStreamEvent| {
        let sid = ev
            .session_id()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| session_id.clone());
        send_ext(
            tx_ext,
            repaint_ctx,
            ApiExtEvent::TurnStreamSession {
                session_id: sid,
                event: ev,
            },
        );
    };
    let emit_fail = |msg: String| {
        emit_ev(TurnStreamEvent::Error { message: msg });
        emit_ev(TurnStreamEvent::End {
            session_id: Some(session_id.clone()),
            steps: None,
            max_steps,
            max_steps_reached: false,
            can_continue: false,
            aborted: false,
            loop_guard_triggered: false,
        });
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
    if let Some(m) = req
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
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
    let payload = serde_json::to_vec(&Value::Object(payload_obj)).unwrap_or_default();

    let open_sse = |token_opt: Option<String>| {
        let connect_addr = connect_addr.clone();
        let host_header = host_header.clone();
        let payload = payload.clone();
        async move {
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

            if let Some(tok) = &token_opt {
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
        }
    };

    let first_tok = cfg.ensure_token();
    let mut resp = match tokio::time::timeout(Duration::from_secs(20), open_sse(first_tok.clone())).await {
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

    if resp.status() == StatusCode::UNAUTHORIZED {
        let refreshed_tok = cfg.refresh_token_from_disk();
        if refreshed_tok.is_some() && refreshed_tok != first_tok {
            match tokio::time::timeout(Duration::from_secs(20), open_sse(refreshed_tok)).await {
                Ok(Ok(r)) => resp = r,
                Ok(Err(e)) => {
                    emit_fail(e);
                    return;
                }
                Err(_) => {
                    emit_fail("连接 /api/turn 响应头超时 (20s)".to_string());
                    return;
                }
            }
        }
    }

    let status = resp.status();
    if !status.is_success() {
        let err_bytes =
            match tokio::time::timeout(Duration::from_secs(5), resp.into_body().collect()).await {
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
                        emit_ev(ev);
                    }
                }
            }
            Ok(Some(Err(e))) => {
                emit_ev(TurnStreamEvent::Error {
                    message: format!("SSE 流式帧读取中断: {e}"),
                });
                break;
            }
            Ok(None) => break,
            Err(_) => {
                emit_ev(TurnStreamEvent::Error {
                    message: "SSE 响应流空闲超时 (300s)".to_string(),
                });
                break;
            }
        }
    }

    for ev in parser.finish() {
        if matches!(ev, TurnStreamEvent::End { .. }) {
            saw_end = true;
        }
        emit_ev(ev);
    }

    if !saw_end {
        emit_ev(TurnStreamEvent::End {
            session_id: Some(session_id.clone()),
            steps: None,
            max_steps,
            max_steps_reached: false,
            can_continue: false,
            aborted: false,
            loop_guard_triggered: false,
        });
    }
}

#[allow(dead_code)]
fn parse_lenient_response<T: serde::de::DeserializeOwned>(
    status: StatusCode,
    resp_body: &[u8],
    path_and_query: &str,
) -> Result<T, String> {
    match serde_json::from_slice::<T>(resp_body) {
        Ok(parsed) => {
            if status.is_success() {
                Ok(parsed)
            } else if let Ok(v) = serde_json::from_slice::<Value>(resp_body) {
                let has_structured = v.get("ok").is_some()
                    || v.get("error").is_some()
                    || v.get("errors").is_some()
                    || v.get("code").is_some()
                    || v.get("reason").is_some()
                    || v.get("hint").is_some();
                if has_structured {
                    Ok(parsed)
                } else {
                    Err(extract_error_text(status, resp_body))
                }
            } else {
                Err(extract_error_text(status, resp_body))
            }
        }
        Err(e) => {
            if !status.is_success() {
                Err(extract_error_text(status, resp_body))
            } else {
                Err(format!("JSON 反序列化失败 ({path_and_query}): {e}"))
            }
        }
    }
}

/// 宽容 JSON 请求器：即使服务端返回 400/404/409/503，只要响应体是可反序列化为 `T` 的结构化业务回执就透传 `Ok(T)`，
/// 否则返回 `Err(extract_error_text(...))`；绝不回显任何请求体内容或密钥。
#[allow(dead_code)]
async fn request_json_lenient<T: serde::de::DeserializeOwned>(
    cfg: &ApiClientConfig,
    method: Method,
    path_and_query: &str,
    body: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<T, String> {
    let (status, resp_body) = http_request(cfg, method, path_and_query, body, timeout).await?;
    parse_lenient_response(status, &resp_body, path_and_query)
}

/// 仅在 `/api/echo/vault/history?limit=20` 返回 `HTTP 404` 时才兼容回退 `/api/echo/vault/versions`，
/// 绝不掩盖 401/403/500、超时或网络异常。
async fn fetch_echo_vault_history_with_404_fallback(
    cfg: &ApiClientConfig,
) -> Result<EchoVaultHistoryResponse, String> {
    const PRIMARY: &str = "/api/echo/vault/history?limit=20";
    const LEGACY: &str = "/api/echo/vault/versions";
    match http_request(cfg, Method::GET, PRIMARY, None, Duration::from_secs(6)).await {
        Ok((status, _body)) if status == StatusCode::NOT_FOUND => {
            request_json_lenient::<EchoVaultHistoryResponse>(
                cfg,
                Method::GET,
                LEGACY,
                None,
                Duration::from_secs(6),
            )
            .await
        }
        Ok((status, body)) => parse_lenient_response::<EchoVaultHistoryResponse>(status, &body, PRIMARY),
        Err(e) => Err(e),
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

/// Only local, idempotent catalogue reads use this recovery path. Do not
/// replay a turn, a model switch, or a tool action after a transport failure.
fn catalogue_transport_error(error: &str) -> bool {
    ["请求超时 (", "连接 ", "HTTP 握手失败:", "读取响应体失败:", "请求发送失败:"]
        .iter()
        .any(|prefix| error.starts_with(prefix))
}

async fn read_catalogue<T, Fetch, Fut>(
    request: &AtomicU64,
    mine: u64,
    delays: &[Duration],
    fetch: Fetch,
) -> Option<Result<T, String>>
where
    Fetch: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let current = || request.load(Ordering::Acquire) == mine;
    for pass in 0..=delays.len() {
        if pass != 0 {
            tokio::time::sleep(delays[pass - 1]).await;
        }
        if !current() {
            return None;
        }
        let reply = fetch().await;
        if !current() {
            return None;
        }
        if pass == delays.len()
            || !matches!(&reply, Err(error) if catalogue_transport_error(error))
        {
            return Some(reply);
        }
    }
    None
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
    serde_json::from_slice::<T>(&body)
        .map_err(|e| format!("JSON 反序列化失败 ({path_and_query}): {e}"))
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

// ── 本机回环 HTTP/1.1 Keep-Alive 连接池（消除高频轮询建连抖动与 TIME_WAIT 消耗） ──

struct PooledHttpConn {
    addr: String,
    sender: hyper::client::conn::http1::SendRequest<Full<Bytes>>,
    last_used: Instant,
}

const MAX_POOLED_LOOPBACK_CONNS: usize = 6;
const MAX_CONN_IDLE_SECS: u64 = 25;

fn loopback_conn_pool() -> &'static Mutex<Vec<PooledHttpConn>> {
    static POOL: OnceLock<Mutex<Vec<PooledHttpConn>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(Vec::new()))
}

fn take_pooled_conn(addr: &str) -> Option<hyper::client::conn::http1::SendRequest<Full<Bytes>>> {
    let Ok(mut pool) = loopback_conn_pool().lock() else {
        return None;
    };
    let now = Instant::now();
    pool.retain(|c| {
        now.duration_since(c.last_used).as_secs() < MAX_CONN_IDLE_SECS && !c.sender.is_closed()
    });
    let idx = pool.iter().rposition(|c| c.addr == addr)?;
    if idx < pool.len() {
        Some(pool.swap_remove(idx).sender)
    } else {
        None
    }
}

fn return_pooled_conn(addr: String, sender: hyper::client::conn::http1::SendRequest<Full<Bytes>>) {
    if sender.is_closed() {
        return;
    }
    if let Ok(mut pool) = loopback_conn_pool().lock() {
        if pool.len() >= MAX_POOLED_LOOPBACK_CONNS && !pool.is_empty() {
            pool.remove(0);
        }
        pool.push(PooledHttpConn {
            addr,
            sender,
            last_used: Instant::now(),
        });
    }
}

async fn dial_loopback_http1(
    connect_addr: &str,
    connect_timeout: Duration,
) -> Result<hyper::client::conn::http1::SendRequest<Full<Bytes>>, String> {
    let stream = tokio::time::timeout(connect_timeout, TcpStream::connect(connect_addr))
        .await
        .map_err(|_| {
            format!(
                "连接 {connect_addr} 超时 ({}ms)",
                connect_timeout.as_millis()
            )
        })?
        .map_err(|e| format!("连接 {connect_addr} 失败: {e}"))?;
    let _ = stream.set_nodelay(true);
    let io = TokioIo::new(stream);
    let (sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| format!("HTTP 握手失败: {e}"))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    Ok(sender)
}

async fn http_request_once(
    connect_addr: String,
    host_header: String,
    method_ref: Method,
    uri_str: String,
    payload_bytes: Bytes,
    token_opt: Option<String>,
    timeout: Duration,
) -> Result<(StatusCode, Vec<u8>), String> {
    let path_for_err = uri_str.clone();
    let fut = async move {
        let connect_timeout = timeout.min(Duration::from_millis(2500));
        let build_req = || -> Result<Request<Full<Bytes>>, String> {
            let mut builder = Request::builder()
                .method(method_ref.clone())
                .uri(uri_str.as_str())
                .header("Host", host_header.as_str())
                .header("Accept", "application/json")
                .header("Connection", "keep-alive");

            if !payload_bytes.is_empty() {
                builder = builder.header("Content-Type", "application/json; charset=utf-8");
            }
            if let Some(tok) = &token_opt {
                if !tok.is_empty() {
                    builder = builder.header("X-Soul-Token", tok.as_str());
                }
            }
            builder
                .body(Full::new(payload_bytes.clone()))
                .map_err(|e| format!("构造请求失败: {e}"))
        };

        // 优先尝试复用空闲 Keep-Alive 连接；若复用连接恰好被服务端关闭，透明新建连接重试 1 次。
        let mut sender = match take_pooled_conn(&connect_addr) {
            Some(mut pooled) => {
                if pooled.ready().await.is_ok() {
                    let req = build_req()?;
                    match pooled.send_request(req).await {
                        Ok(resp) => {
                            let keep_alive = resp
                                .headers()
                                .get("connection")
                                .and_then(|v| v.to_str().ok())
                                .map(|s| !s.eq_ignore_ascii_case("close"))
                                .unwrap_or(true);
                            let status = resp.status();
                            let collected = resp
                                .into_body()
                                .collect()
                                .await
                                .map_err(|e| format!("读取响应体失败: {e}"))?;
                            if keep_alive {
                                return_pooled_conn(connect_addr, pooled);
                            }
                            return Ok::<(StatusCode, Vec<u8>), String>((
                                status,
                                collected.to_bytes().to_vec(),
                            ));
                        }
                        Err(_) => dial_loopback_http1(&connect_addr, connect_timeout).await?,
                    }
                } else {
                    dial_loopback_http1(&connect_addr, connect_timeout).await?
                }
            }
            None => dial_loopback_http1(&connect_addr, connect_timeout).await?,
        };

        let req = build_req()?;
        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("请求发送失败: {e}"))?;
        let keep_alive = resp
            .headers()
            .get("connection")
            .and_then(|v| v.to_str().ok())
            .map(|s| !s.eq_ignore_ascii_case("close"))
            .unwrap_or(true);
        let status = resp.status();
        let collected = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| format!("读取响应体失败: {e}"))?;
        if keep_alive {
            return_pooled_conn(connect_addr, sender);
        }
        Ok::<(StatusCode, Vec<u8>), String>((status, collected.to_bytes().to_vec()))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("请求超时 ({}ms): {path_for_err}", timeout.as_millis()))?
}

/// 纯本机 HTTP/1.1 Keep-Alive 请求执行器（TCP_NODELAY + 回环连接复用 + 断连/401 自动热刷新 token 重试 1 次，零 OpenSSL 依赖）。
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
    let payload_bytes = Bytes::from(body.unwrap_or_default());
    // 只读 GET/HEAD 优先遵循当前内存令牌（未配令牌时不盲发宿主机磁盘令牌；若目标接口返回 401，下方自愈重试再从磁盘热加载）；
    // 写方法（POST/PUT/DELETE 等）首包即热加载磁盘令牌以消除首启无谓 401。
    let first_token = if method == Method::GET || method == Method::HEAD {
        cfg.current_token()
    } else {
        cfg.ensure_token()
    };

    let (status, resp_body) = http_request_once(
        connect_addr.clone(),
        host_header.clone(),
        method.clone(),
        path_and_query.to_string(),
        payload_bytes.clone(),
        first_token.clone(),
        timeout,
    )
    .await?;

    if status == StatusCode::UNAUTHORIZED {
        let refreshed = cfg.refresh_token_from_disk();
        if refreshed.is_some() && refreshed != first_token {
            return http_request_once(
                connect_addr,
                host_header,
                method,
                path_and_query.to_string(),
                payload_bytes,
                refreshed,
                timeout,
            )
            .await;
        }
    }

    Ok((status, resp_body))
}

#[cfg(test)]
mod v160_api_tests {
    use super::*;
    #[test]
    fn startup_catalogues_recover_without_retrying_business_errors_or_superseded_reads() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let epoch = AtomicU64::new(1);
            let delay = [Duration::ZERO; 2];
            let calls = AtomicUsize::new(0);
            let out = read_catalogue(&epoch, 1, &delay, || async {
                match calls.fetch_add(1, Ordering::Relaxed) {
                    0 => Err("请求超时 (6000ms): /api/models".to_owned()),
                    1 => Err("连接 127.0.0.1:7310 失败: cold core".to_owned()),
                    _ => Ok(73),
                }
            }).await;
            assert_eq!(out, Some(Ok(73)));
            assert_eq!(calls.load(Ordering::Relaxed), 3);
            for error in ["HTTP 401", "HTTP 403", "HTTP 500", "JSON 反序列化失败", "HTTP 400 · 请求超时 ("] {
                calls.store(0, Ordering::Relaxed);
                let reply = read_catalogue(&epoch, 1, &delay, || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Err::<(), _>(error.to_owned())
                }).await;
                assert_eq!(reply, Some(Err(error.to_owned())));
                assert_eq!(calls.load(Ordering::Relaxed), 1);
            }
            calls.store(0, Ordering::Relaxed);
            let fail = read_catalogue(&epoch, 1, &delay, || async {
                calls.fetch_add(1, Ordering::Relaxed);
                Err::<(), _>("请求超时 (6000ms): /api/models".to_owned())
            }).await;
            assert!(matches!(fail, Some(Err(_))));
            assert_eq!(calls.load(Ordering::Relaxed), 3);
            let old = read_catalogue(&epoch, 1, &delay, || async {
                epoch.store(2, Ordering::Release);
                Ok("stale")
            }).await;
            assert_eq!(old, None);
            assert_eq!(read_catalogue(&epoch, 1, &delay, || async { panic!("obsolete read") })
                .await, None::<Result<(), String>>);
        });
    }

    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener as StdTcpListener, TcpStream as StdTcpStream};

    #[test]
    fn adjacent_text_deltas_merge_without_crossing_control_or_type_barriers() {
        let events = vec![
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "A".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "B".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Tool { call_id: None, name: "exec".into(), args: Value::Null, parallel: false },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "C".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::Delta { delta_type: "reasoning".into(), delta: "R".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s2".into(),
                event: TurnStreamEvent::Delta { delta_type: "text".into(), delta: "D".into() },
            },
            ApiExtEvent::TurnStreamSession {
                session_id: "s1".into(),
                event: TurnStreamEvent::End {
                    session_id: Some("s1".into()),
                    steps: None,
                    max_steps: None,
                    max_steps_reached: false,
                    can_continue: false,
                    aborted: false,
                    loop_guard_triggered: false,
                },
            },
        ];
        let merged = coalesce_adjacent_turn_deltas(events);
        assert_eq!(merged.len(), 6);
        assert!(matches!(
            &merged[0],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, .. }, .. }
                if delta == "AB"
        ));
        assert!(matches!(&merged[1], ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Tool { .. }, .. }));
        assert!(matches!(
            &merged[2],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, delta_type }, .. }
                if delta == "C" && delta_type == "text"
        ));
        assert!(matches!(
            &merged[3],
            ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::Delta { delta, delta_type }, .. }
                if delta == "R" && delta_type == "reasoning"
        ));
        assert!(matches!(
            &merged[4],
            ApiExtEvent::TurnStreamSession { session_id, event: TurnStreamEvent::Delta { delta, .. } }
                if session_id == "s2" && delta == "D"
        ));
        assert!(matches!(&merged[5], ApiExtEvent::TurnStreamSession { event: TurnStreamEvent::End { .. }, .. }));
    }

    #[test]
    fn sse_parser_scans_complete_frames_and_compacts_once_per_chunk() {
        let mut parser = SseStreamParser::new();
        assert!(parser.push_bytes(b"data: {\"type\":\"delta\",\"delta\":\"\xE4\xB8").is_empty());
        let events = parser.push_bytes(b"\xAD\"}\r\n\r\ndata: [DONE]\n\n");
        assert_eq!(events.len(), 1);
        assert_eq!(parser.buf.len(), 0);
        assert_eq!(parser.scan_from, 0);
    }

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
            TurnStreamEvent::End { steps: Some(1), .. }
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
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = hub.try_recv_ext()
            {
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
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = hub.try_recv_ext()
            {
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
            assert!(
                req_str.contains("\"sessionId\":\"s_v20_sse\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"provider\":\"anthropic\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"model\":\"claude-sonnet-4-5\""),
                "req={req_str}"
            );
            assert!(
                req_str.contains("\"reasoningEffort\":\"high\""),
                "req={req_str}"
            );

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
            if let Some(
                ApiExtEvent::TurnStream(ev) | ApiExtEvent::TurnStreamSession { event: ev, .. },
            ) = client.try_recv_ext()
            {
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
                assert_eq!(
                    snap.six_slot_breakdown.as_ref().unwrap().total_tokens(),
                    5000
                );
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

    #[test]
    fn theme_external_asset_payload_extracts_asset_key_and_guards_download_url() {
        // 1) asset://<key> 伪协议：提取真实 assetKey，绝不发送 downloadUrl（防 400 DISALLOWED_URL）
        let p_custom = build_theme_external_asset_payload("p3r-reload", "asset://hd_wallpapers_4k");
        assert_eq!(p_custom.get("themeId"), Some(&json!("p3r-reload")));
        assert_eq!(p_custom.get("assetKey"), Some(&json!("hd_wallpapers_4k")));
        assert!(p_custom.get("downloadUrl").is_none());

        // 2) https:// 真实白名单外链：允许作为 downloadUrl 发送，默认 assetKey 回退 wallpapers4k
        let https_url =
            "https://github.com/cyanwell/dsh-agent-soul/releases/download/v2.6/pack.zip";
        let p_https = build_theme_external_asset_payload("custom-aurora", https_url);
        assert_eq!(p_https.get("assetKey"), Some(&json!("wallpapers4k")));
        assert_eq!(p_https.get("downloadUrl"), Some(&json!(https_url)));

        // 3) 非 https 协议或空串：不发送 downloadUrl
        let p_http =
            build_theme_external_asset_payload("custom-aurora", "http://example.com/a.zip");
        assert_eq!(p_http.get("assetKey"), Some(&json!("wallpapers4k")));
        assert!(p_http.get("downloadUrl").is_none());

        let p_empty = build_theme_external_asset_payload("p3r-reload", "   ");
        assert_eq!(p_empty.get("assetKey"), Some(&json!("wallpapers4k")));
        assert!(p_empty.get("downloadUrl").is_none());
    }

    #[test]
    fn store_install_payload_forwards_manifest_url() {
        let url = "https://raw.githubusercontent.com/cyanwell/dsh-agent-soul/v4main/themes/aurora/manifest.json";
        let p_camel = build_store_install_payload(
            "aurora",
            Some(json!({ "id": "aurora", "manifestUrl": url })),
        );
        assert_eq!(p_camel.get("id"), Some(&json!("aurora")));
        assert_eq!(p_camel.get("manifestUrl"), Some(&json!(url)));

        let p_snake = build_store_install_payload(
            "aurora",
            Some(json!({ "id": "aurora", "manifest_url": url })),
        );
        assert_eq!(p_snake.get("manifestUrl"), Some(&json!(url)));

        let p_none = build_store_install_payload("aurora", Some(json!({ "id": "aurora" })));
        assert!(p_none.get("manifestUrl").is_none());
    }

    #[test]
    fn test_reranker_four_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req
                    .starts_with("GET /api/echo/reranker/status?refresh=1 ")
                {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"hardware":{"platform":"win32","arch":"x64","cpuCores":16,"totalRamGb":32,"hasDiscreteGpu":true,"gpuName":"RTX 4060","gpuVramMb":8192,"gpuVendor":"nvidia","probeSource":"nvidia-smi","summary":"16 核 CPU · 32 GB 内存 · 8 GB 独显","detectedAt":"2026-12-10T00:00:00Z"},"recommendation":{"recommendedTier":"v2-m3","tier":"v2-m3","modelId":"BAAI/bge-reranker-v2-m3","executionMode":"gpu-with-cpu-fallback","headline":"推荐安装最强精排档","reason":"配有 8 GB 独显，推荐 v2-m3","summary":"16 核 CPU"},"tiers":[{"tier":"v2-m3","modelId":"BAAI/bge-reranker-v2-m3","displayName":"最强精排 · bge-reranker-v2-m3","shortName":"bge-reranker-v2-m3 (ONNX INT8)","approxSizeMb":550,"latencyHint":"GPU 15-35 ms","recommendedFor":"4 GB+ 独显","strengths":"多语长文本最强","recommended":true,"installed":false,"installedBytes":0,"missingFiles":["model_quantized.onnx"],"installedAt":null},{"tier":"off","modelId":null,"displayName":"暂不安装","shortName":"纯 P0","approxSizeMb":0,"latencyHint":"< 30 ms","recommendedFor":"内存 < 8 GB","strengths":"零下载","recommended":false,"installed":true,"installedBytes":0,"missingFiles":[],"installedAt":null}],"installedTiers":[],"activeInstalledTier":"off","download":{"state":"idle","activeTier":null,"useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":0,"bytesDownloaded":0,"bytesTotal":0,"pct":0,"startedAt":null,"finishedAt":null,"error":null},"mirrorDefault":true,"ms":9}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/install ") {
                    assert!(req.contains("\"tier\":\"v2-m3\""), "req={req}");
                    assert!(req.contains("\"useMirror\":true"), "req={req}");
                    assert!(
                        !req.contains("\"url\""),
                        "must not send url override: {req}"
                    );
                    (
                        "HTTP/1.1 202 Accepted",
                        r#"{"ok":true,"accepted":true,"tier":"v2-m3","useMirror":true,"download":{"state":"downloading","activeTier":"v2-m3","useMirror":true,"currentFile":"model_quantized.onnx","filesCompleted":0,"filesTotal":3,"bytesDownloaded":1048576,"bytesTotal":576716800,"pct":1,"startedAt":"2026-12-10T00:00:01Z","finishedAt":null,"error":null},"ms":4}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/cancel ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"cancelled":true,"tier":"v2-m3","download":{"state":"cancelled","activeTier":"v2-m3","useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":3,"bytesDownloaded":1048576,"bytesTotal":576716800,"pct":1,"startedAt":"2026-12-10T00:00:01Z","finishedAt":"2026-12-10T00:00:02Z","error":null},"ms":2}"#,
                    )
                } else if req.starts_with("POST /api/echo/reranker/uninstall ") {
                    assert!(req.contains("\"tier\":\"v2-m3\""), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"tier":"v2-m3","removed":true,"installedTiers":[],"download":{"state":"idle","activeTier":null,"useMirror":true,"currentFile":null,"filesCompleted":0,"filesTotal":0,"bytesDownloaded":0,"bytesTotal":0,"pct":0,"startedAt":null,"finishedAt":null,"error":null},"ms":3}"#,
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

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-rerank".into())).unwrap();
        let wait_ev = || -> ApiEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiEvent");
        };

        client.fetch_reranker_status(true);
        match wait_ev() {
            ApiEvent::RerankerStatus {
                force_refresh,
                result: Ok(st),
            } => {
                assert!(force_refresh && st.ok);
                assert_eq!(
                    st.recommendation.as_ref().unwrap().recommended_tier,
                    "v2-m3"
                );
                assert_eq!(st.tiers.len(), 2);
                assert_eq!(st.tiers[1].model_id, None);
                assert_eq!(st.hardware.as_ref().unwrap().gpu_vram_mb, 8192);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        client.install_reranker("v2-m3".into(), true);
        match wait_ev() {
            ApiEvent::RerankerInstall {
                tier,
                use_mirror,
                result: Ok(r),
            } => {
                assert_eq!(tier, "v2-m3");
                assert!(use_mirror && r.ok && r.accepted);
                assert_eq!(r.download.as_ref().unwrap().state, "downloading");
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        client.cancel_reranker();
        match wait_ev() {
            ApiEvent::RerankerCancel(Ok(r)) => {
                assert!(r.ok && r.cancelled);
                assert_eq!(r.download.as_ref().unwrap().state, "cancelled");
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        client.uninstall_reranker("v2-m3".into());
        match wait_ev() {
            ApiEvent::RerankerUninstall {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "v2-m3");
                assert!(r.ok && r.removed);
                assert_eq!(r.installed_tiers.unwrap_or_default().len(), 0);
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        server_handle.join().unwrap();
    }

    #[test]
    fn test_echo_embedder_four_routes_end_to_end() {
        let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server_handle = std::thread::spawn(move || {
            for _ in 0..4 {
                let (mut sock, _) = listener.accept().unwrap();
                let req = read_http_request_blocking(&mut sock);
                let (status_line, body) = if req.starts_with("GET /api/echo/embedder/status ") {
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"activeTier":"bge-small-zh","effectiveSearchTier":"bge-small-zh","recommendedTier":"qwen3-0.6b","hardware":{"gpuName":"NVIDIA RTX","hasDiscreteGpu":true,"totalRamGb":24.0},"tiers":[{"tier":"bge-small-zh","modelId":"BAAI/bge-small-zh-v1.5","displayName":"出厂轻量 · bge-small-zh (512d)","dimension":512,"approxSizeMb":24,"installed":true,"active":true,"bundled":true,"windowCount":477949,"coveragePct":100},{"tier":"qwen3-0.6b","modelId":"onnx-community/Qwen3-Embedding-0.6B-ONNX","displayName":"高配旗舰 · Qwen3-Embedding-0.6B (1024d)","dimension":1024,"approxSizeMb":596,"installed":false,"active":false,"bundled":false,"windowCount":0,"coveragePct":0}],"download":{"state":"idle","activeTier":null,"pct":0,"bytesDownloaded":0,"bytesTotal":0,"error":null},"buildJob":{"running":false,"tier":null,"processedWords":0,"writtenWindows":0,"lastError":null}}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/install ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"useMirror\":true"), "req={req}");
                    (
                        "HTTP/1.1 202 Accepted",
                        r#"{"ok":true,"tier":"qwen3-0.6b","download":{"state":"downloading","activeTier":"qwen3-0.6b","pct":15,"bytesDownloaded":93000000,"bytesTotal":624000000,"error":null}}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/activate ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"startBuild\":true"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"activeTier":"qwen3-0.6b","effectiveSearchTier":"bge-small-zh","buildStarted":true}"#,
                    )
                } else if req.starts_with("POST /api/echo/embedder/build-windows ") {
                    assert!(req.contains("\"tier\":\"qwen3-0.6b\""), "req={req}");
                    assert!(req.contains("\"maxWords\":2000"), "req={req}");
                    (
                        "HTTP/1.1 200 OK",
                        r#"{"ok":true,"started":true,"tier":"qwen3-0.6b","message":"已启动后台增量建窗 (2000 词)"}"#,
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

        let client = ApiClient::new(format!("http://{addr}"), Some("tok-emb".into())).unwrap();
        let wait_ev = || -> ApiEvent {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Some(ev) = client.try_recv() {
                    return ev;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            panic!("timed out waiting for ApiEvent");
        };

        client.fetch_echo_embedder_status();
        match wait_ev() {
            ApiEvent::EchoEmbedderStatus(Ok(st)) => {
                assert!(st.ok);
                assert_eq!(st.recommended_tier, "qwen3-0.6b");
                assert_eq!(st.tiers.len(), 2);
            }
            other => panic!("unexpected event #1: {other:?}"),
        }

        client.echo_embedder_install("qwen3-0.6b".into(), true);
        match wait_ev() {
            ApiEvent::EchoEmbedderInstall {
                tier,
                use_mirror,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(use_mirror && r.ok);
                assert_eq!(r.download.as_ref().unwrap().pct, 15);
            }
            other => panic!("unexpected event #2: {other:?}"),
        }

        client.echo_embedder_activate("qwen3-0.6b".into(), Some(true));
        match wait_ev() {
            ApiEvent::EchoEmbedderActivate {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(r.ok && r.build_started);
                assert_eq!(r.effective_search_tier.as_deref(), Some("bge-small-zh"));
            }
            other => panic!("unexpected event #3: {other:?}"),
        }

        client.echo_embedder_build_windows("qwen3-0.6b".into(), Some(2000));
        match wait_ev() {
            ApiEvent::EchoEmbedderBuildWindows {
                tier,
                result: Ok(r),
            } => {
                assert_eq!(tier, "qwen3-0.6b");
                assert!(r.ok && r.started);
            }
            other => panic!("unexpected event #4: {other:?}"),
        }

        server_handle.join().unwrap();
    }
}
#[cfg(test)]
mod ion_wire_tests {
    use super::{echo_open_path,echo_search_path,EchoSurface};
    use crate::models::EchoSearchResponse;
    use serde_json::json;

    #[test]
    fn search_routes_and_source_qualified_pointers() {
        assert_eq!(echo_search_path(EchoSurface::Both),"/api/echo/hybrid-search");
        for surface in [EchoSurface::Words,EchoSurface::Summaries] {
            assert_eq!(echo_search_path(surface),"/api/echo/search");
        }
        let path=echo_open_path("v4log:screening#seq=1",Some("events & trips"));
        let parsed=url::Url::parse(&format!("http://localhost{path}")).unwrap();
        let params:std::collections::HashMap<_,_>=parsed.query_pairs().into_owned().collect();
        assert_eq!(params["echoSourceId"],"events & trips");
        assert_eq!(params["ptr"],"v4log:screening#seq=1");
        assert!(!params.contains_key("ack"));
    }

    #[test]
    fn current_core_object_locks_and_numeric_supersession_are_supported(){
        // Extract of an offline Core HTTP response from synthetic screening notes.
        let mut payload = json!({ "ok": true, "engine": "echo-hybrid-p0", "query": "蓝湾放映会", "verdict": "high", "crag": { "verdict": "high", "abstained": false, "locks": { "oovLock": false, "geometryZLock": false, "rerankLock": false, "topZScore": null, "geometryMode": "raw" }, "confidence": 1 }, "evidencePlan": { "route": "adaptive", "role": "proposal", "reason": "lexical-topic-located", "constrained": false, "historical": false }, "counts": { "returned": 1, "fused": 1, "fts": 1, "vector": 0, "ledger": 0, "hopfield": 0, "suppressed": 0 }, "ms": 911, "results": [ { "ptr": "v4log:screening#seq=1", "echoSourceId": "notes", "score": 0.030655, "kind": "echo_word", "channels": [ "fts" ], "directedCoverage": 1, "snippet": "蓝湾放映会的场地已改为海岸邮局。签到 19:20，开场 19:30。", "supersededBy": null, "signedDelta": null } ] });
        let parsed:EchoSearchResponse=serde_json::from_value(payload.clone()).unwrap();
        assert!(parsed.ok);
        assert!(parsed.crag.unwrap().locks.is_object());
        assert_eq!(parsed.results[0].echo_source_id.as_deref(),Some("notes"));
        payload["results"][0]["supersededBy"]=json!(42);
        let migrated:EchoSearchResponse=serde_json::from_value(payload).unwrap();
        assert_eq!(migrated.results[0].superseded_by.as_deref(),Some("42"));
    }

    #[test]
    fn sse_stream_parser_handles_empty_malformed_and_cjk_split_chunks() {
        use super::SseStreamParser;
        use crate::models::TurnStreamEvent;

        let mut parser = SseStreamParser::new();
        // Empty chunks, bare delimiters, heartbeat comments, malformed JSON, [DONE]
        assert!(parser.push_bytes(b"").is_empty());
        assert!(parser.push_bytes(b"\n\n\r\n\r\n: keepalive\n\n").is_empty());
        assert!(parser.push_bytes(b"data: {not-valid-json\n\n").is_empty());
        assert!(parser.push_bytes(b"data: \n\n").is_empty());
        assert!(parser.push_bytes(b"data: [DONE]\n\n").is_empty());

        // CJK multi-byte UTF-8 split mid-character across chunks
        let payload = "data: {\"kind\":\"delta\",\"type\":\"text\",\"delta\":\"你好世界\"}\r\n\r\n".as_bytes();
        let mut events = Vec::new();
        for b in payload {
            events.extend(parser.push_bytes(std::slice::from_ref(b)));
        }
        assert_eq!(events.len(), 1);
        match &events[0] {
            TurnStreamEvent::Delta { delta_type, delta } => {
                assert_eq!(delta_type, "text");
                assert_eq!(delta, "你好世界");
            }
            other => panic!("expected Delta, got {other:?}"),
        }

        // Invalid UTF-8 bytes in SSE frame do not panic
        assert!(parser.push_bytes(&[0xff, 0xfe, b'\n', b'\n']).is_empty());
        assert!(parser.finish().is_empty());

        // Oversized pending frame triggers safe truncation error event
        let mut big = SseStreamParser::new();
        let chunk = vec![b'a'; 8 * 1024 * 1024 + 16];
        let big_events = big.push_bytes(&chunk);
        assert_eq!(big_events.len(), 1);
        assert!(matches!(big_events[0], TurnStreamEvent::Error { .. }));

        // Malformed JSON payloads into TurnStreamEvent::parse_sse_json
        assert!(TurnStreamEvent::parse_sse_json(&json!({})).is_none());
        assert!(TurnStreamEvent::parse_sse_json(&json!(null)).is_none());
        assert!(TurnStreamEvent::parse_sse_json(&json!({"type": 123, "delta": []})).is_none());
    }

    #[test]
    fn v462_decode_vm_screen_bytes_safe_and_limits() {
        // 1. Valid 2x2 PNG decodes off-thread cleanly into exact RGBA dimensions
        let mut png_bytes = Vec::new();
        let img = image::RgbaImage::from_fn(2, 2, |x, y| {
            image::Rgba([(x * 100) as u8, (y * 100) as u8, 200, 255])
        });
        let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
        image::ImageEncoder::write_image(
            encoder,
            img.as_raw(),
            2,
            2,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let frame = super::decode_vm_screen_bytes_safe(&png_bytes).unwrap();
        assert_eq!(frame.width, 2);
        assert_eq!(frame.height, 2);
        assert_eq!(frame.rgba.len(), 16);
        assert_eq!(&frame.rgba[0..4], &[0, 0, 200, 255]);

        // 2. Empty and corrupt bytes rejected safely
        assert!(super::decode_vm_screen_bytes_safe(b"").is_err());
        assert!(super::decode_vm_screen_bytes_safe(b"not a png").is_err());

        // 3. Oversized dimensions (> MAX_VM_SCREEN_DIM) rejected before pixel alloc
        let mut bomb_png = png_bytes.clone();
        // PNG IHDR width starts at byte 16, height at byte 20 (big-endian)
        bomb_png[16..20].copy_from_slice(&8192u32.to_be_bytes());
        bomb_png[20..24].copy_from_slice(&8192u32.to_be_bytes());
        assert!(super::decode_vm_screen_bytes_safe(&bomb_png).is_err());
    }

    #[test]
    fn echo_vault_history_falls_back_only_on_404() {
        use super::ApiClientConfig;
        use crate::models::EchoVaultHistoryResponse;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        fn run_case(primary_status: &str, primary_body: &str) -> (Result<EchoVaultHistoryResponse, String>, Vec<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let seen_paths: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            let seen_bg = Arc::clone(&seen_paths);
            let status_owned = primary_status.to_string();
            let body_owned = primary_body.to_string();
            let expect_second = primary_status.starts_with("404");

            let handle = std::thread::spawn(move || {
                let max_reqs = if expect_second { 2 } else { 1 };
                for _ in 0..max_reqs {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut buf = [0u8; 2048];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_string();
                    seen_bg.lock().unwrap().push(path.clone());
                    let (st, resp_body) = if path.starts_with("/api/echo/vault/history") {
                        (status_owned.as_str(), body_owned.as_str())
                    } else {
                        ("200 OK", r#"{"ok":true,"versions":[]}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {st}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    stream.write_all(resp.as_bytes()).unwrap();
                }
            });

            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let cfg = ApiClientConfig::new(format!("http://{addr}"), None, None);
            let res = rt.block_on(super::fetch_echo_vault_history_with_404_fallback(&cfg));
            handle.join().unwrap();
            let paths = seen_paths.lock().unwrap().clone();
            (res, paths)
        }

        // 404 falls back to legacy /api/echo/vault/versions
        let (res_404, paths_404) = run_case("404 Not Found", r#"{"error":"not found"}"#);
        assert!(res_404.is_ok(), "404 should fall back cleanly, got {res_404:?}");
        assert_eq!(paths_404, vec!["/api/echo/vault/history?limit=20", "/api/echo/vault/versions"]);

        // 401 must NOT fall back and must surface HTTP 401
        let (res_401, paths_401) = run_case("401 Unauthorized", "unauthorized");
        assert!(res_401.is_err(), "401 must fail");
        assert!(res_401.unwrap_err().contains("401"));
        assert_eq!(paths_401, vec!["/api/echo/vault/history?limit=20"]);

        // 500 must NOT fall back and must surface HTTP 500
        let (res_500, paths_500) = run_case("500 Internal Server Error", "boom");
        assert!(res_500.is_err(), "500 must fail");
        assert!(res_500.unwrap_err().contains("500"));
        assert_eq!(paths_500, vec!["/api/echo/vault/history?limit=20"]);
    }
}
