//! 行の一覧に対する検索と置換（F3 のビューアの `:s/old/new/`）を行う。行を受け取り、置換する箇所の一覧と、置換後の行を返す。
//! 1件ずつ確認する置換も一括の置換も同じ一覧を使う。画面の処理を含めず、規則だけを試験できるようにしている。

use crate::search::Matcher;

/// 呼び出し側が受け入れるか飛ばすかを選ぶ、1つの置換を表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// 渡された行の一覧での、行の位置である。
    pub line: usize,
    /// 行の中の文字の範囲である。終わりの位置は含まない。
    pub start: usize,
    pub end: usize,
    /// 置き換える前の文字である。確認の画面で、置換の前後を並べて表示するために持つ。
    pub from: String,
    pub to: String,
}

/// A parsed `:s/old/new/flags` command.
#[derive(Debug, Clone)]
pub struct Substitution {
    pub matcher: Matcher,
    pub replacement: String,
    /// 置換ごとに確認する（`c`）。
    pub confirm: bool,
    /// 行の最初の一致だけでなく、すべての一致を置き換える（`g`）。
    pub global: bool,
}

/// `s/old/new/flags` か、入力欄が表示する `/old/new/flags` を読む。区切りの文字は `s` の次の文字である。
/// `/` を多く含むパターンは、`s#/usr/local#/opt#` のように別の区切りを使えば、`/` を1つずつエスケープせずに済む。
pub fn parse(input: &str) -> Result<Substitution, String> {
    let body = input.strip_prefix('s').unwrap_or(input);
    let mut chars = body.chars();
    let Some(delim) = chars.next() else {
        return Err("nothing to replace — try s/old/new/".to_string());
    };
    if delim.is_alphanumeric() || delim.is_whitespace() {
        return Err(format!("{delim:?} cannot separate the parts — try s/old/new/"));
    }
    // 前に `\` の無い区切りで分ける。`\<区切り>` は文字として残す。
    let mut parts: Vec<String> = vec![String::new()];
    let mut escaped = false;
    for c in chars {
        if escaped {
            // 区切りの前の `\` は区切りをエスケープする。ほかの文字の前の `\` は残し、`\n` などのエスケープとして後で読む。
            if c != delim {
                parts.last_mut().unwrap().push('\\');
            }
            parts.last_mut().unwrap().push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == delim {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    if parts.len() < 2 {
        return Err(format!("missing the replacement — try s{delim}old{delim}new{delim}"));
    }
    let pattern = parts[0].clone();
    let replacement = parts[1].clone();
    let flags = parts.get(2).cloned().unwrap_or_default();
    if pattern.is_empty() {
        return Err("nothing to search for".to_string());
    }
    let mut confirm = false;
    let mut global = false;
    let mut insensitive = false;
    for f in flags.chars() {
        match f {
            'c' => confirm = true,
            'g' => global = true,
            'i' => insensitive = true,
            other => return Err(format!("unknown flag {other:?} — only c, g and i")),
        }
    }
    // パターンを正規表現とみなすのは、両端を `/` で囲んだ場合（`/ORA-\d+/`・`/x/i`）だけである。
    // 閉じる `/` が無ければ文字のまま扱い、`s#/usr/local#/opt#` の `/usr/local` を、パスの文字のまま探す。
    let looks_regex = pattern.len() > 1
        && pattern.starts_with('/')
        && (pattern.ends_with('/') || pattern.ends_with("/i"));
    let matcher = if looks_regex {
        let pat = if insensitive && !pattern.ends_with("/i") {
            format!("{}i", pattern)
        } else {
            pattern
        };
        Matcher::parse(&pat)?
    } else {
        // 文字のパターンでも、置換の文字と同じエスケープを読む。読まないと、`s/\r//` が復帰文字ではなく、`\` と `r` の2文字を探すためである。
        Matcher::Literal(unescape(&pattern).to_lowercase())
    };
    Ok(Substitution { matcher, replacement: unescape(&replacement), confirm, global })
}

/// 置換のパターンの読み方（文字のまま・ワイルドカード・正規表現）を表す。
/// 正規表現の `*` は直前の文字の繰り返しを表す。「任意の文字の並び」のつもりで `*` を使う利用者のため、ワイルドカードを別に用意する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pattern {
    /// 入力したとおりの文字で照合する。記号も文字として扱う。
    #[default]
    Plain,
    /// `*` は任意の文字の並び、`?` は任意の1文字で、ほかの文字は文字自身として照合する。
    /// シェルのワイルドカードと同じ読み方である。
    Wildcard,
    /// 正規表現として読む。
    Regex,
}

/// `a*b?c` を `a.*b.c` に変え、ほかの文字はエスケープする。扱う記号は `*` と `?` の2つだけである。
/// `[...]` などの複雑な条件は、正規表現のモードで書けるため扱わない。
fn wildcard_to_regex(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() * 2);
    for c in pattern.chars() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out
}

/// 正規表現の `*` を、シェルのワイルドカードのつもりで書いた場合に、代わりのパターンを返す（`crm*ne` → `crm.*ne`）。
/// `*` の前が `.`・文字の組・グループの場合は返さない。パターンは自動では書き換えず、提案だけを返す。
pub fn star_hint(pattern: &str) -> Option<String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut found = false;
    let mut escaped = false;
    for (i, &c) in chars.iter().enumerate() {
        if escaped {
            escaped = false;
            out.push(c);
            continue;
        }
        if c == '\\' {
            escaped = true;
            out.push(c);
            continue;
        }
        if c == '*' && i > 0 {
            let before = chars[i - 1];
            // `.`・`]`・`)`・`?`・`+`・`*`・エスケープした文字の後の `*` は、
            // 利用者が正規表現として書いたと判断し、提案しない。
            let deliberate = matches!(before, '.' | ']' | ')' | '?' | '+' | '*')
                || (i >= 2 && chars[i - 2] == '\\');
            if !deliberate {
                found = true;
                out.push('.');
            }
        }
        out.push(c);
    }
    found.then_some(out)
}

/// `s/old/new/` ではなく、項目ごとの値（パターン・置換・3つの切り替え）から置換を作る。置換のバーが呼ぶ。
/// 文字のパターンも正規表現にする。大文字と小文字の区別と単語の境界は、`Matcher::Literal` では表せないためである。
pub fn from_fields(
    find: &str,
    with: &str,
    pattern: Pattern,
    case_sensitive: bool,
    word: bool,
) -> Result<Substitution, String> {
    if find.is_empty() {
        return Err("nothing to search for".to_string());
    }
    // 文字のパターンでも置換の文字と同じエスケープを読み、`\r` を復帰の文字にする。
    // 続けて、正規表現の記号として読まれないようにエスケープする。
    let body = match pattern {
        Pattern::Regex => find.to_string(),
        Pattern::Plain => regex::escape(&unescape(find)),
        Pattern::Wildcard => wildcard_to_regex(&unescape(find)),
    };
    let body = if word { format!(r"\b(?:{body})\b") } else { body };
    let re = regex::RegexBuilder::new(&body)
        .case_insensitive(!case_sensitive)
        .build()
        .map_err(|e| crate::search::shorten_regex_error(&e))?;
    Ok(Substitution {
        matcher: Matcher::Regex(re),
        replacement: unescape(with),
        confirm: false,
        // 1行のすべての一致を置き換える。行ごとに最初の1つだけを置き換えると、残りの一致を利用者が見落とすためである。
        global: true,
    })
}

/// 置換の文字のエスケープを、本当の文字に変える。入力欄には、改行やタブを直接入力できないためである。
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            // 知らないエスケープは、2文字ともそのまま残す。`\` が消えて、入力と違う文字に置き換わるのを防ぐためである。
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `lines` の中で `sub` が行う置換を、順にすべて返す。`range` は行の範囲（ビジュアル選択）で、`None` なら全体である。
/// `global` が無い場合は、vim と同じく各行の最初の一致だけを数える。
pub fn find(sub: &Substitution, lines: &[String], range: Option<(usize, usize)>) -> Vec<Hit> {
    let (lo, hi) = range.unwrap_or((0, lines.len().saturating_sub(1)));
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i < lo || i > hi {
            continue;
        }
        let ranges = sub.matcher.find_ranges(line);
        let chars: Vec<char> = line.chars().collect();
        for (start, end) in ranges {
            let from: String = chars[start..end.min(chars.len())].iter().collect();
            out.push(Hit {
                line: i,
                start,
                end,
                to: expand(sub, &from),
                from,
            });
            if !sub.global {
                break;
            }
        }
    }
    out
}

/// 1つの一致に対する置換後の文字を返す。正規表現の組の参照（`$1`・`$name`）は、一致した文字に置き換える。文字の検索には組が無いため、置換をそのまま使う。
/// 組の参照は単語の終わりまで続くため、`$2_` は `2_` という名前の組になる。後ろに英数字か `_` が続く場合は `${2}_` と書く。
fn expand(sub: &Substitution, matched: &str) -> String {
    match &sub.matcher {
        Matcher::Literal(_) => sub.replacement.clone(),
        Matcher::Regex(re) => match re.captures(matched) {
            Some(caps) => {
                let mut out = String::new();
                caps.expand(&sub.replacement, &mut out);
                out
            }
            None => sub.replacement.clone(),
        },
    }
}

/// `hits` の置換を `lines` に適用し、新しい行を返す。前の置換で後ろの位置がずれないよう、各行の後ろの置換から適用する。
/// 改行を含む置換は、行を分ける。`s/;/;\n/g` で、`;` ごとに改行できるようにするためである。
pub fn apply(lines: &[String], hits: &[Hit]) -> Vec<String> {
    let mut out: Vec<String> = lines.to_vec();
    let mut by_line: std::collections::BTreeMap<usize, Vec<&Hit>> = Default::default();
    for h in hits {
        by_line.entry(h.line).or_default().push(h);
    }
    for (line, mut group) in by_line {
        let Some(text) = out.get(line) else { continue };
        group.sort_by_key(|h| std::cmp::Reverse(h.start));
        let mut chars: Vec<char> = text.chars().collect();
        for h in group {
            if h.start > chars.len() || h.end > chars.len() {
                continue;
            }
            let tail: Vec<char> = chars[h.end..].to_vec();
            chars.truncate(h.start);
            chars.extend(h.to.chars());
            chars.extend(tail);
        }
        out[line] = chars.into_iter().collect();
    }
    // 置換が改行を入れた場合は、行に分け直す。一覧の1つの文字列を、常に1行にするためである。
    if out.iter().any(|l| l.contains('\n')) {
        out = out.iter().flat_map(|l| l.split('\n').map(str::to_string)).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    /// 置換のバーの3つの切り替えを確かめる。文字の検索は大文字と小文字を区別せず、単語の境界も扱わないため、`s/old/new/` では表せない。
    #[test]
    fn from_fields_says_what_the_switches_mean() {
        let run = |pat: &str, with: &str, re: Pattern, cs: bool, w: bool, lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
            let sub = from_fields(pat, with, re, cs, w).unwrap();
            let hits = find(&sub, &lines, None);
            apply(&lines, &hits)
        };
        // 指定が無ければ大文字と小文字を区別せず、行のすべての一致を置き換える。
        assert_eq!(run("cat", "dog", Pattern::Plain, false, false, &["cat CAT"]), vec!["dog dog"]);
        assert_eq!(run("cat", "dog", Pattern::Plain, true, false, &["cat CAT"]), vec!["dog CAT"]);
        // 単語全体だけに一致する。
        assert_eq!(run("cat", "dog", Pattern::Plain, false, true, &["cat cattle"]), vec!["dog cattle"]);
        // 文字のパターンは、記号も含めて文字として照合する。
        assert_eq!(run("a.c", "x", Pattern::Plain, false, false, &["a.c abc"]), vec!["x abc"]);
        // 正規表現のパターンは、正規表現として照合する。
        assert_eq!(run(r"a.c", "x", Pattern::Regex, false, false, &["a.c abc"]), vec!["x x"]);
        // パターンと置換の両方で、エスケープを読む。
        assert_eq!(run(r"\t", " ", Pattern::Plain, false, false, &["a\tb"]), vec!["a b"]);
        assert_eq!(run("b", r"\tb", Pattern::Plain, false, false, &["ab"]), vec!["a\tb"]);
        // 空のパターンはエラーにし、すべてに一致させない。
        assert!(from_fields("", "x", Pattern::Plain, false, false).is_err());
        // 壊れた正規表現は、文字として照合せずにエラーにする。
        assert!(from_fields("(", "x", Pattern::Regex, false, false).is_err());
    }

    /// 正規表現の `*` は直前の文字の繰り返しのため、`crm*ne` は `crmaine` に一致しないことを確かめる。
    /// 一致させるには、`crm.*ne` と書く。
    #[test]
    fn a_star_repeats_the_thing_before_it() {
        let lines = vec!["crmaine".to_string()];
        let hit = |pat: &str| {
            let sub = from_fields(pat, "x", Pattern::Regex, false, false).unwrap();
            !find(&sub, &lines, None).is_empty()
        };
        assert!(!hit("crm*ne"), "zero-or-more m, then ne — crmaine has aine");
        assert!(hit("crm.*ne"));
        assert!(hit("crm.+ne"));
        assert!(hit("crmm*aine"), "and the star does what it says on the tin");
        // 代わりのパターンの提案は、役に立つ場合だけ出す。
        assert!(star_hint("crm*ne").is_some());
        assert!(star_hint("crm.*ne").is_none(), "already a wildcard");
        assert!(star_hint(r"crm\w*ne").is_none(), "a class, repeated on purpose");
        assert!(star_hint("(ab)*c").is_none(), "a group, repeated on purpose");
        assert!(star_hint("plain").is_none());
    }

    /// ワイルドカードのモードでは、`*` が任意の文字の並びに一致することを確かめる。
    /// 正規表現のモードの `*` は、`\d*` や `(ab)*` のように直前の繰り返しのままにする。
    #[test]
    fn wildcards_mean_what_a_shell_means_by_them() {
        let lines: Vec<String> =
            ["crmaine", "crmne", "crmXne", "crm*ne"].iter().map(|s| s.to_string()).collect();
        let hit = |pat: &str, mode: Pattern| {
            let sub = from_fields(pat, "x", mode, false, false).unwrap();
            find(&sub, &lines, None).iter().map(|h| h.line).collect::<Vec<_>>()
        };
        // `*` は空も含めて任意の文字の並びである。
        assert_eq!(hit("crm*ne", Pattern::Wildcard), vec![0, 1, 2, 3]);
        // `?` はちょうど1文字である。
        assert_eq!(hit("crm?ne", Pattern::Wildcard), vec![2, 3]);
        // 正規表現のモードは、同じ文字を違う意味で読む。
        assert_eq!(hit("crm*ne", Pattern::Regex), vec![1]);
        // ほかの文字は文字自身で、`.` は `.` に一致する。
        let dots: Vec<String> = vec!["a.c".to_string(), "abc".to_string()];
        let sub = from_fields("a.c", "x", Pattern::Wildcard, false, false).unwrap();
        assert_eq!(find(&sub, &dots, None).len(), 1, "the literal a.c only");
    }

    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn run(cmd: &str, src: &[&str]) -> Vec<String> {
        let sub = parse(cmd).expect("parses");
        let l = lines(src);
        let hits = find(&sub, &l, None);
        apply(&l, &hits)
    }

    #[test]
    fn literal_replace_honours_the_global_flag() {
        // `g` が無い場合は、vim と同じく各行の最初の一致だけを置き換える。
        assert_eq!(run("s/a/X/", &["banana", "apple"]), lines(&["bXnana", "Xpple"]));
        assert_eq!(run("s/a/X/g", &["banana"]), lines(&["bXnXnX"]));
        // 文字のパターンは、cian のほかの検索と同じく大文字と小文字を区別しない。
        assert_eq!(run("s/ABC/x/", &["abcabc"]), lines(&["xabc"]));
    }

    #[test]
    fn regex_replace_expands_capture_groups() {
        assert_eq!(
            run(r"s#/(\w+)-(\d+)/#${2}_${1}#g", &["/ORA-600/ and /ORA-7445/"]),
            lines(&["/600_ORA/ and /7445_ORA/"]),
        );
        // 括弧の無い組の参照は、後ろの英数字を名前に含める。`$2_` は存在しない組を指し、空になる。
        assert_eq!(run(r"s#/(a)(b)/#$2$1#", &["ab"]), lines(&["ba"]), "plain refs still work");
        // 大文字と小文字を区別しない正規表現は、`/…/i` か、コマンドの `i` のフラグで書く。
        assert_eq!(run("s#/error/i#OK#g", &["Error ERROR error"]), lines(&["OK OK OK"]));
        assert_eq!(run("s#/error/#OK#gi", &["Error ERROR"]), lines(&["OK OK"]));
    }

    /// 改行の文字をそろえる置換を確かめる。`\r` は入力できないため、エスケープで表す。
    #[test]
    fn crlf_becomes_lf() {
        let src = lines(&["one\r", "two\r", "three"]);
        let sub = parse(r"s/\r//g").unwrap();
        let hits = find(&sub, &src, None);
        assert_eq!(hits.len(), 2, "only the two carriage returns");
        assert_eq!(apply(&src, &hits), lines(&["one", "two", "three"]));
    }

    /// 改行を含む置換が、行を分けることを確かめる。
    #[test]
    fn a_newline_in_the_replacement_splits_the_line() {
        assert_eq!(run(r"s/;/;\n/g", &["a;b;c"]), lines(&["a;", "b;", "c"]));
    }

    /// 1行の複数の一致が互いの位置をずらさないことと、選択の範囲の外の行を変えないことを確かめる。
    #[test]
    fn overlapping_offsets_and_ranges_stay_correct() {
        // 置換が一致より長いため、左から適用すると、同じ行の後ろの位置がすべてずれる。
        assert_eq!(run("s/x/LONGER/g", &["x-x-x"]), lines(&["LONGER-LONGER-LONGER"]));

        let src = lines(&["a", "a", "a"]);
        let sub = parse("s/a/b/g").unwrap();
        let hits = find(&sub, &src, Some((1, 1)));
        assert_eq!(apply(&src, &hits), lines(&["a", "b", "a"]), "only the selected line");
    }

    #[test]
    fn a_custom_delimiter_saves_escaping_every_slash() {
        assert_eq!(
            run("s#/usr/local#/opt#", &["/usr/local/bin"]),
            lines(&["/opt/bin"]),
        );
        // パターンの中でエスケープした区切りも動く。
        assert_eq!(run(r"s/a\/b/X/", &["a/b/c"]), lines(&["X/c"]));
    }

    #[test]
    fn bad_input_is_refused_with_a_reason() {
        for bad in ["s/only-one-part", "s", "sxaxbx", "s/a/b/z"] {
            assert!(parse(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(parse("s#/[unclosed/#x#").is_err(), "a broken regex is refused");
        // `/` で囲まない場合、同じ `[unclosed` は文字として扱い、エラーにしない。ファイル名の括弧をエスケープせずに済むためである。
        assert!(parse("s/[unclosed/x/").is_ok(), "an unwrapped pattern is literal");
        // 存在するフラグは、すべて読める。
        for good in ["s/a/b/", "s/a/b/g", "s/a/b/c", "s/a/b/gci", "s#a#b#g"] {
            assert!(parse(good).is_ok(), "{good:?} should parse");
        }
    }
}
