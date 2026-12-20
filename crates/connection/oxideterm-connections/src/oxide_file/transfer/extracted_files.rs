use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::OxideFileError;

/// Until the store commits, the import owns every file it creates.
#[derive(Default)]
pub(super) struct ExtractedKeyFiles(Vec<PathBuf>);

impl ExtractedKeyFiles {
    pub(super) fn extract(
        &mut self,
        original_path: &str,
        encoded: Zeroizing<String>,
    ) -> Result<String, OxideFileError> {
        let decoded = Zeroizing::new(
            BASE64
                .decode(encoded.as_bytes())
                .map_err(|error| OxideFileError::InvalidFormat(error.to_string()))?,
        );
        let directory = crate::ssh_paths::default_ssh_dir().join("imported");
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&directory)?;

        let base = Path::new(original_path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("imported-key");
        // A foreign filename must not select a Windows device or an alternate data stream.
        #[cfg(windows)]
        let base = format!("imported-{}", base.replace(':', "_"));
        let mut path = directory.join(&base);
        loop {
            match create_private_file(&path) {
                Ok(mut file) => {
                    self.0.push(path.clone());
                    file.write_all(&decoded)?;
                    file.sync_all()?;
                    return Ok(path.to_string_lossy().into_owned());
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    path = directory.join(format!("{}-{base}", Uuid::new_v4()));
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub(super) fn commit(mut self) {
        self.0.clear();
    }
}

impl Drop for ExtractedKeyFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            if let Err(error) = fs::remove_file(path)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("Could not remove an uncommitted archive key file");
            }
        }
    }
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(windows)]
fn create_private_file(path: &Path) -> io::Result<fs::File> {
    use std::{
        os::windows::{ffi::OsStrExt, io::FromRawHandle},
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL},
    };

    let wide_path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide_path[..wide_path.len() - 1].contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid imported filename",
        ));
    }
    // A protected DACL grants only the owner access, independent of inherited permissions.
    let sddl: Vec<_> = "D:P(A;;FA;;;OW)".encode_utf16().chain(Some(0)).collect();
    let mut descriptor = ptr::null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        // CreateFileW copies the supplied descriptor before returning. Only a successful
        // CREATE_NEW handle transfers ownership to File.
        let handle = CreateFileW(
            wide_path.as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        );
        let result = if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(fs::File::from_raw_handle(handle))
        };
        LocalFree(descriptor);
        result
    }
}

// Other targets have no supported private-file creation contract.
#[cfg(not(any(unix, windows)))]
fn create_private_file(_path: &Path) -> io::Result<fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Private key file extraction is unavailable on this platform",
    ))
}
