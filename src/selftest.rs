use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_channel::Receiver;

use crate::cli_update::{
    self, UpdateStatus, UpdateTarget, compare_versions, parse_check_output, parse_pip_versions,
    parse_version, update_command, version_source,
};
use crate::config::{self, BotConfig, Provider, StoredMessage};
use crate::group_context;
use crate::highlight::{self, Language, TokenKind};
use crate::memory;
use crate::project::{self, ChangeKind, DiffLineKind};
use crate::runner::{self, Cleaner, Invocation, RunEvent, Utf8Decoder};
use crate::skills::{self, TranscriptMessage};
use crate::stream::{
    Activity, ActivityKind, ActivityStatus, StreamDecoder, StreamFormat, StreamItem,
};
use crate::usage::{self, UsageScanner, parse_usage_line};
use crate::webhook;

struct Harness {
    root: PathBuf,
    failures: Vec<String>,
    checks: usize,
}

impl Harness {
    /// 记录一项布尔断言并打印 `ok` 或 `FAIL`。
    /// Records one boolean check and prints `ok` or `FAIL`.
    fn check(&mut self, condition: bool, label: &str) {
        self.checks += 1;
        if condition {
            println!("ok   {label}");
        } else {
            println!("FAIL {label}");
            self.failures.push(label.to_string());
        }
    }

    /// 断言两个值相等，不相等时打印实际值与期望值。
    /// Asserts that two values are equal, printing both when they differ.
    fn check_eq<T: PartialEq + std::fmt::Debug>(&mut self, actual: T, expected: T, label: &str) {
        self.checks += 1;
        if actual == expected {
            println!("ok   {label}");
        } else {
            println!("FAIL {label}\n     expected: {expected:?}\n     actual:   {actual:?}");
            self.failures.push(label.to_string());
        }
    }
}

/// 运行全部自检分组并返回进程退出码（0 表示全部通过）。
/// Runs every self-check group and returns the process exit code (0 on success).
pub fn run() -> i32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("isme-selftest-{}-{nanos}", std::process::id()));
    if let Err(err) = fs::create_dir_all(&root) {
        println!("FAIL 无法创建临时目录 {}：{err}", root.display());
        return 1;
    }

    let mut h = Harness {
        root: root.clone(),
        failures: Vec::new(),
        checks: 0,
    };

    println!("== config & helpers ==");
    test_config(&mut h);
    println!("== persistence & skills ==");
    test_persistence_and_skills(&mut h);
    println!("== validation & invocation ==");
    test_validation_and_invocation(&mut h);
    println!("== cleaner & decoder ==");
    test_cleaner();
    h.checks += 1;
    println!("ok   cleaner/utf8 unit checks");
    println!("== stream decoders ==");
    test_stream_decoders(&mut h);
    println!("== project scan & diff ==");
    test_project(&mut h);
    println!("== file content & highlighting ==");
    test_file_content_highlight(&mut h);
    println!("== manual workspace selection ==");
    test_workspace_override(&mut h);
    println!("== new workspace creation ==");
    test_workspace_creation(&mut h);
    println!("== 设置 (global defaults) ==");
    test_global_settings(&mut h);
    println!("== CLI 更新监控 ==");
    test_cli_updates(&mut h);
    println!("== 合并窗口与返回对话 ==");
    test_studio_window(&mut h);
    println!("== CLI token 消耗 ==");
    test_usage_tracking(&mut h);
    println!("== fake CLI runs ==");
    test_fake_runs(&mut h);
    println!("== remote SSH run ==");
    test_remote_run(&mut h);
    println!("== structured CLI runs ==");
    test_structured_runs(&mut h);
    println!("== groups & chat logs ==");
    test_groups(&mut h);
    println!("== memory warehouse ==");
    test_memory(&mut h);
    println!("== harness modules ==");
    test_harness_modules(&mut h);
    println!("== performance fast paths ==");
    test_perf_optimizations(&mut h);
    println!("== token-saving policies ==");
    test_token_saving(&mut h);
    println!("== reliability & experience ==");
    test_reliability_and_experience(&mut h);
    println!("== dawnlight colour-blind theme ==");
    test_dawnlight_theme(&mut h);
    println!("== starfield warp theme ==");
    test_starfield_warp_theme(&mut h);
    println!("== rainbow realm theme ==");
    test_rainbow_realm_theme(&mut h);
    println!("== robot group task dispatch ==");
    test_group_task_dispatch(&mut h);
    println!("== shared group context & unique names ==");
    test_group_context_and_names(&mut h);
    println!("== My Role identities & webhook forwarding ==");
    test_me_roles_and_forwarding(&mut h);
    println!("== click-to-open thinking panel ==");
    test_thinking_panel_toggle(&mut h);
    println!("== group transcript parsing ==");
    test_group_transcript_parsing(&mut h);
    println!("== Me name & webhook settings ==");
    test_me_role_name_and_webhook(&mut h);
    println!("== Me inbound webhook ==");
    test_me_inbound_webhook(&mut h);
    println!("== Me execution queue & w/r bot counts ==");
    test_me_execution_queue_and_bot_counts(&mut h);
    println!("== per-bot periodic group memory read ==");
    test_group_memory_periodic_read(&mut h);
    println!("== bot lifecycle & AGENTS.md refinement ==");
    test_bot_lifecycle_and_agents_md(&mut h);

    let _ = fs::remove_dir_all(&root);
    println!();
    if h.failures.is_empty() {
        println!("selftest passed: {} checks", h.checks);
        0
    } else {
        println!(
            "selftest failed: {} of {} checks",
            h.failures.len(),
            h.checks
        );
        for failure in &h.failures {
            println!("  - {failure}");
        }
        1
    }
}

/// 在目录中写入一个可执行的假 CLI 脚本并返回其路径。
/// Writes an executable fake CLI script into `dir` and returns its path.
fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, body).expect("write fake script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod fake script");
    path
}

/// 自检配置读取、迁移、规范化与校验。
/// Checks config reading, migration, normalization and validation.
fn test_config(h: &mut Harness) {
    let id = config::new_session_id();
    let id2 = config::new_session_id();
    h.check(
        id.len() == 36 && id != id2,
        "new_session_id length/uniqueness",
    );
    let parts: Vec<&str> = id.split('-').collect();
    h.check(
        parts.len() == 5
            && parts[2].starts_with('4')
            && matches!(parts[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'),
        "new_session_id looks like uuid v4",
    );

    let file = config::default_state();
    h.check_eq(file.bots.len(), 0, "default state has no bots");
    h.check_eq(
        file.version,
        config::CONFIG_VERSION,
        "default state uses current version",
    );
    h.check_eq(file.selected, 0, "default selected is 0");

    let pi_default = BotConfig::default_for(Provider::Pi);
    h.check(
        pi_default.role.is_empty() && pi_default.skill_ids.is_none(),
        "pi default has no role and follows global skill bindings",
    );
    h.check_eq(
        BotConfig::default_for(Provider::Qoder)
            .permission_mode
            .as_str(),
        "accept_edits",
        "qoder defaults to accept_edits",
    );
    h.check(
        BotConfig::default_for(Provider::Dsh).provider == Provider::Dsh,
        "default_for builds the requested provider",
    );

    // The settings dropdown never hardcodes a model catalog: models are
    // discovered dynamically from the CLI's own commands. Fake CLI scripts
    // verify both the dedicated list command and the `--help` fallback.
    let probe_dir = h.root.join("model-probe");
    fs::create_dir_all(&probe_dir).unwrap();
    let list_cli = write_executable(
        &probe_dir,
        "fake-list-cli",
        "#!/bin/sh\n\
         if [ \"$1\" = \"--list-models\" ]; then\n\
           printf 'MODEL  DESCRIPTION\\nanthropic/claude-sonnet-4-5  Sonnet\\nopenai/gpt-5.4  GPT\\n';\n\
         else\n\
           exit 1;\n\
         fi\n",
    );
    let help_cli = write_executable(
        &probe_dir,
        "fake-help-cli",
        "#!/bin/sh\n\
         printf '  --model <model>  Currently supported: (hy4std, hy4.1-flash, deepseek-v4-pro)\\n';\n",
    );
    let list_models = crate::cli_models::probe(Provider::Pi, list_cli.to_str().unwrap(), None);
    h.check_eq(
        list_models,
        vec![
            "anthropic/claude-sonnet-4-5".to_string(),
            "openai/gpt-5.4".to_string(),
        ],
        "dynamic model probe reads the CLI's --list-models output",
    );
    let help_models =
        crate::cli_models::probe(Provider::WorkBuddy, help_cli.to_str().unwrap(), None);
    h.check_eq(
        help_models,
        vec![
            "hy4std".to_string(),
            "hy4.1-flash".to_string(),
            "deepseek-v4-pro".to_string(),
        ],
        "dynamic model probe parses the CLI's --help supported list",
    );
    h.check(
        crate::cli_models::probe(Provider::Dsh, list_cli.to_str().unwrap(), None).is_empty(),
        "DSH exposes no models",
    );

    // Models configured in each CLI's own local files (custom providers,
    // locally hosted models, configured defaults) are discovered read-only.
    let models_home = h.root.join("models-home");
    let models_cwd = models_home.join("project");
    fs::create_dir_all(models_home.join(".pi/agent")).unwrap();
    fs::create_dir_all(models_home.join(".qoder-cn")).unwrap();
    fs::create_dir_all(models_home.join(".config/opencode")).unwrap();
    fs::create_dir_all(models_home.join(".kimi")).unwrap();
    fs::create_dir_all(models_home.join(".gemini")).unwrap();
    fs::create_dir_all(models_home.join(".qwen")).unwrap();
    fs::create_dir_all(models_cwd.join(".codex")).unwrap();
    fs::write(
        models_home.join(".pi/agent/models.json"),
        r#"{"providers":{"freellmapi":{"models":[{"id":"auto"},{"id":"auto"},{"id":"fusion"}]},"local":{"models":[{"id":"qwen-local"}]}}}"#,
    )
    .unwrap();
    fs::write(
        models_home.join(".pi/agent/settings.json"),
        r#"{"defaultProvider":"freellmapi","defaultModel":"auto"}"#,
    )
    .unwrap();
    fs::write(
        models_home.join(".qoder-cn/settings.json"),
        r#"{"providers":{"qoder-custom-abc":{"model":"auto","models":[{"model":"auto"}]}}}"#,
    )
    .unwrap();
    fs::write(
        models_home.join(".config/opencode/opencode.json"),
        r#"{"model":"freellmapi/auto","provider":{"freellmapi":{"models":{"auto":{},"glm-5.3-flash":{}}}}}"#,
    )
    .unwrap();
    fs::write(
        models_home.join(".kimi/config.toml"),
        "default_model = \"kimi-for-coding\"\n[models.kimi-for-coding]\nprovider = \"kimi\"\n[models.k3-max.overrides]\neffort = \"max\"\n[providers.old]\nmodels = [\"old-a\", \"old-b\"]\n",
    )
    .unwrap();
    fs::write(
        models_cwd.join(".codex/config.toml"),
        "model = \"gpt-5.6-luna\"\n[profiles.fast]\nmodel = \"gpt-5.4-mini\"\n[model_providers.custom]\nbase_url = \"http://localhost:1234\"\n",
    )
    .unwrap();
    fs::write(
        models_home.join(".gemini/settings.json"),
        r#"{"model":{"name":"gemini-2.5-pro"},"modelConfigs":{"customAliases":{"my-gemini":{"modelConfig":{"model":"gemini-3-flash"}}}}}"#,
    )
    .unwrap();
    fs::write(
        models_home.join(".qwen/settings.json"),
        r#"{"modelProviders":{"openai":[{"id":"qwen3.5-plus"}],"gateway":[{"id":"local-model"}]},"providers":{"gw2":{"models":[{"model":"m3"}]}}}"#,
    )
    .unwrap();

    let pi_models = config::configured_models_in(Provider::Pi, &models_home, None);
    h.check(
        pi_models.len() == 3
            && pi_models.contains(&"freellmapi/auto".to_string())
            && pi_models.contains(&"freellmapi/fusion".to_string())
            && pi_models.contains(&"local/qwen-local".to_string()),
        "pi local config models are discovered with provider prefixes",
    );
    let qoder_models = config::configured_models_in(Provider::Qoder, &models_home, None);
    let opencode_models = config::configured_models_in(Provider::OpenCode, &models_home, None);
    h.check(
        qoder_models == vec!["qoder-custom-abc/auto".to_string()]
            && opencode_models.contains(&"freellmapi/glm-5.3-flash".to_string())
            && opencode_models.contains(&"freellmapi/auto".to_string()),
        "qoder and opencode local config models are discovered",
    );
    let kimi_models = config::configured_models_in(Provider::Kimi, &models_home, None);
    let codex_models =
        config::configured_models_in(Provider::Codex, &models_home, Some(&models_cwd));
    h.check(
        kimi_models.contains(&"kimi-for-coding".to_string())
            && kimi_models.contains(&"old-a".to_string())
            && !kimi_models.contains(&"k3-max".to_string())
            && codex_models.contains(&"gpt-5.6-luna".to_string())
            && codex_models.contains(&"gpt-5.4-mini".to_string())
            && !codex_models.iter().any(|m| m.contains("localhost")),
        "kimi and codex TOML configs are parsed for models",
    );
    let gemini_models = config::configured_models_in(Provider::Gemini, &models_home, None);
    let qwen_models = config::configured_models_in(Provider::Qwen, &models_home, None);
    h.check(
        gemini_models.contains(&"gemini-2.5-pro".to_string())
            && gemini_models.contains(&"my-gemini".to_string())
            && gemini_models.contains(&"gemini-3-flash".to_string())
            && qwen_models.contains(&"qwen3.5-plus".to_string())
            && qwen_models.contains(&"gateway/local-model".to_string())
            && qwen_models.contains(&"gw2/m3".to_string()),
        "gemini and qwen configured models are discovered",
    );
    let per_provider_clean = Provider::ALL.iter().all(|p| {
        let models = config::configured_models_in(*p, &models_home, Some(&models_cwd));
        let unique: HashSet<&String> = models.iter().collect();
        unique.len() == models.len()
            && models
                .iter()
                .all(|m| !m.trim().is_empty() && !m.chars().any(char::is_whitespace))
    });
    h.check(
        per_provider_clean,
        "configured models are deduplicated and clean",
    );
    let missing_home = h.root.join("models-missing");
    let empty_without_config = Provider::ALL
        .iter()
        .all(|p| config::configured_models_in(*p, &missing_home, None).is_empty());
    h.check(
        empty_without_config
            && config::configured_models_in(Provider::Dsh, &models_home, None).is_empty(),
        "configured models stay empty without matching local config",
    );

    // normalize keeps user-created bots (any CLI mix, duplicates allowed) and repairs selected.
    let multi = config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![
            BotConfig {
                name: "测试机器人".to_string(),
                model: "sonnet".to_string(),
                ..BotConfig::default_for(Provider::Pi)
            },
            BotConfig {
                name: "第二个 Pi".to_string(),
                ..BotConfig::default_for(Provider::Pi)
            },
            BotConfig {
                name: "Qoder 机器人".to_string(),
                ..BotConfig::default_for(Provider::Qoder)
            },
        ],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 99,
    };
    let normalized = config::normalize(multi);
    h.check_eq(
        normalized.bots.len(),
        3,
        "normalize keeps all user-created bots",
    );
    h.check_eq(
        normalized.bots[0].name.as_str(),
        "测试机器人",
        "normalize keeps existing bot",
    );
    h.check_eq(
        normalized.bots[1].provider,
        Provider::Pi,
        "normalize allows two bots of the same CLI",
    );
    h.check_eq(
        normalized.bots[2].name.as_str(),
        "Qoder 机器人",
        "normalize preserves bot order",
    );
    h.check_eq(normalized.selected, 0, "normalize clamps selected");

    // normalize fills obviously missing basics without inventing bots.
    let sparse = config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![BotConfig {
            name: String::new(),
            avatar: String::new(),
            avatar_color: 99,
            command: String::new(),
            cwd: String::new(),
            tools_preset: String::new(),
            ..BotConfig::default_for(Provider::Pi)
        }],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    };
    let sparse = config::normalize(sparse);
    h.check_eq(sparse.bots.len(), 1, "normalize does not add bots");
    h.check_eq(
        sparse.bots[0].name.as_str(),
        Provider::Pi.default_name(),
        "normalize fills empty name",
    );
    h.check_eq(
        sparse.bots[0].avatar.as_str(),
        Provider::Pi.default_avatar(),
        "normalize fills empty avatar",
    );
    h.check_eq(
        sparse.bots[0].avatar_color,
        Provider::Pi.default_color(),
        "normalize repairs avatar color",
    );
    h.check_eq(
        sparse.bots[0].command.as_str(),
        Provider::Pi.default_command().as_str(),
        "normalize fills empty command",
    );
    h.check(
        sparse.bots[0].cwd.is_empty(),
        "normalize keeps empty cwd so the bot follows the global default directory",
    );
    h.check_eq(
        sparse.bots[0].tools_preset.as_str(),
        "default",
        "normalize fills empty tools preset",
    );
    let sparse_json = serde_json::to_string(&sparse).unwrap();
    h.check(
        !sparse_json.contains("continue_session") && !sparse_json.contains("session_id"),
        "normalized bots never persist session continuation fields",
    );

    // Per-bot role, prompt and Skill bindings survive normalization.
    let mut bound = BotConfig::default_for(Provider::Pi);
    bound.role = "  代码审查员 ".to_string();
    bound.skill_ids = Some(vec![
        "s1".to_string(),
        " s1 ".to_string(),
        String::new(),
        "s2".to_string(),
    ]);
    let normalized = config::normalize(config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![bound],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    });
    h.check_eq(
        normalized.bots[0].role.as_str(),
        "代码审查员",
        "normalize trims per-bot role",
    );
    h.check_eq(
        normalized.bots[0].skill_ids.clone(),
        Some(vec!["s1".to_string(), "s2".to_string()]),
        "normalize trims and dedupes bound skill ids",
    );
    h.check_eq(
        config::compose_persona_prompt("审查员", "只报严重问题"),
        "你的角色：审查员\n\n只报严重问题".to_string(),
        "role and system prompt combine into a persona block",
    );

    // Legacy v1 auto-injected defaults migrate to an empty list; customized bots survive.
    let legacy = config::BotsFile {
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
    let migrated = config::normalize(legacy);
    h.check_eq(
        migrated.bots.len(),
        0,
        "v1 untouched defaults migrate to empty list",
    );
    h.check_eq(
        migrated.version,
        config::CONFIG_VERSION,
        "v1 migration bumps version",
    );
    h.check_eq(
        migrated.selected,
        0,
        "v1 migration resets selected for empty list",
    );

    let mut legacy_custom = config::BotsFile {
        version: 1,
        bots: Provider::ALL
            .iter()
            .map(|p| BotConfig::default_for(*p))
            .collect(),
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 1,
    };
    legacy_custom.bots[0].name = "我的 Pi".to_string();
    legacy_custom.bots[2].model = "qwen".to_string();
    let migrated = config::normalize(legacy_custom);
    h.check_eq(
        migrated.bots.len(),
        2,
        "v1 customized bots survive migration",
    );
    h.check_eq(
        migrated.bots[0].name.as_str(),
        "我的 Pi",
        "v1 customized pi bot kept",
    );
    h.check_eq(
        migrated.bots[1].provider,
        Provider::Qoder,
        "v1 customized qoder bot kept",
    );
    h.check_eq(migrated.selected, 1, "v1 selected index stays in range");

    // Default names for newly created bots stay unique per provider.
    h.check_eq(
        config::unique_default_name(&[], Provider::Pi),
        Provider::Pi.default_name().to_string(),
        "unique name uses default when free",
    );
    let taken = vec![
        BotConfig {
            name: Provider::Pi.default_name().to_string(),
            ..BotConfig::default_for(Provider::Pi)
        },
        BotConfig {
            name: format!("{} 2", Provider::Pi.default_name()),
            ..BotConfig::default_for(Provider::Pi)
        },
    ];
    h.check_eq(
        config::unique_default_name(&taken, Provider::Pi),
        format!("{} 3", Provider::Pi.default_name()),
        "unique name skips taken names",
    );
    h.check_eq(
        config::unique_default_name(&taken, Provider::Dsh),
        Provider::Dsh.default_name().to_string(),
        "unique name is scoped per CLI",
    );

    // save / load roundtrip with permissions.
    let file = config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![
            BotConfig {
                name: "测试机器人".to_string(),
                model: "sonnet".to_string(),
                ..BotConfig::default_for(Provider::Pi)
            },
            BotConfig::default_for(Provider::Qoder),
        ],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 1,
    };
    let dir = h.root.join("config-a");
    h.check(config::save_to(&dir, &file).is_ok(), "save_to succeeds");
    let dir_mode = fs::metadata(&dir).map(|m| m.permissions().mode() & 0o777);
    h.check_eq(dir_mode.ok(), Some(0o700), "config dir mode 0700");
    let file_mode = fs::metadata(dir.join("bots.json")).map(|m| m.permissions().mode() & 0o777);
    h.check_eq(file_mode.ok(), Some(0o600), "bots.json mode 0600");
    let (loaded, warning) = config::load_or_migrate(&dir, None);
    h.check(warning.is_none(), "load_or_migrate has no warning");
    h.check_eq(loaded, file, "config roundtrip equality");

    // Invalid JSON must not be overwritten.
    let bad_dir = h.root.join("config-bad");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(bad_dir.join("bots.json"), "{ this is not json").unwrap();
    let (fallback, warning) = config::load_or_migrate(&bad_dir, None);
    h.check(warning.is_some(), "invalid config yields warning");
    h.check_eq(
        fallback.bots.len(),
        0,
        "invalid config falls back to empty list",
    );
    let untouched = fs::read_to_string(bad_dir.join("bots.json")).unwrap();
    h.check_eq(
        untouched.as_str(),
        "{ this is not json",
        "invalid config is not overwritten",
    );

    // Missing file is created on first load, with no pre-created bots.
    let fresh_dir = h.root.join("config-fresh");
    let (fresh, warning) = config::load_or_migrate(&fresh_dir, None);
    h.check(warning.is_none(), "fresh load_or_migrate no warning");
    h.check(
        fresh_dir.join("bots.json").is_file(),
        "fresh load_or_migrate writes bots.json",
    );
    h.check_eq(fresh.bots.len(), 0, "fresh defaults have no bots");
    let fresh_text = fs::read_to_string(fresh_dir.join("bots.json")).unwrap();
    let fresh_parsed: config::BotsFile = serde_json::from_str(&fresh_text).unwrap();
    h.check_eq(
        fresh_parsed.bots.len(),
        0,
        "fresh bots.json stores an empty bot list",
    );

    // Detection.
    let fake = write_executable(&h.root, "fake-pi-detect", "#!/bin/sh\nexit 0\n");
    let found = runner::detect(Provider::Pi, &fake.display().to_string());
    h.check(
        found.found && found.resolved.is_some(),
        "detect finds absolute executable",
    );
    let missing = runner::detect(Provider::Pi, "isme-missing-cli-xyz");
    h.check(
        !missing.found && missing.resolved.is_none(),
        "detect reports missing command",
    );
    h.check(
        missing.detail.contains("PATH"),
        "missing detail mentions PATH",
    );

    let expanded = config::expand_tilde("~/Projects");
    h.check(
        expanded
            .map(|path| path.ends_with("Projects") && path.is_absolute())
            .unwrap_or(false),
        "expand_tilde resolves ~/Projects",
    );
}

/// 自检历史 / 思考持久化，以及 Skill 导入、精炼与缓存同步。
/// Checks history / thinking persistence and skill import, distillation and cache sync.
fn test_persistence_and_skills(h: &mut Harness) {
    // ---- v2 -> v3: ids are kept, generated, or repaired ----
    let first = BotConfig {
        name: "旧机器人".to_string(),
        ..BotConfig::default_for(Provider::Pi)
    };
    let first_id = first.id.clone();
    let mut missing_id = BotConfig::default_for(Provider::Qoder);
    missing_id.id.clear();
    let upgraded = config::normalize(config::BotsFile {
        version: 2,
        bots: vec![first.clone(), missing_id],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    });
    h.check_eq(
        upgraded.version,
        config::CONFIG_VERSION,
        "v2 config upgrades to current version",
    );
    h.check_eq(upgraded.bots.len(), 2, "v2 config keeps pristine bots");
    h.check_eq(
        upgraded.bots[0].id.as_str(),
        first_id.as_str(),
        "v2 bot keeps its id",
    );
    h.check(
        !upgraded.bots[1].id.is_empty(),
        "v2 bot without id gets one generated",
    );
    h.check(
        upgraded.bots[0].id != upgraded.bots[1].id,
        "generated id never collides",
    );

    let v2_json = r#"{"version":2,"bots":[{"provider":"pi","name":"旧版 Pi","avatar":"P","avatar_color":0,"command":"pi","cwd":"~/Projects","env":"","extra_args":"","model":"","thinking":"","permission_mode":"","approve_project":false,"approval_policy":"","tools_preset":"default","tools_allow":"","tools_deny":"","system_prompt":"","max_turns":"","continue_session":false,"session_id":""}],"selected":0}"#;
    let parsed_v2: config::BotsFile =
        serde_json::from_str(v2_json).expect("v2 json without id parses");
    h.check_eq(
        parsed_v2.bots[0].id.as_str(),
        "",
        "v2 json defaults missing id to empty",
    );
    let parsed_v2 = config::normalize(parsed_v2);
    h.check(
        parsed_v2.bots[0].id.len() == 36,
        "v2 json bot receives a uuid-shaped id",
    );

    let dup_a = BotConfig::default_for(Provider::Pi);
    let mut dup_b = BotConfig::default_for(Provider::Dsh);
    dup_b.id = dup_a.id.clone();
    let mut empty_id = BotConfig::default_for(Provider::Qoder);
    empty_id.id.clear();
    let repaired = config::normalize(config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![dup_a.clone(), dup_b, empty_id],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    });
    h.check_eq(
        repaired.bots[0].id.as_str(),
        dup_a.id.as_str(),
        "normalize keeps the first duplicate id",
    );
    h.check(
        repaired.bots[1].id != dup_a.id && !repaired.bots[1].id.is_empty(),
        "normalize repairs duplicate ids",
    );
    h.check(
        repaired.bots[2].id.len() == 36,
        "normalize fills empty bot id",
    );
    h.check(
        repaired.bots[0].id != repaired.bots[1].id
            && repaired.bots[1].id != repaired.bots[2].id
            && repaired.bots[0].id != repaired.bots[2].id,
        "all repaired ids are distinct",
    );

    // ---- legacy light-agent directory migration ----
    let legacy_dir = h.root.join("legacy-light-agent");
    let new_dir = h.root.join("isme-config");
    let legacy_bot = BotConfig {
        name: "旧版机器人".to_string(),
        ..BotConfig::default_for(Provider::Pi)
    };
    let legacy_file = config::BotsFile {
        version: config::CONFIG_VERSION,
        bots: vec![legacy_bot],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    };
    config::save_to(&legacy_dir, &legacy_file).expect("save legacy config");
    let legacy_before = fs::read(legacy_dir.join("bots.json")).unwrap();
    let (migrated, warning) = config::load_or_migrate(&new_dir, Some(&legacy_dir));
    h.check(warning.is_none(), "legacy migration reports no warning");
    h.check_eq(
        migrated,
        legacy_file,
        "legacy config is copied into the new directory",
    );
    h.check(
        new_dir.join("bots.json").is_file(),
        "legacy migration writes the new bots.json",
    );
    h.check_eq(
        fs::read(legacy_dir.join("bots.json")).unwrap(),
        legacy_before,
        "legacy bots.json stays untouched",
    );

    let existing = config::default_state();
    config::save_to(&new_dir, &existing).unwrap();
    let (again, _) = config::load_or_migrate(&new_dir, Some(&legacy_dir));
    h.check(
        again.bots.is_empty(),
        "existing new config wins over legacy config",
    );

    let fresh_dir = h.root.join("isme-fresh");
    let (fresh, warning) = config::load_or_migrate(&fresh_dir, None);
    h.check(
        warning.is_none() && fresh.bots.is_empty(),
        "fresh install gets an empty bot list",
    );
    let fresh_text = fs::read_to_string(fresh_dir.join("bots.json")).unwrap();
    let fresh_parsed: config::BotsFile = serde_json::from_str(&fresh_text).unwrap();
    h.check_eq(
        fresh_parsed.version,
        config::CONFIG_VERSION,
        "fresh bots.json stores current version",
    );

    // ---- histories.json ----
    let history_dir = h.root.join("histories");
    let missing_histories = config::load_histories(&history_dir);
    h.check(
        missing_histories
            .map(|file| file.histories.is_empty())
            .unwrap_or(false),
        "missing histories.json yields an empty store",
    );
    let stored_user = StoredMessage {
        role: "user".to_string(),
        content: "帮我整理周报".to_string(),
        log: String::new(),
        status: "done".to_string(),
        detail: String::new(),
        truncated: false,
        log_truncated: false,
        timestamp: Some(1_800_000_000),
    };
    let stored_assistant = StoredMessage {
        role: "assistant".to_string(),
        content: "好的".to_string(),
        log: "warn".to_string(),
        status: "done".to_string(),
        detail: "完成 · 0.2s".to_string(),
        truncated: true,
        log_truncated: false,
        timestamp: Some(1_800_000_005),
    };
    let mut histories_file = config::HistoriesFile::default();
    histories_file.histories.insert(
        "bot-a".to_string(),
        vec![stored_user.clone(), stored_assistant.clone()],
    );
    config::save_histories(&history_dir, &histories_file).expect("save histories");
    h.check_eq(
        fs::metadata(history_dir.join("histories.json"))
            .map(|m| m.permissions().mode() & 0o777)
            .ok(),
        Some(0o600),
        "histories.json mode 0600",
    );
    let loaded_histories = config::load_histories(&history_dir).expect("load histories");
    h.check_eq(
        loaded_histories,
        histories_file,
        "histories roundtrip equality",
    );

    let bad_history_dir = h.root.join("histories-bad");
    fs::create_dir_all(&bad_history_dir).unwrap();
    fs::write(bad_history_dir.join("histories.json"), "not json").unwrap();
    h.check(
        config::load_histories(&bad_history_dir).is_err(),
        "invalid histories.json returns error",
    );
    let legacy_dir = h.root.join("histories-legacy");
    fs::create_dir_all(&legacy_dir).unwrap();
    fs::write(
        legacy_dir.join("histories.json"),
        r#"{"version":1,"histories":{"bot-a":[{"role":"user","content":"旧消息","log":"","status":"done","detail":"","truncated":false,"log_truncated":false}]}}"#,
    )
    .unwrap();
    let legacy = config::load_histories(&legacy_dir).expect("legacy histories");
    h.check(
        legacy.histories["bot-a"][0].timestamp.is_none(),
        "legacy histories without timestamp still load",
    );

    // ---- in-memory Message <-> StoredMessage mapping ----
    let running = crate::Message::assistant_running();
    let restored_running = crate::Message::from_stored(running.to_stored());
    h.check(
        restored_running.status == crate::RunStatus::Failed
            && restored_running.detail.contains("已中断"),
        "stored running message restores as interrupted",
    );
    let restored_user =
        crate::Message::from_stored(crate::Message::user("你好".to_string()).to_stored());
    h.check(
        restored_user.role == crate::Role::User
            && restored_user.content == "你好"
            && restored_user.status == crate::RunStatus::Done
            && restored_user.timestamp.is_some()
            && !restored_user.time_label().is_empty(),
        "user message roundtrips through storage with send time",
    );
    let mut finished = crate::Message::assistant_running();
    finished.status = crate::RunStatus::Done;
    finished.content = "最终回答".to_string();
    finished.detail = "完成 · 1.0s".to_string();
    finished.timestamp = Some(1_800_000_012);
    let restored_finished = crate::Message::from_stored(finished.to_stored());
    h.check(
        restored_finished.status == crate::RunStatus::Done
            && restored_finished.content == "最终回答"
            && restored_finished.detail == "完成 · 1.0s"
            && restored_finished.timestamp == Some(1_800_000_012)
            && restored_finished.time_label() == config::format_local_time(1_800_000_012),
        "finished assistant message roundtrips through storage with reply time",
    );

    // ---- distillation helpers ----
    let transcript = vec![
        TranscriptMessage {
            is_user: true,
            content: "帮我总结周报的写法\n并给出模板".to_string(),
        },
        TranscriptMessage {
            is_user: false,
            content: "可以按下面的步骤来：\n- 先列出本周完成的工作与数据\n- 再补充风险与下周计划\n1. 每周五下午整理".to_string(),
        },
    ];
    let draft = skills::local_distill("Pi 助手", Provider::Pi, &transcript);
    h.check(
        draft.name.starts_with("对话精炼"),
        "local_distill names the skill",
    );
    h.check(
        draft.content.contains("## 适用场景") && draft.content.contains("## 要点"),
        "local_distill builds markdown sections",
    );
    h.check(
        draft.content.contains("先列出本周完成的工作与数据")
            && draft.content.contains("再补充风险与下周计划"),
        "local_distill extracts assistant bullets",
    );
    h.check(
        draft.description.contains("Pi 助手"),
        "local_distill description mentions source bot",
    );

    let empty_draft = skills::local_distill("DSH 助手", Provider::Dsh, &[]);
    h.check(
        !empty_draft.name.is_empty() && empty_draft.content.contains("## 要点"),
        "local_distill tolerates empty conversations",
    );

    let mixed_transcript = vec![
        transcript[0].clone(),
        transcript[1].clone(),
        TranscriptMessage {
            is_user: true,
            content: "顺便问下明天天气怎么样".to_string(),
        },
        TranscriptMessage {
            is_user: false,
            content: "明天晴，气温 20 度。".to_string(),
        },
    ];
    let mixed_draft = skills::local_distill("Pi 助手", Provider::Pi, &mixed_transcript);
    h.check(
        mixed_draft.content.contains("先列出本周完成的工作与数据"),
        "local_distill keeps the direct reply to the opening request",
    );
    h.check(
        !mixed_draft.content.contains("天气") && !mixed_draft.content.contains("气温"),
        "local_distill drops turns unrelated to the opening request",
    );
    h.check(
        !mixed_draft.content.contains("原始对话摘录") && mixed_draft.content.contains("## 要点"),
        "local_distill output stays compact without transcript excerpts",
    );
    h.check(
        mixed_draft.content.chars().count() <= skills::DISTILL_MAX_CONTENT_CHARS
            && mixed_draft.name.chars().count() <= skills::DISTILL_MAX_NAME_CHARS
            && mixed_draft.description.chars().count() <= skills::DISTILL_MAX_DESC_CHARS,
        "local_distill respects compact limits",
    );

    let skill = skills::make_skill("Pi 助手", Provider::Pi, &transcript, draft.clone(), "cli");
    h.check(!skill.enabled, "new skills start disabled");
    h.check_eq(skill.message_count, 2, "skill records message count");
    h.check_eq(
        skill.refined_by.as_str(),
        "cli",
        "skill records refined_by cli",
    );
    h.check_eq(skill.provider, Provider::Pi, "skill records provider");
    h.check_eq(
        skill.source_bot.as_str(),
        "Pi 助手",
        "skill records source bot",
    );
    h.check(skill.id.len() == 36, "skill gets a uuid-shaped id");
    h.check(skill.created_at > 0, "skill records creation timestamp");

    let local_skill = skills::make_skill(
        "DSH 助手",
        Provider::Dsh,
        &transcript,
        skills::local_distill("DSH 助手", Provider::Dsh, &transcript),
        "other",
    );
    h.check_eq(
        local_skill.refined_by.as_str(),
        "local",
        "non-cli refined_by normalizes to local",
    );

    let mut dirty = skill.clone();
    dirty.name = format!("{}\0", "很长".repeat(40));
    dirty.content = "内容\0".to_string();
    dirty.description = "  ".to_string();
    dirty.source_bot = String::new();
    skills::sanitize_skill(&mut dirty);
    h.check(
        !dirty.name.contains('\0') && dirty.name.chars().count() <= 40,
        "sanitize strips NUL and clips long names",
    );
    h.check_eq(
        dirty.content.as_str(),
        "内容",
        "sanitize strips NUL from content",
    );
    h.check(
        !dirty.description.is_empty() && !dirty.source_bot.is_empty(),
        "sanitize fills empty fields",
    );

    // ---- skills.json ----
    let skills_dir = h.root.join("skills");
    let missing_skills = skills::load_skills(&skills_dir);
    h.check(
        missing_skills
            .map(|file| file.skills.is_empty())
            .unwrap_or(false),
        "missing skills.json yields an empty store",
    );
    let store = skills::SkillsFile {
        version: skills::SKILLS_VERSION,
        skills: vec![skill.clone(), local_skill.clone()],
    };
    skills::save_skills(&skills_dir, &store).expect("save skills");
    h.check_eq(
        fs::metadata(skills_dir.join("skills.json"))
            .map(|m| m.permissions().mode() & 0o777)
            .ok(),
        Some(0o600),
        "skills.json mode 0600",
    );
    let loaded_skills = skills::load_skills(&skills_dir).expect("load skills");
    h.check_eq(loaded_skills, store, "skills roundtrip equality");

    let bad_skills_dir = h.root.join("skills-bad");
    fs::create_dir_all(&bad_skills_dir).unwrap();
    fs::write(bad_skills_dir.join("skills.json"), "{ nope").unwrap();
    h.check(
        skills::load_skills(&bad_skills_dir).is_err(),
        "invalid skills.json returns error",
    );

    // ---- parse_skill_draft ----
    let fenced = "好的，结果如下：\n```json\n{\"name\":\"周报助手\",\"description\":\"总结周报\",\"content\":\"# 周报\\n- 列出进展\"}\n```\n希望有帮助";
    let parsed = skills::parse_skill_draft(fenced);
    h.check_eq(
        parsed.as_ref().map(|d| d.name.as_str()),
        Some("周报助手"),
        "parse_skill_draft reads fenced JSON",
    );
    h.check(
        parsed
            .as_ref()
            .map(|d| d.content.contains("# 周报") && d.content.contains("- 列出进展"))
            .unwrap_or(false),
        "parse_skill_draft decodes escaped JSON newlines",
    );
    h.check(
        skills::parse_skill_draft("not json at all").is_none(),
        "parse_skill_draft rejects plain text",
    );
    h.check(
        skills::parse_skill_draft("{\"name\":\"空\",\"description\":\"x\",\"content\":\"   \"}")
            .is_none(),
        "parse_skill_draft rejects empty content",
    );
    let fallback_draft = skills::parse_skill_draft("{\"content\":\"只有正文\"}");
    h.check_eq(
        fallback_draft.as_ref().map(|d| d.name.as_str()),
        Some("对话精炼精华"),
        "parse_skill_draft fills default name",
    );
    h.check(
        fallback_draft
            .as_ref()
            .map(|d| !d.description.is_empty())
            .unwrap_or(false),
        "parse_skill_draft fills default description",
    );
    let huge_draft = format!(
        "{{\"name\":\"{}\",\"description\":\"{}\",\"content\":\"{}\"}}",
        "名".repeat(50),
        "述".repeat(200),
        "文".repeat(3_000)
    );
    let clipped = skills::parse_skill_draft(&huge_draft).expect("clipped draft");
    h.check(
        clipped.name.chars().count() <= skills::DISTILL_MAX_NAME_CHARS
            && clipped.description.chars().count() <= skills::DISTILL_MAX_DESC_CHARS
            && clipped.content.chars().count() <= skills::DISTILL_MAX_CONTENT_CHARS,
        "parse_skill_draft clips fields to compact limits",
    );

    // ---- build_distill_prompt_budgeted ----
    let prompt = skills::build_distill_prompt_budgeted("Pi 助手", Provider::Pi, &transcript);
    h.check(
        prompt.contains("Pi 助手") && prompt.contains("Pi CLI"),
        "distill prompt names bot and CLI",
    );
    h.check(
        prompt.contains("[用户]") && prompt.contains("[助手]"),
        "distill prompt formats speakers",
    );
    h.check(
        prompt.contains("\"name\"") && prompt.contains("\"content\""),
        "distill prompt asks for JSON fields",
    );
    h.check(
        prompt.contains("共 2 条消息"),
        "distill prompt records message count",
    );
    h.check(
        prompt.contains("最开始") && prompt.contains("无关"),
        "distill prompt anchors the opening request and excludes off-topic content",
    );
    h.check(
        prompt.contains("token") && prompt.contains("600 字"),
        "distill prompt asks for compact token-frugal output",
    );

    let long_message = vec![TranscriptMessage {
        is_user: false,
        content: "长".repeat(7000),
    }];
    let long_prompt = skills::build_distill_prompt_budgeted("B", Provider::Qoder, &long_message);
    h.check(
        long_prompt.contains('…'),
        "distill prompt clips overly long messages",
    );

    // 8 × 3000 字不在预算裁剪阶段被截断（总长 24000），用于验证提示词格式化阶段的总长上限。
    let many_messages: Vec<TranscriptMessage> = (0..8)
        .map(|index| TranscriptMessage {
            is_user: index % 2 == 0,
            content: "字".repeat(3000),
        })
        .collect();
    let capped_prompt = skills::build_distill_prompt_budgeted("B", Provider::Pi, &many_messages);
    h.check(
        capped_prompt.contains("后续内容已省略"),
        "distill prompt caps total transcript length",
    );
    h.check(
        capped_prompt.chars().count() < 25_000,
        "capped distill prompt stays bounded",
    );

    // ---- instruction_block_for ----
    h.check(
        skills::instruction_block_for(&[], &[]).is_none(),
        "no skills yields no instruction block",
    );
    let mut enabled_skill = skill.clone();
    enabled_skill.enabled = true;
    enabled_skill.description = "启用描述".to_string();
    enabled_skill.content = "启用的内容-唯一标记".to_string();
    let mut disabled_skill = local_skill.clone();
    disabled_skill.enabled = false;
    disabled_skill.content = "禁用的内容-唯一标记".to_string();
    h.check(
        skills::instruction_block_for(
            std::slice::from_ref(&disabled_skill),
            std::slice::from_ref(&disabled_skill.id),
        )
        .is_none(),
        "disabled skills are not injected",
    );
    let selected_ids = vec![enabled_skill.id.clone(), disabled_skill.id.clone()];
    let block =
        skills::instruction_block_for(&[enabled_skill.clone(), disabled_skill], &selected_ids)
            .expect("instruction block");
    h.check(
        block.starts_with("# 已启用的 Skills"),
        "instruction block keeps a compact header",
    );
    h.check(
        block.contains("启用的内容-唯一标记") && block.contains("启用描述"),
        "enabled skill is injected",
    );
    h.check(
        !block.contains("禁用的内容-唯一标记"),
        "disabled skill stays out of the block",
    );

    // ---- format_date ----
    h.check_eq(
        skills::format_date(0).as_str(),
        "1970-01-01",
        "format_date epoch",
    );
    h.check_eq(
        skills::format_date(1_700_000_000).as_str(),
        "2023-11-14",
        "format_date known timestamp",
    );
}

/// 构造一个指向假 CLI 的测试机器人配置。
/// Builds a test bot configuration that points at the fake CLI program.
fn base_bot(provider: Provider, program: &Path, cwd: &Path, log: &Path, mode: &str) -> BotConfig {
    let mut bot = BotConfig::default_for(provider);
    bot.command = program.display().to_string();
    bot.cwd = cwd.display().to_string();
    bot.env = format!("FAKE_LOG={}; FAKE_MODE={mode}", log.display());
    bot
}

/// 自检各 CLI 的校验逻辑与调用参数构建。
/// Checks CLI validation and invocation building for every supported provider.
fn test_validation_and_invocation(h: &mut Harness) {
    // ---- split_args / parse_env ----
    h.check_eq(
        runner::split_args("a \"b c\" 'd e' f\\ g").ok(),
        Some(vec![
            "a".to_string(),
            "b c".to_string(),
            "d e".to_string(),
            "f g".to_string(),
        ]),
        "split_args handles quotes and escapes",
    );
    h.check(
        runner::split_args("a \"unclosed").is_err(),
        "split_args rejects unclosed quote",
    );
    h.check(
        runner::split_args("a \\").is_err(),
        "split_args rejects trailing escape",
    );
    h.check_eq(
        runner::parse_env("A=1; B = two words ;; C=").ok(),
        Some(vec![
            ("A".to_string(), "1".to_string()),
            ("B".to_string(), "two words".to_string()),
            ("C".to_string(), String::new()),
        ]),
        "parse_env trims and skips empty entries",
    );
    h.check(
        runner::parse_env("1BAD=x").is_err(),
        "parse_env rejects digit-leading key",
    );
    h.check(
        runner::parse_env("JUSTKEY").is_err(),
        "parse_env rejects missing =",
    );

    // ---- validation errors ----
    let dir = h.root.join("validate");
    fs::create_dir_all(&dir).unwrap();
    let fake = write_executable(&dir, "fake-generic", "#!/bin/sh\nexit 0\n");

    let bot = base_bot(Provider::Pi, &fake, &dir, &dir.join("unused.log"), "normal");
    h.check(
        runner::validate_bot(&bot).is_ok(),
        "default pi bot validates",
    );

    let mut bad = bot.clone();
    bad.cwd = dir.join("does-not-exist").display().to_string();
    h.check(runner::validate_bot(&bad).is_err(), "rejects missing cwd");

    let mut bad = bot.clone();
    bad.env = "1BAD=x".to_string();
    h.check(runner::validate_bot(&bad).is_err(), "rejects invalid env");

    let mut bad = bot.clone();
    bad.thinking = "ultra".to_string();
    h.check(
        runner::validate_bot(&bad).is_err(),
        "rejects unknown thinking level",
    );

    let mut bad = bot.clone();
    bad.permission_mode = "accept_edits".to_string();
    h.check(
        runner::validate_bot(&bad).is_err(),
        "pi rejects qoder permission mode",
    );

    let mut bad = bot.clone();
    bad.approval_policy = "never".to_string();
    h.check(
        runner::validate_bot(&bad).is_err(),
        "pi rejects approval policy",
    );

    let mut bad = bot.clone();
    bad.tools_preset = "weird".to_string();
    h.check(
        runner::validate_bot(&bad).is_err(),
        "rejects unknown tools preset",
    );

    let mut bad = bot.clone();
    bad.max_turns = "3".to_string();
    h.check(runner::validate_bot(&bad).is_err(), "pi rejects max_turns");

    let mut qoder = base_bot(
        Provider::Qoder,
        &fake,
        &dir,
        &dir.join("unused.log"),
        "normal",
    );
    qoder.max_turns = "0".to_string();
    h.check(
        runner::validate_bot(&qoder).is_err(),
        "qoder rejects max_turns 0",
    );
    qoder.max_turns = "1001".to_string();
    h.check(
        runner::validate_bot(&qoder).is_err(),
        "qoder rejects max_turns 1001",
    );
    qoder.max_turns = "abc".to_string();
    h.check(
        runner::validate_bot(&qoder).is_err(),
        "qoder rejects non-numeric max_turns",
    );
    qoder.max_turns.clear();
    h.check(
        runner::validate_bot(&qoder).is_ok(),
        "qoder validates without session settings",
    );

    let dsh = base_bot(
        Provider::Dsh,
        &fake,
        &dir,
        &dir.join("unused.log"),
        "normal",
    );
    h.check(
        runner::validate_bot(&dsh).is_ok(),
        "dsh validates without session settings",
    );

    // ---- build_invocation argument mapping ----
    let pi = {
        let mut b = base_bot(Provider::Pi, &fake, &dir, &dir.join("unused.log"), "normal");
        b.model = "sonnet".to_string();
        b.thinking = "high".to_string();
        b.system_prompt = "be nice".to_string();
        b.tools_preset = "custom".to_string();
        b.tools_allow = "read, bash".to_string();
        b.tools_deny = "write".to_string();
        b.approve_project = true;
        b.extra_args = "--foo \"bar baz\"".to_string();
        b
    };
    let inv = runner::build_invocation(&pi).expect("pi invocation");
    h.check_eq(
        inv.args,
        vec![
            "--no-session",
            "--model",
            "sonnet",
            "--thinking",
            "high",
            "--append-system-prompt",
            "be nice",
            "--tools",
            "read,bash",
            "--exclude-tools",
            "write",
            "--approve",
            "--foo",
            "bar baz",
            "--mode",
            "json",
            "-p",
            "--",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>(),
        "pi invocation args",
    );
    h.check(
        inv.prompt_arg && !inv.stdin_prompt,
        "pi uses prompt argument",
    );
    h.check(
        inv.stream == StreamFormat::Pi,
        "pi requests structured json stream",
    );

    let inv_plain = runner::build_invocation_plain(&pi).expect("pi plain invocation");
    h.check(
        inv_plain.stream == StreamFormat::Plain,
        "plain invocation reports Plain stream",
    );
    h.check(
        !inv_plain.args.iter().any(|a| a == "--mode"),
        "plain pi invocation omits --mode json",
    );
    h.check(
        inv_plain.args.windows(2).any(|w| w == ["-p", "--"]),
        "plain pi invocation keeps -p -- suffix",
    );

    let mut pi_no_tools = pi.clone();
    pi_no_tools.tools_preset = "no_tools".to_string();
    pi_no_tools.approve_project = false;
    pi_no_tools.extra_args.clear();
    let inv = runner::build_invocation(&pi_no_tools).expect("pi no-tools invocation");
    h.check(
        inv.args.contains(&"--no-session".to_string()),
        "pi always uses --no-session",
    );
    h.check(
        inv.args.contains(&"--no-tools".to_string()),
        "pi no_tools uses --no-tools",
    );
    h.check(
        !inv.args.contains(&"--session-id".to_string()),
        "pi never passes --session-id",
    );
    h.check(
        inv.args.contains(&"--mode".to_string()),
        "pi keeps --mode json",
    );

    let mut pi_read_only = pi.clone();
    pi_read_only.tools_preset = "read_only".to_string();
    let inv = runner::build_invocation(&pi_read_only).expect("pi read-only invocation");
    let idx = inv
        .args
        .iter()
        .position(|a| a == "--tools")
        .expect("--tools present");
    h.check_eq(
        inv.args[idx + 1].as_str(),
        "read,grep,find,ls",
        "pi read_only tool list",
    );

    let mut qoder = base_bot(
        Provider::Qoder,
        &fake,
        &dir,
        &dir.join("unused.log"),
        "normal",
    );
    qoder.permission_mode = "accept_edits".to_string();
    qoder.tools_preset = "no_tools".to_string();
    qoder.model = "qwen".to_string();
    qoder.thinking = "medium".to_string();
    qoder.system_prompt = "sys".to_string();
    qoder.max_turns = "5".to_string();
    let inv = runner::build_invocation(&qoder).expect("qoder invocation");
    h.check_eq(
        inv.args,
        vec![
            "--output-format",
            "stream-json",
            "--tools",
            "",
            "--model",
            "qwen",
            "--reasoning-effort",
            "medium",
            "--permission-mode",
            "accept_edits",
            "--append-system-prompt",
            "sys",
            "--max-turns",
            "5",
            "--no-session-persistence",
            "-p",
            "--",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>(),
        "qoder invocation args",
    );
    h.check(
        inv.prompt_arg && !inv.stdin_prompt,
        "qoder uses prompt argument",
    );
    h.check(
        inv.stream == StreamFormat::Qoder,
        "qoder requests structured stream-json",
    );

    let inv_plain = runner::build_invocation_plain(&qoder).expect("qoder plain invocation");
    h.check(
        !inv_plain.args.iter().any(|a| a == "--output-format"),
        "plain qoder invocation omits --output-format",
    );
    h.check(
        inv_plain.stream == StreamFormat::Plain,
        "plain qoder stream is Plain",
    );

    let mut qoder_read = qoder.clone();
    qoder_read.tools_preset = "read_only".to_string();
    qoder_read.max_turns.clear();
    let inv = runner::build_invocation(&qoder_read).expect("qoder read_only invocation");
    h.check_eq(
        &inv.args[..6],
        &[
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--tools".to_string(),
            "Read,Grep,Glob".to_string(),
            "--allowed-tools".to_string(),
            "Read,Grep,Glob".to_string(),
        ],
        "qoder read_only tools prefix",
    );
    h.check(
        inv.args.iter().any(|a| a == "--no-session-persistence"),
        "qoder always disables session persistence",
    );
    h.check(
        !inv.args.iter().any(|a| a == "--session-id"),
        "qoder never passes a session id",
    );

    let mut qoder_custom = qoder.clone();
    qoder_custom.tools_preset = "custom".to_string();
    qoder_custom.tools_allow = "Read,Grep".to_string();
    qoder_custom.tools_deny = "Bash(rm)".to_string();
    let inv = runner::build_invocation(&qoder_custom).expect("qoder custom invocation");
    h.check(
        inv.args
            .windows(2)
            .any(|w| w == ["--allowed-tools", "Read,Grep"]),
        "qoder custom allowed tools",
    );
    h.check(
        inv.args
            .windows(2)
            .any(|w| w == ["--disallowed-tools", "Bash(rm)"]),
        "qoder custom disallowed tools",
    );

    let mut wb = base_bot(
        Provider::WorkBuddy,
        &fake,
        &dir,
        &dir.join("unused.log"),
        "normal",
    );
    wb.permission_mode = "auto".to_string();
    wb.tools_preset = "no_tools".to_string();
    wb.model = "glm-4.6".to_string();
    wb.system_prompt = "sys".to_string();
    wb.max_turns = "4".to_string();
    let inv = runner::build_invocation(&wb).expect("workbuddy invocation");
    h.check_eq(
        inv.args,
        vec![
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--model",
            "glm-4.6",
            "--permission-mode",
            "auto",
            "--tools",
            "",
            "--append-system-prompt",
            "sys",
            "--max-turns",
            "4",
            "--no-session-persistence",
            "-p",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>(),
        "workbuddy invocation args",
    );
    h.check(
        inv.prompt_arg && !inv.stdin_prompt,
        "workbuddy uses prompt argument after -p",
    );
    h.check(
        inv.stream == StreamFormat::Qoder,
        "workbuddy requests structured stream-json",
    );
    h.check_eq(
        Provider::WorkBuddy.default_command().as_str(),
        "codebuddy",
        "workbuddy default command is codebuddy",
    );

    let mut wb_read = wb.clone();
    wb_read.tools_preset = "read_only".to_string();
    wb_read.max_turns.clear();
    let inv = runner::build_invocation(&wb_read).expect("workbuddy read_only invocation");
    h.check(
        inv.args
            .windows(2)
            .any(|w| w == ["--allowedTools", "Read,Grep,Glob"]),
        "workbuddy read_only allowed tools",
    );
    h.check(
        inv.args.iter().any(|a| a == "--no-session-persistence"),
        "workbuddy always disables session persistence",
    );
    h.check(
        !inv.args
            .iter()
            .any(|a| a == "--resume" || a == "--continue"),
        "workbuddy never resumes a session",
    );

    let mut wb_custom = wb.clone();
    wb_custom.tools_preset = "custom".to_string();
    wb_custom.tools_allow = "Read,Grep".to_string();
    wb_custom.tools_deny = "Bash(rm)".to_string();
    let inv = runner::build_invocation(&wb_custom).expect("workbuddy custom invocation");
    h.check(
        inv.args
            .windows(2)
            .any(|w| w == ["--allowedTools", "Read,Grep"]),
        "workbuddy custom allowed tools",
    );
    h.check(
        inv.args
            .windows(2)
            .any(|w| w == ["--disallowedTools", "Bash(rm)"]),
        "workbuddy custom disallowed tools",
    );

    let mut dsh = base_bot(
        Provider::Dsh,
        &fake,
        &dir,
        &dir.join("unused.log"),
        "normal",
    );
    dsh.permission_mode = "workspace-write".to_string();
    dsh.approval_policy = "never".to_string();
    dsh.extra_args = "--foo bar".to_string();
    let inv = runner::build_invocation(&dsh).expect("dsh invocation");
    h.check_eq(
        inv.args,
        vec![
            "--profile",
            "headless",
            "--json",
            "--permission-mode",
            "workspace-write",
            "--approval-policy",
            "never",
            "--foo",
            "bar",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>(),
        "dsh invocation args",
    );
    h.check(inv.stdin_prompt && !inv.prompt_arg, "dsh uses stdin prompt");
    h.check(
        inv.stream == StreamFormat::Dsh,
        "dsh requests structured json stream",
    );

    let inv_plain = runner::build_invocation_plain(&dsh).expect("dsh plain invocation");
    h.check(
        !inv_plain.args.iter().any(|a| a == "--json"),
        "plain dsh invocation omits --json",
    );
    h.check(
        inv_plain.stream == StreamFormat::Plain,
        "plain dsh stream is Plain",
    );

    let inv = runner::build_invocation(&dsh).expect("dsh stateless invocation");
    h.check(
        !inv.args.iter().any(|a| a == "--session-id"),
        "dsh never passes a session id",
    );

    // ---- SSH remote invocation ----
    let mut remote_pi = BotConfig::default_for(Provider::Pi);
    remote_pi.ssh_host = "deploy@example.com".to_string();
    remote_pi.ssh_port = "2222".to_string();
    remote_pi.ssh_key = "~/.ssh/id_ed25519".to_string();
    remote_pi.ssh_extra_args = "-4 -o Compression=yes".to_string();
    remote_pi.command = "pi".to_string();
    remote_pi.cwd = "~/work dir".to_string();
    remote_pi.env = "FOO=bar baz; NO_COLOR=1".to_string();
    h.check(
        runner::validate_bot(&remote_pi).is_ok(),
        "remote bot validates without local CLI or local cwd",
    );
    let inv = runner::build_invocation(&remote_pi).expect("remote pi invocation");
    h.check(
        inv.program.file_name().and_then(|n| n.to_str()) == Some("ssh"),
        "remote invocation wraps the system ssh client",
    );
    h.check(
        inv.args.iter().any(|a| a == "deploy@example.com"),
        "ssh args carry the remote target",
    );
    h.check(
        inv.args.windows(2).any(|w| w == ["-p", "2222"]),
        "ssh args carry the custom port",
    );
    h.check(
        inv.args.windows(2).any(|w| w == ["-4", "-o"]),
        "ssh extra args are appended before the target",
    );
    h.check(
        inv.args.iter().any(|a| a == "BatchMode=yes"),
        "ssh runs non-interactively with BatchMode",
    );
    let expected_key = config::expand_tilde("~/.ssh/id_ed25519").unwrap();
    h.check(
        inv.args
            .windows(2)
            .any(|w| w[0] == "-i" && Path::new(&w[1]) == expected_key.as_path()),
        "ssh key path is expanded and passed via -i",
    );
    let spec = inv.remote.as_ref().expect("remote spec present");
    h.check_eq(
        spec.argv.first().map(String::as_str),
        Some("pi"),
        "remote argv starts with the remote command",
    );
    h.check(
        spec.prompt_arg && !inv.prompt_arg,
        "remote prompt is embedded into the remote command",
    );
    h.check(
        inv.cwd != *"~/work dir",
        "local ssh process does not use the remote cwd",
    );
    let line = runner::remote_command_line(spec, Some("say hi"));
    h.check(
        line.starts_with("cd ~/'work dir' && env 'FOO=bar baz' NO_COLOR=1 pi "),
        "remote command changes directory, injects env and invokes the CLI",
    );
    h.check(
        line.ends_with("'say hi'"),
        "remote command appends the quoted prompt",
    );
    let quoted = runner::remote_command_line(spec, Some("it's ok"));
    h.check(
        quoted.contains("'it'\\''s ok'"),
        "remote command escapes single quotes in prompts",
    );

    let mut remote_claude = BotConfig::default_for(Provider::Claude);
    remote_claude.ssh_host = "build-box".to_string();
    remote_claude.command = "claude".to_string();
    remote_claude.cwd = "/srv/project".to_string();
    remote_claude.env.clear();
    let inv = runner::build_invocation(&remote_claude).expect("remote claude invocation");
    let spec = inv.remote.as_ref().expect("remote claude spec");
    h.check(
        !spec.prompt_arg && inv.stdin_prompt,
        "stdin-prompt CLI keeps stdin through ssh",
    );
    let line = runner::remote_command_line(spec, None);
    h.check(
        line.starts_with("cd /srv/project && env NO_COLOR=1 claude "),
        "remote stdin CLI gets default NO_COLOR and no prompt argument",
    );
    h.check(
        runner::detect_bot(&remote_claude).found,
        "remote bot detection reports ready",
    );

    let mut bad_remote = remote_pi.clone();
    bad_remote.ssh_host = "-oProxyCommand=evil".to_string();
    h.check(
        runner::validate_bot(&bad_remote).is_err(),
        "ssh host starting with dash is rejected",
    );
    bad_remote = remote_pi.clone();
    bad_remote.ssh_host = "host with space".to_string();
    h.check(
        runner::validate_bot(&bad_remote).is_err(),
        "ssh host with whitespace is rejected",
    );
    bad_remote = remote_pi.clone();
    bad_remote.ssh_port = "70000".to_string();
    h.check(
        runner::validate_bot(&bad_remote).is_err(),
        "ssh port out of range is rejected",
    );
    bad_remote = remote_pi.clone();
    bad_remote.cwd = "   ".to_string();
    h.check(
        runner::validate_bot(&bad_remote).is_err(),
        "remote cwd cannot be empty",
    );
}

/// 自检输出清理器对控制序列等内容的清理。
/// Checks the output cleaner against control sequences and similar noise.
fn test_cleaner() {
    let mut c = Cleaner::default();
    assert_eq!(c.clean("a\u{1b}[31mred\u{1b}[0m b"), "ared b");
    assert_eq!(c.clean("a\u{1b}]0;title\u{07}b"), "ab");
    assert_eq!(c.clean("a\tb"), "a  b");
    assert_eq!(c.clean("a\u{08}b"), "ab");

    // Split escape sequence and split CRLF.
    let mut c = Cleaner::default();
    let mut out = String::new();
    out.push_str(&c.clean("a\u{1b}[3"));
    out.push_str(&c.clean("1mred\u{1b}[0m"));
    assert_eq!(out, "ared");
    let mut c = Cleaner::default();
    let mut out = String::new();
    out.push_str(&c.clean("x\r"));
    out.push_str(&c.clean("\ny\r\nz"));
    assert_eq!(out, "x\ny\nz");

    let mut d = Utf8Decoder::default();
    let bytes = "你好".as_bytes();
    let mut out = String::new();
    out.push_str(&d.push(&bytes[..2]));
    out.push_str(&d.push(&bytes[2..]));
    assert_eq!(out, "你好");

    let mut d = Utf8Decoder::default();
    assert_eq!(d.push(&[0xFF, b'a']), "\u{FFFD}a");

    let mut d = Utf8Decoder::default();
    let partial = &bytes[..2];
    assert_eq!(d.push(partial), "");
    assert_eq!(d.finish(), "\u{FFFD}");
    assert_eq!(d.finish(), "");
}

struct Collected {
    stdout: String,
    thinking: String,
    phases: Vec<String>,
    activities: Vec<crate::stream::Activity>,
    rollbacks: Vec<(usize, usize)>,
    stderr: String,
    code: Option<i32>,
    signal: Option<i32>,
    cancelled: bool,
    stdout_truncated: bool,
    stderr_truncated: bool,
    finished: bool,
    finished_last: bool,
}

/// 从字符串末尾按字符边界截去指定字节数。
/// Drops the last `bytes` bytes from `text`, stopping at a char boundary.
fn truncate_bytes(text: &mut String, bytes: usize) {
    let mut cut = text.len().saturating_sub(bytes);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
}

/// 启动后台线程把异步运行事件转发到阻塞 `mpsc` 通道。
/// Forwards run events from the async channel to a blocking `mpsc` channel.
fn spawn_collector(rx: Receiver<RunEvent>) -> mpsc::Receiver<RunEvent> {
    let (tx, out) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(event) = rx.recv_blocking() {
            if tx.send(event).is_err() {
                break;
            }
        }
    });
    out
}

/// 收集一次运行直到结束（带超时）的全部事件。
/// Collects every event of one run until it finishes or times out.
fn collect_run(rx: mpsc::Receiver<RunEvent>, timeout: Duration) -> Collected {
    let deadline = Instant::now() + timeout;
    let mut result = Collected {
        stdout: String::new(),
        thinking: String::new(),
        phases: Vec::new(),
        activities: Vec::new(),
        rollbacks: Vec::new(),
        stderr: String::new(),
        code: None,
        signal: None,
        cancelled: false,
        stdout_truncated: false,
        stderr_truncated: false,
        finished: false,
        finished_last: true,
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining) {
            Ok(RunEvent::Stdout(text)) => {
                if result.finished {
                    result.finished_last = false;
                }
                result.stdout.push_str(&text);
            }
            Ok(RunEvent::Thinking(text)) => {
                if result.finished {
                    result.finished_last = false;
                }
                result.thinking.push_str(&text);
            }
            Ok(RunEvent::Rollback {
                text_bytes,
                thinking_bytes,
            }) => {
                if result.finished {
                    result.finished_last = false;
                }
                truncate_bytes(&mut result.stdout, text_bytes);
                truncate_bytes(&mut result.thinking, thinking_bytes);
                result.rollbacks.push((text_bytes, thinking_bytes));
            }
            Ok(RunEvent::Phase(phase)) => {
                if result.finished {
                    result.finished_last = false;
                }
                result.phases.push(phase);
            }
            Ok(RunEvent::Activity(activity)) => {
                if result.finished {
                    result.finished_last = false;
                }
                result.activities.push(activity);
            }
            Ok(RunEvent::Stderr(text)) => {
                if result.finished {
                    result.finished_last = false;
                }
                result.stderr.push_str(&text);
            }
            Ok(RunEvent::Usage(_)) => {}
            Ok(RunEvent::Finished {
                code,
                signal,
                cancelled,
                timed_out: _,
                stdout_truncated,
                stderr_truncated,
            }) => {
                result.code = code;
                result.signal = signal;
                result.cancelled = cancelled;
                result.stdout_truncated = stdout_truncated;
                result.stderr_truncated = stderr_truncated;
                result.finished = true;
            }
            Err(_) => break,
        }
    }
    result
}

/// 自检假 CLI 的端到端运行（成功、失败、取消、远程等）。
/// Checks end-to-end fake CLI runs (success, failure, cancel, remote and more).
fn test_fake_runs(h: &mut Harness) {
    let dir = h.root.join("fake-cli");
    fs::create_dir_all(&dir).unwrap();

    let pi_script = write_executable(
        &dir,
        "fake-pi",
        r#"#!/bin/sh
{
  echo "PROGRAM=pi"
  echo "NO_COLOR=${NO_COLOR:-}"
  for a in "$@"; do printf 'ARG=%s\n' "$a"; done
} > "$FAKE_LOG"
if [ "$FAKE_MODE" = "fail" ]; then
  echo "boom from pi" >&2
  exit 7
fi
if [ "$FAKE_MODE" = "big" ]; then
  i=0
  while [ $i -lt 6000 ]; do
    printf '0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789'
    i=$((i+1))
  done
  exit 0
fi
printf '你好，'
sleep 0.05
printf '世界\n'
printf '\033[31mred\033[0m done\n'
printf 'warn line\n' >&2
"#,
    );

    let qoder_script = write_executable(
        &dir,
        "fake-qoder",
        r#"#!/bin/sh
{
  echo "PROGRAM=qoder"
  echo "NO_COLOR=${NO_COLOR:-}"
  for a in "$@"; do printf 'ARG=%s\n' "$a"; done
} > "$FAKE_LOG"
echo "qoder answer"
"#,
    );

    let dsh_script = write_executable(
        &dir,
        "fake-dsh",
        r#"#!/bin/sh
task=$(cat)
{
  echo "PROGRAM=dsh"
  echo "NO_COLOR=${NO_COLOR:-}"
  for a in "$@"; do printf 'ARG=%s\n' "$a"; done
  printf 'STDIN=%s\n' "$task"
} > "$FAKE_LOG"
printf 'DSH got: %s\n' "$task"
"#,
    );

    // ---- Pi run: args, streaming, stderr, cleaning ----
    let log = dir.join("pi.log");
    let bot = base_bot(Provider::Pi, &pi_script, &dir, &log, "normal");
    let inv: Invocation = runner::build_invocation(&bot).expect("pi build");
    let (rx, _control) = runner::spawn_run(&inv, "总结一下").expect("pi spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.finished_last,
        "pi finished event is last",
    );
    h.check_eq(collected.code, Some(0), "pi exit code 0");
    h.check(!collected.cancelled, "pi not cancelled");
    h.check_eq(
        collected.stdout.as_str(),
        "你好，世界\nred done\n",
        "pi stdout decoded and cleaned",
    );
    h.check_eq(
        collected.stderr.as_str(),
        "warn line\n",
        "pi stderr captured",
    );
    let logged = fs::read_to_string(&log).unwrap_or_default();
    let lines: Vec<&str> = logged.lines().collect();
    h.check(lines.first() == Some(&"PROGRAM=pi"), "pi script ran");
    h.check(lines.contains(&"NO_COLOR=1"), "NO_COLOR injected");
    h.check(
        lines.contains(&"ARG=--no-session"),
        "pi stateless flag passed",
    );
    h.check(
        lines.windows(2).any(|w| w == ["ARG=--mode", "ARG=json"]),
        "pi --mode json requested for the structured stream",
    );
    h.check_eq(
        lines.last().copied(),
        Some("ARG=总结一下"),
        "pi prompt is final argument after --",
    );
    h.check(
        logged.contains("ARG=--\n") || lines.windows(2).any(|w| w == ["ARG=--", "ARG=总结一下"]),
        "pi prompt follows -- separator",
    );

    // ---- Pi failure ----
    let fail_log = dir.join("pi-fail.log");
    let fail_bot = base_bot(Provider::Pi, &pi_script, &dir, &fail_log, "fail");
    let inv = runner::build_invocation(&fail_bot).expect("pi fail build");
    let (rx, _control) = runner::spawn_run(&inv, "do it").expect("pi fail spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check_eq(collected.code, Some(7), "pi failure exit code preserved");
    h.check(
        collected.stderr.contains("boom from pi"),
        "pi failure stderr captured",
    );

    // ---- Pi large output is capped ----
    let big_log = dir.join("pi-big.log");
    let big_bot = base_bot(Provider::Pi, &pi_script, &dir, &big_log, "big");
    let inv = runner::build_invocation(&big_bot).expect("pi big build");
    let (rx, _control) = runner::spawn_run(&inv, "big").expect("pi big spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(15));
    h.check(
        collected.finished && collected.code == Some(0),
        "pi big run finished",
    );
    h.check(
        collected.stdout_truncated,
        "pi big stdout flagged as truncated",
    );
    h.check_eq(
        collected.stdout.len(),
        runner::STDOUT_CAP,
        "pi big stdout capped at STDOUT_CAP",
    );

    // ---- Qoder run ----
    let q_log = dir.join("qoder.log");
    let mut q_bot = base_bot(Provider::Qoder, &qoder_script, &dir, &q_log, "normal");
    q_bot.permission_mode = "accept_edits".to_string();
    let inv = runner::build_invocation(&q_bot).expect("qoder build");
    let (rx, _control) = runner::spawn_run(&inv, "qoder task").expect("qoder spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.code == Some(0),
        "qoder run finished",
    );
    h.check_eq(collected.stdout.as_str(), "qoder answer\n", "qoder stdout");
    let logged = fs::read_to_string(&q_log).unwrap_or_default();
    h.check(
        logged.contains("ARG=--output-format\nARG=stream-json"),
        "qoder stream-json output format requested",
    );
    h.check(
        logged.contains("ARG=--no-session-persistence"),
        "qoder omits persisted session",
    );
    h.check(
        logged.contains("ARG=--permission-mode\nARG=accept_edits"),
        "qoder permission mode passed",
    );
    h.check(
        logged.lines().last() == Some("ARG=qoder task"),
        "qoder prompt after --",
    );

    // ---- DSH run via stdin ----
    let d_log = dir.join("dsh.log");
    let mut d_bot = base_bot(Provider::Dsh, &dsh_script, &dir, &d_log, "normal");
    d_bot.permission_mode = "workspace-write".to_string();
    d_bot.approval_policy = "never".to_string();
    let inv = runner::build_invocation(&d_bot).expect("dsh build");
    let (rx, _control) = runner::spawn_run(&inv, "打印当前目录").expect("dsh spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.code == Some(0),
        "dsh run finished",
    );
    h.check_eq(
        collected.stdout.as_str(),
        "DSH got: 打印当前目录\n",
        "dsh echoed stdin prompt",
    );
    let logged = fs::read_to_string(&d_log).unwrap_or_default();
    h.check(logged.contains("PROGRAM=dsh"), "dsh script ran");
    h.check(
        logged.contains("ARG=--profile\nARG=headless"),
        "dsh headless profile passed",
    );
    h.check(logged.contains("ARG=--json"), "dsh --json stream requested");
    h.check(
        logged.contains("STDIN=打印当前目录"),
        "dsh received prompt on stdin",
    );
    h.check(logged.contains("NO_COLOR=1"), "dsh NO_COLOR injected");
    h.check(
        !logged.contains("STDIN=打印当前目录\n")
            || logged.lines().all(|l| !l.starts_with("ARG=打印当前目录")),
        "dsh prompt is not passed as an argument",
    );

    // ---- Cancellation ----
    let slow_script = write_executable(
        &dir,
        "fake-slow",
        r#"#!/bin/sh
trap 'echo stopping; exit 143' TERM
echo started
i=0
while [ $i -lt 600 ]; do
  sleep 0.1
  i=$((i+1))
done
echo never
"#,
    );
    let slow_log = dir.join("slow.log");
    let slow_bot = base_bot(Provider::Pi, &slow_script, &dir, &slow_log, "normal");
    let inv = runner::build_invocation(&slow_bot).expect("slow build");
    let (rx, control) = runner::spawn_run(&inv, "sleep").expect("slow spawn");
    let events = spawn_collector(rx);
    // Wait for the "started" line before requesting stop.
    let mut started = String::new();
    let start_deadline = Instant::now() + Duration::from_secs(5);
    let mut finished_after_start = false;
    while Instant::now() < start_deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(RunEvent::Stdout(text)) => {
                started.push_str(&text);
                if started.contains("started") {
                    break;
                }
            }
            Ok(RunEvent::Stderr(_)) => {}
            Ok(RunEvent::Finished { .. }) => {
                finished_after_start = true;
                break;
            }
            Ok(_) => {}
            Err(_) => continue,
        }
    }
    h.check(
        started.contains("started") && !finished_after_start,
        "slow CLI produced first output",
    );
    let stop_at = Instant::now();
    control.stop();
    let mut cancelled = None;
    let mut code = None;
    let mut signal = None;
    let stop_deadline = Instant::now() + Duration::from_secs(6);
    while Instant::now() < stop_deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(RunEvent::Stdout(_)) => {}
            Ok(RunEvent::Stderr(_)) => {}
            Ok(RunEvent::Finished {
                code: c,
                signal: s,
                cancelled: was_cancelled,
                ..
            }) => {
                cancelled = Some(was_cancelled);
                code = c;
                signal = s;
                break;
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let elapsed = stop_at.elapsed();
    let mut trailing_events = 0usize;
    while events.recv_timeout(Duration::from_millis(250)).is_ok() {
        trailing_events += 1;
    }
    h.check(cancelled == Some(true), "stop() marks run as cancelled");
    h.check(elapsed < Duration::from_secs(5), "stop() finishes promptly");
    h.check(trailing_events == 0, "no events after Finished");
    h.check(
        code.is_some() || signal.is_some(),
        "cancelled run reports exit code or signal",
    );

    // ---- missing executable ----
    let missing_inv = Invocation {
        program: dir.join("no-such-binary"),
        args: vec![],
        prompt_arg: true,
        stdin_prompt: false,
        cwd: dir.clone(),
        envs: vec![],
        stream: StreamFormat::Plain,
        remote: None,
        timeout_secs: 0,
    };
    h.check(
        runner::spawn_run(&missing_inv, "hi").is_err(),
        "spawn error reported for missing binary",
    );
}

struct Decoded {
    text: String,
    thinking: String,
    phases: Vec<String>,
    activities: Vec<Activity>,
    logs: String,
    rollbacks: Vec<(usize, usize)>,
}

/// 把输入分小块喂给流解码器，并把回滚合并进可见文本 / 思考。
/// Feeds `input` to `StreamDecoder` in small chunks and folds rollbacks into the visible text / thinking.
fn decode_chunked(format: StreamFormat, input: &str, chunk_chars: usize) -> Decoded {
    let mut decoder = StreamDecoder::new(format);
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    for window in chars.chunks(chunk_chars.max(1)) {
        let chunk: String = window.iter().collect();
        decoder.push(&chunk, &mut out);
    }
    decoder.finish(&mut out);
    let mut decoded = Decoded {
        text: String::new(),
        thinking: String::new(),
        phases: Vec::new(),
        activities: Vec::new(),
        logs: String::new(),
        rollbacks: Vec::new(),
    };
    for item in out {
        match item {
            StreamItem::Text(text) => decoded.text.push_str(&text),
            StreamItem::Thinking(text) => decoded.thinking.push_str(&text),
            StreamItem::Rollback {
                text_bytes,
                thinking_bytes,
            } => {
                truncate_bytes(&mut decoded.text, text_bytes);
                truncate_bytes(&mut decoded.thinking, thinking_bytes);
                decoded.rollbacks.push((text_bytes, thinking_bytes));
            }
            StreamItem::Phase(phase) => decoded.phases.push(phase),
            StreamItem::Activity(activity) => decoded.activities.push(activity),
            StreamItem::Log(text) => decoded.logs.push_str(&text),
        }
    }
    decoded
}

/// 自检各类结构化输出流的解码器。
/// Checks the stream decoders for each structured output format.
fn test_stream_decoders(h: &mut Harness) {
    // ---- Plain format and non-JSON fallback ----
    let plain = decode_chunked(StreamFormat::Plain, "abc\ndef", 2);
    h.check_eq(
        plain.text.as_str(),
        "abc\ndef",
        "Plain format passes text through",
    );
    h.check(
        plain.thinking.is_empty() && plain.activities.is_empty(),
        "Plain format emits no structured items",
    );

    let fallback = decode_chunked(StreamFormat::Pi, "你好，世界\n第二行\n", 3);
    h.check_eq(
        fallback.text.as_str(),
        "你好，世界\n第二行\n",
        "non-json stdout falls back to plain text",
    );
    h.check(
        fallback.thinking.is_empty() && fallback.phases.is_empty(),
        "plain fallback emits no structured items",
    );

    let mixed = decode_chunked(
        StreamFormat::Dsh,
        "hello\n{\"type\":\"text\",\"text\":\"x\"}\n",
        4,
    );
    h.check_eq(
        mixed.text.as_str(),
        "hello\n{\"type\":\"text\",\"text\":\"x\"}\n",
        "plain fallback is permanent even if a later line looks like JSON",
    );

    // ---- Pi full stream ----
    let pi_input = concat!(
        r#"{"type":"session","id":"s1"}"#,
        "\n",
        r#"{"type":"agent_start"}"#,
        "\n",
        r#"{"type":"turn_start"}"#,
        "\n",
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_start","contentIndex":0}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"先看"}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"目录"}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_start","contentIndex":1}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":1,"delta":"你好"}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":1,"delta":"！"}}"#,
        "\n",
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"thinking","thinking":"先看目录"},{"type":"text","text":"你好！"}],"stopReason":"stop"}}"#,
        "\n",
        r#"{"type":"tool_execution_start","toolCallId":"c1","toolName":"read","args":{"path":"src/main.rs"}}"#,
        "\n",
        r#"{"type":"tool_execution_end","toolCallId":"c1","toolName":"read","result":{"content":[{"type":"text","text":"fn main() {}"}]},"isError":false,"durationMs":1200}"#,
        "\n",
        r#"{"type":"tool_execution_start","toolCallId":"c2","toolName":"bash","args":{"command":"rm -rf /tmp/none"}}"#,
        "\n",
        r#"{"type":"tool_execution_end","toolCallId":"c2","toolName":"bash","result":{"content":[{"type":"text","text":"permission denied"}]},"isError":true,"durationMs":50}"#,
        "\n",
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"最终回答"}}"#,
        "\n",
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"最终回答"}],"stopReason":"stop"}}"#,
        "\n",
        r#"{"type":"agent_end","messages":[],"willRetry":false}"#,
        "\n",
        r#"{"type":"agent_settled","aborted":false}"#,
        "\n",
    );
    let pi = decode_chunked(StreamFormat::Pi, pi_input, 7);
    h.check_eq(
        pi.text.as_str(),
        "你好！最终回答",
        "pi decodes streamed text without duplicating message_end",
    );
    h.check_eq(
        pi.thinking.as_str(),
        "先看目录",
        "pi decodes thinking deltas",
    );
    h.check(pi.rollbacks.is_empty(), "pi clean run has no rollback");
    h.check_eq(
        pi.activities.len(),
        4,
        "pi emits start and end activity per tool",
    );
    h.check(
        pi.activities[0].id == "c1"
            && pi.activities[0].kind == ActivityKind::Tool
            && pi.activities[0].title == "工具 · read"
            && pi.activities[0].status == ActivityStatus::Running
            && pi.activities[0].detail.contains("src/main.rs"),
        "pi tool start activity carries name and args",
    );
    h.check(
        pi.activities[1].id == "c1"
            && pi.activities[1].title == "工具 · read"
            && pi.activities[1].status == ActivityStatus::Done
            && pi.activities[1].detail.contains("fn main()")
            && pi.activities[1].detail.contains("1.2s"),
        "pi tool end activity carries result summary and duration",
    );
    h.check(
        pi.activities[3].id == "c2"
            && pi.activities[3].status == ActivityStatus::Failed
            && pi.activities[3].detail.contains("permission denied"),
        "pi failed tool end is marked failed",
    );
    h.check(
        pi.phases.iter().any(|p| p == "调用工具 read…"),
        "pi tool phase label",
    );
    h.check(
        pi.phases.iter().any(|p| p == "思考中…"),
        "pi thinking phase label",
    );
    h.check(
        pi.phases.iter().any(|p| p == "已完成"),
        "pi settled phase label",
    );

    // ---- Pi failed attempt is retracted before the retry ----
    let pi_retry = concat!(
        r#"{"type":"agent_start"}"#,
        "\n",
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"旧思考"}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":1,"delta":"错的答案"}}"#,
        "\n",
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"thinking","thinking":"旧思考"},{"type":"text","text":"错的答案"}],"stopReason":"error","errorMessage":"overloaded"}}"#,
        "\n",
        r#"{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"delayMs":200,"errorMessage":"overloaded"}"#,
        "\n",
        r#"{"type":"message_start","message":{"role":"assistant","content":[]}}"#,
        "\n",
        r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"对的答案"}}"#,
        "\n",
        r#"{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"对的答案"}],"stopReason":"stop"}}"#,
        "\n",
        r#"{"type":"auto_retry_end","success":true,"attempt":1}"#,
        "\n",
        r#"{"type":"agent_settled","aborted":false}"#,
        "\n",
    );
    let retry = decode_chunked(StreamFormat::Pi, pi_retry, 5);
    h.check_eq(
        retry.text.as_str(),
        "对的答案",
        "pi failed attempt text is rolled back before retry",
    );
    h.check_eq(
        retry.thinking.as_str(),
        "",
        "pi failed attempt thinking is rolled back",
    );
    h.check_eq(
        retry.rollbacks,
        vec![(12, 9)],
        "pi rollback reports streamed attempt bytes",
    );
    h.check(
        retry.activities.iter().any(|a| {
            a.kind == ActivityKind::Error
                && a.title == "模型错误"
                && a.status == ActivityStatus::Failed
                && a.detail == "overloaded"
        }),
        "pi error message_end produces an error activity",
    );
    h.check(
        retry.activities.iter().any(|a| {
            a.kind == ActivityKind::Notice
                && a.title == "自动重试"
                && a.status == ActivityStatus::Running
                && a.detail.contains("1/3")
                && a.detail.contains("overloaded")
        }),
        "pi auto retry start notice",
    );
    h.check(
        retry.activities.iter().any(|a| {
            a.kind == ActivityKind::Notice
                && a.detail == "重试成功"
                && a.status == ActivityStatus::Done
        }),
        "pi auto retry success notice",
    );
    h.check(
        retry.logs.contains("模型错误：overloaded"),
        "pi error is logged for stderr diagnostics",
    );
    h.check(
        retry.phases.iter().any(|p| p == "等待自动重试…"),
        "pi retry phase label",
    );

    // ---- DSH stream ----
    let dsh_input = concat!(
        r#"{"type":"session","sessionId":"s-1","cwd":"/tmp/w"}"#,
        "\n",
        r#"{"type":"status","phase":"turn_start","turn":1}"#,
        "\n",
        r#"{"type":"status","phase":"step_start","turn":1,"step":1}"#,
        "\n",
        r#"{"type":"thinking","text":"分析需求"}"#,
        "\n",
        r#"{"type":"text","text":"先看代码"}"#,
        "\n",
        r#"{"type":"tool_call","callId":"c1","tool":"read","input":{"path":"a.rs"}}"#,
        "\n",
        r#"{"type":"tool_result","callId":"c1","status":"error","result":"","error":{"code":"EACCES","message":"denied"}}"#,
        "\n",
        r#"{"type":"status","phase":"step_end","turn":1,"step":1}"#,
        "\n",
        r#"{"type":"text","text":"完成修改"}"#,
        "\n",
        r#"{"type":"status","phase":"turn_end","turn":1,"reason":{"kind":"completed"}}"#,
        "\n",
        r#"{"type":"final","sessionId":"s-1","reason":{"kind":"completed"},"text":"先看代码\n完成修改"}"#,
        "\n",
    );
    let dsh = decode_chunked(StreamFormat::Dsh, dsh_input, 8);
    h.check_eq(
        dsh.text.as_str(),
        "先看代码\n完成修改",
        "dsh joins text blocks and final does not duplicate them",
    );
    h.check_eq(
        dsh.thinking.as_str(),
        "分析需求\n",
        "dsh thinking block gets a trailing newline",
    );
    h.check(dsh.rollbacks.is_empty(), "dsh emits only committed content");
    h.check_eq(
        dsh.activities.len(),
        2,
        "dsh tool call and result become activities",
    );
    h.check(
        dsh.activities[0].id == "c1"
            && dsh.activities[0].title == "工具 · read"
            && dsh.activities[0].status == ActivityStatus::Running
            && dsh.activities[0].detail.contains("a.rs"),
        "dsh tool_call activity",
    );
    h.check(
        dsh.activities[1].id == "c1"
            && dsh.activities[1].title == "工具 · read"
            && dsh.activities[1].status == ActivityStatus::Failed
            && dsh.activities[1].detail.contains("EACCES"),
        "dsh failed tool_result keeps tool name and error detail",
    );
    h.check(
        dsh.phases.iter().any(|p| p == "第 1 轮 · 开始"),
        "dsh turn start phase",
    );
    h.check(
        dsh.phases.iter().any(|p| p == "调用工具 read…"),
        "dsh tool phase",
    );
    h.check(
        dsh.phases.iter().any(|p| p == "回合完成"),
        "dsh turn end phase",
    );
    h.check(dsh.phases.iter().any(|p| p == "已完成"), "dsh final phase");

    let dsh_err = concat!(
        r#"{"type":"status","phase":"turn_end","turn":2,"reason":{"kind":"error","error":{"code":"E_RATE","message":"rate limited"}}}"#,
        "\n",
        r#"{"type":"final","sessionId":"s-1","reason":{"kind":"error","error":{"code":"E_RATE","message":"rate limited"}},"text":""}"#,
        "\n",
    );
    let de = decode_chunked(StreamFormat::Dsh, dsh_err, 5);
    h.check(
        de.activities.iter().any(|a| {
            a.kind == ActivityKind::Error
                && a.detail.contains("E_RATE")
                && a.detail.contains("rate limited")
        }),
        "dsh turn error activity carries code and message",
    );
    h.check(
        de.phases.iter().any(|p| p == "回合失败"),
        "dsh turn error phase",
    );
    h.check(
        !de.activities.iter().any(|a| a.id == "error-final"),
        "dsh error final does not duplicate the turn error",
    );

    // ---- Qoder stream-json ----
    let qoder_input = concat!(
        r#"{"type":"system","subtype":"init","model":"qwen3"}"#,
        "\n",
        r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
        "\n",
        r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"想一下"}}}"#,
        "\n",
        r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"你好"}}}"#,
        "\n",
        r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"世界"}}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"想一下"},{"type":"text","text":"你好世界"},{"type":"tool_use","id":"tu-1","name":"Read","input":{"file_path":"a.txt"}}]}}"#,
        "\n",
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu-1","content":"body text","is_error":false}]}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"最终结果"}]}}"#,
        "\n",
        r#"{"type":"result","subtype":"success","is_error":false,"result":"最终结果"}"#,
        "\n",
    );
    let qoder = decode_chunked(StreamFormat::Qoder, qoder_input, 6);
    h.check_eq(
        qoder.text.as_str(),
        "你好世界\n最终结果",
        "qoder merges streamed deltas with committed blocks",
    );
    h.check_eq(
        qoder.thinking.as_str(),
        "想一下",
        "qoder thinking delta is not duplicated by the envelope",
    );
    h.check(
        qoder.rollbacks.is_empty(),
        "qoder committed stream needs no rollback",
    );
    h.check_eq(
        qoder.activities.len(),
        2,
        "qoder tool use and result become activities",
    );
    h.check(
        qoder.activities[0].id == "tu-1"
            && qoder.activities[0].title == "工具 · Read"
            && qoder.activities[0].status == ActivityStatus::Running
            && qoder.activities[0].detail.contains("a.txt"),
        "qoder tool_use activity",
    );
    h.check(
        qoder.activities[1].id == "tu-1"
            && qoder.activities[1].title == "工具 · Read"
            && qoder.activities[1].status == ActivityStatus::Done
            && qoder.activities[1].detail == "body text",
        "qoder tool_result keeps the tool name by id",
    );
    h.check(
        qoder.phases.iter().any(|p| p == "会话已初始化 · qwen3"),
        "qoder init phase carries the model",
    );
    h.check(
        qoder.phases.iter().any(|p| p == "已完成"),
        "qoder result phase",
    );

    let qoder_rollback = concat!(
        r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"草稿"}}}"#,
        "\n",
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"定稿"}]}}"#,
        "\n",
    );
    let qr = decode_chunked(StreamFormat::Qoder, qoder_rollback, 3);
    h.check_eq(
        qr.text.as_str(),
        "定稿",
        "qoder mismatched envelope rolls back streamed deltas",
    );
    h.check_eq(
        qr.rollbacks,
        vec![(6, 0)],
        "qoder rollback reports streamed text bytes",
    );

    let orphan = decode_chunked(
        StreamFormat::Qoder,
        r#"{"type":"tool_result","is_error":true,"content":"boom"}"#,
        100,
    );
    h.check(
        orphan.activities.len() == 1
            && orphan.activities[0].id == "result-1"
            && orphan.activities[0].status == ActivityStatus::Failed
            && orphan.activities[0].detail == "boom",
        "qoder orphan tool_result is kept as its own entry",
    );

    // ---- Overlong JSONL line is skipped with a diagnostic note ----
    let huge = format!(
        "{{\"type\":\"text\",\"text\":\"{}\"}}\n{{\"type\":\"text\",\"text\":\"恢复\"}}\n",
        "a".repeat(crate::stream::MAX_LINE_BYTES + 16)
    );
    let over = decode_chunked(StreamFormat::Dsh, &huge, 8192);
    h.check_eq(
        over.text.as_str(),
        "恢复",
        "overlong json line is skipped and the stream recovers",
    );
    h.check(
        over.logs.contains("跳过超长的输出行"),
        "overlong line emits a diagnostic note",
    );
}

/// 自检项目扫描、diff、基线捕获与刷新。
/// Checks project scanning, diffing, baseline capture and refresh.
fn test_project(h: &mut Harness) {
    let root = h.root.join("workspace");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("empty_dir")).unwrap();
    fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    println!(\"hi\");\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
    )
    .unwrap();
    fs::write(root.join("docs/readme.md"), "hello\n").unwrap();
    fs::write(root.join("old.txt"), "line1\nline2\nline3\n").unwrap();
    fs::write(root.join("node_modules/pkg/index.js"), "ignored\n").unwrap();
    fs::write(root.join(".git/config"), "ignored\n").unwrap();
    fs::write(root.join(".DS_Store"), "x").unwrap();
    fs::write(root.join(".env"), "SECRET=abc\n").unwrap();
    fs::write(root.join("data.bin"), [0u8, 1, 2, 3]).unwrap();

    let cap = project::capture(&root);
    h.check(cap.error.is_none(), "capture reads the workspace");
    let paths: Vec<&str> = cap.tree.iter().map(|node| node.path.as_str()).collect();
    h.check(
        !paths
            .iter()
            .any(|p| p.starts_with("node_modules") || p.starts_with(".git")),
        "scan skips ignored directories",
    );
    h.check(
        !paths.iter().any(|p| p.ends_with(".DS_Store")),
        "scan skips ignored files",
    );
    h.check(
        paths.contains(&"src/main.rs") && paths.contains(&"empty_dir"),
        "scan keeps files and empty directories",
    );
    h.check_eq(
        cap.tree.first().map(|node| node.path.as_str()),
        Some("docs"),
        "tree lists directories first, sorted",
    );
    let src_ix = cap.tree.iter().position(|node| node.path == "src").unwrap();
    let lib_ix = cap
        .tree
        .iter()
        .position(|node| node.path == "src/lib.rs")
        .unwrap();
    h.check(
        cap.tree[src_ix].is_dir && lib_ix == src_ix + 1 && cap.tree[lib_ix].depth == 1,
        "tree is preorder with nested depth",
    );
    h.check(
        cap.baseline
            .files
            .get(".env")
            .map(|f| f.text.is_none())
            .unwrap_or(false),
        "secret-looking file content is not captured",
    );
    h.check(
        cap.baseline.files.contains_key(".env"),
        "secret-looking file still has metadata in the baseline",
    );
    h.check(
        cap.baseline
            .files
            .get("data.bin")
            .map(|f| f.text.is_none())
            .unwrap_or(false),
        "binary file content is not captured",
    );
    h.check_eq(
        cap.baseline
            .files
            .get("src/main.rs")
            .and_then(|f| f.text.clone()),
        Some("fn main() {\n    println!(\"hi\");\n}\n".to_string()),
        "text baseline captured for a source file",
    );

    let mut collapsed = HashSet::new();
    collapsed.insert("src".to_string());
    let view = project::tree_view(&cap.tree, &collapsed);
    let visible: Vec<&str> = view.iter().map(|&i| cap.tree[i].path.as_str()).collect();
    h.check(
        visible.contains(&"src") && !visible.contains(&"src/main.rs"),
        "collapsed dir hides its children in tree_view",
    );
    h.check(
        visible.contains(&"docs/readme.md"),
        "other dirs remain visible",
    );
    let all = project::tree_view(&cap.tree, &HashSet::new());
    h.check_eq(
        all.len(),
        cap.tree.len(),
        "no collapsed dirs shows the whole tree",
    );

    // ---- diff_texts ----
    let d = project::diff_texts(
        "a\nb\nc\nd\ne\n",
        "a\nB\nc\nd\ne\nf\n",
        project::MAX_DIFF_LINES,
    );
    h.check_eq((d.adds, d.dels), (2, 1), "diff counts adds and dels");
    h.check_eq(
        d.lines.first().map(|l| l.text.as_str()),
        Some("@@ -1,5 +1,6 @@"),
        "diff hunk header",
    );
    let body: Vec<(DiffLineKind, &str)> = d.lines[1..]
        .iter()
        .map(|l| (l.kind, l.text.as_str()))
        .collect();
    h.check_eq(
        body,
        vec![
            (DiffLineKind::Context, "a"),
            (DiffLineKind::Delete, "b"),
            (DiffLineKind::Add, "B"),
            (DiffLineKind::Context, "c"),
            (DiffLineKind::Context, "d"),
            (DiffLineKind::Context, "e"),
            (DiffLineKind::Add, "f"),
        ],
        "diff body lists context, delete and add lines",
    );
    h.check_eq(
        (
            d.lines[2].old_no,
            d.lines[2].new_no,
            d.lines[3].old_no,
            d.lines[3].new_no,
        ),
        (Some(2), None, None, Some(2)),
        "diff line numbers follow the hunk",
    );

    let ins = project::diff_texts("", "x\ny\n", project::MAX_DIFF_LINES);
    h.check_eq(
        (ins.adds, ins.dels),
        (2, 0),
        "new-file diff counts all lines as adds",
    );
    h.check_eq(
        ins.lines.first().map(|l| l.text.as_str()),
        Some("@@ -0,0 +1,2 @@"),
        "new-file hunk starts at -0,0",
    );

    let many: String = (0..100).map(|i| format!("line {i}\n")).collect();
    let clipped = project::diff_texts("", &many, 10);
    h.check(
        clipped.truncated && clipped.lines.len() == 10,
        "diff display is clipped to the line cap",
    );
    h.check_eq(
        clipped.adds,
        100,
        "clipped diff still counts every added line",
    );

    let big_old: String = (0..800).map(|i| format!("old-{i}\n")).collect();
    let big_new: String = (0..800).map(|i| format!("new-{i}\n")).collect();
    let coarse = project::diff_texts(&big_old, &big_new, project::MAX_DIFF_LINES);
    h.check_eq(
        coarse.note.as_deref(),
        Some("文件差异过大，已按整段替换生成 diff"),
        "oversized lcs falls back to a coarse diff",
    );
    h.check_eq(
        (coarse.adds, coarse.dels),
        (800, 800),
        "coarse diff counts the whole-file replace",
    );
    h.check_eq(
        coarse.lines.first().map(|l| l.text.as_str()),
        Some("@@ -1,800 +1,800 @@"),
        "coarse diff hunk header",
    );

    // ---- refresh ranking, default and manual selection ----
    fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    println!(\"hello\");\n    // note\n}\n",
    )
    .unwrap();
    fs::remove_file(root.join("docs/readme.md")).unwrap();
    fs::write(root.join("notes.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    // Metadata-only touch with identical text must not be reported.
    fs::write(
        root.join("src/lib.rs"),
        "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
    )
    .unwrap();
    fs::write(root.join(".env"), "SECRET=changed\n").unwrap();
    fs::write(root.join("data.bin"), [0u8, 1, 2, 3, 4]).unwrap();

    let refreshed = project::refresh(&root, &cap.baseline, None);
    h.check(refreshed.error.is_none(), "refresh succeeds");
    let order: Vec<(&str, ChangeKind, u32, u32)> = refreshed
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.kind, c.adds, c.dels))
        .collect();
    h.check_eq(
        order,
        vec![
            ("notes.txt", ChangeKind::Added, 4, 0),
            ("src/main.rs", ChangeKind::Modified, 2, 1),
            ("docs/readme.md", ChangeKind::Deleted, 0, 1),
            (".env", ChangeKind::Modified, 0, 0),
            ("data.bin", ChangeKind::Modified, 0, 0),
        ],
        "changes are ranked by churn, kind, then path",
    );
    let display = refreshed.display.as_ref().expect("default diff present");
    h.check_eq(
        display.path.as_str(),
        "notes.txt",
        "default diff shows the top-ranked file",
    );
    h.check_eq(
        display
            .diff
            .lines
            .iter()
            .filter(|l| l.kind == DiffLineKind::Add)
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        vec!["one", "two", "three", "four"],
        "default diff lists the added content",
    );

    let manual = project::refresh(&root, &cap.baseline, Some("src/main.rs"));
    let manual_display = manual.display.as_ref().expect("manual diff present");
    h.check_eq(
        manual_display.path.as_str(),
        "src/main.rs",
        "manual selection overrides the ranking",
    );
    h.check_eq(
        (manual_display.diff.adds, manual_display.diff.dels),
        (2, 1),
        "manual diff counts",
    );
    h.check_eq(
        manual_display.diff.lines.first().map(|l| l.text.as_str()),
        Some("@@ -1,3 +1,4 @@"),
        "manual diff hunk header",
    );

    let unchanged = project::refresh(&root, &cap.baseline, Some("src/lib.rs"));
    h.check(
        unchanged.selected_missing,
        "unchanged selection reports selected_missing",
    );
    let unchanged_display = unchanged
        .display
        .as_ref()
        .expect("unchanged file still has a view");
    h.check_eq(
        unchanged_display.path.as_str(),
        "src/lib.rs",
        "unchanged selection keeps showing that file",
    );
    h.check_eq(
        unchanged_display.kind,
        None,
        "unchanged file reports no change kind",
    );
    h.check_eq(
        unchanged_display.diff.note.as_deref(),
        Some("该文件相对任务基线无变化"),
        "unchanged file gives a clear note",
    );

    let view_added = project::file_view(&root, &cap.baseline, "notes.txt");
    h.check_eq(
        view_added.kind,
        Some(ChangeKind::Added),
        "file_view detects added file",
    );
    h.check_eq(
        (view_added.diff.adds, view_added.diff.dels),
        (4, 0),
        "file_view counts added lines",
    );

    let del_view = project::file_view(&root, &cap.baseline, "docs/readme.md");
    h.check_eq(
        del_view.kind,
        Some(ChangeKind::Deleted),
        "file_view detects deleted file",
    );
    h.check_eq(
        (del_view.diff.adds, del_view.diff.dels),
        (0, 1),
        "deleted file diff counts",
    );
    h.check(
        del_view
            .diff
            .lines
            .iter()
            .any(|l| l.kind == DiffLineKind::Delete && l.text == "hello"),
        "deleted file diff shows the removed line",
    );

    let env_view = project::file_view(&root, &cap.baseline, ".env");
    h.check(
        env_view.diff.note.is_some() && env_view.diff.lines.is_empty(),
        "secret file diff gives a note without content",
    );
    let bin_view = project::file_view(&root, &cap.baseline, "data.bin");
    h.check(
        bin_view.diff.note.is_some(),
        "binary file diff gives a note",
    );

    let bad = project::scan(&root.join("no-such-dir"));
    h.check(
        bad.error.is_some() && bad.tree.is_empty(),
        "scan reports a missing root",
    );

    // Full file record: tree display caps must not hide any changed file.
    let bulk = root.join("bulk");
    fs::create_dir_all(&bulk).unwrap();
    let bulk_count = project::MAX_TREE_NODES + 20;
    for i in 0..bulk_count {
        fs::write(bulk.join(format!("file-{i:04}.txt")), "line\n").unwrap();
    }
    let deep_rel = "deep/1/2/3/4/5/6/7/8/9/deep.txt";
    let deep_abs = root.join(deep_rel);
    fs::create_dir_all(deep_abs.parent().unwrap()).unwrap();
    fs::write(&deep_abs, "deep\n").unwrap();
    let deeper_rel = "deeper/a/b/c/d/e/f/g/h/i/j/k/l/m/n/o/p/q/r/s/t/final.txt";
    let deeper_abs = root.join(deeper_rel);
    fs::create_dir_all(deeper_abs.parent().unwrap()).unwrap();
    fs::write(&deeper_abs, "final\n").unwrap();

    let full = project::refresh(&root, &cap.baseline, None);
    h.check(
        full.error.is_none() && !full.scan_truncated,
        "full refresh succeeds without scan truncation",
    );
    h.check(full.tree_truncated, "displayed tree is still capped");
    let deep_root = h.root.join("deep-only");
    let deep_only_rel = "1/2/3/4/5/6/7/8/9/10/11/12/13/14/15/16/17/18/19/20/final.txt";
    let deep_only_abs = deep_root.join(deep_only_rel);
    fs::create_dir_all(deep_only_abs.parent().unwrap()).unwrap();
    fs::write(&deep_only_abs, "final\n").unwrap();
    let plain_deep = project::scan(&deep_root);
    let plain_paths: HashSet<String> = plain_deep
        .tree
        .iter()
        .map(|node| node.path.clone())
        .collect();
    h.check(
        !plain_deep.scan_truncated
            && plain_paths.contains(deep_only_rel)
            && plain_deep
                .files
                .iter()
                .any(|(path, _)| path == deep_only_rel),
        "plain tree walks arbitrarily deep directories without a depth cap",
    );
    h.check_eq(
        full.changes.len(),
        refreshed.changes.len() + bulk_count + 2,
        "every changed file is recorded beyond the old caps",
    );
    let tree_paths: HashSet<String> = full.tree.iter().map(|node| node.path.clone()).collect();
    h.check(
        full.changes.iter().any(|c| c.path == deep_rel) && tree_paths.contains(deep_rel),
        "deep changed file is recorded and visible in the tree",
    );
    let last_bulk = format!("bulk/file-{:04}.txt", bulk_count - 1);
    h.check(
        full.changes.iter().any(|c| c.path == last_bulk) && tree_paths.contains(&last_bulk),
        "changed file beyond the tree node cap is recorded and visible in the tree",
    );
}

/// 自检文件内容读取与语法高亮。
/// Checks file content reading and syntax highlighting.
fn test_file_content_highlight(h: &mut Harness) {
    let root = h.root.join("highlight");
    fs::create_dir_all(&root).unwrap();

    h.check_eq(
        highlight::detect_language("src/main.rs"),
        Language::Rust,
        "detect Rust",
    );
    h.check_eq(
        highlight::detect_language("app.tsx"),
        Language::JavaScript,
        "detect TSX",
    );
    h.check_eq(
        highlight::detect_language("tools/run.py"),
        Language::Python,
        "detect Python",
    );
    h.check_eq(
        highlight::detect_language("package.json"),
        Language::Json,
        "detect JSON",
    );
    h.check_eq(
        highlight::detect_language("README.md"),
        Language::Markdown,
        "detect Markdown",
    );
    h.check_eq(
        highlight::detect_language("notes.txt"),
        Language::Plain,
        "unknown extension is plain",
    );

    let rust_src = "fn greet(name: &str) {\n    println!(\"hi #{}\", 42); // note\n}";
    let tokens = highlight::highlight("src/main.rs", rust_src);
    h.check_eq(tokens.len(), 3, "highlighted lines match source lines");
    h.check(
        tokens[0]
            .iter()
            .any(|t| t.text == "fn" && t.kind == TokenKind::Keyword),
        "Rust keyword is highlighted",
    );
    h.check(
        tokens[0]
            .iter()
            .any(|t| t.text == "greet" && t.kind == TokenKind::Function),
        "function name is highlighted",
    );
    h.check(
        tokens[0]
            .iter()
            .any(|t| t.text == "str" && t.kind == TokenKind::Type),
        "built-in type is highlighted",
    );
    h.check(
        tokens[1]
            .iter()
            .any(|t| t.text == "println!" && t.kind == TokenKind::Macro),
        "macro invocation is highlighted",
    );
    h.check(
        tokens[1]
            .iter()
            .any(|t| t.text.contains("hi #") && t.kind == TokenKind::String),
        "string literal is highlighted",
    );
    h.check(
        tokens[1]
            .iter()
            .any(|t| t.text == "42" && t.kind == TokenKind::Number),
        "number literal is highlighted",
    );
    h.check(
        tokens[1]
            .iter()
            .any(|t| t.text.contains("note") && t.kind == TokenKind::Comment),
        "line comment is highlighted",
    );

    // Multi-line block comments must keep their state across lines.
    let mut state = highlight::LexState::default();
    let block_a = highlight::tokenize_line("/* start", Language::Rust, &mut state);
    let block_b = highlight::tokenize_line("   still comment", Language::Rust, &mut state);
    let block_c = highlight::tokenize_line("end */ fn after()", Language::Rust, &mut state);
    h.check(
        block_a.iter().all(|t| t.kind == TokenKind::Comment),
        "block comment opens",
    );
    h.check(
        block_b.iter().all(|t| t.kind == TokenKind::Comment),
        "block comment spans lines",
    );
    h.check(
        block_c
            .iter()
            .any(|t| t.text == "fn" && t.kind == TokenKind::Keyword),
        "block comment closes and resumes normal lexing",
    );

    let mut py_state = highlight::LexState::default();
    let py_a = highlight::tokenize_line("\"\"\"doc", Language::Python, &mut py_state);
    let py_b = highlight::tokenize_line("more doc\"\"\" def f():", Language::Python, &mut py_state);
    h.check(
        py_a.iter().all(|t| t.kind == TokenKind::String),
        "Python triple-quote opens",
    );
    h.check(
        py_b.iter()
            .any(|t| t.text == "def" && t.kind == TokenKind::Keyword),
        "Python triple-quote closes before code",
    );

    // File viewer works without a baseline (before the first task is sent).
    fs::write(root.join("lib.rs"), rust_src).unwrap();
    let view = project::read_file_content(&root, "lib.rs");
    h.check_eq(
        view.language,
        Language::Rust,
        "file viewer detects the opened language",
    );
    h.check_eq(
        view.lines.len(),
        3,
        "file viewer returns one token row per line",
    );
    h.check_eq(view.total_lines, 3, "file viewer reports total line count");
    h.check(view.note.is_none(), "normal file has no warning note");

    fs::write(root.join(".env"), "SECRET=1\n").unwrap();
    let env = project::read_file_content(&root, ".env");
    h.check(
        env.note.is_some() && env.lines.is_empty(),
        "secret file is not displayed",
    );

    fs::write(root.join("blob.bin"), [0u8, 1, 2, 0, 3]).unwrap();
    let bin = project::read_file_content(&root, "blob.bin");
    h.check(
        bin.note.is_some() && bin.lines.is_empty(),
        "binary file is not displayed",
    );

    let long: String = (0..project::MAX_CONTENT_LINES + 5)
        .map(|i| format!("let x{i} = {i};\n"))
        .collect::<String>()
        .trim_end_matches('\n')
        .to_string();
    fs::write(root.join("long.rs"), &long).unwrap();
    let clipped = project::read_file_content(&root, "long.rs");
    h.check_eq(
        clipped.lines.len(),
        project::MAX_CONTENT_LINES,
        "long file clipped to display cap",
    );
    h.check_eq(
        clipped.total_lines,
        project::MAX_CONTENT_LINES + 5,
        "long file reports real line count",
    );
    h.check(clipped.note.is_some(), "long file shows truncation note");

    fs::write(root.join("wide.rs"), format!("//{}\n", "x".repeat(38))).unwrap();
    let wide = project::read_file_content(&root, "wide.rs");
    h.check_eq(
        wide.display_width(),
        project::CONTENT_GUTTER_PX + 40.0 * project::CONTENT_CHAR_PX + 16.0,
        "horizontal scroll width follows the longest line",
    );
    fs::write(root.join("cjk.rs"), "// 中文注释\n").unwrap();
    let cjk = project::read_file_content(&root, "cjk.rs");
    h.check(
        cjk.display_width() > project::CONTENT_GUTTER_PX + 8.0 * project::CONTENT_CHAR_PX,
        "CJK characters reserve double width for horizontal scrolling",
    );
}

/// 自检结构化流运行的端到端流程。
/// Checks structured-stream runs end to end.
fn test_structured_runs(h: &mut Harness) {
    let dir = h.root.join("fake-structured");
    fs::create_dir_all(&dir).unwrap();

    let pi_script = write_executable(
        &dir,
        "fake-pi-json",
        r#"#!/bin/sh
cat <<'JSON'
{"type":"agent_start"}
{"type":"turn_start"}
{"type":"message_start","message":{"role":"assistant","content":[]}}
{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"先读文件，"}}
{"type":"message_update","assistantMessageEvent":{"type":"thinking_delta","contentIndex":0,"delta":"再回答"}}
{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":1,"delta":"第一版"}}
{"type":"message_end","message":{"role":"assistant","content":[{"type":"thinking","thinking":"先读文件，再回答"},{"type":"text","text":"第一版"}],"stopReason":"error","errorMessage":"overloaded"}}
{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"delayMs":100,"errorMessage":"overloaded"}
{"type":"message_start","message":{"role":"assistant","content":[]}}
{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"最终"}}
{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":"回答"}}
{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"最终回答"}],"stopReason":"stop"}}
{"type":"tool_execution_start","toolCallId":"call-1","toolName":"read","args":{"path":"src/main.rs"}}
{"type":"tool_execution_end","toolCallId":"call-1","toolName":"read","result":{"content":[{"type":"text","text":"fn main() {}"}]},"isError":false,"durationMs":1200}
{"type":"auto_retry_end","success":true,"attempt":1}
{"type":"agent_settled","aborted":false}
JSON
"#,
    );

    let log = dir.join("pi-json.log");
    let bot = base_bot(Provider::Pi, &pi_script, &dir, &log, "normal");
    let inv = runner::build_invocation(&bot).expect("pi json build");
    h.check(
        inv.stream == StreamFormat::Pi,
        "pi invocation selects the structured pump",
    );
    let (rx, _control) = runner::spawn_run(&inv, "检查项目").expect("pi json spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.finished_last,
        "pi json run finishes cleanly",
    );
    h.check_eq(collected.code, Some(0), "pi json exit code 0");
    h.check_eq(
        collected.stdout.as_str(),
        "最终回答",
        "pi json answer retracts the failed attempt",
    );
    h.check_eq(
        collected.thinking.as_str(),
        "",
        "pi json thinking retracts the failed attempt",
    );
    h.check_eq(
        collected.rollbacks,
        vec![(9, 24)],
        "pi json rollback carries streamed byte counts",
    );
    h.check(
        collected.stderr.contains("模型错误：overloaded"),
        "pi json error log is routed to stderr",
    );
    h.check_eq(
        collected.activities.len(),
        5,
        "pi json forwards tool and retry activities",
    );
    h.check(
        collected
            .activities
            .iter()
            .any(|a| a.kind == ActivityKind::Error && a.detail == "overloaded"),
        "pi json model error activity",
    );
    h.check(
        collected.activities.iter().any(|a| {
            a.kind == ActivityKind::Tool
                && a.status == ActivityStatus::Done
                && a.detail.contains("1.2s")
        }),
        "pi json tool result activity",
    );
    h.check(
        collected.phases.iter().any(|p| p == "等待自动重试…"),
        "pi json retry phase forwarded",
    );

    let dsh_script = write_executable(
        &dir,
        "fake-dsh-json",
        r#"#!/bin/sh
cat > /dev/null
cat <<'JSON'
{"type":"session","sessionId":"s-1","cwd":"/tmp/w"}
{"type":"status","phase":"turn_start","turn":1}
{"type":"status","phase":"step_start","turn":1,"step":1}
{"type":"thinking","text":"分析需求"}
{"type":"text","text":"先看代码"}
{"type":"tool_call","callId":"c1","tool":"read","input":{"path":"a.rs"}}
{"type":"tool_result","callId":"c1","status":"completed","result":"file body"}
{"type":"text","text":"完成修改"}
{"type":"status","phase":"step_end","turn":1,"step":1}
{"type":"status","phase":"turn_end","turn":1,"reason":{"kind":"completed"}}
{"type":"final","sessionId":"s-1","reason":{"kind":"completed"},"text":"先看代码\n完成修改"}
JSON
"#,
    );
    let log = dir.join("dsh-json.log");
    let bot = base_bot(Provider::Dsh, &dsh_script, &dir, &log, "normal");
    let inv = runner::build_invocation(&bot).expect("dsh json build");
    let (rx, _control) = runner::spawn_run(&inv, "改一下").expect("dsh json spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.finished_last,
        "dsh json run finishes cleanly",
    );
    h.check_eq(
        collected.stdout.as_str(),
        "先看代码\n完成修改",
        "dsh json streams committed text only",
    );
    h.check_eq(
        collected.thinking.as_str(),
        "分析需求\n",
        "dsh json forwards thinking",
    );
    h.check(collected.rollbacks.is_empty(), "dsh json never rolls back");
    h.check_eq(collected.activities.len(), 2, "dsh json activities");
    h.check(
        collected.activities[1].title == "工具 · read"
            && collected.activities[1].status == ActivityStatus::Done
            && collected.activities[1].detail == "file body",
        "dsh json tool result completes by call id",
    );
    h.check(
        collected.phases.iter().any(|p| p == "回合完成"),
        "dsh json turn phase forwarded",
    );

    let qoder_script = write_executable(
        &dir,
        "fake-qoder-json",
        r#"#!/bin/sh
cat <<'JSON'
{"type":"system","subtype":"init","model":"qwen3"}
{"type":"stream_event","event":{"type":"message_start"}}
{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"想一下"}}}
{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"你好"}}}
{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"世界"}}}
{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"想一下"},{"type":"text","text":"你好世界"},{"type":"tool_use","id":"tu-1","name":"Read","input":{"file_path":"a.txt"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu-1","content":"body text","is_error":false}]}}
{"type":"assistant","message":{"content":[{"type":"text","text":"最终结果"}]}}
{"type":"result","subtype":"success","is_error":false,"result":"最终结果"}
JSON
"#,
    );
    let log = dir.join("qoder-json.log");
    let bot = base_bot(Provider::Qoder, &qoder_script, &dir, &log, "normal");
    let inv = runner::build_invocation(&bot).expect("qoder json build");
    let (rx, _control) = runner::spawn_run(&inv, "跑一下").expect("qoder json spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    h.check(
        collected.finished && collected.finished_last,
        "qoder json run finishes cleanly",
    );
    h.check_eq(
        collected.stdout.as_str(),
        "你好世界\n最终结果",
        "qoder json merges deltas and final result",
    );
    h.check_eq(
        collected.thinking.as_str(),
        "想一下",
        "qoder json forwards thinking",
    );
    h.check_eq(collected.activities.len(), 2, "qoder json activities");
    h.check(
        collected.activities.iter().any(|a| {
            a.title == "工具 · Read" && a.status == ActivityStatus::Done && a.detail == "body text"
        }),
        "qoder json tool result completes by id",
    );
    h.check(
        collected.phases.iter().any(|p| p == "会话已初始化 · qwen3"),
        "qoder json init phase forwarded",
    );
}

/// 自检 SSH 远程运行的端到端流程。
/// Checks an SSH remote run end to end.
fn test_remote_run(h: &mut Harness) {
    let dir = h.root.join("remote-run");
    let work = dir.join("remote work");
    fs::create_dir_all(&work).unwrap();
    let cli = write_executable(
        &work,
        "fake-remote-cli",
        "#!/bin/sh\nprintf 'cwd=%s|foo=%s|args=%s\\n' \"$(pwd)\" \"${FOO:-unset}\" \"$*\"\n",
    );
    let fake_ssh = write_executable(
        &dir,
        "fake-ssh",
        "#!/bin/sh\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n",
    );
    let inv = Invocation {
        program: fake_ssh,
        args: vec!["-T".to_string(), "deploy@example.com".to_string()],
        prompt_arg: false,
        stdin_prompt: false,
        cwd: dir.clone(),
        envs: vec![],
        stream: StreamFormat::Plain,
        remote: Some(runner::RemoteSpec {
            cwd: work.display().to_string(),
            argv: vec![cli.display().to_string(), "--flag".to_string()],
            envs: vec![("FOO".to_string(), "bar baz".to_string())],
            prompt_arg: true,
        }),
        timeout_secs: 0,
    };
    let (rx, _control) = runner::spawn_run(&inv, "it's remote").expect("remote spawn");
    let collected = collect_run(spawn_collector(rx), Duration::from_secs(10));
    let expected = format!(
        "cwd={}|foo=bar baz|args=--flag it's remote\n",
        work.display()
    );
    h.check(
        collected.finished && collected.code == Some(0),
        "remote run finishes cleanly through ssh",
    );
    h.check_eq(
        collected.stdout.trim_end(),
        expected.trim_end(),
        "remote command runs in remote cwd with env and prompt",
    );
    h.check_eq(
        collected.stderr.as_str(),
        "",
        "remote run writes no ssh stderr",
    );
}

/// 自检工作区路径覆盖的处理。
/// Checks workspace override handling.
fn test_workspace_override(h: &mut Harness) {
    let default_dir = h.root.join("ws-default");
    let chosen_dir = h.root.join("ws-chosen");
    fs::create_dir_all(&default_dir).unwrap();
    fs::create_dir_all(&chosen_dir).unwrap();
    let mut bot = BotConfig::default_for(Provider::Dsh);
    bot.cwd = default_dir.display().to_string();
    h.check_eq(
        crate::workspace_dir_for(&bot, None, &config::default_cwd()),
        default_dir,
        "bot configured cwd is used without a manual override",
    );
    h.check_eq(
        crate::workspace_dir_for(&bot, Some(&chosen_dir), &config::default_cwd()),
        chosen_dir.clone(),
        "manually chosen directory overrides the bot cwd",
    );
    bot.cwd = chosen_dir.display().to_string();
    let invocation = runner::build_invocation(&bot).expect("chosen workspace invocation");
    h.check_eq(
        invocation.cwd,
        chosen_dir,
        "CLI invocation runs inside the manually chosen workspace",
    );
}

/// 自检新建工作空间目录的校验、创建与绑定后的 CLI 调用。
/// Checks new workspace directory validation, creation and CLI invocation after binding.
fn test_workspace_creation(h: &mut Harness) {
    let parent = h.root.join("ws-parent");
    fs::create_dir_all(&parent).unwrap();
    let parent_str = parent.display().to_string();
    let long_name = "x".repeat(project::MAX_WORKSPACE_NAME_CHARS + 1);

    h.check(
        project::create_workspace_dir(&parent_str, "").is_err()
            && project::create_workspace_dir(&parent_str, "..").is_err()
            && project::create_workspace_dir(&parent_str, ".hidden").is_err()
            && project::create_workspace_dir(&parent_str, "../escape").is_err()
            && project::create_workspace_dir(&parent_str, "a/b").is_err()
            && project::create_workspace_dir(&parent_str, &long_name).is_err()
            && project::create_workspace_dir("", "demo").is_err()
            && project::create_workspace_dir(
                &h.root.join("missing-parent").display().to_string(),
                "demo",
            )
            .is_err(),
        "new workspace rejects empty, hidden, traversal, long and missing-parent names",
    );
    let created =
        project::create_workspace_dir(&parent_str, "  demo-space  ").expect("create new workspace");
    h.check_eq(
        created.clone(),
        parent.join("demo-space"),
        "new workspace trims its name and creates under the selected parent",
    );
    h.check(
        created.is_dir() && fs::read_dir(&created).unwrap().next().is_none(),
        "new workspace is an empty directory",
    );
    h.check(
        project::create_workspace_dir(&parent_str, "demo-space").is_err(),
        "existing workspace name is refused instead of overwritten",
    );
    let mut bot = BotConfig::default_for(Provider::Dsh);
    bot.cwd = created.display().to_string();
    let invocation = runner::build_invocation(&bot).expect("new workspace invocation");
    h.check_eq(
        invocation.cwd,
        created.clone(),
        "CLI invocation runs inside the newly created workspace",
    );
}

/// 自检设置的读取、保存与回退。
/// Checks global settings load, save and fallback.
fn test_global_settings(h: &mut Harness) {
    // ---- env merge: global first, bot's own value wins on duplicates ----
    h.check_eq(
        runner::merge_env("A=1; B=2", "B=9; C=3").ok(),
        Some("A=1; B=9; C=3".to_string()),
        "merge_env overlays bot env on global env",
    );
    h.check_eq(
        runner::merge_env("", "X=1").ok(),
        Some("X=1".to_string()),
        "merge_env keeps bot env when no globals are set",
    );
    h.check(
        runner::merge_env("1BAD=x", "").is_err(),
        "merge_env rejects invalid global keys",
    );
    h.check(
        runner::merge_env("", "JUSTKEY").is_err(),
        "merge_env rejects invalid bot env",
    );

    let project_dir = h.root.join("global-project");
    fs::create_dir_all(&project_dir).unwrap();
    let mut global = config::GlobalFile {
        version: config::GLOBAL_VERSION,
        default_cwd: project_dir.display().to_string(),
        global_env: "GLOBAL_ONLY=1; SHARED=global".to_string(),
        ..config::GlobalFile::default()
    };

    // ---- empty cwd follows 设置; explicit cwd stays bound to the bot ----
    let follower = BotConfig::default_for(Provider::Pi);
    h.check(
        follower.cwd.is_empty(),
        "new bots leave cwd empty to follow 设置",
    );
    let effective = runner::effective_bot(&follower, &global).expect("effective follower");
    h.check_eq(
        effective.cwd.as_str(),
        global.default_cwd.as_str(),
        "empty cwd resolves to the global default directory",
    );
    h.check(
        effective.env.contains("GLOBAL_ONLY=1") && effective.env.contains("SHARED=global"),
        "global env vars apply to bots without their own env",
    );
    h.check_eq(
        crate::workspace_dir_for(&follower, None, &global.default_cwd),
        project_dir,
        "project pane resolves an empty bot cwd to the global default directory",
    );

    let mut bound = BotConfig::default_for(Provider::Dsh);
    bound.cwd = h.root.display().to_string();
    bound.env = "SHARED=bot; BOT_ONLY=2".to_string();
    let effective = runner::effective_bot(&bound, &global).expect("effective bound");
    h.check_eq(
        effective.cwd,
        h.root.display().to_string(),
        "explicit bot cwd is not replaced by the global default directory",
    );
    h.check_eq(
        effective.env.as_str(),
        "GLOBAL_ONLY=1; SHARED=bot; BOT_ONLY=2",
        "bot env overrides global env with the same key",
    );
    h.check(
        !bound.env.contains("GLOBAL_ONLY") && bound.env == "SHARED=bot; BOT_ONLY=2",
        "effective_bot never mutates the stored bot config",
    );
    let explicit = runner::effective_bot(&bound, &config::GlobalFile::default())
        .expect("effective with defaults");
    h.check(
        explicit.env == bound.env,
        "default 设置 leaves bots without global env untouched",
    );

    // ---- validate_global ----
    h.check(
        runner::validate_global(&global).is_ok(),
        "valid 设置 passes validation",
    );
    h.check(
        runner::validate_global(&config::GlobalFile {
            default_cwd: h.root.join("missing-dir").display().to_string(),
            ..global.clone()
        })
        .is_err(),
        "validate_global rejects a missing default directory",
    );
    h.check(
        runner::validate_global(&config::GlobalFile {
            default_cwd: "   ".to_string(),
            ..global.clone()
        })
        .is_err(),
        "validate_global rejects an empty default directory",
    );
    h.check(
        runner::validate_global(&config::GlobalFile {
            global_env: "NOT VALID".to_string(),
            ..global.clone()
        })
        .is_err(),
        "validate_global rejects malformed global env",
    );

    // ---- load / save global.json ----
    let store = h.root.join("global-store");
    h.check_eq(
        config::load_global(&store),
        config::GlobalFile::default(),
        "missing global.json falls back to defaults",
    );
    config::save_global(&store, &mut global).unwrap();
    h.check_eq(
        config::load_global(&store),
        global,
        "global.json round-trips",
    );
    h.check_eq(
        fs::metadata(store.join("global.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600,
        "global.json mode is 0600",
    );
    h.check_eq(
        fs::metadata(&store).unwrap().permissions().mode() & 0o777,
        0o700,
        "global config dir mode is 0700",
    );
    fs::write(store.join("global.json"), "{broken").unwrap();
    h.check_eq(
        config::load_global(&store),
        config::GlobalFile::default(),
        "corrupt global.json falls back to defaults",
    );

    // ---- notification (自我对话) rules: validate, normalize, render ----
    let mut from_bot = BotConfig::default_for(Provider::Pi);
    from_bot.name = "甲".to_string();
    let mut to_bot = BotConfig::default_for(Provider::Claude);
    to_bot.name = "乙".to_string();
    let mut third_bot = BotConfig::default_for(Provider::Goose);
    third_bot.name = "丙".to_string();
    let raw_rules = config::BotsFile {
        version: 6,
        bots: vec![from_bot.clone(), to_bot.clone(), third_bot.clone()],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: vec![
            config::NotifyRule {
                id: String::new(),
                from_bot_id: from_bot.id.clone(),
                to_bot_id: to_bot.id.clone(),
                to_me_id: String::new(),
                template: String::new(),
                enabled: true,
                trigger_keyword: String::new(),
                stop_keyword: "  通过  ".to_string(),
            },
            config::NotifyRule {
                id: "dup".to_string(),
                from_bot_id: from_bot.id.clone(),
                to_bot_id: to_bot.id.clone(),
                to_me_id: String::new(),
                template: "不应保留".to_string(),
                enabled: true,
                trigger_keyword: String::new(),
                stop_keyword: String::new(),
            },
            config::NotifyRule {
                id: "stale-edge".to_string(),
                from_bot_id: from_bot.id.clone(),
                to_bot_id: "missing-bot".to_string(),
                to_me_id: String::new(),
                template: String::new(),
                enabled: true,
                trigger_keyword: String::new(),
                stop_keyword: String::new(),
            },
            config::NotifyRule {
                id: "back".to_string(),
                from_bot_id: to_bot.id.clone(),
                to_bot_id: from_bot.id.clone(),
                to_me_id: String::new(),
                template: "请 {from} 检查：{result}".to_string(),
                enabled: false,
                trigger_keyword: String::new(),
                stop_keyword: "通过|done".to_string(),
            },
        ],
        selected: 0,
    };
    let fixed = config::normalize(raw_rules);
    h.check_eq(
        fixed.version,
        config::CONFIG_VERSION,
        "v6 config upgrades to current version",
    );
    h.check_eq(
        fixed.notify_rules.len(),
        2,
        "notify rules drop duplicates and self edges",
    );
    h.check_eq(
        fixed.notify_rules[0].from_bot_id.as_str(),
        from_bot.id.as_str(),
        "notify rule keeps its source bot",
    );
    h.check(
        !fixed.notify_rules[0].id.is_empty(),
        "notify rule without id gets one",
    );
    h.check_eq(
        fixed.notify_rules[0].template.as_str(),
        config::default_notify_template().as_str(),
        "empty notify template falls back to default wording",
    );
    h.check(
        !fixed.notify_rules[1].enabled,
        "notify rule keeps its disabled flag",
    );
    let rendered = config::render_notify_message(
        &fixed.notify_rules[1].template,
        "乙",
        "甲",
        "整理需求",
        "已完成整理",
        "完成 · 2s",
    );
    h.check_eq(
        rendered.as_str(),
        "请 乙 检查：已完成整理",
        "notify template expands placeholders",
    );
    h.check(
        config::render_notify_message("", "甲", "乙", "任务A", "答案B", "完成").contains("任务A"),
        "default notify wording includes the task",
    );
    h.check_eq(
        fixed.notify_rules[0].stop_keyword.as_str(),
        "通过",
        "notify stop keywords are trimmed by normalize",
    );
    h.check(
        config::match_notify_stop("通过", "验收结论：未通过").is_none()
            && config::match_notify_stop("通过", "验收结论：不通过").is_none()
            && config::match_notify_stop("通过", "验收结论：无法通过").is_none(),
        "notify stop keyword ignores negated mentions such as 未通过",
    );
    h.check_eq(
        config::match_notify_stop("通过 | done", "验收结论：通过").as_deref(),
        Some("通过"),
        "notify stop keyword matches affirmative result",
    );
    h.check_eq(
        config::notify_stop_keywords("通过 | done｜失败").len(),
        3,
        "notify stop keywords split on pipe variants",
    );
    h.check(
        config::match_notify_stop("通过", "").is_none()
            && config::match_notify_stop("", "通过").is_none(),
        "empty stop keyword or empty result never stops",
    );
    h.check(
        config::notify_trigger_matches("", "任意输出")
            && config::notify_trigger_matches("  |  ", "任意输出")
            && config::notify_trigger_matches("通过 | done", "验收结论：通过")
            && config::notify_trigger_matches("通过 | done", "RESULT: DONE")
            && !config::notify_trigger_matches("通过 | done", "验收结论：未通过")
            && !config::notify_trigger_matches("通过", "验收结论：无需通过")
            && !config::notify_trigger_matches("通过", ""),
        "notify trigger keyword gates delivery with negation guard",
    );
    let v7 = config::BotsFile {
        version: 7,
        bots: vec![from_bot.clone(), to_bot.clone()],
        groups: Vec::new(),
        me_roles: Vec::new(),
        notify_rules: vec![
            config::NotifyRule {
                id: "stop".to_string(),
                from_bot_id: from_bot.id.clone(),
                to_bot_id: to_bot.id.clone(),
                to_me_id: String::new(),
                template: String::new(),
                enabled: false,
                trigger_keyword: String::new(),
                stop_keyword: "通过".to_string(),
            },
            config::NotifyRule {
                id: "off".to_string(),
                from_bot_id: to_bot.id.clone(),
                to_bot_id: from_bot.id.clone(),
                to_me_id: String::new(),
                template: String::new(),
                enabled: false,
                trigger_keyword: String::new(),
                stop_keyword: String::new(),
            },
        ],
        selected: 0,
    };
    let repaired = config::normalize(v7);
    h.check(
        repaired.version == config::CONFIG_VERSION
            && repaired.notify_rules[0].id == "stop"
            && repaired.notify_rules[0].enabled,
        "v7 auto-disabled stop rules are re-enabled by the v8 migration",
    );
    h.check(
        repaired.notify_rules[1].id == "off" && !repaired.notify_rules[1].enabled,
        "v7 plain disabled notify rules stay disabled after migration",
    );
}

/// 自检微信群聊、群聊记录文件与删除。
/// Checks group chats, group transcript logs and deletion.
fn test_groups(h: &mut Harness) {
    let chat_root = h.root.join("chat-logs");
    let groups = vec![config::Group {
        id: "g1".to_string(),
        name: "研发组".to_string(),
        created_at: 1,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    }];
    h.check(
        config::validate_group_name("研发组", &groups).is_err(),
        "duplicate group name is rejected",
    );
    h.check(
        config::validate_group_name("  产品组  ", &groups).is_ok(),
        "unique group name is accepted and trimmed",
    );
    h.check(
        config::validate_group_name("../evil", &groups).is_err(),
        "group name rejects path traversal",
    );
    h.check(
        config::validate_group_name(".hidden", &groups).is_err(),
        "group name rejects leading dot",
    );
    h.check(
        config::validate_group_name("bad:name", &groups).is_err(),
        "group name rejects illegal characters",
    );

    h.check_eq(
        config::read_group_chat(&chat_root, "研发组").unwrap(),
        (String::new(), false),
        "reading a missing group transcript returns empty text",
    );
    config::append_group_chat(&chat_root, "研发组", config::ME_ROLE_NAME, "整理需求").unwrap();
    config::append_group_chat(&chat_root, "研发组", "Pi 助手", "已整理").unwrap();
    let md = chat_root.join("研发组.md");
    let text = fs::read_to_string(&md).unwrap();
    h.check_eq(
        config::read_group_chat(&chat_root, "研发组").unwrap(),
        (text.clone(), false),
        "group chat reads the full group transcript",
    );
    h.check(
        config::read_group_chat(&chat_root, "../evil").is_err(),
        "reading a group transcript rejects unsafe names",
    );
    h.check(
        text.starts_with("# 研发组\n"),
        "group transcript starts with group title",
    );
    h.check(
        text.contains(&format!(" · {}\n整理需求", config::ME_ROLE_NAME))
            && text.contains(" · Pi 助手\n已整理"),
        "group transcript records both user and bot turns",
    );
    h.check_eq(
        fs::metadata(&chat_root).unwrap().permissions().mode() & 0o777,
        0o700,
        "group chat dir mode is 0700",
    );
    h.check_eq(
        fs::metadata(&md).unwrap().permissions().mode() & 0o777,
        0o600,
        "group transcript mode is 0600",
    );
    config::delete_group_chat(&chat_root, "研发组").unwrap();
    h.check(!md.exists(), "deleting a group removes its transcript");
    h.check_eq(
        config::read_group_chat(&chat_root, "研发组").unwrap(),
        (String::new(), false),
        "deleted group transcript reads as empty",
    );
    config::delete_group_chat(&chat_root, "研发组").unwrap();
    h.check(true, "deleting a missing group transcript is idempotent");

    let big = "字".repeat(config::MAX_GROUP_CHAT_VIEW_CHARS + 100);
    fs::write(chat_root.join("大组.md"), &big).unwrap();
    let (shown, truncated) = config::read_group_chat(&chat_root, "大组").unwrap();
    h.check(
        truncated && shown.chars().count() == config::MAX_GROUP_CHAT_VIEW_CHARS,
        "oversized transcript is capped for display",
    );
    fs::remove_file(chat_root.join("大组.md")).unwrap();

    let mut file = config::default_state();
    file.groups.push(config::Group {
        id: "g1".to_string(),
        name: "测试组".to_string(),
        created_at: 0,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    });
    let fixed = config::normalize(file);
    h.check_eq(fixed.groups.len(), 1, "normalize keeps a valid group");
    h.check_eq(
        fixed.bots.len(),
        0,
        "normalize never creates a pseudo-bot for a group",
    );
    let mut worker = BotConfig::default_for(Provider::Pi);
    worker.name = "小王".to_string();
    worker.group_id = "g1".to_string();
    let mut legacy_value = serde_json::to_value(config::default_state()).unwrap();
    legacy_value["bots"] = serde_json::json!([
        {
            "id": "old-leader",
            "provider": "leader",
            "name": "旧组长",
            "command": "",
            "avatar": "L",
            "avatar_color": 0,
            "group_id": "g1"
        },
        worker
    ]);
    legacy_value["groups"] = serde_json::json!([
        {"id": "g1", "name": "测试组", "leader_id": "old-leader", "created_at": 0}
    ]);
    let legacy_json = legacy_value.to_string();
    let legacy: config::BotsFile = serde_json::from_str(&legacy_json).unwrap();
    let migrated = config::normalize(legacy);
    h.check_eq(
        migrated.bots.len(),
        1,
        "legacy Leader pseudo-bot is dropped when loading an older config",
    );
    h.check(
        migrated.bots[0].name == "小王" && migrated.groups.len() == 1,
        "migration keeps real CLI bots and their group chat",
    );

    let mut worker = BotConfig::default_for(Provider::Pi);
    h.check(
        config::reassign_bot_group(&mut worker, "g1", &groups).is_ok() && worker.group_id == "g1",
        "existing bot can be moved into a group",
    );
    h.check(
        config::reassign_bot_group(&mut worker, "  g1  ", &groups).is_ok()
            && worker.group_id == "g1",
        "reassignment trims the target group id",
    );
    h.check(
        config::reassign_bot_group(&mut worker, "missing", &groups).is_err()
            && worker.group_id == "g1",
        "reassignment rejects an unknown group and keeps current membership",
    );
    h.check(
        config::reassign_bot_group(&mut worker, "", &groups).is_ok() && worker.group_id.is_empty(),
        "existing bot can be moved back to no group",
    );
    let mut state = config::default_state();
    state.groups = groups;
    worker.group_id = "g1".to_string();
    state.bots.push(worker);
    let reloaded = config::normalize(state);
    h.check(
        reloaded.bots.iter().any(|bot| bot.group_id == "g1"),
        "normalize preserves a reassigned bot's group membership",
    );
}

/// 自检思维沉淀的写入、浏览、合并与删除。
/// Checks the memory warehouse: writing, listing, merging and deletion.
fn test_memory(h: &mut Harness) {
    let root = h.root.join("memory");
    h.check_eq(
        memory::folder_name("研发助手"),
        "研发助手".to_string(),
        "memory folder keeps ordinary bot names",
    );
    h.check_eq(
        memory::folder_name(" 研发/助手:A "),
        "研发_助手_A".to_string(),
        "memory folder sanitises path-unsafe characters",
    );
    h.check_eq(
        memory::folder_name("  "),
        "机器人".to_string(),
        "memory folder falls back for empty names",
    );
    h.check_eq(
        memory::record_file_name("研发助手", "2026-12-25_15-05-12"),
        "研发助手_2026-12-25_15-05-12.md".to_string(),
        "memory file name is <bot>_<created>.md",
    );
    h.check_eq(
        memory::date_folder("2026-12-25_15-05-12"),
        "20261225".to_string(),
        "memory date folder is yyyyMMdd",
    );

    let record = memory::MemoryRecord {
        bot_name: "研发助手".to_string(),
        provider: "Pi".to_string(),
        model: "sonnet".to_string(),
        role: "资深 Rust 工程师".to_string(),
        system_prompt: "只报严重问题".to_string(),
        workspace: "/tmp/project".to_string(),
        command: "pi".to_string(),
        args: vec!["--no-session".to_string()],
        prompt_arg: true,
        trigger: "用户输入".to_string(),
        status: "完成".to_string(),
        detail: "完成 · 2.0s".to_string(),
        duration: "2.0s".to_string(),
        started_at: "2026-12-25 15:05:12".to_string(),
        user_input: "修复登录崩溃".to_string(),
        effective_task: "修复登录崩溃".to_string(),
        skills: vec![memory::MemorySkill {
            name: "代码审查".to_string(),
            description: "检查严重缺陷".to_string(),
            content: "只输出严重问题".to_string(),
        }],
        result: "已修复并补充测试".to_string(),
        steps: vec![memory::MemoryStep {
            kind: "工具".to_string(),
            title: "Bash".to_string(),
            text: "cargo test".to_string(),
            status: "完成".to_string(),
        }],
        changes: vec![memory::MemoryChange {
            badge: "M".to_string(),
            path: "src/login.rs".to_string(),
            adds: 12,
            dels: 3,
        }],
        ..Default::default()
    };
    let written = memory::write_record(&root, &record, "2026-12-25_15-05-12").unwrap();
    h.check_eq(
        written.clone(),
        root.join("研发助手")
            .join("20261225")
            .join("研发助手_2026-12-25_15-05-12.md"),
        "memory record is written under memory/<bot>/<date>/<bot>_<created>.md",
    );
    let markdown = fs::read_to_string(&written).unwrap();
    h.check(
        markdown.starts_with("# 记忆 · 研发助手 · 2026-12-25 15:05:12")
            && markdown.contains("## 二、用户原始输入")
            && markdown.contains("## 六、思考与工具调用过程")
            && markdown.contains("## 八、复现指引"),
        "memory record contains the full reproducible context",
    );
    h.check(
        markdown.contains("资深 Rust 工程师")
            && markdown.contains("只报严重问题")
            && markdown.contains("代码审查")
            && markdown.contains("cargo test")
            && markdown.contains("`M` `src/login.rs`（+12 -3）"),
        "memory record captures role, prompt, skill, steps and changed files",
    );
    let second = memory::write_record(&root, &record, "2026-12-25_15-05-12").unwrap();
    h.check(
        second.ends_with("研发助手_2026-12-25_15-05-12-2.md"),
        "same-second memory records never overwrite each other",
    );

    let root_entries = memory::list_dir(&root, "").unwrap();
    h.check(
        root_entries.len() == 1 && root_entries[0].is_dir && root_entries[0].count == 2,
        "memory root lists bot folders with record counts",
    );
    let entries = memory::list_dir(&root, "研发助手").unwrap();
    let date_files = entries
        .first()
        .and_then(|entry| memory::list_dir(&root, &entry.rel).ok())
        .unwrap_or_default();
    h.check(
        entries.len() == 1
            && entries[0].is_dir
            && entries[0].name == "20261225"
            && entries[0].count == 2
            && date_files.len() == 2
            && date_files
                .iter()
                .all(|item| !item.is_dir && item.name.ends_with(".md"))
            && date_files[0].name.contains("15-05-12"),
        "bot folder groups memories by yyyyMMdd date and lists files newest-first",
    );

    let (preview, truncated) =
        memory::read_file(&root, "研发助手/20261225/研发助手_2026-12-25_15-05-12.md").unwrap();
    h.check(
        !truncated && preview == markdown,
        "memory file preview returns the full file content",
    );
    h.check(
        memory::list_dir(&root, "../").is_err()
            && memory::read_file(&root, "../evil.md").is_err()
            && memory::read_file(&root, "研发助手/notes.txt").is_err(),
        "memory browser rejects traversal and non-markdown files",
    );
    h.check(
        memory::list_dir(&h.root.join("no-memory-yet"), "")
            .map(|entries| entries.is_empty())
            .unwrap_or(false),
        "missing memory root lists as empty",
    );

    h.check(
        memory::MergeMode::Lossless.label() == "无损合并"
            && memory::MergeMode::Compact.label() == "压缩合并",
        "memory merge modes have distinct labels",
    );
    let sources = vec![
        (
            "研发助手_2026-12-25_15-05-12.md".to_string(),
            markdown.clone(),
        ),
        (
            "研发助手_2026-12-25_15-06-00.md".to_string(),
            "第二轮记忆".to_string(),
        ),
    ];
    let lossless = memory::build_merge_prompt("研发助手", memory::MergeMode::Lossless, &sources);
    let compact = memory::build_merge_prompt("研发助手", memory::MergeMode::Compact, &sources);
    h.check(
        lossless
            .as_ref()
            .map(|prompt| {
                prompt.contains("无损合并")
                    && prompt.contains("研发助手_2026-12-25_15-06-00.md")
                    && prompt.contains("第二轮记忆")
            })
            .unwrap_or(false)
            && compact
                .as_ref()
                .map(|prompt| prompt.contains("压缩合并"))
                .unwrap_or(false)
            && lossless.as_ref().ok() != compact.as_ref().ok(),
        "merge prompts include every source and differ per mode",
    );
    h.check(
        memory::build_merge_prompt(
            "研发助手",
            memory::MergeMode::Lossless,
            &[(
                "big.md".to_string(),
                "x".repeat(memory::MAX_MERGE_INPUT_BYTES + 1),
            )],
        )
        .is_err(),
        "merge prompt rejects oversized selections",
    );
    h.check(
        memory::strip_wrapping_fence("```markdown\n## 合并结果\n```") == "## 合并结果"
            && memory::strip_wrapping_fence("## 普通正文") == "## 普通正文",
        "merge output strips an outer code fence",
    );
    let merged_doc = memory::render_merge_document(
        "研发助手",
        memory::MergeMode::Compact,
        &[
            "研发助手_2026-12-25_15-05-12.md".to_string(),
            "研发助手_2026-12-25_15-06-00.md".to_string(),
        ],
        "## 合并正文",
        "2026-12-25 16:10:00",
    );
    h.check(
        merged_doc.starts_with("# 记忆 · 研发助手 · 2026-12-25 16:10:00")
            && merged_doc.contains("压缩合并")
            && merged_doc.contains("研发助手_2026-12-25_15-06-00.md")
            && merged_doc.contains("## 合并正文"),
        "merged memory document records mode, sources and body",
    );
    let merged_path =
        memory::write_merged(&root, "研发助手", "2026-12-25_16-10-00", &merged_doc).unwrap();
    h.check(
        merged_path
            == root
                .join("研发助手")
                .join("20261225")
                .join("研发助手_2026-12-25_16-10-00.md")
            && fs::read_to_string(&merged_path).unwrap() == merged_doc,
        "merged memory is written into the bot folder's date subfolder",
    );
    let merged_second =
        memory::write_merged(&root, "研发助手", "2026-12-25_16-10-00", &merged_doc).unwrap();
    h.check(
        merged_second.ends_with("研发助手_2026-12-25_16-10-00-2.md"),
        "merged memories never overwrite earlier files",
    );
    let chat_block = memory::build_chat_memory_block(
        &root,
        &["研发助手/20261225/研发助手_2026-12-25_15-05-12.md".to_string()],
    );
    h.check(
        chat_block
            .as_ref()
            .map(|block| {
                block.contains("思维沉淀参考")
                    && block.contains("研发助手/20261225/研发助手_2026-12-25_15-05-12.md")
                    && block.contains("修复登录崩溃")
            })
            .unwrap_or(false),
        "chat memory block carries the selected memory path and full text",
    );
    h.check(
        memory::build_chat_memory_block(&root, &["../evil.md".to_string()]).is_err()
            && memory::build_chat_memory_block(
                &root,
                &["研发助手/20261225/missing.md".to_string()],
            )
            .is_err(),
        "chat memory block rejects traversal and missing files",
    );
    let delete_target = "研发助手/20261225/研发助手_2026-12-25_15-05-12.md";
    let deleted =
        memory::remove_file(&root, delete_target).is_ok() && !root.join(delete_target).exists();
    h.check(
        deleted
            && memory::remove_file(&root, "../evil.md").is_err()
            && memory::remove_file(&root, "研发助手/notes.txt").is_err(),
        "memory deletion removes only selected markdown files",
    );
    let report_root = h.root.join("report-multibyte-memory");
    fs::create_dir_all(report_root.join("测试 1 号/20261228")).unwrap();
    fs::write(
        report_root.join("测试 1 号/20261228/测试 1 号_2026-12-28_17-47-27.md"),
        "x",
    )
    .unwrap();
    fs::write(report_root.join("Pi 助手_2026-12-29.md"), "x").unwrap();
    let candidates = crate::report::collect_memory_candidates(&report_root);
    h.check(
        candidates.len() == 2
            && candidates.iter().any(|item| {
                item.key.contains("测试 1 号")
                    && item.date == crate::report::Date::new(2026, 12, 28).unwrap()
            })
            && candidates.iter().any(|item| {
                item.key.contains("Pi 助手")
                    && item.date == crate::report::Date::new(2026, 12, 29).unwrap()
            }),
        "multibyte memory file names do not panic when scanning 展示自我 candidates",
    );
}

/// 合并工作台五标签与直接返回对话的自检。
/// Self-checks for the unified studio workbench tabs and direct return to chat.
fn test_studio_window(h: &mut Harness) {
    use crate::StudioTab;
    h.check(
        crate::View::Studio.label() == "工作台",
        "combined studio view is labelled as the unified workbench",
    );
    let tabs = [
        StudioTab::Skills,
        StudioTab::Boss,
        StudioTab::Tasks,
        StudioTab::CliUpdates,
        StudioTab::Memory,
    ];
    let labels: HashSet<&str> = tabs.iter().map(|tab| tab.label()).collect();
    let ids: HashSet<&str> = tabs.iter().map(|tab| tab.id()).collect();
    h.check(
        labels.len() == 5
            && labels.contains("凝练精华")
            && labels.contains("展示自我")
            && labels.contains("任务队列")
            && labels.contains("CLI 更新")
            && labels.contains("思维沉淀")
            && ids.len() == 5,
        "workbench tabs cover all five merged modules with unique IDs",
    );
    h.check(
        crate::View::Chat.label() == "对话"
            && crate::View::Chat.label() != crate::View::Studio.label(),
        "returning to chat switches to a distinct chat view instead of a handle",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "工作台",
            "台",
            "凝练精华 · 展示自我 · 任务队列 · CLI 更新 · 思维沉淀",
            "← 返回对话",
            "排队 {} · 运行中 {}",
            "思维沉淀 · {} 个条目",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "unified workbench UI strings are all localized in English",
    );
}

/// CLI 版本更新监控自检（全部离线，不访问网络）。
/// Offline self-checks for CLI update monitoring.
/// 自检 CLI token 消耗解析、估算、色阶、账本聚合与弹窗文案。
/// Self-checks CLI token usage parsing, estimates, colour levels, ledger aggregation and pop-up strings.
fn test_usage_tracking(h: &mut Harness) {
    use crate::usage::{
        KEEP_DAYS, POPUP_DAYS, UsageFile, UsageSample, UsageScanner, color_level, parse_usage_line,
        today_key,
    };
    h.check(
        parse_usage_line(r#"{"type":"result","usage":{"input_tokens":1200,"output_tokens":340}}"#)
            .is_some_and(|s| !s.estimated && s.total() == 1540)
            && parse_usage_line(r#"{"usage":{"prompt_tokens":80,"completion_tokens":20}}"#)
                .is_some_and(|s| s.total() == 100)
            && parse_usage_line(r#"{"usage":{"inputTokens":10,"outputTokens":5}}"#)
                .is_some_and(|s| s.total() == 15)
            && parse_usage_line("input_tokens: 64 output_tokens: 16")
                .is_some_and(|s| s.total() == 80)
            && parse_usage_line(r#"{"tokensBefore":1000,"estimatedTokensAfter":1200}"#).is_none(),
        "real token usage parses from JSON and text while ignoring context hints",
    );
    let mut scanner = UsageScanner::new();
    let first = scanner
        .push("{\"type\":\"assistant\",\"usage\":{\"input_tokens\":10,\"output_tokens\":2}}\n");
    let middle = scanner.push("ordinary output\n");
    let tail = scanner.finish();
    h.check(
        first.is_some_and(|s| s.total() == 12 && !s.estimated)
            && middle.is_none()
            && tail.is_none(),
        "streaming usage scanner emits real samples only once per parsed line",
    );
    let estimate = UsageSample::estimate("你好abcd", "ok");
    h.check(
        estimate.estimated && estimate.input_tokens == 3 && estimate.output_tokens == 1,
        "token fallback estimate weights CJK and ASCII characters",
    );
    h.check(
        color_level(0, 1000) == 0
            && color_level(100, 1000) == 1
            && color_level(400, 1000) == 2
            && color_level(700, 1000) == 3
            && color_level(1000, 1000) == 4
            && (0..=4).map(crate::usage_level_color).collect::<Vec<_>>()
                == vec![0xFFFFFF, 0x9CA3AF, 0x22C55E, 0xF59E0B, 0xEF4444],
        "daily usage squares map five ascending colours from white to red",
    );
    let mut file = UsageFile::default();
    let today = today_key();
    file.record(
        &today,
        "bot1",
        "小平",
        "Pi",
        UsageSample::estimate("abcd", "ef"),
    );
    file.record(
        &today,
        "bot1",
        "小平",
        "Pi",
        UsageSample {
            input_tokens: 10,
            output_tokens: 5,
            estimated: false,
        },
    );
    file.record(
        &today,
        "bot2",
        "小石",
        "Claude",
        UsageSample::estimate("你好", "世界"),
    );
    let all = file.recent_days(POPUP_DAYS);
    let bot1 = file.bot_daily_totals("bot1", POPUP_DAYS);
    h.check(
        all.len() == POPUP_DAYS
            && all
                .last()
                .is_some_and(|cell| cell.total == 21 && cell.estimated && cell.level > 0)
            && bot1
                .last()
                .is_some_and(|cell| cell.total == 17 && !cell.estimated)
            && file.days.get(&today).is_some_and(|day| day.bots.len() == 2),
        "usage ledger aggregates per bot and per day with real samples overriding estimates",
    );
    let encoded = serde_json::to_string(&file).unwrap_or_default();
    let decoded: UsageFile = serde_json::from_str(&encoded).unwrap_or_default();
    h.check(
        decoded.version == crate::usage::USAGE_VERSION
            && decoded
                .days
                .get(&today)
                .is_some_and(|day| day.total() == 21),
        "usage ledger round-trips through versioned JSON",
    );
    let prev = std::env::var_os("ISME_CONFIG_DIR");
    let dir = h.root.join("usage-config");
    // Selftest runs sequentially; override env vars temporarily to isolate user config.
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &dir);
    }
    let mut saved = UsageFile::default();
    saved.record(
        &today,
        "bot1",
        "小平",
        "Pi",
        UsageSample {
            input_tokens: 7,
            output_tokens: 3,
            estimated: false,
        },
    );
    let save_ok = saved.save().is_ok();
    let loaded = UsageFile::load();
    let private_mode = std::fs::metadata(dir.join("usage.json"))
        .map(|meta| (meta.permissions().mode() & 0o777) == 0o600)
        .unwrap_or(false);
    unsafe {
        match prev.clone() {
            Some(value) => std::env::set_var("ISME_CONFIG_DIR", value),
            None => std::env::remove_var("ISME_CONFIG_DIR"),
        }
    }
    h.check(
        save_ok && private_mode && loaded.days.get(&today).is_some_and(|day| day.total() == 10),
        "usage ledger persists to private usage.json and reloads intact",
    );
    let stale_payload = serde_json::json!({
        "version": 1,
        "days": {
            "2000-01-01": {
                "bots": {
                    "old": {
                        "bot_name": "旧", "provider": "Pi",
                        "input_tokens": 99, "output_tokens": 1, "estimated": false, "runs": 1
                    }
                }
            },
            (today.clone()): {
                "bots": {
                    "bot1": {
                        "bot_name": "小平", "provider": "Pi",
                        "input_tokens": 7, "output_tokens": 3, "estimated": false, "runs": 1
                    }
                }
            }
        }
    })
    .to_string();
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &dir);
    }
    let write_ok = std::fs::write(dir.join("usage.json"), &stale_payload).is_ok();
    let reloaded = UsageFile::load();
    let disk_text = std::fs::read_to_string(dir.join("usage.json")).unwrap_or_default();
    unsafe {
        match prev {
            Some(value) => std::env::set_var("ISME_CONFIG_DIR", value),
            None => std::env::remove_var("ISME_CONFIG_DIR"),
        }
    }
    h.check(
        KEEP_DAYS == POPUP_DAYS
            && write_ok
            && !reloaded.days.contains_key("2000-01-01")
            && !disk_text.contains("2000-01-01")
            && reloaded
                .days
                .get(&today)
                .is_some_and(|day| day.total() == 10),
        "usage ledger clears records older than one month from disk on load",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "耗",
            "CLI Token 消耗",
            "全部合计",
            "估算",
            "{} · {} tokens",
            "近 {} 天共 {} tokens",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "usage pop-up UI strings are all localized in English",
    );
}

fn test_cli_updates(h: &mut Harness) {
    h.check(
        parse_version("1.11.0") == Some("1.11.0".into())
            && parse_version("opencode v2.6.7") == Some("2.6.7".into())
            && parse_version("Qoder CLI CN 1.2.5") == Some("1.2.5".into())
            && parse_version("0.2.2-rc.5") == Some("0.2.2-rc.5".into())
            && parse_version("no version").is_none(),
        "CLI version strings parse from common --version formats",
    );
    h.check(
        compare_versions("1.2.5", "1.2.6") == std::cmp::Ordering::Less
            && compare_versions("1.10.0", "1.9.9") == std::cmp::Ordering::Greater
            && compare_versions("1.2", "1.2.0") == std::cmp::Ordering::Equal
            && compare_versions("1.2.0", "1.2.0-rc.5") == std::cmp::Ordering::Greater,
        "CLI versions compare numerically with prerelease ordering",
    );
    h.check(
        parse_check_output("Update available: 1.2.5 -> 1.2.6") == Some("1.2.6".into())
            && parse_check_output("You are up to date").is_none(),
        "CLI self-check output extracts the latest version",
    );
    h.check(
        parse_pip_versions("Available versions: 0.80.1, 0.80.0") == Some("0.80.1".into()),
        "pip index output extracts the first available version",
    );
    h.check(
        version_source(Provider::Pi)
            == cli_update::VersionSource::Npm("@earendil-works/pi-coding-agent")
            && version_source(Provider::Qoder)
                == cli_update::VersionSource::CheckArgs("update --check")
            && version_source(Provider::Aider) == cli_update::VersionSource::Pip("aider-chat")
            && version_source(Provider::Custom) == cli_update::VersionSource::None,
        "version sources map providers to official registries or self-checks",
    );
    h.check(
        update_command(Provider::Pi, "pi") == "pi update --self"
            && update_command(Provider::Qoder, "qoderclicn") == "qoderclicn update"
            && update_command(Provider::OpenCode, "opencode") == "opencode upgrade"
            && update_command(Provider::WorkBuddy, "/Users/a/.local/bin/codebuddy")
                == "/Users/a/.local/bin/codebuddy update",
        "upgrade commands use native CLI update subcommands",
    );
    let target = UpdateTarget {
        provider: Provider::WorkBuddy,
        command: "codebuddy".into(),
    };
    let pending = UpdateStatus::pending(&target);
    h.check(
        pending.supported
            && !pending.checked
            && !pending.update_available
            && pending.update_command == "codebuddy update",
        "pending update status carries the upgrade command before checking",
    );
    let unsupported = cli_update::check_one(&UpdateTarget {
        provider: Provider::Custom,
        command: "my-cli".into(),
    });
    h.check(
        !unsupported.supported
            && unsupported.checked
            && !unsupported.update_available
            && unsupported.error.is_some(),
        "unsupported providers never claim an update is available",
    );
    let dedup = cli_update::check_targets(&[target.clone(), target.clone()]);
    h.check(
        dedup.len() == 1 && dedup[0].provider == Provider::WorkBuddy,
        "duplicate CLI targets are checked only once",
    );
    h.check(
        config::GlobalFile::default().auto_cli_update_check,
        "startup CLI update checking defaults to enabled",
    );

    let old = std::env::var_os("ISME_CONFIG_DIR");
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &h.root);
    }
    let legacy = config::config_dir().ok().map(|dir| {
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(
            dir.join("global.json"),
            r#"{"version":2,"default_cwd":"~"}"#,
        );
        config::load_global(&dir)
    });
    h.check(
        legacy.is_some_and(|file| {
            file.auto_cli_update_check && file.version == config::GLOBAL_VERSION
        }),
        "legacy global.json without the flag migrates to enabled auto-check",
    );
    unsafe {
        match old {
            Some(value) => std::env::set_var("ISME_CONFIG_DIR", value),
            None => std::env::remove_var("ISME_CONFIG_DIR"),
        }
    }
}

fn test_harness_modules(h: &mut Harness) {
    use crate::checkpoint;
    use crate::custom_cli;
    use crate::ipc;
    use crate::tasks;
    use crate::trigger;

    let old_config_dir = std::env::var_os("ISME_CONFIG_DIR");
    let old_checkpoint_dir = std::env::var_os("ISME_CHECKPOINT_DIR");
    let cfg = h.root.join("harness-cfg");
    let snaps = h.root.join("harness-snapshots");
    // 自检为单线程顺序执行，此处临时覆盖环境变量以隔离用户配置。
    // The selftest runs sequentially; override env vars temporarily to isolate user config.
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &cfg);
        std::env::set_var("ISME_CHECKPOINT_DIR", &snaps);
    }

    // 路径与权限 / Paths and private permissions
    h.check(
        tasks::tasks_path().is_ok_and(|p| p == cfg.join("tasks.json"))
            && ipc::socket_path().is_ok_and(|p| p == cfg.join("isme.sock")),
        "harness files follow the private config directory",
    );
    h.check(
        !tasks::format_time(1_800_000_000).is_empty()
            && trigger::format_date(trigger::local_fields(1_800_000_000)).len() == 10
            && trigger::format_clock(trigger::local_fields(1_800_000_000)).len() == 5
            && (0..60).contains(&trigger::local_fields(1_800_000_000).second),
        "harness time formatters produce readable labels",
    );

    // 持久化任务队列 / Persisted task queue
    let mut file = tasks::load_tasks(&cfg);
    h.check_eq(
        file.version,
        tasks::TASKS_VERSION,
        "tasks.json defaults to version 1",
    );
    let manual = tasks::enqueue(
        &mut file,
        tasks::NewTask {
            bot_id: "bot-1".to_string(),
            bot_name: "国平".to_string(),
            prompt: "检查项目".to_string(),
            speaker: "用户".to_string(),
            source: tasks::TaskSource::Manual,
            chain_used: Vec::new(),
            max_retries: 9,
        },
    );
    let notify = tasks::enqueue(
        &mut file,
        tasks::NewTask {
            bot_id: "bot-2".to_string(),
            bot_name: "日报助手".to_string(),
            prompt: "汇总日报".to_string(),
            speaker: "通知 · 国平".to_string(),
            source: tasks::TaskSource::Notify,
            chain_used: vec!["rule-1".to_string()],
            max_retries: 2,
        },
    );
    h.check(
        manual.status == tasks::TaskStatus::Queued
            && manual.max_retries == tasks::MAX_RETRIES
            && tasks::counts(&file).queued == 2,
        "task enqueue caps retries and counts queued tasks",
    );
    let restored = tasks::pending_notify_jobs(&file);
    h.check(
        restored.len() == 1
            && restored[0].task_id == notify.id
            && restored[0].source_name == "国平"
            && restored[0].chain_used == vec!["rule-1".to_string()],
        "pending notify jobs restore speaker and chain from disk",
    );
    h.check(
        tasks::start_by_id(&mut file, &manual.id)
            && !tasks::start_by_id(&mut file, &manual.id)
            && file.tasks[0].started_at.is_some(),
        "task start transitions queued to running exactly once",
    );
    tasks::sanitize(&mut file);
    h.check(
        file.tasks[0].status == tasks::TaskStatus::Queued
            && file.tasks[0].started_at.is_none()
            && file.tasks[0].error.is_empty(),
        "restart sanitization requeues interrupted running tasks",
    );
    h.check(
        tasks::finish_by_id(&mut file, &notify.id, tasks::TaskStatus::Done, "")
            && !tasks::retry_by_id(&mut file, &notify.id)
            && tasks::finish_by_id(&mut file, &manual.id, tasks::TaskStatus::Failed, "boom")
            && tasks::retry_by_id(&mut file, &manual.id)
            && file.tasks[0].retry_count == 1
            && file.tasks[0].error.is_empty(),
        "task finish and retry enforce terminal states and retry budget",
    );
    h.check(
        tasks::cancel_by_id(&mut file, &manual.id)
            && !tasks::cancel_by_id(&mut file, &manual.id)
            && tasks::counts(&file).cancelled == 1,
        "task cancellation is idempotent on terminal states",
    );
    h.check(
        tasks::save_tasks(&cfg, &file).is_ok()
            && fs::metadata(cfg.join("tasks.json"))
                .is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600)
            && tasks::load_tasks(&cfg).tasks.len() == 2,
        "tasks.json is saved privately and round-trips",
    );
    fs::write(cfg.join("tasks.json"), "{broken").unwrap();
    h.check(
        tasks::load_tasks(&cfg).tasks.is_empty()
            && fs::read_to_string(cfg.join("tasks.json")).unwrap() == "{broken",
        "corrupt tasks.json falls back to empty without overwriting",
    );
    h.check(
        !tasks::remove_by_id(&mut file, "missing")
            && tasks::remove_by_id(&mut file, &manual.id)
            && file.tasks.len() == 1,
        "task removal only deletes matching records",
    );
    for status in [
        tasks::TaskStatus::Queued,
        tasks::TaskStatus::Running,
        tasks::TaskStatus::Done,
        tasks::TaskStatus::Failed,
        tasks::TaskStatus::Cancelled,
    ] {
        let record = tasks::enqueue(
            &mut file,
            tasks::NewTask {
                bot_id: "bot-gone".to_string(),
                bot_name: "待删除".to_string(),
                prompt: "任务".to_string(),
                speaker: "用户".to_string(),
                source: tasks::TaskSource::Manual,
                chain_used: Vec::new(),
                max_retries: 0,
            },
        );
        if let Some(task) = file.tasks.iter_mut().find(|task| task.id == record.id) {
            task.status = status;
        }
    }
    let removed_ids = tasks::remove_for_bot(&mut file, "bot-gone");
    h.check(
        removed_ids.len() == 5
            && file.tasks.iter().all(|task| task.bot_id != "bot-gone")
            && file.tasks.iter().any(|task| task.id == notify.id),
        "deleting a bot removes all its task records regardless of status and keeps other bots' tasks",
    );

    // 定时任务与模板 / Schedules and templates
    let now = 1_800_000_000u64;
    h.check(
        trigger::validate_cron("0 9 * * 1-5").is_ok()
            && trigger::validate_cron("*/15 8-18 * * *").is_ok()
            && trigger::validate_cron("every:60").is_ok(),
        "cron validation accepts wildcards, steps, ranges and intervals",
    );
    h.check(
        trigger::validate_cron("").is_err()
            && trigger::validate_cron("every:0").is_err()
            && trigger::validate_cron("every:99999").is_err()
            && trigger::validate_cron("60 * * * *").is_err()
            && trigger::validate_cron("0 9 * *").is_err(),
        "cron validation rejects empty, out-of-range and malformed expressions",
    );
    let fields = trigger::LocalFields {
        year: 2026,
        month: 12,
        day: 26,
        hour: 9,
        minute: 0,
        second: 0,
        weekday: 5,
    };
    h.check(
        trigger::cron_matches("0 9 * * 1-5", fields)
            && trigger::cron_matches("0 9 * * 5", fields)
            && !trigger::cron_matches("0 9 * * 1-4", fields)
            && trigger::cron_matches("*/15 * * * *", fields),
        "cron matching respects weekday ranges and minute steps",
    );
    let expanded = trigger::render_prompt("日报 {date} 回顾 {yesterday} {time} {bot}", "国平", now);
    h.check(
        expanded.contains(&trigger::format_date(trigger::local_fields(now)))
            && expanded.contains(&trigger::format_date(trigger::local_fields(now - 86_400)))
            && expanded.contains(&trigger::format_clock(trigger::local_fields(now)))
            && expanded.contains("国平"),
        "template placeholders expand date, yesterday, clock and bot name",
    );
    let mut sched = trigger::SchedulesFile::default();
    sched.templates.push(trigger::TaskTemplate {
        id: "tpl-1".to_string(),
        name: "日报".to_string(),
        prompt: "生成 {date} 日报".to_string(),
        enabled: true,
        created_at: 0,
    });
    let mut daily = trigger::Schedule {
        id: "sch-1".to_string(),
        name: "每日日报".to_string(),
        bot_id: "bot-1".to_string(),
        template_id: "tpl-1".to_string(),
        prompt: "备用提示词".to_string(),
        cron: "0 9 * * *".to_string(),
        enabled: true,
        last_fired: 0,
        created_at: 0,
        catch_up: trigger::CATCH_UP_SKIP.to_string(),
    };
    trigger::arm_schedule(&mut daily, now);
    sched.schedules.push(daily);
    h.check(
        !trigger::is_due(&sched.schedules[0], now)
            && trigger::due_schedules(
                &sched,
                |id| (id == "bot-1").then(|| "国平".to_string()),
                now,
            )
            .is_empty(),
        "new schedules are armed and do not fire immediately",
    );
    let mut later = now + 86_400;
    let later_fields = trigger::local_fields(later);
    later =
        (later as i64 + ((9 - later_fields.hour) * 3600 - later_fields.minute * 60) as i64) as u64;
    let due = trigger::due_schedules(
        &sched,
        |id| (id == "bot-1").then(|| "国平".to_string()),
        later,
    );
    h.check(
        due.len() == 1
            && due[0].0 == "sch-1"
            && due[0].1.contains("生成 ")
            && due[0].1.contains("日报"),
        "due schedules expand their bound template",
    );
    trigger::mark_fired(&mut sched, "sch-1", later);
    h.check(
        trigger::minute_key(later) == trigger::minute_key(later + 30)
            && !trigger::is_due(&sched.schedules[0], later + 30),
        "minute guard prevents duplicate firings in the same minute",
    );
    sched.schedules[0].template_id = "missing".to_string();
    trigger::sanitize(&mut sched);
    h.check(
        sched.schedules[0].template_id.is_empty()
            && sched.version == trigger::SCHEDULES_VERSION
            && sched.templates[0].created_at > 0,
        "schedule sanitization clears invalid template references",
    );
    h.check(
        trigger::save_schedules(&cfg, &sched).is_ok()
            && trigger::load_schedules(&cfg).schedules.len() == 1,
        "schedules.json saves and loads cleanly",
    );

    // 检查点与回滚 / Checkpoints and rollback
    h.check(
        checkpoint::safe_rel("src/main.rs")
            && !checkpoint::safe_rel("../evil.rs")
            && !checkpoint::safe_rel("/abs/path")
            && !checkpoint::safe_rel(".hidden/file")
            && !checkpoint::safe_rel("a\\b")
            && !checkpoint::safe_rel("a\0b"),
        "checkpoint path validation rejects traversal and hidden segments",
    );
    h.check(
        checkpoint::hash_bytes(b"abc") == checkpoint::hash_bytes(b"abc")
            && checkpoint::hash_bytes(b"abc") != checkpoint::hash_bytes(b"abd"),
        "checkpoint hashing is stable and content-sensitive",
    );
    let workspace = h.root.join("harness-workspace");
    fs::create_dir_all(workspace.join("target")).unwrap();
    fs::create_dir_all(workspace.join(".git")).unwrap();
    fs::write(workspace.join("main.txt"), "v1").unwrap();
    fs::write(workspace.join("target/ignored.txt"), "skip").unwrap();
    fs::write(workspace.join(".git/HEAD"), "skip").unwrap();
    let mut cp = checkpoint::capture(&workspace, "bot-1", "国平", "修改前检查点").unwrap();
    h.check(
        cp.files.len() == 1 && cp.files[0].rel == "main.txt" && cp.git_head.is_empty(),
        "checkpoint capture skips hidden and heavy directories",
    );
    fs::write(workspace.join("main.txt"), "v2").unwrap();
    h.check(
        checkpoint::refresh_changes(&mut cp) == 1
            && cp.changed == vec!["已修改：main.txt".to_string()],
        "checkpoint diff detects modified files",
    );
    h.check(
        checkpoint::rollback(&mut cp).unwrap() == 1
            && fs::read_to_string(workspace.join("main.txt")).unwrap() == "v1"
            && cp.changed.is_empty()
            && cp.rolled_back_at.is_some(),
        "checkpoint rollback restores original file content",
    );
    let cp_other =
        checkpoint::capture(&workspace, "bot-2", "小王", "另一个机器人的检查点").unwrap();
    let mut cps = checkpoint::CheckpointsFile::default();
    cps.checkpoints.push(cp.clone());
    cps.checkpoints.push(cp_other.clone());
    h.check(
        checkpoint::save_checkpoints(&cfg, &cps).is_ok()
            && checkpoint::load_checkpoints(&cfg).checkpoints.len() == 2,
        "checkpoints.json saves and loads cleanly",
    );
    let (removed_ids, errors) = checkpoint::remove_for_bot(&mut cps, "bot-1");
    h.check(
        removed_ids == vec![cp.id.clone()]
            && errors.is_empty()
            && cps.checkpoints.len() == 1
            && cps.checkpoints[0].bot_id == "bot-2"
            && !snaps.join(&cp.id).exists()
            && snaps.join(&cp_other.id).exists(),
        "deleting a bot removes its checkpoints and snapshot directories",
    );
    h.check(
        checkpoint::save_checkpoints(&cfg, &cps).is_ok()
            && checkpoint::load_checkpoints(&cfg).checkpoints.len() == 1
            && checkpoint::load_checkpoints(&cfg).checkpoints[0].id == cp_other.id,
        "remaining checkpoints persist after bot deletion",
    );
    h.check(
        checkpoint::delete_checkpoint(&cp_other).is_ok() && !snaps.join(&cp_other.id).exists(),
        "checkpoint deletion removes its snapshot directory",
    );

    // 自定义 CLI 适配器 / Custom CLI adapter
    let mut spec = custom_cli::CustomCliSpec {
        id: String::new(),
        name: "MyCLI".to_string(),
        command: "mycli".to_string(),
        args_template: "-p {model} -- {prompt}".to_string(),
        prompt_mode: custom_cli::PromptMode::Arg,
        model_flag: "-p".to_string(),
        system_prompt_flag: String::new(),
        max_turns_flag: String::new(),
        supports_model: true,
        supports_system_prompt: false,
        supports_max_turns: false,
        created_at: 0,
    };
    h.check(
        custom_cli::validate_spec(&spec).is_ok()
            && custom_cli::validate_spec(&custom_cli::CustomCliSpec {
                name: String::new(),
                ..spec.clone()
            })
            .is_err()
            && custom_cli::validate_spec(&custom_cli::CustomCliSpec {
                command: "bad\ncmd".to_string(),
                ..spec.clone()
            })
            .is_err(),
        "custom CLI validation rejects empty fields and control characters",
    );
    let mut clis = custom_cli::CustomClisFile::default();
    clis.specs.push(spec.clone());
    clis.specs.push(spec.clone());
    custom_cli::sanitize(&mut clis);
    h.check(
        clis.specs.len() == 2
            && clis.specs[0].id != clis.specs[1].id
            && clis.specs[0].created_at > 0,
        "custom CLI sanitization repairs duplicate ids and timestamps",
    );
    h.check(
        custom_cli::save_custom_clis(&cfg, &clis).is_ok()
            && custom_cli::load_custom_clis(&cfg).specs.len() == 2,
        "custom_clis.json saves and loads cleanly",
    );
    spec.id = clis.specs[0].id.clone();
    h.check(
        custom_cli::find_spec(&spec.id).is_some_and(|found| found.command == "mycli")
            && custom_cli::find_spec("").is_none(),
        "custom CLI lookup finds specs by id from the config directory",
    );

    // 本机单实例 IPC / Local single-instance IPC
    h.check(
        ipc::help_text().contains("isme run")
            && ipc::help_text().contains("isme status")
            && ipc::help_text().contains("isme cancel"),
        "CLI help text lists the core subcommands",
    );
    h.check(
        ipc::dispatch_cli_args(&["--help".to_string()]) == Some(0)
            && ipc::dispatch_cli_args(&["run".to_string()]) == Some(2)
            && ipc::dispatch_cli_args(&["unknown".to_string()]).is_none(),
        "CLI argument dispatch handles help, usage errors and GUI args",
    );
    // Unix socket 路径长度受 SUN_LEN 限制，自检改用短临时目录。
    // Unix socket paths are bounded by SUN_LEN; use a short temporary directory in selftest.
    let short_cfg = std::env::temp_dir().join(format!("isme-ipc-{}", std::process::id()));
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &short_cfg);
    }
    let ipc_ok = ipc::start_listener().ok().and_then(|rx| {
        thread::spawn(move || {
            if let Ok(envelope) = rx.recv_blocking() {
                let _ = envelope.reply_tx.send_blocking(ipc::IpcResponse {
                    ok: true,
                    message: "pong · IsMe 在线".to_string(),
                });
            }
        });
        ipc::send_request(&ipc::IpcRequest {
            command: "ping".to_string(),
            bot: String::new(),
            prompt: String::new(),
            task_id: String::new(),
        })
        .ok()
    });
    h.check(
        ipc_ok.is_some_and(|reply| reply.ok && reply.message.contains("pong")),
        "local IPC round-trips a request and its reply over the socket",
    );
    unsafe {
        std::env::set_var("ISME_CONFIG_DIR", &cfg);
    }
    let _ = fs::remove_dir_all(&short_cfg);

    unsafe {
        match old_config_dir {
            Some(value) => std::env::set_var("ISME_CONFIG_DIR", value),
            None => std::env::remove_var("ISME_CONFIG_DIR"),
        }
        match old_checkpoint_dir {
            Some(value) => std::env::set_var("ISME_CHECKPOINT_DIR", value),
            None => std::env::remove_var("ISME_CHECKPOINT_DIR"),
        }
    }
}

/// 性能优化的等价性自检：快路径、预筛、缓存与并发管道。
/// Behaviour-equivalence checks for fast paths, pre-filtering, caching and pipe draining.
fn test_perf_optimizations(h: &mut Harness) {
    // Cleaner ASCII fast path must agree with chunked streaming on mixed text.
    let mixed = "hello 世界\u{1b}[31mred\u{1b}[0m\tA\r\nB\u{08}😀\u{85}Z";
    let expected = "hello 世界red  A\nB😀Z";
    let mut c = Cleaner::default();
    let once = c.clean(mixed);
    let mut c2 = Cleaner::default();
    let mut d = Utf8Decoder::default();
    let mut streamed = String::new();
    for chunk in mixed.as_bytes().chunks(5) {
        streamed.push_str(&c2.clean(&d.push(chunk)));
    }
    streamed.push_str(&c2.clean(&d.finish()));
    h.check_eq(
        once.as_str(),
        expected,
        "cleaner ASCII fast path matches expected output",
    );
    h.check_eq(
        streamed.as_str(),
        expected,
        "cleaner fast path matches chunked streaming",
    );

    // Utf8Decoder fast path for complete chunks, slow path for invalid bytes.
    let mut dec = Utf8Decoder::default();
    let full = "纯 ASCII 与中文 😀";
    h.check_eq(
        dec.push(full.as_bytes()).as_str(),
        full,
        "utf8 decoder fast path returns complete chunk",
    );
    h.check_eq(
        dec.push(&[0xFF, b'x']).as_str(),
        "\u{FFFD}x",
        "utf8 decoder slow path replaces invalid bytes",
    );

    // UsageScanner pre-filter and single-drain line processing.
    let mut scanner = UsageScanner::new();
    let mut input = String::new();
    for i in 0..120 {
        input.push_str(&format!(
            "{{\"type\":\"message\",\"index\":{i},\"text\":\"plain line\"}}\n"
        ));
    }
    input.push_str("{\"type\":\"result\",\"usage\":{\"input_tokens\":123,\"output_tokens\":45}}\n");
    let mut found = None;
    for chunk in input.as_bytes().chunks(97) {
        let text = std::str::from_utf8(chunk).unwrap();
        if let Some(sample) = scanner.push(text) {
            found = Some(sample);
        }
    }
    h.check(
        found.is_some_and(|s| !s.estimated && s.input_tokens == 123 && s.output_tokens == 45),
        "usage scanner pre-filter and batched drain find real usage",
    );
    h.check(
        parse_usage_line("{\"totalTokens\": 77}").is_some_and(|s| s.total() == 77),
        "usage pre-filter accepts camelCase totalTokens",
    );
    h.check(
        parse_usage_line("INPUT_TOKENS: 12 output_tokens: 34").is_some_and(|s| s.total() == 46),
        "usage pre-filter accepts uppercase INPUT_TOKENS",
    );
    h.check(
        parse_usage_line("tokens used: 9").is_some_and(|s| s.total() == 9),
        "usage pre-filter accepts plain-text tokens used",
    );
    h.check(
        parse_usage_line("{\"type\":\"message\",\"text\":\"no metrics here\"}").is_none(),
        "usage pre-filter rejects lines without usage keys",
    );

    // Lightweight diff counts must match full diff statistics.
    let samples = [
        ("a\nb\nc\n", "a\nx\nc\nd\n"),
        ("", "one\ntwo\nthree\n"),
        ("one\ntwo\n", ""),
        ("same\n", "same\n"),
    ];
    let consistent = samples.iter().all(|(old, new)| {
        let (adds, dels) = project::diff_counts(old, new);
        let full = project::diff_texts(old, new, 0);
        adds == full.adds && dels == full.dels
    });
    h.check(
        consistent,
        "diff_counts agrees with diff_texts on adds/dels",
    );

    // Cached highlighting matches uncached highlighting and reuses shared tokens.
    let src = "fn main() {\n    // 中文注释\n    let s = \"你好\";\n}\n";
    let first = highlight::highlight_cached("src/main.rs", src);
    let second = highlight::highlight_cached("src/main.rs", src);
    let direct = highlight::highlight("src/main.rs", src);
    h.check(
        *first == direct
            && std::ptr::eq(
                std::sync::Arc::as_ptr(&first),
                std::sync::Arc::as_ptr(&second),
            ),
        "highlight_cached matches uncached result and reuses cached tokens",
    );

    // A version probe producing >256 KB stdout must not block on the pipe.
    let script = write_executable(
        &h.root,
        "big-version-cli",
        "#!/bin/sh\necho 'mytool 9.9.9'\npython3 -c \"print('x' * 300000)\"\n",
    );
    let version = cli_update::local_version(Provider::Claude, script.to_str().unwrap());
    h.check(
        version
            .as_ref()
            .is_ok_and(|v| v.as_deref() == Some("9.9.9")),
        "version probe drains large stdout without pipe deadlock",
    );
}

fn test_token_saving(h: &mut Harness) {
    use crate::budget;

    // Pre-flight estimate splits fixed / Skills / memory / task and sums them.
    let estimate = budget::estimate_prompt("角色与系统提示词", "# Skills\n正文", 4_000, "完成任务");
    h.check(
        estimate.fixed > 0 && estimate.skills > 0 && estimate.memory > 0 && estimate.task > 0,
        "budget estimate splits all four context sources",
    );
    h.check_eq(
        estimate.total(),
        estimate.fixed + estimate.skills + estimate.memory + estimate.task,
        "budget total equals sum of parts",
    );
    h.check(
        estimate.summary().contains("预估输入"),
        "budget summary is formatted for the composer",
    );

    // Per-request and daily budget gates.
    let mut global = config::GlobalFile {
        max_request_input_tokens: 5,
        ..Default::default()
    };
    h.check(
        budget::check_manual_budget(&global, estimate).is_err(),
        "manual gate blocks requests over the per-request cap",
    );
    global.max_request_input_tokens = 0;
    h.check(
        budget::check_manual_budget(&global, estimate).is_ok(),
        "manual gate allows unlimited when cap is zero",
    );
    budget::apply_recommended(&mut global);
    h.check(
        global.lean_context
            && global.dedupe_requests
            && global.max_request_input_tokens == budget::RECOMMENDED_MAX_INPUT_TOKENS,
        "recommended preset enables lean context, dedupe and an input cap",
    );
    let mut usage_file = usage::UsageFile::default();
    usage_file.record(
        &usage::today_key(),
        "b1",
        "B1",
        "Pi",
        usage::UsageSample {
            input_tokens: 59_000,
            output_tokens: 0,
            estimated: false,
        },
    );
    global.daily_budget_tokens = 60_000;
    h.check(
        budget::check_auto_budget(&global, &usage_file, estimate).is_err(),
        "auto gate blocks when today's usage plus estimate exceeds daily budget",
    );
    global.daily_budget_tokens = 0;
    h.check(
        budget::check_auto_budget(&global, &usage_file, estimate).is_ok(),
        "auto gate allows unlimited daily budget",
    );

    // Lean Skills manifest keeps names, descriptions and paths but not the body.
    let skill = skills::Skill {
        id: "abcdef123456".to_string(),
        name: "测试精华".to_string(),
        description: "一句话说明用途".to_string(),
        content: "非常长的正文内容不应该被注入".to_string(),
        source_bot: "B1".to_string(),
        provider: Provider::Pi,
        created_at: 0,
        message_count: 2,
        enabled: true,
        refined_by: "local".to_string(),
    };
    let manifest = budget::skill_manifest_block(
        std::slice::from_ref(&skill),
        std::slice::from_ref(&skill.id),
    )
    .unwrap_or_default();
    h.check(
        manifest.contains("测试精华")
            && manifest.contains("SKILL.md")
            && !manifest.contains("非常长的正文内容不应该被注入"),
        "lean Skills manifest includes path and omits full body",
    );
    h.check(
        budget::skill_manifest_block(std::slice::from_ref(&skill), &["other".to_string()])
            .is_none(),
        "lean Skills manifest skips unselected skills",
    );

    // Lean memory excerpt block injects a head excerpt and absolute path.
    let mem_root = h.root.join("token-saving-mem");
    fs::create_dir_all(&mem_root).unwrap();
    let body = "第一行摘要\n第二行摘要\n".repeat(200);
    fs::write(mem_root.join("a.md"), &body).unwrap();
    let rels = vec!["a.md".to_string()];
    let excerpt = memory::build_chat_memory_excerpt_block(&mem_root, &rels, 60).unwrap();
    h.check(
        excerpt.contains("第一行摘要")
            && excerpt.contains("完整文件：")
            && !excerpt.contains(&body),
        "lean memory block injects an excerpt and absolute path",
    );
    h.check(
        memory::estimate_chat_memory_bytes(&mem_root, &rels, true)
            < memory::estimate_chat_memory_bytes(&mem_root, &rels, false),
        "lean memory byte estimate is smaller than full estimate",
    );

    // Cost presets map to provider-specific effort and bounded max turns.
    let mut bot = BotConfig::default_for(Provider::Claude);
    h.check(
        budget::apply_cost_preset(&mut bot, budget::COST_PRESET_FRUGAL)
            && bot.thinking == "low"
            && bot.max_turns == "8",
        "frugal preset selects low effort and 8 turns",
    );
    h.check(
        budget::apply_cost_preset(&mut bot, budget::COST_PRESET_BALANCED)
            && bot.thinking == "medium"
            && bot.max_turns == "25",
        "balanced preset selects medium effort and 25 turns",
    );
    h.check(
        budget::apply_cost_preset(&mut bot, budget::COST_PRESET_STRONG)
            && bot.thinking == "max"
            && bot.max_turns.is_empty(),
        "strong preset selects max effort and unlimited turns",
    );

    // Duplicate submit suppression respects window, bot, prompt and cwd.
    let mut recent = Vec::new();
    budget::push_recent(
        &mut recent,
        budget::RecentSubmit {
            bot_id: "b1".into(),
            prompt: "hello".into(),
            cwd: "/tmp".into(),
            at: 100,
        },
        100,
        budget::DEDUPE_WINDOW_SECS,
    );
    h.check(
        budget::is_duplicate(
            &recent,
            "b1",
            "hello",
            "/tmp",
            102,
            budget::DEDUPE_WINDOW_SECS,
        ),
        "duplicate suppression detects identical recent submission",
    );
    h.check(
        !budget::is_duplicate(
            &recent,
            "b2",
            "hello",
            "/tmp",
            102,
            budget::DEDUPE_WINDOW_SECS,
        ),
        "duplicate suppression distinguishes bots",
    );
    h.check(
        !budget::is_duplicate(
            &recent,
            "b1",
            "hello",
            "/tmp",
            106,
            budget::DEDUPE_WINDOW_SECS,
        ),
        "duplicate suppression expires after the window",
    );
    for i in 0..(budget::MAX_RECENT_SUBMITS + 10) {
        budget::push_recent(
            &mut recent,
            budget::RecentSubmit {
                bot_id: "b1".into(),
                prompt: format!("p{i}"),
                cwd: "/tmp".into(),
                at: 200 + i as u64,
            },
            200 + i as u64,
            60,
        );
    }
    h.check(
        recent.len() <= budget::MAX_RECENT_SUBMITS,
        "recent submission history stays bounded",
    );

    // Internal distillation trims long transcripts while keeping the opening topic.
    let messages: Vec<TranscriptMessage> = (0..40)
        .map(|i| TranscriptMessage {
            is_user: i % 2 == 0,
            content: format!("消息 {i}：{}", "字".repeat(200)),
        })
        .collect();
    let trimmed = budget::trim_transcript(
        &messages,
        budget::DISTILL_MAX_MESSAGES,
        budget::DISTILL_MAX_CHARS,
    );
    h.check(
        trimmed.len() <= budget::DISTILL_MAX_MESSAGES + 1
            && trimmed[0].content.contains("消息 0")
            && trimmed
                .last()
                .is_some_and(|m| m.content.contains("消息 39")),
        "transcript trim keeps opening topic and recent tail",
    );
    let prompt = skills::build_distill_prompt_budgeted("B1", Provider::Pi, &messages);
    let raw_chars: usize = messages.iter().map(|m| m.content.chars().count()).sum();
    h.check(
        prompt.chars().count() < raw_chars
            && prompt.contains("共 40 条消息")
            && !prompt.contains("已发送 40 条"),
        "budgeted distill prompt is smaller than the full transcript prompt",
    );

    // global.json persists the new token-saving fields.
    let global_dir = h.root.join("global-budget");
    fs::create_dir_all(&global_dir).unwrap();
    let mut saved = config::GlobalFile {
        lean_context: true,
        dedupe_requests: true,
        max_request_input_tokens: 42_000,
        daily_budget_tokens: 120_000,
        internal_bot_id: "  bot-1  ".to_string(),
        ..Default::default()
    };
    config::save_global(&global_dir, &mut saved).unwrap();
    let loaded = config::load_global(&global_dir);
    h.check(
        loaded.lean_context
            && loaded.dedupe_requests
            && loaded.max_request_input_tokens == 42_000
            && loaded.daily_budget_tokens == 120_000
            && loaded.internal_bot_id == "bot-1",
        "global settings persist token-saving policies",
    );
}

/// 自检超时与定时补偿、内部消耗与费用、备份迁移、Markdown、搜索与双语词典。
/// Self-checks timeouts, schedule catch-up, internal cost accounting, backups, Markdown, search and the English dictionary.
fn test_reliability_and_experience(h: &mut Harness) {
    use crate::backup::{self, BackupOptions};
    use crate::budget;
    use crate::markdown::{self, Block};
    use crate::search;
    use crate::trigger;

    // Bot timeout and global cost fields are clamped and persisted.
    let mut bots = config::default_state();
    let mut bot = BotConfig::default_for(Provider::Pi);
    bot.timeout_secs = config::MAX_BOT_TIMEOUT_SECS + 999;
    bots.bots.push(bot);
    bots = config::normalize(bots);
    h.check_eq(
        bots.bots[0].timeout_secs,
        config::MAX_BOT_TIMEOUT_SECS,
        "bot timeout is clamped to one day",
    );
    let mut global = config::GlobalFile {
        input_price_per_million: -3.0,
        output_price_per_million: f64::NAN,
        daily_cost_budget: 1e12,
        ..Default::default()
    };
    config::sanitize_global_in_place(&mut global);
    h.check(
        global.input_price_per_million == 0.0
            && global.output_price_per_million == 0.0
            && global.daily_cost_budget.is_finite()
            && config::GLOBAL_VERSION == 5,
        "global cost fields sanitise negative, NaN and extreme values",
    );

    // A real slow fake CLI is killed on timeout and reports timed_out = true.
    let timeout_dir = h.root.join("timeout");
    fs::create_dir_all(&timeout_dir).unwrap();
    let slow = write_executable(&timeout_dir, "slow-cli", "#!/bin/sh\nsleep 30\n");
    let inv = Invocation {
        program: slow,
        args: vec![],
        prompt_arg: true,
        stdin_prompt: false,
        cwd: timeout_dir.clone(),
        envs: vec![],
        stream: crate::stream::StreamFormat::Plain,
        remote: None,
        timeout_secs: 1,
    };
    let (rx, _control) = runner::spawn_run(&inv, "slow task").expect("spawn slow CLI");
    let rx = spawn_collector(rx);
    let mut timed_out = false;
    let mut finished = false;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(RunEvent::Finished { timed_out: yes, .. }) => {
                timed_out = yes;
                finished = true;
                break;
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    h.check(
        finished && timed_out,
        "per-bot timeout terminates the process group and marks timed_out",
    );

    // Cron catch-up policies: skip / once / all, bounded by MAX_CATCH_UP_RUNS.
    let mut schedules = trigger::SchedulesFile::default();
    let make_schedule = |id: &str, policy: &str, last_fired: u64| trigger::Schedule {
        id: id.into(),
        name: id.into(),
        bot_id: "b1".into(),
        template_id: String::new(),
        prompt: "daily".into(),
        cron: "0 9 * * *".into(),
        enabled: true,
        last_fired,
        created_at: 0,
        catch_up: policy.into(),
    };
    schedules.schedules.push(make_schedule(
        "s-skip",
        trigger::CATCH_UP_SKIP,
        1_700_000_000,
    ));
    for (id, policy) in [
        ("s-once", trigger::CATCH_UP_ONCE),
        ("s-all", trigger::CATCH_UP_ALL),
    ] {
        schedules
            .schedules
            .push(make_schedule(id, policy, 1_700_000_000));
    }
    let now = 1_700_000_000 + 3 * 86_400 + 3_600;
    let hits = trigger::catch_up_schedules(&schedules, |_| Some("B1".into()), now);
    h.check(
        hits.iter().all(|(id, _, _)| id != "s-skip")
            && hits.iter().filter(|(id, _, _)| id == "s-once").count() == 1
            && hits.iter().filter(|(id, _, _)| id == "s-all").count() == 3,
        "cron catch-up honours skip/once/all policies and skips unarmed schedules",
    );
    trigger::sanitize(&mut schedules);
    h.check(
        trigger::SCHEDULES_VERSION == 2
            && schedules.schedules.iter().all(|s| {
                [
                    trigger::CATCH_UP_SKIP,
                    trigger::CATCH_UP_ONCE,
                    trigger::CATCH_UP_ALL,
                ]
                .contains(&s.catch_up.as_str())
            }),
        "schedule catch-up values normalise to a known policy",
    );

    // Internal task usage, calibration, daily cost and the auto cost gate.
    let mut usage = usage::UsageFile::default();
    let today = usage::today_key();
    usage.record(
        &today,
        "b1",
        "B1",
        "Pi",
        usage::UsageSample {
            input_tokens: 1_000_000,
            output_tokens: 100_000,
            estimated: false,
        },
    );
    usage.record_internal(
        &today,
        "b1",
        "B1",
        "Pi",
        usage::UsageSample {
            input_tokens: 500_000,
            output_tokens: 50_000,
            estimated: false,
        },
    );
    for _ in 0..3 {
        usage.record_calibration(400, 1_000);
    }
    h.check(
        usage::calibration_ratio(&usage) > 1.0
            && usage::estimate_tokens_calibrated("你好abcd", usage::calibration_ratio(&usage))
                > usage::estimate_tokens("你好abcd")
            && (usage.today_cost(3.0, 15.0) - 6.75).abs() < 1e-6,
        "internal usage, calibration ratio and cost estimate include internal tokens",
    );
    let cells = usage.recent_days(usage::POPUP_DAYS);
    h.check(
        cells.len() == usage::POPUP_DAYS
            && cells
                .last()
                .is_some_and(|c| c.internal_total == 550_000 && c.total == 1_650_000),
        "30-day usage cells include internal tasks in the daily total",
    );
    let mut cost_global = config::GlobalFile {
        input_price_per_million: 3.0,
        output_price_per_million: 15.0,
        daily_cost_budget: 5.0,
        ..Default::default()
    };
    h.check(
        budget::check_auto_cost_budget(&cost_global, &usage).is_err(),
        "auto cost gate blocks when today's estimated cost exceeds the budget",
    );
    cost_global.daily_cost_budget = 20.0;
    h.check(
        budget::check_auto_cost_budget(&cost_global, &usage).is_ok(),
        "auto cost gate allows when under the budget",
    );

    // Backup export / import round-trip with checksum verification.
    let backup_root = h.root.join("backup-root");
    fs::create_dir_all(backup_root.join("skill")).unwrap();
    fs::create_dir_all(backup_root.join("memory")).unwrap();
    fs::write(backup_root.join("bots.json"), "{\"version\":8}").unwrap();
    fs::write(backup_root.join("skill/SKILL.md"), "# Demo").unwrap();
    fs::write(backup_root.join("memory/m.md"), "memory").unwrap();
    let archive = h.root.join("backup.ismebak");
    let exported = backup::export_backup(
        &backup_root,
        &archive,
        BackupOptions {
            include_memory: true,
            ..Default::default()
        },
    )
    .expect("export backup");
    fs::write(backup_root.join("bots.json"), "{}").unwrap();
    fs::remove_file(backup_root.join("skill/SKILL.md")).unwrap();
    let imported = backup::import_backup(&archive, &backup_root).expect("import backup");
    h.check(
        exported.files == 3
            && imported.files == 3
            && fs::read_to_string(backup_root.join("bots.json")).unwrap() == "{\"version\":8}"
            && fs::read_to_string(backup_root.join("skill/SKILL.md")).unwrap() == "# Demo"
            && fs::read_to_string(backup_root.join("memory/m.md")).unwrap() == "memory"
            && fs::read_dir(backup_root.join("backup")).is_ok_and(|mut d| d.next().is_some()),
        "backup export/import restores files and leaves a pre-import snapshot",
    );
    h.check(
        backup::validate_rel("skill/SKILL.md").is_ok()
            && backup::validate_rel("../escape").is_err()
            && backup::validate_rel("/abs").is_err(),
        "backup paths reject traversal and absolute paths",
    );
    let mut broken = fs::read(&archive).unwrap();
    let last = broken.len() - 1;
    broken[last] ^= 0xFF;
    fs::write(h.root.join("broken.ismebak"), &broken).unwrap();
    h.check(
        backup::import_backup(&h.root.join("broken.ismebak"), &backup_root).is_err(),
        "backup import rejects checksum corruption",
    );

    // Lightweight Markdown rendering, search helper and dictionary invariants.
    let blocks =
        markdown::parse("# Title\n\n- one\n- two\n\n> quote\n\n```\ncode\n```\n\n---\n\npara");
    h.check(
        matches!(blocks.first(), Some(Block::Heading { level: 1, text }) if text == "Title")
            && blocks
                .iter()
                .filter(|b| matches!(b, Block::Bullet(_)))
                .count()
                == 2
            && blocks.iter().any(|b| matches!(b, Block::Quote(_)))
            && blocks.iter().any(|b| matches!(b, Block::Code(_)))
            && blocks.iter().any(|b| matches!(b, Block::Rule))
            && blocks.iter().any(|b| matches!(b, Block::Paragraph(_))),
        "Markdown parser covers headings, bullets, quotes, code, rules and paragraphs",
    );
    h.check(
        markdown::parse(&format!("{}\n", "x".repeat(100_000))).len() <= markdown::MAX_BLOCKS,
        "Markdown parser caps block count for large output",
    );
    h.check(
        search::matches("PI", "Pi assistant")
            && !search::matches("codex", "Pi assistant")
            && search::preview("abcdefghij", 4) == "abcd…",
        "global search matches case-insensitively and produces short previews",
    );
    let prepared = search::Query::new("PI").expect("prepared query");
    let literal = search::Query::new("发布").expect("literal query");
    h.check(
        prepared.matches("Pi assistant")
            && !prepared.matches("Codex assistant")
            && literal.matches("今晚发布新版本")
            && !literal.matches("今晚休息")
            && search::Query::new("   ").is_none()
            && search::preview("  第一行\n\n 第二行\t第三行 ", 100) == "第一行 第二行 第三行",
        "prepared search query reuses lowercase needle and preview collapses whitespace in one pass",
    );
    h.check(
        crate::tail_summary("前缀-abcdef-后缀", 3) == "…-后缀"
            && crate::tail_summary("短文本", 100) == "短文本"
            && crate::tail_summary("abc", 3) == "abc",
        "tail summary keeps the trailing character budget without padding short text",
    );
    let image_attachment = crate::ChatAttachment {
        path: std::path::PathBuf::from("/tmp/pic.PNG"),
        is_image: crate::is_chat_image_path(std::path::Path::new("/tmp/pic.PNG")),
        size: 12,
    };
    let file_attachment = crate::ChatAttachment {
        path: std::path::PathBuf::from("/tmp/说明.pdf"),
        is_image: crate::is_chat_image_path(std::path::Path::new("/tmp/说明.pdf")),
        size: 8,
    };
    let with_attachments = crate::build_chat_prompt_with_attachments(
        " 看下 ",
        std::slice::from_ref(&image_attachment),
    );
    let attachment_only = crate::build_chat_prompt_with_attachments(
        "   ",
        &[image_attachment.clone(), file_attachment.clone()],
    );
    h.check(
        image_attachment.is_image
            && !file_attachment.is_image
            && with_attachments == "看下\n\n[附件]\n- 图片：pic.PNG（/tmp/pic.PNG）"
            && attachment_only.starts_with("请查看并处理以下附件：\n\n[附件]\n")
            && attachment_only.contains("- 图片：pic.PNG（/tmp/pic.PNG）")
            && attachment_only.contains("- 文件：说明.pdf（/tmp/说明.pdf）")
            && crate::build_chat_prompt_with_attachments("纯文本", &[]) == "纯文本",
        "chat attachments are classified and appended to the prompt as local paths",
    );
    let pasted_image = gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![1, 2, 3, 4]);
    let image_media = crate::input::PastedMedia::from_entries(
        gpui::ClipboardItem::new_image(&pasted_image).entries(),
    );
    let path_media =
        crate::input::PastedMedia::from_entries(&[gpui::ClipboardEntry::ExternalPaths(
            gpui::ExternalPaths(vec![PathBuf::from("/tmp/copied.png")].into_iter().collect()),
        )]);
    let text_media = crate::input::PastedMedia::from_entries(
        gpui::ClipboardItem::new_string("纯文本".to_string()).entries(),
    );
    h.check(
        !image_media.is_empty()
            && image_media.images.len() == 1
            && image_media.images[0].format == gpui::ImageFormat::Png
            && image_media.images[0].bytes == vec![1, 2, 3, 4]
            && path_media.paths == vec![PathBuf::from("/tmp/copied.png")]
            && path_media.images.is_empty()
            && text_media.is_empty(),
        "clipboard media extraction separates images, copied files and plain text",
    );
    let attach_dir = h.root.join("pasted-attachments");
    let saved_first = config::save_pasted_image(&attach_dir, b"png-bytes", "PNG");
    let saved_second = config::save_pasted_image(&attach_dir, b"<svg/>", "svg");
    h.check(
        saved_first.is_ok()
            && saved_second.is_ok()
            && saved_first.as_ref().unwrap() != saved_second.as_ref().unwrap()
            && saved_first
                .as_ref()
                .unwrap()
                .extension()
                .and_then(|ext| ext.to_str())
                == Some("png")
            && saved_second
                .as_ref()
                .unwrap()
                .extension()
                .and_then(|ext| ext.to_str())
                == Some("svg")
            && fs::read(saved_first.as_ref().unwrap()).unwrap() == b"png-bytes"
            && fs::read(saved_second.as_ref().unwrap()).unwrap() == b"<svg/>"
            && fs::metadata(saved_first.as_ref().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777
                == 0o600
            && fs::metadata(&attach_dir).unwrap().permissions().mode() & 0o777 == 0o700
            && saved_first
                .as_ref()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("pasted-"),
        "pasted images save into the private attachment directory with unique names",
    );
    let keys: Vec<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    let unique: HashSet<&str> = keys.iter().copied().collect();
    h.check(
        keys.len() == unique.len() && keys == sorted_copy(&keys),
        "English dictionary is unique and sorted by Unicode code point",
    );
    let required = [
        "单任务超时（秒）",
        "超时（{} 秒）· {}",
        "错过补偿：{}（点击切换）",
        "不补跑",
        "补最近一次",
        "补最多 5 次",
        "今日已消耗 {} tokens（含内部任务 {}，含估算值）。",
        "估算费用 {}",
        "输入单价（¥ / 百万 tokens）",
        "输出单价（¥ / 百万 tokens）",
        "每日费用预算（¥）",
        "备份与迁移",
        "导出备份",
        "导入并恢复",
        "确认导入",
        "多行编辑",
        "已填入多行文本，点击所在页面的「保存」后生效。",
        "全局搜索",
        "导出对话",
        "打开路径",
        "已打开导出路径 {}",
        "打开导出路径失败：{}",
        "尚未导出对话，请先点击「导出对话」。",
        "所属群聊",
        "已保存到磁盘，并已调整所属群聊。",
        "无法调整所属群聊：{}",
        "机器人设置：不加入群聊",
        "机器人设置：选择群聊 {}",
        "创建群聊",
        "聊天文件打开",
        "记录文件较大，仅展示最近部分内容；点击「聊天文件打开」查看完整文件。",
        "再次点击群聊「{}」的删除按钮，将移除该群聊、~/.isme/chat/{}.md 与 ~/.isme/memory/{}/{}.md；群内机器人会保留并回到「未加入群聊」。",
        "已删除群聊「{}」、~/.isme/chat/{}.md 与 ~/.isme/memory/{}/{}.md；{} 位机器人已回到「未加入群聊」。",
        "目录扫描达到条目 / 耗时上限，部分深层文件未显示；可缩小工作目录后刷新。",
        "再次点击“{}”将移除「{}」、它的聊天记录、任务队列中的所有相关任务以及检查点与回滚快照。",
        crate::group_task::CLAIM_REPLY,
        "写入群聊思维沉淀失败：{}",
        "删除群聊思维沉淀失败：{}",
        "附件",
        "图片",
        "请查看并处理以下附件：",
        "选择要上传的文件或图片（可多选）",
        "当前机器人通过 SSH 在远程主机运行，暂不支持上传本机文件或图片。",
        "无法读取附件：{}",
        "不是普通文件：{}",
        "附件超过 64 MB 上限：{}",
        "最多上传 10 个附件。",
        "已添加 {} 个附件。",
        "当前群聊的机器人都通过 SSH 在远程主机运行，暂不支持上传本机文件或图片。",
        "保存粘贴图片失败：{}",
        "Enter 发送到群里 · 空闲机器人竞争接单，执行完毕后在群里回复；@机器人名 可定向派活 · 支持粘贴图片",
    ];
    h.check(
        required.iter().all(|key| unique.contains(key)),
        "reliability and experience UI strings are all localized in English",
    );

    // Status-bar icon, menu actions and Dock visibility policy.
    let tags: HashSet<isize> = crate::menubar::MENU_ACTIONS
        .iter()
        .map(|action| crate::menubar::action_tag(*action))
        .collect();
    h.check(
        crate::menubar::MENU_ACTIONS.len() == 7
            && tags.len() == 7
            && crate::menubar::MENU_ACTIONS.iter().all(|action| {
                crate::menubar::action_from_tag(crate::menubar::action_tag(*action))
                    == Some(*action)
            })
            && crate::menubar::action_from_tag(99).is_none(),
        "status-bar menu actions map uniquely to Objective-C tags",
    );
    let icon = crate::menubar::icon_rgba();
    let opaque = icon
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] == 255)
        .count();
    let transparent = icon
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] == 0)
        .count();
    h.check(
        icon.len() == crate::menubar::ICON_SIZE * crate::menubar::ICON_SIZE * 4
            && opaque > 40
            && transparent > 40,
        "status-bar template icon has transparent background and visible glyph",
    );
    let labels_shown = crate::menubar_labels(false);
    let labels_hidden = crate::menubar_labels(true);
    h.check(
        labels_shown.len() == crate::menubar::MENU_ACTIONS.len()
            && labels_hidden.len() == labels_shown.len()
            && labels_shown[5] == "隐藏 Dock 图标"
            && labels_hidden[5] == "显示 Dock 图标"
            && labels_shown[..5] == labels_hidden[..5],
        "status-bar menu labels follow the Dock visibility state",
    );
    let menus_shown = crate::app_menus(false);
    let menus_hidden = crate::app_menus(true);
    h.check(
        menus_shown.len() == 2
            && menus_hidden.len() == 2
            && menus_shown[0].items.len() == 3
            && menus_shown[1].items.len() == 6,
        "native application menu exposes Dock toggle and chat commands",
    );
    let dock_cfg = h.root.join("dock-global");
    fs::create_dir_all(&dock_cfg).unwrap();
    let mut global = config::GlobalFile {
        hide_dock_icon: true,
        ..Default::default()
    };
    config::save_global(&dock_cfg, &mut global).expect("save global with hide_dock_icon");
    h.check(
        config::load_global(&dock_cfg).hide_dock_icon
            && !config::GlobalFile::default().hide_dock_icon,
        "hide_dock_icon persists in global.json and defaults to visible",
    );
    let menu_keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "Dock 与菜单栏",
            "隐藏 Dock 图标",
            "显示 Dock 图标",
            "退出 IsMe",
            "打开对话",
            "打开工作台",
        ]
        .iter()
        .all(|key| menu_keys.contains(key)),
        "status-bar and native menu strings are all localized in English",
    );
}

/// 校验黎明曙光色盲友好主题的配置、旧主题值迁移、蓝橙状态色、静态晨光带与英文词典覆盖。
/// Checks the Dawnlight colour-blind-friendly theme config, legacy migration, blue/orange state colours, static ribbon and translations.
fn test_dawnlight_theme(h: &mut Harness) {
    let ui = h.root.join("dawn-ui");
    fs::create_dir_all(&ui).unwrap();
    let prefs = config::UiFile {
        theme: config::Theme::Dawn,
        ..Default::default()
    };
    config::save_ui(&ui, &prefs).expect("save dawn ui.json");
    h.check(
        config::Theme::default() == config::Theme::Rainbow
            && config::load_ui(&ui).theme == config::Theme::Dawn
            && serde_json::to_string(&config::Theme::Dawn).unwrap() == "\"dawn\""
            && serde_json::from_str::<config::Theme>("\"light\"").unwrap() == config::Theme::Dawn
            && serde_json::from_str::<config::Theme>("\"dark\"").unwrap() == config::Theme::Dawn,
        "rainbow is the default theme and legacy light/dark values migrate to dawn",
    );
    let dawn = crate::palette_for(config::Theme::Dawn);
    let warp = crate::palette_for(config::Theme::Warp);
    let rainbow = crate::palette_for(config::Theme::Rainbow);
    h.check(
        dawn.dawn
            && !dawn.warp
            && !dawn.rainbow
            && !warp.dawn
            && !rainbow.dawn
            && dawn.paper != warp.paper
            && dawn.paper != rainbow.paper
            && dawn.ink != dawn.paper
            && dawn.accent != dawn.accent_ink
            && dawn.accent == 0x0066A8
            && dawn.danger == 0xC45600
            && dawn.ok_soft != dawn.danger_soft
            && dawn.ok_line != dawn.danger_line,
        "dawn palette uses colour-blind-friendly Okabe-Ito blue/orange state colours",
    );
    let tokens = [
        TokenKind::Plain,
        TokenKind::Comment,
        TokenKind::String,
        TokenKind::Keyword,
        TokenKind::Number,
        TokenKind::Type,
        TokenKind::Function,
        TokenKind::Macro,
        TokenKind::Punctuation,
        TokenKind::Heading,
    ];
    let dawn_colors: HashSet<u32> = tokens
        .iter()
        .map(|t| t.color(config::Theme::Dawn))
        .collect();
    h.check(
        dawn_colors.len() == tokens.len()
            && TokenKind::Plain.color(config::Theme::Dawn)
                != TokenKind::Plain.color(config::Theme::Warp),
        "dawn syntax highlighting uses ten distinct theme-specific colours",
    );
    let stops: HashSet<u32> = crate::DAWN_STOPS.iter().copied().collect();
    h.check(
        crate::DAWN_STOPS.len() == 6
            && stops.len() == 6
            && crate::DAWN_STOPS.iter().all(|&c| c <= 0xFFFFFF),
        "static dawn horizon has six distinct in-range Okabe-Ito colour stops",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "黎明曙光",
            "色盲友好蓝橙配色，不依赖红绿区分状态，静态无动画开销",
        ]
        .iter()
        .all(|key| keys.contains(key))
            && !keys.contains("光亮")
            && !keys.contains("深色"),
        "dawnlight strings are localized and retired light/dark entries are removed",
    );
}

/// 校验星空跃迁主题的配置、调色板、静态星点与英文词典覆盖。
/// Checks the Starfield Warp theme config, palette, static starfield and English translation.
fn test_starfield_warp_theme(h: &mut Harness) {
    let ui = h.root.join("warp-ui");
    fs::create_dir_all(&ui).unwrap();
    let prefs = config::UiFile {
        theme: config::Theme::Warp,
        ..Default::default()
    };
    config::save_ui(&ui, &prefs).expect("save warp ui.json");
    h.check(
        config::load_ui(&ui).theme == config::Theme::Warp
            && serde_json::to_string(&config::Theme::Warp).unwrap() == "\"warp\"",
        "warp theme persists in ui.json and serializes as warp",
    );
    let dawn = crate::palette_for(config::Theme::Dawn);
    let warp = crate::palette_for(config::Theme::Warp);
    h.check(
        warp.warp
            && !dawn.warp
            && warp.paper != dawn.paper
            && warp.ink != warp.paper
            && warp.accent != warp.accent_ink
            && warp.accent == 0x6CE3D8,
        "warp palette has distinct deep-space background and aurora-aqua accent",
    );
    let tokens = [
        TokenKind::Plain,
        TokenKind::Comment,
        TokenKind::String,
        TokenKind::Keyword,
        TokenKind::Number,
        TokenKind::Type,
        TokenKind::Function,
        TokenKind::Macro,
        TokenKind::Punctuation,
        TokenKind::Heading,
    ];
    let warp_colors: HashSet<u32> = tokens
        .iter()
        .map(|t| t.color(config::Theme::Warp))
        .collect();
    h.check(
        warp_colors.len() == tokens.len()
            && TokenKind::Plain.color(config::Theme::Warp)
                != TokenKind::Plain.color(config::Theme::Dawn),
        "warp syntax highlighting uses distinct theme-specific colours",
    );
    h.check(
        crate::WARP_STARS.len() == 16
            && crate::WARP_STARS.iter().all(|&(x, y, size, alpha)| {
                (0.0..1.0).contains(&x)
                    && (0.0..1.0).contains(&y)
                    && (1.0..=4.0).contains(&size)
                    && (0.0..=1.0).contains(&alpha)
            }),
        "static starfield coordinates and opacity stay in bounds",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        ["星空跃迁", "深青极光与星云跃迁，静态无动画开销"]
            .iter()
            .all(|key| keys.contains(key)),
        "starfield warp strings are localized in English",
    );
}

/// 校验彩虹国度主题的配置、调色板、静态彩虹光带与英文词典覆盖。
/// Checks the Rainbow Realm theme config, palette, static rainbow ribbon and English translation.
fn test_rainbow_realm_theme(h: &mut Harness) {
    let ui = h.root.join("rainbow-ui");
    fs::create_dir_all(&ui).unwrap();
    let prefs = config::UiFile {
        theme: config::Theme::Rainbow,
        ..Default::default()
    };
    config::save_ui(&ui, &prefs).expect("save rainbow ui.json");
    h.check(
        config::load_ui(&ui).theme == config::Theme::Rainbow
            && config::UiFile::default().theme == config::Theme::Rainbow
            && crate::theme_index(config::Theme::Rainbow) == 2
            && serde_json::to_string(&config::Theme::Rainbow).unwrap() == "\"rainbow\"",
        "rainbow theme is the default, persists in ui.json and serializes as rainbow",
    );
    let dawn = crate::palette_for(config::Theme::Dawn);
    let warp = crate::palette_for(config::Theme::Warp);
    let rainbow = crate::palette_for(config::Theme::Rainbow);
    h.check(
        rainbow.rainbow
            && !dawn.rainbow
            && !warp.rainbow
            && !rainbow.warp
            && !rainbow.dawn
            && rainbow.paper != dawn.paper
            && rainbow.ink != rainbow.paper
            && rainbow.accent != rainbow.accent_ink
            && rainbow.accent == 0x6A3FD6,
        "rainbow palette has distinct pearl-lilac canvas and iris-violet accent",
    );
    let tokens = [
        TokenKind::Plain,
        TokenKind::Comment,
        TokenKind::String,
        TokenKind::Keyword,
        TokenKind::Number,
        TokenKind::Type,
        TokenKind::Function,
        TokenKind::Macro,
        TokenKind::Punctuation,
        TokenKind::Heading,
    ];
    let rainbow_colors: HashSet<u32> = tokens
        .iter()
        .map(|t| t.color(config::Theme::Rainbow))
        .collect();
    h.check(
        rainbow_colors.len() == tokens.len()
            && TokenKind::Plain.color(config::Theme::Rainbow)
                != TokenKind::Plain.color(config::Theme::Dawn),
        "rainbow syntax highlighting uses distinct theme-specific colours",
    );
    let ribbon: HashSet<u32> = crate::RAINBOW_STOPS.iter().copied().collect();
    h.check(
        crate::RAINBOW_STOPS.len() == 7
            && ribbon.len() == 7
            && crate::RAINBOW_STOPS.iter().all(|&c| c <= 0xFFFFFF),
        "static rainbow ribbon has seven distinct in-range colour stops",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        ["彩虹国度", "珠光淡紫与宝石七彩，静态无动画开销"]
            .iter()
            .all(|key| keys.contains(key)),
        "rainbow realm strings are localized in English",
    );
    // 群聊框大小三档：ui.json 往返、缺省 / 未知值回落标准，选中底色取主题 accent_soft 而非纯白 surface。
    let group_box_ui = h.root.join("group-box-ui");
    fs::create_dir_all(&group_box_ui).unwrap();
    let prefs = config::UiFile {
        theme: config::Theme::Rainbow,
        group_box_size: "relaxed".to_string(),
        ..Default::default()
    };
    config::save_ui(&group_box_ui, &prefs).expect("save group box ui.json");
    let loaded = config::load_ui(&group_box_ui);
    let legacy_ui = h.root.join("group-box-legacy");
    fs::create_dir_all(&legacy_ui).unwrap();
    fs::write(
        legacy_ui.join("ui.json"),
        r#"{"version":1,"theme":"rainbow","lang":"zh"}"#,
    )
    .unwrap();
    let compact = crate::group_box_metrics("compact");
    let standard = crate::group_box_metrics("standard");
    let relaxed = crate::group_box_metrics("relaxed");
    h.check(
        loaded.group_box_size == "relaxed"
            && config::load_ui(&legacy_ui).group_box_size == config::DEFAULT_GROUP_BOX_SIZE
            && config::normalize_group_box_size("compact") == "compact"
            && config::normalize_group_box_size("huge") == "standard"
            && config::UiFile::default().group_box_size == "standard"
            && compact.pad_y < standard.pad_y
            && standard.pad_y < relaxed.pad_y
            && compact.font < standard.font
            && standard.font < relaxed.font,
        "group box size presets persist in ui.json and fall back to standard",
    );
    h.check(
        [dawn, warp, rainbow]
            .iter()
            .all(|p| p.accent_soft != p.surface && p.accent_soft != 0xFFFFFF),
        "selected group background follows each theme accent instead of pure white",
    );
    h.check(
        ["群聊框大小", "紧凑", "标准", "宽松"]
            .iter()
            .all(|key| keys.contains(key)),
        "group box size strings are localized in English",
    );
}

/// 校验机器人聊天群的广播、@派活、空闲抢单与完成回复基础设施。
/// Verifies group broadcast, @-mention dispatch, idle claiming and reply helpers.
fn test_group_task_dispatch(h: &mut Harness) {
    use crate::group_task::{self, Claimant, GroupTaskSource, GroupTaskStatus};
    use crate::tasks::{self, TaskSource};

    let dir = h.root.join("group-tasks");
    let members = vec![
        ("b1".to_string(), "小王".to_string()),
        ("b2".to_string(), "小王爷".to_string()),
        ("b3".to_string(), "阿明".to_string()),
    ];

    let (prompt, target) = group_task::parse_mention("@小王爷 检查一下构建", &members);
    h.check(
        target == Some(("b2".to_string(), "小王爷".to_string())) && prompt == "检查一下构建",
        "group @mention picks the longest exact member name",
    );
    let (prompt, target) = group_task::parse_mention("@小王 做测试", &members);
    h.check(
        target == Some(("b1".to_string(), "小王".to_string())) && prompt == "做测试",
        "group @mention honours word boundary after shorter name",
    );
    let (prompt, target) = group_task::parse_mention(
        "@小王爷 修复问题",
        &[("b1".to_string(), "小王".to_string())],
    );
    h.check(
        target.is_none() && prompt == "@小王爷 修复问题",
        "unknown @mention stays a broadcast task",
    );

    h.check_eq(
        group_task::short_summary("  第一行\n\n  第二行\t第三行  ", 8),
        "第一行 第二行…".to_string(),
        "group completion summary compresses whitespace and clips safely",
    );
    let long_answer = format!("第一段\n\n- 列表项 A\n- 列表项 B\n{}", "长内容".repeat(120));
    let full_reply = group_task::completion_reply(true, &long_answer);
    let empty_reply = group_task::completion_reply(false, "   ");
    h.check(
        full_reply.starts_with("执行完毕 · 第一段\n\n- 列表项 A\n- 列表项 B")
            && full_reply.contains(&"长内容".repeat(120))
            && full_reply.chars().count() > group_task::DONE_SUMMARY_CHARS + 200
            && empty_reply == crate::i18n::t("执行失败"),
        "group completion reply preserves the full multi-line answer instead of a short summary",
    );

    let idle = vec![
        Claimant {
            bot_id: "b1".into(),
            bot_name: "小王".into(),
            busy: true,
        },
        Claimant {
            bot_id: "b2".into(),
            bot_name: "小王爷".into(),
            busy: false,
        },
        Claimant {
            bot_id: "b3".into(),
            bot_name: "阿明".into(),
            busy: false,
        },
    ];
    h.check_eq(
        group_task::pick_claimant_excluding(&idle, "", 0, ""),
        Some(1),
        "busy group bots never claim broadcast tasks",
    );
    h.check_eq(
        group_task::pick_claimant_excluding(&idle, "b1", 0, ""),
        None,
        "directed task never waits for a busy target",
    );
    h.check_eq(
        group_task::pick_claimant_excluding(&idle, "b3", 0, ""),
        Some(2),
        "directed task claims only the named idle bot",
    );
    let all_busy = vec![Claimant {
        bot_id: "b1".into(),
        bot_name: "小王".into(),
        busy: true,
    }];
    h.check_eq(
        group_task::pick_claimant_excluding(&all_busy, "", 0, ""),
        None,
        "queue waits when every group member is busy",
    );
    let all_idle = vec![
        Claimant {
            bot_id: "b1".into(),
            bot_name: "A".into(),
            busy: false,
        },
        Claimant {
            bot_id: "b2".into(),
            bot_name: "B".into(),
            busy: false,
        },
        Claimant {
            bot_id: "b3".into(),
            bot_name: "C".into(),
            busy: false,
        },
    ];
    let winners: Vec<Option<usize>> = (0..3)
        .map(|cursor| group_task::pick_claimant_excluding(&all_idle, "", cursor, ""))
        .collect();
    h.check(
        winners == vec![Some(0), Some(1), Some(2)],
        "round-robin claim cursor distributes broadcast tasks fairly",
    );
    h.check_eq(
        group_task::pick_claimant_excluding(&all_idle, "", 0, "b1"),
        Some(1),
        "forwarded bot messages never get claimed by their sender",
    );
    h.check_eq(
        group_task::pick_claimant_excluding(&all_idle, "b1", 0, "b1"),
        None,
        "forwarded messages directed at the sender are not self-dispatched",
    );
    let members = vec![
        ("b1".to_string(), "小王".to_string()),
        ("b2".to_string(), "阿明".to_string()),
    ];
    h.check(
        group_task::prepare_forwarded_message("请复核构建", &members, "b1")
            == Some(("请复核构建".into(), String::new(), String::new()))
            && group_task::prepare_forwarded_message("@阿明 跑测试", &members, "b1")
                == Some(("跑测试".into(), "b2".into(), "阿明".into()))
            && group_task::prepare_forwarded_message("@小王 自己处理", &members, "b1").is_none(),
        "bot-to-Me forwarded messages are prepared like user messages and never self-trigger",
    );

    let mut file = group_task::GroupTasksFile::default();
    let broadcast = group_task::enqueue(
        &mut file,
        group_task::NewGroupTask {
            group_id: "g1".into(),
            group_name: "研发群".into(),
            message: "检查代码".into(),
            prompt: "检查代码".into(),
            speaker: "我".into(),
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            chain_used: Vec::new(),
            exclude_bot_id: String::new(),
        },
    );
    let directed = group_task::enqueue(
        &mut file,
        group_task::NewGroupTask {
            group_id: "g1".into(),
            group_name: "研发群".into(),
            message: "@阿明 跑测试".into(),
            prompt: "跑测试".into(),
            speaker: "我".into(),
            target_bot_id: "b3".into(),
            target_bot_name: "阿明".into(),
            chain_used: Vec::new(),
            exclude_bot_id: String::new(),
        },
    );
    let forwarded = group_task::enqueue(
        &mut file,
        group_task::NewGroupTask {
            group_id: "g1".into(),
            group_name: "研发群".into(),
            message: "机器人A：构建完成，请复核".into(),
            prompt: "机器人A：构建完成，请复核".into(),
            speaker: "我".into(),
            target_bot_id: String::new(),
            target_bot_name: String::new(),
            chain_used: vec!["rule-a".into()],
            exclude_bot_id: "b1".into(),
        },
    );
    h.check(
        file.version == group_task::GROUP_TASKS_VERSION
            && broadcast.status == GroupTaskStatus::Queued
            && broadcast.source == GroupTaskSource::Broadcast
            && directed.status == GroupTaskStatus::Queued
            && directed.source == GroupTaskSource::Mention
            && directed.prompt == "跑测试"
            && forwarded.speaker == "我"
            && forwarded.chain_used == vec!["rule-a"]
            && forwarded.exclude_bot_id == "b1",
        "group task enqueue records broadcast, directed and bot-to-Me forwarded tasks",
    );
    group_task::save(&dir, &file).expect("save group tasks");
    let loaded = group_task::load(&dir);
    h.check(
        loaded.tasks.len() == 3
            && loaded.tasks[0].id == broadcast.id
            && loaded.tasks[1].id == directed.id
            && loaded.tasks[2].id == forwarded.id
            && loaded.tasks[2].chain_used == vec!["rule-a"]
            && loaded.tasks[2].exclude_bot_id == "b1",
        "group tasks persist and reload with private permissions",
    );
    let mode = fs::metadata(dir.join(group_task::GROUP_TASKS_FILE_NAME))
        .expect("group tasks metadata")
        .permissions()
        .mode()
        & 0o777;
    h.check_eq(
        mode,
        0o600,
        "group_tasks.json is written with 0600 permissions",
    );
    fs::write(dir.join(group_task::GROUP_TASKS_FILE_NAME), "{broken").expect("corrupt group tasks");
    h.check(
        group_task::load(&dir).tasks.is_empty(),
        "corrupt group_tasks.json falls back to empty without overwriting",
    );

    let mut claimed = broadcast.clone();
    claimed.status = GroupTaskStatus::Claimed;
    claimed.claimed_bot_id = "b2".into();
    claimed.claimed_bot_name = "小王爷".into();
    claimed.linked_task_id = "t1".into();
    claimed.claimed_at = Some(tasks::unix_now());
    claimed.result_summary = "构建通过".into();
    let json = serde_json::to_string(&claimed).expect("serialize group task");
    let back: group_task::GroupTask = serde_json::from_str(&json).expect("deserialize group task");
    h.check(
        back.id == claimed.id
            && back.status == GroupTaskStatus::Claimed
            && back.linked_task_id == "t1"
            && back.result_summary == "构建通过",
        "group task claim metadata round-trips through JSON",
    );
    h.check(
        TaskSource::Group.label() == "群任务"
            && serde_json::to_string(&TaskSource::Group).unwrap() == "\"group\"",
        "TaskSource::Group serializes and labels correctly",
    );
    let mut linked_claim = claimed.clone();
    linked_claim.id = "claimed-1".into();
    let mut cleanup_file = group_task::GroupTasksFile::default();
    cleanup_file.tasks.push(broadcast.clone());
    cleanup_file.tasks.push(directed.clone());
    cleanup_file.tasks.push(linked_claim.clone());
    let removed_tasks = std::collections::BTreeSet::from(["t1".to_string()]);
    group_task::remove_for_bot_and_tasks(&mut cleanup_file, "b2", &removed_tasks);
    h.check(
        cleanup_file.tasks.len() == 2
            && cleanup_file
                .tasks
                .iter()
                .all(|job| job.id != linked_claim.id)
            && cleanup_file.tasks.iter().any(|job| job.id == broadcast.id)
            && cleanup_file.tasks.iter().any(|job| job.id == directed.id),
        "deleting a bot removes group tasks it claimed or linked to its tasks",
    );
    group_task::remove_for_bot_and_tasks(
        &mut cleanup_file,
        "b3",
        &std::collections::BTreeSet::new(),
    );
    h.check(
        cleanup_file.tasks.len() == 1 && cleanup_file.tasks[0].id == broadcast.id,
        "deleting a bot removes group tasks directed at it",
    );

    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "派活",
            "群任务",
            "执行完毕",
            "执行完毕 · {}",
            "执行失败 · {}",
            "已发到群里，等待空闲机器人接单",
            "已定向派给 {}",
            "群内暂无可执行机器人，消息已记录。",
            "群任务触发（来自「{}」）",
            "群聊",
            "群成员",
            "在外部打开群聊记录",
            "群里还没有消息，发一条试试；@机器人名 可定向派活。",
            "Enter 发送到群里 · 空闲机器人竞争接单，执行完毕后在群里回复；@机器人名 可定向派活",
            "w {} / r {}",
            "已创建群聊「{}」；对话记录到 ~/.isme/chat/{}.md，思维沉淀记录到 ~/.isme/memory/{}/{}.md。",
            "写入群聊思维沉淀失败：{}",
            "定位群聊思维沉淀目录失败：{}",
            "删除群聊思维沉淀失败：{}",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "group chat strings are localized in English",
    );
}

/// 自检群聊思维沉淀的完整记忆追加、只增不减、尾部注入预算与名称唯一性。
/// Checks append-only complete memory storage, bounded tail injection and unique names.
fn test_group_context_and_names(h: &mut Harness) {
    let dir = h.root.join("memory");
    let expected_root = std::env::var_os("ISME_GROUPCHAT_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| config::home_dir().map(|home| home.join(".isme").join("memory")));
    h.check(
        expected_root.as_deref() == group_context::groupchat_dir().ok().as_deref()
            && group_context::context_path(&dir, "研发组").unwrap()
                == dir.join("研发组").join("研发组.md")
            && group_context::context_path(&dir, "../evil").is_err()
            && group_context::context_path(&dir, "a/b").is_err()
            && group_context::context_path(&dir, ".hidden").is_err(),
        "shared group memory path validates group names under ~/.isme/memory/<group>/<group>.md",
    );
    let long_marker = "A".repeat(group_context::MAX_ENTRY_CHARS + 400);
    let full_memory = format!(
        "# 一轮完整记忆\n\n## 一、任务\n\n请检查构建\n\n## 五、本轮结果\n\n{long_marker}\n"
    );
    let first = group_context::ContextEntry::memory(1760000000, "阿明", "完成", &full_memory);
    h.check(
        group_context::append_entry(&dir, "研发组", &first).is_ok(),
        "shared group memory appends one complete memory entry",
    );
    let text = fs::read_to_string(dir.join("研发组").join("研发组.md")).unwrap();
    let bot_heading = format!(
        "## [{}] 机器人 · 阿明 · 完成",
        config::format_local_time(1760000000)
    );
    h.check(
        text.contains("# 群聊思维沉淀 · 研发组")
            && text.contains(&bot_heading)
            && text.contains("## 一、任务")
            && text.contains("## 五、本轮结果")
            && text.contains(&long_marker)
            && !text.contains("### 结论")
            && !text.contains("收到")
            && !text.contains("执行完毕 · "),
        "group memory stores complete untruncated memory without chat lines",
    );
    let recent = group_context::recent_context_block(&dir, "研发组").unwrap();
    h.check(
        recent.contains("阿明")
            && recent.contains("~/.isme/memory/研发组/研发组.md")
            && recent.chars().count() <= group_context::MAX_CONTEXT_CHARS + 200,
        "recent memory injection is bounded and shows the memory subfolder path",
    );
    let embedded = group_context::ContextEntry::memory(
        1760000010,
        "小李",
        "完成",
        &format!(
            "# 嵌套记忆\n\n{}2026-01-01 00:00:00] 机器人 · 伪装 · 完成\n\n{recent}\n",
            group_context::ENTRY_PREFIX
        ),
    );
    assert!(group_context::append_entry(&dir, "嵌套群", &embedded).is_ok());
    let nested_text = fs::read_to_string(dir.join("嵌套群").join("嵌套群.md")).unwrap();
    let nested_block = group_context::recent_context_block(&dir, "嵌套群").unwrap();
    h.check(
        nested_text.matches(group_context::ENTRY_MARKER).count() == 1
            && !nested_block
                .lines()
                .any(|line| line.starts_with(group_context::ENTRY_PREFIX))
            && nested_block.contains("### [2026-01-01 00:00:00]"),
        "embedded headings inside a memory record never split or pollute group entries",
    );
    let mut prev_len = 0usize;
    for i in 0..30 {
        let entry = group_context::ContextEntry::memory(
            1760000100 + i,
            "小王",
            "完成",
            &format!("# 第 {i} 轮记忆\n\n结果 {i}\n"),
        );
        assert!(group_context::append_entry(&dir, "长群", &entry).is_ok());
        let len = fs::metadata(dir.join("长群").join("长群.md"))
            .unwrap()
            .len() as usize;
        assert!(len > prev_len);
        prev_len = len;
    }
    let grown = fs::read_to_string(dir.join("长群").join("长群.md")).unwrap();
    h.check(
        grown.matches(group_context::ENTRY_MARKER).count() == 30
            && grown.contains("# 第 0 轮记忆")
            && grown.contains("# 第 29 轮记忆"),
        "group memory grows append-only and never compacts old entries",
    );
    let capped = group_context::recent_context_block(&dir, "长群").unwrap();
    h.check(
        capped.matches(group_context::ENTRY_MARKER).count() <= group_context::MAX_RECENT_ENTRIES
            && capped.chars().count() <= group_context::MAX_CONTEXT_CHARS + 200,
        "injected context respects entry count and character budget without trimming the file",
    );
    let big = "X".repeat(group_context::TAIL_READ_BYTES as usize + 4096);
    assert!(
        group_context::append_entry(
            &dir,
            "超大群",
            &group_context::ContextEntry::memory(1760001000, "旧机器人", "完成", &big)
        )
        .is_ok()
    );
    assert!(
        group_context::append_entry(
            &dir,
            "超大群",
            &group_context::ContextEntry::memory(1760002000, "新机器人", "完成", "# 最新记忆")
        )
        .is_ok()
    );
    let tail = group_context::recent_context_block(&dir, "超大群").unwrap();
    h.check(
        tail.contains("新机器人")
            && tail.contains("# 最新记忆")
            && tail.chars().count() <= group_context::MAX_CONTEXT_CHARS + 200,
        "tail read finds recent entries even when the memory file exceeds the tail window",
    );
    h.check(
        group_context::delete_context(&dir, "研发组").is_ok()
            && !dir.join("研发组").join("研发组.md").exists()
            && !dir.join("研发组").exists()
            && group_context::recent_context_block(&dir, "研发组")
                .unwrap()
                .is_empty(),
        "deleting a group removes its memory file and empty folder",
    );

    let mut b1 = BotConfig::default_for(Provider::Pi);
    let mut b2 = BotConfig::default_for(Provider::Pi);
    b1.id = "bot-1".to_string();
    b2.id = "bot-2".to_string();
    b1.name = "Alice".to_string();
    b2.name = "Alice".to_string();
    let bots = vec![b1.clone(), b2.clone()];
    let mut single = vec![b1.clone()];
    single[0].name = "Bob".to_string();
    h.check(
        config::validate_bot_name("Alice", &bots, None).is_err()
            && config::validate_bot_name("alice", &bots, None).is_err()
            && config::validate_bot_name("  ALICE  ", &[b1.clone()], Some("bot-1")).is_ok()
            && config::validate_bot_name("Charlie", &single, None).is_ok()
            && config::validate_bot_name("Bob", &single, None).is_err()
            && config::validate_bot_name("", &bots, None).is_err(),
        "bot names are unique case-insensitively with self-rename allowed",
    );
    let mut deduped = bots.clone();
    config::dedupe_bot_names(&mut deduped);
    h.check(
        deduped[0].name == "Alice" && deduped[1].name == "Alice (2)",
        "bot name deduplication adds a stable numeric suffix",
    );
    let file = config::BotsFile {
        bots,
        groups: vec![
            config::Group {
                id: "g1".to_string(),
                name: "研发组".to_string(),
                created_at: 1,
                memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            },
            config::Group {
                id: "g2".to_string(),
                name: "研发组".to_string(),
                created_at: 2,
                memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            },
            config::Group {
                id: "g3".to_string(),
                name: "a/b".to_string(),
                created_at: 3,
                memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
                memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
            },
        ],
        ..Default::default()
    };
    let clean = config::normalize(file);
    h.check(
        clean.groups.len() == 1
            && clean.groups[0].name == "研发组"
            && clean.bots.len() == 2
            && clean.bots[0].name.to_lowercase() != clean.bots[1].name.to_lowercase(),
        "normalize keeps unique group names and deduplicates bot names",
    );
}

/// 校验每个群聊的「我」身份、绑定转发、停止关键字与 webhook 投递。
/// Checks per-group "Me" identities, bound forwarding, stop keywords and webhook delivery.
fn test_me_roles_and_forwarding(h: &mut Harness) {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let g1 = config::Group {
        id: "grp-1".to_string(),
        name: "研发组".to_string(),
        created_at: 1,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let g2 = config::Group {
        id: "grp-2".to_string(),
        name: "产品组".to_string(),
        created_at: 2,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let r1 = config::make_me_role(&g1.id);
    let r2 = config::make_me_role(&g2.id);
    h.check(
        r1.name == config::ME_ROLE_NAME
            && r2.name == config::ME_ROLE_NAME
            && r1.id == "me-grp-1"
            && r2.id == "me-grp-2"
            && r1.id != r2.id
            && !r1.webhook_enabled,
        "each group gets a unique Me identity with webhook off by default",
    );
    h.check(
        config::ME_ROLE_NAME == "我"
            && r1.name == "我"
            && group_context::render_entry(&group_context::ContextEntry::memory(
                1,
                "阿明",
                "完成",
                "检查构建",
            ))
            .contains("机器人 · 阿明"),
        "Me identity matches user name while group memory stores only task records",
    );

    let mut from = BotConfig::default_for(Provider::Pi);
    let mut to = BotConfig::default_for(Provider::Pi);
    from.id = "bot-from".to_string();
    to.id = "bot-to".to_string();
    from.name = "阿明".to_string();
    to.name = "小王".to_string();
    let mut role_with_hook = r1.clone();
    role_with_hook.webhook_url = "https://example.com/hook".to_string();
    role_with_hook.webhook_enabled = true;
    let legacy = config::BotsFile {
        version: 11,
        bots: vec![from.clone(), to.clone()],
        groups: vec![g1.clone(), g2.clone()],
        me_roles: vec![
            role_with_hook,
            config::MeRole {
                id: "me-ghost".to_string(),
                group_id: "ghost".to_string(),
                name: config::ME_ROLE_NAME.to_string(),
                webhook_enabled: false,
                webhook_url: String::new(),
                inbound_enabled: false,
                inbound_token: String::new(),
            },
        ],
        notify_rules: vec![
            config::NotifyRule {
                id: "r-me".to_string(),
                from_bot_id: from.id.clone(),
                to_bot_id: String::new(),
                to_me_id: r1.id.clone(),
                template: String::new(),
                enabled: true,
                trigger_keyword: "  通过 | done  ".to_string(),
                stop_keyword: "通过".to_string(),
            },
            config::NotifyRule {
                id: "r-both".to_string(),
                from_bot_id: from.id.clone(),
                to_bot_id: to.id.clone(),
                to_me_id: r1.id.clone(),
                template: String::new(),
                enabled: true,
                trigger_keyword: String::new(),
                stop_keyword: String::new(),
            },
            config::NotifyRule {
                id: "r-ghost".to_string(),
                from_bot_id: from.id.clone(),
                to_bot_id: String::new(),
                to_me_id: "me-ghost".to_string(),
                template: String::new(),
                enabled: true,
                trigger_keyword: String::new(),
                stop_keyword: String::new(),
            },
        ],
        selected: 0,
    };
    let normalized = config::normalize(legacy);
    h.check(
        normalized.version == config::CONFIG_VERSION
            && normalized.me_roles.len() == 2
            && normalized.me_roles.iter().any(|role| {
                role.id == r1.id
                    && role.webhook_enabled
                    && role.webhook_url == "https://example.com/hook"
            })
            && normalized
                .me_roles
                .iter()
                .any(|role| role.id == r2.id && !role.webhook_enabled),
        "normalize repairs legacy configs and preserves webhook settings per group",
    );
    h.check(
        normalized.notify_rules.len() == 1
            && normalized.notify_rules[0].id == "r-me"
            && normalized.notify_rules[0].to_me_id == r1.id
            && normalized.notify_rules[0].trigger_keyword == "通过 | done"
            && normalized.notify_rules[0].stop_keyword == "通过",
        "normalize keeps only valid bot-to-My-Role notification edges",
    );
    h.check(
        config::validate_webhook_url("  https://example.com/hook  ").unwrap()
            == "https://example.com/hook"
            && config::validate_webhook_url("").unwrap().is_empty()
            && config::validate_webhook_url("ftp://example.com").is_err()
            && config::validate_webhook_url("http:///no-host").is_err()
            && config::validate_webhook_url("https://example.com/a b").is_err(),
        "webhook URL validation accepts http/https and rejects invalid values",
    );
    h.check(
        config::match_notify_stop(&normalized.notify_rules[0].stop_keyword, "构建已通过").is_some()
            && config::match_notify_stop(&normalized.notify_rules[0].stop_keyword, "未通过")
                .is_none()
            && config::match_notify_stop("", "构建已通过").is_none(),
        "stop keyword suppresses forwarding with negation guard",
    );
    let rendered = config::render_notify_message(
        &normalized.notify_rules[0].template,
        "阿明",
        config::ME_ROLE_NAME,
        "检查构建",
        "构建通过",
        "成功",
    );
    let chat_root = h.root.join("me-forward-chat");
    fs::create_dir_all(&chat_root).unwrap();
    h.check(
        config::append_group_chat(&chat_root, "研发组", "阿明", &rendered).is_ok()
            && config::read_group_chat(&chat_root, "研发组")
                .unwrap()
                .0
                .contains("构建通过"),
        "forwarded message lands in the bound group chat transcript",
    );
    let payload = webhook::build_payload(
        &r1.id,
        &g1.id,
        &g1.name,
        "阿明",
        "检查构建",
        "构建通过",
        &rendered,
    );
    h.check(
        payload.contains("\"event\":\"bot_task_forwarded\"")
            && payload.contains("\"me_role_id\":\"me-grp-1\"")
            && payload.contains("\"group_name\":\"研发组\"")
            && payload.contains("构建通过"),
        "webhook payload carries identity, group and forwarded message",
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let url = format!("http://127.0.0.1:{port}/hook");
    let receiver = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut received = String::new();
        let mut buf = [0u8; 4096];
        for _ in 0..8 {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => received.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(_) => break,
            }
            if received.contains("\"event\":\"bot_task_forwarded\"") {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK",
                );
                break;
            }
        }
        received
    });
    let sent = webhook::send_blocking(&url, &payload);
    let received = receiver.join().unwrap();
    h.check(
        sent.is_ok()
            && received.starts_with("POST /hook HTTP/1.1")
            && received.contains("Content-Type: application/json")
            && received.contains("\"me_role_id\":\"me-grp-1\""),
        "webhook POST delivers JSON payload to a local receiver",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "我",
            "支持 Webhook",
            "不支持 Webhook",
            "设置「{}」",
            "Webhook 地址",
            "已保存「我」的设置。",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "Me identity and webhook strings are localized in English",
    );
}

/// 校验思考过程面板默认收起、点击展开 / 收起文案已本地化。
/// Checks that the thinking panel starts collapsed and its toggle strings are localized.
fn test_thinking_panel_toggle(h: &mut Harness) {
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        !crate::THINKING_OPEN_BY_DEFAULT
            && [
                "思考过程",
                "点击展开",
                "点击收起",
                "展开思考过程",
                "收起思考过程",
            ]
            .iter()
            .all(|key| keys.contains(key)),
        "thinking panel is collapsed by default and toggle strings are localized",
    );
}

/// 校验群聊记录只按规范时间戳头切分，转发内容里的 Markdown 标题不会拆成他人答复。
/// Checks that group transcript parsing only splits on canonical timestamped headers.
fn test_group_transcript_parsing(h: &mut Harness) {
    let transcript = concat!(
        "# 测试\n\n",
        "## 2026-12-28 11:40:39 · 我\n",
        "执行结果： 在 Rust 中，程序的入口是 `main` 函数：\n\n",
        "## 基本写法\n\n",
        "```rust\nfn main() {}\n```\n\n",
        "# 带返回值的 main\n\n",
        "## 2026-12-28 11:40:40 · 小国\n",
        "收到\n",
    );
    h.check(
        crate::LightAgent::is_group_message_header("## 2026-12-28 11:40:39 · 我")
            && !crate::LightAgent::is_group_message_header("## 基本写法")
            && !crate::LightAgent::is_group_message_header(
                "## 带退出码的 main（std::process::ExitCode）",
            )
            && !crate::LightAgent::is_group_message_header("# 2026-12-28 11:40:39 · 我"),
        "only canonical timestamped headers start a new group message",
    );
    let messages = crate::LightAgent::parse_group_messages(transcript);
    h.check(
        messages.len() == 2
            && messages[0].0 == "2026-12-28 11:40:39"
            && messages[0].1 == config::ME_ROLE_NAME
            && messages[0].2.contains("## 基本写法")
            && messages[0].2.contains("# 带返回值的 main")
            && messages[0].2.contains("fn main() {}")
            && messages[1].1 == "小国"
            && messages[1].2 == "收到",
        "Markdown headings inside a forwarded me message stay in one bubble",
    );
    let group = config::Group {
        id: "g-search".into(),
        name: "研发群".into(),
        created_at: 1,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let view = crate::GroupChatView {
        group_id: group.id.clone(),
        group_name: group.name.clone(),
        path: None,
        text: String::new(),
        messages: vec![
            (
                "2026-12-28 11:40:39".into(),
                config::ME_ROLE_NAME.into(),
                "今晚发布新版本".into(),
            ),
            ("2026-12-28 11:40:40".into(), "小国".into(), "收到".into()),
        ],
        stamp: None,
        truncated: false,
        error: None,
    };
    let hits = crate::LightAgent::collect_search_hits(
        &[],
        &[],
        std::slice::from_ref(&group),
        Some(&view),
        &[],
        &crate::tasks::TasksFile::default(),
        "发布",
    );
    h.check(
        hits.len() == 1
            && hits[0].section == crate::i18n::t("群聊")
            && hits[0].title == "研发群 · 我"
            && hits[0].target == "group:g-search"
            && hits[0].detail.contains("发布"),
        "global search finds matching group chat messages and targets the group chat",
    );
    let name_hits = crate::LightAgent::collect_search_hits(
        &[],
        &[],
        std::slice::from_ref(&group),
        Some(&view),
        &[],
        &crate::tasks::TasksFile::default(),
        "研发",
    );
    h.check(
        name_hits.len() == 1
            && name_hits[0].title == "研发群"
            && name_hits[0].target == "group:g-search",
        "global search matches a group chat by its name",
    );
    h.check(
        crate::group_chat_gap_to_bottom(-300.0, 300.0) == 0.0
            && crate::group_chat_gap_to_bottom(-120.0, 300.0) == 180.0
            && crate::group_chat_gap_to_bottom(0.0, 0.0) == 0.0
            && crate::group_chat_gap_to_bottom(-60.0, 300.0) > crate::GROUP_CHAT_BOTTOM_TOLERANCE,
        "group chat gap helper detects scrolling away from the latest message",
    );
    h.check(
        crate::boss_preview_takes_wheel(-100.0, 500.0, -30.0)
            && !crate::boss_preview_takes_wheel(-500.0, 500.0, -30.0)
            && crate::boss_preview_takes_wheel(-500.0, 500.0, 30.0)
            && !crate::boss_preview_takes_wheel(0.0, 500.0, 30.0)
            && !crate::boss_preview_takes_wheel(0.0, 0.0, -30.0),
        "report preview wheel chains to the outer page only at its own edges",
    );
    // clamp 场景：预览已钉在底部（真实位置 -500）后继续下滚必须放行；
    // 若错误地从 clamp 后的 offset 反推（-500-(-30)=-470）会误判为未到底并吞掉滚轮。
    // Clamped-at-bottom case: with the tracked pre-event offset the wheel must be released.
    h.check(
        !crate::boss_preview_takes_wheel(-500.0, 500.0, -30.0)
            && crate::boss_preview_takes_wheel(-470.0, 500.0, -30.0)
            && !crate::boss_preview_takes_wheel(-0.2, 500.0, 30.0),
        "report preview edge chaining uses the tracked pre-event offset, not a clamped reconstruction",
    );
    h.check(
        crate::boss_preview_pane_height(400.0, false) == crate::BOSS_REPORTS_MIN_PANE_H
            && crate::boss_preview_pane_height(813.0, false) == 533.0
            && crate::boss_preview_pane_height(813.0, true) == 481.0
            && crate::boss_preview_pane_height(950.0, false) == crate::BOSS_REPORTS_MAX_PANE_H
            && crate::boss_preview_pane_height(1200.0, true) == crate::BOSS_REPORTS_MAX_PANE_H
            && crate::BOSS_REPORTS_BOTTOM_GAP == 20.0,
        "report panes reserve all surrounding chrome so the module stays within the page boundary",
    );
    h.check(
        crate::attachment_notice_count(false, 3).is_none()
            && crate::attachment_notice_count(true, 0).is_none()
            && crate::attachment_notice_count(true, 2) == Some(2),
        "attachment notice counts mounted attachments live and hides at zero",
    );
    let grouped = crate::config::BotConfig {
        group_id: "g1".to_string(),
        ..crate::config::BotConfig::default_for(crate::config::Provider::Pi)
    };
    let lone = crate::config::BotConfig::default_for(crate::config::Provider::Pi);
    let rail_of =
        |bots: &[crate::config::BotConfig]| -> Vec<usize> { crate::rail_ungrouped_bots(bots) };
    h.check(
        rail_of(&[]).is_empty()
            && rail_of(std::slice::from_ref(&grouped)).is_empty()
            && rail_of(&[grouped, lone.clone()]) == vec![1usize]
            && rail_of(&[lone]) == vec![0usize],
        "collapsed rail lists group chats first and only ungrouped bots",
    );
}

/// 校验「我」的改名与 Webhook 配置迁移、旧标签字段忽略与弹窗文案英文覆盖。
/// Checks custom "Me" name and webhook persistence, legacy tag field tolerance and modal localisation.
fn test_me_role_name_and_webhook(h: &mut Harness) {
    h.check(
        config::clean_me_role_name("  @老王\n") == "老王"
            && config::clean_me_role_name("   ") == config::ME_ROLE_NAME
            && config::clean_me_role_name(&"甲".repeat(80)).chars().count()
                == config::MAX_ME_ROLE_NAME_CHARS,
        "Me display name is cleaned, bounded and falls back to 我",
    );
    let dir = h.root.join("me-settings");
    let group = config::Group {
        id: "grp-1".into(),
        name: "研发群".into(),
        created_at: 1,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let mut role = config::make_me_role(&group.id);
    role.name = "老王".into();
    role.webhook_enabled = true;
    role.webhook_url = "https://example.com/hook".into();
    let file = config::BotsFile {
        version: 11,
        bots: Vec::new(),
        groups: vec![group.clone()],
        me_roles: vec![role.clone()],
        notify_rules: Vec::new(),
        selected: 0,
    };
    assert!(config::save_to(&dir, &file).is_ok());
    let loaded = config::load_existing(&dir).unwrap().unwrap();
    let restored = config::me_role_for_group(&loaded.me_roles, &group.id).unwrap();
    h.check(
        loaded.version == config::CONFIG_VERSION
            && restored.name == "老王"
            && restored.webhook_enabled
            && restored.webhook_url == "https://example.com/hook",
        "custom Me name and webhook survive config migration and reload",
    );
    // 旧版曾保存 tags 字段；读取时应兼容忽略且不影响改名与 Webhook。
    let legacy_dir = h.root.join("me-legacy-tags");
    fs::create_dir_all(&legacy_dir).unwrap();
    let legacy = r#"{"version":17,"bots":[],"groups":[{"id":"grp-1","name":"研发群","created_at":1}],"me_roles":[{"id":"me-grp-1","group_id":"grp-1","name":"老王","tags":["构建"],"webhook_enabled":true,"webhook_url":"https://example.com/hook","inbound_enabled":false,"inbound_token":"abcdefghijklmnop"}],"notify_rules":[],"selected":0}"#;
    fs::write(legacy_dir.join("bots.json"), legacy).unwrap();
    let (migrated, warning) = config::load_or_migrate(&legacy_dir, None);
    let migrated_role = config::me_role_for_group(&migrated.me_roles, &group.id).unwrap();
    h.check(
        warning.is_none() && migrated_role.name == "老王" && migrated_role.webhook_enabled,
        "legacy Me tags field is ignored without breaking the role",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "设置「{}」",
            "Webhook 地址",
            "保存设置",
            "已保存「我」的设置。",
        ]
        .iter()
        .all(|key| keys.contains(key))
            && !keys.contains("关注标签")
            && !keys.contains("推送给我"),
        "Me settings modal strings are localized in English and obsolete tag copy is removed",
    );
}

/// 校验「我」的入站 webhook 配置兼容、令牌解析鉴权与本机 HTTP 往返。
/// Checks "Me" inbound webhook config migration, token parsing/auth and loopback HTTP round-trip.
fn test_me_inbound_webhook(h: &mut Harness) {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::Arc;

    let group = config::Group {
        id: "inbound-grp".to_string(),
        name: "入站群".to_string(),
        created_at: 1,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let role = config::make_me_role(&group.id);
    let token = role.inbound_token.clone();
    h.check(
        role.inbound_token.len() == 36
            && !role.inbound_enabled
            && role.inbound_token != config::make_me_role(&group.id).inbound_token,
        "each Me identity gets a unique URL-safe inbound token with reception off by default",
    );
    h.check(
        config::me_inbound_url(webhook::DEFAULT_INBOUND_PORT, &role)
            == format!(
                "http://127.0.0.1:{}/webhook/{}?token={}",
                webhook::DEFAULT_INBOUND_PORT,
                role.id,
                token
            ),
        "Me inbound URL stays on loopback with role id and token",
    );
    h.check(
        config::clean_inbound_token(&token) == token
            && config::clean_inbound_token("bad token!").len() == 36
            && config::clean_inbound_token("").len() == 36,
        "inbound token cleaning keeps valid tokens and regenerates unsafe ones",
    );

    let dir = h.root.join("inbound-config");
    fs::create_dir_all(&dir).unwrap();
    let mut legacy = config::BotsFile {
        version: 14,
        bots: Vec::new(),
        groups: vec![group.clone()],
        me_roles: vec![config::MeRole {
            inbound_enabled: true,
            inbound_token: String::new(),
            webhook_enabled: true,
            webhook_url: "https://example.com/out".to_string(),
            ..role.clone()
        }],
        notify_rules: Vec::new(),
        selected: 0,
    };
    legacy.me_roles[0].inbound_enabled = true;
    config::save_to(&dir, &legacy).expect("save legacy v14 config");
    let (migrated, warning) = config::load_or_migrate(&dir, None);
    let restored = config::me_role_for_group(&migrated.me_roles, &group.id);
    h.check(
        warning.is_none()
            && migrated.version == config::CONFIG_VERSION
            && restored.is_some_and(|r| {
                r.inbound_enabled
                    && r.inbound_token.len() == 36
                    && r.webhook_enabled
                    && r.webhook_url == "https://example.com/out"
            }),
        "v14 config migrates to current version preserving outbound and regenerating inbound token",
    );

    let resolver = |id: &str| (id == role.id).then(|| token.clone());
    let json_body = r#"{"message":"构建通过","from":"CI","title":"告警"}"#;
    let raw = format!(
        "POST /webhook/{}?token={} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
        role.id,
        token,
        json_body.len(),
        json_body
    );
    h.check(
        webhook::parse_inbound_request(&raw, resolver)
            .as_ref()
            .is_ok_and(|msg| {
                msg.me_role_id == role.id && msg.message == "告警\n构建通过" && msg.from == "CI"
            }),
        "inbound request parses JSON message, title and sender via query token",
    );
    let header_body = r#"{"content":"发布完成"}"#;
    let raw_header = format!(
        "POST /webhook/{} HTTP/1.1\r\nX-IsMe-Token: {}\r\nContent-Length: {}\r\n\r\n{}",
        role.id,
        token,
        header_body.len(),
        header_body
    );
    h.check(
        webhook::parse_inbound_request(&raw_header, resolver)
            .as_ref()
            .is_ok_and(|msg| msg.message == "发布完成" && msg.from.is_empty()),
        "inbound request accepts X-IsMe-Token header and content field",
    );
    let plain = "请检查告警";
    let raw_plain = format!(
        "POST /webhook/{}?token={} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        role.id,
        token,
        plain.len(),
        plain
    );
    h.check(
        webhook::parse_inbound_request(&raw_plain, resolver)
            .as_ref()
            .is_ok_and(|msg| msg.message == plain),
        "inbound request accepts plain text body",
    );
    h.check(
        webhook::parse_inbound_request(&raw.replace(&token, "wrong-token"), resolver)
            == Err(webhook::InboundError::Token)
            && webhook::parse_inbound_request(&raw, |_| None) == Err(webhook::InboundError::Token),
        "inbound request rejects wrong token and disabled identities",
    );
    h.check(
        webhook::parse_inbound_request(&raw.replace("POST", "GET"), resolver)
            == Err(webhook::InboundError::Method)
            && webhook::parse_inbound_request(&raw.replace("/webhook/", "/other/"), resolver)
                == Err(webhook::InboundError::Path)
            && webhook::parse_inbound_request(
                &format!(
                    "POST /webhook/{}?token={} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
                    role.id,
                    token,
                    webhook::MAX_INBOUND_BODY_BYTES + 1,
                    "x"
                ),
                resolver,
            ) == Err(webhook::InboundError::TooLarge),
        "inbound request rejects bad method, path and oversized body",
    );

    let roles = Arc::new(vec![(role.id.clone(), token.clone())]);
    let shared: webhook::TokenResolver = Arc::new(move |id: &str| {
        roles
            .iter()
            .find(|(role_id, _)| role_id == id)
            .map(|(_, secret)| secret.clone())
    });
    let rx = webhook::start_inbound_listener_with(0, false, shared)
        .expect("start loopback inbound webhook listener");
    let port = webhook::inbound_port();
    h.check(
        port > 0,
        "inbound webhook listener binds an ephemeral loopback port",
    );

    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect loopback webhook");
    let post = format!(
        "POST /webhook/{}?token={} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
        role.id,
        token,
        json_body.len(),
        json_body
    );
    stream.write_all(post.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let received = rx.recv_blocking().ok();
    h.check(
        reply.starts_with("HTTP/1.1 200 OK")
            && reply.contains("{\"ok\":true}")
            && received.is_some_and(|msg| {
                msg.me_role_id == role.id && msg.message == "告警\n构建通过" && msg.from == "CI"
            }),
        "loopback HTTP POST returns 200 and delivers authenticated inbound message",
    );

    let mut bad = TcpStream::connect(("127.0.0.1", port)).expect("connect loopback webhook again");
    let bad_post = format!(
        "POST /webhook/{}?token=bad HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
        role.id,
        json_body.len(),
        json_body
    );
    bad.write_all(bad_post.as_bytes()).unwrap();
    bad.flush().unwrap();
    let mut bad_reply = String::new();
    bad.read_to_string(&mut bad_reply).unwrap();
    h.check(
        bad_reply.starts_with("HTTP/1.1 401 Unauthorized") && rx.try_recv().is_err(),
        "loopback HTTP POST with invalid token returns 401 without enqueueing",
    );

    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "接收 Webhook（入站）",
            "复制地址",
            "重置令牌",
            "允许接收 Webhook",
            "不允许接收 Webhook",
            "已重置入站 Webhook 令牌。",
            "已复制入站 Webhook 地址。",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "Me inbound webhook strings are localized in English",
    );
}

/// 自检群内机器人 w/r 状态统计与每个「我」独立的 1000 容量执行队列。
/// Checks group bot w/r counts and per-"Me" bounded guaranteed execution queues.
fn test_me_execution_queue_and_bot_counts(h: &mut Harness) {
    let counts = crate::group_task::group_bot_counts(
        ["g1", "g2"],
        [("g1", false), ("g1", true), ("g2", false), ("gx", true)],
    );
    h.check(
        counts.get("g1") == Some(&(1, 1)) && counts.get("g2") == Some(&(1, 0)) && counts.len() == 2,
        "group bot w/r counts derive from ready vs executing bot states per group",
    );
    let dir = h.root.join("me-queues");
    fs::create_dir_all(&dir).unwrap();
    let mut file = crate::group_task::MeQueuesFile::default();
    let req = |n: usize| crate::group_task::NewMeQueueItem {
        me_role_id: "me-alpha".to_string(),
        group_id: "g-alpha".to_string(),
        group_name: "Alpha".to_string(),
        message: format!("消息 {n}"),
        prompt: format!("消息 {n}"),
        speaker: "我".to_string(),
        target_bot_id: String::new(),
        target_bot_name: String::new(),
        chain_used: Vec::new(),
        exclude_bot_id: String::new(),
    };
    for n in 0..crate::group_task::ME_QUEUE_LIMIT {
        assert!(crate::group_task::enqueue_me_item(&mut file, req(n)).is_ok());
    }
    let overflow = crate::group_task::enqueue_me_item(&mut file, req(9999));
    h.check(
        file.items.len() == crate::group_task::ME_QUEUE_LIMIT
            && overflow.is_err()
            && crate::group_task::pending_for_role(&file, "me-alpha").len()
                == crate::group_task::ME_QUEUE_LIMIT,
        "each Me queue accepts exactly 1000 unexecuted messages",
    );
    let other = crate::group_task::NewMeQueueItem {
        me_role_id: "me-beta".to_string(),
        group_id: "g-beta".to_string(),
        group_name: "Beta".to_string(),
        message: "另一群的消息".to_string(),
        prompt: "另一群的消息".to_string(),
        speaker: "我".to_string(),
        target_bot_id: String::new(),
        target_bot_name: String::new(),
        chain_used: Vec::new(),
        exclude_bot_id: String::new(),
    };
    let beta = crate::group_task::enqueue_me_item(&mut file, other).unwrap();
    h.check(
        crate::group_task::pending_for_role(&file, "me-beta").len() == 1,
        "Me queues are isolated per identity",
    );
    let first_id = file.items[0].id.clone();
    file.items[0].linked_group_task_id = "gt-001".to_string();
    file.items[0].dispatched_at = Some(crate::tasks::unix_now());
    h.check(
        crate::group_task::me_item_by_group_task(&file, "gt-001")
            .is_some_and(|item| item.id == first_id && item.dispatched_at.is_some()),
        "dispatching links a queue item to its group task",
    );
    crate::group_task::release_me_item_for_group_task(&mut file, "gt-001");
    h.check(
        crate::group_task::me_item_by_group_task(&file, "gt-001").is_none()
            && file.items[0].attempts == 1
            && file.items[0].retry_at.is_some()
            && crate::group_task::me_retry_backoff_secs(1) == 5
            && crate::group_task::me_retry_backoff_secs(99) == 60,
        "failed dispatch returns to pending with bounded backoff for guaranteed retry",
    );
    file.items[0].linked_group_task_id = "gt-002".to_string();
    file.items[0].dispatched_at = Some(crate::tasks::unix_now());
    crate::group_task::complete_me_item_for_group_task(&mut file, "gt-002");
    h.check(
        crate::group_task::pending_for_role(&file, "me-alpha").len()
            == crate::group_task::ME_QUEUE_LIMIT - 1
            && crate::group_task::me_item_by_group_task(&file, "gt-002").is_none(),
        "executed item leaves the unexecuted queue",
    );
    let removed = crate::group_task::remove_me_item(&mut file, &beta.id);
    h.check(
        removed.is_some_and(|item| item.group_id == "g-beta")
            && crate::group_task::pending_for_role(&file, "me-beta").is_empty(),
        "user can delete one unexecuted item",
    );
    crate::group_task::remove_me_items_for_group(&mut file, "g-alpha");
    h.check(
        file.items.is_empty(),
        "deleting a group clears its unexecuted Me queue items",
    );
    let mut saved = crate::group_task::MeQueuesFile::default();
    crate::group_task::enqueue_me_item(&mut saved, req(1)).unwrap();
    crate::group_task::save_me_queues(&dir, &saved).unwrap();
    let loaded = crate::group_task::load_me_queues(&dir);
    h.check(
        loaded.items.len() == 1 && loaded.items[0].message == "消息 1",
        "Me queues persist and reload from the private config directory",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "w {} / r {}",
            "队列中暂无未执行的消息",
            "待派发",
            "已派发待接单",
            "仅显示前 {} 条，共 {} 条未执行消息",
            "执行队列（未执行 {} / {}）",
            "「我」发出的每条消息都会进入独立队列，确保由机器人执行；未执行的数据可在下方查看并逐条删除。",
            "保存「我」执行队列失败：{}",
            "「我」的执行队列入队失败：{}",
            "「我」的执行队列已满（{}）",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "Me execution queue strings are localized in English",
    );
}

/// 自检群聊思维沉淀按「每机器人每 N 轮或每 T 秒」周期读取并归零重新计数。
/// Checks per-bot periodic group memory reads (configurable turns/seconds) and counter reset.
fn test_group_memory_periodic_read(h: &mut Harness) {
    use crate::group_context::MemoryReadStates;
    let dir = h.root.join("periodic-memory");
    fs::create_dir_all(&dir).unwrap();
    let group = config::Group {
        id: "g-periodic".to_string(),
        name: "周期读取群".to_string(),
        created_at: 1_760_000_000,
        memory_rounds: config::DEFAULT_GROUP_MEMORY_ROUNDS,
        memory_interval_secs: config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
    };
    let mut file = config::BotsFile {
        version: 16,
        bots: Vec::new(),
        groups: vec![group.clone()],
        me_roles: vec![config::make_me_role(&group.id)],
        notify_rules: Vec::new(),
        selected: 0,
    };
    config::save_to(&dir, &file).unwrap();
    let (loaded, warning) = config::load_or_migrate(&dir, None);
    let upgraded = loaded
        .groups
        .first()
        .cloned()
        .unwrap_or_else(|| group.clone());
    h.check(
        warning.is_none()
            && loaded.version == config::CONFIG_VERSION
            && config::CONFIG_VERSION == 17
            && upgraded.memory_rounds == 15
            && upgraded.memory_interval_secs == 3600,
        "v16 config upgrades to v17 with 15-round / 1-hour memory read thresholds",
    );
    file.version = 17;
    file.groups[0].memory_rounds = 4;
    file.groups[0].memory_interval_secs = 120;
    config::save_to(&dir, &file).unwrap();
    let (custom, _) = config::load_or_migrate(&dir, None);
    h.check(
        custom
            .groups
            .first()
            .is_some_and(|g| g.memory_rounds == 4 && g.memory_interval_secs == 120),
        "custom memory read thresholds persist across reloads",
    );
    let clamped = config::normalize(config::BotsFile {
        version: 17,
        bots: Vec::new(),
        groups: vec![config::Group {
            memory_rounds: 0,
            memory_interval_secs: 0,
            ..group.clone()
        }],
        me_roles: Vec::new(),
        notify_rules: Vec::new(),
        selected: 0,
    });
    h.check(
        clamped.groups[0].memory_rounds == config::DEFAULT_GROUP_MEMORY_ROUNDS
            && clamped.groups[0].memory_interval_secs == config::DEFAULT_GROUP_MEMORY_INTERVAL_SECS,
        "zero memory read thresholds fall back to the 15-round / 1-hour defaults",
    );

    let base = 1_760_000_000u64;
    let mut states = MemoryReadStates::default();
    h.check(
        states.should_read("g1", "bot-a", base, 15, 3600),
        "a bot that never read the memory file reads it on its first dispatch",
    );
    states.mark_read("g1", "bot-a", base);
    h.check(
        states
            .state("g1", "bot-a")
            .is_some_and(|s| s.rounds == 0 && s.last_read_at == base)
            && !states.should_read("g1", "bot-a", base + 10, 15, 3600),
        "marking a read resets the bot's group counter to 0 and records the timestamp",
    );
    for _ in 0..14 {
        states.note_round("g1", "bot-a");
    }
    h.check(
        states.state("g1", "bot-a").is_some_and(|s| s.rounds == 14)
            && !states.should_read("g1", "bot-a", base + 20, 15, 3600),
        "14 completed turns do not trigger a memory read yet",
    );
    states.note_round("g1", "bot-a");
    h.check(
        states.should_read("g1", "bot-a", base + 20, 15, 3600),
        "15 completed turns trigger one memory read for that bot",
    );
    states.mark_read("g1", "bot-a", base + 20);
    h.check(
        states
            .state("g1", "bot-a")
            .is_some_and(|s| s.rounds == 0 && s.last_read_at == base + 20)
            && !states.should_read("g1", "bot-a", base + 30, 15, 3600),
        "after reading, the bot's 15-turn counter restarts from 0",
    );
    // 群聊内不同机器人独立计数：bot-b 未读过仍应读取，bot-a 计数不受影响。
    states.note_round("g1", "bot-a");
    h.check(
        states.should_read("g1", "bot-b", base + 30, 15, 3600)
            && states.state("g1", "bot-b").is_none()
            && states.state("g1", "bot-a").is_some_and(|s| s.rounds == 1),
        "bots in the same group keep independent round counters",
    );
    let custom_limit = 4u32;
    states.mark_read("g1", "bot-b", base + 20);
    for _ in 0..3 {
        states.note_round("g1", "bot-b");
    }
    h.check(
        !states.should_read("g1", "bot-b", base + 30, custom_limit, 3600) && {
            states.note_round("g1", "bot-b");
            states.should_read("g1", "bot-b", base + 30, custom_limit, 3600)
        },
        "the round threshold is adjustable per group",
    );
    h.check(
        !states.should_read("g1", "bot-a", base + 20 + 3599, 15, 3600)
            && states.should_read("g1", "bot-a", base + 20 + 3600, 15, 3600),
        "the 1-hour time threshold is adjustable and triggers a read before 15 turns",
    );
    h.check(
        states.should_read("g1", "bot-a", base + 20 + 60, 15, 60),
        "a custom time threshold triggers a read",
    );

    let store = h.root.join("memory-reads-store");
    fs::create_dir_all(&store).unwrap();
    group_context::save_memory_reads(&store, &states).unwrap();
    let mut reloaded = group_context::load_memory_reads(&store);
    h.check(
        reloaded
            .state("g1", "bot-a")
            .is_some_and(|s| s.rounds == 1 && s.last_read_at == base + 20)
            && reloaded.state("g1", "bot-b").is_some_and(|s| s.rounds == 4),
        "per-bot memory read counters persist in memory_reads.json",
    );
    reloaded.remove_group("g1");
    h.check(
        reloaded.state("g1", "bot-a").is_none(),
        "deleting a group drops its read counters",
    );
    reloaded.mark_read("g2", "bot-a", base);
    reloaded.mark_read("g2", "bot-b", base);
    reloaded.remove_bot("bot-a");
    h.check(
        reloaded.state("g2", "bot-a").is_none() && reloaded.state("g2", "bot-b").is_some(),
        "deleting a bot drops its counters in every group",
    );

    let root = h.root.join("memory-periodic");
    let entry = group_context::ContextEntry::memory(base, "阿明", "完成", "# 周期读取记忆");
    assert!(group_context::append_entry(&root, "周期读取群", &entry).is_ok());
    h.check(
        group_context::recent_context_block(&root, "周期读取群")
            .unwrap()
            .contains("# 周期读取记忆"),
        "periodically read group memory context is available from the file",
    );
    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "查看群聊管理",
            "保存群聊设置",
            "思维沉淀读取规则",
            "轮次（默认 15）",
            "时间（秒，默认 3600 = 1 小时）",
            "群聊暂未绑定机器人",
            "本群累计 {} / {} 轮",
            "群聊内每个机器人独立计数：累计满设定轮次，或距上次读取达到设定秒数时，在下次派发任务时读取一次 ~/.isme/memory/<群名>/<群名>.md；读取后该机器人本群计数归零并重新统计。",
            "群聊机器人已移入聊天内展示；这里可查看绑定了哪些机器人，并调整思维沉淀读取周期。",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "group management & periodic memory reading strings are localized in English",
    );
}

/// 自检机器人 100 轮生命周期计数与销毁前 AGENTS.md 精炼流程。
/// Self-checks the 100-round bot lifecycle and pre-retirement AGENTS.md refinement.
fn test_bot_lifecycle_and_agents_md(h: &mut Harness) {
    h.check(
        config::BOT_LIFECYCLE_ROUNDS == 100,
        "bot lifecycle round limit is 100",
    );
    let bot = config::BotConfig::default_for(config::Provider::Pi);
    h.check(
        bot.run_rounds == 0,
        "new bots start with zero completed rounds",
    );
    let mut file = config::BotsFile::default();
    let mut with_rounds = bot.clone();
    with_rounds.run_rounds = 99;
    file.bots.push(with_rounds);
    assert!(config::save_to(&h.root, &file).is_ok());
    let loaded = config::load_existing(&h.root).unwrap().unwrap();
    h.check(
        loaded.bots[0].run_rounds == 99,
        "completed round count survives bots.json round-trip",
    );
    let legacy = r#"{"version":1,"bots":[{"provider":"pi","name":"旧机器人","avatar":"🤖","avatar_color":0,"command":"pi","cwd":"","env":"","extra_args":"","model":"","thinking":"","permission_mode":"","approve_project":false,"approval_policy":"","tools_preset":"default","tools_allow":"","tools_deny":"","system_prompt":"","max_turns":""}],"selected":0}"#;
    let parsed: config::BotsFile = serde_json::from_str(legacy).unwrap();
    h.check(
        parsed.bots[0].run_rounds == 0 && parsed.bots[0].lifecycle_rounds.is_none(),
        "legacy bots without lifecycle fields default to zero rounds and global limit",
    );
    let mut custom = bot.clone();
    custom.lifecycle_rounds = Some(25);
    file.bots.push(custom);
    assert!(config::save_to(&h.root, &file).is_ok());
    let loaded = config::load_existing(&h.root).unwrap().unwrap();
    h.check(
        loaded.bots[1].lifecycle_rounds == Some(25),
        "per-bot lifecycle round override survives bots.json round-trip",
    );
    h.check(
        config::effective_lifecycle_rounds(None, 100) == 100
            && config::effective_lifecycle_rounds(Some(0), 100) == 0
            && config::effective_lifecycle_rounds(Some(25), 100) == 25
            && config::effective_lifecycle_rounds(Some(u32::MAX), 100)
                == config::MAX_BOT_LIFECYCLE_ROUNDS,
        "effective lifecycle rounds resolve override, global default and cap",
    );
    let legacy_global = r#"{"version":5,"default_cwd":"~"}"#;
    let parsed_global: config::GlobalFile = serde_json::from_str(legacy_global).unwrap();
    assert!(config::save_global(&h.root, &mut config::sanitize_global(parsed_global)).is_ok());
    h.check(
        config::load_global(&h.root).bot_lifecycle_rounds == config::BOT_LIFECYCLE_ROUNDS,
        "legacy global.json defaults to 100 lifecycle rounds",
    );
    let mut global_file = config::GlobalFile {
        bot_lifecycle_rounds: 0,
        ..config::GlobalFile::default()
    };
    assert!(config::save_global(&h.root, &mut global_file).is_ok());
    h.check(
        config::load_global(&h.root).bot_lifecycle_rounds == 0,
        "global lifecycle rounds can be disabled with zero",
    );

    let cwd = h.root.join("agents-project");
    fs::create_dir_all(cwd.join(".git")).unwrap();
    fs::create_dir_all(cwd.join("src")).unwrap();
    fs::write(cwd.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
    fs::write(cwd.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(cwd.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    let snapshot = crate::agents_md::project_snapshot(&cwd);
    h.check(
        snapshot.contains("src/main.rs") && !snapshot.contains(".git/HEAD"),
        "AGENTS.md project snapshot lists source files and skips .git",
    );
    let created_prompt = crate::agents_md::build_prompt(&cwd, &snapshot, None);
    h.check(
        created_prompt.contains("没有 AGENTS.md") && created_prompt.contains("请创建一份"),
        "AGENTS.md creation prompt asks for a project-specific document",
    );
    let compressed_prompt =
        crate::agents_md::build_prompt(&cwd, &snapshot, Some("# 旧文档\n重复内容\n"));
    h.check(
        compressed_prompt.contains("已有 AGENTS.md")
            && compressed_prompt.contains("压缩精炼")
            && compressed_prompt.contains("# 旧文档"),
        "AGENTS.md compression prompt preserves existing content while asking to refine it",
    );
    h.check(
        crate::agents_md::clean_output("```markdown\n# 项目\n\n- 命令\n```\n")
            == "# 项目\n\n- 命令\n"
            && crate::agents_md::clean_output("   ").is_empty(),
        "AGENTS.md output strips fences and rejects empty answers",
    );
    fs::write(cwd.join(crate::agents_md::AGENTS_FILE), "# 旧版 AGENTS\n").unwrap();
    let backup_dir = h.root.join("agents-md-backup");
    let backup = crate::agents_md::backup_existing(&cwd, &backup_dir, "20261229_120000")
        .unwrap()
        .is_some();
    let written = crate::agents_md::write_agents_md(&cwd, "# 精炼 AGENTS\n\n- cargo test\n");
    h.check(
        backup
            && written.is_ok()
            && fs::read_to_string(cwd.join(crate::agents_md::AGENTS_FILE))
                .unwrap()
                .contains("cargo test")
            && fs::read_dir(&backup_dir).unwrap().count() == 1,
        "AGENTS.md refinement backs up the previous version and writes validated content",
    );
    h.check(
        crate::agents_md::read_existing(&cwd).unwrap().as_deref()
            == Some("# 精炼 AGENTS\n\n- cargo test\n"),
        "refined AGENTS.md can be read back",
    );

    let keys: HashSet<&str> = crate::i18n_en::EN_TABLE.iter().map(|(k, _)| *k).collect();
    h.check(
        [
            "重要提示：每个机器人执行满 {} 轮任务后自动销毁",
            "销毁前会用 AI 优化项目 AGENTS.md（不存在则按项目新建，存在则压缩精炼以提升 AI 处理性能），随后自动删除该机器人及其配置、对话与绑定关系；项目文件、思维沉淀与报告会保留。",
            "生命周期：已执行 {} / {} 轮，满额后自动销毁",
            "已满 {} 轮：正在优化项目 AGENTS.md 并即将自动销毁",
            "已创建机器人并保存到 bots.json；每执行满 {} 轮任务将自动优化项目 AGENTS.md 并销毁该机器人。",
            "机器人「{}」已执行满 {} 轮任务，正在优化项目 AGENTS.md，完成后将自动销毁。",
            "机器人「{}」已执行满 {} 轮，{}，现已自动销毁；项目文件与思维沉淀已保留。",
            "已创建机器人并保存到 bots.json；当前已关闭自动销毁。",
            "提示：当前已关闭机器人自动销毁",
            "轮数可在“设置 → 全局设置 → 机器人生命周期”中修改（默认 100，填 0 表示不自动销毁），也可以在单个机器人的设置页单独覆盖；开启后销毁前会用 AI 新建或压缩精炼项目 AGENTS.md。",
            "销毁前会用 AI 优化项目 AGENTS.md（不存在则按项目新建，存在则压缩精炼以提升 AI 处理性能），随后自动删除该机器人及其配置、对话与绑定关系；项目文件、思维沉淀与报告会保留。轮数可在全局设置或单个机器人设置中调整，填 0 可关闭自动销毁。",
            "生命周期：已执行 {} 轮（自动销毁已关闭）",
            "自动销毁轮数（本机器人）",
            "留空跟随全局设置（当前 {} 轮，0 表示不自动销毁）；填正整数可单独覆盖，保存后生效。",
            "自动销毁轮数必须是不小于 0 的整数（0 表示不自动销毁）。",
            "机器人生命周期",
            "配置机器人自动销毁前的任务轮数；销毁前 AI 会新建或压缩精炼项目 AGENTS.md，单个机器人可在自己的设置页覆盖该轮数。",
            "自动销毁轮数（默认）",
            "默认 {} 轮；填 0 表示关闭自动销毁。机器人每完成一次任务计 1 轮（含完成、失败与取消），达到上限后先优化项目 AGENTS.md 再自动销毁。",
            "当前：已关闭自动销毁（新建机器人也不会自动销毁）。",
            "当前生效：{} 轮；已执行轮数保存在 bots.json，修改后对新达到上限的机器人立即生效。",
        ]
        .iter()
        .all(|key| keys.contains(key)),
        "bot lifecycle and AGENTS.md strings are localized in English",
    );
}

/// 返回按键升序拷贝，用于校验词典排序。
/// Returns a sorted copy of the keys for dictionary order checks.
fn sorted_copy<'a>(keys: &[&'a str]) -> Vec<&'a str> {
    let mut out = keys.to_vec();
    out.sort_unstable();
    out
}
