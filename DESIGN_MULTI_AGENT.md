# IsMe 下一代内核：多 Agent 自主协调落地设计

> 状态：**P1（v2.14.3）、P2（v2.14.4）与 P3 的 Planner 多节点 DAG + 冷启动续跑（v2.14.5）+ 单节点手动重试（v2.14.6）已实现**；P3 余项（独立时间线回放抽屉 UI）仍为设计稿。适用仓库：`/Users/saber-opensource/GitHub/lah`，基线版本 `2.14.2`，P1 落地 `2.14.3`，P2 落地 `2.14.4`，P3 首期落地 `2.14.5`，P3 单节点重试落地 `2.14.6`。
> 目标：把现有「群聊抢单 + `@名字` 自由接力」演进为「确定性编排器 + 异质角色 + 结构化交接 + 独立验收」的任务 DAG 内核。

## 1. 定位与边界

**不另起炉灶。** IsMe 已有进程隔离的 `runner.rs`（超时、并发、用量统计、流解析）、`budget.rs`（ token / 费用闸门）、`tasks.rs` / `group_task.rs` / `auto_dialogue.rs`（状态机与持久化）、`config::write_private_json`（0700 目录 / 0600 原子写）、IPC 与入站 Webhook、实时进度事件。下一代内核只是在这些能力之上补一层**协调编排**，新增一个 `src/coordination.rs` 与少量 UI / 调度接线，不引入新依赖（遵守不变量 53：无 `uuid` / `rand`，ID 复用 `config::new_session_id()`）。

**设计动机来自 2.14.2 真实试跑的两个证据**：

1. Lac 助手 3 在回复中写「任务链已闭环，无需再派发工作」，同时却 `@Lac 助手 2` 派活——自由文本 `@` 让「语义结论」和「调度动作」互相矛盾。
2. 三个同构 `lac` 实例在两轮里反复确认「1+1=2」——同构多开会只制造内耗，角色与权限的异质性才是多 agent 的价值来源。

**非目标**：不做通用分布式框架；不让模型直接写操作编排器的 API；不自动安装 CLI、不触碰用户凭据；不替换现有单机器人对话与自动对话功能。

## 2. 核心原则

| 原则 | 含义 | 落地点 |
| --- | --- | --- |
| 编排确定性 | 谁能接、是否通过、何时停由 Rust 代码判定，模型只提出建议 | `coordination::validate_handoff`、`check_termination` |
| 角色异质 | Planner 只读规划、Worker 可写执行、Verifier 只跑检查 | `AgentRole` + `RoleAssignments`，按机器人分别配提示词 / 工具权限 |
| 产物传指针 | 节点间传 `artifacts/<run>/<node>/` 路径 + ≤240 字摘要，不传聊天全文 | `ArtifactRef` + `build_node_prompt` |
| 独立验收 | Worker 不得自行宣告完成；Verifier 输出 `PASS` / `FAIL` 才可定态 | `Node.role == Verifier` 的专用判定分支 |
| 硬终止 | 轮数、深度、预算、超时、连续驳回任一命中即停，与模型措辞无关 | `check_termination`，优先级高于任何 handoff |
| 可观测可干预 | 结构化事件时间线、随时停止、单节点重试、断点续跑 | `CoordinationEvent` + 协调运行条 / 时间线视图 |

## 3. 总体架构

```
用户 / 入站 Webhook
        │ submit_group_message / handle_inbound_webhook
        ▼
┌─────────────────────────────────────────────────────────┐
│ 编排器 coordination.rs（确定性，无模型调用）              │
│  任务 DAG · 交接契约校验 · 角色派发 · 终止闸门 · 事件流    │
└───────┬──────────────────────────┬──────────────────────┘
        │ group_task::enqueue      │ on_node_finished
        ▼                          ▼
  pump_group_tasks            finish_group_task_reply
        │                          │
        ▼                          ▼
  launch_run ──▶ runner.rs ──▶ handle_run_event
        │                          │
        └──────────┬───────────────┘
                   ▼
      artifacts/<run_id>/<node_id>/  +  coordination.json
                   │
                   ▼
      群聊页进度条 / 时间线视图 / ~/.isme/chat/<群名>.md
```

**与现有模块的接线表**（全部为已有入口）：

| 现有位置 | 改动 | 说明 |
| --- | --- | --- |
| `src/main.rs` `LightAgent` 状态 | 新增 `coordination: coordination::CoordinationFile` | 启动时 `coordination::load(&dir)`，与 `auto_dialogue` 并列 |
| `submit_group_message` / `handle_inbound_webhook` | 若本群协调模式开启，经 `coordination::start_run` 建 Run 并派发首节点 | 与 `start_chain` 互斥 |
| `pump_group_tasks` | 在 `group_claim_cursor` / `pick_claimant_excluding` 之后调用 `coordination::tick` | 复用 200ms `GROUP_STATUS_POLL_MS` 轮询 |
| `finish_group_task_reply` | 先保留「执行完毕 · 完整结果」群聊回复，再调 `coordination::on_node_finished(&job, done, answer)` | 单一完成入口，避免双状态机分叉 |
| `persist_auto_dialogue` 旁 | 新增 `persist_coordination` | 复用 `config::write_private_json` |
| `render_group_chat` / `render_auto_progress_strip` | 扩展为「协调运行条」；新增时间线抽屉 | 进度 detail 限制 120 字 |
| `save_group_manage` | 新增协调模式开关与角色分配输入；与自动对话开关互斥 | 保存前校验角色对应的机器人存在且不冲突 |
| 删群 / 删机器人 | 调 `coordination::remove_group` / `remove_bot` | 清理关联 Run、事件与产物索引（产物文件不自动删除，避免误删用户数据） |
| `src/i18n_en.rs` | 新增文案按 Unicode 升序补齐，无死词条 | 遵守不变量 55 |

## 4. 数据结构（`src/coordination.rs` 草案）

```rust
pub const COORDINATION_VERSION: u32 = 1;
pub const COORDINATION_FILE_NAME: &str = "coordination.json";
pub const MAX_RUNS: usize = 32;
pub const MAX_NODES_PER_RUN: usize = 64;
pub const MAX_EVENTS: usize = 500;
pub const MAX_DETAIL_CHARS: usize = 120;      // 同步到群聊记录的进度摘要上限
pub const MAX_SUMMARY_CHARS: usize = 240;
pub const MAX_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_RUN_ARTIFACT_BYTES: u64 = 16 * 1024 * 1024;
pub const HANDOFF_FENCE: &str = "isme-handoff";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole { #[default] Worker, Planner, Verifier }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    #[default] Pending, Ready, Running, Done, Failed, Rejected, Skipped, Cancelled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    #[default] Running, Done, Stopped, Exhausted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinationEventKind {
    #[default] RunStarted, NodeReady, NodeClaimed, HandoffAccepted, HandoffRejected,
    NodeDone, VerificationPassed, VerificationFailed, RunStopped, RunExhausted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    #[default] None, Completed, MaxNodes, MaxDepth, Budget, Timeout,
    ConsecutiveRejects, UserStopped, GroupRemoved, BotRemoved,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RoleAssignments {
    #[serde(default)] pub planner_bot_id: String,
    #[serde(default)] pub worker_bot_ids: Vec<String>,
    #[serde(default)] pub verifier_bot_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GroupCoordinationConfig {
    #[serde(default)] pub enabled: bool,               // 默认 false，按群显式开启
    #[serde(default = "default_max_nodes")] pub max_nodes: u32,     // 6，范围 1..32
    #[serde(default = "default_max_depth")] pub max_depth: u32,     // 3，范围 1..8
    #[serde(default = "default_max_rejects")] pub max_rejects: u32, // 2，范围 0..5
    #[serde(default = "default_timeout_secs")] pub timeout_secs: u64, // 600，范围 30..3600
    #[serde(default = "default_true")] pub progress_sync: bool,     // 默认 true
    #[serde(default)] pub roles: RoleAssignments,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoordinationFile {
    #[serde(default)] pub version: u32,
    #[serde(default)] pub groups: BTreeMap<String, GroupCoordinationConfig>,
    #[serde(default)] pub runs: Vec<Run>,
    #[serde(default)] pub events: Vec<CoordinationEvent>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    #[serde(default)] pub id: String,
    #[serde(default)] pub group_id: String,
    #[serde(default)] pub group_name: String,
    #[serde(default)] pub topic: String,
    #[serde(default)] pub status: RunStatus,      // Running | Done | Stopped | Exhausted
    #[serde(default)] pub stop_reason: StopReason,
    #[serde(default)] pub created_at: u64,
    #[serde(default)] pub updated_at: u64,
    #[serde(default)] pub finished_at: Option<u64>,
    #[serde(default)] pub nodes: Vec<Node>,
    #[serde(default)] pub artifact_root: String,  // artifacts/<run_id>
    #[serde(default)] pub tokens_used: u64,
    #[serde(default)] pub cost_cents: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)] pub id: String,
    #[serde(default)] pub run_id: String,
    #[serde(default)] pub parent_id: String,
    #[serde(default)] pub depth: u32,
    #[serde(default)] pub role: AgentRole,
    #[serde(default)] pub bot_id: String,
    #[serde(default)] pub bot_name: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub goal: String,
    #[serde(default)] pub acceptance: String,
    #[serde(default)] pub deps: Vec<String>,      // 全部 Done 后该节点才 Ready
    #[serde(default)] pub status: NodeStatus,
    #[serde(default)] pub attempts: u32,
    #[serde(default)] pub linked_group_task_id: String,
    #[serde(default)] pub linked_task_id: String,
    #[serde(default)] pub artifact: Option<ArtifactRef>,
    #[serde(default)] pub result_summary: String,
    #[serde(default)] pub error: String,
    #[serde(default)] pub created_at: u64,
    #[serde(default)] pub started_at: Option<u64>,
    #[serde(default)] pub finished_at: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtifactRef {
    #[serde(default)] pub path: String,           // 相对配置目录，禁止 .. 与绝对路径
    #[serde(default)] pub sha256: String,
    #[serde(default)] pub summary: String,        // ≤240 字
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HandoffContract {
    #[serde(default)] pub to_role: AgentRole,
    #[serde(default)] pub to_bot_id: String,      // 空则由编排器按角色选空闲成员
    #[serde(default)] pub goal: String,
    #[serde(default)] pub artifact_paths: Vec<String>,
    #[serde(default)] pub done_when: String,
    #[serde(default)] pub constraints: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CoordinationEvent {
    #[serde(default)] pub id: String,
    #[serde(default)] pub run_id: String,
    #[serde(default)] pub node_id: String,
    #[serde(default)] pub at: u64,
    #[serde(default)] pub kind: CoordinationEventKind,
    #[serde(default)] pub bot_name: String,
    #[serde(default)] pub detail: String,         // ≤120 字
}
```

所有字段均带 `#[serde(default)]`，文件缺失或旧版可直接升级。`load` / `save` 走 `config::write_private_json`，`sanitize` 统一裁剪长度、裁剪保留上限、去重 ID、修正非法路径。

## 5. 结构化交接协议

模型在回复末尾输出一个 fenced JSON 块（无新依赖，手写限长提取，块长 ≤4000 字符）：

````markdown
```isme-handoff
{"to_role":"verifier","goal":"运行 cargo test --all-targets 并检查新增单测","artifact_paths":["artifacts/<run_id>/<node_id>/patch.diff"],"done_when":"cargo test 退出码 0 且 clippy 零告警","constraints":"不修改 Cargo.lock"}
```
````

`validate_handoff` 在派发前顺序校验，任一条失败即**退回当前节点重写**（附具体错误，计入 `attempts`，不创建新节点）：

1. JSON 语法合法、字段类型正确、块未超长；
2. `to_role` 属于 Planner / Worker / Verifier，且该角色在 `RoleAssignments` 中有有效机器人；
3. `to_bot_id` 非空时必须属于本群，且不等于当前 `node.bot_id`；
4. `goal` 非空且 ≤1000 字符，不得为空泛指令；
5. `artifact_paths` 每项为相对路径、无 `..`、不越出 `artifacts/<run_id>/`；
6. 新节点 `depth = current.depth + 1` 不超过 `max_depth`，`nodes.len() + 1` 不超过 `max_nodes`；
7. 不形成环（`deps` 中不允许出现当前节点或任何祖先节点）；
8. `budget::check_auto_budget` 与 `check_auto_cost_budget` 通过。

**兼容策略**：P1 阶段若模型未输出 `isme-handoff` 块，回退到 `auto_dialogue::parse_delegation` 的 `@成员名` 语义并额外记录一条「非结构化交接」事件；P2 起协调模式要求结构化交接，回退仅保留给旧自动对话模式。

**Verifier 判定**：协调模式下 Verifier 的提示词要求输出首行 `PASS` 或 `FAIL <原因摘要>`。编排器只认首行标记，不解析自然语言结论——这正是 2.14.2 试跑中「说已闭环却又派活」的根治点。

## 6. 状态机与调度算法

### 6.1 节点状态流转

```
Pending ──(deps 全 Done 且 bot 空闲且预算通过)──▶ Running
Running ──(CLI 成功 + Planner/Worker 交接校验通过)──▶ Done（同时创建下游节点）
Running ──(CLI 成功但交接校验失败)──▶ Rejected（attempts+1，退回重写，≤max_rejects）
Running ──(CLI 失败 / Verifier FAIL)──▶ Rejected（附错误摘要回传上游 Worker）
Pending/Ready/Running ──(run 终止 / 用户停止)──▶ Cancelled
Done/Rejected/Cancelled ──(单节点手动重试，P3)──▶ Ready
```

### 6.2 终止条件（按优先级，先判硬停再派发）

| 优先级 | 条件 | StopReason |
| --- | --- | --- |
| 1 | 用户点「停止」/ 关开关 / 删群 / 删关键角色机器人 | `UserStopped` / `GroupRemoved` / `BotRemoved` |
| 2 | 同群发送新用户消息（终止旧 run，与 `start_chain` 行为一致） | `UserStopped` |
| 3 | `now - run.created_at > timeout_secs` | `Timeout` |
| 4 | `tokens_used` 或 `cost_cents` 超预算闸门 | `Budget` |
| 5 | 同一 Worker 连续驳回次数 > `max_rejects` | `ConsecutiveRejects` |
| 6 | `nodes.len() >= max_nodes` 或存在 `depth > max_depth` 的派活请求 | `MaxNodes` / `MaxDepth` |
| 7 | 无 `Ready` 节点且无 `Running` 节点 | `Completed` |

终止动作统一经 `stop_run`：把未终态节点标 `Cancelled`、取消对应 `Queued` 的 `group_task`（复用 `auto_dialogue::cancel_queued_...` 相同思路）、记录终态事件并持久化。

### 6.3 调度循环（复用 200ms 轮询）

```rust
fn tick(&mut self, cx: &mut Context<Self>) {
    let now = tasks::unix_now();
    let group_ids: Vec<String> = /* 当前所有 enabled 协调群 */;
    for gid in group_ids {
        let Some(run_id) = self.coordination.active_run_id(&gid) else { continue };
        if coordination::check_termination(&mut self.coordination, &run_id, now, &self.global, &self.usage) {
            self.cancel_run_tasks(&run_id);
            self.persist_coordination();
            continue;
        }
        let run = self.coordination.run(&run_id).cloned().unwrap();
        let cfg = coordination::config_for(&self.coordination, &gid);
        let ready = coordination::ready_nodes(&run);
        for node in ready {
            if self.bot_busy_by_id(&node.bot_id) { continue }
            let prompt = coordination::build_node_prompt(&run, &node, &cfg);
            let job = group_task::enqueue(&mut self.group_tasks, group_task::NewGroupTask {
                group_id: gid.clone(), group_name: run.group_name.clone(),
                prompt, message: /* 供群聊展示的短描述 */,
                speaker: "协调编排".to_string(),
                target_bot_id: node.bot_id.clone(),
                chain_id: run.id.clone(), chain_round: node.depth,
                exclude_bot_id: String::new(), ..Default::default()
            });
            coordination::mark_dispatched(&mut self.coordination, &node.id, &job.id);
        }
    }
    self.persist_coordination();
    self.persist_group_tasks();
    self.pump_group_tasks(cx);
}
```

`build_node_prompt` 只允许注入三类上下文：原始 `run.topic`、上游节点的 `ArtifactRef`（路径 + ≤240 字摘要 + `done_when`）、以及当前节点自身的 `goal` / `acceptance`。**禁止注入完整群聊记录**，避免上下文滚雪球。

`on_node_finished` 按角色分派：

- `Planner`：解析交接块或计划数组 → 校验 → 建 `Pending` 节点及 `deps`；
- `Worker`：抽取产物摘要（优先由 CLI 在 `artifacts/<run>/<node>/SUMMARY.md` 写出，否则取 `short_summary(answer, 240)`）→ 校验交接 → 建下游节点；
- `Verifier`：首行 `PASS` → 节点 `Done`；`FAIL ...` → 找到其验收的上游 Worker 节点标 `Rejected` 并把错误摘要加入重试提示词，计数 +1。

## 7. 持久化、权限与兼容性

- `coordination.json`：私有配置目录（`ISME_CONFIG_DIR` 优先，否则 `~/Library/Application Support/IsMe`），0700 目录 + 0600 文件 + `write_private_json` 原子替换，与 `auto_dialogue.json` 同级。
- `artifacts/<run_id>/<node_id>/`：0700 目录；单节点 ≤2 MiB、单 run ≤16 MiB，超额拒收并返回明确错误；`artifact_paths` 只允许相对路径且必须落在该 run 目录内。
- 保留上限：≤32 run、≤64 节点/run、≤500 事件；`sanitize` 优先保留 Running 与最近终态 run，事件按时间裁剪。
- **与自动对话互斥**：`GroupAutoConfig.enabled` 与 `GroupCoordinationConfig.enabled` 不可同时为 true；`save_group_manage` 打开其中一个时自动关闭另一个并停止对应运行链，避免两个状态机同时向 `group_tasks.json` 派活。
- **群聊记录**：沿用 `config::chat_dir()`（`~/.isme/chat/<群名>.md`，测试可用 `ISME_CHAT_DIR` 覆盖）；同步进度以「进度播报」身份追加，detail 截断 120 字，不冒充「我」、不写 `me_queues.json`、不恢复 NotifyRule 或出站 Webhook（延续不变量 59）。
- **回滚**：关闭协调开关或删除 design 文件后，旧 `bots.json` / `group_tasks.json` / `auto_dialogue.json` 全部保持可用；协调状态只增不改旧 schema。

## 8. UI 与可观测性

1. **群聊页协调运行条**（现有进度条扩展）：显示 `run` 短码、节点数 `d/t`、当前角色、驳回次数、耗时、已用预算；按钮「停止」与「查看时间线」。
2. **时间线抽屉 / `View::Coordination`**：按时间列出 `CoordinationEvent`，可筛选节点；每条节点显示角色、机器人、状态、产物路径、驳回原因；P3 提供「重试该节点」「从该节点继续」。
3. **群管理弹窗**：「协调运行」开关（与「自动对话」互斥）、`max_nodes` / `max_depth` / `max_rejects` / `timeout_secs` 输入、以及 Planner / Worker / Verifier 角色对应的机器人选择。
4. **进度文案规范**：群聊记录只写 `进度同步 · <事件名> · <角色/机器人> · <≤120字摘要>`，完整提示词与错误只留在 `coordination.json` 与时间线 UI。

## 9. 分阶段实施与验收标准

| 阶段 | 范围 | 验收标准 |
| --- | --- | --- |
| **P1 结构化交接** | 新增 `coordination.rs` 的数据结构 / 解析 / 8 条校验 / `sanitize`；群聊同步 detail 缩到 120 字；保留 `@` 回退 | 8 条校验规则各有单测；真实群跑 3 节点，无「语义与派活矛盾」；群聊进度行不再带整段提示词 |
| **P2 DAG + 产物 + Verifier** | `Run` / `Node` / `ArtifactRef`、角色分配 UI、`tick` / `on_node_finished`、验收回传、硬终止闸门 | MVP「给 IsMe 加一个小功能并验收」：Planner 拆 3 节点 → Worker 改代码写产物 → Verifier 跑 `cargo test`；失败带错误回传，连续驳回 2 次硬停；删群 / 删机器人清理关联状态 |
| **P3 自动拆解与回放** | Planner 直接产出 DAG（v2.14.5）、冷启动恢复 Running run（v2.14.5）、单节点手动重试（v2.14.6）；独立时间线回放抽屉 UI（待做） | 已落地：重启应用后未完成 run 从 Ready 节点续跑，Planner 一次产出多节点 DAG；对任一依赖已完成的终态节点可原地单步重试且不重跑已 Done 的依赖；待做：独立时间线回放抽屉 |

**建议不变量（落代码时追加到 `DEVELOPMENT.md` 第 6 节，编号 60–63）**：

- 60. 协调模式与自动对话按群互斥，切换即终止旧运行链与未接单任务。
- 61. 所有派活、验收与终止判定在编排器完成；模型仅通过 `isme-handoff` 块提议，未过 8 条校验不得建节点。
- 62. 协调进度同步群聊记录时 detail ≤120 字，不注入全文提示词，不冒充「我」，不入 `me_queues.json`。
- 63. 产物路径必须在 `artifacts/<run_id>/` 内且受 2 MiB / 16 MiB 限额，违反者拒绝入队。

## 10. 测试矩阵与主要风险

**单元测试**（`src/coordination.rs` `#[cfg(test)]`，目标 ≥16 个）：`isme-handoff` 解析与限长、8 条校验逐条拒绝、DAG `deps` 环检测、节点状态非法跃迁、`check_termination` 各优先级、产物路径穿越拦截、`sanitize` 裁剪与排序、删群 / 删机器人清理、旧文件升级兼容。

**端到端试跑**：先用隔离 `ISME_CONFIG_DIR` + 模拟 CLI（沿用 `/tmp/isme-trial-Tu2j7T/fake-bot.sh` 思路）验证状态机，再在真实测试群用 2–3 个角色跑 MVP 场景；与 2.14.2 试跑一样保留完整事件链与群聊记录用于对照。

| 风险 | 应对 |
| --- | --- |
| 模型不输出交接块或格式错乱 | P1 回退 `@` 语义并记事件；P2 退回重写且计入 `attempts`，连续失败由 `ConsecutiveRejects` 硬停 |
| Verifier 误判（把 FAIL 写成 PASS） | Verifier 使用独立机器人 / 不同系统提示词，验收标准写成可执行命令，首行标记外不采信 |
| 产物膨胀、上下文滚雪球 | 2 MiB / 16 MiB 限额 + 只传路径与 ≤240 字摘要 + 禁止注入群聊全文 |
| 同构模型内耗 | 角色分配要求 Planner / Worker / Verifier 尽量使用不同机器人或不同权限配置 |
| 预算与自动对话叠加失控 | 编排器复用 `budget::check_auto_budget` / `check_auto_cost_budget`，并与群互斥开关联动 |
| 硬终止后残留排队任务 | `stop_run` 统一按 `run_id` 取消 `Queued` 的 `group_task`，复用 2.14.2 的取消路径 |

---

P1 落地记录（v2.14.3）：`src/coordination.rs` 实现 `HandoffContract` / `extract_handoff` / 8 条校验 / `resolve_handoff` / `coordination.json` / `strip_handoff_fence` 与 18 个单测；接线 `advance_auto_dialogue` 与 `finish_group_task_reply`，隔离试跑验证 3 节点结构化交接与非法交接拒绝两条链路。P2 再补 `Run` / `Node` DAG、`tick` / `on_node_finished`、Verifier 判定与群管理角色 UI；P1 阶段 `coordination.json` 仅存 `groups` 与 `events`，`Run` / `Node` 结构在 P2 接入时启用以避免死代码。

P2 落地记录（v2.14.4）：`src/coordination.rs` 扩展为 3087 行（31 个单元测试），新增 `Run` / `Node` / `ArtifactRef` / `NodeStatus` / `RunStatus` / `StopReason`、`start_run` / `ready_nodes` / `mark_dispatched` / `check_termination` / `stop_run` / `extract_verdict` / `build_node_prompt` / `apply_node_result` 与产物读写；`main.rs` 接线 `start_coordination_run`、`tick_coordination`、`advance_coordination`、200ms 轮询、完成分流、硬终止取消、群管理协调开关与角色分配输入、群聊页协调运行条，与自动对话按群互斥。隔离试跑验证正常 DAG（Planner → Worker → Verifier PASS，3 节点，无 @ 回退、无协议围栏）与验收驳回重试（Verifier FAIL → 上游 Worker Rejected + 带原因重试 → PASS，5 节点）两条链路。

P3 首期落地记录（v2.14.5）：`src/coordination.rs` 扩展为 4183 行（40 个单元测试），新增 `isme-plan` 多节点计划围栏（`PLAN_FENCE` / `MAX_PLAN_NODES = 16` / `MAX_PLAN_CHARS = 8000`、`PlanContract` / `PlanNodeSpec` / `PlanParse`、`extract_plan`、`validate_plan`、`plan_topology`、`create_plan_nodes`、`select_plan_bot`、`reject_and_retry`），Planner 提示词给出协议与剩余上限，`strip_handoff_fence` 同步剥离两类围栏，新增 `plan_accepted` / `plan_rejected` / `run_resumed` 事件；无 `isme-plan` 时继续兼容 `isme-handoff`，非法计划驳回并带原因重试，非 Planner 的 `isme-plan` 忽略。新增 `resume_on_startup` / `ResumeOutcome` 并在 `LightAgent::new` 中接线：保留已 Done 节点与产物，过期 Running 节点退回 Ready、取消关联旧群任务并释放「我」队列项，停用群残留 run 标 `UserStopped`，依赖满足的 Pending 节点提升 Ready，由首次 200ms 轮询续派。隔离试跑验证 Planner 一次产出菱形 DAG（2 个并行 Worker → 依赖两者的 Verifier PASS，4 节点）与崩溃重启续跑（`run_resumed` 2 节点、旧任务取消、Planner 未重跑、4 节点 PASS）两条链路。

P3 单节点手动重试落地记录（v2.14.6）：`src/coordination.rs` 扩展为 4660 行（46 个单元测试），新增 `NodeManualRetry` 事件、`NodeStatus::label`、`ManualRetryRequest` / `ManualRetryOutcome` 与 `retry_node`；对依赖全 `Done` 的终态节点原地退回 `Ready`，校验群开关、活跃运行互斥、节点定态与机器人归属（原机器人离开则按角色回退），清理旧 `SUMMARY.md` 与关联排队群任务并释放「我」队列项，必要时重开已结束 run、刷新超时窗口并清零连续驳回；`main.rs` 在协调条展示最近运行的节点胶囊与「重试」按钮，重试后立刻持久化并由 200ms 轮询续派；`EN_TABLE` 1459 → 1461 条，新增不变量 69。隔离试跑验证已完成 4 节点 DAG 中仅手动重试一个 Worker：该节点 `attempts=2` 并重写 `SUMMARY.md`，Planner / 另一 Worker / Verifier 均 `attempts=1` 未重跑，事件序列为 `node_manual_retry → node_claimed → node_done → run_exhausted`。P3 余项：独立时间线回放抽屉 UI。
