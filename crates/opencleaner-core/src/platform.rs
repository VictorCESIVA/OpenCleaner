//! Thin Windows FFI helpers for the few file attributes the standard library
//! does not expose stably (reparse point/system flags, read-only clearing and
//! hard-link counts). On non-Windows platforms safe fallbacks are returned.

use std::path::{Path, PathBuf};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const INVALID_HANDLE_VALUE: isize = -1;

fn utf16(path: &str) -> Vec<u16> {
    let mut v: Vec<u16> = path.encode_utf16().collect();
    v.push(0);
    v
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GetFileAttributesW(lp_file_name: *const u16) -> u32;
    fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;
    fn CreateFileW(
        lp_file_name: *const u16,
        dw_desired_access: u32,
        dw_share_mode: u32,
        lp_security_attributes: *mut std::ffi::c_void,
        dw_creation_disposition: u32,
        dw_flags_and_attributes: u32,
        h_template_file: *mut std::ffi::c_void,
    ) -> isize;
    fn GetFileInformationByHandle(
        h_file: isize,
        lp_file_information: *mut ByHandleFileInformation,
    ) -> i32;
    fn GetFinalPathNameByHandleW(
        h_file: isize,
        lpsz_file_path: *mut u16,
        cch_file_path: u32,
        dw_flags: u32,
    ) -> u32;
    fn SetFileInformationByHandle(
        h_file: isize,
        file_information_class: u32,
        lp_file_information: *mut std::ffi::c_void,
        dw_buffer_size: u32,
    ) -> i32;
    fn CloseHandle(h_object: isize) -> i32;
}

#[cfg(windows)]
#[repr(C)]
struct FileBasicInfo {
    creation_time: i64,
    last_access_time: i64,
    last_write_time: i64,
    change_time: i64,
    file_attributes: u32,
}

#[cfg(windows)]
#[repr(C)]
struct FileDispositionInfo {
    delete_file: u8,
}

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct ByHandleFileInformation {
    dwFileAttributes: u32,
    ftCreationTime: [u32; 2],
    ftLastAccessTime: [u32; 2],
    ftLastWriteTime: [u32; 2],
    dwVolumeSerialNumber: u32,
    nFileSizeHigh: u32,
    nFileSizeLow: u32,
    nNumberOfLinks: u32,
    nFileIndexHigh: u32,
    nFileIndexLow: u32,
}

/// Returns raw Win32 file attributes, or `None` when the file is absent.
pub fn file_attributes(path: &str) -> Option<u32> {
    #[cfg(windows)]
    {
        let wide = utf16(path);
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        if attrs == u32::MAX {
            None
        } else {
            Some(attrs)
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::symlink_metadata(path).ok()?;
        Some(0)
    }
}

pub fn has_reparse_attribute(path: &str) -> bool {
    file_attributes(path)
        .map(|a| a & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        .unwrap_or(false)
}

pub fn has_system_attribute(path: &str) -> bool {
    file_attributes(path)
        .map(|a| a & FILE_ATTRIBUTE_SYSTEM != 0)
        .unwrap_or(false)
}

/// Clears the read-only flag so a file can be removed.
pub fn clear_readonly(path: &str) {
    #[cfg(windows)]
    {
        if let Some(attrs) = file_attributes(path) {
            if attrs & FILE_ATTRIBUTE_READONLY != 0 {
                let wide = utf16(path);
                unsafe { SetFileAttributesW(wide.as_ptr(), attrs & !FILE_ATTRIBUTE_READONLY) };
            }
        }
    }
    #[cfg(not(windows))]
    let _ = path;
}

/// Number of hard links, or -1 when unknown (callers must treat this as unsafe).
pub fn hard_link_count(path: &str) -> i32 {
    #[cfg(windows)]
    {
        let wide = utf16(path);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0,                  // no access — metadata only
                0x01 | 0x02 | 0x04, // FILE_SHARE_READ | WRITE | DELETE
                std::ptr::null_mut(),
                3,    // OPEN_EXISTING
                0x80, // FILE_ATTRIBUTE_NORMAL
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return -1;
        }
        let mut info: ByHandleFileInformation = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            -1
        } else {
            info.nNumberOfLinks as i32
        }
    }
    #[cfg(not(windows))]
    {
        if std::fs::metadata(path).is_ok() {
            1
        } else {
            -1
        }
    }
}

// ---------------------------------------------------------------------------
// Exclusive journal lock
// ---------------------------------------------------------------------------

/// Holds the Rust journal open with an exclusive share mode for the lifetime
/// of the process. A second OpenCleaner instance (or the CLI while the GUI is
/// cleaning) cannot write a competing journal.
pub struct JournalLock {
    locked: bool,
    #[allow(dead_code)]
    path: PathBuf,
    #[cfg(windows)]
    handle: isize,
    #[cfg(not(windows))]
    _file: Option<std::fs::File>,
}

impl JournalLock {
    pub fn acquire(path: &Path) -> Self {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
        #[cfg(windows)]
        {
            let wide = utf16(&path.to_string_lossy());
            // GENERIC_READ | GENERIC_WRITE, share mode 0, OPEN_ALWAYS.
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    0x8000_0000 | 0x4000_0000,
                    0,
                    std::ptr::null_mut(),
                    4,
                    0x80,
                    std::ptr::null_mut(),
                )
            };
            let locked = handle != INVALID_HANDLE_VALUE;
            return Self {
                locked,
                path: path.to_path_buf(),
                handle,
            };
        }
        #[cfg(not(windows))]
        {
            use std::io::Write;
            match std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)
            {
                Ok(mut file) => {
                    let locked = file
                        .write_all(format!("{}\n", std::process::id()).as_bytes())
                        .is_ok();
                    Self {
                        locked,
                        path: path.to_path_buf(),
                        _file: Some(file),
                    }
                }
                Err(_) => Self {
                    locked: false,
                    path: path.to_path_buf(),
                    _file: None,
                },
            }
        }
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }
}

impl Drop for JournalLock {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if self.locked {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Handle-bound verified file
// ---------------------------------------------------------------------------

/// A file opened with an exclusive Windows share mode. The hash and the
/// deletion both target this handle, exactly like C# `FileDeletionHandle`, so
/// a path swap between verification and deletion cannot redirect the delete.
pub struct VerifiedFile {
    file: Option<std::fs::File>,
    resolved_path: String,
    attributes: u32,
    links: u32,
    #[cfg_attr(windows, allow(dead_code))]
    path: PathBuf,
}

impl VerifiedFile {
    pub fn open(path: &str, for_overwrite: bool) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let wide = utf16(path);
            let mut access = 0x0001_0000u32 | 0x8000_0000u32 | 0x0000_0100u32;
            if for_overwrite {
                access |= 0x4000_0000u32;
            }
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    access,
                    0,
                    std::ptr::null_mut(),
                    3,
                    0x0800_0000,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err("Cannot lock file for deletion".to_owned());
            }
            let mut info: ByHandleFileInformation = unsafe { std::mem::zeroed() };
            if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
                unsafe { CloseHandle(handle) };
                return Err("Cannot inspect file handle".to_owned());
            }
            if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SYSTEM | 0x10)
                != 0
            {
                unsafe { CloseHandle(handle) };
                return Err("Linked, directory or system file target blocked".to_owned());
            }
            if for_overwrite && info.nNumberOfLinks != 1 {
                unsafe { CloseHandle(handle) };
                return Err("Cannot overwrite a file with multiple hard links".to_owned());
            }
            let mut buffer = vec![0u16; 32_768];
            let length = unsafe {
                GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
            };
            if length == 0 || length as usize >= buffer.len() {
                unsafe { CloseHandle(handle) };
                return Err("Cannot resolve file handle".to_owned());
            }
            let mut resolved = String::from_utf16_lossy(&buffer[..length as usize]);
            if let Some(stripped) = resolved.strip_prefix(r"\\?\") {
                resolved = stripped.to_owned();
            }
            if crate::security::path_safety::is_critical(&resolved) {
                unsafe { CloseHandle(handle) };
                return Err("Resolved file target is unsafe".to_owned());
            }
            use std::os::windows::io::FromRawHandle;
            let file = unsafe { std::fs::File::from_raw_handle(handle as *mut _) };
            Ok(Self {
                file: Some(file),
                resolved_path: resolved,
                attributes: info.dwFileAttributes,
                links: info.nNumberOfLinks,
                path: PathBuf::from(path),
            })
        }
        #[cfg(not(windows))]
        {
            let file = if for_overwrite {
                std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)
                    .map_err(|e| e.to_string())?
            } else {
                std::fs::File::open(path).map_err(|e| e.to_string())?
            };
            let resolved = std::fs::canonicalize(path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| path.to_owned());
            Ok(Self {
                file: Some(file),
                resolved_path: resolved,
                attributes: 0,
                links: 1,
                path: PathBuf::from(path),
            })
        }
    }

    pub fn file_mut(&mut self) -> Result<&mut std::fs::File, String> {
        self.file
            .as_mut()
            .ok_or_else(|| "verified handle unavailable".to_owned())
    }

    pub fn resolved_path(&self) -> &str {
        &self.resolved_path
    }

    pub fn links(&self) -> u32 {
        self.links
    }

    pub fn size(&self) -> Result<u64, String> {
        self.file
            .as_ref()
            .and_then(|file| file.metadata().ok())
            .map(|meta| meta.len())
            .ok_or_else(|| "verified handle unavailable".to_owned())
    }

    /// Computes SHA-256 over the open handle, not the path.
    pub fn hash(&mut self) -> Result<String, String> {
        use sha2::Digest;
        use std::io::{Read, Seek, SeekFrom};
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| "verified handle unavailable".to_owned())?;
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut hasher = sha2::Sha256::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(hex::encode_upper(hasher.finalize()))
    }

    /// Deletes the exact object held by the handle.
    pub fn delete(mut self) -> Result<(), String> {
        #[cfg(windows)]
        {
            let file = self
                .file
                .as_ref()
                .ok_or_else(|| "verified handle unavailable".to_owned())?;
            use std::os::windows::io::AsRawHandle;
            let handle = file.as_raw_handle() as isize;
            let changed = self.attributes & FILE_ATTRIBUTE_READONLY != 0;
            if changed {
                let mut info = FileBasicInfo {
                    creation_time: 0,
                    last_access_time: 0,
                    last_write_time: 0,
                    change_time: 0,
                    file_attributes: self.attributes & !FILE_ATTRIBUTE_READONLY,
                };
                let ok = unsafe {
                    SetFileInformationByHandle(
                        handle,
                        0,
                        &mut info as *mut _ as *mut std::ffi::c_void,
                        std::mem::size_of::<FileBasicInfo>() as u32,
                    )
                };
                if ok == 0 {
                    return Err("Cannot update verified file attributes".to_owned());
                }
            }
            let mut disposition = FileDispositionInfo { delete_file: 1 };
            let ok = unsafe {
                SetFileInformationByHandle(
                    handle,
                    4,
                    &mut disposition as *mut _ as *mut std::ffi::c_void,
                    std::mem::size_of::<FileDispositionInfo>() as u32,
                )
            };
            if ok == 0 {
                if changed {
                    let mut info = FileBasicInfo {
                        creation_time: 0,
                        last_access_time: 0,
                        last_write_time: 0,
                        change_time: 0,
                        file_attributes: self.attributes,
                    };
                    unsafe {
                        SetFileInformationByHandle(
                            handle,
                            0,
                            &mut info as *mut _ as *mut std::ffi::c_void,
                            std::mem::size_of::<FileBasicInfo>() as u32,
                        );
                    }
                }
                return Err("Cannot delete verified file".to_owned());
            }
            drop(self.file.take());
            Ok(())
        }
        #[cfg(not(windows))]
        {
            drop(self.file.take());
            crate::platform::clear_readonly(&self.path.to_string_lossy());
            std::fs::remove_file(&self.path).map_err(|e| e.to_string())
        }
    }
}
