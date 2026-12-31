use gpui::{App, ImageSource, Task};
use oxideterm_local_files::{
    LocalBatchProgress, LocalBookmark, LocalChecksumResult, LocalClipboardMode, LocalDrive,
    LocalFileEntry, LocalFileProperties, LocalPreview, LocalPreviewChunk, LocalPreviewMetadata,
    LocalSidebarLocation,
};
use oxideterm_preview::AudioPreviewBackend;
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
};

#[cfg(not(target_family = "wasm"))]
pub(crate) mod desktop;

pub enum FileBatch {
    #[cfg(target_family = "wasm")]
    BrowserDrop {
        destination: String,
        payload: gpui::BrowserFileDrop,
    },
    Paste {
        destination: String,
        mode: LocalClipboardMode,
    },
    Duplicate,
    #[cfg(not(target_family = "wasm"))]
    Drop {
        destination: String,
    },
}

#[cfg(not(target_family = "wasm"))]
pub type FolderSelection = Pin<Box<dyn Future<Output = Option<PathBuf>>>>;

/// In-memory operations can complete immediately. Host filesystem probes must yield.
pub enum FileIo<T> {
    Ready(T),
    Pending(Pin<Box<dyn Future<Output = T>>>),
}

impl<T: Send + 'static> FileIo<T> {
    /// Keep CPU work off the delivery callback. Browser hosts share the UI thread.
    pub fn prepare<U: Send + 'static>(
        self,
        cx: &App,
        prepare: impl FnOnce(T) -> U + Send + 'static,
    ) -> FileIo<U> {
        #[cfg(not(target_family = "wasm"))]
        {
            let executor = cx.background_executor().clone();
            FileIo::Pending(Box::pin(async move {
                let input = match self {
                    Self::Ready(value) => value,
                    Self::Pending(work) => work.await,
                };
                executor.spawn(async move { prepare(input) }).await
            }))
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            match self {
                Self::Ready(value) => FileIo::Ready(prepare(value)),
                Self::Pending(work) => {
                    FileIo::Pending(Box::pin(async move { prepare(work.await) }))
                }
            }
        }
    }
}

impl<T: 'static> FileIo<T> {
    pub fn deliver<V: 'static>(
        self,
        owner: &mut V,
        cx: &mut gpui::Context<V>,
        receive: impl FnOnce(&mut V, T, &mut gpui::Context<V>) + 'static,
    ) -> Option<Task<()>> {
        match self {
            Self::Ready(value) => {
                receive(owner, value, cx);
                None
            }
            Self::Pending(work) => Some(cx.spawn(async move |owner, cx| {
                let value = work.await;
                let _ = owner.update(cx, |owner, cx| receive(owner, value, cx));
            })),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> FileIo<Result<T, String>> {
    pub fn probe(cx: &App, read: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> Self {
        use gpui::FutureExt;
        // A stalled filesystem call may outlive its caller. Bound the wait for the
        // view, and keep the worker independent of the view and its session.
        let executor = cx.background_executor();
        let task = executor
            .spawn(async move { read() })
            .with_timeout(std::time::Duration::from_secs(10), executor);
        Self::Pending(Box::pin(async move {
            task.await
                .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
                .map_err(|error| error.to_string())
        }))
    }
}

pub type FileLocations = (Vec<LocalSidebarLocation>, Vec<LocalDrive>);

/// Capture the caller before the picker yields; begin on selection and finish after listing.
pub type BrowseAudit = Box<dyn FnOnce(&str) -> Box<dyn FnOnce(bool)>>;
pub type BatchProgress = Box<dyn Fn(LocalBatchProgress) + Send>;
pub type BatchFinished = Box<dyn FnOnce(Result<(), String>) + Send>;
/// The view retains the worker until completion, then calls this to reap it.
/// Dropping the view releases the handle without waiting on the UI thread.
pub type BatchHandle = Box<dyn FnOnce()>;

pub enum FileMutation {
    CreateFolder(String),
    CreateFile(String),
    Rename { from: String, to: String },
    Delete(std::sync::Arc<Vec<String>>),
}

/// Host operations for one file manager. Paths identify entries in the host filesystem.
pub trait FileSystemBridge {
    fn home(&self) -> String;
    fn can_move(&self, _entry: &LocalFileEntry) -> bool {
        true
    }
    fn device_name(&self) -> Option<&str> {
        None
    }
    fn locations(&self, cx: &App) -> FileIo<Result<FileLocations, String>>;
    fn load_bookmarks(&self, path: &Path) -> FileIo<Result<Vec<LocalBookmark>, String>>;
    fn save_bookmarks(
        &self,
        path: &Path,
        before: &[LocalBookmark],
        next: &[LocalBookmark],
    ) -> FileIo<Result<(), String>>;
    fn list(
        &self,
        path: &str,
        cx: &App,
    ) -> FileIo<Result<oxideterm_local_files::LocalDirectory, String>>;
    fn completion(
        &self,
        path: &str,
        cx: &App,
    ) -> FileIo<Result<oxideterm_local_files::PathCompletionIndex, String>>;
    fn mutate(&self, dir: &str, action: FileMutation, cx: &App) -> FileIo<Result<(), String>>;
    #[cfg(not(target_family = "wasm"))]
    fn resolve_drop(&self, paths: &[PathBuf]) -> Vec<String>;
    fn batch_units(&self, paths: &[String]) -> usize;
    fn compress(
        &self,
        sources: Vec<String>,
        destination: &Path,
        cx: &App,
    ) -> FileIo<Result<PathBuf, String>>;
    fn can_extract(&self, name: &str) -> bool {
        oxideterm_local_files::can_extract_archive(name)
    }
    fn extract(&self, archive: &str, destination: &str, cx: &App) -> FileIo<Result<(), String>>;
    fn properties(&self, entry: &LocalFileEntry) -> LocalFileProperties;
    fn property_details(
        &self,
        _entry: &LocalFileEntry,
        _cx: &App,
    ) -> Option<FileIo<LocalFileProperties>> {
        None
    }
    fn checksum(&self, path: String, cx: &App) -> Task<Result<LocalChecksumResult, String>>;
    fn metadata(&self, path: &str) -> Option<LocalPreviewMetadata>;
    fn font_bytes(&self, path: &str) -> Result<Vec<u8>, String>;
    fn image(&self, path: &str, quarter_turns: u8) -> ImageSource;
    #[cfg(not(target_family = "wasm"))]
    fn open_external(&self, path: &str) -> Result<(), String>;
    #[cfg(not(target_family = "wasm"))]
    fn reveal(&self, path: &str) -> Result<(), String>;
    #[cfg(target_family = "wasm")]
    fn download(&self, path: &str) -> FileIo<Result<(), String>>;
    fn audio(&self) -> Box<dyn AudioPreviewBackend> {
        Box::new(oxideterm_preview::UnsupportedAudioPreviewBackend)
    }
    fn release_preview(&self) {}
    fn preview(&self, path: &str, max_preview_size: u64, cx: &App) -> FileIo<LocalPreview>;
    fn preview_range(
        &self,
        path: &str,
        offset: u64,
        length: u64,
        cx: &App,
    ) -> FileIo<Result<LocalPreviewChunk, String>>;
    fn can_pick_folder(&self) -> bool {
        true
    }
    #[cfg(not(target_family = "wasm"))]
    fn pick_folder(&self, prompt: gpui::SharedString, cx: &mut App) -> FolderSelection;
    fn browse_audit(&self) -> BrowseAudit {
        Box::new(|_| Box::new(|_| {}))
    }
    /// Report progress in source units, then call `finished` once as the worker's final action.
    fn start_batch(
        &self,
        kind: FileBatch,
        paths: Vec<String>,
        total: usize,
        progress: BatchProgress,
        finished: BatchFinished,
        cx: &mut App,
    ) -> BatchHandle;
}
