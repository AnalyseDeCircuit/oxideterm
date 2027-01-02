// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, sync::Arc};

#[cfg(not(target_family = "wasm"))]
use tree_sitter::Language;

#[cfg(not(target_family = "wasm"))]
unsafe extern "C" {
    fn tree_sitter_fish() -> *const tree_sitter::ffi::TSLanguage;
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum LanguageId {
    Bash,
    C,
    CSharp,
    CMake,
    Cpp,
    Css,
    Diff,
    Dockerfile,
    Elixir,
    Fish,
    Go,
    Hcl,
    Html,
    Java,
    Javascript,
    Json,
    Lisp,
    Lua,
    Make,
    Markdown,
    Nginx,
    ObjectiveC,
    Perl,
    Php,
    Powershell,
    Protobuf,
    Python,
    R,
    Ruby,
    Rust,
    Scala,
    Sql,
    Swift,
    Toml,
    Tsx,
    TypeScript,
    Yaml,
    Zsh,
    Zig,
    Plugin(Arc<str>),
}

/// Built-ins and legacy plugin IDs retain their published file associations.
/// New plugin languages are registered from manifests rather than this list.
pub const SUPPORTED_LANGUAGES: &[LanguageId] = &[
    LanguageId::Bash,
    LanguageId::C,
    LanguageId::CSharp,
    LanguageId::CMake,
    LanguageId::Cpp,
    LanguageId::Css,
    LanguageId::Diff,
    LanguageId::Dockerfile,
    LanguageId::Elixir,
    LanguageId::Fish,
    LanguageId::Go,
    LanguageId::Hcl,
    LanguageId::Html,
    LanguageId::Java,
    LanguageId::Javascript,
    LanguageId::Json,
    LanguageId::Lisp,
    LanguageId::Lua,
    LanguageId::Make,
    LanguageId::Markdown,
    LanguageId::Nginx,
    LanguageId::ObjectiveC,
    LanguageId::Perl,
    LanguageId::Php,
    LanguageId::Powershell,
    LanguageId::Protobuf,
    LanguageId::Python,
    LanguageId::R,
    LanguageId::Ruby,
    LanguageId::Rust,
    LanguageId::Scala,
    LanguageId::Sql,
    LanguageId::Swift,
    LanguageId::Toml,
    LanguageId::Tsx,
    LanguageId::TypeScript,
    LanguageId::Yaml,
    LanguageId::Zsh,
    LanguageId::Zig,
];

impl LanguageId {
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        let path = path.as_ref();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_ascii_lowercase());
        if let Some(language) = file_name.as_deref().and_then(language_from_known_file_name) {
            return Some(language);
        }
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase());
        match extension.as_deref() {
            Some("bash" | "sh") => Some(Self::Bash),
            Some("c") => Some(Self::C),
            Some("cmake") => Some(Self::CMake),
            Some("cs") => Some(Self::CSharp),
            // Tauri's CodeMirror loader routes `.h` through the C++ language
            // package, which keeps template-heavy remote header files colored.
            Some("cc" | "cpp" | "cxx" | "c++" | "h" | "hpp" | "hxx" | "hh") => Some(Self::Cpp),
            Some("css") => Some(Self::Css),
            Some("diff" | "patch") => Some(Self::Diff),
            Some("ex" | "exs") => Some(Self::Elixir),
            Some("fish") => Some(Self::Fish),
            Some("go") => Some(Self::Go),
            Some("hcl" | "tf" | "tfvars") => Some(Self::Hcl),
            Some("html" | "htm") => Some(Self::Html),
            Some("java") => Some(Self::Java),
            Some("js" | "mjs" | "cjs" | "jsx") => Some(Self::Javascript),
            Some("json" | "jsonc") => Some(Self::Json),
            Some("lisp" | "lsp" | "cl" | "asd") => Some(Self::Lisp),
            Some("lua") => Some(Self::Lua),
            Some("m" | "mm") => Some(Self::ObjectiveC),
            Some("mk") => Some(Self::Make),
            Some("md" | "mdx" | "markdown") => Some(Self::Markdown),
            Some("nginx") => Some(Self::Nginx),
            Some("php" | "phtml" | "php3" | "php4" | "php5" | "php7" | "php8") => Some(Self::Php),
            Some("pl" | "pm" | "pod" | "psgi") => Some(Self::Perl),
            Some("ps1" | "psm1" | "psd1") => Some(Self::Powershell),
            Some("proto") => Some(Self::Protobuf),
            Some("py" | "pyw") => Some(Self::Python),
            Some("r") => Some(Self::R),
            Some("rb" | "rake") => Some(Self::Ruby),
            Some("rs") => Some(Self::Rust),
            Some("scala" | "sc") => Some(Self::Scala),
            Some("sql") => Some(Self::Sql),
            Some("swift") => Some(Self::Swift),
            Some("toml") => Some(Self::Toml),
            Some("ts" | "mts" | "cts") => Some(Self::TypeScript),
            Some("tsx") => Some(Self::Tsx),
            Some("yaml" | "yml") => Some(Self::Yaml),
            Some("zsh" | "zsh-theme") => Some(Self::Zsh),
            Some("zig") => Some(Self::Zig),
            _ => None,
        }
    }

    pub fn detect(path: Option<&Path>, source: &str) -> Option<Self> {
        path.and_then(Self::from_path)
            .or_else(|| language_from_shebang(source))
    }

    pub fn plugin_key(&self) -> Option<&str> {
        match self {
            Self::C => Some("c"),
            Self::Cpp => Some("cpp"),
            Self::Css => Some("css"),
            Self::Go => Some("go"),
            Self::Hcl => Some("hcl"),
            Self::Nginx => Some("nginx"),
            Self::Protobuf => Some("proto"),
            Self::Html => Some("html"),
            Self::Java => Some("java"),
            Self::Javascript => Some("javascript"),
            Self::Php => Some("php"),
            Self::Rust => Some("rust"),
            Self::Tsx => Some("tsx"),
            Self::TypeScript => Some("typescript"),
            Self::CSharp => Some("c-sharp"),
            Self::Elixir => Some("elixir"),
            Self::Lisp => Some("commonlisp"),
            Self::Swift => Some("swift"),
            Self::R => Some("r"),
            Self::Scala => Some("scala"),
            Self::ObjectiveC => Some("objc"),
            Self::Perl => Some("perl"),
            Self::Ruby => Some("ruby"),
            Self::Zig => Some("zig"),
            Self::Plugin(id) => Some(id),
            _ => None,
        }
    }

    pub fn from_plugin_key(key: &str) -> Option<Self> {
        if key.is_empty()
            || key.len() > 64
            || !key.as_bytes()[0].is_ascii_lowercase()
            || !key
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        Some(
            SUPPORTED_LANGUAGES
                .iter()
                .find(|language| language.plugin_key() == Some(key))
                .cloned()
                .unwrap_or_else(|| Self::Plugin(Arc::from(key))),
        )
    }

    /// Resolves a Markdown fenced code block info-string token (e.g. `rs`, `ts`, `html`, `vue`)
    /// into its corresponding `LanguageId`, without implying that a plugin grammar is installed.
    pub fn from_fence_token(info: &str) -> Option<Self> {
        let token = info
            .trim()
            .split(|ch: char| ch.is_ascii_whitespace() || ch == ',' || ch == '{')
            .next()?
            .to_ascii_lowercase();
        if token.is_empty() {
            return None;
        }
        let resolved = match token.as_str() {
            "bash" | "sh" | "shell" | "shellscript" | "console" | "terminal" => Self::Bash,
            "zsh" => Self::Zsh,
            "fish" => Self::Fish,
            "powershell" | "ps1" | "pwsh" => Self::Powershell,
            "c" => Self::C,
            "c++" | "cpp" | "cxx" | "cc" | "hpp" | "hxx" | "h" => Self::Cpp,
            "cs" | "csharp" | "c#" => Self::CSharp,
            "cmake" => Self::CMake,
            "css" | "scss" | "less" => Self::Css,
            "diff" | "patch" => Self::Diff,
            "docker" | "dockerfile" => Self::Dockerfile,
            "elixir" | "ex" | "exs" => Self::Elixir,
            "go" | "golang" => Self::Go,
            "hcl" | "tf" | "terraform" => Self::Hcl,
            "html" | "htm" | "svg" => Self::Html,
            "java" => Self::Java,
            "js" | "javascript" | "mjs" | "cjs" | "jsx" => Self::Javascript,
            "json" | "jsonc" | "jsonl" => Self::Json,
            "lisp" | "commonlisp" | "cl" => Self::Lisp,
            "lua" => Self::Lua,
            "make" | "makefile" | "mk" => Self::Make,
            "markdown" | "md" | "mdx" => Self::Markdown,
            "nginx" => Self::Nginx,
            "objc" | "objective-c" | "objectivec" => Self::ObjectiveC,
            "perl" | "pl" => Self::Perl,
            "php" => Self::Php,
            "proto" | "protobuf" => Self::Protobuf,
            "py" | "python" | "python3" => Self::Python,
            "r" => Self::R,
            "rb" | "ruby" => Self::Ruby,
            "rs" | "rust" => Self::Rust,
            "scala" => Self::Scala,
            "sql" | "sqlite" | "mysql" | "postgres" | "postgresql" => Self::Sql,
            "swift" => Self::Swift,
            "toml" => Self::Toml,
            "tsx" => Self::Tsx,
            "ts" | "typescript" | "mts" | "cts" => Self::TypeScript,
            "yaml" | "yml" => Self::Yaml,
            "zig" => Self::Zig,
            other => return Self::from_plugin_key(other),
        };
        Some(resolved)
    }

    pub fn display_name(&self) -> &str {
        if let Some(name) = self.plugin_display_name() {
            return name;
        }
        match self {
            Self::Bash => "Bash",
            Self::CMake => "CMake",
            Self::Diff => "Diff",
            Self::Dockerfile => "Dockerfile",
            Self::Fish => "Fish",
            Self::Json => "JSON",
            Self::Lua => "Lua",
            Self::Make => "Makefile",
            Self::Markdown => "Markdown",
            Self::Powershell => "PowerShell",
            Self::Python => "Python",
            Self::Sql => "SQL",
            Self::Toml => "TOML",
            Self::Yaml => "YAML",
            Self::Zsh => "Zsh",
            _ => "Plain text",
        }
    }

    pub fn plugin_display_name(&self) -> Option<&str> {
        match self {
            Self::C => Some("C"),
            Self::Cpp => Some("C++"),
            Self::Css => Some("CSS"),
            Self::Go => Some("Go"),
            Self::Hcl => Some("Terraform / HCL"),
            Self::Nginx => Some("Nginx"),
            Self::Protobuf => Some("Protobuf"),
            Self::Html => Some("HTML"),
            Self::Java => Some("Java"),
            Self::Javascript => Some("JavaScript"),
            Self::Php => Some("PHP"),
            Self::Rust => Some("Rust"),
            Self::Tsx => Some("TSX"),
            Self::TypeScript => Some("TypeScript"),
            Self::CSharp => Some("C#"),
            Self::Elixir => Some("Elixir"),
            Self::Lisp => Some("Common Lisp"),
            Self::Swift => Some("Swift"),
            Self::R => Some("R"),
            Self::Scala => Some("Scala"),
            Self::ObjectiveC => Some("Objective-C"),
            Self::Perl => Some("Perl"),
            Self::Ruby => Some("Ruby"),
            Self::Zig => Some("Zig"),
            Self::Plugin(id) => Some(id),
            _ => None,
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn tree_sitter_language(&self) -> Result<Language, crate::SyntaxError> {
        Ok(match self {
            Self::Bash => tree_sitter_bash::LANGUAGE.into(),
            Self::C => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::CSharp => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::CMake => tree_sitter_cmake::LANGUAGE.into(),
            Self::Cpp => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Css => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Diff => tree_sitter_diff::LANGUAGE.into(),
            Self::Dockerfile => tree_sitter_containerfile::LANGUAGE.into(),
            Self::Elixir => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Fish => fish_language(),
            Self::Go => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Hcl | Self::Nginx | Self::Protobuf => {
                return Err(crate::SyntaxError::LanguageUnavailable);
            }
            Self::Html => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Java => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Javascript => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Json => tree_sitter_json::LANGUAGE.into(),
            Self::Lisp => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Lua => tree_sitter_lua::LANGUAGE.into(),
            Self::Make => tree_sitter_make::LANGUAGE.into(),
            Self::Markdown => tree_sitter_md::LANGUAGE.into(),
            Self::ObjectiveC => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Perl => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Php => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Powershell => tree_sitter_powershell::LANGUAGE.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
            Self::R => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Ruby => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Rust => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Scala => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Sql => tree_sitter_sequel::LANGUAGE.into(),
            Self::Swift => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            Self::Tsx => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::TypeScript => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Self::Zsh => tree_sitter_zsh::LANGUAGE.into(),
            Self::Zig => return Err(crate::SyntaxError::LanguageUnavailable),
            Self::Plugin(_) => return Err(crate::SyntaxError::LanguageUnavailable),
        })
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn highlight_query(&self) -> &'static str {
        crate::queries::highlight_query_for(self)
    }
}

fn language_from_known_file_name(file_name: &str) -> Option<LanguageId> {
    if matches!(
        file_name,
        "nginx.conf" | "nginx.conf.template" | "nginx.conf.default"
    ) || file_name.ends_with(".nginx.conf")
    {
        return Some(LanguageId::Nginx);
    }
    if matches!(file_name, "makefile" | "gnumakefile" | "bsdmakefile") {
        return Some(LanguageId::Make);
    }
    if matches!(file_name, "cmakelists.txt") {
        return Some(LanguageId::CMake);
    }
    if is_dockerfile_name(file_name) {
        return Some(LanguageId::Dockerfile);
    }
    if matches!(
        file_name,
        ".bashrc" | ".bash_profile" | ".bash_login" | ".profile"
    ) {
        return Some(LanguageId::Bash);
    }
    if matches!(
        file_name,
        ".zshrc" | ".zprofile" | ".zshenv" | ".zlogin" | ".zlogout"
    ) {
        return Some(LanguageId::Zsh);
    }
    None
}

fn is_dockerfile_name(file_name: &str) -> bool {
    // Docker users often keep environment-specific files as `Dockerfile.dev`;
    // classify those by role instead of only matching the extensionless base.
    matches!(file_name, "dockerfile" | "containerfile")
        || file_name.starts_with("dockerfile.")
        || file_name.starts_with("containerfile.")
}

#[cfg(not(target_family = "wasm"))]
fn fish_language() -> Language {
    // `tree-sitter-fish` still exposes the pre-LanguageFn Rust helper, so use
    // the generated C symbol directly to stay on OxideTerm's tree-sitter ABI.
    unsafe { Language::from_raw(tree_sitter_fish()) }
}

fn language_from_shebang(source: &str) -> Option<LanguageId> {
    let first = source.lines().next()?;
    if !first.starts_with("#!") {
        return None;
    }
    let lower = first.to_ascii_lowercase();
    for (interpreter, language) in [
        ("elixir", LanguageId::Elixir),
        ("sbcl", LanguageId::Lisp),
        ("clisp", LanguageId::Lisp),
        ("swift", LanguageId::Swift),
        ("rscript", LanguageId::R),
        ("scala", LanguageId::Scala),
    ] {
        if lower.contains(interpreter) {
            return Some(language);
        }
    }
    if lower.contains("rust-script") {
        return Some(LanguageId::Rust);
    }
    if lower.contains("zsh") {
        return Some(LanguageId::Zsh);
    }
    if lower.contains("bash") || lower.contains("/sh") {
        return Some(LanguageId::Bash);
    }
    if lower.contains("fish") {
        return Some(LanguageId::Fish);
    }
    if lower.contains("pwsh") || lower.contains("powershell") {
        return Some(LanguageId::Powershell);
    }
    if lower.contains("python") {
        return Some(LanguageId::Python);
    }
    if lower.contains("ruby") {
        return Some(LanguageId::Ruby);
    }
    if lower.contains("node") || lower.contains("deno") {
        return Some(LanguageId::Javascript);
    }
    None
}
