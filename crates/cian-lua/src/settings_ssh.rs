//! 設定画面から、`cian.ssh{ hosts = { … } }` のホストを名前で探し、1件ずつ追加・変更・削除する。
//! `users` は設定画面では変更させず、書いてある文字のまま書き戻す。鍵やパスワードの指定を失わないためである。

use std::path::{Path, PathBuf};

use crate::settings_edit::{braces, live_block};
use crate::settings_list::{field_of, quote, quote_block};

/// 設定画面の一覧に表示する、ホストの1件である。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostRow {
    pub name: String,
    pub host: String,
    /// ポート番号である。設定に無ければ空になる。
    pub port: String,
    pub notes: String,
    /// `users = …` を書いてある文字のまま持つ。設定画面は表示するだけで書き換えない。
    /// 書き換えると、鍵やパスワードの書き方が失われるためである。
    pub users: String,
}

/// 書き込む先のファイルを、どちらのファイルに `cian.ssh{}` があるかだけで決める。
/// ファイルを読まない関数に分けてあるのは、試験から呼べるようにするためである。
pub fn pick_target(ssh_has_block: bool, init_has_block: bool) -> &'static str {
    if ssh_has_block {
        "ssh.lua"
    } else if init_has_block {
        // 利用者が `init.lua` に書いたホストを、別のファイルへ移さない。
        "init.lua"
    } else {
        // どちらにも無ければ、SSH ホスト用に分けた `ssh.lua` に書く（無ければ作る）。
        "ssh.lua"
    }
}

/// `cian.ssh{ hosts = { … } }` を読む場所と書く場所を返す。
/// 読む場所が `None` なら、ホストはまだどのファイルにも書かれていない。
pub fn ssh_files() -> (Option<PathBuf>, Option<PathBuf>) {
    let has = |name: &str| {
        crate::config_read_path(name)
            .and_then(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
            .map(|(p, t)| {
                let lines: Vec<String> = t.lines().map(|l| l.to_string()).collect();
                (p, live_block(&lines, "ssh").is_some())
            })
    };
    for name in [pick_target(true, false), "init.lua"] {
        if let Some((p, true)) = has(name) {
            // 読んだファイルと同じファイルへ書き戻す。`config_write_path` は
            // ポータブル構成で場所が変わり、読む場所と違うファイルを返すことがあるためである。
            return (Some(p.clone()), Some(p));
        }
    }
    // どちらにも無ければ `ssh.lua` に書く。cian は `ssh.lua` を
    // `init.lua` の直後に読む（`SPLIT_CONFIG_FILES`）。
    (None, crate::config_write_path(pick_target(false, false)))
}

/// `ssh.lua` を新しく作るときに、先頭に書く見出しを返す。
/// 見出しは、ファイルの用途と、手で直してよいことを利用者に説明する。
pub fn ssh_head() -> String {
    format!(
        "-- ssh.lua — SSH ホストの設定ファイルです。cian は init.lua に続けて読み込みます。\n\
         --\n\
         -- パスワードを書く場合は、`chmod 600 ssh.lua` でほかの利用者が読めないようにしてください。\n\
         \n\
         {}\n",
        crate::settings_edit::ADDED_HEAD,
    )
}

/// 新しく作った `ssh.lua` を、所有者だけが読み書きできる権限（0o600）にする。パスワードを書けるファイルのためである。
/// Windows には Unix の権限の仕組みが無いため、Unix でだけ設定する。
pub fn tighten(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// `hosts = {` の中身の行範囲（`{` の行と `}` の行）を返す。
fn hosts_span(lines: &[String]) -> Option<(usize, usize)> {
    let (from, to) = live_block(lines, "ssh")?;
    let start = (from..=to).find(|&i| {
        let t = lines[i].trim_start();
        !t.starts_with("--") && t.starts_with("hosts") && t.contains('{')
    })?;
    let mut depth = 0i32;
    for (j, l) in lines.iter().enumerate().take(to + 1).skip(start) {
        depth += braces(l);
        if depth <= 0 {
            return Some((start, j));
        }
    }
    None
}




/// `hosts = { … }` の中に並ぶ各項目の行範囲を返す。
fn ssh_entries(lines: &[String]) -> Vec<(usize, usize)> {
    match hosts_span(lines) {
        Some((start, end)) => crate::settings_list::entries_in(lines, start, end),
        None => Vec::new(),
    }
}

/// 書いてあるホストを、書いてある順に返す。
pub fn hosts_in(text: &str) -> Vec<HostRow> {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    ssh_entries(&lines)
        .into_iter()
        .map(|(from, to)| HostRow {
            name: field_of(&lines, from, to, "name"),
            host: field_of(&lines, from, to, "host"),
            port: field_of(&lines, from, to, "port"),
            notes: field_of(&lines, from, to, "notes"),
            users: field_of(&lines, from, to, "users"),
        })
        .filter(|h| !h.name.is_empty() || !h.host.is_empty())
        .collect()
}


/// ホスト1件を、表の1項目の Lua に変換する。`users` は受け取った文字のまま書く。
fn render(h: &HostRow, indent: &str) -> String {
    let mut parts = vec![format!("name = {}", quote(&h.name)), format!("host = {}", quote(&h.host))];
    if !h.port.trim().is_empty() {
        parts.push(format!("port = {}", h.port.trim()));
    }
    if !h.users.trim().is_empty() {
        parts.push(format!("users = {}", h.users.trim()));
    }
    if !h.notes.trim().is_empty() {
        // メモは複数行で書けるため、スニペットのコマンドと同じく長括弧で書き出す。
        parts.push(format!("notes = {}", quote_block(&h.notes)));
    }
    format!("{indent}{{ {} }},", parts.join(", "))
}

/// `name` のホストを追加・変更・削除する。同じ名前があればその項目だけを書き直し、無ければ表の末尾に足す。
/// `row` が `None` なら項目の行を消す。コメントに戻すと、消したホストが一覧に残るためである。
pub fn set_host_in(text: &str, name: &str, row: Option<&HostRow>) -> String {
    let (nl, mut lines) = crate::settings_edit::split_lines(text);
    let trailing = lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing {
        lines.pop();
    }

    let found = ssh_entries(&lines)
        .into_iter()
        .find(|&(from, to)| field_of(&lines, from, to, "name") == name);

    match (row, found) {
        (Some(r), Some((from, to))) => {
            let indent = lines[from][..lines[from].len() - lines[from].trim_start().len()].to_string();
            lines.splice(from..=to, [render(r, &indent)]);
        }
        (None, Some((from, to))) => {
            lines.drain(from..=to);
        }
        (Some(r), None) => match hosts_span(&lines) {
            Some((start, end)) => {
                let indent = lines
                    .get(start + 1)
                    .map(|l| l[..l.len() - l.trim_start().len()].to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "    ".to_string());
                lines.insert(end, render(r, &indent));
            }
            None => {
                if !lines.iter().any(|l| l.trim() == crate::settings_edit::ADDED_HEAD) {
                    if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                        lines.push(String::new());
                    }
                    lines.push(crate::settings_edit::ADDED_HEAD.to_string());
                }
                lines.push("cian.ssh {".to_string());
                lines.push("  hosts = {".to_string());
                lines.push(render(r, "    "));
                lines.push("  },".to_string());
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

/// ホストの設定を読み、読んだファイル・中身・Lua として読めなかった理由・ホストの一覧を返す。
pub fn read_hosts() -> (Option<PathBuf>, String, Option<String>, Vec<HostRow>) {
    let (read_from, _) = ssh_files();
    let Some(path) = read_from else {
        return (None, String::new(), None, Vec::new());
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let bad = crate::settings_edit::syntax_error(&text);
    let rows = if bad.is_none() { hosts_in(&text) } else { Vec::new() };
    (Some(path), text, bad, rows)
}

/// 書き込む先を返す。ホストを読んだファイルがあれば同じファイル、無ければ `ssh.lua` である。
pub fn write_target() -> Option<PathBuf> {
    let (read_from, write_to) = ssh_files();
    read_from.or(write_to)
}

/// ホストの一覧を保存するファイルが、所有者以外にも読めるかを返す。保存した直後に警告するために使う。
/// Windows には Unix の権限の仕組みが無いため、Unix でだけ確かめ、ほかの OS では false を返す。
pub fn world_readable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).map(|m| m.permissions().mode() & 0o077 != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSH: &str = "\
-- 見本のつもり
cian.ssh {
  users = { \"root\", \"deploy\" },
  hosts = {
    { name = \"web1\", host = \"10.0.1.11\" },
    { name = \"db1\",  host = \"10.0.2.31\", port = 2222 },
    { name = \"stage\", host = \"stage.example.com\",
      users = {
        \"readonly\",
        { name = \"ci\", password_cmd = \"pass show ci/stage\" },
      },
    },
  },
}
";

    #[test]
    fn reads_the_hosts_that_are_written() {
        let rows = hosts_in(SSH);
        assert_eq!(rows.len(), 3, "{rows:#?}");
        assert_eq!(rows[0].name, "web1");
        assert_eq!(rows[0].host, "10.0.1.11");
        assert_eq!(rows[0].port, "");
        assert_eq!(rows[1].port, "2222");
        assert_eq!(rows[2].name, "stage");
        // users は字面のまま残る。書き換えると、鍵やパスワードの書き方が失われるためである。
        assert!(rows[2].users.contains("password_cmd"), "{:?}", rows[2].users);
        assert!(rows[0].users.is_empty());
    }

    /// `hostname` の値を、`host` や `name` の値として読まない。
    #[test]
    fn a_longer_name_is_not_mistaken_for_a_shorter_one() {
        let text = "cian.ssh {\n  hosts = {\n    { name = \"a\", host = \"h\", notes = \"x\" },\n  },\n}\n";
        assert_eq!(hosts_in(text)[0].notes, "x");
        let odd = "cian.ssh {\n  hosts = {\n    { hostname = \"no\", name = \"a\", host = \"yes\" },\n  },\n}\n";
        assert_eq!(hosts_in(odd)[0].host, "yes");
        assert_eq!(hosts_in(odd)[0].name, "a");
    }

    #[test]
    fn changing_one_host_leaves_the_others_alone() {
        let row = HostRow {
            name: "db1".into(),
            host: "10.0.2.99".into(),
            port: "2222".into(),
            ..Default::default()
        };
        let out = set_host_in(SSH, "db1", Some(&row));
        assert!(out.contains("{ name = \"db1\", host = \"10.0.2.99\", port = 2222 },"), "{out}");
        assert!(out.contains("{ name = \"web1\", host = \"10.0.1.11\" },"), "{out}");
        assert!(out.contains("password_cmd"), "stage の users が消えていない: {out}");
        assert!(out.contains("-- 見本のつもり"), "{out}");
    }

    /// 名前とホスト名だけを直しても、`users` の鍵の設定は残る。
    #[test]
    fn the_users_table_is_carried_through_untouched() {
        let mut row = hosts_in(SSH)[2].clone();
        row.host = "stage2.example.com".into();
        let out = set_host_in(SSH, "stage", Some(&row));
        assert!(out.contains("stage2.example.com"), "{out}");
        assert!(out.contains("password_cmd = \"pass show ci/stage\""), "{out}");
        assert_eq!(hosts_in(&out).len(), 3);
    }

    #[test]
    fn a_new_host_lands_inside_the_hosts_table() {
        let row = HostRow { name: "new1".into(), host: "192.0.2.1".into(), ..Default::default() };
        let out = set_host_in(SSH, "new1", Some(&row));
        let rows = hosts_in(&out);
        assert_eq!(rows.len(), 4, "{out}");
        assert_eq!(rows[3].name, "new1");
        // 閉じ括弧の手前である。`hosts` の中に入っている。
        assert!(out.contains("    { name = \"new1\", host = \"192.0.2.1\" },\n  },"), "{out}");
    }

    #[test]
    fn removing_a_host_takes_its_whole_entry() {
        let out = set_host_in(SSH, "stage", None);
        let rows = hosts_in(&out);
        assert_eq!(rows.len(), 2, "{out}");
        assert!(!out.contains("password_cmd"), "users ごと消える: {out}");
        assert!(out.contains("web1") && out.contains("db1"), "{out}");
    }

    /// `cian.ssh{}` がどこにも無いところに、1つ目を足す。
    #[test]
    fn the_first_host_writes_a_whole_block() {
        let row = HostRow { name: "web1".into(), host: "10.0.0.1".into(), ..Default::default() };
        let out = set_host_in("-- 何も無い\n", "web1", Some(&row));
        assert!(out.contains(crate::settings_edit::ADDED_HEAD), "{out}");
        assert!(out.contains("cian.ssh {\n  hosts = {\n    { name = \"web1\", host = \"10.0.0.1\" },\n  },\n}"), "{out}");
        assert_eq!(hosts_in(&out).len(), 1);
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "書いたものが Lua として読める");
    }

    /// コメントアウトされた見本は、ホストとして数えない。
    #[test]
    fn the_commented_sample_is_not_a_host() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("the workspace root")
            .join("examples/ssh.lua");
        let text = std::fs::read_to_string(&path).expect("the sample ssh.lua");
        assert!(hosts_in(&text).is_empty(), "{:#?}", hosts_in(&text));
        // 足しても、見本の説明は残る。
        let row = HostRow { name: "web9".into(), host: "10.9.9.9".into(), ..Default::default() };
        let out = set_host_in(&text, "web9", Some(&row));
        for line in text.lines() {
            assert!(out.contains(line), "消えた: {line}");
        }
        assert_eq!(hosts_in(&out).len(), 1);
    }

    /// 書き込む先のファイルを選ぶ規則を確かめる。どちらにも無ければ、SSH ホスト用に分けた `ssh.lua` を選ぶ。
    #[test]
    fn new_hosts_go_to_the_file_that_is_for_them() {
        // どちらにも無い場合は、`ssh.lua` を作る。
        assert_eq!(pick_target(false, false), "ssh.lua");
        // `ssh.lua` に書いてあれば、`ssh.lua` に書く。
        assert_eq!(pick_target(true, false), "ssh.lua");
        // 利用者が `init.lua` に書いたホストを、別のファイルへ移さない。
        assert_eq!(pick_target(false, true), "init.lua");
        // 両方にあれば `ssh.lua` に書く（cian も `ssh.lua` を後に読む）。
        assert_eq!(pick_target(true, true), "ssh.lua");
    }

    /// 新しく作る `ssh.lua` は、先頭の見出しでファイルの用途を説明する。
    #[test]
    fn a_fresh_ssh_lua_explains_itself() {
        let head = ssh_head();
        assert!(head.contains("ssh.lua"), "{head}");
        assert!(head.contains("chmod 600"), "権限の設定を案内する: {head}");
        // 見出しに「設定画面が書きます」が入っているため、ホストを足しても見出しは二度書かれない。
        assert!(head.contains(crate::settings_edit::ADDED_HEAD), "{head}");
        let row = HostRow { name: "web1".into(), host: "10.0.0.1".into(), ..Default::default() };
        let out = set_host_in(&head, "web1", Some(&row));
        assert_eq!(out.matches(crate::settings_edit::ADDED_HEAD).count(), 1, "{out}");
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        assert_eq!(hosts_in(&out).len(), 1);
    }

    /// 有効な `cian.ssh{}` の中でコメントアウトされたホストは数えない。数えると、
    /// 外したホストが一覧に出て、同じ名前で保存したときにコメントの行を書き換えるためである。
    #[test]
    fn a_commented_host_inside_a_live_block_is_not_counted() {
        let text = "\
cian.ssh {
  hosts = {
    { name = \"web1\", host = \"10.0.1.11\" },
    -- { name = \"old\", host = \"10.0.9.99\" },
  },
}
";
        let rows = hosts_in(text);
        assert_eq!(rows.len(), 1, "{rows:#?}");
        assert_eq!(rows[0].name, "web1");
        // 同じ名前で足すと、コメントの行は変わらず、新しい行が入る。
        let row = HostRow { name: "old".into(), host: "10.0.9.1".into(), ..Default::default() };
        let out = set_host_in(text, "old", Some(&row));
        assert!(out.contains("-- { name = \"old\", host = \"10.0.9.99\" },"), "{out}");
        assert!(out.contains("{ name = \"old\", host = \"10.0.9.1\" },"), "{out}");
        assert_eq!(hosts_in(&out).len(), 2);
    }

    /// 書き出した設定は、どれも Lua として読める。
    #[test]
    fn everything_written_parses() {
        let mut out = SSH.to_string();
        for (name, host) in [("web1", "1.1.1.1"), ("new2", "2.2.2.2")] {
            let row = HostRow {
                name: name.into(),
                host: host.into(),
                notes: "引用符 \" と \\ が入っている".into(),
                ..Default::default()
            };
            out = set_host_in(&out, name, Some(&row));
            assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        }
        out = set_host_in(&out, "db1", None);
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        assert_eq!(hosts_in(&out).len(), 3);
        assert_eq!(hosts_in(&out)[0].notes, "引用符 \" と \\ が入っている");
    }

    #[test]
    fn crlf_stays_crlf() {
        let text = SSH.replace('\n', "\r\n");
        let row = HostRow { name: "web1".into(), host: "9.9.9.9".into(), ..Default::default() };
        let out = set_host_in(&text, "web1", Some(&row));
        assert!(!out.contains("\n\n"), "{out:?}");
        assert_eq!(out.matches("\r\n").count(), text.matches("\r\n").count());
    }
}
