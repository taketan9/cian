//! 大きな機能のモジュールに属さない App の操作をまとめる。転送・削除・並べ替え・検索・設定の再読込などである。
//! 別スレッドで動く処理の進み具合・権限を上げた再実行・外部の変更の検出は `jobs` に置く。
use super::*;

mod files;
mod reports;
mod shortcuts;
mod shellrun;
mod opening;
mod diffs;
mod attrs;
mod search;
mod config;
mod jobs;
mod textinput;

/// 通常ファイルでないものを読もうとしたときのメッセージを作る。種類ごとに理由を分けて書く。
/// 名前付きパイプや `/dev/zero` は実在するため、「ありません」と表示すると原因を取り違える。
pub(crate) fn special_reason(lang: Lang, path: &Path, what: cian_core::attrs::Special) -> String {
    use cian_core::attrs::Special;
    let ja = lang == Lang::Ja;
    let what = match (what, ja) {
        (Special::Missing, true) => "がありません",
        (Special::Missing, false) => "is not there",
        (Special::Directory, true) => "はディレクトリです",
        (Special::Directory, false) => "is a directory",
        (Special::Fifo, true) => "は名前付きパイプです。読むと書く側が現れるまで返りません",
        (Special::Fifo, false) => "is a named pipe. reading waits for a writer",
        (Special::Device, true) => "はデバイスです。読み終わりがありません",
        (Special::Device, false) => "is a device. the read never ends",
        (Special::Socket, true) => "はソケットです",
        (Special::Socket, false) => "is a socket",
        (Special::Other, true) => "は通常ファイルではありません",
        (Special::Other, false) => "is not an ordinary file",
    };
    format!("{} {}", path.display(), what)
}

/// クリップボードを使えなかったときのメッセージを作る。3か所から呼ぶ。
/// 呼び出し元ごとに書くと、同じ失敗の文言が場所によって食い違うためである。
fn clipboard_failed(lang: Lang, why: &str) -> String {
    if lang == Lang::Ja {
        format!("クリップボードを操作できません: {why}")
    } else {
        format!("clipboard error: {why}")
    }
}

/// ショートカットを開けなかったときのメッセージである。
fn shortcut_failed(lang: Lang, why: &str) -> String {
    if lang == Lang::Ja {
        format!("ショートカットを開けません: {why}")
    } else {
        format!("shortcut failed: {why}")
    }
}

/// コピーできなかったときのメッセージである。
fn copy_failed(lang: Lang, why: &str) -> String {
    if lang == Lang::Ja {
        format!("コピーできません: {why}")
    } else {
        format!("copy failed: {why}")
    }
}

/// 配色の保存の結果を1行で作る。`:theme` とギャラリーの両方が使い、文言の食い違いを防ぐ。
/// 保存できなかった場合は理由を出す。出さないと、次の起動で配色が戻る原因を区別できない。
fn theme_said(lang: Lang, name: &str, why: Option<String>) -> String {
    match why {
        None if lang == Lang::Ja => format!("配色: {name}（覚えました）"),
        None => format!("theme: {name} (saved)"),
        Some(e) if lang == Lang::Ja => format!("⚠ 配色 {name} を覚えられません: {e}"),
        Some(e) => format!("⚠ cannot remember theme {name}: {e}"),
    }
}

impl App {

    // ------- SSH -------

    // ------- Snippets -------

    // ------- 中身の参照 -------

    // ------- AI -------

    // ------- 配色のギャラリー -------

}

/// `:each` のコマンド行をファイルごとに作る。`{}` は引用符付きのパスに置き換え、無ければ末尾に足す。
/// 引用符で囲んでも安全にならないパスは除き、除いた件数を2つ目の値で返す。
pub(crate) fn each_lines(template: &str, paths: &[PathBuf]) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    for p in paths {
        let s = p.display().to_string();
        // 行は動作中のシェルへ渡る。二重引用符の中でも `$` と `` ` `` は展開され、改行はコマンドを区切るため除く。
        // `\` は除かない。Windows の区切り文字であり、除くと全部のパスが対象から外れるためである。
        if s.contains(['"', '$', '`', '\n', '\r']) {
            skipped += 1;
            continue;
        }
        let quoted = format!("\"{s}\"");
        lines.push(if template.contains("{}") {
            template.replace("{}", &quoted)
        } else {
            format!("{template} {quoted}")
        });
    }
    (lines, skipped)
}


#[cfg(test)]
mod each_tests {
    use super::each_lines;
    use std::path::PathBuf;

    #[test]
    fn expands_placeholder_and_appends_when_absent() {
        let paths = vec![PathBuf::from("/a/one.txt"), PathBuf::from("/a/two.txt")];
        let (lines, skipped) = each_lines("gzip {}", &paths);
        assert_eq!(skipped, 0);
        assert_eq!(lines, vec!["gzip \"/a/one.txt\"", "gzip \"/a/two.txt\""]);

        let (lines, _) = each_lines("md5sum", &paths);
        assert_eq!(lines[0], "md5sum \"/a/one.txt\"");
    }

    #[test]
    fn skips_paths_that_would_break_quoting() {
        let paths = vec![PathBuf::from("/a/ok.txt"), PathBuf::from("/a/we\"ird.txt")];
        let (lines, skipped) = each_lines("rm {}", &paths);
        assert_eq!(skipped, 1);
        assert_eq!(lines, vec!["rm \"/a/ok.txt\""]);
    }
}
