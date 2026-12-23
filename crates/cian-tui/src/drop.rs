//! 端末のウィンドウに落とされたファイルを受け取る。端末は落とされたファイルのパスを貼り付けとして送るため、貼り付けの字から見分ける。
//! 端末ごとに違う書き方（`\` でエスケープした空白・引用符・`file://` の URI・1行に1つ）をすべて読む。

use std::path::PathBuf;

/// 貼り付けの字が指す実在のファイルを返す。ファイルのドロップではない場合は空を返す。
/// 1つでも実在しない項目があれば空を返す。ファイル名を含む文章を、ファイルの移動と取り違えないためである。
pub(crate) fn dropped_paths(text: &str) -> Vec<PathBuf> {
    read_dropped(text, ESCAPES_HERE, |p| p.symlink_metadata().is_ok())
}

/// `\` が次の字をエスケープする OS かを表す。Windows では `\` がパスの区切りのため、エスケープとして読むとパスが壊れる。
/// 定数にして引数で渡すのは、どちらの OS の読み方も1つの OS の上で試験するためである。
const ESCAPES_HERE: bool = !cfg!(windows);

/// 貼り付けの字をパスの一覧として読む。`\` の扱いと、実在するかの判定は呼び出し側が渡す。
pub(crate) fn read_dropped(
    text: &str,
    escapes: bool,
    exists: impl Fn(&PathBuf) -> bool,
) -> Vec<PathBuf> {
    let exists_all = |paths: &[PathBuf]| !paths.is_empty() && paths.iter().all(&exists);
    // 1行を1つのパスとして読む。名前に入った空白が残る。
    let whole = || -> Vec<PathBuf> {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| PathBuf::from(unescape(l.trim_matches(['"', '\''].as_slice()), escapes)))
            .collect()
    };
    // 空白で区切って読む。名前の中の空白をエスケープする端末は、複数のファイルを1行に並べて送るためである。
    let split = || -> Vec<PathBuf> {
        split_items(text, escapes).iter().map(|s| PathBuf::from(unescape(s, escapes))).collect()
    };

    // `\` でエスケープする OS では、エスケープの無い空白は区切りのため、空白で区切る読み方を先に試す。
    // Windows では空白が名前の一部のため、行ごとの読み方を先に試す。先に空白で区切ると `My Documents` が2つに割れる。
    let (first, second): (Vec<PathBuf>, Vec<PathBuf>) =
        if escapes { (split(), whole()) } else { (whole(), split()) };
    if exists_all(&first) {
        return first;
    }
    if exists_all(&second) {
        return second;
    }
    Vec::new()
}

/// 貼り付けの字を項目に分ける。行で分け、行の中は、エスケープも引用もしていない空白で分ける。
fn split_items(text: &str, escapes: bool) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut cur = String::new();
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for ch in line.chars() {
            if escaped {
                cur.push('\\');
                cur.push(ch);
                escaped = false;
                continue;
            }
            match ch {
                '\\' if escapes && quote.is_none() => escaped = true,
                '"' | '\'' if quote.is_none() => quote = Some(ch),
                c if Some(c) == quote => quote = None,
                c if c.is_whitespace() && quote.is_none() => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
        // 行末の `\` は後に続く字が無いため、`\` の字そのものとして残す。
        if escaped {
            cur.push('\\');
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// 1つの項目を普通のパスに直す。`file://` は外して `%XX` を復号し、シェルの書き方で足された `\` は取り除く。
fn unescape(item: &str, escapes: bool) -> String {
    if let Some(rest) = item.strip_prefix("file://") {
        // `file:///path` では3つ目の `/` からがパスである。ホスト名が付いている場合は、cian が開けないため取り除く。
        let path = rest.find('/').map(|i| &rest[i..]).unwrap_or(rest);
        return percent_decode(path);
    }
    let mut out = String::with_capacity(item.len());
    let mut chars = item.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            // `\` は次の字をエスケープする。Windows ではパスの区切りのため、`\` も字として残す。
            match chars.next() {
                Some(n) if escapes => out.push(n),
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `file://` の URI の `%XX` を復号する。形の崩れた `%` は、名前に入った `%` を残すため、元の字のまま返す。
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl crate::App {
    /// 貼り付けの字がファイルのドロップなら受け取り、true を返す。false の場合、呼び出し側は普通の貼り付けとして扱う。
    /// 受け取ったファイルは、確認のダイアログを出してから、フォーカスのあるペインへ移動する。
    pub(crate) fn accept_drop(&mut self, text: &str) -> bool {
        // 入力欄や別の画面が開いている間は受け取らない。利用者が入力欄にパスを貼り付ける操作だからである。
        if !matches!(self.popup, crate::Popup::None) || self.mode != crate::Mode::Normal {
            return false;
        }
        // シェルパネルでは受け取らない。落としたファイルのパスを、コマンドの行に入れる操作だからである。
        if self.focused == crate::FocusedPane::Shell {
            return false;
        }
        // リモート・書庫の中・再帰表示の一覧は、移動先になるフォルダが無いため受け取らない。
        let Some(pane) = self.active_pane() else { return false };
        if pane.is_remote() || pane.archive_view().is_some() || pane.is_flat() {
            return false;
        }
        let dest = pane.cwd.clone();
        let paths = dropped_paths(text);
        if paths.is_empty() {
            return false;
        }
        // 落としたファイルが全部、表示中のフォルダにある場合は移動するものが無い。確認のダイアログを出さず、状態行で伝える。
        let already_here = paths.iter().all(|p| p.parent() == Some(dest.as_path()));
        if already_here {
            self.message = Some(crate::tr(
                self.lang,
                "those files are already here",
                "そのファイルは既にここにあります",
            )
            .into());
            return true;
        }
        self.popup = crate::transfer_popup(crate::PendingOp::Move, paths, dest);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 端末ごとの書き方のどれからも、同じ実在のファイルを読み取れることを確かめる。失敗すると、落としても移動が始まらない。
    #[test]
    fn every_terminals_drop_format_finds_the_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("My File.txt");
        std::fs::write(&f, b"x").unwrap();
        let raw = f.display().to_string();

        let backslashed = raw.replace(' ', "\\ "); // iTerm2 / Terminal.app
        let quoted = format!("\"{}\"", raw); // Windows Terminal
        let uri = format!("file://{}", raw.replace(' ', "%20")); // GNOME / KDE

        for form in [raw.clone(), quoted, uri] {
            assert_eq!(dropped_paths(&form), vec![f.clone()], "form: {form}");
        }
        // `\` で空白をエスケープする書き方は、Windows では試さない。`\` がパスの区切りになるためである。
        if !cfg!(windows) {
            assert_eq!(dropped_paths(&backslashed), vec![f.clone()]);
        }
    }

    /// 複数のファイルを、1行に並べた形でも1行に1つの形でも読めることを確かめる。
    #[test]
    fn several_files_arrive_together() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.txt"), d.path().join("b b.txt"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let esc = |p: &PathBuf| {
            if cfg!(windows) {
                format!("\"{}\"", p.display())
            } else {
                p.display().to_string().replace(' ', "\\ ")
            }
        };
        let one_line = format!("{} {}", esc(&a), esc(&b));
        assert_eq!(dropped_paths(&one_line), vec![a.clone(), b.clone()]);
        let per_line = format!("{}\n{}\n", esc(&a), esc(&b));
        assert_eq!(dropped_paths(&per_line), vec![a.clone(), b.clone()]);
    }

    /// 普通の文章をファイルのドロップと取り違えないことを確かめる。実在するファイルの名前が1つ混ざった文章も試す。
    #[test]
    fn prose_is_not_a_drop() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("real.txt");
        std::fs::write(&f, b"x").unwrap();

        assert!(dropped_paths("").is_empty());
        assert!(dropped_paths("just some words").is_empty());
        assert!(dropped_paths("SELECT * FROM t WHERE x = 1;").is_empty());
        assert!(
            dropped_paths(&format!("look at {} please", f.display())).is_empty(),
            "one real path among words is prose, not a drop"
        );
        assert!(
            dropped_paths(&format!("{}\n{}", f.display(), d.path().join("gone.txt").display()))
                .is_empty(),
            "all items must exist, or it is not a drop"
        );
    }
}
