//! 多 Agent 自主协调内核（P3：Planner 多节点 DAG、冷启动续跑、单节点手动重试、结构化交接与独立验收）。
//! Multi-agent coordination kernel (P3: Planner multi-node DAG, cold-start resume,
//! manual single-node retry, structured handoff, independent verification and deterministic termination).
//!
//! P1 的交接契约与 8 条校验保留；P2 引入有界 Run / Node DAG、角色派发、
//! Verifier 首行 PASS/FAIL 判定、验收驳回回传与硬终止闸门；P3 让 Planner 通过
//! `isme-plan` 围栏一次产出可校验的多节点 DAG，在应用重启后从就绪节点续跑，
//! 并允许对任一依赖已完成的终态节点单步手动重试而不重跑其余节点。
//! 模型只提出 `isme-handoff` / `isme-plan` 建议，谁能接、是否通过、何时停全部由编排器代码裁定。

use crate::{config, group_task};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

/// Version of `coordination.json`.
pub const COORDINATION_VERSION: u32 = 1;
/// File name inside the private configuration directory.
pub const COORDINATION_FILE_NAME: &str = "coordination.json";
/// Maximum number of retained coordination runs.
pub const MAX_RUNS: usize = 32;
/// Maximum number of nodes in one run.
pub const MAX_NODES_PER_RUN: usize = 64;
/// Maximum number of retained coordination events.
pub const MAX_EVENTS: usize = 500;
/// Maximum characters of a node result summary passed downstream.
pub const MAX_SUMMARY_CHARS: usize = 240;
/// Speaker name used for coordination tasks in the group task pool.
pub const COORDINATION_SPEAKER: &str = "协调编排";
/// Default role prompt suffix appended to each dispatched node.
pub const VERIFIER_INSTRUCTION: &str =
    "你是独立验收节点：首行必须输出 PASS 或 FAIL <原因摘要>，只认首行标记；不要自行宣告任务闭环。";
/// Maximum characters of a progress detail synced into the group transcript.
pub const MAX_DETAIL_CHARS: usize = 120;
/// Maximum characters of one handoff fence body.
pub const MAX_HANDOFF_CHARS: usize = 4000;
/// Maximum characters of a handoff goal.
pub const MAX_GOAL_CHARS: usize = 1000;
/// Maximum bytes of a single artifact file.
pub const MAX_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;
/// Maximum total bytes of artifacts inside one run.
pub const MAX_RUN_ARTIFACT_BYTES: u64 = 16 * 1024 * 1024;
/// Fence language tag for a structured handoff block.
pub const HANDOFF_FENCE: &str = "isme-handoff";
/// Fence language tag for a Planner multi-node DAG plan.
pub const PLAN_FENCE: &str = "isme-plan";
/// Maximum characters of one Planner plan fence body.
pub const MAX_PLAN_CHARS: usize = 8000;
/// Maximum number of nodes proposed by one Planner plan fence.
pub const MAX_PLAN_NODES: usize = 16;
/// Maximum characters of a local node id inside one plan.
pub const MAX_PLAN_ID_CHARS: usize = 40;
/// Default maximum nodes per coordinated run.
pub const DEFAULT_MAX_NODES: u32 = 6;
/// Default maximum DAG depth per coordinated run.
pub const DEFAULT_MAX_DEPTH: u32 = 3;
/// Default maximum consecutive rejections before a hard stop.
pub const DEFAULT_MAX_REJECTS: u32 = 2;
/// Default wall-clock timeout of a coordinated run in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 600;

/// Role played by one node in a coordinated run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    /// Executes the assigned work and produces artifacts.
    #[default]
    Worker,
    /// Breaks the topic into verifiable nodes without writing artifacts.
    Planner,
    /// Independently checks artifacts and returns PASS / FAIL.
    Verifier,
}

/// Lifecycle state of one DAG node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    /// Waiting for every dependency to finish.
    #[default]
    Pending,
    /// Dependencies satisfied; waiting for an idle assigned bot.
    Ready,
    /// Dispatched to the group task pool and running.
    Running,
    /// Finished successfully (or verification passed).
    Done,
    /// CLI failed or verification returned FAIL.
    Failed,
    /// Structured handoff rejected by validation.
    Rejected,
    /// Skipped due to an upstream cancellation.
    Skipped,
    /// Cancelled when the run stopped.
    Cancelled,
}

impl NodeStatus {
    /// Returns whether the node is still in an active (non-terminal) state.
    /// 判断节点是否仍处于未定态状态。
    pub fn is_active(self) -> bool {
        matches!(self, Self::Pending | Self::Ready | Self::Running)
    }

    /// Returns a stable Chinese label for the node status shown in the UI.
    /// 返回界面展示用的节点状态标签。
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "待依赖",
            Self::Ready => "就绪",
            Self::Running => "执行中",
            Self::Done => "完成",
            Self::Failed => "失败",
            Self::Rejected => "驳回",
            Self::Skipped => "跳过",
            Self::Cancelled => "已取消",
        }
    }
}

/// Lifecycle state of one coordinated run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    #[default]
    Running,
    Done,
    Stopped,
    Exhausted,
}

/// Deterministic reason why a run ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    #[default]
    None,
    Completed,
    MaxNodes,
    MaxDepth,
    Budget,
    Timeout,
    ConsecutiveRejects,
    UserStopped,
    GroupRemoved,
    BotRemoved,
}

impl StopReason {
    /// Maps a stop reason to the terminal run status.
    /// 将终止原因映射到运行的终态。
    pub fn run_status(self) -> RunStatus {
        match self {
            Self::Completed => RunStatus::Done,
            Self::MaxNodes
            | Self::MaxDepth
            | Self::Budget
            | Self::Timeout
            | Self::ConsecutiveRejects => RunStatus::Exhausted,
            Self::UserStopped | Self::GroupRemoved | Self::BotRemoved | Self::None => {
                RunStatus::Stopped
            }
        }
    }
}

/// Kind of a timestamped coordination event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationEventKind {
    #[default]
    RunStarted,
    NodeReady,
    NodeClaimed,
    NodeDone,
    NodeFailed,
    VerificationPassed,
    VerificationFailed,
    HandoffAccepted,
    HandoffRejected,
    PlanAccepted,
    PlanRejected,
    RunResumed,
    NodeManualRetry,
    RunStopped,
    RunExhausted,
    NonStructuredHandoff,
}

/// Kind of a completion verdict returned by a verifier model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// First line was `PASS`.
    Pass,
    /// First line was `FAIL <reason>` or missing a valid marker.
    Fail(String),
}

/// Bot ids assigned to each coordination role inside one group.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleAssignments {
    #[serde(default)]
    pub planner_bot_id: String,
    #[serde(default)]
    pub worker_bot_ids: Vec<String>,
    #[serde(default)]
    pub verifier_bot_id: String,
}

/// Per-group opt-in coordination settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupCoordinationConfig {
    /// Whether structured coordination is enabled for this group.
    #[serde(default)]
    pub enabled: bool,
    /// Maximum number of nodes in one run (1..32).
    #[serde(default = "default_max_nodes")]
    pub max_nodes: u32,
    /// Maximum DAG depth in one run (1..8).
    #[serde(default = "default_max_depth")]
    pub max_depth: u32,
    /// Maximum consecutive rejections before a hard stop (0..5).
    #[serde(default = "default_max_rejects")]
    pub max_rejects: u32,
    /// Wall-clock timeout of one run in seconds (30..3600).
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Whether concise progress lines are mirrored into the group transcript.
    #[serde(default = "default_true")]
    pub progress_sync: bool,
    /// Bots assigned to Planner / Worker / Verifier roles.
    #[serde(default)]
    pub roles: RoleAssignments,
}

impl Default for GroupCoordinationConfig {
    /// 默认关闭协调模式，采用保守的节点、深度、驳回与超时上限。
    /// Default settings: disabled, with conservative node, depth, rejection and timeout bounds.
    fn default() -> Self {
        Self {
            enabled: false,
            max_nodes: DEFAULT_MAX_NODES,
            max_depth: DEFAULT_MAX_DEPTH,
            max_rejects: DEFAULT_MAX_REJECTS,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            progress_sync: true,
            roles: RoleAssignments::default(),
        }
    }
}

/// Pointer to an artifact produced by one node; downstream receives path and summary only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRef {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub summary: String,
}

/// One node in a coordinated run's DAG.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub run_id: String,
    #[serde(default)]
    pub parent_id: String,
    #[serde(default)]
    pub depth: u32,
    #[serde(default)]
    pub role: AgentRole,
    #[serde(default)]
    pub bot_id: String,
    #[serde(default)]
    pub bot_name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub acceptance: String,
    #[serde(default)]
    pub constraints: String,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub status: NodeStatus,
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub linked_group_task_id: String,
    #[serde(default)]
    pub artifact: Option<ArtifactRef>,
    #[serde(default)]
    pub result_summary: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub finished_at: Option<u64>,
}

impl Default for Node {
    /// 默认空节点结构，供结构体更新语法使用。
    /// Default empty node structure for struct update syntax.
    fn default() -> Self {
        Self {
            id: String::new(),
            run_id: String::new(),
            parent_id: String::new(),
            depth: 0,
            role: AgentRole::Worker,
            bot_id: String::new(),
            bot_name: String::new(),
            title: String::new(),
            goal: String::new(),
            acceptance: String::new(),
            constraints: String::new(),
            artifact_paths: Vec::new(),
            deps: Vec::new(),
            status: NodeStatus::Pending,
            attempts: 0,
            linked_group_task_id: String::new(),
            artifact: None,
            result_summary: String::new(),
            error: String::new(),
            created_at: 0,
            started_at: None,
            finished_at: None,
        }
    }
}

/// One bounded multi-agent run with its DAG nodes and artifact root.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub group_name: String,
    #[serde(default)]
    pub topic: String,
    #[serde(default)]
    pub status: RunStatus,
    #[serde(default)]
    pub stop_reason: StopReason,
    #[serde(default)]
    pub consecutive_rejects: u32,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub artifact_root: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    #[serde(default)]
    pub finished_at: Option<u64>,
}

impl Default for Run {
    /// 默认空运行结构，供结构体更新语法使用。
    /// Default empty run structure for struct update syntax.
    fn default() -> Self {
        Self {
            id: String::new(),
            group_id: String::new(),
            group_name: String::new(),
            topic: String::new(),
            status: RunStatus::Running,
            stop_reason: StopReason::None,
            consecutive_rejects: 0,
            nodes: Vec::new(),
            artifact_root: String::new(),
            created_at: 0,
            updated_at: 0,
            finished_at: None,
        }
    }
}

/// Persisted state of per-group settings, bounded runs and timeline events.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CoordinationFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub groups: BTreeMap<String, GroupCoordinationConfig>,
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default)]
    pub events: Vec<CoordinationEvent>,
}

/// Structured handoff contract proposed by a model in an `isme-handoff` fence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffContract {
    #[serde(default)]
    pub to_role: AgentRole,
    #[serde(default)]
    pub to_bot_id: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    #[serde(default)]
    pub done_when: String,
    #[serde(default)]
    pub constraints: String,
    #[serde(default)]
    pub deps: Vec<String>,
}

/// One node proposed by a Planner `isme-plan` fence before the orchestrator assigns a real id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanNodeSpec {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub role: AgentRole,
    #[serde(default)]
    pub to_bot_id: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub done_when: String,
    #[serde(default)]
    pub constraints: String,
    #[serde(default)]
    pub artifact_paths: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
}

/// Multi-node DAG proposal emitted by a Planner node in one `isme-plan` fence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanContract {
    #[serde(default)]
    pub nodes: Vec<PlanNodeSpec>,
}

/// Result of extracting a Planner plan fence from a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanParse {
    /// No `isme-plan` fence found; caller may fall back to `isme-handoff`.
    None,
    /// Valid JSON plan (still subject to `validate_plan`).
    Valid(PlanContract),
    /// Fence was present but malformed or oversized; must not fall back.
    Invalid(String),
}

/// One timestamped event on the deterministic coordination timeline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoordinationEvent {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default)]
    pub chain_id: String,
    #[serde(default)]
    pub node_id: String,
    #[serde(default)]
    pub at: u64,
    #[serde(default)]
    pub kind: CoordinationEventKind,
    #[serde(default)]
    pub bot_name: String,
    #[serde(default)]
    pub detail: String,
}

impl Default for CoordinationEvent {
    /// 默认空事件结构，供结构体更新语法使用。
    /// Default empty event structure for struct update syntax.
    fn default() -> Self {
        Self {
            id: String::new(),
            group_id: String::new(),
            chain_id: String::new(),
            node_id: String::new(),
            at: 0,
            kind: CoordinationEventKind::HandoffAccepted,
            bot_name: String::new(),
            detail: String::new(),
        }
    }
}

/// Result of extracting a structured handoff fence from a reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoffParse {
    /// No `isme-handoff` fence found; caller may fall back to `@name` semantics.
    None,
    /// A valid JSON contract was parsed (still subject to `validate_handoff`).
    Valid(HandoffContract),
    /// A fence was present but malformed or oversized; must not fall back.
    Invalid(String),
}

/// Origin of a delegation decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffSource {
    /// Validated `isme-handoff` contract.
    Structured,
    /// Legacy `@成员名` fallback when no fence was present.
    AtMention,
}

/// Outcome of resolving a completion reply into a delegation decision.
#[derive(Clone, Debug)]
pub struct HandoffOutcome {
    pub source: HandoffSource,
    pub contract: Option<HandoffContract>,
    pub target_bot_id: String,
    pub target_bot_name: String,
    pub reason: String,
}

impl HandoffOutcome {
    /// 判断是否为「存在交接块但校验失败」的拒绝情形。
    /// Returns true when a structured fence was present but rejected by validation.
    pub fn is_rejected(&self) -> bool {
        self.source == HandoffSource::Structured && self.contract.is_none()
    }
}

/// Deterministic inputs required to validate a handoff contract.
pub struct HandoffContext<'a> {
    pub group_id: &'a str,
    pub members: &'a [(String, String)],
    pub roles: &'a RoleAssignments,
    pub current_bot_id: &'a str,
    pub current_node_id: &'a str,
    pub ancestors: &'a [String],
    pub current_depth: u32,
    pub node_count: usize,
    pub max_depth: u32,
    pub max_nodes: u32,
    pub artifact_root: &'a str,
    pub artifact_file_bytes: u64,
    pub artifact_run_bytes: u64,
    pub budget_error: Option<String>,
}

fn default_max_nodes() -> u32 {
    DEFAULT_MAX_NODES
}

fn default_max_depth() -> u32 {
    DEFAULT_MAX_DEPTH
}

fn default_max_rejects() -> u32 {
    DEFAULT_MAX_REJECTS
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_true() -> bool {
    true
}

/// Clamps numeric coordination settings into their documented ranges.
/// 将协调模式的数值设置夹取到文档规定的区间。
pub fn clean_max_nodes(value: u32) -> u32 {
    if value == 0 {
        DEFAULT_MAX_NODES
    } else {
        value.clamp(1, 32)
    }
}

/// Clamps the maximum DAG depth into 1..8.
/// 将最大 DAG 深度夹取到 1..8。
pub fn clean_max_depth(value: u32) -> u32 {
    if value == 0 {
        DEFAULT_MAX_DEPTH
    } else {
        value.clamp(1, 8)
    }
}

/// Clamps the maximum consecutive rejections into 0..5.
/// 将最大连续驳回次数夹取到 0..5。
pub fn clean_max_rejects(value: u32) -> u32 {
    value.min(5)
}

/// Clamps the run timeout into 30..3600 seconds.
/// 将运行时限夹取到 30..3600 秒。
pub fn clean_timeout_secs(value: u64) -> u64 {
    if value == 0 {
        DEFAULT_TIMEOUT_SECS
    } else {
        value.clamp(30, 3600)
    }
}

/// Builds a safe relative artifact root for a chain id.
/// 为链路 ID 构造安全的相对产物根目录。
pub fn safe_artifact_root(chain_id: &str) -> String {
    let clean: String = chain_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    format!(
        "artifacts/{}",
        if clean.is_empty() { "run" } else { &clean }
    )
}

/// Extracts the single fenced JSON body of a given protocol language tag.
/// 提取指定协议围栏语言标签的唯一 JSON 正文，并校验块数、闭合与长度。
fn extract_fence(answer: &str, lang: &str, max_chars: usize) -> Result<Option<String>, String> {
    let label = if lang == PLAN_FENCE {
        "计划块"
    } else {
        "交接块"
    };
    let mut bodies: Vec<String> = Vec::new();
    let mut current: Option<String> = None;
    for line in answer.lines() {
        let trimmed = line.trim();
        if let Some(body) = current.as_mut() {
            if trimmed == "```" {
                bodies.push(std::mem::take(body));
                current = None;
            } else {
                body.push_str(line);
                body.push('\n');
            }
        } else if trimmed
            .strip_prefix("```")
            .is_some_and(|rest| rest.trim() == lang)
        {
            if !bodies.is_empty() {
                return Err(format!("回复中存在多个{label}"));
            }
            current = Some(String::new());
        }
    }
    if current.is_some() {
        return Err(format!("{label}缺少结束围栏"));
    }
    let Some(body) = bodies.into_iter().next() else {
        return Ok(None);
    };
    if body.chars().count() > max_chars {
        return Err(format!("{label}超过 {max_chars} 字符上限"));
    }
    Ok(Some(body))
}

/// Extracts the first `isme-handoff` fenced JSON block from a reply.
/// 从回复中提取首个 `isme-handoff` 围栏 JSON 块。
pub fn extract_handoff(answer: &str) -> HandoffParse {
    match extract_fence(answer, HANDOFF_FENCE, MAX_HANDOFF_CHARS) {
        Ok(None) => HandoffParse::None,
        Err(err) => HandoffParse::Invalid(err),
        Ok(Some(body)) => match serde_json::from_str::<HandoffContract>(body.trim()) {
            Ok(contract) => HandoffParse::Valid(contract),
            Err(err) => HandoffParse::Invalid(format!(
                "交接块 JSON 无效：{}",
                config::clip_chars(&err.to_string(), 200)
            )),
        },
    }
}

/// Extracts the single `isme-plan` fenced JSON block from a Planner reply.
/// 从规划节点回复中提取唯一的 `isme-plan` 多节点 DAG 围栏。
pub fn extract_plan(answer: &str) -> PlanParse {
    match extract_fence(answer, PLAN_FENCE, MAX_PLAN_CHARS) {
        Ok(None) => PlanParse::None,
        Err(err) => PlanParse::Invalid(err),
        Ok(Some(body)) => match serde_json::from_str::<PlanContract>(body.trim()) {
            Ok(plan) => PlanParse::Valid(plan),
            Err(err) => PlanParse::Invalid(format!(
                "计划块 JSON 无效：{}",
                config::clip_chars(&err.to_string(), 200)
            )),
        },
    }
}

/// Removes all `isme-handoff` and `isme-plan` fenced blocks from text shown to humans.
/// 从面向用户的文本中移除全部协议围栏块，只保留协议外的正文。
pub fn strip_handoff_fence(answer: &str) -> String {
    let mut out = String::with_capacity(answer.len());
    let mut skipping = false;
    for line in answer.lines() {
        let trimmed = line.trim();
        if skipping {
            if trimmed == "```" {
                skipping = false;
            }
            continue;
        }
        if trimmed.strip_prefix("```").is_some_and(|rest| {
            let tag = rest.trim();
            tag == HANDOFF_FENCE || tag == PLAN_FENCE
        }) {
            skipping = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// Checks that an artifact path stays inside the run's relative artifact root.
/// 校验产物路径为相对路径且不越出该运行的产物根目录。
pub fn validate_artifact_path(path: &str, artifact_root: &str) -> Result<(), String> {
    let path = path.trim();
    let root = artifact_root.trim().trim_end_matches('/');
    if path.is_empty() || path.len() > 400 {
        return Err("产物路径为空或过长".to_string());
    }
    if path.starts_with('/') || path.contains('\\') || path.contains('\0') || path.contains("://") {
        return Err(format!("产物路径必须为相对路径：{path}"));
    }
    if path.split('/').any(|part| part == "..") {
        return Err(format!("产物路径禁止包含 ..：{path}"));
    }
    let prefix = format!("{root}/");
    if root.is_empty() || !path.starts_with(&prefix) || path.len() == prefix.len() {
        return Err(format!("产物路径必须位于 {prefix} 内：{path}"));
    }
    Ok(())
}

/// Checks single-file and per-run artifact byte limits.
/// 校验单文件与单次运行的产物字节上限。
pub fn validate_artifact_bytes(file_bytes: u64, run_bytes: u64) -> Result<(), String> {
    if file_bytes > MAX_ARTIFACT_BYTES {
        return Err(format!("单个产物超过 {} 字节上限", MAX_ARTIFACT_BYTES));
    }
    if run_bytes > MAX_RUN_ARTIFACT_BYTES {
        return Err(format!(
            "单次运行产物超过 {} 字节上限",
            MAX_RUN_ARTIFACT_BYTES
        ));
    }
    Ok(())
}

/// Returns whether a role has at least one valid bot assigned in the group.
/// 判断某角色是否在本群配置了有效机器人。
fn role_has_member(roles: &RoleAssignments, role: AgentRole, members: &[(String, String)]) -> bool {
    let ids: Vec<&str> = match role {
        AgentRole::Planner => vec![roles.planner_bot_id.trim()],
        AgentRole::Verifier => vec![roles.verifier_bot_id.trim()],
        AgentRole::Worker => roles
            .worker_bot_ids
            .iter()
            .map(|id| id.trim())
            .filter(|id| !id.is_empty())
            .collect(),
    };
    ids.into_iter()
        .any(|id| members.iter().any(|(mid, _)| mid == id))
}

/// Resolves the concrete bot that should receive a validated handoff.
/// 为通过校验的交接块解析实际接手的机器人。
pub fn select_handoff_bot(
    contract: &HandoffContract,
    ctx: &HandoffContext<'_>,
) -> Option<(String, String)> {
    let target = contract.to_bot_id.trim();
    if !target.is_empty() {
        return ctx.members.iter().find(|(id, _)| id == target).cloned();
    }
    let candidates: Vec<&str> = match contract.to_role {
        AgentRole::Planner => vec![ctx.roles.planner_bot_id.trim()],
        AgentRole::Verifier => vec![ctx.roles.verifier_bot_id.trim()],
        AgentRole::Worker => ctx
            .roles
            .worker_bot_ids
            .iter()
            .map(|id| id.trim())
            .collect(),
    };
    for id in candidates {
        if id.is_empty() || id == ctx.current_bot_id {
            continue;
        }
        if let Some(member) = ctx.members.iter().find(|(mid, _)| mid == id) {
            return Some(member.clone());
        }
    }
    None
}

/// Validates a parsed handoff contract against the eight deterministic rules (rules 2..8).
/// 按 8 条确定性规则中的第 2–8 条校验已解析的交接契约（第 1 条由 extract_handoff 完成）。
pub fn validate_handoff(
    contract: &HandoffContract,
    ctx: &HandoffContext<'_>,
) -> Result<(), String> {
    // Rule 2: role has a valid bot assignment inside this group.
    if !role_has_member(ctx.roles, contract.to_role, ctx.members) {
        return Err(format!(
            "群 {} 的角色 {:?} 没有有效机器人",
            ctx.group_id, contract.to_role
        ));
    }
    // Rule 3: explicit target must belong to the group and must not be the current bot.
    let target = contract.to_bot_id.trim();
    if !target.is_empty() {
        if !ctx.members.iter().any(|(id, _)| id == target) {
            return Err("指定接手机器人不属于本群".to_string());
        }
        if !ctx.current_bot_id.is_empty() && target == ctx.current_bot_id {
            return Err("禁止向自己派活".to_string());
        }
    }
    let Some((target_id, _)) = select_handoff_bot(contract, ctx) else {
        return Err("没有可用的非当前接手机器人".to_string());
    };
    if !ctx.current_bot_id.is_empty() && target_id == ctx.current_bot_id {
        return Err("禁止向自己派活".to_string());
    }
    // Rule 4: goal is concrete and bounded.
    let goal = contract.goal.trim();
    if goal.is_empty()
        || goal.chars().count() < 4
        || matches!(goal, "继续" | "继续推进" | "同上" | "照做" | "随便")
    {
        return Err("派活目标为空或过于空泛".to_string());
    }
    if goal.chars().count() > MAX_GOAL_CHARS {
        return Err(format!("派活目标超过 {} 字符上限", MAX_GOAL_CHARS));
    }
    // Rule 5: every artifact path stays inside artifacts/<run_id>/ and within byte limits.
    if contract.artifact_paths.len() > 16 {
        return Err("产物路径数量超过上限".to_string());
    }
    for path in &contract.artifact_paths {
        validate_artifact_path(path, ctx.artifact_root)?;
    }
    validate_artifact_bytes(ctx.artifact_file_bytes, ctx.artifact_run_bytes)?;
    // Rule 6: depth and node budget are not exceeded.
    if ctx.current_depth.saturating_add(1) > ctx.max_depth.max(1) {
        return Err("派活深度超过上限".to_string());
    }
    if ctx.node_count.saturating_add(1) > ctx.max_nodes.max(1) as usize {
        return Err("节点数量超过上限".to_string());
    }
    // Rule 7: dependencies may not refer to the current node or any ancestor.
    for dep in &contract.deps {
        let dep = dep.trim();
        if dep.is_empty() {
            return Err("依赖关系包含空 ID".to_string());
        }
        if (!ctx.current_node_id.is_empty() && dep == ctx.current_node_id)
            || ctx.ancestors.iter().any(|id| id == dep)
        {
            return Err("派活依赖形成环路".to_string());
        }
    }
    // Rule 8: automatic budget gates pass.
    if let Some(err) = &ctx.budget_error {
        return Err(format!("预算闸门拦截：{err}"));
    }
    Ok(())
}

/// Resolves a completion reply into a structured handoff or a legacy `@name` fallback.
/// 将完成回复解析为结构化交接或旧 `@成员名` 回退。
pub fn resolve_handoff(answer: &str, ctx: &HandoffContext<'_>) -> HandoffOutcome {
    match extract_handoff(answer) {
        HandoffParse::None => HandoffOutcome {
            source: HandoffSource::AtMention,
            contract: None,
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            reason: "非结构化交接：未检测到 isme-handoff 块".to_string(),
        },
        HandoffParse::Invalid(err) => HandoffOutcome {
            source: HandoffSource::Structured,
            contract: None,
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            reason: format!("交接校验未通过（规则 1）：{err}"),
        },
        HandoffParse::Valid(contract) => match validate_handoff(&contract, ctx) {
            Ok(()) => {
                let (target_bot_id, target_bot_name) =
                    select_handoff_bot(&contract, ctx).unwrap_or_default();
                HandoffOutcome {
                    source: HandoffSource::Structured,
                    contract: Some(contract),
                    target_bot_id,
                    target_bot_name,
                    reason: "结构化交接校验通过".to_string(),
                }
            }
            Err(err) => HandoffOutcome {
                source: HandoffSource::Structured,
                contract: None,
                target_bot_id: String::new(),
                target_bot_name: String::new(),
                reason: format!("交接校验未通过：{err}"),
            },
        },
    }
}

/// Returns the per-group coordination settings, falling back to defaults.
/// 读取某群的协调设置，缺省返回默认值。
pub fn config_for(file: &CoordinationFile, group_id: &str) -> GroupCoordinationConfig {
    file.groups.get(group_id).cloned().unwrap_or_default()
}

/// Stores per-group coordination settings after normalizing their bounds.
/// 规范化并保存某群的协调设置。
pub fn set_config(file: &mut CoordinationFile, group_id: &str, cfg: GroupCoordinationConfig) {
    let mut clean = cfg;
    clean.max_nodes = clean_max_nodes(clean.max_nodes);
    clean.max_depth = clean_max_depth(clean.max_depth);
    clean.max_rejects = clean_max_rejects(clean.max_rejects);
    clean.timeout_secs = clean_timeout_secs(clean.timeout_secs);
    clean.roles.planner_bot_id = config::clip_chars(clean.roles.planner_bot_id.trim(), 120);
    clean.roles.verifier_bot_id = config::clip_chars(clean.roles.verifier_bot_id.trim(), 120);
    clean
        .roles
        .worker_bot_ids
        .retain(|id| !id.trim().is_empty());
    file.groups
        .insert(config::clip_chars(group_id.trim(), 120), clean);
}

/// Appends one bounded event to the coordination timeline.
/// 向协调时间线追加一条有界事件。
pub fn push_event(
    file: &mut CoordinationFile,
    group_id: &str,
    chain_id: &str,
    kind: CoordinationEventKind,
    bot_name: &str,
    detail: &str,
    now: u64,
) {
    file.events.push(CoordinationEvent {
        id: config::new_session_id(),
        group_id: config::clip_chars(group_id.trim(), 120),
        chain_id: chain_id.to_string(),
        node_id: String::new(),
        at: now,
        kind,
        bot_name: config::clip_chars(bot_name.trim(), 80),
        detail: config::clip_chars(detail.trim(), MAX_DETAIL_CHARS),
    });
    trim_events(file);
}

/// Removes all settings, runs and events belonging to a deleted group.
/// 删除某群的全部协调设置、运行与交接事件（不自动删除磁盘产物，避免误删用户数据）。
pub fn remove_group(file: &mut CoordinationFile, group_id: &str) {
    file.groups.remove(group_id);
    file.runs.retain(|run| run.group_id != group_id);
    file.events.retain(|event| event.group_id != group_id);
}

/// Clears role assignments referencing a deleted bot and stops affected runs.
/// 清除已删除机器人的角色分配，并终止依赖该机器人的运行。
pub fn remove_bot(file: &mut CoordinationFile, bot_id: &str) {
    for cfg in file.groups.values_mut() {
        if cfg.roles.planner_bot_id == bot_id {
            cfg.roles.planner_bot_id.clear();
        }
        if cfg.roles.verifier_bot_id == bot_id {
            cfg.roles.verifier_bot_id.clear();
        }
        cfg.roles.worker_bot_ids.retain(|id| id != bot_id);
    }
    let affected: Vec<String> = file
        .runs
        .iter()
        .filter(|run| {
            run.status == RunStatus::Running
                && run
                    .nodes
                    .iter()
                    .any(|node| node.bot_id == bot_id && node.status.is_active())
        })
        .map(|run| run.id.clone())
        .collect();
    let now = crate::tasks::unix_now();
    for run_id in affected {
        stop_run(file, &run_id, StopReason::BotRemoved, "", now);
    }
}

/// Normalizes field lengths, bounds and retention limits before persistence.
/// 落盘前规范化字段长度、数值边界与保留条数。
pub fn sanitize(file: &mut CoordinationFile) {
    file.version = COORDINATION_VERSION;
    file.groups.retain(|id, _| !id.trim().is_empty());
    for cfg in file.groups.values_mut() {
        cfg.max_nodes = clean_max_nodes(cfg.max_nodes);
        cfg.max_depth = clean_max_depth(cfg.max_depth);
        cfg.max_rejects = clean_max_rejects(cfg.max_rejects);
        cfg.timeout_secs = clean_timeout_secs(cfg.timeout_secs);
        cfg.roles.planner_bot_id = config::clip_chars(cfg.roles.planner_bot_id.trim(), 120);
        cfg.roles.verifier_bot_id = config::clip_chars(cfg.roles.verifier_bot_id.trim(), 120);
        cfg.roles.worker_bot_ids.retain(|id| !id.trim().is_empty());
    }
    sanitize_runs(file);
    trim_events(file);
}

/// Normalizes bounded runs: deduplicates ids, clips fields, caps nodes and fixes stale states.
/// 规范化有界运行：ID 去重、字段裁剪、节点上限与过期状态修正。
fn sanitize_runs(file: &mut CoordinationFile) {
    let mut seen_runs = BTreeSet::new();
    file.runs.retain(|run| seen_runs.insert(run.id.clone()));
    for run in &mut file.runs {
        run.group_id = config::clip_chars(run.group_id.trim(), 120);
        run.group_name = config::clip_chars(run.group_name.trim(), 120);
        run.topic = config::clip_chars(run.topic.trim(), MAX_GOAL_CHARS);
        run.artifact_root = safe_artifact_root(&run.id);
        if run.artifact_root.is_empty() {
            run.artifact_root = safe_artifact_root("run");
        }
        let mut seen_nodes = BTreeSet::new();
        run.nodes.retain(|node| seen_nodes.insert(node.id.clone()));
        run.nodes.truncate(MAX_NODES_PER_RUN);
        for node in &mut run.nodes {
            node.run_id = run.id.clone();
            node.bot_id = config::clip_chars(node.bot_id.trim(), 120);
            node.bot_name = config::clip_chars(node.bot_name.trim(), 120);
            node.title = config::clip_chars(node.title.trim(), 120);
            node.goal = config::clip_chars(node.goal.trim(), MAX_GOAL_CHARS);
            node.acceptance = config::clip_chars(node.acceptance.trim(), 400);
            node.constraints = config::clip_chars(node.constraints.trim(), 400);
            node.result_summary = config::clip_chars(node.result_summary.trim(), MAX_SUMMARY_CHARS);
            node.error = config::clip_chars(node.error.trim(), MAX_SUMMARY_CHARS);
            node.linked_group_task_id = config::clip_chars(node.linked_group_task_id.trim(), 120);
            if let Some(art) = &mut node.artifact {
                art.path = config::clip_chars(art.path.trim(), 400);
                art.summary = config::clip_chars(art.summary.trim(), MAX_SUMMARY_CHARS);
                if validate_artifact_path(&art.path, &run.artifact_root).is_err() {
                    art.path.clear();
                }
            }
        }
        if run.status == RunStatus::Running && !run.nodes.iter().any(|node| node.status.is_active())
        {
            run.status = RunStatus::Done;
            run.stop_reason = StopReason::Completed;
        }
    }
    trim_runs(file);
}

/// Deduplicates events and keeps the most recent `MAX_EVENTS` by timestamp.
/// 对事件去重并按时间保留最近 MAX_EVENTS 条。
fn trim_events(file: &mut CoordinationFile) {
    let mut seen = BTreeSet::new();
    file.events.retain(|event| seen.insert(event.id.clone()));
    for event in &mut file.events {
        event.detail = config::clip_chars(event.detail.trim(), MAX_DETAIL_CHARS);
    }
    if file.events.len() > MAX_EVENTS {
        file.events.sort_by_key(|event| event.at);
        let excess = file.events.len() - MAX_EVENTS;
        file.events.drain(..excess);
    }
}

/// Loads `coordination.json` from the private config directory, falling back to empty on errors.
/// 从私有配置目录读取 `coordination.json`，损坏时回退为空且不覆盖原文件。
pub fn load(dir: &Path) -> CoordinationFile {
    let mut file = std::fs::read_to_string(dir.join(COORDINATION_FILE_NAME))
        .ok()
        .and_then(|text| serde_json::from_str::<CoordinationFile>(&text).ok())
        .unwrap_or_default();
    sanitize(&mut file);
    file
}

/// Atomically writes `coordination.json` with private permissions.
/// 以私有权限原子写入 `coordination.json`。
pub fn save(dir: &Path, file: &CoordinationFile) -> Result<(), String> {
    let mut clean = file.clone();
    sanitize(&mut clean);
    let text = serde_json::to_string_pretty(&clean).map_err(|err| err.to_string())?;
    config::write_private_json(dir, COORDINATION_FILE_NAME, &text)
}

/// Deterministic inputs for finishing one dispatched DAG node.
pub struct NodeCompletionContext<'a> {
    pub members: &'a [(String, String)],
    pub cfg: &'a GroupCoordinationConfig,
    pub budget_error: Option<String>,
    pub config_dir: &'a Path,
    pub now: u64,
}

/// Builds one bounded timeline event tied to a specific run and node.
/// 构造一条关联到运行与节点的有界时间线事件。
fn node_event(
    group_id: &str,
    run_id: &str,
    node_id: &str,
    kind: CoordinationEventKind,
    bot_name: &str,
    detail: &str,
    now: u64,
) -> CoordinationEvent {
    CoordinationEvent {
        id: config::new_session_id(),
        group_id: config::clip_chars(group_id.trim(), 120),
        chain_id: run_id.to_string(),
        node_id: node_id.to_string(),
        at: now,
        kind,
        bot_name: config::clip_chars(bot_name.trim(), 80),
        detail: config::clip_chars(detail.trim(), MAX_DETAIL_CHARS),
    }
}

/// Appends a timeline event and enforces the retention cap.
/// 追加时间线事件并裁剪保留条数。
fn push_node_event(file: &mut CoordinationFile, event: CoordinationEvent) {
    file.events.push(event);
    trim_events(file);
}

/// Returns a human-readable label for a stop reason.
/// 将终止原因转为简短中文标签。
fn stop_reason_label(reason: StopReason) -> &'static str {
    match reason {
        StopReason::None => "未终止",
        StopReason::Completed => "全部节点完成",
        StopReason::MaxNodes => "达到节点上限",
        StopReason::MaxDepth => "达到深度上限",
        StopReason::Budget => "预算闸门拦截",
        StopReason::Timeout => "运行超时",
        StopReason::ConsecutiveRejects => "连续驳回超限",
        StopReason::UserStopped => "用户已停止",
        StopReason::GroupRemoved => "群聊已删除",
        StopReason::BotRemoved => "关键机器人已删除",
    }
}

/// Returns a human-readable label for an agent role.
/// 将角色转为简短中文标签。
fn role_label(role: AgentRole) -> &'static str {
    match role {
        AgentRole::Planner => "规划",
        AgentRole::Worker => "执行",
        AgentRole::Verifier => "验收",
    }
}

/// Returns the currently active run in a group, if any.
/// 读取某群当前仍在运行的协调 run。
pub fn active_run<'a>(file: &'a CoordinationFile, group_id: &str) -> Option<&'a Run> {
    file.runs
        .iter()
        .find(|run| run.group_id == group_id && run.status == RunStatus::Running)
}

/// Returns one run by id.
/// 按 ID 读取某个协调 run。
pub fn run_by_id<'a>(file: &'a CoordinationFile, run_id: &str) -> Option<&'a Run> {
    if run_id.is_empty() {
        return None;
    }
    file.runs.iter().find(|run| run.id == run_id)
}

/// Returns the most recent timeline event for a group, used to mirror concise progress.
/// 读取某群最近一条协调事件，供群聊进度同步使用。
pub fn latest_event<'a>(
    file: &'a CoordinationFile,
    group_id: &str,
) -> Option<&'a CoordinationEvent> {
    file.events
        .iter()
        .rev()
        .find(|event| event.group_id == group_id)
}

/// Formats one concise progress line (≤120 characters of detail) for the transcript or strip.
/// 将协调事件格式化为不超过 120 字详情的简短进度行。
pub fn format_run_line(event: &CoordinationEvent, run: Option<&Run>) -> String {
    let head = match event.kind {
        CoordinationEventKind::RunStarted => "协调运行启动",
        CoordinationEventKind::NodeReady => "节点就绪",
        CoordinationEventKind::NodeClaimed => "节点接单",
        CoordinationEventKind::NodeDone => "节点完成",
        CoordinationEventKind::NodeFailed => "节点失败",
        CoordinationEventKind::VerificationPassed => "验收通过",
        CoordinationEventKind::VerificationFailed => "验收驳回",
        CoordinationEventKind::HandoffAccepted => "交接通过",
        CoordinationEventKind::HandoffRejected => "交接拒绝",
        CoordinationEventKind::PlanAccepted => "计划通过",
        CoordinationEventKind::PlanRejected => "计划拒绝",
        CoordinationEventKind::RunResumed => "续跑恢复",
        CoordinationEventKind::NodeManualRetry => "手动重试",
        CoordinationEventKind::RunStopped => "协调已停止",
        CoordinationEventKind::RunExhausted => "协调运行结束",
        CoordinationEventKind::NonStructuredHandoff => "非结构化交接",
    };
    let mut parts = vec![head.to_string()];
    if let Some(run) = run {
        let done = run
            .nodes
            .iter()
            .filter(|n| n.status == NodeStatus::Done)
            .count();
        parts.push(format!("节点 {}/{}", done, run.nodes.len()));
    }
    if !event.bot_name.is_empty() {
        parts.push(event.bot_name.clone());
    }
    if !event.detail.is_empty() {
        parts.push(event.detail.clone());
    }
    parts.join(" · ")
}

/// Selects a bot assigned to a role, excluding a specific bot id.
/// 按角色选择本群内可用的机器人，可排除指定 ID。
pub fn select_role_bot(
    roles: &RoleAssignments,
    role: AgentRole,
    members: &[(String, String)],
    exclude_bot_id: &str,
) -> Option<(String, String)> {
    let candidates: Vec<&str> = match role {
        AgentRole::Planner => vec![roles.planner_bot_id.trim()],
        AgentRole::Verifier => vec![roles.verifier_bot_id.trim()],
        AgentRole::Worker => roles.worker_bot_ids.iter().map(|id| id.trim()).collect(),
    };
    for id in candidates {
        if id.is_empty() || (!exclude_bot_id.is_empty() && id == exclude_bot_id) {
            continue;
        }
        if let Some(member) = members.iter().find(|(mid, _)| mid == id) {
            return Some(member.clone());
        }
    }
    None
}

/// Starts one bounded coordinated run for a user topic, creating the root DAG node.
/// 为用户主题启动一条有界协调运行，创建 DAG 根节点。
pub fn start_run(
    file: &mut CoordinationFile,
    group: &config::Group,
    topic: &str,
    members: &[(String, String)],
    now: u64,
) -> Option<Run> {
    let cfg = config_for(file, &group.id);
    if !cfg.enabled || members.is_empty() {
        return None;
    }
    let topic = config::clip_chars(topic.trim(), MAX_GOAL_CHARS);
    if topic.is_empty() {
        return None;
    }
    let root_role = if role_has_member(&cfg.roles, AgentRole::Planner, members) {
        AgentRole::Planner
    } else {
        AgentRole::Worker
    };
    let (bot_id, bot_name) = select_role_bot(&cfg.roles, root_role, members, "")?;
    let run_id = config::new_session_id();
    let artifact_root = safe_artifact_root(&run_id);
    let root_id = config::new_session_id();
    let root = Node {
        id: root_id.clone(),
        run_id: run_id.clone(),
        depth: 0,
        role: root_role,
        bot_id,
        bot_name: bot_name.clone(),
        title: format!("根节点 · {}", role_label(root_role)),
        goal: topic.clone(),
        acceptance: "给出可验证的结果；如需下游协作，在末尾输出 isme-handoff 围栏块".to_string(),
        status: NodeStatus::Ready,
        created_at: now,
        ..Default::default()
    };
    let run = Run {
        id: run_id.clone(),
        group_id: group.id.clone(),
        group_name: group.name.clone(),
        topic,
        status: RunStatus::Running,
        consecutive_rejects: 0,
        nodes: vec![root],
        artifact_root,
        created_at: now,
        updated_at: now,
        ..Default::default()
    };
    push_node_event(
        file,
        node_event(
            &group.id,
            &run_id,
            "",
            CoordinationEventKind::RunStarted,
            "",
            &format!("最多 {} 节点 / 深度 {}", cfg.max_nodes, cfg.max_depth),
            now,
        ),
    );
    push_node_event(
        file,
        node_event(
            &group.id,
            &run_id,
            &root_id,
            CoordinationEventKind::NodeReady,
            &bot_name,
            &format!(
                "{}：{}",
                role_label(root_role),
                config::clip_chars(&run.topic, 80)
            ),
            now,
        ),
    );
    file.runs.push(run.clone());
    trim_runs(file);
    Some(run)
}

/// Keeps at most `MAX_RUNS`, preferring running and most recently updated runs.
/// 保留最多 MAX_RUNS 条运行，优先保留运行中及最近更新的记录。
fn trim_runs(file: &mut CoordinationFile) {
    if file.runs.len() <= MAX_RUNS {
        return;
    }
    file.runs.sort_by_key(|run| {
        (
            std::cmp::Reverse(run.status == RunStatus::Running),
            std::cmp::Reverse(run.updated_at),
        )
    });
    file.runs.truncate(MAX_RUNS);
}

/// Returns nodes ready to be dispatched, ordered by depth and creation time.
/// 返回已就绪、可按深度顺序派发的节点。
pub fn ready_nodes(run: &Run) -> Vec<Node> {
    let mut ready: Vec<Node> = run
        .nodes
        .iter()
        .filter(|node| node.status == NodeStatus::Ready)
        .cloned()
        .collect();
    ready.sort_by_key(|node| (node.depth, node.created_at, node.id.clone()));
    ready
}

/// Marks a ready node as dispatched and links it to its group task id.
/// 将就绪节点标记为执行中，并绑定群任务 ID。
pub fn mark_dispatched(
    file: &mut CoordinationFile,
    run_id: &str,
    node_id: &str,
    group_task_id: &str,
    now: u64,
) -> bool {
    let Some(run) = file.runs.iter_mut().find(|run| run.id == run_id) else {
        return false;
    };
    let Some(node) = run
        .nodes
        .iter_mut()
        .find(|node| node.id == node_id && node.status == NodeStatus::Ready)
    else {
        return false;
    };
    node.status = NodeStatus::Running;
    node.linked_group_task_id = group_task_id.to_string();
    node.attempts = node.attempts.saturating_add(1);
    node.started_at = Some(now);
    run.updated_at = now;
    let group_id = run.group_id.clone();
    let bot_name = node.bot_name.clone();
    let title = node.title.clone();
    push_node_event(
        file,
        node_event(
            &group_id,
            run_id,
            node_id,
            CoordinationEventKind::NodeClaimed,
            &bot_name,
            &title,
            now,
        ),
    );
    true
}

/// Deterministically evaluates hard termination conditions before dispatching new work.
/// 在派发新节点前按优先级判定全部硬终止条件。
pub fn check_termination(
    file: &CoordinationFile,
    run_id: &str,
    now: u64,
    cfg: &GroupCoordinationConfig,
    budget_error: Option<&str>,
) -> Option<StopReason> {
    let run = run_by_id(file, run_id)?;
    if run.status != RunStatus::Running {
        return None;
    }
    if now.saturating_sub(run.created_at) > cfg.timeout_secs {
        return Some(StopReason::Timeout);
    }
    if budget_error.is_some() {
        return Some(StopReason::Budget);
    }
    if run.consecutive_rejects > cfg.max_rejects {
        return Some(StopReason::ConsecutiveRejects);
    }
    if run.nodes.iter().any(|node| node.depth > cfg.max_depth) {
        return Some(StopReason::MaxDepth);
    }
    let active = run
        .nodes
        .iter()
        .filter(|node| node.status.is_active())
        .count();
    let waiting = run
        .nodes
        .iter()
        .filter(|node| matches!(node.status, NodeStatus::Pending | NodeStatus::Ready))
        .count();
    if run.nodes.len() >= cfg.max_nodes as usize && waiting > 0 {
        return Some(StopReason::MaxNodes);
    }
    if active == 0 {
        return Some(StopReason::Completed);
    }
    None
}

/// Stops one run, cancels its active nodes and returns linked group task ids to cancel.
/// 终止一条运行，取消未定态节点并返回需要取消的群任务 ID。
pub fn stop_run(
    file: &mut CoordinationFile,
    run_id: &str,
    reason: StopReason,
    detail: &str,
    now: u64,
) -> Vec<String> {
    let Some(run) = file.runs.iter_mut().find(|run| run.id == run_id) else {
        return Vec::new();
    };
    if run.status != RunStatus::Running {
        return Vec::new();
    }
    let group_id = run.group_id.clone();
    run.status = reason.run_status();
    run.stop_reason = reason;
    run.updated_at = now;
    run.finished_at = Some(now);
    let mut cancelled = Vec::new();
    for node in &mut run.nodes {
        if node.status.is_active() {
            if node.status == NodeStatus::Running && !node.linked_group_task_id.is_empty() {
                cancelled.push(node.linked_group_task_id.clone());
            }
            node.status = NodeStatus::Cancelled;
            node.finished_at = Some(now);
        }
    }
    let kind = if reason == StopReason::Completed {
        CoordinationEventKind::RunExhausted
    } else {
        CoordinationEventKind::RunStopped
    };
    let note = if detail.trim().is_empty() {
        stop_reason_label(reason).to_string()
    } else {
        format!("{}：{}", stop_reason_label(reason), detail.trim())
    };
    push_node_event(
        file,
        node_event(
            &group_id,
            run_id,
            "",
            kind,
            "",
            &config::clip_chars(&note, MAX_DETAIL_CHARS),
            now,
        ),
    );
    cancelled
}

/// Stops all running coordinated runs in a group.
/// 停止某群全部正在运行的协调 run。
pub fn stop_group(
    file: &mut CoordinationFile,
    group_id: &str,
    reason: StopReason,
    now: u64,
) -> Vec<String> {
    let run_ids: Vec<String> = file
        .runs
        .iter()
        .filter(|run| run.group_id == group_id && run.status == RunStatus::Running)
        .map(|run| run.id.clone())
        .collect();
    let mut cancelled = Vec::new();
    for run_id in run_ids {
        cancelled.extend(stop_run(file, &run_id, reason, "", now));
    }
    cancelled
}

/// Summary of reconciling persisted coordination state after an application restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResumeOutcome {
    pub resumed_runs: Vec<String>,
    pub resumed_groups: Vec<String>,
    pub cancelled_tasks: Vec<String>,
    pub resumed_nodes: usize,
}

/// Reconciles persisted runs with group tasks left by a previous process.
/// `Done` nodes and their artifacts are preserved; stale `Running` nodes return to
/// `Ready`, their obsolete group tasks are cancelled, and satisfied `Pending` nodes
/// are promoted so the next scheduler tick resumes exactly from ready nodes.
/// 对账重启前的运行与群任务：保留已 Done 节点与产物，将过期 Running 节点退回 Ready、
/// 取消关联旧群任务并提升依赖满足的 Pending 节点，由下一轮调度从就绪节点续跑。
pub fn resume_on_startup(
    file: &mut CoordinationFile,
    group_tasks: &mut group_task::GroupTasksFile,
    me_queues: &mut group_task::MeQueuesFile,
    now: u64,
) -> ResumeOutcome {
    let mut outcome = ResumeOutcome::default();
    let run_ids: Vec<String> = file
        .runs
        .iter()
        .filter(|run| run.status == RunStatus::Running)
        .map(|run| run.id.clone())
        .collect();
    for run_id in run_ids {
        let Some(run) = run_by_id(file, &run_id).cloned() else {
            continue;
        };
        let enabled = file
            .groups
            .get(&run.group_id)
            .is_some_and(|cfg| cfg.enabled);
        if !enabled {
            outcome.cancelled_tasks.extend(stop_run(
                file,
                &run_id,
                StopReason::UserStopped,
                "",
                now,
            ));
            continue;
        }
        let mut stale_tasks = Vec::new();
        let mut reset = 0usize;
        if let Some(run_mut) = file.runs.iter_mut().find(|item| item.id == run_id) {
            for node in &mut run_mut.nodes {
                if node.status == NodeStatus::Running {
                    if !node.linked_group_task_id.is_empty() {
                        stale_tasks.push(node.linked_group_task_id.clone());
                    }
                    node.status = NodeStatus::Ready;
                    node.linked_group_task_id.clear();
                    node.started_at = None;
                    reset += 1;
                }
            }
            run_mut.updated_at = now;
        }
        for job in &mut group_tasks.tasks {
            if stale_tasks.contains(&job.id) {
                job.status = group_task::GroupTaskStatus::Cancelled;
                job.finished_at = Some(now);
                outcome.cancelled_tasks.push(job.id.clone());
                group_task::release_me_item_for_group_task(me_queues, &job.id);
            }
        }
        promote_ready_nodes(file, &run_id, now);
        if reset > 0 {
            push_node_event(
                file,
                node_event(
                    &run.group_id,
                    &run_id,
                    "",
                    CoordinationEventKind::RunResumed,
                    "",
                    &format!("重启续跑：{} 个执行中节点回到就绪", reset),
                    now,
                ),
            );
            outcome.resumed_runs.push(run_id);
            if !outcome.resumed_groups.contains(&run.group_id) {
                outcome.resumed_groups.push(run.group_id);
            }
            outcome.resumed_nodes += reset;
        }
    }
    outcome
}

/// Summary of a user-initiated single-node retry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ManualRetryOutcome {
    pub run_id: String,
    pub node_id: String,
    pub bot_name: String,
    pub cancelled_tasks: Vec<String>,
}

/// Inputs required to manually retry one terminal DAG node.
pub struct ManualRetryRequest<'a> {
    pub group_tasks: &'a mut group_task::GroupTasksFile,
    pub me_queues: &'a mut group_task::MeQueuesFile,
    pub config_dir: &'a Path,
    pub run_id: &'a str,
    pub node_id: &'a str,
    pub members: &'a [(String, String)],
    pub now: u64,
}

/// Manually retries a single terminal node in place without touching any other node.
/// Reopens a finished run with a fresh timeout window and clears the consecutive rejection
/// counter, while preserving every `Done` dependency and its artifact.
/// 手动原地重试单个终态节点，不重跑其它节点与已 Done 的依赖；必要时重开已结束的运行并刷新超时窗口。
pub fn retry_node(
    file: &mut CoordinationFile,
    req: ManualRetryRequest<'_>,
) -> Result<ManualRetryOutcome, String> {
    let ManualRetryRequest {
        group_tasks,
        me_queues,
        config_dir,
        run_id,
        node_id,
        members,
        now,
    } = req;
    let run_pos = file
        .runs
        .iter()
        .position(|run| run.id == run_id)
        .ok_or_else(|| "协调运行不存在".to_string())?;
    let group_id = file.runs[run_pos].group_id.clone();
    if !file.groups.get(&group_id).is_some_and(|cfg| cfg.enabled) {
        return Err("该群协调运行未开启".to_string());
    }
    if let Some(active) = active_run(file, &group_id)
        && active.id != run_id
    {
        return Err("该群已有活跃协调运行，请先停止".to_string());
    }
    let node_pos = file.runs[run_pos]
        .nodes
        .iter()
        .position(|node| node.id == node_id)
        .ok_or_else(|| "节点不存在".to_string())?;
    let node = file.runs[run_pos].nodes[node_pos].clone();
    if node.status.is_active() {
        return Err("节点尚未定态，无需重试".to_string());
    }
    let done_ids: BTreeSet<String> = file.runs[run_pos]
        .nodes
        .iter()
        .filter(|item| item.status == NodeStatus::Done)
        .map(|item| item.id.clone())
        .collect();
    if !node.deps.iter().all(|dep| done_ids.contains(dep)) {
        return Err("依赖节点尚未完成，请先重试上游节点".to_string());
    }
    let cfg = config_for(file, &group_id);
    let (bot_id, bot_name) = members
        .iter()
        .find(|(id, _)| id == &node.bot_id)
        .cloned()
        .or_else(|| select_role_bot(&cfg.roles, node.role, members, ""))
        .ok_or_else(|| "原执行机器人已离开本群，且没有同角色候选".to_string())?;

    // A retried node keeps its id, so the previous SUMMARY.md must not be mistaken for the new result.
    let rel_dir = node_artifact_dir(&file.runs[run_pos].artifact_root, &node.id);
    if !rel_dir.contains("..") {
        match std::fs::remove_file(config_dir.join(&rel_dir).join("SUMMARY.md")) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("清理旧节点产物失败：{err}")),
        }
    }

    let mut cancelled_tasks = Vec::new();
    if !node.linked_group_task_id.is_empty() {
        let linked = &node.linked_group_task_id;
        for job in &mut group_tasks.tasks {
            if job.id == *linked && job.status == group_task::GroupTaskStatus::Queued {
                job.status = group_task::GroupTaskStatus::Cancelled;
                job.finished_at = Some(now);
                cancelled_tasks.push(job.id.clone());
                group_task::release_me_item_for_group_task(me_queues, &job.id);
            }
        }
    }

    let was_running = file.runs[run_pos].status == RunStatus::Running;
    {
        let run = &mut file.runs[run_pos];
        if !was_running {
            run.status = RunStatus::Running;
            run.stop_reason = StopReason::None;
            run.finished_at = None;
            run.created_at = now;
        }
        run.consecutive_rejects = 0;
        let target = &mut run.nodes[node_pos];
        target.status = NodeStatus::Ready;
        target.bot_id = bot_id;
        target.bot_name = bot_name.clone();
        target.linked_group_task_id.clear();
        target.started_at = None;
        target.finished_at = None;
        target.error.clear();
        target.artifact = None;
        target.result_summary.clear();
        run.updated_at = now;
    }
    push_node_event(
        file,
        node_event(
            &group_id,
            run_id,
            node_id,
            CoordinationEventKind::NodeManualRetry,
            &bot_name,
            &format!("手动重试：{}", config::clip_chars(&node.title, 90)),
            now,
        ),
    );
    Ok(ManualRetryOutcome {
        run_id: run_id.to_string(),
        node_id: node_id.to_string(),
        bot_name,
        cancelled_tasks,
    })
}

/// Reads the first line of a verifier answer: PASS or FAIL <reason>.
/// 只认验收回复首行的 PASS / FAIL 标记，不采信自然语言结论。
pub fn extract_verdict(answer: &str) -> Verdict {
    let visible = strip_handoff_fence(answer);
    let first = visible
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_string();
    let upper = first.to_ascii_uppercase();
    if upper == "PASS"
        || upper.starts_with("PASS ")
        || upper.starts_with("PASS:")
        || upper.starts_with("PASS（")
        || upper.starts_with("PASS(")
    {
        Verdict::Pass
    } else {
        let reason = if upper == "FAIL"
            || upper.starts_with("FAIL ")
            || upper.starts_with("FAIL:")
            || upper.starts_with("FAIL（")
            || upper.starts_with("FAIL(")
        {
            first
        } else {
            "验收节点未按首行 PASS/FAIL 输出结论".to_string()
        };
        Verdict::Fail(config::clip_chars(&reason, MAX_DETAIL_CHARS))
    }
}

/// Builds a safe relative artifact directory for one node.
/// 构造某节点的安全相对产物目录。
pub fn node_artifact_dir(artifact_root: &str, node_id: &str) -> String {
    let clean: String = node_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    format!(
        "{}/{}",
        artifact_root.trim().trim_end_matches('/'),
        if clean.is_empty() { "node" } else { &clean }
    )
}

/// Creates a 0700 artifact directory for a node inside the private config directory.
/// 在私有配置目录下为节点创建 0700 产物目录。
pub fn prepare_artifact_dir(
    config_dir: &Path,
    artifact_root: &str,
    node_id: &str,
) -> Result<String, String> {
    let rel = node_artifact_dir(artifact_root, node_id);
    if rel.contains("..") {
        return Err("产物目录包含非法路径".to_string());
    }
    let abs = config_dir.join(&rel);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    builder.mode(0o700);
    builder
        .create(&abs)
        .map_err(|err| format!("创建产物目录失败：{err}"))?;
    Ok(rel)
}

/// Measures the largest single artifact file and total bytes of one run's artifacts.
/// 统计单次运行中最大单文件与全部产物字节数。
pub fn measure_artifacts(config_dir: &Path, artifact_root: &str) -> (u64, u64) {
    let root = config_dir.join(artifact_root.trim().trim_start_matches('/'));
    let mut max_file = 0u64;
    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 512 {
                return (
                    max_file.max(MAX_ARTIFACT_BYTES),
                    total.max(MAX_RUN_ARTIFACT_BYTES),
                );
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                let size = meta.len();
                max_file = max_file.max(size);
                total = total.saturating_add(size);
            }
        }
    }
    (max_file, total)
}

/// Deterministic 64-bit FNV-1a hex digest without extra dependencies.
/// 无额外依赖的 64 位 FNV-1a 摘要（用于展示产物指纹）。
fn artifact_digest(text: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3u64);
    }
    format!("{hash:016x}")
}

/// Reads a node's `SUMMARY.md` artifact, falling back to a clipped copy of the reply.
/// 读取节点产物目录中的 SUMMARY.md，缺省时退回回复短摘要。
pub fn read_artifact_summary(
    config_dir: &Path,
    artifact_root: &str,
    node_id: &str,
    fallback_answer: &str,
) -> ArtifactRef {
    let rel_dir = node_artifact_dir(artifact_root, node_id);
    let summary_path = config_dir.join(&rel_dir).join("SUMMARY.md");
    if let Ok(bytes) = std::fs::read(&summary_path)
        && bytes.len() as u64 <= MAX_ARTIFACT_BYTES
    {
        let text = String::from_utf8_lossy(&bytes);
        return ArtifactRef {
            path: format!("{rel_dir}/SUMMARY.md"),
            sha256: artifact_digest(&text),
            summary: config::clip_chars(
                &group_task::short_summary(&text, MAX_SUMMARY_CHARS),
                MAX_SUMMARY_CHARS,
            ),
        };
    }
    ArtifactRef {
        path: String::new(),
        sha256: String::new(),
        summary: config::clip_chars(
            &group_task::short_summary(fallback_answer, MAX_SUMMARY_CHARS),
            MAX_SUMMARY_CHARS,
        ),
    }
}

/// Builds the bounded prompt for one DAG node: topic, upstream pointers and node goal only.
/// 只注入原始主题、上游产物指针与当前节点目标，禁止注入群聊全文。
pub fn build_node_prompt(run: &Run, node: &Node, cfg: &GroupCoordinationConfig) -> String {
    let mut out = String::new();
    out.push_str(&format!("多 Agent 协调运行 {}\n", run.id));
    out.push_str(&format!(
        "原始任务：{}\n",
        config::clip_chars(&run.topic, 800)
    ));
    out.push_str(&format!(
        "当前节点：{}（角色 {}，深度 {}）\n",
        config::clip_chars(&node.title, 80),
        role_label(node.role),
        node.depth
    ));
    out.push_str(&format!(
        "目标：{}\n",
        config::clip_chars(&node.goal, MAX_GOAL_CHARS)
    ));
    if !node.acceptance.is_empty() {
        out.push_str(&format!(
            "验收标准：{}\n",
            config::clip_chars(&node.acceptance, 400)
        ));
    }
    if !node.constraints.is_empty() {
        out.push_str(&format!(
            "约束：{}\n",
            config::clip_chars(&node.constraints, 400)
        ));
    }
    let upstream: Vec<&Node> = run
        .nodes
        .iter()
        .filter(|up| node.deps.contains(&up.id) && up.status == NodeStatus::Done)
        .collect();
    if !upstream.is_empty() {
        out.push_str("上游产物（仅路径与摘要，不传群聊全文）：\n");
        for up in upstream {
            let pointer = up
                .artifact
                .as_ref()
                .map(|art| {
                    if art.path.is_empty() {
                        format!(
                            "摘要：{}",
                            config::clip_chars(&art.summary, MAX_SUMMARY_CHARS)
                        )
                    } else {
                        format!(
                            "{} | 摘要：{}",
                            art.path,
                            config::clip_chars(&art.summary, MAX_SUMMARY_CHARS)
                        )
                    }
                })
                .unwrap_or_else(|| "无产物文件".to_string());
            out.push_str(&format!(
                "- {}（{}）：{} | 验收：{}\n",
                up.id,
                role_label(up.role),
                pointer,
                config::clip_chars(&up.acceptance, 200)
            ));
        }
    }
    let rel_dir = node_artifact_dir(&run.artifact_root, &node.id);
    out.push_str(&format!(
        "请将本节点简要结果写入相对配置目录的 {}/SUMMARY.md（≤{} 字节）。\n",
        rel_dir, MAX_ARTIFACT_BYTES
    ));
    if node.role == AgentRole::Verifier {
        out.push_str(VERIFIER_INSTRUCTION);
        out.push('\n');
    } else if node.role == AgentRole::Planner {
        let remaining = cfg
            .max_nodes
            .saturating_sub(run.nodes.len() as u32)
            .min(MAX_PLAN_NODES as u32);
        let max_depth = cfg.max_depth.saturating_sub(node.depth.saturating_add(1));
        out.push_str(&format!(
            "请直接输出一个 ```isme-plan``` JSON 围栏块规划多节点 DAG：{{\"nodes\":[{{\"id\":\"n1\",\"role\":\"worker\",\"goal\":\"具体目标\",\"done_when\":\"可验证标准\",\"deps\":[]}}]}}。\
             id 仅在本计划内标识依赖（可用字母/数字/_/-），deps 可引用计划内 id 或已完成节点 id；\
             role 取 planner / worker / verifier，可选 to_bot_id / constraints / artifact_paths。\
             本次最多 {remaining} 个节点、额外深度不超过 {max_depth}，不得成环、不得空泛目标、产物路径须位于 {}/ 内。\
             仅输出规划，不宣称任务已闭环；无下游需求时不输出围栏块。\n",
            run.artifact_root
        ));
    } else {
        out.push_str(
            "若需下游协作，在回复末尾输出一个 ```isme-handoff``` JSON 围栏块（to_role / to_bot_id / goal / artifact_paths / done_when / constraints / deps）；没有下游需求则不要输出该块。\n",
        );
    }
    config::clip_chars(out.trim(), group_task::MAX_GROUP_MESSAGE_CHARS)
}

/// Builds the ancestor chain of a node for cycle detection.
/// 构造节点的祖先链，供环路检测使用。
fn ancestors_of(run: &Run, node: &Node) -> Vec<String> {
    let mut ancestors = Vec::new();
    let mut cursor = node.parent_id.clone();
    let mut guard = 0usize;
    while !cursor.is_empty() && guard < MAX_NODES_PER_RUN {
        guard += 1;
        let Some(parent) = run.nodes.iter().find(|n| n.id == cursor) else {
            break;
        };
        ancestors.push(parent.id.clone());
        cursor = parent.parent_id.clone();
    }
    ancestors
}

/// Collects valid handoff context from the current run state.
/// 从当前运行状态组装交接校验上下文。
fn handoff_context<'a>(
    run: &'a Run,
    node: &'a Node,
    ancestors: &'a [String],
    completion: &'a NodeCompletionContext<'a>,
    file_bytes: u64,
    run_bytes: u64,
) -> HandoffContext<'a> {
    HandoffContext {
        group_id: &run.group_id,
        members: completion.members,
        roles: &completion.cfg.roles,
        current_bot_id: &node.bot_id,
        current_node_id: &node.id,
        ancestors,
        current_depth: node.depth,
        node_count: run.nodes.len(),
        max_depth: completion.cfg.max_depth,
        max_nodes: completion.cfg.max_nodes,
        artifact_root: &run.artifact_root,
        artifact_file_bytes: file_bytes,
        artifact_run_bytes: run_bytes,
        budget_error: completion.budget_error.clone(),
    }
}

/// Deterministic topology of one Planner plan: per-spec depths and local-id lookup.
struct PlanTopology {
    depths: Vec<u32>,
    local_ids: BTreeMap<String, usize>,
}

/// Computes a deterministic topological order and depth for every node in a plan.
/// 计算计划内各节点的拓扑顺序与深度，返回局部依赖下标、深度与局部 ID 映射。
fn plan_topology(plan: &PlanContract, run: &Run, planner: &Node) -> Result<PlanTopology, String> {
    let mut local_ids: BTreeMap<String, usize> = BTreeMap::new();
    for (index, spec) in plan.nodes.iter().enumerate() {
        let id = spec.id.trim();
        if id.is_empty() || id.chars().count() > MAX_PLAN_ID_CHARS {
            return Err(format!("计划节点 ID 为空或超过 {MAX_PLAN_ID_CHARS} 字符"));
        }
        if !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("计划节点 ID 包含非法字符：{id}"));
        }
        if local_ids.insert(id.to_string(), index).is_some() {
            return Err(format!("计划节点 ID 重复：{id}"));
        }
    }
    let mut local_deps: Vec<Vec<usize>> = Vec::with_capacity(plan.nodes.len());
    let mut external_dep_depth: Vec<u32> = Vec::with_capacity(plan.nodes.len());
    for spec in &plan.nodes {
        let mut deps = Vec::new();
        let mut ext_depth = None::<u32>;
        for dep in &spec.deps {
            let dep = dep.trim();
            if dep.is_empty() {
                return Err("计划依赖关系包含空 ID".to_string());
            }
            if let Some(&index) = local_ids.get(dep) {
                if !deps.contains(&index) {
                    deps.push(index);
                }
            } else {
                let depth = if dep == planner.id {
                    Some(planner.depth)
                } else {
                    run.nodes
                        .iter()
                        .find(|node| node.id == dep && node.status == NodeStatus::Done)
                        .map(|node| node.depth)
                };
                let Some(depth) = depth else {
                    return Err(format!("计划依赖引用未知或未完成节点：{dep}"));
                };
                ext_depth = Some(ext_depth.map_or(depth, |prev: u32| prev.max(depth)));
            }
        }
        local_deps.push(deps);
        external_dep_depth.push(ext_depth.unwrap_or(planner.depth));
    }
    let count = plan.nodes.len();
    let mut depths = vec![0u32; count];
    let mut resolved = vec![false; count];
    let mut remaining = count;
    while remaining > 0 {
        let mut progressed = false;
        for index in 0..count {
            if resolved[index] || !local_deps[index].iter().all(|&dep| resolved[dep]) {
                continue;
            }
            let local_max = local_deps[index]
                .iter()
                .map(|&dep| depths[dep])
                .max()
                .unwrap_or(0);
            depths[index] = local_max.max(external_dep_depth[index]).saturating_add(1);
            resolved[index] = true;
            remaining -= 1;
            progressed = true;
        }
        if !progressed {
            return Err("计划 DAG 存在环路".to_string());
        }
    }
    Ok(PlanTopology { depths, local_ids })
}

/// Validates a Planner `isme-plan` proposal against role, target, goal, artifact,
/// budget, node-count, depth and cycle constraints before any node is created.
/// 在建立任何节点前按角色、目标、产物、预算、节点上限、深度与环路约束校验规划。
pub fn validate_plan(
    plan: &PlanContract,
    run: &Run,
    planner: &Node,
    ctx: &NodeCompletionContext<'_>,
) -> Result<(), String> {
    if plan.nodes.is_empty() {
        return Err("计划节点列表为空".to_string());
    }
    if plan.nodes.len() > MAX_PLAN_NODES {
        return Err(format!("计划节点数量超过 {MAX_PLAN_NODES} 上限"));
    }
    let node_cap = (ctx.cfg.max_nodes as usize).min(MAX_NODES_PER_RUN);
    if run.nodes.len().saturating_add(plan.nodes.len()) > node_cap {
        return Err("计划节点数量超过上限".to_string());
    }
    let topology = plan_topology(plan, run, planner)?;
    for depth in &topology.depths {
        if *depth > ctx.cfg.max_depth {
            return Err("计划 DAG 深度超过上限".to_string());
        }
    }
    let (max_file, run_bytes) = measure_artifacts(ctx.config_dir, &run.artifact_root);
    let ancestors = ancestors_of(run, planner);
    let mut handoff_ctx = handoff_context(run, planner, &ancestors, ctx, max_file, run_bytes);
    handoff_ctx.max_nodes = node_cap.min(u32::MAX as usize) as u32;
    for (index, spec) in plan.nodes.iter().enumerate() {
        let contract = HandoffContract {
            to_role: spec.role,
            to_bot_id: spec.to_bot_id.clone(),
            goal: spec.goal.clone(),
            artifact_paths: spec.artifact_paths.clone(),
            done_when: spec.done_when.clone(),
            constraints: spec.constraints.clone(),
            deps: Vec::new(),
        };
        handoff_ctx.current_depth = topology.depths[index].saturating_sub(1);
        handoff_ctx.node_count = run.nodes.len().saturating_add(index);
        if let Err(err) = validate_handoff(&contract, &handoff_ctx) {
            return Err(format!("计划第 {} 个节点未通过校验：{err}", index + 1));
        }
    }
    Ok(())
}

/// Selects a role bot for a plan node, rotating across eligible bots for parallel branches.
/// 为计划节点按角色选机器人，并在多个候选间轮转以支持并行分支。
fn select_plan_bot(
    roles: &RoleAssignments,
    role: AgentRole,
    members: &[(String, String)],
    exclude_bot_id: &str,
    seq: usize,
) -> Option<(String, String)> {
    let base: Vec<&str> = match role {
        AgentRole::Planner => vec![roles.planner_bot_id.trim()],
        AgentRole::Verifier => vec![roles.verifier_bot_id.trim()],
        AgentRole::Worker => roles.worker_bot_ids.iter().map(|id| id.trim()).collect(),
    };
    let candidates: Vec<&str> = base
        .into_iter()
        .filter(|id| {
            !id.is_empty() && id != &exclude_bot_id && members.iter().any(|(mid, _)| mid == id)
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let start = seq % candidates.len();
    for offset in 0..candidates.len() {
        let id = candidates[(start + offset) % candidates.len()];
        if let Some(member) = members.iter().find(|(mid, _)| mid == id) {
            return Some(member.clone());
        }
    }
    None
}

/// Validates and creates all DAG nodes proposed by one Planner `isme-plan` fence.
/// 校验并一次性建立规划围栏提出的全部 DAG 节点。
pub fn create_plan_nodes(
    run: &mut Run,
    plan: &PlanContract,
    planner: &Node,
    ctx: &NodeCompletionContext<'_>,
) -> Result<Vec<Node>, String> {
    let run_snapshot = run.clone();
    validate_plan(plan, &run_snapshot, planner, ctx)?;
    let topology = plan_topology(plan, &run_snapshot, planner)?;
    let mut real_ids: Vec<String> = Vec::with_capacity(plan.nodes.len());
    for _ in 0..plan.nodes.len() {
        real_ids.push(config::new_session_id());
    }
    let mut role_seq: BTreeMap<AgentRole, usize> = BTreeMap::new();
    let mut created = Vec::with_capacity(plan.nodes.len());
    for (index, spec) in plan.nodes.iter().enumerate() {
        let (bot_id, bot_name) = if !spec.to_bot_id.trim().is_empty() {
            ctx.members
                .iter()
                .find(|(id, _)| id == spec.to_bot_id.trim())
                .cloned()
        } else {
            let seq = role_seq.entry(spec.role).or_insert(0);
            let chosen = select_plan_bot(
                &ctx.cfg.roles,
                spec.role,
                ctx.members,
                &planner.bot_id,
                *seq,
            );
            *seq = seq.saturating_add(1);
            chosen
        }
        .ok_or_else(|| "计划节点没有可用的接手机器人".to_string())?;
        let mut deps: Vec<String> = Vec::new();
        for dep in &spec.deps {
            let dep = dep.trim();
            let resolved = topology
                .local_ids
                .get(dep)
                .map(|&idx| real_ids[idx].clone())
                .unwrap_or_else(|| dep.to_string());
            if !deps.contains(&resolved) {
                deps.push(resolved);
            }
        }
        deps.sort();
        let node = Node {
            id: real_ids[index].clone(),
            run_id: run.id.clone(),
            parent_id: planner.id.clone(),
            depth: topology.depths[index],
            role: spec.role,
            bot_id,
            bot_name,
            title: format!(
                "{} · {}",
                role_label(spec.role),
                config::clip_chars(&spec.goal, 60)
            ),
            goal: config::clip_chars(&spec.goal, MAX_GOAL_CHARS),
            acceptance: config::clip_chars(&spec.done_when, 400),
            constraints: config::clip_chars(&spec.constraints, 400),
            artifact_paths: spec
                .artifact_paths
                .iter()
                .map(|path| config::clip_chars(path, 400))
                .collect(),
            deps: deps.clone(),
            status: if deps.is_empty() {
                NodeStatus::Ready
            } else {
                NodeStatus::Pending
            },
            created_at: ctx.now,
            ..Default::default()
        };
        run.nodes.push(node.clone());
        created.push(node);
    }
    run.updated_at = ctx.now;
    Ok(created)
}

/// Creates one downstream node from a validated handoff contract.
/// 依据通过校验的交接契约创建下游 DAG 节点。
fn create_downstream_node(
    run: &mut Run,
    parent: &Node,
    contract: &HandoffContract,
    cfg: &GroupCoordinationConfig,
    members: &[(String, String)],
    now: u64,
) -> Result<Node, String> {
    let (bot_id, bot_name) = select_role_bot(&cfg.roles, contract.to_role, members, &parent.bot_id)
        .or_else(|| {
            if contract.to_bot_id.is_empty() {
                members.iter().find(|(id, _)| id != &parent.bot_id).cloned()
            } else {
                None
            }
        })
        .ok_or_else(|| "没有可用的下游接手机器人".to_string())?;
    if run.nodes.len().saturating_add(1) > cfg.max_nodes as usize {
        return Err("达到节点数量上限".to_string());
    }
    let mut deps: Vec<String> = contract
        .deps
        .iter()
        .map(|dep| dep.trim().to_string())
        .filter(|dep| !dep.is_empty() && run.nodes.iter().any(|n| &n.id == dep))
        .collect();
    deps.sort();
    deps.dedup();
    let dep_depth = deps
        .iter()
        .map(|dep| {
            run.nodes
                .iter()
                .find(|n| &n.id == dep)
                .map(|n| n.depth)
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(parent.depth);
    let depth = if deps.is_empty() {
        parent.depth.saturating_add(1)
    } else {
        dep_depth.saturating_add(1)
    };
    if depth > cfg.max_depth {
        return Err("达到 DAG 深度上限".to_string());
    }
    let node = Node {
        id: config::new_session_id(),
        run_id: run.id.clone(),
        parent_id: parent.id.clone(),
        depth,
        role: contract.to_role,
        bot_id,
        bot_name: bot_name.clone(),
        title: format!(
            "{} · {}",
            role_label(contract.to_role),
            config::clip_chars(&contract.goal, 60)
        ),
        goal: config::clip_chars(&contract.goal, MAX_GOAL_CHARS),
        acceptance: config::clip_chars(&contract.done_when, 400),
        constraints: config::clip_chars(&contract.constraints, 400),
        artifact_paths: contract
            .artifact_paths
            .iter()
            .map(|path| config::clip_chars(path, 400))
            .collect(),
        deps: deps.clone(),
        status: if deps.is_empty() {
            NodeStatus::Ready
        } else {
            NodeStatus::Pending
        },
        created_at: now,
        ..Default::default()
    };
    run.nodes.push(node.clone());
    run.updated_at = now;
    Ok(node)
}

/// Creates a retry node carrying the previous goal plus the rejection reason.
/// 创建携带驳回原因的重试节点。
fn create_retry_node(
    run: &mut Run,
    original: &Node,
    reason: &str,
    cfg: &GroupCoordinationConfig,
    members: &[(String, String)],
    now: u64,
) -> Option<Node> {
    if run.nodes.len().saturating_add(1) > cfg.max_nodes as usize {
        return None;
    }
    let bot = members
        .iter()
        .find(|(id, _)| id == &original.bot_id)
        .cloned()
        .or_else(|| select_role_bot(&cfg.roles, original.role, members, ""));
    let (bot_id, bot_name) = bot?;
    let goal = config::clip_chars(
        &format!("{}\n\n重试原因：{}", original.goal, reason),
        MAX_GOAL_CHARS,
    );
    let node = Node {
        id: config::new_session_id(),
        run_id: run.id.clone(),
        parent_id: original.parent_id.clone(),
        depth: original.depth,
        role: original.role,
        bot_id,
        bot_name: bot_name.clone(),
        title: format!("重试 · {}", role_label(original.role)),
        goal,
        acceptance: original.acceptance.clone(),
        constraints: original.constraints.clone(),
        status: NodeStatus::Ready,
        attempts: 0,
        created_at: now,
        ..Default::default()
    };
    run.nodes.push(node.clone());
    run.updated_at = now;
    Some(node)
}

/// Promotes pending nodes whose dependencies are all done into ready nodes.
/// 将依赖全部完成的 Pending 节点提升为 Ready。
fn promote_ready_nodes(file: &mut CoordinationFile, run_id: &str, now: u64) {
    let Some(run) = file.runs.iter_mut().find(|run| run.id == run_id) else {
        return;
    };
    let done_ids: BTreeSet<String> = run
        .nodes
        .iter()
        .filter(|node| node.status == NodeStatus::Done)
        .map(|node| node.id.clone())
        .collect();
    let mut promoted = Vec::new();
    for node in &mut run.nodes {
        if node.status == NodeStatus::Pending && node.deps.iter().all(|dep| done_ids.contains(dep))
        {
            node.status = NodeStatus::Ready;
            promoted.push((node.id.clone(), node.bot_name.clone(), node.title.clone()));
        }
    }
    let group_id = run.group_id.clone();
    let run_id = run.id.clone();
    for (node_id, bot_name, title) in promoted {
        push_node_event(
            file,
            node_event(
                &group_id,
                &run_id,
                &node_id,
                CoordinationEventKind::NodeReady,
                &bot_name,
                &title,
                now,
            ),
        );
    }
}

/// Deterministic inputs for rejecting one completed node.
struct RejectInput<'a> {
    run_pos: usize,
    node_pos: usize,
    node: &'a Node,
    artifact: ArtifactRef,
    short: &'a str,
    reason: String,
    kind: CoordinationEventKind,
}

/// Rejects one completed node with a concrete reason and queues a rewrite retry node.
/// 以具体原因驳回已完成的节点，并创建携带原因的重写重试节点。
fn reject_and_retry(
    file: &mut CoordinationFile,
    input: RejectInput<'_>,
    ctx: &NodeCompletionContext<'_>,
    emit: &mut Vec<(CoordinationEventKind, String)>,
    hard_stop: &mut Option<StopReason>,
    stop_detail: &mut String,
) {
    let RejectInput {
        run_pos,
        node_pos,
        node,
        artifact,
        short,
        reason,
        kind,
    } = input;
    let run = &mut file.runs[run_pos];
    run.nodes[node_pos].status = NodeStatus::Rejected;
    run.nodes[node_pos].error = reason.clone();
    run.nodes[node_pos].artifact = Some(artifact);
    run.nodes[node_pos].result_summary = short.to_string();
    run.nodes[node_pos].finished_at = Some(ctx.now);
    run.consecutive_rejects = run.consecutive_rejects.saturating_add(1);
    emit.push((kind, reason.clone()));
    if let Some(retry) = create_retry_node(run, node, &reason, ctx.cfg, ctx.members, ctx.now) {
        emit.push((
            CoordinationEventKind::NodeReady,
            format!("重写重试：{}", config::clip_chars(&retry.title, 90)),
        ));
    }
    if run.consecutive_rejects > ctx.cfg.max_rejects {
        *hard_stop = Some(StopReason::ConsecutiveRejects);
        *stop_detail = reason;
    }
}

/// Finishes one dispatched node, updates the DAG, and returns group task ids to cancel on hard stop.
/// 定态一个已派发节点，推进 DAG；若触发硬终止则返回需要取消的群任务 ID。
pub fn apply_node_result(
    file: &mut CoordinationFile,
    run_id: &str,
    group_task_id: &str,
    done: bool,
    answer: &str,
    ctx: &NodeCompletionContext<'_>,
) -> Vec<String> {
    let Some(pos) = file
        .runs
        .iter()
        .position(|run| run.id == run_id && run.status == RunStatus::Running)
    else {
        return Vec::new();
    };
    let Some(node_pos) = file.runs[pos].nodes.iter().position(|node| {
        node.linked_group_task_id == group_task_id && node.status == NodeStatus::Running
    }) else {
        return Vec::new();
    };
    let node = file.runs[pos].nodes[node_pos].clone();
    let run_snapshot = file.runs[pos].clone();
    let visible = strip_handoff_fence(answer);
    let short = config::clip_chars(
        &group_task::short_summary(&visible, MAX_SUMMARY_CHARS),
        MAX_SUMMARY_CHARS,
    );
    let artifact = read_artifact_summary(
        ctx.config_dir,
        &run_snapshot.artifact_root,
        &node.id,
        &visible,
    );
    let (max_file, run_bytes) = measure_artifacts(ctx.config_dir, &run_snapshot.artifact_root);
    let ancestors = ancestors_of(&run_snapshot, &node);
    let handoff_ctx = handoff_context(&run_snapshot, &node, &ancestors, ctx, max_file, run_bytes);

    let mut hard_stop: Option<StopReason> = None;
    let mut stop_detail = String::new();
    let mut emit: Vec<(CoordinationEventKind, String)> = Vec::new();

    if node.role == AgentRole::Verifier {
        let verdict = extract_verdict(answer);
        let run = &mut file.runs[pos];
        match (done, verdict) {
            (true, Verdict::Pass) => {
                run.nodes[node_pos].status = NodeStatus::Done;
                run.nodes[node_pos].artifact = Some(artifact);
                run.nodes[node_pos].result_summary = short.clone();
                run.nodes[node_pos].finished_at = Some(ctx.now);
                run.consecutive_rejects = 0;
                emit.push((CoordinationEventKind::VerificationPassed, short.clone()));
                if let HandoffParse::Valid(contract) = extract_handoff(answer)
                    && validate_handoff(&contract, &handoff_ctx).is_ok()
                    && let Ok(downstream) =
                        create_downstream_node(run, &node, &contract, ctx.cfg, ctx.members, ctx.now)
                {
                    emit.push((
                        CoordinationEventKind::HandoffAccepted,
                        config::clip_chars(&contract.goal, MAX_DETAIL_CHARS),
                    ));
                    emit.push((
                        CoordinationEventKind::NodeReady,
                        format!("{}：{}", role_label(downstream.role), downstream.title),
                    ));
                }
            }
            (_, verdict) => {
                let reason = match verdict {
                    Verdict::Fail(r) => r,
                    Verdict::Pass => "验收节点执行失败".to_string(),
                };
                run.nodes[node_pos].status = NodeStatus::Failed;
                run.nodes[node_pos].error = reason.clone();
                run.nodes[node_pos].result_summary = short.clone();
                run.nodes[node_pos].finished_at = Some(ctx.now);
                run.consecutive_rejects = run.consecutive_rejects.saturating_add(1);
                emit.push((CoordinationEventKind::VerificationFailed, reason.clone()));
                let upstream_ids: Vec<String> = node
                    .deps
                    .iter()
                    .filter(|id| *id != &node.id)
                    .cloned()
                    .collect();
                let upstream_ids = if upstream_ids.is_empty() && !node.parent_id.is_empty() {
                    vec![node.parent_id.clone()]
                } else {
                    upstream_ids
                };
                for upstream_id in upstream_ids {
                    let Some(upstream_pos) =
                        run.nodes.iter().position(|item| item.id == upstream_id)
                    else {
                        continue;
                    };
                    let upstream = run.nodes[upstream_pos].clone();
                    if upstream.role == AgentRole::Verifier
                        || !upstream.status.is_active() && upstream.status != NodeStatus::Done
                    {
                        continue;
                    }
                    run.nodes[upstream_pos].status = NodeStatus::Rejected;
                    run.nodes[upstream_pos].error = reason.clone();
                    run.nodes[upstream_pos].finished_at = Some(ctx.now);
                    if let Some(retry) =
                        create_retry_node(run, &upstream, &reason, ctx.cfg, ctx.members, ctx.now)
                    {
                        emit.push((
                            CoordinationEventKind::NodeReady,
                            format!("驳回重试：{}", config::clip_chars(&retry.title, 90)),
                        ));
                    }
                }
                if run.consecutive_rejects > ctx.cfg.max_rejects {
                    hard_stop = Some(StopReason::ConsecutiveRejects);
                    stop_detail = reason;
                }
            }
        }
    } else if !done {
        let run = &mut file.runs[pos];
        run.nodes[node_pos].status = NodeStatus::Failed;
        run.nodes[node_pos].error = short.clone();
        run.nodes[node_pos].result_summary = short.clone();
        run.nodes[node_pos].finished_at = Some(ctx.now);
        run.consecutive_rejects = run.consecutive_rejects.saturating_add(1);
        emit.push((CoordinationEventKind::NodeFailed, short.clone()));
        if let Some(retry) = create_retry_node(run, &node, &short, ctx.cfg, ctx.members, ctx.now) {
            emit.push((
                CoordinationEventKind::NodeReady,
                format!("失败重试：{}", config::clip_chars(&retry.title, 90)),
            ));
        }
        if run.consecutive_rejects > ctx.cfg.max_rejects {
            hard_stop = Some(StopReason::ConsecutiveRejects);
            stop_detail = short;
        }
    } else {
        let plan_parse = if node.role == AgentRole::Planner {
            extract_plan(answer)
        } else {
            PlanParse::None
        };
        match plan_parse {
            PlanParse::Invalid(err) => {
                reject_and_retry(
                    file,
                    RejectInput {
                        run_pos: pos,
                        node_pos,
                        node: &node,
                        artifact,
                        short: &short,
                        reason: format!("计划校验未通过（规则 1）：{err}"),
                        kind: CoordinationEventKind::PlanRejected,
                    },
                    ctx,
                    &mut emit,
                    &mut hard_stop,
                    &mut stop_detail,
                );
            }
            PlanParse::Valid(plan) => {
                match create_plan_nodes(&mut file.runs[pos], &plan, &node, ctx) {
                    Ok(created) => {
                        let ready: Vec<Node> = created
                            .iter()
                            .filter(|item| item.status == NodeStatus::Ready)
                            .cloned()
                            .collect();
                        let pending = created.len().saturating_sub(ready.len());
                        let run = &mut file.runs[pos];
                        run.nodes[node_pos].status = NodeStatus::Done;
                        run.nodes[node_pos].artifact = Some(artifact);
                        run.nodes[node_pos].result_summary = short.clone();
                        run.nodes[node_pos].finished_at = Some(ctx.now);
                        run.consecutive_rejects = 0;
                        emit.push((CoordinationEventKind::NodeDone, short));
                        emit.push((
                            CoordinationEventKind::PlanAccepted,
                            format!(
                                "新增 {} 节点（就绪 {} / 待依赖 {}）",
                                created.len(),
                                ready.len(),
                                pending
                            ),
                        ));
                        for item in ready {
                            emit.push((
                                CoordinationEventKind::NodeReady,
                                format!("{}：{}", role_label(item.role), item.title),
                            ));
                        }
                    }
                    Err(err) => {
                        reject_and_retry(
                            file,
                            RejectInput {
                                run_pos: pos,
                                node_pos,
                                node: &node,
                                artifact,
                                short: &short,
                                reason: format!("计划校验未通过：{err}"),
                                kind: CoordinationEventKind::PlanRejected,
                            },
                            ctx,
                            &mut emit,
                            &mut hard_stop,
                            &mut stop_detail,
                        );
                    }
                }
            }
            PlanParse::None => match extract_handoff(answer) {
                HandoffParse::None => {
                    let run = &mut file.runs[pos];
                    run.nodes[node_pos].status = NodeStatus::Done;
                    run.nodes[node_pos].artifact = Some(artifact);
                    run.nodes[node_pos].result_summary = short.clone();
                    run.nodes[node_pos].finished_at = Some(ctx.now);
                    run.consecutive_rejects = 0;
                    emit.push((CoordinationEventKind::NodeDone, short));
                }
                HandoffParse::Invalid(err) => {
                    reject_and_retry(
                        file,
                        RejectInput {
                            run_pos: pos,
                            node_pos,
                            node: &node,
                            artifact,
                            short: &short,
                            reason: format!("交接校验未通过（规则 1）：{err}"),
                            kind: CoordinationEventKind::HandoffRejected,
                        },
                        ctx,
                        &mut emit,
                        &mut hard_stop,
                        &mut stop_detail,
                    );
                }
                HandoffParse::Valid(contract) => match validate_handoff(&contract, &handoff_ctx) {
                    Err(err) => {
                        reject_and_retry(
                            file,
                            RejectInput {
                                run_pos: pos,
                                node_pos,
                                node: &node,
                                artifact,
                                short: &short,
                                reason: format!("交接校验未通过：{err}"),
                                kind: CoordinationEventKind::HandoffRejected,
                            },
                            ctx,
                            &mut emit,
                            &mut hard_stop,
                            &mut stop_detail,
                        );
                    }
                    Ok(()) => {
                        let run = &mut file.runs[pos];
                        run.nodes[node_pos].status = NodeStatus::Done;
                        run.nodes[node_pos].artifact = Some(artifact);
                        run.nodes[node_pos].result_summary = short.clone();
                        run.nodes[node_pos].finished_at = Some(ctx.now);
                        run.consecutive_rejects = 0;
                        emit.push((CoordinationEventKind::NodeDone, short));
                        match create_downstream_node(
                            run,
                            &node,
                            &contract,
                            ctx.cfg,
                            ctx.members,
                            ctx.now,
                        ) {
                            Ok(downstream) => {
                                emit.push((
                                    CoordinationEventKind::HandoffAccepted,
                                    config::clip_chars(&contract.goal, MAX_DETAIL_CHARS),
                                ));
                                emit.push((
                                    CoordinationEventKind::NodeReady,
                                    format!(
                                        "{}：{}",
                                        role_label(downstream.role),
                                        downstream.title
                                    ),
                                ));
                            }
                            Err(err) => {
                                hard_stop = if err.contains("深度") {
                                    Some(StopReason::MaxDepth)
                                } else {
                                    Some(StopReason::MaxNodes)
                                };
                                stop_detail = err;
                            }
                        }
                    }
                },
            },
        }
    }

    let group_id = file.runs[pos].group_id.clone();
    let run_id = file.runs[pos].id.clone();
    for (kind, detail) in emit {
        push_node_event(
            file,
            node_event(
                &group_id,
                &run_id,
                &node.id,
                kind,
                &node.bot_name,
                &detail,
                ctx.now,
            ),
        );
    }
    if hard_stop.is_none() {
        promote_ready_nodes(file, &run_id, ctx.now);
    }
    file.runs[pos].updated_at = ctx.now;
    if let Some(reason) = hard_stop {
        return stop_run(file, &run_id, reason, &stop_detail, ctx.now);
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造一份通过全部校验的上下文，便于逐条破坏测试。
    /// Builds a baseline context that passes all checks for rule-by-rule tests.
    fn ctx<'a>(
        members: &'a [(String, String)],
        roles: &'a RoleAssignments,
        root: &'a str,
    ) -> HandoffContext<'a> {
        HandoffContext {
            group_id: "g1",
            members,
            roles,
            current_bot_id: "b1",
            current_node_id: "n1",
            ancestors: &[],
            current_depth: 1,
            node_count: 2,
            max_depth: 3,
            max_nodes: 6,
            artifact_root: root,
            artifact_file_bytes: 0,
            artifact_run_bytes: 0,
            budget_error: None,
        }
    }

    /// 构造默认角色分配（b1=Worker, b2=Planner, b3=Verifier）。
    /// Builds the standard role assignment used across tests.
    fn roles() -> RoleAssignments {
        RoleAssignments {
            planner_bot_id: "b2".to_string(),
            worker_bot_ids: vec!["b1".to_string(), "b2".to_string(), "b3".to_string()],
            verifier_bot_id: "b3".to_string(),
        }
    }

    /// 构造标准成员列表。
    /// Builds the standard member list used across tests.
    fn members() -> Vec<(String, String)> {
        vec![
            ("b1".to_string(), "甲".to_string()),
            ("b2".to_string(), "乙".to_string()),
            ("b3".to_string(), "丙".to_string()),
        ]
    }

    /// 构造标准契约。
    /// Builds a valid baseline handoff contract.
    fn contract() -> HandoffContract {
        HandoffContract {
            to_role: AgentRole::Verifier,
            to_bot_id: String::new(),
            goal: "运行 cargo test 并核对输出".to_string(),
            artifact_paths: vec!["artifacts/run1/n1/SUMMARY.md".to_string()],
            done_when: "退出码 0".to_string(),
            constraints: String::new(),
            deps: Vec::new(),
        }
    }

    /// 验证合法的 isme-handoff 围栏能够解析为契约。
    /// Verifies that a valid isme-handoff fence parses into a contract.
    #[test]
    fn test_extract_handoff_valid() {
        let answer = "已完成初稿。\n```isme-handoff\n{\"to_role\":\"verifier\",\"goal\":\"运行 cargo test 并核对输出\"}\n```\n";
        assert_eq!(
            extract_handoff(answer),
            HandoffParse::Valid(HandoffContract {
                to_role: AgentRole::Verifier,
                goal: "运行 cargo test 并核对输出".to_string(),
                ..Default::default()
            })
        );
    }

    /// 验证面向用户的文本会剥离交接围栏而保留正文。
    /// Verifies that handoff fences are stripped from human-visible text.
    #[test]
    fn test_strip_handoff_fence() {
        let answer = "完成第一版方案。\n```isme-handoff\n{\"goal\":\"核对方案\"}\n```\n@乙 请复核";
        let cleaned = strip_handoff_fence(answer);
        assert!(!cleaned.contains("isme-handoff"));
        assert!(!cleaned.contains("核对方案"));
        assert!(cleaned.contains("完成第一版方案。"));
        assert!(cleaned.contains("@乙 请复核"));
    }

    /// 验证规则 1：JSON 语法错误、多块与超长围栏都会被拒绝。
    /// Verifies rule 1: malformed JSON, multiple fences and oversized blocks are rejected.
    #[test]
    fn test_extract_handoff_rule1_syntax_and_bounds() {
        assert!(matches!(
            extract_handoff("```isme-handoff\n{ broken\n```"),
            HandoffParse::Invalid(_)
        ));
        let huge = format!(
            "```isme-handoff\n{{\"goal\":\"{}\"}}\n```",
            "x".repeat(MAX_HANDOFF_CHARS + 10)
        );
        assert!(matches!(extract_handoff(&huge), HandoffParse::Invalid(_)));
        let two = "```isme-handoff\n{\"goal\":\"第一个目标\"}\n```\n```isme-handoff\n{\"goal\":\"第二个目标\"}\n```";
        assert!(matches!(extract_handoff(two), HandoffParse::Invalid(_)));
        assert_eq!(extract_handoff("普通回复 @乙"), HandoffParse::None);
    }

    /// 验证规则 2：角色未配置有效机器人时拒绝派活。
    /// Verifies rule 2: a role without a valid assigned bot is rejected.
    #[test]
    fn test_validate_rule2_role_assignment() {
        let members = members();
        let empty_roles = RoleAssignments::default();
        let mut c = contract();
        c.to_role = AgentRole::Verifier;
        let err = validate_handoff(&c, &ctx(&members, &empty_roles, "artifacts/run1")).unwrap_err();
        assert!(err.contains("没有有效机器人"), "{err}");
        assert!(validate_handoff(&c, &ctx(&members, &roles(), "artifacts/run1")).is_ok());
    }

    /// 验证规则 3：指定目标不属于本群或指向自己时拒绝。
    /// Verifies rule 3: unknown or self target bot ids are rejected.
    #[test]
    fn test_validate_rule3_target_membership_and_self() {
        let members = members();
        let r = roles();
        let mut c = contract();
        c.to_bot_id = "b999".to_string();
        let err = validate_handoff(&c, &ctx(&members, &r, "artifacts/run1")).unwrap_err();
        assert!(err.contains("不属于本群"), "{err}");
        c.to_bot_id = "b1".to_string();
        let err = validate_handoff(&c, &ctx(&members, &r, "artifacts/run1")).unwrap_err();
        assert!(err.contains("自己"), "{err}");
    }

    /// 验证规则 4：空泛或超长的派活目标被拒绝。
    /// Verifies rule 4: vague or oversized goals are rejected.
    #[test]
    fn test_validate_rule4_goal() {
        let members = members();
        let r = roles();
        let mut c = contract();
        c.goal = "继续".to_string();
        assert!(validate_handoff(&c, &ctx(&members, &r, "artifacts/run1")).is_err());
        c.goal = "x".repeat(MAX_GOAL_CHARS + 1);
        assert!(validate_handoff(&c, &ctx(&members, &r, "artifacts/run1")).is_err());
        c.goal = "运行 cargo test 并核对输出".to_string();
        assert!(validate_handoff(&c, &ctx(&members, &r, "artifacts/run1")).is_ok());
    }

    /// 验证规则 5：绝对路径、.. 穿越与越出 run 目录的产物路径被拒绝。
    /// Verifies rule 5: absolute paths, `..` traversal and paths outside the run root are rejected.
    #[test]
    fn test_validate_rule5_artifact_paths() {
        let root = "artifacts/run1";
        assert!(validate_artifact_path("artifacts/run1/n1/a.md", root).is_ok());
        assert!(validate_artifact_path("/etc/passwd", root).is_err());
        assert!(validate_artifact_path("artifacts/run1/../run2/a.md", root).is_err());
        assert!(validate_artifact_path("artifacts/run2/a.md", root).is_err());
        assert!(validate_artifact_path("artifacts/run1/", root).is_err());
        assert!(validate_artifact_path("artifacts\\run1\\a.md", root).is_err());
        let members = members();
        let r = roles();
        let mut c = contract();
        c.artifact_paths.push("artifacts/run1/../evil".to_string());
        assert!(validate_handoff(&c, &ctx(&members, &r, root)).is_err());
    }

    /// 验证产物字节限额（单文件 2 MiB / 单 run 16 MiB）。
    /// Verifies single-file and per-run artifact byte limits.
    #[test]
    fn test_validate_artifact_bytes() {
        assert!(validate_artifact_bytes(MAX_ARTIFACT_BYTES, MAX_RUN_ARTIFACT_BYTES).is_ok());
        assert!(validate_artifact_bytes(MAX_ARTIFACT_BYTES + 1, 0).is_err());
        assert!(validate_artifact_bytes(0, MAX_RUN_ARTIFACT_BYTES + 1).is_err());
        let members = members();
        let r = roles();
        let mut context = ctx(&members, &r, "artifacts/run1");
        context.artifact_file_bytes = MAX_ARTIFACT_BYTES + 1;
        assert!(validate_handoff(&contract(), &context).is_err());
    }

    /// 验证规则 6：深度与节点总数超限时拒绝派活。
    /// Verifies rule 6: depth and node-count limits reject delegation.
    #[test]
    fn test_validate_rule6_depth_and_nodes() {
        let members = members();
        let r = roles();
        let mut c = ctx(&members, &r, "artifacts/run1");
        c.current_depth = 3;
        assert!(
            validate_handoff(&contract(), &c)
                .unwrap_err()
                .contains("深度")
        );
        let mut c = ctx(&members, &r, "artifacts/run1");
        c.node_count = 6;
        assert!(
            validate_handoff(&contract(), &c)
                .unwrap_err()
                .contains("节点数量")
        );
    }

    /// 验证规则 7：依赖当前节点或祖先节点形成环路时拒绝。
    /// Verifies rule 7: dependencies referencing the current node or ancestors are rejected.
    #[test]
    fn test_validate_rule7_cycle() {
        let members = members();
        let r = roles();
        let mut c = contract();
        c.deps = vec!["n1".to_string()];
        assert!(
            validate_handoff(&c, &ctx(&members, &r, "artifacts/run1"))
                .unwrap_err()
                .contains("环路")
        );
        let ancestors = vec!["n0".to_string()];
        let mut context = ctx(&members, &r, "artifacts/run1");
        context.ancestors = &ancestors;
        c.deps = vec!["n0".to_string()];
        assert!(validate_handoff(&c, &context).unwrap_err().contains("环路"));
    }

    /// 验证规则 8：预算闸门拦截时拒绝派活。
    /// Verifies rule 8: budget gate errors reject delegation.
    #[test]
    fn test_validate_rule8_budget_gate() {
        let members = members();
        let r = roles();
        let mut context = ctx(&members, &r, "artifacts/run1");
        context.budget_error = Some("超过每日预算".to_string());
        assert!(
            validate_handoff(&contract(), &context)
                .unwrap_err()
                .contains("预算闸门")
        );
    }

    /// 验证无交接块时回退到 @ 语义并标记非结构化交接。
    /// Verifies that replies without a fence fall back to `@name` with an explicit marker.
    #[test]
    fn test_resolve_handoff_fallback() {
        let members = members();
        let r = roles();
        let outcome = resolve_handoff("请 @乙 继续", &ctx(&members, &r, "artifacts/run1"));
        assert_eq!(outcome.source, HandoffSource::AtMention);
        assert!(!outcome.is_rejected());
        assert!(outcome.reason.contains("非结构化交接"));
    }

    /// 验证交接块校验失败时不会回退到 @ 自由派活。
    /// Verifies that an invalid fence is rejected without falling back to `@name`.
    #[test]
    fn test_resolve_handoff_rejects_without_fallback() {
        let members = members();
        let r = roles();
        let answer = "任务已闭环，无需再派活。\n```isme-handoff\n{\"to_role\":\"verifier\",\"goal\":\"继续\"}\n```\n@乙 请复核";
        let outcome = resolve_handoff(answer, &ctx(&members, &r, "artifacts/run1"));
        assert_eq!(outcome.source, HandoffSource::Structured);
        assert!(outcome.is_rejected());
        assert!(outcome.contract.is_none());
    }

    /// 验证结构化交接解析成功后返回确定的接手机器人。
    /// Verifies that an accepted contract resolves the concrete target bot.
    #[test]
    fn test_resolve_handoff_accepted_target() {
        let members = members();
        let r = roles();
        let answer = "```isme-handoff\n{\"to_role\":\"verifier\",\"goal\":\"运行 cargo test 并核对输出\"}\n```";
        let outcome = resolve_handoff(answer, &ctx(&members, &r, "artifacts/run1"));
        assert_eq!(outcome.source, HandoffSource::Structured);
        assert!(!outcome.is_rejected());
        assert_eq!(outcome.target_bot_id, "b3");
        assert_eq!(outcome.target_bot_name, "丙");
    }

    /// 验证进度事件详情被裁剪到 120 字且不注入整段提示词。
    /// Verifies that progress details are capped at 120 characters.
    #[test]
    fn test_push_event_detail_capped() {
        let mut file = CoordinationFile::default();
        let detail = "原始任务：".to_string() + &"长文本".repeat(200);
        push_event(
            &mut file,
            "g1",
            "c1",
            CoordinationEventKind::HandoffRejected,
            "甲",
            &detail,
            42,
        );
        assert_eq!(file.events[0].group_id, "g1");
        assert!(file.events[0].detail.chars().count() <= MAX_DETAIL_CHARS);
    }

    /// 验证 sanitize 会夹取配置并保留事件上限。
    /// Verifies that sanitize clamps settings and enforces retention caps.
    #[test]
    fn test_sanitize_bounds() {
        let mut file = CoordinationFile::default();
        file.groups.insert(
            "g1".to_string(),
            GroupCoordinationConfig {
                enabled: true,
                max_nodes: 999,
                max_depth: 999,
                max_rejects: 999,
                timeout_secs: 99999,
                ..Default::default()
            },
        );
        for i in 0..(MAX_EVENTS + 10) {
            push_event(
                &mut file,
                "g1",
                "c1",
                CoordinationEventKind::HandoffAccepted,
                "",
                "ok",
                i as u64,
            );
        }
        sanitize(&mut file);
        assert_eq!(file.version, COORDINATION_VERSION);
        assert_eq!(file.groups["g1"].max_nodes, 32);
        assert_eq!(file.groups["g1"].max_depth, 8);
        assert_eq!(file.groups["g1"].max_rejects, 5);
        assert_eq!(file.groups["g1"].timeout_secs, 3600);
        assert_eq!(file.events.len(), MAX_EVENTS);
        assert_eq!(file.events[0].at, 10);
    }

    /// 验证删除群与删除机器人时的关联清理。
    /// Verifies cleanup on group removal and bot removal.
    #[test]
    fn test_remove_group_and_bot() {
        let mut file = CoordinationFile::default();
        file.groups.insert(
            "g1".to_string(),
            GroupCoordinationConfig {
                enabled: true,
                roles: RoleAssignments {
                    planner_bot_id: "b2".to_string(),
                    worker_bot_ids: vec!["b1".to_string()],
                    verifier_bot_id: "b3".to_string(),
                },
                ..Default::default()
            },
        );
        push_event(
            &mut file,
            "g1",
            "c1",
            CoordinationEventKind::HandoffAccepted,
            "",
            "启动",
            10,
        );
        remove_bot(&mut file, "b3");
        assert!(file.groups["g1"].roles.verifier_bot_id.is_empty());
        remove_group(&mut file, "g1");
        assert!(file.groups.is_empty());
        assert!(file.events.is_empty());
    }

    /// 验证私有目录的读写往返与旧文件升级兼容。
    /// Verifies private load/save roundtrip and forward compatibility with minimal legacy JSON.
    #[test]
    fn test_load_save_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("isme-coord-test-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(COORDINATION_FILE_NAME), "{}").unwrap();
        let mut file = load(&dir);
        assert_eq!(file.version, COORDINATION_VERSION);
        file.groups.insert(
            "g1".to_string(),
            GroupCoordinationConfig {
                enabled: true,
                ..Default::default()
            },
        );
        push_event(
            &mut file,
            "g1",
            "c1",
            CoordinationEventKind::HandoffAccepted,
            "甲",
            "启动",
            99,
        );
        save(&dir, &file).unwrap();
        let reloaded = load(&dir);
        assert!(reloaded.groups["g1"].enabled);
        assert_eq!(reloaded.events.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 构造一份开启协调模式、含三机器人角色分配的测试文件。
    /// Builds a coordination-enabled file with three role-assigned members.
    fn p2_file() -> CoordinationFile {
        let mut file = CoordinationFile {
            version: COORDINATION_VERSION,
            ..Default::default()
        };
        set_config(
            &mut file,
            "g1",
            GroupCoordinationConfig {
                enabled: true,
                roles: roles(),
                ..Default::default()
            },
        );
        file
    }

    /// 构造一份三机器人成员表。
    /// Builds the standard member list for P2 tests.
    fn p2_members() -> Vec<(String, String)> {
        members()
    }

    /// 构造某运行中处于执行中的节点，返回其群任务 ID。
    /// Dispatches a node inside a run and returns its group task id.
    fn dispatch_node(file: &mut CoordinationFile, run_id: &str, node_id: &str, now: u64) -> String {
        let task_id = config::new_session_id();
        assert!(mark_dispatched(file, run_id, node_id, &task_id, now));
        task_id
    }

    /// 完成上游 Worker 并提升依赖它的 Verifier 节点为 Ready。
    /// Completes the upstream worker and promotes its dependent verifier node.
    fn ready_verifier(file: &mut CoordinationFile, run_id: &str, now: u64) -> String {
        let verifier_id = run_by_id(file, run_id).unwrap().nodes[2].id.clone();
        file.runs
            .iter_mut()
            .find(|item| item.id == run_id)
            .unwrap()
            .nodes[1]
            .status = NodeStatus::Done;
        promote_ready_nodes(file, run_id, now);
        assert_eq!(
            run_by_id(file, run_id).unwrap().nodes[2].status,
            NodeStatus::Ready
        );
        verifier_id
    }

    /// 构造一份含 Planner / Worker / Verifier 三节点 DAG 的运行。
    /// Builds a run with a Planner root, a Worker and a dependent Verifier node.
    fn p2_run(file: &mut CoordinationFile, now: u64) -> Run {
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: now,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(
            file,
            &group,
            "为 IsMe 增加一个小功能并验收",
            &p2_members(),
            now,
        )
        .expect("start_run should succeed");
        let worker_id = config::new_session_id();
        let verifier_id = config::new_session_id();
        let run_mut = file.runs.iter_mut().find(|item| item.id == run.id).unwrap();
        run_mut.nodes[0].status = NodeStatus::Done;
        run_mut.nodes.push(Node {
            id: worker_id.clone(),
            run_id: run.id.clone(),
            parent_id: run_mut.nodes[0].id.clone(),
            depth: 1,
            role: AgentRole::Worker,
            bot_id: "b1".to_string(),
            bot_name: "甲".to_string(),
            title: "执行 · 实现功能".to_string(),
            goal: "实现小功能并输出摘要".to_string(),
            acceptance: "产物摘要非空".to_string(),
            status: NodeStatus::Ready,
            created_at: now,
            ..Default::default()
        });
        run_mut.nodes.push(Node {
            id: verifier_id.clone(),
            run_id: run.id.clone(),
            parent_id: worker_id.clone(),
            depth: 2,
            role: AgentRole::Verifier,
            bot_id: "b3".to_string(),
            bot_name: "丙".to_string(),
            title: "验收 · 核对功能".to_string(),
            goal: "运行 cargo test 并核对输出".to_string(),
            acceptance: "首行 PASS".to_string(),
            deps: vec![worker_id],
            status: NodeStatus::Pending,
            created_at: now,
            ..Default::default()
        });
        file.runs
            .iter()
            .find(|item| item.id == run.id)
            .unwrap()
            .clone()
    }

    /// 验证 start_run 按角色分配创建根节点并写入启动事件。
    /// Verifies that start_run creates a role-assigned root node and startup events.
    #[test]
    fn test_p2_start_run_creates_root() {
        let mut file = p2_file();
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(&mut file, &group, "完成多 Agent 试跑", &p2_members(), 100).unwrap();
        assert_eq!(run.status, RunStatus::Running);
        assert_eq!(run.nodes.len(), 1);
        assert_eq!(run.nodes[0].role, AgentRole::Planner);
        assert_eq!(run.nodes[0].bot_id, "b2");
        assert_eq!(run.nodes[0].status, NodeStatus::Ready);
        assert_eq!(run.artifact_root, safe_artifact_root(&run.id));
        assert_eq!(active_run(&file, "g1").unwrap().id, run.id);
        assert_eq!(file.events.len(), 2);
        assert_eq!(file.events[0].kind, CoordinationEventKind::RunStarted);
        assert_eq!(file.events[1].kind, CoordinationEventKind::NodeReady);
    }

    /// 验证就绪节点按深度排序并能被派发绑定到群任务。
    /// Verifies ready-node ordering and dispatch binding.
    #[test]
    fn test_p2_ready_nodes_and_dispatch() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let ready = ready_nodes(&run);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].role, AgentRole::Worker);
        let task_id = dispatch_node(&mut file, &run.id, &ready[0].id, 101);
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Running);
        assert_eq!(reloaded.nodes[1].linked_group_task_id, task_id);
        assert_eq!(reloaded.nodes[1].attempts, 1);
        assert_eq!(
            file.events.last().unwrap().kind,
            CoordinationEventKind::NodeClaimed
        );
    }

    /// 验证 Worker 结构化交接通过后节点定态并创建依赖节点。
    /// Verifies that a validated structured handoff creates a dependent downstream node.
    #[test]
    fn test_p2_apply_handoff_creates_downstream() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker = run.nodes[1].clone();
        let verifier_id = run.nodes[2].id.clone();
        let task_id = dispatch_node(&mut file, &run.id, &worker.id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p2-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let members = p2_members();
        let cfg = config_for(&file, "g1");
        let ctx = NodeCompletionContext {
            members: &members,
            cfg: &cfg,
            budget_error: None,
            config_dir: &dir,
            now: 102,
        };
        let answer = "已实现功能。
```isme-handoff
{\"to_role\":\"verifier\",\"to_bot_id\":\"b3\",\"goal\":\"运行 cargo test 并核对输出\",\"done_when\":\"退出码 0\"}
```";
        let cancelled = apply_node_result(&mut file, &run.id, &task_id, true, answer, &ctx);
        assert!(cancelled.is_empty());
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Done);
        assert_eq!(reloaded.nodes[2].id, verifier_id);
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Ready);
        let downstream = reloaded.nodes.last().unwrap();
        assert_eq!(downstream.role, AgentRole::Verifier);
        assert_eq!(downstream.status, NodeStatus::Ready);
        assert_eq!(downstream.parent_id, worker.id);
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::NodeDone)
        );
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::HandoffAccepted)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证验收判定只认首行 PASS / FAIL 标记，不采信自然语言结论。
    /// Verifies that verdicts only trust the first PASS / FAIL line.
    #[test]
    fn test_p2_extract_verdict_first_line_only() {
        assert_eq!(extract_verdict("PASS\n细节说明"), Verdict::Pass);
        assert_eq!(extract_verdict("PASS: 通过"), Verdict::Pass);
        assert!(matches!(
            extract_verdict("任务链已闭环，无需再派发工作\nPASS"),
            Verdict::Fail(_)
        ));
        assert!(matches!(
            extract_verdict("FAIL 缺少单测"),
            Verdict::Fail(reason) if reason.contains("缺少单测")
        ));
    }

    /// 验证 Verifier 首行 PASS 定态节点并清零连续驳回计数。
    /// Verifies that a PASS verdict marks the verifier node done and resets rejects.
    #[test]
    fn test_p2_verifier_pass_finishes() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        file.runs
            .iter_mut()
            .find(|item| item.id == run.id)
            .unwrap()
            .consecutive_rejects = 2;
        let verifier_id = ready_verifier(&mut file, &run.id, 101);
        let verifier = run_by_id(&file, &run.id)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == verifier_id)
            .unwrap()
            .clone();
        let task_id = dispatch_node(&mut file, &run.id, &verifier.id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p2-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let members = p2_members();
        let cfg = config_for(&file, "g1");
        let ctx = NodeCompletionContext {
            members: &members,
            cfg: &cfg,
            budget_error: None,
            config_dir: &dir,
            now: 102,
        };
        assert!(
            apply_node_result(
                &mut file,
                &run.id,
                &task_id,
                true,
                "PASS\n全部检查通过",
                &ctx
            )
            .is_empty()
        );
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Done);
        assert_eq!(reloaded.consecutive_rejects, 0);
        assert_eq!(
            file.events.last().unwrap().kind,
            CoordinationEventKind::VerificationPassed
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证 Verifier FAIL 回传上游 Worker 并创建带原因的重试节点。
    /// Verifies that FAIL rejects the upstream worker and queues a retry carrying the reason.
    #[test]
    fn test_p2_verifier_fail_rejects_upstream_with_retry() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let verifier_id = ready_verifier(&mut file, &run.id, 101);
        let verifier = run_by_id(&file, &run.id)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == verifier_id)
            .unwrap()
            .clone();
        let task_id = dispatch_node(&mut file, &run.id, &verifier.id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p2-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let members = p2_members();
        let cfg = config_for(&file, "g1");
        let ctx = NodeCompletionContext {
            members: &members,
            cfg: &cfg,
            budget_error: None,
            config_dir: &dir,
            now: 102,
        };
        assert!(
            apply_node_result(
                &mut file,
                &run.id,
                &task_id,
                true,
                "FAIL 单测未通过：空指针",
                &ctx
            )
            .is_empty()
        );
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Failed);
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Rejected);
        assert_eq!(reloaded.consecutive_rejects, 1);
        let retry = reloaded
            .nodes
            .iter()
            .find(|n| n.title.starts_with("重试"))
            .unwrap();
        assert_eq!(retry.status, NodeStatus::Ready);
        assert_eq!(retry.role, AgentRole::Worker);
        assert!(retry.goal.contains("单测未通过：空指针"));
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::VerificationFailed)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证连续驳回超过上限时触发 ConsecutiveRejects 硬停并取消未定态节点。
    /// Verifies that excessive consecutive rejections hard-stop the run.
    #[test]
    fn test_p2_consecutive_rejects_hard_stop() {
        let mut file = p2_file();
        file.groups.get_mut("g1").unwrap().max_rejects = 0;
        let run = p2_run(&mut file, 100);
        let worker = run.nodes[1].clone();
        let task_id = dispatch_node(&mut file, &run.id, &worker.id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p2-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let members = p2_members();
        let cfg = config_for(&file, "g1");
        let ctx = NodeCompletionContext {
            members: &members,
            cfg: &cfg,
            budget_error: None,
            config_dir: &dir,
            now: 102,
        };
        let cancelled = apply_node_result(
            &mut file,
            &run.id,
            &task_id,
            true,
            "```isme-handoff\n{\"to_role\":\"verifier\",\"goal\":\"继续\"}\n```",
            &ctx,
        );
        assert!(cancelled.is_empty());
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.status, RunStatus::Exhausted);
        assert_eq!(reloaded.stop_reason, StopReason::ConsecutiveRejects);
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Cancelled);
        assert_eq!(
            file.events.last().unwrap().kind,
            CoordinationEventKind::RunStopped
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证硬终止条件的优先级：超时、预算、连续驳回、深度、节点数、自然完成。
    /// Verifies hard termination priorities.
    #[test]
    fn test_p2_check_termination_priorities() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let cfg = config_for(&file, "g1");
        assert_eq!(
            check_termination(&file, &run.id, 2000, &cfg, None),
            Some(StopReason::Timeout)
        );
        assert_eq!(
            check_termination(&file, &run.id, 100, &cfg, Some("超过每日预算")),
            Some(StopReason::Budget)
        );
        file.runs
            .iter_mut()
            .find(|item| item.id == run.id)
            .unwrap()
            .consecutive_rejects = 3;
        assert_eq!(
            check_termination(&file, &run.id, 100, &cfg, None),
            Some(StopReason::ConsecutiveRejects)
        );
        file.runs
            .iter_mut()
            .find(|item| item.id == run.id)
            .unwrap()
            .consecutive_rejects = 0;
        let mut tight = cfg.clone();
        tight.max_depth = 1;
        assert_eq!(
            check_termination(&file, &run.id, 100, &tight, None),
            Some(StopReason::MaxDepth)
        );
        let mut tight = cfg.clone();
        tight.max_nodes = 3;
        assert_eq!(
            check_termination(&file, &run.id, 100, &tight, None),
            Some(StopReason::MaxNodes)
        );
        let run_mut = file.runs.iter_mut().find(|item| item.id == run.id).unwrap();
        for node in &mut run_mut.nodes {
            node.status = NodeStatus::Done;
        }
        assert_eq!(
            check_termination(&file, &run.id, 100, &cfg, None),
            Some(StopReason::Completed)
        );
    }

    /// 验证节点提示词只注入主题、产物指针与当前目标，不注入群聊全文。
    /// Verifies that node prompts carry only topic, artifact pointers and node goals.
    #[test]
    fn test_p2_build_node_prompt_bounded_context() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let cfg = config_for(&file, "g1");
        let mut verifier = run.nodes[2].clone();
        let upstream = run.nodes[1].clone();
        let run_mut = file.runs.iter_mut().find(|item| item.id == run.id).unwrap();
        run_mut.nodes[1].status = NodeStatus::Done;
        run_mut.nodes[1].artifact = Some(ArtifactRef {
            path: "artifacts/run1/n1/SUMMARY.md".to_string(),
            summary: "已实现最小版本".to_string(),
            sha256: "0123456789abcdef".to_string(),
        });
        let reloaded = run_by_id(&file, &run.id).unwrap();
        verifier.deps = vec![upstream.id.clone()];
        let prompt = build_node_prompt(reloaded, &verifier, &cfg);
        assert!(prompt.contains("为 IsMe 增加一个小功能并验收"));
        assert!(prompt.contains("artifacts/run1/n1/SUMMARY.md"));
        assert!(prompt.contains("已实现最小版本"));
        assert!(prompt.contains("PASS"));
        assert!(!prompt.contains("群聊记录"));
        assert!(prompt.chars().count() < 2000);
    }

    /// 验证产物目录创建、SUMMARY.md 读取与字节统计。
    /// Verifies private artifact directory creation, summary reading and byte measurement.
    #[test]
    fn test_p2_artifact_summary_and_dir() {
        let dir = std::env::temp_dir().join(format!("isme-p2-io-{}", config::new_session_id()));
        let root = "artifacts/run_test";
        let rel = prepare_artifact_dir(&dir, root, "node-1").unwrap();
        std::fs::write(
            dir.join(&rel).join("SUMMARY.md"),
            "完成实现；\n新增 2 个单测。",
        )
        .unwrap();
        let art = read_artifact_summary(&dir, root, "node-1", "备用回复");
        assert_eq!(art.path, format!("{rel}/SUMMARY.md"));
        assert!(art.summary.contains("新增 2 个单测"));
        assert_eq!(art.sha256.len(), 16);
        let fallback = read_artifact_summary(&dir, root, "missing", "备用回复");
        assert!(fallback.path.is_empty());
        assert_eq!(fallback.summary, "备用回复");
        let (max_file, total) = measure_artifacts(&dir, root);
        assert!(max_file > 0 && total >= max_file);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证删机器人终止关联运行，删群清除全部运行与事件。
    /// Verifies bot removal stops affected runs and group removal clears state.
    #[test]
    fn test_p2_remove_bot_and_group_cleanup() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        remove_bot(&mut file, "b3");
        assert_eq!(
            run_by_id(&file, &run.id).unwrap().stop_reason,
            StopReason::BotRemoved
        );
        assert_eq!(
            run_by_id(&file, &run.id).unwrap().status,
            RunStatus::Stopped
        );
        assert!(file.groups["g1"].roles.verifier_bot_id.is_empty());
        remove_group(&mut file, "g1");
        assert!(file.runs.is_empty());
        assert!(file.events.is_empty());
    }

    /// 验证 sanitize 对运行、节点数量与过期状态的规范化裁剪。
    /// Verifies that sanitize caps runs, nodes and repairs stale running states.
    #[test]
    fn test_p2_sanitize_runs() {
        let mut file = CoordinationFile::default();
        for i in 0..(MAX_RUNS + 5) {
            let run = Run {
                id: format!("run-{i}"),
                group_id: "g1".to_string(),
                status: RunStatus::Running,
                updated_at: i as u64,
                nodes: (0..(MAX_NODES_PER_RUN + 10))
                    .map(|n| Node {
                        id: format!("n-{n}"),
                        status: NodeStatus::Done,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            };
            file.runs.push(run);
        }
        sanitize(&mut file);
        assert_eq!(file.runs.len(), MAX_RUNS);
        assert!(
            file.runs
                .iter()
                .all(|run| run.nodes.len() <= MAX_NODES_PER_RUN)
        );
        assert!(file.runs.iter().all(|run| run.status == RunStatus::Done));
    }

    /// 验证协调运行状态的私有读写往返。
    /// Verifies private load/save roundtrip including runs.
    #[test]
    fn test_p2_load_save_with_runs() {
        let dir = std::env::temp_dir().join(format!("isme-p2-save-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        save(&dir, &file).unwrap();
        let reloaded = load(&dir);
        assert!(reloaded.groups["g1"].enabled);
        assert_eq!(reloaded.runs.len(), 1);
        assert_eq!(reloaded.runs[0].id, run.id);
        assert_eq!(reloaded.runs[0].nodes.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 构造 P3 节点完成上下文。
    /// Builds a node completion context for P3 tests.
    fn p3_ctx<'a>(
        members: &'a [(String, String)],
        cfg: &'a GroupCoordinationConfig,
        dir: &'a Path,
        now: u64,
    ) -> NodeCompletionContext<'a> {
        NodeCompletionContext {
            members,
            cfg,
            budget_error: None,
            config_dir: dir,
            now,
        }
    }

    /// 构造用于重启对账测试的群任务记录。
    /// Builds a group task record for cold-start reconciliation tests.
    fn p3_group_task(
        id: &str,
        chain_id: &str,
        status: group_task::GroupTaskStatus,
    ) -> group_task::GroupTask {
        group_task::GroupTask {
            id: id.to_string(),
            group_id: "g1".to_string(),
            group_name: "测试群".to_string(),
            message: "协调节点".to_string(),
            prompt: "协调节点".to_string(),
            speaker: COORDINATION_SPEAKER.to_string(),
            source: group_task::GroupTaskSource::Broadcast,
            status,
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            claimed_bot_id: String::new(),
            claimed_bot_name: String::new(),
            linked_task_id: String::new(),
            result_summary: String::new(),
            chain_id: chain_id.to_string(),
            chain_round: 0,
            exclude_bot_id: String::new(),
            created_at: 100,
            claimed_at: None,
            finished_at: None,
        }
    }

    /// 构造绑定指定群任务的「我」队列项。
    /// Builds a "Me" queue item bound to a group task.
    fn p3_me_item(linked_group_task_id: &str) -> group_task::MeQueuedItem {
        group_task::MeQueuedItem {
            id: "me-1".to_string(),
            me_role_id: "me".to_string(),
            group_id: "g1".to_string(),
            group_name: "测试群".to_string(),
            message: "协调节点".to_string(),
            prompt: "协调节点".to_string(),
            speaker: COORDINATION_SPEAKER.to_string(),
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            linked_group_task_id: linked_group_task_id.to_string(),
            created_at: 100,
            dispatched_at: None,
            retry_at: None,
            attempts: 0,
            chain_id: String::new(),
            chain_round: 0,
        }
    }

    /// 拼接一个合法的 isme-plan 围栏回复。
    /// Wraps a node array into a valid isme-plan fenced reply.
    fn p3_plan_answer(nodes_json: &str) -> String {
        format!("已将任务拆解为多节点 DAG。\n```isme-plan\n{{\"nodes\":{nodes_json}}}\n```\n")
    }

    /// 验证 Planner 的 isme-plan 围栏一次产出菱形多节点 DAG，并按依赖顺序提升就绪节点。
    /// Verifies that a Planner plan creates a diamond DAG with resolved local deps.
    #[test]
    fn test_p3_plan_creates_diamond_dag() {
        let mut file = p2_file();
        let members = p2_members();
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(&mut file, &group, "实现并验收一个小功能", &members, 100).unwrap();
        let task_id = dispatch_node(&mut file, &run.id, &run.nodes[0].id, 101);
        let answer = p3_plan_answer(
            r#"[
                {"id":"w1","role":"worker","goal":"实现核心逻辑并写入产物摘要","done_when":"产物摘要非空"},
                {"id":"w2","role":"worker","to_bot_id":"b3","goal":"补充边界单测并写入产物摘要","done_when":"单测摘要非空"},
                {"id":"v1","role":"verifier","goal":"独立验收两份产物","done_when":"首行 PASS 或 FAIL","deps":["w1","w2"]}
            ]"#,
        );
        let dir = std::env::temp_dir().join(format!("isme-p3-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = config_for(&file, "g1");
        let ctx = p3_ctx(&members, &cfg, &dir, 102);
        assert!(apply_node_result(&mut file, &run.id, &task_id, true, &answer, &ctx).is_empty());
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes.len(), 4);
        assert_eq!(reloaded.nodes[0].status, NodeStatus::Done);
        let ready = ready_nodes(reloaded);
        assert_eq!(ready.len(), 2);
        assert!(ready.iter().all(|node| node.role == AgentRole::Worker));
        assert!(ready.iter().all(|node| node.depth == 1));
        let verifier = reloaded.nodes.last().unwrap();
        assert_eq!(verifier.role, AgentRole::Verifier);
        assert_eq!(verifier.status, NodeStatus::Pending);
        assert_eq!(verifier.depth, 2);
        assert_eq!(verifier.deps.len(), 2);
        assert!(verifier.deps.contains(&ready[0].id));
        assert!(verifier.deps.contains(&ready[1].id));
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::PlanAccepted)
        );
        for node in &ready {
            let run_mut = file.runs.iter_mut().find(|item| item.id == run.id).unwrap();
            run_mut
                .nodes
                .iter_mut()
                .find(|item| item.id == node.id)
                .unwrap()
                .status = NodeStatus::Done;
        }
        promote_ready_nodes(&mut file, &run.id, 103);
        assert_eq!(
            run_by_id(&file, &run.id).unwrap().nodes[3].status,
            NodeStatus::Ready
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证计划的环路、未知依赖、重复 ID 与非法本地 ID 均被拒绝。
    /// Verifies cycles, unknown deps, duplicate ids and illegal local ids are rejected.
    #[test]
    fn test_p3_plan_rejects_cycle_and_invalid_refs() {
        let mut file = p2_file();
        let members = p2_members();
        let dir = std::env::temp_dir().join(format!("isme-p3-cycle-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = config_for(&file, "g1");
        let ctx = p3_ctx(&members, &cfg, &dir, 100);
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(&mut file, &group, "拆解任务", &members, 100).unwrap();
        let planner = run.nodes[0].clone();

        let cycle = PlanContract {
            nodes: vec![
                PlanNodeSpec {
                    id: "a".to_string(),
                    role: AgentRole::Worker,
                    goal: "实现第一部分".to_string(),
                    deps: vec!["b".to_string()],
                    ..Default::default()
                },
                PlanNodeSpec {
                    id: "b".to_string(),
                    role: AgentRole::Worker,
                    goal: "实现第二部分".to_string(),
                    deps: vec!["a".to_string()],
                    ..Default::default()
                },
            ],
        };
        assert!(
            validate_plan(&cycle, &run, &planner, &ctx)
                .unwrap_err()
                .contains("环路")
        );
        let mut unknown = cycle.clone();
        unknown.nodes[0].deps = vec!["ghost".to_string()];
        unknown.nodes[1].deps.clear();
        assert!(
            validate_plan(&unknown, &run, &planner, &ctx)
                .unwrap_err()
                .contains("未知或未完成")
        );
        let mut duplicate = unknown.clone();
        duplicate.nodes[0].deps.clear();
        duplicate.nodes[1].id = "a".to_string();
        assert!(
            validate_plan(&duplicate, &run, &planner, &ctx)
                .unwrap_err()
                .contains("重复")
        );
        let mut illegal = duplicate.clone();
        illegal.nodes[1].id = "../a".to_string();
        assert!(
            validate_plan(&illegal, &run, &planner, &ctx)
                .unwrap_err()
                .contains("非法字符")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证 Planner 计划复用 8 条交接规则与节点 / 深度上限、预算闸门。
    /// Verifies plan validation enforces handoff rules, node/depth caps and budget gate.
    #[test]
    fn test_p3_plan_enforces_bounds_and_rules() {
        let mut file = p2_file();
        let members = p2_members();
        let dir = std::env::temp_dir().join(format!("isme-p3-bounds-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(&mut file, &group, "拆解任务", &members, 100).unwrap();
        let planner = run.nodes[0].clone();
        let worker = |id: &str, deps: Vec<&str>| PlanNodeSpec {
            id: id.to_string(),
            role: AgentRole::Worker,
            goal: format!("执行计划节点 {id} 并写入产物"),
            deps: deps.into_iter().map(str::to_string).collect(),
            ..Default::default()
        };
        let cfg = config_for(&file, "g1");
        let mut ctx = p3_ctx(&members, &cfg, &dir, 100);
        let chain = PlanContract {
            nodes: vec![
                worker("w1", vec![]),
                worker("w2", vec!["w1"]),
                worker("w3", vec!["w2"]),
            ],
        };
        let mut shallow = cfg.clone();
        shallow.max_depth = 2;
        let shallow_ctx = p3_ctx(&members, &shallow, &dir, 100);
        assert!(
            validate_plan(&chain, &run, &planner, &shallow_ctx)
                .unwrap_err()
                .contains("深度")
        );
        assert!(validate_plan(&chain, &run, &planner, &ctx).is_ok());
        let mut tight = cfg.clone();
        tight.max_nodes = 3;
        let tight_ctx = p3_ctx(&members, &tight, &dir, 100);
        assert!(
            validate_plan(&chain, &run, &planner, &tight_ctx)
                .unwrap_err()
                .contains("节点数量")
        );
        ctx.budget_error = Some("超过每日预算".to_string());
        assert!(
            validate_plan(&chain, &run, &planner, &ctx)
                .unwrap_err()
                .contains("预算闸门")
        );
        ctx.budget_error = None;
        let mut bad_path = PlanContract {
            nodes: vec![worker("w1", vec![])],
        };
        bad_path.nodes[0].artifact_paths = vec!["artifacts/other/SUMMARY.md".to_string()];
        assert!(
            validate_plan(&bad_path, &run, &planner, &ctx)
                .unwrap_err()
                .contains("产物路径")
        );
        let mut self_target = bad_path.clone();
        self_target.nodes[0].artifact_paths.clear();
        self_target.nodes[0].to_bot_id = "b2".to_string();
        assert!(
            validate_plan(&self_target, &run, &planner, &ctx)
                .unwrap_err()
                .contains("自己")
        );
        let mut no_role = self_target.clone();
        no_role.nodes[0].to_bot_id.clear();
        no_role.nodes[0].role = AgentRole::Verifier;
        let mut empty_roles = cfg.clone();
        empty_roles.roles.verifier_bot_id.clear();
        let empty_ctx = p3_ctx(&members, &empty_roles, &dir, 100);
        assert!(
            validate_plan(&no_role, &run, &planner, &empty_ctx)
                .unwrap_err()
                .contains("没有有效机器人")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证非法 isme-plan 围栏会驳回规划节点并创建带原因的重写重试节点。
    /// Verifies invalid plan fences reject the Planner and queue a reason-bearing retry.
    #[test]
    fn test_p3_plan_rejection_creates_retry() {
        let mut file = p2_file();
        let members = p2_members();
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run = start_run(&mut file, &group, "拆解任务", &members, 100).unwrap();
        let task_id = dispatch_node(&mut file, &run.id, &run.nodes[0].id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p3-reject-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = config_for(&file, "g1");
        let ctx = p3_ctx(&members, &cfg, &dir, 102);
        let answer = "计划草稿。\n```isme-plan\n{ broken\n```\n";
        assert!(apply_node_result(&mut file, &run.id, &task_id, true, answer, &ctx).is_empty());
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes.len(), 2);
        assert_eq!(reloaded.nodes[0].status, NodeStatus::Rejected);
        assert!(reloaded.nodes[0].error.contains("规则 1"));
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Ready);
        assert!(reloaded.nodes[1].goal.contains("计划校验未通过"));
        assert_eq!(reloaded.consecutive_rejects, 1);
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::PlanRejected)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证协议围栏从人类可见文本剥离，且 Planner 提示词给出 isme-plan 协议与剩余上限。
    /// Verifies protocol fences are stripped and Planner prompts describe the plan bounds.
    #[test]
    fn test_p3_plan_fence_stripped_and_prompt_bounds() {
        let answer = "已完成拆解。\n```isme-plan\n{\"nodes\":[]}\n```\n```isme-handoff\n{\"goal\":\"隐藏\"}\n```\n保留正文";
        let visible = strip_handoff_fence(answer);
        assert!(!visible.contains("isme-plan"));
        assert!(!visible.contains("isme-handoff"));
        assert!(!visible.contains("隐藏"));
        assert!(visible.contains("已完成拆解。"));
        assert!(visible.contains("保留正文"));
        assert!(matches!(extract_plan(answer), PlanParse::Valid(_)));
        assert!(matches!(
            extract_plan("```isme-plan\n{ broken\n```"),
            PlanParse::Invalid(_)
        ));
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let cfg = config_for(&file, "g1");
        let mut planner = run.nodes[0].clone();
        planner.role = AgentRole::Planner;
        let prompt = build_node_prompt(&run, &planner, &cfg);
        assert!(prompt.contains("isme-plan"));
        assert!(prompt.contains("本次最多"));
        assert!(build_node_prompt(&run, &run.nodes[2], &cfg).contains(VERIFIER_INSTRUCTION));
    }

    /// 验证非 Planner 节点输出 isme-plan 围栏不会创建额外 DAG 节点。
    /// Verifies that non-Planner plan fences never create extra DAG nodes.
    #[test]
    fn test_p3_worker_plan_fence_ignored() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker = run.nodes[1].clone();
        let task_id = dispatch_node(&mut file, &run.id, &worker.id, 101);
        let dir = std::env::temp_dir().join(format!("isme-p3-worker-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let members = p2_members();
        let cfg = config_for(&file, "g1");
        let ctx = p3_ctx(&members, &cfg, &dir, 102);
        let answer = p3_plan_answer(r#"[{"id":"w9","role":"worker","goal":"不应被创建"}]"#);
        assert!(apply_node_result(&mut file, &run.id, &task_id, true, &answer, &ctx).is_empty());
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes.len(), 3);
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Done);
        assert!(
            !file
                .events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::PlanAccepted)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证重启对账将过期 Running 节点退回 Ready，取消旧群任务并释放「我」队列项。
    /// Verifies cold-start reconciliation requeues stale nodes and cancels obsolete tasks.
    #[test]
    fn test_p3_resume_on_startup_requeues_running_nodes() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker = run.nodes[1].clone();
        let stale_task = dispatch_node(&mut file, &run.id, &worker.id, 101);
        let mut tasks = group_task::GroupTasksFile::default();
        tasks.tasks.push(p3_group_task(
            &stale_task,
            &run.id,
            group_task::GroupTaskStatus::Claimed,
        ));
        tasks.tasks.push(p3_group_task(
            "unrelated",
            "",
            group_task::GroupTaskStatus::Queued,
        ));
        let mut me = group_task::MeQueuesFile::default();
        me.items.push(p3_me_item(&stale_task));
        let outcome = resume_on_startup(&mut file, &mut tasks, &mut me, 200);
        assert_eq!(outcome.resumed_runs, vec![run.id.clone()]);
        assert_eq!(outcome.resumed_groups, vec!["g1".to_string()]);
        assert_eq!(outcome.cancelled_tasks, vec![stale_task.clone()]);
        assert_eq!(outcome.resumed_nodes, 1);
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[0].status, NodeStatus::Done);
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Ready);
        assert_eq!(reloaded.nodes[1].attempts, 1);
        assert!(reloaded.nodes[1].linked_group_task_id.is_empty());
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Pending);
        assert_eq!(
            tasks.tasks[0].status,
            group_task::GroupTaskStatus::Cancelled
        );
        assert_eq!(tasks.tasks[1].status, group_task::GroupTaskStatus::Queued);
        assert_eq!(me.items.len(), 1);
        assert!(me.items[0].linked_group_task_id.is_empty());
        assert_eq!(me.items[0].attempts, 1);
        assert!(
            file.events
                .iter()
                .any(|event| event.kind == CoordinationEventKind::RunResumed)
        );
        assert!(mark_dispatched(
            &mut file,
            &run.id,
            &worker.id,
            &config::new_session_id(),
            201
        ));
    }

    /// 验证重启对账会提升依赖已满足的 Pending 节点，并停止已关闭协调群的残留 run。
    /// Verifies Pending promotion and stopping runs whose group was disabled before restart.
    #[test]
    fn test_p3_resume_promotes_pending_and_stops_disabled_group() {
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let verifier_id = ready_verifier(&mut file, &run.id, 101);
        let mut tasks = group_task::GroupTasksFile::default();
        let mut me = group_task::MeQueuesFile::default();
        let outcome = resume_on_startup(&mut file, &mut tasks, &mut me, 200);
        assert!(outcome.resumed_runs.is_empty());
        assert_eq!(
            run_by_id(&file, &run.id)
                .unwrap()
                .nodes
                .iter()
                .find(|node| node.id == verifier_id)
                .unwrap()
                .status,
            NodeStatus::Ready
        );

        let mut disabled = p2_file();
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 100,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        let run2 = start_run(&mut disabled, &group, "已关闭群", &p2_members(), 100).unwrap();
        let stale = dispatch_node(&mut disabled, &run2.id, &run2.nodes[0].id, 101);
        tasks.tasks.push(p3_group_task(
            &stale,
            &run2.id,
            group_task::GroupTaskStatus::Queued,
        ));
        disabled.groups.get_mut("g1").unwrap().enabled = false;
        let outcome = resume_on_startup(&mut disabled, &mut tasks, &mut me, 200);
        assert_eq!(outcome.cancelled_tasks, vec![stale]);
        assert_eq!(
            run_by_id(&disabled, &run2.id).unwrap().stop_reason,
            StopReason::UserStopped
        );
    }

    /// 验证持久化文件经重启加载后可保留已完成产物并从就绪节点继续派发。
    /// Verifies persisted state resumes from ready nodes while keeping completed artifacts.
    #[test]
    fn test_p3_resume_after_persistence_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("isme-p3-roundtrip-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker = run.nodes[1].clone();
        let stale = dispatch_node(&mut file, &run.id, &worker.id, 101);
        let root_dir = prepare_artifact_dir(&dir, &run.artifact_root, &run.nodes[0].id).unwrap();
        std::fs::write(dir.join(&root_dir).join("SUMMARY.md"), "已完成的根产物摘要").unwrap();
        let mut tasks = group_task::GroupTasksFile::default();
        tasks.tasks.push(p3_group_task(
            &stale,
            &run.id,
            group_task::GroupTaskStatus::Queued,
        ));
        let me = group_task::MeQueuesFile::default();
        save(&dir, &file).unwrap();
        group_task::save(&dir, &tasks).unwrap();
        group_task::save_me_queues(&dir, &me).unwrap();
        let mut loaded = load(&dir);
        let mut loaded_tasks = group_task::load(&dir);
        let mut loaded_me = group_task::load_me_queues(&dir);
        let outcome = resume_on_startup(&mut loaded, &mut loaded_tasks, &mut loaded_me, 200);
        assert_eq!(outcome.resumed_nodes, 1);
        let reloaded = run_by_id(&loaded, &run.id).unwrap();
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Ready);
        let root_art =
            read_artifact_summary(&dir, &reloaded.artifact_root, &reloaded.nodes[0].id, "");
        assert!(root_art.path.ends_with("SUMMARY.md"));
        assert!(root_art.summary.contains("根产物摘要"));
        assert!(mark_dispatched(
            &mut loaded,
            &run.id,
            &worker.id,
            &config::new_session_id(),
            201
        ));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证手动重试只重定态目标节点，并刷新已结束运行的超时窗口与驳回计数。
    /// Verifies manual retry requeues only the target node and reopens a finished run.
    #[test]
    fn test_p3_manual_retry_requeues_only_target_node() {
        let dir = std::env::temp_dir().join(format!("isme-p3-retry-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let planner = run.nodes[0].clone();
        let worker = run.nodes[1].clone();
        let verifier = run.nodes[2].clone();
        {
            let r = file.runs.iter_mut().find(|r| r.id == run.id).unwrap();
            r.nodes[1].status = NodeStatus::Failed;
            r.nodes[1].artifact = Some(ArtifactRef {
                path: "old/SUMMARY.md".to_string(),
                sha256: "old".to_string(),
                summary: "旧失败摘要".to_string(),
            });
            r.nodes[1].result_summary = "旧失败摘要".to_string();
            r.nodes[1].error = "CLI 失败".to_string();
            r.nodes[1].finished_at = Some(110);
            r.nodes[2].status = NodeStatus::Cancelled;
            r.consecutive_rejects = 3;
        }
        let root_rel = prepare_artifact_dir(&dir, &run.artifact_root, &planner.id).unwrap();
        let worker_rel = prepare_artifact_dir(&dir, &run.artifact_root, &worker.id).unwrap();
        std::fs::write(dir.join(&root_rel).join("SUMMARY.md"), "规划产物").unwrap();
        std::fs::write(dir.join(&worker_rel).join("SUMMARY.md"), "旧产物").unwrap();
        let cancelled = stop_run(&mut file, &run.id, StopReason::UserStopped, "", 120);
        assert!(cancelled.is_empty());
        let members = p2_members();
        let mut tasks = group_task::GroupTasksFile::default();
        let mut me = group_task::MeQueuesFile::default();
        let outcome = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &worker.id,
                members: &members,
                now: 500,
            },
        )
        .unwrap();
        assert_eq!(outcome.bot_name, "甲");
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.status, RunStatus::Running);
        assert_eq!(reloaded.stop_reason, StopReason::None);
        assert_eq!(reloaded.finished_at, None);
        assert_eq!(reloaded.created_at, 500);
        assert_eq!(reloaded.consecutive_rejects, 0);
        assert_eq!(reloaded.nodes[0].status, NodeStatus::Done);
        assert_eq!(
            read_artifact_summary(&dir, &reloaded.artifact_root, &planner.id, "").summary,
            "规划产物"
        );
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Ready);
        assert!(reloaded.nodes[1].artifact.is_none());
        assert!(reloaded.nodes[1].result_summary.is_empty());
        assert!(reloaded.nodes[1].error.is_empty());
        assert!(!dir.join(&worker_rel).join("SUMMARY.md").exists());
        assert_eq!(reloaded.nodes[2].id, verifier.id);
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Cancelled);
        let event = latest_event(&file, "g1").unwrap();
        assert_eq!(event.kind, CoordinationEventKind::NodeManualRetry);
        assert!(format_run_line(event, Some(reloaded)).contains("手动重试"));
        assert_eq!(ready_nodes(reloaded).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证手动重试试图重试活跃节点或依赖未完成的节点时会被确定性拒绝。
    /// Verifies active nodes and nodes with unfinished dependencies cannot be retried.
    #[test]
    fn test_p3_manual_retry_rejects_active_and_unmet_deps() {
        let dir =
            std::env::temp_dir().join(format!("isme-p3-retry-guard-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let members = p2_members();
        let mut tasks = group_task::GroupTasksFile::default();
        let mut me = group_task::MeQueuesFile::default();
        let err = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &run.nodes[1].id,
                members: &members,
                now: 200,
            },
        )
        .unwrap_err();
        assert!(err.contains("尚未定态"));
        {
            let r = file.runs.iter_mut().find(|r| r.id == run.id).unwrap();
            r.nodes[1].status = NodeStatus::Failed;
            r.nodes[2].status = NodeStatus::Cancelled;
        }
        let err = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &run.nodes[2].id,
                members: &members,
                now: 200,
            },
        )
        .unwrap_err();
        assert!(err.contains("依赖节点尚未完成"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证手动重试会取消关联过期群任务并释放「我」队列项，且原机器人离开时按角色回退。
    /// Verifies stale linked tasks are cancelled and role fallback works when a bot left.
    #[test]
    fn test_p3_manual_retry_task_cleanup_and_bot_fallback() {
        let dir =
            std::env::temp_dir().join(format!("isme-p3-retry-task-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker_id = run.nodes[1].id.clone();
        let stale = config::new_session_id();
        {
            let r = file.runs.iter_mut().find(|r| r.id == run.id).unwrap();
            r.nodes[1].status = NodeStatus::Rejected;
            r.nodes[1].bot_id = "b-departed".to_string();
            r.nodes[1].linked_group_task_id = stale.clone();
        }
        let mut tasks = group_task::GroupTasksFile::default();
        tasks.tasks.push(p3_group_task(
            &stale,
            &run.id,
            group_task::GroupTaskStatus::Queued,
        ));
        let mut me = group_task::MeQueuesFile::default();
        me.items.push(p3_me_item(&stale));
        let members = p2_members();
        let outcome = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &worker_id,
                members: &members,
                now: 200,
            },
        )
        .unwrap();
        assert_eq!(outcome.cancelled_tasks, vec![stale.clone()]);
        assert_eq!(outcome.bot_name, "甲");
        assert_eq!(
            tasks.tasks[0].status,
            group_task::GroupTaskStatus::Cancelled
        );
        assert_eq!(me.items.len(), 1);
        assert!(me.items[0].linked_group_task_id.is_empty());
        assert_eq!(me.items[0].attempts, 1);
        let r = run_by_id(&file, &run.id).unwrap();
        assert_eq!(r.nodes[1].bot_id, "b1");
        assert!(r.nodes[1].linked_group_task_id.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证停用群或同群已有其它活跃运行时，手动重试会被拒绝。
    /// Verifies disabled groups and concurrent active runs block manual retries.
    #[test]
    fn test_p3_manual_retry_requires_enabled_group_and_active_exclusivity() {
        let dir =
            std::env::temp_dir().join(format!("isme-p3-retry-scope-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let worker_id = run.nodes[1].id.clone();
        let members = p2_members();
        let mut tasks = group_task::GroupTasksFile::default();
        let mut me = group_task::MeQueuesFile::default();
        file.runs.iter_mut().find(|r| r.id == run.id).unwrap().nodes[1].status = NodeStatus::Failed;
        let mut disabled = file.clone();
        let mut disabled_cfg = config_for(&disabled, "g1");
        disabled_cfg.enabled = false;
        set_config(&mut disabled, "g1", disabled_cfg);
        let err = retry_node(
            &mut disabled,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &worker_id,
                members: &members,
                now: 200,
            },
        )
        .unwrap_err();
        assert!(err.contains("未开启"));
        stop_run(&mut file, &run.id, StopReason::UserStopped, "", 150);
        let group = config::Group {
            id: "g1".to_string(),
            name: "测试群".to_string(),
            created_at: 160,
            memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
            memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        };
        start_run(&mut file, &group, "新任务", &members, 160).unwrap();
        let err = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &worker_id,
                members: &members,
                now: 200,
            },
        )
        .unwrap_err();
        assert!(err.contains("已有活跃协调运行"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 验证手动重试完成后仅提升其下游 Pending 节点，不触发其它已完成节点重跑。
    /// Verifies completion after manual retry promotes only downstream pending nodes.
    #[test]
    fn test_p3_manual_retry_completion_promotes_downstream() {
        let dir =
            std::env::temp_dir().join(format!("isme-p3-retry-flow-{}", config::new_session_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut file = p2_file();
        let run = p2_run(&mut file, 100);
        let planner_id = run.nodes[0].id.clone();
        let worker_id = run.nodes[1].id.clone();
        let verifier_id = run.nodes[2].id.clone();
        {
            let r = file.runs.iter_mut().find(|r| r.id == run.id).unwrap();
            r.nodes[0].attempts = 1;
            r.nodes[1].status = NodeStatus::Failed;
            r.nodes[2].status = NodeStatus::Cancelled;
        }
        let members = p2_members();
        let mut tasks = group_task::GroupTasksFile::default();
        let mut me = group_task::MeQueuesFile::default();
        retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &worker_id,
                members: &members,
                now: 200,
            },
        )
        .unwrap();
        assert_eq!(
            run_by_id(&file, &run.id).unwrap().nodes[2].status,
            NodeStatus::Cancelled
        );
        let dispatched = dispatch_node(&mut file, &run.id, &worker_id, 201);
        let cfg = config_for(&file, "g1");
        let ctx = NodeCompletionContext {
            members: &members,
            cfg: &cfg,
            budget_error: None,
            config_dir: &dir,
            now: 202,
        };
        apply_node_result(
            &mut file,
            &run.id,
            &dispatched,
            true,
            "补充实现并输出摘要",
            &ctx,
        );
        let reloaded = run_by_id(&file, &run.id).unwrap();
        assert_eq!(reloaded.nodes[0].status, NodeStatus::Done);
        assert_eq!(reloaded.nodes[0].attempts, 1);
        assert_eq!(reloaded.nodes[0].id, planner_id);
        assert_eq!(reloaded.nodes[1].status, NodeStatus::Done);
        assert_eq!(reloaded.nodes[1].attempts, 1);
        assert_eq!(reloaded.nodes[2].id, verifier_id);
        assert_eq!(reloaded.nodes[2].status, NodeStatus::Cancelled);
        let outcome = retry_node(
            &mut file,
            ManualRetryRequest {
                group_tasks: &mut tasks,
                me_queues: &mut me,
                config_dir: &dir,
                run_id: &run.id,
                node_id: &verifier_id,
                members: &members,
                now: 203,
            },
        )
        .unwrap();
        assert_eq!(outcome.bot_name, "丙");
        assert_eq!(
            run_by_id(&file, &run.id).unwrap().nodes[2].status,
            NodeStatus::Ready
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
