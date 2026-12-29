# AGENTS.md — IsMe 开发与代理指南

> 面向接手或修改本项目的开发者与编程代理：记录必须遵守的规则、关键不变量、架构入口、UI 元素 ID 与验证方式。面向用户的功能说明、参数表格见 [README.md](README.md)。

**怎么用这份文档**

| 你要做什么 | 先看哪里 |
| --- | --- |
| 每次动手前（必读） | 第 0 节（工作规则 / 规范 / 版本号）→ 第 6 节（关键不变量） |
| 找代码位置 | 第 4 节（模块地图）→ 第 5 节（运行时架构，按子系统） |
| 改界面 / 加按钮 | 第 7 节（视图与元素 ID）→ 5.11（主题与视觉） |
| 改配置结构 | 第 8 节（配置模型与迁移）→ 第 6 节相关不变量 |
| 验证与排障 | 第 2 节（快速命令）→ 第 12 节（测试与验证）→ 5.18（启动日志） |
| 交付前自查 | 第 0 节规则 → 第 13 节（安全约束）→ 第 14 节（已知限制） |

**仓库速览**：Rust（edition 2024）+ GPUI 0.3.0 的 macOS 原生桌面应用；约 60,941 行（`src/main.rs` 27,474 行）；当前版本 `2.12.20`（以 `Cargo.toml` 为准）；`EN_TABLE` 1281 条；单元测试 64 通过 + 1 忽略；`--selftest` 750 项。项目原名 lah，现名 **IsMe**（包名 / 二进制 `isme`，窗口标题 `IsMe`，app_id `dev.isme.app`）；仓库目录在本机为 `~/GitHub/lah`（历史路径 `~/Projects/light-agent`）；旧环境变量 `LIGHT_AGENT_CONFIG_DIR` 与旧配置目录仅用于兼容迁移。

## 目录

- [0. 核心工作规则（最高优先级，必须遵守）](#0-核心工作规则最高优先级必须遵守)
  - [0.1 命名、注释与格式化规范](#01-命名注释与格式化规范必须遵守)
  - [0.2 版本号迭代规则](#02-版本号迭代规则必须遵守)
  - [0.3 当前版本与版本历史](#03-当前版本与版本历史)
- [1. 项目定位与功能边界](#1-项目定位与功能边界)
- [2. 快速命令](#2-快速命令)
- [3. 技术栈与发布配置](#3-技术栈与发布配置)
- [4. 模块地图](#4-模块地图)
- [5. 运行时架构](#5-运行时架构)
- [6. 关键不变量（修改代码前必读）](#6-关键不变量修改代码前必读)
- [7. UI 视图与关键元素 ID](#7-ui-视图与关键元素-id)
- [8. 配置模型与迁移（`config.rs`）](#8-配置模型与迁移configrs)
- [9. skills.rs 要点](#9-skillsrs-要点)
- [10. runner / stream / project / highlight 要点](#10-runner--stream--project--highlight-要点)
- [11. input.rs（TextInput）要点](#11-inputrstextinput要点)
- [12. 测试与验证](#12-测试与验证)
- [13. 开发约束与安全要求](#13-开发约束与安全要求)
- [14. 已知限制与后续注意点](#14-已知限制与后续注意点)

## 0. 核心工作规则（最高优先级，必须遵守）

1. **改完就运行一次**：每次完成代码修改，先 `cargo fmt`，再运行应用（开发阶段 `cargo run`，或 `cargo build` 后启动 `./target/debug/isme`，建议配合临时 `ISME_CONFIG_DIR` 与超时，避免干扰真实配置）。运行成功即进入收尾；运行失败则读取 `~/.isme/log/` 下文件名时间最近的 `isme_yyyyMMddHHmmss.log`（每次启动都会新建），按报错修复后重跑，直到启动成功。`cargo test` / `--selftest` / 截图 / 隔离 UI 核对仅在用户明确要求时执行。打包后若用户反馈运行失败，请用户上传最近的启动日志内容。
2. **默认收尾流程**：规则 1 通过后，同步完善 `README.md` 与 `AGENTS.md`（功能说明、操作流程、UI 元素 ID、数据结构版本、模块行数、不变量等），按 0.2 节把 `Cargo.toml` 版本号 +1（同步 `Cargo.lock` 中 `isme` 包版本），最后简要汇报改动、运行结果与文档更新。不主动打包。
3. **打包只由用户显式触发**：只有用户明确说「打包」时才执行 `scripts/package_macos.sh`（默认 `arm64`；本机为 x86_64 时用 `RUSTC=/opt/local/bin/rustc bash scripts/package_macos.sh x86_64`）。不要因「代码改完了」顺手重打 DMG。
4. **不动用户未要求的东西**：不执行 `git add` / `commit` / `push`；不创建用户未要求的文档；文档变更仅限用户明确要求的 `README.md` 与 `AGENTS.md`。
5. **编码规范**：新增与修改的代码必须遵守 0.1 节（类型类大驼峰，其余 snake_case，`cargo fmt`，每个函数带中英双版 `///` 文档注释）。
6. **每个函数必须有中英双版注释**：所有函数与方法（自由函数、`impl` 方法、trait 实现方法、`#[test]`、selftest 分组函数）都必须有两行 `///` 注释——中文在前、英文在后、放在属性之上；缺失视为未完成，详见 0.1。
7. **每次迭代版本号必须 +1**：每交付一次用户请求（无论改多少文件、包含几个子需求、是否只改文档），都按 0.2 节规则递增 1（当前 `2.12.20`，下一次 `2.12.21`）；`Cargo.toml` 的 `version` 与 `Cargo.lock` 中 `isme` 包版本保持一致。

### 0.1 命名、注释与格式化规范（必须遵守）

**命名**

- **大驼峰（UpperCamelCase）**：`struct`、`enum`、`trait`、类型别名、枚举变体、泛型参数，如 `LightAgent`、`BotConfig`、`MemoryRecord`、`MergeMode`、`View::Studio`、`ChangeKind::Modified`。
- **snake_case**：函数 / 方法 / 变量 / 字段 / 模块名，遵循 Rust 官方风格（`launch_run`、`write_memory_record`、`memory_dir`、`skill_ids`）；不得改成 camelCase。
- **SCREAMING_SNAKE_CASE**：常量与静态量（`MAX_MEMORY_ENTRIES`、`STDOUT_CAP`、`AVATAR_COLORS`）。
- **文件名 / 模块文件**：snake_case（`main.rs`、`memory.rs`、`selftest.rs`）。
- **缩写**：不使用无意义缩写（`cfg` / `mgr` / `usr`）；仅保留既有 UI 样式 helper 的历史命名（`btn_ghost`、`btn_primary`、`btn_subtle`、`pal()`）。

**注释（中英双版，每个函数都要有）**

- 每个 `fn` 都必须有 `///` 文档注释，无例外（含 trait 实现、`#[test]`、selftest 分组函数）。
- 固定两行：中文在前、英文在后，语义对应，描述「做什么」；英文首字母大写、以句号结尾。

  ```rust
  /// 中文功能描述（一句话，说明做什么）。
  /// English description of what it does.
  ```

- 文档注释放在属性（`#[test]`、`#[allow(...)]`）之上；修改函数行为时同步更新；大段逻辑内部可用普通 `//` 说明。

**格式化**

- 全仓库以 `cargo fmt`（rustfmt 默认配置，无 `rustfmt.toml`）为准；交付前必须保证 `cargo fmt --check` 无差异，并保持 `cargo clippy --all-targets -- -D warnings` 零警告。
- 全部源码已通过 `cargo fmt`，所有 `fn` 均已补齐双语注释；`skills.rs` 复用 `config::clip_chars`，不再保留重复实现。

### 0.2 版本号迭代规则（必须遵守）

- **唯一来源**：`Cargo.toml` 的 `[package] version`（`Cargo.lock` 中 `isme` 包版本同步）；不要在源码另立版本常量。发布产物 `dist/IsMe-<version>-<arch>.dmg` 自动取自该字段。
- **每次迭代 +1**：一次用户请求的完整落实（含纯文档 / 配置改动）递增 1 次；不得跳过、停滞、回退或多加。
- **三段式 `主.次.修订`，每段 `0`–`25`，满 `25` 再加一即进位归零**（等价 26 进制计数器）：
  1. 末段 +1：`1.0.1` → `1.0.2`
  2. 末段为 `25`：`1.0.25` → `1.1.0`
  3. 中段与末段均为 `25`：`1.25.25` → `2.0.0`
  4. 任何一段不得出现 `26` 及以上（`1.0.26`、`1.26.0` 非法）。

  | 当前 | 下一次 | 当前 | 下一次 |
  | --- | --- | --- | --- |
  | `1.0.24` | `1.0.25` | `2.9.25` | `2.10.0` |
  | `1.0.25` | `1.1.0` | `2.12.24` | `2.12.25` |
  | `1.25.25` | `2.0.0` | `2.12.25` | `2.13.0` |
  | `2.8.25` | `2.9.0` | `2.25.25` | `3.0.0` |

- **编译期校验**：`src/main.rs` 顶部 `const _: () = assert!(assert_valid_version(env!("CARGO_PKG_VERSION")))` 校验三段均在 `0`–`25`，越界即编译失败。

### 0.3 当前版本与版本历史

- **当前版本 `2.12.20`**：重写并精简本文件（AGENTS.md）——补充目录与场景索引、压缩版本示例表与逐版本长日志、更新过期数字与界面描述，核心规则、78 条不变量、UI 元素 ID、配置模型与验证要点全部保留。
- 上一版本 `2.12.19`：修复「报告历史与预览」滚动到内部底部后外层页面卡死的问题——GPUI 会 clamp 滚轮偏移，原 `offset - delta` 反推永远误判「未到底」，现以 `boss_preview_last_offset_y` / `boss_report_list_last_offset_y` 记录真实偏移做边界放行，左栏列表同步改为边界放行。
- 更早版本的逐版功能记录见 `README.md` 的功能亮点列表（按版本倒序），不在本文件维护完整历史。

## 1. 项目定位与功能边界

### 1.1 目标与基础设定

- **唯一核心目标**：尽可能少占内存的 macOS 原生 agent 桌面应用（Rust + GPUI）；不内置模型、不做网络代理，只以非交互方式调用外部 CLI。
- **支持的外部 CLI（17 种，顺序即创建页顺序）**：Pi、DSH、Qoder、Claude Code、WorkBuddy CLI、Codex、Gemini、Qwen、Kimi、OpenCode、Aider、Cursor、Copilot、Goose、Crush、Amp、Continue（`Provider::ALL`）。
- **机器人与群聊**：不预置机器人，只有用户点击「新建机器人」并选定 CLI 才产生一个（同一 CLI 可有多个独立机器人）。可创建唯一命名的群聊（`config::Group`，无 `leader_id`、不生成伪机器人），机器人通过 `BotConfig.group_id` 归属群聊，侧栏按群聊分组展示成员；可在群聊标题「＋」直接新增成员机器人，或在机器人设置页「所属群聊」调整归属（草稿 → 保存时 `config::reassign_bot_group` 校验落盘；「恢复默认」保留当前群聊）。
- **开源协议**：GPL-3.0-or-later（`Cargo.toml` `license` 字段、根目录 `LICENSE`，Copyright (C) 2026 IsMe contributors）。
- **界面语言**：默认简体中文；「设置 → 语言 / Language」点选 `lang-zh` / `lang-en` 作为草稿（`ui_lang_draft`），点 `save-language` 写入 `ui.json` 的 `lang`，**下次重启生效**。中文原文即词典键：`i18n::t` / `trf!` / `i18n::localize` 在英文模式查 `i18n_en::EN_TABLE`（严格 Unicode 升序、二分查找、缺失回退中文）；输入框占位符按语言渲染；`input::is_sensitive` 同时识别中英文敏感词；日志与内部标识不翻译。
- **界面主题（三套，均无定时器与常驻动画）**：默认「彩虹国度」`Rainbow`（珠光淡紫底 + 鸢尾紫强调，七段柔色彩带 `rainbow_ribbon`）；「黎明曙光」`Dawn`（色盲友好 Okabe-Ito 蓝/橙，暖象牙底，六段静态晨光带 `dawn_horizon`）；「星空跃迁」`Warp`（深青靛空底 + 极光青，静态星云 `warp_starfield`）。圆角放大（控件 `rounded_lg` 8px、卡片 `rounded_2xl` 16px），卡片 / 气泡 / 主按钮用 `soft_shadow` 与 `accent_gradient`；输入框配色经 `input::set_theme_colors` 随主题同步；原生窗口外观 `WindowAppearance` 随主题切换；主题与语言存 `ui.json`。
- **可拖拽分栏**：侧栏宽度（180–420，默认 236，可折叠为 56px 窄栏）、目录树列宽（160–560，默认 260）、右侧列宽（默认窗口 1/3，最小 360px，18%–60%）、思考面板高度（默认右侧 45%，20%–75%）。
- **键盘与状态**：聊天页 `↑` / `↓` 在机器人之间循环切换（仅 `View::Chat`，首尾相连；由 `SelectPrevBot` / `SelectNextBot` 动作承载，`input.rs` 不得占用这两个键）；状态胶囊按 `StatusTone::{Ready, Busy, Error}` 三色（绿 / 黄 / 红，Dawn 主题下为蓝 / 橙体系）。

### 1.2 功能清单（核心语义；实现细节见第 5 节）

- **完整 Bot 设置**（`View::Settings`）：所属群聊、身份（名称 / 文字头像 + 6 种配色，或卡通头像 `avatar_style = cow | horse`）、SSH 远程执行、运行环境（命令 / 工作目录 / 环境变量 / 额外参数）、模型（下拉选择，含「CLI 默认」、CLI 命令动态读取的模型、CLI 本地配置模型）、推理强度、权限 / 审批 / 工具规则、完成后通知（自我对话）、角色 / 系统提示词 / 绑定 Skill、最大轮数。字段按 `Provider` 能力方法（`supports_model` / `supports_system_prompt` / `supports_max_turns` / `supports_tools_preset`）显隐。`cwd` 留空 = 跟随全局默认目录；`env` 与全局环境变量叠加（机器人同名优先）。外观主题、群聊框大小与语言在「设置」页，不在机器人设置页。
- **每个机器人独立的角色、提示词与 Skill 绑定**：`role` / `system_prompt` / `skill_ids` 按机器人写入 `bots.json`；`role` + `system_prompt` 经 `config::compose_persona_prompt` 合成角色设定块。支持系统提示词的 CLI（Pi / Qoder / Claude / WorkBuddy / Qwen / Goose）走系统提示词参数；其余（含 DSH）前置到任务文本并用 `---` 分隔。`skill_ids` 缺省（`None`）跟随全局已启用 Skill，`Some(list)` 只使用列表内 Skill（空数组 = 不绑定）；设置页点任意 Skill 即转为显式绑定，可点「恢复跟随全局」清除。
- **Skill 管理与导入**：工作台「凝练精华」标签支持查看、启用 / 停用、复制、两步删除、导入外部 `*.md`（仅文件、可多选、校验扩展名与非空、支持 YAML frontmatter，否则取文件名 / 首个标题 / 首段）。每次保存同步缓存到 `~/.isme/skill`，只清理带 `.isme-skill` 标记的陈旧托管目录。
- **对话 Skill 选择**：输入区上方「对话 Skill」行列出当前机器人可用的已启用 Skill（`skill_ids = Some` 时限列表内，否则全部已启用），按机器人各自记住本对话临时取消的集合 `chat_skill_off`（仅内存，缺省全选）；发送时只注入「绑定 + 已启用 + 本对话选中」的 Skill。
- **清空前先选择是否生成 Skill**：「Skill 凝练」不立即清空或调 CLI，先弹出选择卡（`clear_choice`）：「取消」/「不生成，直接清空」（写盘清空、不调 CLI）/「生成 Skill 并清空」（一次性只读精炼，成功保存并清空；可取消，取消保留原对话）。精炼提示词只围绕对话最开始的主题、剔除无关内容，只输出紧凑 JSON（名称 ≤20、描述 ≤60、正文 ≤800 字符；`parse_skill_draft` 硬截断）；本地回退 `local_distill` 为确定性启发式。
- **思考过程**：右侧「思考过程」默认收起，点击展开 / 收起；按机器人保存在 `thinking.json`（类型 `run / thought / tool / notice / error`），不截断（单条思考 128 KB 上限）；支持整体 / 逐条复制与按机器人清除；运行失败且无明细时自动补错误卡片。
- **对话与消息**：每机器人独立历史（`histories.json`，`HISTORY_MAX_MESSAGES = 30`、`HISTORY_MAX_BYTES = 1 MB`）；用户与助手消息均支持复制（`copy-user-{i}` / `copy-assistant-{i}`），错误日志可单独复制（`copy-assistant-log-{i}`）；聊天头部可「导出对话」（配置目录 `export/`）。每次任务均为独立会话：只发送本轮最新任务（含角色 / 提示词 / Skill 前缀），不拼接历史、不传会话延续参数。
- **附件（单聊与群聊共用）**：输入区 📎 上传按钮与 Cmd/Ctrl+V 粘贴图片 / 复制文件；图片保存到 `~/.isme/attachments/pasted-YYYYMMDDHHMMSS.<ext>`，校验普通文件、≤64 MB、去重、最多 10 个；发送时把附件本地绝对路径按「图片 / 文件」清单追加到提示词（仅附件无文字也可发送）；SSH 远程目标拒绝；提示「已添加 N 个附件」按当前挂载数量实时统计，为 0 不显示。
- **项目进度面板**：目录树 + 文件内容查看（语法高亮）+ 相对基线的改动统计；基线在后台线程捕获（提交时与进程启动一起），扫描有预算（12,000 条目 / 250ms / 主目录跳过重型目录 / 目录树 2,500 项）；支持新建空工作空间目录；远程机器人不扫描本地，显示占位说明。
- **微信群聊**：`View::GroupChat`，页内成员条、按「时间 · 发言者」解析的消息气泡、群输入框、「聊天文件打开」与群聊管理弹窗。群内每条消息只由一个空闲成员抢单执行（`@机器人名` 可定向），完成后在群里回复「执行完毕 · 完整结果」；用户发言与最终答复追加到 `~/.isme/chat/<群名>.md`（`ISME_CHAT_DIR` 可覆盖，0700 / 0600），200ms 轮询实时刷新；自动跟随最新消息，用户上滚后暂停贴底并显示回到底部箭头。删除群聊两步确认，只删群聊与其 md，成员机器人保留并移回「不加入群聊」。读取旧 `bots.json` 自动跳过 `provider: "leader"` 伪机器人。
- **「我」身份与 Webhook**：每个群聊至多一个「我」（`MeRole`，可改名）；出站 Webhook 可把「我」的消息 POST 到外部 URL；入站 Webhook 仅监听 `127.0.0.1`（默认端口 18765，`ISME_WEBHOOK_PORT` 可覆盖，占用时回退临时端口并写 `~/.isme/webhook.port`），外部携带令牌 POST 即等同「我」发言进入群任务池（环回监听、令牌鉴权、64 KiB 请求体、6000 字符、16 并发、3 秒超时）。「我」的每条消息先进入按身份隔离的持久化执行队列 `me_queues.json`（每身份上限 1000、FIFO），由 200ms 轮询在群内有空闲机器人时派发，保证最终执行。
- **转发给「我」**：只由机器人自己的「完成后通知（自我对话）」规则绑定 `to_me_id` 触发，不由群聊回复文本或我标签启发式转发。
- **机器人自我对话（完成后通知）**：设置页为每个机器人配置到其他机器人或群聊「我」的出边（`NotifyRule { id, from_bot_id, to_bot_id, to_me_id, template, enabled, stop_keyword }`，同一来源到同一目标唯一）。仅来源任务成功完成（`RunStatus::Done`）时按模板（占位符 `{from}` `{to}` `{task}` `{result}` `{detail}`）派发到目标机器人下一轮运行（目标空闲槽位，不阻塞其它机器人）。规则可配触发条件（`trigger_keyword`）与停止条件（`stop_keyword`）：停止条件命中任一关键词只拦截本次通知（不改 `enabled`、不写盘、不影响其它对话与其它规则）。防循环：`chain_used` 规则 ID 列表沿链传递，同一规则在一条链中最多一次，最多 16 跳（`NOTIFY_MAX_CHAIN`）。删除机器人 / 群聊同步清理规则与队列。
- **全局设置（`View::Global`，`global.json` v5）**：外观主题、语言、默认项目目录 `default_cwd`、全局环境变量 `global_env`、记忆合并提示词与附加 Skill（无损 / 压缩各一）、CLI 更新检查开关、省 Token 策略（`lean_context` / 单请求与每日 token 预算 / 内部任务机器人 / 重复提交去重 / 输入输出单价 / 每日费用预算）、Dock 图标显隐（`hide_dock_icon`）、备份与迁移、启动日志入口。所有全局值只作用于运行时克隆、保存校验、项目面板与记忆合并，绝不写回 `bots.json`。
- **思维沉淀**：每轮普通机器人任务结束（完成 / 失败 / 取消 / 通道意外关闭）由 `write_memory_record` 追加一条记忆到 `~/.isme/memory/<机器人文件夹>/<日期 yyyyMMdd>/<机器人文件夹>_<创建时间>.md`（`ISME_MEMORY_DIR` 可覆盖，目录 0700、文件 0600，`create_new` 不覆盖，同秒 `-2…-99`）。记录八节完整工程上下文；工作台「思维沉淀」标签可浏览、预览、勾选多选；文件夹内至少 2 份 `.md` 可用同名普通机器人做「无损合并 / 压缩合并」；可两步确认删除所选文件与空文件夹。输入区「对话记忆」按机器人独立选择任意机器人的记忆喂给 AI（开关与勾选按 `bot.id` 存内存，重启清空；单份 ≤512 KiB、合计 ≤160 KiB，超限报错不启动）。
- **展示自我模块**（工作台「展示自我」标签，`boss.json` 独立配置）：按天在日历上选时间范围（单击单日，再点更晚日期成起止范围），可选填报告名称（留空用时间范围，重名自动追加数字不覆盖），勾选 `~/.isme/memory` 下任意文件并自动带上所选日期内的群聊对话作为材料（合计 160 KiB 预算，超额跳过并注明；无材料报错），由模块独立机器人以一次性只读调用生成 Markdown 报告存到 `~/.isme/report/sb/boss/`（`ISME_REPORT_DIR` 可覆盖根目录，0700 / 0600）。「报告历史与预览」为左列表 + 右预览双栏，两栏共用高度并可各自独立滚动、到边放行给页面；支持两步删除报告（候选思维沉淀文件也可逐条两步删除）。
- **本地 harness 调度层**（工作台「任务队列」标签）：任务模板与 cron 定时（`schedules.json` v2，五段 cron 与 `every:N`，错过补偿 `skip / once / all`）、持久化任务队列 `tasks.json`（手动 / 通知 / 定时 / 命令行，重启恢复、重试上限 3）、任务前检查点快照与一键回滚（`checkpoints.json`）、自定义声明式 CLI（`custom_clis.json`，≤30 条）、单实例 CLI IPC（`isme.sock`：`--help` / `ping` / `list` / `status` / `run <机器人> <任务>` / `cancel <任务ID>`）。工作台另有「CLI 更新」标签：再检查、自动检查开关与逐 CLI 更新按钮（只查版本，显式点击才升级）。
- **CLI token 消耗**：`usage.json`（v2）按本地日期与机器人聚合；优先解析真实 usage，解析不到估算并标「估算」；弹窗（根层遮罩）显示近 30 天方块热力图（白 / 灰 / 绿 / 黄 / 红）与当日明细，可切换全部或单机器人；只保留 30 天，超期自动清空。
- **省 Token 策略**：默认关闭；`lean_context` 精简注入（Skill 清单代替全文、记忆摘要块）；发送前预算闸门（单请求 / 每日 token 与每日费用，自动触发与人工请求区分）；内部任务机器人；重复提交去重（5 秒窗口）；成本档位预设。
- **缺失 CLI 的处理**：显示官方安装指引、命令、文档链接、「一键安装」「复制命令」「重新检测」。仅用户点击「一键安装」时在后台经 `/bin/sh -c` 执行 `Provider::install_command()`，完成后自动重检并展示摘要；启动 / 检测 / 创建机器人绝不自动安装，也不修改 shell 配置、PATH 或系统目录（DSH / Kimi 无安装命令，只展示说明）。
- **其它体验**：全局搜索（侧栏「搜索」`open-global-search`，覆盖机器人、群聊、消息等）、配置备份与迁移（`.ismebak`，导出 / 导入前快照与校验）、macOS 状态栏图标与菜单、原生应用菜单、Dock 图标显隐、对话 Markdown 块级渲染（标题 / 列表 / 引用 / 代码 / 分隔线 / 段落）、系统提示词等长文本的多行编辑浮层。
- **持久化一览**：全部位于 `~/Library/Application Support/IsMe/`（`ISME_CONFIG_DIR` 可覆盖）：`bots.json`（v17）、`histories.json`（v1）、`skills.json`（v1）、`thinking.json`（v1）、`ui.json`（v1）、`global.json`（v5）、`boss.json`（v1）、`tasks.json`（v1）、`schedules.json`（v2）、`checkpoints.json`（v1）、`custom_clis.json`（v1）、`usage.json`（v2）、`group_tasks.json`（v1）、`me_queues.json`（v1）、`memory_reads.json`。数据目录：`~/.isme/` 下的 `skill/`（`ISME_SKILL_CACHE_DIR`）、`chat/`（`ISME_CHAT_DIR`）、`memory/`（`ISME_MEMORY_DIR`）、`report/sb/boss/`（`ISME_REPORT_DIR` 覆盖根目录）、`attachments/`（`ISME_ATTACHMENT_DIR`）、`log/`、`export/`。除特别说明外，配置 JSON 经 `config::write_private_json` 原子写入（目录 0700 / 文件 0600）。
- **发布产物**：`scripts/package_macos.sh [arm64|x86_64]` 生成 `dist/IsMe-<version>-<arch>.dmg`；DMG 内含 `IsMe.app`、`Applications` 链接、`安装 IsMe.command`（`scripts/install_from_dmg.sh`）与 `安装说明.txt`。安装脚本检测 `/Applications/IsMe.app` 以及 `/Applications`、`~/Applications`、`~/Downloads`、`~/Desktop` 与 Spotlight 中 bundle id 为 `dev.isme.app` 或可执行文件名为 `isme` 的重复副本，已存在时弹「取消 / 替换」对话框；确认后退出正在运行的 `isme`、备份并替换 `/Applications/IsMe.app`（权限不足时请求管理员密码，失败回滚）、其它副本移到废纸篓、刷新 LaunchServices 与 Dock / 启动台并可打开新版本；取消则不做改动，配置与数据不受影响。图标源图 `assets/app-icon-1024.png` 由 `scripts/make_icon.swift` 生成。

## 2. 快速命令

```sh
cd ~/GitHub/lah
source "$HOME/.cargo/env"                 # 非交互 shell 中先加载 cargo
cargo build --release                    # 构建，产物 target/release/isme
./target/release/isme                    # 运行 GUI
./target/release/isme --selftest         # 隐藏自检：750 项，退出码 0 为通过
cargo test --release                     # 58 个单元测试：57 通过 + 1 忽略
cargo fmt --check                        # 格式检查
cargo clippy --all-targets -- -D warnings # 零警告检查
bash scripts/package_macos.sh arm64      # 打包 Apple Silicon DMG
bash scripts/package_macos.sh x86_64     # 打包 Intel DMG
swift scripts/make_icon.swift assets/app-icon-1024.png   # 重新渲染图标源图

# 主窗口运行时可用的单实例 CLI 子命令（与 GUI 共享任务队列）
./target/release/isme --help
./target/release/isme ping
./target/release/isme list
./target/release/isme status
./target/release/isme run <机器人名或ID> <任务文本>
./target/release/isme cancel <任务ID>
```

- 当前环境：macOS 15.8.5 x86_64、仅 Command Line Tools、Rust 1.100.1（edition 2024）。`gpui 0.3.0` 需要 1.100.1 稳定版工具链；若 PATH 选到更旧工具链，用 `RUSTC=/opt/local/bin/rustc` 或 `RUSTUP_TOOLCHAIN=1.100.1`。打包脚本会自动 `rustup target add` 缺失目标。
- 当前仓库尚无 git commit（所有项目文件 untracked）；只有用户明确要求时才提交。
- 修改代码后，正在运行的应用需重启才生效（`/Applications/IsMe.app` 是本机安装副本；默认收尾流程不重启、不截图）。

## 3. 技术栈与发布配置

`Cargo.toml` 依赖刻意精简：

- `gpui = { version = "0.3.0", default-features = false }`；macOS 目标另加 `gpui-platform`（包名 `gpui_platform` 0.3.0，`default-features = false`，仅开 `font-kit` 与 `runtime_shaders`；后者让着色器运行时编译，只需 CLT，不需要完整 Xcode 的 metal 编译器）。
- `async-channel 2.5`（运行事件通道）、`libc 0.2`（进程组信号与本地时间）、`serde` / `serde_json 1`（各类 JSON 读写）；`menubar.rs` 用 `objc2-app-kit`（强类型绑定，见不变量 65）。
- 未引入 `uuid` / `rand`：`config::new_session_id()` 用时间、pid、原子计数器与 splitmix64 风格混合生成 UUID v4 形状的 36 字符 ID（机器人、群聊 / 规则、Skill 共用）。

`[profile.release]`：`opt-level = "z"`、`lto = true`、`codegen-units = 1`、`panic = "abort"`、`strip = true`。当前 x86_64 发布二进制 8,699,392 字节（约 8.30 MB）。

`.cargo/` 内为 registry 镜像配置（rsproxy，本机环境）；`.gitignore` 仅忽略 `/target`。`dist/`、`assets/`、`scripts/` 均为项目内容。

## 4. 模块地图

共 59,380 行（`wc -l src/*.rs`，随迭代变化，以实际为准）：

| 文件 | 行数 | 职责与关键符号 |
| --- | --- | --- |
| `src/main.rs` | 27,474 | `LightAgent` 状态机、全部 GPUI 视图与事件：`View` 路由、侧栏、聊天页、设置页、创建页、工作台（`render_studio` 分发 Skills / Boss / Tasks / CliUpdates / Memory 五标签）、群聊页、主题调色板（`pal()` / `palette_for` / `dawn_horizon` / `warp_starfield` / `rainbow_ribbon` / `soft_shadow` / `accent_gradient`）、`trf!` 宏、运行提交与事件（`submit_prompt` / `launch_run` / `handle_run_event` / `finish_submit`）、通知队列（`enqueue_notify_for` / `pump_notify_queue`）、群任务与「我」队列（`submit_group_message` / `pump_group_tasks` / `pump_me_queues`）、记忆写入与合并（`write_memory_record` / `start_memory_merge`）、报告生成与预览（`start_boss_report` / `render_boss` / `boss_preview_takes_wheel`）、附件管线（`handle_composer_paste` / `validate_and_add_composer_attachments` / `build_chat_prompt_with_attachments`）、200ms 轮询（`start_group_status_watch`）、启动日志（`install_startup_log_hook`）、`memory_markdown_view`、`boss_preview_pane_height` 等 |
| `src/selftest.rs` | 7,950 | `--selftest`：750 项检查，全部在临时目录隔离运行（分组见 12.1） |
| `src/cli_models.rs` | 320 | 动态模型探测（`cli_models::probe`）：按 Provider 调用 CLI 自身命令（`--list-models` / `models` / `--help` 括号列表）解析模型 ID，超时 8 秒、进程组清理、静默失败、纯解析函数单测 |
| `src/agents_md.rs` | 384 | 销毁前项目 `AGENTS.md` 精炼：只读目录快照、新建/压缩提示词、输出校验与备份写回，含纯函数单测 |
| `src/config.rs` | 4,398 | 配置数据结构（`Provider` / `BotConfig` / `Group` / `NotifyRule` / `MeRole` / `BotsFile` / `GlobalFile` / `BossFile` / `UiFile` / `Theme` 等）、默认值与 `normalize` 迁移、目录解析与旧目录迁移、`write_private_json` 原子落盘、群聊 Markdown 读写、通知规则清洗与模板展开（`render_notify_message` / `match_notify_stop`）、CLI 本地配置模型发现（`configured_models` / `configured_models_in`）、`attachments_dir` / `save_pasted_image`、`clip_chars` / `shorten_home` |
| `src/i18n_en.rs` | 2,917 | `EN_TABLE: &[(&str, &str)]`，1281 条，键为中文原文或 `{}` 模板，按 Unicode 升序排列 |
| `src/runner.rs` | 2,039 | 17 种 CLI 探测与命令解析（`resolve_command` / `augmented_path_dirs`）、`validate_bot` / `validate_remote` / `validate_global`、`effective_bot` / `merge_env`、`build_invocation` / `build_invocation_plain`、SSH 包装（`wrap_remote_invocation` / `remote_command_line`）、`spawn_run`、`RunControl`、`strip_injected_env`、`install_cli` |
| `src/stream.rs` | 1,665 | 结构化流解析：`StreamFormat`、`StreamItem`、`Activity`、`PiParser` / `DshParser` / `QoderParser` / `GeminiParser`、`StreamDecoder`、`Utf8Decoder`、`Cleaner`、`summarize` |
| `src/memory.rs` | 1,592 | 思维沉淀：`MemoryRecord`、`memory_dir` / `folder_name` / `date_folder` / `render_markdown` / `fence_for`、`write_memory_file` / `write_record` / `write_merged`、`Entry` / `sanitize_rel` / `list_dir` / `read_file`、`MergeMode` / `build_merge_prompt_with_custom` / `render_merge_document`、`remove_file` / `remove_path` / `prune_empty_dirs`、`build_chat_memory_block` / `estimate_chat_memory_bytes`、`strip_wrapping_fence` |
| `src/skills.rs` | 1,292 | `Skill` / `SkillsFile`、`load_skills` / `save_skills`、`sanitize_skill`、`format_transcript`、`build_distill_prompt_budgeted`、`parse_skill_draft`、`local_distill`、`instruction_block_for`、`make_skill`、`sync_skill_cache`、`parse_skill_markdown` / `imported_skill_from_file` / `import_skills_from_files`、`format_date` |
| `src/project.rs` | 1,145 | 工作区扫描（`scan` / `capture` / `tree_view`）、基线 `Baseline`、`diff_texts` / `diff_counts`、`file_view` / `read_file_content`、`refresh`、`create_workspace_dir` |
| `src/input.rs` | 1,091 | 自研单行输入框 `TextInput`（`EntityInputHandler` + `Render`）、`PastedMedia` / `PasteCallback`、`set_theme_colors`、`is_sensitive` |
| `src/report.rs` | 982 | 展示自我报告：`Date` 与日历辅助（`calendar_cells` / `shift_month` / `range_label`）、`boss_report_dir`、`normalize_report_name` / `unique_report_name` / `is_valid_report_name`、`write_report` / `list_reports` / `report_entries` / `read_report` / `delete_report`、`collect_memory_candidates`、`collect_boss_materials`、`build_boss_prompt`、`render_boss_report_document`、`find_date_in_name`（UTF-8 字符边界安全） |
| `src/usage.rs` | 915 | token 消耗：`UsageScanner`、`parse_usage_line`、`estimate` / `estimate_tokens`、`Calibration`、`UsageFile`（v2，`KEEP_DAYS = 30`，`prune`）、`BotDayUsage` / `DayUsage`、内部任务用量 |
| `src/highlight.rs` | 716 | 轻量语法高亮：`TokenKind`、`highlight` / `highlight_cached`、`TokenKind::color(theme)` |
| `src/group_task.rs` | 687 | 群任务池 `group_tasks.json`：`GroupTask`、`GroupTaskStatus`、`parse_mention`、`prepare_forwarded_message`、`pick_claimant*`、`completion_reply`、`short_summary`、`group_bot_counts` |
| `src/cli_update.rs` | 593 | CLI 版本监控：`VersionSource`、`parse_version` / `compare_versions`、`check_targets`、`run_upgrade` / `run_capture` |
| `src/trigger.rs` | 540 | 定时与模板 `schedules.json` v2：`TaskTemplate`、`Schedule`（含 `catch_up`）、`validate_cron` / `field_matches`、`is_due` / `mark_fired`、`catch_up_schedules`、`render_schedule_prompt` |
| `src/backup.rs` | 539 | 备份迁移：`.ismebak`（`ISMEBAK1\n` + JSON manifest + 文件内容）、`validate_rel`、`export_backup` / `import_backup`、`default_export_path` |
| `src/checkpoint.rs` | 513 | 检查点：`SnapshotFile` / `Checkpoint`、`capture`、`diff`、`rollback`、`safe_rel` |
| `src/budget.rs` | 490 | 省 Token：`PromptBudget` / `estimate_prompt*`、`check_manual_budget` / `check_auto_budget` / `check_auto_cost_budget`、`today_total`、`trim_transcript`、`skill_manifest_block`、重复提交去重 |
| `src/webhook.rs` | 488 | 「我」Webhook：出站 `build_payload` / `send_async` / `send_blocking`（系统 `curl`），入站 `start_inbound_listener` / `parse_inbound` |
| `src/tasks.rs` | 465 | 任务队列 `tasks.json` v1：`TaskRecord` / `TaskStatus` / `TaskSource`、`enqueue`、`sanitize`、`finish_by_id`、`pending_notify_jobs` |
| `src/group_context.rs` | 392 | 群聊思维沉淀 `~/.isme/memory/<群名>/<群名>.md`：`ContextEntry`、`recent_context_block`、`append_group_memory`、`MemoryReadStates`（`should_read` / `mark_read`） |
| `src/menubar.rs` | 298 | macOS 状态栏图标与下拉菜单（`objc2-app-kit`）：`MenuAction`、`icon_rgba`、`install` / `refresh` |
| `src/multiline.rs` | 257 | 多行提示词编辑 `MultiLineEditor`（无新依赖） |
| `src/ipc.rs` | 216 | 单实例 IPC：`socket_path`、`send_request`、`start_listener`、`dispatch_cli_args`、`help_text` |
| `src/custom_cli.rs` | 185 | 声明式自定义 CLI：`CustomCliSpec`、`validate_spec`、`custom_clis.json` 读写 |
| `src/markdown.rs` | 144 | 低内存对话 Markdown 块级渲染：`Block`、`parse`（≤240 块、代码块 ≤16,000 字符） |
| `src/search.rs` | 136 | 全局搜索：`SearchHit`、`Query`、`matches`（大小写不敏感）、`preview`（命中上限 40） |
| `src/i18n.rs` | 114 | 国际化运行时：`set_language`、`is_english`、`t`、`localize`、`format_tr` / `render_template` |

其它项目文件：`assets/app-icon-1024.png`（图标源图，`assets/IsMe.icns` 由打包脚本生成）、`assets/avatar_cow.png` / `avatar_horse.png`（卡通头像，`include_bytes!` 内嵌）、`scripts/make_icon.swift`、`scripts/package_macos.sh`、`scripts/install_from_dmg.sh`、`Cargo.toml`、`LICENSE`（GPL-3.0 原文）。

依赖关系：`main.rs` 使用全部模块；`selftest.rs` 使用全部模块；`backup.rs` → `config` + `checkpoint`；`tasks.rs` → `config`；`trigger.rs` → `config` + `tasks`；`multiline.rs` 复用 `input.rs` 配色 helper；`markdown.rs` / `search.rs` / `i18n.rs` 基本独立。

## 5. 运行时架构

### 5.1 顶层状态与核心类型

```rust
enum View { Chat, Settings, Create, Skills, Studio, Global, GroupChat } // Studio 内再按 StudioTab 分发
```

`LightAgent` 是唯一状态机（完整字段见 `main.rs` 定义），按用途分组：

| 分组 | 关键字段（均为按 `bots` 同下标或按 `bot.id` 的独立槽位） |
| --- | --- |
| 机器人与运行 | `bots: Vec<BotConfig>`（唯一真源）、`statuses: Vec<CliDetection>`、`histories: Vec<Vec<Message>>`、`active: Vec<Option<ActiveRun>>`、`preparing: Vec<Option<PreparingRun>>`、`distill: Vec<Option<DistillJob>>`、`groups: Vec<Group>`、`selected`、`view` |
| 输入与草稿 | `prompt_input: Entity<TextInput>`（唯一实体，显示当前机器人草稿）、`composer_drafts: HashMap<String, String>`（键为 bot id 或 `group:<id>`）、`composer_attachments: HashMap<String, Vec<ChatAttachment>>`、`composer_attachment_notice`、`composer_error` / `composer_notice` |
| 滚动与面板 | `transcript_scrolls` / `thinking_scrolls: HashMap<String, ScrollHandle>`（按 bot id）、各类 `*_scroll`（`settings_scroll`、`skills_scroll`、`model_scroll`、`global_scroll`、`boss_scroll`、`boss_preview_scroll`、`boss_candidates_scroll`、`boss_report_list_scroll`、`memory_scroll`、`memory_preview_scroll`、`group_chat_scroll` 等）、`sidebar_w` / `tree_w` / `chat_side_frac` / `think_frac`、`sidebar_collapsed`、`resize_drag` |
| 聊天选项 | `chat_skill_off: Vec<BTreeSet<String>>`、`chat_memory_on: BTreeMap<String, bool>`、`chat_memory_checked: BTreeMap<String, BTreeSet<String>>`、`chat_memory_tree`、`chat_memory_open`、`chat_memory_scroll`、`clear_choice: Option<usize>` |
| 设置与技能 | `draft: BotConfig`、`fields: SettingsFields`（15 个输入框）、`settings_status` / `settings_error`、`delete_armed`、`skills: Vec<Skill>`、`skill_delete_armed`、`notify_rules` / `notify_draft` / `notify_inputs` / `notify_stop_inputs`、`settings_boss` |
| 全局与主题 | `theme`、`global: GlobalFile`、`global_fields: GlobalFields`（6 个输入框）、`global_merge_*_skills`、`global_status` / `global_error`、`ui_lang` / `ui_lang_saved` / `ui_lang_draft`、`group_box_size` |
| 思维沉淀 | `memory_dir: String`（相对根，`""` 为根层）、`memory_entries`、`memory_selected`、`memory_preview`、`memory_checked`、`memory_delete_armed`、`memory_folder_delete_armed`、`memory_merge: Option<MemoryMergeJob>`、`memory_merge_seq` |
| 展示自我 | `boss: config::BossFile`、`boss_provider`、`boss_skill_draft`、`boss_month`、`boss_range_start` / `boss_range_end`、`boss_run` / `boss_run_seq`、`boss_reports`、`boss_preview: Option<(String, String)>`、`boss_report_delete_armed`、`boss_candidate_delete_armed`、`boss_preview_last_offset_y` / `boss_report_list_last_offset_y` |
| 任务与调度 | `tasks: tasks::TasksFile`、`schedules: trigger::SchedulesFile`、`checkpoints: checkpoint::CheckpointsFile`、`checkpoint_armed` / `checkpoint_delete_armed`、`custom_clis: custom_cli::CustomClisFile`、`checkpoint_rollbacks`、`ipc_rx` |
| 群聊与「我」 | `groups`、`group_name_input`、`group_chat_view: Option<GroupChatView>`、`create_group_target`、`group_delete_armed`、`group_status_counts`、`group_claim_cursor`、`group_chat_follow`、`group_chat_scroll_pending`、`group_task_claim_locks`、`me_queues`、`me_roles_modal`、`memory_reads: group_context::MemoryReadStates` |
| 项目面板 | `workspace: WorkspaceState`、`workspace_generation` / `workspace_inflight` / `workspace_refresh_pending` / `workspace_watch`、`tree_scroll`、`diff_scroll`、`content_x_scroll`、`workspace_override`、`workspace_create_*`、`last_tree_click` |
| 其它 | `thinking: BTreeMap<String, ThinkState>`、`notify_queue: VecDeque<NotifyJob>`、`install_job: Option<CliInstallJob>`、`config_warning`、`banner_copied`、`thinking_copied` / `user_copied` / `assistant_copied` / `assistant_log_copied`、`global_search_*`、`last_export_path`、`usage_popover`、`cli_update_job`、`schedule_*`、`custom_*`、`_subs: Vec<Subscription>` |

- `Message { role, content, log, status: RunStatus, detail, truncated, log_truncated }`；`RunStatus = Done | Running | Stopping | Failed | Cancelled`。
- `Message::to_stored()` ↔ `StoredMessage`；`from_stored()` 把 `running` / `stopping` 恢复为 `Failed("已中断 · 上次运行未完成")`。
- `ActiveRun { msg_idx, control: Arc<RunControl>, started: Instant, chain_used, memory: MemoryRun, task_id }`；`PreparingRun { chain_used, memory, task_id }`；`DistillJob { control }`；`NotifyJob { target_bot_id, source_bot_id, rule_id, template, ... }`；`BossReportJob { control, seq, report_name, ... }`；`MemoryMergeJob { control, seq, ... }`；`ChatAttachment { path, name, kind }`。
- 辅助：`transcript_messages(history)`（仅保留非空 `content` 转 `skills::TranscriptMessage`）；`append_warning(&mut Option<String>, String)` 用「；」去重拼接；`bot_root(bot, default_dir)` / `workspace_dir_for(bot, override, ...)`；`bot_running(i)` / `bot_busy(i)` / `group_busy(id)`。

### 5.2 启动与视图路由

- `main()`：参数含 `--selftest` → 直接 `selftest::run()` 退出；否则先 `ipc::dispatch_cli_args(&args)`（命中 `--help` / `run` / `status` / `list` / `cancel` / `ping` 时经 Unix socket 与运行中的 GUI 通信并按退出码退出；无 GUI 时给出明确提示，不启动第二个 GUI）；随后 `install_startup_log_hook()`、`ipc::start_listener()`，再创建窗口运行应用。
- `LightAgent::new`：读配置目录（`config::config_dir()`，未覆盖时用 `config::legacy_config_dir()` 做 `load_or_migrate`）→ 检测 `statuses`（每个 bot，远程固定 `found: true, detail: "SSH · {host}"`）与 `create_statuses`（`Provider::ALL` 各默认命令）→ 读 `histories.json`（按 `bot.id` 匹配、`from_stored`、`trim_history(..., 0)`）、`skills.json`（并 `sync_skill_cache`，失败仅记 `config_warning`）、`thinking.json` → 读 `ui.json`（主题 / 语言 / 群聊框大小）、`global.json`、`boss.json`、`tasks.json`、`schedules.json`、`checkpoints.json`、`custom_clis.json`、`usage.json`、`group_tasks.json`、`me_queues.json`、`memory_reads.json` → 初始化控件状态（`sidebar_w = 236`、`tree_w = 260`、`chat_side_frac = 1/3`、`think_frac = 0.45` 等）。所有读取失败经 `append_warning` 报告，不崩溃。
- `Render::render` 路由：`View::Chat`（无机器人时 `render_welcome`，否则 `render_chat`）、`View::Settings`（无机器人回退 `render_welcome`）、`View::Create` → `render_create`、`View::Studio` → `render_studio`（按 `StudioTab` 分发 `render_skills` / `render_boss` / `render_tasks` / `render_cli_updates` / `render_memory`）、`View::Global` → `render_global_settings`、`View::GroupChat` → `render_group_chat`、`View::Skills`（旧值，兼容路由）。
- 根元素 `div().id("app-root")` 挂 `on_action(SelectPrevBot/SelectNextBot)` 与拖拽遮罩 `resize-overlay`；主区域必须直接给出 `flex_1().min_h_0()` 容器。
- `render_chat`：左列（`render_chat_header` → 可选清空选择卡 → 未安装时安装横幅 → `render_project_pane`）+ `ResizeTarget::ChatSide` 分隔条 + 右列（`render_thinking_panel` → `ResizeTarget::Think` 分隔条 → `render_transcript` → `render_composer`）。
- `render_sidebar`（展开）：品牌、机器人列表 `bot-list`、`new-bot`、群聊列表（`group-header-{id}` / `group-chat-open-{id}` 等）、未加入群聊分组（`rail_ungrouped_bots`）、唯一工作台入口 `open-studio`、`collapse-sidebar`、底部 `open-global-search`「搜索」、`open-global-settings`「设置」与版本号（`CARGO_PKG_VERSION`）。窄条 `render_sidebar_rail` 见不变量 75。
- 头像即设置入口：`bot-settings-{index}`（卡片头像，点击先 `cx.stop_propagation()`）、`bot-mini`、`chat-bot-settings` 都调用 `open_settings_for(index, …)`（先 `select_bot` 再 `enter_settings`）；点击卡片其余区域为切换机器人。

### 5.3 创建 / 删除流程

- `open_create` → `enter_create`：刷新 `create_statuses`、`view = Create`、清理提示、`clear_choice`、`delete_armed`。
- 创建页为 `Provider::ALL`（`create-bot-{0..16}`）与自定义 CLI（`create-custom-bot-{id}`）各渲染一张卡片（头像 / `label()` / 检测胶囊 / 说明）；群聊归属通过 `select-create-group-none` / `select-create-group-{id}` 写入草稿。
- `create_bot(provider)`：`BotConfig::default_for(provider)` → `unique_default_name` → 保存当前草稿 → 同步 push `statuses` / `bots` / 空 `history` 与 `active` / `preparing` / `distill` 的 `None` 槽、`chat_skill_off` 的空集合、独立的 `transcript_scrolls` / `thinking_scrolls`；`create_group_target` 写入 `group_id`。
- `toggle_delete` / `request_delete_bot`：仅被删机器人自身 `bot_busy(index)` 时拒绝；两步确认（先 `delete_armed = Some(selected)`，再点执行）。
- `delete_selected_bot`：再次守卫；移除同下标数组项，并按 `bot.id` 清理 `thinking`、滚动句柄、草稿、附件、`chat_memory_*`、通知规则与 `notify_queue`、任务队列记录、群任务、定时任务引用、`memory_reads` 等。
- `create_group` / `delete_group`：只增删群聊与 `~/.isme/chat/<群名>.md` 及群记忆；`delete_group` 忙碌时拒绝、两步确认，保留成员机器人并把 `group_id` 置空。

### 5.4 设置草稿同步

- `enter_settings` / `open_settings_for(index, …)`：空列表或越界直接返回；`enter_settings` 用 `bots[selected]` 填 `draft` 与 `fields`、`sync_notify_draft`、重置提示与 `delete_armed`。
- `hydrate_draft_from_fields`：提交前把 15 个输入框字段（含 `role`、4 个 SSH 字段）与 `draft.model` trim 后写回 `draft`；循环字段（`thinking` / `permission_mode` / `approval_policy` / `tools_preset` 等）由 `next_cycle(current, options)` 驱动，首项固定空串（「CLI 默认」）。
- `commit_settings`：重置 `delete_armed`；补空字段（名称 / 头像 / 配色 / 命令，`tools_preset` 空 → `default`；**`cwd` 保持为空以跟随设置**）；经 `runner::effective_bot` + `runner::validate_bot` 校验；设 `settings_boss` 时保存到 `boss.json`，否则经 `config::reassign_bot_group` 校验群聊归属并写回 `bots.json`；成功后刷新 `statuses`、`groups` 归类、可能重置工作区（仅当选中机器人空闲且 `cwd` 为空）。
- `restore_defaults`：保留 `provider`、`id`、`group_id`（`draft = BotConfig::default_for(provider)` 后恢复这三项，`cwd` 回空、`role` 清空、`skill_ids = None`）。
- 角色 / 提示词 / Skill 草稿：`draft_bound_skill_ids()` 在 `skill_ids == None` 时返回全局已启用 Skill 作为显示基线；`toggle_draft_skill(id)`（`settings-skill-{id}`）首次点击转为显式绑定；`reset-draft-skills` 恢复跟随全局；`mark_dirty` 写 `DIRTY_STATUS` 并解除 `delete_armed`。
- 外观主题、群聊框大小、语言卡片在「设置」页（`choose_theme` / `choose_group_box_size` / `choose_language` / `save_language`），切换主题经 `set_theme_global` 应用并 `apply_window_theme`。

### 5.5 提交与运行事件

- `submit_prompt` 守卫：`view != Chat || bots.is_empty() || bot_busy(selected)` 返回；任务 `trim()` 为空返回；`View::GroupChat` 分支走 `submit_group_message`。
- `launch_run(bot_index, prompt, speaker, chain_used, cx) -> Result<(), String>`：用户提交、通知队列、群任务、定时与命令行共用入口（**不接收 `window`**）；拒绝越界与该机器人自身忙碌；按 `internal_bot` / 通知 / 正常路径应用 `effective_bot`、角色与 Skill 注入（支持系统提示词的 CLI 改写克隆的 `system_prompt`；否则以 `---` 分隔前置到 `run_prompt`，`histories` 中保存原始 `prompt`）、`build_invocation`；成功后置 `preparing[bot_index]`、启动 `background_spawn` 执行 `project::capture`（远程跳过）与 `spawn_run`。
- `finish_submit`：若 `preparing[bot_index]` 已被清除或越界则丢弃结果（`RunControl` drop 杀进程）；追加占位消息、写 `histories`、按需重建 `WorkspaceState`（仅 `bot_index == selected`）；失败写 `composer_error`（仅当前选中）或 `push_failed_prompt`（通知路径）。
- `handle_run_event`：处理 `RunEvent::Stdout` / `Thinking` / `Rollback` / `Phase` / `Activity` / `Stderr` / `Usage` / `Finished`（批量最多 64 条合并提交并 `cx.notify()`，`Finished` 随批处理）；`Stdout` 追加正文、`Thinking` 追加思考、`Rollback` 回退、`Activity` upsert、`Stderr` 记日志、`Usage` 记账；`Finished` 标状态、`tasks::finish_by_id`、写记忆、触发通知、群任务回复、持久化。
- `finish_missing_active`：事件通道意外关闭时把 `Running/Stopping` 标 `Failed · 输出通道意外关闭`，同样收尾（写记忆、通知不触发）。
- `stop_run`：只作用于 `active[selected]`（不影响其它机器人），`control.stop()`（SIGTERM 进程组，1.5s 后 SIGKILL），消息 `Running → Stopping`，最终由 `Finished` 标 `Cancelled`。
- `select_bot(index)`：越界返回；先 `save_composer_draft` 再 `load_composer_draft`，切到该机器人自己的草稿 / 对话 / 思考 / 滚动句柄；重置临时提示与 `clear_choice`。
- `step_bot(delta)`：仅 `view == Chat && bots.len() >= 2` 时 `rem_euclid` 循环。
- 安装横幅（`!status.found`）：`copy-install-cmd`、`install-cli`（后台 `install_job`）/ `redetect`，见 1.2。

### 5.6 思考过程（`ThinkState` / `thinking.json`）

- `ThinkKind { Run, Thought, Tool, Notice, Error }`（serde 小写）；`ThinkEntry { id, kind, title, detail, status, ... }`；`ThinkState { entries, phase, running, duration, open_thought }`，方法：`start_run()` 插入 `Run` 分隔条、`append_thought` / `close_thought` / `rollback_thought(bytes)`、`upsert_activity(activity)`、`finish(...)`。
- `persist_thinking()` 把所有有内容的 `ThinkState` 按 `bot.id` 写入 `thinking.json`；读取失败提示并继续，写入失败 `append_warning`。
- 界面：`render_thinking_panel` 默认收起（`THINKING_OPEN_BY_DEFAULT = false`），`thinking-toggle` 切换，`thinking-copy` / `thinking-clear` / `thinking-entry-copy-{idx}` / `thinking-scroll`；只显示当前选中机器人的记录。
- `render_transcript`：顶部「对话」标题 + `transcript-clear`「清除」（空闲且有历史时可点，走清空选择卡）；滚动区 `transcript` 用当前机器人的句柄。

### 5.7 项目进度面板与工作区

- `WorkspaceState { bot, root, tree, tree_view, tree_truncated, scan_truncated, scan_error, baseline, changes, change_map, content_path, content, selected_file, remote, ... }`；`reset_workspace_for_selected` 按 `workspace_dir(selected)` 解析根（`bot_root(bot, &global.default_cwd)`，`cwd` 空的本机机器人跟随设置）。
- `render_project_pane`：头部「项目进度」+ 路径 + 可选「自定义目录」标签 + 状态胶囊；树 `tree_scroll`、改动列表、文件内容（`highlight::highlight` 高亮 + 横向滚动 `content_x_scroll`）、占位（远程）。
- 工作目录：`prompt_workspace_dir` 打开目录选择器（忙碌 / 远程拒绝），`set_workspace_dir` 写 `bots[bot_index].cwd` 并落盘；`prompt_create_workspace` 新建空目录（`project::create_workspace_dir` 校验名称）；`restore_workspace_dir` 恢复默认。
- 扫描预算：`MAX_TREE_NODES = 2500`、`MAX_SCAN_ENTRIES = 12_000`、`MAX_SCAN_DURATION = 250ms`、`HOME_IGNORE_DIRS`（仅 root 为主目录时顶层跳过重型目录）；`workspace_generation` 丢弃过期结果。
- 远程占位：`ws.remote.is_some()` 时显示「通过 SSH 在 {host} 上运行」「远程工作目录：{root}」与不扫描本地的说明。

### 5.8 对话持久化（`histories.json`）

- `build_histories_file()` 遍历 `bots` 与同下标 `histories`，空历史跳过，按 `bot.id` 存入 `BTreeMap<String, Vec<StoredMessage>>`；`persist_histories()` 经 `config::save_histories`，失败只 `append_warning` 不回滚内存。
- 调用时机：`finish_submit`、`handle_run_event(Finished)`、`finish_missing_active`、`finish_clear_without_skill`、`finalize_skill`、`delete_selected_bot`、`push_failed_prompt`。精炼进行中不改历史。

### 5.9 「Skill 凝练」选择卡与 Skill 精炼

- `request_clear_history`（仅当前机器人、需空闲、历史非空）只置 `clear_choice = Some(selected)`，不清空、不调 CLI；切换机器人 / 视图 / 提交 / 删除时复位。
- 选择卡按钮：`cancel-clear-choice`、`confirm-clear-only`（`clear_without_skill`）、`confirm-distill`（`confirm_distill`）。
- `clear_without_skill(bot_index)`：清空该机器人历史与 `chat_skill_off[bot_index]`、滚动归零、`persist_histories`。
- `build_distill_invocation(bot)`：克隆后清空 `system_prompt` / `role`，`skill_ids = None`、`approve_project = false`、`tools_preset = "no_tools"`（有该能力的 CLI）或按只读一次性调用；优先使用 `internal_bot_for` 指定的内部机器人；不注入任何 Skill。
- `confirm_distill`：守卫 `bot_busy(bot_index)` / 空列表 / 历史非空；`messages = transcript_messages(...)`；全空 → 直接清空并提示；启动后显示「精炼中 / 取消精炼」。
- `finish_distill`：先清 `distill[bot_index]`；取消分支仅当前机器人提示且保留对话；`code == Some(0)` 且 `parse_skill_draft` 成功 → `finalize_skill`（`skills::make_skill`，`enabled = false`，保存并清空该机器人历史）；失败保留对话并报错。
- `cancel_distill`：仅当前机器人的 `distill[selected]` 调 `control.stop()`。

### 5.10 Skill 管理、缓存、导入与对话选择

- `persist_skills(ok_status)`：写 `skills.json` → `skills::sync_skill_cache(&self.skills)`（失败写 `skills_status` 警告但不阻止保存）。
- `enter_skills` / `leave_skills`：复位 `skill_delete_armed`、提示与 `clear_choice`；离开回 Chat 并聚焦输入框。
- `prompt_import_skills` → `import_skills_from_files(paths)`：`prompt_for_paths` 仅文件可多选；以当前选中机器人的 `provider`（无机器人用默认）构造；同名合并而非重复添加。
- 行操作：`toggle_skill_enabled(id)`、`copy_skill_content(id)`、`request_delete_skill(id)`（两步）。
- 缓存（`skills.rs`）：`skill_cache_dir()` 默认 `~/.isme/skill`（`ISME_SKILL_CACHE_DIR` 可覆盖）；`cache_entry_name` = `{safe_dir_stem(name)}-{id 前 8 位}`；`sync_skill_cache` 写 `SKILL.md` 与 `.isme-skill` 标记，仅清理带标记且不在保留集合中的目录。
- 对话选择：`chat_skill_off: Vec<BTreeSet<String>>` 按机器人下标存本对话临时取消的 Skill；`selected_chat_skill_ids(bot_index)` 过滤 `enabled && skill_bound_for && !chat_skill_off`；清空对话时重置该机器人集合。
- 工作台头部 `render_studio`：`studio-retract`「← 返回对话」、标题「工作台」、当前标签摘要、五标签 `studio-tab-skills` / `studio-tab-boss` / `studio-tab-tasks` / `studio-tab-cli-updates` / `studio-tab-memory`；`open_studio` 回到上次标签（仅会话内存）。

### 5.11 主题与视觉

- 颜色统一经 `pal() -> &'static Palette`（`ACTIVE_THEME: AtomicU8`：0 DAWN / 1 WARP / 2 RAINBOW；`palette_for(theme)` / `current_theme()` / `set_theme_global(theme)`）。三套调色板字段一致：`paper, surface, sidebar, soft, ink, ink_hover, muted, faint, line, line_soft, accent, accent_hover, accent_soft, accent_ink, amber, amber_ink, amber_soft, warn_line, warn_ink, danger, danger_line, danger_soft, danger_hover, user_bubble, user_text, code_bg, code_text, disabled_bg, brand_bg, ok_soft, ok_line, avatar_text, thought_ink, toggle_off, knob, shadow, light`。
- 装饰：`dawn_horizon(id)`（六段 `DAWN_STOPS` 晨光带）、`warp_starfield(id)`（16 个 `WARP_STARS` 星点 + 两条光轨，底为 `warp_nebula_gradient()`）、`rainbow_ribbon(id)`（七段 `RAINBOW_STOPS` + 固定柔光斑）；均仅用于侧栏品牌行、欢迎页与主题卡片缩略预览，无定时器、无常驻动画。
- 新增颜色必须同时加入三套调色板并经 `pal().字段` 使用，禁止硬编码 `rgb(0x…)`；`highlight::TokenKind::color(theme)` 三套语法配色同步维护；`input.rs` 配色由 `set_theme_colors` 同步。
- 主题 / 语言 / 群聊框大小持久化：`config::Theme { Dawn, Warp, Rainbow }`（serde 小写 `dawn` / `warp` / `rainbow`，`Dawn` 兼容旧 `light` / `dark`）；`UiFile { version, theme, lang, group_box_size }`；`input::is_sensitive` 识别中英文敏感词。
- `StatusTone { Ready, Busy, Error }` → Ready = accent、Busy = amber / amber_ink、Error = danger；所有状态胶囊经 `status_pill` 渲染，不得直接传颜色。

### 5.12 内存控制手段

- 每机器人至多 1 个运行（`active`）、1 个准备（`preparing`）、1 个精炼（`distill`）；不同机器人可并行。
- 截断上限：`STDOUT_CAP = 512 KB`、`STDERR_CAP = 64 KB`、`THINKING_CAP = 128 KB`、`STRUCTURED_RAW_CAP = 8 MB`、`STRUCTURED_LOG_CAP = 16 KB`、`stream::MAX_LINE_BYTES = 2 MB`；历史 30 条 / 1 MB；精炼单条 ≤3,000 字符、整段 ≤20,000 字符；Skill 存储上限 40 / 240 / 20,000；精炼草稿 20 / 60 / 800。
- 工作区扫描：后台线程、12,000 条目 / 250ms、目录树 2,500 项、文件内容 192 KB / 4,000 行。
- 运行事件使用无界通道 + `try_send`（接收端关闭后泵线程继续读完并丢弃，避免子进程阻塞）。常驻 RSS 约 100 MB 量级；release 配置见第 3 节。

### 5.13 微信群聊与空闲抢单

- 状态：`groups`、`group_name_input`、`create_group_target`、`group_delete_armed`、`group_chat_view`、`group_status_counts`、`group_claim_cursor`、`group_chat_follow`、`group_chat_scroll_pending`、`group_task_claim_locks`、`me_queues`、`memory_reads`。
- `create_group`：`config::validate_group_name`（非空、≤40 字符、大小写不敏感唯一、无路径分隔 / 控制字符、不以点号开头结尾）→ 建 `Group` 与 `~/.isme/chat/<群名>.md`、`~/.isme/memory/<群名>/<群名>.md`，直接进入 `View::GroupChat`（`group_create` 页面不设 `create_group_target`）。
- 群聊页输入：`submit_prompt` 的 `View::GroupChat` 分支取非空文本 → `submit_group_message`：解析 `@机器人名`（`parse_mention`，最长名 + 词边界，未知 @ 回退广播）→ `record_group_chat` 写用户消息 → 入 `group_tasks.json` → `pump_group_tasks` 派单。
- `pump_group_tasks`：只为同群且 `!bot_busy` 的成员派发；广播用 `group_claim_cursor` 轮转公平；`@` 定向给指定机器人；全员忙保持 `Queued`；成功领取后以接单机器人身份在群里回「收到」（`CLAIM_REPLY`），经 `launch_run` 执行；`finish_group_task_reply` 完成后经 `group_task::completion_reply` 回复「执行完毕 · 完整结果」/「执行失败 · 完整结果」（保留换行与 Markdown，`MAX_CHAT_ENTRY_CHARS = 20_000`；`result_summary` 仍存 160 字短摘要）。
- 群记录：`open_group_chat` / `load_group_chat(&group, scroll_bottom)` 经 `config::read_group_chat`（≤4 MiB / 200,000 字符截断提示）；`parse_group_messages` 只按规范时间戳头 `## YYYY-MM-DD HH:MM:SS · 发言人` 切分。
- 实时刷新：`start_group_status_watch` 每 200ms（`GROUP_STATUS_POLL_MS`）刷新 `group_status_counts` 并 `poll_group_chat_freshness`（先比对 mtime + 字节数指纹）；`group_chat_follow` 与 `group_chat_gap_to_bottom` 控制自动贴底 / 底部箭头 `group-chat-jump-bottom`。
- 「我」：`MeRole { id: "me-<群ID>", group_id, name, webhook_enabled, webhook_url, inbound_enabled, inbound_token }`；`enqueue_me_message` → `me_queues.json`（按 `me_role_id` 隔离、上限 1000、FIFO、0700 / 0600）→ `pump_me_queues` 在 200ms 轮询中派发到 `group_tasks.json`，机器人接单或任务结束后出队，失败按 5–60 秒退避重试；设置弹窗可查看并逐条两步删除（`me-queue-item-{id}` / `me-queue-delete-{id}`）。
- 群聊管理弹窗 `group-chat-manage`：改名、Webhook 配置、成员列表（打开设置 / 移出 / 新增）、`group-manage-save` 保存 `memory_rounds` / `memory_interval_secs` 等。
- 群聊思维沉淀：`group_context.rs` 读写 `~/.isme/memory/<群名>/<群名>.md`（每轮任务追加完整记忆，不裁剪）；派发前按 `memory_reads.should_read(group, bot)` 决定是否注入 `recent_context_block`（尾部 ≤512 KiB 解析、≤12 条 / 6000 字符、`## [` 降级为 `### [`）。

### 5.14 设置（`View::Global` 与 `global.json`）

- 进入 / 离开：`open_global_settings` → `enter_global_settings` 清提示与临时状态；`leave_global_settings` 回 Chat。
- 页面卡片（`global-settings-scroll`）：外观主题（含缩略预览 `theme-*-preview` 与群聊框大小 `group-box-*`）、语言 / Language、默认项目目录、全局环境变量、记忆合并提示词与 Skill、CLI 更新检查、省 Token 策略、Dock 与菜单栏、备份与迁移、启动日志；底部状态、`global.json` 路径、`reset-global-settings`、`save-global-settings`。
- `reset_global_settings`：只把 `GlobalFile::default()` 的值填入表单并提示，不写盘。
- `save_global_settings`：读 6 个输入框（空 `default_cwd` 按 `~`、空预算按 0、非整数报错）与两个合并 Skill 草稿 → `runner::validate_global` 校验 → `config::save_global` 落盘；失败只更新 `global_status` / `global_error`，不改内存与磁盘。
- 即时开关（`lean_context`、`dedupe_requests`、`auto_cli_update_check`、`hide_dock_icon`）切换即写盘并生效。
- 全局默认值应用点：`effective_bot`（`submit_prompt` / `launch_run` / `confirm_distill` / 通知 / 群任务）、`bot_root` 项目面板、`save_global_settings` 后按需重置空闲且 `cwd` 为空的选中机器人工作区。

### 5.15 机器人自我对话（完成后通知）

- 数据：`config::NotifyRule { id, from_bot_id, to_bot_id, to_me_id, template, enabled, stop_keyword, trigger_keyword }`（`BotsFile.notify_rules`，`#[serde(default)]`）；`notify_rules` 为真源，`notify_draft` / `notify_inputs` / `notify_stop_inputs` / `notify_trigger_inputs` 只是当前设置页机器人的草稿（`sync_notify_draft` 加载）。
- 编辑动作：`add_notify_rule`（取首个未占用的其它机器人为目标）、`remove_notify_rule`、`toggle_notify_rule`、草稿目标下拉 `notify-target-{i}` / `notify-target-option-{i}-{j}`、保存时 `commit_notify_rules` 校验写回。
- 触发：`handle_run_event(Finished)` 中仅 `RunStatus::Done` 调 `enqueue_notify_for(bot_index, msg_idx, chain_used)`：`chain_used.len() >= NOTIFY_MAX_CHAIN (16)` 直接返回；按来源机器人的启用规则逐条判断：`trigger_keyword` 非空时结果须命中，`stop_keyword` 命中则只跳过本次（`append_warning` 记「本次通知已跳过：…」，不改规则）；展开话术（`render_notify_message`）入 `notify_queue` 并写 `tasks.json`（`TaskSource::Notify`）；`to_me_id` 非空时改由 `dispatch_group_message_as_me` 以「我」写入群聊、投入群任务池（`chain_used` 含本次规则 ID、`exclude_bot_id = 来源`）并按 `webhook::send_async` 出站。
- `pump_notify_queue`：按顺序扫描队列；目标不存在则移除；目标 `bot_busy` 保留并跳过；空闲目标移除任务并以 `launch_run` 启动（`speaker = "通知 · 来源机器人名"`）；失败 `push_failed_prompt`。
- 防循环：`chain_used` 沿 `PreparingRun → ActiveRun → NotifyJob → launch_run` 传递；删除机器人 / 群聊时清理相关规则与队列。
- 关键词工具（`config.rs`）：`sanitize_notify_stop`、`notify_stop_keywords`（按 `|` / `｜` / 换行切分去重）、`match_notify_stop`（大小写不敏感子串 + 否定语境保护 `preceded_by_negation`）、`sanitize_notify_template`、`render_notify_message`。

### 5.16 思维沉淀（`memory.rs` 与 `write_memory_record`）

- 目的：每轮普通机器人任务结束后把完整工程上下文写成 Markdown 记忆文件（`~/.isme/memory/<机器人文件夹>/<日期 yyyyMMdd>/<机器人文件夹>_<创建时间>.md`），供人与 AI 回看复现。
- 命名：`memory::folder_name(bot_name)` 清洗路径分隔 / 控制字符 / `:*?"<>|`，去首尾点号，截断到 `MAX_MEMORY_NAME_CHARS = 80`，空回退「机器人」；`record_file_name(bot_name, stamp)`；`date_folder(stamp)` 派生 `YYYYMMDD`（无法识别为「未知日期」）。
- 写入：`write_memory_file(root, label, stamp, content)`（`write_record` / `write_merged` 复用）——`create_new` + 0600 + 同秒 `-2…-99`，目录 0700。
- `render_markdown(&MemoryRecord)` 固定八节：一、任务概览；二、用户原始输入；三、实际发给 CLI 的任务文本；四、过程记录（思考与工具活动）；五、改动文件；六、结论与输出摘要；七、错误与重试；八、运行参数与来源（`MemoryRun` 在注入人设 / Skill 前克隆并记录 `effective_task`、生效 Skill 与触发来源）。
- 写入时机：`handle_run_event(Finished)`、`finish_missing_active`（完成 / 失败 / 取消 / 通道关闭均写）；Skill 精炼（`confirm_distill`）不产生记忆；通知与群任务运行会写。
- 浏览：`Entry { name, rel, is_dir, size, count }`；`sanitize_rel` 拒绝绝对路径 / `..` / 隐藏段 / 反斜杠 / 控制字符；`list_dir` 跳过隐藏与符号链接、单目录 500 项；`read_file` 仅 `.md`、不跟随符号链接、最多 512 KiB 并在字符边界截断。
- 合并：`MergeMode = Lossless | Compact`；`build_merge_prompt_with_custom`（自定义提示词替代内置 `mode.instruction()`）；`MAX_MERGE_INPUT_BYTES = 160 KiB`；必须同名普通机器人（`memory_folder_bot`），勾选 ≥2 份；结果 `write_merged` 写入同一文件夹、不删来源；取消 / 失败不写文件；合并时可注入设置里配置的附加 Skill（仅已启用）。
- 删除：`remove_file(root, rel)` 仅 `.md` 普通文件；`remove_path` 可删候选任意普通文件；`prune_empty_dirs` 自下而上清理空目录；界面两步确认。
- 对话喂给 AI：`build_chat_memory_block(root, rels)` 按勾选顺序读取全文，任一份超 512 KiB 或合计超 160 KiB 报错；块带「思维沉淀参考」标题与动态围栏；`build_chat_memory_excerpt_block` 为精简模式（前 1,200 字符 + 绝对路径）；`estimate_chat_memory_bytes` 供预算预估。
- 界面 `render_memory`：面包屑 `memory-crumb-{index}`、多选工具条（`check-all-memory`、`merge-lossless`、`merge-compact`、`cancel-memory-merge`、`delete-memory`）、左栏 `memory-list`（`memory-entry`、`memory-check-{i}`、`memory-open-{i}`、`memory-folder-delete-{i}`）、右栏预览（`copy-memory-preview`、`memory-preview-scroll`、`memory_markdown_view`、`memory-preview-error` / `memory-preview-empty`）。

### 5.17 展示自我模块（`StudioTab::Boss`、`report.rs` 与 `boss.json`）

- 配置：`config::BossFile { version: 1, bot: Option<BotConfig> }` 存 `boss.json`，与 `bots.json`、通知、群聊完全隔离；`sanitize_boss` 补空字段、清空 `group_id`、`skill_ids` 归一为 `Some(...)`。
- 页面 `render_boss`（滚动容器 `boss-scroll`）：三张卡片——「模块机器人配置」（`boss-bot-card`、`edit-boss-bot`，或复用聊天页机器人设置页编辑，`boss-settings-provider-{0..16}`）、「选择时间范围（按天）」（`boss-prev-month` / `boss-next-month` / `boss-today` / `boss-day-{YYYY-MM-DD}` / `boss-day-empty-{w}-{c}`、思维沉淀文件下拉 `boss-files-toggle`、`boss-check-all-files`、`boss-filter-year-select` / `boss-filter-month-select`、`boss-files-list` 内 `boss-file-{i}` / `boss-file-open-{i}`、`boss-generate` / `boss-cancel`）、「报告历史与预览」。
- 报告历史与预览（双栏）：左栏 `boss-report-list`（宽 300px，`boss_report_list_scroll`，行 `boss-report-{name}` 与 `boss-report-delete-{name}`）；右栏头部（`当前预览：{name}` + 路径 + `boss-preview-reveal`「打开文件所在位置」+ `boss-preview-delete`）与 `boss-preview`（`memory_markdown_view` 渲染）；两栏共用高度 `boss_preview_pane_height(viewport_h, has_status) = clamp(viewport_h - BOSS_REPORTS_CHROME_H - (has_status ? BOSS_REPORTS_STATUS_EXTRA_H : 0), 220, 620)`（`BOSS_REPORTS_CHROME_H = 280`、`BOSS_REPORTS_STATUS_EXTRA_H = 52`，预留工作台页头、页面留白、卡片头部与预览头部、底部留白，确保模块不超出页面边界），固定 `h(pane_h)` + `min_h_0` 且渲染行全部 `flex_shrink_0`（防内容被 flex 压缩导致展示不全）；`boss-preview-reveal` 调用 `open -R <报告完整路径>` 在访达中定位该文件（`open_boss_report_location`，校验目录与文件名、文件存在性）；`BOSS_REPORTS_BOTTOM_GAP = 20.0`；滚动边界由 `boss_preview_takes_wheel` + 追踪偏移放行（见不变量 77、78）。
- 生成：`start_boss_report` 校验无运行中任务、已选时间、已勾选文件、已保存模块机器人、材料非空 → 读取名称输入框（空则 `report_file_name(start, end)`，非空经 `normalize_report_name`）→ `unique_report_name` 防重名 → `report::build_boss_prompt`（160 KiB 预算）→ 以 `build_distill_invocation` 只读调用模块机器人 → `finish_boss_report` 校验 `seq`，仅 `(Some(0), false)` 且去外层围栏后非空才写入报告；取消 / 失败不写文件。
- `report.rs` 细节：`Date`（公历 1970–9999）、`parse_dash` / `parse_compact` / `dash` / `range_label`、`calendar_cells`（固定 42 格、周一起始）、`boss_report_dir()`（`ISME_REPORT_DIR` 或 `~/.isme/report/sb/boss`）、`unique_report_name`（重名追加 `2`、`3`……）、`list_reports`（倒序）、`report_entries`（名称 / 路径 / 大小 / 修改时间）、`read_report`（≤512 KiB）、`delete_report`（仅目录内普通 `.md`，拒绝符号链接与目录）、`filter_chat_entries_in_range`、`collect_memory_candidates`（递归 `~/.isme/memory` 全部普通文件）、`find_date_in_name`（UTF-8 字符边界安全）。

### 5.18 启动日志（`~/.isme/log/isme_yyyyMMddHHmmss.log`）

- `install_startup_log_hook()` 在每次正常启动时于 `~/.isme/log`（0700）新建 / 追加按本地启动时间命名的日志文件；panic 钩子与关键错误写入其中（release 为 `panic = "abort"`，panic 即进程退出，先写日志再退出）。
- 用户行为日志：`log_action(action)` 写「`[时间] 用户行为：...`」；`LightAgent::user_action` 追加「（视图=... 机器人=...）」；根节点 `capture_any_mouse_down` 记录点击坐标。
- 排障：改完代码运行失败时读最新 `isme_yyyyMMddHHmmss.log` 的报错（见第 0 节规则 1）；打包后用户反馈失败让其上传该日志。

### 5.19 本地 harness 调度层（`StudioTab::Tasks` 与 tasks / trigger / checkpoint / custom_cli / ipc）

- 页面 `render_tasks`（`tasks-scroll`）：顶部「任务模板与定时触发」卡片（`schedule_name_input` / `schedule_cron_input` / `schedule_prompt_input`、`add-task-template`、`add-schedule`、`schedule-draft-bot`、`schedule-draft-template`、模板行 `toggle-template-{id}` / `remove-template-{id}`、定时行 `toggle-schedule-{id}` / `fire-schedule-{id}` / `remove-schedule-{id}`）、「检查点与一键回滚」卡片（`checkpoint-rollback-{id}`、`checkpoint-delete-{id}`，两步确认）、任务列表（`task-stop-{id}` / `task-cancel-{id}` / `task-retry-{id}` / `task-remove-{id}`）。
- 定时：`start_schedule_watch` 每 20 秒 `check_due_schedules` → `trigger::due_schedules` → `dispatch_schedule`（占位符 `{date}` / `{yesterday}` / `{time}` / `{bot}`）；`catch_up_schedules` 处理错过的 cron。
- 检查点：本机 `launch_run` 后台同时 `project::capture` 与 `checkpoint::capture`（远程跳过）；`checkpoint_rollback` 只恢复已备份文件内容，不删新增文件、不改 Git 历史。
- 任务队列：`tasks::enqueue` 入 `tasks.json`；`drain_tasks` 在轮询中派发 `Queued` 任务；`cancel_task` / `retry_task` / `remove_task`。
- 自定义 CLI：`Provider::Custom(String)` 携带 `custom_cli_id`；`custom_clis.json`（≤30 条）经 `validate_spec` 校验；`runner::build_invocation` 按参数模板展开，不经 shell。
- IPC：`main()` 在 `--selftest` 与 `dispatch_cli_args` 之后调用 `ipc::start_listener()` 绑定配置目录 `isme.sock`（0600）；`start_ipc_loop` 在 GPU 线程处理 `IpcEnvelope` → `handle_ipc_request` → 同一 `tasks.json`；无 GUI 时 `send_request` 返回明确错误。
- CLI 更新标签 `render_cli_updates`：`start_cli_update_check` 在 `auto_cli_update_check` 为真时后台检查；`recheck-cli-updates`、`toggle-auto-cli-update-check`、每 CLI 卡片 `upgrade-cli-{provider}-{command}`（`UpgradeResult` 仅保留成功与否，不展示命令与输出）。

### 5.20 CLI token 消耗（`usage.rs` 与消耗弹窗）

- `runner.rs` 的两个输出泵在清洗 ANSI 后把输出喂给 `usage::UsageScanner`，解析到的真实用量经 `RunEvent::Usage` 记账；解析不到则估算并标「估算」（真实样本覆盖估算标记）。
- `UsageFile`（`usage.json` v2，`USAGE_VERSION = 2`）：按本地日期 `YYYY-MM-DD` 与 `bot.id` 聚合 `input_tokens` / `output_tokens` / `runs`，另记 `internal_*`（内部任务）与 `Calibration`；`KEEP_DAYS = POPUP_DAYS = 30`，`prune` 在 `load` / `record` / `save` / 打开弹窗时调用，过期即清并写回。
- 弹窗：`UsageScope::{All, Bot(String)}` 仅内存；`usage-popover-overlay` / `usage-popover`、`usage-close`、`usage-scope-all` / `usage-scope-{bot_id}`、`usage-day-{YYYY-MM-DD}`（白 / 灰 / 绿 / 黄 / 红按窗口最大值相对分档）；侧栏 `usage-bot-{index}`「耗」打开该机器人范围；聊天页头部不展示「消耗」，仅「导出对话」与「Skill 凝练」。

### 5.21 省 Token 策略（`budget.rs` 与请求前控制）

- `PromptBudget` 把预估输入拆为 `fixed`（角色 / 提示词）、`skills`、`memory`、`task`，统一复用 `estimate_tokens` / `tokens_from_chars` 口径；`estimate_prompt_calibrated` 乘 `calibration_ratio`（样本不足回退 1.0）。
- 闸门：`launch_run` 在 `tasks::enqueue` 之前 `check_manual_budget`，超限直接返回错误不留下 `failed` 任务；自动触发（定时 / 队列 / 通知）另经 `check_auto_budget` 与 `check_auto_cost_budget`，超每日预算的定时任务标 `cancelled` 并记录原因，人工请求不被每日预算阻断。
- 精简上下文：`lean_context` 开启时 Skill 用 `budget::skill_manifest_block`（名称 + 60 字内用途 + `SKILL.md` 路径），记忆用 `memory::build_chat_memory_excerpt_block`（前 1,200 字符 + 路径）。
- 内部任务降本：`internal_bot_for` 取 `global.internal_bot_id` 指向的机器人，凝练精华与记忆合并共用（只读一次性调用）；凝练对话先经 `budget::trim_transcript`（保留起始主题 + 最近 20 条 / 24,000 字符）。
- 重复提交去重：`submit_prompt` 5 秒窗口比较 `bot.id` / `prompt` / `cwd`，命中提示并跳过；仅在 `launch_run` 后 `push_recent`（有界 32 条）。
- 成本档位：机器人设置页预设只填现有 `thinking` / `max_turns` 字段，不新增字段；`apply_recommended` 提供推荐预算配置。

## 6. 关键不变量（修改代码前必读）

> 编号供引用（代码评审、提交说明、其它文档）；修改代码前逐条核对相关项。

1. **按机器人下标的数组必须同步**：`bots`、`statuses`、`histories`、`active`、`preparing`、`distill` 始终等长同下标；`chat_skill_off` 与 `bots` 同步（`create_bot` push、`delete_selected_bot` remove、初始化为 `vec![BTreeSet::new(); bots.len()]`）；`create_statuses` 与 `Provider::ALL`（17）一一对应。删除机器人按同下标移除并同步维护 `thinking`、滚动句柄、草稿、附件、`workspace_override` 等；删除群聊不移除机器人下标。
2. **`BotConfig.id` 是对话与思考记录的外键，必须稳定**：`normalize` 只为空 / 重复 id 补全；`commit_settings` 在 `draft.id` 为空时沿用既有 id；`restore_defaults` 必须保留 `draft.id`；任何设置路径不得为已有机器人生成新 id。
3. **空列表合法且默认**：所有依赖 `bots[selected]` 的操作先判空或 `.get()`（`submit_prompt`、`request_clear_history`、`confirm_distill`、`clear_without_skill`、`focus_prompt`、`copy_install_command`、`enter_settings`、`restore_defaults`、`commit_settings`、`delete_*`、`select_bot`、`reset_workspace_for_selected` 等）；`View::Studio` 不要求已有机器人。
4. **机器人只能由 `create_bot` 产生**：`normalize` 不新增条目；迁移与初始化路径不得凭空补机器人。
5. **按机器人互斥，每个机器人对话与思考完全独立**：`bot_running(i)` 查 `active[i]`，`bot_busy(i)` 查 `active[i]` / `preparing[i]` / `distill[i]`，`group_busy(group_id)` 查组内全部成员；不同机器人可同时运行、精炼、互发通知。`submit_prompt`、`launch_run`、`request_clear_history`、`confirm_distill`、`clear_without_skill`、`prompt_workspace_dir` / `restore_workspace_dir`、`toggle_delete`、`delete_selected_bot` 检查目标机器人自身 `bot_busy`；`toggle_delete_group` / `delete_group` 检查 `group_busy`；`pump_notify_queue` 只跳过忙碌目标；`commit_settings` / `save_global_settings` 只在当前机器人 `!bot_busy(selected)` 时重置工作区；渲染的 `running` / `distilling` 与停止 / 清空按钮只读当前选中机器人的槽；`ActiveRun` / `DistillJob` 的 `Drop` 必须调用 `kill_now()`；`PreparingRun` 被丢弃时其启动结果也必须丢弃（`RunControl` drop 杀进程）；`clear_choice` 是等待用户的 UI 状态，切换机器人 / 视图 / 提交 / 删除时必须复位。
6. **删除是两步确认**：机器人 `delete_armed: Option<usize>`；Skill `skill_delete_armed: Option<String>`（按 id）；报告 / 群聊 / 记忆 / 检查点 / 队列项同模式；切换操作、进入 / 离开页面、精炼保存新 Skill 等都会复位。
7. **创建、删除、保存设置后立即落盘 `bots.json`**；对话 / 思考 / Skill 同样立即落盘；落盘失败不回滚内存，只报告错误（`config_warning`、`composer_error`、`settings_error`、`skills_error` 等）。
8. **精炼的安全边界不可放宽**：`build_distill_invocation` 必须保持一次性、无会话、无角色 / 系统提示词、无工具 / 只读且不审批（清空 `system_prompt` / `role`、`skill_ids = None`），精炼提示词不得注入任何 Skill；`skills::local_distill` 必须是纯函数，不调用外部进程。
9. **清空与取消语义**：`request_clear_history` 只打开选择卡；只有 `clear_without_skill` 与 `finalize_skill` 才清空该机器人历史并写盘；取消 / 失败不得清空或改写历史；精炼开始时不得提前清空 `histories.json`；`finalize_skill` 同时复位该机器人的 `chat_skill_off`。
10. **Skill 注入只影响克隆参数与本次提示词**，不写回 `self.bots` / `bots.json`；新 Skill 默认 `enabled = false`；`sanitize_skill` 去除空字符并裁剪长度；**只注入当前机器人绑定且当前对话选中的已启用 Skill**（`instruction_block_for` + `skill_bound_for`），不得恢复「全部已启用都注入」。
11. **Skill 缓存清理只删除带 `.isme-skill` 标记的目录**，绝不删除用户自己放进 `~/.isme/skill` 的目录；缓存写入失败不阻止 `skills.json` 保存成功，但要报告警告。
12. **导入只接受文件、只接受 `.md`、拒绝空内容**；同名 Skill 更新而非重复添加；`refined_by = "import"`（`load_skills` 把未知值归一为 `"local"`，但保留 `"import"`）。
13. **状态胶囊必须使用 `StatusTone` 语义**：Ready 绿 / Busy 黄 / Error 红（Dawn 主题用蓝 / 橙体系）；不要把颜色直接传给 `status_pill`。
14. **主题与视觉语言**：所有界面颜色经 `pal()` 获取；新增 token 必须同时更新三套调色板（`DAWN_PALETTE` / `WARP_PALETTE` / `RAINBOW_PALETTE`），禁止硬编码 `rgb(0x…)`；切换主题经 `set_theme_global` 并调用 `input::set_theme_colors`；默认 `Theme::Rainbow`；`ui.json` 读写失败只提示不崩溃；`highlight::TokenKind::color(theme)` 三套配色同步；Dawn 色盲友好（蓝强调 / 朱红危险 / 蓝成功态，禁止红绿区分，仅用 `dawn_horizon` 的 `DAWN_STOPS` 六段）；Warp / Rainbow 禁止定时器与常驻动画（仅 `warp_starfield` 星点光轨与 `rainbow_ribbon` 七段柔色与固定柔光斑）；现代风格：卡片 / 面板 `rounded_2xl` + `soft_shadow`，控件 `rounded_lg`，主按钮与品牌标识 `accent_gradient`，分隔线优先 `line_soft`；新增界面沿用同一语言。
15. **工作区扫描不得阻塞 UI 线程**：`submit_prompt` 的基线捕获与 `spawn_run` 一起 `background_spawn`；`project::refresh` 后台执行并用 `workspace_generation` 防止过期结果覆盖；远程机器人绝不调用本地 `project::capture` / `scan`；遵守 `MAX_SCAN_ENTRIES` / `MAX_SCAN_DURATION` / `HOME_IGNORE_DIRS` / `MAX_TREE_NODES`（无深度上限）。
16. **目录树行的元素 ID 必须含唯一路径**（`tree-row:{path}:{is_dir}`）；双击判定依赖 `last_tree_click`，不要改回只依赖原生 click count（GPUI 单击重绘会重置）。
17. **启动子进程前必须清洗注入环境**：`strip_injected_env` 移除 `CODEBUDDY_*` 与含 `sandbox-center-runtime-kit` 的 `NODE_OPTIONS` / `BASH_ENV` / `PYTHONPATH` / `PYTHONSTARTUP` / `NODE_PATH`，并过滤 PATH 中含该标记的目录；用户 env 与自设 `NO_COLOR` 优先。
18. **SSH**：远程模式跳过本地 cwd 存在性与本地 CLI 解析，但必须通过 `validate_remote`（主机 ≤255 字符、无空白 / 控制字符、不以 `-` 开头；端口 1–65535；私钥可展开 `~` 且无控制字符；额外参数可切分；远程 cwd 与命令非空且无控制字符）；远程命令经 `remote_command_line` 生成并整体单引号转义（`~/` 保留给远程 shell 展开）；本地项目面板不扫描；`detect_bot` 对远程固定返回 `found: true, detail: "SSH · {host}"`。
19. **思考记录完整保留**：除用户点击「清除」、清空对话后重建或删除机器人外，不截断、不自动丢弃；运行失败且无明细必须写入错误条目；`persist_thinking` 以机器人 id 为键。
20. **不自动安装 CLI、不修改用户环境**；不读取任何 CLI 的凭据文件或其他应用敏感数据。
21. **不引入新的重量级依赖**；任何新增依赖都要经过内存 / 体积权衡。
22. **不要在没有用户明确要求时执行 git commit / add / push**。
23. **Skill 必须精简且只围绕起始主题**：`parse_skill_draft` 与 `local_distill` 的输出受 `DISTILL_MAX_NAME_CHARS` / `DISTILL_MAX_DESC_CHARS` / `DISTILL_MAX_CONTENT_CHARS` 硬上限约束；调整上限、章节格式或提示词要求时同步更新 `selftest`、单元测试与 `README.md` / `AGENTS.md`。
24. **群聊名称唯一且仅对应一个文件**：`validate_group_name` 拒绝空名、超长、点号首尾、路径分隔符与控制字符，并做大小写不敏感去重；`group_chat_path` 只拼 `<name>.md`，禁止路径穿越。
25. **群聊即微信群聊、绝不生成伪机器人**：`create_group` 只创建 `Group` 与对应 md，`normalize` 只做组名去重与失效 `group_id` 清理；`Provider` 只有 `Provider::ALL` 的 17 种 CLI，禁止再引入 `Leader` 变体或「只记录对话」分支；读取旧配置时 `deserialize_bots_skip_leader` 跳过历史 `provider: "leader"` 条目。
26. **按机器人下标的数组随机器人增删同步**：创建机器人 push 对应默认项（运行槽为 `None`），删除机器人按相同下标移除并同步维护 `thinking` 与 `workspace_override` 下标；删除群聊不得移除任何机器人下标；`delete_selected_bot` 同时清理该机器人的滚动句柄、草稿、附件、记忆勾选等按 id 存储的状态。
27. **群聊删除必须连带清理记录文件但保留成员机器人**：两步确认、忙碌时禁止；先删 `~/.isme/chat/<群聊名>.md` 再移除 `groups` 并把组内机器人 `group_id` 清空（不删除机器人），文件删除失败只记 `config_warning` 不阻止配置一致性。
28. **群聊消息只走应用内抢单派活**：`View::GroupChat` 下 `submit_prompt` 只调用 `submit_group_message`，不直接启动当前选中机器人的 CLI；每条消息只由一个空闲群成员领取，执行完毕在群里回复。
29. **设置只作用于克隆，不写回 `bots.json`**：`runner::effective_bot` 只修改克隆——本机且 `cwd.trim().is_empty()` 才套用 `global.default_cwd`（远程保留自己的远程目录），`env` 经 `merge_env(global_env, bot_env)` 合并且**机器人同名变量优先**；`bot_root` 决定项目根。用户显式填写的 `cwd`（包括旧的 `~`）绝不被设置覆盖；`BotConfig::default_for` 的 `cwd` 留空、`commit_settings` 不得把空 `cwd` 填成 `~`；`global.json` 读取失败 / 损坏回退默认（`~` + 空 env）且不覆盖原文件；保存前必须 `runner::validate_global`（默认目录存在且为文件夹、`global_env` 合法），失败不得改内存或磁盘；合并提示词与附加 Skill 属于设置，存 `global.json`（v5），`sanitize_global` trim 提示词并用 `sanitize_skill_ids` 清洗（trim / 去空 / 去重 / 上限 256），合并时只注入仍已启用的 Skill。
30. **机器人头像即设置入口，删除只在设置页**：展开侧栏卡片头像 `bot-settings-{index}`（点击必须 `cx.stop_propagation()`，避免同时触发卡片 `select_bot`）、折叠栏 `bot-mini`、聊天页头部 `chat-bot-settings` 都调用 `open_settings_for(index, …)`（先 `select_bot` 再 `enter_settings`），头像右下角叠「设」徽标；侧栏不再提供独立机器人设置 / 删除按钮，普通机器人删除入口只在设置页底部 `delete-bot`（群聊删除不删除机器人）。
31. **通知只在成功完成时触发**：仅 `RunStatus::Done`（退出码 0 且 `cancelled == false`）触发 `enqueue_notify_for`；失败、停止 / 取消、被信号终止、`finish_missing_active` 通道意外关闭都不触发。来源与目标必须是不同且存在的机器人（`enqueue_notify_for`、`notify_target_options`、`normalize_notify_rules`、`commit_notify_rules`、`pump_notify_queue` 都校验）。
32. **通知防循环必须依赖 `chain_used` 与 16 跳上限**：`chain_used`（规则 id 列表）沿 `PreparingRun → ActiveRun → NotifyJob → launch_run` 完整传递，入队时 `used = chain_used + [rule.id]`；不要改成按机器人 id 去重，也不要把上限改成无界；`NOTIFY_MAX_CHAIN = 16`。
33. **通知规则与队列一致性**：`notify_rules` 只保存有效边（`from != to`、双方存在、同一 `(from, to)` 唯一）；删除机器人 / 群聊同步移除相关规则与目标已删的 `notify_queue` 任务；`normalize_notify_rules` 在 `normalize` 末尾修复磁盘脏数据。
34. **通知运行使用目标机器人自己的任务槽**：通知只能经 `launch_run` 启动并检查目标自身 `bot_busy(index)`；`pump_notify_queue` 跳过忙碌目标（任务保留在队列，待释放后再触发），对空闲目标启动后可继续处理其它目标；同一目标仍至多一个运行；待执行队列持久化在 `tasks.json`（`TaskSource::Notify`），重启后由 `tasks::pending_notify_jobs` 恢复；队列中通知文案在入队时已展开（之后改话术只影响下一次入队）。
35. **通知运行不得劫持当前查看的项目面板 / 滚动，每个机器人的对话框完全独立**：`launch_run` 不接收 `window`（输入框清空只在 `submit_prompt`）；`finish_submit` 只在 `bot_index == selected` 时重建 `WorkspaceState`、启动 `start_workspace_watch`；思考按 `bot.id` 写 `thinking`；滚动句柄按 id 在 `transcript_scrolls` / `thinking_scrolls`，任何滚动（`scroll_transcript_for` / `scroll_thinking_for`、清空 / 精炼复位）只操作目标机器人自己的句柄；`prompt_input` 唯一实体，切换机器人必须 `save_composer_draft` / `load_composer_draft` 交换各自 `composer_drafts`，不得串草稿；`clear_choice`、后台失败提示 / 精炼通知只在所属机器人生效；增删机器人与群聊时同步插入 / 清理对应 id 的句柄与草稿。
36. **通知话术只做文本占位符替换**：`config::render_notify_message` 依次替换 `{from}` / `{to}` / `{detail}` / `{task}` / `{result}`，不渲染 Markdown、不二次展开或递归；模板与展开结果受 `NOTIFY_MAX_*` 裁剪；`sanitize_notify_template` 对空模板回退 `default_notify_template()`。
37. **通知失败要用 `push_failed_prompt` 留痕**：通知启动失败（槽位 / 校验 / 进程启动失败）在目标对话追加一对失败消息（`persist_histories`）并继续队列；不要用 `composer_error` 覆盖当前机器人输入区（那是用户提交路径专用）。目标忙碌时 `pump_notify_queue` 必须跳过该任务并保留在队列，由之后任一运行结束 / 通道关闭 / 启动失败触发的 `pump_notify_queue` 继续，不得丢弃或写入其它机器人对话。
38. **通知停止条件只拦截「单次对话」的通知，不改规则状态**：`enqueue_notify_for` 入队前用 `config::match_notify_stop(&rule.stop_keyword, &result)` 判断（只匹配来源机器人本次 `result`）；命中时不为这条规则入队本次通知，只用 `append_warning` 记录「本次通知已跳过：…」。**不要**改 `notify_rules` / `notify_draft` 的 `enabled`、不要写 `bots.json`、不要用 `notify_queue.retain` 清掉其它对话已入队的任务；规则保持启用，之后其它对话完成仍按完整规则判断。`match_notify_stop` 为大小写不敏感子串匹配 + 否定前缀启发式（`preceded_by_negation`），不要改成全词 / 正则（无 regex 依赖）。
39. **角色、系统提示词与 Skill 绑定按机器人独立保存与生效**：`BotConfig.role` / `system_prompt` / `skill_ids` 不得跨机器人共享或覆盖；`skill_ids == None` 跟随全局已启用 Skill，`Some(list)` 仅绑定列表内（空数组 = 不绑定），`normalize` trim `role`、清洗 `skill_ids`（trim / 去空 / 去重 / 上限 `BOT_MAX_BOUND_SKILLS = 256`）；角色设定必须经 `config::compose_persona_prompt` 合成，支持系统提示词的 CLI 走系统提示词参数，不支持的 CLI 把角色 / 提示词 / Skill 前缀前置到任务文本并用 `---` 分隔；设置页修改先落 `draft`，保存才写 `bots.json`；`restore_defaults` 清空 `role` 并把 `skill_ids` 回到 `None`。
40. **每次任务均为独立会话，只发送最新一条**：不得在应用侧拼接历史，也不得传任何会话延续参数（Pi 固定 `--no-session`，Qoder / Claude / WorkBuddy 固定 `--no-session-persistence`，其余 CLI 不传 `--session-id` / `--continue` / `--resume`）；`BotConfig` 无 `continue_session` / `session_id` 字段，旧配置这两个键读取时忽略、保存后消失；`launch_run` 传给 CLI 的只有本轮 `prompt`（加角色、系统提示词与 Skill 前缀），`histories.json` 只用于界面展示与 Skill 精炼。
41. **思维沉淀只追加不覆盖且只读安全**：每轮普通机器人任务结束（完成 / 失败 / 取消 / 通道意外关闭）必须由 `write_memory_record` 写入 `~/.isme/memory/<机器人文件夹>/<日期 yyyyMMdd>/<机器人文件夹>_<创建时间>.md`（`ISME_MEMORY_DIR` 可覆盖；`date_folder` 派生日期，无法识别为「未知日期」）；`create_new` + 0600（目录 0700），同秒冲突 `-2…-99`，绝不覆盖；`folder_name` 清洗并限长 80；`MemoryRun` 必须在注入人设 / Skill 之前克隆配置，记录实际 `effective_task`、生效 Skill 与触发来源；写入失败只 `append_warning` 记「写入思维沉淀失败：…」，不中断收尾。读侧经 `sanitize_rel` 拒绝绝对路径 / `..` / 隐藏段 / 反斜杠 / 控制字符，`list_dir` 跳过隐藏项与符号链接、单目录 500 项，`read_file` 仅 `.md`、不跟随符号链接、≤512 KiB 且在字符边界截断；`render_markdown` 围栏按内容动态加长（`fence_for`）。删除经 `memory::remove_file` 且只接受 `.md` 普通文件（拒绝目录、符号链接、穿越），界面两步确认，合并进行中不得删除。合并必须调用与文件夹同名的普通机器人（`memory_folder_bot` 按 `folder_name(bot.name)` 匹配，找不到即不支持，不得降级为本地拼接或静默跳过来源）、只允许当前文件夹内勾选且 ≥2 份完整文件（`read_file` 截断或总输入超 `MAX_MERGE_INPUT_BYTES = 160 KiB` 必须拒绝并提示）、结果经 `write_merged`（`create_new` + 0600 + 同秒后缀）写入同一文件夹且不删来源；取消 / 失败 / 非零退出 / 空输出 / 通道中断不得写文件。
42. **命名、注释与格式化必须达标**：类型类标识符大驼峰，函数 / 变量 / 字段 / 模块名 snake_case 且不得改为 camelCase，常量 SCREAMING_SNAKE_CASE；每个 `fn`（含 trait 实现、`#[test]`、selftest 分组函数）必须有中英双版 `///` 文档注释（中文在前、英文在后、放在属性之上），修改行为时同步更新；`cargo fmt --check` 无差异，`cargo clippy --all-targets -- -D warnings` 零警告。详见 0.1。
43. **每次迭代版本号按进位规则 +1**：唯一来源 `Cargo.toml` `[package] version`（`Cargo.lock` 同步），当前 `2.12.20`；每段 `0`–`25`，满 `25` 进位归零（`1.0.25` → `1.1.0`，`1.25.25` → `2.0.0`）；不得跳过、回退或出现任一段 >25；不在源码另立版本常量。详见 0.2。
44. **对话喂给 AI 的记忆必须显式勾选且只读安全**：开关、面板展开态与勾选按机器人独立、仅存内存（`chat_memory_on` / `chat_memory_checked`，以 `bot.id` 为键；切换机器人互不影响、清空对话不复位、删除机器人清理、不写 `bots.json`；记忆文件本身由所有机器人共享，任一机器人可选择任一机器人文件夹下的记忆）；只有开关打开且勾选 ≥1 份时才把记忆前置到本轮任务文本，内容经 `memory::build_chat_memory_block` 读取（复用 `read_file` / `sanitize_rel`，仅 `.md`、拒绝穿越 / 符号链接；单份超 512 KiB 或合计超 `MAX_CHAT_MEMORY_BYTES = 160 KiB` 必须报错并阻止启动，不得截断后发送）；注入块带「思维沉淀参考」标题、逐份列相对路径并用动态围栏包裹；通知触发的运行固定不注入；删除记忆文件时同步从所有机器人勾选集移除；记忆只作为参考上下文，不得改写 `bots.json` 或自动修改 / 合并记忆文件。详见 5.16。
45. **每个机器人的对话、运行与思考过程完全独立并绑定当前机器人**：`active` / `preparing` / `distill` 必须是按机器人下标的独立槽位（不得恢复全局 `Option`），每个机器人只能通过自己的槽位运行、停止、精炼、清空；其它机器人运行时不得阻塞当前机器人的输入、发送、清空、切换工作区或删除空闲机器人；`thinking` 按 `bot.id` 存储，`render_thinking_panel` / `copy_thinking` / `copy_thinking_entry` / `clear_thinking` 只操作当前选中机器人的记录；`render_transcript` 的「清除」与 `clear-history` 只操作当前选中机器人；运行事件只能按 `bot_index` / `bot_id` 写入所属机器人；切换机器人只切换显示该机器人自己的对话、思考、草稿与滚动位置，任何后台运行、通知或精炼都不得把输出、思考、提示或滚动写到另一机器人。
46. **展示自我模块必须与其它配置隔离且报告写入安全**：模块机器人只保存在 `boss.json`（`BossFile { version, bot }`，`BOSS_VERSION = 1`），不得写入 `bots.json`、不得加入 `self.bots` / `histories` / `thinking` / 通知 / 群聊，也不得影响其它应用；`sanitize_boss` 必须清空 `group_id`、补齐名称 / 头像 / 命令并把 `skill_ids` 归一为 `Some(...)`；保存前必须经 `runner::effective_bot` 与 `runner::validate_bot` 校验；生成报告必须直接使用勾选的 `~/.isme/memory` 全部文件原文与所选日期内群聊对话材料，不得做任何文件合并或写回（无材料拒绝、不启动 CLI），经 `report::build_boss_prompt` 的 160 KiB 预算（超额跳过并注明，一份都放不下则报错），用模块机器人自身配置的 `build_distill_invocation`（一次性只读、无工具）运行并只取 stdout；报告必须写入 `report::boss_report_dir()`（`~/.isme/report/sb/boss`，`ISME_REPORT_DIR` 可覆盖根目录）；报告名称必须在点击生成前由输入框 `boss_report_name_input` 让用户填写（留空用时间范围：单日 `YYYY-MM-DD.md`、跨日 `YYYY-MM-DD_YYYY-MM-DD.md`），经 `report::normalize_report_name` 校验补 `.md` 后随 `BossReportJob.report_name` 传入任务；写入前经 `report::unique_report_name` 选不重复名称（重名追加 `2`、`3`……，不得覆盖），目录 0700、文件 0600；文件名经 `is_valid_report_name` 校验（`.md` 结尾、≤80 字符、拒绝隐藏名、`..`、`/`、`\`、`:` 与控制字符，允许中英文、数字、空格与常见符号）；取消 / 失败 / 非零退出 / 空输出都不得写入或覆盖报告；报告生成不得写入 `histories.json` / `thinking.json` / `bots.json` 或思维沉淀；`BossReportJob` 的 `Drop` 必须调用 `kill_now()`。
47. **记忆合并提示词与 Skill 配置必须保存在设置并按模式生效**：`merge_lossless_prompt` / `merge_compact_prompt` 与 `merge_lossless_skills` / `merge_compact_skills` 存 `global.json`（`GLOBAL_VERSION = 5`，旧 v1 缺省为空），保存前经 `sanitize_global` trim 提示词、用 `sanitize_skill_ids` 去空去重并截取 256 个；`start_memory_merge` 按模式取对应提示词调用 `memory::build_merge_prompt_with_custom`（非空替代内置 `mode.instruction()`，空回退内置），并按模式取对应 Skill 用 `skills::instruction_block_for` 只注入已启用者、以 `{block}\n\n---\n\n{prompt}` 前置到合并提示词；不得写回 `bots.json`，不得注入未启用 Skill。
48. **任务队列必须持久化且重启可恢复**：手动、通知、定时与命令行任务统一经 `tasks::enqueue` 写入 `tasks.json`（`TASKS_VERSION = 1`，`MAX_TASKS = 500`，`MAX_PROMPT_CHARS = 12_000`，`MAX_RETRIES = 3`），状态仅 `queued / running / done / failed / cancelled`；`tasks::sanitize` 把中断的 `Running` 恢复为 `Queued` 并清空 `started_at` / `error`，超额时保留全部排队任务再按创建时间裁剪终态记录；新配置文件沿用 `config::write_private_json`（0700 / 0600 / 原子重命名），损坏回退默认且不覆盖原文件；`ActiveRun` / `PreparingRun` 必须携带 `task_id`，运行结束无论成功、失败、取消还是通道关闭都调用 `tasks::finish_by_id`；删除机器人时移除该机器人全部任务记录（不限状态）及关联的群任务 / 通知队列 / 定时任务；删除群聊只取消该群待接单群任务。
49. **定时触发必须幂等且改配置即落盘**：`schedules.json`（`SCHEDULES_VERSION = 2`，模板与定时任务各 ≤100）保存 `last_fired` 与 `catch_up`；新建任务先 `arm_schedule` 设置 `last_fired` 再从下一周期触发；`is_due` 同时检查 `enabled` / `last_fired != 0` / `now >= last_fired` / `minute_key` 不同；cron 仅支持五段（分 时 日 月 周）与 `every:N`（1–43200），`validate_cron` 与 `field_matches` 对 `*`、`/`、`-`、`,` 的处理一致；到期触发后先 `mark_fired` 并 `persist_schedules` 再 `dispatch_schedule`；占位符仅 `{date}` / `{yesterday}` / `{time}` / `{bot}`，结果受 `MAX_PROMPT_CHARS` 裁剪。
50. **检查点必须受预算约束且回滚安全**：本机任务启动前由 `checkpoint::capture` 生成快照（≤200 文件 / 4 MiB / 单文件 256 KiB，跳过隐藏目录与 `SKIP_DIRS` 重型目录，仅备份文本普通文件，只读采集 Git 状态）；快照目录为 `ISME_CHECKPOINT_DIR` 或配置目录 `checkpoint/<id>/files`（0700 / 0600）；`safe_rel` 拒绝绝对路径、`..`、隐藏段、反斜杠与控制字符；`rollback` 仅恢复 `checkpoint.files` 已备份文件的内容（哈希未变则跳过），绝不删除任务期间新增文件、不跟随符号链接、不改写 Git 历史；回滚与删除都必须两步确认（`checkpoint_armed` / `checkpoint_delete_armed`）；远程 SSH 不采集快照。
51. **自定义 CLI 与单实例 IPC 必须轻量且安全**：`Provider::Custom(String)` 通过 `custom_clis.json`（`CUSTOM_CLIS_VERSION = 1`，≤30 条）声明，参数按数组传给 `Command`、不经 shell，`validate_spec` 拒绝空名称 / 空命令 / 控制字符，能力标志只影响设置页字段显隐与参数模板展开；17 种内置 CLI 的参数映射与行为不得改变。IPC 仅监听配置目录 `isme.sock`（0600）的 Unix socket，单条 JSON 行 ≤256 KiB，请求必须经 GPU 线程 `handle_ipc_request` 处理并回到同一 `tasks.json` 队列；无 GUI 实例时明确报错，不启动第二个 GUI、不回退为直接执行 CLI；`--selftest` 与 `--help` 等 CLI 参数不得触碰真实用户配置或消耗 CLI 额度。
52. **CLI 更新监控只查询版本、显式点击才升级**：启动后仅当 `auto_cli_update_check`（默认 `true`）开启时，才在后台对已配置机器人使用的本地 CLI（`Provider::Custom` / `Dsh` / SSH 远程排除）执行 `cli_update::check_targets`；`VersionSource` 只用官方 npm registry、pip index 或 CLI 自带 `update --check` 等可靠版本源，无可靠来源的 Provider 必须返回 `VersionSource::None` 且永不标「可更新」；版本解析与比较用 `parse_version` / `compare_versions`，进程调用带超时和进程组回收，不修改 shell 配置与 PATH；只有用户点击「更新」才执行 `run_upgrade`（原生 `update` / `upgrade` 子命令或官方安装命令复用），完成后重检版本并刷新状态；自动检查绝不静默升级。
53. **五模块合并为可返回对话的工作台窗口**：侧栏只保留一个入口 `open-studio`（标题「工作台」，折叠栏 `open-studio-mini`「台」），进入 `View::Studio`；`StudioTab` 五标签（Skills / Boss / Tasks / CliUpdates / Memory）共用统一头部 `render_studio`，`render_skills` / `render_boss` / `render_tasks` / `render_cli_updates` / `render_memory` 只负责各自内容区；不再有独立的 `View::Memory` / `View::Tasks` / `View::CliUpdates`、`render_*_nav` 或 `open-*-mini` 旧入口；「可更新」角标、全局设置「查看 CLI 更新」与设置页返回展示自我都进入对应标签；`View::Studio` 直接渲染 `render_studio(cx)`，不再叠加底层聊天页或底部把手；`return_to_chat` 直接切回 `View::Chat`，`open_studio` 回到上次标签；当前标签仅存会话内存、不写配置。
54. **CLI 更新界面不展示升级命令与执行结果**：`render_cli_updates` 只呈现版本核对结果、自动检查开关与「更新」按钮；升级期间仅通过按钮「更新中…」与禁用其它更新按钮反馈；`CliUpdateJob` 不带 `success` / `output`，`UpgradeResult` 只保留 `success`，`finish_cli_upgrade` 仅把成败写入启动日志并重检版本，不得再添加「升级输出」卡片或「更新命令：…」行（缺失 CLI 的一键安装横幅 `install_job_feedback` 不受此限制）。
55. **CLI token 消耗只记本地账本、按大窗口自动分色**：`usage.json` 只保存按本地日期与机器人聚合的 token 数字（无提示词、输出正文或命令）；优先解析 CLI 真实 `usage`，解析不到才按文本长度估算并标「估算」，真实样本覆盖估算标记；弹窗近 30 天方块必须白（无消耗）/ 灰 / 绿 / 黄 / 红递增，按窗口最大值相对分档；默认全部合计并可切换单机器人，点击方块显示当日明细；弹窗为内存态遮罩浮层，点击遮罩或「×」关闭，不进入工作台标签也不写配置。
56. **消耗记录只保留 1 个月、超期自动清空**：`KEEP_DAYS = POPUP_DAYS = 30`；`UsageFile::prune` 按本地自然日计算 30 天边界（含今天）并返回是否删除过记录，`load` / `record` / `save` 都必须调用；启动加载发现过期记录立即写回 `usage.json` 真正清空磁盘旧记录；`open_usage_popover` 打开弹窗时也检查并写回；不得保留超过 1 个月的数据。
57. **代码质量与英文词典零冗余**：`cargo fmt --check` 与 `cargo clippy --all-targets -- -D warnings` 零警告，不得用 `#[allow(...)]` 抑制长参数列表等告警，超过 7 个参数的内部函数改用具名结构体（如 `tasks::NewTask`、`RunSubmission`、`SubmitOutcome`、`CliOutcome`、`SkillRefine`）；`src/i18n_en.rs` 的 `EN_TABLE` 按源码中 `i18n::t` / `trf!` / 动态键的实际引用集合维护，严格 Unicode 升序、无重复、无未使用死词条，也不得遗漏在用文案（英文界面不得回退中文）。
58. **性能快路径必须行为等价**：`handle_run_event` 由调用方按批（最多 64 条）合并状态提交、滚动与 `cx.notify()`，`Finished` 随该批处理；`UsageScanner::push` 用字节预筛（仅含 `token` / `usage` 的行才解析 JSON）与一次性 `drain`；`Cleaner::clean` 的 ASCII 快路径与 `Utf8Decoder::push` 的完整块快路径必须与逐字符 / 慢路径输出一致；`cli_update::run_capture` 必须并发排空 stdout / stderr 后再等待进程，超时按进程组 SIGKILL；`project::diff_counts` 必须与 `diff_texts` 的 `adds` / `dels` 一致；`highlight_cached` 只缓存最近 1 个不超过 512 KB 的文件且与 `highlight` 输出一致；release 保持 `opt-level = "z"` 以维持最小驻留内存。
59. **省 Token 策略默认关闭、事前控制且不改原有行为**：`lean_context` / `max_request_input_tokens` / `daily_budget_tokens` / `internal_bot_id` / `dedupe_requests` 默认 `false` / `0` / `0` / `""` / `false`，开关即时生效并落盘；精简上下文只改注入内容（`budget::skill_manifest_block` 给名称、用途与 `SKILL.md` 路径不注入正文，`memory::build_chat_memory_excerpt_block` 给前 `MEMORY_EXCERPT_CHARS = 1_200` 字符摘要与绝对路径，仍复用 `read_file` 安全校验），不改 `skills.json` 或记忆文件；预算预估复用 `usage::estimate_tokens` / `tokens_from_chars` 同一口径，发送前由 `launch_run` 在 `tasks::enqueue` 之前经 `check_manual_budget` 拦截，超单请求上限不得留下 `failed` 任务；自动触发（定时 / 队列 / 通知）另经 `check_auto_budget`，超每日预算的定时任务标 `cancelled` 并记录原因、不得标 `failed` 或自动重试，人工请求不受每日预算阻断；重复提交去重只在 `submit_prompt` 手动路径、5 秒窗口内同机器人同任务同工作目录生效，且仅在 `launch_run` 成功后记录；内部辅助任务（凝练精华、记忆合并）经 `internal_bot_for` 选择机器人，凝练对话经 `budget::trim_transcript`（保留起始主题 + 最近 20 条 / 24,000 字符）后再送；成本档位只填现有 `thinking` / `max_turns` 字段，不引入新字段；新增用户文案必须在 `i18n_en.rs` 有词条。
60. **单任务超时必须区分原因并回收整个进程组**：`BotConfig.timeout_secs` 默认 0、`normalize` 夹取到 `MAX_BOT_TIMEOUT_SECS = 86_400`；`build_invocation` 与远程调用都把 `timeout_secs` 传入 `Invocation`，`spawn_run` 在 >0 时按 200ms 步长检查 `RunControl.exited` 与截止时间，超时调用 `kill_for_timeout()` 立即 `SIGKILL(-pid)` 并把 `stop_reason` 置 2；`RunEvent::Finished.timed_out` 为 `reason == 2`，UI 记 `RunStatus::Failed`（非 `Cancelled`）、显示「超时（N 秒）· …」并允许任务队列重试；`stop()` / `kill_now()` 以 `reason == 1` 表示用户停止，不得混淆。
61. **cron 错过补偿必须幂等且有界**：`SCHEDULES_VERSION = 2`，`Schedule.catch_up` 只接受 `skip` / `once` / `all`（默认 `skip`）；`trigger::catch_up_schedules` 只对 `enabled`、`last_fired != 0`、非 `every:` 的 cron 重试，回看最多 `MAX_CATCH_UP_WINDOW_SECS = 7 天`、每条最多 `MAX_CATCH_UP_RUNS = 5` 次（`skip` 不补、`once` 补最近 1 次），用错过的 `fired_at` 渲染占位符；补跑后必须 `mark_fired` 并 `persist_schedules`，与 `due_schedules` 共享同一分钟去重语义，不得重复触发或补跑 `every:N`。
62. **内部消耗、校准与费用必须闭环**：`USAGE_VERSION = 2`，内部任务（凝练精华、记忆合并）经 `UsageFile::record_internal` 单独累加 `internal_input_tokens` / `internal_output_tokens` / `internal_runs`，与正常任务一起计入 `grand_total` / `recent_days` / `bot_daily_totals` 与 `budget::today_total`；真实 usage 经 `Calibration::push` 以指数衰减窗口学习真实 / 基线比值（`samples >= 3` 且 `(0.25..=3.0)` 内生效），`budget::estimate_prompt_calibrated` 与 `usage::estimate_tokens_calibrated` 共用 `calibration_ratio`，样本不足回退 1.0；`global.json`（v5）存 `input_price_per_million` / `output_price_per_million` / `daily_cost_budget`，`sanitize_global_in_place` 拒绝负数、NaN 与超大值，单价为 0 时费用为 0；`check_auto_cost_budget` 只拦截自动触发（定时 / 队列 / 通知），人工请求不受阻断。
63. **配置备份与迁移必须先校验后写入**：`backup.rs` 的 `.ismebak` 包为 `ISMEBAK1\n` + JSON manifest + 顺序文件内容，单条目 ≤32 MiB / 总 ≤512 MiB / ≤20,000 条；`validate_rel` 只允许顶层 `.json` 与 `skill` / `chat` / `memory` / `report` / `checkpoint` 子目录并拒绝绝对路径、`..`、反斜杠、控制字符；`export_backup` 仅导出配置与数据，不导出密钥或日志，按 `BackupOptions` 决定可选目录；`import_backup` 必须先流式校验全部条目大小与 FNV-1a 哈希，再为现有顶层 JSON 创建 `backup/<时间戳>/`（0700/0600）快照，最后原子覆盖同名文件；导入需界面二次确认，损坏包不得部分写入。
64. **体验增强必须保持低内存与英文覆盖**：`markdown::parse` 无新依赖、块数 ≤240、代码块 ≤16,000 字符，仅渲染标题 / 列表 / 引用 / 代码 / 分隔线 / 段落；`search::matches` 大小写不敏感、命中 ≤40；`export_current_chat` 导出到配置目录 `export/<bot>_<stamp>.md` 并记 `last_export_path`，成功提示条「打开路径」以 `open -R` 定位文件（缺失降级打开导出目录），聊天头部只保留「导出对话」；`multiline::MultiLineEditor` 自研无新依赖，仅用于机器人系统提示词、全局无损 / 压缩合并提示词与定时任务提示词四个字段，Enter 换行、Cmd+Enter 或「完成」写回表单后再点所在页「保存」生效；`EN_TABLE` 严格 Unicode 升序、唯一且覆盖全部在用中文文案与模板。
65. **macOS 状态栏、Dock 显隐与静态装饰主题必须轻量且安全**：`menubar.rs` 使用 `objc2-app-kit` 强类型绑定（`NSBitmapImageRep::initWithBitmapDataPlanes_...` / `NSImage::initWithSize` / `NSMenuItem::initWithTitle_action_keyEquivalent` / `NSMenu::initWithTitle`），所有 `NSInteger` 参数编译期定型，禁止退回裸 `msg_send_id!` 传 `i32` 字面量；位图缓冲传 `NULL` 由 AppKit 分配后经 `bitmapData()` 复制像素，禁止传入会提前释放的局部 `Vec`。`hide_dock_icon` 存 `global.json`（v5），经 `apply_hide_dock_icon` 即时切换 `ActivationPolicy::Accessory / Regular` 并刷新状态栏与原生菜单；状态栏菜单动作经 `async_channel` 回传 GPUI，不新增重量级依赖；三套主题的装饰仅允许各自的 `warp_starfield` / `rainbow_ribbon` / `dawn_horizon`，不得引入定时器或常驻动画。
66. **微信群聊任务广播与空闲抢单必须在应用内零开销调度**：群聊页用户输入经 `submit_group_message` 写入 `~/.isme/chat/<群名>.md` 并进入 `group_tasks.json`（`GROUP_TASKS_VERSION = 1`，0700 / 0600 原子写）；`pump_group_tasks` 只为同群且 `!bot_busy` 的成员领取；广播用 `group_claim_cursor` 轮转公平，每条消息只由一个机器人接单，多条消息可由不同空闲成员并行，全员忙碌保持 `Queued`；`@机器人名` 经 `parse_mention`（最长名 + 词边界）定向，未知 @ 回退广播；`TaskSource::Group` 自动预算闸门与普通自动任务一致；每次结束由 `finish_group_task_reply` 经 `group_task::completion_reply` 回复「执行完毕 · 完整结果」（失败「执行失败 · 完整结果」，保留换行与 Markdown，仅受 `MAX_CHAT_ENTRY_CHARS = 20_000` 约束；`result_summary` 仍存 160 字短摘要，不得再压成单行摘要展示）；取消 / 删除机器人移除关联群任务，删除群聊取消该群待接单群任务；重启后 `Claimed` 但无活跃 tasks 记录的群任务重置为 `Queued` 重新抢单，禁止每个机器人各跑一次 CLI 竞标。
67. **已有机器人的所属群聊调整必须经校验**：设置页「所属群聊」卡片（`settings-group-none` / `settings-group-{group_id}`）经 `choose_settings_group` 写入 `draft.group_id`（仅草稿），`commit_settings` 再经 `config::reassign_bot_group` 校验目标群聊存在后随 `bots.json` 落盘；空目标表示移回「不加入群聊」，未知群聊 id 必须拒绝且不改现有归属；`restore_defaults` 保留当前 `group_id`；侧栏归类、群聊记录与群任务派活一律动态读取 `bot.group_id`，不另建映射。
68. **群聊 w/r 状态与「我」的独立执行队列必须保证消息最终被执行**：侧栏与群聊页 `w` / `r` 分别为群内就绪（`!bot_busy`）与执行中（`bot_busy`）机器人数，由 `start_group_status_watch` 每 `GROUP_STATUS_POLL_MS = 200` 经 `compute_group_status_counts` / `group_task::group_bot_counts` 单遍刷新 `group_status_counts` 缓存，仅变化时 `cx.notify()`；群聊输入框、`handle_inbound_webhook` 入站与 `dispatch_group_message_as_me` 转发的「我」消息统一经 `enqueue_me_message` 进入 `me_queues.json`（`ME_QUEUE_VERSION = 1`，按 `me_role_id` 隔离、每身份上限 `ME_QUEUE_LIMIT = 1000`、FIFO、0700 / 0600 原子写），满额拒绝并提示；`pump_me_queues` 在 200ms 轮询中仅在群内有就绪机器人时按 FIFO 派发到 `group_tasks.json`，机器人接单或任务结束后出队，预算 / 启动失败或关联群任务消失则退回待派发并按 `me_retry_backoff_secs`（5–60 秒）退避重试；设置弹窗可查看全部未执行消息并二次确认逐条删除（删除已派发项同时取消关联 `Queued` 群任务），删除群聊同步清除该群队列项。
69. **群聊思维沉淀按单机器人独立计数周期读取并归零重计**：`pump_group_tasks` 派发前调用 `memory_reads.should_read(&group.id, &bot_id, now, group.memory_rounds, group.memory_interval_secs)`，仅当该机器人从未读取（`last_read_at == 0`）、`rounds >= memory_rounds` 或 `now - last_read_at >= memory_interval_secs` 时调用 `group_context::recent_context_block` 读取 `~/.isme/memory/<群名>/<群名>.md` 并注入；派发成功（`launch_run` Ok）后 `mark_read` 将该机器人在本群 `rounds` 归零并记录 `last_read_at`，`append_group_memory` 每轮结束 `note_round` 给该接单机器人加一；状态持久化到私有 `memory_reads.json`（`load_memory_reads` / `save_memory_reads`，删群 `remove_group`、删机器人 `remove_bot`）；阈值按群聊配置（`Group.memory_rounds` 默认 15、`Group.memory_interval_secs` 默认 3600 秒，群聊管理弹窗 `group-manage-save` 调整并落盘 `bots.json`）；不得恢复「每轮读盘」或「全局统一缓存」；沉淀文件仍每轮完整追加、只增不减。
70. **群聊页必须实时刷新，自动跟随最新消息但尊重用户滚动**：复用 `GROUP_STATUS_POLL_MS = 200` 轮询，`view == View::GroupChat` 且存在 `group_chat_view` 时每 200ms 经 `poll_group_chat_freshness` 先比对文件指纹 `stamp = (mtime 纳秒, 字节数)`，未变化不读盘；先调用 `pin_group_chat_bottom` 判断离底距离 `group_chat_gap_to_bottom(offset_y, max_y) = max(offset_y + max_y, 0)`，`group_chat_follow == true` 且 `max_offset.y > 1px` 且离底 > `GROUP_CHAT_BOTTOM_TOLERANCE = 2px`（用户拖动 / 滚轮上滚）时置 `group_chat_follow = false` 并 `cx.notify()` 显示底部箭头 `group-chat-jump-bottom`；仅当 `group_chat_follow == true` 且内容变化时才重新解析消息、`scroll_to_bottom()` + `cx.notify()`（同时置 `group_chat_scroll_pending = true`，下一次轮询确认贴底后清除）；`group_chat_follow == false` 时新消息仍实时刷新内容但保持用户滚动位置；点击箭头经 `jump_group_chat_to_bottom` 置 `group_chat_follow = true`、`scroll_to_bottom()` 并 `cx.notify()`；`refresh_group_chat_view_if_current` 仅在 `group_chat_follow` 为真时滚底，`open_group_chat` 重新进入时重置 `group_chat_follow = true`；不得恢复「任何情况下都把视口拉回底部」。
71. **群聊入口不隐藏机器人、机器人移入聊天内并可在群聊管理查看**：侧栏群聊标题（`group-header-{group_id}` / `group-chat-open-{group_id}`）单击直接 `open_group_chat` 进入 `View::GroupChat`，不得恢复展开 / 收起成员或 `expanded_group` 隐藏逻辑；群聊绑定的机器人（`bot.group_id == group.id`）不再列于侧栏，仅在群聊页成员条（`group-member-{index}`）与「查看群聊管理」弹窗（`group-chat-manage` → `group-manage-overlay` / `group-manage-card`）展示；弹窗支持 `group-manage-bot-settings-{bot_id}` 打开设置、`group-manage-bot-remove-{bot_id}` 移出（忙碌拒绝）、`group-manage-add-bot` 新建并绑定，并显示每个机器人 `memory_reads` 的本群累计轮数 / 上次读取时间；折叠窄条 `bot-rail` 不按群过滤隐藏机器人（群聊入口见不变量 75）。
72. **转发给「我」只能由机器人自己绑定的「完成后通知」规则触发**：`NotifyRule.from_bot_id` 必须等于完成任务的那个机器人（`enqueue_notify_for` 按来源过滤），`to_me_id` 绑定目标「我」；群任务完成时 `finish_group_task_reply` 只负责在群里回复「执行完毕 / 执行失败」完整结果（`group_task::completion_reply`，不得截成 160 字短摘要）并出队，不得再根据回复文本（`@我` / `推送给我` 等）或群聊共享「我」的标签自动以「我」转发，也不得把「我」的标签 / 推送指令注入群任务提示词；各机器人不共享通知配置，未绑定规则的机器人（含其群任务回复）绝不产生「我」消息。
73. **群聊框大小三档与选中群聊底色必须跟随主题**：设置页「外观主题」卡片提供 `group-box-compact` / `group-box-standard` / `group-box-relaxed`，经 `choose_group_box_size` 归一（`config::normalize_group_box_size`）后写入 `ui.json` 的 `group_box_size`（失败回滚）并立即生效；侧栏群聊条目框（`group-header-{group_id}`）的内边距、字号、＋ / 删除按钮尺寸统一取自 `group_box_metrics`，不得硬编码档位；选中的群聊底色必须用 `pal().accent_soft` 并配 `pal().accent` 描边，不得用纯白 `pal().surface`。
74. **单聊与群聊输入框必须支持粘贴图片 / 文件并共用附件管线**：`TextInput` 的 `on_paste` 回调在剪贴板含图片或 `ExternalPaths` 时交给宿主 `handle_composer_paste`，不得把文件路径当纯文本插入；图片按 `ImageFormat::extension()` 保存到 `config::attachments_dir()`（默认 `~/.isme/attachments`，`ISME_ATTACHMENT_DIR` 可覆盖，0700 / 0600，`pasted-YYYYMMDDHHMMSS.<ext>` 冲突追加序号），再经 `validate_and_add_composer_attachments` 校验（普通文件、≤64 MB、去重、最多 10 个）；附件键单聊为 bot id、群聊为 `group:<id>`，群聊输入区必须有 📎 按钮（`group-composer-attach`）与共用附件标签；发送时经 `build_chat_prompt_with_attachments` 把本地绝对路径追加到提示词，纯附件无文字也允许发送，发送成功 / 删除机器人与群聊时清理；SSH 远程目标（或群内全为远程机器人）拒绝并提示；`render_boss` 页面底部留白必须使用 `BOSS_REPORTS_BOTTOM_GAP = 20.0`。
75. **收起侧栏窄条必须显示群聊入口与未加入群聊的机器人**：`render_sidebar_rail` 先按 `self.groups` 顺序渲染群聊小入口（`group-mini-<id>`，群名首字、当前打开用 `accent` / `accent_soft` 高亮、群内 `r > 0` 时琥珀点），再渲染 `rail_ungrouped_bots(&self.bots)` 过滤出的未入群机器人头像；群内机器人不得出现在窄条机器人区（由群聊入口代表）；底部保留「＋」新建机器人与 `new-group-mini`「群」创建群聊按钮；展开侧栏的「未加入群聊」分组必须使用同一个 `rail_ungrouped_bots` 过滤。
76. **附件提示必须按挂载数量实时统计且为 0 不显示**：「已添加 N 个附件」提示由 `attachment_notice_count(composer_attachment_notice, attachments.len())` 在渲染时实时取挂载数量（不读历史 added 值）；`composer_attachment_notice` 开关在移除最后一个附件时立即关闭，并由 200ms 轮询 `poll_composer_attachment_notice` 在挂载数为 0 时兜底清零；开关仅在附件校验成功且 added > 0 时置位，校验失败或被拒绝时复位。
77. **「报告历史与预览」必须为双栏布局且预览可完整滚动**：左栏报告列表（`boss-report-list`，宽 300px，`boss_report_list_scroll` 独立滚动），右栏预览 `boss-preview` 占据剩余宽度，两栏共用高度 `boss_preview_pane_height(viewport_h, has_status) = clamp(viewport_h - (280 + 若有状态横幅 52), 220, 620)` 且使用固定 `h(pane_h)` / `min_h_0` 与 `memory_markdown_view` 的 `flex_shrink_0` 行，禁止长报告被 flex 压缩而展示不全；右栏头部提供 `boss-preview-reveal`「打开文件所在位置」（`open -R` 访达定位），无预览时列表独占整行；页面底部固定留白仍为 `BOSS_REPORTS_BOTTOM_GAP = 20px`。
78. **预览与报告列表的滚轮边界放行必须用真实滚动前偏移判断**：GPUI 会把滚轮增量累加并 clamp 到滚动 offset 上，禁止用 `offset - delta` 反推滚动前位置（clamp 钉在 `-max_y` 后反推永远误判「未到底」，`stop_propagation` 永远触发、外层页面卡死、预览底部无法再看）；`handle_boss_preview_scroll` / `handle_boss_report_list_scroll` 必须以 `boss_preview_last_offset_y` / `boss_report_list_last_offset_y` 记录的上一事件后真实偏移作为 `boss_preview_takes_wheel` 的 `before_y`，事件后同步更新追踪值，所有 `set_offset` 归零点必须同步清零；左栏列表不得使用无条件 `on_scroll(stop_propagation)`，无溢出或已到边时必须放行给外层页面。
79. **机器人生命周期轮数可配置，达到上限必须先精炼 AGENTS.md 再自动销毁**：默认 `config::BOT_LIFECYCLE_ROUNDS = 100`，全局 `GlobalFile.bot_lifecycle_rounds`（`global.json`，0 表示关闭自动销毁，上限 `MAX_BOT_LIFECYCLE_ROUNDS = 1_000_000`）与单机器人 `BotConfig.lifecycle_rounds: Option<u32>`（留空跟随全局，0 关闭，正整数覆盖）经 `config::effective_lifecycle_rounds` 合成生效上限；`BotConfig.run_rounds` 随每轮任务结束（完成 / 失败 / 取消，含输出通道关闭）累加并写入 bots.json（旧配置默认 0，禁用时仍计数但不销毁）；达到生效上限后 `on_bot_round_finished` 将 id 入 `retiring_bot_ids`，`bot_busy` 将退休机器人视作忙碌、`launch_run` 与通知派发跳过它；`pump_retire_queue` 串行调用 `start_agents_md_refinement`（本地用 `agents_md::project_snapshot` 只读快照 + `no_tools` CLI，由应用校验写回并备份旧版到 `<config_dir>/agents_md_backup`；远端由有工具权限的 CLI 自行写回，超时 `AGENTS_MD_TIMEOUT_SECS = 300`），`finish_agents_md_refinement` 无论成功与否都移除退休标记并调用 `delete_selected_bot` 完成销毁，再通过 `lifecycle_notice` 提示结果；创建页 `create-lifecycle-notice`、设置页 `settings-lifecycle-card`（含本机器人轮数输入框）与全局设置「机器人生命周期」卡片必须醒目提示生效规则、可配置入口及当前进度。


## 7. UI 视图与关键元素 ID

### 7.1 调色板（`main.rs` 顶部，`pal()` 返回当前主题）

| 字段 | 黎明曙光 `Dawn` | 星空跃迁 `Warp` | 彩虹国度 `Rainbow` |
| --- | --- | --- | --- |
| `paper` | `FFF8EE` | `050C18` | `F7F6FF` |
| `surface` | `FFFEFA` | `0B1626` | `FFFFFF` |
| `sidebar` | `F7EBD9` | `040A15` | `F0EDFC` |
| `soft` | `F2E4D0` | `12293D` | `E6E1F7` |
| `ink` | `1B2A3A` | `E6F7F5` | `1F1833` |
| `ink_hover` | `2E4358` | `FFFFFF` | `382A56` |
| `muted` | `556777` | `9AB8C4` | `5F5478` |
| `faint` | `8593A0` | `678795` | `8D82A4` |
| `line` | `E7D5BC` | `1E3A4D` | `DCD3F0` |
| `line_soft` | `F3E7D5` | `132738` | `ECE6F8` |
| `accent` | `0066A8` | `6CE3D8` | `6A3FD6` |
| `accent_hover` | `005189` | `9CF2E9` | `8055EB` |
| `accent_soft` | `DDEFFA` | `123C41` | `EFE8FF` |
| `accent_ink` | `FFFFFF` | `03191A` | `FFFFFF` |
| `amber` | `A85C00` | `F2BE73` | `B36A14` |
| `amber_ink` | `7A4400` | `FFD9A0` | `7E490A` |
| `amber_soft` | `FFF0D6` | `2E251D` | `FFF2DC` |
| `warn_line` | `EAC484` | `524332` | `EBC999` |
| `warn_ink` | `6B4200` | `E8D0AA` | `6E491B` |
| `danger` | `C45600` | `FF8296` | `C93D70` |
| `danger_line` | `EBAE88` | `5C2E3E` | `EFAEC6` |
| `danger_soft` | `FFE7D4` | `361C28` | `FFE8F0` |
| `danger_hover` | `D96100` | `FFA3B2` | `DC4F83` |
| `user_bubble` | `D9EDF8` | `15394A` | `E9E0FF` |
| `user_text` | `0B3B5E` | `DCF8F5` | `2C1A56` |
| `code_bg` | `F9F1E3` | `040C15` | `F5F2FE` |
| `code_text` | `1E2E3E` | `C9E6E4` | `2E2545` |
| `disabled_bg` | `EDE2D2` | `172B3A` | `E8E2F2` |
| `brand_bg` | `E0EFFA` | `123244` | `ECE5FF` |
| `ok_soft` | `DDEFFA` | `123A3D` | `DCF6E9` |
| `ok_line` | `88C0E8` | `246A6C` | `9CE0C3` |
| `avatar_text` | `FFFFFF` | `FFFFFF` | `FFFFFF` |
| `thought_ink` | `465B6B` | `B2CED4` | `4E4266` |
| `toggle_off` | `CED8DE` | `244050` | `D2C9E6` |
| `knob` | `FFFFFF` | `E6F7F5` | `FFFFFF` |
| `shadow` | `5A4326` | `01060C` | `3E256E` |

- 装饰色：`DAWN_STOPS` 六段 `CC79A7 / 0072B2 / 56B4E9 / F0E442 / E69F00 / D55E00`；`warp_nebula_gradient` `15465A → 0A0E2A` 与光轨 `6CE3D8 / B79BFF`；`RAINBOW_STOPS` 七段 `EE5C7C / F59A50 / F0CE4E / 4EC99B / 49B6EB / 7368E8 / D975D6`。
- `config::AVATAR_COLORS`：`357763`、`A9553F`、`51609F`、`704F97`、`8F632F`、`336C82`。
- 布局常量：`SIDEBAR_W 236`（180–420）、`RAIL_W 56`、`TREE_COL_W 260`（160–560）、`CHAT_SIDE_FRACTION 1/3`（min 360px，18%–60%）、`THINK_DEFAULT_FRACTION 0.45`（0.20–0.75）、`RESIZE_HANDLE 6`、`TREE_ROW_H 22`、`CONTENT_ROW_H 18`。

### 7.2 视图与元素 ID

| 视图 | 关键元素 ID / 行为 |
| --- | --- |
| 侧栏（展开） | 品牌「IsMe」；`collapse-sidebar`；`bot-list`（机器人卡片：头像、名称、`provider.label() · 状态`，有可用更新时 `bot-update-badge-{index}`「可更新」；卡片内头像按钮 `bot-settings-{index}` 带「设」徽标打开设置、右侧 `usage-bot-{index}`「耗」打开消耗弹窗，点击其余区域切换机器人）；`new-bot`、`new-group`；群聊标题 `group-header-{group_id}` / `group-chat-open-{group_id}` / `group-add-bot-{group_id}` / `group-delete-{group_id}`；未加入群聊分组（`rail_ungrouped_bots`）；`open-studio`（「工作台」，摘要随 Skill 精炼 / CLI 检查 / 可更新数变化）；底部版本号（`CARGO_PKG_VERSION`）、`open-global-search`「搜索」、`open-global-settings`「设置」（无独立退出按钮，退出用 `cmd-q` 或状态栏菜单） |
| 侧栏（折叠 rail） | `expand-sidebar`；群聊小入口 `group-mini-{id}`、`new-group-mini`；未入群机器人 `bot-mini`（带「设」徽标，有更新时右上角琥珀点）；`new-bot-mini`；`open-studio-mini`「台」；`open-global-settings-mini`「总」 |
| 欢迎页（空列表） | 品牌方块、「创建你的第一个机器人」、`new-bot-empty`、`create-group-empty`；不展示 CLI 检测结果；Warp 主题下 `welcome-warp-stars` 静态星云头 |
| 创建群聊页 | `close-create-group`、`create-group-scroll`、`group-name-input`、`create-group`（校验唯一名称，创建后直接进入 `View::GroupChat` 并写群 md 与群记忆） |
| 创建页 | `close-create`、`create-scroll`、群聊归属 `select-create-group-none` / `select-create-group-{group_id}`；CLI 卡片 `create-bot-{0..16}`（`Provider::ALL` 顺序）、自定义 CLI 卡片 `create-custom-bot-{id}` 与 `remove-custom-cli-{id}`；自定义表单 `custom-toggle-stdin` / `custom-toggle-model` / `custom-toggle-system` / `custom-toggle-max-turns`、`add-custom-cli` |
| 聊天页 | 头部 `render_chat_header`：`chat-bot-settings`、名称、副标题、状态胶囊、可选 `chat-cli-update-badge`、`chat-export`「导出对话」、`clear-history`「Skill 凝练」；选择卡 `cancel-clear-choice` / `confirm-clear-only` / `confirm-distill`；安装横幅 `copy-install-cmd` / `redetect`（`!status.found`）；右列：思考面板 `thinking-toggle` / `thinking-copy` / `thinking-clear` / `thinking-entry-copy-{idx}` / `thinking-scroll`；对话区 `transcript-clear`、`transcript`、`copy-user-{index}`、`copy-assistant-{index}`、`copy-assistant-log-{index}`；输入区 `prompt_input`、`composer-attach`、`composer-attachment-{index}` / `composer-attachment-remove-{index}`、`send-prompt` / `stop-run` / `cancel-distill`、`composer-model`、Skill 行 `composer-skill-{id}`、记忆行 `composer-memory-toggle` / `composer-memory-picker` / `composer-memory-clear` / `composer-memory-panel` / `composer-memory-date-{bot}-{date}` / `composer-memory-file-{bot}-{date}-{file}`；`composer_error` / `composer_notice` |
| 设置页（机器人） | `close-settings`、`settings-scroll`；卡片：所属群聊（`settings-group-none` / `settings-group-{group_id}`）；身份（名称 / 头像 / `avatar-color-0..5` / `avatar-style-text` / `avatar-style-cow` / `avatar-style-horse`）；SSH 远程执行（4 输入框与动态说明）；运行环境（命令、`cwd` 留空 = 跟随设置、`env`、额外参数）；模型与推理（`model-dropdown` → `model-menu` 独立滚动 `model_scroll`、`model-option-{idx}`、`cycle-thinking`）；权限与工具（`toggle-approve`、`cycle-tools`、`cycle-permission`、`cycle-approval`、`tools_allow`、`tools_deny`）；完成后通知（`notify-target-{i}` / `notify-target-menu-{i}` / `notify-target-option-{i}-{j}`、`notify-toggle-{i}`、`notify-remove-{i}`、话术 / 触发条件 / 停止条件输入框、`add-notify`）；角色、提示词与 Skill（`role`、`system_prompt` 多行、`settings-skill-{id}`、`reset-draft-skills`、`max_turns`）；底部 `delete-bot`、`reset-settings`、`save-settings`、状态 / 配置路径 / `config_warning`。外观主题不在本页 |
| 设置页（全局） | `close-global-settings`、`global-settings-scroll`；卡片：外观主题（`theme-dawn` / `theme-warp` / `theme-rainbow` + `theme-*-preview`、`group-box-compact` / `group-box-standard` / `group-box-relaxed`）；语言（`lang-zh` / `lang-en`、`save-language`）；默认项目目录（`default_cwd`）；全局环境变量（`global_env`）；记忆合并提示词与 Skill（两输入框 + `global-merge-lossless-skill-{id}` / `global-merge-compact-skill-{id}`）；CLI 更新检查（`global-toggle-auto-cli-update-check`、`global-open-cli-updates`）；省 Token 策略（`global-toggle-lean-context`、`global-apply-recommended-budget`、`global-cycle-internal-bot`、`global-toggle-dedupe-requests`、预算 / 单价输入框）；Dock 与菜单栏（`global-toggle-hide-dock-icon`）；备份与迁移（`backup-include-memory` / `backup-include-reports` / `backup-include-checkpoints`、`backup-export`、`backup-import`）；启动日志（`open-log-dir`）；底部 `reset-global-settings`、`save-global-settings` |
| 工作台合并窗口 | `render_studio`：`studio-retract`「← 返回对话」、标题「工作台」、当前标签摘要、五标签 `studio-tab-skills` / `studio-tab-boss` / `studio-tab-tasks` / `studio-tab-cli-updates` / `studio-tab-memory`；Skills 标签下 `import-skills`，Memory 标签下 `refresh-memory`；内容区分别复用 `skills-scroll` / `boss-scroll` / `tasks-scroll` / `cli-updates-scroll` / 思维沉淀浏览区 |
| 思维沉淀标签 | 面包屑 `memory-crumb-{index}`；进入机器人文件夹后的多选工具条：`check-all-memory`、`merge-lossless`、`merge-compact`、`cancel-memory-merge`、`delete-memory`（两步「确认删除 N 份」）；左栏 `memory-list`（`memory_scroll`）：文件 `memory-check-{index}`、`memory-open-{index}`、文件夹徽标与 `.md` 计数、`memory-folder-delete-{index}`；右栏：`copy-memory-preview`、截断提示、`memory-preview-scroll` → `memory_markdown_view`、`memory-preview-error`、`memory-preview-empty`；底部状态文案 |
| 展示自我标签 | `boss-scroll`；状态横幅 `boss_status` / `boss_error`；卡片「模块机器人配置」：`boss-bot-card`、`boss-bot-settings`、`edit-boss-bot`（进入复用设置页，编辑模式 `boss-settings-provider-{0..16}`）；卡片「选择时间范围（按天）」：`boss-prev-month`、`boss-next-month`、`boss-today`、`boss-day-{YYYY-MM-DD}`、`boss-day-empty-{week}-{col}`、`boss-files-toggle`、`boss-check-all-files`、`boss-filter-year-select` / `boss-filter-month-select`、`boss-filter-{year\|month}-menu`、`boss-filter-{year\|month}-option-{index}`、`boss-files-list`（`boss_candidates_scroll`，max_h 200px）内 `boss-file-{index}` 与 `boss-file-open-{index}`、`boss-candidate-delete-{index}`、`boss-generate` / `boss-cancel`；卡片「报告历史与预览」：左栏 `boss-report-list`（`boss_report_list_scroll`；行 `boss-report-{name}` 带「当前预览」徽标、`boss-report-delete-{name}`），右栏头部「当前预览：{name}」+ 路径 + `boss-preview-reveal` + `boss-preview-delete`，`boss-preview`（`boss_preview_scroll`，`memory_markdown_view` 渲染，双栏共用 `boss_preview_pane_height(viewport_h)`，各自独立滚动并在边界放行，见不变量 76–78） |
| 任务队列标签 | 模板与定时卡片：`schedule_name_input` / `schedule_cron_input` / `schedule_prompt_input`、`add-task-template`、`add-schedule`、`schedule-draft-bot`、`schedule-draft-template`、`toggle-template-{id}` / `remove-template-{id}`、`toggle-schedule-{id}` / `fire-schedule-{id}` / `remove-schedule-{id}`；检查点卡片：`checkpoint-rollback-{id}`、`checkpoint-delete-{id}`；任务行 `task-stop-{id}` / `task-cancel-{id}` / `task-retry-{id}` / `task-remove-{id}` |
| CLI 更新标签 | `cli-updates-scroll`；`recheck-cli-updates`、`toggle-auto-cli-update-check`；每个已配置本地 CLI 一张版本卡片，仅可更新时 `upgrade-cli-{provider}-{command}` |
| CLI token 消耗弹窗 | `usage-popover-overlay`（点击关闭）、`usage-popover`（内部 `stop_propagation`）、`usage-close`、`usage-scope-all` / `usage-scope-{bot_id}`、`usage-day-{YYYY-MM-DD}`（白 / 灰 / 绿 / 黄 / 红分档，选中日描边）、当日明细与来源说明 |
| 群聊页与弹窗 | 群聊页：成员条 `group-member-{index}`、`group-me-role`、`group-chat-manage`、`group-chat-open`（聊天文件打开）、`group-chat-doc`、`group-chat-scroll`、`group-chat-jump-bottom`、`group-copy-{群聊id\|时间\|发言人\|字数}`、`group-composer-attach`、`send-prompt`；「我」弹窗：`me-webhook-toggle`、`me-webhook-save`、`me-queue-scroll`、`me-queue-item-{id}`、`me-queue-delete-{id}`；群聊管理弹窗：`group-manage-overlay`、`group-manage-card`、`group-manage-close`、`group-manage-cancel`、`group-manage-bot-{bot_id}`、`group-manage-bot-settings-{bot_id}`、`group-manage-bot-remove-{bot_id}`、`group-manage-add-bot`、`group-manage-save` |

文本约定：DSH 不显示模型 / 推理 / 工具 / 最大轮数（显示只读说明卡片），但显示「角色、提示词与 Skill」卡片；`tools_preset == "custom"` 时才显示允许 / 排除输入框；SSH 远程时「运行环境」文案切换为远程说明；各 CLI 不支持的字段隐藏或仅显示说明（以 `Provider` 能力方法为准）。

## 8. 配置模型与迁移（`config.rs`）

### 8.1 版本常量与迁移摘要

| 文件 | 常量 | 当前版本 | 迁移 / 兼容要点 |
| --- | --- | --- | --- |
| `bots.json` | `CONFIG_VERSION` | 17 | v16→v17：`Group` 增 `memory_rounds`（默认 15）与 `memory_interval_secs`（默认 3600），移除 `MeRole.read_group_memory`；v14→v15：`MeRole` 增 `inbound_enabled` / `inbound_token`（`#[serde(default)]`，令牌自动生成并清洗）；v13→v14：`NotifyRule` 增 `trigger_keyword`；v12→v13：`MeRole` 增可选 `name`（缺省「我」）；v11→v12：新增 `me_roles` 与 `NotifyRule.to_me_id`（旧文件自动补齐并写回）；v7→v8 一次性修复：把 `enabled = false` 且 `stop_keyword` 非空的规则恢复启用；v8→v9：新增可选 `role` / `skill_ids`；v9→v10：移除 `continue_session` / `session_id`（旧字段忽略并写回时消失）；v2 以下先 `retain(!is_untouched_legacy_default)`；旧 `provider: "leader"` 由 `deserialize_bots_skip_leader` 跳过 |
| `global.json` | `GLOBAL_VERSION` | 5 | v1→v2 合并提示词与 Skill；v2→v3 `auto_cli_update_check`（默认 true）；v3→v4 省 Token 策略字段；v4→v5 单价、每日费用预算、`hide_dock_icon` |
| `ui.json` | `UI_VERSION` | 1 | `theme`（`dawn` / `warp` / `rainbow`，兼容旧 `light` / `dark`）、`lang`（仅 `en` 保留，其余 `zh`）、`group_box_size`（`compact` / `relaxed`，其余 `standard`） |
| `boss.json` | `BOSS_VERSION` | 1 | `BossFile { version, bot: Option<BotConfig> }` |
| `skills.json` | `SKILLS_VERSION` | 1 | `refined_by`：`cli` / `local` / `import` |
| `histories.json` / `thinking.json` | `HISTORIES_VERSION` / `THINKING_VERSION` | 1 | 加载时 `version` 归一 |
| `tasks.json` | `TASKS_VERSION` | 1 | 见不变量 47 |
| `schedules.json` | `SCHEDULES_VERSION` | 2 | 见不变量 48、60 |
| `checkpoints.json` / `custom_clis.json` | `CHECKPOINTS_VERSION` / `CUSTOM_CLIS_VERSION` | 1 | 见不变量 49、50 |
| `usage.json` | `USAGE_VERSION` | 2 | 见不变量 54、55、61 |
| `group_tasks.json` / `me_queues.json` | `GROUP_TASKS_VERSION` / `ME_QUEUE_VERSION` | 1 | 见不变量 65、67 |

### 8.2 主要结构

- **`Provider`**（17 变体，serde 小写：`pi`, `dsh`, `qoder`, `claude`, `workbuddy`, `codex`, `gemini`, `qwen`, `kimi`, `opencode`, `aider`, `cursor`, `copilot`, `goose`, `crush`, `amp`, `continue`；另有 `Provider::Custom(String)`）。方法：`label`、`default_name`、`default_avatar`、`default_color`、`default_command`、`install_command`、`install_hint`、`docs_url`、`usage_line`、`thinking_levels`、`models`、`permission_modes`、`approval_policies`、`supports_tools_preset`、`supports_model`、`supports_system_prompt`、`supports_max_turns`。
  - 能力集合：`supports_tools_preset` = Pi / Qoder / Claude / WorkBuddy；`supports_model` = 除 DSH 外全部；`supports_system_prompt` = Pi / Qoder / Claude / WorkBuddy / Qwen / Goose；`supports_max_turns` = Qoder / Claude / WorkBuddy / Qwen / Goose。
  - **动态 CLI 模型探测**（`cli_models.rs`，不代码内置任何模型清单）：`cli_models::probe(provider, command, cwd)` 在后台运行 CLI 自身命令——Pi / Qoder `--list-models`、OpenCode `models`、其余支持模型的 CLI 解析 `--help` 的 `Currently supported: (...)`（DSH / Custom 不探测）；单步超时 8 秒、超时杀进程组、失败静默、结果按 `provider|command|cwd` 缓存，设置页以 `model_probe_seq` / `model_probe_key` 丢弃过期回填。设置页下拉顺序：首位「CLI 默认（不传 --model）」→ CLI 命令动态模型 → `configured_models` 发现的本地配置模型（标签「（CLI 配置）」，去重）→ 已保存但不在列表中的当前值（「（当前配置）」）。
  - 默认值要点：Pi「Pi 助手」/`P`/色 0/命令 `pi`；DSH「DSH 助手」/`D`/4，命令优先 `/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh` 否则 `dsh`；Qoder「Qoder 助手」/`Q`/2/`qoderclicn`（兼容 `qodercn`）/`accept_edits`；所有 provider 默认 `tools_preset = "default"`、`cwd` 为空串（跟随设置）、`ssh_*` 为空、生成新 `id`。
- **CLI 本地配置模型发现**（与上一条的 CLI 命令探测互补，本身不调用 CLI）：`configured_models(provider, cwd)` 读取 `HOME` 后调用 `configured_models_in(provider, home, cwd)`，只读扫描各 CLI 自己的本地配置文件，不调用 CLI、不联网、不写文件；缺失 / 非法 / 超过 `MODEL_CONFIG_MAX_BYTES`（8 MiB）静默跳过；`ModelCollector` 负责 trim、拒绝空白 / 控制字符 / 超 200 字符的值、去重与 `DISCOVERED_MODELS_MAX`（2000）上限；手写轻量解析 `strip_json_comments`（JSONC）、TOML（`parse_toml_string` / `parse_toml_string_list` 等）、YAML（`yaml_scalar` / `collect_continue_yaml`）。数据源：Pi `~/.pi/agent/models.json` 与 `settings.json`；OpenCode `~/.config/opencode/opencode.{jsonc,json}` 与项目 `opencode.*`；Qoder `~/.qoder-cn/settings.json` / `~/.qoder/settings.json`；Claude `~/.claude/settings.json`、`~/.claude.json` 与项目 `.claude/settings*.json`；WorkBuddy `~/.codebuddy/settings.json` 与 `chat-model-preferences*.json`；Codex `~/.codex/config.toml` 与项目 `.codex/config.toml`（不读 `[model_providers.*]`）；Gemini `~/.gemini/settings.json` 与项目同名文件；Qwen `~/.qwen/settings.json` 与项目同名文件；Kimi `~/.kimi{,-code}/config.toml` 与 `config.json`；Aider `.aider.conf.y{,a}ml` / `.aider.model.settings.yml` / `.aider.model.metadata.json`（home 与项目目录）；Cursor `~/.cursor/cli-config.json` 与项目 `.cursor/cli.json`、`cli-config.json`；Copilot `~/.copilot/config{,.json}`；Goose `~/.config/goose/{config,profiles}.{yaml,yml}` 与 `custom_providers/*.json`；Crush `~/.config/crush/crush.{jsonc,json}` 与项目 `.crush.json` / `crush.json`；Amp `~/.config/amp/settings.json{,c}`；Continue `~/.continue/config.{yaml,yml}` 与 `config.json`（跳过 `AUTODETECT`）；DSH 不读取。各 CLI 配置格式变化时同步调整对应 `collect_*` 并更新单元测试与 selftest。
- **`BotConfig` 字段**：`id, provider, name, avatar, avatar_color, avatar_style, command, cwd, env, extra_args, model, thinking, permission_mode, approve_project, approval_policy, tools_preset, tools_allow, tools_deny, system_prompt, role, skill_ids, max_turns, ssh_host, ssh_port, ssh_key, ssh_extra_args, group_id`（`role` / `skill_ids` / `avatar_style` / 后五项带 serde 默认；`skill_ids: Option<Vec<String>>`，`None` = 跟随全局，`Some(list)` = 显式绑定，空数组 = 不绑定，`skip_serializing_if = Option::is_none`）。`is_remote()` = `!ssh_host.trim().is_empty()`。`compose_persona_prompt(role, system_prompt)`：trim 后合成 `你的角色：{role}` / 原提示词 / 空行连接 / 空串。`CARTOON_AVATARS` 与 `normalize_avatar_style` 处理 `cow` / `horse`（未知值回退空）。
- **`Group` 与群聊记录 API**：`Group { id, name, created_at, memory_rounds, memory_interval_secs }`；`BotsFile { version, bots, groups, notify_rules, selected }`（`groups` / `notify_rules` 带 `#[serde(default)]`）。聊天目录 `chat_dir()`（`ISME_CHAT_DIR` 或 `~/.isme/chat`）；`validate_group_name(name, groups)`；`group_chat_path(root, name)`；`append_group_chat(root, name, speaker, content)`（首次写 `# {name}` 标题，随后 `\n## {YYYY-MM-DD HH:MM:SS} · {speaker}\n{content}\n`，单条 ≤20,000 字符，0700 / 0600，`sync_all`）；`delete_group_chat(root, name)`（NotFound 视为成功）；`read_group_chat(root, name) -> Result<(String, bool), String>`（返回 `(内容, 是否截断)`，缺失视为空，超 `MAX_GROUP_CHAT_READ_BYTES = 4 MiB` 保留末尾并丢弃残缺首行，超 `MAX_GROUP_CHAT_VIEW_CHARS = 200,000` 字符按字符截断）。
- **通知（`config.rs`）**：`NotifyRule { id, from_bot_id, to_bot_id, to_me_id, template, enabled, stop_keyword, trigger_keyword }`（`template` / `stop_keyword` / `enabled` / `trigger_keyword` 带默认；`enabled` 缺省 true）。常量：`NOTIFY_MAX_TEMPLATE_CHARS = 4000`、`NOTIFY_MAX_TASK_CHARS = 1000`、`NOTIFY_MAX_RESULT_CHARS = 6000`、`NOTIFY_MAX_MESSAGE_CHARS = 12000`、`NOTIFY_MAX_STOP_CHARS = 200`、`NOTIFY_MAX_CHAIN = 16`。函数：`default_notify_template()`、`sanitize_notify_template`、`render_notify_message(template, from, to, task, result, detail)`（依次替换 `{from}` `{to}` `{detail}` `{task}` `{result}`，最后按 12,000 裁剪）、`sanitize_notify_stop`、`notify_stop_keywords`（按 `|` / `｜` / 换行切分、trim、去空、按序去重）、`match_notify_stop(stop, result) -> Option<String>`（大小写不敏感子串；`preceded_by_negation` 保护否定语境——否定字 `不未没非无否别莫勿免拒禁`，否定两字词 `无法` `没有` `不是` `不会` `不能` `不可` `不必` `无需` `不需` `否决` `拒绝` `禁止` `暂无` `不太` `不够` `尚未` `未能`）、`normalize_notify_rules(&mut file)`（丢弃失效 / 自指 / 重复 `(from,to)` 规则、补齐空 id、清洗模板与关键词）。
- **`MeRole`**：`{ id, group_id, name, webhook_enabled, webhook_url, inbound_enabled, inbound_token }`；`id = me-<群ID>`；`clean_me_role_name` 在 `normalize_me_roles` 中清洗并保留自定义名称；旧 `tags` 字段读取时忽略。
- **`GlobalFile`（v5，17 字段）**：`version, default_cwd, global_env, merge_lossless_prompt, merge_compact_prompt, merge_lossless_skills, merge_compact_skills, auto_cli_update_check, lean_context, max_request_input_tokens, daily_budget_tokens, internal_bot_id, dedupe_requests, input_price_per_million, output_price_per_million, daily_cost_budget, hide_dock_icon`。`sanitize_global_in_place` 归一版本、trim 文本、空 `default_cwd` 回退 `default_cwd()`、用 `sanitize_skill_ids` 清洗两个 Skill 列表（上限 256）、`internal_bot_id` 去 NUL 截断 128、价格 / 预算经 `clean_price` 拒绝非有限值并夹取 `0.0..=1_000_000.0`；`load_global` 缺失 / 损坏 / 解析失败返回默认不覆盖；`save_global` 先 `sanitize_global` 再 `write_private_json`。
- **`BossFile`**：`{ version: u32, bot: Option<BotConfig> }`；`sanitize_boss` 补空字段、清空 `group_id`、`skill_ids = Some(sanitize_skill_ids(...))`；`load_boss` / `save_boss` 同上。
- **`normalize(file)`**（`bots.json`）：`previous_version` 记录后置 `version = CONFIG_VERSION`；`selected` 越界归零；ID 修复（保留非空唯一 id，空 / 重复用 `new_session_id()`）；逐条补空 name / avatar（截断 2 字符）/ avatar_color 越界回退 / `avatar_style` 归一 / command；**空 `cwd` 保留为空**（仅 `previous_version < 4 && cwd == "~/Projects"` → `"~"`）；`tools_preset` 空 → `"default"`；trim 四个 `ssh_*`、`role`；`skill_ids` 为 `Some` 时 trim / 去空 / 去重 / 截取 256；trim `group_id` 并 `normalize_groups`（组名去重、组 ID 修复、清理失效 `group_id`、不生成伪机器人）；`normalize_notify_rules`；`previous_version == 7` 时把 `!enabled && !stop_keyword.is_empty()` 的规则置 `enabled = true`。不新增机器人、不修改未知字段。
- **`load_or_migrate(dir, legacy)`**：`dir/bots.json` 可解析 → 规范化，若磁盘内容与规范化结果不同（version / bots / groups / notify_rules）自动写回；不存在且 `legacy` 不同且其中 `bots.json` 可解析 → 规范化复制旧数据（旧文件不动）；否则写空文件；解析失败 → 默认空状态 + 警告「{err}；当前使用默认配置，原文件未被覆盖。」。
- **配置目录**：`config_dir_override()` 依次检查 `ISME_CONFIG_DIR`、`LIGHT_AGENT_CONFIG_DIR`；`legacy_config_dir()` = `$HOME/Library/Application Support/light-agent`（存在才用）；`config_dir()` = 覆盖值或 `$HOME/Library/Application Support/IsMe`。
- **`write_private_json(dir, file_name, data)`**：`DirBuilder` 递归建目录 0700 → 写 `{file_name}.tmp-<pid>`（0600）→ 内容 + 换行 → `sync_all` → `set_permissions 0600` → `rename`，失败清理临时文件；`save_to` / `save_histories` / `save_thinking` / `save_ui` / `skills::save_skills` 等全走它。
- **`load_ui` / `save_ui`**：缺失 / 损坏返回默认（`Theme::Rainbow`、`lang = "zh"`、`group_box_size = "standard"`）；`Theme { Dawn, Warp, Rainbow }` serde 小写并兼容 `light` / `dark`；`normalize_lang` / `normalize_group_box_size` 归一。
- **单元测试（17 个）**：`session_ids_look_like_uuid_v4`、`default_state_is_empty`、`legacy_defaults_are_dropped_but_customized_bots_survive`、`current_version_keeps_even_pristine_bots`、`thinking_logs_round_trip_and_keep_full_text`、`legacy_config_without_ssh_fields_defaults_to_local`、`group_names_are_unique_and_safe`、`group_chat_appends_and_deletes_markdown_file`、`normalize_keeps_group_chat_without_pseudo_bot`、`model_catalogs_cover_every_model_capable_cli`、`global_settings_round_trip_and_fallback`、`notify_rules_validate_and_render_placeholders`、`notify_stop_keywords_match_with_negation_guard`、`notify_trigger_keywords_gate_delivery`、`discovered_models_read_local_cli_configs`、`bot_role_and_skill_bindings_round_trip`、`boss_file_roundtrip_and_sanitize`（`cargo test --release` 共 57 通过 + 1 忽略，其余分布在 `skills.rs`、`backup.rs`、`markdown.rs`、`selftest.rs` 等）。

## 9. skills.rs 要点

- 常量：`SKILLS_VERSION = 1`、`TRANSCRIPT_MAX_MESSAGE_CHARS = 3_000`、`TRANSCRIPT_MAX_TOTAL_CHARS = 20_000`、`MAX_SKILL_NAME_CHARS = 40`、`MAX_SKILL_DESC_CHARS = 240`、`MAX_SKILL_CONTENT_CHARS = 20_000`；`DISTILL_MAX_NAME_CHARS = 20`、`DISTILL_MAX_DESC_CHARS = 60`、`DISTILL_MAX_CONTENT_CHARS = 800`（`pub`，供 selftest 与 main 使用）；本地过滤参数 `MAX_TOPIC_TERMS = 24`、`MAX_LOCAL_STEPS = 4`、`MAX_LOCAL_POINTS = 4`。
- 类型：`Skill { id, name, description, content, source_bot, provider, created_at, message_count, enabled, refined_by }`（`refined_by` 缺省 `"local"`，合法值 `"cli"` / `"local"` / `"import"`）；`SkillsFile { version, skills }`；`TranscriptMessage { is_user, content }`；`SkillDraft { name, description, content }`。
- `load_skills(dir)`：缺失 `Ok(Default)`；解析失败报「解析 … 失败：…」；`version` 归 1；`refined_by` 非 `"cli"` / `"import"` 归一为 `"local"`；逐条 `sanitize_skill`。`save_skills` 走 `config::write_private_json`。
- `sanitize_skill(&mut Skill)`：`strip_nul`、`trim`、`clip_chars`（40 / 240 / 20,000，超出保留 `max-1` 字符并追加 `…`，复用 `config::clip_chars`）；默认名称「对话精炼精华」、描述「由对话精炼生成的可复用凝练精华。」、来源「未命名机器人」。
- `format_transcript(messages)`：跳过空白，`[用户]` / `[助手]` 分块；单条 `clip_chars(..., 3000)`；总长超 20,000 截断并追加「…（对话过长，后续内容已省略）」。
- `build_distill_prompt_budgeted(bot_name, provider, messages)`：先 `budget::trim_transcript`，再生成中文精炼指令（只输出 JSON `{"name":"…","description":"…","content":"Markdown…"}`，示例上限 16 / 50 / 600 字、整体尽量 ≤800 字；5 条要求：以最开始请求为主题、剔除寒暄 / 跑题 / 过程日志等、正文仅「## 适用场景 / ## 步骤 ≤5 条 / ## 要点 ≤3 条」、简体中文、合法 JSON），末尾附对话。
- `extract_json_object` → `parse_skill_draft(output) -> Option<SkillDraft>`：`content` 空白返回 `None`；硬裁剪 content → 800、name → 20、description → 60；空 name / description 用默认值。
- 本地回退 `local_distill`（纯函数）：`EN_STOPWORDS` / `is_cjk` / `is_cjk_stop` / `extract_terms` / `TopicFilter::from_text`（cap 24）与 `matches`；锚点为最早激活 `TopicFilter` 的用户消息，否则第一条非空用户消息；名称「对话精炼：{锚点 14 字}」→ ≤20；描述「从与「{bot}」的 {N} 条对话消息（{provider.label()}）中精炼生成的可复用凝练精华。」→ ≤60；正文 `## 适用场景` + 可选 `## 步骤`（命中主题的后续用户消息 ≤4 条 / 每条 ≤70 字）+ `## 要点`（锚点后第一条用户消息之前的助手回复无条件保留，其余须命中主题；`bullet_candidate` 提取列表项否则整段摘要；≤4 条 / 每条 ≤70 字）；整体按 20 / 60 / 800 封顶；无标题行、元信息、原始对话摘录。
- 注入：`instruction_block_for(skills, selected_ids)` 过滤 `enabled && selected_ids.contains(id)`；`render_instruction_block` 输出 `# 已启用的 Skills\n\n以下为本机已启用且被选入当前对话的 Skills，按需参考；若与当前请求冲突，以当前请求为准。\n` + 逐个 `\n## {name}\n\n{description}\n\n{content}\n`；无选中返回 `None`；最后 `strip_nul`。
- `make_skill(source_bot, provider, messages, draft, refined_by)`：生成 `id`（`new_session_id()`）与 `created_at`（Unix 秒）、`enabled = false`、`message_count = messages.len()`；`refined_by` 仅接受 `"cli"`，其余为 `"local"`（导入由 `imported_skill_from_file` 单独构造，`refined_by = "import"`、`message_count = 0`、`enabled = false`）。
- 缓存与导入导出：
  - `skill_cache_dir()`：`ISME_SKILL_CACHE_DIR` 否则 `~/.isme/skill`。
  - `cache_entry_name(skill)`：`{safe_dir_stem(name)}-{short_id(id)}`（名称非法字符转 `-`、去首尾 `-`/`.`、最多 32 字符、空则 `skill`；id 取前 8 个字母数字，空则 `local`）。
  - `render_skill_markdown(skill)`：`---\nname: "…"\ndescription: "…"\n---\n\n{content}\n`（`yaml_scalar` 折叠空白并转义 `\` 与 `"`）。
  - `sync_skill_cache(skills)` / `sync_skill_cache_at(root, skills)`：建目录、写 `SKILL.md` 与 `.isme-skill`（内容为 id），遍历 root 仅删除带 `.isme-skill` 且不在保留集合中的子目录；`Err` 含失败路径。
  - `parse_skill_markdown(text, fallback_name) -> SkillDraft`：解析 frontmatter（`name` / `description`，去引号）；缺失时取首个 `#` 标题作名称、首段作描述；名称回退 `fallback_name`（仍空则「导入凝练精华」）；正文为去掉 frontmatter 的全文，空则回退为描述；结果经 `sanitize_skill` 清洗。`imported_skill_from_file` 以真实 `provider`、`refined_by = "import"`、`message_count = 0`、`enabled = false`、`source_bot = fallback_name` 构造 `Skill`。
  - `import_skills_from_files(paths, provider) -> Result<Vec<Skill>, String>`：空列表报错；每个路径必须 `is_file()`、扩展名 `.md`（忽略大小写）、非空可解析；`id` 生成、`source_bot` 取 `fallback_name` 或文件名、`created_at` 当前时间。
- `format_date(unix_secs)`：纯算术 civil-from-days，输出 UTC `YYYY-MM-DD`。
- 单元测试（7 个）：`clip_respects_char_boundaries`、`format_date_matches_known_dates`、`local_distill_drops_unrelated_turns_and_stays_compact`、`parse_frontmatter_and_import_files`、`selected_instruction_block_only_includes_chosen_enabled_skills`、`sync_cache_writes_and_prunes_managed_skill_dirs`、`parse_skill_draft_clips_compact_fields`。

## 10. runner / stream / project / highlight 要点

### 10.1 runner.rs

- **命令解析** `resolve_command(provider, command)`：空命令报错；`expand_tilde` 支持 `~/`；含 `/` 按路径检查「存在 + 文件 + 任一执行位」；不含 `/` 时在 `augmented_path_dirs()` 各目录查找；别名互补：`Cursor`（`cursor-agent` ↔ `agent`）、`WorkBuddy`（`codebuddy` ↔ `cbc`）、Qoder（`qoderclicn` ↔ `qodercn`）；DSH 的 `dsh` 在 PATH 未命中时回退 `BUNDLED_DSH` 应用内置路径；错误信息列出检查过的目录。
- **PATH 补充顺序**（`augmented_path_dirs`）：`~/.pi/agent/bin`、`~/.local/bin`、`~/bin`、`~/.qoder-cn/bin`、`~/.claude/local`、`~/.opencode/bin`、`~/.kimi/bin`、`~/.cursor/bin`、`/opt/homebrew/bin`、`/usr/local/bin`，再追加当前 `PATH`（过滤含 `sandbox-center-runtime-kit` 的目录并去重）。
- **环境清洗** `strip_injected_env(cmd)`：移除 `CODEBUDDY_*`，以及名称为 `NODE_OPTIONS` / `BASH_ENV` / `PYTHONPATH` / `PYTHONSTARTUP` / `NODE_PATH` 且值含 `sandbox-center-runtime-kit` 的变量。
- **全局默认值**：`merge_env(global_env, bot_env)` 按 `parse_env` 解析后先全局后机器人合并（机器人同名覆盖），输出 `KEY=VALUE; ...`，任一非法返回错误；`effective_bot(bot, global)` 克隆 bot，仅本机且 `cwd.trim().is_empty()` 时用 `global.default_cwd`（空则 `default_cwd()`），再 `env = merge_env(...)`，不改入参；`validate_global(global)` 要求 `default_cwd` 非空、无控制字符、`expand_tilde` 后 `is_dir()`，且 `parse_env(global_env)` 合法。
- **`validate_bot`**：见 README「设置项与校验」；顺序为 `is_remote()` 分支走 `validate_remote`（见不变量 18），本机检查 `expand_tilde(cwd)` 存在且为目录、`resolve_command` 成功；公共部分校验 `parse_env`、`split_args`（含 `ssh_extra_args`）、thinking / permission / approval 白名单、`tools_preset`、`max_turns`（仅 `supports_max_turns`，1–1000）、所有文本字段不含 `\0`。
- **`build_invocation(bot)` / `build_invocation_plain(bot)`**：先 `validate_bot`，解析程序、cwd、env、extra args，按 provider 拼参数（详见 README 参数表；结构化输出仅 Pi / Qoder / Claude / WorkBuddy / Gemini / Qwen / Amp / DSH 生效）；`prompt_arg = true`（任务作为最后位置参数）或 `stdin_prompt = true`；产出 `Invocation { program, args, prompt_arg, stdin_prompt, cwd, envs, stream, remote }`。
- **SSH 远程包装**：`resolve_ssh()` = `ssh`；`wrap_remote_invocation` 生成 `RemoteSpec { cwd, argv, envs, prompt_arg }` 并以 `ssh` 为 `program` 构建本地 `Invocation`（本地 `cwd = home_dir()`、本地 envs 为空、`remote = Some(spec)`）；`remote_command_line(spec, prompt)` 生成 `cd <cwd> && env NO_COLOR=1 <K=V...> <argv...> [prompt]`；`shell_single_quote` POSIX 单引号转义（`'` → `'\''`）；`remote_path_expr` 对 `~` / `~/...` 保留未加引号展开形式，其余加引号；远程时整条远程命令作为 `ssh` 的最后一个参数，stdin 仍按 `stdin_prompt` 决定。
- **`spawn_run(invocation, prompt)`**：`prompt_arg` 拒绝含 `\0`；`stdin_prompt` 拒绝空任务；本地子进程 `current_dir(cwd)`、`PATH = augmented_path()`、未显式设置 `NO_COLOR` 时注入 `NO_COLOR=1`、应用用户 env、清洗注入环境；stdin 按模式 piped / null；stdout / stderr piped；`process_group(0)` 使子进程成为进程组组长（便于 `kill(-pid, ...)`）；远程直接执行 ssh。
- **进程控制** `RunControl`：`stop()` 幂等（SIGTERM 进程组 → 另起线程 1.5s 后未退出则 SIGKILL 进程组）；`kill_now()` 未退出直接 SIGKILL；`Drop` 兜底；stdin 由独立线程写入并补 `\n`；等待线程 `child.wait()` 后 join 输入与输出泵线程。
- **输出事件**：`RunEvent::{Stdout(String), Thinking(String), Rollback { text_bytes, thinking_bytes }, Phase(String), Activity(Activity), Stderr(String), Usage(...), Finished { code, signal, cancelled, timed_out, stdout_truncated, stderr_truncated }}`；`Finished` 一定最后发送；通道无界 + `try_send`，接收端关闭后泵继续读完并丢弃；`STDOUT_CAP = 512 KB`、`STDERR_CAP = 64 KB`、`THINKING_CAP = 128 KB`、`STRUCTURED_RAW_CAP = 8 MB`、`STRUCTURED_LOG_CAP = 16 KB`。
- **结构化泵**：`invocation.stream != Plain` 时逐行送入 `stream::StreamDecoder`（原始缓冲上限 8 MB、单行 2 MB），映射 `Text → Stdout`、`Thinking → Thinking`、`Rollback → Rollback`、`Phase → Phase`、`Activity → Activity`、`Log → Stderr`，`push_capped` 负责累计截断与 `truncated` 标记；`Utf8Decoder`（>16 KB 挂起尾字节时强制 lossy）与 `Cleaner`（剥离 CSI / OSC、`\r` → `\n`、折叠 `\r\n`、`\t` → 两个空格、丢弃其他控制字符、`finish()` 丢弃未闭合转义序列）输出一致。

### 10.2 stream.rs

- `StreamFormat { Plain, Pi, Dsh, Qoder, Gemini }`；映射：Pi → Pi，Qoder → Qoder，DSH → Dsh，Claude / WorkBuddy / Amp → Qoder，Gemini / Qwen → Gemini，其余 → Plain。
- `StreamItem { Text, Thinking, Rollback { text_bytes, thinking_bytes }, Phase, Activity(Activity), Log }`；`Activity { id, kind: Tool | Notice | Error, title, detail, status: Running | Done | Failed }`；`summarize(text, max_chars)`。
- 解析器：`PiParser`（Pi JSON 事件）、`DshParser`、`QoderParser`（兼容 Claude Code / WorkBuddy / Amp 的 `stream-json`：content block、tool_use / tool_result、partial messages、result、error）、`GeminiParser`（Gemini / Qwen 的 message / tool_use / tool_result / error / result）。
- `StreamDecoder`：按行累积（`MAX_LINE_BYTES = 2 MB`），首字符 `{` 判断 JSON 结构化还是纯文本；`decode_line` / `finish` 返回 `Vec<StreamItem>`。

### 10.3 project.rs

- 常量：`MAX_TREE_NODES = 2500`、`MAX_BASELINE_TEXT_BYTES = 3 MB`、`MAX_FILE_TEXT_BYTES = 192 KB`、`MAX_DIFF_LINES = 600`、`MAX_CONTENT_LINES = 4000`、`CONTENT_CHAR_PX = 6.3`、`CONTENT_GUTTER_PX = 46.0`、`MAX_LCS_CELLS = 500_000`、`MAX_SCAN_ENTRIES = 12_000`、`MAX_SCAN_DURATION = 250ms`、`HOME_IGNORE_DIRS`。
- 结构：`TreeNode { path, name, depth, is_dir }`（扁平前序，`path` 相对根且 `/` 分隔）、`FileMeta`、`Baseline`、`BaselineFile`、`Scan`、`Capture`、`ChangeKind { Added, Modified, Deleted }`（`badge()` → `A` / `M` / `D`）、`FileChange { path, kind, adds, dels }`、`DiffLine`、`FileDiff`、`DisplayDiff`、`FileContent`、`Refresh`。
- 函数：`scan` / `scan_with_keep` / `capture`（`WalkBudget` 限制条目与耗时；主目录顶层跳过 `HOME_IGNORE_DIRS`）、`tree_view(tree, collapsed)`、`diff_texts(old, new, max_lines)`（LCS 受 `MAX_LCS_CELLS` 保护）、`file_view`、`read_file_content`（超 192 KB / 4000 行截断并标记）、`refresh(root, baseline, selected) -> Refresh`、`create_workspace_dir`（空 / `..` / 隐藏 / 分隔符 / 超长拒绝，同名拒绝）。

### 10.4 highlight.rs

- `TokenKind { Plain, Comment, String, Keyword, Number, Type, Function, Macro, Punctuation, Heading }`；`Token { kind, text }`；`highlight(path, text) -> Vec<Vec<Token>>`：`detect_language(path)` 按扩展名识别（rs / py / js / ts / tsx / jsx / json / md / sh / go / c / cpp / h / toml / yaml / html / css 等），逐行词法高亮并处理多行状态（块注释 / 模板字符串）；`TokenKind::color(theme)` 三套配色；`highlight_cached(path, text)` 仅缓存最近 1 个 ≤512 KB 文件且输出与 `highlight` 一致。

## 11. input.rs（TextInput）要点

- 自研 `TextInput`（`Entity` + `EntityInputHandler` + `Render` + `Focusable` + `EventEmitter<InputEvent>`）；`bind_keys` 全局绑定 `backspace`、`delete`、`left/right`、`shift-left/right`、`cmd-a/v/c/x`、`home/cmd-left`、`end/cmd-right`、`ctrl-cmd-space`、`enter`。**不要给 `up` / `down` 绑定文本动作**——这两个键由 `main` 的 `SelectPrevBot` / `SelectNextBot` 占用，用于聊天页切换机器人。
- 配色由 `set_theme_colors(text, placeholder, surface, line, accent)` 从主调色板同步（`set_theme_global` 传入 `pal().ink / faint / surface / line / accent`）。
- 单行化 `clean_single_line`（`\n`、`\r`、`\t` → 空格）；内部 UTF-8、IME 接口 UTF-16（`offset_from_utf16` / `offset_to_utf16`）；`marked_range` 处理输入法组合态。
- 鼠标：`on_mouse_down` 聚焦、Shift 扩展选区、拖拽 `on_mouse_move`；`index_for_mouse_position` 基于上次 `ShapedLine` 布局与水平滚动偏移。
- `TextElement`：`request_layout` 高度固定 22px、宽度撑满；`prepaint` 构造 runs / 选区 / 光标 / 水平滚动（跟随光标，2px 边距、8px 尾部余量）；`paint` 注册 `ElementInputHandler` 并绘制。
- 粘贴：`on_paste` 回调（`PasteCallback`）在剪贴板含图片或 `ExternalPaths` 时经 `PastedMedia` 转交宿主 `handle_composer_paste`，否则按纯文本插入（见不变量 73）。
- Enter 通过 `cx.defer` + `window_handle.update` 延后调用 `on_enter`（`LightAgent::new` 绑定到 `submit_prompt`），避免借用冲突。

## 12. 测试与验证

> 开发阶段按第 0 节规则 1 运行应用并检查 `~/.isme/log/` 最近日志即可；本节列出的 `cargo build --release` / `--selftest` / `cargo test --release` / 截图等自动化验证，仅在用户明确要求时执行。

### 12.1 自动化测试

- `cargo test --release`：57 通过 + 1 忽略（清单见第 8、9 节、5.16 与 5.17，另含 `backup.rs` 与 `markdown.rs`）。
- `./target/release/isme --selftest`：`selftest.rs`，734 项检查（运行期计数 `Harness.checks`，含群聊内循环断言），全部在 `std::env::temp_dir()` 下的 `isme-selftest-<pid>-<nanos>` 临时目录运行并清理；不读用户配置、不调真实 CLI。分组如下（按输出顺序）：

| 分组 | 覆盖要点 |
| --- | --- |
| 1. `config & helpers` | 会话 ID 形状、默认空状态、17 个 provider 默认值、模型清单非空 / 唯一 / 与 `supports_model` 对齐、CLI 本地配置模型发现（临时 home/cwd 下假配置覆盖 Pi / Qoder / OpenCode / Kimi / Codex / Gemini / Qwen，断言前缀限定、去重、无配置为空与 DSH 为空）、`normalize`（混合 / 重复 / 越界 / 补空 / 不新增、`role` trim、`skill_ids` 去重、`compose_persona_prompt`）、v1 迁移、`unique_default_name`、`save_to` / `load_or_init` 往返与 0700/0600 权限、坏 JSON 回退且不覆盖、命令探测、`split_args` / `parse_env` 边界 |
| 2. `persistence & skills` | v2→v3 补 id、v4→v5 补 ssh 字段、旧目录迁移、`histories.json` 往返与权限、`Message::to_stored/from_stored`、`thinking.json` 往返与完整保留、`local_distill`、`make_skill`、`sanitize_skill`、`skills.json` 读写、`parse_skill_draft` 裁剪、`build_distill_prompt_budgeted` 约束与截断、`instruction_block_for`（含按选择过滤）、`format_date`、`parse_skill_markdown` / `import_skills_from_files`、`sync_skill_cache_at` 只清理托管目录 |
| 3. `validation & invocation` | `validate_bot` 的各类拒绝 / 接受（含 17 种 CLI 的参数顺序、工具预设、额外参数、会话隔离、SSH 校验与远程命令转义） |
| 4. `cleaner & decoder` | ANSI CSI/OSC 剥离、`\r` / `\r\n` / `\t` 处理、跨块 UTF-8 解码与非法字节替换 |
| 5. `stream decoders` | Pi / DSH / Qoder（Claude / WorkBuddy / Amp 形状）/ Gemini（Qwen 形状）结构化事件解析、增量与 Rollback、工具 / 阶段 / 错误事件、`StreamDecoder` 跨块与纯文本回退 |
| 6. `project scan & diff` | 扫描、预算、主目录忽略目录、树视图、变更统计、文件内容读取截断、差异行 |
| 7. `file content & highlighting` | 语言识别与三套主题 `TokenKind::color`、`FileContent` 截断 |
| 8. `manual workspace selection` | `workspace_override` 可测辅助与路径解析 |
| 9. `new workspace creation` | `project::create_workspace_dir` 非法名称拒绝（空 / `..` / 隐藏 / 分隔符 / 超长 / 父目录缺失）、trim 与空目录创建、同名拒绝、绑定后 `build_invocation` 使用新目录 |
| 10. `设置 (global defaults)` | `merge_env` 叠加与机器人优先、`effective_bot`（空 `cwd` 跟随全局默认目录、显式目录保留、远程不进默认目录、全局 env 注入）、`workspace_dir_for`、`validate_global` 合法与拒绝、`GlobalFile::default()`、`load_global` / `save_global`；末尾通知规则：v6 升级、v7 迁移恢复带停止条件的被停用规则、`normalize` 丢弃重复 / 失效 / 自指边并补 id、空模板回退与停用标记保留、`stop_keyword` trim、`render_notify_message` 占位符展开、默认话术含任务文本、`match_notify_stop` 命中肯定并忽略「未通过 / 不通过 / 无法通过」、多关键词按竖线切分、空条件或空结果不拦截 |
| 11. `fake CLI runs` | 临时假脚本（pi / qoder / dsh 等桩），`spawn_run` 验证参数、`NO_COLOR=1`、无会话标志、输出清理、stderr、退出码、停止、截断、`Finished` 为最后事件 |
| 12. `remote SSH run` | 假 `ssh` + 假远程 CLI 端到端验证远程命令拼接、`cd`、`env`、stdin 转发与结果 |
| 13. `structured CLI runs` | 假结构化 CLI 输出 JSON 事件 → `StreamDecoder` → `RunEvent`（`Stdout` / `Thinking` / `Phase` / `Activity` / `Stderr` / `Finished`）端到端流向 |
| 14. `groups & chat logs` | 群聊名唯一性与安全性校验、群聊 md 追加（标题 / 发言者 / 时间戳 / 0700 / 0600）、`read_group_chat` 读取 / 缺失 / 非法名 / 超长截断、删除与幂等、`normalize` 保留无伪机器人的纯群聊、旧配置迁移跳过历史 Leader 伪机器人且保留真实机器人与群聊、`reassign_bot_group`（入组 / trim / 目标不存在拒绝 / 移回不入群 / `normalize` 保留） |
| 15. `memory warehouse`（`test_memory`） | `folder_name`、记录文件名、写入路径、内容含完整可复现上下文（角色 / 提示词 / Skill / 过程 / 改动文件）、同秒不覆盖（`-2.md`）、列文件夹与 `.md` 计数、新在前、预览等于全文、拒绝路径穿越与非 `.md`、缺失根目录返回空、合并方式标签、合并提示词（来源与两种方式差异）、160 KB 上限拒绝、去外层代码围栏、合并文档头部与来源、合并写入与同秒 `-2.md`、删除所选并拒绝穿越与非 `.md` |
| 16. `harness modules`（`test_harness_modules`） | 临时覆盖 `ISME_CONFIG_DIR` / `ISME_CHECKPOINT_DIR` 并恢复，5 个配置文件路径与时间格式化；`tasks` 入队 / 重试上限 / 通知恢复 / 状态转换 / 重启恢复 / 取消幂等 / 0600 写盘 / 坏 JSON 回退不覆盖 / 移除；`trigger` cron 校验与匹配（含区间与步长）/ 占位符 / 新建装填 / 模板到期 / 分钟去重 / 清洗失效模板引用 / 往返；`checkpoint` 路径校验与哈希 / 快照跳过隐藏与重型目录 / 差异检测 / 回滚恢复 / 加载 / 删除；`custom_cli` 校验 / ID 修复 / 往返 / 查找；`ipc` 帮助文本 / 参数分发 / 短临时目录 Unix socket 往返 |
| 17. `CLI 更新监控`（`test_cli_updates`） | 版本解析与比较（含 prerelease）、自检与 pip 输出提取最新版本、Provider 到官方版本源与升级命令映射、pending 状态、不支持 Provider 永不报更新、目标去重、旧 `global.json` 自动检查开关迁移 |
| 18. `合并工作台与返回对话`（`test_studio_window`） | 工作台视图标签为「工作台」、五个标签（凝练精华 / 展示自我 / 任务队列 / CLI 更新 / 思维沉淀）且 ID 唯一、聊天页与工作台视图名称区分、新增界面文案均有英文词条 |
| 19. `CLI token 消耗`（`test_usage_tracking`） | usage 从 JSON / 文本解析并忽略上下文提示、流式扫描器按行提取、字符估算权重、白 / 灰 / 绿 / 黄 / 红五档色阶与色值、账本按天与机器人聚合且真实覆盖估算、版本化 JSON 往返与 0600 落盘、弹窗文案英文覆盖 |
| 20. `performance fast paths`（`test_perf_optimizations`） | `Cleaner` ASCII 快路径、`Utf8Decoder` 完整块快路径与非法字节慢路径、`UsageScanner` 预筛与一次性 drain、大小写变体预筛不漏、`diff_counts` 与 `diff_texts` 一致、`highlight_cached` 与 `highlight` 一致且复用 token、版本探测并发排空 300 KB 不死锁 |
| 21. `token-saving policies`（`test_token_saving`） | 预算预估拆分与总计、单请求 / 每日预算闸门与推荐配置、精简 Skills 清单不含正文、记忆摘要块与轻量估算、三档成本预设、重复提交去重窗口与有界历史、对话裁剪保留起始主题与最近消息、省 token 版凝练提示词更短、`global.json` 新字段往返与清洗 |
| 22. `reliability & experience`（`test_reliability_and_experience`） | 单任务超时夹取与全局费用字段清洗、假慢 CLI 超时回收进程组并标记 `timed_out`、cron 错过补偿 `skip` / `once` / `all` 与策略归一、内部任务用量 / 校准系数 / 今日估算费用 / 费用预算闸门、30 天方块含内部任务总量、`.ismebak` 备份导出导入往返 / 导入前快照 / 路径白名单 / 校验损坏拒绝、Markdown 块级解析与块数上限、全局搜索大小写不敏感与摘要预览、英文词典唯一且按 Unicode 升序并覆盖新增文案、状态栏图标像素与菜单 tag 映射、状态栏菜单标签随 Dock 显隐、原生应用菜单项数与 Dock 开关、`hide_dock_icon` 往返与默认值、状态栏与原生菜单英文覆盖 |
| 22.1 `dawnlight colour-blind theme`（`test_dawnlight_theme`） | 默认 Rainbow 而非 Dawn、旧 `light` / `dark` 迁移到 Dawn、Okabe-Ito 蓝橙状态色互异、十类语法配色互异、六段静态晨光带色值与英文词典覆盖（移除旧光亮 / 深色词条） |
| 23. `starfield warp theme`（`test_starfield_warp_theme`） | `Theme::Warp` 在 `ui.json` 往返并序列化为 `warp`、调色板与冰蓝强调色区分、十类语法高亮颜色互异且与黎明曙光主题不同、16 个静态星点坐标与不透明度在界内、主题名称与说明英文覆盖 |
| 24. `rainbow realm theme`（`test_rainbow_realm_theme`） | `Theme::Rainbow` 为默认且与 `UiFile::default()` / `theme_index` 一致、`ui.json` 往返并序列化为 `rainbow`、调色板与虹紫强调色、十类语法色互异且与黎明曙光不同、7 个彩虹色段互异、群聊框三档（`compact` / `standard` / `relaxed`）往返与未知值回落 `standard`、三主题 `accent_soft` 均不等于纯白 `surface`、群聊框文案英文覆盖 |
| 25. `robot group task dispatch`（`test_group_task_dispatch`） | `parse_mention` 最长名 / 词边界 / 未知 @ 回退广播、`short_summary` 空白压缩与字符安全截断、`completion_reply` 保留多行完整回答（超 160 字不截断）与空结果回退、`pick_claimant_excluding` 忙碌排除 / @ 定向 / 全员忙排队 / 轮转公平 / 转发者排除、`prepare_forwarded_message` 按用户消息解析 @ 且不自我触发、`enqueue` 与群任务记录、`group_tasks.json` 0600 往返与损坏回退、`chain_used` / `exclude_bot_id` 持久化、`Claimed` 元数据 JSON 往返、`TaskSource::Group` 序列化与标签、新增文案英文覆盖 |
| 26. `group memory warehouse & unique names`（`test_group_context_and_names`） | 思维沉淀路径 `~/.isme/memory/<群名>/<群名>.md` 与非法群名拒绝、完整记忆不截断写入且不含聊天话术、连续 30 轮只增不减零裁剪、尾部 512 KiB 边界读取与 12 条 / 6000 字符注入预算、摘要标题显示 memory 子目录路径、删除文件与空目录、机器人与群聊名称不区分大小写唯一与去重 |
| 27. `Me identities & webhook forwarding`（`test_me_roles_and_forwarding`） | 每群唯一「我」身份 ID 且与用户发言同权同源、默认关闭 webhook、旧配置补齐并保留设置与孤立身份清理、仅保留有效 bot→MeRole 边、webhook 地址校验、停止关键字否定语境保护、转发消息写入群聊记录、JSON 载荷字段与本地回环 HTTP POST 端到端投递、英文词典覆盖 |
| 28. `click-to-open thinking panel`（`test_thinking_panel_toggle`） | 思考过程面板默认收起 `THINKING_OPEN_BY_DEFAULT = false`，展开 / 收起文案英文覆盖 |
| 29. `group transcript parsing & search`（`test_group_transcript_parsing`） | 仅规范时间戳头 `## YYYY-MM-DD HH:MM:SS · 发言人` 切分消息、转发正文中的 `## 标题` / `# 标题` 留在「我」的同一气泡、`collect_search_hits` 可按群聊消息内容（命中 `group:<id>`、标题含群名与发言人）与群名搜索、`group_chat_gap_to_bottom` 离底距离（贴底 0、上滚超容差） |
| 30. `Me name & webhook settings`（`test_me_role_name_and_webhook`） | 改名清洗与回退、自定义名称与 Webhook 配置迁移往返、旧 `tags` 字段读取兼容忽略、弹窗文案英文覆盖与废弃词条移除 |
| 31. `Me inbound webhook`（`test_me_inbound_webhook`） | 每群唯一入站令牌且默认关闭、环回 URL 构造、令牌清洗与重建、v14→v15 兼容迁移、JSON / 标题 / 来源 / 请求头令牌 / 纯文本解析、错误方法 / 路径 / 超大请求体拒绝、临时端口真实环回 POST 200 并投递、错误令牌 401 不入队、弹窗文案英文覆盖 |
| 32. `Me execution queue & w/r bot counts`（`test_me_execution_queue_and_bot_counts`） | `group_bot_counts` 按群单遍统计就绪 / 执行中（忽略未知群）、每个「我」队列 1000 条上限与满额拒绝、多身份隔离、派发关联 / 失败退避重试 / 执行后出队、逐条删除与删群清理、私有目录 JSON 往返、英文词典覆盖 |
| 33. `per-bot periodic group memory read`（`test_group_memory_periodic_read`） | v16→v17 默认 15 轮 / 3600 秒、阈值自定义与持久化、0 回落默认、`MemoryReadStates` 首次读取 / 读后计数归零 / 满 15 轮触发 / 未满轮可调阈值 / 1 小时与自定义时间触发 / 同群机器人独立计数、`memory_reads.json` 私有往返、删群与删机器人清理、沉淀上下文读取与英文覆盖 |

假脚本只存在于 selftest 临时目录，随测试结束清理。通过时打印 `selftest passed: N checks`、退出码 0；失败列出失败项并返回 1。

### 12.2 手工 / 端到端验证经验

- **自动化权限与隔离**：本机 `CGPreflightPostEventAccess=false`、`AXIsProcessTrusted=false`，`CGEvent` 合成键鼠不可用，桌面事件注入对临时实例通常无效；用 `ISME_CONFIG_DIR=/tmp/<临时目录> ./target/release/isme` 隔离启动，或替换 `/Applications/IsMe.app` 后重启并 `screencapture -x /tmp/xxx.png` 目视检查。隔离运行不做旧目录迁移。Skill 缓存、群聊、思维沉淀分别可用 `ISME_SKILL_CACHE_DIR`、`ISME_CHAT_DIR`、`ISME_MEMORY_DIR` 隔离；绝不指向真实目录。
- **截图**：`screencapture -x /tmp/x.png` 全屏；单窗口用 `screencapture -x -o -l <windowid>`；截图前关闭遮挡窗口并用 `open -a` 激活。显示器休眠时 `CGWindowList` 可能报告缩放窗口：先 `caffeinate -u -t 4`，等约 1.8 秒再启动。
- **重启**：`pkill -x isme` → `rm -rf /Applications/IsMe.app && cp -R dist/arm64/IsMe.app /Applications/IsMe.app` → `open -a /Applications/IsMe.app` → `pgrep -x isme`；终止旧实例产生的后台任务退出码 143 属预期。
- **E2E 回归清单**（历史已验证场景，按模块）：
  - 启动与主题：空配置欢迎页（不展示 CLI 检测结果，仅「＋ 新建机器人」）、创建页 CLI 卡片检测与「一键安装」、三主题切换（`theme-dawn` / `theme-warp` / `theme-rainbow`、`ui.json` 落盘与重启保持，静态晨光带 / 星云 / 彩虹光带均无动画）、状态胶囊三色（已就绪绿 / 运行中黄 / 未安装红）。
  - 对话与思考：假 Pi 发送任务 → `histories.json` 写入 user/assistant、重启恢复、`--append-system-prompt` 带原系统提示词、`-p --` 带原任务；右侧「思考过程」默认收起（仅 `▸ 思考过程 点击展开` 与状态点），点击 `thinking-toggle` 展开显示记录并落盘 `thinking.json`，再点收起。
  - 清空选择卡与 Skill：点击清空只出现选择卡（不调 CLI、不改文件）；「取消」收起；「不生成，直接清空」清空并提示；「生成 Skill 并清空」显示「精炼中」/「取消精炼」/「正在精炼 Skill…」，成功则保存 Skill 并清空对话，取消保留原对话；Skill 页启用 / 停用、复制、两步删除、`import-skills` 导入 `.md`（frontmatter 与纯文本）、同名合并、缓存目录 `SKILL.md` 与 `.isme-skill` 标记、删除后缓存清理；「对话 Skill」行默认全选、点击取消后发送不注入、侧栏 / 输入提示同步、清空对话后重置。
  - 项目面板与键盘：目录树展开折叠、单击 / 双击文件打开高亮、横向滚动、改动统计、选择目录 / 恢复、主目录扫描不卡死；上下方向键在聊天页循环切换机器人（设置页不触发）。
  - 远程与结构化：SSH 远程（假 ssh 或真实远端）命令拼接、远程目录、占位面板、输出与思考记录；结构化 CLI（Claude / WorkBuddy / Gemini 等格式）假脚本的正文、思考、工具卡片与错误卡片。
  - 群聊与「我」：创建唯一命名群聊（重名报错）→ 直接进入 `View::GroupChat`（无伪机器人）→ 群内创建假 CLI 机器人 → 发消息写入 `~/.isme/chat/<群聊名>.md` 并进入 `group_tasks.json` → 空闲成员抢单、接单者以自身角色回复「收到」（`group_task::CLAIM_REPLY`，用户消息不重复写入）→ 完成后回复「执行完毕 · 结果短摘要」到同一 md；给 A 配置「完成后通知」指向本群「我」后，转发消息以「我」写入同一 md 并进入 `group_tasks.json`（`speaker = 我`、`chain_used` 携带规则 ID、`exclude_bot_id = A`），其他空闲机器人 B 抢单回复「收到」与「执行完毕」，A 不接自己的转发、无循环；`~/.isme/memory/<群名>/<群名>.md` 每轮任务各追加完整记忆全文（不写用户消息、「收到」与「执行完毕 · 短摘要」），连续任务条目递增 → 侧栏群聊两步删除后组内机器人、历史与 md 一并消失。
  - 「我」弹窗与通知绑定：点击群成员条「我」胶囊 → 改名（如「老王」）、配置 Webhook 地址与开关 → 保存后显示新名与状态圆点；机器人未绑定「完成后通知」时，即使群任务回复里写了「推送给我」也不产生「我」消息；绑定后按模板以「我」写入群聊并进入 `group_tasks.json`（`exclude_bot_id = A`、`chain_used` 携带规则 ID），其他空闲机器人可抢单、A 不接自己的转发、无循环。
  - 设置：隔离 `ISME_CONFIG_DIR` 写入 `global.json`（默认目录指向测试目录、`global_env` 含 `GLOBAL_ONLY` / `SHARED`）→ 设置页显示主题卡片、默认目录、全局环境变量与 `global.json` 路径 → 空 `cwd` 机器人的项目面板与 `effective_bot` 跟随默认目录、显式 `cwd` 保留自身目录 → 假 CLI 实跑可见全局 env 注入且机器人同名 key 覆盖全局 → 保存校验失败提示且不改磁盘。

## 13. 开发约束与安全要求

- **绝不读取或打印凭据**：不读取或打印 `~/.dsh/.credentials.yaml` 或任何凭据 / 密钥文件；设置里的环境变量以明文存于 `bots.json`，不得打印到日志或文档。
- **不静默安装**：应用启动、CLI 检测、创建机器人等流程绝不自动执行安装命令，不修改 shell 配置、PATH、系统目录或第三方 CLI 安装；仅当用户在界面明确点击「一键安装」时，才在后台通过 `/bin/sh -c` 执行该 CLI 的 `Provider::install_command()` 官方命令并把结果显示在界面；无内置安装命令的 CLI（DSH、Kimi）只展示说明与文档链接。
- **测试禁止调用真实 CLI**：会消耗额度并可能依赖真实凭据；只用 selftest 假脚本或 `/tmp` 下自建假 CLI 桩（及假 `ssh`），不发起真实模型请求；Skill 精炼测试只用假 CLI 或本地回退路径。
- **不触碰真实用户配置与缓存**：手工 / E2E 测试使用临时 `ISME_CONFIG_DIR`（及按需的 `ISME_SKILL_CACHE_DIR`、`ISME_CHAT_DIR`、`ISME_MEMORY_DIR`），不修改或重写 `~/Library/Application Support/IsMe/`、旧的 `light-agent/`、`~/.isme/skill/`、`~/.isme/chat/`、`~/.isme/memory/`。
- **开发完毕运行一次**（第 0 节规则 1）：改完代码 `cargo fmt` 并运行应用（建议临时 `ISME_CONFIG_DIR`）；成功不处理，失败则读 `~/.isme/log/` 最近时间的 `isme_yyyyMMddHHmmss.log` 修复后重跑；打包后用户反馈失败时上传该日志即可（日志不含凭据或对话内容）。
- **不留临时调试代码**：交付物中不留未请求的调试钩子或样例数据（历史遗留 `ISME_DEBUG_RESIZE` 仅在设置该环境变量时写 `/tmp/isme_resize.log`，默认无副作用，可在后续清理时移除）。
- **不修改不相关文件**：不创建用户未要求的文档；文档变更仅限用户明确要求的 `README.md` 与 `AGENTS.md`。
- **许可合规**：GPL-3.0-or-later 发布，`LICENSE` 必须保留 GPLv3 原文（不改写正文），`Cargo.toml` 的 `license` 与 `README.md`「开源协议」章节保持一致；新增依赖前确认与 GPLv3 兼容（MIT / Apache-2.0 / BSD 等宽松协议可，禁止 GPLv2-only 或其他不兼容代码）。
- **git**：用户未授权时不执行 `git add` / `commit` / `push`。

## 14. 已知限制与后续注意点

- **单次非交互调用**：对话区以无新依赖的块级解析器渲染轻量 Markdown（最多 240 块、代码块 16,000 字符，不是完整 CommonMark，不支持表格 / 图片），没有工具审批交互 UI；每个任务独立子进程且固定为独立会话，只发送本轮最新一条任务文本（含角色 / 提示词 / Skill 前缀），不传历史、不传任何会话延续参数。
- **多机器人并行**：不同机器人可同时各自运行 / 精炼（各自独立槽位、历史与思考，思考面板始终显示当前选中机器人的内容），同一机器人仍单任务；后台机器人的项目面板基线只在它被选中时建立，故其「本轮改动文件」可能提示没有基线；并行数不设硬上限，内存占用随同时运行的 CLI 与输出上限增长。
- **持久化边界**：对话记录按机器人保留最近 30 条 / 约 1 MB；`system_prompt`、`role`、全局合并提示词与定时任务提示词支持多行编辑浮层（Enter 换行、Cmd+Enter 或「完成」写回表单，再点所在页「保存」，粘贴保留换行）；思考记录与 Skill 无总量上限（思考单条 128 KB，Skill 正文 20,000 字符）。
- **本地精炼 `local_distill`**：确定性的关键词启发式（词项 / 二元组 / 单字重合），不是语义理解——同义改写的追问或未命中锚点关键词的相关内容会被丢弃，而对锚点的直接回复始终保留；CLI 精炼的「剔除无关内容」与字数限制依赖模型遵循提示词，超出部分由 `parse_skill_draft` 硬截断；调整其章节格式、上限或过滤规则时须同步 selftest、单元测试与 `README.md`。
- **Skill 边界**：支持对话精炼与外部 `.md` 导入，管理页不支持界面内手动编辑正文；已启用为全局总开关，每机器人用 `BotConfig.skill_ids` 独立绑定（缺省跟随全局已启用，可显式空数组不绑定），发送时再与当前对话「对话 Skill」临时勾选求交集；「对话 Skill」与「对话记忆」勾选按机器人各自独立且仅存内存，重启后恢复全选 / 清空重置（思维沉淀文件由所有机器人共享）；删除 Skill 后其他机器人 `skill_ids` 残留 id 不生效，下次保存设置时随草稿清理；缓存托管目录依赖 `.isme-skill` 标记，用户手删标记后不再自动清理；`refined_by = "import"` 只展示来源，不记录原始文件路径。
- **CLI 能力差异**：DSH headless 不支持模型 / 推理 / 工具 / 最大轮数，相关 UI 对 DSH 隐藏或仅为说明文本；没有系统提示词参数的 CLI（含 DSH）采用「任务提示词前置 + `---` 分隔」注入角色、系统提示词与 Skill；角色与提示词对所有普通机器人生效；若某 CLI 日后支持新参数，须同步 `Provider` 能力列表、设置页、`runner::build_invocation`、`submit_prompt` 注入分支与 selftest。
- **主题与输入框**：`input.rs` 不维护主题色常量，`set_theme_global` 调 `input::set_theme_colors` 把当前 `Palette` 的 `ink` / `faint` / `surface` / `line` / `accent` 同步给输入框；新增主题只需扩展 `config::Theme`、`palette_for` 与 `highlight::TokenKind::color`。
- **仅内存的状态**：`theme`、`lang`、`group_box_size` 写 `ui.json`；侧栏宽度、列宽比例、折叠状态、日历月份与范围、输入草稿（`composer_drafts`）、对话 / 思考滚动位置（`transcript_scrolls` / `thinking_scrolls`）与清空选择卡（`clear_choice`）只保留在当前进程；各机器人滚动句柄独立，首次打开滚到最新，之后切换恢复；后台或通知运行只对它自己的句柄 `scroll_to_bottom`，不移动当前查看中的其他机器人。
- **项目面板预算**：扫描 / 统计受 12,000 条目 / 250 ms / 目录树 2,500 项 / 无深度上限 / 主目录忽略重型目录限制，超大目录的树与统计可能不完整；远程机器人不在本地显示远程文件树与内容。
- **仅 macOS**：移植需替换 `gpui-platform` 配置、`WindowAppearance`、进程组 / 信号（`process_group`、`libc::kill`）、`std::os::unix` 权限 API、`BUNDLED_DSH` 路径与打包脚本；顶部状态栏小图标与 Dock 显隐依赖 `menubar.rs` 的 `objc2-app-kit` 强类型绑定与 `ActivationPolicy`，非 macOS 下菜单安装为空操作。
- **发布产物**：ad-hoc 签名、未公证；`scripts/package_macos.sh` 依赖 `swift` / `sips` / `iconutil` / `hdiutil` / `codesign`，并把 `scripts/install_from_dmg.sh` 作为 `安装 IsMe.command` 放进 DMG（运行依赖 `osascript` / `PlistBuddy` / `mdfind` / `ditto` / `lsregister` / `xattr` / `open`，权限不足时经管理员授权完成替换）。
- **群聊与记录**：群聊名与机器人名均不区分大小写唯一（创建 / 改名 / `normalize` 三处保证）；群名同时作为 `~/.isme/chat/<群名>.md` 与 `~/.isme/memory/<群名>/<群名>.md` 的目录名；群聊思维沉淀只增不减，每轮任务追加完整记忆全文（无压缩、不记聊天），群任务注入仅从文件尾部按唯一锚点解析并将参考块内 `## [` 降级为 `### [`，按 ≤12 条 / 6000 字符预算截断；群聊记录只追加不裁剪（单条 ≤20,000 字符），长期高频会增长；群聊页展示上限 4 MiB / 200,000 字符（超限提示截断，用「聊天文件打开」看完整文件）；群聊页没有清空按钮，只有删除群聊会删记录文件；Skill 精炼不写群聊 md；群内只记录用户消息一次、接单「收到」与最终答复（含失败 / 中断占位），不记思考、stderr 或重复用户消息。
- **设置（`global.json`）**：全局环境变量明文保存；默认项目目录只作用于本机且 `cwd` 留空的机器人（远程保留自己的远程目录，显式填写过目录的绑定自身）；修改只影响之后的保存校验、新任务与项目面板刷新，运行中任务保持启动时的目录与环境；外观主题仍单独存 `ui.json`（`dawn` / `warp` / `rainbow`），`hide_dock_icon` 与费用预算等存 `global.json`（v5）；合并提示词为空时沿用内置说明，附加 Skill 只注入仍启用者，合并仍需通过同名普通机器人执行。
- **模型下拉扫描**：「CLI 配置模型」为只读、尽力而为的本地文件扫描——不调用 CLI（避免登录、联网与额度消耗），JSON / JSONC / TOML / YAML 用手写轻量解析，只覆盖第 8 节列出的常见写法；各 CLI 格式变化时须同步 `collect_*` 函数、单元测试与 selftest；上限 8 MiB / 单 CLI 2000 / 模型名 ≤200 字符且不能含空白，缺失或坏文件静默忽略；远程机器人无法读取远端配置，只保留 `Provider::models()`；`model_options` 只在进入设置页与展开模型下拉时刷新。
- **完成后通知（自我对话）**：仅来源任务 `RunStatus::Done` 时触发，失败 / 停止 / 取消 / 被信号终止 / 通道意外关闭均不通知；通知队列与任务统一持久化到 `tasks.json`，重启后恢复排队并继续通知链（运行中中断的任务重新入队）；防循环依赖「同一条规则在一条链里只用一次」+ `NOTIFY_MAX_CHAIN = 16`，多个不同规则互引仍可能形成较长链；停止条件只检查来源机器人本次输出的 `result`（不看整段对话或目标输出），大小写不敏感子串、多关键词任一命中即停，否定前缀（`不未没…` / `无法` `没有` `尚未` 等）只做启发式忽略，仍可能误触发或漏触发，关键词需写明确；命中只拦截该次对话对该规则的这一次通知（不改 `enabled`、不写盘、不动其他对话已入队通知，规则保持启用，其他对话完成仍按规则判断）；话术只做文本占位符替换（不渲染 Markdown、不二次展开或递归），模板与展开结果按 4,000 / 1,000 / 6,000 / 12,000 裁剪；通知消息在目标对话是普通用户消息、群聊 md 记「通知 · 来源机器人」，不保存规则来源或跳数；运行中改规则只影响之后入队的通知；通知运行不切换项目面板或对话滚动。
- **角色 / 提示词 / Skill 绑定**：`role`、`system_prompt`、`skill_ids` 写在单行输入框与胶囊标签中，角色按 `你的角色：{role}` 文本前置（不是结构化 system role 切换）；SSH 远程机器人与本机一样把角色与 Skill 随任务传给远端 CLI；同一 Skill 可被多个机器人绑定，解除绑定只影响该机器人。
- **思维沉淀（`~/.isme/memory`）**：每轮任务与每次合并各追加新记录（`<机器人>/<日期 yyyyMMdd>/<机器人>_<时间>.md`），不覆盖、不自动清理，长期高频会持续增长；界面不能编辑记忆文件，只能勾选（含全选）删除当前文件夹内 `.md`，删除立即生效、不进废纸篓、不可恢复；普通机器人任务记一条（群任务与 Skill 精炼不产生），含本轮思考与工具记录；预览单文件 ≤512 KiB、单目录 ≤500 项、机器人名超 80 字符截断；远程任务不记录本机改动文件；同秒同名以 `-2`…`-99` 区分；不跟随符号链接，拒绝隐藏文件与非法相对路径。合并：只针对当前打开文件夹内勾选的 `.md` 且至少 2 份；单次合计 ≤160 KB，单文件 >512 KiB 不参与（读取截断时直接拒绝）；需存在与文件夹同名且 CLI 可执行的机器人，机器人被删或改名后该文件夹不支持合并；非零退出 / 取消 / 空内容不生成；保留来源记忆，压缩比例由提示词约束、实际篇幅取决于模型。对话喂给 AI：面板按机器人文件夹列出 memory 根下全部机器人（及日期子目录与 `.md`），旧版直接在机器人文件夹下的记忆不进入该面板（仍可浏览 / 合并 / 删除）；单次合计 ≤160 KB、单份 ≤512 KiB（超限或读取失败报错且不启动任务）；路径与全文只前置到本轮任务文本，不写对话历史、不修改记忆文件；开关与勾选按机器人独立且仅存内存（切换互不影响、清空对话也不复位、重启需重选）；通知触发的运行不注入记忆；旧记忆不会自动迁移进日期子目录。
- **展示自我（`StudioTab::Boss`、`boss.json`、`report.rs`）**：模块机器人独立存于配置目录 `boss.json`，不写入 `bots.json`、不出现在聊天 / 群聊 / 通知；配置入口复用完整设置页（CLI、模型、权限、工具、SSH、Skill 等与聊天页一致），未配置时显示「配置模块机器人」，配置后隐藏、由机器人头像 /「设」角标进入；需先保存模块机器人并确保其 CLI 可用；日历只按天选范围（含首尾两天），月份切换与范围仅保留在当前进程，重启回到今天单日；进入页面列出 `~/.isme/memory` 下全部文件全名（含路径，不区分机器人与文件类型）并支持勾选 / 全选；生成报告不合并 / 写回，直接以勾选文件原文与所选日期内 `~/.isme/chat/*.md` 群聊对话（按 `## YYYY-MM-DD HH:MM:SS · 发言者` 块日期过滤）为材料，结合模块机器人角色 / 系统提示词 / 绑定 Skill；至少勾选一份思维沉淀文件，否则拒绝启动；单次材料合计 160 KiB 预算，超额按顺序跳过并在提示词末尾注明，一份都放不下或范围内无材料则报错不启动；报告由模块机器人以一次性只读调用（复用 `build_distill_invocation`，无工具）生成，只取 stdout，取消 / 失败 / 非零退出 / 空输出都不写文件；生成前可自取报告名（留空用范围：单日 `YYYY-MM-DD.md`、跨日 `YYYY-MM-DD_YYYY-MM-DD.md`），重名追加数字（`名称2.md` 起）不覆盖；存于 `~/.isme/report/sb/boss`（`ISME_REPORT_DIR` 可覆盖根目录），预览最多读 512 KiB；生成不写对话历史、思考、`bots.json` 或思维沉淀。候选路径行可逐条删除（两步确认，仅删 `~/.isme/memory` 内普通文件，删后 `memory::prune_empty_dirs` 清理空父目录并回退记忆页浏览目录）；报告历史每份可删：点 `boss-report-delete-{name}` 进入待确认（按钮变「确认删除」），再次点击才删该 `.md`，只允许 `~/.isme/report/sb/boss` 内的普通文件（`report::delete_report` 校验文件名，拒绝符号链接与目录），删除当前预览的报告后自动切到最新一份或清空预览。
- **双栏滚动边界**：报告预览与左栏历史列表各自记录上一事件后的真实偏移作为边界判断依据（不能用 `offset − delta` 反推，因 GPUI 会把偏移 clamp 在 `-max_y`），到达顶部 / 底部后放行给外层页面；4 处 `set_offset(point(0, 0))` 归零点同步清零追踪值（见不变量 76、77）。
- **文档同步**：添加或重命名关键 UI 元素 ID、增删设置字段时同步更新 `README.md` 与 `AGENTS.md`；修改任一 JSON 结构（`bots.json` / `histories.json` / `skills.json` / `thinking.json` / `ui.json` / `global.json` / `boss.json` / `tasks.json` / `schedules.json` / `checkpoints.json` / `custom_clis.json` / `usage.json` / `group_tasks.json` / `me_queues.json` / `memory_reads.json`）时递增对应版本常量，并在加载 / `normalize` 中提供向后兼容迁移。
