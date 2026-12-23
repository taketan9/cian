//! OS のクリップボードにあるファイルを読み書きする。macOS は AppleScript、Windows は PowerShell の Set-Clipboard を使う。
//! 両前端が使うため cian-core に置く。前端ごとに書くと、片方だけが一部の OS に対応しなくなるためである。

use std::path::PathBuf;

use anyhow::Result;
use std::process::Stdio;

/// エクスプローラーや Finder でコピーされ、OS のクリップボードにあるファイルの一覧を返す。
/// OS は、コピーされた文字列もパスとして返す場合がある（「hello」が `/hello` になる）。そのため、実在するパスだけを返す。
pub fn files() -> Vec<PathBuf> {
    keep_existing(files_raw())
}

/// ディスクに実在しないファイルとディレクトリを一覧から除く。
pub fn keep_existing(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| p.exists()).collect()
}

#[cfg(target_os = "macos")]
fn files_raw() -> Vec<PathBuf> {
    // `«class furl»` への変換は1つのファイルしか返さないため、リストに変換して複数のファイルも取る。
    const SCRIPT: &str = r#"set out to ""
try
  set items_ to the clipboard as list
  repeat with i in items_
    set out to out & POSIX path of i & linefeed
  end repeat
end try
return out"#;
    let out = match crate::proc::quiet("osascript").args(["-e", SCRIPT]).output() {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    String::from_utf8_lossy(&out)
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(target_os = "macos")]
pub fn put_files(paths: &[PathBuf]) -> Result<()> {
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let parts: Vec<String> = paths
        .iter()
        .map(|p| format!("POSIX file \"{}\"", escape(&p.display().to_string())))
        .collect();
    let script = if parts.len() == 1 {
        format!("set the clipboard to {}", parts[0])
    } else {
        format!("set the clipboard to {{{}}}", parts.join(", "))
    };
    let status = crate::proc::quiet("osascript")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("osascript が異常終了しました（終了コード {}）", status);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn files_raw() -> Vec<PathBuf> {
    let read = |cmd: &str, args: &[&str]| -> Option<String> {
        let o = crate::proc::quiet(cmd).args(args).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    // 書き込みと同じ順に、Wayland の wl-paste を先に試し、次に X11 の xclip を試す。
    let text = read("wl-paste", &["--type", "text/uri-list"])
        .or_else(|| read("xclip", &["-selection", "clipboard", "-t", "text/uri-list", "-o"]))
        .unwrap_or_default();
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| PathBuf::from(percent_decode(l.strip_prefix("file://").unwrap_or(l))))
        .collect()
}

/// `file://` の URI にある `%20` 形式のエスケープをバイトに戻す。
#[cfg(target_os = "linux")]
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "linux")]
pub fn put_files(paths: &[PathBuf]) -> Result<()> {
    use std::io::Write;
    let uris = paths
        .iter()
        .map(|p| format!("file://{}", p.display()))
        .collect::<Vec<_>>()
        .join("\n");
    // Wayland の wl-copy を先に試し、使えない場合は xclip を使う
    if let Ok(mut child) = crate::proc::quiet("wl-copy")
        .args(["--type", "text/uri-list"])
        .stdin(Stdio::piped())
        .spawn()
    {
        if let Some(s) = child.stdin.as_mut() {
            s.write_all(uris.as_bytes())?;
        }
        if child.wait()?.success() {
            return Ok(());
        }
    }
    let mut child = crate::proc::quiet("xclip")
        .args(["-selection", "clipboard", "-t", "text/uri-list"])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(s) = child.stdin.as_mut() {
        s.write_all(uris.as_bytes())?;
    }
    if !child.wait()?.success() {
        anyhow::bail!("xclip の実行に失敗しました");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn files_raw() -> Vec<PathBuf> {
    let out = crate::proc::quiet("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Clipboard -Format FileDropList | ForEach-Object { $_.FullName }",
        ])
        .output();
    let out = match out {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    String::from_utf8_lossy(&out)
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(target_os = "windows")]
pub fn put_files(paths: &[PathBuf]) -> Result<()> {
    // PowerShell の Set-Clipboard でファイルをクリップボードに置き、エクスプローラーへ貼り付けられるようにする。
    if paths.is_empty() {
        return Ok(());
    }
    // パスは PowerShell の単一引用符の文字列で渡す。エスケープが必要なのは引用符だけで、空白と `\` はそのまま書ける。
    let list = paths
        .iter()
        .map(|p| format!("'{}'", p.display().to_string().replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(",");
    let status = crate::proc::quiet("powershell")
        .args(["-NoProfile", "-Command", &format!("Set-Clipboard -Path {}", list)])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("Set-Clipboard が異常終了しました（終了コード {}）", status);
    }
    Ok(())
}

