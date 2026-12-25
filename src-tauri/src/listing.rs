//! Reads one directory's entries, with sizes, without opening any file.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY,
    FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, GetFileInformationByHandleEx,
};

/// Set in the tag of a reparse point that stands for another name: symlinks,
/// junctions, mount points. Cloud (OneDrive) tags don't have it.
const NAME_SURROGATE: u32 = 0x2000_0000;

pub struct Entry {
    pub name: OsString,
    pub folder: bool,
    /// Bytes allocated on disk.
    pub size: u64,
    pub id: u64,
}

/// A buffer for `list`, reused from one directory to the next.
pub fn buffer() -> Vec<u64> {
    vec![0; 64 * 1024 / 8]
}

/// Calls `each` for every entry of `dir` that takes up space of its own. An error
/// after some entries means the listing is incomplete.
pub fn list(dir: &Path, buffer: &mut [u64], mut each: impl FnMut(Entry)) -> io::Result<()> {
    let handle = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    let mut class = FileIdBothDirectoryRestartInfo;
    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle.as_raw_handle(),
                class,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer) as u32,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error().map(|code| code as u32) {
                Some(ERROR_NO_MORE_FILES) => Ok(()),
                // An empty root has not even "." to report.
                Some(ERROR_FILE_NOT_FOUND) if class == FileIdBothDirectoryRestartInfo => Ok(()),
                _ => Err(error),
            };
        }
        class = FileIdBothDirectoryInfo;

        let mut record = buffer.as_ptr().cast::<u8>();
        loop {
            // SAFETY: Windows filled the 8-byte aligned buffer with a chain of
            // records, each aligned and followed by its name.
            let (info, name) = unsafe {
                let info = &*record.cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = record.add(offset_of!(FILE_ID_BOTH_DIR_INFO, FileName));
                let name = std::slice::from_raw_parts(
                    name.cast::<u16>(),
                    info.FileNameLength as usize / 2,
                );
                (info, name)
            };
            // With a reparse point, EaSize holds the tag.
            let link = info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
                && info.EaSize & NAME_SURROGATE != 0;
            let dot = name == [u16::from(b'.')] || name == [u16::from(b'.'); 2];
            if !link && !dot {
                each(Entry {
                    name: OsString::from_wide(name),
                    folder: info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
                    size: info.AllocationSize.max(0) as u64,
                    id: info.FileId as u64,
                });
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            record = unsafe { record.add(info.NextEntryOffset as usize) };
        }
    }
}
