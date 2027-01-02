pub struct LocalBatchProgress {
    pub total: usize,
    pub current: usize,
    pub file_name: String,
}

#[derive(Clone, Debug)]
pub struct LocalFileProperties {
    pub location: String,
    pub size: u64,
    pub modified: Option<i64>,
    pub accessed: Option<i64>,
    pub readonly: bool,
    pub dir_files: Option<u64>,
    pub dir_dirs: Option<u64>,
    pub total_size: Option<u64>,
    pub created: Option<i64>,
    pub mode: Option<u32>,
    pub mime_type: Option<String>,
    pub is_symlink: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalFileType {
    File,
    Directory,
    Symlink,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalSortField {
    Name,
    Size,
    Modified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalSortDirection {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalClipboardMode {
    Copy,
    Cut,
}

#[derive(Clone, Debug)]
pub struct LocalClipboard {
    pub mode: LocalClipboardMode,
    pub paths: Vec<String>,
    pub source_dir: String,
}

#[derive(Clone, Debug)]
pub struct LocalFileEntry {
    pub name: String,
    pub path: String,
    pub file_type: LocalFileType,
    pub size: u64,
    pub modified: Option<i64>,
    pub readonly: bool,
    pub symlink_target: Option<String>,
}

impl LocalFileEntry {
    pub fn is_directory_like(&self) -> bool {
        self.file_type == LocalFileType::Directory
    }
}

#[derive(Clone, Debug)]
pub struct LocalDrive {
    pub name: String,
    pub path: String,
    pub drive_type: String,
    pub total_space: u64,
    pub available_space: u64,
    pub read_only: bool,
}

/// A clickable component of a platform-native local filesystem path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalPathSegment {
    pub name: String,
    pub full_path: String,
    pub root_is_drive: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Identifies the semantic role of an operating-system sidebar directory.
pub enum LocalSidebarLocationKind {
    Home,
    Applications,
    Desktop,
    Documents,
    Downloads,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// A real, navigable directory shown in the local file manager sidebar.
pub struct LocalSidebarLocation {
    pub kind: LocalSidebarLocationKind,
    pub path: String,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct LocalBookmark {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(rename = "createdAt")]
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Clone, Debug)]
pub enum LocalPreview {
    Document {
        path: String,
        mime_type: String,
    },
    Loading,
    Text {
        content: String,
        language: Option<String>,
    },
    TextStream {
        path: String,
        size: u64,
        language: Option<String>,
    },
    Markdown {
        content: String,
    },
    Image {
        path: String,
        mime_type: String,
    },
    Video {
        path: String,
        mime_type: String,
    },
    Audio {
        path: String,
        mime_type: String,
    },
    Font {
        path: String,
        mime_type: String,
    },
    Archive {
        info: LocalArchiveInfo,
    },
    TooLarge {
        size: u64,
    },
    Unsupported(String),
    Error(String),
}

#[derive(Clone, Debug)]
pub struct LocalPreviewChunk {
    pub data: Vec<u8>,
    pub eof: bool,
}

#[derive(Clone, Debug)]
pub struct LocalArchiveEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub modified: Option<[u16; 6]>,
}

#[derive(Clone, Debug)]
pub struct LocalArchiveInfo {
    pub entries: Vec<LocalArchiveEntry>,
    pub total_files: u64,
    pub total_dirs: u64,
    pub total_size: u64,
    pub compressed_size: u64,
}

#[derive(Clone, Debug)]
pub struct LocalPreviewMetadata {
    pub size: u64,
    pub modified: Option<i64>,
    pub created: Option<i64>,
    pub accessed: Option<i64>,
    pub readonly: bool,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub mode: Option<u32>,
    pub mime_type: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LocalChecksumResult {
    pub md5: String,
    pub sha256: String,
}
