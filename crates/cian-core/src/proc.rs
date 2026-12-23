//! ほかのプログラムを、コンソールのウィンドウを出さずに起動する。Windows ではコンソールの無いウィンドウ版が起動すると、黒いウィンドウが前に出るためである。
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
/// 設定には利用者が端末に打つとおりの文字を書けるためである。コンソールのウィンドウは開かない。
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
/// `open`・`xdg-open`・`cmd /C start ""` の分け方を前端ごとに書かないよう、cian-core に置く。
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

/// 絞り込み（フィルター）の実行の結果を持つ。
pub struct Filtered {
    /// シェルの終了コードである。終了コードが無い場合（シグナルで止まった場合）は -1 である。
    pub code: i32,
    /// 標準出力を、コマンドが書いたバイトのまま持つ。文字コードを知っているのは呼び出し側のため、変換しない。
    pub out: Vec<u8>,
    /// 標準エラーを、読めない字を置き換えて文字列にしたものである。状態行に表示する。
    pub err: String,
}

/// シェルに1行のコマンドを1回だけ実行させる引数を返す。プログラム名の拡張子を除いた部分で選ぶため、絶対パスでも名前だけでも動く。
/// PowerShell には `-NoProfile` も付ける。プロファイルが出す文字が、ファイルの中に入るためである。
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
    // 入力は別のスレッドで書く。`sort` のように全部を読む前に多く書くコマンドは、パイプが埋まって待つためである。
    // 同じスレッドで書くと、cian とコマンドが互いを待って止まる。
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
/// `password_cmd` が応答しないと、エンジンの要求の処理が止まり、ウィンドウ全体が待つためである。
pub fn output_within(mut cmd: Command, secs: u64) -> Result<std::process::Output> {
    use std::io::Read;

    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().context("could not start it")?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let reading = std::thread::spawn(move || {
        let mut o = Vec::new();
        let mut e = Vec::new();
        if let Some(h) = out.as_mut() {
            let _ = h.read_to_end(&mut o);
        }
        if let Some(h) = err.as_mut() {
            let _ = h.read_to_end(&mut e);
        }
        (o, e)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().context("waiting for it")? {
            Some(status) => {
                let (stdout, stderr) = reading.join().unwrap_or_default();
                return Ok(std::process::Output { status, stdout, stderr });
            }
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reading.join();
                anyhow::bail!("{secs} 秒以内に終わりませんでした");
            }
            None => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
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
        let mut cmd = quiet("sh");
        cmd.args(["-c", "sleep 60"]);
        let at = std::time::Instant::now();
        let e = output_within(cmd, 1).unwrap_err().to_string();
        assert!(at.elapsed().as_secs() < 10, "it gave up: {:?}", at.elapsed());
        assert!(e.contains("1 秒"), "it says how long it waited: {e}");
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
        // 出力を読まずに子を待つと止まり、時間の上限がコマンドではなく読み方の誤りを測ってしまうためである。
        if cfg!(windows) {
            return;
        }
        let mut cmd = quiet("sh");
        cmd.args(["-c", "yes abcdefghij | head -c 400000"]);
        let got = output_within(cmd, 30).unwrap();
        assert_eq!(got.stdout.len(), 400_000);
    }
}
