//! パスが置かれたファイルシステムの空き容量を、OS に問い合わせる（`fs4` を使う）。
//! 利用者がコピーや展開の前に、入りきるかを一目で判断できるよう、現在のマウントの空きを常に表示するためである。

use std::path::Path;

/// `path` を含むファイルシステムの空きと全体の大きさ（バイト）を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    /// 現在の利用者が使えるバイト数である。root 用の予約分は OS が差し引いてある。
    pub free: u64,
    /// ファイルシステム全体の大きさ（バイト）である。
    pub total: u64,
}

impl Usage {
    /// 使用中のバイト数（全体から空きを引いた数）を返す。0 未満にはしない。
    /// 一般の利用者には、空きを全体より大きく報告するファイルシステムがあるためである。
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// 使用率を `0.0..=1.0` で返す。全体の大きさが不明か 0 の場合は 0 を返す。
    pub fn used_fraction(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            (self.used() as f64 / self.total as f64).clamp(0.0, 1.0)
        }
    }
}

/// `path` が置かれたファイルシステムを問い合わせる。OS の呼び出しが失敗した場合は `None` を返す。
/// 失敗するのは、パスが無い場合・権限が無い場合・対象が問い合わせに応じない場合である。
pub fn usage(path: &Path) -> Option<Usage> {
    let free = fs4::available_space(path).ok()?;
    let total = fs4::total_space(path).ok()?;
    Some(Usage { free, total })
}

/// バイト数を短い表記（`12.3G`・`948M`・`4.0K`・`512B`）に変える。単位は 1024 倍ごとに上がる。
/// キロバイト以上は小数1桁で表示し、末尾の `.0` は削る。
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{}{}", bytes, UNITS[0])
    } else {
        let s = format!("{:.1}", v);
        let s = s.strip_suffix(".0").unwrap_or(&s).to_string();
        format!("{}{}", s, UNITS[u])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_size_scales_and_trims() {
        assert_eq!(human_size(0), "0B");
        assert_eq!(human_size(512), "512B");
        assert_eq!(human_size(1024), "1K");
        assert_eq!(human_size(1536), "1.5K");
        assert_eq!(human_size(4 * 1024), "4K");
        assert_eq!(human_size(12_800_000_000), "11.9G");
    }

    #[test]
    fn usage_of_the_current_dir_is_sane() {
        // 試験を実行するファイルシステムは空き容量の問い合わせに応答し、空きは全体以下である。
        let u = usage(Path::new(".")).expect("current dir is queryable");
        assert!(u.total > 0);
        assert!(u.free <= u.total);
        assert!((0.0..=1.0).contains(&u.used_fraction()));
    }
}
