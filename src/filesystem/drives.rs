//! Drive enumeration.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Unknown,
}

impl DriveKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "Local",
            Self::Removable => "Removable",
            Self::Network => "Network",
            Self::Optical => "Optical",
            Self::RamDisk => "RAM disk",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Drive {
    /// For example `C:\`.
    pub root: PathBuf,
    pub label: String,
    pub filesystem: String,
    pub kind: DriveKind,
    /// `None` when the drive is not ready.
    pub space: Option<Space>,
}

#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub total: u64,
    pub free: u64,
}

impl Space {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

/// Lists drives. An unreachable network drive can make this block for several
/// seconds, so call it off the UI thread.
#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SetThreadErrorMode,
    };

    let text = |buf: &[u16]| {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    };
    // SAFETY: no pointers; keeps empty card readers from opening a dialog.
    let mask = unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut());
        GetLogicalDrives()
    };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let root = format!("{}:\\", (b'A' + i) as char);
            let wide = wide(Path::new(&root));
            let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
            // SAFETY: `wide` is NUL-terminated and the buffer lengths match.
            let kind = unsafe {
                GetVolumeInformationW(
                    wide.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    fs.as_mut_ptr(),
                    fs.len() as u32,
                );
                // DRIVE_* constants from winbase.h
                match GetDriveTypeW(wide.as_ptr()) {
                    2 => DriveKind::Removable,
                    3 => DriveKind::Fixed,
                    4 => DriveKind::Network,
                    5 => DriveKind::Optical,
                    6 => DriveKind::RamDisk,
                    _ => DriveKind::Unknown,
                }
            };
            Drive {
                space: space(Path::new(&root)),
                root: root.into(),
                label: text(&label),
                filesystem: text(&fs),
                kind,
            }
        })
        .collect()
}

/// Capacity of the volume that holds `path`.
#[cfg(windows)]
pub fn space(path: &Path) -> Option<Space> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide = wide(path);
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: `wide` is NUL-terminated and the out pointers are valid.
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), std::ptr::null_mut(), &mut total, &mut free) };
    (ok != 0).then_some(Space { total, free })
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    vec![Drive {
        root: "/".into(),
        label: String::new(),
        filesystem: String::new(),
        kind: DriveKind::Unknown,
        space: None,
    }]
}

#[cfg(not(windows))]
pub fn space(_: &Path) -> Option<Space> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn lists_the_system_drive() {
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        let drives = list();
        let d = drives
            .iter()
            .find(|d| d.root == Path::new(&system))
            .expect("system drive");
        assert_eq!(d.kind, DriveKind::Fixed);
        assert!(d.space.unwrap().total > d.space.unwrap().free);
    }
}
