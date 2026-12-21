//! Actions on the App that don't belong to a bigger feature module: transfers,
//! delete/rename/create, shortcuts (bookmarks), filter, sort, destination
//! picker, opening the viewer/diff/archive/attributes/hash, recursive
//! find/grep, jump-to-path, the manual, config reload, and the worker-backed
//! op job (progress, elevation retry, external-change polling). Split out of
//! lib.rs as an `impl App` block.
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

/// 通常ファイルでないものを読もうとしたときのメッセージである。
///
/// **「ありません」と言ってはいけない。** 名前付きパイプも `/dev/zero` も
/// 実在していて、読むと返らないだけである（所見 S5・S6）。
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

/// クリップボードが使えなかったときのメッセージである。3か所から呼ぶ。
///
/// **同じ失敗を同じ言葉で言うため**に1つにした。各所にコピーすると、片方だけ
/// 直して言葉が割れる。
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

/// 配色を覚えた／覚えられなかった、の一行である。**経路は1つにまとめる。** `:theme` と
/// ギャラリーの2か所で同じことを言うので、片方だけ直すと食い違う。
///
/// **「保存しました」と言い切れるのは、書けたときだけである。** 書けなかったのに
/// 書けたと言うのがいちばん高くつく（「選んでも次の起動で戻る」が
/// 起きたときに、書けていないのか読めていないのかが分からない）。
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

    // ------- Looking inside things -------

    // ------- AI -------

    // ------- Theme gallery (#8) -------

}

/// Build the per-file command lines for `:each`. `{}` in `template` expands to
/// each path double-quoted; with no `{}` the quoted path is appended. Paths
/// containing a double quote can't be quoted safely and are skipped — the
/// second element counts them.
pub(crate) fn each_lines(template: &str, paths: &[PathBuf]) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut skipped = 0usize;
    for p in paths {
        let s = p.display().to_string();
        // The line goes straight into the live shell, and a double quote is not
        // the only thing that survives being inside one. A POSIX shell still
        // expands `$` and a backtick between double quotes, so a file called
        // `$(id).txt` *ran* `id`; PowerShell treats both the same way. A
        // newline would end the command and start another.
        //
        // Not the backslash, though the same list would suggest it: on Windows
        // it is the path separator, and rejecting it would skip every path
        // there. With `$`, the backtick, the quote and the newline gone it can
        // only escape itself or a literal — mangling at worst, never a second
        // command.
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
