//! Local file-manager views and their workspace bindings.

mod bridge;
mod font_preview;
pub use font_preview::FontSpecimen;
pub mod filesystem;
pub use filesystem::FileSystemBridge;
mod path_completion;
pub use path_completion::{PathCompletionState, render_completion_popup};
mod view;

/// Size belongs to both the selected names and the current directory listing.
#[derive(Debug, Default)]
pub struct FileSelection {
    names: std::collections::HashSet<String>,
    bytes: std::cell::OnceCell<Option<u64>>,
}

impl FileSelection {
    pub fn invalidate_size(&mut self) {
        self.bytes.take();
    }

    pub fn selected_bytes(&self, sizes: impl Iterator<Item = Option<u64>>) -> Option<u64> {
        if self.names.is_empty() {
            return None;
        }
        *self
            .bytes
            .get_or_init(|| sizes.flatten().reduce(u64::saturating_add))
    }
}

impl std::ops::Deref for FileSelection {
    type Target = std::collections::HashSet<String>;
    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

impl std::ops::DerefMut for FileSelection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.invalidate_size();
        &mut self.names
    }
}

impl FromIterator<String> for FileSelection {
    fn from_iter<T: IntoIterator<Item = String>>(iter: T) -> Self {
        Self {
            names: iter.into_iter().collect(),
            ..Default::default()
        }
    }
}

impl PartialEq<std::collections::HashSet<String>> for FileSelection {
    fn eq(&self, other: &std::collections::HashSet<String>) -> bool {
        self.names == *other
    }
}

pub use bridge::{
    FileManagerBindings, FileManagerEditorFonts, FileManagerEnvironment, FileManagerImeFrame,
    FileManagerNoticeKind, FileManagerPointer, FileManagerRequest, FileManagerSelectableText,
    FileManagerVideo,
};
pub use view::{
    FileManagerDialog, FileManagerInput, FileManagerState, FileManagerView, FileManagerViews,
};
