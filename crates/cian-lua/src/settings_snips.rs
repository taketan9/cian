//! 設定画面から、`init.lua` の `cian.snippets{ … }` のスニペットを追加・変更・削除する。
//! `enter` と `confirm` は既定と違う場合と、もとから書いてあった場合だけ書き出す。

use std::path::PathBuf;

use crate::settings_edit::live_block;
use crate::settings_list::{entries_in, field_of, quote, quote_block};

/// スニペットの1つを表す。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snip {
    pub name: String,
    pub cmd: String,
    /// 送った直後に実行するかを持つ。既定は `true` である。
    pub enter: bool,
    /// 送る前に確認するかを持つ。既定は `false` である。
    pub confirm: bool,
    /// もとの行に `enter` / `confirm` が書いてあったかを表す。書いてあった値は
    /// 既定と同じでも書き戻す。
    pub wrote_enter: bool,
    pub wrote_confirm: bool,
}

/// `cian.snippets{ … }` の中身の行範囲である。
fn snips_span(lines: &[String]) -> Option<(usize, usize)> {
    live_block(lines, "snippets")
}

fn snip_entries(lines: &[String]) -> Vec<(usize, usize)> {
    match snips_span(lines) {
        Some((start, end)) => entries_in(lines, start, end),
        None => Vec::new(),
    }
}

/// 書いてあるスニペットを、書いてある順に返す。
pub fn snips_in(text: &str) -> Vec<Snip> {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    snip_entries(&lines)
        .into_iter()
        .map(|(from, to)| {
            let enter = field_of(&lines, from, to, "enter");
            let confirm = field_of(&lines, from, to, "confirm");
            Snip {
                name: field_of(&lines, from, to, "name"),
                cmd: field_of(&lines, from, to, "cmd"),
                // 書いていなければ既定の値を使う。
                enter: enter.is_empty() || enter == "true",
                confirm: confirm == "true",
                wrote_enter: !enter.is_empty(),
                wrote_confirm: !confirm.is_empty(),
            }
        })
        .filter(|s| !s.cmd.is_empty())
        .collect()
}

/// スニペット1つを、表の1項目の Lua に変換する。
fn render(s: &Snip, indent: &str) -> String {
    // `cmd` だけは長括弧 `[[ … ]]` のまま書き戻す。`\n` を使った1行の文字列に変えると、
    // 設定画面で別の項目を1つ直しただけで、複数行のコマンドの見た目が変わるためである。
    let mut parts =
        vec![format!("name = {}", quote(&s.name)), format!("cmd = {}", quote_block(&s.cmd))];
    // 既定と違う場合と、もとから書いてあった場合だけ書き出す。
    if !s.enter || s.wrote_enter {
        parts.push(format!("enter = {}", s.enter));
    }
    if s.confirm || s.wrote_confirm {
        parts.push(format!("confirm = {}", s.confirm));
    }
    format!("{indent}{{ {} }},", parts.join(", "))
}

/// `name` のスニペットを追加・変更・削除する。`row` が `None` なら削除する。
pub fn set_snip_in(text: &str, name: &str, row: Option<&Snip>) -> String {
    let (nl, mut lines) = crate::settings_edit::split_lines(text);
    let trailing = lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing {
        lines.pop();
    }

    let found = snip_entries(&lines)
        .into_iter()
        .find(|&(from, to)| field_of(&lines, from, to, "name") == name);

    match (row, found) {
        (Some(r), Some((from, to))) => {
            let indent =
                lines[from][..lines[from].len() - lines[from].trim_start().len()].to_string();
            lines.splice(from..=to, [render(r, &indent)]);
        }
        (None, Some((from, to))) => {
            lines.drain(from..=to);
        }
        (Some(r), None) => match snips_span(&lines) {
            Some((start, end)) => {
                let indent = lines
                    .get(start + 1)
                    .map(|l| l[..l.len() - l.trim_start().len()].to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "  ".to_string());
                lines.insert(end, render(r, &indent));
            }
            None => {
                if !lines.iter().any(|l| l.trim() == crate::settings_edit::ADDED_HEAD) {
                    if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                        lines.push(String::new());
                    }
                    lines.push(crate::settings_edit::ADDED_HEAD.to_string());
                }
                lines.push("cian.snippets {".to_string());
                lines.push(render(r, "  "));
                lines.push("}".to_string());
            }
        },
        (None, None) => {}
    }

    let mut out = lines.join(nl);
    if trailing {
        out.push_str(nl);
    }
    out
}

/// 読む場所と書く場所を返す。スニペットには分割ファイルが無いため、どちらも `init.lua` である。
pub fn snip_files() -> (Option<PathBuf>, Option<PathBuf>) {
    let read = crate::config_read_path("init.lua").filter(|p| {
        std::fs::read_to_string(p)
            .map(|t| {
                let lines: Vec<String> = t.lines().map(|l| l.to_string()).collect();
                live_block(&lines, "snippets").is_some()
            })
            .unwrap_or(false)
    });
    (read, crate::config_write_path("init.lua"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SN: &str = "\
-- 見本のつもり
cian.snippets {
  { name = \"ログ\", cmd = \"tail -f /var/log/messages\" },
  { name = \"再起動\", cmd = \"systemctl restart app\", confirm = true },
  { name = \"下書き\", cmd = \"docker ps -a\", enter = false },
}
";

    #[test]
    fn reads_what_is_written_including_the_defaults() {
        let got = snips_in(SN);
        assert_eq!(got.len(), 3, "{got:#?}");
        assert_eq!(got[0].name, "ログ");
        assert_eq!(got[0].cmd, "tail -f /var/log/messages");
        // 書いていなければ既定の値（送った直後に実行し、確認しない）になる。
        assert!(got[0].enter && !got[0].confirm);
        assert!(!got[0].wrote_enter && !got[0].wrote_confirm);
        assert!(got[1].confirm && got[1].wrote_confirm);
        assert!(!got[2].enter && got[2].wrote_enter);
    }

    /// 長括弧で書いた複数行の `cmd` を、設定画面が全行読めることを確かめる。
    /// 1行目だけを読むと、設定画面には `[[` だけが表示されるためである。
    #[test]
    fn a_long_bracket_command_is_read_whole() {
        const LONG: &str = "\
cian.snippets {
  { name = \"hoge\", cmd = [[
export hoge=hoge
sqplus /nolog
connect GKSUSR/GKSUSR@db01
]] },
}
";
        let got = snips_in(LONG);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert_eq!(
            got[0].cmd,
            "export hoge=hoge\nsqplus /nolog\nconnect GKSUSR/GKSUSR@db01\n",
            "長括弧の中身をそのまま: {:?}", got[0].cmd
        );
    }

    /// 読んで書き戻して再び読み、複数行の `cmd` が長括弧のまま残ることを確かめる。
    /// `"…\n…"` の1行に変えると、利用者が変えていない項目の見た目まで変わるためである。
    #[test]
    fn a_multi_line_command_survives_the_round_trip() {
        const LONG: &str = "\
cian.snippets {
  { name = \"hoge\", cmd = [[
one
two
]] },
}
";
        let row = snips_in(LONG)[0].clone();
        let out = set_snip_in(LONG, "hoge", Some(&row));
        assert!(out.contains("[["), "長括弧のまま書き戻す: {out}");
        assert!(!out.contains("\\n"), "1行の文字列に変えない: {out}");
        let again = snips_in(&out);
        assert_eq!(again[0].cmd, row.cmd, "往復して同じ: {out}");
    }

    /// 値の中に `]]` があっても、`=` を足した長括弧で正しく囲む。
    #[test]
    fn a_command_holding_the_closing_bracket_still_closes() {
        let mut row = snips_in(SN)[0].clone();
        row.cmd = "echo a]]b\necho c".into();
        let out = set_snip_in(SN, "ログ", Some(&row));
        let again = snips_in(&out);
        assert_eq!(again[0].cmd, "echo a]]b\necho c", "{out}");
    }

    #[test]
    fn a_written_default_is_kept_when_the_row_is_edited() {
        let mut row = snips_in(SN)[2].clone();
        row.enter = true; // 既定と同じ値に戻した
        let out = set_snip_in(SN, "下書き", Some(&row));
        assert!(out.contains("enter = true"), "書いてあったので書き戻す: {out}");
        // もとから書いていない項目は、既定の値でも書き足さない。
        let mut plain = snips_in(SN)[0].clone();
        plain.cmd = "tail -f /var/log/syslog".into();
        let out2 = set_snip_in(SN, "ログ", Some(&plain));
        assert!(out2.contains("{ name = \"ログ\", cmd = \"tail -f /var/log/syslog\" },"), "{out2}");
    }

    #[test]
    fn a_new_snippet_lands_inside_the_block() {
        let row = Snip { name: "空き".into(), cmd: "df -h".into(), enter: true, ..Default::default() };
        let out = set_snip_in(SN, "空き", Some(&row));
        assert_eq!(snips_in(&out).len(), 4, "{out}");
        assert!(out.contains("  { name = \"空き\", cmd = \"df -h\" },\n}"), "{out}");
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
    }

    #[test]
    fn removing_takes_the_whole_entry() {
        let out = set_snip_in(SN, "再起動", None);
        let got = snips_in(&out);
        assert_eq!(got.len(), 2, "{out}");
        assert!(!out.contains("systemctl"), "{out}");
        assert!(out.contains("-- 見本のつもり"), "{out}");
    }

    #[test]
    fn the_first_snippet_writes_a_whole_block() {
        let row = Snip { name: "空き".into(), cmd: "df -h".into(), enter: true, ..Default::default() };
        let out = set_snip_in("-- 何も無い\n", "空き", Some(&row));
        assert!(out.contains(crate::settings_edit::ADDED_HEAD), "{out}");
        assert!(out.contains("cian.snippets {\n  { name = \"空き\", cmd = \"df -h\" },\n}"), "{out}");
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        assert_eq!(snips_in(&out).len(), 1);
    }

    /// `confirm = true` のスニペットを、書き戻しで `confirm` の無いものに変えない。
    #[test]
    fn confirm_survives_a_round_trip() {
        let mut out = SN.to_string();
        for s in snips_in(SN) {
            out = set_snip_in(&out, &s.name, Some(&s));
        }
        let got = snips_in(&out);
        assert_eq!(got.len(), 3, "{out}");
        assert!(got[1].confirm, "{out}");
        assert!(!got[2].enter, "{out}");
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
    }

    /// 引用符とバックスラッシュを含むコマンドも、書き込んで読み直せる。
    #[test]
    fn a_command_with_quotes_survives() {
        let row = Snip {
            name: "探す".into(),
            cmd: r#"grep -r "foo\bar" /var"#.into(),
            enter: true,
            ..Default::default()
        };
        let out = set_snip_in(SN, "探す", Some(&row));
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        assert_eq!(snips_in(&out).last().unwrap().cmd, r#"grep -r "foo\bar" /var"#);
    }

    /// 複数行のコマンドを書き戻すと、Lua として読めて、読み直すと同じコマンドが戻ることを確かめる。
    /// 生の改行を `"…"` に入れると、Lua が `unfinished string` のエラーで読めなくなるためである。
    #[test]
    fn a_multi_line_command_survives() {
        let cmd = "cd /var/log\ntail -f messages";
        let row = Snip { name: "追う".into(), cmd: cmd.into(), enter: true, ..Default::default() };
        let out = set_snip_in(SN, "追う", Some(&row));
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        // 書き出した `cmd` は長括弧であり、エスケープした1行に畳まれていない。
        assert!(out.contains("cmd = [[\ncd /var/log\ntail -f messages]]"), "{out}");
        // 読み直すと、もとの複数行である。
        let back = snips_in(&out);
        assert_eq!(back.last().unwrap().cmd, cmd, "{out}");
    }

    /// バックスラッシュを含む複数行のコマンドも、書き込んで読み直せる。
    #[test]
    fn tabs_and_backslashes_survive() {
        let cmd = "awk -F'\\t' '{print $1}'\nwc -l";
        let row = Snip { name: "数える".into(), cmd: cmd.into(), enter: true, ..Default::default() };
        let out = set_snip_in(SN, "数える", Some(&row));
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        assert_eq!(snips_in(&out).last().unwrap().cmd, cmd, "{out}");
    }

    #[test]
    fn crlf_stays_crlf() {
        let text = SN.replace('\n', "\r\n");
        let mut row = snips_in(&text)[0].clone();
        row.cmd = "tail -n 100 /var/log/messages".into();
        let out = set_snip_in(&text, "ログ", Some(&row));
        assert!(!out.contains("\n\n"), "{out:?}");
        assert_eq!(out.matches("\r\n").count(), text.matches("\r\n").count());
    }
}
