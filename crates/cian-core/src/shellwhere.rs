//! シェルのパネルがいまどのマシンのどのシェルにいるかを、画面に出ている端末のタイトル・`ssh` の行・プロンプトから推定する。
//! パネルの中で `ssh` や `su` を実行しても cian には通知が来ない。確かめるためのコマンドを、利用者のプロンプトに入力することもできないためである。

/// `user@host` の形の端末のタイトルからホスト名を取り出す。
pub fn host_from_title(title: &str) -> Option<String> {
    let after_at = title.split('@').nth(1)?;
    // ホスト名は、最初の `:`・空白・`/` の手前までとする。
    let host: String = after_at
        .chars()
        .take_while(|c| !matches!(c, ':' | ' ' | '/' | '\t'))
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

pub fn ssh_host_from_screen(screen: &str) -> Option<String> {
    // 次の語を引数に取る短いオプションの一覧である。
    // `ssh -p 2222 aix1` の `2222` を接続先のホストと取り違えないために使う。
    const ARGFLAGS: &[&str] = &[
        "-p", "-i", "-l", "-o", "-F", "-J", "-b", "-c", "-D", "-e", "-L", "-R", "-W", "-w", "-m",
        "-O", "-Q", "-S",
    ];
    let mut found = None;
    for line in screen.lines() {
        let bytes = line.as_bytes();
        let mut from = 0;
        while let Some(rel) = line[from..].find("ssh ") {
            let start = from + rel;
            from = start + 4;
            if start != 0 && !bytes[start - 1].is_ascii_whitespace() {
                continue; // `passh ` のような長い語の一部のため、飛ばす
            }
            let toks: Vec<&str> = line[start + 4..].split_whitespace().collect();
            // `user@host` の形の語があれば接続先とする。
            // 無ければ、オプションでもオプションの引数でもない最初の語を接続先とする。
            let mut target = toks.iter().find(|t| t.contains('@') && !t.starts_with('-')).copied();
            if target.is_none() {
                let mut skip = false;
                for tok in &toks {
                    if skip {
                        skip = false;
                        continue;
                    }
                    if tok.starts_with('-') {
                        if ARGFLAGS.contains(tok) {
                            skip = true;
                        }
                        continue;
                    }
                    target = Some(tok);
                    break;
                }
            }
            if let Some(t) = target {
                let h = t.rsplit('@').next().unwrap_or(t);
                let h = h.split(':').next().unwrap_or(h);
                if !h.is_empty() && h.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_')) {
                    found = Some(h.to_string());
                }
            }
        }
    }
    found
}

pub fn shell_looks_unix(screen: &str) -> Option<bool> {
    if screen.contains("PS ") && screen.contains(":\\") {
        return Some(false);
    }
    if screen.contains("Microsoft Windows") || screen.contains("C:\\") || screen.contains("\\Windows\\") {
        return Some(false);
    }
    for line in screen.lines() {
        let t = line.trim_end();
        if t.ends_with('$') || t.ends_with('#') {
            return Some(true); // `$` か `#` で終わる行を、Unix のプロンプトとみなす
        }
    }
    if ["/usr/", "/home/", "/etc/", "/var/", "/opt/"].iter().any(|p| screen.contains(p)) {
        return Some(true);
    }
    None
}


/// 送ったコマンドを実行させる改行（CR）である。コマンドを送る処理は、すべて `ENTER` を使う。
/// LF を送ると、PSReadLine が入力の続きとして扱い、PowerShell が `>>` で待つためである。
pub const ENTER: &[u8] = b"\r";

/// コマンドを送る前に、プロンプトに残った入力途中の文字を消すバイト列を返す。残った文字とつながると、別のコマンドとして実行されるためである。
/// `Ctrl+C` は、実行中のプログラムを止めるため使わない。
pub fn line_clear(started: &str, screen: Option<&str>) -> &'static [u8] {
    const KILL: &[u8] = b"\x05\x15"; // Ctrl+E, Ctrl+U
    const ESC: &[u8] = b"\x1b";
    if screen.and_then(shell_looks_unix) == Some(true) {
        return KILL;
    }
    // Windows のシェルには `Esc` を送る。`powershell.exe` は PSReadLine が、
    // `cmd.exe` は自身が、`Esc` で行を取り消す。
    const ESC_SHELLS: &[&str] =
        &["cmd.exe", "cmd", "powershell.exe", "powershell", "pwsh.exe", "pwsh"];
    let name = started.rsplit(['/', '\\']).next().unwrap_or(started).to_ascii_lowercase();
    if ESC_SHELLS.contains(&name.as_str()) {
        ESC
    } else {
        KILL
    }
}

/// AI のモデルに、コマンドを実行する場所（ホスト・OS・シェル）を説明する文を返す。
/// `notes` は `init.lua` が既知のホストに書いた説明で、接続先の OS を知る手段は `notes` だけである。
pub fn describe(
    title: Option<&str>,
    screen: Option<&str>,
    known: impl Fn(&str) -> Option<String>,
    local_os: &str,
    local_shell: &str,
) -> String {
    let host = title
        .and_then(host_from_title)
        .or_else(|| screen.and_then(ssh_host_from_screen));
    match host {
        Some(h) => match known(&h) {
            Some(notes) => format!(
                "a shell already logged in over SSH to the server '{h}'. \
                 That system: {notes}. Use that system's own commands and flags \
                 (AIX / Solaris / HP-UX differ from GNU/Linux)."
            ),
            None => format!(
                "a Unix-like shell on '{h}' (it may be a remote server reached over \
                 SSH). Use POSIX / Unix commands, not Windows ones."
            ),
        },
        // ホスト名は分からないが、Windows ではないシェルに見える場合である。
        // 多くはサーバーへ `ssh` で接続した Unix のシェルである。
        None if screen.and_then(shell_looks_unix) == Some(true) => {
            "a Unix / POSIX shell (it looks like a remote or Unix session). Use ls-style \
             POSIX commands, not Windows (`dir`/PowerShell) ones."
                .to_string()
        }
        None => format!("your local {local_os} {local_shell} shell"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 入力途中の行を消すキーは、シェルごとに違う。違うキーを送ると、行が消えないか、別の文字が入る。
    #[test]
    fn the_line_is_cleared_with_what_that_shell_understands() {
        let kill = b"\x05\x15".as_slice();
        let esc = b"\x1b".as_slice();
        // bash（readline）と zsh（zle）は `Ctrl+E` と `Ctrl+U` である
        assert_eq!(line_clear("zsh", None), kill);
        assert_eq!(line_clear("/bin/bash", None), kill);
        // PowerShell は `Esc` である。PSReadLine の既定の編集モードは Windows であり、
        // `Ctrl+E` と `Ctrl+U` は文字として行に入る。
        assert_eq!(line_clear("powershell.exe", None), esc);
        assert_eq!(
            line_clear("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", None),
            esc
        );
        assert_eq!(line_clear("pwsh.exe", None), esc);
        assert_eq!(line_clear("C:\\Program Files\\PowerShell\\7\\pwsh.exe", None), esc);
        // cmd.exe も `Esc` である
        assert_eq!(line_clear("cmd.exe", None), esc);
        assert_eq!(line_clear("C:\\Windows\\System32\\cmd.exe", None), esc);
        // Ctrl+C は前面のプログラムを止めるため、どのシェルにも送らない
        assert!(!line_clear("zsh", None).contains(&0x03));
        assert!(!line_clear("cmd.exe", None).contains(&0x03));
    }

    /// `ssh` で接続している場合は、接続先のシェルに合うキーを送る。手元が `cmd.exe` でも、接続先が Unix なら Unix のキーである。
    #[test]
    fn the_far_shell_wins_over_the_one_cian_started() {
        let kill = b"\x05\x15".as_slice();
        let esc = b"\x1b".as_slice();
        assert_eq!(line_clear("cmd.exe", Some("taketan@web01:~/proj$ ")), kill);
        // PowerShell から `ssh` で Unix に接続した場合も `Ctrl+U` である。
        // 入力を読むのは接続先のシェルで、手元の PSReadLine ではないためである。
        assert_eq!(line_clear("powershell.exe", Some("taketan@web01:~/proj$ ")), kill);
        // 画面が PowerShell に見えても、起動したのが zsh なら Ctrl+U である
        assert_eq!(line_clear("zsh", Some("PS C:\\Users\\t> ")), kill);
        assert_eq!(line_clear("cmd.exe", Some("PS C:\\Users\\t> ")), esc);
        assert_eq!(line_clear("powershell.exe", Some("PS C:\\Users\\t> ")), esc);
    }


    /// コマンドを実行させる改行は `ENTER` だけで決める。`\n` を送ると、PowerShell は `>>` で待つ。
    /// 送る処理は前端にあり、cian-core からは呼べない。そのため、コメントを除いたソースの書き方を調べる。
    #[test]
    fn every_path_that_sends_a_command_uses_the_same_enter() {
        assert_eq!(ENTER, b"\r".as_slice(), "コマンドを実行させる改行は CR である");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let senders = [
            "crates/cian-tui/src/actions/shellrun.rs",
            "crates/cian-tui/src/macro_run.rs",
            "crates/cian-server/src/main.rs",
            "crates/cian-server/src/methods/settings.rs",
        ];
        let code = |path: &std::path::Path| -> String {
            std::fs::read_to_string(path)
                .unwrap_or_else(|e| panic!("{} を読めません: {e}", path.display()))
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for rel in senders {
            assert!(
                code(&root.join(rel)).contains("shellwhere::ENTER"),
                "{rel} が `shellwhere::ENTER` を使っていません（コマンドを実行させる改行に使ってください）"
            );
        }
        // 送る処理が別のファイルに移っても検知できるよう、誤った改行はフォルダの全ファイルから探す。
        let mut files: Vec<std::path::PathBuf> = senders.iter().map(|r| root.join(r)).collect();
        for dir in ["crates/cian-tui/src/actions", "crates/cian-server/src/methods"] {
            let found: Vec<_> = std::fs::read_dir(root.join(dir))
                .unwrap_or_else(|e| panic!("{dir} を読めません: {e}"))
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|x| x == "rs"))
                .collect();
            assert!(found.len() >= 5, "{dir} の中のファイルを読めていません");
            files.extend(found);
        }
        // 変数の名前によらず、1つの値に LF を付ける書き方と、LF だけを送る書き方を探す。
        let bad = regex::Regex::new(
            r#"format!\("\{\w*\}(\\r)?\\n"|(cmd|line)\.push(_str)?\(['"]\\n|(write|write_input|extend_from_slice)\(b"\\n"\)"#,
        )
        .unwrap();
        for wrong in [r#"format!("{text}\n", text = t)"#, r"cmd.push('\n')", r#"sh.write(b"\n")"#] {
            assert!(bad.is_match(wrong), "{wrong} を検知できません");
        }
        for path in files {
            let src = code(&path);
            let found = bad.find(&src).map(|m| m.as_str());
            assert_eq!(found, None, "{} が LF を送っています", path.display());
        }
    }

    #[test]
    fn a_title_names_its_host() {
        assert_eq!(host_from_title("taketan@web01: ~/proj"), Some("web01".into()));
        assert_eq!(host_from_title("root@db-server:/var"), Some("db-server".into()));
        assert_eq!(host_from_title("just a title"), None);
    }

    /// AIX のシェルは端末のタイトルを設定しないため、画面に残った `ssh` の行からホスト名を取る。
    #[test]
    fn the_ssh_line_names_its_host() {
        assert_eq!(ssh_host_from_screen("$ ssh admin@aix1\n").as_deref(), Some("aix1"));
        assert_eq!(ssh_host_from_screen("$ ssh -p 2222 aix1 uptime\n").as_deref(), Some("aix1"));
        assert_eq!(ssh_host_from_screen("$ ssh -i ~/k user@10.0.0.9\n").as_deref(), Some("10.0.0.9"));
        assert_eq!(ssh_host_from_screen("$ ssh -p 2222 aix1\n"), Some("aix1".into()),
                   "the port's argument is not the host");
        assert_eq!(ssh_host_from_screen("$ passh me@x\n"), None, "not part of a longer word");
        // 最後の `ssh` の行を使う。`ssh` を2回実行した場合、シェルは2つ目の接続先にいるためである。
        assert_eq!(ssh_host_from_screen("$ ssh one\n$ ssh two\n"), Some("two".into()));
    }

    #[test]
    fn windows_signals_win() {
        assert_eq!(shell_looks_unix("PS C:\\Users\\t> "), Some(false));
        assert_eq!(shell_looks_unix("taketan@web01:~$ "), Some(true));
        // Windows の出力の中に `$` で終わる行があっても、Unix とは判定しない。
        assert_eq!(shell_looks_unix("Microsoft Windows [Version 10]\nx$"), Some(false));
        assert_eq!(shell_looks_unix("hello"), None);
        assert_eq!(shell_looks_unix("root@aix1:/home/app #"), Some(true));
        assert_eq!(shell_looks_unix("looking in /usr/local/bin"), Some(true), "a path is a signal too");
    }

    /// 既知のホストの説明（`notes`）が、接続先の OS を説明の文に加えることを確かめる。
    #[test]
    fn a_known_host_brings_its_own_os() {
        let notes = |h: &str| (h == "aix1").then(|| "AIX 7.2, ksh".to_string());
        let said = describe(Some("t@aix1: /home"), None, notes, "Windows", "powershell.exe");
        assert!(said.contains("AIX 7.2, ksh"), "{said}");
        assert!(said.contains("aix1"));

        let said = describe(None, Some("PS C:\\> "), |_| None, "Windows", "powershell.exe");
        assert!(said.contains("your local Windows powershell.exe shell"), "{said}");

        let said = describe(None, Some("t@box:~$ "), |_| None, "Windows", "powershell.exe");
        assert!(said.contains("POSIX"), "{said}");
    }

    /// タイトルが無く、ホスト名が画面に残った `ssh` の行にだけある場合も、`describe` が接続先を説明することを確かめる。
    /// ksh はタイトルを設定しないため、AIX では `ssh` の行だけが接続先を知る手段である。
    #[test]
    fn the_scrollback_alone_is_enough() {
        let notes = |h: &str| (h == "aix1").then(|| "AIX 7.2, ksh".to_string());
        let said = describe(None, Some("$ ssh admin@aix1\nadmin@aix1 $ "), notes, "Windows", "powershell.exe");
        assert!(said.contains("AIX 7.2, ksh"), "the host came from the ssh line: {said}");
    }
}
