//! ファイルをデスクトップの操作に渡す（ファイルマネージャーで表示する・別のアプリで開く・プロパティを表示する）。
//! 両方の前端が `os` の関数を呼ぶ。前端ごとに書くと、空白を含むパスの扱いのような細部が食い違うためである。

use std::path::Path;
use std::process::Stdio;

use anyhow::Result;

/// `path` を OS のファイルマネージャーで表示する。エクスプローラーと Finder はファイル自体を選択する。
/// Linux には共通の「選択」が無いため、親のフォルダを開く。
pub fn reveal(path: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = crate::proc::quiet("open");
        c.arg("-R").arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        // エクスプローラーは `/select,PATH` の全体を引用符で囲むと受け付けず、ドキュメントを開く。そのため、`raw_arg` でパスだけを囲む。
        // Windows のパスは `"` を含まない。エクスプローラーは成功しても 1 で終わるため、起動だけを行い、終了コードは確かめない。
        let mut c = crate::proc::quiet("explorer");
        c.raw_arg(format!("/select,\"{}\"", path.display()));
        c
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let dir = path.parent().unwrap_or(path);
        let mut c = crate::proc::quiet("xdg-open");
        c.arg(dir);
        c
    };
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    Ok(())
}

/// `path` について、OS の「プログラムから開く」の選択画面を表示する。共通のコマンドがあるのは Windows（`OpenAs_RunDLL`）だけである。
/// ほかの OS では、使えないことを示すエラーを返す。
#[allow(unused_variables)]
pub fn open_with(path: &Path) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        crate::proc::quiet("rundll32.exe")
            .arg("shell32.dll,OpenAs_RunDLL")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        anyhow::bail!("「プログラムから開く」は Windows だけで使えます");
    }
}

/// 「プログラムから開く」を実行中の OS で使えるかを返す。メニューは行を描く前に呼ぶ。
/// 使えない項目を出すと、押下してもエラーしか返らないためである。
pub const fn open_with_supported() -> bool {
    cfg!(target_os = "windows")
}

/// `path` のプロパティ（情報）のパネルを開く。macOS は Finder の情報ウィンドウを開く。
/// Windows は PowerShell でシェルの「プロパティ」を呼ぶ。「プロパティ」の名前は Windows の表示言語で変わるため、開けない場合がある。
#[allow(unused_variables)]
pub fn properties(path: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        // パスはスクリプトの文に埋め込まず、引数として渡す。名前に引用符や `\` があっても AppleScript が壊れないためである。
        crate::proc::quiet("osascript")
            .args([
                "-e", "on run argv",
                "-e", "tell application \"Finder\"",
                "-e", "activate",
                "-e", "open information window of (POSIX file (item 1 of argv))",
                "-e", "end tell",
                "-e", "end run",
            ])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        // Shell.Application の Properties を呼ぶ。パスはスクリプトの文に埋め込まず、$args[0] で渡す。
        let script = "$p=$args[0]; \
             (New-Object -ComObject Shell.Application)\
             .Namespace((Split-Path $p))\
             .ParseName((Split-Path $p -Leaf))\
             .InvokeVerb('Properties')";
        crate::proc::quiet("powershell")
            .args(["-NoProfile", "-Command", script])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        // Linux では上の2つの処理がビルドから外れ、`path` が未使用の警告になり、`-D warnings` のビルドが失敗する。
        // 関数に `#[allow]` を付けるとほかの未使用も警告されなくなるため、`let _ = path;` で1度だけ読む。
        let _ = path;
        anyhow::bail!("プロパティはこの OS では使えません");
    }
}

/// プロパティのパネルを実行中の OS で使えるかを返す。
pub const fn properties_supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

/// メニューの名前に使う、OS のファイルマネージャーの名前を返す。
pub const fn file_manager_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "エクスプローラー"
    } else if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "ファイルマネージャ"
    }
}
