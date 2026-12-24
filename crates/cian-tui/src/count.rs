//! `:count` の処理。対象の下のファイル数・行数・ステップ数を別スレッドで数え、内訳を通知のパネルに出す。
//! どの行をステップと数えるかは `count.lua` で設定する（[`cian_core::count`] を参照）。

use std::path::PathBuf;

use crate::{pad_to, tr, App, Popup};

/// `count.lua` を読む。exe の隣の設定を優先し、ファイルが無いか読めない場合は組み込みの既定値を使う。
pub(crate) fn load_count_opts() -> cian_core::count::Options {
    cian_lua::config_read_path("count.lua")
        .filter(|p| p.exists())
        .and_then(|p| cian_lua::count::load(&p).ok())
        .unwrap_or_default()
}

impl App {
    /// `:count` の集計を始める。大きなフォルダでも画面が止まらないよう、別スレッドで数える。
    pub(crate) fn start_count(&mut self) {
        if self.count_job.is_some() {
            self.message = Some(tr(self.lang, "already counting…", "カウント中です…").into());
            return;
        }
        let targets = self.count_targets();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing to count", "カウント対象がありません").into());
            return;
        }
        let opts = self.count_opts.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(cian_core::count::count(&targets, &opts));
        });
        self.count_job = Some(rx);
        self.message = Some(tr(self.lang, "counting…", "カウント中…").into());
    }

    /// 集計の対象を返す。マークした項目を返し、マークが無ければカーソルの項目を返す（`..` は含めない）。
    /// 対象がフォルダの場合は、配下も再帰的に数える。
    fn count_targets(&self) -> Vec<PathBuf> {
        self.target_paths()
    }

    /// 終わった集計の結果を通知のパネルに出す。結果か失敗を受け取り、描き直しが要る場合に true を返す。
    pub(crate) fn poll_count(&mut self) -> bool {
        let Some(rx) = &self.count_job else { return false };
        match rx.try_recv() {
            Ok(report) => {
                self.count_job = None;
                let lines = self.format_count(&report);
                self.open_popup(Popup::Notice { lines });
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.count_job = None;
                self.message = Some(tr(self.lang, "count failed", "カウントに失敗しました").into());
                true
            }
        }
    }

    fn format_count(&self, r: &cian_core::count::Report) -> Vec<String> {
        let o = &self.count_opts;
        let lang = self.lang;
        let mut lines = Vec::new();
        lines.push(tr(lang, "file / step count", "ファイル／ステップ数").to_string());

        // 今の設定で何をステップと数えたかを、結果の先頭に書く。
        let rule = match (o.count_blank, o.count_comments) {
            (false, false) => tr(lang, "steps = code lines (blank & comment excluded)", "ステップ = コード行（空行・コメント除外）"),
            (true, false) => tr(lang, "steps = code + blank lines", "ステップ = コード + 空行"),
            (false, true) => tr(lang, "steps = code + comment lines", "ステップ = コード + コメント行"),
            (true, true) => tr(lang, "steps = all physical lines", "ステップ = 全物理行"),
        };
        lines.push(rule.to_string());
        if !o.extensions.is_empty() {
            lines.push(format!("{}: {}", tr(lang, "extensions", "対象拡張子"), o.extensions.join(", ")));
        }
        lines.push(String::new());

        let t = &r.total;
        lines.push(format!("  {}{:>10}", pad_to(tr(lang, "files", "ファイル"), 9), group(t.files)));
        lines.push(format!("  {}{:>10}", pad_to(tr(lang, "lines", "行"), 9), group(t.total)));
        lines.push(format!("  {}{:>10}", pad_to(tr(lang, "blank", "空行"), 9), group(t.blank)));
        lines.push(format!("  {}{:>10}", pad_to(tr(lang, "comment", "コメント"), 9), group(t.comment)));
        lines.push(format!("  {}{:>10}", pad_to(tr(lang, "STEPS", "ステップ"), 9), group(t.steps(o))));

        if !r.by_ext.is_empty() {
            lines.push(String::new());
            lines.push(tr(lang, "by extension:", "拡張子別:").to_string());
            for (ext, c) in r.by_ext.iter().take(20) {
                let name = if ext.is_empty() { tr(lang, "(none)", "（なし）") } else { ext.as_str() };
                lines.push(format!(
                    "  {}{:>6} {}{:>9} {}",
                    pad_to(name, 10),
                    group(c.files),
                    tr(lang, "files", "件"),
                    group(c.steps(o)),
                    tr(lang, "steps", "step"),
                ));
            }
            if r.by_ext.len() > 20 {
                lines.push(crate::theme::trf!(lang, "  … +{} more", "  … 他 {} 種類", r.by_ext.len() - 20));
            }
        }
        if r.truncated {
            lines.push(String::new());
            lines.push(tr(lang, "(stopped at the file cap)", "（ファイル数上限で打ち切り）").to_string());
        }
        lines
    }
}

/// 数字を3桁ごとにカンマで区切る（1234567 は "1,234,567" になる）。
fn group(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    let bytes = s.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_thousands() {
        assert_eq!(group(0), "0");
        assert_eq!(group(42), "42");
        assert_eq!(group(1234), "1,234");
        assert_eq!(group(1234567), "1,234,567");
    }
}
