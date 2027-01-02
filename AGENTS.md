# AGENTS.md — IsMe 编程代理指南

> 面向接手或修改本项目的编程代理：必须遵守的硬规则与文档导航。架构、关键不变量、UI 元素 ID、配置模型与验证方式见 [DEVELOPMENT.md](DEVELOPMENT.md)；版本历史见 [CHANGELOG.md](CHANGELOG.md)；面向用户的功能与配置说明见 [README.md](README.md)。

**仓库速览**：Rust（edition 2024）+ GPUI 0.3.0 的 macOS 原生桌面应用；约 69,535 行（`src/main.rs` 29,669 行）；当前版本 `2.14.9`（以 `Cargo.toml` 为准）；`EN_TABLE` 1461 条；单元测试 124 通过 + 1 忽略；`--selftest` 683 项。项目原名 lah，现名 **IsMe**（包名 / 二进制 `isme`，窗口标题 `IsMe`，app_id `dev.isme.app`）；本机仓库目录 `~/GitHub/lah`（历史路径 `~/Projects/light-agent`）；旧环境变量 `LIGHT_AGENT_CONFIG_DIR` 与旧配置目录仅用于兼容迁移。

**怎么用这些文档**

| 你要做什么 | 先看哪里 |
| --- | --- |
| 每次动手前（必读） | 本文件第 0 节（规则）→ `DEVELOPMENT.md` 第 6 节（关键不变量） |
| 找代码位置 | `DEVELOPMENT.md` 第 4 节（模块地图）→ 第 5 节（运行时架构） |
| 改界面 / 加按钮 | `DEVELOPMENT.md` 第 7 节（视图与元素 ID）→ 5.11（主题与视觉） |
| 改配置 / 数据结构 | `DEVELOPMENT.md` 第 8 节（配置模型与迁移）→ 第 6 节相关不变量 |
| 验证与排障 | `DEVELOPMENT.md` 第 2 节（快速命令）→ 第 12 节（测试与验证）→ 5.17（启动日志） |
| 交付前自查 | 本文件 0.1 → `DEVELOPMENT.md` 第 13 节（安全与约束）→ 第 14 节（已知限制） |
| 查版本变更 | `CHANGELOG.md` |

## 0. 开发规则（必须遵守）

### 0.1 交付流程

1. **改完立即运行一次**：每次完成代码修改先 `cargo fmt`，再运行应用（`cargo run`，或 `cargo build` 后启动 `./target/debug/isme`；建议配合临时 `ISME_CONFIG_DIR` 与超时，避免干扰真实配置）。运行成功即进入收尾；失败则读取 `~/.isme/log/` 中文件名时间最近的 `isme_yyyyMMddHHmmss.log`（每次启动新建），按报错修复后重跑直到成功。`cargo test` / `--selftest` / 截图 / 隔离 UI 核对仅在用户明确要求时执行。打包后用户反馈运行失败时，请其上传最近的启动日志。
2. **默认收尾**：规则 1 通过后同步完善 `README.md`、`DEVELOPMENT.md`、`CHANGELOG.md` 与 `AGENTS.md`（功能说明、操作流程、UI 元素 ID、数据结构版本、模块行数、不变量、版本历史），按 0.3 把 `Cargo.toml` 版本 +1（同步 `Cargo.lock` 中 `isme` 版本），最后简要汇报改动、运行结果与文档更新。不主动打包。
3. **打包只由用户显式触发**：仅当用户明确说「打包」时才执行 `scripts/package_macos.sh`（默认 `arm64`；本机为 x86_64 时用 `RUSTC=/opt/local/bin/rustc bash scripts/package_macos.sh x86_64`）。
4. **不改用户未要求的东西**：不执行 `git add` / `commit` / `push`；不创建未要求的文档，文档改动仅限 `README.md`、`DEVELOPMENT.md`、`CHANGELOG.md` 与 `AGENTS.md`。

### 0.2 编码规范（命名 / 注释 / 格式化）

- **命名**：类型 / trait / 枚举变体 / 泛型参数大驼峰（`LightAgent`、`View::Studio`、`ChangeKind::Modified`）；函数 / 变量 / 字段 / 模块 snake_case（不得 camelCase）；常量与静态量 SCREAMING_SNAKE_CASE；模块文件 snake_case；不用无意义缩写（`cfg` / `mgr` / `usr`），仅保留既有 UI helper 历史命名（`btn_ghost`、`btn_primary`、`btn_subtle`、`pal()`）。
- **双语注释（每个 `fn` 必须有，无例外）**：含 trait 实现方法、`#[test]` 与 selftest 分组函数；固定两行 `///`，中文在前、英文在后、语义对应，英文首字母大写并以句号结尾；放在属性之上，修改行为时同步更新，大段逻辑内部可用普通 `//`。缺失视为未完成。

  ```rust
  /// 中文功能描述（说明做什么）。
  /// English description of what it does.
  ```

- **格式化与静态检查**：以 `cargo fmt`（默认配置，无 `rustfmt.toml`）为准；交付前 `cargo fmt --check` 无差异，`cargo clippy --all-targets -- -D warnings` 零告警；不得用 `#[allow(...)]` 压制长参数列表等告警（>7 个参数的内部函数改用具名结构体，见不变量 55）。

### 0.3 版本号迭代规则

- **唯一来源**：`Cargo.toml` 的 `[package] version`（`Cargo.lock` 中 `isme` 包同步），不在源码另立常量；发布产物 `dist/IsMe-<version>-<arch>.dmg` 自动取自该字段。
- **每次交付 +1**：一次用户请求的完整落实（含纯文档 / 配置改动）递增 1 次；不得跳过、停滞、回退或多加。
- **三段式 `主.次.修订`，每段 `0`–`25`，满 `25` 再加一即进位归零**（等价 26 进制）：`1.0.25` → `1.1.0`，`1.25.25` → `2.0.0`，`2.12.25` → `2.13.0`，`2.25.25` → `3.0.0`；任何一段不得出现 `26` 及以上。
- **编译期校验**：`src/main.rs` 顶部 `const _: () = assert!(assert_valid_version(env!("CARGO_PKG_VERSION")))` 校验三段均在 `0`–`25`。


## 常用命令

```sh
source "$HOME/.cargo/env"                   # 非交互 shell 先加载 cargo
cargo build && ./target/debug/isme          # 构建并运行（改动后必做，见 0.1）
cargo fmt --check                           # 格式检查
cargo clippy --all-targets -- -D warnings   # 零警告检查
cargo test                                  # 111 个单元测试：110 通过 + 1 忽略
./target/debug/isme --selftest              # 隐藏自检：683 项
```

发布构建、打包、单实例 CLI 子命令等完整命令见 [DEVELOPMENT.md](DEVELOPMENT.md) 第 2 节。
