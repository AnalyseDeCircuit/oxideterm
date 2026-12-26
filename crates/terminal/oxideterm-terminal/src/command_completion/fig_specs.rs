use super::{
    TerminalFigArgType, TerminalFigOptionSpec, TerminalFigSpec, TerminalFigSubcommandSpec,
};
use std::sync::{Arc, Mutex};

const TERMINAL_COMMAND_SPECS_FILENAME: &str = "terminal-command-specs.json";

static TERMINAL_FIG_SPECS: Mutex<Option<TerminalFigSpecCache>> = Mutex::new(None);

#[derive(Clone)]
struct TerminalFigSpecCache {
    index: Arc<super::fig_provider::FigIndex>,
    path: std::path::PathBuf,
    modified: Option<std::time::SystemTime>,
    specs: Arc<[TerminalFigSpec]>,
    user_count: usize,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum TerminalFigSpecConfigRoot {
    Specs { specs: Vec<TerminalFigSpecConfig> },
    List(Vec<TerminalFigSpecConfig>),
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalFigSpecConfig {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    subcommands: Vec<TerminalFigSubcommandConfig>,
    #[serde(default)]
    options: Vec<TerminalFigOptionConfig>,
    #[serde(default)]
    args: TerminalFigArgType,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum TerminalFigSubcommandConfig {
    Name(String),
    Spec {
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        options: Vec<TerminalFigOptionConfig>,
        #[serde(default)]
        args: TerminalFigArgType,
    },
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalFigOptionConfig {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    args: TerminalFigArgType,
}

impl From<TerminalFigOptionConfig> for TerminalFigOptionSpec {
    fn from(config: TerminalFigOptionConfig) -> Self {
        Self {
            name: config.name,
            description: config.description,
            args: config.args,
        }
    }
}

impl TerminalFigOptionConfig {
    fn into_value(self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "name": self.name,
            "args": terminal_fig_arg_type_value(self.args),
        });
        if let Some(description) = self.description {
            value["description"] = serde_json::json!(description);
        }
        value
    }
}

impl From<TerminalFigSubcommandConfig> for TerminalFigSubcommandSpec {
    fn from(config: TerminalFigSubcommandConfig) -> Self {
        match config {
            TerminalFigSubcommandConfig::Name(name) => subcommand(name),
            TerminalFigSubcommandConfig::Spec {
                name,
                description,
                options,
                args,
            } => TerminalFigSubcommandSpec {
                name,
                description,
                options: options.into_iter().map(Into::into).collect(),
                args,
            },
        }
    }
}

impl TerminalFigSubcommandConfig {
    fn into_value(self) -> serde_json::Value {
        match self {
            Self::Name(name) => serde_json::json!(name),
            Self::Spec {
                name,
                description,
                options,
                args,
            } => {
                let mut value = serde_json::json!({
                    "name": name,
                    "options": options.into_iter().map(TerminalFigOptionConfig::into_value).collect::<Vec<_>>(),
                    "args": terminal_fig_arg_type_value(args),
                });
                if let Some(description) = description {
                    value["description"] = serde_json::json!(description);
                }
                value
            }
        }
    }
}

impl From<TerminalFigSpecConfig> for TerminalFigSpec {
    fn from(config: TerminalFigSpecConfig) -> Self {
        TerminalFigSpec {
            description: config.description.unwrap_or_else(|| config.name.clone()),
            name: config.name,
            subcommands: config.subcommands.into_iter().map(Into::into).collect(),
            options: config.options.into_iter().map(Into::into).collect(),
            args: config.args,
        }
    }
}

impl TerminalFigSpecConfig {
    fn into_value(self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "name": self.name,
            "subcommands": self.subcommands.into_iter().map(TerminalFigSubcommandConfig::into_value).collect::<Vec<_>>(),
            "options": self.options.into_iter().map(TerminalFigOptionConfig::into_value).collect::<Vec<_>>(),
            "args": terminal_fig_arg_type_value(self.args),
        });
        if let Some(description) = self.description {
            value["description"] = serde_json::json!(description);
        }
        value
    }
}

fn terminal_fig_arg_type_value(arg_type: TerminalFigArgType) -> &'static str {
    match arg_type {
        TerminalFigArgType::None => "none",
        TerminalFigArgType::Path => "path",
        TerminalFigArgType::File => "file",
        TerminalFigArgType::Directory => "directory",
        TerminalFigArgType::Value => "value",
        TerminalFigArgType::Command => "command",
    }
}

pub fn cached_fig_suggestions(
    settings: &std::path::Path,
    parsed: &crate::TerminalShellParseResult,
) -> Vec<super::TerminalCommandSuggestion> {
    let path = terminal_command_specs_path(settings);
    let cached = TERMINAL_FIG_SPECS
        .lock()
        .ok()
        .and_then(|c| c.as_ref().filter(|s| s.path == path).cloned());
    let Some(cached) = cached else {
        return Vec::new();
    };
    super::fig_provider::suggestions(parsed, &cached.specs, Some(&cached.index))
}
pub fn cached_fig_specs(settings: &std::path::Path) -> Option<Arc<[TerminalFigSpec]>> {
    let path = terminal_command_specs_path(settings);
    TERMINAL_FIG_SPECS
        .lock()
        .ok()?
        .as_ref()
        .filter(|s| s.path == path)
        .map(|s| s.specs.clone())
}
pub fn terminal_fig_specs(settings_path: &std::path::Path) -> Arc<[TerminalFigSpec]> {
    load_terminal_fig_specs(settings_path).specs
}

pub fn terminal_command_specs_path(settings_path: &std::path::Path) -> std::path::PathBuf {
    settings_path
        .parent()
        .unwrap_or(settings_path)
        .join(TERMINAL_COMMAND_SPECS_FILENAME)
}

pub fn terminal_command_specs_example_json() -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "specs": [
            {
                "name": "demo",
                "description": "Demo command",
                "subcommands": [
                    {
                        "name": "run",
                        "description": "Run demo",
                        "options": [
                            { "name": "--profile", "description": "Profile name", "args": "value" }
                        ],
                        "args": "path"
                    }
                ],
                "options": [
                    { "name": "--config", "description": "Config file", "args": "file" }
                ],
                "args": "path"
            }
        ]
    }))
    .unwrap_or_else(|_| "{\n  \"specs\": []\n}".to_string())
}

pub fn terminal_command_specs_editor_initial_json(value: &str) -> String {
    // The native settings editor paints the example as real editable content
    // when no custom spec file exists; keep hit-testing and button actions tied
    // to the same text the user sees.
    if value.trim().is_empty() {
        terminal_command_specs_example_json()
    } else {
        value.to_string()
    }
}

pub fn normalize_terminal_command_specs_json(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok("{\n  \"specs\": []\n}".to_string());
    }
    let root = serde_json::from_str::<TerminalFigSpecConfigRoot>(trimmed)
        .map_err(|error| error.to_string())?;
    let specs = match root {
        TerminalFigSpecConfigRoot::Specs { specs } => specs,
        TerminalFigSpecConfigRoot::List(specs) => specs,
    };
    let mut normalized = Vec::new();
    for spec in specs {
        if spec.name.trim().is_empty() {
            return Err("Command spec name is required.".to_string());
        }
        normalized.push(spec.into_value());
    }
    serde_json::to_string_pretty(&serde_json::json!({ "specs": normalized }))
        .map_err(|error| error.to_string())
}

pub fn user_terminal_fig_specs_count(settings_path: &std::path::Path) -> usize {
    load_terminal_fig_specs(settings_path).user_count
}

pub fn invalidate_user_terminal_fig_specs(settings_path: &std::path::Path) {
    let path = terminal_command_specs_path(settings_path);
    if let Ok(mut cache) = TERMINAL_FIG_SPECS.lock()
        && cache.as_ref().is_some_and(|entry| entry.path == path)
    {
        *cache = None;
    }
}

fn load_terminal_fig_specs(settings_path: &std::path::Path) -> TerminalFigSpecCache {
    let path = terminal_command_specs_path(settings_path);

    let modified = std::fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .ok();
    if let Ok(guard) = TERMINAL_FIG_SPECS.lock()
        && let Some(snapshot) = guard.as_ref()
        && snapshot.path == path
        && snapshot.modified == modified
    {
        return snapshot.clone();
    }

    let configs = match std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<TerminalFigSpecConfigRoot>(&bytes).ok())
    {
        Some(
            TerminalFigSpecConfigRoot::Specs { specs } | TerminalFigSpecConfigRoot::List(specs),
        ) => specs,
        None => Vec::new(),
    };
    let mut specs = built_in_terminal_fig_specs();
    let mut positions = std::collections::HashMap::new();
    for (i, s) in specs.iter().enumerate() {
        positions.entry(s.name.clone()).or_insert(i);
    }
    let mut user_count = 0;
    for config in configs
        .into_iter()
        .filter(|spec| !spec.name.trim().is_empty())
    {
        let custom = TerminalFigSpec::from(config);
        user_count += 1;
        if let Some(&pos) = positions.get(&custom.name) {
            specs[pos] = custom;
        } else {
            positions.insert(custom.name.clone(), specs.len());
            specs.push(custom);
        }
    }
    let snapshot = TerminalFigSpecCache {
        index: Arc::new(super::fig_provider::FigIndex::new(&specs)),
        path,
        modified,
        specs: specs.into(),
        user_count,
    };
    if let Ok(mut cache) = TERMINAL_FIG_SPECS.lock() {
        *cache = Some(snapshot.clone());
    }
    snapshot
}

fn option(
    name: impl Into<String>,
    description: Option<&str>,
    args: TerminalFigArgType,
) -> TerminalFigOptionSpec {
    TerminalFigOptionSpec {
        name: name.into(),
        description: description.map(ToString::to_string),
        args,
    }
}

fn subcommand(name: impl Into<String>) -> TerminalFigSubcommandSpec {
    TerminalFigSubcommandSpec {
        name: name.into(),
        description: None,
        options: Vec::new(),
        args: TerminalFigArgType::None,
    }
}

fn subcommand_with_options(
    name: impl Into<String>,
    description: Option<&str>,
    options: Vec<TerminalFigOptionSpec>,
    args: TerminalFigArgType,
) -> TerminalFigSubcommandSpec {
    TerminalFigSubcommandSpec {
        name: name.into(),
        description: description.map(ToString::to_string),
        options,
        args,
    }
}

fn subcommands(names: &[&str]) -> Vec<TerminalFigSubcommandSpec> {
    names.iter().copied().map(subcommand).collect()
}

fn common_terminal_fig_options() -> Vec<TerminalFigOptionSpec> {
    use TerminalFigArgType::None as NoArg;
    vec![
        option("-h", Some("Show help"), NoArg),
        option("--help", Some("Show help"), NoArg),
        option("-v", Some("Verbose output"), NoArg),
        option("--version", Some("Show version"), NoArg),
    ]
}

fn terminal_fig_spec(
    name: &str,
    description: &str,
    subcommands: Vec<TerminalFigSubcommandSpec>,
    extra_options: Vec<TerminalFigOptionSpec>,
    args: TerminalFigArgType,
) -> TerminalFigSpec {
    let mut options = common_terminal_fig_options();
    options.extend(extra_options);
    TerminalFigSpec {
        name: name.to_string(),
        description: description.to_string(),
        subcommands,
        options,
        args,
    }
}

pub fn built_in_terminal_fig_specs() -> Vec<TerminalFigSpec> {
    use TerminalFigArgType::{Command, Directory, File, None as NoArg, Path, Value};
    vec![
        terminal_fig_spec(
            "git",
            "Distributed version control",
            vec![
                subcommand_with_options(
                    "add",
                    Some("Add file contents to the index"),
                    vec![option("-p", None, NoArg), option("--patch", None, NoArg)],
                    Path,
                ),
                subcommand("branch"),
                subcommand("checkout"),
                subcommand_with_options(
                    "clone",
                    Some("Clone a repository"),
                    vec![option("--depth", None, Value), option("-b", None, Value)],
                    Path,
                ),
                subcommand_with_options(
                    "commit",
                    Some("Record changes"),
                    vec![
                        option("-m", Some("Commit message"), Value),
                        option("--amend", None, NoArg),
                        option("--no-edit", None, NoArg),
                    ],
                    NoArg,
                ),
                subcommand_with_options(
                    "diff",
                    Some("Show changes"),
                    vec![
                        option("--cached", None, NoArg),
                        option("--stat", None, NoArg),
                    ],
                    Path,
                ),
                subcommand("fetch"),
                subcommand("init"),
                subcommand_with_options(
                    "log",
                    Some("Show commit logs"),
                    vec![
                        option("--oneline", None, NoArg),
                        option("--graph", None, NoArg),
                    ],
                    NoArg,
                ),
                subcommand("merge"),
                subcommand("pull"),
                subcommand("push"),
                subcommand_with_options(
                    "rebase",
                    Some("Reapply commits"),
                    vec![
                        option("-i", None, NoArg),
                        option("--continue", None, NoArg),
                        option("--abort", None, NoArg),
                    ],
                    NoArg,
                ),
                subcommand("remote"),
                subcommand("reset"),
                subcommand("restore"),
                subcommand("show"),
                subcommand("stash"),
                subcommand("status"),
                subcommand("switch"),
            ],
            vec![
                option("-C", Some("Run as if git was started in path"), Directory),
                option("--git-dir", None, Directory),
                option("--work-tree", None, Directory),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "npm",
            "Node package manager",
            subcommands(&[
                "install", "run", "test", "start", "build", "publish", "update", "init", "exec",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "pnpm",
            "Fast Node package manager",
            subcommands(&[
                "install", "run", "test", "start", "build", "add", "remove", "update", "exec",
                "dlx",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "yarn",
            "Node package manager",
            subcommands(&[
                "install", "run", "test", "start", "build", "add", "remove", "upgrade", "dlx",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "bun",
            "JavaScript runtime and toolkit",
            subcommands(&["run", "test", "install", "add", "remove", "build", "x"]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "node",
            "JavaScript runtime",
            subcommands(&[]),
            vec![option("-e", None, Value)],
            File,
        ),
        terminal_fig_spec(
            "python",
            "Python interpreter",
            subcommands(&["-m"]),
            vec![option("-m", None, Command)],
            File,
        ),
        terminal_fig_spec(
            "pip",
            "Python package installer",
            subcommands(&["install", "uninstall", "list", "show", "freeze", "search"]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "cargo",
            "Rust package manager",
            vec![
                subcommand_with_options(
                    "build",
                    None,
                    vec![
                        option("--release", None, NoArg),
                        option("--target", None, Value),
                    ],
                    NoArg,
                ),
                subcommand("check"),
                subcommand("clippy"),
                subcommand("doc"),
                subcommand("fmt"),
                subcommand("new"),
                subcommand_with_options(
                    "run",
                    None,
                    vec![
                        option("--release", None, NoArg),
                        option("--bin", None, Value),
                    ],
                    NoArg,
                ),
                subcommand_with_options(
                    "test",
                    None,
                    vec![
                        option("--release", None, NoArg),
                        option("--package", None, Value),
                    ],
                    NoArg,
                ),
                subcommand("update"),
            ],
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "rustup",
            "Rust toolchain manager",
            subcommands(&[
                "default",
                "show",
                "target",
                "toolchain",
                "update",
                "component",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "docker",
            "Container platform",
            subcommands(&[
                "build", "compose", "exec", "images", "logs", "ps", "pull", "push", "rm", "rmi",
                "run", "start", "stop",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "kubectl",
            "Kubernetes CLI",
            subcommands(&[
                "apply",
                "config",
                "create",
                "delete",
                "describe",
                "exec",
                "get",
                "logs",
                "patch",
                "port-forward",
            ]),
            vec![
                option("-f", Some("Filename, directory, or URL"), Path),
                option("--filename", None, Path),
                option("-n", Some("Namespace"), Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "ssh",
            "OpenSSH remote login",
            subcommands(&[]),
            vec![
                option("-i", None, File),
                option("-p", None, Value),
                option("-J", Some("Jump host"), Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "scp",
            "Secure copy",
            subcommands(&[]),
            vec![option("-i", None, File), option("-P", None, Value)],
            Path,
        ),
        terminal_fig_spec(
            "rsync",
            "Fast file copy",
            subcommands(&[]),
            vec![
                option("-a", None, NoArg),
                option("-z", None, NoArg),
                option("--delete", None, NoArg),
            ],
            Path,
        ),
        terminal_fig_spec(
            "tar",
            "Archive utility",
            subcommands(&[]),
            vec![option("-f", None, File), option("-C", None, Directory)],
            Path,
        ),
        terminal_fig_spec(
            "curl",
            "Transfer URLs",
            subcommands(&[]),
            vec![
                option("-o", None, File),
                option("-H", None, Value),
                option("-X", None, Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "wget",
            "Download files",
            subcommands(&[]),
            vec![option("-O", None, File), option("-P", None, Directory)],
            NoArg,
        ),
        terminal_fig_spec(
            "grep",
            "Search text",
            subcommands(&[]),
            vec![
                option("-r", None, NoArg),
                option("-i", None, NoArg),
                option("-n", None, NoArg),
            ],
            Path,
        ),
        terminal_fig_spec(
            "rg",
            "ripgrep search",
            subcommands(&[]),
            vec![
                option("-i", None, NoArg),
                option("-n", None, NoArg),
                option("--glob", None, Value),
            ],
            Path,
        ),
        terminal_fig_spec(
            "find",
            "Find files",
            subcommands(&[]),
            vec![option("-name", None, Value), option("-type", None, Value)],
            Directory,
        ),
        terminal_fig_spec(
            "ls",
            "List directory contents",
            subcommands(&[]),
            vec![
                option("-a", None, NoArg),
                option("-l", None, NoArg),
                option("-s", None, NoArg),
                option("--all", None, NoArg),
            ],
            Path,
        ),
        terminal_fig_spec(
            "cd",
            "Change directory",
            subcommands(&[]),
            vec![],
            Directory,
        ),
        terminal_fig_spec(
            "mkdir",
            "Create directories",
            subcommands(&[]),
            vec![option("-p", None, NoArg)],
            Directory,
        ),
        terminal_fig_spec(
            "rm",
            "Remove files",
            subcommands(&[]),
            vec![option("-r", None, NoArg), option("-f", None, NoArg)],
            Path,
        ),
        terminal_fig_spec(
            "cp",
            "Copy files",
            subcommands(&[]),
            vec![option("-r", None, NoArg), option("-p", None, NoArg)],
            Path,
        ),
        terminal_fig_spec("mv", "Move files", subcommands(&[]), vec![], Path),
        terminal_fig_spec(
            "chmod",
            "Change file modes",
            subcommands(&[]),
            vec![option("-R", None, NoArg)],
            Path,
        ),
        terminal_fig_spec(
            "chown",
            "Change owner/group",
            subcommands(&[]),
            vec![option("-R", None, NoArg)],
            Path,
        ),
        terminal_fig_spec(
            "ps",
            "Process status",
            subcommands(&[]),
            vec![
                option("-a", None, NoArg),
                option("-u", None, NoArg),
                option("-x", None, NoArg),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "kill",
            "Send signal to process",
            subcommands(&[]),
            vec![option("-9", None, NoArg), option("-TERM", None, NoArg)],
            NoArg,
        ),
        terminal_fig_spec(
            "systemctl",
            "Control systemd",
            subcommands(&[
                "status",
                "start",
                "stop",
                "restart",
                "reload",
                "enable",
                "disable",
                "list-units",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "brew",
            "Homebrew package manager",
            subcommands(&[
                "install",
                "uninstall",
                "update",
                "upgrade",
                "search",
                "info",
                "services",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "gh",
            "GitHub CLI",
            subcommands(&["auth", "browse", "issue", "pr", "repo", "run", "workflow"]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "sed",
            "Stream editor",
            subcommands(&[]),
            vec![
                option("-E", None, NoArg),
                option("-e", None, Value),
                option("-f", None, File),
                option("-i", None, Value),
            ],
            Path,
        ),
        terminal_fig_spec(
            "awk",
            "Pattern scanning and processing language",
            subcommands(&[]),
            vec![
                option("-F", Some("Input field separator"), Value),
                option("-f", None, File),
                option("-v", Some("Variable assignment"), Value),
            ],
            Path,
        ),
        terminal_fig_spec(
            "jq",
            "JSON processor",
            subcommands(&[]),
            vec![
                option("-r", None, NoArg),
                option("-c", None, NoArg),
                option("-f", None, File),
                option("--arg", None, Value),
            ],
            File,
        ),
        terminal_fig_spec(
            "make",
            "Build automation",
            subcommands(&[]),
            vec![
                option("-C", None, Directory),
                option("-f", None, File),
                option("-j", None, Value),
            ],
            Value,
        ),
        terminal_fig_spec(
            "cmake",
            "Cross-platform build system",
            subcommands(&["--build", "--install", "--preset", "--workflow"]),
            vec![
                option("-S", None, Directory),
                option("-B", None, Directory),
                option("-D", None, Value),
                option("-G", None, Value),
            ],
            Directory,
        ),
        terminal_fig_spec(
            "go",
            "Go toolchain",
            subcommands(&[
                "build", "clean", "doc", "env", "fmt", "generate", "get", "install", "list", "mod",
                "run", "test", "version",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "rustc",
            "Rust compiler",
            subcommands(&[]),
            vec![
                option("--crate-name", None, Value),
                option("--crate-type", None, Value),
                option("--edition", None, Value),
                option("-o", None, File),
            ],
            File,
        ),
        terminal_fig_spec(
            "uv",
            "Python package and project manager",
            subcommands(&[
                "add", "build", "init", "lock", "pip", "python", "remove", "run", "sync", "tool",
                "venv",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "poetry",
            "Python packaging and dependency manager",
            subcommands(&[
                "add", "build", "check", "config", "env", "export", "install", "lock", "publish",
                "remove", "run", "shell", "update",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "psql",
            "PostgreSQL interactive terminal",
            subcommands(&[]),
            vec![
                option("-d", Some("Database"), Value),
                option("-h", Some("Host"), Value),
                option("-p", Some("Port"), Value),
                option("-U", Some("User"), Value),
                option("-f", None, File),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "mysql",
            "MySQL client",
            subcommands(&[]),
            vec![
                option("-h", Some("Host"), Value),
                option("-P", Some("Port"), Value),
                option("-u", Some("User"), Value),
                option("-D", Some("Database"), Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "redis-cli",
            "Redis command line interface",
            subcommands(&[]),
            vec![
                option("-h", Some("Host"), Value),
                option("-p", Some("Port"), Value),
                option("-n", Some("Database"), Value),
                option("--tls", None, NoArg),
            ],
            Value,
        ),
        terminal_fig_spec(
            "tmux",
            "Terminal multiplexer",
            subcommands(&[
                "attach",
                "detach",
                "kill-session",
                "list-sessions",
                "new-session",
                "split-window",
                "switch-client",
            ]),
            vec![option("-L", None, Value), option("-S", None, File)],
            NoArg,
        ),
        terminal_fig_spec(
            "ssh-keygen",
            "OpenSSH authentication key utility",
            subcommands(&[]),
            vec![
                option("-t", Some("Key type"), Value),
                option("-f", Some("Output file"), File),
                option("-C", Some("Comment"), Value),
                option("-N", Some("New passphrase"), Value),
                option("-y", None, NoArg),
            ],
            File,
        ),
        terminal_fig_spec(
            "openssl",
            "OpenSSL command line tool",
            subcommands(&[
                "asn1parse",
                "dgst",
                "enc",
                "genpkey",
                "pkcs12",
                "rand",
                "req",
                "rsa",
                "s_client",
                "x509",
            ]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "journalctl",
            "Query systemd journal",
            subcommands(&[]),
            vec![
                option("-u", Some("Unit"), Value),
                option("-f", Some("Follow"), NoArg),
                option("-n", Some("Lines"), Value),
                option("--since", None, Value),
                option("--until", None, Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "du",
            "Estimate file space usage",
            subcommands(&[]),
            vec![
                option("-h", None, NoArg),
                option("-s", None, NoArg),
                option("-d", None, Value),
            ],
            Path,
        ),
        terminal_fig_spec(
            "df",
            "Report file system disk space",
            subcommands(&[]),
            vec![
                option("-h", None, NoArg),
                option("-i", None, NoArg),
                option("-T", None, NoArg),
            ],
            Path,
        ),
        terminal_fig_spec(
            "netstat",
            "Network statistics",
            subcommands(&[]),
            vec![
                option("-a", None, NoArg),
                option("-n", None, NoArg),
                option("-p", None, NoArg),
                option("-t", None, NoArg),
                option("-u", None, NoArg),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "ss",
            "Socket statistics",
            subcommands(&[]),
            vec![
                option("-l", None, NoArg),
                option("-n", None, NoArg),
                option("-p", None, NoArg),
                option("-t", None, NoArg),
                option("-u", None, NoArg),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "ip",
            "IP routing and network device tool",
            subcommands(&["addr", "link", "route", "neigh", "rule", "netns"]),
            vec![],
            NoArg,
        ),
        terminal_fig_spec(
            "ping",
            "Send ICMP echo requests",
            subcommands(&[]),
            vec![
                option("-c", Some("Count"), Value),
                option("-i", Some("Interval"), Value),
                option("-W", Some("Timeout"), Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "traceroute",
            "Trace route to host",
            subcommands(&[]),
            vec![
                option("-I", None, NoArg),
                option("-T", None, NoArg),
                option("-p", Some("Port"), Value),
                option("-m", Some("Max hops"), Value),
            ],
            NoArg,
        ),
        terminal_fig_spec(
            "nc",
            "Netcat",
            subcommands(&[]),
            vec![
                option("-l", Some("Listen"), NoArg),
                option("-p", Some("Port"), Value),
                option("-u", Some("UDP"), NoArg),
                option("-v", Some("Verbose"), NoArg),
                option("-z", Some("Scan"), NoArg),
            ],
            NoArg,
        ),
    ]
}

#[cfg(test)]
mod terminal_fig_registry_tests {
    use super::*;
    use crate::{
        command_completion::{active_fig_arg_type, terminal_command_fig_suggestions},
        tokenize_terminal_command_line,
    };

    #[test]
    fn terminal_fig_config_accepts_subcommand_options() {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join("settings.json");
        let candidates = |input: &str| {
            terminal_command_fig_suggestions(
                &tokenize_terminal_command_line(input, input.len()),
                &terminal_fig_specs(&settings),
            )
        };
        let builtin = candidates("docker ");
        for label in ["ps", "logs", "exec"] {
            assert!(
                builtin.iter().any(|suggestion| suggestion.label == label),
                "{label}"
            );
        }

        std::fs::write(
            terminal_command_specs_path(&settings),
            r#"{
                "specs": [{
                    "name": "docker",
                    "subcommands": [{
                        "name": "ship",
                        "options": [{ "name": "--profile", "args": "value" }]
                    }]
                }]
            }"#,
        )
        .unwrap();
        invalidate_user_terminal_fig_specs(&settings);
        let custom = candidates("docker ");
        assert_eq!(
            custom
                .iter()
                .map(|s| s.insert_text.as_str())
                .collect::<Vec<_>>(),
            ["ship "]
        );
        assert_eq!(custom[0].replacement, 7..7);
        let options = candidates("docker ship --p");
        assert_eq!(
            options
                .iter()
                .map(|s| s.insert_text.as_str())
                .collect::<Vec<_>>(),
            ["--profile "]
        );
        let input = "docker ship --profile ";
        assert_eq!(
            active_fig_arg_type(
                &tokenize_terminal_command_line(input, input.len()),
                &terminal_fig_specs(&settings),
            ),
            TerminalFigArgType::Value
        );
    }
}
