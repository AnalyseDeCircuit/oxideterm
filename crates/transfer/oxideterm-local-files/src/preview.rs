use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use crate::{LocalPreview, LocalPreviewChunk, LocalPreviewMetadata, list_archive_contents};

use crate::preview_format::{
    MAX_PREVIEW_SIZE, STREAM_PREVIEW_THRESHOLD, local_file_extension, mime_type_for_extension,
};

const MAX_PDF_PREVIEW_SIZE: u64 = 100 * 1024 * 1024;

pub fn read_local_preview(path: &str) -> LocalPreview {
    open_local_preview(path, |_, _| None).0
}

pub struct LocalPreviewReader {
    file: std::io::BufReader<std::fs::File>,
    size: u64,
    max_preview_size: u64,
    position: u64,
    modified: Option<std::time::SystemTime>,
}

impl LocalPreviewReader {
    pub fn into_bytes(mut self) -> Result<Vec<u8>, String> {
        if self.size > self.max_preview_size {
            return Err("File exceeds preview size".into());
        }
        self.read_range(0, self.size)
            .map(|chunk| chunk.data)
            .map_err(|error| error.to_string())
    }

    pub fn range(&mut self, offset: u64, length: u64) -> Result<LocalPreviewChunk, String> {
        self.read_range(offset, length.min(1024 * 1024))
            .map_err(|e| e.to_string())
    }
    fn read_range(&mut self, offset: u64, length: u64) -> std::io::Result<LocalPreviewChunk> {
        if self.position != offset {
            if let Ok(delta) = i64::try_from(i128::from(offset) - i128::from(self.position)) {
                self.file.seek_relative(delta)?;
                self.position = offset;
            } else {
                self.position = self.file.seek(SeekFrom::Start(offset))?;
            }
        }
        let len = self.size.saturating_sub(offset).min(length);
        let mut data = vec![0; len as usize];
        self.file.read_exact(&mut data)?;
        self.position += len;
        if self.position >= self.size {
            let current = self.file.get_ref().metadata()?;
            if current.len() < self.size
                || (current.len() == self.size && current.modified().ok() != self.modified)
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "File changed during preview",
                ));
            }
        }
        Ok(LocalPreviewChunk {
            data,
            eof: self.position >= self.size,
        })
    }
}

/// Keep the inspected file open for paging; replacement paths cannot splice two files.
pub fn open_local_preview(
    path: &str,
    detect: impl FnOnce(&str, &[u8]) -> Option<&'static str>,
) -> (
    LocalPreview,
    Option<LocalPreviewMetadata>,
    Option<LocalPreviewReader>,
) {
    open_local_preview_with_max_size(path, MAX_PREVIEW_SIZE, detect)
}

pub fn open_local_preview_with_max_size(
    path: &str,
    max_preview_size: u64,
    detect: impl FnOnce(&str, &[u8]) -> Option<&'static str>,
) -> (
    LocalPreview,
    Option<LocalPreviewMetadata>,
    Option<LocalPreviewReader>,
) {
    use std::io::BufRead;
    let max_preview_size = max_preview_size.max(1);
    let result = (|| -> std::io::Result<_> {
        let mut file = std::io::BufReader::new(std::fs::File::open(path)?);
        let metadata = file.get_ref().metadata()?;
        let size = metadata.len();
        let sample = file.fill_buf()?;
        let ext = Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let preview = if let Some(mime) = detect(&ext, &sample[..sample.len().min(64)]) {
            if size > max_preview_size {
                LocalPreview::TooLarge { size }
            } else {
                LocalPreview::Document {
                    path: path.into(),
                    mime_type: mime.into(),
                }
            }
        } else {
            classify_local_preview(path, &metadata, &mut file, max_preview_size)
        };
        let reader = matches!(
            preview,
            LocalPreview::TextStream { .. } | LocalPreview::Font { .. }
        )
        .then(|| LocalPreviewReader {
            file,
            size,
            max_preview_size,
            position: 0,
            modified: metadata.modified().ok(),
        });
        Ok((preview, metadata_for(Path::new(path), metadata), reader))
    })();
    result.unwrap_or_else(|err| (LocalPreview::Error(err.to_string()), None, None))
}

fn classify_local_preview(
    path: &str,
    metadata: &std::fs::Metadata,
    file: &mut std::io::BufReader<std::fs::File>,
    max_preview_size: u64,
) -> LocalPreview {
    use std::io::BufRead;
    let path_ref = Path::new(path);
    let file_name = path_ref
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = local_file_extension(&file_name);
    let file_size = metadata.len();

    if image_extensions().contains(&ext.as_str()) {
        if file_size > max_preview_size {
            return LocalPreview::TooLarge { size: file_size };
        }
        return LocalPreview::Image {
            path: path.to_string(),
            mime_type: mime_type_for_extension(&ext),
        };
    }
    if video_extensions().contains(&ext.as_str()) {
        return LocalPreview::Video {
            path: path.to_string(),
            mime_type: mime_type_for_extension(&ext),
        };
    }
    if audio_extensions().contains(&ext.as_str()) {
        return LocalPreview::Audio {
            path: path.to_string(),
            mime_type: mime_type_for_extension(&ext),
        };
    }
    if font_extensions().contains(&ext.as_str()) {
        if file_size > max_preview_size {
            return LocalPreview::TooLarge { size: file_size };
        }
        return LocalPreview::Font {
            path: path.to_string(),
            mime_type: mime_type_for_extension(&ext),
        };
    }
    let sqlite = matches!(ext.as_str(), "sqlite" | "sqlite3")
        || (matches!(ext.as_str(), "db" | "db3")
            && file
                .fill_buf()
                .is_ok_and(|b| b.starts_with(b"SQLite format 3\0")));
    if ext == "pdf" || sqlite {
        let max_size = if sqlite {
            max_preview_size
        } else {
            max_preview_size.max(MAX_PDF_PREVIEW_SIZE)
        };
        if file_size > max_size {
            return LocalPreview::TooLarge { size: file_size };
        }
        return LocalPreview::Document {
            path: path.into(),
            mime_type: if sqlite {
                "application/vnd.sqlite3"
            } else {
                "application/pdf"
            }
            .into(),
        };
    }
    if archive_extensions().contains(&ext.as_str()) {
        return match list_archive_contents(file) {
            Ok(info) => LocalPreview::Archive { info },
            Err(_) => LocalPreview::Unsupported("fileManager.binaryFile".to_string()),
        };
    }
    if office_extensions().contains(&ext.as_str()) {
        return LocalPreview::Unsupported("fileManager.openExternal".to_string());
    }
    let language = language_for_extension(&ext, &file_name);
    if file_size >= STREAM_PREVIEW_THRESHOLD
        && !markdown_extensions().contains(&ext.as_str())
        && (language.is_some() || text_extensions().contains(&ext.as_str()))
    {
        return match file.fill_buf() {
            Ok(sample) if looks_binary(sample) => {
                LocalPreview::Unsupported("fileManager.binaryFile".into())
            }
            Ok(_) => LocalPreview::TextStream {
                path: path.into(),
                size: file_size,
                language,
            },
            Err(error) => LocalPreview::Error(error.to_string()),
        };
    }
    if file_size > max_preview_size {
        return LocalPreview::TooLarge { size: file_size };
    }
    let mut bytes = Vec::with_capacity(file_size as usize);
    match file
        .take(max_preview_size + 1)
        .read_to_end(&mut bytes)
        .map(|_| bytes)
    {
        Ok(bytes) if bytes.len() as u64 > max_preview_size => LocalPreview::TooLarge {
            size: bytes.len() as u64,
        },
        Ok(bytes) if bytes.is_empty() => LocalPreview::Text {
            content: String::new(),
            language: language_for_extension(&ext, &file_name),
        },
        Ok(bytes) if looks_binary(&bytes) => {
            LocalPreview::Unsupported("fileManager.binaryFile".to_string())
        }
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => {
                if markdown_extensions().contains(&ext.as_str()) {
                    LocalPreview::Markdown { content: text }
                } else {
                    LocalPreview::Text {
                        content: text,
                        language: language_for_extension(&ext, &file_name),
                    }
                }
            }
            Err(error) => {
                let bytes = error.into_bytes();
                let text = String::from_utf8_lossy(&bytes).to_string();
                if looks_binary(text.as_bytes()) {
                    LocalPreview::Unsupported("fileManager.binaryFile".to_string())
                } else {
                    LocalPreview::Text {
                        content: text,
                        language: language_for_extension(&ext, &file_name),
                    }
                }
            }
        },
        Err(error) => LocalPreview::Error(error.to_string()),
    }
}

pub fn read_local_preview_range(
    path: &str,
    offset: u64,
    length: u64,
) -> Result<LocalPreviewChunk, String> {
    let mut file =
        std::fs::File::open(path).map_err(|error| format!("Failed to open file: {error}"))?;
    let file_len = file
        .metadata()
        .map_err(|error| format!("Failed to get metadata: {error}"))?
        .len();
    if offset >= file_len {
        return Ok(LocalPreviewChunk {
            data: Vec::new(),
            eof: true,
        });
    }

    let safe_len = length.min(1024 * 1024).min(file_len - offset);
    file.seek(SeekFrom::Start(offset))
        .map_err(|error| format!("Failed to seek file: {error}"))?;
    let mut data = vec![0u8; safe_len as usize];
    let bytes_read = file
        .read(&mut data)
        .map_err(|error| format!("Failed to read file: {error}"))?;
    data.truncate(bytes_read);
    Ok(LocalPreviewChunk {
        eof: offset + bytes_read as u64 >= file_len,
        data,
    })
}

pub fn local_preview_metadata(path: &str) -> Option<LocalPreviewMetadata> {
    let path = Path::new(path);
    metadata_for(path, std::fs::metadata(path).ok()?)
}

fn metadata_for(path: &Path, metadata: std::fs::Metadata) -> Option<LocalPreviewMetadata> {
    let symlink_metadata = std::fs::symlink_metadata(path).ok();
    let is_symlink = symlink_metadata
        .as_ref()
        .is_some_and(|metadata| metadata.file_type().is_symlink());
    let timestamp = |time: std::io::Result<std::time::SystemTime>| {
        time.ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64)
    };
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode())
    };
    #[cfg(not(unix))]
    let mode = None;
    Some(LocalPreviewMetadata {
        size: metadata.len(),
        modified: timestamp(metadata.modified()),
        created: timestamp(metadata.created()),
        accessed: timestamp(metadata.accessed()),
        readonly: metadata.permissions().readonly(),
        is_dir: metadata.is_dir(),
        is_symlink,
        mode,
        mime_type: path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| mime_type_for_extension(&ext.to_lowercase())),
    })
}

fn looks_binary(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(4096)];
    if sample.iter().filter(|byte| **byte == 0).count() > 10 {
        return true;
    }
    let non_printable = sample
        .iter()
        .filter(|byte| matches!(**byte, 0x00..=0x08 | 0x0e..=0x1f))
        .count();
    !sample.is_empty() && non_printable > sample.len() / 10
}

fn image_extensions() -> &'static [&'static str] {
    &["png", "jpg", "jpeg", "gif", "webp", "svg", "ico", "bmp"]
}

fn video_extensions() -> &'static [&'static str] {
    &["mp4", "webm", "ogv", "mov", "mkv", "avi", "m4v"]
}

fn audio_extensions() -> &'static [&'static str] {
    &["mp3", "wav", "ogg", "flac", "aac", "m4a", "wma", "opus"]
}

fn font_extensions() -> &'static [&'static str] {
    &["ttf", "otf", "woff", "woff2", "eot"]
}

fn office_extensions() -> &'static [&'static str] {
    &[
        "docx", "xlsx", "pptx", "doc", "xls", "ppt", "odt", "ods", "odp",
    ]
}

fn archive_extensions() -> &'static [&'static str] {
    &["zip", "jar", "war", "ear", "apk", "xpi", "crx", "epub"]
}

fn markdown_extensions() -> &'static [&'static str] {
    &["md", "markdown", "mdx"]
}

fn text_extensions() -> &'static [&'static str] {
    &["txt", "log", "ini", "conf", "cfg", "env"]
}

fn shell_config_file(file_name: &str) -> bool {
    matches!(
        file_name,
        ".bashrc"
            | ".bash_profile"
            | ".bash_login"
            | ".bash_logout"
            | ".bash_aliases"
            | ".zshrc"
            | ".zshenv"
            | ".zprofile"
            | ".zlogin"
            | ".zlogout"
            | ".profile"
            | ".tcshrc"
            | ".cshrc"
            | ".kshrc"
            | ".fishrc"
            | ".vimrc"
            | ".gvimrc"
            | ".exrc"
            | ".nanorc"
            | ".gitconfig"
            | ".gitignore"
            | ".gitattributes"
            | ".editorconfig"
            | ".prettierrc"
            | ".eslintrc"
            | ".stylelintrc"
            | ".npmrc"
            | ".yarnrc"
            | ".nvmrc"
            | ".node-version"
            | ".python-version"
            | ".env"
            | ".env.local"
            | ".env.development"
            | ".env.production"
            | ".htaccess"
            | ".dockerignore"
            | ".hgignore"
            | "Makefile"
            | "Dockerfile"
            | "Vagrantfile"
            | "Procfile"
            | "Gemfile"
            | "Rakefile"
            | "CMakeLists.txt"
            | "Cargo.toml"
            | "package.json"
            | "tsconfig.json"
    )
}

fn language_for_extension(ext: &str, file_name: &str) -> Option<String> {
    if shell_config_file(file_name) {
        return Some("bash".to_string());
    }
    let language = match ext {
        "js" => "javascript",
        "jsx" => "jsx",
        "ts" => "typescript",
        "tsx" => "tsx",
        "py" => "python",
        "rs" => "rust",
        "go" => "go",
        "java" => "java",
        "c" | "h" => "c",
        "cpp" | "hpp" | "cc" => "cpp",
        "cs" => "csharp",
        "rb" => "ruby",
        "php" => "php",
        "swift" => "swift",
        "kt" => "kotlin",
        "scala" => "scala",
        "sh" | "bash" | "zsh" => "bash",
        "fish" => "fish",
        "ps1" => "powershell",
        "sql" => "sql",
        "html" | "htm" => "html",
        "css" => "css",
        "scss" => "scss",
        "sass" => "sass",
        "less" => "less",
        "json" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" => "xml",
        "vue" => "vue",
        "svelte" => "svelte",
        _ => return None,
    };
    Some(language.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_preview_pins_original_end_and_rejects_truncation() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growing.log");
        let mut writer = std::fs::File::create(&path).unwrap();
        writer
            .write_all(&vec![b'x'; STREAM_PREVIEW_THRESHOLD as usize])
            .unwrap();
        writer.write_all("尾".as_bytes()).unwrap();
        let (_, _, reader) = open_local_preview(path.to_str().unwrap(), |_, _| None);
        let mut reader = reader.unwrap();
        writer.write_all(b"later").unwrap();
        let chunk = reader.range(STREAM_PREVIEW_THRESHOLD, 128).unwrap();
        assert!(chunk.eof);
        assert_eq!(chunk.data, "尾".as_bytes());
        assert_eq!(reader.range(0, 3).unwrap().data, b"xxx");
        writer.set_len(0).unwrap();
        assert!(reader.range(STREAM_PREVIEW_THRESHOLD, 128).is_err());
    }

    #[test]
    fn sqlite_preview_sniffs_ambiguous_db_files_and_preserves_other_previews() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("database.DB");
        std::fs::write(&path, b"SQLite format 3\0fixture").unwrap();
        assert!(
            matches!(read_local_preview(path.to_str().unwrap()), LocalPreview::Document { mime_type, .. } if mime_type == "application/vnd.sqlite3")
        );
        std::fs::write(&path, b"unrelated text database").unwrap();
        assert!(
            matches!(read_local_preview(path.to_str().unwrap()), LocalPreview::Text { content, .. } if content == "unrelated text database")
        );
        std::fs::write(&path, b"SQLite format 3\0fixture").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(10 * 1024 * 1024 + 1)
            .unwrap();
        assert!(matches!(
            read_local_preview(path.to_str().unwrap()),
            LocalPreview::TooLarge { size } if size == 10 * 1024 * 1024 + 1
        ));
    }

    #[test]
    fn pdf_preview_uses_a_document_asset_and_respects_the_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manual.PDF");
        std::fs::write(&path, b"%PDF-1.4\n").unwrap();
        for size in [9, 10 * 1024 * 1024 + 1, 100 * 1024 * 1024] {
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(size)
                .unwrap();
            match read_local_preview(path.to_str().unwrap()) {
                LocalPreview::Document {
                    path: asset,
                    mime_type,
                } => {
                    assert_eq!(asset, path.to_str().unwrap());
                    assert_eq!(mime_type, "application/pdf");
                }
                other => panic!("Expected a document asset for {size} bytes, got {other:?}"),
            }
        }
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(100 * 1024 * 1024 + 1)
            .unwrap();
        assert!(
            matches!(read_local_preview(path.to_str().unwrap()), LocalPreview::TooLarge { size } if size == 100 * 1024 * 1024 + 1)
        );
        assert!(path.exists());
    }

    #[test]
    fn large_local_media_previews_use_the_original_file_path() {
        let directory = tempfile::tempdir().unwrap();
        for (name, mime) in [
            ("recording.mp4", "video/mp4"),
            ("recording.mp3", "audio/mpeg"),
        ] {
            let path = directory.path().join(name);
            std::fs::File::create(&path)
                .unwrap()
                .set_len(1024 * 1024 * 1024)
                .unwrap();
            let preview = read_local_preview(path.to_str().unwrap());
            let (asset, mime_type) = match (name, preview) {
                ("recording.mp4", LocalPreview::Video { path, mime_type })
                | ("recording.mp3", LocalPreview::Audio { path, mime_type }) => (path, mime_type),
                (_, other) => panic!("Expected a media asset for {name}, got {other:?}"),
            };
            assert_eq!(Path::new(&asset), path);
            assert_eq!(mime_type, mime);
        }
    }

    #[test]
    fn extension_ignores_single_dotfiles() {
        assert_eq!(local_file_extension(".zshrc"), "");
        assert_eq!(local_file_extension("archive.tar.gz"), "gz");
    }
}

pub fn local_inspection_preview(
    path: &str,
    detect: impl FnOnce(&str, &[u8]) -> Option<&'static str>,
) -> Option<LocalPreview> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = zeroize::Zeroizing::new([0; 64]);
    let count = file.read(&mut header[..]).ok()?;
    let extension = std::path::Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = detect(&extension, &header[..count])?;
    let size = file.metadata().ok()?.len();
    Some(if size > MAX_PREVIEW_SIZE {
        LocalPreview::TooLarge { size }
    } else {
        LocalPreview::Document {
            path: path.into(),
            mime_type: mime.into(),
        }
    })
}
