//! ほかのプログラムを、コンソールのウィンドウを出さずに起動する。Windows のウィンドウ版では、黒いウィンドウが前面に出るためである。
//! cian が出力を読むために実行するものはすべて [`quiet`] を使い、利用者が見る外部エディタだけは `Command::new` を使う。

use std::ffi::OsStr;
use std::process::Command;

use anyhow::{Context, Result};

/// コンソールのウィンドウを出さないコマンドの組み立てを始める。Windows 以外では `Command::new` と同じである。
pub fn quiet(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    hide(&mut cmd);
    cmd
}

/// 利用者が設定に書いたコマンドの1行を、OS のシェル（Windows は `cmd /C`、Mac は `sh -c`）で動かす形にする。
/// 利用者が、端末に入力するのと同じ書き方で設定に書けるようにするためである。コンソールのウィンドウは開かない。
pub fn shell(cmd: &str) -> Command {
    let mut c = quiet(if cfg!(windows) { "cmd" } else { "sh" });
    c.args(if cfg!(windows) { ["/C", cmd] } else { ["-c", cmd] });
    c
}

/// ほかで組み立てたコマンドに、コンソールを作らない設定を付ける。
pub fn hide(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// Windows のプロセス作成のフラグ `CREATE_NO_WINDOW` の値である。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// パスか URL を、デスクトップの既定のアプリで開く。`&Path` も `&str` も `AsRef<OsStr>` のため、1つの関数で両方を受ける。
/// 使うコマンド（`open`・`xdg-open`・`cmd /C start ""`）は OS で違うため、両前端が呼べるよう cian-core に置く。
pub fn open_with_desktop(target: impl AsRef<OsStr>) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = quiet("open");
    #[cfg(target_os = "linux")]
    let mut cmd = quiet("xdg-open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        // 空の引数は、`start` が求めるウィンドウの題名である。
        // 空の引数が無いと、引用符で囲んだパスが題名として読まれ、何も開かない。
        let mut c = quiet("cmd");
        c.arg("/C").arg("start").arg("");
        c
    };
    cmd.arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}

/// [`shell_filter`] で実行したコマンドの結果を持つ。
pub struct Filtered {
    /// シェルの終了コードである。終了コードが無い場合（シグナルで止まった場合）は -1 である。
    pub code: i32,
    /// 標準出力を、コマンドが書いたバイトのまま持つ。文字コードを知っているのは呼び出し側のため、変換しない。
    pub out: Vec<u8>,
    /// 標準エラーを、読めない字を置き換えて文字列にしたものである。状態行に表示する。
    pub err: String,
}

/// シェルに1行のコマンドを1回だけ実行させる引数を返す。シェルは、パスと拡張子を除いた名前で見分ける。
/// PowerShell には `-NoProfile` も付ける。プロファイルの出力が、置き換えるファイルの中身に混ざるためである。
fn one_shot_args(program: &str) -> &'static [&'static str] {
    let stem = std::path::Path::new(program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match stem.as_str() {
        "powershell" | "pwsh" => &["-NoProfile", "-NonInteractive", "-Command"],
        "cmd" => &["/C"],
        _ => &["-c"],
    }
}

/// `line` を `shell` で実行し、`input` を渡して出力を集める。`:%!cmd`（vi のフィルター）の処理である。
/// バイトは変換しない。Windows の `sort` や `findstr` は自分のコードページを前提とし、変換すると文字化けするためである。
pub fn shell_filter(
    shell: &[String],
    line: &str,
    input: &[u8],
    cwd: &std::path::Path,
) -> Result<Filtered> {
    use std::io::Write;
    let Some((program, pre)) = shell.split_first() else {
        anyhow::bail!("シェルが設定されていません");
    };
    let mut cmd = quiet(program);
    cmd.args(pre);
    cmd.args(one_shot_args(program));
    cmd.arg(line);
    cmd.current_dir(cwd);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .with_context(|| format!("could not start {program}"))?;
    // 入力は別のスレッドで書く。コマンドが入力を読み終える前に多く出力すると、パイプが一杯になる。
    // 同じスレッドで書くと、cian は書き込みを、コマンドは出力を待ち、どちらも進まなくなる。
    let mut stdin = child.stdin.take().expect("piped");
    let owned = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&owned);
        // スレッドの終わりで `stdin` を閉じる。閉じると、コマンドが待っている入力の終わり（EOF）が届く。
    });
    let out = child.wait_with_output().context("running the filter")?;
    let _ = writer.join();
    Ok(Filtered {
        code: out.status.code().unwrap_or(-1),
        out: out.stdout,
        err: String::from_utf8_lossy(&out.stderr).trim().to_string(),
    })
}

/// コマンドを実行し、`secs` 秒を過ぎたら止めてエラーを返す。エラーの文に、待った秒数を書く。
/// 上限が無いと、`password_cmd` が応答しない場合に、エンジンの要求の処理が止まり、ウィンドウ全体が待つためである。
pub fn output_within(mut cmd: Command, secs: u64) -> Result<std::process::Output> {
    use std::io::Read;
    use std::time::{Duration, Instant};

    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().context("could not start it")?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let (done, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut o = Vec::new();
        let mut e = Vec::new();
        if let Some(h) = out.as_mut() {
            let _ = h.read_to_end(&mut o);
        }
        if let Some(h) = err.as_mut() {
            let _ = h.read_to_end(&mut e);
        }
        let _ = done.send((o, e));
    });
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        let Some(status) = child.try_wait().context("waiting for it")? else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        // シェルが終わっても、裏に残ったコマンドが出力のパイプを開いている間は、読み終わらない。
        // 読み終わりを上限なしで待つと、時間の上限を過ぎても戻らない。
        return match read.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((stdout, stderr)) => Ok(std::process::Output { status, stdout, stderr }),
            Err(_) => Err(TooSlow(secs).into()),
        };
    }
    stop_tree(&mut child);
    Err(TooSlow(secs).into())
}

/// [`output_within`] が時間の上限で止めたことを表す。呼び出し側が、ほかの失敗と見分けるために使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooSlow(pub u64);

impl std::fmt::Display for TooSlow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} 秒以内に終わりませんでした", self.0)
    }
}

impl std::error::Error for TooSlow {}

/// `child` と、`child` が起動したコマンドのすべてを止める。
/// シェルだけを止めると、シェルが起動したコマンドが残り、動き続けるためである。
fn stop_tree(child: &mut std::process::Child) {
    if cfg!(windows) {
        let _ = quiet("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).output();
    } else {
        // 子孫は、シェルを止める前に調べる。止めた後では、親の番号が変わり、たどれない。
        let family = descendants(child.id());
        if !family.is_empty() {
            let _ = quiet("kill").arg("-KILL").args(family.iter().map(u32::to_string)).output();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// `root` から起動されたプロセスの番号を、`ps` の一覧を親から子へたどって返す。`root` 自身は含まない。
fn descendants(root: u32) -> Vec<u32> {
    let Ok(out) = quiet("ps").args(["-A", "-o", "pid=,ppid="]).output() else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|l| {
            let mut n = l.split_whitespace().map(str::parse);
            Some((n.next()?.ok()?, n.next()?.ok()?))
        })
        .collect();
    let mut found = vec![root];
    let mut at = 0;
    while at < found.len() {
        let parent = found[at];
        found.extend(rows.iter().filter(|(_, p)| *p == parent).map(|(pid, _)| *pid));
        at += 1;
    }
    found.split_off(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_never_returns_is_killed_and_says_so() {
        // `password_cmd = "sleep 600"` のようなコマンドで、エンジンが止まらないことを確かめる。
        // エンジンは要求を1つずつ処理するため、1つの要求が止まるとほかの要求も止まる。
        if cfg!(windows) {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let pid_file = d.path().join("pid");
        let mut cmd = quiet("sh");
        // `exec` で `sleep` に置き換え、書き出した PID が `sleep` 自身のものになるようにする。
        cmd.args(["-c", "echo $$ > \"$1\"; exec sleep 60", "sh"]).arg(&pid_file);
        let at = std::time::Instant::now();
        let e = output_within(cmd, 1).unwrap_err().to_string();
        assert!(at.elapsed().as_secs() < 10, "it gave up: {:?}", at.elapsed());
        assert!(e.contains("1 秒"), "it says how long it waited: {e}");
        // `kill -0` は、プロセスが残っている場合だけ成功する。
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let alive = quiet("kill").args(["-0", pid.trim()]).output().unwrap().status.success();
        assert!(!alive, "時間の上限を過ぎたコマンドが残っている");
    }

    #[test]
    fn a_command_that_returns_in_time_hands_back_what_it_said() {
        if cfg!(windows) {
            return;
        }
        let mut cmd = quiet("sh");
        cmd.args(["-c", "printf hello"]);
        let got = output_within(cmd, 30).unwrap();
        assert!(got.status.success());
        assert_eq!(String::from_utf8_lossy(&got.stdout), "hello");
    }

    #[test]
    fn a_command_that_writes_more_than_a_pipe_holds_still_finishes() {
        // パイプが持てる量を超えて書くコマンドでも、終わることを確かめる。
        // 出力を読まずに終了を待つと、パイプが一杯になってコマンドが終わらず、時間の上限のエラーになるためである。
        if cfg!(windows) {
            return;
        }
        let mut cmd = quiet("sh");
        cmd.args(["-c", "yes abcdefghij | head -c 400000"]);
        let got = output_within(cmd, 30).unwrap();
        assert_eq!(got.stdout.len(), 400_000);
    }

    /// 複数のコマンドを書いた場合も、時間の上限で戻り、待っていたコマンドが残らないことを確かめる。
    /// 失敗すると、応答しない `password_cmd` でエンジンの要求の処理が止まり続ける。
    #[test]
    fn a_line_of_several_commands_stops_at_the_limit_too() {
        if cfg!(windows) {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let pid_file = d.path().join("pid");
        // 1つ目は前で待つコマンドが、2つ目は裏に残ったコマンドが、出力のパイプを開いたままにする場合である。
        for (line, stopped) in [
            ("sh -c 'echo $$ > \"$0\"; exec sleep 20' \"$1\"; echo x", true),
            ("sleep 20 & echo $! > \"$1\"", false),
        ] {
            let mut cmd = quiet("sh");
            cmd.args(["-c", line, "sh"]).arg(&pid_file);
            let at = std::time::Instant::now();
            let e = output_within(cmd, 1).map(|_| ()).unwrap_err().to_string();
            assert!(at.elapsed().as_secs() < 8, "{line}: {:?} 待っている", at.elapsed());
            assert!(e.contains("1 秒"), "{line}: {e}");
            let pid = std::fs::read_to_string(&pid_file).unwrap();
            let alive = quiet("kill").args(["-0", pid.trim()]).output().unwrap().status.success();
            assert_eq!(alive, !stopped, "{line}: 前で待つコマンドは止め、裏に残したコマンドは止めない");
            let _ = quiet("kill").args(["-KILL", pid.trim()]).output();
        }
    }
}
