//! 設定画面の保存で、`init.lua` の設定画面が触る行だけを書き換える。ファイル全体は組み直さない。
//! 組み直すと、利用者が書いた説明・`if`・並び順・設定画面の知らない項目が失われるためである。

use crate::config_read_path;

/// `cian.set_option("name", …)` の行を探すときの、1行ぶんの見立てである。
#[derive(Debug, PartialEq)]
struct Seen {
    /// 何行目か（0 始まり）。
    at: usize,
    /// 行頭が `--` で殺されているか。
    off: bool,
    /// `cian.set_option(` の前にある空白（インデントを保つ）。
    indent: String,
    /// 値の後ろに続くもの（`)` と、行末の注釈）。
    tail: String,
}

/// 1行が `cian.set_option("name", …)` なら、行の見立てを返す。Lua の構文解析はしない。
/// 変数や `for` を使う書き方は見つけず、末尾に新しい行を足すため、利用者の行は変わらない。
fn look(line: &str, at: usize, name: &str) -> Option<Seen> {
    let indent_len = line.len() - line.trim_start().len();
    let indent = line[..indent_len].to_string();
    let rest = &line[indent_len..];
    let (off, rest) = match rest.strip_prefix("--") {
        Some(r) => (true, r.trim_start()),
        None => (false, rest),
    };
    let head = format!("cian.set_option(\"{name}\"");
    if !rest.starts_with(&head) {
        return None;
    }
    // 値の終わりは、釣り合った閉じ括弧。文字列の中の `)` は数えない。
    let after = &rest[head.len()..];
    let comma = after.find(',')?;
    let mut depth = 1i32;
    let bytes: Vec<char> = after.chars().collect();
    let mut i = comma;
    let mut end = None;
    while i < bytes.len() {
        match bytes[i] {
            '"' | '\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    if bytes[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '(' | '{' => depth += 1,
            ')' | '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let end = end?;
    Some(Seen { at, off, indent, tail: bytes[end..].iter().collect() })
}

/// 設定画面が末尾に足した行の見出しを返す。見出しは、どこから来た行かを利用者に示すためにある。
pub const ADDED_HEAD: &str = "-- ここから下は設定画面が書きます（手で直しても構いません）";

/// ファイルを行に分け、書き戻すときの改行（`\r\n` か `\n`）と一緒に返す。
/// 改行を別の関数で決めると、片方だけ直したときに `\r\n` のファイルが `\n` で書き戻されるためである。
pub(crate) fn split_lines(text: &str) -> (&'static str, Vec<String>) {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    (nl, text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect())
}

/// `text` の `cian.set_option("name", …)` を `value` にする。`value` が `None` なら行をコメントに戻す。
/// `value` は Lua の字面で受け取る。型を推し量ると、文字列の `"true"` が真偽値になるためである。
pub fn set_option_in(text: &str, name: &str, value: Option<&str>) -> String {
    let (nl, mut lines) = split_lines(text);
    // 末尾の改行で割れた空行は、書き戻すときに復元する。
    let trailing = lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing {
        lines.pop();
    }

    let seen: Vec<Seen> =
        lines.iter().enumerate().filter_map(|(i, l)| look(l, i, name)).collect();
    let live = seen.iter().rev().find(|s| !s.off);

    let write = |s: &Seen, v: &str| {
        format!("{}cian.set_option(\"{}\", {}{}", s.indent, name, v, s.tail)
    };

    match (value, live) {
        // ① 有効な行がある → 値だけ差し替える
        (Some(v), Some(s)) => lines[s.at] = write(s, v),
        // ② コメントアウトされた同名の行を、有効にして使う
        (Some(v), None) => match seen.first() {
            Some(s) => lines[s.at] = write(s, v),
            // ③ どこにも無い → 末尾のセクションへ
            None => {
                if !lines.iter().any(|l| l.trim() == ADDED_HEAD) {
                    if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                        lines.push(String::new());
                    }
                    lines.push(ADDED_HEAD.to_string());
                }
                lines.push(format!("cian.set_option(\"{name}\", {v})"));
            }
        },
        // ④ 消す場合はコメントに戻す。行は削らない
        (None, Some(s)) => lines[s.at] = format!("{}-- {}", s.indent, lines[s.at].trim_start()),
        (None, None) => {}
    }

    let mut out = lines.join(nl);
    if trailing {
        out.push_str(nl);
    }
    out
}

/// `init.lua` に実際に書いてある値を、Lua の字面のまま返す。無ければ `None` を返す。
/// 設定画面は「設定済み」の数を `get_option_in` で数える。読み込んだ後の値には、計算で埋めた既定が混じるためである。
pub fn get_option_in(text: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let seen: Vec<Seen> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| look(l, i, name))
        .filter(|s| !s.off)
        .collect();
    let last = seen.last()?;
    let line = lines[last.at];
    let head = line.find(&format!("\"{name}\""))? + name.len() + 2;
    let rest = &line[head..];
    let comma = rest.find(',')? + 1;
    let value = &rest[comma..rest.len() - last.tail.len()];
    Some(value.trim().to_string())
}

/// ブロックの中に実際に書いてある値を返す。無ければ `None` を返す。
pub fn get_field_in(text: &str, call: &str, key: &str) -> Option<String> {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let (from, to) = live_block(&lines, call)?;
    if from == to {
        let open = lines[from].find('{')?;
        let close = lines[from].rfind('}')?;
        return lines[from][open + 1..close].split(',').find_map(|p| {
            let p = p.trim();
            p.strip_prefix(key)?.trim_start().strip_prefix('=').map(|v| v.trim().to_string())
        });
    }
    for line in lines.iter().take(to).skip(from + 1) {
        let t = line.trim();
        if t.starts_with("--") {
            continue;
        }
        let Some(rest) = t.strip_prefix(key) else { continue };
        let Some(rest) = rest.trim_start().strip_prefix('=') else { continue };
        let value = rest.trim();
        // 行末の `,` と `-- 注` を落とす。
        let value = match tail_note(t).trim().is_empty() {
            true => value,
            false => &value[..value.len() - tail_note(t).trim().len()],
        };
        return Some(value.trim().trim_end_matches(',').trim().to_string());
    }
    None
}

/// `cian.ai { … }` のような平たい表の、1項目を書き換える。`value` が `None` なら項目をコメントに戻す。
/// 有効なブロックが無い場合は、コメントアウトされた見本を有効にせず、末尾のセクションに新しく書く。
pub fn set_field_in(text: &str, call: &str, key: &str, value: Option<&str>) -> String {
    let (nl, mut lines) = split_lines(text);
    let trailing = lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing {
        lines.pop();
    }

    let out = match live_block(&lines, call) {
        Some((from, to)) => {
            edit_block(&mut lines, from, to, key, value);
            lines
        }
        None => {
            if let Some(v) = value {
                append_block(&mut lines, call, key, v);
            }
            lines
        }
    };

    let mut s = out.join(nl);
    if trailing {
        s.push_str(nl);
    }
    s
}

/// 有効な（コメントアウトされていない）`cian.<call> {` の行範囲を返す。
/// 同じ呼び出しが複数あれば、最後のものを返す。Lua は上から実行し、後の呼び出しが前を上書きするためである。
pub(crate) fn live_block(lines: &[String], call: &str) -> Option<(usize, usize)> {
    let head = format!("cian.{call}");
    let mut found = None;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if t.starts_with("--") || !t.starts_with(&head) {
            continue;
        }
        // `cian.ai` と `cian.aicmd` を取り違えない。
        let after = &t[head.len()..];
        if !after.trim_start().starts_with('{') {
            continue;
        }
        // 釣り合う `}` まで。文字列の中の括弧は数えない。
        let mut depth = 0i32;
        for (j, l) in lines.iter().enumerate().skip(i) {
            depth += braces(l);
            if depth <= 0 && j >= i {
                found = Some((i, j));
                break;
            }
        }
    }
    found
}

/// 1行の中の `{` と `}` の数の差を返す。文字列の中とコメントは数えない。
pub(crate) fn braces(line: &str) -> i32 {
    let mut depth = 0i32;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '-' if i + 1 < chars.len() && chars[i + 1] == '-' => break,
            '"' | '\'' => {
                let q = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != q {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    depth
}

/// ブロックの中の `key = …` を書き換える。1行に畳んであるブロックも同じように扱う。
fn edit_block(lines: &mut Vec<String>, from: usize, to: usize, key: &str, value: Option<&str>) {
    // 1行に畳んであるブロックは、ブロックの行の中で差し替える。
    if from == to {
        if let Some(v) = value {
            lines[from] = replace_inline(&lines[from], key, v);
        }
        return;
    }
    for i in from..=to {
        let t = lines[i].trim_start();
        let bare = t.strip_prefix("--").map(|r| r.trim_start()).unwrap_or(t);
        let is_key = bare
            .strip_prefix(key)
            .map(|r| r.trim_start().starts_with('='))
            .unwrap_or(false);
        if !is_key {
            continue;
        }
        let indent = &lines[i][..lines[i].len() - t.len()];
        match value {
            Some(v) => lines[i] = format!("{indent}{key} = {v},{}", tail_note(bare)),
            None => {
                if !t.starts_with("--") {
                    lines[i] = format!("{indent}-- {t}");
                }
            }
        }
        return;
    }
    // 無ければ閉じ括弧の手前に足す。
    if let Some(v) = value {
        let indent = lines
            .get(from + 1)
            .map(|l| l[..l.len() - l.trim_start().len()].to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "  ".to_string());
        lines.insert(to, format!("{indent}{key} = {v},"));
    }
}

/// 行末に付いている `-- 注` を、あれば返す（先頭の空白ごと）。
fn tail_note(bare: &str) -> String {
    let chars: Vec<char> = bare.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        match chars[i] {
            '"' | '\'' => {
                let q = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != q {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '-' if chars[i + 1] == '-' => {
                return format!("   {}", chars[i..].iter().collect::<String>());
            }
            _ => {}
        }
        i += 1;
    }
    String::new()
}

/// 1行に畳んであるブロックの中で `key = …` を差し替える。無ければ足す。
fn replace_inline(line: &str, key: &str, value: &str) -> String {
    let Some(open) = line.find('{') else { return line.to_string() };
    let Some(close) = line.rfind('}') else { return line.to_string() };
    let inner = &line[open + 1..close];
    let mut parts: Vec<String> = Vec::new();
    let mut replaced = false;
    for part in inner.split(',') {
        if part.trim().is_empty() {
            continue;
        }
        let is_key = part
            .trim_start()
            .strip_prefix(key)
            .map(|r| r.trim_start().starts_with('='))
            .unwrap_or(false);
        if is_key {
            parts.push(format!(" {key} = {value}"));
            replaced = true;
        } else {
            // 末尾の空白は落とす。落とさないと `face = "Cica" , size = 14` の
            // ように、カンマの前に空白が残る。
            parts.push(part.trim_end().to_string());
        }
    }
    if !replaced {
        parts.push(format!(" {key} = {value}"));
    }
    format!("{}{{{} }}{}", &line[..open], parts.join(",").trim_end(), &line[close + 1..])
}

/// 末尾のセクションに、新しいブロックを書く。
fn append_block(lines: &mut Vec<String>, call: &str, key: &str, value: &str) {
    if !lines.iter().any(|l| l.trim() == ADDED_HEAD) {
        if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
            lines.push(String::new());
        }
        lines.push(ADDED_HEAD.to_string());
    }
    lines.push(format!("cian.{call} {{"));
    lines.push(format!("  {key} = {value},"));
    lines.push("}".to_string());
}

// ファイルとして読み書きする

/// `init.lua` を読み、場所と中身と、Lua として読めなかった理由の3つを返す。
/// 読めなかった場合も中身を返す。設定画面は保存を止め、元の中身を表示するためである。
pub fn read_init() -> (Option<std::path::PathBuf>, String, Option<String>) {
    let Some(path) = config_read_path("init.lua") else {
        return (None, String::new(), None);
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let bad = syntax_error(&text);
    (Some(path), text, bad)
}

/// Lua として読めるかを確かめ、読めなければ理由を返す。`mlua` にコンパイルだけさせ、実行はしない。
/// 実行すると、書き間違いを確かめるだけで `os.execute` などの行が動くためである。
pub fn syntax_error(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let lua = mlua::Lua::new();
    // チャンクに `init.lua` の名前を付ける。付けないと、エラーの文に
    // cian のソースのファイル名が出て、利用者には意味が分からないためである。
    match lua.load(text).set_name("init.lua").into_function() {
        Ok(_) => None,
        Err(e) => Some(e.to_string()),
    }
}

/// `init.lua` を書く。直前の内容を `init.lua.bak` に1世代だけ控えてから、一時ファイル経由で置き換える。
/// 保存は `write_init` だけを通す。書き方を2つ持つと、直さなかった側の書き方で保存が壊れるためである。
pub fn write_init(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        std::fs::copy(path, path.with_extension("lua.bak"))?;
    }
    let tmp = path.with_extension("lua.cian-tmp");
    std::fs::write(&tmp, text)?;
    // 一時ファイルを rename で置き換える。書いている途中で電源が落ちても、
    // 半分だけ書いた init.lua を残さないためである。
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 改行の種類と行の分割を、`split_lines` の1つの関数が返すことを確かめる。
    #[test]
    fn splitting_remembers_the_line_ending_it_has_to_put_back() {
        let (nl, lines) = split_lines("a\r\nb\r\n");
        assert_eq!(nl, "\r\n", "CRLF のファイルは CRLF で戻す");
        assert_eq!(lines, vec!["a", "b", ""], "行に \\r は残さない");
        assert_eq!(lines.join(nl), "a\r\nb\r\n", "そのまま戻る");

        let (nl, lines) = split_lines("a\nb\n");
        assert_eq!(nl, "\n");
        assert_eq!(lines.join(nl), "a\nb\n");

        // CRLF と LF が混ざっているファイルは CRLF として扱う。分けた後の行に `\r` は残らない。
        let (nl, lines) = split_lines("a\r\nb\n");
        assert_eq!(nl, "\r\n");
        // 末尾の改行の後の空文字も1行として持つ。書き戻すとき、
        // ファイルが改行で終わっていたことを空の行で再現するためである。
        assert_eq!(lines, vec!["a", "b", ""]);
    }

    const SAMPLE: &str = "\
-- 設定の見本
-- ----------------------------------------------------------------------------
-- タブの桁数。既定は 4
-- cian.set_option(\"tab_width\", 8)

cian.set_option(\"editor\", \"nvim\")   -- お気に入り
";

    #[test]
    fn turns_a_commented_line_on() {
        let out = set_option_in(SAMPLE, "tab_width", Some("8"));
        assert!(out.contains("\ncian.set_option(\"tab_width\", 8)\n"), "{out}");
        // 行の説明は残る。
        assert!(out.contains("-- タブの桁数。既定は 4"), "{out}");
    }

    #[test]
    fn changes_a_live_line_and_keeps_its_note() {
        let out = set_option_in(SAMPLE, "editor", Some("\"code -w\""));
        assert!(out.contains("cian.set_option(\"editor\", \"code -w\")   -- お気に入り"), "{out}");
    }

    #[test]
    fn unsetting_comments_out_rather_than_deleting() {
        let out = set_option_in(SAMPLE, "editor", None);
        assert!(out.contains("-- cian.set_option(\"editor\", \"nvim\")   -- お気に入り"), "{out}");
        // 行数は変わらない。説明ごと消さない。
        assert_eq!(SAMPLE.lines().count(), out.lines().count());
    }

    #[test]
    fn an_unknown_option_lands_in_a_section_that_says_who_wrote_it() {
        let out = set_option_in(SAMPLE, "borders", Some("\"rounded\""));
        assert!(out.contains(ADDED_HEAD), "{out}");
        assert!(out.trim_end().ends_with("cian.set_option(\"borders\", \"rounded\")"), "{out}");
        // 二度足しても見出しは1つ。
        let again = set_option_in(&out, "home", Some("\"~/Desktop\""));
        assert_eq!(again.matches(ADDED_HEAD).count(), 1, "{again}");
    }

    /// 最後の有効な行を書き換える。見本の `shell` は3行並んでいる。
    #[test]
    fn the_last_live_line_is_the_one_that_counts() {
        let text = "\
-- cian.set_option(\"shell\", \"powershell.exe\")
cian.set_option(\"shell\", \"pwsh.exe\")
cian.set_option(\"shell\", \"/bin/zsh\")
";
        let out = set_option_in(text, "shell", Some("\"/bin/bash\""));
        assert!(out.contains("-- cian.set_option(\"shell\", \"powershell.exe\")"), "{out}");
        assert!(out.contains("cian.set_option(\"shell\", \"pwsh.exe\")"), "{out}");
        assert!(out.contains("cian.set_option(\"shell\", \"/bin/bash\")"), "{out}");
        assert!(!out.contains("/bin/zsh"), "最後の行が書き換わる: {out}");
    }

    /// 値の中に `)` があっても、行の終わりを見誤らない。
    #[test]
    fn a_bracket_inside_the_value_does_not_end_the_line() {
        let text = "cian.set_option(\"editor\", \"code (insiders) -w\")   -- 注\n";
        let out = set_option_in(text, "editor", Some("\"nvim\""));
        assert_eq!(out, "cian.set_option(\"editor\", \"nvim\")   -- 注\n");
    }

    /// 表も書ける。
    #[test]
    fn a_table_value_round_trips() {
        let text = "-- cian.set_option(\"preview_skip\", { \"bak\" })\n";
        let out = set_option_in(text, "preview_skip", Some("{ \"bak\", \"dmp\" }"));
        assert_eq!(out, "cian.set_option(\"preview_skip\", { \"bak\", \"dmp\" })\n");
    }

    /// 改行は元のままにする。`\\r\\n` のファイルを `\\n` で書き戻すと、git が全行を変更として表示するためである。
    #[test]
    fn crlf_stays_crlf() {
        let text = "-- cian.set_option(\"tab_width\", 8)\r\ncian.set_option(\"lang\", \"ja\")\r\n";
        let out = set_option_in(text, "tab_width", Some("4"));
        assert!(!out.contains("\n\n"), "{out:?}");
        assert_eq!(out.matches("\r\n").count(), 2, "{out:?}");
        assert!(out.starts_with("cian.set_option(\"tab_width\", 4)\r\n"), "{out:?}");
    }

    /// インデントされた行（`if` の中など）は、そのまま桁を保つ。
    #[test]
    fn indentation_survives() {
        let text = "if windows then\n    cian.set_option(\"shell\", \"pwsh.exe\")\nend\n";
        let out = set_option_in(text, "shell", Some("\"cmd.exe\""));
        assert!(out.contains("\n    cian.set_option(\"shell\", \"cmd.exe\")\n"), "{out}");
    }

    /// 変数を使って呼ぶ書き方は見つけず、末尾に足す。元の行は変わらない。
    #[test]
    fn a_clever_spelling_is_left_alone() {
        let text = "local k = \"tab_width\"\ncian.set_option(k, 8)\n";
        let out = set_option_in(text, "tab_width", Some("4"));
        assert!(out.contains("cian.set_option(k, 8)"), "元の行は無傷: {out}");
        assert!(out.contains(ADDED_HEAD), "{out}");
    }

    // ファイルとして

    /// 読めないファイルを保存させないための判定を確かめる。
    #[test]
    fn a_broken_file_says_why() {
        assert_eq!(syntax_error("cian.set_option(\"a\", 1)\n"), None);
        assert_eq!(syntax_error(""), None);
        let bad = syntax_error("cian.set_option(\"a\", \n").expect("読めないはず");
        assert!(!bad.is_empty(), "{bad}");
    }

    /// 設定を確かめるときに、設定を実行しない。コンパイルだけのため、副作用のある行があっても何も起きない。
    #[test]
    fn checking_does_not_run_the_file() {
        let dir = std::env::temp_dir().join("cian-settings-edit-must-not-run");
        let _ = std::fs::remove_file(&dir);
        let lua = format!("local f = io.open({:?}, \"w\") f:write(\"x\") f:close()", dir);
        assert_eq!(syntax_error(&lua), None, "読めるはず");
        assert!(!dir.exists(), "ファイルの中身が実行されています: {dir:?}");
    }

    /// 控えを取り、一時ファイル経由で置き換える。
    #[test]
    fn writing_leaves_a_copy_of_what_was_there() {
        let dir = std::env::temp_dir().join(format!("cian-se-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("作業用ディレクトリ");
        let path = dir.join("init.lua");
        std::fs::write(&path, "-- もとの中身\n").expect("書けるはず");

        write_init(&path, "-- 新しい中身\n").expect("書けるはず");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "-- 新しい中身\n");
        assert_eq!(
            std::fs::read_to_string(path.with_extension("lua.bak")).unwrap(),
            "-- もとの中身\n",
            "直前の内容が .bak に残る",
        );
        // 一時ファイルは残らない。
        assert!(!path.with_extension("lua.cian-tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // 読む側

    #[test]
    fn reads_back_what_is_actually_written() {
        assert_eq!(get_option_in(SAMPLE, "editor").as_deref(), Some("\"nvim\""));
        // コメントアウトされている行は「書いてある」ではない。
        assert_eq!(get_option_in(SAMPLE, "tab_width"), None);
        // 書いたら読める。
        let out = set_option_in(SAMPLE, "tab_width", Some("8"));
        assert_eq!(get_option_in(&out, "tab_width").as_deref(), Some("8"));
        // 戻したら読めない。
        let back = set_option_in(&out, "tab_width", None);
        assert_eq!(get_option_in(&back, "tab_width"), None);
    }

    /// 最後の有効な行を読む。書き換える行と同じでないと、画面の値と保存が触る行がずれるためである。
    #[test]
    fn the_value_read_is_the_value_that_wins() {
        let text = "cian.set_option(\"shell\", \"pwsh.exe\")\ncian.set_option(\"shell\", \"/bin/zsh\")\n";
        assert_eq!(get_option_in(text, "shell").as_deref(), Some("\"/bin/zsh\""));
    }

    #[test]
    fn reads_a_field_out_of_a_block() {
        assert_eq!(get_field_in(AI, "ai", "model").as_deref(), Some("\"gpt-5-mini\""));
        // 行末の注は値ではない。
        assert_eq!(get_field_in(AI, "ai", "endpoint").as_deref(), Some("\"https://old/llmaoai\""));
        assert_eq!(get_field_in(AI, "ai", "api_key"), None);
        // 1行に畳んであっても読める。
        let one = "cian.font{ face = \"Cica\", size = 14 }\n";
        assert_eq!(get_field_in(one, "font", "face").as_deref(), Some("\"Cica\""));
        assert_eq!(get_field_in(one, "font", "size").as_deref(), Some("14"));
    }

    // ブロック（`cian.ai { … }`）

    const AI: &str = "\
-- 設定例:
-- cian.ai {
--   endpoint = \"https://example/llmaoai\",
-- }

cian.ai {
  endpoint  = \"https://old/llmaoai\",   -- 社内
  model     = \"gpt-5-mini\",
}
";

    #[test]
    fn a_field_in_a_live_block_changes_and_keeps_its_note() {
        let out = set_field_in(AI, "ai", "endpoint", Some("\"https://new/llmaoai\""));
        assert!(out.contains("  endpoint = \"https://new/llmaoai\",   -- 社内"), "{out}");
        assert!(out.contains("  model     = \"gpt-5-mini\","), "{out}");
    }

    #[test]
    fn a_missing_field_lands_inside_the_block() {
        let out = set_field_in(AI, "ai", "auth_mode", Some("\"broker\""));
        let body = &out[out.rfind("cian.ai {").unwrap()..];
        assert!(body.contains("  auth_mode = \"broker\","), "{out}");
        // 閉じ括弧の手前に入る。
        assert!(body.find("auth_mode").unwrap() < body.find('}').unwrap(), "{out}");
    }

    #[test]
    fn unsetting_a_field_comments_it_out() {
        let out = set_field_in(AI, "ai", "model", None);
        assert!(out.contains("  -- model     = \"gpt-5-mini\","), "{out}");
    }

    /// コメントアウトされたブロックは有効にしない。説明のつもりで書いた行が設定になるためである。
    #[test]
    fn a_commented_block_stays_a_comment_and_a_new_one_is_written() {
        let only_comment = "-- cian.ai {\n--   endpoint = \"https://example\",\n-- }\n";
        let out = set_field_in(only_comment, "ai", "model", Some("\"gpt-5-mini\""));
        assert!(out.contains("-- cian.ai {"), "見本はそのまま: {out}");
        assert!(out.contains(ADDED_HEAD), "{out}");
        assert!(out.contains("cian.ai {\n  model = \"gpt-5-mini\",\n}"), "{out}");
    }

    /// 1行に畳んであるブロック（見本の `cian.font{ … }`）。
    #[test]
    fn a_one_line_block_is_edited_in_place() {
        let text = "cian.font{ face = \"JetBrainsMono Nerd Font\" }\n";
        let out = set_field_in(text, "font", "face", Some("\"Cica\""));
        assert_eq!(out, "cian.font{ face = \"Cica\" }\n");
        let more = set_field_in(&out, "font", "size", Some("14"));
        assert_eq!(more, "cian.font{ face = \"Cica\", size = 14 }\n");
    }

    /// `cian.ai` と `cian.aicmd` を取り違えない。
    #[test]
    fn a_longer_name_is_not_mistaken_for_this_one() {
        let text = "cian.aicmd { x = 1 }\n";
        let out = set_field_in(text, "ai", "model", Some("\"m\""));
        assert!(out.contains("cian.aicmd { x = 1 }"), "元の行は無傷: {out}");
        assert!(out.contains(ADDED_HEAD), "{out}");
    }

    /// 後の呼び出しの値を読む。Lua は上から実行するためである。
    #[test]
    fn the_last_live_block_is_the_one_edited() {
        let text = "cian.ai {\n  model = \"a\",\n}\ncian.ai {\n  model = \"b\",\n}\n";
        let out = set_field_in(text, "ai", "model", Some("\"c\""));
        assert!(out.contains("  model = \"a\","), "{out}");
        assert!(out.contains("  model = \"c\","), "{out}");
        assert!(!out.contains("\"b\""), "{out}");
    }

    /// 鍵も同じ経路で `init.lua` に書く。見本も `password` と `api_key` を `init.lua` に書く作りである。
    #[test]
    fn a_secret_is_written_like_any_other_field() {
        let out = set_field_in(AI, "ai", "api_key", Some("\"sk-xxx\""));
        assert!(out.contains("  api_key = \"sk-xxx\","), "{out}");
    }

    /// 同梱の見本を通しても、説明は消えない。
    #[test]
    fn the_shipped_sample_survives_block_edits() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("the workspace root")
            .join("examples/init.lua");
        let before = std::fs::read_to_string(&path).expect("the sample init.lua");
        let mut after = before.clone();
        for (key, v) in [
            ("endpoint", "\"https://x/llmaoai\""),
            ("model", "\"gpt-5-mini\""),
            ("auth_mode", "\"broker\""),
        ] {
            after = set_field_in(&after, "ai", key, Some(v));
        }
        for line in before.lines() {
            assert!(after.contains(line), "消えた: {line}");
        }
        assert!(after.contains("cian.ai {"), "{}", &after[after.len() - 200..]);
    }

    /// 同梱の見本をまるごと通しても、説明は1行も減らない。
    #[test]
    fn the_shipped_sample_keeps_every_comment() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("the workspace root")
            .join("examples/init.lua");
        let before = std::fs::read_to_string(&path).expect("the sample init.lua");
        // 行の数ではなく中身で比べる。数だけだと、1行消えて1行増えたときに
        // 釣り合って試験が通るためである。
        let prose = |s: &str| -> Vec<String> {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|t| {
                    t.starts_with("--")
                        && !t.trim_start_matches('-').trim_start().starts_with("cian.")
                })
                .collect()
        };
        let mut after = before.clone();
        for (name, value) in [
            ("tab_width", "8"),
            ("editor", "\"nvim\""),
            ("show_hidden", "false"),
            ("borders", "\"rounded\""),
            ("home", "\"~/Desktop\""),
        ] {
            after = set_option_in(&after, name, Some(value));
        }
        for name in ["tab_width", "editor"] {
            after = set_option_in(&after, name, None);
        }
        let (a, b) = (prose(&before), prose(&after));
        for line in &a {
            assert!(b.contains(line), "説明が消えた: {line}");
        }
        // 増えたのは、設定画面が書いたセクションの見出しだけである。
        let added: Vec<_> = b.iter().filter(|l| !a.contains(l)).collect();
        assert_eq!(added, vec![&ADDED_HEAD.to_string()], "見出し以外を足さない");
        // 中身も減らない。
        assert!(after.len() > before.len() - 200, "{} → {}", before.len(), after.len());
    }
}
