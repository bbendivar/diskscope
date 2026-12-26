//! Moving items to the Windows Recycle Bin. This is the only code in
//! DiskScope that changes scanned data, and it runs only after the user has
//! confirmed one specific item.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecycleError {
    /// Windows or the programs on it need this item.
    Protected,
    /// The drive has no Recycle Bin, so deleting would be permanent.
    NoRecycleBin,
    /// The Windows function used here is limited to 259 characters.
    PathTooLong,
    NotFound,
    /// The user declined a question from Windows.
    Declined,
    /// Windows error code.
    Failed(i32),
}

/// Knows which locations must not be removed.
#[derive(Debug, Clone)]
pub struct Protection {
    /// These and everything below them.
    trees: Vec<PathBuf>,
    /// These and everything above them; their contents may be removed.
    folders: Vec<PathBuf>,
}

/// Lower-cased components, because Windows paths ignore case.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .filter(|c| !matches!(c, Component::RootDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

impl Protection {
    /// Reads the locations of this Windows installation.
    pub fn system() -> Self {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        let mut folders: Vec<PathBuf> = [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "PUBLIC",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
        ]
        .into_iter()
        .filter_map(var)
        .collect();
        if let Some(local) = var("LOCALAPPDATA") {
            folders.push(local.with_file_name("LocalLow"));
        }
        folders.extend(std::env::current_exe());
        Self {
            trees: var("SystemRoot").into_iter().collect(),
            folders,
        }
    }

    pub fn covers(&self, path: &Path) -> bool {
        let path = parts(path);
        // Drive roots and relative paths.
        if path.len() < 2 || !path[0].ends_with(':') && !path[0].starts_with(r"\\") {
            return true;
        }
        // Managed by Windows at the root of every drive.
        const AT_ROOT: [&str; 12] = [
            "$recycle.bin",
            "system volume information",
            "recovery",
            "boot",
            "efi",
            "bootmgr",
            "$winreagent",
            "$windows.~bt",
            "pagefile.sys",
            "hiberfil.sys",
            "swapfile.sys",
            "dumpstack.log.tmp",
        ];
        AT_ROOT.contains(&path[1].as_str())
            || path.last().is_some_and(|n| n.starts_with("ntuser.dat"))
            || self.trees.iter().any(|t| {
                let t = parts(t);
                path.starts_with(&t) || t.starts_with(&path)
            })
            || self.folders.iter().any(|f| parts(f).starts_with(&path))
    }
}

/// Moves one file or folder to the Recycle Bin. Asks Windows to warn if that
/// is impossible and the item would be deleted for good.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), RecycleError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };

    use super::paths;

    const DRIVE_FIXED: u32 = 3;

    let meta =
        std::fs::symlink_metadata(paths::to_verbatim(path)).map_err(|_| RecycleError::NotFound)?;
    // The path may lead through a link into a protected location.
    let real = std::fs::canonicalize(paths::to_verbatim(path))
        .map(|p| paths::to_display(&p))
        .map_err(|_| RecycleError::NotFound)?;
    let protection = Protection::system();
    if meta.file_type().is_symlink() || protection.covers(path) || protection.covers(&real) {
        return Err(RecycleError::Protected);
    }
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().collect() };
    let mut from = wide(path);
    if from.len() >= 260 {
        return Err(RecycleError::PathTooLong);
    }
    // The shell trims trailing dots and spaces and would act on another item.
    let trimmed = |c: Component| {
        let name = c.as_os_str().to_string_lossy();
        matches!(c, Component::Normal(_)) && (name.ends_with('.') || name.ends_with(' '))
    };
    if path.components().any(trimmed) {
        return Err(RecycleError::Protected);
    }
    let Some(Component::Prefix(prefix)) = real.components().next() else {
        return Err(RecycleError::NoRecycleBin);
    };
    let mut drive = wide(Path::new(prefix.as_os_str()));
    drive.extend([u16::from(b'\\'), 0]);
    // SAFETY: `drive` is NUL-terminated.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != DRIVE_FIXED {
        return Err(RecycleError::NoRecycleBin);
    }

    // The function takes a list of names that ends with an empty one.
    from.extend([0, 0]);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_WANTNUKEWARNING
            | FOF_NOERRORUI
            | FOF_SILENT) as u16,
        ..Default::default()
    };
    // SAFETY: `from` is doubly NUL-terminated and outlives the call.
    let code = unsafe { SHFileOperationW(&mut operation) };
    if operation.fAnyOperationsAborted != 0 {
        Err(RecycleError::Declined)
    } else if code != 0 {
        Err(RecycleError::Failed(code))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn recycle(_: &Path) -> Result<(), RecycleError> {
    Err(RecycleError::NoRecycleBin)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn protects_windows_but_not_user_files() {
        let p = Protection {
            trees: vec![r"C:\Windows".into()],
            folders: vec![
                r"C:\Program Files".into(),
                r"C:\Users\me".into(),
                r"C:\Users\me\AppData\Local".into(),
            ],
        };
        for path in [
            r"C:\",
            r"D:\",
            "relative",
            r"c:\windows",
            r"C:\WINDOWS\System32\x.dll",
            r"C:\Program Files",
            r"C:\Users",
            r"C:\Users\ME",
            r"C:\Users\me\AppData",
            r"C:\Users\me\NTUSER.DAT.LOG1",
            r"C:\hiberfil.sys",
            r"D:\$RECYCLE.BIN\x",
            r"D:\System Volume Information",
        ] {
            assert!(p.covers(Path::new(path)), "{path}");
        }
        for path in [
            r"C:\Users\me\Downloads\big.iso",
            r"C:\Users\me\AppData\Local\Temp",
            r"C:\Program Files\Some Game",
            r"C:\WindowsOld",
            r"D:\Windows",
            r"\\server\share\file",
        ] {
            assert!(!p.covers(Path::new(path)), "{path}");
        }
    }
}
