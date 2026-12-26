//! Windows path handling.
//!
//! Traversal uses verbatim (`\\?\`) paths, which have no 260 character limit
//! and can address names such as `nul` or `trailing.`. Everything shown to the
//! user or exported has the prefix removed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::errors::{Error, ErrorKind, Result};

/// Turns user input into an absolute path of an existing directory.
/// `C:` means the root of drive C, not its current directory.
pub fn resolve_root(input: &Path) -> Result<PathBuf> {
    let invalid = |reason: &str| Error::InvalidPath {
        path: input.to_path_buf(),
        reason: reason.to_string(),
    };
    let mut path = input.to_path_buf();
    if let Some(s) = input.to_str() {
        // `"D:\My Games\"` reaches us as `D:\My Games"` because of how
        // Windows programs parse backslash-quote.
        let s = s.trim().trim_matches('"');
        if s.is_empty() {
            return Err(invalid("the path is empty"));
        }
        path = PathBuf::from(s);
        let b = s.as_bytes();
        if cfg!(windows) && b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            path = PathBuf::from(format!("{}\\", s.to_ascii_uppercase()));
        }
    }
    let path = to_display(&std::path::absolute(&path).map_err(|e| invalid(&e.to_string()))?);
    match fs::metadata(to_verbatim(&path)) {
        Ok(m) if m.is_dir() => Ok(path),
        Ok(_) => Err(invalid("it is not a directory")),
        Err(e) => Err(invalid(match ErrorKind::classify(&e) {
            ErrorKind::NotFound => "it does not exist",
            ErrorKind::AccessDenied => "access is denied",
            ErrorKind::Disconnected => "the drive is not ready or not connected",
            ErrorKind::BrokenLink => "the link target cannot be reached",
            _ => return Err(invalid(&e.to_string())),
        })),
    }
}

/// Adds the `\\?\` prefix to an absolute path.
#[cfg(windows)]
pub fn to_verbatim(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::path::{Component, Prefix};

    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path.to_path_buf();
    };
    match prefix.kind() {
        Prefix::Disk(_) => {
            let mut s = OsString::from(r"\\?\");
            s.push(path);
            s.into()
        }
        Prefix::UNC(server, share) => {
            let mut s = OsString::from(r"\\?\UNC\");
            s.push(server);
            s.push("\\");
            s.push(share);
            s.push("\\");
            let mut out = PathBuf::from(s);
            out.extend(
                path.components()
                    .skip(1)
                    .filter(|c| !matches!(c, Component::RootDir)),
            );
            out
        }
        _ => path.to_path_buf(),
    }
}

/// Removes the `\\?\` prefix.
#[cfg(windows)]
pub fn to_display(path: &Path) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, Prefix};

    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return path.to_path_buf();
    };
    let (skip, start) = match prefix.kind() {
        Prefix::VerbatimDisk(_) => (r"\\?\".len(), ""),
        Prefix::VerbatimUNC(..) => (r"\\?\UNC\".len(), r"\\"),
        _ => return path.to_path_buf(),
    };
    let rest: Vec<u16> = path.as_os_str().encode_wide().skip(skip).collect();
    let mut s = OsString::from(start);
    s.push(OsString::from_wide(&rest));
    s.into()
}

#[cfg(not(windows))]
pub fn to_verbatim(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(not(windows))]
pub fn to_display(path: &Path) -> PathBuf {
    path.to_path_buf()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn verbatim_round_trip() {
        for (plain, verbatim) in [
            (r"C:\", r"\\?\C:\"),
            (r"C:\a\b", r"\\?\C:\a\b"),
            (r"\\srv\share\x", r"\\?\UNC\srv\share\x"),
        ] {
            assert_eq!(to_verbatim(Path::new(plain)), Path::new(verbatim));
            assert_eq!(to_display(Path::new(verbatim)), Path::new(plain));
            assert_eq!(to_verbatim(Path::new(verbatim)), Path::new(verbatim));
        }
    }

    #[test]
    fn bare_drive_is_the_drive_root() {
        let drive = std::env::var("SystemDrive").unwrap();
        let root = resolve_root(Path::new(&drive.to_lowercase())).unwrap();
        assert_eq!(root.as_os_str().to_str().unwrap(), format!("{drive}\\"));
    }

    #[test]
    fn accepts_stray_quote_and_forward_slashes() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("my games");
        fs::create_dir(&sub).unwrap();
        let text = sub.to_str().unwrap();
        assert_eq!(resolve_root(Path::new(&format!("{text}\""))).unwrap(), sub);
        assert_eq!(
            resolve_root(Path::new(&text.replace('\\', "/"))).unwrap(),
            sub
        );
    }

    #[test]
    fn rejects_unusable_roots() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, "x").unwrap();
        for bad in [
            file,
            dir.path().join("missing"),
            PathBuf::from("  "),
            PathBuf::from(r"C:\a|b"),
        ] {
            assert!(
                matches!(resolve_root(&bad), Err(Error::InvalidPath { .. })),
                "{bad:?}"
            );
        }
    }
}
