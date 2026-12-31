//! The volumes Windows has right now.

use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    GetVolumeNameForVolumeMountPointW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

pub struct Volume {
    /// Volume GUID path, `\\?\Volume{...}\`: survives a drive letter change.
    pub id: String,
    pub name: String,
    pub letter: char,
    pub total: u64,
    pub free: u64,
    /// Whether file ids are reliable enough to count hard links once.
    pub unique_ids: bool,
}

/// An empty card reader must fail quietly instead of asking for a disk.
pub fn suppress_error_dialogs() {
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Total and free bytes of the volume holding `root`; `None` once it is gone.
pub fn space(root: &str) -> Option<(u64, u64)> {
    let (mut total, mut free) = (0, 0);
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(root).as_ptr(),
            std::ptr::null_mut(),
            &mut total,
            &mut free,
        )
    };
    (ok != 0).then_some((total, free))
}

/// Fixed and removable volumes with a drive letter and a disk in them.
pub fn list() -> Vec<Volume> {
    let mask = unsafe { GetLogicalDrives() };
    let mut volumes: Vec<Volume> = Vec::new();
    for bit in 0..26 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let letter = char::from(b'A' + bit);
        if let Some(volume) = volume(letter)
            && !volumes.iter().any(|v| v.id == volume.id)
        {
            volumes.push(volume);
        }
    }
    volumes
}

fn volume(letter: char) -> Option<Volume> {
    let root = format!("{letter}:\\");
    let root_wide = wide(&root);
    let kind = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
    if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
        return None;
    }
    let mut label = [0u16; 261];
    let mut system = [0u16; 261];
    let mut id = [0u16; 64];
    // Both fail for a reader without a card; the second also for `subst` drives.
    let ok = unsafe {
        GetVolumeInformationW(
            root_wide.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            system.as_mut_ptr(),
            system.len() as u32,
        ) != 0
            && GetVolumeNameForVolumeMountPointW(
                root_wide.as_ptr(),
                id.as_mut_ptr(),
                id.len() as u32,
            ) != 0
    };
    if !ok {
        return None;
    }
    let (total, free) = space(&root)?;
    let label = text(&label);
    let label = if label.is_empty() {
        "Local Disk"
    } else {
        &label
    };
    Some(Volume {
        id: text(&id),
        name: format!("{label} ({letter}:)"),
        letter,
        total,
        free,
        unique_ids: matches!(text(&system).as_str(), "NTFS" | "ReFS"),
    })
}
