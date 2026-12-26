// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::model::{ProjectManifestEntry, ProjectProbeError, ProjectProbeOutcome};
use super::parse::{
    PROJECT_LOCKFILES, interpret_project_manifest_entries, project_root_manifest_names,
};
use crate::cwd::{CurrentDirectorySource, expand_local_home_path};
use crate::shell::{encoded_posix_shell_command, shell_quote};

pub const PROJECT_SHELL_PROBE_SENTINEL: &str = "OXIDETERM_PROJECT_PROBE_V1";
pub const PROJECT_PROBE_MAX_ANCESTORS: usize = 12;
pub const PROJECT_PROBE_MAX_FILE_BYTES: usize = 64 * 1024;

/// Probe project manifests from a local terminal working directory.
pub fn probe_local_project(cwd: &str) -> ProjectProbeOutcome {
    let cwd = expand_local_home_path(cwd);
    if !cwd.is_dir() {
        return ProjectProbeOutcome::CwdMissing;
    }
    let mut entries = Vec::new();
    let mut directory = cwd.as_path();
    for _ in 0..PROJECT_PROBE_MAX_ANCESTORS {
        collect_local_project_manifest_entries(directory, &mut entries);
        if !entries.is_empty() {
            break;
        }
        let Some(parent) = directory.parent() else {
            break;
        };
        if parent == directory {
            break;
        }
        directory = parent;
    }
    interpret_project_manifest_entries(entries)
}

/// Remote project probes require a cwd asserted by the shell or the user.
pub fn remote_project_cwd_source_is_trusted(source: CurrentDirectorySource) -> bool {
    matches!(
        source,
        CurrentDirectorySource::ShellIntegration | CurrentDirectorySource::UserAction
    )
}

/// Build the POSIX shell command used by SSH node exec probes.
pub fn remote_shell_project_probe_command(cwd: &str) -> String {
    encoded_posix_shell_command(&format!(
        "{}{}",
        remote_project_probe_cd_prelude(cwd),
        remote_project_probe_body()
    ))
}

/// Interpret the NUL-delimited output from `remote_shell_project_probe_command`.
pub fn parse_remote_shell_project_probe_output(output: &str) -> ProjectProbeOutcome {
    let mut parts = output.split('\0');
    if parts.next() != Some(PROJECT_SHELL_PROBE_SENTINEL) {
        return ProjectProbeOutcome::Error(ProjectProbeError::new(
            "missing project probe sentinel",
        ));
    }

    let mut entries = Vec::new();
    let mut state = None;
    while let Some(kind) = parts.next() {
        match kind {
            "state" => {
                state = parts.next().map(str::to_string);
            }
            "file" => {
                let Some(path) = parts.next() else {
                    break;
                };
                let Some("content") = parts.next() else {
                    break;
                };
                let Some(content) = parts.next() else {
                    break;
                };
                if let Some(entry) = ProjectManifestEntry::new(path, content) {
                    entries.push(entry);
                }
            }
            "" => {}
            _ => {
                let _ = parts.next();
            }
        }
    }

    match state.as_deref() {
        Some("cwd_missing") => ProjectProbeOutcome::CwdMissing,
        Some("ok") => interpret_project_manifest_entries(entries),
        _ => ProjectProbeOutcome::Error(ProjectProbeError::new("invalid project probe state")),
    }
}

fn remote_project_probe_cd_prelude(cwd: &str) -> String {
    format!(
        "cd -- {} 2>/dev/null || {{ printf '{}\\0state\\0cwd_missing\\0'; exit 0; }}\n",
        remote_project_cd_target(cwd),
        PROJECT_SHELL_PROBE_SENTINEL,
    )
}

fn remote_project_probe_body() -> String {
    let locks = PROJECT_LOCKFILES
        .iter()
        .map(|name| shell_quote(name))
        .collect::<Vec<_>>()
        .join(" ");
    let names = project_root_manifest_names()
        .iter()
        .map(|name| shell_quote(name))
        .collect::<Vec<_>>()
        .join(" ");
    // The probe avoids SFTP and agents: it walks upward from the active shell
    // cwd through a short-lived exec channel and emits small manifest payloads.
    [
        format!("printf '{}\\0state\\0ok\\0'", PROJECT_SHELL_PROBE_SENTINEL),
        "dir=$(pwd -P 2>/dev/null || pwd)".to_string(),
        "depth=0".to_string(),
        format!(
            "while [ \"$depth\" -lt {} ]; do",
            PROJECT_PROBE_MAX_ANCESTORS
        ),
        "  found=0".to_string(),
        format!("  for name in {names}; do"),
        "    file=\"$dir/$name\"".to_string(),
        "    if [ -f \"$file\" ]; then".to_string(),
        "      found=1".to_string(),
        "      printf 'file\\0%s\\0content\\0' \"$file\"".to_string(),
        format!(
            "      head -c {} \"$file\" 2>/dev/null || true",
            PROJECT_PROBE_MAX_FILE_BYTES
        ),
        "      printf '\\0'".to_string(),
        "    fi".to_string(),
        "  done".to_string(),
        "  if [ \"$found\" = 1 ]; then".to_string(),
        format!("    for name in {locks}; do"),
        "      file=\"$dir/$name\"".to_string(),
        "      if [ -f \"$file\" ]; then printf 'file\\0%s\\0content\\0\\0' \"$file\"; fi"
            .to_string(),
        "    done".to_string(),
        "    break".to_string(),
        "  fi".to_string(),
        "  [ \"$dir\" = \"/\" ] && break".to_string(),
        "  dir=${dir%/*}".to_string(),
        "  [ -n \"$dir\" ] || dir=/".to_string(),
        "  depth=$((depth + 1))".to_string(),
        "done".to_string(),
    ]
    .join("\n")
        + "\n"
}

fn remote_project_cd_target(cwd: &str) -> String {
    let cwd = cwd.trim();
    if cwd == "~" {
        return "\"$HOME\"".to_string();
    }
    if let Some(rest) = cwd.strip_prefix("~/") {
        if rest.is_empty() {
            "\"$HOME\"".to_string()
        } else {
            format!("\"$HOME\"/{}", shell_quote(rest))
        }
    } else {
        shell_quote(cwd)
    }
}

fn collect_local_project_manifest_entries(
    directory: &std::path::Path,
    entries: &mut Vec<ProjectManifestEntry>,
) {
    for file_name in project_root_manifest_names() {
        let path = directory.join(file_name);
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.len() > PROJECT_PROBE_MAX_FILE_BYTES as u64 {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(entry) = ProjectManifestEntry::from_local_path(&path, content) {
            entries.push(entry);
        }
    }
    // Lockfiles only select the runner at the winning root, regardless of size.
    if !entries.is_empty() {
        for name in PROJECT_LOCKFILES {
            let path = directory.join(name);
            if path.is_file()
                && let Some(entry) = ProjectManifestEntry::from_local_path(&path, String::new())
            {
                entries.push(entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_directory(name: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "oxideterm-environment-{name}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn remote_project_probe_quotes_cwd_and_uses_manifest_names() {
        let command = remote_shell_project_probe_command("~/Project Dir");
        assert!(command.starts_with("/bin/sh -c "));
        let script = crate::shell::decoded_posix_script(&command);
        assert!(script.contains("cd -- \"$HOME\"/'Project Dir'"));
        assert!(script.contains(PROJECT_SHELL_PROBE_SENTINEL));
        assert!(script.contains("'package.json'"));
        assert!(script.contains("'Cargo.toml'"));
        assert!(script.contains("head -c 65536"));
    }

    #[test]
    fn remote_project_probe_parser_reads_files() {
        // A backslash is a legal POSIX directory character, including on a Windows client.
        for root in ["/repo", r"/repo\name"] {
            let output = format!(
                "{}\0state\0ok\0file\0{root}/package.json\0content\0{{\"scripts\":{{\"dev\":\"vite\"}}}}\0",
                PROJECT_SHELL_PROBE_SENTINEL
            );
            let outcome = parse_remote_shell_project_probe_output(&output);
            let ProjectProbeOutcome::Ready(snapshot) = outcome else {
                panic!("expected project");
            };
            assert_eq!(snapshot.root_path(), root);
            assert_eq!(snapshot.display_label(), "Node");
        }
    }

    #[test]
    fn remote_project_probe_parser_handles_missing_cwd() {
        let output = format!("{}\0state\0cwd_missing\0", PROJECT_SHELL_PROBE_SENTINEL);
        assert_eq!(
            parse_remote_shell_project_probe_output(&output),
            ProjectProbeOutcome::CwdMissing
        );
    }

    #[test]
    fn local_project_probe_reports_missing_cwd() {
        let missing = temporary_directory("missing-project-probe");
        assert_eq!(
            probe_local_project(&missing.to_string_lossy()),
            ProjectProbeOutcome::CwdMissing
        );
    }

    #[test]
    fn local_project_probe_reads_manifest_from_parent_directory() {
        let root = temporary_directory("project-probe");
        let project = root.join("nested project 中文");
        let child = project.join("src");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(
            project.join("package.json"),
            r#"{"scripts":{"dev":"vite"}}"#,
        )
        .unwrap();

        let ProjectProbeOutcome::Ready(default_runner) =
            probe_local_project(&child.to_string_lossy())
        else {
            panic!("expected the nearest project");
        };
        assert_eq!(default_runner.tasks()[0].command(), "npm run 'dev'");
        std::fs::write(child.join("pnpm-lock.yaml"), "").unwrap();
        std::fs::File::create(project.join("yarn.lock"))
            .unwrap()
            .set_len(PROJECT_PROBE_MAX_FILE_BYTES as u64 + 1)
            .unwrap();
        #[cfg(unix)]
        {
            let output = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(remote_shell_project_probe_command(&child.to_string_lossy()))
                .output()
                .unwrap();
            assert!(output.status.success());
            let records = String::from_utf8(output.stdout).unwrap();
            assert!(!records.contains("Cargo.toml"));
            assert!(!records.contains("pnpm-lock.yaml"));
            assert!(records.ends_with("yarn.lock\0content\0\0"));
            let ProjectProbeOutcome::Ready(remote) =
                parse_remote_shell_project_probe_output(&records)
            else {
                panic!("expected remote Node project");
            };
            assert_eq!(remote.tasks()[0].command(), "yarn run 'dev'");
        }
        let outcome = probe_local_project(&child.to_string_lossy());
        std::fs::remove_dir_all(&root).unwrap();

        let ProjectProbeOutcome::Ready(snapshot) = outcome else {
            panic!("expected a detected project");
        };
        assert_eq!(snapshot.root_path(), project.to_string_lossy());
        assert_eq!(snapshot.display_label(), "Node");
        assert_eq!(
            snapshot.facets()[0].manifest_path(),
            project.join("package.json").to_string_lossy()
        );
        assert_eq!(
            snapshot
                .tasks()
                .iter()
                .map(|task| task.command())
                .collect::<Vec<_>>(),
            ["yarn run 'dev'"]
        );
    }

    #[test]
    fn remote_project_probe_accepts_only_authoritative_cwd_sources() {
        assert!(remote_project_cwd_source_is_trusted(
            CurrentDirectorySource::ShellIntegration
        ));
        assert!(remote_project_cwd_source_is_trusted(
            CurrentDirectorySource::UserAction
        ));
        assert!(!remote_project_cwd_source_is_trusted(
            CurrentDirectorySource::VisibleText
        ));
        assert!(!remote_project_cwd_source_is_trusted(
            CurrentDirectorySource::ProcessFallback
        ));
    }
}
