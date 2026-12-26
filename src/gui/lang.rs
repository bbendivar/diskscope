//! Turkish and English interface text and number formats.

use std::time::Duration;

use crate::analyzer::categories::Category;
use crate::analyzer::duplicates::Phase;
use crate::analyzer::extensions;
use crate::errors::ErrorKind;
use crate::filesystem::recycle::RecycleError;
use crate::models::Status;
use crate::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Tr,
}

impl Lang {
    /// Follows the display language of Windows.
    #[cfg(windows)]
    pub fn system() -> Self {
        // SAFETY: takes no arguments and only returns a number.
        let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        // The low 10 bits are the primary language; 0x1F is Turkish.
        if id & 0x3FF == 0x1F {
            Self::Tr
        } else {
            Self::En
        }
    }

    #[cfg(not(windows))]
    pub fn system() -> Self {
        Self::En
    }

    pub fn t(self, en: &'static str, tr: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Tr => tr,
        }
    }

    pub fn bytes(self, n: u64) -> String {
        let s = text::bytes(n);
        match self {
            Self::En => s,
            Self::Tr => s.replace('.', ","),
        }
    }

    pub fn count(self, n: u64) -> String {
        let s = text::count(n);
        match self {
            Self::En => s,
            Self::Tr => s.replace(',', "."),
        }
    }

    pub fn percent(self, part: u64, whole: u64) -> String {
        let p = text::percent(part, whole);
        match self {
            _ if part > 0 && p < 0.1 => self.t("<0.1%", "<%0,1").into(),
            Self::En => format!("{p:.1}%"),
            Self::Tr => format!("%{p:.1}").replace('.', ","),
        }
    }

    pub fn duration(self, d: Duration) -> String {
        let s = text::duration(d);
        if self == Self::En {
            return s;
        }
        s.chars()
            .map(|c| match c {
                '.' => ",".to_string(),
                'h' => " sa".into(),
                'm' => " dk".into(),
                's' => " sn".into(),
                c => c.into(),
            })
            .collect()
    }

    pub fn status(self, s: Status) -> &'static str {
        match s {
            Status::Completed => self.t("Completed", "Tamamlandı"),
            Status::Cancelled => self.t("Cancelled, partial results", "İptal edildi, eksik sonuç"),
            Status::Disconnected => self.t(
                "Drive disconnected, partial results",
                "Sürücü bağlantısı koptu, eksik sonuç",
            ),
        }
    }

    pub fn phase(self, p: Phase) -> &'static str {
        match p {
            Phase::Sizing => self.t("Comparing sizes", "Boyutlar karşılaştırılıyor"),
            Phase::Collecting => self.t("Collecting candidates", "Adaylar toplanıyor"),
            Phase::Hashing => self.t("Comparing content", "İçerik karşılaştırılıyor"),
        }
    }

    pub fn error_kind(self, k: ErrorKind) -> &'static str {
        let tr = match k {
            ErrorKind::AccessDenied => "Erişim engellendi",
            ErrorKind::NotFound => "Bulunamadı (tarama sırasında silinmiş)",
            ErrorKind::Locked => "Başka bir program kullanıyor",
            ErrorKind::BrokenLink => "Bozuk bağlantı",
            ErrorKind::InvalidPath => "Geçersiz yol",
            ErrorKind::Disconnected => "Sürücü bağlantısı koptu",
            ErrorKind::Changed => "Okunurken değişti",
            ErrorKind::Other => "Diğer dosya sistemi hatası",
        };
        self.t(k.label(), tr)
    }

    pub fn recycle_error(self, e: &RecycleError) -> String {
        match e {
            RecycleError::Protected => self.t(
                "Windows needs this item, so DiskScope does not remove it.",
                "Bu öğe Windows için gerekli, DiskScope bunu silmez.",
            ),
            RecycleError::NoRecycleBin => self.t(
                "This drive has no Recycle Bin. Nothing was removed.",
                "Bu sürücüde Geri Dönüşüm Kutusu yok. Hiçbir şey silinmedi.",
            ),
            RecycleError::PathTooLong => self.t(
                "The path is too long for the Recycle Bin. Nothing was removed.",
                "Yol, Geri Dönüşüm Kutusu için çok uzun. Hiçbir şey silinmedi.",
            ),
            RecycleError::NotFound => self.t(
                "The item is no longer there. Scan again to update.",
                "Öğe artık yerinde değil. Güncellemek için yeniden tara.",
            ),
            RecycleError::Declined => self.t("Nothing was removed.", "Silme yapılmadı."),
            RecycleError::Failed(code) => {
                let text = self.t(
                    "Windows could not move it. A program may be using it. Code",
                    "Windows taşıyamadı. Bir program kullanıyor olabilir. Kod",
                );
                return format!("{text}: {code}");
            }
        }
        .into()
    }

    pub fn category(self, c: Category) -> &'static str {
        match c {
            Category::Video => self.t("Video", "Video"),
            Category::Programs => self.t("Programs", "Programlar"),
            Category::Images => self.t("Images", "Resimler"),
            Category::Archives => self.t("Archives", "Arşivler"),
            Category::Audio => self.t("Audio", "Ses"),
            Category::Documents => self.t("Documents", "Belgeler"),
            Category::GameData => self.t("Game data", "Oyun verileri"),
            Category::LargeData => self.t(
                "Disk images, databases, AI models",
                "Disk kalıpları, veritabanları, yapay zekâ modelleri",
            ),
            Category::Other => self.t("Other", "Diğer"),
        }
    }

    pub fn extension(self, name: &str) -> String {
        match name {
            extensions::NONE => self.t("No extension", "Uzantısız").into(),
            extensions::UNKNOWN => self.t("Unknown", "Bilinmeyen").into(),
            other => text::sanitize(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_by_language() {
        assert_eq!(Lang::Tr.bytes(1536), "1,5 KB");
        assert_eq!(Lang::Tr.count(1_234_567), "1.234.567");
        assert_eq!(Lang::Tr.percent(1, 8), "%12,5");
        assert_eq!(Lang::En.percent(1, 8), "12.5%");
        assert_eq!(Lang::En.percent(1, 1_000_000), "<0.1%");
        assert_eq!(Lang::Tr.percent(0, 5), "%0,0");
        assert_eq!(Lang::Tr.duration(Duration::from_millis(4300)), "4,3 sn");
        assert_eq!(Lang::Tr.duration(Duration::from_secs(62)), "1 dk 02 sn");
        assert_eq!(
            Lang::Tr.duration(Duration::from_secs(3723)),
            "1 sa 02 dk 03 sn"
        );
    }
}
