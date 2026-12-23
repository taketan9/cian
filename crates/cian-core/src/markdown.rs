//! Markdown を読み取り、描き方の違う2つの前端に渡す。読み取りを cian-core に置き、描画は各前端に残す。
//! 前端ごとに読み取ると `*a_b*` などの解釈が食い違うためである。CommonMark の全体ではなく、README とメモでよく使う書き方だけを読む。

/// 1行の中の、太字やリンクなどの1つの部分を表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    /// `` `code` `` の部分である。入れ子にしない。
    Code(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Link {
        text: String,
        url: String,
    },
    /// `<span style="color:#rrggbb">…</span>` の部分である。Markdown に色の書き方が無いため、色の `span` だけを読む。
    /// 色は、16進の値と確かめたものだけを HTML に書く。ほかのファイルの文字は、すべてエスケープする。
    Colored { text: String, color: String },
}

impl Inline {
    /// 記号を除いた文字を返す。幅の測定や検索のように、強調が関係しない用途に使う。
    pub fn text(&self) -> &str {
        match self {
            Inline::Text(t)
            | Inline::Code(t)
            | Inline::Bold(t)
            | Inline::Italic(t)
            | Inline::Strike(t) => t,
            Inline::Link { text, .. } => text,
            Inline::Colored { text, .. } => text,
        }
    }
}

/// 表の列の揃え方を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// 1行を、太字やリンクなどの部分に分ける。先頭から順に読み、入れ子は扱わない。実際の文書では、行の中の記号がほとんど入れ子にならないためである。
/// 閉じていない記号は、強調ではなく文字として残す。
pub fn inline(text: &str) -> Vec<Inline> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Inline> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;

    let flush = |out: &mut Vec<Inline>, buf: &mut String| {
        if !buf.is_empty() {
            out.push(Inline::Text(std::mem::take(buf)));
        }
    };

    while i < chars.len() {
        let c = chars[i];

        // A colour span, `<span style="color:#rrggbb">…</span>`.
        if c == '<' {
            let rest: String = chars[i..].iter().collect();
            if let Some((inner, color, took)) = first_color(&rest) {
                flush(&mut out, &mut buf);
                out.push(Inline::Colored { text: inner, color });
                i += took;
                continue;
            }
        }

        // インラインのコードを先に読む。`` ` `` の組の中は文字のままで、`*` も強調の始まりではないためである。
        if c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == '`') {
                flush(&mut out, &mut buf);
                out.push(Inline::Code(chars[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
                continue;
            }
        }

        // 太字（`*` か `_` を2つ重ねた記号で囲んだ部分）を読む。
        if (c == '*' || c == '_') && i + 1 < chars.len() && chars[i + 1] == c {
            if let Some(end) = find_run(&chars, i + 2, [c, c]) {
                flush(&mut out, &mut buf);
                out.push(Inline::Bold(chars[i + 2..end].iter().collect()));
                i = end + 2;
                continue;
            }
        }

        // Strikethrough ~~…~~
        if c == '~' && i + 1 < chars.len() && chars[i + 1] == '~' {
            if let Some(end) = find_run(&chars, i + 2, ['~', '~']) {
                flush(&mut out, &mut buf);
                out.push(Inline::Strike(chars[i + 2..end].iter().collect()));
                i = end + 2;
                continue;
            }
        }

        // 斜体（`*…*` か `_…_`）を読む。直後が空白なら斜体にしない。`a * b * c` の `b` を強調にしないためである。
        if c == '*' || c == '_' {
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == c) {
                let inner: String = chars[i + 1..i + 1 + end].iter().collect();
                if !inner.is_empty() && !inner.starts_with(' ') {
                    flush(&mut out, &mut buf);
                    out.push(Inline::Italic(inner));
                    i += end + 2;
                    continue;
                }
            }
        }

        // Link [text](url)
        if c == '[' {
            if let Some(close) = chars[i + 1..].iter().position(|&x| x == ']') {
                let after = i + 1 + close + 1;
                if chars.get(after) == Some(&'(') {
                    if let Some(paren) = chars[after + 1..].iter().position(|&x| x == ')') {
                        flush(&mut out, &mut buf);
                        out.push(Inline::Link {
                            text: chars[i + 1..i + 1 + close].iter().collect(),
                            url: chars[after + 1..after + 1 + paren].iter().collect(),
                        });
                        i = after + 1 + paren + 1;
                        continue;
                    }
                }
            }
        }

        buf.push(c);
        i += 1;
    }
    flush(&mut out, &mut buf);
    out
}

/// `from` 以降で、2文字の `marker` の並びが始まる位置を返す。
fn find_run(chars: &[char], from: usize, marker: [char; 2]) -> Option<usize> {
    let mut i = from;
    while i + 1 < chars.len() {
        if chars[i] == marker[0] && chars[i + 1] == marker[1] {
            return Some(i);
        }
        i += 1;
    }
    None
}

// ---- ブロックを見分ける関数 ----
// 各関数は、1行が見出し・表・箇条書きなどのどれかを、1種類ずつ判定する。

/// 見出しのアンカーを GitHub と同じ規則で作る。小文字にし、空白を `-` にし、記号を除く。続く `-` はまとめない。
/// GitHub は記号の前後の空白をそれぞれ `-` にし（`v12--notes`）、README のリンクも同じ形で書かれるためである。日本語は残す。
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_whitespace() {
            out.push('-');
        } else if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        }
        // ほかの文字（`.`・`(`・`:`・絵文字など）は、GitHub と同じく除く。
    }
    out
}

/// `## Heading` を `(2, "Heading")` に分ける。見出しでなければ `None` を返す。
pub fn heading(line: &str) -> Option<(usize, String)> {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = t[hashes..].trim_start();
    // `#hashtag` は見出しではない。見出しは `#` の後に空白を置く。
    if rest.len() == t.len() - hashes {
        return None;
    }
    Some((hashes, rest.to_string()))
}

/// 1行だけの `---`・`***`・`___` かを返す。
pub fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
}

/// ` ```rust ` → `Some("rust")`; ` ``` ` → `Some("")`.
pub fn fence_lang(line: &str) -> Option<String> {
    let t = line.trim_start();
    t.strip_prefix("```").map(|rest| rest.trim().to_string())
}

/// `- item` や `1. item` を `(記号, 文字, 字下げ)` に分ける。
pub fn list_item(raw: &str) -> Option<(String, String, usize)> {
    let indent = raw.len() - raw.trim_start().len();
    let t = raw.trim_start();
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(m) {
            return Some(("•".to_string(), rest.to_string(), indent));
        }
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = &t[digits..];
        for m in [". ", ") "] {
            if let Some(rest) = after.strip_prefix(m) {
                return Some((format!("{}{}", &t[..digits], m.trim_end()), rest.to_string(), indent));
            }
        }
    }
    None
}

/// `[ ] thing` / `[x] thing` → `(done, text)`.
pub fn task_item(text: &str) -> Option<(bool, String)> {
    let t = text.trim_start();
    for (mark, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
        if let Some(rest) = t.strip_prefix(mark) {
            return Some((done, rest.to_string()));
        }
    }
    None
}

/// 表の見出しの下の行（`| --- | :-: |`）かを返す。
pub fn is_table_separator(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('-') || !t.starts_with('|') {
        return false;
    }
    t.trim_matches('|')
        .split('|')
        .all(|c| {
            let c = c.trim();
            !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':')
        })
}

/// `| a | b |` のセルを返す。
pub fn split_cells(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().to_string())
        .collect()
}

/// `:-:` は中央、`--:` は右、ほかは左に揃える。
pub fn cell_align(sep: &str) -> Align {
    let s = sep.trim();
    match (s.starts_with(':'), s.ends_with(':')) {
        (true, true) => Align::Center,
        (false, true) => Align::Right,
        _ => Align::Left,
    }
}

// ---- HTML への書き出し（ウィンドウ版が使う） ----
// ファイルの文字はすべてエスケープする。README は外から来たファイルで、プレビューの中で、ファイルに書かれたスクリプトを動かさないためである。

/// マークアップになる5つの文字をエスケープする。
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `href` に入れてよい URL を返す。http・https・mailto・相対パス以外はリンクにせず、文字として表示する。
/// README は外から来たファイルで、`javascript:` のリンクを押下できると危険なためである。
fn safe_url(url: &str) -> Option<String> {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        return Some(esc(u));
    }
    // 相対パスはスキームを持たない。`foo:bar` はスキームの場合があるため、最初の `/` より前に `:` があれば断る。
    let scheme_ish = u.split('/').next().unwrap_or("").contains(':');
    if !scheme_ish && !u.is_empty() {
        return Some(esc(u));
    }
    None
}

fn inline_html(text: &str) -> String {
    let mut out = String::new();
    for piece in inline(text) {
        match piece {
            Inline::Text(t) => out.push_str(&esc(&t)),
            Inline::Code(t) => {
                out.push_str("<code>");
                out.push_str(&esc(&t));
                out.push_str("</code>");
            }
            Inline::Bold(t) => {
                out.push_str("<strong>");
                out.push_str(&esc(&t));
                out.push_str("</strong>");
            }
            Inline::Italic(t) => {
                out.push_str("<em>");
                out.push_str(&esc(&t));
                out.push_str("</em>");
            }
            Inline::Strike(t) => {
                out.push_str("<del>");
                out.push_str(&esc(&t));
                out.push_str("</del>");
            }
            // 色は6桁の16進であることを確かめてから渡されている。style の属性を書くのは `Colored` だけで、色のほかの値は入らない。
            Inline::Colored { text, color } => {
                out.push_str(&format!(
                    "<span style=\"color:{color}\">{}</span>",
                    esc(&text)
                ));
            }
            Inline::Link { text, url } => match safe_url(&url) {
                Some(href) => {
                    out.push_str(&format!("<a href=\"{href}\">{}</a>", esc(&text)));
                }
                // 安全でない URL は、文字として表示するだけで、リンクにしない。
                None => out.push_str(&esc(&text)),
            },
        }
    }
    out
}

/// Markdown を HTML に書き出す。端末版の描画と同じ読み取りを使い、行ごとに読む。
pub fn to_html(lines: &[String]) -> String {
    let mut out = String::new();
    // 前書き（YAML）があれば除く。先頭の `---` が前書きか区切り線かは、`front_matter_lines` が決める。
    let mut i = front_matter_lines(lines);
    // 開いている箇条書きの階層を、字下げで持つ。Markdown の入れ子は字下げだけで決まる。
    let mut open_lists: Vec<usize> = Vec::new();

    // 項目の `<li>` は、次の項目か箇条書きの終わりまで閉じない。深い箇条書きを、上の項目の中に入れるためである。
    // `li_open` は、最も内側の箇条書きに閉じていない項目があることを表す。
    let mut li_open = false;
    while i < lines.len() {
        let raw = &lines[i];
        let t = raw.trim();

        // コードの囲みは、閉じるまでのすべての行を文字のまま出力する。
        if let Some(lang) = fence_lang(raw) {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            i = fence_html(lines, i, &lang, &mut out);
            continue;
        }

        if t.is_empty() {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            i += 1;
            continue;
        }

        if is_rule(raw) {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            out.push_str("<hr>\n");
            i += 1;
            continue;
        }

        if let Some((level, text)) = heading(raw) {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            // 見出しにアンカーを付け、同じファイルの `[…](#usage)` の行き先にする。
            // README のリンクの多くは、自分自身と隣のファイルを指すためである。
            out.push_str(&format!(
                "<h{level} id=\"{}\">{}</h{level}>\n",
                slug(&text),
                inline_html(&text)
            ));
            i += 1;
            continue;
        }

        // 表は、見出しの行・区切りの行・続く行で読む。
        if t.starts_with('|') && i + 1 < lines.len() && is_table_separator(&lines[i + 1]) {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            i = table_html(lines, i, &mut out);
            continue;
        }

        // `>メモ` のように、`>` の後に空白が無い行も引用として読む。下の段落の処理は `>` で止まる。
        // `>` の行を引用として読まないと i が進まず、ウィンドウ版のプレビューが止まる。
        if t.starts_with('>') {
            close_all_lists(&mut out, &mut open_lists, &mut li_open);
            let mut body = Vec::new();
            while i < lines.len() {
                let q = lines[i].trim();
                let Some(rest) = q.strip_prefix('>') else { break };
                body.push(rest.trim_start().to_string());
                i += 1;
            }
            out.push_str("<blockquote>\n");
            out.push_str(&to_html(&body));
            out.push_str("</blockquote>\n");
            continue;
        }

        if let Some((_, text, indent)) = list_item(raw) {
            list_item_html(&mut out, &mut open_lists, &mut li_open, (&text, indent, i));
            i += 1;
            continue;
        }

        // 段落は、現在の行と、ほかの種類ではない続く行で作る。行は空白でつなぐ。
        // 改行で折り返した段落も1つの段落で、表示の幅に合わせた折り返しは、ウィンドウが行うためである。
        close_all_lists(&mut out, &mut open_lists, &mut li_open);
        let (para, next) = paragraph(lines, i);
        i = next;
        out.push_str(&format!("<p>{}</p>\n", inline_html(&para.join(" "))));
    }
    close_all_lists(&mut out, &mut open_lists, &mut li_open);
    out
}

/// 開いている箇条書きをすべて閉じる。箇条書きの後の段落は、箇条書きの中に入らないためである。
fn close_all_lists(out: &mut String, open: &mut Vec<usize>, li: &mut bool) {
    while !open.is_empty() {
        if *li {
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n");
        open.pop();
        *li = !open.is_empty();
    }
    *li = false;
}

fn close_lists_to(out: &mut String, open: &mut Vec<usize>, li: &mut bool, indent: usize) {
    while open.last().is_some_and(|d| *d > indent) {
        if *li {
            out.push_str("</li>\n");
        }
        out.push_str("</ul>\n");
        open.pop();
        // 内側の箇条書きを含んでいた項目は、まだ開いている。
        *li = !open.is_empty();
    }
    if *li && !open.is_empty() {
        out.push_str("</li>\n");
        *li = false;
    }
}

/// 箇条書きの1項目（本文 `text`・字下げ `indent`・元の行 `line`）を HTML にする。
/// 項目は閉じずに残す。より深い箇条書きは、上の項目の中に入るためである。
fn list_item_html(out: &mut String, open: &mut Vec<usize>, li_open: &mut bool, (text, indent, line): (&str, usize, usize)) {
    if open.last().is_some_and(|d| indent > *d) {
        // 深くなる場合は、親の項目を開いたまま、新しい箇条書きを親の項目の中に入れる。
        open.push(indent);
        out.push_str("<ul>\n");
    } else {
        close_lists_to(out, open, li_open, indent);
        if open.is_empty() {
            open.push(indent);
            out.push_str("<ul>\n");
        }
    }
    match task_item(text) {
        // チェックボックスに元の行の番号を持たせる。画面がチェックボックスを押下された行を書き換えるためである。
        Some((done, rest)) => out.push_str(&format!(
            "<li class=\"task\"><span class=\"box\" data-line=\"{}\">{}</span>{}",
            line,
            if done { "☑" } else { "☐" },
            inline_html(&rest),
        )),
        None => out.push_str(&format!("<li>{}", inline_html(text))),
    }
    *li_open = true;
}

/// `lines[i]` のフェンスから閉じるフェンスまでを、そのままの文字のコードの枠にし、次の行の番号を返す。
fn fence_html(lines: &[String], mut i: usize, lang: &str, out: &mut String) -> usize {
    let mut body = String::new();
    i += 1;
    while i < lines.len() && fence_lang(&lines[i]).is_none() {
        body.push_str(&esc(&lines[i]));
        body.push('\n');
        i += 1;
    }
    i += 1; // 閉じる囲みの行
    let class = if lang.is_empty() {
        String::new()
    } else {
        format!(" class=\"language-{}\"", esc(lang))
    };
    out.push_str(&format!("<pre><code{class}>{body}</code></pre>\n"));
    i
}

/// `lines[i]` から始まる表（見出しの行・区切りの行・続く行）を HTML にし、表の次の行の番号を返す。
fn table_html(lines: &[String], mut i: usize, out: &mut String) -> usize {
    let raw = &lines[i];
    let head = split_cells(raw);
    let aligns: Vec<Align> = split_cells(&lines[i + 1]).iter().map(|c| cell_align(c)).collect();
    let at = |n: usize| match aligns.get(n).copied().unwrap_or_default() {
        Align::Left => "",
        Align::Center => " style=\"text-align:center\"",
        Align::Right => " style=\"text-align:right\"",
    };
    out.push_str("<table>\n<thead><tr>");
    for (n, c) in head.iter().enumerate() {
        out.push_str(&format!("<th{}>{}</th>", at(n), inline_html(c)));
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    i += 2;
    while i < lines.len() && lines[i].trim().starts_with('|') {
        out.push_str("<tr>");
        for (n, c) in split_cells(&lines[i]).iter().enumerate() {
            out.push_str(&format!("<td{}>{}</td>", at(n), inline_html(c)));
        }
        out.push_str("</tr>\n");
        i += 1;
    }
    out.push_str("</tbody>\n</table>\n");
    i
}

/// `lines[i]` から始まる段落の行と、段落の次の行の番号を返す。
/// 1行目は、内容によらず段落に含める。表にならない `| a |` のような行で i が進まないと、変換が終わらないためである。
fn paragraph(lines: &[String], mut i: usize) -> (Vec<String>, usize) {
    let mut para = Vec::new();
    while i < lines.len() {
        let p = &lines[i];
        let pt = p.trim();
        if !para.is_empty() && (pt.is_empty()
            || heading(p).is_some()
            || is_rule(p)
            || fence_lang(p).is_some()
            || list_item(p).is_some()
            || pt.starts_with('|')
            || pt.starts_with('>'))
        {
            break;
        }
        para.push(pt.to_string());
        i += 1;
    }
    (para, i)
}

/// 箇条書きの文字が `[ ] x` か `[x] x` で始まるかと、どちらかを返す。
/// 大文字の `[X]` も、チェック済みとして扱う。大文字で書くツールがあるためである。
fn ticked(rest: &str) -> Option<bool> {
    let b = rest.as_bytes();
    if b.len() < 3 || b[0] != b'[' || b[2] != b']' {
        return None;
    }
    match b[1] {
        b' ' => Some(false),
        b'x' | b'X' => Some(true),
        _ => None,
    }
}

/// `line` の行のチェックボックスのチェックを付けるか外し、文書全体を返す。変える行は行番号で指定する。
/// チェックボックスでない行は変えない。画面の表示が古いと、行番号がずれている場合があるためである。
pub fn set_check(text: &str, line: usize, done: bool) -> String {
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let Some(row) = lines.get_mut(line) else { return text.to_string() };
    let indent: String = row.chars().take_while(|c| c.is_whitespace()).collect();
    let t = row.trim_start();
    let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) else {
        return text.to_string();
    };
    if ticked(rest).is_none() {
        return text.to_string();
    }
    let lead = &t[..t.len() - rest.len()];
    *row = format!("{indent}{lead}[{}]{}", if done { "x" } else { " " }, &rest[3..]);
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// 前書き（YAML）が先頭の何行を使うかを返す。1行目の `---` で始まり、次の `---` か `...` で終わる。
/// 中身は解釈せず、範囲だけを決める。閉じていない `---` は区切り線として扱い、ファイルの残りを前書きにしない。
fn front_matter_lines(lines: &[String]) -> usize {
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return 0;
    }
    match lines.iter().skip(1).position(|l| {
        let t = l.trim_end();
        t == "---" || t == "..."
    }) {
        Some(end) => end + 2,
        None => 0,
    }
}

/// `s` の先頭にある色の `span` の、文字・色・使った文字数を返す。[`inline`] の走査が使う。
/// バイト数ではなく文字数で返す。日本語を含むとバイト数は3倍になり、走査が `span` の後まで飛び越えるためである。
fn first_color(s: &str) -> Option<(String, String, usize)> {
    if !s.starts_with("<span") {
        return None;
    }
    let gt = s.find('>')?;
    let color = color_of(&s[..=gt])?;
    let after = &s[gt + 1..];
    let end = after.find("</span>")?;
    let bytes = gt + 1 + end + "</span>".len();
    Some((after[..end].to_string(), color, s[..bytes].chars().count()))
}

/// `<span style="color:#0e93a8">` から `#rrggbb` を取り出す。6桁の16進だけを受け付ける。
/// `red` のような名前は描画の仕組みごとに色が違うためである。ほかの style の `span` は、入力したとおりに残す。
fn color_of(open: &str) -> Option<String> {
    let lower = open.to_ascii_lowercase();
    let at = lower.find("color:")?;
    let rest = lower[at + "color:".len()..].trim_start();
    let hex = rest.strip_prefix('#')?;
    let digits: String = hex.chars().take(6).collect();
    if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{digits}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn two_coloured_words_on_one_line_both_survive() {
        // `find` はバイト数を返し、走査は文字数で進む。数え方を混ぜると、日本語を含む行で `span` の後まで飛び越える。
        // 飛び越えると、次の `span` の途中から文字が出る。
        let line = "ふつうの字と<span style=\"color:#D9822B\">だいだいの字</span>と、\
<span style=\"color:#0E93A8\">シアン</span>。";
        let out = to_html(&lines(line));
        assert!(out.contains("<span style=\"color:#d9822b\">だいだいの字</span>"), "{out}");
        assert!(out.contains("<span style=\"color:#0e93a8\">シアン</span>"), "{out}");
        assert!(!out.contains("e=&quot;color"), "span の途中から字が出ている: {out}");
        assert!(out.contains("と、"), "間の文字が消えている: {out}");
    }

    #[test]
    fn front_matter_is_how_a_note_describes_itself_not_something_it_says() {
        let out = to_html(&lines("---\ntitle: 週報\ntags: [仕事]\n---\n\n# 見出し\n"));
        assert!(!out.contains("title:"), "{out}");
        assert!(out.contains("見出し"), "{out}");
        // 先頭の `---` が前書きでない場合は、区切り線として扱う。
        let rule = to_html(&lines("---\n\n本文。\n"));
        assert!(rule.contains("<hr"), "{rule}");
    }

    #[test]
    fn a_colour_survives_the_escaping_and_nothing_else_does() {
        let out = to_html(&lines("ふつうと<span style=\"color:#0E93A8\">シアン</span>。"));
        assert!(out.contains("<span style=\"color:#0e93a8\">シアン</span>"), "{out}");
        // ほかの HTML は、文字として表示する。
        let out = to_html(&lines("<span onclick=\"x\">あ</span>"));
        assert!(out.contains("&lt;span"), "{out}");
        assert!(!out.contains("onclick=\"x\""), "{out}");
        // 色を指定しない `span` も、文字として表示する。
        let out = to_html(&lines("<span class=\"x\">あ</span>"));
        assert!(out.contains("&lt;span"), "{out}");
    }
    #[test]
    fn pressing_a_task_changes_that_line_and_nothing_else() {
        let text = "- [ ] 牛乳\n- [ ] 珈琲\n";
        let on = set_check(text, 1, true);
        assert_eq!(on, "- [ ] 牛乳\n- [x] 珈琲\n");
        assert_eq!(set_check(&on, 1, false), text);
        // 行番号がずれた場合や、指した行が普通の箇条書きの場合は、何も変えない。
        // 画面とファイルが食い違ったまま書き込むと、ファイルの別の行を変えるためである。
        assert_eq!(set_check(text, 9, true), text);
        assert_eq!(set_check("- ふつう\n", 0, true), "- ふつう\n");
        // 字下げは変えない
        assert_eq!(set_check("  - [ ] 中\n", 0, true), "  - [x] 中\n");
    }

    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn inline_marks_are_read_once() {
        assert_eq!(
            inline("a **b** c `d` [e](http://x) ~~f~~"),
            vec![
                Inline::Text("a ".into()),
                Inline::Bold("b".into()),
                Inline::Text(" c ".into()),
                Inline::Code("d".into()),
                Inline::Text(" ".into()),
                Inline::Link { text: "e".into(), url: "http://x".into() },
                Inline::Text(" ".into()),
                Inline::Strike("f".into()),
            ]
        );
    }

    #[test]
    fn an_unclosed_mark_stays_text() {
        // 対になっていない `*` は文字として扱う。強調の始まりとして読むと、行の残りがすべて強調になる。
        assert_eq!(inline("2 * 3 = 6"), vec![Inline::Text("2 * 3 = 6".into())]);
    }

    #[test]
    fn code_wins_over_emphasis() {
        // `` ` `` の中の `*` は文字として扱う。利用者が `*` を `` ` `` で囲むのは、文字として表示させたい場合である。
        assert_eq!(inline("`a*b*c`"), vec![Inline::Code("a*b*c".into())]);
    }

    #[test]
    fn html_in_the_source_is_shown_not_run() {
        let html = to_html(&lines("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(!html.contains("<script>"), "{html}");
    }

    #[test]
    fn a_javascript_link_is_not_a_link() {
        // README は外から来たファイルのため、`javascript:` のリンクを試す。文字は表示し、リンクにはしない。
        let html = to_html(&lines("[click](javascript:alert(1))"));
        assert!(html.contains("click"), "{html}");
        assert!(!html.contains("<a "), "{html}");
    }

    #[test]
    fn relative_links_still_work() {
        let html = to_html(&lines("[readme](docs/README.md)"));
        assert!(html.contains(r#"<a href="docs/README.md">readme</a>"#), "{html}");
    }

    #[test]
    fn a_table_keeps_its_alignment() {
        let html = to_html(&lines("| a | b |\n| :- | --: |\n| 1 | 2 |"));
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains(r#"<th style="text-align:right">b</th>"#), "{html}");
    }

    #[test]
    fn nested_lists_close_in_order() {
        let html = to_html(&lines("- one\n  - deep\n- two"));
        assert_eq!(html.matches("<ul>").count(), 2, "{html}");
        assert_eq!(html.matches("</ul>").count(), 2, "{html}");
        assert_eq!(html.matches("<li>").count(), 3, "{html}");
        assert_eq!(html.matches("</li>").count(), 3, "{html}");
    }

    #[test]
    fn a_nested_list_sits_inside_its_parent_item() {
        // `<li>one</li><ul>…</ul>` の形にしないことを確かめる。ブラウザは表示するが、入れ子が無いものとして字下げする。
        let html = to_html(&lines("- one\n  - deep"));
        let li = html.find("<li>one").unwrap();
        let ul = html[li..].find("<ul>").unwrap();
        let close = html[li..].find("</li>").unwrap();
        assert!(ul < close, "nested <ul> must come before its parent's </li>\n{html}");
    }

    #[test]
    fn a_fence_is_verbatim() {
        let html = to_html(&lines("```rust\nlet x = *p;\n```"));
        assert!(html.contains(r#"<code class="language-rust">"#), "{html}");
        assert!(html.contains("let x = *p;"), "{html}");
        // コードの中の `*` は、強調として扱わない。
        assert!(!html.contains("<em>"), "{html}");
    }

    #[test]
    fn a_list_closes_before_what_follows_it() {
        // 外側の箇条書きの `</ul>` を出さずに記録だけを消すと、後の段落が箇条書きの中に入る。
        // 後の段落が、字下げされたまま表示される。
        let html = to_html(&lines("- one\n  - deep\n- two\n\npara"));
        assert_eq!(html.matches("<ul>").count(), html.matches("</ul>").count(), "{html}");
        assert!(html.find("</ul>").unwrap() < html.find("<p>para").unwrap(), "{html}");
    }

    #[test]
    fn a_hard_wrapped_paragraph_is_one_paragraph() {
        let html = to_html(&lines("one\ntwo\n\nthree"));
        assert_eq!(html.matches("<p>").count(), 2, "{html}");
        assert!(html.contains("<p>one two</p>"), "{html}");
    }

    #[test]
    fn task_boxes_are_marked_and_carry_the_line_they_came_from() {
        let html = to_html(&lines("- [x] done\n- [ ] not"));
        assert!(html.contains("☑"), "{html}");
        assert!(html.contains("☐"), "{html}");
        // 行番号は、前書きの行も数えた値になることを確かめる。
        // 押下されたときに `markdown::set_check` へ渡し、ファイルの該当の行を変えるためである。
        assert!(html.contains("data-line=\"0\""), "{html}");
        assert!(html.contains("data-line=\"1\""), "{html}");
        let with_front = to_html(&lines("---\ntitle: x\n---\n\n- [ ] a\n"));
        assert!(with_front.contains("data-line=\"4\""), "{with_front}");
    }

    #[test]
    fn headings_get_an_anchor_to_link_to() {
        assert_eq!(slug("Usage"), "usage");
        assert_eq!(slug("Getting started!"), "getting-started");
        // 2つの空白は2つの `-` になり、間の記号は除く。GitHub の規則と同じである。README のリンクは、GitHub の規則で書かれている。
        assert_eq!(slug("v1.2 — notes (draft)"), "v12--notes-draft");
        // 日本語は残す。除くと、日本語の文書のすべての見出しが同じ空のアンカーになる。
        assert_eq!(slug("使い方"), "使い方");
        assert_eq!(slug("  trailing  "), "trailing", "the ends are trimmed first");
        assert_eq!(slug("###"), "");

        let html = to_html(&["# 使い方".to_string(), "## Getting started".to_string()]);
        assert!(html.contains("<h1 id=\"使い方\">"), "{html}");
        assert!(html.contains("<h2 id=\"getting-started\">"), "{html}");
    }
}

#[cfg(test)]
mod no_hang {
 // 表や引用に見えて、どの形にも当てはまらない行を渡しても、変換が終わることを確かめる。
    #[test]
    fn 表にならない縦棒や空白の無い引用でも止まらない() {
        for lines in [
            vec!["| a | b |"],
            vec![">quoted without space"],
            vec!["表:", "| 項目 | 値 |"],
            vec!["\t|---|"],
            vec![">>二重"],
            vec![""],
        ] {
            let v: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
            let html = super::to_html(&v);
            assert!(!html.is_empty() || v == vec![String::new()], "{lines:?}");
        }
        assert!(super::to_html(&[">メモ".to_string()]).contains("<blockquote>"));
        assert!(super::to_html(&["| a | b |".to_string()]).contains("| a | b |"));
    }
}
