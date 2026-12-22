//! Windows で、アクセスを拒否されたファイルのコピーを、管理者権限で UAC の確認を経てやり直す。
//! cian はコピーを PowerShell のスクリプトに書いて `Start-Process -Verb RunAs` で起動し、終わるまで待つ。

use std::path::PathBuf;

use anyhow::{anyhow, Result};

/// エラーの原因の連なりのどれかが、OS の「アクセス拒否」かを返す。
/// Windows では、アクセス拒否は管理者権限でやり直せば通る場合があるためである。
pub fn is_permission_denied(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .map(|io| io.kind() == std::io::ErrorKind::PermissionDenied)
            .unwrap_or(false)
    })
}

/// 1つのコピーを表す。`src`（ファイルかディレクトリのツリー）を、ディレクトリ `dest_dir` にコピーする。
#[derive(Debug, Clone)]
pub struct CopyItem {
    pub src: PathBuf,
    pub dest_dir: PathBuf,
}

/// 文字列を PowerShell の単一引用符の文字列に変える。特別な文字は `'` だけで、`'` を2つ重ねて書く。
fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// `items` をコピーする PowerShell のスクリプトを作る。`move_after` の場合は、コピーの後に元を削除する。
/// 引用符の扱いを Windows 以外でも試験できるよう、起動の処理とは分けてある。
fn build_ps_script(items: &[CopyItem], move_after: bool) -> String {
    let mut s = String::new();
    // 最初の誤りで止める。robocopy の結果は、robocopy の終了コードで判定する。
    s.push_str("$ErrorActionPreference = 'Stop'\n");
    s.push_str("try {\n");
    for it in items {
        let src = ps_single_quote(&it.src.display().to_string());
        let dst = ps_single_quote(&it.dest_dir.display().to_string());
        s.push_str(&format!("  if (Test-Path -LiteralPath {src} -PathType Container) {{\n"));
        s.push_str(&format!(
            "    $target = Join-Path {dst} (Split-Path -Leaf {src})\n"
        ));
        // ツリーは robocopy でコピーする。大きなツリーと長いパスを扱えるためである。
        // /E は空のサブディレクトリもコピーし、/R:1 /W:1 は読めないファイルで止まらないようにする。
        s.push_str(&format!(
            "    robocopy {src} $target /E /COPY:DAT /R:1 /W:1 | Out-Null\n"
        ));
        // robocopy の終了コードは、0〜7 が成功で、8 以上が失敗である。
        s.push_str("    if ($LASTEXITCODE -ge 8) { throw 'robocopy failed' }\n");
        s.push_str("  } else {\n");
        s.push_str(&format!(
            "    Copy-Item -LiteralPath {src} -Destination {dst} -Force\n"
        ));
        s.push_str("  }\n");
        if move_after {
            s.push_str(&format!("  Remove-Item -LiteralPath {src} -Recurse -Force\n"));
        }
    }
    s.push_str("  exit 0\n");
    s.push_str("} catch {\n");
    s.push_str("  exit 1\n");
    s.push_str("}\n");
    s
}

/// `items` を管理者権限で実行する。UAC の確認を1回だけ出す。
/// 昇格したコピーが終わるか、利用者が確認を断るまで、呼び出し元を待たせる。
pub fn elevated_copy(items: &[CopyItem], move_after: bool) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    run_elevated(&build_ps_script(items, move_after))
}

#[cfg(windows)]
fn run_elevated(script: &str) -> Result<()> {
    use anyhow::Context;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    // 一時ファイルの名前は時刻で一意にする。PowerShell 5.1 は BOM の無い .ps1 を ANSI で読むため、UTF-8 の BOM を付ける。
    // BOM を付けると、日本語を含むパスが崩れない。
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = std::env::temp_dir().join(format!("cian-elevate-{}-{}.ps1", std::process::id(), stamp));
    {
        let mut f = std::fs::File::create(&path)
            .with_context(|| format!("write elevation script {}", path.display()))?;
        f.write_all("\u{feff}".as_bytes()).ok(); // UTF-8 BOM
        f.write_all(script.as_bytes()).context("write elevation script")?;
    }

    // 昇格していない PowerShell が、昇格した PowerShell を起動して待ち、終了コードを引き継ぐ。
    // 利用者が UAC の確認を断ると Start-Process が例外を出すため、外側は 0 以外で終わり、cian は失敗を伝える。
    let launcher = format!(
        "$p = Start-Process powershell -Verb RunAs -Wait -PassThru \
         -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File','{}'; exit $p.ExitCode",
        path.display()
    );
    let status = crate::proc::quiet("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &launcher])
        .status()
        .context("launch elevated PowerShell")?;

    let _ = std::fs::remove_file(&path);

    if status.success() {
        Ok(())
    } else {
        Err(anyhow!(
            "the elevated copy did not complete (the administrator prompt may have been declined)"
        ))
    }
}

#[cfg(not(windows))]
fn run_elevated(_script: &str) -> Result<()> {
    // 昇格は Windows の UAC の仕組みである。ほかの OS では、利用者が権限のあるシェルでコピーを実行する。
    // cian は sudo などを利用者の代わりに実行しない。
    Err(anyhow!("管理者権限での再実行は Windows だけで使えます"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denied_is_detected_through_the_chain() {
        let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let wrapped = anyhow::Error::new(io).context("create C:/Program Files/x");
        assert!(is_permission_denied(&wrapped));

        let other = anyhow::Error::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing",
        ));
        assert!(!is_permission_denied(&other));
    }

    #[test]
    fn the_script_quotes_paths_and_picks_the_right_command() {
        let items = vec![
            CopyItem { src: PathBuf::from(r"C:\tmp\a file.txt"), dest_dir: PathBuf::from(r"C:\Program Files\App") },
        ];
        let s = build_ps_script(&items, false);
        // 単一引用符の文字列で、空白をそのまま残し、移動の処理を含まないことを確かめる。
        assert!(s.contains("'C:\\tmp\\a file.txt'"), "{s}");
        assert!(s.contains("'C:\\Program Files\\App'"), "{s}");
        assert!(s.contains("Copy-Item"), "{s}");
        assert!(s.contains("robocopy"), "{s}");
        assert!(!s.contains("Remove-Item"), "no delete unless moving");
    }

    #[test]
    fn a_move_deletes_the_source_and_an_apostrophe_is_escaped() {
        let items = vec![CopyItem {
            src: PathBuf::from(r"C:\it's mine"),
            dest_dir: PathBuf::from(r"C:\Windows\dst"),
        }];
        let s = build_ps_script(&items, true);
        assert!(s.contains("Remove-Item"), "move removes the source");
        // 単一引用符の文字列の中では、アポストロフィを2つ重ねる。
        assert!(s.contains("'C:\\it''s mine'"), "{s}");
    }
}
