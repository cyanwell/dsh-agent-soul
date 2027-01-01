// Auto-split domain module from api.rs — client
#![allow(unused_imports, dead_code)]
use super::*;

#[allow(unused_imports)]
pub use crate::models::{
    RerankerActionResponse, RerankerDownloadProgress, RerankerHardwareProfile,
    RerankerRecommendation, RerankerStatusResponse, RerankerTierInfo,
};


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


pub(super) fn echo_open_path(ptr:&str,source_id:Option<&str>)->String {
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    params.append_pair("ptr",ptr).append_pair("context","3");
    if let Some(sid)=source_id.filter(|v|!v.is_empty()){
        params.append_pair("echoSourceId",sid);
    }
    format!("/api/echo/open?{}",params.finish())
}


pub(super) fn echo_search_path(surface:EchoSurface)->&'static str {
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
        session_id: String,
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
    AurabotRustMood(Result<Value, String>),
    AurabotRustDiary(Result<Value, String>),
    AurabotRustReload(Result<Value, String>),
    AurabotRustCapabilities(Result<Value, String>),
    AurabotQqOverview(Result<Value, String>),
    PresenceRouteResult {
        route: String,
        result: Result<Value, String>,
    },
    Live2dRouteResult {
        route: String,
        result: Result<Value, String>,
    },
    EchoWorkspaceAction {
        action: String,
        result: Result<Value, String>,
    },
    V3ArchitectureStatus(Result<Value, String>),
    ThemeAuditResult(Result<Value, String>),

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
pub(super) struct ApiRepaintSignal {
    context: Mutex<Option<egui::Context>>,
    pending: AtomicBool,
    queued_api: AtomicUsize,
    queued_ext: AtomicUsize,
    health_fingerprint: Mutex<Option<u64>>,
    pub(super) themes_fingerprint: Mutex<Option<u64>>,
    sleeping: AtomicBool,
    health_online: AtomicBool,
}


#[derive(Clone)]
pub(super) struct RepaintSender<T> {
    sender: Sender<T>,
    repaint: Arc<ApiRepaintSignal>,
}


impl<T> RepaintSender<T> {
    fn new(sender: Sender<T>, repaint: Arc<ApiRepaintSignal>) -> Self {
        Self { sender, repaint }
    }

    pub(super) fn send(&self, event: T) -> Result<(), mpsc::SendError<T>> {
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


pub(super) fn stable_payload_fingerprint<T: serde::Serialize>(value: &T) -> u64 {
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


pub(super) fn send_swarm_v2(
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


pub(super) fn send_typed<T>(tx: &Sender<T>, repaint: &Arc<ApiRepaintSignal>, ev: T) {
    let _ = tx.send(ev);
    notify_repaint(repaint);
}


pub struct ApiHub {
    pub(super) rt: Runtime,
    pub(super) cfg: Arc<ApiClientConfig>,
    pub(super) tx: RepaintSender<ApiEvent>,
    rx: Receiver<ApiEvent>,
    pub(super) tx_ext: Sender<ApiExtEvent>,
    rx_ext: Receiver<ApiExtEvent>,
    pub(super) tx_swarm_v2: Sender<SwarmV2Event>,
    pub(super) rx_swarm_v2: Mutex<Receiver<SwarmV2Event>>,
    tx_vm: Sender<VmEvent>,
    rx_vm: Mutex<Receiver<VmEvent>>,
    vm_input_tx: tokio::sync::mpsc::Sender<(String, Value)>,
    vm_screen_gen: Arc<AtomicU64>,
    models_read: Arc<AtomicU64>,
    sessions_read: Arc<AtomicU64>,
    tx_harness_projects: Sender<HarnessProjectsEvent>,
    rx_harness_projects: Mutex<Receiver<HarnessProjectsEvent>>,
    pub(super) tx_vault_proposals: Sender<VaultProposalsEvent>,
    pub(super) rx_vault_proposals: Mutex<Receiver<VaultProposalsEvent>>,
    tx_fed_extra: Sender<FederationExtraEvent>,
    rx_fed_extra: Mutex<Receiver<FederationExtraEvent>>,
    pub(super) repaint_ctx: Arc<ApiRepaintSignal>,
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
            match post_json_value(
                &cfg,
                "/api/plugins/snapshots",
                payload,
                Duration::from_secs(5),
            )
            .await
            {
                Ok(v) => {
                    let id = confirmed_snapshot_id(&v);
                    let ok = id.is_some();
                    let id = id.unwrap_or_default();
                    let _ = tx.send(ApiEvent::PluginAction {
                        ok,
                        message: if ok {
                            format!("已拍摄时光机快照: {id}")
                        } else {
                            v.get("error")
                                .and_then(|x| x.as_str())
                                .unwrap_or("没有可核实的快照编号，请刷新列表确认")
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
                            Ok(v) if v.ok && (v.peers.is_array() || v.peers.is_object()) => {
                                parsed = Some(v);
                                break;
                            }
                            Ok(_) => {last_err = "双核看护没有返回有效状态".to_owned();break;}
                            Err(e) => {last_err=format!("解析双核状态失败: {e}");break;}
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
                        if !confirmed_probe(&v) {
                            last_err=v["error"].as_str().unwrap_or("探测结果不完整，请刷新状态").to_owned();
                            break;
                        }
                        let ok = v["results"].as_object().is_some_and(|results|results.values().all(|item|
                            item["ok"].as_bool()==Some(true) && item["skipped"].as_bool()!=Some(true)));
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
                            if ok {format!("双核探测完成 ({path})")} else {"有对端未通过本轮探测，请核对状态".to_owned()}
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
        local_only: bool,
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
                "localOnly": local_only,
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
                ApiExtEvent::ComposerEnhanced { req_id, session_id, result: res },
            );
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
pub(super) fn coalesce_adjacent_turn_deltas(events: Vec<ApiExtEvent>) -> Vec<ApiExtEvent> {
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


pub(super) fn notify_repaint(repaint_ctx: &Arc<ApiRepaintSignal>) {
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
pub(super) fn send_ext(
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


pub(super) fn send_ext_if_changed(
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
    pub(super) buf: Vec<u8>,
    pub(super) scan_from: usize,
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
pub(super) async fn request_json_lenient<T: serde::de::DeserializeOwned>(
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
pub(super) async fn fetch_echo_vault_history_with_404_fallback(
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


pub(super) fn encode_segment(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}


pub(super) fn extract_error_text(status: StatusCode, body: &[u8]) -> String {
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


pub(super) fn confirmed_snapshot_id(v:&Value) -> Option<&str> {
    if !v.get("ok")?.as_bool()? {return None;}
    v.pointer("/snapshot/id").or_else(||v.pointer("/snapshot/snapshotId"))
        .and_then(Value::as_str).map(str::trim).filter(|id|!id.is_empty())
}


pub(super) fn confirmed_probe(v:&Value)->bool {
    v.get("ok").and_then(Value::as_bool)==Some(true) &&
        v.get("results").and_then(Value::as_object).is_some_and(|rows| !rows.is_empty() &&
            rows.values().all(|r|r.is_object()&&(r.get("ok").and_then(Value::as_bool).is_some()
                ||r.get("state").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()))))
}


/// Only local, idempotent catalogue reads use this recovery path. Do not
/// replay a turn, a model switch, or a tool action after a transport failure.
fn catalogue_transport_error(error: &str) -> bool {
    ["请求超时 (", "连接 ", "HTTP 握手失败:", "读取响应体失败:", "请求发送失败:"]
        .iter()
        .any(|prefix| error.starts_with(prefix))
}


pub(super) async fn read_catalogue<T, Fetch, Fut>(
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


pub(super) async fn get_json<T: serde::de::DeserializeOwned>(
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


pub(super) async fn http_request_once(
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

        // An idle connection may close before dispatch. Once sent, a write
        // with no response must be reconciled rather than replayed.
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
                        Err(_) if method_ref==Method::GET || method_ref==Method::HEAD =>
                            dial_loopback_http1(&connect_addr, connect_timeout).await?,
                        Err(_) => return Err("写入结果未确认，未自动重发。请先刷新状态核对结果。".into()),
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


/// 本机 HTTP。读取断线可以重试，写请求只在明确返回 401 且令牌已变化后重试。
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
