//! `{ … }, { … }` が並ぶ表を読む。SSH ホストとスニペットの設定が使う。
//! 書き戻す形は2つで違うため、共用するのは読む処理（括弧の対応・コメント・行末の注）だけである。

use crate::settings_edit::braces;

/// `start` から `end` までの間に並ぶ `{ … }` の、それぞれの行範囲を返す。
/// `start` は表の開き括弧の行（`hosts = {` など）のため、次の行から読む。
pub(crate) fn entries_in(lines: &[String], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        i += 1;
        let t = lines[i].trim_start();
        if t.starts_with("--") || !t.starts_with('{') {
            continue;
        }
        let mut depth = 0i32;
        for (j, l) in lines.iter().enumerate().take(end).skip(i) {
            depth += braces(l);
            if depth <= 0 {
                out.push((i, j));
                i = j;
                break;
            }
        }
    }
    out
}
/// 行範囲の中の `key = 値` を取り出す。`users` は入れ子の表のため、書いてある文字のまま返す。
pub(crate) fn field_of(lines: &[String], from: usize, to: usize, key: &str) -> String {
    let body = lines[from..=to].join("\n");
    let head = format!("{key} =");
    let mut at = 0;
    while let Some(i) = body[at..].find(&head) {
        let i = at + i;
        // 直前が英数字か `_` の場合は、別の名前の一部である（`api_key` の中の `key` など）。
        let before = body[..i].chars().next_back();
        if before.map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false) {
            at = i + head.len();
            continue;
        }
        // コメントの中は数えない。`entries` にも同じ判定があり、片方を外しても試験は通る。
        // 変異テストでは両方を外して、試験が失敗することを確かめる。
        let line_start = body[..i].rfind('\n').map(|b| b + 1).unwrap_or(0);
        if body[line_start..i].trim_start().starts_with("--") {
            at = i + head.len();
            continue;
        }
        let rest = body[i + head.len()..].trim_start();
        return value_at(rest);
    }
    String::new()
}
/// 値を1つ読む。文字列なら引用符を外し、表なら対応する `}` までを書いてある文字のまま返す。
fn value_at(rest: &str) -> String {
    let chars: Vec<char> = rest.chars().collect();
    if chars.first() == Some(&'"') || chars.first() == Some(&'\'') {
        let q = chars[0];
        let mut out = String::new();
        let mut i = 1;
        while i < chars.len() && chars[i] != q {
            // エスケープした文字を元に戻す。`\\n` を `n` と読むと、複数行の
            // スニペットを読み直したときに `cd /var/logntail` のように行がつながるためである。
            if chars[i] == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(match chars[i] {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                });
                i += 1;
                continue;
            }
            out.push(chars[i]);
            i += 1;
        }
        return out;
    }
    // Lua の長括弧 `[[ … ]]`（`[=[ … ]=]` も）を、閉じ括弧までの複数行として読む。
    // Lua の規則に合わせ、開き括弧の直後の改行を1つ除く。
    if chars.first() == Some(&'[') {
        let mut eq = 0;
        while chars.get(1 + eq) == Some(&'=') {
            eq += 1;
        }
        if chars.get(1 + eq) == Some(&'[') {
            let open = 2 + eq;
            let close: String = std::iter::once(']')
                .chain(std::iter::repeat('=').take(eq))
                .chain(std::iter::once(']'))
                .collect();
            let rest_str: String = chars[open..].iter().collect();
            let body = match rest_str.find(&close) {
                Some(at) => &rest_str[..at],
                // 閉じていない長括弧は、残りの文字列すべてを値として返す。空を返すと、
                // 利用者が書いた値が設定画面から消えて見えるためである。
                None => &rest_str[..],
            };
            return body.strip_prefix("\r\n").or_else(|| body.strip_prefix('\n')).unwrap_or(body).to_string();
        }
    }
    if chars.first() == Some(&'{') {
        let mut depth = 0i32;
        let mut out = String::new();
        for (i, c) in chars.iter().enumerate() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            out.push(*c);
            if depth == 0 && i > 0 {
                break;
            }
        }
        return out;
    }
    // 数などは `,`・行末・閉じ括弧までを値とする。閉じ括弧で止めないと、
    // `port = 2222 }` を `2222 }` と読み、そのまま書き戻すためである。
    rest.split([',', '\n', '}']).next().unwrap_or("").trim().to_string()
}
/// 複数行の文字列を長括弧 `[[ … ]]` で書き出す。中に `]]` があれば `=` を足す。
/// 使うのは `{ … }` の表だけである。`cian.set_option` の書き換えは1行を単位とし、複数行の値を途中までしか置き換えられないためである。
pub(crate) fn quote_block(s: &str) -> String {
    if !(s.contains('\n') || s.contains('\r')) {
        return quote(s);
    }
    let mut eq = 0;
    loop {
        let close: String = std::iter::once(']')
            .chain(std::iter::repeat('=').take(eq))
            .chain(std::iter::once(']'))
            .collect();
        if !s.contains(&close) {
            let open: String = std::iter::once('[')
                .chain(std::iter::repeat('=').take(eq))
                .chain(std::iter::once('['))
                .collect();
            // 開き括弧の直後の改行は Lua が1つ除くため、改行を1つ足す。
            // 足さないと、値が改行で始まる場合に、読み直すたびに先頭の空の行が消えるためである。
            return format!("{open}\n{s}{close}");
        }
        eq += 1;
    }
}

/// 文字列をエスケープし、1行に収まる Lua の文字列リテラルにする。
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            // 改行は `\n` にエスケープする。Lua の `"…"` に生の改行を入れると、
            // `unfinished string` のエラーで設定ファイルが読めなくなるためである。
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
