// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! File-system adapters for the native IDE owner.
//!
//! `oxideterm-ide-core` intentionally stays transport-free. This crate is the
//! bridge layer that binds the core `IdeFileSystem` shape to local disk and to
//! the Tauri-compatible node-first SFTP/agent path.

#[cfg(not(target_family = "wasm"))]
mod agent;
#[cfg(not(target_family = "wasm"))]
mod local;
#[cfg(not(target_family = "wasm"))]
mod node_sftp;

#[cfg(not(target_family = "wasm"))]
pub use agent::{
    AgentInstallProgress, AgentStatus, AgentUpdate, CURRENT_REMOTE_AGENT_COMPATIBILITY_VERSION,
    IDE_TEXT_STREAM_PAGE_BYTES, IdeBindError, IdeBindStage, IdeFileRangeChunk,
    IdePreviewClassification, IdePreviewPrepare, IdePreviewTarget, IdeSearchMatch,
    IdeSqliteSnapshotDir, IdeStreamIdentity, IdeWatchSubscription, NodeAgentIdeFileSystem,
    NodeAgentMode, NodeAgentRpcError, PluginRemoteAgentBinary,
    ReadFileResult as NodeAgentReadFileResult, RemoteAccess, SQLITE_SNAPSHOT_REQUIRED_KEY,
    SymbolIndexResult as NodeAgentSymbolIndexResult, SymbolInfo as NodeAgentSymbolInfo,
    SymbolKind as NodeAgentSymbolKind, WriteFileResult as NodeAgentWriteFileResult,
    classify_ide_preview, extract_pem_certificates_only, has_plugin_remote_agents,
    list_ide_archive_contents, path_prefers_auto_preview, path_supports_toggle_preview,
    set_plugin_remote_agents, write_ide_preview_temp_asset,
};
#[cfg(not(target_family = "wasm"))]
pub use local::LocalIdeFileSystem;
#[cfg(not(target_family = "wasm"))]
pub use node_sftp::NodeSftpIdeFileSystem;
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_sftp::TransferDirection;

pub mod text;
