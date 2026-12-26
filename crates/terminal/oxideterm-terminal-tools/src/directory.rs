// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_environment::{CurrentDirectoryEntry, sort_current_directory_entries};
use oxideterm_sftp::{FileType as RemotePathFileType, ListFilter, SortOrder};
use oxideterm_ssh::{NodeId, NodeRouter};
use std::{future::Future, time::Duration};
const TERMINAL_CWD_REMOTE_LIST_TIMEOUT: Duration = Duration::from_secs(15);
async fn run_terminal_cwd_remote_stages<H, T, AcquireError, ListError>(
    acquire: impl Future<Output = Result<H, AcquireError>>,
    list_timeout: Duration,
    list: impl AsyncFnOnce(H) -> Result<T, ListError>,
) -> Result<T, ()> {
    // The listing budget starts once the shared SFTP channel is available.
    let handle = acquire.await.map_err(|_| ())?;
    tokio::time::timeout(list_timeout, list(handle))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())
}

pub async fn list_remote(
    node_router: NodeRouter,
    node_id: NodeId,
    cwd: String,
    max_entries: usize,
) -> Result<Vec<CurrentDirectoryEntry>, ()> {
    // The picker borrows the registry-owned shared session; it never
    // creates or disconnects a transport tied to picker lifetime.
    let entries = run_terminal_cwd_remote_stages(
        node_router.acquire_sftp(&node_id),
        TERMINAL_CWD_REMOTE_LIST_TIMEOUT,
        async move |shared| {
            let sftp = shared.lock().await;
            sftp.list_dir_with_cwd(
                &cwd,
                Some(ListFilter {
                    show_hidden: true,
                    pattern: None,
                    sort: SortOrder::Name,
                }),
            )
            .await
        },
    )
    .await?;
    let (_, entries) = entries;
    // SFTP already sorted by kind and Unicode lowercase. The picker trims
    // names, so only whitespace at the boundaries can invalidate that order.
    let needs_sort = entries
        .iter()
        .any(|entry| entry.name.trim().len() != entry.name.len());
    let rows = entries
        .into_iter()
        .filter_map(|entry| match entry.file_type {
            RemotePathFileType::Directory => CurrentDirectoryEntry::new(entry.name, entry.path),
            RemotePathFileType::File
            | RemotePathFileType::Symlink
            | RemotePathFileType::Unknown => {
                CurrentDirectoryEntry::new_file(entry.name, entry.path)
            }
        });
    if !needs_sort {
        return Ok(rows.take(max_entries).collect());
    }
    let mut rows = rows.collect::<Vec<_>>();
    sort_current_directory_entries(&mut rows);
    rows.truncate(max_entries);
    Ok::<_, ()>(rows)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn remote_cwd_acquisition_is_not_limited_by_the_list_timeout() {
        let result = run_terminal_cwd_remote_stages(
            async {
                tokio::time::sleep(Duration::from_millis(10)).await;
                Ok::<_, ()>("shared-session")
            },
            Duration::from_millis(1),
            async |session| Ok::<_, ()>(session.len()),
        )
        .await;

        assert_eq!(result, Ok("shared-session".len()));
    }

    #[tokio::test]
    async fn remote_cwd_listing_respects_its_timeout() {
        let result =
            run_terminal_cwd_remote_stages(async { Ok::<_, ()>(()) }, Duration::ZERO, async |_| {
                std::future::pending::<Result<(), ()>>().await
            })
            .await;
        assert_eq!(result, Err(()));
    }
}
