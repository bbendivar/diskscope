//! Groups file extensions into kinds people know.

use crate::models::ExtensionStat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Video,
    Programs,
    Images,
    Archives,
    Audio,
    Documents,
    GameData,
    /// Disk images, databases and AI models.
    LargeData,
    Other,
}

impl Category {
    pub const ALL: [Self; 9] = [
        Self::Video,
        Self::Programs,
        Self::Images,
        Self::Archives,
        Self::Audio,
        Self::Documents,
        Self::GameData,
        Self::LargeData,
        Self::Other,
    ];

    /// `extension` is lower-case with its leading dot.
    pub fn of(extension: &str) -> Self {
        match extension.trim_start_matches('.') {
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "flv"
            | "bk2" | "bik" => Self::Video,
            "exe" | "dll" | "sys" | "msi" | "msix" | "appx" | "so" | "lib" | "pdb" | "jar"
            | "apk" | "rlib" | "node" | "ocx" | "cab" | "msu" => Self::Programs,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "psd"
            | "raw" | "cr2" | "nef" | "arw" | "dng" | "svg" | "ico" | "blend" => Self::Images,
            "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "bz2" | "zst" | "tgz" => Self::Archives,
            "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" | "opus" | "bnk" | "wem" => {
                Self::Audio
            }
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt"
            | "epub" | "csv" | "md" => Self::Documents,
            "pak" | "ucas" | "utoc" | "vpk" | "rpf" | "assets" | "ress" | "bundle" | "uasset"
            | "ba2" | "bsa" | "wad" | "forge" | "big" | "pck" => Self::GameData,
            "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "db" | "sqlite" | "mdf"
            | "safetensors" | "gguf" | "ckpt" | "pt" | "pth" | "onnx" => Self::LargeData,
            _ => Self::Other,
        }
    }
}

/// (category, bytes, files) for all categories that occur: largest first,
/// with `Other` always last.
pub fn summarize(extensions: &[ExtensionStat]) -> Vec<(Category, u64, u64)> {
    let mut out: Vec<_> = Category::ALL.map(|c| (c, 0, 0)).into();
    for e in extensions {
        let category = Category::of(&e.extension);
        if let Some(slot) = out.iter_mut().find(|s| s.0 == category) {
            slot.1 += e.bytes;
            slot.2 += e.files;
        }
    }
    out.retain(|s| s.1 > 0);
    out.sort_by_key(|s| (s.0 == Category::Other, std::cmp::Reverse(s.1)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_by_category() {
        let list = [
            (".xyz", 100),
            (".mp4", 5),
            (".zip", 9),
            (".mkv", 6),
            ("(none)", 1),
        ]
        .map(|(x, bytes)| ExtensionStat {
            extension: x.into(),
            files: 1,
            bytes,
        });
        assert_eq!(
            summarize(&list),
            [
                (Category::Video, 11, 2),
                (Category::Archives, 9, 1),
                (Category::Other, 101, 2)
            ]
        );
    }
}
