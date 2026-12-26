use crate::text;

/// Text bar such as `████····`. Anything above zero shows at least one block.
pub fn bar(part: u64, whole: u64, width: usize) -> String {
    let share = (text::percent(part, whole) / 100.0).clamp(0.0, 1.0);
    let mut filled = (share * width as f64).round() as usize;
    if part > 0 && whole > 0 {
        filled = filled.max(1);
    }
    let filled = filled.min(width);
    "█".repeat(filled) + &"·".repeat(width - filled)
}

pub fn percent(part: u64, whole: u64) -> String {
    format!("{:.1}%", text::percent(part, whole))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_lengths() {
        assert_eq!(bar(1, 2, 4), "██··");
        assert_eq!(bar(1, 1_000_000, 4), "█···");
        assert_eq!(bar(0, 5, 4), "····");
        assert_eq!(bar(5, 0, 2), "··");
        assert_eq!(bar(9, 3, 2), "██");
        assert_eq!(bar(1, 2, 0), "");
    }
}
