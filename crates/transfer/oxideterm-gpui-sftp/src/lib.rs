// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod bookmarks;
#[cfg(not(target_family = "wasm"))]
pub mod native;
pub use bookmarks::SftpBookmarks;
mod browser;
mod dialog;
pub use browser::{SelectionRole, SftpBrowserFrame, SftpBrowserRequest, SftpBrowserView};
mod diff;
pub use dialog::{
    SftpDialogFrame, SftpDialogIme, SftpDialogRequest, SftpDialogView,
    SftpExternalEditConflictResolution, SftpPreviewEditorPreferences,
};
#[cfg(not(target_family = "wasm"))]
pub mod native_video;
pub use diff::{SftpDiffFrame, SftpDiffView};
mod presentation;
pub use presentation::{
    EmbeddedSftpSidebar, render_presentation_choice, sftp_open_presentation, sidebar_sftp_target,
};
mod queue;
pub mod style;

pub use queue::{
    QueuePresentation, QueueTextKey, SftpQueueData, SftpQueueFrame, SftpQueueRequest, SftpQueueView,
};

mod file_list;
mod tree;

pub use file_list::{
    SftpFileListData, SftpFileListFrame, SftpFileListRequest, SftpFileListView, SftpPane,
    sftp_file_list_virtual_spec,
};
pub use oxideterm_sftp::browser_files::{SftpSortDirection, SftpSortField};
pub use tree::{SftpTreeData, SftpTreeRow};

pub fn sftp_sort_field_from_pref(
    pref: oxideterm_settings::SftpSortFieldPreference,
) -> SftpSortField {
    match pref {
        oxideterm_settings::SftpSortFieldPreference::Name => SftpSortField::Name,
        oxideterm_settings::SftpSortFieldPreference::Size => SftpSortField::Size,
        oxideterm_settings::SftpSortFieldPreference::Modified => SftpSortField::Modified,
    }
}

pub fn sftp_sort_field_to_pref(
    field: SftpSortField,
) -> oxideterm_settings::SftpSortFieldPreference {
    match field {
        SftpSortField::Name => oxideterm_settings::SftpSortFieldPreference::Name,
        SftpSortField::Size => oxideterm_settings::SftpSortFieldPreference::Size,
        SftpSortField::Modified => oxideterm_settings::SftpSortFieldPreference::Modified,
    }
}

pub fn sftp_sort_direction_from_pref(
    pref: oxideterm_settings::SftpSortDirectionPreference,
) -> SftpSortDirection {
    match pref {
        oxideterm_settings::SftpSortDirectionPreference::Asc => SftpSortDirection::Asc,
        oxideterm_settings::SftpSortDirectionPreference::Desc => SftpSortDirection::Desc,
    }
}

pub fn sftp_sort_direction_to_pref(
    direction: SftpSortDirection,
) -> oxideterm_settings::SftpSortDirectionPreference {
    match direction {
        SftpSortDirection::Asc => oxideterm_settings::SftpSortDirectionPreference::Asc,
        SftpSortDirection::Desc => oxideterm_settings::SftpSortDirectionPreference::Desc,
    }
}

use gpui::{
    App, Context, Entity, EventEmitter, Pixels, Point, ScrollHandle, Subscription, Task,
    UniformListScrollHandle, prelude::*, px,
};
#[cfg(not(target_family = "wasm"))]
use native_video::SharedSftpNativeVideoSurface;
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_editor::TextEditorView;
use oxideterm_gpui_file_manager::PathCompletionState;
use oxideterm_gpui_markdown::{MarkdownPreviewCache, MarkdownVirtualListScrollHandle};
#[cfg(not(target_family = "wasm"))]
use oxideterm_gpui_terminal::{TerminalNotice, TerminalNoticeVariant};
#[cfg(target_family = "wasm")]
mod notice;
#[cfg(target_family = "wasm")]
pub use notice::{TerminalNotice, TerminalNoticeVariant};
use oxideterm_gpui_ui::{scroll::ScrollKey, virtual_list::uniform_list_edge_autoscroll};
use oxideterm_local_files::PathCompletionCandidate;
use oxideterm_preview::{
    AudioPreviewBackend, AudioPreviewCommand, AudioPreviewState, PreviewAssetOwner, TextLineEnding,
    normalize_text_line_endings, restore_text_line_endings,
};
use oxideterm_sftp::{
    AssetFileKind, BackgroundTransferDirection, BackgroundTransferSnapshot,
    BackgroundTransferState, LocalDownloadDisposition, NodeId, PreviewContent, RemoteSftpListing,
    SftpFileEntry, SftpFileType, SftpPreviewSaveResult, StoredTransferProgress,
    TransferConflict as SftpConflictInfo, TransferDirection as SftpTransferDirection,
    TransferProtocol as RemoteTransferProtocol, join_remote_path as join_sftp_path,
    normalize_remote_path,
};
use oxideterm_workspace::{TabId, delivery};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::Arc,
    time::Duration,
};

mod browser_state;
mod keyboard;
mod layout;
mod path_state;
pub use keyboard::{SftpKeyAction, SftpKeyResult};
pub use path_state::{SftpCompletionLoad, SftpPathLoad, remote_path_completion_request};
#[cfg(not(target_family = "wasm"))]
mod download;
mod editor_state;
mod file_mutation;
mod hex;
mod local_host;
pub use file_mutation::{SftpDialogSubmission, SftpFileOperation, SftpRemoteMutation};
use local_host::BrowseAudit;
pub use local_host::SftpLocalHost;
mod menu_state;
mod state;
mod state_helpers;
mod transfer_state;
mod worker;

pub use browser_state::*;
#[cfg(not(target_family = "wasm"))]
pub use menu_state::build_sftp_pending_uploads;
pub use menu_state::{SftpConflictDecision, sftp_terminal_drop_conflict_resolution};
pub use state::*;
pub use state_helpers::*;
pub use transfer_state::{
    SftpRelayLaunch, SftpResumeLaunch, SftpTransferControl, SftpTransferLaunch,
};

#[derive(Default)]
struct SftpViews {
    queue: Option<Entity<SftpQueueView<SftpRemoteId>>>,
    dialog: Option<Entity<SftpDialogView>>,
    browser: Option<Entity<SftpBrowserView>>,
    local_list: Option<Entity<SftpFileListView>>,
    remote_list: Option<Entity<SftpFileListView>>,
}
