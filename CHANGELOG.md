# CHANGELOG.md — IsMe 版本历史

> 按版本从新到旧记录每次交付的变更；一次完整交付（含纯文档改动）递增 1 个版本，规则见 [AGENTS.md](AGENTS.md) 的 0.3 节，当前版本以 `Cargo.toml` 为准。面向用户的功能与配置说明见 [README.md](README.md)，开发参考见 [DEVELOPMENT.md](DEVELOPMENT.md)。

## v2.14.9

- **lac 与其他 CLI 平级（移除「子控制」中间层，v2.14.9）**：撤销 v2.14.8 的 `CliSubPanel` / `cli-sub-providers` / `cli-sub-lac`「子控制」行；工作台仍为六标签，「CLI 控制」标签头部直接渲染「控制目标：Pi CLI / Codex CLI / Gemini CLI / Lac CLI」四个平级按钮（共用 `CLI_CONTROL_TARGETS` 常量与 `cli-provider-{key}` ID，Lac 按钮为 `cli-provider-lac`、文案 `Provider::Lac.label()` = `Lac CLI`）。选中 Lac 时内容区走 `render_lac`、`refresh-lac` 与 `lac_summary()`，选中其余三者走 `render_cli`、`refresh-cli` 与 CLI 摘要；`cli_select_provider(Provider::Lac)` 直接调 `lac_enter`，`enter_cli_target` 按当前目标分派，删除不再使用的 `cli_center::CLI_KINDS` 与两条「CLI 目标」「子控制：」词典键（`EN_TABLE` 1463 → 1461 条）。自检新增第四个平级目标断言（682 → 683 项）；源码 69,588 → 69,535 行；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（124 通过 + 1 忽略）、`cargo build` 与 `--selftest` 683 项通过；同步 README.md、DEVELOPMENT.md、AGENTS.md。

## v2.14.8

- **lac 控制并入 CLI 控制下（v2.14.8）**：工作台一级标签由七个收敛为六个（凝练精华 / 展示自我 / 任务队列 / CLI 更新 / 思维沉淀 / CLI 控制），移除独立 `studio-tab-lac`；进入「CLI 控制」后新增子控制行（`cli-sub-providers`「CLI 目标」与 `cli-sub-lac`「lac 控制」，前缀文案「子控制：」），选中 lac 时复用原 `render_lac` 全部能力与 `refresh-lac` 刷新按钮，选中 CLI 目标时显示 Pi / Codex / Gemini 三选一与六张卡片及 `refresh-cli`；新增 `CliSubPanel` 枚举与 `CliPanel.sub` 字段、切换入口 `cli_select_sub` / `enter_cli_sub`，顶部摘要按子面板分派（lac 摘要抽为 `lac_summary`），侧栏工作台副标题同步为六模块。`EN_TABLE` 1461 → 1463 条（新增「CLI 目标」「子控制：」，修正摘要排序），源码 69,502 → 69,588 行；自检更新七标签为六标签并验证 lac 不出现在工作台一级标签，682 项全部通过，`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（124 通过 + 1 忽略）、`cargo build` 与隔离启动冒烟通过。

## v2.14.7

- **按 `DESIGN.md` 重新设计 UI 风格（QuestUI 设计系统）**：新增 `src/questui.rs` 集中管理奇幻 RPG 风格令牌——#CA8A04 主金 / #DAA520 亮边 / #B8780A 深金 / #991B1B 绛红 / #581C87 皇家紫 / #1A0F0A·#2C1A10·#3D2517 深棕层叠 / #F5E6D3 羊皮纸文字、8px 间距刻度、2/4/6/8px 棱角圆角与 #CA8A04 金色辉光阴影；规范字体 Cinzel（标题）/ Spectral（正文）/ Fira Code（等宽），本机缺失时自动回退 Songti SC / Menlo 以保持双衬线质感。三套主题统一到 QuestUI 深棕层叠：默认 `Rainbow` 为黄金王国规范色，`Warp` 为秘境紫金，`Dawn` 为晨曦堡（保留 Okabe-Ito 蓝/朱红色盲友好状态色），窗口外观统一深色，静态晨光带 / 星轨 / 宝石光带与语法高亮配色同步更新。全应用按钮按 Primary / Secondary / Ghost / Destructive 四变体重做，主按钮与品牌徽记改鎏金渐变，状态胶囊改 2px 雕刻芯片，卡片与重要头部加 2px 鎏金顶边与辉光，圆角全局收敛到 4/6/8px。源码 69,222 → 69,502 行；`EN_TABLE` 维持 1461 条（三条主题副标题同步），新增 `test_questui_design_system` 4 项自检（`--selftest` 678 → 682 项），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（124 通过 + 1 忽略）、`cargo build` 与隔离启动截图冒烟全部通过；更新不变量 46 / 57 并新增开发文档 5.28。

## v2.14.6

- **多 Agent 协调内核 P3：单节点手动重试（v2.14.6）**：`src/coordination.rs` 扩展为 4660 行（46 个单元测试），新增 `NodeManualRetry` 事件、`NodeStatus::label`、`ManualRetryRequest` / `ManualRetryOutcome` 与 `retry_node`。用户可对任一依赖全为 `Done` 的终态节点原地重试：内核校验 run 存在、群协调开启、同群无其它活跃运行、节点已定态、依赖已完成与原机器人归属（离开时按角色回退），仅将目标节点退回 `Ready` 并清空其关联群任务 / 错误 / 产物字段，删除旧 `SUMMARY.md` 避免误读旧产物，取消过期排队群任务并释放「我」队列项；若 run 已结束则重开为 `Running`、刷新超时窗口并清零连续驳回，绝不重跑已 `Done` 的依赖或其它节点。群聊页协调运行条改为展示最近一条 run 的节点胶囊与终态节点「重试」按钮，点击后 `retry_coordination_node` 立即持久化并触发 200ms 轮询续派，校验失败以警告提示且不改写 DAG。源码 68,674 → 69,222 行；`cargo test` 119 → 124 通过 + 1 忽略（新增 6 项），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo build`、`--selftest` 678 项均通过；`EN_TABLE` 1459 → 1461 条，新增不变量 69。隔离试跑验证 4 节点完成态 DAG 中仅手动重试一个 Worker：该节点 `attempts=2` 并重写 `SUMMARY.md`，Planner / 另一 Worker / Verifier 均 `attempts=1` 未重跑，事件序列 `node_manual_retry → node_claimed → node_done → run_exhausted`。P3 余项为独立时间线回放抽屉 UI。

## v2.14.5

- **多 Agent 协调内核 P3 首期：Planner 多节点 DAG 与冷启动续跑（v2.14.5）**：`src/coordination.rs` 扩展为 4183 行（40 个单元测试）。新增 `isme-plan` 围栏协议（`PlanContract` / `PlanNodeSpec` / `extract_plan`，围栏体 ≤8000 字符、单次 ≤16 节点），Planner 节点提示词给出 schema 与剩余节点 / 深度上限；`validate_plan` 先校验局部 ID 合法唯一、依赖仅指向局部或已完成节点、Kahn 拓扑无环与逐节点深度，再对每个计划节点复用 `validate_handoff` 的角色分配、目标归属与禁自派、目标具体度、产物路径与字节限额、预算闸门与节点上限；`create_plan_nodes` 映射局部 ID 到真实节点 ID 并按角色候选轮转派机器人，支持并行分支与依赖汇合。非法计划驳回、计连续驳回并创建带原因的重写重试节点，新增 `plan_accepted` / `plan_rejected` 事件；`strip_handoff_fence` 同步剥离 `isme-handoff` 与 `isme-plan`，无 `isme-plan` 时继续兼容单交接，非 Planner 的 `isme-plan` 忽略。新增 `resume_on_startup` 并在应用启动时接线：保留已 `Done` 节点与产物，将崩溃遗留的 `Running` 节点退回 `Ready`、取消旧群任务并释放「我」队列项，停用协调群的残留 run 标 `UserStopped`，依赖满足的 `Pending` 提升 `Ready` 并记 `run_resumed`，随后由 200ms 轮询续派且不重跑已完成节点。源码 67,562 → 68,674 行；`cargo test` 110 → 119 通过 + 1 忽略（新增 9 项），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo build` 零告警；隔离试跑验证 Planner 一次产出 4 节点菱形 DAG（并行 Worker + Verifier PASS）与运行中崩溃重启续跑（`run_resumed` 2 节点、Planner 未重跑、最终 PASS）两条链路。新增不变量 67–68；P3 余项为单节点手动重试与时间线回放 UI。

## v2.14.4

- **多 Agent 协调内核 P2：Run / Node DAG 调度与独立验收（v2.14.4）**：在 `src/coordination.rs`（约 3087 行，31 个单元测试）落地有界 `Run` / `Node` DAG 状态机（`MAX_RUNS = 32`、`MAX_NODES_PER_RUN = 64`），`coordination.json` 新增 `runs` 并在 `sanitize` 中裁剪修复过期状态。群消息与入站 webhook 在开启协调模式的群中经 `start_coordination_run` 建 Run（与自动对话按群互斥，不写 `me_queues.json`、不创建 `auto_dialogue` 链）；200ms 轮询 `tick_coordination` 先执行 `check_termination`（超时 → 预算 → 连续驳回 → 深度 → 节点上限 → 自然完成），再把 `ready_nodes` 投入群任务池并 `mark_dispatched`。`finish_group_task_reply` 按 `chain_id` 分流至 `advance_coordination`：Worker / Planner 通过 P1 的 8 条交接校验才建下游节点，失败创建带错误摘要的 `Ready` 重试节点；Verifier 只认剥离围栏后的首行 `PASS` / `FAIL <原因>`，FAIL 将上游 Worker 标 `Rejected`、原因回传重试节点并累计连续驳回。节点产物目录 `artifacts/<run_id>/<node_id>/`（0700，优先读取 `SUMMARY.md`，≤2 MiB / 单 run ≤16 MiB），`build_node_prompt` 仅传主题、上游产物指针（路径 + ≤240 字摘要 + 验收标准）与当前节点目标，禁止注入群聊全文。群管理弹窗新增「多 Agent 协调运行」开关（与自动对话互斥）及 Planner / Worker / Verifier 角色 ID 输入，群聊页新增协调运行条（节点进度、驳回计数、停止按钮），同步进度仍为「进度播报」且详情 ≤120 字。删群 / 删机器人同步清理运行与关联任务。`EN_TABLE` 1446 → 1459 条，源码 64,933 → 67,562 行；`cargo test` 110 通过 + 1 忽略（新增 13 项），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo build` 零告警；隔离环境正常 DAG（3 节点 PASS，3.2 秒）与验收驳回重试（5 节点，FAIL → 带原因重试 → PASS）两条链路试跑通过。

## v2.14.3

- **多 Agent 协调内核 P1：结构化交接与进度精简（v2.14.3）**：新增 `src/coordination.rs`（约 1083 行，18 个单元测试）与私有状态 `coordination.json`（v1，≤500 事件，0700 / 0600 原子写）。模型在回复末尾输出 `isme-handoff` 围栏 JSON（`to_role` / `to_bot_id` / `goal` / `artifact_paths` / `done_when` / `constraints` / `deps`），编排器按 8 条确定性规则校验：语法 / 类型 / 单块 / 限长（≤4000 字符）、角色有本群有效机器人、指定目标属于本群且不自派、目标非空不空泛且 ≤1000 字、产物路径位于 `artifacts/<chain_id>/` 内且 ≤2 MiB / 单 run ≤16 MiB、深度与节点上限、无自环 / 祖先环、自动预算闸门。结构化交接通过才按 `goal` + 验收标准构造下游任务并记 `handoff_accepted`；有交接块但校验失败记 `handoff_rejected` 并终止链路，绝不回退自由文本 `@` 派活（根治「说已闭环却又派活」的语义矛盾）；无交接块才保留旧 `@成员名` 回退并记 `non_structured_handoff`。`strip_handoff_fence` 从群聊可见回复与进度摘要剥离协议围栏，`auto_dialogue::format_progress_line` 详情裁至 120 字，不再注入整段提示词；删群 / 删机器人同步清理协调设置与事件。设计稿 `DESIGN_MULTI_AGENT.md` 的 P2（DAG / 产物库 / Verifier / 角色 UI）与 P3 留待后续。`EN_TABLE` 1445 → 1446 条，源码 63,721 → 64,933 行；`cargo test` 97 通过 + 1 忽略（新增 18 项），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo build` 零告警，隔离环境结构化交接（3 节点）与非法交接拒绝两条链路试跑通过。

## v2.14.2

- **机器人自动对话、互相派活与实时进度同步（v2.14.2）**：新增 `src/auto_dialogue.rs`（约 560 行，含 4 个单元测试）与私有状态 `auto_dialogue.json`（v1，≤32 链路 / ≤200 事件，0700 / 0600 原子写）；群聊管理弹窗新增「自动对话」与「进度同步到群聊」开关及最大接力轮数（1–20，默认 8，按群显式开启、默认关闭）。开启后用户群消息（含入站 webhook）经 `start_chain` 建链，`chain_id` / `chain_round` 穿过 `me_queues.json` 与 `group_tasks.json`；`pump_group_tasks` 用 `pick_claimant_excluding` 排除上一位发言者；`advance_auto_dialogue` 在机器人完成后按回复中的 `@成员名` 派活给对应成员（附原始任务与具体工作）或自动接力给其他空闲成员，受自动预算闸门与轮数上限约束；失败、预算拦截、轮数耗尽、关闭开关、新用户消息或点群聊页「停止」均终止链路并取消其未接单任务。进度事件实时显示在群聊页进度条（轮次、最近发言与最近三条进度），按开关以「进度播报」身份同步到 `~/.isme/chat/<群名>.md`，绝不冒充「我」或触发入站队列；删群 / 删机器人同步清理。`EN_TABLE` 1407 → 1445 条（补齐新文案与 v2.14.0 遗留 3 条），源码 62,384 → 63,721 行；`cargo test auto_dialogue::tests` 4 项通过（合计 79 通过 + 1 忽略），`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 零告警，临时 `ISME_CONFIG_DIR` 冒烟启动通过。

## v2.14.1

- **清理无指向、无引用文件与失效词条（v2.14.1）**：删除仓库内无代码 / 文档指向的孤立文件 `.atlas/cache/demand-00.json`（旧 Markdown 静态图缓存）、`assets/app-icon-1024.miora`（图标源图伴随描述文件，PNG 与 icns 均已由打包脚本引用）、根目录 `.DS_Store` 与 `.openidea/changelists.json`（IDE 本地状态）；删除英文词典 `EN_TABLE` 中 121 条中文键已不在任何源码出现的失效词条（已移除的声明式自定义 CLI、机器人通知链 / Webhook、旧权限模式与旧空态提示等，条数 1528 → 1407，`src/i18n_en.rs` 3509 → 3124 行，仍保持 Unicode 升序与二分查找）。`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 零告警，`cargo check` 无 dead_code 告警。

## v2.14.0

- **工作台新增「CLI 控制」标签：Pi / Codex / Gemini 页面内配置控制中心（v2.14.0）**：新增 `src/cli_center.rs`（约 1,765 行，含 6 个单元测试）与 `LightAgent.cli`（`CliPanel` / `CliSessionView`），工作台由六标签扩展为七标签（`studio-tab-cli`，顶部 `refresh-cli` 重新扫描），为 Pi / Codex / Gemini 三个 CLI 提供与 lac 控制中心同等能力的页面内配置控制，顶部三选一 Provider 切换（`cli-provider-pi` / `cli-provider-codex` / `cli-provider-gemini`），六张卡片覆盖：① 环境与自检——显示该 CLI 可执行文件检测状态（含版本），运行版本检查、Pi 环境自检（`pi doctor`）、Codex / Gemini 查看帮助，以及两步确认的一键安装（官方安装命令，300 秒超时）；② 模型与运行时配置——按各 CLI 真实配置面编辑：Pi `~/.pi/agent/settings.json`（defaultProvider / defaultModel / defaultThinkingLevel / theme / httpProxy / enableSkillCommands）、Codex `~/.codex/config.toml` 根级键（model / model_provider / approval_policy / sandbox_mode / model_reasoning_effort / model_verbosity / model_context_window / model_max_output_tokens / personality / web_search 等 15 项，枚举循环切换并校验非法值）、Gemini `~/.gemini/settings.json` 点路径（model.name / model.maxSessionTurns / general.defaultApprovalMode / general.checkpointing.enabled / general.vimMode / ui.* / output.format / privacy.usageStatisticsEnabled 等 13 项），布尔点选、枚举循环、文本输入，保存时只更新相关键——JSON 保留原有键顺序与未涉及内容（`serde_json` 新增 `preserve_order` feature）、TOML 复用 lac 的注释保留式逐键写入，空串 = 删除该键，原子写入（0600），支持 `PI_CODING_AGENT_DIR` / `CODEX_HOME` 环境变量改道；③ 原始配置——全文预览、`MultiLineTarget::CliRawConfig` 多行编辑弹层、JSON / TOML 语法校验后保存与放弃草稿；④ 技能与扩展——扫描 Pi / Codex `skills/` + `~/.agents/skills`（Codex 另扫旧 `prompts/*.md` 标记为提示词）与 Gemini `extensions/`，查看 SKILL.md 正文与 frontmatter，两步确认删除（仅限技能 / 提示词 / 扩展目录内文件）；⑤ 历史会话——列出各 CLI 的会话文件（Pi 按项目目录、Codex 按日期目录、Gemini 遍历 `tmp/<hash>/chats`），显示项目 / 大小 / 修改时间与预览，按各 CLI 的 JSONL 格式解析最多 200 条对话记录（含工具调用摘要），两步确认删除；⑥ 运行日志——Pi `logs/` 与 Codex `log/` 的日志列表与尾部内容（48 KiB），两步确认清空，Gemini 无固定日志目录时显示说明。删除扩展 / 会话与清空日志的路径必须包含对应目录组件，防止误删。工作台导航副标题更新为七模块；`serde_json` 在 `Cargo.toml` 启用 `preserve_order` feature。`EN_TABLE` 1276 → 1528 条；自检新增分组 34 `cli control centre`（合计 678 项）；`cargo test` 75 通过 + 1 忽略。

## v2.13.0

- **工作台新增「lac 控制」标签：页面内完全管理 lac（v2.13.0）**：新增 `src/lac.rs`（约 1,893 行，含 6 个单元测试）与 `LightAgent.lac`（`LacPanel` / `LacFields` / `LacActionResult` / `LacSessionView`），工作台由五标签扩展为六标签（`studio-tab-lac`，顶部 `refresh-lac` 重新扫描），覆盖 lac 的全部功能：① 环境与自检——`lac doctor` / `--net`、`lac init` / `--project`（需有效工作目录）、`lac install --yes`、两步确认的 `lac uninstall --yes` 与 `lac help` + 14 个主题帮助（`lac::run_lac`，30 秒超时、stdout / stderr 每路保留 512 KiB）；② 模型与运行时配置——Provider（openai / anthropic / ollama / magpie 循环）、model、base_url、api_key、context_window（支持 `128k` / `1m` / `128_000`，保存时规范化为十进制数字）、max_turns、approval、max_output_tokens、temperature、workspace_only、allowed_commands、system_prompt、skills_enabled、log_enabled、log_level、log_dir 与 `[compact]`（enabled / soft_ratio / hard_ratio / keep_ratio），保存时经 `apply_settings` 逐键更新并保留其它配置与注释，写入 `~/.lac/config/config.toml`（临时文件 0600 + `rename` 原子替换）；③ 原始配置 TOML 预览、`MultiLineTarget::LacRawConfig` 多行编辑弹层、`validate_toml` 逐行轻量校验后保存与放弃草稿，并显示项目覆盖 `.lac/config.toml` 路径；④ 技能管理——内置 < 全局 `~/.lac/config/skills` < 配置 `skill_dirs` < 项目 `.lac/skills` 扫描、正文查看（内置走 `lac skill show`，自定义读盘上限 1 MiB）、模板新建（与 `lac skill new` 同款，可选全局 / 项目与强制覆盖）、两步确认删除自定义技能（内置拒绝）；⑤ 历史会话——列出 `~/.lac/sessions/*.jsonl`（时间 / 模型 / 工作目录 / 消息数 / 摘要）、查看最多 200 条记录（含工具调用摘要）、两步确认删除；⑥ 运行日志——汇总目录 / 文件 / 字节数，列出最近 40 条记录（可只看 warn / error，摘要截断 160 字符），刷新与两步确认清空 `lac-*.jsonl`。`config.rs` 的 6 个 TOML helper 改为 `pub(crate)` 供复用；代理输入框、工作台双语与关键元素 ID 同步更新。`EN_TABLE` 1145 → 1276 条；自检新增分组 33 `lac control centre`（合计 657 项）；`cargo test` 69 通过 + 1 忽略。

## v2.12.25

- **清理无用代码（v2.12.25）**：删除英文词典 `EN_TABLE` 中 44 条不再被引用的失效词条（已移除 CLI 的权限标签、已下线的声明式自定义 CLI 表单文案、旧版发送 / 运行记录与机器人创建提示等，条数 1189 → 1145）；删除仅被测试调用的包装函数 `budget::estimate_prompt`、`memory::build_merge_prompt`、`Provider::is_removed_legacy_name`（测试改用 `estimate_prompt_calibrated`、`build_merge_prompt_with_custom` 与直接反序列化断言），`memory::write_memory_file` 改用 `record_file_name` 拼文件名；清理注释中残留的「通知」表述与 `normalize` 中的 `let _ = previous_version;`。`cargo test` 63 通过 + 1 忽略、`--selftest` 647 项保持通过。

## v2.12.24

- **文档拆分：`AGENTS.md` / `DEVELOPMENT.md` / `CHANGELOG.md`（v2.12.24，纯文档改动）**：`AGENTS.md` 精简为编程代理入口（仓库速览、文档导航、0.1–0.3 硬规则与常用命令）；架构、关键不变量、UI 元素 ID、配置模型、测试与验证等开发参考整体迁至 `DEVELOPMENT.md`（保留原 1–14 节编号与全部交叉引用）；版本历史独立为 `CHANGELOG.md`，收录原 `AGENTS.md` 0.4 的记录与 `README.md`「特性」中所有带版本号的变更条目并按版本倒序分组；`README.md`「特性」精简为当前功能清单，补充微信群聊、「我」入站 Webhook 与附件三条，并改为链接 `CHANGELOG.md`；收尾规则中的文档范围更新为 `README.md`、`DEVELOPMENT.md`、`CHANGELOG.md` 与 `AGENTS.md`。

## v2.12.23

- **整理重写 AGENTS.md（v2.12.23，纯文档改动）**：合并工作规则、命名 / 注释规范与版本号规则到第 0 节并删除重复条目；关键不变量按「状态 / 对话与 Skill / 配置与群聊 / 工作台与调度 / UI 与工程」分组、重编为连续 1–58 号，去重并改为指向权威章节；补齐机器人生命周期流程与 `memory_reads.json` 版本常量、修正 Provider 数量、小节编号与失效引用；模块地图、自检分组表与调色板改为紧凑排版；文档由 759 行 / 约 187 KB 压缩至约 660 行 / 约 147 KB。

## v2.12.22

- **彻底移除「完成后通知（自我对话）」（v2.12.22）**：删除机器人间的通知规则、触发 / 停止条件、通知链与通知任务队列——移除 `config::NotifyRule` 及话术 / 关键词匹配辅助、`MeRole.webhook_enabled` / `webhook_url` 与出站 webhook（`webhook.rs` 仅保留入站监听）、`TaskSource::Notify` / `pending_notify_jobs` / `TaskRecord.chain_used`、`GroupTask` / `MeQueuedItem` 的转发排除字段与设置页「完成后通知（自我对话）」卡片及通知队列；保留「我」的入站 webhook、执行队列与群聊消息写入。旧 `bots.json` 的 `notify_rules` / `webhook_enabled` / `webhook_url`、`tasks.json` 中 `source: "notify"` 记录、`group_tasks.json` / `me_queues.json` 的 `chain_used` / `exclude_bot_id` 读取时自动忽略或过滤。当前 `EN_TABLE` 1189 条、自检 647 项、`cargo test` 63 通过 + 1 忽略。

## v2.12.21

- **移除 DSH CLI / Qoder CLI / WorkBuddy CLI 三个 CLI（v2.12.21）**：从 `Provider` 枚举、创建页卡片、命令构造、动态模型探测、本地配置模型发现、版本更新源、参数与权限说明及英文词典中移除 DSH CLI、Qoder CLI、WorkBuddy CLI，可选 CLI 由 7 种缩减为 4 种（Pi、Codex、Gemini、Lac）；同步删除 `Bundled_DSH` 应用内置路径与别名解析（`codebuddy` ↔ `cbc`、`qoderclicn` ↔ `qodercn`）、`DshParser` / `QoderParser` 结构化流解析器与 `StreamFormat::Dsh` / `StreamFormat::Qoder`（`StreamFormat` 仅保留 `Plain` / `Lac` / `Pi` / `Gemini`）、`CheckArgs` 版本源与 `parse_check_output`，以及对应的本地模型收集器与界面分支；旧 `bots.json` 中 `dsh` / `qoder` / `workbuddy` provider 读取时降级为 `Provider::Legacy`，机器人字段保留以便查看与清理，执行时给出明确提示，其余 CLI 与功能不受影响。当前 `EN_TABLE` 1224 条、自检 672 项、`cargo test` 66 通过 + 1 忽略。

## v2.12.20

- **移除 Qwen Code / Kimi Code / OpenCode 三个 CLI（v2.12.20）**：从 `Provider` 枚举、创建页卡片、命令构造、动态模型探测、本地配置模型发现、版本更新源、参数说明与英文词典中移除 Qwen Code、Kimi Code、OpenCode，可选 CLI 由 11 种缩减为 8 种；旧 `bots.json` 中这三个 provider 读取时降级为 `Provider::Legacy`，机器人字段保留以便查看与清理，执行时给出明确提示，其余 CLI 与功能不受影响。当前 `EN_TABLE` 1258 条、自检 720 项。
- **移除 Claude Code CLI（v2.12.20）**：从 `Provider` 枚举、创建页卡片、命令构造、本地配置模型发现、版本更新源、参数与权限说明、默认展示自我机器人与英文词典中移除 Claude Code，可选 CLI 由 8 种缩减为 7 种（Pi、DSH、Qoder、WorkBuddy CLI、Codex、Gemini、Lac）；旧 `bots.json` 中 `claude` provider 读取时降级为 `Provider::Legacy`，机器人字段保留以便查看与清理，执行时给出明确提示，其余 CLI 与功能不受影响。当前 `EN_TABLE` 1250 条、自检 720 项。
- **移除输入区「预估输入」显示、CLI 固定开销学习与单请求预算闸门（v2.12.20）**：删除聊天输入框上方的「预估输入 ~N tokens（固定 / Skills / 记忆 / 任务）」常驻行、`PromptBudget::summary` 与对应英文词条，以及 `usage.json` 中按 CLI 学习的 `provider_overheads` / `ProviderOverhead`、历史均值兜底与运行结束时的开销校准链路；进一步移除设置页「单请求输入预算」输入框、`GlobalFile.max_request_input_tokens`、`check_manual_budget` 与 `RECOMMENDED_MAX_INPUT_TOKENS`，人工发送不再受单请求 token 上限拦截，「每日总预算」与「每日费用预算」闸门（仅自动触发）及其他模块保持不变；旧 `global.json` / `usage.json` 中的对应字段加载时自动忽略。当前 `EN_TABLE` 1259 条、自检 720 项。
- **移除「思考过程」面板与相关链路（v2.12.20）**：删除聊天页右侧「思考过程」面板、横向拖拽分隔条、`thinking.json` 持久化、结构化流中的思考 / 工具活动 / 阶段事件（`RunEvent::Thinking` / `Phase` / `Activity`、`StreamItem::Thinking` / `Phase` / `Activity`）与思维沉淀中的「思考与工具调用过程」章节；结构化流现在只提取正文文本、文本回滚与诊断日志，思维沉淀固定七节（任务概览、用户原始输入、实际发给 CLI 的任务文本、机器人配置（复现前提）、本轮结果、本轮改动文件、复现指引）。独立的「推理强度 / `--thinking`」CLI 参数功能与 `BotConfig.thinking` 保持不变；`EN_TABLE` 1264 条、自检 728 项。
- **报告历史与预览完整展示、限定在页面边界内 + 打开文件所在位置（v2.12.20）**：修复「报告历史与预览」右栏长报告展示不全——双栏视口改为固定 `h(pane_h)` + `min_h_0`，`memory_markdown_view` 每行 `flex_shrink_0` / `w_full`，不再被 flex 压缩而丢掉尾部内容；高度预算改为 `boss_preview_pane_height(viewport_h, has_status) = clamp(viewport_h - 280 - 64 - 12 - (有状态横幅 ? 52 : 0), 220, 620)`，完整预留工作台页头、卡片头部、预览头部、状态横幅、底部留白（`BOSS_REPORTS_BOTTOM_GAP = 64px`）与安全余量（12px），卡片与双栏一并 `flex_shrink_0`。同时修复页面根容器误用 `h_full` 导致滚动区比可用高度多算一个工作台页头、`max_offset` 偏小而滚到底仍裁掉卡片底边的问题（改为 `flex_1` + `min_h_0`），现在滚到最底部时报告卡片完整露出，卡片底边与窗口底边之间保留约 64px 的可见空隙。并全面排查其余页面：Skills 与思维沉淀标签页根容器同样移除多余 `h_full` 并补齐 `min_h_0`（避免底部内容与固定页脚被页头高度挤出窗口）；任务队列 / CLI 更新 / 新建机器人 / 创建群聊等无固定底栏的滚动页内容底部统一改用 `PAGE_SCROLL_BOTTOM_PAD = 64px`，与报告页保持一致的底部空隙。右栏预览头部新增「打开文件所在位置」（`boss-preview-reveal`），调用 `open -R <报告完整路径>` 在访达中定位并选中该报告文件，校验目录、文件名与存在性并给出状态提示。`EN_TABLE` 1248 条、自检 735 项。
- **精简重写 AGENTS.md（v2.12.20）**：面向开发者与编程代理的 `AGENTS.md` 从 926 行 / 约 342 KB 精简为 779 行（体积约减半），完整保留工作规则、78 条关键不变量（原编号不变）、模块地图、配置模型与迁移、UI 元素 ID、测试与验证、安全约束与已知限制；新增「你要做什么 → 先看哪里」场景索引与「仓库速览」，版本示例表由 110 行压缩为对照表，模块行数、`EN_TABLE` 1244 条、单元测试 57 通过 + 1 忽略、自检 734 项等过期数字与描述全部校正。本次仅文档改动，代码无变化。

## v2.12.19

- **报告预览滚动到边后正确放行、修复内容展示不全（v2.12.19）**：「报告历史与预览」双栏中，预览滚到内部底部后 GPUI 会把滚动偏移 clamp 钉在边界，原实现用「偏移 − 增量」反推滚动前位置，导致永远误判为「未到底」、滚轮被全部吞掉——外层页面卡死、预览底部（含报告结尾）被窗口下沿截住无法再看；现改为记录上一事件后的真实偏移作为边界判断依据（预览与左栏列表各自独立追踪，滚动归零点同步清零），预览到顶 / 到底后必定放行给外层页面，页面可继续滚到底露出预览底边与底部 20px 留白；左栏报告列表同步改为相同的边界放行策略，列表无溢出或已到边时不再吞掉页面滚动。`EN_TABLE` 1244 条、自检 734 项。

## v2.12.18

- **附件提示实时统计与「报告历史与预览」双栏重设计（v2.12.18）**：① 「已添加 N 个附件」提示改为按当前实际挂载的附件数量实时统计（每 200ms 校准一次，挂载为 0 时立即隐藏提示），移除最后一个附件马上消失；② 「报告历史与预览」重新设计为左列表右预览的双栏布局——左栏报告列表（宽 300px、独立滚动），右栏文件预览占据剩余宽度（最高约 `窗口高度 - 210px`，280–680px 自适应），报告全文在预览栏内完整滚动阅读，两栏各自独立滚动、互不影响外层页面。`EN_TABLE` 1244 条、自检 733 项。

## v2.12.17

- **收起侧栏显示群聊与未入群机器人（v2.12.17）**：侧栏收起为窄条时，先显示每个群聊的入口（群名首字小方块；正在查看的群聊按主题高亮，群内有机器人执行中时显示琥珀色圆点），点击直达群聊；机器人头像只显示未加入群聊的（与展开侧栏「未加入群聊」分组共用同一过滤逻辑），群内机器人不再重复出现；窄条底部除「＋ 新建机器人」外新增「群」创建群聊按钮。`EN_TABLE` 1244 条、自检 732 项。

## v2.12.16

- **群聊与单聊支持粘贴图片、报告模块底部固定留白（v2.12.16）**：① 单聊与群聊输入框都支持 Cmd/Ctrl+V 直接粘贴图片或复制的文件——`TextInput` 新增 `on_paste` 媒体回调（`PastedMedia` 提取剪贴板 `Image` 与 `ExternalPaths`），粘贴的图片按本地时间保存到 `~/.isme/attachments/pasted-YYYYMMDDHHMMSS.<ext>`（0700 目录 / 0600 文件，冲突追加序号），继续复用 64 MB / 10 个 / 去重校验与可移除附件标签；群聊输入区新增 📎 上传按钮（`group-composer-attach`）、附件标签与错误 / 提示行，群聊附件按 `group:<id>` 独立保存，纯附件无文字也可发送并把本地绝对路径追加到群任务提示词，发送成功或删除群聊时清理；② 展示自我「报告历史与预览」模块底边与应用底边固定留白 `BOSS_REPORTS_BOTTOM_GAP = 20px`。`EN_TABLE` 1243 条、自检 731 项。

## v2.12.15

- **报告预览收敛在独立模块内并保留底部留白（v2.12.15）**：收紧预览框高度预算 `boss_preview_max_height(viewport_h) = clamp(viewport_h - 450, 200, 400)`，把工作台页头、页面上下留白、卡片头部 / 报告列表 / 预览标题与卡片底部内边距都预留出来；整个「报告历史与预览」模块可完整显示，文件预览严格收在自己的圆角框内，模块底边与窗口底边之间保留明显间隙。`EN_TABLE` 1240 条、自检 729 项。

## v2.12.14

- **单聊对话框支持上传文件与图片（v2.12.14）**：单聊输入区左侧新增 📎 上传按钮（`composer-attach`），打开系统文件选择器可多选文件 / 图片；附件按机器人独立保存在内存中，以可移除标签 `composer-attachment-{index}`（图标 + 文件名 + 大小 + `composer-attachment-remove-{index}`）显示在输入框上方，仅接受普通文件、单个不超过 64 MB、自动去重、最多 10 个，SSH 远程机器人会提示不支持上传本机文件；发送时把每个附件的本地绝对路径按「图片 / 文件」清单追加到提示词末尾（仅附件无文字时使用默认引导语），发送成功后清空附件。`EN_TABLE` 1240 条、自检 729 项。

## v2.12.13

- **「报告历史与预览」卡片底部留白（v2.12.13）**：预览框最大高度改为按窗口高度自适应 `boss_preview_max_height(viewport_h) = clamp(viewport_h - 330, 220, 440)`（由 `render_studio` / `render_boss` 接收 `window` 提供视口高度），不再固定 480 px 把卡片顶到窗口下沿；页面内容容器底部留白加大到 `pb(32px)`，最后一张卡片与窗口边框之间始终有清晰间隙。`EN_TABLE` 1230 条、自检 728 项。

## v2.12.12

- **修复预览框贴住窗口底 / 页面滚不到底（v2.12.12）**：报告预览框改为「到边放行」的嵌套滚动——`handle_boss_preview_scroll` 在预览还能朝该方向滚动时 `stop_propagation()` 只滚预览（外层不动），预览到顶 / 到底或内容不足一屏时放行滚轮给外层页面，页面可顺滑滚到底，预览框底部圆角与卡片留白完整露出，不再与窗口下沿衔接。`EN_TABLE` 1230 条、自检 727 项。

## v2.12.11

- **展示自我报告预览支持独立滚动条（v2.12.11）**：报告预览框 `boss-preview` 改为独立滚动视口（最高 480 px，`overflow_y_scroll` + `track_scroll(boss_preview_scroll)` + `on_scroll(stop_propagation)`），长报告在预览框内自带滚动条滚动，不带动外层 `boss-scroll` 页面；切换 / 生成 / 删除报告时预览滚动回到顶部。`EN_TABLE` 1230 条、自检 726 项。

## v2.12.10

- **展示自我候选文件列表独立滚动（v2.12.10）**：`boss-files-list`（思维沉淀候选文件列表，最高 200 px）新增 `.on_scroll(|_, _, cx| cx.stop_propagation())`——鼠标 / 触控板在列表内滚动时只滚动列表、不再带动外层 `boss-scroll` 页面；在外层页面滚动也不影响列表滚动位置。`EN_TABLE` 1230 条、自检 726 项。

## v2.12.9

- **修复点击「展示自我」直接退出（v2.12.9）**：`report::find_date_in_name` 按字节扫描文件名日期时直接对 `&name[start..end]` 切片但未校验字符边界，遇到 `测试 1 号_2026-12-28_17-47-27.md`、`Pi 助手_…` 等含多字节中文的文件名会在 `src/report.rs` 触发 `end byte index 10 is not a char boundary` panic，release 构建 `panic = "abort"` 直接退出应用；现仅接受 `is_char_boundary` 的起止位置，并新增多字节文件名单元测试与 `collect_memory_candidates` 自检。`EN_TABLE` 1230 条、自检 726 项。

## v2.12.8

- **代码清理与性能优化（v2.12.8）**：① 删除仅测试使用的 `skills::build_distill_prompt` / `skills::instruction_block` / `project::change_diff` 与 3 条废弃英文词条；② 全局搜索 `search::Query` 预小写查询——纯中文直接子串匹配、ASCII 查询走无分配字节比较，不再对每条消息重复 `to_lowercase`，`collect_search_hits` 去掉临时 haystack 字符串拼接，`search::preview` 单遍折叠空白；③ 群聊思维沉淀注入 `split_entries` 借切片、单遍生成降级标题并只统计一次字符数；`trim_history` 一次 `drain` 代替循环 `remove(0)`，`tail_summary` 反向单遍扫描，`markdown::parse` 围栏标记零分配。`EN_TABLE` 1230 条、自检 725 项。

## v2.12.7

- **机器人回复与错误信息支持复制（v2.12.7）**：单聊机器人消息的元信息行新增「复制」按钮 `copy-assistant-{index}`（复制回复原文 Markdown），助手气泡内的 `stderr` 错误日志块头部新增「复制」按钮 `copy-assistant-log-{index}`（复制完整错误日志 / 报错 JSON），点击后显示「已复制」；切换机器人时重置。此前群聊消息气泡已支持复制。`EN_TABLE` 1233 条、自检 722 项。

## v2.12.6

- **群聊消息支持复制（v2.12.6）**：群聊每条消息气泡（含机器人完整回复）头部新增「复制」按钮 `group-copy-{key}`，点击通过 `copy_group_message` 把消息原文（保留换行与 Markdown）写入剪贴板并显示「已复制」；切换群聊后重置复制状态。`EN_TABLE` 1233 条、自检 722 项。

## v2.12.5

- **群聊展示机器人完整回复（v2.12.5）**：修复群聊内机器人返回内容被截断的问题——群任务完成 / 失败回复改用 `group_task::completion_reply` 写入完整回答（保留换行与 Markdown 列表，仅受单条聊天记录 20,000 字符上限约束），不再压成 160 字单行 `short_summary`；`group_tasks.json` 的 `result_summary` 元数据仍保留 160 字短摘要。`EN_TABLE` 1233 条、自检 722 项。

## v2.12.4

- **群聊滚动暂停自动贴底与「回到底部」箭头（v2.12.4）**：拖动滚动条或滚轮上滚离开底部后，群聊停止强制贴底（`group_chat_follow = false`），新消息到达只刷新内容、保持当前阅读位置；聊天消息区底部居中显示 `group-chat-jump-bottom`「↓ 回到底部」箭头按钮，点击后恢复自动跟随并滚到最新消息；重新进入群聊时默认恢复自动跟随。`EN_TABLE` 1233 条、自检 721 项。

## v2.12.3

- **群聊框大小三档设置与选中底色跟随主题（v2.12.3）**：① 设置页「外观主题」卡片新增「群聊框大小」三档——`group-box-compact`「紧凑」/ `group-box-standard`「标准」/ `group-box-relaxed`「宽松」，点击立即生效并保存到本机 `ui.json` 的 `group_box_size`（未知值与旧配置缺省回落 `standard`），侧栏群聊条目框的内边距、字号、＋ 按钮与「删除」胶囊尺寸随档位变化；② 选中的群聊条目底色改为跟随当前主题的 `accent_soft`（黎明曙光淡蓝 `#DDEFFA`、星空跃迁深青 `#123C41`、彩虹国度淡紫 `#EFE8FF`）并配主题强调色描边，不再使用纯白 `surface`。`EN_TABLE` 1232 条、自检 720 项。

## v2.12.2

- **移除群聊「← 返回对话」按钮（v2.12.2）**：群聊页头部不再显示 `group-back-chat`「← 返回对话」按钮，仅保留群名 / 成员数 / 记录路径、`w / r` 状态胶囊、「查看群聊管理」与「聊天文件打开」；离开群聊可点击侧栏机器人或成员条中的机器人进入对话页。

## v2.12.1

- **移除群聊刷新按钮、全局搜索支持群聊与成员条直达机器人对话（v2.12.1）**：① 移除群聊页头部 `group-chat-reload`「刷新」按钮与 `reload_group_chat`（记录已由 200ms 文件指纹轮询自动刷新，无需手动刷新）；② 全局搜索（`Cmd+K`）新增「群聊」分组：按群名与聊天记录消息内容匹配（大小写不敏感），命中摘要显示群名 / 发言人与正文预览，点击结果直接打开对应群聊页（`group:<群聊ID>`）；搜索框占位与空态提示同步更新为「搜索对话、群聊、凝练精华、任务与思维沉淀…」；③ 群聊成员条 `group-member-{index}` 改为可点击（悬停强调色描边），点击机器人头像或名称立即切换到该机器人的对话页并恢复其草稿（`open_bot_chat_from_group`，先保存当前群聊草稿）。`EN_TABLE` 1224 条、自检 717 项。

## v2.12.0

- **群聊轮询提速到 200ms（v2.12.0）**：后台轮询常量 `GROUP_STATUS_POLL_MS` 由 `500` 调整为 `200` 毫秒——群内机器人 w/r 状态统计、群聊记录文件指纹检查与实时刷新、每个「我」独立执行队列派发均每 200ms 刷新一次，聊天内容与状态变化响应更快；文件指纹（mtime 纳秒 + 字节数）未变化时仍跳过读盘，不增加磁盘开销。

## v2.11.25

- **清理废弃代码、性能优化与「完成后通知」绑定修正（v2.11.25）**：① 清理：删除已废弃的群聊「关注标签 / 回复文本 `@我` 推送」启发式链路（`MeRole.tags`、`me_tags_input`、`clean_me_tags` / `format_me_tags`、`me_role_directive`、`me_push_requested*` / `me_push_chain_*` / `MAX_ME_PUSH_*` 及群任务提示词注入）；机器人转发给「我」只由该机器人自身在「完成后通知（自我对话）」绑定的 `NotifyRule`（`from_bot_id` 匹配来源机器人 + `to_me_id` 目标「我」）触发，未绑定的机器人即使回复「推送给我」也不会以「我」写入群聊，各机器人不共享通知配置；同时删除无生产调用者的 `group_task::group_counts` / `pick_claimant` / `mark_me_item_dispatched`、`tasks::next_queued_for_bot` / `queued_count_for_bot`、`custom_cli::custom_clis_path` / `checkpoint::checkpoints_path` / `trigger::schedules_path`、`config::load_or_init`，以及 24 条已废弃界面文案的英文词条。② 性能：群聊 500ms 轮询先比对文件指纹（mtime 纳秒 + 字节数）跳过未变化文件的读取，并缓存 `parse_group_messages` 结果避免重绘重复解析，已贴底时不重复 `cx.notify()`；群机器人 w/r 统计改为单遍 `group_bot_counts`；`config::clip_chars` 单遍扫描、`short_summary` / `parse_mention` 单遍构建并缓存排序成员、`read_group_chat` 字节长度快速路径；队列泵在状态检查前不再克隆整条群任务 / 通知记录。`EN_TABLE` 1225 条、自检 715 项。

## v2.11.24

- **群聊机器人周期读取思维沉淀与群聊管理（v2.11.24）**：群聊思维沉淀改为按「单机器人群内独立计数」自动读取——每个群聊机器人各自累计完成的群聊对话轮次，并记录上次读取时间（`memory_reads.json`，`group_context::MemoryReadStates` / `BotMemoryRead`，0700 / 0600 原子写）；派发任务时仅当该机器人从未读取、累计轮数达到阈值（默认 `15` 轮）或距上次读取达到时间阈值（默认 `3600` 秒 = 1 小时）才读取一次 `~/.isme/memory/<群名>/<群名>.md` 注入上下文，读取成功后该机器人在本群计数归零并重新统计；轮次与秒数按群聊可调（`Group.memory_rounds` / `Group.memory_interval_secs`，`bots.json` v17），在群聊页「查看群聊管理」（`group-chat-manage`）弹窗中修改。侧栏移除群聊成员展开 / 隐藏机器人逻辑，单击群聊标题直接进入聊天框；群聊绑定的机器人移入聊天内展示（成员条 + 群聊管理弹窗），弹窗可查看绑定了哪些机器人、各机器人本群累计轮数与上次读取时间、打开机器人设置、移出群聊以及新建并绑定机器人。同时删除「我」弹窗中已废弃的手动读取开关 `me-read-memory-toggle` 与 `MeRole.read_group_memory`。`EN_TABLE` 1252 条、自检 719 项。

## v2.11.23

- **群聊实时刷新并锁定最新消息（v2.11.23）**：复用 500ms 后台轮询 `start_group_status_watch`，在 `View::GroupChat` 打开期间由 `poll_group_chat_freshness` 每 500ms 读取 `~/.isme/chat/<群名>.md` 并与缓存比对，内容变化立即刷新 `GroupChatView`；成员写入的 `refresh_group_chat_view_if_current` 也改为 `load_group_chat(&group, true)`。每次刷新后 `group_chat_scroll.scroll_to_bottom()`，并在无新消息但滚动偏移离开底部时同样拉回底部，确保群聊始终锁定最新聊天内容。`EN_TABLE` 1225 条、自检 706 项。

## v2.11.22

- **群聊思维沉淀改为手动配置读取（v2.11.22）**：群聊机器人默认不再主动读取 `~/.isme/memory/<群名>/<群名>.md`，此前「15 轮通话或 1 小时」自动同步与缓存逻辑全部删除；点击群成员条「我」胶囊，在设置弹窗中通过「读取群聊思维沉淀」开关（`me-read-memory-toggle`）按群聊手动开启 / 关闭 `MeRole.read_group_memory`（`bots.json` v16，默认 `false`）。仅手动开启后，机器人派发任务时才读取该群思维沉淀注入上下文；沉淀文件仍每轮完整追加、只增不减。`EN_TABLE` 1225 条、自检 706 项。

## v2.11.20

- **群聊 w/r 状态轮询与每个「我」独立执行队列（v2.11.20）**：侧栏群聊标题与群聊页状态胶囊由「待接单 N / 执行中 M」改为 `w N / r M`——`w` 统计该群聊内就绪（未运行、未准备、未精炼）的机器人数量，`r` 统计执行中的机器人数量，由 `start_group_status_watch` 每 500ms（`GROUP_STATUS_POLL_MS = 500`）轮询 `compute_group_status_counts` / `group_task::bot_state_counts` 并缓存到 `group_status_counts`，仅变化时刷新界面；群聊内「我」发出的每条消息（输入框、入站 Webhook、机器人转发给「我」）一律先经 `enqueue_me_message` 进入该「我」自己的持久化执行队列 `me_queues.json`（`ME_QUEUE_VERSION = 1`，每个 `me_role_id` 上限 `ME_QUEUE_LIMIT = 1000`，FIFO、0700 / 0600 原子写），再由 `pump_me_queues` 在 500ms 轮询中投入 `group_tasks.json` 抢单执行，机器人接单后出队，派发失败 / 重启丢失关联群任务则按 5–60 秒退避重试，确保一定被执行；点击成员条「我」胶囊可在设置弹窗看到「执行队列（未执行 N / 1000）」的全部未执行消息（内容预览、时间、待派发 / 已派发待接单状态），并可逐条二次确认删除（`me-queue-item-{id}` / `me-queue-delete-{id}` / `me-queue-scroll`），删除已派发项同时取消关联群任务；删除群聊时同步清理该群未执行队列项。`EN_TABLE` 1221 条、自检 702 项。

## v2.11.19

- **「我」双向 Webhook（v2.11.19）**：群聊「我」既可开启出站 Webhook 向外推送，也可在设置弹窗开启「接收 Webhook（入站）」——应用仅在 `127.0.0.1` 启动轻量 HTTP 监听（默认端口 `18765`，`ISME_WEBHOOK_PORT` 可覆盖，占用时自动回退临时端口并写入 `~/.isme/webhook.port`），弹窗显示每个「我」专属的入站地址 `http://127.0.0.1:<端口>/webhook/<我ID>?token=<令牌>`，支持复制地址与重置令牌（旧令牌立即失效）。外部系统 POST JSON（`message` / `content` / `text`，可选 `from` / `title`）或纯文本并携带 `token` 查询参数或 `X-IsMe-Token` 请求头，即等同「我」发言写入 `~/.isme/chat/<群名>.md` 并进入群任务池供空闲机器人抢单；仅监听环回、令牌鉴权、64 KiB 请求体与 6000 字符上限、16 并发连接与 3 秒超时，零新增依赖与常驻动画。成员条圆点在出站或入站任一开启时显示绿色。`bots.json` 升至 v15（`MeRole.inbound_enabled` / `inbound_token` 带 `#[serde(default)]` 兼容旧配置），`EN_TABLE` 1212 条、自检 692 项。

## v2.11.18

- **三套主题整体焕新（v2.11.18）**：「黎明曙光」改为暖象牙晨曦底 `#FFF8EE` + Okabe-Ito 深蓝 `#0066A8` / 焦橙 `#C45600` 蓝橙状态色，六段 `DAWN_STOPS` 按夜紫→天蓝→金黄→焦橙日出顺序；「星空跃迁」改为深青靛空底 `#050C18` + 极光青 `#6CE3D8` 与星云紫，16 颗 `WARP_STARS` 分三色并配两条极光跃迁光轨；「彩虹国度」改为珠光淡紫底 `#F7F6FF` + 鸢尾紫 `#6A3FD6` 与七段宝石色 `RAINBOW_STOPS`。三套 `Palette`、`accent_gradient()`、`highlight.rs` 语法配色、`input.rs` 默认主色与主题副标题同步更新，保持零定时器与零常驻动画，默认主题仍为「彩虹国度」；`EN_TABLE` 1202 条、自检 679 项。

## v2.11.17

- **通知触发条件与群成员折叠（v2.11.17）**：机器人设置页「完成后通知（自我对话）」每条规则新增「触发条件（可选）」输入（`notify_trigger_inputs` / `config::sanitize_notify_trigger` / `config::notify_trigger_matches`），支持 `|` / 全角 `｜` / 换行分隔多个关键词，留空沿用每次成功完成即通知；填写后只有本次结果命中任一关键词（不区分大小写、排除「未通过」「不通过」「无需通过」等否定语境）才启动目标机器人对话或转发给「我」并触发 Webhook，停止条件优先于触发条件，未命中仅跳过本次且规则保持启用并提示原因。侧栏中归属群聊的机器人默认隐藏，群标题显示 `▸` / `▾`，首次点击群聊（`toggle_group_members`）展开该群成员并进入群聊页，再次点击收起并隐藏；折叠窄条同样只显示未加入群聊与当前展开群的机器人，删除群聊时同步清除展开状态。`bots.json` 升到 v14（`NotifyRule.trigger_keyword` 带 `#[serde(default)]` 兼容旧配置），`EN_TABLE` 1202 条、自检 679 项。

## v2.11.16

- **保存自动返回对话与独立创建群聊页（v2.11.16）**：机器人设置页「保存配置」成功写盘后自动返回对话（展示自我模块机器人保存后返回工作台；校验或写盘失败仍留在设置页显示错误）；创建群聊从「新建机器人」页拆出为独立视图 `View::CreateGroup`（侧栏「＋ 创建群聊」与欢迎页入口，独立页面 `render_create_group`，含 `close-create-group`「← 返回」与 `create-group-scroll`），新建机器人页只保留「新机器人所属群聊」选择；创建群聊不再预选 `create_group_target`，两者表单与状态互不共享，创建成功后直接进入对应群聊页。

## v2.11.15

- **通知目标改为下拉选择（v2.11.15）**：机器人设置页「完成后通知」的目标控件由点击循环切换改为下拉选择（`▾` / `▴`）：点击展开目标列表，列出其他机器人与各群聊「我」，排除当前来源已占用的目标，当前目标高亮并带 `✓`；点选后即时更新草稿并收起菜单，切换机器人、添加 / 移除规则或保存时自动收起，沿用同一目标不可重复与规则启用 / 话术 / 停止条件配置。

## v2.11.14

- **「我」身份设置弹窗与标签推送（v2.11.14）**：点击群成员条「我」胶囊弹出居中设置窗口（`render_me_role_modal`），可修改显示名（默认「我」，清洗后上限 40 字符）、配置关注标签（逗号 / 顿号 / 竖线 / 换行分隔，去重、上限 8 个）与 Webhook 地址及开关；成员条、设置弹窗与机器人上下文显示自定义名称，群聊用户发言与转发消息仍统一显示「我」以保持同权同源。`config::me_role_directive` 把本群「我」的名称与标签注入群任务提示词供机器人判断；机器人完成结果中若点名 `@我` / `@<名称>` 或「推送给 / 转发给 / 同步给 / 通知 / 发给 / 报给 / 抄送」，即由 `finish_group_task_reply` 等同用户消息转发给该「我」并触发 Webhook，其余机器人可继续抢单；`me_push_chain_mark` / `me_push_chain_count` 将每轮推送限制在 3 次并排除转发者，否定语境（「不要 @我」「无需推送给我」）不触发。`bots.json` 升级到 v13（`MeRole.tags` 与可自定义 `name` 带 `#[serde(default)]` 兼容旧配置），`EN_TABLE` 1189 条、自检 678 项。

## v2.11.13

- **群聊成员条精简与群聊记录解析修复（v2.11.13）**：群聊页成员条「我」胶囊不再展示唯一识别 ID 与「Webhook 已开启 / 未开启」文字，仅显示「我」与一个状态圆点（绿色 `#22A559` 表示 Webhook 已开启、黄色 `#F0B429` 表示未开启），点击胶囊打开「我」设置弹窗；群聊记录解析新增 `is_group_message_header`，只把规范消息头 `## YYYY-MM-DD HH:MM:SS · 发言人` 视作新一轮发言，机器人转发给「我」的消息正文里的 Markdown 标题（`## 标题` / `# 标题`）不再被误切成空白或他人答复卡片，整条内容始终归入「我」的右侧气泡，后续机器人「收到」等回复仍独立成条；移除不再使用的英文词条，`EN_TABLE` 1186 条、自检 671 项。

## v2.11.12

- **群聊思维沉淀只增不减（v2.11.12）**：`~/.isme/memory/<群名>/<群名>.md` 改为每轮群任务结束后追加该轮完整记忆全文（`memory::render_markdown`，含任务、AI 完整输出与变更文件），彻底移除 2 MiB 软上限压缩与旧条目裁剪，不截断、不摘要、不覆盖；只在任务真正结束时写入（`write_memory_record` 返回记忆 Markdown 全文，经 `append_group_memory` 落到对应群聊），不再向沉淀写入用户消息、「收到」或「执行完毕 · 结果短摘要」等聊天信息，聊天记录仍独立保存在 `~/.isme/chat/<群名>.md`；群任务注入参考改为 `recent_context_block` 从尾部最多 512 KiB 按 `## [` 边界解析，仅限制注入预算（≤12 条 / 6000 字符 / 单条 2500 字符），文件随任务持续增长且注入开销恒定。

## v2.11.11

- **彩虹国度默认主题与转发消息群聊调度（v2.11.11）**：`config::Theme::Rainbow` 设为默认主题（`ACTIVE_THEME` 初始值同步为 `2` / `current_theme()` 回退 `Rainbow`，旧 `light` / `dark` 仍迁移到 `Dawn`）；机器人转发给群聊「我」的消息通过 `dispatch_group_message_as_me` 以「我」的身份写入群聊记录，并进入 `group_tasks.json` 按用户消息规则被群内其他空闲机器人抢单（`group_task::prepare_forwarded_message` 支持 `@` 定向并禁止自触发，`pick_claimant_excluding` 排除转发者，`GroupTask` 新增 `chain_used` / `exclude_bot_id` 并沿用通知链上限，防止循环派活）；`EN_TABLE` 1188 条、自检 668 项。

## v2.11.10

- **黎明曙光色盲主题（v2.11.10）**：移除「光亮」「深色」两套主题，新增色盲友好主题「黎明曙光」（`config::Theme::Dawn`，序列化 `dawn`，旧 `ui.json` 的 `light` / `dark` 自动迁移）——基于 Okabe-Ito 蓝橙色板，以蓝强调 `#0072B2` / 蓝色成功态与朱红危险 `#D55E00` 区分状态，避免依赖红绿；侧栏品牌底边、欢迎页与设置页主题卡片以六段 Okabe-Ito 静态晨光带 `dawn_horizon` 呈现，零定时器与常驻动画；`highlight.rs` 与 `input.rs` 同步三套配色，`EN_TABLE` 1184 条、自检 664 项。

## v2.11.8

- **「我」身份与 Webhook 转发（v2.11.8，v2.11.9 统一用户身份，v2.11.11 支持群聊调度，v2.11.12 沉淀与聊天分离）**：每个群聊创建时自动生成名为「我」的轻量身份（`MeRole`，不生成 CLI 伪机器人），拥有跨群聊唯一 ID `me-<群ID>`，随群聊删除一并清理，旧配置加载时自动补齐；群聊页成员条顶部仅展示「我」胶囊（不展示唯一 ID 与 Webhook 文字，绿色圆点表示 Webhook 已开启、黄色圆点表示未开启），点击可打开专属设置卡片，配置是否支持 webhook 及其专属 `http(s)://` 地址。机器人设置页「完成后通知」的目标除其他机器人外，还可绑定任意群聊的「我」：机器人成功完成任务后按模板渲染消息，以「我」的身份写入该群聊 `~/.isme/chat/<群名>.md` 并按用户消息投入群任务池供群内其他空闲机器人抢单执行（支持 `@机器人名` 定向派活）；若该「我」开启 webhook，则异步 POST JSON 到专属地址（`src/webhook.rs` 复用系统 `curl`，零新增依赖、8 秒超时）。转发消息携带通知规则链 `chain_used` 并排除转发者本人 `exclude_bot_id`，避免自触发与循环通知；停止关键字对转发同样生效，命中则不写群聊、不调度也不发 webhook。原 bot→bot 通知链保持不变，两者并存。v2.11.9 起群聊内用户发言与「我」角色同权同源：统一以「我」写入群聊记录与群任务派活并显示为「我」，历史「用户」「我的角色」发言也归一显示为「我」。

## v2.11.6

- **彩虹国度主题（v2.11.6）**：设置页外观新增第四套「彩虹国度」主题（柔白微紫 `#FBF8FF`、虹紫 `#7C4DE0` 强调与虹紫→玫粉渐变主按钮），在侧栏品牌底边、欢迎页与主题卡片内以七段柔色彩带 + 两处柔光斑呈现静态彩虹光带 `rainbow_ribbon`（`RAINBOW_STOPS` 七色），零定时器与常驻动画；`config::Theme::Rainbow` 序列化为 `rainbow`，`Palette` 增加 `rainbow` 装饰标记，`highlight.rs` 补齐四套语法配色，英文词典与自检同步覆盖。

## v2.11.5

- **微信群聊与成员归属（v2.11.5，原 v2.11.2 / v2.11.1 / v2.11.0）**：创建页可先输入唯一群聊名称并「创建群聊」；群聊名称不可为空、不能以点号开头/结尾、不能含路径分隔符或控制字符，且大小写不敏感唯一；机器人名称同样不区分大小写唯一（创建默认名自动加序号、设置页改名拒绝重名、加载 `bots.json` 时自动去重）。创建群聊**不再生成任何 Leader 伪机器人**，只建立一个微信群聊及对应 `~/.isme/chat/群聊名称.md`（目录 0700、文件 0600，支持 `ISME_CHAT_DIR` 覆盖）。侧栏按群聊展示成员机器人，可在群聊标题处点击群名进入群聊页、点「＋」为该群聊新增 CLI 机器人，也可在已有机器人设置页「所属群聊」卡片调整归属（含移回「不加入群聊」；保存后生效）。群聊页含成员条、消息气泡与群输入框，按「时间 · 发言者」展示记录并支持「聊天文件打开」；群内用户消息只记录一次，接单机器人以自身角色回复「收到」，完成后回复「执行完毕 · 结果短摘要」（失败为「执行失败 · 原因摘要」），均追加到同一个群聊 md；「聊天文件打开」按钮使用系统默认应用打开记录文件。群聊删除需两步确认，只删除该群聊与对应 md 文件，组内机器人保留并移回「不加入群聊」。读取旧版 `bots.json` 时会自动跳过历史 `provider: "leader"` 伪机器人，保留真实 CLI 机器人与群聊。
- **微信群聊空闲抢单（v2.11.5，原 v2.11.2 / v2.11.1 / v2.11.0 / v2.10.2）**：点击侧栏群聊标题进入微信群聊页，在底部输入消息即广播到群任务池（`group_tasks.json` v1），由本群空闲机器人竞争接单执行，接单者立即以自身角色在群里回复「收到」，用户名下的消息不重复写入群聊记录；正在运行 / 准备 / 精炼的机器人不参与；多条消息可由不同空闲机器人并行领取，全员忙碌时排队等首个空闲者；输入 `@机器人名` 定向派活（未知 @ 自动回退广播），群内用户消息与机器人结论同时以结构化 Markdown 追加到 `~/.isme/memory/<群聊名>/<群聊名>.md`（固定「任务 / 结论 / 变更文件」小节），群任务启动前自动读取该文件最近摘要注入 prompt（≤12 条 / 6000 字符，排除当前正在执行的消息，并计入输入预算），实现群内上下文共享；完成后在群聊记录主动回复「执行完毕 · 结果短摘要」，失败回复「执行失败 · 原因摘要」，任务队列以 `group` 来源记录可重试或取消；全链路在应用内调度，零额外 CLI 竞标与模型开销。

## v2.10.3

- **已有机器人调整所属群聊（v2.10.3）**：机器人设置页新增「所属群聊」卡片，点选「不加入群聊」或任意已建群聊即可调整现有机器人归属（草稿、点击「保存配置」后写入 `bots.json` 并即时在侧栏重新归类）；`config::reassign_bot_group` 校验目标群聊存在，「恢复默认」保留当前群聊归属，群聊派活与记录随新群聊自动生效。

## v2.10.1

- **星空跃迁主题（v2.10.1）**：设置页外观新增第三套「星空跃迁」主题（深空靛蓝 `#070B1A`、星云紫蓝层次、冰蓝 `#8FD7FF` 强调与星云紫渐变主按钮），在侧栏品牌行、欢迎页与主题卡片内以固定坐标星点 + 两条跃迁光轨呈现静态星云，零定时器与常驻动画；`input.rs` 改为由 `set_theme_colors` 同步当前调色板，`highlight.rs` 增加三主题语法配色，`EN_TABLE` 1160 条、自检 608 项。

## v2.10.0

- **状态栏图标构建修复（v2.10.0）**：改用 `objc2-app-kit` 生成的强类型 `NSBitmapImageRep` / `NSImage` / `NSMenu` / `NSMenuItem` 绑定，消除 `NSInteger` 参数被误传 `i32` 导致的 Objective-C 编码校验 panic；位图缓冲改由 AppKit 分配并复制像素，避免局部 `Vec` 释放后的悬垂指针与 SIGSEGV。

## v2.9.25

- **菜单工具栏与 Dock 显隐（v2.9.25）**：macOS 顶部状态栏常驻 18×18 模板小图标与下拉菜单（打开对话 / 打开工作台 / 全局搜索 / 导出对话 / 设置 / 隐藏或显示 Dock 图标 / 退出 IsMe），同时提供原生应用菜单；全局设置「Dock 与菜单栏」卡片可即时切换 Dock 图标显隐并写入 `global.json`（v5），隐藏后按 `ActivationPolicy::Accessory` 运行，仍可从顶部小图标与菜单唤起应用。

## v2.9.24

- **工作台直接返回对话（v2.9.24）**：移除工作台向下收拢与底部把手交互，点「← 返回对话」直接切回聊天视图，不再保留收回内存态与把手渲染，侧栏「工作台」入口保留上次标签。

## v2.9.23

- **导出路径直达与头部精简（v2.9.23）**：导出对话后记录 `last_export_path`，成功提示条内出现「打开路径」按钮，点击以 `open -R` 在访达中选中该 `.md` 文件（文件已移除时降级打开导出目录），失败原因显示在输入区错误条；聊天头部仅保留「导出对话」，不再展示「消耗」与「导出目录」按钮（消耗弹窗仍可从侧栏机器人卡片「耗」按钮打开）。

## v2.9.21

- **可靠性、费用闭环与体验增强（v2.9.21）**：
  - **单任务超时**：机器人设置页可填「单任务超时（秒）」（0 表示不限制，上限 86,400 秒），超时立即以 `SIGKILL` 回收整个子进程组并推送 `超时（N 秒）· …` 事件，任务标记为失败且可在任务队列重试；区别于用户手动「停止」（先 `SIGTERM` 升级 `SIGKILL`）。
  - **定时错过补偿**：`schedules.json` 升到 `version: 2`，每条任务新增 `catch_up`（`skip` 不补跑 / `once` 补最近一次 / `all` 补最多 5 次），仅对 cron 生效（`every:N` 跳过），最多回看 7 天；应用启动后按策略补跑关闭期间错过的触发并更新 `last_fired`，UI 可全局切换默认策略并逐条调整。
  - **内部消耗与费用闭环**：消耗弹窗与设置页展示「其中内部任务 X tokens」与「估算费用 ¥x.xx」，设置页可填输入 / 输出单价（¥ / 百万 tokens）与每日费用预算（¥），超过预算时自动触发（定时 / 任务队列）被拦截，人工请求不受影响；估算系数随真实 usage 自动校准。
  - **配置备份与迁移**：设置页「备份与迁移」卡片可将顶层 `.json` 与 `skill/` / `chat/` 导出为 `.ismebak` 备份包（可选包含 `memory/` / `report/` / `checkpoint/`），格式 `ISMEBAK1\n` + JSON manifest + 文件内容，FNV-1a 校验、路径穿越防护、0700 目录与 0600 原子写；导入先流式校验全部条目再创建 `backup/<时间戳>/` 顶层配置快照，最后覆盖同名文件，需二次确认。
  - **体验增强**：对话区以无新依赖的块级解析器渲染轻量 Markdown（标题 / 列表 / 引用 / 代码 / 分隔线，最多 240 块、代码 16,000 字符），点「导出对话」或 `Cmd+Shift+E` 导出当前机器人对话为 Markdown 文件（导出成功后提示条显示「打开路径」按钮，可在访达中定位刚导出的文件）；`Cmd+K` 打开全局搜索浮层（对话 / 群聊 / 凝练精华 / 任务 / 设置）；`Cmd+,` 打开设置；机器人系统提示词、全局无损 / 压缩合并提示词与定时任务提示词均支持「多行编辑」浮层（Enter 换行、Cmd+Enter 或「完成」写回表单，粘贴保留换行）。
