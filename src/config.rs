use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CONFIG_VERSION: u32 = 17;
/// Max number of Skill ids bound to one bot.
pub const BOT_MAX_BOUND_SKILLS: usize = 256;
pub const HISTORIES_VERSION: u32 = 1;
pub const THINKING_VERSION: u32 = 1;
pub const UI_VERSION: u32 = 1;
pub const GLOBAL_VERSION: u32 = 5;
/// `boss.json` 版本号（展示自我模块的独立配置）。
/// Schema version of `boss.json` (the independent 展示自我 module config).
pub const BOSS_VERSION: u32 = 1;
/// Limits for configured bot-to-bot notification (自我对话) messages.
pub const NOTIFY_MAX_TEMPLATE_CHARS: usize = 4000;
pub const NOTIFY_MAX_TASK_CHARS: usize = 1000;
pub const NOTIFY_MAX_RESULT_CHARS: usize = 6000;
pub const NOTIFY_MAX_MESSAGE_CHARS: usize = 12000;
/// Max characters kept for a rule's stop-condition keywords.
pub const NOTIFY_MAX_STOP_CHARS: usize = 200;
/// Hard safety cap on how many notification hops one chain may take.
pub const NOTIFY_MAX_CHAIN: usize = 16;

// Deep, muted tones that stay comfortable on a dark surface while keeping white
// avatar glyphs legible.
pub const AVATAR_COLORS: [u32; 6] = [
    0x357763, // green
    0xA9553F, // terracotta
    0x51609F, // indigo
    0x704F97, // plum
    0x8F632F, // ochre
    0x336C82, // petrol blue
];

/// 可选卡通头像样式：(配置键, 中文名称)。`cow` 为苦兮兮的牛头，`horse` 为苦兮兮的马头。
/// Selectable cartoon avatar styles: (config key, display name). `cow` is the haggard cow head, `horse` the haggard horse head.
pub const CARTOON_AVATARS: [(&str, &str); 2] = [("cow", "牛头"), ("horse", "马头")];

/// 归一化头像样式键：空字符串表示文字头像，其余只接受已知卡通样式，未知值回退为文字头像。
/// Normalises an avatar style key: empty means a text avatar, only known cartoon styles are accepted, unknown values fall back to text.
pub fn normalize_avatar_style(style: &str) -> String {
    let key = style.trim();
    if CARTOON_AVATARS
        .iter()
        .any(|(style_key, _)| *style_key == key)
    {
        key.to_string()
    } else {
        String::new()
    }
}

const BUNDLED_DSH: &str =
    "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Pi,
    Dsh,
    Qoder,
    Claude,
    WorkBuddy,
    Codex,
    Gemini,
    Qwen,
    Kimi,
    OpenCode,
    Aider,
    Cursor,
    Copilot,
    Goose,
    Crush,
    Amp,
    Continue,
    /// Declarative user-defined CLI loaded from custom_clis.json.
    Custom,
}

impl Provider {
    /// CLI providers selectable on the create page.
    pub const ALL: [Provider; 17] = [
        Provider::Pi,
        Provider::Dsh,
        Provider::Qoder,
        Provider::Claude,
        Provider::WorkBuddy,
        Provider::Codex,
        Provider::Gemini,
        Provider::Qwen,
        Provider::Kimi,
        Provider::OpenCode,
        Provider::Aider,
        Provider::Cursor,
        Provider::Copilot,
        Provider::Goose,
        Provider::Crush,
        Provider::Amp,
        Provider::Continue,
    ];

    /// 返回该 CLI Provider 的显示名称。
    /// Display name of this CLI provider.
    pub fn label(self) -> &'static str {
        match self {
            Provider::Pi => "Pi CLI",
            Provider::Dsh => "DSH CLI",
            Provider::Qoder => "Qoder CLI",
            Provider::Claude => "Claude Code",
            Provider::WorkBuddy => "WorkBuddy CLI",
            Provider::Codex => "Codex CLI",
            Provider::Gemini => "Gemini CLI",
            Provider::Qwen => "Qwen Code",
            Provider::Kimi => "Kimi Code",
            Provider::OpenCode => "OpenCode",
            Provider::Aider => "Aider",
            Provider::Cursor => "Cursor CLI",
            Provider::Copilot => "Copilot CLI",
            Provider::Goose => "Goose CLI",
            Provider::Crush => "Crush CLI",
            Provider::Amp => "Amp CLI",
            Provider::Continue => "Continue CLI",
            Provider::Custom => "自定义 CLI",
        }
    }

    /// 返回该 Provider 新建机器人时使用的默认名称。
    /// Default bot name used when creating a new bot for this provider.
    pub fn default_name(self) -> &'static str {
        match self {
            Provider::Pi => "Pi 助手",
            Provider::Dsh => "DSH 助手",
            Provider::Qoder => "Qoder 助手",
            Provider::Claude => "Claude 助手",
            Provider::WorkBuddy => "WorkBuddy 助手",
            Provider::Codex => "Codex 助手",
            Provider::Gemini => "Gemini 助手",
            Provider::Qwen => "Qwen 助手",
            Provider::Kimi => "Kimi 助手",
            Provider::OpenCode => "OpenCode 助手",
            Provider::Aider => "Aider 助手",
            Provider::Cursor => "Cursor 助手",
            Provider::Copilot => "Copilot 助手",
            Provider::Goose => "Goose 助手",
            Provider::Crush => "Crush 助手",
            Provider::Amp => "Amp 助手",
            Provider::Continue => "Continue 助手",
            Provider::Custom => "自定义助手",
        }
    }

    /// 返回该 Provider 新机器人的默认头像符号。
    /// Default avatar glyph for a new bot of this provider.
    pub fn default_avatar(self) -> &'static str {
        match self {
            Provider::Pi => "P",
            Provider::Dsh => "D",
            Provider::Qoder => "Q",
            Provider::Claude => "C",
            Provider::WorkBuddy => "Wb",
            Provider::Codex => "X",
            Provider::Gemini => "G",
            Provider::Qwen => "W",
            Provider::Kimi => "K",
            Provider::OpenCode => "O",
            Provider::Aider => "A",
            Provider::Cursor => "Cu",
            Provider::Copilot => "Co",
            Provider::Goose => "Ge",
            Provider::Crush => "Cr",
            Provider::Amp => "Am",
            Provider::Continue => "Cn",
            Provider::Custom => "自",
        }
    }

    /// 返回该 Provider 默认头像配色在色板中的下标。
    /// Default palette index for the bot's avatar colour.
    pub fn default_color(self) -> usize {
        match self {
            Provider::Pi => 0,
            Provider::Dsh => 4,
            Provider::Qoder => 2,
            Provider::Claude => 1,
            Provider::WorkBuddy => 4,
            Provider::Codex => 5,
            Provider::Gemini => 3,
            Provider::Qwen => 2,
            Provider::Kimi => 0,
            Provider::OpenCode => 3,
            Provider::Aider => 4,
            Provider::Cursor => 1,
            Provider::Copilot => 5,
            Provider::Goose => 0,
            Provider::Crush => 3,
            Provider::Amp => 1,
            Provider::Continue => 2,
            Provider::Custom => 5,
        }
    }

    /// 返回该 CLI 的默认可执行命令名。
    /// Default CLI command name for this provider.
    pub fn default_command(self) -> String {
        match self {
            Provider::Pi => "pi".to_string(),
            Provider::Qoder => "qoderclicn".to_string(),
            Provider::Dsh => {
                if Path::new(BUNDLED_DSH).is_file() {
                    BUNDLED_DSH.to_string()
                } else {
                    "dsh".to_string()
                }
            }
            Provider::Claude => "claude".to_string(),
            Provider::WorkBuddy => "codebuddy".to_string(),
            Provider::Codex => "codex".to_string(),
            Provider::Gemini => "gemini".to_string(),
            Provider::Qwen => "qwen".to_string(),
            Provider::Kimi => "kimi".to_string(),
            Provider::OpenCode => "opencode".to_string(),
            Provider::Aider => "aider".to_string(),
            Provider::Cursor => "cursor-agent".to_string(),
            Provider::Copilot => "copilot".to_string(),
            Provider::Goose => "goose".to_string(),
            Provider::Crush => "crush".to_string(),
            Provider::Amp => "amp".to_string(),
            Provider::Continue => "cn".to_string(),
            Provider::Custom => String::new(),
        }
    }

    /// 返回提示用户安装该 CLI 的命令。
    /// Install command shown when the CLI is missing.
    pub fn install_command(self) -> &'static str {
        match self {
            Provider::Pi => "curl -fsSL https://pi.dev/install.sh | sh",
            Provider::Qoder => "curl -fsSL https://qoder.com.cn/install | bash",
            Provider::Dsh => "",
            Provider::Claude => "curl -fsSL https://claude.ai/install.sh | bash",
            Provider::WorkBuddy => "npm install -g @tencent-ai/codebuddy-code",
            Provider::Codex => "npm install -g @openai/codex",
            Provider::Gemini => "npm install -g @google/gemini-cli",
            Provider::Qwen => "npm install -g @qwen-code/qwen-code",
            Provider::Kimi => "",
            Provider::OpenCode => "npm install -g @opencode/cli",
            Provider::Aider => "python3 -m pip install aider-chat",
            Provider::Cursor => "curl https://cursor.com/install -fsS | bash",
            Provider::Copilot => "npm install -g @github/copilot",
            Provider::Goose => {
                "curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh | bash"
            }
            Provider::Crush => "npm install -g @charmland/crush",
            Provider::Amp => "npm install -g @sourcegraph/amp",
            Provider::Continue => "npm install -g @continuedev/cli",
            Provider::Custom => "",
        }
    }

    /// 返回该 CLI 的安装提示文案。
    /// Human-readable installation hint for this provider.
    pub fn install_hint(self) -> &'static str {
        match self {
            Provider::Pi => {
                "运行 Pi 官方安装脚本，或使用 npm 安装 @earendil-works/pi-coding-agent（需要 Node.js ≥ 22.19）。可点击“一键安装”自动执行官方安装命令，也可复制命令手动安装。"
            }
            Provider::Dsh => {
                "DSH CLI 随 DeepSeek Harness 桌面应用提供。请安装该应用，或在“设置”里把命令改为可用的 dsh 路径（例如已加入 PATH 的 dsh）。"
            }
            Provider::Qoder => {
                "运行 Qoder CLI CN 官方安装脚本。安装后的命令通常为 qoderclicn（别名 qodercn），IsMe 会同时检测这两个名称。"
            }
            Provider::Claude => {
                "使用 Anthropic 官方脚本或 npm 安装 @anthropic-ai/claude-code；命令名为 claude，使用前需在终端执行 claude /login 完成登录。"
            }
            Provider::WorkBuddy => {
                "腾讯官方 WorkBuddy Code CLI：使用 npm 安装 @tencent-ai/codebuddy-code，或运行官方脚本 curl -fsSL https://copilot.tencent.com/cli/install.sh | bash；命令名为 codebuddy（别名 cbc），首次使用需运行 codebuddy 完成登录。"
            }
            Provider::Codex => {
                "使用 npm 安装 @openai/codex 或 brew install --cask codex；命令名为 codex，首次使用需完成 OpenAI 登录或配置 API Key。"
            }
            Provider::Gemini => {
                "使用 npm 安装 @google/gemini-cli（需要 Node.js 20+）；命令名为 gemini，首次使用需登录或配置 GEMINI_API_KEY。"
            }
            Provider::Qwen => {
                "使用 npm 安装 @qwen-code/qwen-code；命令名为 qwen，首次使用需配置 DashScope / OpenAI 兼容 API Key。"
            }
            Provider::Kimi => {
                "按 Kimi Code 官方文档安装 Kimi CLI（提供独立安装脚本或 uv 安装），命令名为 kimi；首次使用需执行 kimi login 或配置 API Key。"
            }
            Provider::OpenCode => {
                "使用 npm 安装 @opencode/cli 或运行官方安装脚本；命令名为 opencode，首次使用可通过 opencode auth 配置模型服务商。"
            }
            Provider::Aider => {
                "使用 pip 安装 aider-chat（推荐在独立虚拟环境或 pipx 中安装）；命令名为 aider，需配置对应模型的 API Key。"
            }
            Provider::Cursor => {
                "运行 Cursor 官方安装脚本后命令通常为 cursor-agent（部分环境也提供 agent）；需要 Cursor 账号登录或 CURSOR_API_KEY。"
            }
            Provider::Copilot => {
                "使用 npm 安装 @github/copilot；命令名为 copilot，首次使用需执行 copilot 登录或设置 GH_TOKEN / GITHUB_TOKEN。"
            }
            Provider::Goose => {
                "运行 Goose 官方 CLI 安装脚本或使用 Homebrew；命令名为 goose，首次使用需在配置中设置模型提供商与 API Key。"
            }
            Provider::Crush => {
                "使用 Homebrew 安装 charmbracelet/tap/crush 或 npm 安装 @charmland/crush；命令名为 crush，可在项目或全局 crush.json 中配置模型。"
            }
            Provider::Amp => {
                "使用 npm 安装 @sourcegraph/amp 或运行 Amp 官方安装脚本；命令名为 amp，首次使用需登录 Amp 账号。"
            }
            Provider::Continue => {
                "使用 npm 安装 @continuedev/cli；命令名为 cn，需在 Continue 配置中设置模型。"
            }
            Provider::Custom => {
                "自定义 CLI 由用户在创建页声明命令与参数模板后使用；请自行安装该 CLI 并确保可执行。"
            }
        }
    }

    /// 返回该 CLI 的官方文档链接。
    /// Documentation URL for this provider.
    pub fn docs_url(self) -> &'static str {
        match self {
            Provider::Pi => "https://pi.dev/docs/latest",
            Provider::Qoder => "https://docs.qoder.cn/cli/overview",
            Provider::Dsh => "",
            Provider::Claude => "https://code.claude.com/docs/zh-CN/cli-reference",
            Provider::WorkBuddy => "https://cloud.tencent.com/document/product/280/137026",
            Provider::Codex => "https://developers.openai.com/codex/noninteractive",
            Provider::Gemini => "https://geminicli.com/docs/cli/headless/",
            Provider::Qwen => "https://qwenlm.github.io/qwen-code-docs/zh/users/features/headless",
            Provider::Kimi => {
                "https://www.kimi.com/code/docs/en/kimi-code-cli/reference/kimi-command.html"
            }
            Provider::OpenCode => "https://opencode.ai/zh/docs/cli/commands",
            Provider::Aider => "https://aider.chat/docs/scripting.html",
            Provider::Cursor => "https://cursor.com/docs/cli/headless",
            Provider::Copilot => {
                "https://docs.github.com/zh/copilot/reference/copilot-cli-reference/cli-programmatic-reference"
            }
            Provider::Goose => "https://block.github.io/goose/docs/guides/goose-cli-commands",
            Provider::Crush => "https://github.com/charmbracelet/crush",
            Provider::Amp => "https://ampcode.com/docs/cli/execute-mode",
            Provider::Continue => "https://docs.continue.dev",
            Provider::Custom => "",
        }
    }

    /// 返回设置页展示的单行用法说明。
    /// One-line usage summary shown in settings.
    pub fn usage_line(self) -> &'static str {
        match self {
            Provider::Pi => "非交互调用：pi -p -- <任务>，读取最终答复",
            Provider::Dsh => "非交互调用：dsh --profile headless，通过 stdin 传入任务",
            Provider::Qoder => "非交互调用：qoderclicn -p -- <任务>，读取最终答复",
            Provider::Claude => "非交互调用：claude -p（stdin 传入任务），读取 stream-json",
            Provider::WorkBuddy => "非交互调用：codebuddy -p <任务>，读取 stream-json",
            Provider::Codex => "非交互调用：codex exec --skip-git-repo-check -（stdin 传入任务）",
            Provider::Gemini => "非交互调用：gemini -p <任务> --output-format stream-json",
            Provider::Qwen => "非交互调用：qwen -p <任务> --output-format stream-json",
            Provider::Kimi => "非交互调用：kimi -p --stdin，读取最终文本答复",
            Provider::OpenCode => "非交互调用：opencode run --model <模型> <任务>",
            Provider::Aider => "非交互调用：aider --message <任务> --yes-always",
            Provider::Cursor => "非交互调用：cursor-agent -p --trust <任务>",
            Provider::Copilot => "非交互调用：copilot -p <任务> -s --no-ask-user",
            Provider::Goose => "非交互调用：goose run -q -t <任务>",
            Provider::Crush => "非交互调用：crush run -q <任务>",
            Provider::Amp => "非交互调用：amp --execute --stream-json <任务>",
            Provider::Continue => "非交互调用：cn -p <任务>",
            Provider::Custom => "按自定义参数模板调用非交互 CLI（{prompt} 或 stdin 传任务）",
        }
    }

    /// 返回该 CLI 支持的思考强度选项列表。
    /// Reasoning-effort levels supported by this provider.
    pub fn thinking_levels(self) -> &'static [&'static str] {
        match self {
            Provider::Pi => &["off", "minimal", "low", "medium", "high", "xhigh", "max"],
            Provider::Qoder => &["low", "medium", "high", "xhigh", "max"],
            Provider::Claude => &["low", "medium", "high", "max"],
            Provider::Copilot => &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
            _ => &[],
        }
    }

    /// 返回设置下拉中展示的内置模型目录；`configured_models` 会补充本地配置发现的模型。
    /// Built-in model catalog shown in the settings dropdown; `configured_models` adds models discovered from local CLI configs.
    pub fn models(self) -> &'static [&'static str] {
        match self {
            Provider::Pi => &[
                "anthropic/claude-sonnet-4-5",
                "anthropic/claude-opus-4-5",
                "anthropic/claude-haiku-4-5",
                "openai/gpt-5.4-mini",
                "google/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "deepseek/deepseek-v4-pro",
                "kimi/kimi-k3.2-flash",
            ],
            Provider::Qoder => &[
                "qwen4-max",
                "qwen4-plus",
                "qwen4-coder-plus",
                "qwen4-coder-flash",
                "qwen3-max",
                "qwen3-coder-plus",
                "qwen3-coder-flash",
            ],
            Provider::Claude => &[
                "sonnet",
                "opus",
                "haiku",
                "claude-sonnet-4-5",
                "claude-opus-4-5",
                "claude-haiku-4-5",
            ],
            Provider::WorkBuddy => &[
                "hy4std",
                "hy4.1-flash",
                "hy4.1-flash-paid",
                "minimax-m4",
                "minimax-m4-highspeed",
                "qwen4-max",
                "deepseek-v4.1-flash",
                "deepseek-v4-pro",
                "kimi-k3.2-flash",
                "kimi-k3.1-pro",
                "kimi-k3-1",
                "kimi-k2.8-preview",
                "glm-5.4",
                "glm-5.3",
                "glm-5.3-flash",
                "glm-5.2",
                "space-bunny",
                "minimax-m3.1-flash",
                "step-5",
                "mimo-v2.6-pro",
            ],
            Provider::Codex => &[
                "gpt-5.4",
                "gpt-5.4-mini",
                "gpt-5.4-nano",
                "gpt-5.6-luna",
                "gpt-5.3-codex",
                "gpt-5.2-codex",
                "o4-mini",
            ],
            Provider::Gemini => &[
                "gemini-3.8-flash",
                "gemini-3.7-flash",
                "gemini-3.6-flash",
                "gemini-3.5-flash",
                "gemini-3.5-flash-lite",
                "gemini-3-flash-preview",
                "gemini-2.5-pro",
                "gemini-2.5-flash",
            ],
            Provider::Qwen => &[
                "qwen4-max",
                "qwen4-plus",
                "qwen3-max",
                "qwen3-coder-plus",
                "qwen3-coder-flash",
                "qwen-plus",
                "qwen-turbo",
            ],
            Provider::Kimi => &[
                "kimi-k3.2-flash",
                "kimi-k3.1-pro",
                "kimi-k3-1",
                "kimi-k2.8-preview",
                "kimi-k2-thinking",
                "kimi-k2",
            ],
            Provider::OpenCode => &[
                "anthropic/claude-sonnet-4-5",
                "anthropic/claude-opus-4-5",
                "openai/gpt-5.4",
                "google/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "kimi/kimi-k3.2-flash",
                "zhipu/glm-5.4",
                "opencode/grok-code",
            ],
            Provider::Aider => &[
                "anthropic/claude-sonnet-4-5",
                "openai/gpt-5.4",
                "gemini/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "openrouter/anthropic/claude-sonnet-4-5",
                "ollama/qwen3-coder",
            ],
            Provider::Cursor => &[
                "auto",
                "sonnet-4.5",
                "opus-4.5",
                "haiku-4.5",
                "gpt-5.4",
                "gpt-5.4-mini",
                "gemini-3.5-flash",
            ],
            Provider::Copilot => &[
                "gpt-5.4",
                "gpt-5.4-mini",
                "claude-sonnet-4.5",
                "claude-opus-4.5",
                "gemini-3.5-flash",
                "o4-mini",
            ],
            Provider::Goose => &[
                "anthropic/claude-sonnet-4-5",
                "openai/gpt-5.4",
                "google/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "ollama/qwen3-coder",
            ],
            Provider::Crush => &[
                "anthropic/claude-sonnet-4-5",
                "openai/gpt-5.4",
                "google/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "groq/qwen3-coder",
                "local/qwen3-coder",
            ],
            Provider::Amp => &[
                "smart",
                "rush",
                "large",
                "claude-sonnet-4-5",
                "gpt-5.4",
                "deepseek-v4.1-flash",
            ],
            Provider::Continue => &[
                "anthropic/claude-sonnet-4-5",
                "openai/gpt-5.4",
                "google/gemini-3.5-flash",
                "deepseek/deepseek-v4.1-flash",
                "ollama/qwen3-coder",
            ],
            Provider::Dsh | Provider::Custom => &[],
        }
    }

    /// 返回该 CLI 支持的权限模式列表。
    /// Permission modes supported by this provider.
    pub fn permission_modes(self) -> &'static [&'static str] {
        match self {
            Provider::Pi => &[],
            Provider::Qoder => &[
                "default",
                "accept_edits",
                "auto",
                "dont_ask",
                "plan",
                "bypass_permissions",
            ],
            Provider::Dsh => &["read-only", "workspace-write", "danger-full-access"],
            Provider::Claude | Provider::WorkBuddy => &[
                "default",
                "acceptEdits",
                "plan",
                "auto",
                "dontAsk",
                "bypassPermissions",
            ],
            Provider::Codex => &["read-only", "workspace-write", "danger-full-access"],
            Provider::Gemini => &["default", "auto_edit", "plan", "yolo"],
            Provider::Qwen => &["plan", "default", "auto-edit", "auto", "yolo"],
            Provider::Cursor => &["plan", "ask", "force"],
            Provider::Copilot => &["allow_all_tools", "assisted_approval"],
            _ => &[],
        }
    }

    /// 返回该 CLI 支持的审批策略列表。
    /// Approval policies supported by this provider.
    pub fn approval_policies(self) -> &'static [&'static str] {
        match self {
            Provider::Dsh => &["ask", "never"],
            _ => &[],
        }
    }

    /// 该 CLI 是否支持工具预设。
    /// Whether this provider supports a tools preset.
    pub fn supports_tools_preset(self) -> bool {
        matches!(
            self,
            Provider::Pi | Provider::Qoder | Provider::Claude | Provider::WorkBuddy
        )
    }

    /// 该 CLI 是否允许选择模型。
    /// Whether this provider supports model selection.
    pub fn supports_model(self) -> bool {
        !matches!(self, Provider::Dsh)
    }

    /// 该 CLI 是否支持单独的系统提示词。
    /// Whether this provider accepts a separate system prompt.
    pub fn supports_system_prompt(self) -> bool {
        matches!(
            self,
            Provider::Pi
                | Provider::Qoder
                | Provider::Claude
                | Provider::WorkBuddy
                | Provider::Qwen
                | Provider::Goose
                | Provider::Custom
        )
    }

    /// 该 CLI 是否支持最大轮数限制。
    /// Whether this provider supports a max-turns limit.
    pub fn supports_max_turns(self) -> bool {
        matches!(
            self,
            Provider::Qoder
                | Provider::Claude
                | Provider::WorkBuddy
                | Provider::Qwen
                | Provider::Goose
                | Provider::Custom
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotConfig {
    /// Stable identifier used to key persisted conversation history.
    #[serde(default)]
    pub id: String,
    pub provider: Provider,
    pub name: String,
    pub avatar: String,
    pub avatar_color: usize,
    /// 头像样式：空字符串为文字头像（字符 + 配色），`cow` 牛头卡通、`horse` 马头卡通。
    /// Avatar style: empty for a text avatar (glyph + colour), `cow` / `horse` for the cartoon heads.
    #[serde(default)]
    pub avatar_style: String,
    pub command: String,
    pub cwd: String,
    pub env: String,
    pub extra_args: String,
    pub model: String,
    pub thinking: String,
    /// Qoder permission mode or DSH permission preset. Empty means "let the CLI decide".
    pub permission_mode: String,
    /// Pi: trust project-local configuration for this process (`--approve`).
    pub approve_project: bool,
    /// DSH approval policy (`ask` / `never`). Empty means "let the CLI decide".
    pub approval_policy: String,
    /// default | read_only | no_tools | custom
    pub tools_preset: String,
    pub tools_allow: String,
    pub tools_deny: String,
    pub system_prompt: String,
    /// Per-bot role / persona (for example 资深前端工程师). It is folded into the
    /// system prompt, or prepended to the task text for CLIs without a
    /// system-prompt flag. Empty means no role.
    #[serde(default)]
    pub role: String,
    /// Skill ids bound to this bot. `None` keeps the legacy behaviour of using
    /// every globally enabled Skill; `Some(ids)` binds only those Skills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_ids: Option<Vec<String>>,
    pub max_turns: String,
    /// Remote SSH host (`user@host` or an `~/.ssh/config` alias).
    /// Empty runs the CLI locally.
    #[serde(default)]
    pub ssh_host: String,
    /// SSH port passed as `ssh -p`; empty uses the ssh default/config.
    #[serde(default)]
    pub ssh_port: String,
    /// Private key path passed as `ssh -i`; supports `~/`.
    #[serde(default)]
    pub ssh_key: String,
    /// Extra arguments appended to the local `ssh` command line.
    #[serde(default)]
    pub ssh_extra_args: String,
    /// Owning group id; empty means the bot is not in a group.
    #[serde(default)]
    pub group_id: String,
    /// Foreign key to custom_clis.json when provider is Provider::Custom.
    #[serde(default)]
    pub custom_cli_id: String,
    /// 单任务超时秒数；0 表示不限制，超时后杀掉整个进程组。
    /// Per-run timeout in seconds; zero means unlimited, otherwise kills the process group.
    #[serde(default)]
    pub timeout_secs: u64,
}

/// 单任务超时的最大允许秒数（24 小时）。
/// Maximum allowed per-run timeout in seconds (24 hours).
pub const MAX_BOT_TIMEOUT_SECS: u64 = 86_400;

impl BotConfig {
    /// 该机器人是否通过 SSH 在远程主机上运行。
    /// True when the CLI should run on a remote host over SSH.
    pub fn is_remote(&self) -> bool {
        !self.ssh_host.trim().is_empty()
    }

    /// 为指定 Provider 的新机器人构造默认配置。
    /// Builds the default configuration for a new bot of this provider.
    pub fn default_for(provider: Provider) -> Self {
        BotConfig {
            id: new_session_id(),
            provider,
            name: provider.default_name().to_string(),
            avatar: provider.default_avatar().to_string(),
            avatar_color: provider.default_color(),
            avatar_style: String::new(),
            command: provider.default_command(),
            // Empty means "follow the default project directory from 设置".
            cwd: String::new(),
            env: String::new(),
            extra_args: String::new(),
            model: String::new(),
            thinking: String::new(),
            permission_mode: match provider {
                Provider::Qoder => "accept_edits".to_string(),
                _ => String::new(),
            },
            approve_project: false,
            approval_policy: String::new(),
            tools_preset: "default".to_string(),
            tools_allow: String::new(),
            tools_deny: String::new(),
            system_prompt: String::new(),
            role: String::new(),
            skill_ids: None,
            max_turns: String::new(),
            ssh_host: String::new(),
            ssh_port: String::new(),
            ssh_key: String::new(),
            ssh_extra_args: String::new(),
            group_id: String::new(),
            custom_cli_id: String::new(),
            timeout_secs: 0,
        }
    }
}

/// 群聊机器人默认累计 15 轮对话后读取一次思维沉淀文件。
/// Default completed group turns before a bot reads the memory file.
pub const DEFAULT_GROUP_MEMORY_ROUNDS: u32 = 15;
/// 群聊机器人默认距上次读取 1 小时（3600 秒）后再次读取思维沉淀文件。
/// Default seconds before a bot re-reads the memory file (1 hour).
pub const DEFAULT_GROUP_MEMORY_INTERVAL_SECS: u64 = 3600;
/// 群聊思维沉淀读取轮次下限 / 上限。
/// Bounds of the per-group memory read round threshold.
pub const MIN_GROUP_MEMORY_ROUNDS: u32 = 1;
pub const MAX_GROUP_MEMORY_ROUNDS: u32 = 100_000;
/// 群聊思维沉淀读取时间下限 / 上限（秒）。
/// Bounds of the per-group memory read interval in seconds.
pub const MIN_GROUP_MEMORY_INTERVAL_SECS: u64 = 10;
pub const MAX_GROUP_MEMORY_INTERVAL_SECS: u64 = 30 * 24 * 3600;

fn default_group_memory_rounds() -> u32 {
    DEFAULT_GROUP_MEMORY_ROUNDS
}

fn default_group_memory_interval_secs() -> u64 {
    DEFAULT_GROUP_MEMORY_INTERVAL_SECS
}

/// 规范化群聊思维沉淀读取轮次：0 或越界值回落到默认 / 边界。
/// Normalizes the per-group memory read round threshold.
pub fn clean_group_memory_rounds(rounds: u32) -> u32 {
    if rounds == 0 {
        DEFAULT_GROUP_MEMORY_ROUNDS
    } else {
        rounds.clamp(MIN_GROUP_MEMORY_ROUNDS, MAX_GROUP_MEMORY_ROUNDS)
    }
}

/// 规范化群聊思维沉淀读取间隔（秒）：0 或越界值回落到默认 / 边界。
/// Normalizes the per-group memory read interval in seconds.
pub fn clean_group_memory_interval_secs(secs: u64) -> u64 {
    if secs == 0 {
        DEFAULT_GROUP_MEMORY_INTERVAL_SECS
    } else {
        secs.clamp(
            MIN_GROUP_MEMORY_INTERVAL_SECS,
            MAX_GROUP_MEMORY_INTERVAL_SECS,
        )
    }
}

/// A named chat group whose members share a WeChat-style group chat and one
/// Markdown transcript at `~/.isme/chat/<name>.md`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created_at: u64,
    /// 单机器人累计多少轮群聊对话后读取一次思维沉淀文件（默认 15，可在群聊管理中调整）。
    /// Completed group turns per bot before it reads the memory file (default 15, editable in group management).
    #[serde(default = "default_group_memory_rounds")]
    pub memory_rounds: u32,
    /// 单机器人距上次读取多少秒后再次读取思维沉淀文件（默认 3600 秒，可在群聊管理中调整）。
    /// Seconds before a bot re-reads the memory file (default 3600, editable in group management).
    #[serde(default = "default_group_memory_interval_secs")]
    pub memory_interval_secs: u64,
}

/// 群聊内代表用户的轻量身份「我」：每个群聊自动创建一个，拥有跨群聊唯一 ID，
/// 与群聊输入框发出的用户消息同权同源，可作为机器人完成任务的转发目标，
/// 既可开启出站 webhook 向外推送，也可开启入站 webhook 接收外部消息并作为「我」发到群里；
/// 群聊机器人按群聊配置的轮次 / 时间周期读取思维沉淀记忆文件。
/// Lightweight user identity "Me" in one group chat, with a unique ID per group,
/// supporting both outbound and inbound webhooks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeRole {
    #[serde(default)]
    pub id: String,
    pub group_id: String,
    #[serde(default = "default_me_role_name")]
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub webhook_enabled: bool,
    #[serde(default)]
    pub webhook_url: String,
    /// 是否允许通过本机入站 webhook 接收外部消息。
    /// Whether inbound webhook delivery is enabled for this "Me".
    #[serde(default)]
    pub inbound_enabled: bool,
    /// 入站 webhook 校验令牌（每个「我」唯一，可重置）。
    /// Secret token required by the inbound webhook of this "Me".
    #[serde(default)]
    pub inbound_token: String,
}

/// 每个群聊内「我」的默认显示名；用户发言与该身份同权同源，均显示为「我」。
/// Default display name of the user identity in every group chat; user messages and this identity share the same name and permissions.
pub const ME_ROLE_NAME: &str = "我";
/// Webhook 地址最大字符数。
/// Maximum characters of a webhook URL.
pub const MAX_WEBHOOK_URL_CHARS: usize = 512;
/// 入站 webhook 令牌最大字符数。
/// Maximum characters of an inbound webhook token.
pub const MAX_INBOUND_TOKEN_CHARS: usize = 128;
/// 「我」身份自定义名称最大字符数。
/// Maximum characters of a custom "Me" identity name.
pub const MAX_ME_ROLE_NAME_CHARS: usize = 40;
/// 「我」身份最多标签数。
/// Maximum number of tags on a "Me" identity.
pub const MAX_ME_TAGS: usize = 8;
/// 单个标签最大字符数。
/// Maximum characters of one tag.
pub const MAX_ME_TAG_CHARS: usize = 40;

fn default_me_role_name() -> String {
    ME_ROLE_NAME.to_string()
}

/// 清洗「我」的自定义名称：去控制字符与首尾 @、修剪并限制长度，空值回退为「我」。
/// Cleans a custom "Me" display name, falling back to the default "我" when empty.
pub fn clean_me_role_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .trim_start_matches('@')
        .trim()
        .to_string();
    let clipped = clip_chars(&cleaned, MAX_ME_ROLE_NAME_CHARS);
    if clipped.is_empty() {
        ME_ROLE_NAME.to_string()
    } else {
        clipped
    }
}

/// 按逗号 / 顿号 / 竖线 / 换行拆分并清洗「我」的标签，去重且限制数量。
/// Splits and cleans "Me" tags, deduplicating and bounding the count.
pub fn clean_me_tags(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split([',', '，', '、', '|', '｜', '\n', '\r']) {
        let cleaned: String = part
            .chars()
            .filter(|ch| !ch.is_control())
            .collect::<String>()
            .trim()
            .trim_start_matches('#')
            .trim()
            .to_string();
        let tag = clip_chars(&cleaned, MAX_ME_TAG_CHARS);
        if tag.is_empty() {
            continue;
        }
        if !out
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&tag))
        {
            out.push(tag);
        }
        if out.len() >= MAX_ME_TAGS {
            break;
        }
    }
    out
}

/// 规范化已有的标签列表（供配置文件读取时清洗）。
/// Normalises a stored tag list when loading configuration.
pub fn clean_me_tag_list(tags: &[String]) -> Vec<String> {
    clean_me_tags(&tags.join("、"))
}

/// 把标签列表拼接为可读文本。
/// Joins tags into a human-readable string.
pub fn format_me_tags(tags: &[String]) -> String {
    tags.join("、")
}

/// 生成注入群任务提示词的「我」身份与标签推送指令。
/// Builds the identity/tag push directive injected into group task prompts.
pub fn me_role_directive(role: &MeRole) -> String {
    let name = clean_me_role_name(&role.name);
    let tags = format_me_tags(&clean_me_tag_list(&role.tags));
    let tag_line = if tags.is_empty() {
        "未设置关注标签。".to_string()
    } else {
        format!("关注标签：{tags}。")
    };
    format!(
        "本群「我」的身份名为「{name}」（唯一标识 {}）；{tag_line}\n\
         若本次结果涉及这些标签或需要让「我」知晓，请在回复中 @我 或写「推送给我」，系统会将结果转发给该「我」并触发其 Webhook；未点名则不会主动推送。",
        role.id
    )
}

/// 判断机器人结果是否点名要把信息推送给指定名称的「我」。
/// Checks whether a bot result explicitly asks to push information to the named "Me".
pub fn me_push_requested_for_name(name: &str, result: &str) -> bool {
    let name = clean_me_role_name(name);
    if result.trim().is_empty() {
        return false;
    }
    let haystack = result.to_lowercase();
    let needle = name.to_lowercase();
    let verbs = ["推送给", "转发给", "同步给", "通知", "发给", "报给", "抄送"];
    let mut search = 0usize;
    while search <= haystack.len() {
        let Some(offset) = haystack[search..].find(&needle) else {
            break;
        };
        let index = search + offset;
        let before = &haystack[..index];
        let at_mention =
            before.ends_with('@') && !negated_before(&haystack, index.saturating_sub(1));
        let verb_hit = verbs
            .iter()
            .any(|verb| before.ends_with(verb) && !negated_before(&haystack, index - verb.len()));
        if at_mention || verb_hit {
            return true;
        }
        search = index + needle.len().max(1);
    }
    false
}

/// 判断命中位置之前的文本（忽略尾部空白）是否含否定词。
/// Checks the text before a match for negation, ignoring trailing whitespace.
fn negated_before(haystack: &str, byte_index: usize) -> bool {
    let before = haystack[..byte_index].trim_end();
    preceded_by_negation(before, before.len())
}

/// 判断机器人结果是否点名推送给该「我」（同时兼容默认称呼「我」）。
/// Checks whether a bot result explicitly asks to push to this "Me" identity.
pub fn me_push_requested(role: &MeRole, result: &str) -> bool {
    let name = clean_me_role_name(&role.name);
    me_push_requested_for_name(&name, result)
        || (name != ME_ROLE_NAME && me_push_requested_for_name(ME_ROLE_NAME, result))
}

/// 单条通知链里最多允许的「@我」主动推送次数，防止机器人间循环推送。
/// Maximum number of "Me" push triggers in one notification chain.
pub const MAX_ME_PUSH_TRIGGERS: usize = 3;
/// 「@我」主动推送消息的最大字符数。
/// Maximum characters of an explicitly pushed "Me" message.
pub const MAX_ME_PUSH_CHARS: usize = 2000;

/// 生成「@我」主动推送的链标记，用于通知链去重与防循环。
/// Builds the chain marker for an explicit "Me" push.
pub fn me_push_chain_mark(role_id: &str) -> String {
    format!("@me:{role_id}")
}

/// 统计通知链中已发生的「@我」主动推送次数。
/// Counts explicit "Me" push triggers in a notification chain.
pub fn me_push_chain_count(chain_used: &[String]) -> usize {
    chain_used
        .iter()
        .filter(|entry| entry.starts_with("@me:"))
        .count()
}

/// 为指定群聊生成唯一识别 ID 与「我」身份。
/// Builds the unique ID and lightweight user identity for a group chat.
pub fn make_me_role(group_id: &str) -> MeRole {
    let safe: String = group_id
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .take(80)
        .collect();
    let id = if safe.is_empty() {
        format!("me-{}", new_session_id())
    } else {
        format!("me-{safe}")
    };
    MeRole {
        id,
        group_id: group_id.trim().to_string(),
        name: ME_ROLE_NAME.to_string(),
        tags: Vec::new(),
        webhook_enabled: false,
        webhook_url: String::new(),
        inbound_enabled: false,
        inbound_token: new_session_id(),
    }
}

/// 清洗入站 webhook 令牌：仅保留 URL 安全的 ASCII 字符，非法或空值重新生成。
/// Cleans an inbound webhook token, regenerating it when empty or unsafe.
pub fn clean_inbound_token(raw: &str) -> String {
    let token = clip_chars(raw.trim(), MAX_INBOUND_TOKEN_CHARS);
    if token.len() >= 16
        && token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        token
    } else {
        new_session_id()
    }
}

/// 构造某个「我」的本机入站 webhook 地址（仅监听 127.0.0.1）。
/// Builds the loopback inbound webhook URL for a "Me" identity.
pub fn me_inbound_url(port: u16, role: &MeRole) -> String {
    format!(
        "http://127.0.0.1:{port}/webhook/{}?token={}",
        role.id, role.inbound_token
    )
}

/// 校验 webhook 地址：仅允许 http/https 且有主机名，修剪并返回规范文本。
/// Validates a webhook URL: http/https only with a host, trimmed and bounded.
pub fn validate_webhook_url(raw: &str) -> Result<String, String> {
    let url = clip_chars(raw.trim(), MAX_WEBHOOK_URL_CHARS);
    if url.is_empty() {
        return Ok(String::new());
    }
    if url.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err("Webhook 地址不能包含空格或控制字符".to_string());
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or_else(|| "Webhook 地址必须以 http:// 或 https:// 开头".to_string())?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.split('@').next_back().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default();
    if host.is_empty() || !host.chars().any(|ch| ch.is_ascii_alphanumeric()) {
        return Err("Webhook 地址缺少有效主机名".to_string());
    }
    Ok(url)
}

/// 查找指定群聊对应的「我」身份。
/// Finds the user identity bound to a group chat.
pub fn me_role_for_group<'a>(roles: &'a [MeRole], group_id: &str) -> Option<&'a MeRole> {
    roles.iter().find(|role| role.group_id == group_id)
}

/// A configured notification edge: when `from_bot_id` finishes a task
/// successfully, either `to_bot_id` receives `template` as a new task and
/// starts running, or `to_me_id` receives the rendered message forwarded to
/// its group chat (and optionally its webhook). Optional trigger keywords gate
/// delivery, and stop keywords skip one delivery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotifyRule {
    #[serde(default)]
    pub id: String,
    pub from_bot_id: String,
    #[serde(default)]
    pub to_bot_id: String,
    /// 绑定的「我」ID；非空时目标为群聊内用户身份而非机器人。
    /// Bound user identity ID; when set, the message is forwarded to its group chat.
    #[serde(default)]
    pub to_me_id: String,
    /// Wording template; supports `{from}` `{to}` `{task}` `{result}` `{detail}`.
    #[serde(default)]
    pub template: String,
    #[serde(default = "default_notify_enabled")]
    pub enabled: bool,
    /// Optional trigger condition: keywords separated by `|` (or newlines). When
    /// non-empty, delivery happens only if the source bot's result contains any
    /// keyword; when empty, every successful completion triggers the rule.
    #[serde(default)]
    pub trigger_keyword: String,
    /// Optional stop condition: keywords separated by `|` (or newlines). When
    /// the source bot's result contains any keyword, only that single
    /// notification is skipped; the rule stays enabled and later runs are
    /// judged again against their own results.
    #[serde(default)]
    pub stop_keyword: String,
}

/// 通知规则的默认启用状态。
/// Default `enabled` flag for a new notification rule.
fn default_notify_enabled() -> bool {
    true
}

/// 返回规则模板留空时使用的内置通知话术。
/// Built-in wording used when a rule's template is left empty.
pub fn default_notify_template() -> String {
    "【{from} → {to}】{from} 已完成任务：{task}\n\n执行结果：\n{result}\n\n请继续处理，完成后按设置通知下一位。".to_string()
}

/// 修剪通知模板，为空时回退内置话术。
/// Trims a template and falls back to the built-in wording when empty.
pub fn sanitize_notify_template(template: &str) -> String {
    let trimmed = template.trim();
    let text = if trimmed.is_empty() {
        default_notify_template()
    } else {
        trimmed.to_string()
    };
    clip_chars(&text, NOTIFY_MAX_TEMPLATE_CHARS)
}

/// 展开通知模板为发给目标机器人的消息：先替换 `{from}` / `{to}` / `{detail}`，再替换 `{task}` / `{result}`。
/// Expands a notification template into the message sent to the target bot: `{from}` / `{to}` / `{detail}` are substituted first, then `{task}` / `{result}`.
pub fn render_notify_message(
    template: &str,
    from: &str,
    to: &str,
    task: &str,
    result: &str,
    detail: &str,
) -> String {
    let template = sanitize_notify_template(template);
    let task = clip_chars(task.trim(), NOTIFY_MAX_TASK_CHARS);
    let result = clip_chars(result.trim(), NOTIFY_MAX_RESULT_CHARS);
    let rendered = template
        .replace("{from}", from)
        .replace("{to}", to)
        .replace("{detail}", detail)
        .replace("{task}", &task)
        .replace("{result}", &result);
    clip_chars(&rendered, NOTIFY_MAX_MESSAGE_CHARS)
}

/// 把机器人的角色与系统提示词合并成一段人设指令；两者可分别为空，均为空时返回空串。
/// Folds a bot's role and appended system prompt into one instruction block; either part may be empty, both empty yields an empty string.
pub fn compose_persona_prompt(role: &str, system_prompt: &str) -> String {
    let role = role.trim();
    let prompt = system_prompt.trim();
    match (role.is_empty(), prompt.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("你的角色：{role}"),
        (true, false) => prompt.to_string(),
        (false, false) => format!("你的角色：{role}\n\n{prompt}"),
    }
}

/// 清洗通知规则的触发 / 停止条件文本（修剪并限制长度）。
/// Trims a rule's trigger / stop condition text and bounds its length.
pub fn sanitize_notify_stop(raw: &str) -> String {
    clip_chars(raw.trim(), NOTIFY_MAX_STOP_CHARS)
}

/// 清洗通知规则的触发条件文本（修剪并限制长度）。
/// Trims a rule's trigger-condition text and bounds its length.
pub fn sanitize_notify_trigger(raw: &str) -> String {
    sanitize_notify_stop(raw)
}

/// 把触发 / 停止条件按 `|`、全角 `｜` 或换行拆分为去重后的关键词列表。
/// Splits a trigger / stop condition string into keywords (`|`, full-width `｜` or newline), trimming each entry and deduplicating.
fn notify_keywords(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split(['|', '｜', '\n', '\r']) {
        let keyword = part.trim();
        if !keyword.is_empty() && !out.iter().any(|existing| existing.as_str() == keyword) {
            out.push(keyword.to_string());
        }
    }
    out
}

/// 把停止条件拆分为去重后的关键词列表。
/// Splits a stop-condition string into keywords.
pub fn notify_stop_keywords(raw: &str) -> Vec<String> {
    notify_keywords(raw)
}

/// 把触发条件拆分为去重后的关键词列表。
/// Splits a trigger-condition string into keywords.
pub fn notify_trigger_keywords(raw: &str) -> Vec<String> {
    notify_keywords(raw)
}

/// 返回结果中命中的第一个关键词（忽略大小写并排除否定语境）；未命中返回 `None`。
/// Returns the first keyword matched by `result`, if any; case-insensitive and ignores negated occurrences.
fn match_notify_keyword(conditions: &str, result: &str) -> Option<String> {
    let keywords = notify_keywords(conditions);
    if keywords.is_empty() || result.is_empty() {
        return None;
    }
    let haystack = result.to_lowercase();
    for keyword in keywords {
        let needle = keyword.to_lowercase();
        if needle.is_empty() {
            continue;
        }
        let mut search = 0usize;
        while search <= haystack.len() {
            let Some(offset) = haystack[search..].find(&needle) else {
                break;
            };
            let index = search + offset;
            if !preceded_by_negation(&haystack, index) {
                return Some(keyword);
            }
            search = index + needle.len();
        }
    }
    None
}

/// 返回结果中命中的第一个停止关键词（忽略大小写并排除否定语境）；未命中返回 `None`。
/// Returns the first stop keyword triggered by `result`, if any; matching is case-insensitive and ignores negated occurrences.
pub fn match_notify_stop(stop: &str, result: &str) -> Option<String> {
    match_notify_keyword(stop, result)
}

/// 返回结果中命中的第一个触发关键词；未命中返回 `None`。
/// Returns the first trigger keyword matched by `result`, if any.
pub fn match_notify_trigger(trigger: &str, result: &str) -> Option<String> {
    match_notify_keyword(trigger, result)
}

/// 判断某条规则的结果是否满足触发条件；触发条件留空时始终为真。
/// Returns whether `result` satisfies a rule's trigger condition; empty trigger always passes.
pub fn notify_trigger_matches(trigger: &str, result: &str) -> bool {
    notify_trigger_keywords(trigger).is_empty() || match_notify_trigger(trigger, result).is_some()
}

/// 判断命中位置之前是否有否定词（避免把「未通过」里的「通过」当作命中）。
/// Heuristic guard against substring false positives such as a pass keyword inside negated phrases.
fn preceded_by_negation(haystack: &str, byte_index: usize) -> bool {
    let before = &haystack[..byte_index];
    let tail: Vec<char> = before.chars().rev().take(2).collect();
    let Some(&nearest) = tail.first() else {
        return false;
    };
    if matches!(
        nearest,
        '不' | '未' | '没' | '非' | '无' | '否' | '别' | '莫' | '勿' | '免' | '拒' | '禁'
    ) {
        return true;
    }
    if tail.len() == 2 {
        let pair: String = tail.into_iter().rev().collect();
        if matches!(
            pair.as_str(),
            "无法"
                | "没有"
                | "不是"
                | "不会"
                | "不能"
                | "不可"
                | "不必"
                | "无需"
                | "不需"
                | "否决"
                | "拒绝"
                | "禁止"
                | "暂无"
                | "不太"
                | "不够"
                | "尚未"
                | "未能"
                | "不要"
                | "别要"
        ) {
            return true;
        }
    }
    false
}

/// 读取机器人列表时跳过旧版「只记录对话」的 Leader 伪机器人。
/// Deserializes bots while skipping legacy Leader recorder bots from older configs.
fn deserialize_bots_skip_leader<'de, D>(deserializer: D) -> Result<Vec<BotConfig>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let mut bots = Vec::with_capacity(raw.len());
    for value in raw {
        let legacy_leader = value
            .get("provider")
            .and_then(|provider| provider.as_str())
            .is_some_and(|provider| provider.eq_ignore_ascii_case("leader"));
        if legacy_leader {
            continue;
        }
        bots.push(serde_json::from_value::<BotConfig>(value).map_err(serde::de::Error::custom)?);
    }
    Ok(bots)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotsFile {
    pub version: u32,
    #[serde(deserialize_with = "deserialize_bots_skip_leader")]
    pub bots: Vec<BotConfig>,
    #[serde(default)]
    pub groups: Vec<Group>,
    /// One lightweight "Me" identity per group chat.
    #[serde(default)]
    pub me_roles: Vec<MeRole>,
    /// Directed notification edges between distinct bots or to a group's "Me".
    #[serde(default)]
    pub notify_rules: Vec<NotifyRule>,
    pub selected: usize,
}

impl Default for BotsFile {
    /// 默认机器人配置：空列表与当前 schema 版本。
    /// Default bots file: no bots and the current schema version.
    fn default() -> Self {
        // Bots only exist after the user explicitly creates one.
        BotsFile {
            version: CONFIG_VERSION,
            bots: Vec::new(),
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        }
    }
}

/// Visual theme selected in the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Colour-vision-deficiency friendly dawn palette (Okabe-Ito blue/orange).
    /// Legacy `light` / `dark` values migrate here transparently.
    #[serde(alias = "light", alias = "dark")]
    Dawn,
    /// Static deep-space nebula palette with cool blue-violet highlights.
    Warp,
    /// Static soft rainbow palette with iridescent violet accents, also the default.
    #[default]
    Rainbow,
}

/// Local UI preferences persisted in `ui.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub theme: Theme,
    /// 界面语言：`zh`（默认）或 `en`。
    /// UI language: `zh` (default) or `en`.
    #[serde(default)]
    pub lang: String,
}

/// 归一化界面语言代码：仅接受 `en`，其余（含空值）一律回退 `zh`。
/// Normalises a UI language code: only `en` is kept, everything else (including empty) falls back to `zh`.
pub fn normalize_lang(lang: &str) -> String {
    if lang.trim() == "en" {
        "en".to_string()
    } else {
        "zh".to_string()
    }
}

impl Default for UiFile {
    /// 默认 UI 设置。
    /// Default UI settings.
    fn default() -> Self {
        UiFile {
            version: UI_VERSION,
            theme: Theme::default(),
            lang: "zh".to_string(),
        }
    }
}

/// 读取 `ui.json`，缺失或损坏时回退默认值。
/// Loads `ui.json` from `dir`, falling back to defaults when missing or corrupt.
pub fn load_ui(dir: &Path) -> UiFile {
    let path = dir.join("ui.json");
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<UiFile>(&text) {
            Ok(mut parsed) => {
                parsed.version = UI_VERSION;
                parsed.lang = normalize_lang(&parsed.lang);
                parsed
            }
            Err(_) => UiFile::default(),
        },
        Err(_) => UiFile::default(),
    }
}

/// 保存 `ui.json`。
/// Saves `ui.json` into `dir`.
pub fn save_ui(dir: &Path, file: &UiFile) -> Result<(), String> {
    let data =
        serde_json::to_string_pretty(file).map_err(|e| format!("序列化界面配置失败：{e}"))?;
    write_private_json(dir, "ui.json", &data)
}

/// 设置：global defaults persisted in `global.json`. Bot settings stay bound
/// to each bot in `bots.json`; these values only fill what bots leave open
/// (empty `cwd`) or inject globally (environment variables).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalFile {
    #[serde(default)]
    pub version: u32,
    /// Default project directory for the 项目进度 pane. Bots whose `cwd` is
    /// empty follow this directory.
    #[serde(default = "default_cwd")]
    pub default_cwd: String,
    /// Extra environment variables (`KEY=VALUE; ...`) injected into every bot
    /// process; a bot's own env value wins on duplicate keys.
    #[serde(default)]
    pub global_env: String,
    /// 无损合并的自定义提示词；为空时使用内置的无损合并要求。
    /// Custom prompt for lossless memory merging; empty falls back to the built-in instruction.
    #[serde(default)]
    pub merge_lossless_prompt: String,
    /// 压缩合并的自定义提示词；为空时使用内置的压缩合并要求。
    /// Custom prompt for compact memory merging; empty falls back to the built-in instruction.
    #[serde(default)]
    pub merge_compact_prompt: String,
    /// 无损合并时额外注入的已启用 Skill id 列表。
    /// Enabled skill ids injected as extra instructions during a lossless merge.
    #[serde(default)]
    pub merge_lossless_skills: Vec<String>,
    /// 压缩合并时额外注入的已启用 Skill id 列表。
    /// Enabled skill ids injected as extra instructions during a compact merge.
    #[serde(default)]
    pub merge_compact_skills: Vec<String>,
    /// Whether to check configured CLIs for updates on startup.
    #[serde(default = "default_auto_cli_update_check")]
    pub auto_cli_update_check: bool,
    /// 精简上下文：Skills 只注入清单与路径，记忆默认注入摘要而非全文。
    /// Lean context: inject only a Skills manifest and memory excerpts instead of full text.
    #[serde(default)]
    pub lean_context: bool,
    /// 单请求预估输入 token 上限；0 表示不限制。
    /// Per-request estimated input token cap; zero means unlimited.
    #[serde(default)]
    pub max_request_input_tokens: u64,
    /// 每日总 token 预算，仅拦截定时/通知等自动触发；0 表示不限制。
    /// Daily total token budget for automatic triggers only; zero means unlimited.
    #[serde(default)]
    pub daily_budget_tokens: u64,
    /// 内部辅助任务（凝练精华、记忆合并）使用的机器人 id；为空则沿用当前机器人。
    /// Bot id used for internal tasks (skill distillation, memory merge); empty uses the current bot.
    #[serde(default)]
    pub internal_bot_id: String,
    /// 短时间完全相同提交去重，防止误触重复消耗 token。
    /// Suppress identical submissions within a short window to avoid accidental duplicate spend.
    #[serde(default)]
    pub dedupe_requests: bool,
    /// 输入单价（每百万 token，¥）；0 表示不展示费用。
    /// Input price per million tokens (¥); zero disables cost display.
    #[serde(default)]
    pub input_price_per_million: f64,
    /// 输出单价（每百万 token，¥）；0 表示不展示费用。
    /// Output price per million tokens (¥); zero disables cost display.
    #[serde(default)]
    pub output_price_per_million: f64,
    /// 每日费用预算（¥），仅拦截自动触发；0 表示不限制。
    /// Daily cost budget (¥) for automatic triggers only; zero means unlimited.
    #[serde(default)]
    pub daily_cost_budget: f64,
    /// 隐藏 macOS Dock 图标，改用顶部状态栏小图标访问应用。
    /// Hides the macOS Dock icon and relies on the status-bar icon instead.
    #[serde(default)]
    pub hide_dock_icon: bool,
}

fn default_auto_cli_update_check() -> bool {
    true
}

impl Default for GlobalFile {
    /// 默认设置。
    /// Default global settings.
    fn default() -> Self {
        GlobalFile {
            version: GLOBAL_VERSION,
            default_cwd: default_cwd(),
            global_env: String::new(),
            merge_lossless_prompt: String::new(),
            merge_compact_prompt: String::new(),
            merge_lossless_skills: Vec::new(),
            merge_compact_skills: Vec::new(),
            auto_cli_update_check: default_auto_cli_update_check(),
            lean_context: false,
            max_request_input_tokens: 0,
            daily_budget_tokens: 0,
            internal_bot_id: String::new(),
            dedupe_requests: false,
            input_price_per_million: 0.0,
            output_price_per_million: 0.0,
            daily_cost_budget: 0.0,
            hide_dock_icon: false,
        }
    }
}

/// 修剪设置字段，空目录回退内置默认目录。
/// Trims fields and falls back to the built-in default directory when empty.
pub fn sanitize_global(mut file: GlobalFile) -> GlobalFile {
    sanitize_global_in_place(&mut file);
    file
}

/// 原地修剪设置字段，避免保存时克隆整份配置。
/// Normalises global settings in place to avoid cloning on save.
pub fn sanitize_global_in_place(file: &mut GlobalFile) {
    file.version = GLOBAL_VERSION;
    file.default_cwd = file.default_cwd.trim().to_string();
    if file.default_cwd.is_empty() {
        file.default_cwd = default_cwd();
    }
    file.global_env = file.global_env.trim().to_string();
    file.merge_lossless_prompt = file.merge_lossless_prompt.trim().to_string();
    file.merge_compact_prompt = file.merge_compact_prompt.trim().to_string();
    file.merge_lossless_skills =
        sanitize_skill_ids(std::mem::take(&mut file.merge_lossless_skills));
    file.merge_compact_skills = sanitize_skill_ids(std::mem::take(&mut file.merge_compact_skills));
    file.internal_bot_id = clip_chars(&file.internal_bot_id.trim().replace('\0', ""), 128);
    let clean_price = |value: f64| {
        if value.is_finite() {
            value.clamp(0.0, 1_000_000.0)
        } else {
            0.0
        }
    };
    file.input_price_per_million = clean_price(file.input_price_per_million);
    file.output_price_per_million = clean_price(file.output_price_per_million);
    file.daily_cost_budget = clean_price(file.daily_cost_budget);
}

/// 规范化 Skill id 列表：trim、去空、去重并限制数量（保持原顺序）。
/// Normalises skill ids: trim, drop empties, dedupe and cap the count while keeping order.
fn sanitize_skill_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    ids.into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && seen.insert(id.clone()))
        .take(BOT_MAX_BOUND_SKILLS)
        .collect()
}

/// 展示自我模块配置：独立于 `bots.json` 的机器人，持久化在 `boss.json`。
/// 展示自我 module config: a bot independent from `bots.json`, persisted in `boss.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BossFile {
    #[serde(default)]
    pub version: u32,
    /// 模块内独立配置的机器人（不参与 bots.json、通知、群聊与其它模块）。
    /// The module's own bot, independent of bots.json, notifications, groups and other modules.
    #[serde(default)]
    pub bot: Option<BotConfig>,
}

impl Default for BossFile {
    /// 默认展示自我配置：未配置机器人。
    /// Default 展示自我 config: no bot configured.
    fn default() -> Self {
        BossFile {
            version: BOSS_VERSION,
            bot: None,
        }
    }
}

/// 规范化展示自我配置：归一版本并清洗模块机器人字段。
/// Sanitises the 展示自我 config: fixes the version and cleans the module bot.
pub fn sanitize_boss(mut file: BossFile) -> BossFile {
    sanitize_boss_in_place(&mut file);
    file
}

/// 原地规范化展示自我配置，避免保存时克隆整份配置。
/// Normalises the 展示自我 config in place to avoid cloning on save.
pub fn sanitize_boss_in_place(file: &mut BossFile) {
    file.version = BOSS_VERSION;
    if let Some(bot) = file.bot.as_mut() {
        if bot.id.trim().is_empty() {
            bot.id = new_session_id();
        }
        bot.name = bot.name.trim().to_string();
        if bot.name.is_empty() {
            bot.name = "展示自我".to_string();
        }
        let avatar: String = bot.avatar.trim().chars().take(2).collect();
        bot.avatar = if avatar.is_empty() {
            bot.provider.default_avatar().to_string()
        } else {
            avatar
        };
        if bot.avatar_color >= AVATAR_COLORS.len() {
            bot.avatar_color = bot.provider.default_color();
        }
        bot.avatar_style = normalize_avatar_style(&bot.avatar_style);
        if bot.command.trim().is_empty() {
            bot.command = bot.provider.default_command().to_string();
        }
        bot.command = bot.command.trim().to_string();
        bot.cwd = bot.cwd.trim().to_string();
        bot.model = bot.model.trim().to_string();
        bot.role = bot.role.trim().to_string();
        bot.system_prompt = bot.system_prompt.trim().to_string();
        bot.skill_ids = Some(sanitize_skill_ids(bot.skill_ids.take().unwrap_or_default()));
        bot.group_id.clear();
    }
}

/// 读取 `boss.json`，缺失或损坏时回退默认值。
/// Loads `boss.json` from `dir`, falling back to defaults when missing or corrupt.
pub fn load_boss(dir: &Path) -> BossFile {
    let path = dir.join("boss.json");
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<BossFile>(&text) {
            Ok(parsed) => sanitize_boss(parsed),
            Err(_) => BossFile::default(),
        },
        Err(_) => BossFile::default(),
    }
}

/// 保存 `boss.json`。
/// Saves `boss.json` into `dir`.
pub fn save_boss(dir: &Path, file: &mut BossFile) -> Result<(), String> {
    sanitize_boss_in_place(file);
    let data =
        serde_json::to_string_pretty(file).map_err(|e| format!("序列化展示自我配置失败：{e}"))?;
    write_private_json(dir, "boss.json", &data)
}

/// 读取 `global.json`，缺失或损坏时回退默认值。
/// Loads `global.json` from `dir`, falling back to defaults when missing or corrupt.
pub fn load_global(dir: &Path) -> GlobalFile {
    let path = dir.join("global.json");
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<GlobalFile>(&text) {
            Ok(parsed) => sanitize_global(parsed),
            Err(_) => GlobalFile::default(),
        },
        Err(_) => GlobalFile::default(),
    }
}

/// 保存 `global.json`。
/// Saves `global.json` into `dir`.
pub fn save_global(dir: &Path, file: &mut GlobalFile) -> Result<(), String> {
    sanitize_global_in_place(file);
    let data = serde_json::to_string_pretty(file).map_err(|e| format!("序列化设置失败：{e}"))?;
    write_private_json(dir, "global.json", &data)
}

/// 返回当前用户主目录（`$HOME`）。
/// The current user's home directory (`$HOME`).
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// 返回默认项目目录（`~`）。
/// Default project directory string (`~`).
pub fn default_cwd() -> String {
    "~".to_string()
}

/// 把路径开头的 `~` / `~/` 展开为用户主目录。
/// Expands a leading `~` / `~/` to the user's home directory.
pub fn expand_tilde(input: &str) -> Result<PathBuf, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("路径为空".to_string());
    }
    if trimmed == "~" {
        return home_dir().ok_or_else(|| "无法确定 HOME 目录".to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = home_dir().ok_or_else(|| "无法确定 HOME 目录".to_string())?;
        return Ok(home.join(rest));
    }
    Ok(PathBuf::from(trimmed))
}

/// 把主目录前缀缩写为 `~` 用于界面展示。
/// Replaces a leading home-directory prefix with `~` for display.
pub fn shorten_home(path: &Path) -> String {
    if let Some(home) = home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        let rest = rest.display().to_string();
        return if rest.is_empty() {
            "~".to_string()
        } else {
            format!("~/{rest}")
        };
    }
    path.display().to_string()
}

static SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 生成 UUID v4 形状的 36 字符会话 ID（不引入 `uuid` / `rand` 依赖）。
/// Generates an RFC 4122 version-4 shaped identifier without pulling in `uuid` / `rand`.
pub fn new_session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let counter = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;

    /// splitmix64 风格的整数混合函数，为 ID 生成提供随机性。
    /// SplitMix64-style integer mixer used to derive id randomness.
    fn mix(mut z: u64) -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    let a = mix(nanos ^ pid.rotate_left(17) ^ counter.rotate_left(41) ^ 0x9E37_79B9_7F4A_7C15);
    let b = mix(nanos.rotate_left(29)
        ^ pid.wrapping_mul(0x94D0_49BB_1331_11EB)
        ^ counter.rotate_left(7)
        ^ 0xD6E8_FEB8_6659_FD93);

    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_le_bytes());
    bytes[8..].copy_from_slice(&b.to_le_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3F) | 0x80; // RFC 4122 variant

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// 读取配置目录的环境变量覆盖（`ISME_CONFIG_DIR`，兼容旧名 `LIGHT_AGENT_CONFIG_DIR`）。
/// Environment override for the config directory (`ISME_CONFIG_DIR`; legacy `LIGHT_AGENT_CONFIG_DIR` is still honoured).
pub fn config_dir_override() -> Option<PathBuf> {
    for key in ["ISME_CONFIG_DIR", "LIGHT_AGENT_CONFIG_DIR"] {
        if let Some(dir) = std::env::var_os(key)
            && !dir.is_empty()
        {
            return Some(PathBuf::from(dir));
        }
    }
    None
}

/// 配置目录是否由环境变量覆盖。
/// Whether the config directory is overridden by an environment variable.
pub fn config_dir_overridden() -> bool {
    config_dir_override().is_some()
}

/// 返回重命名为 IsMe 之前旧版本使用的配置目录。
/// Directory used by releases before the rename to IsMe.
pub fn legacy_config_dir() -> Option<PathBuf> {
    home_dir().map(|home| {
        home.join("Library")
            .join("Application Support")
            .join("light-agent")
    })
}

/// 返回当前配置目录（覆盖优先，否则 Application Support 下的应用目录）。
/// Returns the active config directory (override first, otherwise the Application Support location).
pub fn config_dir() -> Result<PathBuf, String> {
    if let Some(dir) = config_dir_override() {
        return Ok(dir);
    }
    let home = home_dir().ok_or_else(|| "无法确定 HOME 目录".to_string())?;
    Ok(home
        .join("Library")
        .join("Application Support")
        .join("IsMe"))
}

/// 返回 `bots.json` 的完整路径。
/// Full path of `bots.json`.
pub fn config_file_path() -> Option<PathBuf> {
    config_dir().ok().map(|d| d.join("bots.json"))
}

/// 读取目录中的 `bots.json`；文件不存在返回 `Ok(None)`。
/// Loads `bots.json` from `dir` if it exists; a missing file yields `Ok(None)`.
pub fn load_existing(dir: &Path) -> Result<Option<BotsFile>, String> {
    let path = dir.join("bots.json");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let parsed: BotsFile = serde_json::from_str(&text)
                .map_err(|e| format!("解析 {} 失败：{e}", shorten_home(&path)))?;
            Ok(Some(normalize(parsed)))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取 {} 失败：{e}", shorten_home(&path))),
    }
}

/// 判断是否为 v1 自动注入且未被修改的默认机器人。
/// Whether a bot is an untouched v1 auto-injected default that should be dropped on upgrade.
fn is_untouched_legacy_default(bot: &BotConfig) -> bool {
    let provider = bot.provider;
    let mut expected = BotConfig::default_for(provider);
    // Generated IDs are random, so ignore them while comparing defaults.
    expected.id = bot.id.clone();
    // The DSH default command and the default cwd depend on what existed at first run.
    if provider == Provider::Dsh && (bot.command == "dsh" || bot.command == BUNDLED_DSH) {
        expected.command = bot.command.clone();
    }
    if bot.cwd == "~" || bot.cwd == "~/Projects" {
        expected.cwd = bot.cwd.clone();
    }
    *bot == expected
}

/// 为新机器人生成不与其他机器人重名的默认显示名。
/// Picks the default display name for a new bot, appending a counter when the name is already taken.
pub fn unique_default_name(existing: &[BotConfig], provider: Provider) -> String {
    let base = provider.default_name();
    let taken = |name: &str| {
        existing
            .iter()
            .any(|bot| bot.name.to_lowercase() == name.to_lowercase())
    };
    if !taken(base) {
        return base.to_string();
    }
    let mut n: u32 = 2;
    loop {
        let candidate = format!("{base} {n}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// 机器人名称最大字符数。
/// Maximum characters of a bot name.
pub const MAX_BOT_NAME_CHARS: usize = 40;

/// 校验机器人名称（去掉首尾空白、不区分大小写唯一）并返回规范化名称。
/// Validates a bot name (trimmed, case-insensitively unique) and returns its normalized form.
/// `exclude_id` skips the bot being renamed so it can keep its own name.
pub fn validate_bot_name(
    name: &str,
    bots: &[BotConfig],
    exclude_id: Option<&str>,
) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("机器人名称不能为空".to_string());
    }
    if trimmed.chars().count() > MAX_BOT_NAME_CHARS {
        return Err(format!("机器人名称不能超过 {MAX_BOT_NAME_CHARS} 个字符"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("机器人名称不能包含控制字符".to_string());
    }
    let lower = trimmed.to_lowercase();
    if bots
        .iter()
        .any(|bot| exclude_id != Some(bot.id.as_str()) && bot.name.to_lowercase() == lower)
    {
        return Err(format!("机器人名称「{trimmed}」已存在，请使用唯一名称"));
    }
    Ok(trimmed.to_string())
}

/// 规范化重复的机器人名称：按不区分大小写比较，为后来者附加「 (2)」等后缀。
/// Deduplicates bot names case-insensitively by appending " (2)"-style suffixes.
pub fn dedupe_bot_names(bots: &mut [BotConfig]) {
    let mut seen: HashSet<String> = HashSet::new();
    for bot in bots {
        let base = bot.name.trim().to_string();
        if base.is_empty() {
            continue;
        }
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !seen.insert(candidate.to_lowercase()) {
            candidate = format!("{} ({suffix})", base);
            suffix += 1;
        }
        bot.name = candidate;
    }
}

/// 规范化机器人配置：保留用户列表并补齐缺失项，同时一次性丢弃旧版自动注入的默认机器人。
/// Keeps the user's bot list and fills in missing basics, dropping legacy v1 auto-injected defaults once.
pub fn normalize(mut file: BotsFile) -> BotsFile {
    if file.version < 2 {
        file.bots.retain(|bot| !is_untouched_legacy_default(bot));
    }
    let previous_version = file.version;
    file.version = CONFIG_VERSION;
    if file.selected >= file.bots.len() {
        file.selected = 0;
    }
    let mut seen_ids: HashSet<String> = HashSet::new();
    for bot in &mut file.bots {
        let existing = bot.id.trim().to_string();
        if !existing.is_empty() && seen_ids.insert(existing.clone()) {
            bot.id = existing;
        } else {
            let mut candidate = new_session_id();
            while !seen_ids.insert(candidate.clone()) {
                candidate = new_session_id();
            }
            bot.id = candidate;
        }
    }
    for bot in &mut file.bots {
        if bot.name.trim().is_empty() {
            bot.name = bot.provider.default_name().to_string();
        }
        let avatar: String = bot.avatar.trim().chars().take(2).collect();
        bot.avatar = if avatar.is_empty() {
            bot.provider.default_avatar().to_string()
        } else {
            avatar
        };
        if bot.avatar_color >= AVATAR_COLORS.len() {
            bot.avatar_color = bot.provider.default_color();
        }
        bot.avatar_style = normalize_avatar_style(&bot.avatar_style);
        if bot.command.trim().is_empty() {
            bot.command = bot.provider.default_command();
        }
        // An empty cwd is meaningful: it follows the global default project
        // directory from 设置 (see runner::effective_bot).
        if previous_version < 4 && bot.cwd.trim() == "~/Projects" {
            // v3 and earlier defaulted to ~/Projects; open the home directory by default now.
            bot.cwd = "~".to_string();
        }
        if bot.tools_preset.is_empty() {
            bot.tools_preset = "default".to_string();
        }
        bot.ssh_host = bot.ssh_host.trim().to_string();
        bot.ssh_port = bot.ssh_port.trim().to_string();
        bot.ssh_key = bot.ssh_key.trim().to_string();
        bot.ssh_extra_args = bot.ssh_extra_args.trim().to_string();
        bot.role = bot.role.trim().to_string();
        bot.skill_ids = bot.skill_ids.take().map(|ids| {
            let mut seen = HashSet::new();
            ids.into_iter()
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty() && seen.insert(id.clone()))
                .take(BOT_MAX_BOUND_SKILLS)
                .collect()
        });
        bot.group_id = bot.group_id.trim().to_string();
        bot.custom_cli_id = bot.custom_cli_id.trim().to_string();
        bot.timeout_secs = bot.timeout_secs.min(MAX_BOT_TIMEOUT_SECS);
    }
    dedupe_bot_names(&mut file.bots);
    normalize_groups(&mut file);
    normalize_me_roles(&mut file);
    normalize_notify_rules(&mut file);
    if previous_version == 7 {
        // v7 briefly auto-disabled a rule once its stop condition matched.
        // A stop condition now only skips one single notification, so restore
        // those rules; plain disabled rules (no stop keyword) stay off.
        for rule in &mut file.notify_rules {
            if !rule.enabled && !rule.stop_keyword.is_empty() {
                rule.enabled = true;
            }
        }
    }
    file
}

/// 规范化「我」：每个群聊恰好一个唯一身份，保留已有出站/入站 webhook 设置并补齐有效令牌，清理失效身份。
/// Normalises user identities: one unique identity per group, preserving outbound/inbound webhook settings and ensuring a valid token.
fn normalize_me_roles(file: &mut BotsFile) {
    let mut by_group: HashMap<String, MeRole> = HashMap::new();
    for mut role in file.me_roles.drain(..) {
        let group_id = role.group_id.trim().to_string();
        if group_id.is_empty() || by_group.contains_key(&group_id) {
            continue;
        }
        role.group_id = group_id.clone();
        role.name = clean_me_role_name(&role.name);
        role.tags = clean_me_tag_list(&role.tags);
        role.webhook_url = role.webhook_url.trim().to_string();
        role.webhook_enabled = role.webhook_enabled && !role.webhook_url.is_empty();
        role.inbound_token = clean_inbound_token(&role.inbound_token);
        if role.id.trim().is_empty() {
            role = make_me_role(&group_id);
        } else {
            role.id = role.id.trim().to_string();
        }
        by_group.insert(group_id, role);
    }
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut roles: Vec<MeRole> = Vec::new();
    for group in &file.groups {
        let mut role = by_group
            .remove(&group.id)
            .unwrap_or_else(|| make_me_role(&group.id));
        if !seen_ids.insert(role.id.clone()) {
            role = make_me_role(&group.id);
            while !seen_ids.insert(role.id.clone()) {
                role = make_me_role(&new_session_id());
                role.group_id = group.id.clone();
            }
        }
        roles.push(role);
    }
    file.me_roles = roles;
}

/// 规范化通知规则：只保留有效机器人或「我」目标，补齐稳定 ID、按三元组去重并修复模板。
/// Normalises notification rules: valid bot or user-identity targets, stable ids and dedupe.
fn normalize_notify_rules(file: &mut BotsFile) {
    let valid: HashSet<String> = file.bots.iter().map(|bot| bot.id.clone()).collect();
    let me_ids: HashSet<String> = file.me_roles.iter().map(|role| role.id.clone()).collect();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_pairs: HashSet<(String, String, String)> = HashSet::new();
    let mut rules: Vec<NotifyRule> = Vec::new();
    for mut rule in file.notify_rules.drain(..) {
        rule.from_bot_id = rule.from_bot_id.trim().to_string();
        rule.to_bot_id = rule.to_bot_id.trim().to_string();
        rule.to_me_id = rule.to_me_id.trim().to_string();
        let to_bot_ok = valid.contains(&rule.to_bot_id);
        let to_me_ok = me_ids.contains(&rule.to_me_id);
        if rule.from_bot_id == rule.to_bot_id
            || !valid.contains(&rule.from_bot_id)
            || to_bot_ok == to_me_ok
        {
            continue;
        }
        if !to_bot_ok {
            rule.to_bot_id.clear();
        }
        if !to_me_ok {
            rule.to_me_id.clear();
        }
        if !seen_pairs.insert((
            rule.from_bot_id.clone(),
            rule.to_bot_id.clone(),
            rule.to_me_id.clone(),
        )) {
            continue;
        }
        let id = rule.id.trim().to_string();
        if !id.is_empty() && seen_ids.insert(id.clone()) {
            rule.id = id;
        } else {
            let mut candidate = new_session_id();
            while !seen_ids.insert(candidate.clone()) {
                candidate = new_session_id();
            }
            rule.id = candidate;
        }
        rule.template = sanitize_notify_template(&rule.template);
        rule.trigger_keyword = sanitize_notify_trigger(&rule.trigger_keyword);
        rule.stop_keyword = sanitize_notify_stop(&rule.stop_keyword);
        rules.push(rule);
    }
    file.notify_rules = rules;
}

/// 规范化群聊：保证名称唯一并清理失效引用。
/// Keeps group names unique and drops stale group references.
fn normalize_groups(file: &mut BotsFile) {
    let mut seen_group_ids: HashSet<String> = HashSet::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut groups: Vec<Group> = Vec::new();
    for mut group in file.groups.drain(..) {
        group.name = group.name.trim().to_string();
        let invalid_name = group.name.is_empty()
            || group.name.chars().count() > MAX_GROUP_NAME_CHARS
            || group.name == "."
            || group.name == ".."
            || group.name.starts_with('.')
            || group.name.ends_with('.')
            || group.name.chars().any(|c| {
                c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            });
        if invalid_name || !seen_names.insert(group.name.to_lowercase()) {
            continue;
        }
        group.memory_rounds = clean_group_memory_rounds(group.memory_rounds);
        group.memory_interval_secs = clean_group_memory_interval_secs(group.memory_interval_secs);
        let id = group.id.trim().to_string();
        if !id.is_empty() && seen_group_ids.insert(id.clone()) {
            group.id = id;
        } else {
            let mut candidate = new_session_id();
            while !seen_group_ids.insert(candidate.clone()) {
                candidate = new_session_id();
            }
            group.id = candidate;
        }
        groups.push(group);
    }
    let group_ids: HashSet<String> = groups.iter().map(|g| g.id.clone()).collect();
    for bot in &mut file.bots {
        if !group_ids.contains(&bot.group_id) {
            bot.group_id.clear();
        }
    }
    file.groups = groups;
}

/// 返回默认的机器人配置。
/// Returns the default bots file.
pub fn default_state() -> BotsFile {
    BotsFile::default()
}

/// 加载配置，必要时初始化空配置。
/// Loads the bots file or initialises an empty one.
pub fn load_or_init(dir: &Path) -> (BotsFile, Option<String>) {
    load_or_migrate(dir, None)
}

/// 加载 `bots.json`；缺失时尝试从旧目录迁移并规范化写回，全新安装则生成空配置。
/// Loads `bots.json` from `dir`; when missing, migrates from a legacy directory if present (leaving it untouched), otherwise creates a fresh empty file.
pub fn load_or_migrate(dir: &Path, legacy: Option<&Path>) -> (BotsFile, Option<String>) {
    match load_existing(dir) {
        Ok(Some(file)) => {
            // Persist in-place migrations (e.g. version bumps) so the file on disk
            // matches what the UI is actually using.
            let stale = fs::read_to_string(dir.join("bots.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<BotsFile>(&text).ok())
                .is_some_and(|old| {
                    old.version != file.version
                        || old.bots != file.bots
                        || old.groups != file.groups
                        || old.me_roles != file.me_roles
                        || old.notify_rules != file.notify_rules
                });
            let warning = if stale {
                save_to(dir, &file).err()
            } else {
                None
            };
            (file, warning)
        }
        Ok(None) => {
            if let Some(legacy) = legacy.filter(|legacy| *legacy != dir)
                && let Ok(Some(file)) = load_existing(legacy)
            {
                let warning = save_to(dir, &file).err();
                return (file, warning);
            }
            let file = default_state();
            let warning = save_to(dir, &file).err();
            (file, warning)
        }
        Err(e) => (
            default_state(),
            Some(format!("{e}；当前使用默认配置，原文件未被覆盖。")),
        ),
    }
}

/// 原子写入私有（0600）JSON 文件到私有（0700）目录。
/// Atomically writes a private (0600) JSON file inside a private (0700) directory.
pub fn write_private_json(dir: &Path, file_name: &str, data: &str) -> Result<(), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("创建配置目录失败：{e}"))?;

    let path = dir.join(file_name);
    let tmp = dir.join(format!("{file_name}.tmp-{}", std::process::id()));
    {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut handle = options
            .open(&tmp)
            .map_err(|e| format!("写入临时配置失败：{e}"))?;
        handle
            .write_all(data.as_bytes())
            .map_err(|e| format!("写入配置失败：{e}"))?;
        handle
            .write_all(b"\n")
            .map_err(|e| format!("写入配置失败：{e}"))?;
        handle
            .sync_all()
            .map_err(|e| format!("同步配置失败：{e}"))?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("设置配置权限失败：{e}"))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("替换配置文件失败：{e}"));
    }
    Ok(())
}

/// 把机器人配置保存到指定目录。
/// Saves the bots file into `dir`.
pub fn save_to(dir: &Path, file: &BotsFile) -> Result<(), String> {
    let data = serde_json::to_string_pretty(file).map_err(|e| format!("序列化配置失败：{e}"))?;
    write_private_json(dir, "bots.json", &data)
}

/// Serializable chat message persisted in `histories.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredMessage {
    /// `user` or `assistant`.
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub log: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub log_truncated: bool,
    /// Unix seconds when this user message was sent or this bot reply arrived.
    #[serde(default)]
    pub timestamp: Option<u64>,
}

/// Per-bot conversation histories keyed by `BotConfig::id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoriesFile {
    pub version: u32,
    #[serde(default)]
    pub histories: BTreeMap<String, Vec<StoredMessage>>,
}

impl Default for HistoriesFile {
    /// 默认空历史文件。
    /// Default empty histories file.
    fn default() -> Self {
        HistoriesFile {
            version: HISTORIES_VERSION,
            histories: BTreeMap::new(),
        }
    }
}

/// 读取 `histories.json`，缺失或损坏时回退空。
/// Loads `histories.json` from `dir`, falling back to empty when missing or corrupt.
pub fn load_histories(dir: &Path) -> Result<HistoriesFile, String> {
    let path = dir.join("histories.json");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let mut parsed: HistoriesFile = serde_json::from_str(&text)
                .map_err(|e| format!("解析 {} 失败：{e}", shorten_home(&path)))?;
            parsed.version = HISTORIES_VERSION;
            Ok(parsed)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HistoriesFile::default()),
        Err(e) => Err(format!("读取 {} 失败：{e}", shorten_home(&path))),
    }
}

/// 保存 `histories.json`。
/// Saves `histories.json` into `dir`.
pub fn save_histories(dir: &Path, file: &HistoriesFile) -> Result<(), String> {
    let data =
        serde_json::to_string_pretty(file).map_err(|e| format!("序列化对话记录失败：{e}"))?;
    write_private_json(dir, "histories.json", &data)
}

/// One persisted entry of the thinking-process panel in `thinking.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredThinkEntry {
    #[serde(default)]
    pub id: Option<String>,
    /// `run` | `thought` | `tool` | `notice` | `error`
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// `running` | `done` | `failed` | empty
    #[serde(default)]
    pub status: String,
}

/// Persisted thinking-process log of one bot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct StoredThinkLog {
    #[serde(default)]
    pub entries: Vec<StoredThinkEntry>,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

/// Per-bot thinking-process logs keyed by `BotConfig::id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinkingFile {
    pub version: u32,
    #[serde(default)]
    pub bots: BTreeMap<String, StoredThinkLog>,
}

impl Default for ThinkingFile {
    /// 默认空思考记录文件。
    /// Default empty thinking log file.
    fn default() -> Self {
        ThinkingFile {
            version: THINKING_VERSION,
            bots: BTreeMap::new(),
        }
    }
}

/// 读取 `thinking.json`，缺失或损坏时回退空。
/// Loads `thinking.json` from `dir`, falling back to empty when missing or corrupt.
pub fn load_thinking(dir: &Path) -> Result<ThinkingFile, String> {
    let path = dir.join("thinking.json");
    match fs::read_to_string(&path) {
        Ok(text) => {
            let mut parsed: ThinkingFile = serde_json::from_str(&text)
                .map_err(|e| format!("解析 {} 失败：{e}", shorten_home(&path)))?;
            parsed.version = THINKING_VERSION;
            Ok(parsed)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ThinkingFile::default()),
        Err(e) => Err(format!("读取 {} 失败：{e}", shorten_home(&path))),
    }
}

/// 保存 `thinking.json`。
/// Saves `thinking.json` into `dir`.
pub fn save_thinking(dir: &Path, file: &ThinkingFile) -> Result<(), String> {
    let data =
        serde_json::to_string_pretty(file).map_err(|e| format!("序列化思考记录失败：{e}"))?;
    write_private_json(dir, "thinking.json", &data)
}

/// 返回群聊记录目录（`~/.isme/chat`，`ISME_CHAT_DIR` 可覆盖）。
/// Default directory for group chat transcripts (`~/.isme/chat`); `ISME_CHAT_DIR` overrides it for testing.
pub fn chat_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("ISME_CHAT_DIR")
        && !dir.is_empty()
    {
        return Ok(PathBuf::from(dir));
    }
    home_dir()
        .map(|home| home.join(".isme").join("chat"))
        .ok_or_else(|| "无法确定 HOME 目录".to_string())
}

pub const MAX_GROUP_NAME_CHARS: usize = 40;
pub const MAX_CHAT_ENTRY_CHARS: usize = 20_000;

/// 校验群聊名（不区分大小写唯一、可作为单个 Markdown 文件名）并返回修剪后的名称。
/// Validates a group name (case-insensitively unique and safe as a single Markdown file name) and returns its trimmed form.
pub fn validate_group_name(name: &str, groups: &[Group]) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("群聊名称不能为空".to_string());
    }
    if trimmed.chars().count() > MAX_GROUP_NAME_CHARS {
        return Err(format!("群聊名称不能超过 {MAX_GROUP_NAME_CHARS} 个字符"));
    }
    if trimmed == "." || trimmed == ".." {
        return Err("群聊名称不能是「.」或「..」".to_string());
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') {
        return Err("群聊名称不能以点号开头或结尾".to_string());
    }
    if trimmed.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err("群聊名称不能包含路径分隔符、控制字符或 / \\ : * ? \" < > |".to_string());
    }
    let lower = trimmed.to_lowercase();
    if groups.iter().any(|g| g.name.to_lowercase() == lower) {
        return Err(format!("群聊名称「{trimmed}」已存在，请使用唯一名称"));
    }
    Ok(trimmed.to_string())
}

/// 调整已有机器人的所属群聊，空目标表示移回「不加入群聊」。
/// Reassigns an existing bot to a valid group (or to no group).
pub fn reassign_bot_group(
    bot: &mut BotConfig,
    group_id: &str,
    groups: &[Group],
) -> Result<(), String> {
    let target = group_id.trim();
    if target.is_empty() {
        bot.group_id.clear();
        return Ok(());
    }
    if !groups.iter().any(|group| group.id == target) {
        return Err("目标群聊不存在".to_string());
    }
    bot.group_id = target.to_string();
    Ok(())
}

/// 根据已校验的群聊名返回记录 Markdown 的路径。
/// Resolves the Markdown transcript path for a validated group name.
pub fn group_chat_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    let _ = validate_group_name(name, &[])?;
    Ok(root.join(format!("{name}.md")))
}

/// 把 Unix 秒格式化为本地 `YYYY-MM-DD HH:MM:SS`，失败返回空串。
/// Formats Unix seconds as local `YYYY-MM-DD HH:MM:SS`.
pub fn format_local_time(secs: u64) -> String {
    unsafe {
        let raw = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw, &mut tm).is_null() {
            return String::new();
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// 生成用于记录条目的本地时间字符串。
/// Formats the current local time for transcript entries.
fn local_timestamp() -> String {
    format_local_time(crate::tasks::unix_now())
}

/// 清洗记录字段：去除换行与控制字符并按字符截断。
/// Cleans a transcript field: strips newlines / control characters and clips it by character count.
fn clean_chat_field(text: &str, max_chars: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect();
    clip_chars(&cleaned, max_chars)
}

/// 把一条发言追加到 `~/.isme/chat/<群聊>.md`，首次创建时使用私有权限。
/// Appends one speaker turn to `~/.isme/chat/<group>.md`, creating the file with private permissions on first use.
pub fn append_group_chat(
    root: &Path,
    group_name: &str,
    speaker: &str,
    content: &str,
) -> Result<(), String> {
    let path = group_chat_path(root, group_name)?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)
        .map_err(|e| format!("创建群聊记录目录失败：{e}"))?;
    let is_new = !path.exists();
    let speaker = clean_chat_field(speaker, 80);
    if speaker.is_empty() {
        return Err("记录发言者名称不能为空".to_string());
    }
    let content = clean_chat_field(content, MAX_CHAT_ENTRY_CHARS);
    if content.is_empty() {
        return Ok(());
    }
    let mut block = String::new();
    if is_new {
        block.push_str(&format!("# {group_name}\n"));
    }
    block.push_str(&format!(
        "\n## {} · {}\n{}\n",
        local_timestamp(),
        speaker,
        content.trim()
    ));
    let mut options = OpenOptions::new();
    options.create(true).append(true).mode(0o600);
    let mut handle = options
        .open(&path)
        .map_err(|e| format!("打开群聊记录文件失败：{e}"))?;
    handle
        .write_all(block.as_bytes())
        .map_err(|e| format!("写入群聊记录失败：{e}"))?;
    handle
        .sync_all()
        .map_err(|e| format!("同步群聊记录失败：{e}"))?;
    Ok(())
}

/// 删除群聊的记录文件，文件不存在不算错误。
/// Deletes the transcript belonging to a group; a missing file is not an error.
pub fn delete_group_chat(root: &Path, group_name: &str) -> Result<(), String> {
    let path = group_chat_path(root, group_name)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除群聊记录文件失败：{e}")),
    }
}

/// Maximum characters rendered from a group transcript in the group chat pane.
pub const MAX_GROUP_CHAT_VIEW_CHARS: usize = 200_000;
const MAX_GROUP_CHAT_READ_BYTES: u64 = 4 * 1024 * 1024;

/// 读取群聊记录供群聊页展示，返回（文本，是否截断）；缺失返回空，过大时保留最新字节。
/// Reads `~/.isme/chat/<group>.md` for the group chat pane; returns `(text, truncated)`, a missing file yields empty, oversized files keep their most recent bytes.
pub fn read_group_chat(root: &Path, group_name: &str) -> Result<(String, bool), String> {
    let path = group_chat_path(root, group_name)?;
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((String::new(), false)),
        Err(e) => return Err(format!("打开群聊记录文件失败：{e}")),
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let byte_truncated = size > MAX_GROUP_CHAT_READ_BYTES;
    let mut bytes = Vec::new();
    if byte_truncated {
        let skip = size.saturating_sub(MAX_GROUP_CHAT_READ_BYTES);
        file.seek(SeekFrom::Start(skip))
            .map_err(|e| format!("定位群聊记录文件失败：{e}"))?;
        file.take(MAX_GROUP_CHAT_READ_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("读取群聊记录文件失败：{e}"))?;
    } else {
        file.read_to_end(&mut bytes)
            .map_err(|e| format!("读取群聊记录文件失败：{e}"))?;
    }
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if byte_truncated {
        // Drop the partial first line left by the byte-offset read.
        if let Some(pos) = text.find('\n') {
            text = text[pos + 1..].to_string();
        }
    }
    let mut truncated = byte_truncated;
    if text.chars().count() > MAX_GROUP_CHAT_VIEW_CHARS {
        text = clip_chars(&text, MAX_GROUP_CHAT_VIEW_CHARS);
        truncated = true;
    }
    Ok((text, truncated))
}

/// 按字符上限截断文本并追加省略号（群聊记录字段用）。
/// Character-bounded truncation with an ellipsis, used by group chat transcript fields.
pub fn clip_chars(text: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

// ---------- CLI-configured models (read from each CLI's own local files) ----------

/// Maximum number of locally configured model identifiers kept per CLI.
pub const DISCOVERED_MODELS_MAX: usize = 2000;
/// CLI config files larger than this are skipped while scanning for models.
const MODEL_CONFIG_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 从各 CLI 本地配置文件发现自定义模型（含项目级配置，尽力而为）。
/// Extra model identifiers configured in each CLI's own local files (custom providers, local models, defaults); best effort.
pub fn configured_models(provider: Provider, cwd: Option<&Path>) -> Vec<String> {
    let home = home_dir().unwrap_or_default();
    configured_models_in(provider, &home, cwd)
}

/// `configured_models` 的可测试核心，显式传入 home 目录。
/// Testable core of `configured_models` with an explicit home directory.
pub fn configured_models_in(provider: Provider, home: &Path, cwd: Option<&Path>) -> Vec<String> {
    let mut out = ModelCollector::default();
    match provider {
        Provider::Pi => collect_pi_models(&mut out, home),
        Provider::OpenCode => collect_opencode_models(&mut out, home, cwd),
        Provider::Qoder => collect_qoder_models(&mut out, home),
        Provider::Claude => collect_claude_models(&mut out, home, cwd),
        Provider::WorkBuddy => collect_codebuddy_models(&mut out, home),
        Provider::Codex => collect_codex_models(&mut out, home, cwd),
        Provider::Gemini => collect_gemini_models(&mut out, home, cwd),
        Provider::Qwen => collect_qwen_models(&mut out, home, cwd),
        Provider::Kimi => collect_kimi_models(&mut out, home),
        Provider::Aider => collect_aider_models(&mut out, home, cwd),
        Provider::Cursor => collect_cursor_models(&mut out, home, cwd),
        Provider::Copilot => collect_copilot_models(&mut out, home),
        Provider::Goose => collect_goose_models(&mut out, home),
        Provider::Crush => collect_crush_models(&mut out, home, cwd),
        Provider::Amp => collect_amp_models(&mut out, home),
        Provider::Continue => collect_continue_models(&mut out, home),
        Provider::Dsh | Provider::Custom => {}
    }
    out.models
}

#[derive(Default)]
struct ModelCollector {
    seen: HashSet<String>,
    models: Vec<String>,
}

impl ModelCollector {
    /// 添加一个模型标识（修剪、校验、去重并施加数量上限）。
    /// Adds one model identifier after trimming, validating, deduplicating and enforcing the cap.
    fn push(&mut self, raw: &str) {
        if self.models.len() >= DISCOVERED_MODELS_MAX {
            return;
        }
        let model = raw.trim();
        if model.is_empty()
            || model.chars().count() > 200
            || model.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return;
        }
        if self.seen.insert(model.to_string()) {
            self.models.push(model.to_string());
        }
    }

    /// 添加 `<prefix>/<model>`，若模型已带该前缀则原样添加。
    /// Adds `<prefix>/<model>` unless the model already carries that prefix.
    fn push_qualified(&mut self, prefix: &str, model: &str) {
        let prefix = prefix.trim();
        let model = model.trim();
        if prefix.is_empty() || model.is_empty() {
            return;
        }
        if model.starts_with(&format!("{prefix}/")) {
            self.push(model);
        } else {
            self.push(&format!("{prefix}/{model}"));
        }
    }
}

/// 读取不超过上限的配置文件文本。
/// Reads a config file as text when it exists and fits within `max_bytes`.
fn read_config_text(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

/// 读取 JSON / JSONC 文件为 `serde_json::Value`。
/// Reads a JSON (or JSONC) file into a `serde_json::Value`.
fn read_json_file(path: &Path, jsonc: bool) -> Option<serde_json::Value> {
    let mut text = read_config_text(path, MODEL_CONFIG_MAX_BYTES)?;
    if jsonc {
        text = strip_json_comments(&text);
    }
    serde_json::from_str(&text).ok()
}

/// 移除 JSON 字符串之外的 `//` 与 `/* */` 注释，使 `.jsonc` 文件可解析。
/// Removes `//` and `/* */` comments outside JSON strings so `.jsonc` files parse.
fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c == '"' {
            in_string = true;
            out.push(c);
            continue;
        }
        if c == '/' {
            match chars.peek().copied() {
                Some('/') => {
                    for n in chars.by_ref() {
                        if n == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                    continue;
                }
                Some('*') => {
                    chars.next();
                    let mut prev = '\0';
                    for n in chars.by_ref() {
                        if prev == '*' && n == '/' {
                            break;
                        }
                        prev = n;
                    }
                    out.push(' ');
                    continue;
                }
                _ => {}
            }
        }
        out.push(c);
    }
    out
}

/// 从配置的 `models` 字段收集模型（字符串或对象形式）。
/// Collects model ids from a `models` config value (strings or objects).
fn collect_provider_models(
    out: &mut ModelCollector,
    provider_id: &str,
    models: Option<&serde_json::Value>,
) {
    match models {
        Some(serde_json::Value::Array(items)) => {
            for item in items {
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .or_else(|| item.get("model").and_then(|v| v.as_str()))
                    .or_else(|| item.as_str());
                if let Some(id) = id {
                    out.push_qualified(provider_id, id);
                }
            }
        }
        Some(serde_json::Value::Object(map)) => {
            for key in map.keys() {
                out.push_qualified(provider_id, key);
            }
        }
        _ => {}
    }
}

/// 从 Pi 本地配置收集模型。
/// Collects models configured for Pi.
fn collect_pi_models(out: &mut ModelCollector, home: &Path) {
    if let Some(value) = read_json_file(&home.join(".pi/agent/models.json"), false)
        && let Some(providers) = value.get("providers").and_then(|v| v.as_object())
    {
        for (provider_id, provider) in providers {
            collect_provider_models(out, provider_id, provider.get("models"));
        }
    }
    if let Some(value) = read_json_file(&home.join(".pi/agent/settings.json"), false) {
        let provider = value
            .get("defaultProvider")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let model = value
            .get("defaultModel")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        out.push_qualified(provider, model);
    }
}

/// 从 OpenCode 本地配置收集模型。
/// Collects models configured for OpenCode.
fn collect_opencode_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![
        home.join(".config/opencode/opencode.jsonc"),
        home.join(".config/opencode/opencode.json"),
        home.join(".config/opencode/config.json"),
    ];
    if let Some(dir) = cwd {
        paths.push(dir.join("opencode.jsonc"));
        paths.push(dir.join("opencode.json"));
    }
    for path in paths {
        let jsonc = path.extension().and_then(|e| e.to_str()) == Some("jsonc");
        if let Some(value) = read_json_file(&path, jsonc) {
            if let Some(providers) = value.get("provider").and_then(|v| v.as_object()) {
                for (provider_id, provider) in providers {
                    collect_provider_models(out, provider_id, provider.get("models"));
                }
            }
            if let Some(model) = value.get("model").and_then(|v| v.as_str()) {
                out.push(model);
            }
        }
    }
}

/// 从 Qoder 本地配置收集模型。
/// Collects models configured for Qoder.
fn collect_qoder_models(out: &mut ModelCollector, home: &Path) {
    for path in [
        home.join(".qoder-cn/settings.json"),
        home.join(".qoder/settings.json"),
    ] {
        let Some(value) = read_json_file(&path, false) else {
            continue;
        };
        if let Some(model) = value.get("model").and_then(|v| v.as_str()) {
            out.push(model);
        }
        if let Some(providers) = value.get("providers").and_then(|v| v.as_object()) {
            for (provider_id, provider) in providers {
                if let Some(model) = provider.get("model").and_then(|v| v.as_str()) {
                    out.push_qualified(provider_id, model);
                }
                collect_provider_models(out, provider_id, provider.get("models"));
            }
        }
    }
}

/// 从 Claude Code 本地配置收集模型。
/// Collects models configured for Claude Code.
fn collect_claude_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![
        home.join(".claude/settings.json"),
        home.join(".claude.json"),
    ];
    if let Some(dir) = cwd {
        paths.push(dir.join(".claude/settings.json"));
        paths.push(dir.join(".claude/settings.local.json"));
    }
    for path in paths {
        let Some(value) = read_json_file(&path, false) else {
            continue;
        };
        if let Some(model) = value.get("model").and_then(|v| v.as_str()) {
            out.push(model);
        }
        if let Some(env) = value.get("env").and_then(|v| v.as_object()) {
            for key in [
                "ANTHROPIC_MODEL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                "ANTHROPIC_SMALL_FAST_MODEL",
            ] {
                if let Some(model) = env.get(key).and_then(|v| v.as_str()) {
                    out.push(model);
                }
            }
        }
    }
}

/// 从 WorkBuddy / CodeBuddy 本地配置收集模型。
/// Collects models configured for WorkBuddy / CodeBuddy.
fn collect_codebuddy_models(out: &mut ModelCollector, home: &Path) {
    if let Some(value) = read_json_file(&home.join(".codebuddy/settings.json"), false)
        && let Some(model) = value.get("model").and_then(|v| v.as_str())
    {
        out.push(model);
    }
    for name in [
        "chat-model-preferences-v2.json",
        "chat-model-preferences.json",
    ] {
        let Some(value) = read_json_file(&home.join(".codebuddy").join(name), false) else {
            continue;
        };
        if let Some(global) = value.get("global") {
            if let Some(model) = global.get("lastModelId").and_then(|v| v.as_str()) {
                out.push(model);
            }
            if let Some(by_model) = global.get("byModel").and_then(|v| v.as_object()) {
                for key in by_model.keys() {
                    out.push(key);
                }
            }
        }
        if let Some(workspaces) = value.get("workspaces").and_then(|v| v.as_object()) {
            for workspace in workspaces.values() {
                if let Some(model) = workspace.get("lastModelId").and_then(|v| v.as_str()) {
                    out.push(model);
                }
                if let Some(by_model) = workspace.get("byModel").and_then(|v| v.as_object()) {
                    for key in by_model.keys() {
                        out.push(key);
                    }
                }
            }
        }
    }
}

/// 从 Codex 本地配置收集模型。
/// Collects models configured for Codex.
fn collect_codex_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![home.join(".codex/config.toml")];
    if let Some(dir) = cwd {
        paths.push(dir.join(".codex/config.toml"));
    }
    for path in paths {
        let Some(text) = read_config_text(&path, MODEL_CONFIG_MAX_BYTES) else {
            continue;
        };
        collect_codex_toml(out, &text);
    }
}

/// 从 Codex 的 `config.toml` 文本中解析模型。
/// Parses models from a Codex `config.toml` text.
fn collect_codex_toml(out: &mut ModelCollector, text: &str) {
    let mut section: Option<Vec<String>> = None;
    for raw in text.lines() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            section = Some(vec!["[".to_string()]);
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = Some(split_toml_path(&line[1..line.len() - 1]));
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key != "model" && key != "review_model" {
            continue;
        }
        let allowed = match section.as_deref() {
            None => true,
            Some(parts) => parts.len() == 2 && parts[0] == "profiles",
        };
        if !allowed {
            continue;
        }
        if let Some(model) = parse_toml_string(value.trim()) {
            out.push(&model);
        }
    }
}

/// 从 Gemini CLI 本地配置收集模型。
/// Collects models configured for Gemini CLI.
fn collect_gemini_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![home.join(".gemini/settings.json")];
    if let Some(dir) = cwd {
        paths.push(dir.join(".gemini/settings.json"));
    }
    for path in paths {
        let Some(value) = read_json_file(&path, false) else {
            continue;
        };
        match value.get("model") {
            Some(serde_json::Value::String(name)) => out.push(name),
            Some(model) => {
                if let Some(name) = model.get("name").and_then(|v| v.as_str()) {
                    out.push(name);
                }
            }
            None => {}
        }
        if let Some(aliases) = value
            .pointer("/modelConfigs/customAliases")
            .and_then(|v| v.as_object())
        {
            for (alias, cfg) in aliases {
                out.push(alias);
                if let Some(name) = cfg.pointer("/modelConfig/model").and_then(|v| v.as_str()) {
                    out.push(name);
                }
            }
        }
        if let Some(overrides) = value.pointer("/modelConfigs/customOverrides") {
            let items: Vec<&serde_json::Value> = match overrides {
                serde_json::Value::Array(items) => items.iter().collect(),
                serde_json::Value::Object(map) => map.values().collect(),
                _ => Vec::new(),
            };
            for item in items {
                let name = item
                    .get("modelConfig")
                    .and_then(|cfg| cfg.get("model"))
                    .and_then(|v| v.as_str())
                    .or_else(|| item.get("model").and_then(|v| v.as_str()));
                if let Some(name) = name {
                    out.push(name);
                }
            }
        }
    }
}

/// 从 Qwen Code 本地配置收集模型。
/// Collects models configured for Qwen Code.
fn collect_qwen_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![home.join(".qwen/settings.json")];
    if let Some(dir) = cwd {
        paths.push(dir.join(".qwen/settings.json"));
    }
    for path in paths {
        let Some(value) = read_json_file(&path, false) else {
            continue;
        };
        match value.get("model") {
            Some(serde_json::Value::String(name)) => out.push(name),
            Some(model) => {
                if let Some(name) = model.get("name").and_then(|v| v.as_str()) {
                    out.push(name);
                }
            }
            None => {}
        }
        if let Some(providers) = value.get("modelProviders").and_then(|v| v.as_object()) {
            for (provider_id, provider) in providers {
                let items: Vec<&serde_json::Value> = match provider {
                    serde_json::Value::Array(items) => items.iter().collect(),
                    serde_json::Value::Object(map) => map
                        .get("models")
                        .and_then(|v| v.as_array())
                        .map(|items| items.iter().collect())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                let builtin = matches!(
                    provider_id.as_str(),
                    "openai" | "anthropic" | "gemini" | "vertex-ai" | "qwen-oauth"
                );
                for item in items {
                    let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if builtin {
                        out.push(id);
                    } else {
                        out.push_qualified(provider_id, id);
                        out.push(id);
                    }
                }
            }
        }
        if let Some(providers) = value.get("providers").and_then(|v| v.as_object()) {
            for (provider_id, provider) in providers {
                if let Some(model) = provider.get("model").and_then(|v| v.as_str()) {
                    out.push_qualified(provider_id, model);
                }
                if let Some(items) = provider.get("models").and_then(|v| v.as_array()) {
                    for item in items {
                        let model = item
                            .get("model")
                            .and_then(|v| v.as_str())
                            .or_else(|| item.get("id").and_then(|v| v.as_str()));
                        if let Some(model) = model {
                            out.push_qualified(provider_id, model);
                        }
                    }
                }
            }
        }
    }
}

/// 从 Kimi CLI 本地配置收集模型。
/// Collects models configured for Kimi CLI.
fn collect_kimi_models(out: &mut ModelCollector, home: &Path) {
    for dir in [".kimi", ".kimi-code"] {
        if let Some(text) =
            read_config_text(&home.join(dir).join("config.toml"), MODEL_CONFIG_MAX_BYTES)
        {
            collect_kimi_toml(out, &text);
        }
        if let Some(value) = read_json_file(&home.join(dir).join("config.json"), false) {
            if let Some(model) = value.get("default_model").and_then(|v| v.as_str()) {
                out.push(model);
            }
            if let Some(models) = value.get("models").and_then(|v| v.as_object()) {
                for key in models.keys() {
                    out.push(key);
                }
            }
            if let Some(providers) = value.get("providers").and_then(|v| v.as_object()) {
                for provider in providers.values() {
                    if let Some(items) = provider.get("models").and_then(|v| v.as_array()) {
                        for item in items {
                            let model = item
                                .as_str()
                                .or_else(|| item.get("model").and_then(|v| v.as_str()));
                            if let Some(model) = model {
                                out.push(model);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 从 Kimi 的 TOML 配置文本中解析模型。
/// Parses models from a Kimi TOML config text.
fn collect_kimi_toml(out: &mut ModelCollector, text: &str) {
    let mut collecting = false;
    let mut array_text = String::new();
    let mut section: Option<Vec<String>> = None;
    for raw in text.lines() {
        let line = strip_toml_comment(raw).trim();
        if collecting {
            array_text.push(' ');
            array_text.push_str(line);
            if line.contains(']') {
                for item in parse_toml_string_list(&array_text) {
                    out.push(&item);
                }
                collecting = false;
                array_text.clear();
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if line.starts_with("[[") {
            section = Some(vec!["[".to_string()]);
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let parts = split_toml_path(&line[1..line.len() - 1]);
            if parts.len() == 2
                && parts[0] == "models"
                && let Some(alias) = unquote_toml_key(&parts[1])
            {
                out.push(&alias);
            }
            section = Some(parts);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        let in_root = match section.as_deref() {
            None => true,
            Some(parts) => parts.is_empty(),
        };
        if key == "default_model" && in_root {
            if let Some(model) = parse_toml_string(value) {
                out.push(&model);
            }
            continue;
        }
        if key == "models" && value.starts_with('[') {
            if value.contains(']') {
                for item in parse_toml_string_list(value) {
                    out.push(&item);
                }
            } else {
                collecting = true;
                array_text.clear();
                array_text.push_str(value);
            }
        }
    }
}

/// 从 Aider 本地配置收集模型。
/// Collects models configured for Aider.
fn collect_aider_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut dirs = vec![home.to_path_buf()];
    if let Some(dir) = cwd {
        dirs.push(dir.to_path_buf());
    }
    for dir in &dirs {
        for name in [".aider.conf.yml", ".aider.conf.yaml"] {
            if let Some(text) = read_config_text(&dir.join(name), MODEL_CONFIG_MAX_BYTES) {
                for raw in text.lines() {
                    let line = raw.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let Some((key, value)) = line.split_once(':') else {
                        continue;
                    };
                    if !matches!(key.trim(), "model" | "weak-model" | "editor-model") {
                        continue;
                    }
                    let value = yaml_scalar(value);
                    if !value.is_empty() {
                        out.push(&value);
                    }
                }
            }
        }
        if let Some(text) = read_config_text(
            &dir.join(".aider.model.settings.yml"),
            MODEL_CONFIG_MAX_BYTES,
        ) {
            for raw in text.lines() {
                let Some(rest) = raw.trim_start().strip_prefix("- ") else {
                    continue;
                };
                let Some((key, value)) = rest.trim_start().split_once(':') else {
                    continue;
                };
                if key.trim() != "name" {
                    continue;
                }
                let value = yaml_scalar(value);
                if !value.is_empty() && value != "aider/extra_params" {
                    out.push(&value);
                }
            }
        }
        if let Some(value) = read_json_file(&dir.join(".aider.model.metadata.json"), false)
            && let Some(map) = value.as_object()
        {
            for key in map.keys() {
                out.push(key);
            }
        }
    }
}

/// 从 Cursor CLI 本地配置收集模型。
/// Collects models configured for Cursor CLI.
fn collect_cursor_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![home.join(".cursor/cli-config.json")];
    if let Some(dir) = cwd {
        paths.push(dir.join(".cursor/cli.json"));
        paths.push(dir.join(".cursor/cli-config.json"));
    }
    for path in paths {
        if let Some(value) = read_json_file(&path, false) {
            collect_model_fields(out, &value);
        }
    }
}

/// 递归地从 JSON 的 `model` / `models` 字段收集模型名。
/// Recursively collects model names from `model` / `models` JSON fields.
fn collect_model_fields(out: &mut ModelCollector, value: &serde_json::Value) {
    if let Some(model) = value.get("model") {
        match model {
            serde_json::Value::String(name) => out.push(name),
            serde_json::Value::Object(map) => {
                let name = map
                    .get("model")
                    .and_then(|v| v.as_str())
                    .or_else(|| map.get("id").and_then(|v| v.as_str()))
                    .or_else(|| map.get("name").and_then(|v| v.as_str()));
                if let Some(name) = name {
                    out.push(name);
                }
            }
            _ => {}
        }
    }
    if let Some(models) = value.get("models").and_then(|v| v.as_array()) {
        for item in models {
            match item {
                serde_json::Value::String(name) => out.push(name),
                _ => collect_model_fields(out, item),
            }
        }
    }
}

/// 从 GitHub Copilot CLI 本地配置收集模型。
/// Collects models configured for GitHub Copilot CLI.
fn collect_copilot_models(out: &mut ModelCollector, home: &Path) {
    for name in ["config.json", "config"] {
        if let Some(value) = read_json_file(&home.join(".copilot").join(name), false) {
            collect_model_fields(out, &value);
        }
    }
}

/// 从 Goose 本地配置收集模型。
/// Collects models configured for Goose.
fn collect_goose_models(out: &mut ModelCollector, home: &Path) {
    let dir = home.join(".config/goose");
    for name in ["config.yaml", "config.yml", "profiles.yaml", "profiles.yml"] {
        let Some(text) = read_config_text(&dir.join(name), MODEL_CONFIG_MAX_BYTES) else {
            continue;
        };
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim();
            if key == "GOOSE_MODEL" || (key.starts_with("GOOSE_") && key.ends_with("_MODEL")) {
                let value = yaml_scalar(value);
                if !value.is_empty() {
                    out.push(&value);
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir(dir.join("custom_providers")) {
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            let Some(value) = read_json_file(&path, false) else {
                continue;
            };
            if let Some(models) = value.get("models").and_then(|v| v.as_array()) {
                for item in models {
                    let name = item
                        .as_str()
                        .or_else(|| item.get("name").and_then(|v| v.as_str()));
                    if let Some(name) = name {
                        out.push(name);
                    }
                }
            }
        }
    }
}

/// 从 Crush 本地配置收集模型。
/// Collects models configured for Crush.
fn collect_crush_models(out: &mut ModelCollector, home: &Path, cwd: Option<&Path>) {
    let mut paths = vec![
        home.join(".config/crush/crush.jsonc"),
        home.join(".config/crush/crush.json"),
    ];
    if let Some(dir) = cwd {
        paths.push(dir.join(".crush.json"));
        paths.push(dir.join("crush.json"));
    }
    for path in paths {
        let jsonc = path.extension().and_then(|e| e.to_str()) == Some("jsonc");
        let Some(value) = read_json_file(&path, jsonc) else {
            continue;
        };
        if let Some(providers) = value.get("providers").and_then(|v| v.as_object()) {
            for (provider_id, provider) in providers {
                if let Some(model) = provider.get("model").and_then(|v| v.as_str()) {
                    out.push_qualified(provider_id, model);
                }
                if let Some(models) = provider.get("models").and_then(|v| v.as_array()) {
                    for item in models {
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .or_else(|| item.get("name").and_then(|v| v.as_str()))
                            .or_else(|| item.as_str());
                        if let Some(id) = id {
                            out.push_qualified(provider_id, id);
                        }
                    }
                }
            }
        }
        if let Some(models) = value.get("models").and_then(|v| v.as_object()) {
            for model in models.values() {
                match model {
                    serde_json::Value::String(name) => out.push(name),
                    serde_json::Value::Object(map) => {
                        let provider = map.get("provider").and_then(|v| v.as_str()).unwrap_or("");
                        let Some(name) = map.get("model").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        if provider.is_empty() {
                            out.push(name);
                        } else {
                            out.push_qualified(provider, name);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// 从 Amp 本地配置收集模型。
/// Collects models configured for Amp.
fn collect_amp_models(out: &mut ModelCollector, home: &Path) {
    for name in ["settings.json", "settings.jsonc"] {
        let path = home.join(".config/amp").join(name);
        let jsonc = path.extension().and_then(|e| e.to_str()) == Some("jsonc");
        let Some(value) = read_json_file(&path, jsonc) else {
            continue;
        };
        if let Some(map) = value.as_object() {
            for (key, item) in map {
                if (key == "model" || key.ends_with(".model"))
                    && item.is_string()
                    && let Some(model) = item.as_str()
                {
                    out.push(model);
                }
            }
        }
    }
}

/// 从 Continue 本地配置收集模型。
/// Collects models configured for Continue.
fn collect_continue_models(out: &mut ModelCollector, home: &Path) {
    let dir = home.join(".continue");
    for name in ["config.yaml", "config.yml"] {
        if let Some(text) = read_config_text(&dir.join(name), MODEL_CONFIG_MAX_BYTES) {
            collect_continue_yaml(out, &text);
        }
    }
    if let Some(value) = read_json_file(&dir.join("config.json"), false) {
        if let Some(models) = value.get("models").and_then(|v| v.as_array()) {
            for item in models {
                continue_model_from_parts(
                    out,
                    item.get("provider").and_then(|v| v.as_str()),
                    item.get("model").and_then(|v| v.as_str()),
                    item.get("uses").and_then(|v| v.as_str()),
                );
            }
        }
        for key in ["tabAutocompleteModel", "embeddingsProvider", "reranker"] {
            if let Some(item) = value.get(key) {
                let Some(model) = item.get("model").and_then(|v| v.as_str()) else {
                    continue;
                };
                let provider = item.get("provider").and_then(|v| v.as_str());
                continue_model_from_parts(out, provider, Some(model), None);
            }
        }
    }
}

/// 根据 provider / model / uses 组合记录一个 Continue 模型。
/// Records a Continue model from its provider / model / uses parts.
fn continue_model_from_parts(
    out: &mut ModelCollector,
    provider: Option<&str>,
    model: Option<&str>,
    uses: Option<&str>,
) {
    if let Some(uses) = uses.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(uses);
    }
    let Some(model) = model
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "AUTODETECT")
    else {
        return;
    };
    match provider.map(str::trim).filter(|s| !s.is_empty()) {
        Some(provider) => out.push_qualified(provider, model),
        None => out.push(model),
    }
}

#[derive(Default)]
struct ContinueItem {
    provider: Option<String>,
    model: Option<String>,
    uses: Option<String>,
}

/// 把一行 `key: value` 写入正在解析的 Continue 条目。
/// Applies one `key: value` line to the Continue item being parsed.
fn apply_continue_field(item: &mut ContinueItem, content: &str) {
    let Some((key, value)) = content.split_once(':') else {
        return;
    };
    let value = yaml_scalar(value);
    if value.is_empty() {
        return;
    }
    match key.trim() {
        "provider" => item.provider = Some(value),
        "model" => item.model = Some(value),
        "uses" => item.uses = Some(value),
        _ => {}
    }
}

/// 结束当前 Continue 条目并收集其模型。
/// Flushes the current Continue item into the model collector.
fn flush_continue_item(out: &mut ModelCollector, item: &mut Option<ContinueItem>) {
    if let Some(done) = item.take() {
        continue_model_from_parts(
            out,
            done.provider.as_deref(),
            done.model.as_deref(),
            done.uses.as_deref(),
        );
    }
}

/// 解析 Continue 的 YAML 配置文本以收集模型。
/// Parses models from a Continue YAML config text.
fn collect_continue_yaml(out: &mut ModelCollector, text: &str) {
    let mut in_models = false;
    let mut item: Option<ContinueItem> = None;
    let mut item_indent = 0usize;
    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        let indent = line.chars().count() - trimmed.chars().count();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !in_models {
            if indent == 0 && trimmed.starts_with("models:") {
                in_models = true;
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- ") {
            if item.is_none() || indent <= item_indent {
                flush_continue_item(out, &mut item);
                item_indent = indent;
                item = Some(ContinueItem::default());
                if let Some(current) = item.as_mut() {
                    apply_continue_field(current, rest.trim());
                }
            }
            continue;
        }
        if trimmed == "-" {
            if item.is_none() || indent <= item_indent {
                flush_continue_item(out, &mut item);
                item_indent = indent;
                item = Some(ContinueItem::default());
            }
            continue;
        }
        if item.is_none() {
            continue;
        }
        if indent <= item_indent {
            flush_continue_item(out, &mut item);
            in_models = false;
            continue;
        }
        if let Some(current) = item.as_mut() {
            apply_continue_field(current, trimmed);
        }
    }
    flush_continue_item(out, &mut item);
}

/// 去掉一行中的 TOML 注释（尊重引号内的 `#`）。
/// Strips a TOML line comment while respecting quoted `#`.
fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, c) in line.char_indices() {
        match quote {
            Some('"') => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quote = None;
                }
            }
            Some(_) => {
                if c == '\'' {
                    quote = None;
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                } else if c == '#' {
                    return &line[..index];
                }
            }
        }
    }
    line
}

/// 把 TOML section 路径（如 `a.b`）拆成多段。
/// Splits a TOML section path such as `a.b` into segments.
fn split_toml_path(section: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in section.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                current.push(c);
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                    current.push(c);
                } else if c == '.' {
                    parts.push(current.trim().to_string());
                    current.clear();
                } else {
                    current.push(c);
                }
            }
        }
    }
    parts.push(current.trim().to_string());
    parts
}

/// 去掉 TOML 键两侧的引号。
/// Unquotes a TOML key when quoted.
fn unquote_toml_key(key: &str) -> Option<String> {
    let key = key.trim();
    if let Some(inner) = key.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        return Some(inner.replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    if let Some(inner) = key.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Some(inner.to_string());
    }
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

/// 解析 TOML 字符串值（支持基本转义）。
/// Parses a TOML string value with basic escapes.
fn parse_toml_string(value: &str) -> Option<String> {
    let mut chars = value.trim().chars();
    match chars.next()? {
        '"' => {
            let mut out = String::new();
            let mut escaped = false;
            for c in chars {
                if escaped {
                    match c {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        other => {
                            out.push('\\');
                            out.push(other);
                        }
                    }
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    return Some(out);
                } else {
                    out.push(c);
                }
            }
            None
        }
        '\'' => {
            let rest = value.trim().trim_start_matches('\'');
            rest.find('\'').map(|pos| rest[..pos].to_string())
        }
        _ => None,
    }
}

/// 解析 TOML 字符串数组。
/// Parses a TOML array of strings.
fn parse_toml_string_list(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '"' && c != '\'' {
            continue;
        }
        let quote = c;
        let mut value = String::new();
        let mut escaped = false;
        let mut closed = false;
        for n in chars.by_ref() {
            if quote == '"' {
                if escaped {
                    value.push(match n {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                    escaped = false;
                } else if n == '\\' {
                    escaped = true;
                } else if n == '"' {
                    closed = true;
                    break;
                } else {
                    value.push(n);
                }
            } else if n == '\'' {
                closed = true;
                break;
            } else {
                value.push(n);
            }
        }
        if closed && !value.trim().is_empty() {
            out.push(value.trim().to_string());
        }
    }
    out
}

/// 解析 YAML 标量：去引号并根据引号类型还原转义。
/// Parses a YAML scalar: unquotes quoted forms and trims plain ones.
fn yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let first = trimmed.chars().next().unwrap_or('\0');
    if first == '"' || first == '\'' {
        let mut out = String::new();
        let mut escaped = false;
        for c in trimmed.chars().skip(1) {
            if first == '"' {
                if escaped {
                    out.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                } else {
                    out.push(c);
                }
            } else if c == '\'' {
                break;
            } else {
                out.push(c);
            }
        }
        return out.trim().to_string();
    }
    let mut end = trimmed.len();
    for (index, c) in trimmed.char_indices() {
        if c == '#' && index > 0 && trimmed.as_bytes()[index - 1] == b' ' {
            end = index;
            break;
        }
    }
    trimmed[..end]
        .trim()
        .trim_end_matches(',')
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证生成的会话 ID 形如 UUID v4。
    /// Checks that generated session ids look like UUID v4.
    #[test]
    fn session_ids_look_like_uuid_v4() {
        let id = new_session_id();
        assert_eq!(id.len(), 36);
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            vec![8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('4'));
        assert!(matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'));
        assert_ne!(id, new_session_id());
    }

    /// 验证默认状态不包含任何机器人。
    /// Checks that the default state has no bots.
    #[test]
    fn default_state_is_empty() {
        let file = default_state();
        assert_eq!(file.version, CONFIG_VERSION);
        assert!(file.bots.is_empty());
        assert_eq!(file.selected, 0);
    }

    /// 验证旧版自动注入的默认机器人被丢弃，而自定义机器人保留。
    /// Checks that legacy auto-injected defaults are dropped while customised bots survive.
    #[test]
    fn legacy_defaults_are_dropped_but_customized_bots_survive() {
        let legacy = BotsFile {
            version: 1,
            bots: Provider::ALL
                .iter()
                .map(|p| BotConfig::default_for(*p))
                .collect(),
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 2,
        };
        let migrated = normalize(legacy);
        assert!(migrated.bots.is_empty());
        assert_eq!(migrated.version, CONFIG_VERSION);
        assert_eq!(migrated.selected, 0);

        let mut customized = BotsFile {
            version: 1,
            bots: Provider::ALL
                .iter()
                .map(|p| BotConfig::default_for(*p))
                .collect(),
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        };
        customized.bots[0].name = "我的 Pi".to_string();
        let migrated = normalize(customized);
        assert_eq!(migrated.bots.len(), 1);
        assert_eq!(migrated.bots[0].name, "我的 Pi");
    }

    /// 验证当前版本的配置不会丢弃未修改的机器人。
    /// Checks that current-version configs keep even pristine bots.
    #[test]
    fn current_version_keeps_even_pristine_bots() {
        let file = BotsFile {
            version: CONFIG_VERSION,
            bots: vec![BotConfig::default_for(Provider::Dsh)],
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        };
        let normalized = normalize(file);
        assert_eq!(normalized.bots.len(), 1);
    }

    /// 验证思考记录保存 / 读取往返并保留全文。
    /// Checks that thinking logs round-trip and keep their full text.
    #[test]
    fn thinking_logs_round_trip_and_keep_full_text() {
        let dir = std::env::temp_dir().join(format!("isme-thinking-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let long = "思".repeat(5000);
        let mut file = ThinkingFile::default();
        file.bots.insert(
            "bot-1".to_string(),
            StoredThinkLog {
                entries: vec![
                    StoredThinkEntry {
                        id: None,
                        kind: "run".to_string(),
                        title: "第 1 次运行 · 10:00:00".to_string(),
                        text: String::new(),
                        status: String::new(),
                    },
                    StoredThinkEntry {
                        id: None,
                        kind: "thought".to_string(),
                        title: "思考".to_string(),
                        text: long.clone(),
                        status: String::new(),
                    },
                    StoredThinkEntry {
                        id: Some("tool-1".to_string()),
                        kind: "tool".to_string(),
                        title: "read_file".to_string(),
                        text: "src/main.rs".to_string(),
                        status: "done".to_string(),
                    },
                ],
                phase: "完成".to_string(),
                duration_ms: Some(1200),
            },
        );
        save_thinking(&dir, &file).unwrap();
        let loaded = load_thinking(&dir).unwrap();
        assert_eq!(loaded.bots["bot-1"].entries.len(), 3);
        assert_eq!(loaded.bots["bot-1"].entries[1].text.len(), long.len());
        assert_eq!(loaded.bots["bot-1"].duration_ms, Some(1200));
        let _ = fs::remove_dir_all(&dir);
    }

    /// 验证缺少 SSH 字段的旧配置默认按本地处理。
    /// Checks that legacy configs without SSH fields default to local.
    #[test]
    fn legacy_config_without_ssh_fields_defaults_to_local() {
        let raw = r#"{
            "version": 4,
            "bots": [{
                "provider": "pi", "name": "Pi", "avatar": "P", "avatar_color": 0,
                "command": "pi", "cwd": "~", "env": "", "extra_args": "", "model": "",
                "thinking": "", "permission_mode": "", "approve_project": false,
                "approval_policy": "", "tools_preset": "default", "tools_allow": "",
                "tools_deny": "", "system_prompt": "", "max_turns": "",
                "continue_session": false, "session_id": ""
            }],
            "selected": 0
        }"#;
        let file: BotsFile = serde_json::from_str(raw).unwrap();
        let normalized = normalize(file);
        assert_eq!(normalized.version, CONFIG_VERSION);
        assert!(!normalized.bots[0].is_remote());
        assert_eq!(normalized.bots[0].ssh_host, "");
        assert_eq!(normalized.bots[0].ssh_port, "");
        assert_eq!(normalized.bots[0].ssh_key, "");
        assert_eq!(normalized.bots[0].ssh_extra_args, "");
        // Session continuation fields were removed in v10; runs never carry history.
        let dumped = serde_json::to_string(&normalized).unwrap();
        assert!(!dumped.contains("continue_session"));
        assert!(!dumped.contains("session_id"));
    }

    /// 验证群聊名的唯一性与安全性校验。
    /// Checks group name uniqueness and safety validation.
    #[test]
    fn group_names_are_unique_and_safe() {
        let groups = vec![
            Group {
                id: "g1".to_string(),
                name: "研发组".to_string(),
                created_at: 1,
                memory_rounds: DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            },
            Group {
                id: "g2".to_string(),
                name: "Alpha".to_string(),
                created_at: 1,
                memory_rounds: DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            },
        ];
        assert_eq!(
            validate_group_name("  产品组  ", &groups).unwrap(),
            "产品组"
        );
        assert!(validate_group_name("研发组", &groups).is_err());
        assert!(validate_group_name("alpha", &groups).is_err());
        assert!(validate_group_name("", &groups).is_err());
        assert!(validate_group_name("../evil", &groups).is_err());
        assert!(validate_group_name("a/b", &groups).is_err());
        assert!(validate_group_name(".hidden", &groups).is_err());
        assert!(validate_group_name("bad:name", &groups).is_err());
    }

    /// 验证群聊记录的追加、读取与删除。
    /// Checks appending, reading and deleting group chat markdown files.
    #[test]
    fn group_chat_appends_and_deletes_markdown_file() {
        let dir = std::env::temp_dir().join(format!(
            "isme-chat-test-{}-{}",
            std::process::id(),
            new_session_id()
        ));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(
            read_group_chat(&dir, "项目组").unwrap(),
            (String::new(), false)
        );
        append_group_chat(&dir, "项目组", ME_ROLE_NAME, "第一批需求").unwrap();
        append_group_chat(&dir, "项目组", "Pi 助手", "已收到需求").unwrap();
        let text = fs::read_to_string(group_chat_path(&dir, "项目组").unwrap()).unwrap();
        assert!(text.starts_with("# 项目组\n"));
        assert!(text.contains(&format!(" · {ME_ROLE_NAME}\n第一批需求")));
        assert!(text.contains(" · Pi 助手\n已收到需求"));
        assert_eq!(read_group_chat(&dir, "项目组").unwrap(), (text, false));
        assert!(read_group_chat(&dir, "../evil").is_err());
        delete_group_chat(&dir, "项目组").unwrap();
        assert!(!group_chat_path(&dir, "项目组").unwrap().exists());
        assert_eq!(
            read_group_chat(&dir, "项目组").unwrap(),
            (String::new(), false)
        );
        delete_group_chat(&dir, "项目组").unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// 验证规范化保留纯群聊群聊且不生成伪机器人。
    /// Checks that normalization keeps a group chat without creating any pseudo-bot.
    #[test]
    fn normalize_keeps_group_chat_without_pseudo_bot() {
        let file = BotsFile {
            version: 5,
            bots: Vec::new(),
            groups: vec![Group {
                id: "g1".to_string(),
                name: "测试组".to_string(),
                created_at: 0,
                memory_rounds: DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            }],
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        };
        let fixed = normalize(file);
        assert_eq!(fixed.version, CONFIG_VERSION);
        assert_eq!(fixed.groups.len(), 1);
        assert!(fixed.bots.is_empty());
    }

    /// 验证每个支持模型的 CLI 都有内置模型目录。
    /// Checks that every model-capable CLI exposes a built-in model catalog.
    #[test]
    fn model_catalogs_cover_every_model_capable_cli() {
        for provider in Provider::ALL {
            let models = provider.models();
            assert_eq!(
                provider.supports_model(),
                !models.is_empty(),
                "{:?} model catalog presence must match supports_model",
                provider
            );
            for (index, model) in models.iter().enumerate() {
                assert!(!model.trim().is_empty());
                assert!(!model.chars().any(char::is_whitespace));
                assert!(
                    !models[..index].contains(model),
                    "{:?} duplicates model {model}",
                    provider
                );
            }
        }
        assert!(Provider::Dsh.models().is_empty());
    }

    /// 验证设置的保存 / 读取往返与缺失回退。
    /// Checks global settings round-trip and fallback.
    #[test]
    fn global_settings_round_trip_and_fallback() {
        let dir = std::env::temp_dir().join(format!(
            "isme-global-test-{}-{}",
            std::process::id(),
            new_session_id()
        ));
        let _ = fs::remove_dir_all(&dir);
        // Missing file yields defaults (default directory ~, empty global env).
        assert_eq!(load_global(&dir), GlobalFile::default());
        let mut file = GlobalFile {
            version: 0,
            default_cwd: "  ~/Work  ".to_string(),
            global_env: " FOO=1; BAR=2 ".to_string(),
            merge_lossless_prompt: "  保留全部细节  ".to_string(),
            merge_compact_prompt: " 压缩  ".to_string(),
            merge_lossless_skills: vec!["  s1 ".to_string(), "".to_string(), "s1".to_string()],
            merge_compact_skills: vec!["s2".to_string()],
            auto_cli_update_check: false,
            lean_context: true,
            max_request_input_tokens: 12_000,
            daily_budget_tokens: 100_000,
            internal_bot_id: "  bot-1  ".to_string(),
            dedupe_requests: true,
            input_price_per_million: 3.0,
            output_price_per_million: 15.0,
            daily_cost_budget: 12.5,
            hide_dock_icon: false,
        };
        save_global(&dir, &mut file).unwrap();
        let loaded = load_global(&dir);
        assert_eq!(loaded.version, GLOBAL_VERSION);
        assert_eq!(loaded.default_cwd, "~/Work");
        assert_eq!(loaded.global_env, "FOO=1; BAR=2");
        assert_eq!(loaded.merge_lossless_prompt, "保留全部细节");
        assert_eq!(loaded.merge_compact_prompt, "压缩");
        assert_eq!(loaded.merge_lossless_skills, vec!["s1".to_string()]);
        assert_eq!(loaded.merge_compact_skills, vec!["s2".to_string()]);
        assert!(!loaded.auto_cli_update_check);
        assert!(loaded.lean_context);
        assert_eq!(loaded.max_request_input_tokens, 12_000);
        assert_eq!(loaded.daily_budget_tokens, 100_000);
        assert_eq!(loaded.internal_bot_id, "bot-1");
        assert!(loaded.dedupe_requests);
        // Corrupt file falls back to defaults without crashing.
        fs::write(dir.join("global.json"), "{not json").unwrap();
        assert_eq!(load_global(&dir), GlobalFile::default());
        // Empty default directory is repaired to ~.
        assert_eq!(
            sanitize_global(GlobalFile {
                default_cwd: "   ".to_string(),
                ..GlobalFile::default()
            })
            .default_cwd,
            "~"
        );
        // New bots leave cwd empty so they follow 设置's default directory.
        assert!(BotConfig::default_for(Provider::Pi).cwd.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// 验证通知规则的校验与模板占位符展开。
    /// Checks notification rule validation and template placeholder rendering.
    #[test]
    fn notify_rules_validate_and_render_placeholders() {
        let a = BotConfig {
            name: "甲".to_string(),
            ..BotConfig::default_for(Provider::Pi)
        };
        let b = BotConfig {
            name: "乙".to_string(),
            ..BotConfig::default_for(Provider::Claude)
        };
        let c = BotConfig {
            name: "丙".to_string(),
            ..BotConfig::default_for(Provider::Goose)
        };
        let file = BotsFile {
            version: 6,
            bots: vec![a.clone(), b.clone(), c.clone()],
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: vec![
                NotifyRule {
                    id: String::new(),
                    from_bot_id: a.id.clone(),
                    to_bot_id: b.id.clone(),
                    to_me_id: String::new(),
                    template: "   ".to_string(),
                    enabled: true,
                    trigger_keyword: String::new(),
                    stop_keyword: "  通过  ".to_string(),
                },
                NotifyRule {
                    id: "r2".to_string(),
                    from_bot_id: a.id.clone(),
                    to_bot_id: b.id.clone(),
                    to_me_id: String::new(),
                    template: "重复".to_string(),
                    enabled: false,
                    trigger_keyword: String::new(),
                    stop_keyword: String::new(),
                },
                NotifyRule {
                    id: "r3".to_string(),
                    from_bot_id: a.id.clone(),
                    to_bot_id: a.id.clone(),
                    to_me_id: String::new(),
                    template: String::new(),
                    enabled: true,
                    trigger_keyword: String::new(),
                    stop_keyword: String::new(),
                },
                NotifyRule {
                    id: "r4".to_string(),
                    from_bot_id: a.id.clone(),
                    to_bot_id: "missing-bot".to_string(),
                    to_me_id: String::new(),
                    template: String::new(),
                    enabled: true,
                    trigger_keyword: String::new(),
                    stop_keyword: String::new(),
                },
                NotifyRule {
                    id: "r5".to_string(),
                    from_bot_id: b.id.clone(),
                    to_bot_id: a.id.clone(),
                    to_me_id: String::new(),
                    template: "请 {from} 查看：{result}（{detail}）".to_string(),
                    enabled: false,
                    trigger_keyword: String::new(),
                    stop_keyword: "通过|done".to_string(),
                },
            ],
            selected: 0,
        };
        let fixed = normalize(file);
        assert_eq!(fixed.version, CONFIG_VERSION);
        assert_eq!(fixed.notify_rules.len(), 2);
        assert_eq!(fixed.notify_rules[0].from_bot_id, a.id);
        assert_eq!(fixed.notify_rules[0].to_bot_id, b.id);
        assert!(!fixed.notify_rules[0].id.is_empty());
        assert_eq!(fixed.notify_rules[0].template, default_notify_template());
        assert!(fixed.notify_rules[0].enabled);
        assert_eq!(fixed.notify_rules[0].stop_keyword, "通过");
        assert_eq!(fixed.notify_rules[1].id, "r5");
        assert!(!fixed.notify_rules[1].enabled);
        assert_eq!(fixed.notify_rules[1].stop_keyword, "通过|done");
        let rendered = render_notify_message(
            &fixed.notify_rules[1].template,
            "乙",
            "甲",
            "做任务",
            "结果 {from}",
            "完成 · 1s",
        );
        assert_eq!(rendered, "请 乙 查看：结果 {from}（完成 · 1s）");
        let default_rendered = render_notify_message("", "甲", "乙", "任务A", "答案B", "完成");
        assert!(default_rendered.contains("甲 → 乙"));
        assert!(default_rendered.contains("任务A"));
        assert!(default_rendered.contains("答案B"));
        // v7 files may contain rules the retired "auto-disable on stop"
        // behaviour switched off; v8 restores those (only when a stop keyword
        // is set) while leaving plain disabled rules off.
        let v7 = BotsFile {
            version: 7,
            bots: vec![a.clone(), b.clone()],
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: vec![
                NotifyRule {
                    id: "stop".to_string(),
                    from_bot_id: a.id.clone(),
                    to_bot_id: b.id.clone(),
                    to_me_id: String::new(),
                    template: String::new(),
                    enabled: false,
                    trigger_keyword: String::new(),
                    stop_keyword: "通过".to_string(),
                },
                NotifyRule {
                    id: "off".to_string(),
                    from_bot_id: b.id.clone(),
                    to_bot_id: a.id.clone(),
                    to_me_id: String::new(),
                    template: String::new(),
                    enabled: false,
                    trigger_keyword: String::new(),
                    stop_keyword: String::new(),
                },
            ],
            selected: 0,
        };
        let repaired = normalize(v7);
        assert_eq!(repaired.version, CONFIG_VERSION);
        assert_eq!(repaired.notify_rules.len(), 2);
        assert_eq!(repaired.notify_rules[0].id, "stop");
        assert!(repaired.notify_rules[0].enabled);
        assert_eq!(repaired.notify_rules[1].id, "off");
        assert!(!repaired.notify_rules[1].enabled);
        let mut current = repaired.clone();
        current.notify_rules[0].enabled = false;
        assert!(!normalize(current).notify_rules[0].enabled);
    }

    /// 验证停止关键词匹配与否定词保护。
    /// Checks stop keyword matching with the negation guard.
    #[test]
    fn notify_stop_keywords_match_with_negation_guard() {
        assert_eq!(sanitize_notify_stop("  通过 | done  "), "通过 | done");
        assert_eq!(
            notify_stop_keywords("通过 | done｜失败\n通过"),
            vec!["通过".to_string(), "done".to_string(), "失败".to_string()]
        );
        assert!(notify_stop_keywords("  |  \n ").is_empty());
        assert_eq!(
            match_notify_stop("通过", "验收结论：通过").as_deref(),
            Some("通过")
        );
        assert!(match_notify_stop("通过", "验收结论：未通过").is_none());
        assert!(match_notify_stop("通过", "验收结论：不通过").is_none());
        assert!(match_notify_stop("通过", "验收结论：尚未通过").is_none());
        assert!(match_notify_stop("通过", "验收结论：无法通过").is_none());
        assert!(match_notify_stop("通过", "验收结论：没有通过").is_none());
        assert_eq!(
            match_notify_stop("通过", "先未通过，重试后通过").as_deref(),
            Some("通过")
        );
        assert_eq!(
            match_notify_stop("PASS|通过", "result: pass").as_deref(),
            Some("PASS")
        );
        assert_eq!(
            match_notify_stop("通过|验证失败", "验证失败：3 项").as_deref(),
            Some("验证失败")
        );
        assert!(match_notify_stop("", "通过").is_none());
        assert!(match_notify_stop("通过", "").is_none());
        let long = "x".repeat(NOTIFY_MAX_STOP_CHARS + 20);
        assert_eq!(
            sanitize_notify_stop(&long).chars().count(),
            NOTIFY_MAX_STOP_CHARS
        );
    }

    /// 验证触发条件关键词匹配与留空放行。
    /// Checks trigger keyword matching and pass-through when empty.
    #[test]
    fn notify_trigger_keywords_gate_delivery() {
        assert_eq!(sanitize_notify_trigger("  通过 | done  "), "通过 | done");
        assert_eq!(
            notify_trigger_keywords("通过 | done｜失败\n通过"),
            vec!["通过".to_string(), "done".to_string(), "失败".to_string()]
        );
        assert!(notify_trigger_keywords("  |  \n ").is_empty());
        assert!(notify_trigger_matches("", "任何结果"));
        assert!(notify_trigger_matches("  |  ", "任何结果"));
        assert_eq!(
            match_notify_trigger("通过 | done", "验收结论：通过").as_deref(),
            Some("通过")
        );
        assert_eq!(
            match_notify_trigger("通过 | done", "RESULT: DONE").as_deref(),
            Some("done")
        );
        assert!(match_notify_trigger("通过", "验收结论：未通过").is_none());
        assert!(match_notify_trigger("通过", "验收结论：无需通过").is_none());
        assert!(notify_trigger_matches(
            "通过 | done",
            "结果：未通过，重试后通过"
        ));
        assert!(!notify_trigger_matches("通过 | done", "结果：未通过"));
        assert!(!notify_trigger_matches("通过", ""));
        let long = "x".repeat(NOTIFY_MAX_STOP_CHARS + 20);
        assert_eq!(
            sanitize_notify_trigger(&long).chars().count(),
            NOTIFY_MAX_STOP_CHARS
        );
    }

    /// 验证能从本地 CLI 配置文件发现模型。
    /// Checks that models are discovered from local CLI config files.
    #[test]
    fn discovered_models_read_local_cli_configs() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let home =
            std::env::temp_dir().join(format!("isme-models-test-{}-{nanos}", std::process::id()));
        let cwd = home.join("project");
        fs::create_dir_all(home.join(".pi/agent")).unwrap();
        fs::create_dir_all(home.join(".qoder-cn")).unwrap();
        fs::create_dir_all(home.join(".config/opencode")).unwrap();
        fs::create_dir_all(home.join(".kimi")).unwrap();
        fs::create_dir_all(home.join(".gemini")).unwrap();
        fs::create_dir_all(home.join(".qwen")).unwrap();
        fs::create_dir_all(cwd.join(".codex")).unwrap();
        fs::write(
            home.join(".pi/agent/models.json"),
            r#"{"providers":{"freellmapi":{"models":[{"id":"auto"},{"id":"auto"},{"id":"fusion"}]},"local":{"models":[{"id":"qwen-local"}]}}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".pi/agent/settings.json"),
            r#"{"defaultProvider":"freellmapi","defaultModel":"auto"}"#,
        )
        .unwrap();
        fs::write(
            home.join(".qoder-cn/settings.json"),
            r#"{"providers":{"qoder-custom-abc":{"model":"auto","models":[{"model":"auto"}]}}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".config/opencode/opencode.json"),
            r#"{"model":"freellmapi/auto","provider":{"freellmapi":{"models":{"auto":{},"glm-5.3-flash":{}}}}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".kimi/config.toml"),
            "default_model = \"kimi-for-coding\"\n[models.kimi-for-coding]\nprovider = \"kimi\"\n[models.k3-max.overrides]\neffort = \"max\"\n[providers.old]\nmodels = [\"old-a\", \"old-b\"]\n",
        )
        .unwrap();
        fs::write(
            home.join(".gemini/settings.json"),
            r#"{"model":{"name":"gemini-2.5-pro"},"modelConfigs":{"customAliases":{"my-gemini":{"modelConfig":{"model":"gemini-3-flash"}}}}}"#,
        )
        .unwrap();
        fs::write(
            home.join(".qwen/settings.json"),
            r#"{"modelProviders":{"openai":[{"id":"qwen3.5-plus"}],"gateway":[{"id":"local-model"}]},"providers":{"gw2":{"models":[{"model":"m3"}]}}}"#,
        )
        .unwrap();
        fs::write(
            cwd.join(".codex/config.toml"),
            "model = \"gpt-5.6-luna\"\n[profiles.fast]\nmodel = \"gpt-5.4-mini\"\n[model_providers.custom]\nbase_url = \"http://localhost:1234\"\n",
        )
        .unwrap();

        let pi = configured_models_in(Provider::Pi, &home, Some(&cwd));
        assert!(pi.contains(&"freellmapi/auto".to_string()));
        assert!(pi.contains(&"freellmapi/fusion".to_string()));
        assert!(pi.contains(&"local/qwen-local".to_string()));
        assert_eq!(pi.iter().filter(|m| *m == "freellmapi/auto").count(), 1);
        let qoder = configured_models_in(Provider::Qoder, &home, None);
        assert_eq!(qoder, vec!["qoder-custom-abc/auto".to_string()]);
        let opencode = configured_models_in(Provider::OpenCode, &home, None);
        assert!(opencode.contains(&"freellmapi/glm-5.3-flash".to_string()));
        assert!(
            !opencode
                .iter()
                .any(|m| m.contains("auto/") || m == "freellmapi/auto/auto")
        );
        let kimi = configured_models_in(Provider::Kimi, &home, None);
        assert!(kimi.contains(&"kimi-for-coding".to_string()));
        assert!(kimi.contains(&"old-a".to_string()));
        assert!(!kimi.contains(&"k3-max".to_string()));
        let gemini = configured_models_in(Provider::Gemini, &home, None);
        assert!(gemini.contains(&"gemini-2.5-pro".to_string()));
        assert!(gemini.contains(&"my-gemini".to_string()));
        let qwen = configured_models_in(Provider::Qwen, &home, None);
        assert!(qwen.contains(&"qwen3.5-plus".to_string()));
        assert!(qwen.contains(&"gateway/local-model".to_string()));
        assert!(qwen.contains(&"gw2/m3".to_string()));
        let codex = configured_models_in(Provider::Codex, &home, Some(&cwd));
        assert!(codex.contains(&"gpt-5.6-luna".to_string()));
        assert!(codex.contains(&"gpt-5.4-mini".to_string()));
        assert!(!codex.iter().any(|m| m.contains("localhost")));
        assert!(configured_models_in(Provider::Dsh, &home, None).is_empty());
        let _ = fs::remove_dir_all(&home);
    }

    /// 验证机器人角色与 Skill 绑定的读写往返。
    /// Checks that bot role and skill bindings round-trip.
    #[test]
    fn bot_role_and_skill_bindings_round_trip() {
        assert_eq!(compose_persona_prompt("", ""), "");
        assert_eq!(
            compose_persona_prompt("  资深审查员 ", "  只报告严重问题  "),
            "你的角色：资深审查员\n\n只报告严重问题"
        );
        assert_eq!(compose_persona_prompt(" 开发 ", ""), "你的角色：开发");
        assert_eq!(compose_persona_prompt("", " 中文回答 "), "中文回答");

        // Legacy v8 bots.json without the new fields loads as no role and
        // "follow every globally enabled Skill".
        let legacy_raw = r#"{
            "version": 8,
            "selected": 0,
            "bots": [{
                "id": "b1", "provider": "pi", "name": "旧机器人", "avatar": "P",
                "avatar_color": 0, "command": "pi", "cwd": "", "env": "",
                "extra_args": "", "model": "", "thinking": "",
                "permission_mode": "", "approve_project": false,
                "approval_policy": "", "tools_preset": "default",
                "tools_allow": "", "tools_deny": "", "system_prompt": "",
                "max_turns": "", "continue_session": false, "session_id": ""
            }]
        }"#;
        let legacy: BotsFile = serde_json::from_str(legacy_raw).unwrap();
        let legacy = normalize(legacy);
        assert_eq!(legacy.bots[0].role, "");
        assert!(legacy.bots[0].skill_ids.is_none());

        let mut bot = BotConfig::default_for(Provider::Pi);
        bot.role = "  资深前端工程师  ".to_string();
        bot.skill_ids = Some(vec![
            " s1 ".to_string(),
            String::new(),
            "s2".to_string(),
            "s1".to_string(),
            "   ".to_string(),
        ]);
        let normalized = normalize(BotsFile {
            version: CONFIG_VERSION,
            bots: vec![bot],
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        });
        assert_eq!(normalized.bots[0].role, "资深前端工程师");
        assert_eq!(
            normalized.bots[0].skill_ids,
            Some(vec!["s1".to_string(), "s2".to_string()])
        );
        let serialized = serde_json::to_string(&normalized).unwrap();
        let parsed: BotsFile = serde_json::from_str(&serialized).unwrap();
        assert_eq!(parsed.bots[0], normalized.bots[0]);

        // Bound list is capped, and "None" stays omitted from JSON.
        let mut capped = BotConfig::default_for(Provider::Pi);
        capped.skill_ids = Some(
            (0..(BOT_MAX_BOUND_SKILLS + 10))
                .map(|n| format!("id-{n}"))
                .collect(),
        );
        let normalized = normalize(BotsFile {
            version: CONFIG_VERSION,
            bots: vec![capped],
            groups: Vec::new(),
            me_roles: Vec::new(),
            notify_rules: Vec::new(),
            selected: 0,
        });
        assert_eq!(
            normalized.bots[0].skill_ids.as_ref().map(Vec::len),
            Some(BOT_MAX_BOUND_SKILLS)
        );
        let mut unbound = BotConfig::default_for(Provider::Pi);
        unbound.skill_ids = None;
        assert!(
            !serde_json::to_string(&unbound)
                .unwrap()
                .contains("skill_ids")
        );
    }

    /// 校验展示自我配置的读写、清洗与默认值。
    /// Verifies 展示自我 config persistence, sanitisation and defaults.
    #[test]
    fn boss_file_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("isme-boss-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load_boss(&dir), BossFile::default());
        let mut bot = BotConfig::default_for(Provider::Claude);
        bot.name = "  展示自我  ".to_string();
        bot.command = "   ".to_string();
        bot.group_id = "g1".to_string();
        bot.skill_ids = Some(vec![" s1 ".to_string(), String::new(), "s1".to_string()]);
        let mut file = BossFile {
            version: 0,
            bot: Some(bot),
        };
        save_boss(&dir, &mut file).unwrap();
        let loaded = load_boss(&dir);
        assert_eq!(loaded.version, BOSS_VERSION);
        let bot = loaded.bot.unwrap();
        assert_eq!(bot.name, "展示自我");
        assert_eq!(bot.command, bot.provider.default_command());
        assert!(bot.group_id.is_empty());
        assert_eq!(bot.skill_ids, Some(vec!["s1".to_string()]));
        let _ = fs::remove_dir_all(&dir);
    }
}
