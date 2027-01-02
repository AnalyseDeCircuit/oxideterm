use super::*;
use oxideterm_audit::{AuditCategory, AuditEvidence, AuditOperation, AuditOutcome, AuditSource};
use oxideterm_local_files::{
    LocalPreviewReader, calculate_local_checksum, compress_local_files_audited,
    copy_dropped_local_files, create_local_file, create_local_folder, delete_local_entries,
    duplicate_local_files, extract_local_archive_audited, home_path, load_local_bookmarks,
    local_drives, local_file_audit_context, local_file_operation, local_file_properties_until,
    local_sidebar_locations, open_local_preview_with_max_size, open_path_external,
    paste_local_files, rename_local_entry, reveal_path_external, save_local_bookmarks,
    unique_copy_path,
};

#[derive(Default)]
pub(crate) struct DesktopFileSystem {
    current: std::rc::Rc<std::cell::RefCell<Option<OpenPreview>>>,
}
struct OpenPreview {
    path: String,
    metadata: Option<LocalPreviewMetadata>,
    reader: Option<std::sync::Arc<std::sync::Mutex<LocalPreviewReader>>>,
    font: Option<Result<Vec<u8>, String>>,
}

// Writes must run to completion; the read probe timeout cannot cancel a mutation.
fn mutation<T: Send + 'static>(
    cx: &App,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> FileIo<Result<T, String>> {
    let context = local_file_audit_context(AuditSource::User);
    FileIo::Pending(Box::pin(cx.background_executor().spawn(async move {
        oxideterm_audit::AuditContext::with_sync_request(context.as_ref(), run)
    })))
}

impl FileSystemBridge for DesktopFileSystem {
    fn home(&self) -> String {
        home_path()
    }

    fn locations(&self, cx: &App) -> FileIo<Result<FileLocations, String>> {
        FileIo::probe(cx, || Ok((local_sidebar_locations(), local_drives())))
    }

    fn load_bookmarks(&self, path: &Path) -> FileIo<Result<Vec<LocalBookmark>, String>> {
        FileIo::Ready(Ok(load_local_bookmarks(path)))
    }

    fn save_bookmarks(
        &self,
        path: &Path,
        _: &[LocalBookmark],
        next: &[LocalBookmark],
    ) -> FileIo<Result<(), String>> {
        FileIo::Ready(save_local_bookmarks(path, next))
    }

    fn list(
        &self,
        path: &str,
        cx: &App,
    ) -> FileIo<Result<oxideterm_local_files::LocalDirectory, String>> {
        let path = path.to_owned();
        FileIo::probe(cx, move || {
            oxideterm_local_files::LocalDirectory::read(&path)
        })
    }

    fn completion(
        &self,
        path: &str,
        cx: &App,
    ) -> FileIo<Result<oxideterm_local_files::PathCompletionIndex, String>> {
        let path = path.to_owned();
        FileIo::probe(cx, move || {
            let mut entries = Vec::new();
            for entry in std::fs::read_dir(path)? {
                let entry = entry?;
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                entries.push(oxideterm_local_files::PathCompletionCandidate {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    path: entry.path().to_string_lossy().into_owned(),
                    is_directory: kind.is_dir(),
                });
            }
            Ok(oxideterm_local_files::PathCompletionIndex::new(entries))
        })
    }

    fn mutate(&self, dir: &str, action: FileMutation, cx: &App) -> FileIo<Result<(), String>> {
        let dir = dir.to_owned();
        mutation(cx, move || match action {
            FileMutation::CreateFolder(n) => create_local_folder(&dir, &n),
            FileMutation::CreateFile(n) => create_local_file(&dir, &n),
            FileMutation::Rename { from, to } => rename_local_entry(&dir, &from, &to),
            FileMutation::Delete(names) => delete_local_entries(&dir, &names).map_or(Ok(()), Err),
        })
    }

    fn resolve_drop(&self, paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    fn batch_units(&self, paths: &[String]) -> usize {
        paths.len()
    }

    fn compress(
        &self,
        sources: Vec<String>,
        destination: &Path,
        cx: &App,
    ) -> FileIo<Result<PathBuf, String>> {
        let destination = destination.to_owned();
        mutation(cx, move || {
            let archive = unique_copy_path(&destination);
            compress_local_files_audited(&sources, &archive)?;
            Ok(archive)
        })
    }

    fn extract(&self, archive: &str, destination: &str, cx: &App) -> FileIo<Result<(), String>> {
        let (archive, destination) = (archive.to_owned(), destination.to_owned());
        mutation(cx, move || {
            extract_local_archive_audited(&archive, &destination)
        })
    }

    fn properties(&self, entry: &LocalFileEntry) -> LocalFileProperties {
        LocalFileProperties::from_entry(entry)
    }

    fn property_details(
        &self,
        entry: &LocalFileEntry,
        cx: &App,
    ) -> Option<FileIo<LocalFileProperties>> {
        let entry = entry.clone();
        let owner = std::sync::Arc::new(());
        let live = std::sync::Arc::downgrade(&owner);
        let task = cx.background_executor().spawn(async move {
            local_file_properties_until(&entry, &|| live.strong_count() == 0)
        });
        Some(FileIo::Pending(Box::pin(async move {
            let _owner = owner;
            task.await
        })))
    }

    fn checksum(&self, path: String, cx: &App) -> Task<Result<LocalChecksumResult, String>> {
        cx.background_executor()
            .spawn(async move { calculate_local_checksum(&path) })
    }

    fn metadata(&self, path: &str) -> Option<LocalPreviewMetadata> {
        self.current
            .borrow()
            .as_ref()
            .filter(|p| p.path == path)
            .and_then(|p| p.metadata.clone())
    }

    fn font_bytes(&self, path: &str) -> Result<Vec<u8>, String> {
        self.current
            .borrow_mut()
            .as_mut()
            .filter(|p| p.path == path)
            .and_then(|p| p.font.take())
            .unwrap_or_else(|| Err("Missing preview font".into()))
    }

    fn image(&self, path: &str, quarter_turns: u8) -> ImageSource {
        ImageSource::Resource(if quarter_turns == 0 {
            gpui::Resource::from(PathBuf::from(path))
        } else {
            gpui::Resource::RotatedImage {
                path: PathBuf::from(path).into(),
                quarter_turns,
            }
        })
    }

    fn open_external(&self, path: &str) -> Result<(), String> {
        open_path_external(path)
    }

    fn reveal(&self, path: &str) -> Result<(), String> {
        reveal_path_external(path)
    }

    fn audio(&self) -> Box<dyn AudioPreviewBackend> {
        Box::new(oxideterm_preview::RodioAudioPreviewBackend::default())
    }

    fn release_preview(&self) {
        self.current.borrow_mut().take();
    }

    fn preview(&self, path: &str, max_preview_size: u64, cx: &App) -> FileIo<LocalPreview> {
        self.release_preview();
        let slot = self.current.clone();
        let path = path.to_owned();
        let audit = local_file_operation("file_preview", &path);
        let task = cx.background_executor().spawn(async move {
            let (preview, metadata, mut reader) = open_local_preview_with_max_size(
                &path,
                max_preview_size,
                oxideterm_preview::inspection_mime_type,
            );
            let font = if matches!(preview, LocalPreview::Font { .. }) {
                reader.take().map(|reader| {
                    let raw = reader.into_bytes()?;
                    // Unpack WOFF containers on the background worker so the UI thread never
                    // stalls during font decompression.
                    oxideterm_preview::normalize_preview_font_bytes(raw)
                        .ok_or_else(|| "Unsupported or invalid font container".to_string())
                })
            } else {
                None
            };
            audit.finish(
                match &preview {
                    LocalPreview::Error(_) => AuditOutcome::Failed,
                    LocalPreview::TooLarge { .. } | LocalPreview::Unsupported(_) => {
                        AuditOutcome::Unchanged
                    }
                    LocalPreview::Text { .. }
                    | LocalPreview::Markdown { .. }
                    | LocalPreview::Archive { .. } => AuditOutcome::Succeeded,
                    _ => AuditOutcome::Sent,
                },
                AuditEvidence::Protocol,
                None,
                None,
            );
            (
                preview,
                OpenPreview {
                    path,
                    metadata,
                    font,
                    reader: reader.map(|r| std::sync::Arc::new(std::sync::Mutex::new(r))),
                },
            )
        });
        FileIo::Pending(Box::pin(async move {
            let (preview, current) = task.await;
            slot.replace(Some(current));
            preview
        }))
    }

    fn preview_range(
        &self,
        path: &str,
        offset: u64,
        length: u64,
        cx: &App,
    ) -> FileIo<Result<LocalPreviewChunk, String>> {
        let reader = self
            .current
            .borrow()
            .as_ref()
            .filter(|p| p.path == path)
            .and_then(|p| p.reader.clone());
        let audit = local_file_operation("file_preview", &format!("path={path}; offset={offset}"));
        FileIo::Pending(Box::pin(cx.background_executor().spawn(async move {
            let result = reader
                .ok_or_else(|| "File closed".to_string())
                .and_then(|r| r.lock().unwrap().range(offset, length));
            audit.finish(
                if result.is_ok() {
                    AuditOutcome::Succeeded
                } else {
                    AuditOutcome::Failed
                },
                AuditEvidence::Protocol,
                None,
                result.as_ref().ok().map(|chunk| chunk.data.len() as u64),
            );
            result
        })))
    }

    fn pick_folder(&self, prompt: gpui::SharedString, cx: &mut App) -> FolderSelection {
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt),
        });
        Box::pin(async move {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return None;
            };
            paths.into_iter().next()
        })
    }

    fn browse_audit(&self) -> BrowseAudit {
        let context = local_file_audit_context(AuditSource::User);
        Box::new(move |path| {
            let audit = AuditOperation::in_context(
                context.as_ref(),
                AuditCategory::File,
                "file_browse",
                Some(path),
            );
            Box::new(move |ok| {
                audit.finish(
                    if ok {
                        AuditOutcome::Succeeded
                    } else {
                        AuditOutcome::Failed
                    },
                    AuditEvidence::Protocol,
                    None,
                    None,
                )
            })
        })
    }

    fn start_batch(
        &self,
        kind: FileBatch,
        paths: Vec<String>,
        total: usize,
        progress: BatchProgress,
        finished: BatchFinished,
        _cx: &mut App,
    ) -> BatchHandle {
        let context = local_file_audit_context(AuditSource::User);
        let worker = std::thread::spawn(move || {
            let result = match kind {
                FileBatch::Paste { destination, mode } => {
                    paste_local_files(paths, destination, mode, total, context, progress)
                }
                FileBatch::Duplicate => duplicate_local_files(paths, total, context, progress),
                FileBatch::Drop { destination } => {
                    copy_dropped_local_files(paths, destination, total, context, progress)
                }
            };
            finished(result);
        });
        Box::new(move || {
            let _ = worker.join();
        })
    }
}
