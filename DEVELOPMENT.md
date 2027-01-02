# DEVELOPMENT.md — IsMe 开发参考

> 面向接手或修改本项目的开发者与编程代理：项目定位、模块地图、运行时架构、关键不变量、UI 元素 ID、配置模型、测试与验证方式。**必读的硬规则见 [AGENTS.md](AGENTS.md)**（交付流程 0.1、编码规范 0.2、版本号规则 0.3）；版本历史见 [CHANGELOG.md](CHANGELOG.md)；面向用户的功能与配置说明见 [README.md](README.md)。

**文档约定**：章节编号与原 `AGENTS.md` 体系一致（本文件从第 1 节起，第 0 节规则保留在 `AGENTS.md`），正文中的「5.13」「12.1」「不变量 23」等均指本文件对应章节与第 6 节编号；当前版本以 `Cargo.toml` 为准。

## 目录

- [1. 项目定位与功能边界](#1-项目定位与功能边界)
- [2. 快速命令](#2-快速命令)
- [3. 技术栈与发布配置](#3-技术栈与发布配置)
- [4. 模块地图](#4-模块地图)
- [5. 运行时架构](#5-运行时架构)
- [6. 关键不变量（修改代码前必读）](#6-关键不变量修改代码前必读)
- [7. UI 视图与关键元素 ID](#7-ui-视图与关键元素-id)
- [8. 配置模型与迁移（`config.rs`）](#8-配置模型与迁移configrs)
- [9. lac.rs 与 skills.rs 要点](#9-lacrs-与-skillsrs-要点)
- [10. runner / stream / project / highlight 要点](#10-runner--stream--project--highlight-要点)
- [11. input.rs（TextInput）要点](#11-inputrstextinput要点)
- [12. 测试与验证](#12-测试与验证)
- [13. 安全与约束](#13-安全与约束)
- [14. 已知限制与注意点](#14-已知限制与注意点)

## 1. 项目定位与功能边界

### 1.1 基础设定

- **核心目标**：尽可能少占内存的 macOS 原生 agent 桌面应用（Rust + GPUI）；不内置模型、不做网络代理，只以非交互方式调用外部 CLI。
- **支持的 CLI（4 种，`Provider::ALL`，顺序即创建页顺序）**：Pi、Codex、Gemini、Lac。不提供「思考过程」面板或 `thinking.json`：结构化输出只提取正文文本、文本回滚与诊断日志；`BotConfig.thinking` 仅表示 CLI 推理强度参数。Aider、Cursor、Copilot、Goose、Crush、Amp、Continue、Qwen、Kimi、OpenCode、Claude Code、DSH、Qoder、WorkBuddy 已移除，旧 `bots.json` 中解析为 `Provider::Legacy`（保留字段便于查看清理，执行时明确报错）。
- **Lac 集成（按 lac 1.0.26 同步）**：非交互调用 `lac --ui inline --no-session --instance isme-<机器人id>-<进程号> [--approval <auto|prompt|strict>] [--model ..] [--max-turns ..] [额外参数] -- <任务>`（`--no-session` 不写 `~/.lac/sessions` 与锁文件；额外参数已含 `--instance` / `--name` 时不重复传；`--approval` 为空时不传、沿用 lac 配置；新建机器人默认 `auto`）。stdout 只取正文并丢弃结尾 `[N 轮 · N 次工具调用 · N tokens …]` 统计行（`StreamFormat::Lac`）；stderr 经 `stream::LacStderrFilter` 丢弃思维链（`✎ 思考:` 块）、工具轨迹（`⏺ …` 及缩进行）、提示（`• …`）与统计行，只保留 `错误:` / `Error:` / `thread '` / `panicked at` 等真实错误。
  - 真实用量：进程退出后由 `runner::spawn_run` 按子进程 pid 读 lac JSONL 日志，补发 `RunEvent::Usage`；远程 SSH 或日志关闭时回退文本估算。`config::lac_log_dirs` 合并顺序：`LAC_LOG_DIR` > 项目 `.lac/config.toml` 的 `log_dir` > 全局配置（旧布局 < `~/.lac/config/config.toml`）> `~/.lac/log`（支持 `~` 与相对工作目录）；`lac_config` / `lac_config_in` 同序合并 provider / model / approval / max_turns / log_enabled / log_dir 并叠加 `LAC_*`，默认 provider `openai`、approval `prompt`、max_turns 24，按 provider 推断默认模型；`usage::lac_usage_from_logs` 用 `app.start` 的 pid + `instance` 定位进程，普通运行按 `session.create` 时间戳前缀 / 工作目录定位会话、`--no-session` 归 `ephemeral`，跳过 `data.scope` 以 `subagent` 开头的记录，汇总 `llm.response` 的 `prompt_tokens` / `completion_tokens`（缺失回退 `agent.run.end`）。Lac 设置页展示 `lac_config` 生效配置与默认模型提示。
- **机器人与群聊**：不预置机器人，仅用户点「新建机器人」选定 CLI 才产生（同一 CLI 可有多个独立机器人）。群聊唯一命名（`config::Group`，无 `leader_id`、不生成伪机器人），机器人经 `BotConfig.group_id` 归属，侧栏按群聊分组；可在群聊标题「＋」新增成员，或在机器人设置页「所属群聊」调整（草稿 → 保存时 `config::reassign_bot_group` 校验落盘；「恢复默认」保留当前群聊）。
- **协议与语言**：GPL-3.0-or-later；默认简体中文，设置页 `lang-zh` / `lang-en` 只改草稿，`save-language` 写 `ui.json`，**重启生效**；中文原文即词典键（`i18n::t` / `trf!` / `i18n::localize` 查 `i18n_en::EN_TABLE`，严格 Unicode 升序二分查找，缺失回退中文）；输入框占位符按语言渲染；`input::is_sensitive` 识别中英文敏感词；日志与内部标识不翻译。
- **主题（三套，均无定时器与常驻动画）**：默认「彩虹国度」Rainbow（珠光淡紫底 + 鸢尾紫强调，七段 `rainbow_ribbon`）、「黎明曙光」Dawn（色盲友好 Okabe-Ito 蓝 / 橙，六段 `dawn_horizon`）、「星空跃迁」Warp（深青靛空底 + 极光青，静态 `warp_starfield`）；圆角放大（控件 8px、卡片 16px），卡片 / 气泡 / 主按钮用 `soft_shadow` 与 `accent_gradient`；`input::set_theme_colors` 与原生窗口 `WindowAppearance` 随主题切换；主题与语言存 `ui.json`。
- **可拖拽分栏**：侧栏 180–420（默认 236，可折叠为 56px 窄栏）、目录树列 160–560（默认 260）、右侧列默认 1/3（最小 360px，18%–60%）。
- **键盘与状态**：聊天页 `↑` / `↓` 在机器人间循环切换（仅 `View::Chat`，由 `SelectPrevBot` / `SelectNextBot` 承载，`input.rs` 不得占用）；状态胶囊 `StatusTone::{Ready, Busy, Error}`（绿 / 黄 / 红；Dawn 为蓝 / 橙体系）。

### 1.2 功能清单（核心语义；实现细节见第 5 节，面向用户的说明见 README）

- **Bot 设置**（`View::Settings`）：所属群聊、身份（名称 / 文字头像 + 6 色，或卡通头像 `cow | horse`）、SSH 远程执行、运行环境（命令 / `cwd` / `env` / 额外参数）、模型（「CLI 默认」/ CLI 动态读取 / CLI 本地配置）、推理强度、权限 / 审批 / 工具规则、角色 / 系统提示词 / 绑定 Skill、最大轮数。字段按 `Provider` 能力方法显隐；`cwd` 留空跟随全局默认目录；`env` 与全局环境变量叠加（机器人同名优先）。主题、群聊框大小、语言在「设置」页。
- **角色、提示词与 Skill 绑定**：按机器人写入 `bots.json`（`role` / `system_prompt` / `skill_ids`）；`role` + `system_prompt` 经 `config::compose_persona_prompt` 合成；支持系统提示词的 CLI（Pi / Custom）走参数，其余（Codex / Gemini / Lac）以 `---` 分隔前置到任务文本；`skill_ids` 缺省（`None`）跟随全局已启用，`Some(list)` 只用列表内（空数组 = 不绑定）；点任意 Skill 转显式绑定，「恢复跟随全局」清除。
- **Skill 管理与导入**：工作台「凝练精华」支持查看、启用 / 停用、复制、两步删除、导入外部 `*.md`（仅文件、可多选、校验扩展名与非空，支持 YAML frontmatter，否则取文件名 / 首标题 / 首段）；保存时同步缓存到 `~/.isme/skill`，只清理带 `.isme-skill` 的陈旧托管目录。
- **对话 Skill**：输入区上方列出当前机器人可用且已启用的 Skill（`skill_ids = Some` 限列表内），按机器人记本对话临时取消集合 `chat_skill_off`（仅内存，缺省全选）；发送时只注入「绑定 ∧ 已启用 ∧ 本对话选中」的 Skill。
- **清空前先选是否生成 Skill**：「Skill 凝练」不立即清空也不调 CLI，先弹选择卡（`clear_choice`）：「取消」/「不生成，直接清空」/「生成 Skill 并清空」（一次性只读精炼，成功保存并清空；取消保留原对话）。精炼只围绕对话起始主题、剔除无关内容，只输出紧凑 JSON（名称 ≤20、描述 ≤60、正文 ≤800 字符，`parse_skill_draft` 硬截断）；本地回退 `local_distill` 为确定性启发式。
- **对话与消息**：每机器人独立历史（`histories.json`，`HISTORY_MAX_MESSAGES = 30`、`HISTORY_MAX_BYTES = 1 MB`）；用户 / 助手消息与错误日志可分别复制；头部可「导出对话」到配置目录 `export/`；每次任务为独立会话，只发本轮最新任务。
- **附件（单聊与群聊共用）**：📎 上传与 Cmd/Ctrl+V 粘贴图片 / 复制文件；图片存 `~/.isme/attachments/pasted-YYYYMMDDHHMMSS.<ext>`，校验普通文件、≤64 MB、去重、最多 10 个；发送时把绝对路径按「图片 / 文件」清单追加到提示词（仅附件无文字也可发送）；SSH 远程拒绝；提示按挂载数量实时统计，为 0 不显示。
- **项目进度面板**：目录树 + 高亮文件内容 + 相对基线改动统计；基线在后台线程捕获（提交时与启动时），扫描有预算（12,000 条目 / 250ms / 主目录跳过重型目录 / 目录树 2,500 项）；支持新建空工作空间目录；远程不扫本地、显示占位。
- **微信群聊**：`View::GroupChat`，成员条、按「时间 · 发言者」解析的消息气泡、群输入框、聊天文件打开、群聊管理弹窗；每条消息只由一个空闲成员抢单（`@机器人名` 可定向），完成回「执行完毕 · 完整结果」；用户发言与最终答复追加到 `~/.isme/chat/<群名>.md`（`ISME_CHAT_DIR`，0700 / 0600），200ms 轮询实时刷新，自动跟随并可上滚暂停；删除群聊两步确认，只删群聊与 md，成员保留并移回「不加入群聊」。
- **自动对话与互相派活（按群开启）**：群管理弹窗 `group-auto-dialogue-toggle` / `group-auto-progress-toggle` / `auto_rounds_input` 写入 `auto_dialogue.json` 的 `GroupAutoConfig { enabled, max_rounds(1–20, 默认 8), progress_sync(默认 true) }`；开启后用户发言（含入站 webhook）经 `auto_dialogue::start_chain` 建链并把 `chain_id` / `chain_round = 0` 经 `me_queues.json` 传到 `group_tasks.json`；`pump_group_tasks` 用 `pick_claimant_excluding` 排除上一位发言者并记 `Claimed`；`finish_group_task_reply` → `advance_auto_dialogue` 记 `Finished` / `Failed`，成功且未达轮数上限则按回复中的 `@成员名` 委派（`parse_delegation`，附原始任务与具体工作），否则排除上一位发言者广播接力（`continuation_prompt`），受自动预算闸门约束；失败 / 预算拦截 / 轮数耗尽 / 关闭开关 / 新用户消息 / 点 `group-auto-stop` 终止链路并取消其 `Queued` 任务；`emit_auto_progress` 统一追加 200 条有界进度事件并按 `progress_sync` 以「进度播报」身份写入群聊记录（不冒充「我」，不进执行队列），群聊页 `render_auto_progress_strip` 实时显示轮次与最近三条进度。
- **「我」与入站 Webhook**：每群至多一个「我」（`MeRole`，可改名）；入站 Webhook 仅监听 `127.0.0.1`（默认 18765，`ISME_WEBHOOK_PORT` 可覆盖，占用时回退临时端口并写 `~/.isme/webhook.port`），外部携令牌 POST 等同「我」发言进入群任务池（64 KiB 请求体、6000 字符、16 并发、3 秒超时）；「我」消息先入按身份隔离的持久化执行队列 `me_queues.json`（上限 1000、FIFO），200ms 轮询在群内有空闲机器人时派发。
- **全局设置**（`View::Global`，`global.json` v5）：主题、语言、默认项目目录、全局环境变量、记忆合并提示词与附加 Skill（无损 / 压缩各一）、CLI 更新检查开关、省 Token 策略（`lean_context` / 每日 token 预算 / 内部任务机器人 / 去重 / 输入输出单价 / 每日费用预算）、Dock 图标显隐、备份与迁移、启动日志入口；只作用于运行时克隆、保存校验、项目面板与记忆合并，绝不写回 `bots.json`。
- **思维沉淀**：每轮普通任务结束（完成 / 失败 / 取消 / 通道关闭）由 `write_memory_record` 追加到 `~/.isme/memory/<机器人>/<yyyyMMdd>/<机器人>_<创建时间>.md`（`ISME_MEMORY_DIR`，0700 / 0600，`create_new`，同秒 `-2…-99`）；七节完整工程上下文；工作台可浏览 / 预览 / 多选，同文件夹 ≥2 份经同名普通机器人「无损 / 压缩合并」；两步删除；输入区「对话记忆」按机器人选择任意机器人的记忆（仅内存，单份 ≤512 KiB、合计 ≤160 KiB，超限报错不启动）。
- **展示自我**（`boss.json`）：日历按天选范围（单击单日，再点更晚日期成起止），可填报告名（留空用范围，重名追加数字不覆盖），勾选 `~/.isme/memory` 文件并自动带所选日期群聊对话（合计 160 KiB 预算，超额跳过并注明，无材料报错），由模块独立机器人只读调用生成 Markdown 报告存到 `~/.isme/report/sb/boss/`（`ISME_REPORT_DIR` 可覆盖根）；「报告历史与预览」双栏可各自滚动、到边放行；报告与候选文件均两步删除。
- **本地 harness 调度层**（工作台「任务队列」）：任务模板与 cron（`schedules.json` v2，五段 cron 与 `every:N`，错过补偿 `skip / once / all`）、持久化任务队列 `tasks.json`（手动 / 定时 / 命令行，重启恢复、重试 3）、检查点与一键回滚（`checkpoints.json`）、自定义 CLI 兼容层（`custom_clis.json` ≤30 条，仅供已有机器人）、单实例 CLI IPC（`isme.sock`：`--help` / `ping` / `list` / `status` / `run <机器人> <任务>` / `cancel <任务ID>`）。「CLI 更新」标签：再检查、自动检查开关与逐 CLI 更新按钮（只查版本，点击才升级）。
- **CLI token 消耗**：`usage.json`（v2）按本地日期与机器人聚合；真实用量优先，缺失估算并标「估算」；遮罩弹窗显示近 30 天方块热力图（白 / 灰 / 绿 / 黄 / 红）与当日明细，可切全部 / 单机器人；只保留 30 天。
- **省 Token 策略**：默认关闭；`lean_context` 精简注入、每日 token 与费用闸门（只拦自动触发）、内部任务机器人、重复提交去重（5 秒）、成本档位。
- **lac 控制中心**（工作台「CLI 控制」选中 Lac CLI 目标时，`src/lac.rs` + `LacPanel`）：环境与自检（`lac doctor` / `--net` / `init` / `init --project` / `install --yes` / 两步确认 `uninstall --yes` / `help` 与 14 个主题）、模型与运行时配置（Provider / 模型 / base_url / api_key / context_window / max_turns / approval / max_output_tokens / temperature / workspace_only / allowed_commands / system_prompt / skills_enabled / log_enabled / log_level / log_dir / `[compact]` 四项，写入 `~/.lac/config/config.toml` 且保留注释与其它表）、原始 TOML 预览与多行编辑保存（`MultiLineTarget::LacRawConfig`）、技能扫描 / 正文查看 / 模板新建 / 两步删除、历史会话列表 / 记录查看 / 两步删除、运行日志汇总 / 筛选 / 清空。
- **CLI 控制中心**（工作台「CLI 控制」标签，`src/cli_center.rs` + `CliPanel`）：头部「控制目标：」行平列 Pi CLI / Codex CLI / Gemini CLI / Lac CLI 四个平级目标（`CLI_CONTROL_TARGETS`，`cli-provider-{key}`）；选中 Lac CLI 时显示 lac 控制中心，选中其余三者时显示对应 CLI 的六张卡片，覆盖环境与自检（版本检查、Pi 环境自检、查看帮助、两步确认一键安装）、模型与运行时配置（Pi settings.json 6 项 / Codex config.toml 根级 15 项 / Gemini settings.json 点路径 13 项，布尔点选、枚举循环、文本输入，JSON 保留键顺序、TOML 保留注释，空串删键，0600 原子写，支持 `PI_CODING_AGENT_DIR` / `CODEX_HOME`）、原始配置预览与多行编辑（`MultiLineTarget::CliRawConfig`，JSON / TOML 校验）、技能与扩展扫描 / 正文查看 / 两步删除（skills / prompts / extensions）、历史会话列表 / JSONL 记录查看（含工具调用摘要）/ 两步删除、运行日志尾部与统计 / 两步清空（Gemini 无固定日志时提示）。
- **缺失 CLI**：显示指引 / 命令 / 文档链接与「一键安装」「复制命令」「重新检测」；仅点击「一键安装」才后台经 `/bin/sh -c` 执行 `Provider::install_command()` 并重检；启动 / 检测 / 创建绝不自动安装，不改 shell 配置、PATH 或系统目录（Lac / Custom / Legacy 无安装命令）。
- **其它体验**：全局搜索（覆盖机器人、群聊、消息等）、配置备份与迁移（`.ismebak`）、macOS 状态栏图标与菜单、原生应用菜单、Dock 图标显隐、Markdown 块级渲染、四个长文本字段的多行编辑浮层。

## 2. 快速命令

```sh
cd ~/GitHub/lah
source "$HOME/.cargo/env"                   # 非交互 shell 先加载 cargo
cargo build --release                      # 构建，产物 target/release/isme
./target/release/isme                      # 运行 GUI
./target/release/isme --selftest           # 隐藏自检：683 项，退出码 0 为通过
cargo test --release                       # 111 个单元测试：110 通过 + 1 忽略
cargo fmt --check                          # 格式检查
cargo clippy --all-targets -- -D warnings  # 零警告检查
bash scripts/package_macos.sh arm64        # 打包 Apple Silicon DMG
bash scripts/package_macos.sh x86_64       # 打包 Intel DMG
swift scripts/make_icon.swift assets/app-icon-1024.png   # 重新渲染图标源图

# 主窗口运行时可用的单实例 CLI 子命令（与 GUI 共享任务队列）
./target/release/isme --help | ping | list | status
./target/release/isme run <机器人名或ID> <任务文本>
./target/release/isme cancel <任务ID>
```

- 当前环境：macOS 15.8.5 x86_64、仅 Command Line Tools、rustc 1.101.0（edition 2024；`gpui 0.3.0` 需 ≥1.100.1）。若 PATH 选到更旧工具链，用 `RUSTC=/opt/local/bin/rustc` 或 `RUSTUP_TOOLCHAIN=1.100.1`；打包脚本会自动 `rustup target add` 缺失目标。
- 仓库已有 git 历史；只有用户明确要求时才提交。修改代码后运行中的应用需重启生效（`/Applications/IsMe.app` 是本机安装副本）；默认收尾不重启、不截图。

## 3. 技术栈与发布配置

- `Cargo.toml` 依赖刻意精简：`gpui 0.3.0`（`default-features = false`）与 macOS 专用 `gpui-platform`（包名 `gpui_platform`，仅开 `font-kit` 与 `runtime_shaders`，着色器运行时编译，只需 CLT）；`async-channel 2.5`、`libc 0.2`、`serde` / `serde_json 1`；`menubar.rs` 用 `objc2-app-kit`。
- 未引入 `uuid` / `rand`：`config::new_session_id()` 用时间、pid、原子计数器与 splitmix64 风格混合生成 UUID v4 形状的 36 字符 ID（机器人、群聊、Skill 共用）。
- `[profile.release]`：`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true`；x86_64 发布二进制约 8.3 MB。`.cargo/` 为 registry 镜像（rsproxy）；`.gitignore` 仅忽略 `/target`；`dist/`、`assets/`、`scripts/` 均为项目内容。
- 发布产物：`scripts/package_macos.sh [arm64|x86_64]` 生成 `dist/IsMe-<version>-<arch>.dmg`（含 `IsMe.app`、`Applications` 链接、`安装 IsMe.command`（`scripts/install_from_dmg.sh`）与 `安装说明.txt`）。安装脚本检测 `/Applications/IsMe.app` 及 `/Applications`、`~/Applications`、`~/Downloads`、`~/Desktop`、Spotlight 中 bundle id `dev.isme.app` 或可执行 `isme` 的重复副本，已存在时弹「取消 / 替换」；确认后退出运行中的 `isme`、备份并替换 `/Applications/IsMe.app`（权限不足请求管理员密码，失败回滚）、其它副本移废纸篓、刷新 LaunchServices 与 Dock / 启动台并可打开新版本；取消不做改动。图标源图 `assets/app-icon-1024.png` 由 `scripts/make_icon.swift` 生成。

## 4. 模块地图

共 69,535 行（`wc -l src/*.rs`，随迭代变化，以实际为准）：

| 文件 | 行数 | 职责与关键符号 |
| --- | --- | --- |
| `src/main.rs` | 29,669 | `LightAgent` 状态机与全部 GPUI 视图（`View` 路由、侧栏、聊天 / 设置 / 创建 / 工作台 / 群聊、lac 控制中心 `LacPanel` 与 `render_lac*`、CLI 控制中心 `CliPanel` 与 `render_cli*`）、三主题调色板与装饰、`trf!`、提交与运行事件（`submit_prompt` / `launch_run` / `handle_run_event` / `finish_submit`）、群任务与「我」队列（`submit_group_message` / `pump_group_tasks` / `pump_me_queues`）、记忆与报告（`write_memory_record` / `start_memory_merge` / `start_boss_report` / `render_boss`）、附件（`handle_composer_paste` / `build_chat_prompt_with_attachments`）、200ms 轮询、启动日志、生命周期（`on_bot_round_finished` / `pump_retire_queue`） |
| `src/questui.rs` | 204 | QuestUI 设计系统令牌与组件辅助（`DESIGN.md` 色板、字体栈、间距/圆角/字号刻度、鎏金辉光与渐变、雕琢标题） |
| `src/highlight.rs` | 719 | 轻量语法高亮分词与三套 QuestUI 主题色 |
| `src/selftest.rs` | 7,464 | `--selftest`：683 项检查，临时目录隔离运行（分组见 12.1） |
| `src/cli_center.rs` | 1,765 | CLI 控制中心纯逻辑（Pi / Codex / Gemini）：字段 schema 与 JSON / TOML 键写入（`set_json_path` / 复用 `lac::set_toml_key`）、校验与 0600 原子保存、技能扩展扫描 / 读取 / 删除、会话扫描 / 解析 / 删除、日志汇总 / 尾部 / 清空、命令执行转发，含 6 个单测 |
| `src/lac.rs` | 1,893 | lac 控制中心纯逻辑：`LacSettings` / `parse_settings` / `apply_settings` / `set_toml_key` / `validate_toml` / `save_config_text`、技能与会话与日志的扫描 / 读取 / 删除 / 清空、`run_lac` 超时执行、6 个单测 |
| `src/cli_models.rs` | 338 | `cli_models::probe` 动态探测模型（Pi / Lac `doctor` / Codex / Gemini），8 秒超时、进程组清理、静默失败 |
| `src/agents_md.rs` | 384 | 销毁前项目 `AGENTS.md` 精炼：只读快照、提示词、输出校验与备份写回 |
| `src/config.rs` | 3,048 | 配置结构与 `normalize` 迁移（`Provider` / `BotConfig` / `Group` / `MeRole` / `BotsFile` / `GlobalFile` / `BossFile` / `UiFile` / `Theme`）、目录解析、`write_private_json`、群聊 md 读写、`configured_models*`、`attachments_dir`、`clip_chars` |
| `src/i18n_en.rs` | 3,251 | `EN_TABLE`：1459 条中文键（或 `{}` 模板）→ 英文，Unicode 升序 |
| `src/auto_dialogue.rs` | 563 | 按群开启的自动对话状态机：`auto_dialogue.json`（`GroupAutoConfig` / `AutoChain` / `AutoProgressEvent`，≤32 链 / ≤200 事件）、`@成员名` 派活解析、接力提示词、进度文本与有界清洗，含 4 个单元测试 |
| `src/coordination.rs` | 3,087 | 多 Agent 协调内核 P2：`Run` / `Node` DAG 调度与硬终止、`isme-handoff` 结构化交接 8 条校验、产物目录与摘要指针、Verifier 首行 PASS / FAIL 判定与驳回回传重试、`coordination.json`（v1，≤32 run / ≤64 节点 / ≤500 事件，0700 / 0600 原子写）、`strip_handoff_fence`，含 31 个单元测试 |
| `src/runner.rs` | 1,751 | CLI 探测与命令解析（`resolve_command` / `augmented_path_dirs`）、`validate_*`、`effective_bot` / `merge_env`、`build_invocation*`、SSH 包装（`wrap_remote_invocation` / `remote_command_line`）、`spawn_run`、`RunControl`、`strip_injected_env`、`install_cli` |
| `src/stream.rs` | 697 | 结构化流：`StreamFormat` / `StreamItem`、`PiParser` / `GeminiParser`、`StreamDecoder`、`Utf8Decoder`、`Cleaner`、`LacStderrFilter` |
| `src/memory.rs` | 1,538 | 思维沉淀读写 / 列表 / 合并 / 删除（`MemoryRecord`、`render_markdown`、`write_memory_file`、`list_dir` / `read_file`、`build_merge_prompt_with_custom`、`build_chat_memory_block`、`prune_empty_dirs`） |
| `src/skills.rs` | 1,292 | Skill 模型、精炼与解析（`build_distill_prompt_budgeted` / `parse_skill_draft` / `local_distill`）、`instruction_block_for`、缓存同步、导入（`parse_skill_markdown` / `import_skills_from_files`） |
| `src/project.rs` | 1,145 | 工作区扫描与基线（`scan` / `capture` / `tree_view`）、`diff_texts` / `diff_counts`、`read_file_content`、`refresh`、`create_workspace_dir` |
| `src/input.rs` | 1,091 | 单行输入框 `TextInput`、`PastedMedia`、`set_theme_colors`、`is_sensitive` |
| `src/report.rs` | 982 | 展示自我报告：日历与 `Date`、`boss_report_dir`、报告命名 / 写入 / 列举 / 读取 / 删除、`collect_memory_candidates` / `collect_boss_materials`、`build_boss_prompt`、`find_date_in_name` |
| `src/usage.rs` | 1,292 | token 账本：`UsageScanner`、估算与 `Calibration`、`UsageFile`（v2，30 天 `prune`）、`lac_usage_from_logs`、内部任务用量 |
| `src/highlight.rs` | 716 | `TokenKind`、`highlight` / `highlight_cached`、三主题语法配色 |
| `src/group_task.rs` | 640 | 群任务池 `group_tasks.json`：`GroupTask`、`parse_mention`、`pick_claimant`、`completion_reply`、`group_bot_counts` |
| `src/trigger.rs` | 540 | 模板与定时 `schedules.json` v2：`validate_cron` / `field_matches`、`is_due` / `mark_fired`、`catch_up_schedules`、`render_schedule_prompt` |
| `src/backup.rs` | 539 | `.ismebak` 导出 / 导入（`validate_rel`、`export_backup` / `import_backup`） |
| `src/checkpoint.rs` | 513 | 检查点快照 `capture` / `diff` / `rollback` / `safe_rel` |
| `src/cli_update.rs` | 492 | CLI 版本监控：`VersionSource`、`parse_version` / `compare_versions`、`check_targets`、`run_upgrade` |
| `src/budget.rs` | 440 | 省 Token：`PromptBudget`、`check_auto_budget` / `check_auto_cost_budget`、`today_total`、`trim_transcript`、`skill_manifest_block`、去重 |
| `src/tasks.rs` | 427 | 任务队列 `tasks.json` v1：`TaskRecord` / `TaskSource`、`enqueue`、`sanitize`、`finish_by_id`（过滤旧 `source: "notify"`） |
| `src/webhook.rs` | 409 | 「我」入站 Webhook：`start_inbound_listener*`、`parse_inbound_request` |
| `src/group_context.rs` | 392 | 群聊思维沉淀：`recent_context_block`、`append_group_memory`、`MemoryReadStates` |
| `src/menubar.rs` | 298 | 状态栏图标与菜单（`MenuAction`、`icon_rgba`、`install` / `refresh`） |
| `src/multiline.rs` | 257 | 多行提示词编辑 `MultiLineEditor`（无新依赖） |
| `src/ipc.rs` | 216 | 单实例 IPC：`socket_path`、`send_request`、`start_listener`、`dispatch_cli_args`、`help_text` |
| `src/custom_cli.rs` | 185 | 自定义 CLI 声明：`CustomCliSpec`、`validate_spec` |
| `src/markdown.rs` | 144 | Markdown 块级渲染：`Block`、`parse`（≤240 块 / 代码块 ≤16,000 字符） |
| `src/search.rs` | 136 | 全局搜索：`SearchHit`、`Query`、`matches`、`preview` |
| `src/i18n.rs` | 114 | 国际化运行时：`set_language`、`t`、`localize`、`format_tr` |

其它项目文件：`assets/app-icon-1024.png`（图标源图，`IsMe.icns` 由打包脚本生成）、`assets/avatar_cow.png` / `avatar_horse.png`（`include_bytes!`）、`scripts/make_icon.swift`、`scripts/package_macos.sh`、`scripts/install_from_dmg.sh`、`Cargo.toml`、`LICENSE`（GPL-3.0 原文）。

依赖关系：`main.rs` 与 `selftest.rs` 使用全部模块；`backup.rs` → `config` + `checkpoint`；`tasks.rs` → `config`；`trigger.rs` → `config` + `tasks`；`multiline.rs` 复用 `input.rs` 配色；`markdown.rs` / `search.rs` / `i18n.rs` 基本独立。

## 5. 运行时架构

### 5.1 顶层状态与核心类型

```rust
enum View { Chat, Settings, Create, Skills, Studio, Global, GroupChat } // Studio 内按 StudioTab 分发
```

`LightAgent` 是唯一状态机（完整字段见 `main.rs`），按用途分组：

| 分组 | 关键字段（除注明外均为按 `bots` 同下标或按 `bot.id` 的独立槽位） |
| --- | --- |
| 机器人与运行 | `bots: Vec<BotConfig>`（唯一真源）、`statuses`、`histories`、`active`、`preparing`、`distill`（与 `bots` 等长同下标）、`groups`、`selected`、`view` |
| 输入与草稿 | `prompt_input: Entity<TextInput>`（当前机器人草稿）、`composer_drafts`（键为 bot id 或 `group:<id>`）、`composer_attachments`、`composer_attachment_notice`、`composer_error` / `composer_notice` |
| 滚动与面板 | `transcript_scrolls`、各类 `*_scroll`、`sidebar_w` / `tree_w` / `chat_side_frac`、`sidebar_collapsed`、`resize_drag` |
| 聊天选项 | `chat_skill_off: Vec<BTreeSet<String>>`、`chat_memory_on` / `chat_memory_checked`、`chat_memory_*` 面板状态、`clear_choice: Option<usize>` |
| 设置与技能 | `draft: BotConfig`、`fields: SettingsFields`（15 输入框）、`settings_status` / `settings_error`、`delete_armed`、`skills`、`skill_delete_armed`、`settings_boss` |
| 全局与主题 | `theme`、`global: GlobalFile`、`global_fields: GlobalFields`（6 输入框）、`global_merge_*_skills`、`global_status` / `global_error`、`ui_lang` / `ui_lang_saved` / `ui_lang_draft`、`group_box_size` |
| 思维沉淀 | `memory_dir`（相对根，`""` 为根层）、`memory_entries`、`memory_selected`、`memory_preview`、`memory_checked`、`memory_delete_armed` / `memory_folder_delete_armed`、`memory_merge` / `memory_merge_seq` |
| 展示自我 | `boss: BossFile`、`boss_provider`、`boss_skill_draft`、`boss_month`、`boss_range_start` / `boss_range_end`、`boss_run` / `boss_run_seq`、`boss_reports`、`boss_preview`、`boss_report_delete_armed` / `boss_candidate_delete_armed`、`boss_preview_last_offset_y` / `boss_report_list_last_offset_y` |
| 调度与群聊 | `tasks` / `schedules` / `checkpoints` / `checkpoint_armed` / `checkpoint_rollbacks` / `ipc_rx`；`group_name_input`、`group_chat_view`、`create_group_target`、`group_delete_armed`、`group_status_counts`、`group_claim_cursor`、`group_chat_follow`、`group_chat_scroll_pending`、`group_task_claim_locks`、`me_queues`、`me_roles_modal`、`memory_reads` |
| 项目与其它 | `workspace: WorkspaceState`、`workspace_generation` / `workspace_inflight` / `workspace_refresh_pending` / `workspace_watch`、`tree_scroll` / `diff_scroll` / `content_x_scroll`、`workspace_override`、`workspace_create_*`、`last_tree_click`、`install_job`、`config_warning`、`global_search_*`、`last_export_path`、`usage_popover`、`cli_update_job`、`schedule_*`、`custom_*`、`retiring_bot_ids` / `lifecycle_notice`、`_subs: Vec<Subscription>` |

- `Message { role, content, log, status: RunStatus, detail, truncated, log_truncated }`；`RunStatus = Done | Running | Stopping | Failed | Cancelled`；`Message::to_stored()` ↔ `StoredMessage`，`from_stored()` 把 `running` / `stopping` 恢复为 `Failed("已中断 · 上次运行未完成")`。
- 任务句柄：`ActiveRun { msg_idx, control: Arc<RunControl>, started, memory: MemoryRun, task_id }`、`PreparingRun { memory, task_id }`、`DistillJob { control }`、`BossReportJob { control, seq, report_name, … }`、`MemoryMergeJob { control, seq, … }`、`ChatAttachment { path, name, kind }`。
- 辅助：`transcript_messages(history)`（仅非空 `content` → `skills::TranscriptMessage`）、`append_warning(&mut Option<String>, String)`（「；」去重拼接）、`bot_root(bot, default_dir)` / `workspace_dir_for(...)`、`bot_running(i)` / `bot_busy(i)` / `group_busy(id)`。

### 5.2 启动与视图路由

- `main()`：`--selftest` → 直接 `selftest::run()` 退出；否则先 `ipc::dispatch_cli_args(&args)`（`--help` / `run` / `status` / `list` / `cancel` / `ping` 经 Unix socket 与运行中的 GUI 通信并按退出码退出；无 GUI 时明确提示，不启动第二个 GUI）；随后 `install_startup_log_hook()`、`ipc::start_listener()`，再建窗口运行。
- `LightAgent::new`：读配置目录（`config::config_dir()`，未覆盖时用 `legacy_config_dir()` 做 `load_or_migrate`）→ 检测 `statuses`（远程固定 `found: true, detail: "SSH · {host}"`）与 `create_statuses`（`Provider::ALL` 各默认命令）→ 依次读 `histories.json`（按 `bot.id` 匹配、`from_stored`、`trim_history(..., 0)`）、`skills.json`（并 `sync_skill_cache`，失败仅 `config_warning`）、`ui.json`、`global.json`、`boss.json`、`tasks.json`、`schedules.json`、`checkpoints.json`、`usage.json`、`group_tasks.json`、`me_queues.json`、`memory_reads.json` → 初始化控件状态（`sidebar_w = 236`、`tree_w = 260`、`chat_side_frac = 1/3` 等）。读取失败经 `append_warning` 报告，不崩溃。
- `Render::render`：`View::Chat`（无机器人 `render_welcome`，否则 `render_chat`）、`Settings`（无机器人回退 `render_welcome`）、`Create` → `render_create`、`Studio` → `render_studio`（按 `StudioTab` 分发六个 `render_*`，含 `render_lac`）、`Global` → `render_global_settings`、`GroupChat` → `render_group_chat`、`Skills`（旧值兼容路由）。
- 根元素 `div().id("app-root")` 挂 `on_action(SelectPrevBot/SelectNextBot)` 与拖拽遮罩 `resize-overlay`，主区域给 `flex_1().min_h_0()`。`render_chat`：左列（`render_chat_header` → 清空选择卡 → 安装横幅 → `render_project_pane`）+ `ResizeTarget::ChatSide` 分隔条 + 右列（`render_transcript` → `render_composer`）。
- `render_sidebar`：品牌、`bot-list`、`new-bot`、群聊列表、`rail_ungrouped_bots`、唯一工作台入口 `open-studio`、`collapse-sidebar`、底部版本号与搜索 / 设置入口；元素 ID 见 7.2，折叠窄条规则见不变量 28。
- 头像即设置入口：`bot-settings-{index}`（点击先 `cx.stop_propagation()`）、`bot-mini`、`chat-bot-settings` 均调 `open_settings_for(index, …)`（先 `select_bot` 再 `enter_settings`）；点卡片其余区域为切换机器人。

### 5.3 创建 / 删除流程

- `open_create` → `enter_create`：刷新 `create_statuses`、`view = Create`、清理提示 / `clear_choice` / `delete_armed`。创建页只为 `Provider::ALL` 渲染卡片 `create-bot-{0..9}`；群聊归属经 `select-create-group-none` / `select-create-group-{id}` 写草稿。
- `create_bot(provider)`：`BotConfig::default_for(provider)` → `unique_default_name` → 保存当前草稿 → 同步 push `statuses` / `bots` / 空 `history` 及 `active` / `preparing` / `distill` 的 `None` 槽、`chat_skill_off` 空集合、独立 `transcript_scrolls`；`create_group_target` 写入 `group_id`。
- `toggle_delete` / `request_delete_bot`：仅被删机器人自身 `bot_busy(index)` 时拒绝；两步确认（`delete_armed = Some(selected)` 后再点执行）。`delete_selected_bot`：再次守卫，移除同下标数组项，并按 `bot.id` 清理滚动句柄、草稿、附件、`chat_memory_*`、任务记录、群任务、定时引用、`memory_reads` 等。
- `create_group` / `delete_group`：只增删群聊与 `~/.isme/chat/<群名>.md` 及群记忆；`delete_group` 忙碌时拒绝、两步确认，保留成员机器人并把 `group_id` 置空。

### 5.4 设置草稿同步

- `enter_settings` / `open_settings_for(index, …)`：空列表或越界返回；`enter_settings` 用 `bots[selected]` 填 `draft` 与 `fields`、重置提示与 `delete_armed`。
- `hydrate_draft_from_fields`：提交前把 15 个输入框字段（含 `role`、4 个 SSH 字段）与 `draft.model` trim 后写回 `draft`；循环字段由 `next_cycle(current, options)` 驱动，首项固定空串（「CLI 默认」）。
- `commit_settings`：重置 `delete_armed`；补空字段（名称 / 头像 / 配色 / 命令，`tools_preset` 空 → `default`；**`cwd` 保持为空以跟随设置**）；经 `runner::effective_bot` + `validate_bot` 校验；设 `settings_boss` 时保存到 `boss.json`，否则经 `config::reassign_bot_group` 校验并写回 `bots.json`；成功后刷新 `statuses`、群聊归类，仅在选中机器人空闲且 `cwd` 为空时重置工作区。
- `restore_defaults`：`draft = BotConfig::default_for(provider)` 后恢复 `provider` / `id` / `group_id`（`cwd` 回空、`role` 清空、`skill_ids = None`）。
- 角色 / 提示词 / Skill 草稿：`draft_bound_skill_ids()` 在 `skill_ids == None` 时返回全局已启用 Skill 作显示基线；`toggle_draft_skill(id)` 首次点击转显式绑定；`reset-draft-skills` 恢复跟随全局；`mark_dirty` 写 `DIRTY_STATUS` 并解除 `delete_armed`。
- 主题、群聊框大小、语言卡片在「设置」页（`choose_theme` / `choose_group_box_size` / `choose_language` / `save_language`），切换主题经 `set_theme_global` 应用并 `apply_window_theme`。

### 5.5 提交与运行事件

- `submit_prompt` 守卫：`view != Chat || bots.is_empty() || bot_busy(selected)` 返回；空任务返回；`View::GroupChat` 分支走 `submit_group_message`。
- `launch_run(bot_index, prompt, speaker, cx) -> Result<(), String>`：用户提交、群任务、定时与命令行共用入口（**不接收 `window`**）；拒绝越界与自身忙碌；按 `internal_bot` / 正常路径取 `effective_bot`、注入角色与 Skill（支持系统提示词的 CLI 改写克隆的 `system_prompt`；否则以 `---` 分隔前置到 `run_prompt`，`histories` 保存原始 `prompt`）、`build_invocation`；成功后置 `preparing[bot_index]`，`background_spawn` 执行 `project::capture`（远程跳过）与 `spawn_run`。
- `finish_submit`：`preparing[bot_index]` 已被清除或越界则丢弃结果（`RunControl` drop 杀进程）；追加占位消息、写 `histories`、按需重建 `WorkspaceState`（仅 `bot_index == selected`）；失败写 `composer_error`（仅当前选中）或 `push_failed_prompt`（后台 / 不可见路径）。
- `handle_run_event`：`RunEvent::{Stdout, Rollback, Stderr, Usage, Finished}`，按批最多 64 条合并提交并 `cx.notify()`（`Finished` 随批）；`Stdout` 追加正文、`Rollback` 回退、`Stderr` 记日志、`Usage` 记账；`Finished` 标状态、`tasks::finish_by_id`、写记忆、群任务回复、持久化。
- `finish_missing_active`：通道意外关闭时把 `Running/Stopping` 标 `Failed · 输出通道意外关闭` 并同样收尾（写记忆）。`stop_run` 只作用于 `active[selected]`，`control.stop()`（SIGTERM 进程组，1.5s 后 SIGKILL），最终由 `Finished` 标 `Cancelled`。
- `select_bot(index)`：先 `save_composer_draft` 再 `load_composer_draft`，切到该机器人的草稿 / 对话 / 滚动句柄，重置临时提示与 `clear_choice`。`step_bot(delta)` 仅 `view == Chat && bots.len() >= 2` 时 `rem_euclid` 循环（`↑` / `↓` 只绑定到动作，不进入输入框）。
- 安装横幅（`!status.found`）：`copy-install-cmd`、`install-cli`（后台 `install_job`）/ `redetect`。

### 5.6 对话渲染与诊断日志

- 结构化流只产出 `StreamItem::{Text, Rollback, Log}` → `RunEvent::{Stdout, Rollback, Stderr}`；不解析思考 / 工具 / 阶段事件，不持久化 `thinking.json`。
- `render_transcript`：顶部「对话」+ `transcript-clear`「清除」（空闲且有历史时可点，走选择卡）；滚动区 `transcript` 用当前机器人的句柄；消息支持 `copy-user-{i}` / `copy-assistant-{i}` / `copy-assistant-log-{i}`；Markdown 块级渲染交给 `markdown::parse`。

### 5.7 项目进度面板与工作区

- `WorkspaceState { bot, root, tree, tree_view, tree_truncated, scan_truncated, scan_error, baseline, changes, change_map, content_path, content, selected_file, remote, … }`；`reset_workspace_for_selected` 按 `workspace_dir(selected)` 解析根（`bot_root(bot, &global.default_cwd)`，`cwd` 空的本机机器人跟随设置）。
- `render_project_pane`：头部「项目进度」+ 路径 + 可选「自定义目录」标签 + 状态胶囊；树 `tree_scroll`、改动列表、文件内容（`highlight::highlight` + `content_x_scroll`）、远程占位。
- 工作目录：`prompt_workspace_dir` 打开目录选择器（忙碌 / 远程拒绝）、`set_workspace_dir` 写 `bots[bot_index].cwd` 并落盘、`prompt_create_workspace` 新建空目录（`project::create_workspace_dir` 校验）、`restore_workspace_dir` 恢复默认。
- 扫描预算：`MAX_TREE_NODES = 2500`、`MAX_SCAN_ENTRIES = 12_000`、`MAX_SCAN_DURATION = 250ms`、`HOME_IGNORE_DIRS`（仅 root 为主目录时顶层跳过重型目录）；`workspace_generation` 丢弃过期结果；远程显示「通过 SSH 在 {host} 上运行」占位。

### 5.8 对话持久化（`histories.json`）

- `build_histories_file()` 遍历 `bots` 与同下标 `histories`，空历史跳过，按 `bot.id` 存入 `BTreeMap<String, Vec<StoredMessage>>`；`persist_histories()` 经 `config::save_histories`，失败只 `append_warning` 不回滚内存。
- 调用时机：`finish_submit`、`handle_run_event(Finished)`、`finish_missing_active`、`finish_clear_without_skill`、`finalize_skill`、`delete_selected_bot`、`push_failed_prompt`；精炼进行中不改历史。

### 5.9 清空选择卡与 Skill 精炼

- `request_clear_history`（仅当前机器人、需空闲、历史非空）只置 `clear_choice = Some(selected)`；切换机器人 / 视图 / 提交 / 删除时复位。选择卡按钮：`cancel-clear-choice`、`confirm-clear-only`（`clear_without_skill`）、`confirm-distill`。
- `clear_without_skill(bot_index)`：清空该机器人历史与 `chat_skill_off[bot_index]`、滚动归零、`persist_histories`。
- `build_distill_invocation(bot)`：克隆后清空 `system_prompt` / `role`，`skill_ids = None`、`approve_project = false`、`tools_preset = "no_tools"`（有该能力的 CLI）或按只读一次性调用；优先 `internal_bot_for` 指定的内部机器人；不注入任何 Skill。
- `confirm_distill`：守卫 `bot_busy` / 越界；`messages = transcript_messages(...)`；全空直接清空并提示；启动后显示「精炼中 / 取消精炼」。`finish_distill` 先清 `distill[bot_index]`；取消仅提示当前机器人并保留对话；`code == Some(0)` 且 `parse_skill_draft` 成功 → `finalize_skill`（`skills::make_skill`，`enabled = false`，保存并清空该机器人历史）；失败保留对话并报错。`cancel_distill` 仅停当前机器人的 `distill[selected]`。

### 5.10 Skill 管理、缓存、导入与对话选择

- `persist_skills(ok_status)`：写 `skills.json` → `skills::sync_skill_cache`（失败写 `skills_status` 警告但不阻止保存）。`enter_skills` / `leave_skills` 复位两处 `*_armed`、提示与 `clear_choice`。
- `prompt_import_skills` → `import_skills_from_files(paths)`：`prompt_for_paths` 仅文件可多选；以当前选中机器人的 `provider` 构造；同名合并。行操作：`toggle_skill_enabled`、`copy_skill_content`、`request_delete_skill`（两步）。
- 对话选择：`chat_skill_off` 按机器人下标存本对话临时取消的 Skill；`selected_chat_skill_ids(bot_index)` 过滤 `enabled && skill_bound_for && !chat_skill_off`；清空对话时重置该机器人集合。
- `render_studio` 头部：`studio-retract`、标题「工作台」、当前标签摘要、六标签 `studio-tab-skills` / `studio-tab-boss` / `studio-tab-tasks` / `studio-tab-cli-updates` / `studio-tab-memory` / `studio-tab-cli`；CLI 控制标签下再渲染「控制目标：」行（`render_cli_provider_row`），平列 `CLI_CONTROL_TARGETS` 的 `cli-provider-pi` / `-codex` / `-gemini` / `-lac` 四个平级目标；顶部「刷新」与摘要按 `self.cli.provider == Provider::Lac` 分派：`refresh-lac` / `lac_summary` 或 `refresh-cli` / `studio_summary`；`toggle_studio_tab` 与 `open_studio` 进入 `StudioTab::Cli` 时走 `enter_cli_target` → `cli_enter` 或 `lac_enter`，`cli_select_provider(Provider::Lac)` 同样直接调用 `lac_enter`。`open_studio` 回到上次标签（仅会话内存）。缓存与导入细节见第 9 节。

### 5.11 主题与视觉

- 颜色统一经 `pal() -> &'static Palette`（`ACTIVE_THEME: AtomicU8`：0 DAWN / 1 WARP / 2 RAINBOW；`palette_for` / `current_theme` / `set_theme_global`）。三套字段一致（`paper`、`surface`、`sidebar`、`soft`、`ink`、`ink_hover`、`muted`、`faint`、`line`、`line_soft`、`accent`、`accent_hover`、`accent_soft`、`accent_ink`、`amber`、`amber_ink`、`amber_soft`、`warn_line`、`warn_ink`、`danger`、`danger_line`、`danger_soft`、`danger_hover`、`user_bubble`、`user_text`、`code_bg`、`code_text`、`disabled_bg`、`brand_bg`、`ok_soft`、`ok_line`、`avatar_text`、`toggle_off`、`knob`、`shadow`、`dawn`、`warp`、`rainbow`；数值见 7.1）。
- 装饰：`dawn_horizon(id)`（六段 `DAWN_STOPS`）、`warp_starfield(id)`（16 个 `WARP_STARS` + 两条光轨，底为 `warp_nebula_gradient`）、`rainbow_ribbon(id)`（七段 `RAINBOW_STOPS` + 固定柔光斑）；仅用于侧栏品牌行、欢迎页与主题卡片缩略预览，无定时器与常驻动画。
- 状态胶囊经 `status_pill` 按 `StatusTone` 渲染（`Ready = accent`、`Busy = amber / amber_ink`、`Error = danger`），禁止直接传颜色。
- 主题 / 语言 / 群聊框大小存 `ui.json`（`UiFile { version, theme, lang, group_box_size }`）；`Theme { Dawn, Warp, Rainbow }` serde 小写，`Dawn` 兼容旧 `light` / `dark`；`Dawn` 色盲友好（蓝强调 / 朱红危险 / 蓝成功态）。

### 5.12 内存控制手段

- 每机器人至多 1 个运行（`active`）、1 个准备（`preparing`）、1 个精炼（`distill`）；不同机器人可并行。
- 截断上限：`STDOUT_CAP = 512 KB`、`STDERR_CAP = 64 KB`、`STRUCTURED_RAW_CAP = 8 MB`、`STRUCTURED_LOG_CAP = 16 KB`、`stream::MAX_LINE_BYTES = 2 MB`；历史 30 条 / 1 MB；精炼单条 ≤3,000 / 整段 ≤20,000 字符；Skill 存储 40 / 240 / 20,000；精炼草稿 20 / 60 / 800。
- 工作区扫描：后台线程、12,000 条目 / 250ms、目录树 2,500 项、文件内容 192 KB / 4,000 行。
- 运行事件用无界通道 + `try_send`（接收端关闭后泵线程读完并丢弃，避免子进程阻塞）。常驻 RSS 约 100 MB 量级；release 配置见第 3 节。

### 5.13 微信群聊与「我」

- 状态字段见 5.1「调度与群聊」。`create_group`：`config::validate_group_name`（非空、≤40 字符、大小写不敏感唯一、无路径分隔 / 控制字符、不以点号首尾）→ 建 `Group`、`~/.isme/chat/<群名>.md`、`~/.isme/memory/<群名>/<群名>.md`，直接进入 `View::GroupChat`。
- 群聊输入：`submit_prompt` 的 `View::GroupChat` 分支 → `submit_group_message`：`parse_mention` 解析 `@机器人名`（最长名 + 词边界，未知 @ 回退广播）→ `record_group_chat` 写用户消息 → 入 `group_tasks.json` → `pump_group_tasks`。
- `pump_group_tasks`：只为同群且 `!bot_busy` 的成员派发；广播用 `group_claim_cursor` 轮转公平，`@` 定向给指定机器人；全员忙保持 `Queued`；领取后以接单者身份回「收到」（`CLAIM_REPLY`）并经 `launch_run` 执行；`finish_group_task_reply` 完成后经 `group_task::completion_reply` 回复「执行完毕 · 完整结果」（失败「执行失败 · 完整结果」，保留换行与 Markdown，`MAX_CHAT_ENTRY_CHARS = 20_000`；`result_summary` 存 160 字短摘要）。
- 群记录：`open_group_chat` / `load_group_chat(&group, scroll_bottom)` 经 `config::read_group_chat`（≤4 MiB / 200,000 字符截断提示）；`parse_group_messages` 只按规范时间戳头 `## YYYY-MM-DD HH:MM:SS · 发言人` 切分。
- 实时刷新：`start_group_status_watch` 每 200ms（`GROUP_STATUS_POLL_MS`）刷新 `group_status_counts` 并 `poll_group_chat_freshness`（先比对 mtime + 字节数指纹）；`group_chat_follow` 与 `group_chat_gap_to_bottom` 控制贴底 / 底部箭头 `group-chat-jump-bottom`。
- 「我」：`MeRole { id: "me-<群ID>", group_id, name, inbound_enabled, inbound_token }`；`enqueue_me_message` → `me_queues.json` → `pump_me_queues` 在 200ms 轮询中派发到 `group_tasks.json`，机器人接单或任务结束后出队，失败按 5–60 秒退避；弹窗可查看并逐条两步删除（`me-queue-item-{id}` / `me-queue-delete-{id}`）。
- 群聊管理弹窗 `group-chat-manage`：成员列表（打开设置 / 移出 / 新增）、`group-manage-save` 保存 `memory_rounds` / `memory_interval_secs`（另见自动对话开关与轮数，5.13）。
- 群聊思维沉淀：`group_context.rs` 读写 `~/.isme/memory/<群名>/<群名>.md`（每轮追加完整记忆，不裁剪）；派发前按 `memory_reads.should_read` 注入 `recent_context_block`（尾部 ≤512 KiB 解析、≤12 条 / 6000 字符、`## [` 降级为 `### [`）。

### 5.14 全局设置（`View::Global` 与 `global.json`）

- `open_global_settings` → `enter_global_settings` 清提示与临时状态；`leave_global_settings` 回 Chat。页面卡片（`global-settings-scroll`）：外观主题（`theme-*-preview`、`group-box-*`）、语言、默认项目目录、全局环境变量、合并提示词与 Skill、CLI 更新检查、省 Token 策略、Dock 与菜单栏、备份与迁移、启动日志；底部状态、`global.json` 路径、`reset-global-settings`、`save-global-settings`。
- `reset_global_settings` 只把 `GlobalFile::default()` 填回表单并提示，不写盘。`save_global_settings`：读 6 个输入框（空 `default_cwd` 按 `~`、空预算按 0、非整数报错）与两个合并 Skill 草稿 → `runner::validate_global` → `config::save_global`；失败只更新 `global_status` / `global_error`。
- 即时开关（`lean_context`、`dedupe_requests`、`auto_cli_update_check`、`hide_dock_icon`）切换即写盘生效。全局默认值应用点：`effective_bot`（`submit_prompt` / `launch_run` / `confirm_distill` / 群任务）、`bot_root`、`save_global_settings` 后按需重置空闲且 `cwd` 为空的选中机器人工作区。

### 5.15 思维沉淀（`memory.rs` 与 `write_memory_record`）

- 目的：每轮普通任务结束把完整工程上下文写成 Markdown 记忆（`~/.isme/memory/<机器人文件夹>/<日期 yyyyMMdd>/<机器人文件夹>_<创建时间>.md`），供人与 AI 回看复现。
- 命名与写入：`memory::folder_name`（清洗路径分隔 / 控制字符 / `:*?"<>|`，去首尾点号，≤`MAX_MEMORY_NAME_CHARS = 80`，空回退「机器人」）、`record_file_name`、`date_folder`（`YYYYMMDD`，失败「未知日期」）；`write_memory_file(root, label, stamp, content)`（`write_record` / `write_merged` 复用）用 `create_new` + 0600，目录 0700，同秒 `-2…-99`。
- `render_markdown(&MemoryRecord)` 固定七节：任务概览 / 用户原始输入 / 实际发给 CLI 的任务文本 / 机器人配置 / 本轮结果 / 本轮改动文件 / 复现指引（`MemoryRun` 在注入人设与 Skill 前克隆，记录 `effective_task`、生效 Skill、触发来源）。写入时机：`Finished`、`finish_missing_active`（成功失败取消通道关闭均写）；Skill 精炼不写；群任务会写。
- 浏览：`Entry { name, rel, is_dir, size, count }`；`sanitize_rel` 拒绝绝对路径 / `..` / 隐藏段 / 反斜杠 / 控制字符；`list_dir` 跳过隐藏与符号链接、单目录 500 项；`read_file` 仅 `.md`、不跟符号链接、≤512 KiB 字符边界截断。
- 合并：`MergeMode = Lossless | Compact`；`build_merge_prompt_with_custom`（空回退 `mode.instruction()`）；`MAX_MERGE_INPUT_BYTES = 160 KiB`；须同名普通机器人（`memory_folder_bot`）且勾选 ≥2 份；结果 `write_merged` 写回同一文件夹、不删来源；取消 / 失败不写；可注入设置里已启用的附加 Skill。
- 删除：`remove_file` 仅 `.md` 普通文件；`remove_path` 可删候选任意普通文件；`prune_empty_dirs` 自下而上清空目录；界面两步确认。
- 对话喂给 AI：`build_chat_memory_block(root, rels)` 按勾选顺序读全文（单份 >512 KiB 或合计 >160 KiB 报错），带「思维沉淀参考」标题与动态围栏；`build_chat_memory_excerpt_block` 为精简模式（前 1,200 字符 + 绝对路径）；`estimate_chat_memory_bytes` 供预算。
- 界面 `render_memory`（元素 ID 见 7.2）：面包屑、多选工具条、左栏列表（文件夹徽标与 `.md` 计数）、右栏预览（`memory_markdown_view`）、底部状态。

### 5.16 展示自我（`StudioTab::Boss`、`report.rs` 与 `boss.json`）

- 配置：`config::BossFile { version: 1, bot: Option<BotConfig> }` 存 `boss.json`，与 `bots.json`、群聊完全隔离；`sanitize_boss` 补空字段、清空 `group_id`、`skill_ids` 归 `Some(...)`。
- 页面 `render_boss`（滚动容器 `boss-scroll`）：三张卡片——「模块机器人配置」（`boss-bot-card`、`edit-boss-bot`，复用聊天页机器人设置页编辑，`boss-settings-provider-{0..16}`）、「选择时间范围（按天）」（月份切换、`boss-day-{YYYY-MM-DD}`、文件勾选列表 `boss-files-list`、`boss-generate` / `boss-cancel`）、「报告历史与预览」。布局与滚动边界硬约束见不变量 33。
- 生成：`start_boss_report` 校验无运行中任务、已选时间、已勾选文件、已保存模块机器人、材料非空 → 读名称输入框（空则 `report_file_name(start, end)`，非空经 `normalize_report_name`）→ `unique_report_name` 防重名 → `report::build_boss_prompt`（160 KiB 预算）→ 以 `build_distill_invocation` 只读调用模块机器人 → `finish_boss_report` 校验 `seq`，仅 `(Some(0), false)` 且去外层围栏后非空才写报告；取消 / 失败不写。
- `report.rs` 细节：`Date`（公历 1970–9999）、`parse_dash` / `parse_compact` / `dash` / `range_label`、`calendar_cells`（固定 42 格、周一起始）、`boss_report_dir()`（`ISME_REPORT_DIR` 或 `~/.isme/report/sb/boss`）、`unique_report_name`（重名追加 `2`、`3`……）、`list_reports`（倒序）、`report_entries`、`read_report`（≤512 KiB）、`delete_report`（仅目录内普通 `.md`，拒绝符号链接与目录）、`filter_chat_entries_in_range`、`collect_memory_candidates`（递归 `~/.isme/memory` 全部普通文件）、`find_date_in_name`（UTF-8 边界安全）。

### 5.17 启动日志（`~/.isme/log/isme_yyyyMMddHHmmss.log`）

- `install_startup_log_hook()` 每次正常启动在 `~/.isme/log`（0700）新建 / 追加按本地启动时间命名的日志；panic 钩子与关键错误写入其中（release `panic = "abort"`，先写日志再退出）。
- 用户行为日志：`log_action(action)` 写「`[时间] 用户行为：...`」；`LightAgent::user_action` 追加「（视图=… 机器人=…）」；根节点 `capture_any_mouse_down` 记录点击坐标。排障时读最新日志（见 `AGENTS.md` 的 0.1）；打包后用户反馈失败让其上传该日志。

### 5.18 本地 harness 调度层（`StudioTab::Tasks` 与 tasks / trigger / checkpoint / custom_cli / ipc）

- 页面 `render_tasks`（`tasks-scroll`）：模板与定时卡片（`add-task-template`、`add-schedule`、`toggle-*` / `remove-*` / `fire-schedule-{id}`）、检查点卡片（`checkpoint-rollback-{id}`、`checkpoint-delete-{id}`，两步确认）、任务列表（`task-stop-{id}` / `task-cancel-{id}` / `task-retry-{id}` / `task-remove-{id}`）。
- 定时：`start_schedule_watch` 每 20 秒 `check_due_schedules` → `trigger::due_schedules` → `dispatch_schedule`（占位符 `{date}` / `{yesterday}` / `{time}` / `{bot}`）；`catch_up_schedules` 处理错过的 cron。
- 检查点：本机 `launch_run` 后台同时 `project::capture` 与 `checkpoint::capture`（远程跳过）；`checkpoint_rollback` 只恢复已备份文件内容，不删新增文件、不改 Git 历史。
- 任务队列：`tasks::enqueue` 入 `tasks.json`；`drain_tasks` 在轮询中派发 `Queued` 任务；`cancel_task` / `retry_task` / `remove_task`。
- 自定义 CLI：创建页无新建入口；既有 `Provider::Custom` 携带 `custom_cli_id`；`custom_clis.json`（≤30 条）经 `validate_spec` 校验，`runner::build_invocation` 按参数模板展开且不经 shell。
- IPC：`ipc::start_listener()` 在 `--selftest` 与 `dispatch_cli_args` 之后绑定配置目录 `isme.sock`（0600）；`start_ipc_loop` 在 GPU 线程处理 `IpcEnvelope` → `handle_ipc_request` → 同一 `tasks.json`；无 GUI 时 `send_request` 返回明确错误。
- CLI 更新标签 `render_cli_updates`：`start_cli_update_check` 在 `auto_cli_update_check` 为真时后台检查；`recheck-cli-updates`、`toggle-auto-cli-update-check`、每 CLI 卡片 `upgrade-cli-{provider}-{command}`。

### 5.19 CLI token 消耗（`usage.rs` 与消耗弹窗）

- `runner.rs` 两个输出泵在清洗 ANSI 后喂 `usage::UsageScanner`，真实用量经 `RunEvent::Usage` 记账；解析不到则估算并标「估算」（真实样本覆盖标记）。
- `UsageFile`（`usage.json` v2）：按本地日期与 `bot.id` 聚合 `input_tokens` / `output_tokens` / `runs`，另记 `internal_*` 与 `Calibration`；`KEEP_DAYS = POPUP_DAYS = 30`，`prune` 在 `load` / `record` / `save` / 打开弹窗时调用并写回。
- 弹窗：`UsageScope::{All, Bot(String)}` 仅内存；`usage-popover-overlay` / `usage-popover`、`usage-close`、`usage-scope-all` / `usage-scope-{bot_id}`、`usage-day-{YYYY-MM-DD}`（按窗口最大值相对分档）；侧栏 `usage-bot-{index}`「耗」打开该机器人范围；聊天页头部不展示「消耗」。

### 5.20 省 Token 策略（`budget.rs` 与请求前控制）

- `PromptBudget` 把发送前估算拆为 `fixed` / `skills` / `memory` / `task`，复用 `estimate_tokens` / `tokens_from_chars`；`estimate_prompt_calibrated` 乘 `calibration_ratio`（样本不足回退 1.0）；`estimate_run_text_budget` 供自动触发的每日预算检查共用；不在输入区渲染预估行，不设单请求输入上限，不持久化 `provider_overheads`。
- 闸门：自动触发（定时 / 队列）经 `check_auto_budget` 与 `check_auto_cost_budget`，超额定时任务标 `cancelled` 并记录原因；人工请求不阻断。
- 精简上下文：`lean_context` 开启时 Skill 用 `budget::skill_manifest_block`（名称 + 60 字用途 + `SKILL.md` 路径），记忆用 `memory::build_chat_memory_excerpt_block`。
- 内部任务降本：`internal_bot_for` 取 `global.internal_bot_id`（凝练精华与记忆合并共用，只读一次性调用）；凝练对话先 `budget::trim_transcript`（保留起始主题 + 最近 20 条 / 24,000 字符）。
- 去重：`submit_prompt` 5 秒窗口比较 `bot.id` / `prompt` / `cwd`，命中提示并跳过；仅在 `launch_run` 后 `push_recent`（有界 32 条）。成本档位只填现有 `thinking` / `max_turns`，`apply_recommended` 提供推荐配置。

### 5.21 机器人生命周期（`run_rounds`、`retiring_bot_ids` 与 `agents_md.rs`）

- 生效上限：`effective_lifecycle_rounds(bot, global)`（单机器人 `lifecycle_rounds` > 全局 `bot_lifecycle_rounds` > 默认 `BOT_LIFECYCLE_ROUNDS = 100`；`0` 关闭自动销毁）；`BotConfig.run_rounds` 每轮结束累加并写 `bots.json`。
- 达上限：`on_bot_round_finished` 把 id 入 `retiring_bot_ids`，`bot_busy` 视其忙碌、`launch_run` 跳过；`pump_retire_queue` 串行执行 `start_agents_md_refinement`（本地：`agents_md::project_snapshot` 只读快照 + `no_tools` CLI，由应用校验写回并把旧版备份到 `<config_dir>/agents_md_backup`；远端：有工具权限的 CLI 自行写回；超时 `AGENTS_MD_TIMEOUT_SECS = 300`）→ `finish_agents_md_refinement` 无论成败都清除退休标记并 `delete_selected_bot`，经 `lifecycle_notice` 提示。
- 提示：创建页 `create-lifecycle-notice`、设置页 `settings-lifecycle-card`（含单机器人轮数输入）与全局设置「机器人生命周期」卡片展示生效规则、入口与当前进度。

### 5.22 lac 控制中心（`Provider::Lac`、`lac.rs` 与 `LacPanel`）

- 状态：`LacPanel`（`detection` / `running` / `output` / `uninstall_armed` / `fields: LacFields` / `draft: lac::LacSettings` / `config_text` / `config_exists` / `raw_draft` / `status` / `status_error` / `skills` / `skill_global` / `skill_force` / `skill_view` / `skill_delete_armed` / `sessions` / `session_view` / `session_delete_armed` / `logs` / `logs_errors_only` / `log_summary` / `logs_clear_armed` / `loaded`）挂在 `LightAgent.lac`；`LacFields` 为配置表单输入框实体，`lac_sync_draft_from_fields` 在保存前把 14 个输入框同步进 `draft` 再 `apply_settings`。
- 数据加载：`lac_enter` 先读全局配置（缺失用默认 `LacSettings`）再调用 `lac_load_data`，在后台线程一次扫描 `detect` / `scan_skills` / `list_sessions` / `read_logs(40)` / `log_summary` 回填；`lac_refresh` 重新读取配置与数据。
- 命令：`lac_run_action(title, args, refresh_data)` 在后台 `lac::run_lac` 执行并写 `output` / `status`，可重扫数据；环境与自检卡片调用 `lac doctor` / `--net` / `init` / `--project` / `install --yes` / 两段确认 `uninstall --yes` / `help [topic]`；项目 `init` 要求 `lac_workdir` 有效，否则提示。
- 配置保存：表单切换按钮（provider / approval / log_level 循环、workspace / skills / log / compact 开关）立即更新 `draft`；「保存到全局配置」`lac_save_config` 读取磁盘现有文本（不存在用空串）经 `apply_settings` 生成新文本并 `save_config_text` 原子写入，成功后更新 `config_text`；「重新读取配置」放弃草稿并重载。
- 原始配置：`render_lac_raw` 预览 `config_text`（或已保存的 `raw_draft`）；「编辑全文」把当前文本装入 `MultiLineEditor`（`MultilineTarget::LacRawConfig`），`commit_multiline_editor` 写回 `raw_draft`；「校验并保存」`lac_save_raw` 校验并落盘，失败显示错误并保留草稿；「放弃草稿」清空 `raw_draft`。
- 技能 / 会话 / 日志：`lac_open_skill` / `lac_create_skill`（模板写入，可选全局或项目、强制覆盖）/ `lac_delete_skill`（两段确认）；`lac_open_session`（`read_session` 最多 200 条）/ `lac_delete_session`（两段确认）；`lac_toggle_logs_errors` 重读日志、`lac_clear_logs`（两段确认）清空 `lac-*.jsonl`。所有两段确认在 `clear_studio_arms` 中复位。
- 模板与目标：`lac_workdir` 取当前选中机器人的有效工作目录（无则 `None`），`lac_log_dirs` 复现 `config::lac_log_dirs` 的全局 + 项目 + 环境变量日志目录解析，`lac_command` 取当前 Lac 机器人命令或 `Provider::Lac.default_command()`。

### 5.23 CLI 控制中心（`StudioTab::Cli`、`cli_center.rs` 与 `CliPanel`）

- 状态：`CliPanel { provider, detection, running, output, fields: Vec<Option<Entity<TextInput>>>, draft: Vec<String>, config_text, config_exists, raw_draft, status, status_error, exts, ext_view, ext_delete_armed, sessions, session_view, session_delete_armed, logs, log_summary, log_view, logs_clear_armed, install_armed, loaded }` 挂在 `LightAgent.cli`；`provider` 默认 Pi，切换 `cli_select_provider` 重建输入框并重置状态后 `cli_enter`。
- 数据加载：`cli_enter` 先读配置（`cli_load_config`：`cli_center::load_config`，缺失为空）再 `cli_load_data` 后台一次扫描 `runner::detect` / `scan_exts` / `list_sessions` / `log_summary` / `list_log_files` 回填；`cli_refresh` 重读全部。
- 配置编辑：字段 schema 来自 `cli_center::fields(provider)`（`FieldKind::{Text, Number, Cycle, Bool}`），Cycle / Bool 渲染循环 / 开关按钮（`cli_cycle_field` / `cli_toggle_field`），Text / Number 为输入框实体（`cli_sync_draft_from_fields` 保存前同步）；`cli_save_config` 经 `apply_settings`（JSON 走 `set_json_path` 点路径写入并保留键顺序，TOML 走 `lac::set_toml_key` 保留注释）+ `save_config` 0600 原子写入，空串 = 删除该键，枚举值保存时校验；成功提示「需重启该 CLI 后生效」。原始配置 `cli_open_raw_editor` 装 `MultiLineEditor`（`MultilineTarget::CliRawConfig`），`cli_save_raw` 经 `validate_config` 校验后落盘，`cli_discard_raw` 放弃。
- 命令与安装：`cli_run_env(index)` 执行 `env_commands(provider)`（Pi 版本检查 / 环境自检、Codex / Gemini 版本检查 / 查看帮助）写 `output`；`cli_run_install` 两步确认后经 `/bin/sh -c` 执行官方安装命令（300 秒超时）；`cli_run_action` 统一后台执行并回写状态。
- 技能扩展 / 会话 / 日志：`cli_open_ext` / `cli_delete_ext`（两步确认，路径须含 skills / prompts / extensions 组件）；`cli_open_session` 后台 `read_session` 解析三种 JSONL（Pi message / bashExecution、Codex event_msg / response_item、Gemini role + parts）为 `CliTranscriptEntry`（`cli_transcript_text` 映射角色），`cli_delete_session`（两步确认，路径须含 sessions / chats）；`cli_view_log` 读尾部 48 KiB，`cli_clear_logs`（两步确认）清空 `.log` / `.jsonl`；Gemini 无固定日志目录时显示说明。所有两段确认在 `clear_studio_arms` 中复位。
- 目标与命令：`cli_command(provider)` 取同 Provider 机器人自定义命令否则 `default_command`；数据目录经 `agent_dir` 支持 `PI_CODING_AGENT_DIR` / `CODEX_HOME` 改道。

### 5.24 多 Agent 协调内核 P1（`coordination.rs` 与 `coordination.json`）

- 定位：设计稿见 `DESIGN_MULTI_AGENT.md`；P1（v2.14.3）实现「模型提议、代码裁定」的结构化交接层，P2（v2.14.4）在其上落地 Run / Node DAG、独立 Verifier、产物指针与角色分配 UI，P3（v2.14.5–2.14.6）补 Planner 多节点 DAG、冷启动续跑与单节点手动重试，不新增依赖。
- 交接协议：模型在回复末尾输出 `isme-handoff` 围栏 JSON（`HandoffContract`：`to_role` / `to_bot_id` / `goal` / `artifact_paths` / `done_when` / `constraints` / `deps`，围栏体 ≤4000 字符）；`extract_handoff` 负责规则 1（语法 / 类型 / 单块 / 限长），`validate_handoff` 负责规则 2–8（角色有本群有效机器人、指定目标属于本群且不自派、目标非空且不空泛且 ≤1000 字、产物路径位于 `artifacts/<chain_id>/` 内且 ≤2 MiB / 单 run ≤16 MiB、深度与节点上限、无自环 / 祖先环、自动预算闸门）。
- 接线：`advance_auto_dialogue` 先 `resolve_handoff`，结构化交接通过才按 `goal` + `done_when` + `constraints` + `artifact_paths` 构造下游任务并记 `handoff_accepted`；有交接块但校验失败记 `handoff_rejected` 并终止链路，**绝不回退自由文本 `@` 派活**；无交接块才走旧 `@成员名` 回退并记 `non_structured_handoff`。
- 群聊呈现：`strip_handoff_fence` 在 `finish_group_task_reply` 与进度摘要中剥离 `isme-handoff` 围栏；`auto_dialogue::format_progress_line` 将同步详情裁至 `coordination::MAX_DETAIL_CHARS`（120 字），完整提示词与错误只留在 `auto_dialogue.json` / `coordination.json`。
- 持久化：`coordination.json`（v1，≤500 事件，0700 / 0600 经 `config::write_private_json` 原子写），按群保存 `GroupCoordinationConfig`（`enabled` 默认 false、`max_nodes` 1–32 默认 6、`max_depth` 1–8 默认 3、`max_rejects` 0–5 默认 2、`timeout_secs` 30–3600 默认 600、`progress_sync`、`roles`）；缺文件 / 损坏回退默认且不覆盖原文件，删群 / 删机器人同步清理设置与事件。含 18 个单元测试。

### 5.25 多 Agent 协调内核 P2（Run / Node DAG 调度）

- 数据结构：`coordination.json` 新增 `runs: Vec<Run>`（`MAX_RUNS = 32`），每条 `Run` 含 `id` / `group_id` / `topic` / `status` / `stop_reason` / `consecutive_rejects` / `nodes` / `artifact_root`；`Node` 含 `role`（Planner / Worker / Verifier）、`depth`、`deps`、`status`（Pending / Ready / Running / Done / Failed / Rejected / Skipped / Cancelled）、`bot_id`、`goal`、`acceptance`、`constraints`、`artifact_paths`、`linked_group_task_id`、`artifact: Option<ArtifactRef>`、`error`、`result_summary`。
- 调度：`start_run` 按群角色分配创建根节点并记 `run_started` / `node_ready`；群消息与入站 webhook 若本群开启协调模式则走 `start_coordination_run`（与自动对话按群互斥），不再建 `auto_dialogue` 链、不写 `me_queues.json`；200ms 轮询 `tick_coordination` 先 `check_termination`，再把 `ready_nodes` 中 assigned 机器人空闲者经 `group_task::enqueue` 派发并 `mark_dispatched`，`chain_id` 为 run.id、`chain_round` 为 depth；`pump_group_tasks` 接单后只同步一条 `node_claimed`。
- 完成与验收：`finish_group_task_reply` 按 `chain_id` 判定归属，协调任务走 `advance_coordination` → `apply_node_result`。Worker / Planner 无交接块即定 `Done`（由 DAG 依赖推进其他节点）；有交接块必须通过 P1 的 8 条校验才建下游节点，否则 `Rejected` 并创建带错误摘要的 `Ready` 重试节点。Verifier 仅认 `strip_handoff_fence` 后首行 `PASS` / `FAIL <原因>`：PASS 定 `Done` 并清零连续驳回；FAIL 将 `deps` / `parent_id` 上游 Worker 标 `Rejected` 并创建含驳回原因的重试节点，计数 +1。
- 产物与上下文：节点产物目录 `artifacts/<run_id>/<node_id>/`（0700），优先读取 `SUMMARY.md`（≤2 MiB / 单 run ≤16 MiB，FNV-1a 指纹）；`build_node_prompt` 只注入 `run.topic`、上游 `ArtifactRef`（路径 + ≤240 字摘要 + 验收标准）与当前节点目标 / 验收 / 约束，禁止注入群聊全文。
- 终止与清理：`check_termination` 按超时 → 预算 → 连续驳回 → 深度 → 节点上限 → 自然完成优先级判定；`stop_run` 取消未定态节点并返回关联群任务 ID 供 `cancel_coordination_tasks` 取消；删群清除 runs / events，删关键角色机器人终止关联 run（`BotRemoved`）；`sanitize` 保留上限并修正重启后无活跃节点的过期 `Running` 状态。含 13 个新增单元测试（累计 31 个）。

### 5.26 多 Agent 协调内核 P3（Planner 多节点 DAG 与冷启动续跑）

- 多节点计划协议：Planner 节点提示词（`build_node_prompt`）给出 `isme-plan` 围栏 schema 与剩余节点 / 深度上限；模型一次输出 `{"nodes":[...]}`（`PlanContract` / `PlanNodeSpec`：`id` / `role` / `to_bot_id` / `goal` / `done_when` / `constraints` / `artifact_paths` / `deps`），围栏体 ≤8000 字符、单次 ≤16 节点。`extract_plan` 复用统一围栏提取并禁止多块 / 未闭合 / 超长，`strip_handoff_fence` 同时剥离 `isme-handoff` 与 `isme-plan`，群聊与进度行不泄露协议 JSON。
- 确定性计划校验：`validate_plan` 先校验局部 ID 合法与唯一、局部 / 已完成节点依赖引用、Kahn 拓扑无环与逐节点深度，再对每个节点复用 `validate_handoff` 的角色分配、目标归属与禁自派、目标具体度、产物路径与字节限额、预算闸门与节点上限。`create_plan_nodes` 生成真实节点 ID 并把局部 `deps` 映射为真实 ID，按角色候选轮转分配机器人（支持并行分支），无依赖节点直接 `Ready`，其余 `Pending` 由 `promote_ready_nodes` 推进。Planner 计划非法时 `Rejected`、计连续驳回并创建带原因的重写重试节点，新增 `plan_accepted` / `plan_rejected` 事件；无 `isme-plan` 时继续兼容 `isme-handoff` 与无围栏完成，非 Planner 节点输出的 `isme-plan` 被忽略。
- 冷启动续跑：`LightAgent::new` 在 `tick_coordination` 前调用 `coordination::resume_on_startup`，对每条活跃 run 对账 `group_tasks.json` 与 `me_queues.json`：已 `Done` 节点与 `artifacts/<run_id>/<node_id>/` 产物完整保留；过期的 `Running` 节点退回 `Ready`、清空 `linked_group_task_id`、保留 `attempts`，关联旧群任务标 `Cancelled` 并释放「我」队列项；已关闭协调群的残留 run 按 `UserStopped` 终止；依赖满足的 `Pending` 节点提升 `Ready`，并记录 `run_resumed` 事件（≤120 字进度行同步）。首次 200ms 轮询即从就绪节点续派，不重跑已完成的 Planner / 上游节点。含 9 个新增单元测试（累计 40 个）。

### 5.27 多 Agent 协调内核 P3（单节点手动重试）

- 内核：`coordination::retry_node`（v2.14.6）按 `ManualRetryRequest` 对单个终态节点做原地重试，保证不重跑其它节点与任何已 `Done` 的依赖。前置校验：run 存在、群协调已开启、同群无其它活跃 run、节点已定态（非 Pending / Ready / Running）、所有 `deps` 均为 `Done`、原执行机器人仍在本群或存在同角色候选（否则回退按角色选人）。
- 状态与副作用：目标节点退回 `Ready`、清空 `linked_group_task_id` / `error` / `artifact` / `result_summary` / 起止时间并保留 `attempts` 与 DAG 边；删除该节点目录的旧 `SUMMARY.md`，避免重试完成时 `read_artifact_summary` 误读旧产物；若关联过期群任务仍排队则标 `Cancelled` 并释放「我」队列项；若原 run 已结束则重开为 `Running`、清零 `stop_reason` / `finished_at` / `consecutive_rejects` 并刷新 `created_at` 超时窗口；写 `node_manual_retry` 事件（≤120 字进度行同步）。目标节点完成后只由 `promote_ready_nodes` 提升依赖满足的 `Pending` 节点，已 `Cancelled` 的下游需再次手动重试。
- 界面：`render_coordination_strip` 显示最近一条 run（含已结束运行）的节点胶囊与状态标签，为每个终态节点渲染「重试」按钮；点击走 `retry_coordination_node`，立即持久化并触发 `tick_coordination` 派发；校验失败以 `config_warning` 提示且绝不改动 DAG。新增 6 个单元测试（累计 46 个），`EN_TABLE` 1461 条。

### 5.28 QuestUI 设计系统改造（`DESIGN.md`）

- 令牌模块：新增 `src/questui.rs`，集中定义 `DESIGN.md` 色板（#CA8A04 主金、#DAA520 亮边、#B8780A 深金、#991B1B 绛红、#581C87 皇家紫、#1A0F0A / #2C1A10 / #3D2517 深棕层叠、#F5E6D3 羊皮纸、#BFA98A 次文字、#22C55E 成功、#F87171 错误文字）、8px 间距刻度 `[4,8,16,24,32,48,64]`、棱角圆角 `[2,4,6,8,9999]` 与字号刻度 `[40,32,24,20,16,18,16,14,12,14]`。
- 字体与辉光：标题 / 标签 Cinzel、正文 Spectral、代码 Fira Code；启动时按本机字体文件检测，缺失则回退 Songti SC（衬线中文 + 衬线拉丁）与 Menlo（等宽）；根节点统一套用正文字体，品牌徽记与雕琢标题用 `questui::headline`。投影全改为 #CA8A04 彩色辉光 `button_shadow` / `card_shadow` / `elevated_shadow` / `modal_shadow` / `active_glow`，主按钮与品牌徽记用 `gold_gradient`（#DAA520 → #B8780A），重要头部加 2px 鎏金顶边。
- 三主题映射：默认 `Rainbow` = 黄金王国（规范色）；`Warp` = 秘境紫金（皇家紫强调 + 鎏金饰边）；`Dawn` = 晨曦堡（深棕鎏金 + Okabe-Ito 蓝 / 朱红状态色，保留色盲友好）；三套窗口外观统一 `WindowAppearance::Dark`，静态装饰与 `TokenKind::color` 同步改为 QuestUI 色系，主题副标题与 `EN_TABLE` 三条目同步更新。
- 组件圆角：全应用按 DESIGN.md 降为棱角圆角（`rounded_lg` 16px → `rounded_lg` 8px 面板，`rounded_xl` 12px → `rounded_md` 6px 弹层，`rounded_lg` 8px → `rounded_sm` 4px 按钮/卡片/输入）；`status_pill` 改 2px 芯片 11px 雕琢字，按钮族按 Primary / Secondary / Ghost / Destructive 四变体重做。新增 `test_questui_design_system` 4 项自检（累计 682 项）；124 单测 + 1 忽略、clippy `-D warnings`、隔离启动截图冒烟均通过。

## 6. 关键不变量（修改代码前必读）

> 编号供引用（评审、提交说明、其它文档），修改代码前逐条核对相关项。编码规范与版本号规则见 `AGENTS.md` 的 0.2 / 0.3，此处不重复；各条所引功能细节以对应章节为准。

### 6.1 状态、机器人与运行

1. **按机器人下标的数组必须同步**：`bots`、`statuses`、`histories`、`active`、`preparing`、`distill` 始终等长同下标（`create_bot` push，`delete_selected_bot` 同下标 remove）；`chat_skill_off` 与 `bots` 同步；`create_statuses` 与 `Provider::ALL`（4）一一对应；删除机器人按同下标移除并清理滚动句柄、草稿、附件、`workspace_override` 等按 id 状态；删除群聊不移除任何机器人下标。
2. **`BotConfig.id` 是对话与按 id 状态的外键，必须稳定**：仅 `normalize` 为空 / 重复 id 补全；`commit_settings` 沿用既有 id；`restore_defaults` 保留 `id` / `provider` / `group_id`；任何路径不得为已有机器人生成新 id。
3. **空列表合法且默认**：依赖 `bots[selected]` 的入口先判空或 `.get()`（`submit_prompt`、`request_clear_history`、`confirm_distill`、`clear_without_skill`、`enter_settings`、`commit_settings`、`delete_*`、`select_bot`、`reset_workspace_for_selected` 等）；`View::Studio`、`View::Global` 不要求已有机器人。
4. **机器人只能由 `create_bot` 产生**：`normalize`、迁移与初始化路径不得凭空补条目。
5. **按机器人互斥且彼此独立**：`bot_running(i)` 查 `active[i]`，`bot_busy(i)` 查 `active[i]` / `preparing[i]` / `distill[i]`，`group_busy(g)` 查组内全部成员；每个机器人只能通过自己的槽位运行 / 停止 / 精炼 / 清空，其它机器人运行时不得阻塞当前机器人的输入、发送、切换工作区或删除空闲机器人；事件按 `bot_index` / `bot_id` 写回所属机器人，切换只切换显示该机器人的对话、草稿与滚动位置；`ActiveRun` / `DistillJob` / `BossReportJob` 的 `Drop` 必须调用 `kill_now()`，被丢弃的 `PreparingRun` 其启动结果也必须丢弃（`RunControl` drop 杀进程）；`clear_choice` 为等待用户的 UI 状态，切换机器人 / 视图 / 提交 / 删除时复位。
6. **删除是两步确认**：机器人 `delete_armed: Option<usize>`；Skill `skill_delete_armed: Option<String>`（按 id）；群聊 / 报告 / 报告候选 / 记忆 / 检查点 / 队列项 / 定时 / 模板同模式；切换操作、进入 / 离开页面、精炼保存新 Skill 等都会复位。
7. **创建、删除、保存设置、对话与 Skill 立即落盘**；落盘失败不回滚内存，只报告错误（`config_warning`、`composer_error`、`settings_error`、`skills_error` 等）。
8. **角色、系统提示词与 Skill 绑定按机器人独立**：`role` / `system_prompt` / `skill_ids` 不得跨机器人共享或覆盖；`skill_ids == None` 跟随全局已启用，`Some(list)` 仅绑定列表内（空数组 = 不绑定），`normalize` trim `role`、清洗 `skill_ids`（trim / 去空 / 去重 / 上限 `BOT_MAX_BOUND_SKILLS = 256`）；`role` + `system_prompt` 必须经 `config::compose_persona_prompt` 合成，支持系统提示词的 CLI（Pi / Custom）走参数，其余把角色 / 提示词 / Skill 前缀前置到任务文本并以 `---` 分隔；设置页修改先落 `draft`，保存才写 `bots.json`。

### 6.2 对话、Skill 与记忆

9. **每次任务均为独立会话，只发送本轮最新任务**：不在应用侧拼接历史，不传任何会话延续参数（Pi / Lac 固定 `--no-session`，其余不传 `--session-id` / `--continue` / `--resume`）；`BotConfig` 无 `continue_session` / `session_id`（旧键读取忽略、保存后消失）；`launch_run` 只传本轮 `prompt`（加角色、提示词与 Skill 前缀），`histories.json` 仅用于展示与精炼。
10. **不恢复「思考过程」面板与 `thinking.json`**：`StreamItem` 只有 `Text` / `Rollback` / `Log`，不得重新引入思考 / 活动 / 阶段事件或右侧面板；stderr 诊断行归错误日志；`BotConfig.thinking` 与 `--thinking` 仅是推理强度参数。
11. **精炼安全边界不可放宽**：`build_distill_invocation` 保持一次性、无会话、无角色 / 系统提示词、`skill_ids = None`、无工具 / 只读且不审批，提示词不得注入任何 Skill；`local_distill` 必须纯函数、不调外部进程；输出受 `DISTILL_MAX_NAME_CHARS` / `DISTILL_MAX_DESC_CHARS` / `DISTILL_MAX_CONTENT_CHARS`（20 / 60 / 800）硬截断，调整上限、章节或提示词须同步 selftest、单测与文档。
12. **清空与取消语义**：`request_clear_history` 只打开选择卡；只有 `clear_without_skill` 与 `finalize_skill` 清空该机器人历史并写盘（并复位其 `chat_skill_off`）；取消 / 失败不得清空或改写历史；精炼开始前不得提前清空 `histories.json`。
13. **Skill 注入只影响克隆参数与当轮提示词**：不写回 `self.bots` / `bots.json`；只注入「已启用 ∧ 机器人绑定 ∧ 本对话选中」（`instruction_block_for` + `skill_bound_for`），不得恢复「全部已启用都注入」；新 Skill 默认 `enabled = false`；`sanitize_skill` 去空字符并截断到 40 / 240 / 20,000。
14. **Skill 缓存与导入安全**：缓存只清理带 `.isme-skill` 标记且不在保留集合的目录，绝不删用户自建目录；缓存写入失败不阻止 `skills.json` 保存但须警告；导入只接受 `.md` 普通文件且非空，同名更新而非重复，`refined_by = "import"`（`load_skills` 仅保留 `cli` / `import`，其余归一 `local`）。
15. **思维沉淀只追加不覆盖且读侧只读安全**：每轮普通任务结束（完成 / 失败 / 取消 / 通道关闭）必须由 `write_memory_record` 写入 `~/.isme/memory/<机器人文件夹>/<yyyyMMdd>/<机器人文件夹>_<创建时间>.md`（`create_new` + 0600、目录 0700、同秒 `-2…-99`，绝不覆盖；`MemoryRun` 在注入人设 / Skill 前克隆，记录 `effective_task` 与生效 Skill）；写入失败只 `append_warning`；读侧 `sanitize_rel` 拒绝绝对路径 / `..` / 隐藏段 / 反斜杠 / 控制字符，仅 `.md`、≤512 KiB，跳过隐藏项与符号链接；删除仅 `.md` 普通文件，合并中不得删除；合并须同名普通机器人（`memory_folder_bot`）、当前文件夹勾选 ≥2 份、总输入 ≤ `MAX_MERGE_INPUT_BYTES = 160 KiB`，`write_merged` 写回同文件夹且不删来源，取消 / 失败 / 非零退出 / 空输出不写文件。细节见 5.15。
16. **对话喂给 AI 的记忆显式勾选、仅内存、只读安全**：`chat_memory_on` / `chat_memory_checked` 以 `bot.id` 为键，切换机器人互不影响、清空对话不复位、删除机器人清理、不写 `bots.json`；仅开关打开且勾选 ≥1 份时经 `memory::build_chat_memory_block` 前置到本轮任务（单份 >512 KiB 或合计 > `MAX_CHAT_MEMORY_BYTES = 160 KiB` 必须报错并阻止启动，不得截断后发送）；注入块带「思维沉淀参考」标题、逐份相对路径与动态围栏；删除记忆文件时从所有勾选集移除；不得改写 `bots.json` 或自动修改 / 合并记忆文件。
17. **记忆合并提示词与附加 Skill 存设置并按模式生效**：`merge_lossless_prompt` / `merge_compact_prompt` / `merge_lossless_skills` / `merge_compact_skills` 存 `global.json`（`GLOBAL_VERSION = 5`），`sanitize_global` trim 提示词并用 `sanitize_skill_ids` 清洗（≤256）；`start_memory_merge` 按模式取提示词（非空替代内置 `mode.instruction()`，空回退内置），并按模式以 `{block}\n\n---\n\n{prompt}` 前置只注入已启用的附加 Skill；不得写回 `bots.json`，不得注入未启用 Skill。

### 6.3 配置与群聊

18. **设置只作用于克隆，不写回 `bots.json`**：`runner::effective_bot` 仅本机且 `cwd` 为空时套用 `global.default_cwd`（远程保留自身目录），`env` 经 `merge_env(global_env, bot_env)` 且**机器人同名优先**；`bot_root` 决定项目根；显式 `cwd` 绝不被覆盖，`BotConfig::default_for` 的 `cwd` 为空，`commit_settings` 不得补成 `~`；`global.json` 读取失败 / 损坏回退默认且不覆盖原文件；保存前必须 `runner::validate_global`（默认目录存在且为文件夹、`global_env` 合法），失败不得改内存或磁盘；合并提示词与附加 Skill 存 `global.json`（v5），合并时只注入仍启用者。
19. **不恢复「完成后通知（自我对话）」与出站 webhook**：不得恢复 `NotifyRule` / `notify_rules` / 通知话术 / 触发或停止关键词 / 通知队列 / `TaskSource::Notify` / `chain_used` / `exclude_bot_id` / `prepare_forwarded_message` / `MeRole.webhook_enabled` / `webhook_url` / `webhook::send_*`；机器人回复不自动以「我」转发，只有用户输入与入站 webhook 经 `dispatch_group_message_as_me` 写入群聊并进入执行队列；「我」的入站 webhook（`inbound_enabled` / `inbound_token`）与 `me_queues.json` 必须保留；旧 `bots.json` 的 `notify_rules` / `webhook_*`、`tasks.json` 的 `source: "notify"` 记录（`load_tasks` 解析前过滤，避免整文件回退）、`group_tasks.json` / `me_queues.json` 的 `chain_used` 读取时忽略或过滤（注意：`auto_dialogue.json` 与 `GroupTask.exclude_bot_id` 是 v2.14.2 新增的按群显式开启的有界自动对话，与已移除的 `NotifyRule` 通知链完全隔离，见不变量 59）。
20. **群聊名称唯一且只对应一个文件**：`validate_group_name` 拒绝空名 / 超长（>40）/ 点号首尾 / 路径分隔 / 控制字符并做大小写不敏感去重；`group_chat_path` 只拼 `<name>.md`，禁止路径穿越。
21. **群聊绝不生成伪机器人**：`create_group` 只建 `Group` 与 md / 群记忆，`normalize` 只去重组名并清理失效 `group_id`；`Provider` 只有 `Provider::ALL` 的 4 种 CLI，另有 `Custom` 兼容层与 `Legacy` 降级占位，禁止再引入 `Leader` 变体或「只记录对话」分支；读取旧配置时 `deserialize_bots_skip_leader` 跳过 `provider: "leader"` 条目。
22. **删除群聊连带清理记录但保留成员机器人**：两步确认、`group_busy` 时拒绝；先删 `~/.isme/chat/<群名>.md` 再移除 `groups` 并把组内机器人 `group_id` 清空；文件删除失败只记 `config_warning` 不阻止配置一致。
23. **群聊消息只走应用内抢单派活**：`View::GroupChat` 下 `submit_prompt` 只调 `submit_group_message`；`pump_group_tasks` 只为同群 `!bot_busy` 成员派发，广播用 `group_claim_cursor` 轮转公平，`@机器人名` 经 `parse_mention` 定向，每条消息只由一个空闲成员领取，全员忙保持 `Queued`；`TaskSource::Group` 同受预算闸门；`finish_group_task_reply` 回复「执行完毕 · 完整结果」（保留换行 / Markdown，≤ `MAX_CHAT_ENTRY_CHARS = 20_000`）；删机器人 / 删群清理关联任务；重启后无活跃 task 的 `Claimed` 重置为 `Queued`，禁止各机器人竞标。细节见 5.13。
24. **已有机器人的群聊归属调整必须经校验**：设置页「所属群聊」经 `choose_settings_group` 只写 `draft.group_id`，`commit_settings` 经 `config::reassign_bot_group` 校验目标存在后落盘；空目标 = 移回「不加入群聊」，未知 id 拒绝且不改现有归属；`restore_defaults` 保留当前 `group_id`；侧栏归类、群聊记录与派活一律动态读 `bot.group_id`。
25. **群聊 w/r 状态与「我」执行队列保证消息最终被执行**：`group_status_counts` 每 200ms 经 `group_task::group_bot_counts` 单遍刷新；群聊输入与 `handle_inbound_webhook` 的「我」消息统一经 `enqueue_me_message` 入 `me_queues.json`（按 `me_role_id` 隔离、上限 `ME_QUEUE_LIMIT = 1000`、FIFO，满额拒绝），`pump_me_queues` 仅在群内有就绪机器人时派发到 `group_tasks.json`，失败 / 任务消失则退回并 5–60 秒退避；弹窗可逐条两步删除（已派发项同时取消关联 `Queued` 群任务），删群清空该群队列。细节见 5.13。
26. **群聊思维沉淀按机器人独立计数周期读取并归零重计**：派发前 `memory_reads.should_read` 仅在从未读取（`last_read_at == 0`）、`rounds >= memory_rounds` 或 `now - last_read_at >= memory_interval_secs` 时读取 `~/.isme/memory/<群名>/<群名>.md` 并注入 `recent_context_block`；派发成功（`launch_run` Ok）后 `mark_read` 归零该机器人在本群 `rounds` 并记 `last_read_at`，`append_group_memory` 每轮 `note_round` 加一；状态存 `memory_reads.json`（删群 `remove_group`、删机器人 `remove_bot`）；阈值按群配置（`Group.memory_rounds` 默认 15、`memory_interval_secs` 默认 3600 秒，群聊管理弹窗调整落盘 `bots.json`）；不得恢复「每轮读盘」或「全局统一缓存」；沉淀文件仍每轮完整追加、只增不减。
27. **群聊页实时刷新，自动跟随最新消息但尊重用户滚动**：复用 `GROUP_STATUS_POLL_MS = 200`；`poll_group_chat_freshness` 先比对文件指纹 `(mtime 纳秒, 字节数)`，未变化不读盘；`group_chat_follow == true` 且 `max_offset.y > 1px` 且离底 > `GROUP_CHAT_BOTTOM_TOLERANCE = 2px`（用户上滚）时置 `false`、`cx.notify()` 并显示 `group-chat-jump-bottom`；仅 `follow == true` 且内容变化才重新解析、`scroll_to_bottom()` 并 `cx.notify()`（置 `group_chat_scroll_pending = true`，下次轮询确认贴底后清除）；`follow == false` 时仍刷新内容但保持滚动位置；点箭头经 `jump_group_chat_to_bottom` 置 `follow = true` 并滚底；`open_group_chat` 重新进入重置为 `true`；不得恢复「任何情况都拉回底部」。
28. **群聊入口不隐藏机器人，群聊条目与折叠窄条按主题与过滤规则渲染**：侧栏群聊标题（`group-header-{group_id}` / `group-chat-open-{group_id}`）单击直接 `open_group_chat`，不得恢复展开 / 收起或 `expanded_group` 隐藏逻辑；群内机器人（`bot.group_id == group.id`）不列于侧栏，只在群聊页成员条（`group-member-{index}`）与 `group-chat-manage` 弹窗（可 `group-manage-bot-settings-{bot_id}` 打开设置、`group-manage-bot-remove-{bot_id}` 移出、`group-manage-add-bot` 新增，并显示 `memory_reads` 累计轮数与上次读取）展示；折叠窄条 `render_sidebar_rail` 先按 `self.groups` 顺序渲染 `group-mini-<id>`（群名首字、当前打开用 `accent` / `accent_soft` 高亮、群内 `r > 0` 时琥珀点），再渲染 `rail_ungrouped_bots` 过滤出的未入群机器人（群内机器人不得出现），底部保留「＋」`new-bot-mini` 与 `new-group-mini`「群」；展开侧栏「未加入群聊」分组必须用同一过滤。
29. **单聊与群聊输入共用附件管线**：`TextInput` 的 `on_paste` 在剪贴板含图片或 `ExternalPaths` 时交宿主 `handle_composer_paste`，不得把文件路径当纯文本插入；图片按 `ImageFormat::extension()` 存 `config::attachments_dir()`（`~/.isme/attachments`，`ISME_ATTACHMENT_DIR` 可覆盖，0700 / 0600，`pasted-YYYYMMDDHHMMSS.<ext>` 冲突追加序号）；`validate_and_add_composer_attachments` 校验普通文件、≤64 MB、去重、≤10；附件键单聊为 bot id、群聊为 `group:<id>`，群聊输入区必须有 `group-composer-attach`；发送经 `build_chat_prompt_with_attachments` 把绝对路径追加到提示词，纯附件无文字亦可发送，发送成功 / 删机器人 / 删群时清理；SSH 远程目标（或群内全为远程）拒绝并提示。
30. **附件提示按挂载数量实时统计且为 0 不显示**：`attachment_notice_count(composer_attachment_notice, attachments.len())` 渲染时取实时数量（不读历史 added）；开关在移除最后一个附件时立即关闭，200ms 轮询 `poll_composer_attachment_notice` 兜底清零；仅在附件校验成功且 added > 0 时置位，失败或被拒绝时复位。

### 6.4 工作台、调度与用量

31. **六模块合并为可返回对话的工作台窗口（lac 与其他 CLI 平级）**：侧栏唯一入口 `open-studio`（折叠栏 `open-studio-mini` 标题「台」），`View::Studio` 内 `StudioTab` 六标签（Skills / Boss / Tasks / CliUpdates / Memory / Cli）共用 `render_studio` 头部；CLI 控制标签头部 `render_cli_provider_row` 以 `CLI_CONTROL_TARGETS` 平列 Pi / Codex / Gemini / Lac 四个控制目标（无「子控制」中间层），`cli_select_provider` / `enter_cli_target` 按当前目标调用 `cli_enter` 或 `lac_enter`，顶部刷新与摘要按 `self.cli.provider == Provider::Lac` 分派，`toggle_studio_tab` / `open_studio` 接受 `window`；`render_*` 只负责各自内容区；不存在独立 `View::Memory` / `View::Tasks` / `View::CliUpdates`、`render_*_nav` 或 `open-*-mini` 旧入口；「可更新」角标、全局设置「查看 CLI 更新」与设置页返回均进入对应标签；`View::Studio` 直接渲染 `render_studio`，不叠加聊天页或底部把手；`return_to_chat` 切回 `View::Chat`，`open_studio` 回到上次标签（仅内存，不写配置）。
32. **展示自我必须与其它配置隔离且报告写入安全**：模块机器人只存 `boss.json`（`BOSS_VERSION = 1`），不进 `bots.json` / `self.bots` / `histories` / 群聊；`sanitize_boss` 清空 `group_id` 并归一 `skill_ids`；生成报告直接使用勾选的 `~/.isme/memory` 原文与所选日期群聊对话（不合并 / 写回，无材料拒绝），160 KiB 预算，经 `build_distill_invocation` 只读运行只取 stdout；报告写 `report::boss_report_dir()`，名称经 `normalize_report_name` / `unique_report_name` / `is_valid_report_name` 校验，目录 0700 / 文件 0600，重名追加数字不覆盖；取消 / 失败 / 非零退出 / 空输出不写；不写 `histories.json` / `bots.json` / 思维沉淀；`BossReportJob` 的 `Drop` 调 `kill_now()`。细节见 5.16。
33. **工作台布局、报告双栏与滚动边界**：工作台标签内容区根部只能 `flex_1` + `min_h_0`，**禁止 `h_full`**（`h_full` 仅限 `app-root` 直接子项）；无固定底栏滚动页底部 `pb(PAGE_SCROLL_BOTTOM_PAD = 64)`，有固定底栏保留 20px。报告历史与预览双栏共用 `boss_preview_pane_height(viewport_h, has_status) = clamp(viewport_h - (280 + 64 + 12 + (has_status ? 52 : 0)), 220, 620)`，渲染行 `flex_shrink_0`。滚轮边界必须用 `boss_preview_last_offset_y` / `boss_report_list_last_offset_y` 记录的上一事件真实偏移判断（禁止 `offset - delta` 反推，GPUI 会 clamp），到边 / 无溢出放行外层，`set_offset(point(0, 0))` 归零须同步清零；左栏不得无条件 `stop_propagation`。细节见 5.16、7.2。
34. **任务队列必须持久化且重启可恢复**：手动、定时与命令行任务统一经 `tasks::enqueue` 写入 `tasks.json`（`TASKS_VERSION = 1`，`MAX_TASKS = 500`，`MAX_PROMPT_CHARS = 12_000`，`MAX_RETRIES = 3`），状态仅 `queued / running / done / failed / cancelled`；`tasks::sanitize` 把中断的 `Running` 恢复为 `Queued` 并清空 `started_at` / `error`，超额时保留全部排队任务再按创建时间裁剪终态；新配置沿用 `config::write_private_json`（0700 / 0600 原子写），损坏回退默认且不覆盖原文件；`ActiveRun` / `PreparingRun` 必须携带 `task_id`，任何结束路径都调用 `tasks::finish_by_id`；删机器人移除其全部任务记录（不限状态）及关联群任务 / 定时引用；删群聊只取消该群待接单群任务。
35. **定时触发必须幂等且改配置即落盘**：`schedules.json`（`SCHEDULES_VERSION = 2`，模板与定时各 ≤100）；新建先 `arm_schedule` 设 `last_fired` 再从下一周期触发；`is_due` 同时检查 `enabled` / `last_fired != 0` / `now >= last_fired` / `minute_key` 不同；cron 仅支持五段（分 时 日 月 周）与 `every:N`（1–43200），`validate_cron` 与 `field_matches` 对 `*` `/` `-` `,` 处理一致；到期先 `mark_fired` + `persist_schedules` 再 `dispatch_schedule`；占位符仅 `{date}` / `{yesterday}` / `{time}` / `{bot}`，结果受 `MAX_PROMPT_CHARS` 裁剪。
36. **cron 错过补偿必须幂等且有界**：`Schedule.catch_up` 只接受 `skip` / `once` / `all`（默认 `skip`）；`catch_up_schedules` 只对 `enabled`、`last_fired != 0`、非 `every:` 的 cron，回看 ≤ `MAX_CATCH_UP_WINDOW_SECS = 7 天`、每条 ≤ `MAX_CATCH_UP_RUNS = 5`（`skip` 不补、`once` 补最近 1 次），用错过的 `fired_at` 渲染占位符；补跑后 `mark_fired` + `persist_schedules`，与 `due_schedules` 共享分钟去重；不得补跑 `every:N`。
37. **检查点必须受预算约束且回滚安全**：本机 `launch_run` 后台 `checkpoint::capture`（≤200 文件 / 4 MiB / 单文件 256 KiB，跳过隐藏目录与 `SKIP_DIRS`，仅文本普通文件，只读 Git 状态；远程跳过）；目录为 `ISME_CHECKPOINT_DIR` 或配置目录 `checkpoint/<id>/files`（0700 / 0600）；`safe_rel` 拒绝绝对路径 / `..` / 隐藏段 / 反斜杠 / 控制字符；`rollback` 仅恢复 `checkpoint.files` 已备份内容（哈希未变跳过），绝不删新增文件、不跟随符号链接、不改写 Git 历史；回滚 / 删除两步确认。
38. **自定义 CLI 兼容层与单实例 IPC 必须轻量安全**：创建页无自定义 CLI 表单；既有 `Provider::Custom(String)` 经 `custom_clis.json`（`CUSTOM_CLIS_VERSION = 1`，≤30 条）读取，参数按数组传 `Command`、不经 shell，`validate_spec` 拒绝空名称 / 空命令 / 控制字符，能力标志只影响字段显隐与模板展开；4 种内置 CLI 参数映射与行为不得改变；旧配置已移除 provider 统一降级 `Provider::Legacy`。IPC 仅监听配置目录 `isme.sock`（0600）Unix socket，单行 ≤256 KiB，经 GPU 线程 `handle_ipc_request` 回同一 `tasks.json`；无 GUI 明确报错，不启动第二个 GUI、不直接执行 CLI；`--selftest` / `--help` 等不得触碰真实配置或消耗额度。
39. **CLI 更新监控只查询版本、点击才升级且不展示命令**：启动仅当 `auto_cli_update_check`（默认 true）时后台检查已用本地 CLI（排除 `Custom` / `Legacy` / 远程）；`VersionSource` 无可靠来源时必须 `None` 且永不标可更新；只有点「更新」才 `run_upgrade` 并重检，自动检查绝不静默升级；`render_cli_updates` 只呈现版本结果、自动检查开关与「更新」按钮，不展示命令与输出（`CliUpdateJob` 无 `success` / `output`，`UpgradeResult` 仅 `success`）。细节见 5.18。
40. **token 消耗只记本地账本、按大窗口分色、只留 30 天**：`usage.json`（`USAGE_VERSION = 2`）只存按本地日期与 `bot.id` 聚合的 token / runs（无提示词、正文或命令），另记 `internal_*` 与 `Calibration`；真实 usage 优先，缺失才估算并标「估算」，真实样本覆盖标记；`KEEP_DAYS = POPUP_DAYS = 30`，`prune` 在 `load` / `record` / `save` 与打开弹窗时调用，启动发现过期即写回清空；近 30 天方块必须白（无消耗）/ 灰 / 绿 / 黄 / 红递增，按窗口最大值相对分档；弹窗默认全部、可切单机器人、点方块看当日明细，为内存态遮罩（点遮罩或「×」关闭，不写配置）。
41. **内部消耗、校准与费用闭环**：内部任务（凝练精华、记忆合并）经 `UsageFile::record_internal` 单独累加且计入 `grand_total` / `recent_days` / `bot_daily_totals` 与 `budget::today_total`；`Calibration::push` 以指数衰减学习真实 / 基线比值（`samples >= 3` 且 `0.25..=3.0` 生效），`estimate_prompt_calibrated` 与 `estimate_tokens_calibrated` 共用 `calibration_ratio`，样本不足回退 1.0；`global.json`（v5）存 `input_price_per_million` / `output_price_per_million` / `daily_cost_budget`，`sanitize_global_in_place` 拒绝负数 / NaN / 超大值，单价 0 时费用 0；`check_auto_cost_budget` 与 token 闸门一样只拦自动触发（定时 / 队列），人工请求不受阻断。
42. **省 Token 策略默认关闭、事前控制且不改既有行为**：默认全关；精简上下文只改注入内容（`budget::skill_manifest_block` / `memory::build_chat_memory_excerpt_block`，前 `MEMORY_EXCERPT_CHARS = 1_200` 字符），不改 `skills.json` 或记忆文件；预算预估复用 `usage::estimate_tokens` / `tokens_from_chars`，仅自动触发（定时 / 队列）经 `check_auto_budget`，超预算定时任务标 `cancelled` 并记录原因（不得 `failed` / 自动重试），人工请求不阻断且无单请求输入上限，不持久化 `provider_overheads`；去重仅在 `submit_prompt` 5 秒窗口、同机器人同任务同目录且 `launch_run` 成功后记录（有界 32 条）；内部任务经 `internal_bot_for`；成本档位只填 `thinking` / `max_turns`。细节见 5.20。
43. **单任务超时必须区分原因并回收整个进程组**：`timeout_secs` 默认 0、`normalize` 夹取 `MAX_BOT_TIMEOUT_SECS = 86_400`；本机与远程调用都传入 `Invocation`；`spawn_run` 在 >0 时按 200ms 步长检查 `RunControl.exited` 与截止时间，超时 `kill_for_timeout()` 立即 `SIGKILL(-pid)` 并置 `stop_reason = 2`；`Finished.timed_out = (reason == 2)`，UI 记 `Failed`（非 `Cancelled`）、显示「超时（N 秒）· …」并允许队列重试；用户停止为 `reason == 1`，不得混淆。
44. **配置备份与迁移必须先校验后写入**：`.ismebak` 为 `ISMEBAK1\n` + JSON manifest + 顺序文件内容，单条目 ≤32 MiB / 总 ≤512 MiB / ≤20,000 条；`validate_rel` 只允许顶层 `.json` 与 `skill` / `chat` / `memory` / `report` / `checkpoint` 子目录，拒绝绝对路径、`..`、反斜杠、控制字符；`export_backup` 仅导出配置与数据（按 `BackupOptions` 选目录，不含密钥或日志）；`import_backup` 先流式校验全部条目大小与 FNV-1a 哈希，再为现有顶层 JSON 建 `backup/<时间戳>/` 快照（0700 / 0600），最后原子覆盖；导入需界面二次确认，损坏包不得部分写入。

### 6.5 UI、性能与工程约束

45. **状态胶囊必须使用 `StatusTone` 语义**：Ready = accent，Busy = amber / amber_ink，Error = danger；一律经 `status_pill` 渲染，不得直接传颜色。
46. **主题与视觉语言（QuestUI / DESIGN.md）**：所有颜色与尺度经 `questui` 令牌与 `pal()`；新增 token 必须同时更新三套调色板（`DAWN_PALETTE` / `WARP_PALETTE` / `RAINBOW_PALETTE`），禁止硬编码 `rgb(0x…)`；切主题经 `set_theme_global` 并调 `input::set_theme_colors`；默认 `Theme::Rainbow`（黄金王国，规范 #1A0F0A / #2C1A10 / #3D2517 / #CA8A04 / #991B1B / #581C87 / #F5E6D3）；根节点用 QuestUI 衬线字体（Cinzel / Spectral，本机未装回退 Songti SC），代码区等宽（Fira Code → Menlo）；圆角严格 2px 芯片 `rounded_xs` / 4px 按钮卡片输入 `rounded_sm` / 6px 弹层 `rounded_md` / 8px 面板 `rounded_lg`，投影统一 `#CA8A04` 鎏金辉光 `questui::*_shadow`，重要头部加 2px 鎏金顶边，主按钮 / 品牌用 `accent_gradient`（鎏金渐变），分隔线优先 `line_soft`；Dawn 晨曦堡色盲友好（Okabe-Ito 蓝强调 / 朱红危险 / 蓝成功态，禁红绿区分，仅用 `dawn_horizon` 六段）；Warp 秘境紫金 / Rainbow 黄金王国禁定时器与常驻动画（仅 `warp_starfield` 金紫星轨、`rainbow_ribbon` 七段宝石柔色与固定柔光斑）；`TokenKind::color(theme)` 三套同步；新增界面沿用同一语言。
47. **机器人头像即设置入口，删除只在设置页**：展开侧栏 `bot-settings-{index}`（点击必须 `cx.stop_propagation()`，避免同时触发卡片 `select_bot`）、折叠栏 `bot-mini`、聊天页 `chat-bot-settings` 均调用 `open_settings_for(index, …)`（先 `select_bot` 再 `enter_settings`），头像右下角叠「设」徽标；侧栏不提供独立设置 / 删除按钮，普通机器人删除入口只在设置页底部 `delete-bot`（群聊删除不删机器人）。
48. **群聊框三档与选中群聊底色必须跟随主题**：`group-box-compact` / `group-box-standard` / `group-box-relaxed` 经 `choose_group_box_size` 归一（`config::normalize_group_box_size`）后写 `ui.json` 并立即生效（失败回滚）；侧栏群聊条目内边距、字号、＋ / 删除按钮尺寸统一取自 `group_box_metrics`，不得硬编码档位；选中群聊底色用 `pal().accent_soft` 并配 `pal().accent` 描边，不得用纯白 `pal().surface`。
49. **工作区扫描不得阻塞 UI 线程**：基线捕获与 `spawn_run` 一起 `background_spawn`；`project::refresh` 后台执行并用 `workspace_generation` 防过期结果覆盖；远程机器人绝不调用本地 `project::capture` / `scan`；遵守 `MAX_SCAN_ENTRIES = 12_000` / `MAX_SCAN_DURATION = 250ms` / `HOME_IGNORE_DIRS` / `MAX_TREE_NODES = 2500`（无深度上限）。
50. **目录树行元素 ID 必须含唯一路径**：`tree-row:{path}:{is_dir}`；双击判定依赖 `last_tree_click`，不得改回只依赖原生 click count（GPUI 单击重绘会重置）。
51. **启动子进程前必须清洗注入环境**：`strip_injected_env` 移除 `CODEBUDDY_*` 与值含 `sandbox-center-runtime-kit` 的 `NODE_OPTIONS` / `BASH_ENV` / `PYTHONPATH` / `PYTHONSTARTUP` / `NODE_PATH`，并过滤 PATH 中该类目录；用户 env 与自设 `NO_COLOR` 优先。
52. **SSH 远程校验与转义**：远程跳过本地 cwd 存在性与本地 CLI 解析，但必须过 `validate_remote`（主机 ≤255 字符、无空白 / 控制字符、不以 `-` 开头；端口 1–65535；私钥可展开 `~` 且无控制字符；额外参数可切分；远程 cwd 与命令非空且无控制字符）；`remote_command_line` 生成并整体单引号转义（`~/` 保留给远程 shell 展开）；本地项目面板不扫描；`detect_bot` 对远程固定返回 `found: true, detail: "SSH · {host}"`。
53. **不自动安装 CLI、不触碰用户凭据、不引入重量级依赖**：启动 / 检测 / 创建绝不自动安装，不改 shell 配置、PATH 或系统目录；仅用户点「一键安装」时才经 `/bin/sh -c` 执行 `Provider::install_command()`（无安装命令的 Lac / Custom / Legacy 只展示说明）；不读取或打印任何 CLI 凭据 / 密钥文件，环境变量明文存 `bots.json` 且不打印到日志；新增依赖须权衡内存 / 体积并结合现有能力（当前无 `uuid` / `rand`、无完整 CommonMark）。
54. **性能快路径必须行为等价**：`handle_run_event` 由调用方按批（≤64 条）合并状态提交、滚动与 `cx.notify()`，`Finished` 随批；`UsageScanner::push` 字节预筛（仅含 `token` / `usage` 的行解析 JSON）+ 一次性 `drain`；`Cleaner::clean` ASCII 快路径与 `Utf8Decoder::push` 完整块快路径必须与慢路径输出一致；`cli_update::run_capture` 并发排空 stdout / stderr 后再等进程，超时按进程组 SIGKILL；`project::diff_counts` 与 `diff_texts` 的 `adds` / `dels` 一致；`highlight_cached` 只缓存最近 1 个 ≤512 KB 文件且与 `highlight` 一致；release 保持 `opt-level = "z"`。
55. **代码质量与英文词典零冗余**：`cargo fmt --check` 与 `cargo clippy --all-targets -- -D warnings` 零告警，不得用 `#[allow(...)]` 抑制长参数列表等告警（>7 个参数的内部函数改具名结构体，如 `tasks::NewTask`、`RunSubmission`、`SubmitOutcome`、`CliOutcome`、`SkillRefine`）；`EN_TABLE` 按源码中 `i18n::t` / `trf!` / 动态键的实际引用集合维护，严格 Unicode 升序、无重复、无死词条，也不得遗漏在用文案（英文界面不得回退中文）。
56. **低内存体验增强不得引入重量级依赖**：`markdown::parse` 无新依赖、≤240 块、代码块 ≤16,000 字符，仅渲染标题 / 列表 / 引用 / 代码 / 分隔线 / 段落；`search::matches` 大小写不敏感、命中 ≤40；`export_current_chat` 写 `export/<bot>_<stamp>.md` 并记 `last_export_path`，成功提示条「打开路径」以 `open -R` 定位（缺失降级打开目录），聊天头部只保留「导出对话」；`MultiLineEditor` 自研无新依赖，仅用于 `system_prompt`、全局无损 / 压缩合并提示词与定时任务提示词（Enter 换行，Cmd+Enter 或「完成」写回表单后再点所在页「保存」）。
57. **macOS 状态栏、Dock 显隐与静态装饰主题必须轻量安全**：`menubar.rs` 用 `objc2-app-kit` 强类型绑定（`NSBitmapImageRep::initWithBitmapDataPlanes_...` / `NSImage::initWithSize` / `NSMenuItem::initWithTitle_action_keyEquivalent` / `NSMenu::initWithTitle`），所有 `NSInteger` 编译期定型，禁止退回裸 `msg_send_id!` 传 `i32` 字面量；位图缓冲传 `NULL` 由 AppKit 分配后经 `bitmapData()` 复制像素，禁传会提前释放的局部 `Vec`；`hide_dock_icon` 存 `global.json`（v5），经 `apply_hide_dock_icon` 即时切 `ActivationPolicy::Accessory / Regular` 并刷新状态栏与原生菜单；状态栏动作经 `async_channel` 回传 GPUI；三主题装饰仅允许 QuestUI 配色的 `warp_starfield` / `rainbow_ribbon` / `dawn_horizon`，不得带定时器或常驻动画。
58. **机器人生命周期可配置，达到上限先精炼 `AGENTS.md` 再销毁**：默认 `BOT_LIFECYCLE_ROUNDS = 100`，全局 / 单机器人上限经 `config::effective_lifecycle_rounds` 合成（`0` 关闭）；`run_rounds` 每轮累加并写 `bots.json`（禁用时仍计数）；达上限后入 `retiring_bot_ids`（`bot_busy` 视其忙碌、`launch_run` 跳过），`pump_retire_queue` 串行精炼 `AGENTS.md`（超时 `AGENTS_MD_TIMEOUT_SECS = 300`，旧版备份到 `<config_dir>/agents_md_backup`）后再 `delete_selected_bot`，无论成败都清退休标记；创建页 / 设置页 / 全局设置卡片必须醒目展示规则与进度。细节见 5.21。
59. **自动对话必须显式开启、有界且与「我」隔离**：`auto_dialogue.json`（`AUTO_DIALOGUE_VERSION = 1`，≤32 链 / ≤200 进度事件，0700 / 0600 原子写）按群保存 `GroupAutoConfig { enabled(默认 false), max_rounds(1–20，默认 8), progress_sync(默认 true) }`；只有开启后用户 / 入站 webhook 发言才经 `start_chain` 建链，首条任务的 `chain_id` / `chain_round` 经 `me_queues.json` 传到 `group_tasks.json`；`advance_auto_dialogue` 在机器人成功完成后按 `@成员名` 派活或排除上一位发言者广播接力，受自动预算闸门与轮数上限约束，失败 / 预算拦截 / 停止 / 关开关 / 新消息立即终止并取消该链 `Queued` 任务；进度以「进度播报」身份同步到群聊记录，绝不冒充「我」、不写 `me_queues.json`、不恢复 `NotifyRule` 或出站 webhook；删群 / 删机器人同步清理关联链路与事件。细节见 5.13。

60. **协调模式与自动对话按群互斥（P2 开关落地时强制）**：`GroupCoordinationConfig.enabled` 与 `GroupAutoConfig.enabled` 不可同时为 true；切换即终止旧运行链与未接单任务，避免两个状态机同时向 `group_tasks.json` 派活。
61. **结构化交接由编排器裁定**：`isme-handoff` 块须通过 `coordination::validate_handoff` 的 8 条校验才可派活；有交接块但校验失败时终止并记 `handoff_rejected`，禁止回退自由文本 `@` 派活；无交接块时才保留旧 `@成员名` 回退并记 `non_structured_handoff`。
62. **协调进度同步群聊记录 ≤120 字**：`format_progress_line` 详情裁至 `coordination::MAX_DETAIL_CHARS`（120），`strip_handoff_fence` 剥离协议围栏；不注入全文提示词，不冒充「我」，不入 `me_queues.json`。
63. **产物路径与字节限额**：`artifact_paths` 必须位于 `artifacts/<chain_id>/` 内且无绝对路径 / `..` / 反斜杠，单文件 ≤2 MiB、单次运行 ≤16 MiB，违反者拒绝入队；`coordination.json` 保持私有权限原子写。
64. **协调 DAG 由编排器定态，验收只认首行标记**：`Run` / `Node` 状态与 `deps` 全部由 `coordination.rs` 维护；Verifier 首行 `PASS` / `FAIL <原因>` 之外自然语言不采信；FAIL 须将上游节点标 `Rejected` 并把原因写入重试节点目标，Worker 不得自行宣告验收通过。
65. **协调硬终止优先于任何模型输出**：`check_termination` 按超时、预算、连续驳回、深度、节点上限、自然完成顺序判定，命中即 `stop_run` 并取消未接单群任务；`ConsecutiveRejects` 超过 `max_rejects` 时即使模型继续提议也不得建新节点。
66. **协调提示词只传产物指针**：`build_node_prompt` 仅包含 `run.topic`、上游 `ArtifactRef`（路径 + ≤240 字摘要 + 验收标准）与当前节点目标 / 验收 / 约束，禁止注入完整群聊记录；产物目录 `artifacts/<run_id>/<node_id>/` 为 0700，单文件 ≤2 MiB、单 run ≤16 MiB。
67. **Planner 多节点计划须经编排器校验后才建 DAG**：`isme-plan` 围栏只允许 Planner 节点产出，须通过 `validate_plan`（局部 ID 唯一合法、依赖仅指向局部或已完成节点、拓扑无环、深度与节点上限、8 条交接规则与预算闸门）才由 `create_plan_nodes` 映射真实 ID 并建节点；非法计划驳回并带原因重试，非 Planner 的 `isme-plan` 视为普通文本，协议围栏不得出现在群聊记录。
68. **冷启动从就绪节点续跑且不重跑已定态节点**：启动时 `resume_on_startup` 对账活跃 run 与 `group_tasks.json` / `me_queues.json`，保留已 `Done` 节点与产物，将过期 `Running` 节点退回 `Ready` 并取消关联旧群任务、释放「我」队列项，停用群的残留 run 标 `UserStopped`；后续仅由 `tick_coordination` 续派 `Ready` 节点。
69. **单节点手动重试只重定态目标节点**：`retry_node` 仅将依赖全为 `Done` 的终态节点原地退回 `Ready`，须校验群开关、活跃运行互斥与机器人归属；清理旧 `SUMMARY.md` 与过期群任务，必要时重开已结束 run 并刷新超时窗口；绝不重跑已 `Done` 的依赖或其它节点，校验失败不改写 DAG。

## 7. UI 视图与关键元素 ID

### 7.1 调色板与布局常量

`pal()` 返回当前主题 `Palette`，三套取值（hex，无 `#`）：

```text
Dawn    : paper=1D120B surface=2C1A10 sidebar=23150D soft=3D2517 ink=F5E6D3 ink_hover=FFF4E2 muted=BFA98A faint=8C745C
          line=5C3D2E line_soft=3D2517 accent=56B4E9 accent_hover=8AC9F2 accent_soft=17303F accent_ink=1A0F0A
          amber=CA8A04 amber_ink=F2CF82 amber_soft=3B2A12 warn_line=7A5B22 warn_ink=F2CF82 danger=D55E00
          danger_line=B64E00 danger_soft=3A1E12 user_bubble=17303F user_text=F5E6D3
          code_bg=1A0F0A code_text=EAD9C0 disabled_bg=2C1A10 brand_bg=17303F ok_soft=17303F ok_line=56B4E9
          avatar_text=F5E6D3 toggle_off=5C3D2E knob=F5E6D3
Warp    : paper=160D14 surface=261722 sidebar=1C101A soft=3D2517 ink=F5E6D3 ink_hover=FFF4E2 muted=C2A9B5 faint=8E7488
          line=5C3D4E line_soft=35202D accent=B06BD6 accent_hover=CA92E8 accent_soft=342044 accent_ink=1A0F0A
          amber=CA8A04 amber_ink=F2CF82 amber_soft=3B2A12 warn_line=7A5B22 warn_ink=F2CF82 danger=991B1B
          danger_line=B91C1C danger_soft=3A1815 user_bubble=342044 user_text=F5E6D3
          code_bg=1A0F0A code_text=F5E6D3 disabled_bg=2C1A10 brand_bg=342044 ok_soft=1E3323 ok_line=22C55E
          avatar_text=F5E6D3 toggle_off=5C3D2E knob=F5E6D3
Rainbow : paper=1A0F0A surface=2C1A10 sidebar=22140C soft=3D2517 ink=F5E6D3 ink_hover=FFF4E2 muted=BFA98A faint=8C745C
          line=5C3D2E line_soft=3D2517 accent=CA8A04 accent_hover=DAA520 accent_soft=3B2A12 accent_ink=1A0F0A
          amber=CA8A04 amber_ink=F2CF82 amber_soft=3B2A12 warn_line=7A5B22 warn_ink=F2CF82 danger=991B1B
          danger_line=B91C1C danger_soft=3A1815 user_bubble=3D2517 user_text=F5E6D3
          code_bg=1A0F0A code_text=F5E6D3 disabled_bg=2C1A10 brand_bg=3B2A12 ok_soft=1E3323 ok_line=22C55E
          avatar_text=F5E6D3 toggle_off=5C3D2E knob=F5E6D3
```

- 装饰与派生色：`Palette.{dawn, warp, rainbow}` 存装饰色；`DAWN_STOPS` 六段 `581C87 / 56B4E9 / DAA520 / CA8A04 / D55E00 / 991B1B`；`warp_nebula_gradient` `3D2517 → 160D14`，星点 `F5E6D3 / DAA520 / B06BD6`，光轨 `CA8A04 / B06BD6`；`RAINBOW_STOPS` 七段 `991B1B / D97706 / CA8A04 / 2E8B57 / 3B82F6 / 581C87 / 9333EA`。
- `config::AVATAR_COLORS`：`357763`、`A9553F`、`51609F`、`704F97`、`8F632F`、`336C82`。
- 布局常量：`SIDEBAR_W 236`（180–420）、`RAIL_W 56`、`TREE_COL_W 260`（160–560）、`CHAT_SIDE_FRACTION 1/3`（min 360px，18%–60%）、`RESIZE_HANDLE 6`、`TREE_ROW_H 22`、`CONTENT_ROW_H 18`、`PAGE_SCROLL_BOTTOM_PAD 64`。

### 7.2 视图与元素 ID

| 视图 | 关键元素 ID / 行为 |
| --- | --- |
| 侧栏（展开） | 品牌「IsMe」；`collapse-sidebar`；`bot-list` 卡片（头像 `bot-settings-{i}` 带「设」徽标、`usage-bot-{i}`「耗」、`bot-update-badge-{i}`「可更新」、名称、`provider.label() · 状态`）；`new-bot`、`new-group`；群聊 `group-header-{id}` / `group-chat-open-{id}` / `group-add-bot-{id}` / `group-delete-{id}`；未加入群聊分组；`open-studio`（摘要随精炼 / 检查 / 可更新数变化）；底部版本号、`open-global-search`「搜索」、`open-global-settings`「设置」（退出用 `cmd-q` 或状态栏菜单） |
| 侧栏（折叠 rail） | `expand-sidebar`；`group-mini-{id}`、`new-group-mini`；未入群 `bot-mini`（带「设」与更新琥珀点）；`new-bot-mini`；`open-studio-mini`「台」；`open-global-settings-mini`「总」 |
| 欢迎页 / 创建群聊页 / 创建页 | 欢迎页：品牌方块、「创建你的第一个机器人」、`new-bot-empty`、`create-group-empty`（不展示检测结果）；创建群聊：`close-create-group`、`create-group-scroll`、`group-name-input`、`create-group`；创建页：`close-create`、`create-scroll`、`select-create-group-none` / `-{group_id}`、`create-bot-{0..9}`（无自定义 CLI 卡片） |
| 聊天页 | 头部 `chat-bot-settings`、名称、副标题、状态胶囊、可选 `chat-cli-update-badge`、`chat-export`、`clear-history`；选择卡 `cancel-clear-choice` / `confirm-clear-only` / `confirm-distill`；安装横幅 `copy-install-cmd` / `redetect`；对话区 `transcript-clear`、`transcript`、`copy-user-{i}`、`copy-assistant-{i}`、`copy-assistant-log-{i}`；输入区 `prompt_input`、`composer-attach`、`composer-attachment-{i}` / `composer-attachment-remove-{i}`、`send-prompt` / `stop-run` / `cancel-distill`、`composer-model`、`composer-skill-{id}`、`composer-memory-toggle` / `composer-memory-picker` / `composer-memory-clear` / `composer-memory-panel` / `composer-memory-date-{bot}-{date}` / `composer-memory-file-{bot}-{date}-{file}`、`composer_error` / `composer_notice` |
| 设置页（机器人） | `close-settings`、`settings-scroll`；卡片：所属群聊 `settings-group-none` / `settings-group-{group_id}`；身份（名称 / 头像 / `avatar-color-0..5` / `avatar-style-text` / `avatar-style-cow` / `avatar-style-horse`）；SSH 远程执行（4 输入框）；运行环境（命令、`cwd`、`env`、额外参数）；模型与推理（`model-dropdown` → `model-menu` / `model_scroll`、`model-option-{idx}`、`cycle-thinking`）；权限与工具（`toggle-approve`、`cycle-tools`、`cycle-permission`、`cycle-approval`、`tools_allow`、`tools_deny`）；角色、提示词与 Skill（`role`、`system_prompt`、`settings-skill-{id}`、`reset-draft-skills`、`max_turns`）；`settings-lifecycle-card`；底部 `delete-bot`、`reset-settings`、`save-settings`、状态 / 配置路径 / `config_warning`（外观主题不在此页） |
| 设置页（全局） | `close-global-settings`、`global-settings-scroll`；卡片：外观主题（`theme-dawn` / `theme-warp` / `theme-rainbow` + `theme-*-preview`、`group-box-compact` / `-standard` / `-relaxed`）；语言（`lang-zh` / `lang-en`、`save-language`）；默认项目目录 `default_cwd`；全局环境变量 `global_env`；合并提示词与 Skill（两输入框 + `global-merge-lossless-skill-{id}` / `global-merge-compact-skill-{id}`）；CLI 更新检查（`global-toggle-auto-cli-update-check`、`global-open-cli-updates`）；省 Token（`global-toggle-lean-context`、`global-apply-recommended-budget`、`global-cycle-internal-bot`、`global-toggle-dedupe-requests`、预算 / 单价输入框）；Dock 与菜单栏（`global-toggle-hide-dock-icon`）；备份与迁移（`backup-include-memory` / `-reports` / `-checkpoints`、`backup-export`、`backup-import`）；启动日志（`open-log-dir`）；机器人生命周期；底部 `reset-global-settings`、`save-global-settings` |
| 工作台合并窗口 | `render_studio`：`studio-retract`「← 返回对话」、标题「工作台」、当前标签摘要、六标签 `studio-tab-{skills,boss,tasks,cli-updates,memory,cli}`；Skills 下 `import-skills`，Memory 下 `refresh-memory`，Cli 下按当前目标显示 `refresh-lac` 或 `refresh-cli`，并在标签行下渲染「控制目标：」平级行 `cli-provider-{pi,codex,gemini,lac}`；内容区复用 `skills-scroll` / `boss-scroll` / `tasks-scroll` / `cli-updates-scroll` / 思维沉淀浏览区 / `lac-scroll`（Lac CLI） / `cli-scroll`（其余三端 CLI） |
| CLI 控制标签（三端 CLI） | 控制目标行 `cli-provider-{pi,codex,gemini,lac}`；`cli-scroll`（居中 `max_w(860)`）；Provider 切换：`cli-provider-pi`、`cli-provider-codex`、`cli-provider-gemini`；环境与自检：`cli-env-{index}`、`cli-install`、`cli-action-output`；配置：`cli-cycle-{index}`、`cli-toggle-{index}`、`cli-config-save`、`cli-config-reload`；原始配置：`cli-raw-preview`、`cli-raw-edit`、`cli-raw-save`、`cli-raw-discard`；技能与扩展：`cli-ext-view-{index}`、`cli-ext-delete-{index}`、`cli-ext-view-close`、`cli-ext-content`；会话：`cli-session-view-{index}`、`cli-session-delete-{index}`、`cli-session-close`、`cli-session-content`；日志：`cli-log-view-{index}`、`cli-logs-clear`、`cli-log-view-close`、`cli-log-content` |
| lac 控制中心（CLI 控制内选中 Lac CLI） | 控制目标行 `cli-provider-{pi,codex,gemini,lac}`；`lac-scroll`（居中 `max_w(860)`）；环境与自检：`lac-doctor`、`lac-doctor-net`、`lac-init-global`、`lac-init-project`、`lac-install`、`lac-uninstall`、`lac-help-{label}`、`lac-action-output`；配置：`lac-cycle-provider`、`lac-cycle-approval`、`lac-cycle-log-level`、`lac-toggle-workspace`、`lac-toggle-skills`、`lac-toggle-log`、`lac-toggle-compact`、`lac-config-reload`、`lac-config-save`；原始配置：`lac-raw-edit`、`lac-raw-save`、`lac-raw-discard`、`lac-raw-preview`；技能：`lac-skill-global`、`lac-skill-force`、`lac-skill-new`、`lac-skill-view-{name}`、`lac-skill-delete-{name}`、`lac-skill-view-close`、`lac-skill-content`；会话：`lac-session-view-{id}`、`lac-session-delete-{id}`、`lac-session-close`、`lac-session-content`；日志：`lac-logs-errors`、`lac-logs-refresh`、`lac-logs-clear` |
| 思维沉淀标签 | 面包屑 `memory-crumb-{i}`；机器人文件夹工具条 `check-all-memory`、`merge-lossless`、`merge-compact`、`cancel-memory-merge`、`delete-memory`；左栏 `memory-list`（`memory-check-{i}`、`memory-open-{i}`、`memory-folder-delete-{i}`）；右栏 `copy-memory-preview`、`memory-preview-scroll` → `memory_markdown_view`、`memory-preview-error` / `memory-preview-empty` |
| 展示自我标签 | `boss-scroll`；状态横幅 `boss_status` / `boss_error`；模块机器人卡片 `boss-bot-card`、`boss-bot-settings`、`edit-boss-bot`（编辑复用设置页，`boss-settings-provider-{0..16}`）；时间范围卡片 `boss-prev-month` / `boss-next-month` / `boss-today`、`boss-day-{YYYY-MM-DD}`、`boss-day-empty-{week}-{col}`、`boss-files-toggle`、`boss-check-all-files`、`boss-filter-year-select` / `boss-filter-month-select`、`boss-filter-{year\|month}-menu` / `-option-{i}`、`boss-files-list`（`boss_candidates_scroll`，max_h 200px）内 `boss-file-{i}` / `boss-file-open-{i}` / `boss-candidate-delete-{i}`、`boss-generate` / `boss-cancel`；报告卡片 `boss-report-list`（`boss_report_list_scroll`、`boss-report-{name}`、`boss-report-delete-{name}`）、右栏 `boss-preview`（`boss_preview_scroll`）头部 `boss-preview-reveal` / `boss-preview-delete` |
| 任务队列标签 | `schedule_name_input` / `schedule_cron_input` / `schedule_prompt_input`、`add-task-template`、`add-schedule`、`schedule-draft-bot`、`schedule-draft-template`、`toggle-template-{id}` / `remove-template-{id}`、`toggle-schedule-{id}` / `fire-schedule-{id}` / `remove-schedule-{id}`；`checkpoint-rollback-{id}` / `checkpoint-delete-{id}`；任务行 `task-stop-{id}` / `task-cancel-{id}` / `task-retry-{id}` / `task-remove-{id}` |
| CLI 更新 / 消耗弹窗 | `cli-updates-scroll`、`recheck-cli-updates`、`toggle-auto-cli-update-check`、`upgrade-cli-{provider}-{command}`；消耗：`usage-popover-overlay`（点击关闭）、`usage-popover`、`usage-close`、`usage-scope-all` / `usage-scope-{bot_id}`、`usage-day-{YYYY-MM-DD}` |
| 群聊页与弹窗 | 群聊页：`group-member-{i}`、`group-me-role`、`group-chat-manage`、`group-chat-open`、`group-chat-doc`、`group-chat-scroll`、`group-chat-jump-bottom`、`group-auto-stop`、`group-coord-stop`、`group-copy-{群聊id\|时间\|发言人\|字数}`、`group-composer-attach`、`send-prompt`；「我」弹窗：`me-inbound-toggle`、`me-inbound-copy`、`me-inbound-reset`、`me-role-save`、`me-role-cancel`、`me-queue-scroll`、`me-queue-item-{id}`、`me-queue-delete-{id}`；管理弹窗：`group-manage-overlay`、`group-manage-card`、`group-manage-close`、`group-manage-cancel`、`group-manage-bot-{bot_id}`、`group-manage-bot-settings-{bot_id}`、`group-manage-bot-remove-{bot_id}`、`group-manage-add-bot`、`group-auto-dialogue-toggle`、`group-auto-progress-toggle`、`auto_rounds_input`、`group-coord-toggle`、`coord_planner_input`、`coord_workers_input`、`coord_verifier_input`、`group-manage-save` |

文本约定：字段按 `Provider` 能力方法显隐（Codex / Gemini / Lac 无推理强度，仅 Pi 有工具预设，仅 Pi / Custom 有系统提示词，仅 Lac / Custom 有最大轮数，无 `permission_modes` 的 Provider 不显示权限卡片）；`tools_preset == "custom"` 才显示允许 / 排除输入框；SSH 远程时「运行环境」切换为远程说明。

## 8. 配置模型与迁移（`config.rs`）

### 8.1 文件、版本与迁移

配置目录 `config_dir()` = `ISME_CONFIG_DIR` / `LIGHT_AGENT_CONFIG_DIR` 覆盖值，或 `~/Library/Application Support/IsMe`（旧目录 `light-agent` 仅在未覆盖时经 `load_or_migrate` 迁移）。数据目录 `~/.isme/` 下：`skill/`（`ISME_SKILL_CACHE_DIR`）、`chat/`（`ISME_CHAT_DIR`）、`memory/`（`ISME_MEMORY_DIR`）、`report/sb/boss/`（`ISME_REPORT_DIR` 覆盖根）、`attachments/`（`ISME_ATTACHMENT_DIR`）、`log/`、`export/`；配置 JSON 统一经 `config::write_private_json` 原子写入（目录 0700 / 文件 0600）。

| 文件 | 常量 | 版本 | 迁移 / 兼容要点 |
| --- | --- | --- | --- |
| `bots.json` | `CONFIG_VERSION` | 17 | v16→v17：`Group` 增 `memory_rounds`（15）/ `memory_interval_secs`（3600），移除 `MeRole.read_group_memory`；v14→v15：`MeRole` 增 `inbound_enabled` / `inbound_token`；v12→v13：`MeRole` 增可选 `name`；v11→v12：新增 `me_roles`；v9→v10：移除 `continue_session` / `session_id`；v8→v9：新增可选 `role` / `skill_ids`；v2 以下先 `retain(!is_untouched_legacy_default)`；旧 `provider: "leader"` 由 `deserialize_bots_skip_leader` 跳过；已移除的 `notify_rules` / `webhook_enabled` / `webhook_url` 读取时忽略 |
| `global.json` | `GLOBAL_VERSION` | 5 | v1→v2 合并提示词与 Skill；v2→v3 `auto_cli_update_check`；v3→v4 省 Token 字段；v4→v5 单价 / 每日费用预算 / `hide_dock_icon` |
| `ui.json` | `UI_VERSION` | 1 | `theme`（`dawn` / `warp` / `rainbow`，兼容 `light` / `dark`）、`lang`（仅 `en`，其余 `zh`）、`group_box_size`（`compact` / `relaxed`，其余 `standard`） |
| `boss.json` | `BOSS_VERSION` | 1 | `BossFile { version, bot: Option<BotConfig> }` |
| `skills.json` | `SKILLS_VERSION` | 1 | `refined_by`：`cli` / `local` / `import` |
| `histories.json` | `HISTORIES_VERSION` | 1 | 加载时 `version` 归一 |
| `tasks.json` | `TASKS_VERSION` | 1 | 见不变量 34（含过滤旧 `source: "notify"`） |
| `schedules.json` | `SCHEDULES_VERSION` | 2 | 见不变量 35、36 |
| `checkpoints.json` / `custom_clis.json` | `CHECKPOINTS_VERSION` / `CUSTOM_CLIS_VERSION` | 1 | 见不变量 37、38 |
| `usage.json` | `USAGE_VERSION` | 2 | 见不变量 40、41 |
| `group_tasks.json` / `me_queues.json` | `GROUP_TASKS_VERSION` / `ME_QUEUE_VERSION` | 1 | 见不变量 23、25；v2.14.2 新增 `chain_id` / `chain_round` / `exclude_bot_id`（serde 默认兼容旧文件） |
| `memory_reads.json` | `MEMORY_READS_VERSION` | 1 | 见不变量 26 |
| `auto_dialogue.json` | `AUTO_DIALOGUE_VERSION` | 1 | 见不变量 59（缺失或损坏回退默认且不覆盖原文件） |
| `coordination.json` | `COORDINATION_VERSION` | 1 | 见不变量 61–69（缺失或损坏回退默认且不覆盖原文件；v2.14.3 新增，v2.14.4 落地 Run/Node DAG，v2.14.5 落地多节点计划与冷启动续跑，v2.14.6 落地单节点手动重试） |

### 8.2 主要结构

- **`Provider`**（6 变体：`Provider::ALL` 4 种可选，serde 小写 `pi` / `codex` / `gemini` / `lac`，另有 `Custom` 兼容声明式 CLI 与 `Legacy` 降级占位；自定义 `Deserialize` 把已移除的 `aider` / `cursor` / `copilot` / `goose` / `crush` / `amp` / `continue` / `qwen` / `kimi` / `opencode` / `claude` / `dsh` / `qoder` / `workbuddy` 及未知值统一映射 `Legacy`）。方法：`key`、`label`、`default_name`、`default_avatar`、`default_color`、`default_command`、`install_command`、`install_hint`、`docs_url`、`usage_line`、`thinking_levels`、`permission_modes`、`approval_policies`、`supports_tools_preset`、`supports_model`、`supports_system_prompt`、`supports_max_turns`。
  - 能力集合：`thinking_levels` 仅 Pi（`off` / `minimal` / `low` / `medium` / `high` / `xhigh` / `max`）；`permission_modes` = Codex `read-only` / `workspace-write` / `danger-full-access`、Gemini `default` / `auto_edit` / `plan` / `yolo`、Lac `auto` / `prompt` / `strict`（映射 `--approval`，`default_for` 默认 `auto`）；`approval_policies` 恒为空；`supports_tools_preset` 仅 Pi；`supports_model` = Pi / Codex / Gemini / Lac / Custom / Legacy；`supports_system_prompt` = Pi / Custom；`supports_max_turns` = Lac / Custom。Lac 模型列表来自 `lac doctor` 的「✓ 模型」行与配置根级 `model`；真实用量读 JSONL 日志；`version_source` 为 `None`（本地构建，无 `update` 子命令）。
  - 默认值：Pi「Pi 助手」/`P`/色 0/`pi`；Codex「Codex 助手」/`X`/色 5/`codex`；Gemini「Gemini 助手」/`G`/色 3/`gemini`；Lac「Lac 助手」/`L`/色 5/`lac`；`install_command` 仅 Pi / Codex / Gemini 非空；所有 provider 默认 `tools_preset = "default"`、`cwd = ""`、`ssh_*` 为空、生成新 `id`。
  - **动态 CLI 模型探测**（`cli_models.rs`，不内置任何模型清单）：`cli_models::probe(provider, command, cwd)` 调 CLI 自身命令——Pi `--list-models`（失败回退 `--help`）、Lac `doctor`（「✓ 模型」行）、Codex / Gemini `--help` 的 `Currently supported: (...)`（Custom / Legacy 不探测）；单步 8 秒超时、超时杀进程组、失败静默、按 `provider|command|cwd` 缓存，设置页用 `model_probe_seq` / `model_probe_key` 丢弃过期回填。下拉顺序：首位「CLI 默认」→ 动态模型 → `configured_models` 本地配置模型（标「（CLI 配置）」，去重）→ 不在列表中的当前值（「（当前配置）」）。
- **CLI 本地配置模型发现**（不调用 CLI）：`configured_models(provider, cwd)` 经 `configured_models_in(provider, home, cwd)` 只读扫描本地配置（缺失 / 非法 / 超 `MODEL_CONFIG_MAX_BYTES = 8 MiB` 静默跳过）；`ModelCollector` 负责 trim、拒绝空白 / 控制字符 / 超 200 字符、去重与 `DISCOVERED_MODELS_MAX = 2000` 上限；手写 `strip_json_comments`（JSONC）与 TOML 解析。来源：Pi `~/.pi/agent/models.json` 与 `settings.json`；Codex `~/.codex/config.toml` 与项目 `.codex/config.toml`（不读 `[model_providers.*]`）；Gemini `~/.gemini/settings.json` 与项目同名；Lac `~/.lac/config/config.toml`、`~/Library/Application Support/lac/config.toml`、`~/.config/lac/config.toml` 与项目 `.lac/config.toml`（根级 `model` / `provider` / `log_dir` / `approval` / `max_turns` / `log_enabled`，遇首个 `[section]` 停止；`collect_lac_models` 在有 `model` 或 `provider` 时追加生效模型）；Custom / Legacy 不读取。格式变化须同步 `collect_*`、单测与 selftest。
- **`BotConfig` 字段**：`id, provider, name, avatar, avatar_color, avatar_style, command, cwd, env, extra_args, model, thinking, permission_mode, approve_project, approval_policy, tools_preset, tools_allow, tools_deny, system_prompt, role, skill_ids, max_turns, ssh_host, ssh_port, ssh_key, ssh_extra_args, group_id`（`role` / `skill_ids` / `avatar_style` / 后几项带 serde 默认；`skill_ids: Option<Vec<String>>`，`None` = 跟随全局，`Some(list)` = 显式绑定，空数组 = 不绑定，`skip_serializing_if = Option::is_none`）。`is_remote()` = `!ssh_host.trim().is_empty()`。`compose_persona_prompt(role, system_prompt)`：trim 后合成 `你的角色：{role}` / 原提示词 / 空行连接 / 空串。`CARTOON_AVATARS` 与 `normalize_avatar_style` 处理 `cow` / `horse`。
- **`Group` 与群聊记录 API**：`Group { id, name, created_at, memory_rounds, memory_interval_secs }`；`BotsFile { version, bots, groups, selected }`（`groups` 带 `#[serde(default)]`）。`chat_dir()`（`ISME_CHAT_DIR` 或 `~/.isme/chat`）；`validate_group_name(name, groups)`；`group_chat_path(root, name)`；`append_group_chat(root, name, speaker, content)`（首次写 `# {name}`，随后 `\n## {YYYY-MM-DD HH:MM:SS} · {speaker}\n{content}\n`，单条 ≤20,000 字符，0700 / 0600，`sync_all`）；`delete_group_chat(root, name)`（NotFound 视为成功）；`read_group_chat(root, name) -> Result<(String, bool), String>`（缺失视为空，超 `MAX_GROUP_CHAT_READ_BYTES = 4 MiB` 保留末尾并丢残缺首行，超 `MAX_GROUP_CHAT_VIEW_CHARS = 200,000` 按字符截断）。
- **`MeRole`**：`{ id, group_id, name, inbound_enabled, inbound_token }`，`id = me-<群ID>`；`clean_me_role_name` 在 `normalize_me_roles` 中清洗并保留自定义名称；旧 `tags` 字段读取时忽略。
- **`GlobalFile`（v5，16 字段）**：`version, default_cwd, global_env, merge_lossless_prompt, merge_compact_prompt, merge_lossless_skills, merge_compact_skills, auto_cli_update_check, lean_context, daily_budget_tokens, internal_bot_id, dedupe_requests, input_price_per_million, output_price_per_million, daily_cost_budget, hide_dock_icon`。`sanitize_global_in_place` 归一版本、trim 文本、空 `default_cwd` 回退 `default_cwd()`、`sanitize_skill_ids` 清洗两个 Skill 列表（≤256）、`internal_bot_id` 去 NUL 截断 128、价格 / 预算经 `clean_price` 拒绝非有限值并夹取 `0.0..=1_000_000.0`；`load_global` 缺失 / 损坏返回默认不覆盖；`save_global` 先清洗再 `write_private_json`。
- **`BossFile`**：`{ version, bot: Option<BotConfig> }`；`sanitize_boss` 补空字段、清空 `group_id`、`skill_ids = Some(sanitize_skill_ids(...))`；`load_boss` / `save_boss` 同上。
- **`normalize(file)`**：记录 `previous_version` 后置 `version = CONFIG_VERSION`；`selected` 越界归零；ID 修复（保留非空唯一 id，空 / 重复用 `new_session_id()`）；补空 name / avatar（截断 2 字符）/ `avatar_color` 越界回退 / `avatar_style` 归一 / command；**空 `cwd` 保留为空**（仅 `previous_version < 4 && cwd == "~/Projects"` → `"~"`）；`tools_preset` 空 → `"default"`；trim 四个 `ssh_*` 与 `role`；`skill_ids` 为 `Some` 时 trim / 去空 / 去重 / 截取 256；trim `group_id` 并 `normalize_groups`（组名去重、组 ID 修复、清理失效 `group_id`、不生成伪机器人）；不新增机器人、不修改未知字段。
- **`load_or_migrate(dir, legacy)`**：`dir/bots.json` 可解析 → 规范化，若与磁盘不同（version / bots / groups）自动写回；不存在且 `legacy` 不同且其中 `bots.json` 可解析 → 规范化复制（旧文件不动）；否则写空文件；解析失败 → 默认空状态 + 警告「{err}；当前使用默认配置，原文件未被覆盖。」。
- **`load_ui` / `save_ui`**：缺失 / 损坏返回默认（`Theme::Rainbow`、`lang = "zh"`、`group_box_size = "standard"`）；`Theme` serde 小写并兼容 `light` / `dark`；`normalize_lang` / `normalize_group_box_size` 归一。
- **单元测试（13 个）**：`session_ids_look_like_uuid_v4`、`default_state_is_empty`、`legacy_defaults_are_dropped_but_customized_bots_survive`、`current_version_keeps_even_pristine_bots`、`legacy_config_without_ssh_fields_defaults_to_local`、`group_names_are_unique_and_safe`、`group_chat_appends_and_deletes_markdown_file`、`normalize_keeps_group_chat_without_pseudo_bot`、`global_settings_round_trip_and_fallback`、`discovered_models_read_local_cli_configs`、`bot_role_and_skill_bindings_round_trip`、`boss_file_roundtrip_and_sanitize`、`lac_config_merges_files_and_relative_log_dir`（`cargo test` 共 110 通过 + 1 忽略，其余分布在 `skills.rs`、`backup.rs`、`markdown.rs`、`auto_dialogue.rs`、`lac.rs`、`selftest.rs` 等）。

## 9. lac.rs 与 skills.rs 要点

### 9.1 lac.rs（lac 控制中心）

- 常量：`PROVIDERS`（openai / anthropic / ollama / magpie）、`APPROVALS`（auto / prompt / strict）、`LOG_LEVELS`（debug / info / warn / error）、`HELP_TOPICS`（14 项，首项空串为总览）、`BUILTIN_SKILLS`（6 个内置技能 name / description / when）、`CONFIG_MAX_BYTES = 1_048_576`、`COMMAND_TIMEOUT = 30s`、`MAX_TRANSCRIPT_ENTRIES = 200`、`LOG_SUMMARY_CHARS = 160`。
- 路径：`global_config_path(home) = ~/.lac/config/config.toml`、`sessions_dir(home) = ~/.lac/sessions`、`global_skills_dir(home) = ~/.lac/config/skills`、`project_config_path(workdir) = <workdir>/.lac/config.toml`；`detect(command)` 转发 `runner::detect(Provider::Lac, command)`。
- 配置：`LacSettings`（20 个字段，`Default` 与 lac 默认一致：provider `openai`、approval `prompt`、max_turns `24`、max_output_tokens `8192`、workspace_only / skills_enabled / log_enabled / compact_enabled 均为 true、log_level `info`、压缩比例 `0.65` / `0.8` / `0.5`）；`parse_settings(text)` 复用 `config` 的 TOML helper 读取根级与 `[compact]` 段；`apply_settings(text, settings)` 校验枚举（provider / approval / log_level）、正数（max_turns / max_output_tokens）、比例（0..=1、soft ≤ hard）、temperature（0..=2）、`parse_context_window` 把 `128k` / `1m` / `128_000` 规范化为十进制数字；逐键经 `set_toml_key(text, section, key, Option<&str>)` 写入（`None` 删除键、缺表时文末追加 `[section]`），保留无关键、其它表与注释，最后 `validate_toml` 校验。
- 校验与落盘：`validate_toml(text)` 逐行轻量校验（`[table]` / `[[array]]` 表头、键名合法、`=` 与值存在、字符串引号闭合、`[` / `{` 深度配平、`"""` / `'''` 多行字符串），错误带 `第 N 行：` 前缀；`load_config_text` 走 `config::read_config_text(path, CONFIG_MAX_BYTES)`；`save_config_text` 先校验，再写 `<path>.toml.tmp`（0600）后 `fs::rename` 原子替换。
- 技能：`LacSkill { name, description, when, source, path, dir, body_chars, builtin }`；`scan_skills(home, workdir, extra_dirs)` 按内置 < 全局 `~/.lac/config/skills` < 配置 `skill_dirs`（`skill_dirs_from_config`，支持 `~/` 展开）< 项目 `.lac/skills` 扫描并去重（`load_skill_dir` / `parse_skill_text` / `split_frontmatter` 解析 frontmatter `name` / `description` / `when`）；`valid_skill_name`（小写字母 / 数字 / `-` / `_`，首字符字母或数字）；`skill_template(name)` 与 `lac skill new` 同款；`create_skill(home, workdir, name, global, force)`；`read_skill_file` 读盘上限 1 MiB；`delete_skill` 拒绝内置技能且要求路径含 `skills` 组件。
- 会话：`list_sessions(home)` 扫描 `sessions/*.jsonl` 解析 `meta`（`id` / `created_at` / `workdir` / `model`）与消息数、首条用户消息摘要和字节数；`read_session(path, max_entries)` 解析 `message` 记录（role / content / `tool_calls` 名称摘要），最多 `MAX_TRANSCRIPT_ENTRIES` 条；`valid_session_id` 与 `delete_session(home, id)` 限定 sessions 目录内普通文件。
- 日志：`log_summary(dirs)` 统计 `lac-*.jsonl` 的目录 / 文件 / 字节数；`read_logs(dirs, limit, errors_only, session)` 解析 `{ts, level, event, session, instance, data}` 行，按 warn / error 筛选，`summarize_log_data` 把 data 截断到 `LOG_SUMMARY_CHARS`；单文件读取上限 64 MiB；`clear_logs(dirs)` 只删除 `lac-*.jsonl` 并返回删除数量。
- 命令执行：`run_lac(exe, args, cwd, timeout) -> Result<LacCommandResult, String>`（`LacCommandResult { success, code, output }`），stdin 置空、stderr 合并、`NO_COLOR=1`、stdout / stderr 各上限 512 KiB、25ms 轮询 `try_wait`，超时杀进程并返回错误。
- 单测（6 个，`mod tests`）：`settings_round_trip_preserves_unrelated_keys_and_comments`、`set_toml_key_removes_and_appends_sections`、`validate_toml_accepts_common_configs_and_rejects_broken_lines`、`skills_scan_create_and_delete_round_trip`、`sessions_and_logs_scan_filter_and_clear`、`run_lac_captures_output_and_times_out`。

### 9.2 cli_center.rs（CLI 控制中心，Pi / Codex / Gemini）

- 常量：`COMMAND_TIMEOUT = lac::COMMAND_TIMEOUT`（30 秒）、`INSTALL_TIMEOUT = 300` 秒、`CONFIG_MAX_BYTES = 1 MiB`、`SESSION_MAX_BYTES = 64 MiB`、`MAX_SESSION_FILES = 200`、`MAX_TRANSCRIPT_ENTRIES = 200`、`PREVIEW_CHARS = 160`、`LOG_TAIL_BYTES = 48 KiB`、`CLI_KINDS = [Pi, Codex, Gemini]`。
- 字段 schema：`FieldDef { path, key, label, placeholder, hint, kind: FieldKind::{Text, Number, Cycle(&'static [&'static str]), Bool} }`；`CODEX_FIELDS`（15 项 TOML 根级键）、`GEMINI_FIELDS`（13 项 JSON 点路径）、`PI_FIELDS`（6 项），`fields(provider)` 取用；枚举值保存时按 options 校验、数字项经 `parse_positive_number`。
- 路径：`agent_dir(home, provider)` 支持 `PI_CODING_AGENT_DIR` / `CODEX_HOME` 改道；`config_path`（codex → `config.toml`，其余 → `settings.json`）、`is_json(provider)`；Gemini 无 `log_dir`（返回 `None`）。
- 配置读写：`parse_settings` / `apply_settings`（JSON 走 `read_json_path` + `apply_json_settings` + `set_json_path` 点路径按需建对象，`preserve_order` 保留键顺序；TOML 走 `config::parse_toml_root_raw` + `lac::set_toml_key` 保留注释；空串 = 删键）；`validate_config`（JSON parse / `lac::validate_toml`）；`load_config` / `save_config`（校验 → 建目录 → `.tmp.<pid>` → 0600 → rename）。
- 技能扩展：`CliExt { name, description, kind, path, dir }`；`scan_exts`（Pi / Codex 扫 skills 根目录 SKILL.md（Pi 根级 .md 单文件也算）+ `~/.agents/skills`，Codex 另扫 `prompts/*.md` 标「提示词」，Gemini 扫 `extensions/`）；`parse_skill_file` 解析 frontmatter；`read_ext`（1 MiB 上限）；`delete_ext`（路径必须含 skills / prompts / extensions 组件）。
- 会话：`CliSession { id, project, size, modified, preview, path }`；`list_sessions`（Pi 按一级项目目录、Codex 深度 4 递归、Gemini 遍历 `tmp/<hash>/chats` 深度 3，按修改时间倒序）；`read_session` 解析三种 JSONL——`pi_transcript`（message / bashExecution，content blocks 处理 text 与 toolCall）、`codex_transcript`（event_msg user_message / agent_message + response_item function_call / message）、`gemini_transcript`（role + text / content / parts 展平）→ `CliTranscriptEntry { role, content, calls }`；`delete_session`（路径须含 sessions / chats）。
- 日志：`log_summary` / `log_files`（.log / .jsonl 倒序 50 个）/ `read_log_tail`（超 48 KiB 按 char_boundary 截尾并注明）/ `clear_logs`。
- 命令：`env_commands`（Pi 版本检查 / 环境自检、Codex / Gemini 版本检查 / 查看帮助）、`install_command`、`run_install`（`/bin/sh -c`，300 秒）、`run_command`（30 秒超时，转发 `lac::run_lac`）。
- 单测（6 个）：`json_settings_round_trip_preserves_keys_and_order`、`codex_toml_round_trip_preserves_comments_and_validates`、`config_validate_and_save_round_trip`、`exts_scan_read_and_delete`、`sessions_scan_parse_and_delete`、`logs_summary_clear_and_tail`。

### 9.3 skills.rs

- 常量：`SKILLS_VERSION = 1`、`TRANSCRIPT_MAX_MESSAGE_CHARS = 3_000`、`TRANSCRIPT_MAX_TOTAL_CHARS = 20_000`、`MAX_SKILL_NAME_CHARS = 40`、`MAX_SKILL_DESC_CHARS = 240`、`MAX_SKILL_CONTENT_CHARS = 20_000`；`DISTILL_MAX_NAME_CHARS = 20`、`DISTILL_MAX_DESC_CHARS = 60`、`DISTILL_MAX_CONTENT_CHARS = 800`（`pub`）；本地过滤 `MAX_TOPIC_TERMS = 24`、`MAX_LOCAL_STEPS = 4`、`MAX_LOCAL_POINTS = 4`。
- 类型：`Skill { id, name, description, content, source_bot, provider, created_at, message_count, enabled, refined_by }`、`SkillsFile { version, skills }`、`TranscriptMessage { is_user, content }`、`SkillDraft { name, description, content }`。
- 读写与清洗：`load_skills` 缺失 `Ok(Default)`，解析失败报错，`version` 归 1，`refined_by` 非 `cli` / `import` 归 `local`，逐条 `sanitize_skill`；`save_skills` 走 `config::write_private_json`；`sanitize_skill` 做 `strip_nul`、trim、`clip_chars`（40 / 240 / 20,000，超长保留 `max-1` + `…`），默认名称「对话精炼精华」、描述「由对话精炼生成的可复用凝练精华。」、来源「未命名机器人」。
- 精炼提示词与解析：`format_transcript`（跳过空白，`[用户]` / `[助手]` 分块，单条 `clip_chars(…, 3000)`，总长超 20,000 追加「…（对话过长，后续内容已省略）」）；`build_distill_prompt_budgeted` 先 `budget::trim_transcript`，要求只输出 JSON `{"name","description","content"}` 并限定主题 / 剔除无关 / 正文仅「## 适用场景 / ## 步骤 ≤5 条 / ## 要点 ≤3 条」/ 简体中文；`extract_json_object` → `parse_skill_draft`（`content` 空白返回 `None`，硬裁剪至 20 / 60 / 800，空 name / description 用默认值）。
- 本地回退 `local_distill`（纯函数）：`EN_STOPWORDS` / `is_cjk` / `is_cjk_stop` / `extract_terms` / `TopicFilter::from_text`（cap 24）与 `matches`；锚点为最早命中 `TopicFilter` 的用户消息，否则第一条非空用户消息；名称「对话精炼：{锚点 14 字}」→ ≤20；描述「从与「{bot}」的 {N} 条对话消息（{provider.label()}）中精炼生成的可复用凝练精华。」→ ≤60；正文 `## 适用场景` + 可选 `## 步骤`（后续命中主题的用户消息 ≤4 条 / 每条 ≤70 字）+ `## 要点`（锚点后第一条用户消息前的助手回复无条件保留，其余须命中主题；`bullet_candidate` 提取列表项否则整段摘要；≤4 条 / 每条 ≤70 字）；整体封顶 20 / 60 / 800；无标题行、元信息与原始对话摘录。
- 注入：`instruction_block_for(skills, selected_ids)` 过滤 `enabled && selected_ids.contains(id)`；`render_instruction_block` 输出 `# 已启用的 Skills\n\n以下为本机已启用且被选入当前对话的 Skills，按需参考；若与当前请求冲突，以当前请求为准。\n` + 逐个 `\n## {name}\n\n{description}\n\n{content}\n`；无选中返回 `None`；最后 `strip_nul`。
- `make_skill(source_bot, provider, messages, draft, refined_by)`：生成 `id`（`new_session_id()`）、`created_at`（Unix 秒）、`enabled = false`、`message_count = messages.len()`；`refined_by` 仅接受 `"cli"`，其余为 `"local"`（导入走 `imported_skill_from_file`：`refined_by = "import"`、`message_count = 0`、`enabled = false`）。
- 缓存与导入：`skill_cache_dir()`（`ISME_SKILL_CACHE_DIR` 或 `~/.isme/skill`）；`cache_entry_name` = `{safe_dir_stem(name)}-{short_id(id)}`（名称非法字符转 `-`、去首尾 `-` / `.`、≤32、空则 `skill`；id 取前 8 个字母数字，空则 `local`）；`render_skill_markdown` 输出 `---\nname: "…"\ndescription: "…"\n---\n\n{content}\n`（`yaml_scalar` 折叠空白并转义 `\` 与 `"`）；`sync_skill_cache` / `sync_skill_cache_at` 写 `SKILL.md` 与 `.isme-skill`（内容为 id），仅删除带标记且不在保留集合的子目录；`parse_skill_markdown(text, fallback_name)` 解析 frontmatter（`name` / `description`，去引号），缺失取首个 `#` 标题作名称、首段作描述，名称回退 `fallback_name`（仍空则「导入凝练精华」），正文为去掉 frontmatter 的全文（空则回退描述），结果经 `sanitize_skill`；`import_skills_from_files(paths, provider)` 空列表报错，每个路径必须 `is_file()`、扩展名 `.md`（忽略大小写）、非空可解析，`source_bot` 取 `fallback_name` 或文件名。
- `format_date(unix_secs)`：纯算术 civil-from-days，输出 UTC `YYYY-MM-DD`。
- 单元测试（7 个）：`clip_respects_char_boundaries`、`format_date_matches_known_dates`、`local_distill_drops_unrelated_turns_and_stays_compact`、`parse_frontmatter_and_import_files`、`selected_instruction_block_only_includes_chosen_enabled_skills`、`sync_cache_writes_and_prunes_managed_skill_dirs`、`parse_skill_draft_clips_compact_fields`。

## 10. runner / stream / project / highlight 要点

### 10.1 runner.rs

- **命令解析** `resolve_command(provider, command)`：空命令报错；`expand_tilde` 支持 `~/`；含 `/` 按路径检查「存在 + 文件 + 任一执行位」；否则在 `augmented_path_dirs()` 查找；不做别名互补或内置路径回退；错误列出检查过的目录。`augmented_path_dirs` 顺序：`~/.pi/agent/bin`、`~/.local/bin`、`~/bin`、`~/.cursor/bin`、`/opt/homebrew/bin`、`/usr/local/bin`，再追加当前 `PATH`（过滤 `sandbox-center-runtime-kit` 目录并去重）。
- **环境清洗与合并**：`strip_injected_env(cmd)` 按不变量 51；`merge_env(global_env, bot_env)` 经 `parse_env` 解析后先全局后机器人合并（同名机器人优先），输出 `KEY=VALUE; ...`，任一非法返回错误；`effective_bot(bot, global)` 克隆后仅本机且 `cwd` 空时用 `global.default_cwd`（空则 `default_cwd()`），再合并 env，不改入参；`validate_global` 要求 `default_cwd` 非空、无控制字符、`expand_tilde` 后 `is_dir()` 且 `parse_env(global_env)` 合法。
- **`validate_bot`**：远程走 `validate_remote`（不变量 52），本机检查 `expand_tilde(cwd)` 存在且为目录、`resolve_command` 成功；公共部分校验 `parse_env`、`split_args`（含 `ssh_extra_args`）、thinking / permission / approval 白名单、`tools_preset`、`max_turns`（仅 `supports_max_turns`，1–1000）、文本字段不含 `\0`。
- **`build_invocation(bot)` / `build_invocation_plain(bot)`**：先 `validate_bot`，解析程序 / cwd / env / extra args，按 provider 拼参数（详见 README 参数表；结构化输出仅 Pi / Gemini / Lac 生效，其余 `Plain`）；`prompt_arg = true`（任务作最后位置参数）或 `stdin_prompt = true`；产出 `Invocation { program, args, prompt_arg, stdin_prompt, cwd, envs, stream, remote }`。
- **SSH 包装**：`resolve_ssh()` = `ssh`；`wrap_remote_invocation` 生成 `RemoteSpec { cwd, argv, envs, prompt_arg }` 并以 `ssh` 构建本地 `Invocation`（本地 `cwd = home_dir()`、envs 为空、`remote = Some(spec)`）；`remote_command_line(spec, prompt)` 生成 `cd <cwd> && env NO_COLOR=1 <K=V...> <argv...> [prompt]`；`shell_single_quote` 做 POSIX 单引号转义（`'` → `'\''`）；`remote_path_expr` 对 `~` / `~/...` 保留未加引号展开形式；远程整条命令作为 `ssh` 的最后一个参数。
- **`spawn_run(invocation, prompt)`**：`prompt_arg` 拒绝含 `\0`；`stdin_prompt` 拒绝空任务；本地子进程 `current_dir(cwd)`、`PATH = augmented_path()`、未显式设 `NO_COLOR` 时注入 `NO_COLOR=1`、应用用户 env、清洗注入环境；stdin 按模式 piped / null；stdout / stderr piped；`process_group(0)` 使子进程为进程组组长；远程直接执行 ssh。
- **进程控制 `RunControl`**：`stop()` 幂等（SIGTERM 进程组 → 另起线程 1.5s 后未退出则 SIGKILL 进程组）；`kill_now()` 未退出直接 SIGKILL；`Drop` 兜底；stdin 由独立线程写入并补 `\n`；等待线程 `child.wait()` 后 join 输入与输出泵线程。
- **输出事件**：`RunEvent::{Stdout(String), Rollback { text_bytes }, Stderr(String), Usage(...), Finished { code, signal, cancelled, timed_out, stdout_truncated, stderr_truncated }}`；`Finished` 一定最后发送；通道无界 + `try_send`，接收端关闭后泵继续读完并丢弃；上限见 5.12。
- **结构化泵**：`invocation.stream != Plain` 时逐行送 `stream::StreamDecoder`（原始缓冲 8 MB、单行 2 MB），映射 `Text → Stdout`、`Rollback → Rollback`、`Log → Stderr`，`push_capped` 负责截断与 `truncated` 标记；`Utf8Decoder`（>16 KB 挂起尾字节时强制 lossy）与 `Cleaner`（剥离 CSI / OSC、`\r` → `\n`、折叠 `\r\n`、`\t` → 两个空格、丢弃其他控制字符、`finish()` 丢弃未闭合转义序列）输出一致。

### 10.2 stream.rs

- `StreamFormat { Plain, Pi, Gemini, Lac }`（Pi / Gemini / Lac 对应各自格式，Lac 纯文本并过滤尾部统计行或 JSON 事件）；`StreamItem { Text, Rollback { text_bytes }, Log }`。
- 解析器：`PiParser`（Pi JSON 事件）、`GeminiParser`（message / result / error 与诊断日志）；无独立 JSON 解析器的格式只做尾部统计行过滤。`StreamDecoder` 按行累积（`MAX_LINE_BYTES = 2 MB`），首字符 `{` 判断结构化或纯文本，`decode_line` / `finish` 返回 `Vec<StreamItem>`。

### 10.3 project.rs

- 常量：`MAX_TREE_NODES = 2500`、`MAX_BASELINE_TEXT_BYTES = 3 MB`、`MAX_FILE_TEXT_BYTES = 192 KB`、`MAX_DIFF_LINES = 600`、`MAX_CONTENT_LINES = 4000`、`CONTENT_CHAR_PX = 6.3`、`CONTENT_GUTTER_PX = 46.0`、`MAX_LCS_CELLS = 500_000`、`MAX_SCAN_ENTRIES = 12_000`、`MAX_SCAN_DURATION = 250ms`、`HOME_IGNORE_DIRS`。
- 结构：`TreeNode { path, name, depth, is_dir }`（扁平前序，`path` 相对根且 `/` 分隔）、`FileMeta`、`Baseline`、`BaselineFile`、`Scan`、`Capture`、`ChangeKind { Added, Modified, Deleted }`（`badge()` → `A` / `M` / `D`）、`FileChange { path, kind, adds, dels }`、`DiffLine`、`FileDiff`、`DisplayDiff`、`FileContent`、`Refresh`。
- 函数：`scan` / `scan_with_keep` / `capture`（`WalkBudget` 限条目与耗时；主目录顶层跳过 `HOME_IGNORE_DIRS`）、`tree_view(tree, collapsed)`、`diff_texts`（LCS 受 `MAX_LCS_CELLS` 保护）、`file_view`、`read_file_content`（超 192 KB / 4000 行截断并标记）、`refresh(root, baseline, selected) -> Refresh`、`create_workspace_dir`（空 / `..` / 隐藏 / 分隔符 / 超长 / 同名拒绝）。

### 10.4 highlight.rs

- `TokenKind { Plain, Comment, String, Keyword, Number, Type, Function, Macro, Punctuation, Heading }`；`Token { kind, text }`；`highlight(path, text) -> Vec<Vec<Token>>`：`detect_language` 按扩展名识别（rs / py / js / ts / tsx / jsx / json / md / sh / go / c / cpp / h / toml / yaml / html / css 等），逐行词法高亮并处理多行状态（块注释 / 模板字符串）；`TokenKind::color(theme)` 三套配色；`highlight_cached` 仅缓存最近 1 个 ≤512 KB 文件且输出与 `highlight` 一致。

## 11. input.rs（TextInput）要点

- 自研 `TextInput`（`Entity` + `EntityInputHandler` + `Render` + `Focusable` + `EventEmitter<InputEvent>`）；`bind_keys` 绑定 `backspace`、`delete`、`left/right`、`shift-left/right`、`cmd-a/v/c/x`、`home/cmd-left`、`end/cmd-right`、`ctrl-cmd-space`、`enter`。**不要给 `up` / `down` 绑定文本动作**——由 `main` 的 `SelectPrevBot` / `SelectNextBot` 占用。
- 配色由 `set_theme_colors(text, placeholder, surface, line, accent)` 从主调色板同步（`set_theme_global` 传入 `pal().ink / faint / surface / line / accent`）。
- 单行化 `clean_single_line`（`\n` / `\r` / `\t` → 空格）；内部 UTF-8、IME 接口 UTF-16（`offset_from_utf16` / `offset_to_utf16`）；`marked_range` 处理组合态。
- 鼠标：`on_mouse_down` 聚焦、Shift 扩展选区、拖拽 `on_mouse_move`；`index_for_mouse_position` 基于上次 `ShapedLine` 布局与水平滚动偏移。
- `TextElement`：`request_layout` 高 22px、宽撑满；`prepaint` 构造 runs / 选区 / 光标 / 水平滚动（跟随光标，2px 边距、8px 尾部余量）；`paint` 注册 `ElementInputHandler` 并绘制。
- 粘贴：`on_paste`（`PasteCallback`）在剪贴板含图片或 `ExternalPaths` 时经 `PastedMedia` 交宿主 `handle_composer_paste`，否则按纯文本插入（不变量 29）。
- Enter 通过 `cx.defer` + `window_handle.update` 延后调用 `on_enter`（`LightAgent::new` 绑定到 `submit_prompt`），避免借用冲突。

## 12. 测试与验证

> 开发阶段按 `AGENTS.md` 的 0.1 运行应用并查看 `~/.isme/log/` 最近日志即可；本节的 `cargo build --release` / `--selftest` / `cargo test --release` / 截图等仅在用户明确要求时执行。

### 12.1 自动化测试

- `cargo test --release`：110 通过 + 1 忽略（清单见第 8、9 节、5.15 与 5.16，另含 `backup.rs`、`markdown.rs`、`auto_dialogue.rs`、`lac.rs` 与 `cli_center.rs` 各 6 个控制中心单测）。
- `./target/release/isme --selftest`：`selftest.rs`，683 项检查（运行期计数 `Harness.checks`，含群聊内循环断言），全部在 `std::env::temp_dir()` 下 `isme-selftest-<pid>-<nanos>` 临时目录运行并清理，不读用户配置、不调真实 CLI。分组（按输出顺序）：

| 分组 | 覆盖要点 |
| --- | --- |
| 1. `config & helpers` | 会话 ID 形状、默认空状态、4 种 provider 默认值、模型清单与 `supports_model` 对齐、CLI 本地配置模型发现（临时 home/cwd 假配置，含前缀限定 / 去重 / 空配置与 Custom、Legacy 为空）、`normalize`（混合 / 重复 / 越界 / 补空 / 不新增 / `role` trim / `skill_ids` 去重 / `compose_persona_prompt`）、v1 迁移、`unique_default_name`、`save_to` / `load_or_init` 往返与 0700/0600、坏 JSON 回退不覆盖、命令探测、`split_args` / `parse_env` |
| 2. `persistence & skills` | v2→v3 补 id、v4→v5 补 ssh、旧目录迁移、`histories.json` 往返与权限、`Message` 存取转换、`local_distill`、`make_skill`、`sanitize_skill`、`skills.json` 往返、`parse_skill_draft`、`build_distill_prompt_budgeted`、`instruction_block_for`（按选择过滤）、`format_date`、`parse_skill_markdown` / `import_skills_from_files`、`sync_skill_cache_at` 只清托管目录 |
| 3. `validation & invocation` | `validate_bot` 各类拒绝 / 接受（含 4 种 CLI 参数顺序、工具预设、额外参数、会话隔离、SSH 校验与远程命令转义） |
| 4. `cleaner & decoder` | ANSI CSI / OSC 剥离、`\r` / `\r\n` / `\t` 处理、跨块 UTF-8 解码与非法字节替换 |
| 5. `stream decoders` | Pi / Gemini 结构化事件、增量与 Rollback、诊断日志、Lac 尾部统计行过滤、`StreamDecoder` 跨块与纯文本回退 |
| 6. `project scan & diff` | 扫描、预算、主目录忽略目录、树视图、变更统计、文件内容截断、差异行 |
| 7. `file content & highlighting` | 语言识别、三主题 `TokenKind::color`、`FileContent` 截断 |
| 8. `manual workspace selection` | `workspace_override` 可测辅助与路径解析 |
| 9. `new workspace creation` | `create_workspace_dir` 非法名称拒绝、trim、空目录创建、同名拒绝、绑定后 `build_invocation` 使用新目录 |
| 10. `设置 (global defaults)` | `merge_env` 叠加与机器人优先、`effective_bot`（空 `cwd` 跟随、显式保留、远程不进默认目录、全局 env 注入）、`workspace_dir_for`、`validate_global`、`GlobalFile::default()`、`load_global` / `save_global` |
| 11. `fake CLI runs` | 假脚本（pi / gemini / lac 桩）验证参数、`NO_COLOR=1`、无会话标志、输出清理、stderr、退出码、停止、截断、`Finished` 为最后事件 |
| 12. `remote SSH run` | 假 `ssh` + 假远程 CLI：命令拼接、`cd`、`env`、stdin 转发与结果 |
| 13. `structured CLI runs` | 假结构化输出 → `StreamDecoder` → `RunEvent` 端到端流向 |
| 14. `groups & chat logs` | 群名唯一与安全、群聊 md 追加（标题 / 发言者 / 时间戳 / 0700 / 0600）、`read_group_chat`（缺失 / 非法名 / 超长截断）、删除幂等、`normalize` 保留纯群聊、迁移跳过旧 Leader 保留真实机器人与群聊、`reassign_bot_group`（入组 / trim / 目标不存在拒绝 / 移回 / `normalize` 保留） |
| 15. `memory warehouse`（`test_memory`） | 命名与写入路径、完整可复现上下文、同秒不覆盖、列文件夹与计数、新在前、预览等于全文、拒绝穿越与非 `.md`、缺失根返回空、合并提示词差异、160 KB 上限、去外层围栏、合并文档与同秒后缀、删除校验 |
| 16. `harness modules` | 临时 `ISME_CONFIG_DIR` / `ISME_CHECKPOINT_DIR` 覆盖与恢复、路径与时间格式；`tasks` 入队 / 重试 / 状态转换 / 重启恢复 / 取消幂等 / 0600 / 坏 JSON 回退 / 移除；`trigger` cron 校验匹配（区间与步长）/ 占位符 / 装填 / 到期 / 分钟去重 / 失效引用清洗 / 往返；`checkpoint` 路径与哈希 / 跳过隐藏与重型目录 / 差异 / 回滚 / 加载 / 删除；`custom_cli` 校验 / ID 修复 / 往返 / 查找；`ipc` 帮助 / 分发 / socket 往返 |
| 17. `CLI 更新监控`（`test_cli_updates`） | 版本解析比较（含 prerelease）、自检输出提取最新版本、Provider 到官方源与升级命令映射、pending 状态、不支持 Provider 永不报更新、目标去重、旧 `global.json` 自动检查开关迁移 |
| 18. `合并工作台与返回对话`（`test_studio_window`） | 视图名「工作台」、六标签（凝练精华 / 展示自我 / 任务队列 / CLI 更新 / 思维沉淀 / CLI 控制）ID 唯一且 lac 不出现在工作台一级标签、`CLI_CONTROL_TARGETS` 四个平级目标含 Lac CLI 且 key / label 唯一、与聊天页区分、新增界面文案英文覆盖 |
| 19. `CLI token 消耗`（`test_usage_tracking`） | JSON / 文本解析并忽略上下文提示、流式扫描按行提取、字符估算权重、五档色阶与色值、按天与机器人聚合且真实覆盖估算、版本化 JSON 往返与 0600、弹窗文案英文覆盖 |
| 20. `performance fast paths`（`test_perf_optimizations`） | `Cleaner` ASCII 快路径、`Utf8Decoder` 完整块与非法字节慢路径、`UsageScanner` 预筛与一次性 drain、大小写预筛不漏、`diff_counts` 与 `diff_texts` 一致、`highlight_cached` 与 `highlight` 一致且复用 token、版本探测并发排空 300 KB 不死锁 |
| 21. `token-saving policies`（`test_token_saving`） | 预算拆分与总计、每日闸门与推荐配置、精简 Skill 清单不含正文、记忆摘要块与轻量估算、三档成本预设、去重窗口与有界历史、对话裁剪、省 token 版凝练提示词更短、`global.json` 新字段往返与清洗 |
| 22. `reliability & experience`（`test_reliability_and_experience`） | 超时夹取与费用清洗、慢 CLI 超时回收进程组、cron 补偿三策略、内部用量 / 校准 / 今日费用 / 费用闸门、30 天方块含内部任务、`.ismebak` 往返 / 快照 / 路径白名单 / 损坏拒绝、Markdown 解析与上限、全局搜索与摘要、英文词典唯一且 Unicode 升序并覆盖新增文案、状态栏像素与菜单 tag、菜单标签随 Dock 显隐、原生菜单项数与 Dock 开关、`hide_dock_icon` 往返与默认、状态栏与原生菜单英文覆盖 |
| 22.1 `dawnlight colour-blind theme`（`test_dawnlight_theme`） | 默认 Rainbow 非 Dawn、旧 `light` / `dark` 迁到 Dawn、Okabe-Ito 蓝橙状态色互异、十类语法色互异、六段晨光带色值、英文覆盖（移除旧光亮 / 深色词条） |
| 23. `starfield warp theme`（`test_starfield_warp_theme`） | `Theme::Warp` 往返并序列化为 `warp`、调色板与冰蓝强调色、十类语法色互异且与 Dawn 不同、16 个星点坐标与不透明度界内、主题名称与说明英文覆盖 |
| 24. `rainbow realm theme`（`test_rainbow_realm_theme`） | `Theme::Rainbow` 为默认且与 `UiFile::default()` / `theme_index` 一致、往返并序列化为 `rainbow`、调色板与虹紫强调色、十类语法色互异且与 Dawn 不同、7 段彩虹色互异、群聊框三档往返与未知回落 `standard`、三主题 `accent_soft` 非纯白 `surface`、文案英文覆盖 |
| 25. `robot group task dispatch`（`test_group_task_dispatch`） | `parse_mention`（最长名 / 词边界 / 未知回退广播）、`short_summary` 压缩与截断、`completion_reply` 保留多行（超 160 字不截断）与空结果回退、`pick_claimant`（忙碌排除 / @ 定向 / 全员忙排队 / 轮转公平）、`enqueue` 与群任务记录、`group_tasks.json` 0600 往返与损坏回退、旧字段读取忽略、`Claimed` 元数据往返、`TaskSource::Group` 序列化与标签、文案英文覆盖 |
| 26. `group memory warehouse & unique names`（`test_group_context_and_names`） | 沉淀路径与非法群名拒绝、完整记忆不截断且不含聊天话术、连续 30 轮只增不减零裁剪、尾部 512 KiB 边界读取与 12 条 / 6000 字符预算、摘要标题显示 memory 子目录、删除文件与空目录、机器人与群聊名称大小写不敏感唯一 |
| 27. `My Role identities & legacy config`（`test_me_roles_and_legacy_config`） | 每群唯一「我」ID 且与用户发言同权同源、默认关闭入站 webhook、旧配置补齐并保留入站设置与孤立身份清理、旧 `notify_rules` / 出站 `webhook_*` 读取忽略、英文覆盖 |
| 28. `group transcript parsing & search`（`test_group_transcript_parsing`） | 仅规范时间戳头切分消息、正文中 `## 标题` / `# 标题` 留在同一气泡、`collect_search_hits` 可按群聊内容（命中 `group:<id>`，标题含群名与发言人）与群名搜索、`group_chat_gap_to_bottom` 离底距离 |
| 29. `Me name & webhook settings`（`test_me_role_name_and_webhook`） | 改名清洗与回退、自定义名称迁移往返、旧 `tags` 与出站 webhook 字段忽略、弹窗文案英文覆盖与废弃词条移除 |
| 30. `Me inbound webhook`（`test_me_inbound_webhook`） | 每群唯一令牌且默认关闭、环回 URL 构造、令牌清洗与重建、v14→v15 迁移、JSON / 标题 / 来源 / 请求头令牌 / 纯文本解析、错误方法 / 路径 / 超大请求体拒绝、临时端口真实环回 POST 200 并投递、错误令牌 401 不入队、文案英文覆盖 |
| 31. `Me execution queue & w/r bot counts`（`test_me_execution_queue_and_bot_counts`） | `group_bot_counts` 按群单遍统计（忽略未知群）、队列 1000 上限与满额拒绝、多身份隔离、派发关联 / 失败退避 / 执行后出队、逐条删除与删群清理、私有 JSON 往返、英文覆盖 |
| 32. `per-bot periodic group memory read`（`test_group_memory_periodic_read`） | v16→v17 默认 15 轮 / 3600 秒、阈值自定义与持久化、0 回落默认、`MemoryReadStates` 首次读取 / 归零 / 满轮触发 / 未满轮可调阈值 / 1 小时与自定义时间触发 / 同群机器人独立计数、`memory_reads.json` 往返、删群与删机器人清理、上下文读取与英文覆盖 |
| 33. `lac control centre`（`test_lac_control`） | 临时 `lac-home` / `lac-proj` 下配置 `apply_settings` 保留注释与无关表且往返一致、`validate_toml` 拒绝坏语法、全局配置保存与读取（0600）、技能扫描含内置与新建项目技能并可删除、会话列表与记录解析并可删除、日志汇总 / warn-error 筛选 / 清空、9 条 lac 控制中心界面文案在 `EN_TABLE` 中存在 |
| 34. `cli control centre`（`test_cli_center`） | 临时 `cli-home` 下 Gemini settings.json 往返（保留无关键与键顺序、点路径写入、空串删键、非法值拒绝）、Codex config.toml 往返（保留注释与其它表、枚举与数字校验拒绝非法值）、save / load 往返与坏 JSON / TOML 拒绝、Pi 技能与 Codex prompts 扫描 / 读取 / 删除、Pi 与 Codex 会话解析（记录与工具调用摘要）与删除、Codex 日志汇总 / 尾部 / 清空与 Gemini 无固定日志、9 条 CLI 控制中心界面文案在 `EN_TABLE` 中存在 |

假脚本只存在于临时目录并随测试清理；通过打印 `selftest passed: N checks` 并返回 0，失败列出失败项并返回 1。

### 12.2 手工 / 端到端验证经验

- **隔离与权限**：本机 `CGPreflightPostEventAccess=false`、`AXIsProcessTrusted=false`，`CGEvent` 合成键鼠不可用；用 `ISME_CONFIG_DIR=/tmp/<目录> ./target/release/isme` 隔离启动（不做旧目录迁移），或用 `screencapture -x` 目视检查；按需用 `ISME_SKILL_CACHE_DIR` / `ISME_CHAT_DIR` / `ISME_MEMORY_DIR` 隔离，绝不指向真实目录。截图可用 `screencapture -x -l <windowid>`，截图前关闭遮挡窗口并 `open -a` 激活；显示器休眠时先 `caffeinate -u -t 4` 等约 1.8 秒。重启流程：`pkill -x isme` → `rm -rf /Applications/IsMe.app && cp -R dist/arm64/IsMe.app /Applications/IsMe.app` → `open -a /Applications/IsMe.app` → `pgrep -x isme`（终止旧实例产生的后台任务退出码 143 属预期）。
- **E2E 回归清单**：
  - 启动与主题：空配置欢迎页（不展示检测结果，仅「＋ 新建机器人」）、创建页 CLI 卡片与「一键安装」、三主题切换落盘重启保持且装饰无动画、状态胶囊三色。
  - 对话：假 Pi 发送 → `histories.json` 写入 user / assistant、重启恢复、`--append-system-prompt` 带原提示词、`-p --` 带原任务；结构化输出只显示正文与诊断日志，无「思考过程」面板。
  - 清空与 Skill：点清空只弹选择卡（不调 CLI、不改文件）；取消收起；「不生成，直接清空」清空并提示；「生成 Skill 并清空」显示精炼中，成功保存并清空、取消保留原对话；Skill 页启用 / 停用 / 复制 / 两步删除 / `import-skills` 导入（frontmatter 与纯文本）、同名合并、缓存 `SKILL.md` 与 `.isme-skill` 标记及删除后清理；「对话 Skill」默认全选、取消后不注入、清空后重置。
  - 项目面板与键盘：树展开折叠、单击 / 双击打开高亮、横向滚动、改动统计、选择目录 / 恢复、主目录扫描不卡死；`↑` / `↓` 在聊天页循环切换、设置页不触发。
  - 远程与结构化：SSH 远程（假 ssh 或真实远端）命令拼接、远程目录、占位面板、输出与诊断日志；结构化 CLI 假脚本正文与错误日志。
  - 群聊与「我」：创建唯一命名群聊直接进入 `View::GroupChat`（无伪机器人）→ 群内创建假 CLI 机器人 → 发消息写入 `~/.isme/chat/<群名>.md` 并进入 `group_tasks.json` → 空闲成员抢单、接单者回「收到」（`CLAIM_REPLY`，用户消息不重复写）→ 完成后回「执行完毕 · 结果短摘要」；「我」消息经 `dispatch_group_message_as_me` 写入同一 md 并进群任务池，空闲机器人 B 抢单；群记忆每轮追加完整记忆（不写用户消息、「收到」与短摘要）→ 两步删除群聊后成员、历史与 md 一并清理；「我」弹窗可改名、切换入站 Webhook 并保存，群任务回复即使写「推送给我」也不会自动产生「我」消息。
  - 设置：隔离 `ISME_CONFIG_DIR` 写 `global.json`（默认目录指向测试目录、`global_env` 含 `GLOBAL_ONLY` / `SHARED`）→ 显示主题卡片、默认目录、环境变量与 `global.json` 路径 → 空 `cwd` 机器人的项目面板与 `effective_bot` 跟随默认目录、显式 `cwd` 保留 → 假 CLI 实跑可见全局 env 注入且机器人同名 key 覆盖 → 保存校验失败提示且不改磁盘。

## 13. 安全与约束

- **绝不读取或打印凭据**：不读取或打印任何 CLI 的凭据 / 密钥文件；`bots.json` / `global.json` 中的环境变量明文保存，不得打印到日志或文档；启动日志不含凭据或对话内容。
- **不静默安装、不改用户环境**：启动、检测、创建机器人绝不自动安装，不修改 shell 配置、PATH、系统目录或第三方 CLI；仅用户点击「一键安装」时按不变量 53 执行所选 CLI 的官方安装命令并显示结果；应用构建与测试过程不调用真实 CLI（只用 selftest 假脚本或 `/tmp` 假 CLI 桩 / 假 `ssh`），不发起真实模型请求。
- **lac 控制中心边界**：仅在用户点击保存 / 删除 / 执行时改写 `~/.lac` 或项目 `.lac/skills`，配置写入先校验后 0600 原子替换；`install` / `uninstall` 等写操作必经用户点击（卸载与删除类均两段确认）并附加 `--yes`，不自动执行；`api_key` 输入框按敏感字段处理（行为日志脱敏），命令输出只显示到界面不上传；不打印凭据。
- **CLI 控制中心边界**：仅在用户点击保存 / 删除 / 执行时改写 Pi `~/.pi/agent`、Codex `~/.codex`、Gemini `~/.gemini` 内的配置 / 技能 / 会话 / 日志，配置写入先校验后 0600 原子替换；一键安装与删除 / 清空类操作必经用户点击且均两段确认，不自动执行；命令输出只显示到界面不上传；删除路径必须包含 skills / prompts / extensions 或 sessions / chats 组件，防止误删任意文件。
- **不触碰真实用户配置与缓存**：手工 / E2E 测试必须用临时 `ISME_CONFIG_DIR`（按需配合 `ISME_SKILL_CACHE_DIR` / `ISME_CHAT_DIR` / `ISME_MEMORY_DIR`），不改写 `~/Library/Application Support/IsMe/`、旧 `light-agent/`、`~/.isme/skill/`、`~/.isme/chat/`、`~/.isme/memory/`。
- **不留临时调试代码**：交付物不留未请求的调试钩子或样例数据（历史 `ISME_DEBUG_RESIZE` 仅在该环境变量存在时写 `/tmp/isme_resize.log`，默认无副作用，可后续清理）。
- **许可合规**：GPL-3.0-or-later；`LICENSE` 保留 GPLv3 原文，`Cargo.toml` 的 `license`、`README.md`「开源协议」保持一致；新增依赖须与 GPLv3 兼容（MIT / Apache-2.0 / BSD 等可，GPLv2-only 或不兼容代码禁止）。
- **文档、提交与打包纪律**：规则见 `AGENTS.md` 的 0.1（不擅自 `git add` / `commit` / `push`，不创建未要求文档，打包仅用户显式触发）。

## 14. 已知限制与注意点

- **单次非交互调用**：对话区用无新依赖的块级 Markdown 渲染（≤240 块、代码块 ≤16,000 字符，不是完整 CommonMark，不支持表格 / 图片），无工具审批交互 UI；每任务独立子进程且固定独立会话，只发本轮最新文本（含角色 / 提示词 / Skill 前缀），不传历史或任何会话延续参数。
- **多机器人并行**：不同机器人可各自运行 / 精炼（独立槽位与历史），同一机器人仍单任务；后台机器人的项目面板基线只在被选中时建立，其「本轮改动文件」可能提示无基线；并行数不设硬上限，内存随运行 CLI 数与输出上限增长（每机器人各 512 KB stdout / 64 KB stderr 等）。
- **持久化边界**：对话按机器人保留最近 30 条 / 约 1 MB；四个多行字段（`system_prompt`、全局无损 / 压缩合并提示词、定时任务提示词）经 `MultiLineEditor` 编辑，Enter 换行、Cmd+Enter 或「完成」写回表单，再点所在页「保存」生效；Skill 正文上限 20,000 字符。
- **CLI 能力差异**：仅 Pi 支持推理强度（`--thinking`）与工具预设；仅 Pi / Custom 通过参数传系统提示词（其余前置 + `---` 分隔）；仅 Lac / Custom 支持最大轮数；`approval_policies` 当前对全部 Provider 为空（任何非空 `approval_policy` 会被 `validate_bot` 拒绝）；若某 CLI 支持新参数，须同步 `Provider` 能力列表、设置页、`runner::build_invocation`、`launch_run` 注入分支与 selftest。
- **本地精炼 `local_distill`**：确定性的关键词启发式（词项 / 二元组 / 单字重合），不是语义理解——同义改写的追问或未命中锚点关键词的相关内容会被丢弃，而锚点的直接回复始终保留；CLI 精炼的剔除与字数依赖模型，超出由 `parse_skill_draft` 硬截断；调整章节格式、上限或过滤规则须同步 selftest、单测与 `README.md`。
- **Skill 边界**：支持对话精炼与外部 `.md` 导入，管理页不支持界面内手动编辑正文；全局 `enabled` 为总开关，每机器人用 `BotConfig.skill_ids` 独立绑定（缺省跟随全局，可显式空数组），发送时再与本对话「对话 Skill」求交集；「对话 Skill」与「对话记忆」勾选按机器人独立且仅存内存，重启后重置（记忆文件本身所有机器人共享）；删除 Skill 后其它机器人 `skill_ids` 残留 id 不生效，下次保存随草稿清理；缓存托管目录依赖 `.isme-skill` 标记，用户手删后不再自动清理；`refined_by = "import"` 只展示来源，不记录原始文件路径。
- **仅内存的状态**：`theme` / `lang` / `group_box_size` 写 `ui.json`；侧栏宽度、列宽比例、折叠状态、日历月份与范围、输入草稿、对话滚动位置、`clear_choice`、`chat_skill_off`、`chat_memory_*`、`usage_popover` 仅保留在当前进程；各机器人滚动句柄独立，首次打开滚到最新，之后恢复；后台运行只滚自己的句柄。
- **设置与全局项**：全局环境变量明文保存；默认项目目录仅作用于本机且 `cwd` 留空的机器人（远程保留自己的目录，显式目录绑定自身）；修改只影响之后的保存校验、新任务与项目面板刷新，运行中任务保持启动时的目录与环境；`hide_dock_icon` 与费用预算等存 `global.json`（v5），主题存 `ui.json`；合并提示词为空沿用内置说明，附加 Skill 只注入仍启用者，合并仍需同名普通机器人执行。
- **模型下拉扫描**：「CLI 配置模型」为只读、尽力而为的本地扫描——不调用 CLI、不联网；JSON / JSONC / TOML 用手写轻量解析，只覆盖 8.2 列出的常见写法；各 CLI 格式变化须同步 `collect_*`、单测与 selftest；上限 8 MiB / 单 CLI 2000 / 模型名 ≤200 字符且不能含空白；远程机器人无法读取远端配置，只保留 `Provider::models()`；`model_options` 只在进入设置页与展开下拉时刷新。
- **角色 / 提示词 / Skill 绑定**：`role`、`system_prompt`、`skill_ids` 写在单行输入框与胶囊标签中，角色按 `你的角色：{role}` 文本前置（非结构化 system role 切换）；SSH 远程机器人同样把角色与 Skill 随任务传给远端 CLI；同一 Skill 可被多个机器人绑定，解除只影响该机器人。
- **群聊与记录**：群聊名与机器人名均不区分大小写唯一（创建 / 改名 / `normalize` 三处保证）；群名同时作 `~/.isme/chat/<群名>.md` 与 `~/.isme/memory/<群名>/<群名>.md` 的目录名；群聊思维沉淀只增不减（每轮追加完整记忆全文，不压缩、不记聊天），注入只从文件尾部按唯一锚点解析并降级 `## [`，按 ≤12 条 / 6000 字符截断；群聊记录只追加不裁剪（单条 ≤20,000 字符），长期高频会增长；页面展示上限 4 MiB / 200,000 字符（超限提示，用「聊天文件打开」看全文）；群聊页没有清空按钮，只有删除群聊会删记录文件；Skill 精炼不写群聊 md；群内只记用户消息一次、接单「收到」与最终答复（含失败 / 中断占位），不记 stderr 或重复用户消息。
- **思维沉淀**：每轮任务与每次合并都追加新记录（`<机器人>/<yyyyMMdd>/<机器人>_<时间>.md`），不覆盖、不自动清理；界面不能编辑，勾选删除立即生效不可恢复；普通任务记一条（群任务会记、Skill 精炼不记）；预览单文件 ≤512 KiB、单目录 ≤500 项；远程任务不记录本机改动文件；同秒 `-2`…`-99`，不跟随符号链接，拒绝隐藏文件与非法路径。合并需同名且 CLI 可执行的机器人（被删 / 改名后不支持）、至少 2 份、合计 ≤160 KiB，压缩比例由提示词约束。对话喂给 AI：面板列出全部机器人文件夹（旧版直接放机器人文件夹下的记忆不进入该面板，仍可浏览 / 合并 / 删除）；单次合计 ≤160 KiB、单份 ≤512 KiB，超限报错不启动；只前置到本轮任务文本，不写历史、不改文件；勾选仅存内存；旧记忆不会自动迁移进日期子目录。
- **展示自我**：模块机器人独立存 `boss.json`，不进 `bots.json`、不出现于聊天 / 群聊，配置入口复用完整设置页；需先保存并确保其 CLI 可用；日历只按天选范围（仅留进程），重启回到今天单日；材料为勾选的 `~/.isme/memory` 全部文件原文 + 所选日期内 `~/.isme/chat/*.md` 群聊对话（按时间戳块日期过滤），至少勾选一份，单次 160 KiB 预算，超额按序跳过并注明；只读调用只取 stdout，取消 / 失败 / 空输出不写文件；报告名留空用范围，重名追加数字；存 `~/.isme/report/sb/boss`（`ISME_REPORT_DIR` 可覆盖根），预览 ≤512 KiB；生成不写历史 / `bots.json` / 思维沉淀；候选文件与报告均两步删除（仅普通 `.md`，删当前预览后切最新或清空）。
- **lac 控制中心**：只编辑全局 `~/.lac/config/config.toml`（项目 `.lac/config.toml` 仅展示路径，由 lac 自身读取覆盖），技能删除只针对自定义技能目录且路径须含 `skills` 组件（内置技能拒绝删除）；TOML 校验为逐行轻量校验（不保证拒绝全部语义错误），`set_toml_key` 保留其它表与注释但会重写命中键所在行；配置 / 技能正文读取上限 1 MiB、日志单文件 64 MiB，命令 30 秒超时且输出每路 512 KiB；会话记录最多 200 条、日志最多 40 条（摘要 160 字符）；配置保存后需 lac 下次启动才生效。
- **CLI 控制中心**：按各 CLI 真实配置面编辑（Pi settings.json 6 项、Codex config.toml 根级 15 项、Gemini settings.json 点路径 13 项），未列出的键不影响也不展示；JSON 保留原有键顺序（`preserve_order`）、TOML 复用 lac 轻量校验与逐键写入（会重写命中键所在行）；配置与技能正文读取上限 1 MiB、会话文件 64 MiB（最多 200 个 / 200 条记录）、日志尾部 48 KiB、命令 30 秒超时 / 安装 300 秒超时；Gemini 无固定运行日志目录（调试日志由 `GEMINI_DEBUG_LOG_FILE` 决定）；会话解析覆盖三种 JSONL 的常见记录形态，格式变化须同步 `cli_center.rs` 单测与 selftest；配置保存后需重启对应 CLI 才生效。
- **双栏滚动边界**：报告预览与左栏历史各自记录上一事件后的真实偏移作为边界依据（不能用 `offset − delta` 反推，GPUI 会 clamp），到顶 / 到底后放行给外层页面；所有 `set_offset(point(0, 0))` 归零点同步清零追踪值（不变量 33）。
- **项目面板预算**：12,000 条目 / 250 ms / 目录树 2,500 项 / 无深度上限 / 主目录忽略重型目录，超大目录的树与统计可能不完整；远程机器人不在本地显示远程文件树与内容。
- **仅 macOS**：移植需替换 `gpui-platform` 配置、`WindowAppearance`、进程组 / 信号（`process_group`、`libc::kill`）、`std::os::unix` 权限 API 与打包脚本；状态栏与 Dock 显隐依赖 `menubar.rs` 的 `objc2-app-kit`，非 macOS 下菜单安装为空操作。
- **发布产物**：ad-hoc 签名、未公证；`scripts/package_macos.sh` 依赖 `swift` / `sips` / `iconutil` / `hdiutil` / `codesign`，安装脚本依赖 `osascript` / `PlistBuddy` / `mdfind` / `ditto` / `lsregister` / `xattr` / `open`（权限不足经管理员授权）。
- **文档同步**：增删或重命名关键 UI 元素 ID、增删设置字段时同步更新 `README.md`、`DEVELOPMENT.md`、`AGENTS.md` 与 `CHANGELOG.md`；修改任一 JSON 结构（见 8.1 表）时递增对应版本常量，并在加载 / `normalize` 中提供向后兼容迁移。
