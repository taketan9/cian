//! パターンで名前を一括で変える。`s/正規表現/置換/フラグ` は置換、ほかの形は `{name}`・`{ext}`・`{n}` を値に置き換えるテンプレートである。
//! `rename` は新しい名前の文字列を作るだけで、ファイルの名前は呼び出し側が確認を経て変える。

use anyhow::{bail, Result};
use regex::Regex;

/// `{n}` の連番の始まりと増やし方を持つ。
#[derive(Debug, Clone, Copy)]
pub struct Numbering {
    pub start: i64,
    pub step: i64,
}

impl Default for Numbering {
    fn default() -> Self {
        Numbering { start: 1, step: 1 }
    }
}

/// 読み取ったパターンである。名前ごとに [`apply`] で適用する。
pub enum Plan {
    Subst { re: Regex, rep: String, all: bool },
    Template(String),
}

/// パターンの文字列を [`Plan`] に読み取る。`s///` の書き方や正規表現が誤っている場合はエラーを返す。
/// 呼び出し側は、名前の一覧を表示する前にエラーを利用者に伝える。
pub fn parse(pattern: &str) -> Result<Plan> {
    if let Some(rest) = pattern.strip_prefix("s/") {
        // 前に `\` の無い `/` で区切る。`\/` は文字の `/` として扱う。
        let parts = split_unescaped(rest, '/');
        if parts.len() < 2 || parts.len() > 3 {
            bail!("置換は s/正規表現/置換後/[フラグ] の形で書きます");
        }
        let flags = parts.get(2).map(String::as_str).unwrap_or("");
        let all = flags.contains('g');
        let ci = flags.contains('i');
        for f in flags.chars() {
            if f != 'g' && f != 'i' {
                bail!("使えないフラグです: '{}'（使えるのは g と i です）", f);
            }
        }
        let pat = if ci { format!("(?i){}", parts[0]) } else { parts[0].clone() };
        let re = Regex::new(&pat).map_err(|e| anyhow::anyhow!("正規表現が誤っています: {}", e))?;
        Ok(Plan::Subst { re, rep: parts[1].clone(), all })
    } else {
        if pattern.trim().is_empty() {
            bail!("改名のパターンが空です");
        }
        Ok(Plan::Template(pattern.to_string()))
    }
}

/// 一括の中で `index` 番目（0 始まり）にある `name`（拡張子を含む）の、新しい名前を返す。
pub fn apply(plan: &Plan, name: &str, index: usize, num: Numbering) -> String {
    match plan {
        Plan::Subst { re, rep, all } => {
            if *all {
                re.replace_all(name, rep.as_str()).into_owned()
            } else {
                re.replace(name, rep.as_str()).into_owned()
            }
        }
        Plan::Template(t) => {
            let (stem, ext) = split_ext(name);
            let counter = num.start + (index as i64) * num.step;
            expand_template(t, stem, ext, counter)
        }
    }
}

/// パターンを読み取り、名前の一覧すべてに適用する。入力1つに新しい名前を1つ、同じ順で返す。
pub fn plan_batch(pattern: &str, names: &[String], num: Numbering) -> Result<Vec<String>> {
    let plan = parse(pattern)?;
    Ok(names.iter().enumerate().map(|(i, n)| apply(&plan, n, i, num)).collect())
}

/// ファイル名を、名前の部分と拡張子（点を除く）に分ける。先頭の点は名前の部分に含める。
/// `.bashrc` のような名前を、cian のほかの部分と同じく拡張子なしとして扱うためである。
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// Expand `{name}`, `{ext}`, `{n}` / `{n<width>}` in a template.
fn expand_template(t: &str, stem: &str, ext: &str, counter: i64) -> String {
    let mut out = String::with_capacity(t.len() + 8);
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(close) = t[i..].find('}') {
                let token = &t[i + 1..i + close];
                if let Some(rep) = expand_token(token, stem, ext, counter) {
                    out.push_str(&rep);
                    i += close + 1;
                    continue;
                }
            }
        }
        // `{…}` として展開できない場合は、文字をそのまま出力に足す。
        let ch = t[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// `{…}` の1つを展開する。使えない名前の場合は `None` を返し、呼び出し側が文字のまま残す。
fn expand_token(token: &str, stem: &str, ext: &str, counter: i64) -> Option<String> {
    match token {
        "name" => Some(stem.to_string()),
        "ext" => Some(ext.to_string()),
        "n" => Some(counter.to_string()),
        _ => {
            // `n<桁数>` は、連番を桁数まで0で埋めて返す。
            let width = token.strip_prefix('n')?.parse::<usize>().ok()?;
            if counter < 0 {
                Some(format!("-{:0>width$}", (-counter).to_string(), width = width))
            } else {
                Some(format!("{:0>width$}", counter, width = width))
            }
        }
    }
}

/// `s` を `sep` で区切る。`\<sep>` は区切りではなく文字として扱う。
fn split_unescaped(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(&next) = chars.peek() {
                if next == sep {
                    cur.push(sep);
                    chars.next();
                    continue;
                }
            }
            cur.push('\\');
        } else if c == sep {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn template_numbering_and_parts() {
        let out = plan_batch("{name}_{n3}.{ext}", &names(&["a.txt", "b.log"]), Numbering::default()).unwrap();
        assert_eq!(out, vec!["a_001.txt", "b_002.log"]);
    }

    #[test]
    fn template_custom_start_and_step() {
        let out = plan_batch("img{n}.jpg", &names(&["x.png", "y.png", "z.png"]), Numbering { start: 10, step: 5 }).unwrap();
        assert_eq!(out, vec!["img10.jpg", "img15.jpg", "img20.jpg"]);
    }

    #[test]
    fn dotfile_has_no_extension() {
        let out = plan_batch("{name}-{ext}", &names(&[".bashrc"]), Numbering::default()).unwrap();
        assert_eq!(out, vec![".bashrc-"]);
    }

    #[test]
    fn substitution_first_and_global() {
        let first = plan_batch("s/o/0/", &names(&["foo.txt"]), Numbering::default()).unwrap();
        assert_eq!(first, vec!["f0o.txt"]);
        let all = plan_batch("s/o/0/g", &names(&["foo.txt"]), Numbering::default()).unwrap();
        assert_eq!(all, vec!["f00.txt"]);
    }

    #[test]
    fn substitution_captures_and_case_insensitive() {
        // 置換で番号の参照を `${2}` と括弧つきで書く。`$2_` と書くと、正規表現が `2_` という名前の組として読むためである。
        let out = plan_batch(r"s/(\d+)-(\w+)/${2}_${1}/", &names(&["12-report.pdf"]), Numbering::default()).unwrap();
        assert_eq!(out, vec!["report_12.pdf"]);
        let ci = plan_batch("s/img/photo/i", &names(&["IMG_1.jpg"]), Numbering::default()).unwrap();
        assert_eq!(ci, vec!["photo_1.jpg"]);
    }

    #[test]
    fn bad_patterns_error() {
        assert!(parse("s/[/x/").is_err(), "bad regex");
        assert!(parse("s/only-two/").is_ok(), "two fields ok");
        assert!(parse("s/a/b/z").is_err(), "unknown flag");
        assert!(parse("").is_err(), "empty");
    }

    #[test]
    fn escaped_slash_in_substitution() {
        let out = plan_batch(r"s/a/x\/y/", &names(&["a.txt"]), Numbering::default()).unwrap();
        assert_eq!(out, vec!["x/y.txt"]);
    }
}
